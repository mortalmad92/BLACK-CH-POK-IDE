"""TPM-independent, existing-funds service authorization contract.

A buyer explicitly commits one reserved escrow and one verifiable public
delivery to a registered service/wallet. Software keys establish control,
not physical uniqueness. This route NEVER grants mint eligibility.
The canonical ledger must independently verify and atomically consume the
reserved funds and receipt. Preparing a claim neither verifies consensus
finality nor writes a balance. No alternative wallet or monetary database.
"""
from dataclasses import dataclass
import hashlib
import re
from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
from blackchpok_light import reward_binding as rb, economics, service_review as sr

DOMAIN="BLACKCHPOK:LIGHT:FUNDED-DELIVERY:v1"
MAX_WINDOW=15
FIELDS={"domain","scope","buyer","escrow","service","wallet","request","amount_micro","issued","expires"}

def commitment(value):
    return hashlib.sha256(rb.canonical(value)).hexdigest()

def _terms(value):
    if type(value) is not dict or set(value)!=FIELDS or value["domain"]!=DOMAIN:
        raise ValueError("Invalid funded service terms")
    if not all(rb._hex(value[k],64) for k in ("scope","buyer","escrow","service","request")):
        raise ValueError("Invalid funded service identifier")
    if type(value["wallet"]) is not str or not re.fullmatch(r"chpok1[0-9a-f]{38}",value["wallet"]):
        raise ValueError("Invalid payment destination")
    if value["buyer"]==value["service"] or value["wallet"] in (rb.address(value["buyer"]),rb.address(value["service"])):
        raise PermissionError("Independent buyer, service and wallet required")
    economics._integer(value["amount_micro"],1,economics.CAP)
    first=economics._integer(value["issued"],0,economics.TERM_MINUTES-1)
    economics._integer(value["expires"],first+1,min(first+MAX_WINDOW,economics.TERM_MINUTES))
    return dict(value)

def authorize(buyer_key,*,scope,escrow,service,wallet,request,amount_micro,issued,expires):
    body=_terms(dict(domain=DOMAIN,scope=scope,buyer=rb.public_hex(buyer_key),escrow=escrow,
                     service=service,wallet=wallet,request=request,amount_micro=amount_micro,
                     issued=issued,expires=expires))
    return dict(body=body,signature=buyer_key.sign(rb.canonical(body)).hex())

@dataclass(frozen=True)
class FundedDeliveryClaim:
    scope:str
    escrow:str
    buyer:str
    service:str
    wallet:str
    request:str
    amount_micro:int
    terms_digest:str
    evidence_digest:str
    expires:int

    @property
    def idempotency_key(self):
        # Independent of amount, service or wallet: one reserved escrow can
        # only be consumed once by the canonical settlement transaction.
        return commitment(dict(domain=DOMAIN+":ESCROW",scope=self.scope,escrow=self.escrow))

    def status(self):
        return dict(status="FUNDED_DELIVERY_CLAIM_PREPARED",scope=self.scope,
                    escrow=self.escrow,wallet=self.wallet,amount_micro=self.amount_micro,
                    idempotency_key=self.idempotency_key,
                    hardware_attestation_required=False,mint_eligible=False,
                    finality_verified=False,payment_authorized=False)

def verify_grant(grant,*,scope):
    """Verify immutable buyer terms independently of delivery and clock."""
    if type(grant) is not dict or set(grant)!={"body","signature"}:
        raise ValueError("Invalid signed funded service grant")
    terms=_terms(grant["body"])
    signature=grant["signature"]
    if terms["scope"]!=scope or not rb._hex(signature,128):
        raise PermissionError("Grant scope or signature mismatch")
    try:
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(terms["buyer"])).verify(
            bytes.fromhex(signature),rb.canonical(terms))
    except InvalidSignature as exc:
        raise PermissionError("Invalid buyer authorization") from exc
    return terms


def prepare_claim(grant,*,scope,minute,registry,expected_challenge,public_bytes,proof,approved_recipients):
    """Check exact buyer consent, independent registration and delivery.

    The approved recipient roster and independently retained bytes/challenge
    come from the verifier, not from the submitted grant. A genuine chain
    reservation/finality/escrow check is still REQUIRED at atomic commit.
    """
    terms=verify_grant(grant,scope=scope)
    economics._integer(minute,0,economics.TERM_MINUTES-1)
    if registry.scope!=scope or not terms["issued"]<=minute<terms["expires"]:
        raise PermissionError("Grant scope or expiry mismatch")
    expected=sr.validate(expected_challenge)
    if (expected["scope"]!=scope or expected["provider"]!=terms["service"]
            or expected["recipient"]!=terms["buyer"] or commitment(expected)!=terms["request"]
            or not sr.verify(proof,expected_challenge=expected,public_bytes=public_bytes,
                             review_minute=minute,approved_recipients=approved_recipients)):
        raise PermissionError("Grant does not bind independently verified useful delivery")
    registration=registry.lookup(terms["service"])
    if (registration is None or registration["wallet_address"]!=terms["wallet"]
            or registration["registered_minute"]>minute):
        raise PermissionError("Service and destination key binding required")
    return FundedDeliveryClaim(scope,terms["escrow"],terms["buyer"],terms["service"],terms["wallet"],
                               terms["request"],terms["amount_micro"],commitment(terms),
                               commitment(proof),terms["expires"])


