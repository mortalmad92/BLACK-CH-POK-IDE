"""Scoped signed transfer protocol for a synthetic ledger, never live CHPOK.

Amounts are integer micro-units. No spending key is transmitted. This
domain is intentionally incompatible with both legacy chain transactions
and existing unscoped wallet drafts.
"""
import hashlib
import re
from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
from . import reward_binding as rb, economics

DOMAIN="BLACKCHPOK:TRANSFER:ISOLATED-REVIEW:v1"
MAX_WINDOW=60
MAX_NONCE=2**63-2
FIELDS={"domain","scope","sender","public","recipient","amount","fee","nonce","issued","expires","activation_authorized"}

def address(value):
    if type(value) is not str or not re.fullmatch(r"chpok1[0-9a-f]{38}",value):
        raise ValueError("Invalid review address")
    return value

def body(value):
    if type(value) is not dict or set(value)!=FIELDS or value["domain"]!=DOMAIN:
        raise ValueError("Invalid review transfer body")
    if value["activation_authorized"] is not False or not rb._hex(value["scope"],64) or not rb._hex(value["public"],64):
        raise ValueError("Invalid review domain or key")
    sender,recipient=address(value["sender"]),address(value["recipient"])
    if sender!=rb.address(value["public"]) or sender==recipient:
        raise ValueError("Invalid sender or recipient")
    amount=economics._integer(value["amount"],1,economics.CAP)
    fee=economics._integer(value["fee"],1,economics.CAP-amount)
    economics._integer(value["nonce"],0,MAX_NONCE)
    issued=economics._integer(value["issued"],0,MAX_NONCE-MAX_WINDOW)
    economics._integer(value["expires"],issued+1,issued+MAX_WINDOW)
    return dict(value)

def sign(key,*,scope,recipient,amount,fee,nonce,issued,expires):
    public=rb.public_hex(key)
    value=body(dict(domain=DOMAIN,scope=scope,sender=rb.address(public),public=public,
                    recipient=recipient,amount=amount,fee=fee,nonce=nonce,
                    issued=issued,expires=expires,activation_authorized=False))
    return dict(body=value,signature=key.sign(rb.canonical(value)).hex())

def verify(envelope,*,scope):
    if type(envelope) is not dict or set(envelope)!={"body","signature"}:
        raise ValueError("Invalid review envelope")
    value=body(envelope["body"])
    signature=envelope["signature"]
    if value["scope"]!=scope or not rb._hex(signature,128):
        raise PermissionError("Wrong review scope or signature")
    try:
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(value["public"])).verify(
            bytes.fromhex(signature),rb.canonical(value))
    except InvalidSignature as exc:
        raise PermissionError("Invalid review transfer signature") from exc
    canonical=rb.canonical(dict(body=value,signature=signature))
    return value,hashlib.sha256(canonical).hexdigest(),canonical
