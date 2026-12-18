# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-19 validate local reviewer registry and exact request lifetime.
"""Modality-specific signed claims; not semantic proof or payment authority.

A trusted independent reviewer must actually run the frozen rubric. A
human decision (when required) is a separate buyer signature over the
exact accepted artifact, not a model claiming the user approved it.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass
from functools import cached_property
import re

from .codemesh_protocol import commitment, digest_value, identifier, integer
from .codemesh_media_protocol import MediaRequest, IMAGE_OUTPUT

IMAGE_GATES=frozenset(("integrity","scope","decode","dimensions","visual_rubric"))
VISION_GATES=frozenset(("integrity","scope","source_binding","schema","visual_rubric"))


def _signature(key,message,signature):
    try:
        digest_value(key)
        if type(signature) is not str or not re.fullmatch(r"[0-9a-f]{128}",signature):
            return False
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(key)).verify(bytes.fromhex(signature),message)
        return True
    except Exception:
        return False


@dataclass(frozen=True)
class MediaEvidence:
    request: str
    result: str
    rubric: str
    reviewer: str
    environment: str
    expires: int
    outcomes: tuple[tuple[str,str],...]
    signature: str=""

    def __post_init__(self):
        for v in (self.request,self.result,self.rubric,self.reviewer,self.environment):
            digest_value(v)
        integer(self.expires,1,2**63-1)
        if (type(self.outcomes) is not tuple or not 1<=len(self.outcomes)<=16
                or any(type(v) is not tuple or len(v)!=2 or type(v[0]) is not str
                       or not re.fullmatch(r"[a-z_]{1,40}",v[0])
                       or v[1] not in ("PASS","FAIL","UNKNOWN") for v in self.outcomes)
                or tuple(sorted(self.outcomes))!=self.outcomes
                or len({v[0] for v in self.outcomes})!=len(self.outcomes)):
            raise ValueError("Invalid frozen media outcomes")

    def message(self):
        data=asdict(self)
        del data["signature"]
        return bytes.fromhex(commitment("media-evidence-v1",data))

    @cached_property
    def digest(self):
        return commitment("media-evidence-signed-v1",asdict(self))


def approval_message(request,evidence,buyer):
    digest_value(buyer)
    return bytes.fromhex(commitment("media-human-approval-v1",
                                    [request.digest,evidence.digest,buyer]))


def _independent_reviewer(trusted,request,evidence):
    """Reject malformed local enrollment, not just matching operator names."""
    if type(trusted) is not tuple or len(trusted)!=2:
        return False
    operator,environment=trusted
    try:
        identifier(operator)
        digest_value(environment)
    except ValueError:
        return False
    return operator!=request.capability.operator and environment==evidence.environment


def acceptance_preview(request,evidence,*,result_digest,reviewers,buyer,now,
                       approval_signature=""):
    """Trusted caller supplies the result digest and enrolled reviewer map.

    reviewers maps enrolled reviewer key to (operator ID, environment).
    Enrollment is a trust assumption, not hardware attestation. The actual
    result must first be checked against the typed media contract. No caller
    may use this preview to spend CHPOK or bypass final group acceptance.
    """
    if type(request) is not MediaRequest or type(evidence) is not MediaEvidence:
        raise ValueError("Expected typed media evidence")
    digest_value(result_digest)
    digest_value(buyer)
    integer(now,0,2**63-1)
    required=IMAGE_GATES if request.task.modality in IMAGE_OUTPUT else VISION_GATES
    from collections.abc import Mapping
    if not isinstance(reviewers,Mapping):
        raise ValueError("Expected trusted local reviewer registry")
    trusted=reviewers.get(evidence.reviewer)
    accepted=bool(
        evidence.request==request.digest and evidence.result==result_digest
        and evidence.rubric==request.task.rubric_digest
        and now<min(request.expires,evidence.expires,request.task.deadline)
        and evidence.expires<=min(request.expires,request.task.deadline)
        and evidence.reviewer not in (buyer,request.capability.peer)
        and _independent_reviewer(trusted,request,evidence)
        and required.issubset(dict(evidence.outcomes))
        and all(v=="PASS" for _,v in evidence.outcomes)
        and _signature(evidence.reviewer,evidence.message(),evidence.signature))
    if accepted and request.task.subjective_approval:
        accepted=_signature(buyer,approval_message(request,evidence,buyer),approval_signature)
    return {"evidence_accepted":accepted,
            "estimated_accepted_micro":request.quote_micro if accepted else 0,
            "spend_authorized":False,"activation_authorized":False}


def paid_delivery_preview(request, evidence, *, result_digest, reviewers, buyer, now,
                          receipt_signature=""):
    """Paid media requires explicit receipt of the exact reviewed artifact.

    Even objective visual tasks need a buyer acknowledgement before a
    paid-delivery preview. No authorization to spend or settle is issued.
    """
    result = acceptance_preview(request, evidence, result_digest=result_digest,
                                reviewers=reviewers, buyer=buyer, now=now,
                                approval_signature=receipt_signature)
    received = (result["evidence_accepted"]
                and _signature(buyer, approval_message(request, evidence, buyer),
                               receipt_signature))
    return {"status": "PAID_DELIVERY_REVIEW_ONLY",
            "delivery_accepted": bool(received),
            "estimated_accepted_micro": request.quote_micro if received else 0,
            "spend_authorized": False, "settlement_authorized": False,
            "activation_authorized": False}

