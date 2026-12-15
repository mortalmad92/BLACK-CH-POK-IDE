"""Shared offline dual-key reward-destination review, NOT chain admission.

Both independent keys sign an exact locally reviewed challenge. Finalized
minute and expected challenge must come from the trusted verifier, never
from the submitted proof. No issuance, eligibility, balance or replay
protection across sessions is implied by this stateless verification.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import secrets
from pathlib import Path

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey, Ed25519PublicKey

DOMAIN="BLACKCHPOK:LIGHT:REWARD-BINDING:REVIEW-ONLY:v1"
NETWORK="blackchpok-testnet-review-v1"
FIELDS={"domain","network","nonce","service_public","wallet_address",
        "valid_from_minute","valid_until_minute","activation_authorized"}
MAX_MINUTE=2**63-1
MAX_WINDOW=60


def _hex(value,n):
    return type(value) is str and re.fullmatch(r"[0-9a-f]{%d}"%n,value) is not None


def _minute(value):
    if type(value) is not int or not 0<=value<=MAX_MINUTE:
        raise ValueError("Invalid protocol minute")
    return value


def address(public):
    if not _hex(public,64):
        raise ValueError("Invalid public key")
    return "chpok1"+hashlib.sha256(bytes.fromhex(public)).hexdigest()[:38]


def public_hex(key):
    if not isinstance(key,Ed25519PrivateKey):
        raise ValueError("Expected independent Ed25519 private key")
    return key.public_key().public_bytes(serialization.Encoding.Raw,
                                         serialization.PublicFormat.Raw).hex()


def canonical(value):
    return json.dumps(value,sort_keys=True,separators=(",",":"),ensure_ascii=True,
                      allow_nan=False).encode("ascii")


def validate_challenge(challenge):
    if type(challenge) is not dict or set(challenge)!=FIELDS:
        raise ValueError("Invalid challenge fields")
    value=dict(challenge)
    if (value["domain"]!=DOMAIN or value["network"]!=NETWORK
            or value["activation_authorized"] is not False
            or not _hex(value["nonce"],64) or not _hex(value["service_public"],64)
            or type(value["wallet_address"]) is not str
            or not re.fullmatch(r"chpok1[0-9a-f]{38}",value["wallet_address"])
            or address(value["service_public"])==value["wallet_address"]):
        raise ValueError("Invalid reward identity or domain")
    start,end=(_minute(value[name]) for name in ("valid_from_minute","valid_until_minute"))
    if not 0<end-start<=MAX_WINDOW:
        raise ValueError("Invalid challenge interval")
    return value


def challenge(service_public,wallet_address,*,minute,valid_minutes=15):
    start=_minute(minute)
    if type(valid_minutes) is not int or not 1<=valid_minutes<=MAX_WINDOW:
        raise ValueError("Invalid challenge duration")
    return validate_challenge({"domain":DOMAIN,"network":NETWORK,
        "nonce":secrets.token_hex(32),"service_public":service_public,
        "wallet_address":wallet_address,"valid_from_minute":start,
        "valid_until_minute":start+valid_minutes,"activation_authorized":False})


def _message(role,expected,wallet_public):
    return DOMAIN.encode("ascii")+b":"+role.encode("ascii")+b":"+canonical(
        {"challenge":expected,"wallet_public":wallet_public})


def sign_binding(expected,service_key,wallet_key):
    expected=validate_challenge(expected)
    service=public_hex(service_key)
    wallet=public_hex(wallet_key)
    if service==wallet or service!=expected["service_public"] or address(wallet)!=expected["wallet_address"]:
        raise PermissionError("Challenge differs from independent local identities")
    return {"challenge":expected,"wallet_public":wallet,
            "service_signature":service_key.sign(_message("SERVICE",expected,wallet)).hex(),
            "wallet_signature":wallet_key.sign(_message("WALLET",expected,wallet)).hex()}


def verify_binding(proof,*,expected_challenge,finalized_minute):
    try:
        expected=validate_challenge(expected_challenge)
        minute=_minute(finalized_minute)
        if (not expected["valid_from_minute"]<=minute<expected["valid_until_minute"]
                or type(proof) is not dict
                or set(proof)!={"challenge","wallet_public","service_signature","wallet_signature"}):
            return False
        proof=dict(proof)
        if validate_challenge(proof["challenge"])!=expected:
            return False
        wallet=proof["wallet_public"]
        if (not _hex(wallet,64) or wallet==expected["service_public"]
                or address(wallet)!=expected["wallet_address"]):
            return False
        for role,public,field in (("SERVICE",expected["service_public"],"service_signature"),
                                  ("WALLET",wallet,"wallet_signature")):
            if not _hex(proof[field],128):
                return False
            Ed25519PublicKey.from_public_bytes(bytes.fromhex(public)).verify(
                bytes.fromhex(proof[field]),_message(role,expected,wallet))
        return True
    except (ValueError,TypeError,InvalidSignature,OverflowError,RecursionError):
        return False


def decode(raw):
    if type(raw) is not bytes or not 0<len(raw)<=8192:
        raise ValueError("Invalid review document size")
    def unique(pairs):
        result={}
        for key,value in pairs:
            if key in result:
                raise ValueError("Duplicate review field")
            result[key]=value
        return result
    def reject(_):
        raise ValueError("Unsupported JSON constant")
    value=json.loads(raw,object_pairs_hook=unique,parse_constant=reject)
    if type(value) is not dict:
        raise ValueError("Expected review object")
    return value


def review_cli(argv):
    """Chain-side offline review. No wallet keys or active ledger are opened."""
    from .file_io import read_bytes,publish_new
    parser=argparse.ArgumentParser(description=__doc__)
    modes=parser.add_subparsers(dest="mode",required=True)
    create=modes.add_parser("reward-challenge")
    create.add_argument("--service-public",required=True)
    create.add_argument("--wallet-address",required=True)
    create.add_argument("--minute",type=int,required=True)
    create.add_argument("--output",type=Path,required=True)
    verify=modes.add_parser("verify-reward-binding")
    verify.add_argument("--challenge",type=Path,required=True)
    verify.add_argument("--proof",type=Path,required=True)
    verify.add_argument("--minute",type=int,required=True)
    args=parser.parse_args(argv)
    try:
        if args.mode=="reward-challenge":
            value=challenge(args.service_public,args.wallet_address,minute=args.minute)
            publish_new(args.output,canonical(value))
            valid=True
            status="REVIEW_CHALLENGE_CREATED"
        else:
            expected=decode(read_bytes(args.challenge,limit=8192))
            proof=decode(read_bytes(args.proof,limit=8192))
            valid=verify_binding(proof,expected_challenge=expected,finalized_minute=args.minute)
            status="REVIEW_BINDING_VERIFIED" if valid else "REVIEW_BINDING_INVALID"
    except (OSError,ValueError,TypeError,RecursionError):
        valid=False
        status="REVIEW_OPERATION_REFUSED"
    print(json.dumps({"status":status,"reward_eligible":False,
                      "activation_authorized":False,"wallet_operations_authorized":False}))
    return 0 if valid else 2