# Separate AI rehearsal domain: no inference verification in standalone Chain.
AI_DOMAIN="BLACKCHPOK:AI:FUNDED-REVIEW:v1"
AI_FIELDS={"domain","scope","escrow","buyer","auditor","quote","caps","issued","expires"}
AI_RECEIPT_FIELDS={"domain","terms","quote","acceptance","review","payouts","minute"}

def _ai_amounts(values,*,allow_empty=False):
    if type(values) is not dict or not (0 if allow_empty else 1)<=len(values)<=16:
        raise ValueError("Invalid AI payout roster")
    if any(not rb._hex(k,64) for k in values):
        raise ValueError("Invalid AI payee")
    frozen={k:economics._integer(v,1,economics.CAP) for k,v in values.items()}
    economics._integer(sum(frozen.values()),0,economics.CAP)
    return frozen

def ai_terms(value):
    if type(value) is not dict or set(value)!=AI_FIELDS or value["domain"]!=AI_DOMAIN:
        raise ValueError("Invalid AI review grant")
    if not all(rb._hex(value[k],64) for k in ("scope","escrow","buyer","auditor","quote")):
        raise ValueError("Invalid AI grant identity")
    caps=_ai_amounts(value["caps"])
    if value["buyer"]==value["auditor"] or {value["buyer"],value["auditor"]}&caps.keys():
        raise PermissionError("Separate buyer, auditor and payees required")
    issued=economics._integer(value["issued"],0,economics.TERM_MINUTES-1)
    economics._integer(value["expires"],issued+1,min(issued+MAX_WINDOW,economics.TERM_MINUTES))
    return dict(value,caps=caps)

def _check_signature(key,body,signature,role):
    if not rb._hex(signature,128):
        raise PermissionError("Missing AI review signature")
    try:
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(key)).verify(
            bytes.fromhex(signature),AI_DOMAIN.encode("ascii")+b":"+role.encode("ascii")+b":"+rb.canonical(body))
    except InvalidSignature as exc:
        raise PermissionError("Invalid AI review signature") from exc

def verify_ai_grant(grant,*,scope,approved_auditor):
    if type(grant) is not dict or set(grant)!={"body","signature"}:
        raise ValueError("Invalid AI grant envelope")
    terms=ai_terms(grant["body"])
    if terms["scope"]!=scope or terms["auditor"]!=approved_auditor:
        raise PermissionError("Wrong AI scope or independently pinned auditor")
    _check_signature(terms["buyer"],terms,grant["signature"],"GRANT")
    return terms

def verify_ai_receipt(receipt,*,terms,minute):
    """Check signed assertions, not semantic quality or physical independence."""
    terms=ai_terms(terms)
    if type(receipt) is not dict or set(receipt)!={"body","buyer_signature","auditor_signature"}:
        raise ValueError("Invalid AI receipt envelope")
    body=receipt["body"]
    if type(body) is not dict or set(body)!=AI_RECEIPT_FIELDS or body["domain"]!=AI_DOMAIN+":RECEIPT":
        raise ValueError("Invalid AI receipt body")
    if not all(rb._hex(body[k],64) for k in ("terms","quote","acceptance","review")):
        raise ValueError("Invalid AI receipt digests")
    payouts=_ai_amounts(body["payouts"],allow_empty=True)
    body=dict(body,payouts=payouts)
    economics._integer(body["minute"],terms["issued"],terms["expires"]-1)
    economics._integer(minute,0,economics.TERM_MINUTES-1)
    if (body["terms"]!=commitment(terms) or body["quote"]!=terms["quote"]
            or body["minute"]!=minute
            or any(amount>terms["caps"].get(key,0) for key,amount in payouts.items())):
        raise PermissionError("AI receipt outside frozen grant")
    for role in ("buyer","auditor"):
        _check_signature(terms[role],body,receipt[role+"_signature"],role.upper())
    return body
