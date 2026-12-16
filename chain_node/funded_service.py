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
