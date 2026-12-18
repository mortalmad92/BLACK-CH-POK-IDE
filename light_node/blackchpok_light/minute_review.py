"""Offline witnessed reachability and minute allocation rehearsal.

A point observation is not proof of a full minute of useful work. External
trusted review scope, minute, witness roster and registration lookup are
mandatory. Distinct keys are not proof of independent operators. This module
has no production eligibility, issuance, transfer, consensus or persistence.
"""
from __future__ import annotations

import hashlib
import re
import secrets

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

from . import reward_binding as rb,economics,transport

DOMAIN="BLACKCHPOK:LIGHT:MINUTE-OBSERVATION:REVIEW-ONLY:v1"
MAX_RECEIPTS=4096
MAX_WITNESSES=32
FIELDS={"domain","network","scope","minute","service_public","witness_public",
        "salt","response","signature","activation_authorized"}


def _context(scope,minute,service_public,witness_public,salt):
    if (not all(rb._hex(v,64) for v in (scope,service_public,witness_public,salt))
            or service_public==witness_public):
        raise ValueError("Invalid independent observation identities")
    economics._integer(minute,0,economics.TERM_MINUTES-1)
    return {"domain":DOMAIN,"network":rb.NETWORK,"scope":scope,"minute":minute,
            "service_public":service_public,"witness_public":witness_public,
            "salt":salt,"activation_authorized":False}


def _nonce(context):
    return hashlib.sha256(b"BLACKCHPOK:LIGHT:MINUTE-NONCE:REVIEW:v1\0"+
                          rb.canonical(context)).digest()


def _message(value):
    return DOMAIN.encode("ascii")+b"\0"+rb.canonical(value)


def observe(host,port,service_public,*,scope,minute,witness_key):
    """A local trusted witness explicitly probes one pinned endpoint."""
    context=_context(scope,minute,service_public,rb.public_hex(witness_key),
                     secrets.token_hex(32))
    nonce=_nonce(context)
    response=transport.probe_transcript(host,port,service_public,nonce=nonce)
    body=dict(context,response=response.hex())
    return dict(body,signature=witness_key.sign(_message(body)).hex())


def verify_observation(receipt,*,scope,minute,witnesses):
    """Authenticate both signatures and bind them to external review context."""
    try:
        if (type(receipt) is not dict or set(receipt)!=FIELDS
                or type(witnesses) is not frozenset or not 2<=len(witnesses)<=MAX_WITNESSES
                or any(not rb._hex(key,64) for key in witnesses)):
            return False
        value=dict(receipt)
        expected=_context(scope,minute,value["service_public"],value["witness_public"],value["salt"])
        context={key:value[key] for key in expected}
        if (context!=expected or type(context["minute"]) is not int
                or context["activation_authorized"] is not False
                or value["witness_public"] not in witnesses
                or value["service_public"] in witnesses
                or not rb._hex(value["response"],200) or not rb._hex(value["signature"],128)):
            return False
        transport.verify_response(_nonce(expected),bytes.fromhex(value["response"]),value["service_public"])
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(value["witness_public"])).verify(
            bytes.fromhex(value["signature"]),_message({k:v for k,v in value.items() if k!="signature"}))
        return True
    except (ValueError,TypeError,OSError,InvalidSignature,OverflowError,RecursionError):
        return False


def rehearse_minute(receipts,*,scope,minute,witnesses,quorum,historical_minted,lookup):
    """Recompute allocation for a bounded supplied set, not global eligibility.

    Lookup is a trusted local registry adapter, not a node-supplied record.
    Every submitted service must meet the explicit witness quorum. The caller
    cannot infer completeness, finality, uniqueness of machines or work done
    throughout the minute from these observations. Repeating this calculation
    has no side effects; there is no ledger, credit or payout operation.
    """
    if (not rb._hex(scope,64) or type(witnesses) is not frozenset
            or not 2<=len(witnesses)<=MAX_WITNESSES
            or any(not rb._hex(key,64) for key in witnesses)
            or type(quorum) is not int or not 2<=quorum<=len(witnesses)
            or type(receipts) not in (tuple,list) or len(receipts)>MAX_RECEIPTS
            or not callable(lookup)):
        raise ValueError("Invalid bounded review inputs")
    budget=economics.minute_budget(historical_minted,minute)["light"]
    grouped={}
    accepted=[]
    for receipt in receipts:
        if not verify_observation(receipt,scope=scope,minute=minute,witnesses=witnesses):
            raise PermissionError("Observation does not verify")
        frozen=dict(receipt)
        service=frozen["service_public"]
        seen=grouped.setdefault(service,set())
        if frozen["witness_public"] in seen:
            raise PermissionError("Repeated witness observation")
        seen.add(frozen["witness_public"])
        accepted.append(frozen)
    share=economics.equal_light_reward(historical_minted,minute,len(grouped))
    entries=[]
    wallets={}
    witness_addresses={rb.address(key) for key in witnesses}
    for service,seen in sorted(grouped.items()):
        if len(seen)<quorum:
            raise PermissionError("Insufficient witness quorum")
        record=lookup(service)
        if (type(record) is not dict or record.get("status")!="REVIEW_REGISTERED"
                or record.get("scope")!=scope or record.get("service_public")!=service
                or record.get("reward_eligible") is not False
                or record.get("activation_authorized") is not False
                or type(record.get("registered_minute")) is not int
                or not 0<=record["registered_minute"]<=minute):
            raise PermissionError("Expected previously reviewed registration")
        wallet=record.get("wallet_address")
        if (type(wallet) is not str or not re.fullmatch(r"chpok1[0-9a-f]{38}",wallet)
                or wallet in witness_addresses or wallet==rb.address(service)):
            raise PermissionError("Invalid registered wallet or overlapping witness role")
        entries.append({"service_public":service,"wallet_address":wallet,
                        "witness_count":len(seen),"simulated_micro":share})
        wallets[wallet]=wallets.get(wallet,0)+share
    total=share*len(entries)
    if total>budget:
        raise PermissionError("Minute budget exceeded")
    result={"status":"MINUTE_REHEARSAL_ONLY","evidence_kind":"POINT_REACHABILITY_ONLY",
            "useful_work_verified":False,"scope":scope,"minute":minute,
            "historical_minted_micro":historical_minted,"quorum":quorum,
            "trusted_witnesses":sorted(witnesses),
            "observation_sha256":hashlib.sha256(rb.canonical(sorted(accepted,
                    key=lambda value:(value["service_public"],value["witness_public"])))).hexdigest(),
            "entries":entries,"wallet_simulated_micro":wallets,"budget_micro":budget,
            "simulated_allocation_micro":total,"unissued_micro":budget-total,
            "reward_eligible":False,"activation_authorized":False,
            "wallet_operations_authorized":False}
    return dict(result,review_sha256=hashlib.sha256(rb.canonical(result)).hexdigest())
