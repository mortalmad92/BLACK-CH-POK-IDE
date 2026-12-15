"""Public checkpoint delivery evidence for isolated protocol rehearsals.

The verifier independently retains the approved challenge and public bytes.
Two distinct keys sign the exact request and delivery. This does not prove
independent operators, authentic finalized chain state, sustained service,
or absence of collusion. No eligibility, ledger write or payment is granted.
"""
from __future__ import annotations

import hashlib
import secrets

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

from . import mesh_directory as md,reward_binding as rb,economics

DOMAIN="BLACKCHPOK:LIGHT:PUBLIC-DELIVERY:REVIEW:v1"
FIELDS={"domain","scope","minute","provider","recipient","sha256","size","salt"}
MAX_PROOF_BYTES=8192


def validate(challenge):
    if type(challenge) is not dict or set(challenge)!=FIELDS:
        raise ValueError("Invalid delivery challenge")
    value=dict(challenge)
    if (value["domain"]!=DOMAIN or not all(rb._hex(value[k],64)
            for k in ("scope","provider","recipient","sha256","salt"))
            or value["provider"]==value["recipient"]):
        raise ValueError("Invalid delivery domain or identities")
    economics._integer(value["minute"],0,economics.TERM_MINUTES-1)
    economics._integer(value["size"],1,md.MAX_CHECKPOINT_BYTES)
    return value


def challenge(*,scope,minute,provider,recipient,expected_sha256,size):
    return validate({"domain":DOMAIN,"scope":scope,"minute":minute,
        "provider":provider,"recipient":recipient,"sha256":expected_sha256,
        "size":size,"salt":secrets.token_hex(32)})


def _nonce(expected):
    return hashlib.sha256(DOMAIN.encode("ascii")+b":NONCE:"+rb.canonical(expected)).digest()


def _ack_message(expected,provider_signature):
    return DOMAIN.encode("ascii")+b":ACK:"+rb.canonical(
        {"challenge":expected,"provider_signature":provider_signature})


def receive(host,port,expected,recipient_key):
    """Fetch one explicitly approved checkpoint and acknowledge exact receipt."""
    expected=validate(expected)
    if rb.public_hex(recipient_key)!=expected["recipient"]:
        raise PermissionError("Recipient identity mismatch")
    body,signature=md.checkpoint_transcript(host,port,expected["provider"],
        scope=expected["scope"],expected_sha256=expected["sha256"],nonce=_nonce(expected))
    if len(body)!=expected["size"]:
        raise PermissionError("Unexpected delivery size")
    sig=signature.hex()
    proof={"challenge":expected,"provider_signature":sig,
        "recipient_signature":recipient_key.sign(_ack_message(expected,sig)).hex()}
    return body,proof


def verify(proof,*,expected_challenge,public_bytes,review_minute,approved_recipients):
    """Recheck one delivery; never interpret a valid signature as payout authority."""
    try:
        expected=validate(expected_challenge)
        economics._integer(review_minute,0,economics.TERM_MINUTES-1)
        if (review_minute!=expected["minute"]
                or type(approved_recipients) is not frozenset
                or not 1<=len(approved_recipients)<=32
                or any(not rb._hex(key,64) for key in approved_recipients)
                or expected["recipient"] not in approved_recipients
                or expected["provider"] in approved_recipients
                or type(public_bytes) is not bytes or len(public_bytes)!=expected["size"]
                or hashlib.sha256(public_bytes).hexdigest()!=expected["sha256"]
                or type(proof) is not dict
                or set(proof)!={"challenge","provider_signature","recipient_signature"}):
            return False
        proof=dict(proof)
        if (validate(proof["challenge"])!=expected
                or not rb._hex(proof["provider_signature"],128)
                or not rb._hex(proof["recipient_signature"],128)):
            return False
        context=bytes.fromhex(expected["scope"]+expected["sha256"])
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(expected["provider"])).verify(
            bytes.fromhex(proof["provider_signature"]),
            md._reply_message(md.GET,_nonce(expected),context+public_bytes))
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(expected["recipient"])).verify(
            bytes.fromhex(proof["recipient_signature"]),
            _ack_message(expected,proof["provider_signature"]))
        return True
    except (ValueError,TypeError,InvalidSignature,OverflowError,RecursionError):
        return False


def review_batch(items,*,scope,review_minute,approved_recipients):
    """Reject duplicate challenges and repeated provider/recipient/content service.

    items are independently retained (challenge, bytes, proof) triples.
    Count verified delivery receipts, not earned coins. Replaying the whole
    batch is harmless because no state is written; durable dedup/finality
    still belongs to a future settlement controller.
    """
    if (not rb._hex(scope,64) or type(items) not in (tuple,list)
            or len(items)>256):
        raise ValueError("Invalid delivery review batch")
    economics._integer(review_minute,0,economics.TERM_MINUTES-1)
    if (type(approved_recipients) is not frozenset or not 1<=len(approved_recipients)<=32
            or any(not rb._hex(key,64) for key in approved_recipients)):
        raise ValueError("Invalid recipient roster")
    seen=set()
    requests=set()
    totals={}
    for item in items:
        if type(item) is not tuple or len(item)!=3:
            raise ValueError("Expected independently retained review triple")
        expected,body,proof=item
        expected=validate(expected)
        request=hashlib.sha256(rb.canonical(expected)).hexdigest()
        pair=(expected["provider"],expected["recipient"],expected["sha256"])
        if (expected["scope"]!=scope or request in requests or pair in seen
                or not verify(proof,expected_challenge=expected,public_bytes=body,
                    review_minute=review_minute,approved_recipients=approved_recipients)):
            raise PermissionError("Duplicate or invalid delivery review")
        requests.add(request)
        seen.add(pair)
        provider=expected["provider"]
        totals[provider]=totals.get(provider,0)+expected["size"]
    return {"status":"PUBLIC_DELIVERY_REHEARSAL_ONLY","scope":scope,
            "minute":review_minute,"verified_receipts":len(seen),
            "bytes_by_provider":dict(sorted(totals.items())),
            "request_digests":sorted(requests),"finality_verified":False,
            "reward_eligible":False,"activation_authorized":False}
