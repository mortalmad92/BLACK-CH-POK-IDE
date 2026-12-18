"""Signed admission from a pinned REVIEW verifier; not hardware attestation.

An external verifier must establish device uniqueness before issuing a
certificate. This module never reads hardware serials or claims TPM proof.
"""
from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
from . import reward_binding as rb, economics

DOMAIN="BLACKCHPOK:LIGHT:DEVICE-ADMISSION:REVIEW:v1"
FIELDS={"domain","scope","device","service","wallet","first","last","issuer"}

def _body(value):
    if type(value) is not dict or set(value)!=FIELDS or value["domain"]!=DOMAIN:
        raise ValueError("Invalid review certificate")
    if not all(rb._hex(value[k],64) for k in ("scope","device","service","issuer")):
        raise ValueError("Invalid opaque identifier")
    if value["issuer"]==value["service"] or value["wallet"]==rb.address(value["service"]):
        raise ValueError("Overlapping roles")
    import re
    if type(value["wallet"]) is not str or not re.fullmatch(r"chpok1[0-9a-f]{38}",value["wallet"]):
        raise ValueError("Invalid wallet")
    first=economics._integer(value["first"],0,economics.TERM_MINUTES-1)
    last=economics._integer(value["last"],first+1,economics.TERM_MINUTES)
    if last-first>1440:
        raise ValueError("Review lease exceeds one day")
    return dict(value)

def issue(key,*,scope,device,service,wallet,first,last):
    body=_body(dict(domain=DOMAIN,scope=scope,device=device,service=service,
                    wallet=wallet,first=first,last=last,issuer=rb.public_hex(key)))
    return dict(body=body,signature=key.sign(rb.canonical(body)).hex())

def verify(certificate,*,scope,minute,issuer):
    if type(certificate) is not dict or set(certificate)!={"body","signature"}:
        raise ValueError("Invalid certificate envelope")
    body=_body(certificate["body"])
    economics._integer(minute,0,economics.TERM_MINUTES-1)
    if (not rb._hex(issuer,64) or body["issuer"]!=issuer or body["scope"]!=scope
            or not body["first"]<=minute<body["last"] or not rb._hex(certificate["signature"],128)):
        raise PermissionError("Untrusted or expired admission")
    try:
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(issuer)).verify(
            bytes.fromhex(certificate["signature"]),rb.canonical(body))
    except InvalidSignature as exc:
        raise PermissionError("Invalid admission signature") from exc
    return body
