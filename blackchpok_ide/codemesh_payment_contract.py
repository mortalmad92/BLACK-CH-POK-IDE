# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: ECON-04 GPU-13 validate contributor shape before set/sort and reject malformed roles.
"""Synthetic-only success-payment contract and signed claims (review v1).

Not a chain transaction format. No real wallet, token issuance, or consensus.
Signatures bind claims to keys; they are not proof of actual inference,
semantic correctness, delivery or independent physical operators.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass
from functools import cached_property
import re

from .codemesh_protocol import commitment, digest_value, integer, Manifest
from .compute_market import CAP_MICRO

MAX_PAYEES = 256
PAYABLE_ROLES = frozenset(("coder","verifier","assembler"))


def valid_signature(key, message, signature):
    try:
        digest_value(key)
        if type(signature) is not str or not re.fullmatch(r"[0-9a-f]{128}",signature):
            return False
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(key)).verify(
            bytes.fromhex(signature),message)
        return True
    except Exception:
        return False


@dataclass(frozen=True)
class Share:
    key: str
    role: str
    micro: int

    def __post_init__(self):
        digest_value(self.key)
        if type(self.role) is not str or self.role not in PAYABLE_ROLES:
            raise ValueError("Unsupported payable role")
        integer(self.micro,1,CAP_MICRO)


@dataclass(frozen=True)
class SuccessTerms:
    scope: str
    manifest: str
    buyer: str
    service_auditor: str
    cap_micro: int
    deadline: int
    shares: tuple[Share,...]

    def __post_init__(self):
        for v in (self.scope,self.manifest,self.buyer,self.service_auditor):
            digest_value(v)
        integer(self.cap_micro,1,CAP_MICRO)
        integer(self.deadline,1,2**63-1)
        if (type(self.shares) is not tuple or not 1<=len(self.shares)<=MAX_PAYEES
                or any(type(s) is not Share for s in self.shares)
                or tuple(sorted(self.shares,key=lambda s:s.key))!=self.shares
                or len({s.key for s in self.shares})!=len(self.shares)
                or {s.role for s in self.shares}!=PAYABLE_ROLES
                or sum(s.micro for s in self.shares)>self.cap_micro):
            raise ValueError("Invalid frozen success-only payout")
        if self.buyer==self.service_auditor or any(
                s.key in (self.buyer,self.service_auditor) for s in self.shares):
            raise ValueError("Buyer/auditor cannot be payable participants")

    @cached_property
    def digest(self):
        return commitment("synthetic-success-terms-v1",asdict(self))

    @property
    def amount(self):
        return sum(s.micro for s in self.shares)

    @property
    def message(self):
        return bytes.fromhex(self.digest)

    def matches(self,manifest):
        return (type(manifest) is Manifest and manifest.network=="testnet"
                and manifest.digest==self.manifest and self.cap_micro<=manifest.cap_micro
                and self.deadline<=manifest.deadline)

    def consents(self,signatures):
        required={self.buyer}|{s.key for s in self.shares}
        return (type(signatures) is dict and set(signatures)==required
                and all(valid_signature(key,self.message,signature)
                        for key,signature in signatures.items()))


@dataclass(frozen=True)
class GroupBinding:
    manifest: str
    piece_root: str
    delivery: str
    tree: str
    evidence: str
    expires_at: int
    contributors: tuple[tuple[str,str],...]

    def __post_init__(self):
        for v in (self.manifest,self.piece_root,self.delivery,self.tree,self.evidence):
            digest_value(v)
        integer(self.expires_at,1,2**63-1)
        if (type(self.contributors) is not tuple or not 1<=len(self.contributors)<=MAX_PAYEES
                or any(type(p) is not tuple or len(p)!=2
                       or type(p[0]) is not str or type(p[1]) is not str
                       for p in self.contributors)
                or tuple(sorted(set(self.contributors)))!=self.contributors):
            raise ValueError("Invalid contributor binding")
        for role,key in self.contributors:
            digest_value(key)
            if role not in PAYABLE_ROLES:
                raise ValueError("Invalid contributor role")

    @cached_property
    def digest(self):
        return commitment("synthetic-group-binding-v1",asdict(self))


@dataclass(frozen=True)
class AcceptanceClaims:
    terms: str
    binding: str
    service_signature: str
    delivery_signature: str

    def __post_init__(self):
        digest_value(self.terms)
        digest_value(self.binding)

    def message(self,kind):
        if kind not in ("service","delivery"):
            raise ValueError("Unknown claim domain")
        return bytes.fromhex(commitment("synthetic-acceptance-"+kind+"-v1",
                                        [self.terms,self.binding]))

    def verify(self,terms,binding,now):
        integer(now,0,2**63-1)
        return (type(terms) is SuccessTerms and type(binding) is GroupBinding
                and self.terms==terms.digest and self.binding==binding.digest
                and binding.manifest==terms.manifest
                and now<min(terms.deadline,binding.expires_at)
                and set(binding.contributors)=={(s.role,s.key) for s in terms.shares}
                and valid_signature(terms.service_auditor,self.message("service"),self.service_signature)
                and valid_signature(terms.buyer,self.message("delivery"),self.delivery_signature))


def control_message(terms,action):
    if type(terms) is not SuccessTerms or action not in ("cancel","dispute"):
        raise ValueError("Invalid synthetic control")
    return bytes.fromhex(commitment("synthetic-escrow-control-v1",[terms.digest,action]))
