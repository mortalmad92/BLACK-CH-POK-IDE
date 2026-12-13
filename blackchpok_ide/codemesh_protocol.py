# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-14 validate Merkle leaves and require nonempty bounded verification gate scope.
"""CodeMesh v1 review protocol: immutable scopes and signed remote evidence.

No live dispatch, filesystem apply, or wallet authority. A signature binds a
claim to a trusted key; it does not establish the truth of arbitrary tests.
Only locally approved verifier keys and immutable contracts may be supplied.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass
from hashlib import sha256
from functools import cached_property
import json
import re

from .compute_market import CAP_MICRO

MAX_PIECES = 2048
MAX_PATCH_BYTES = 262144
MAX_GATES = 32
ID = re.compile(r"[A-Za-z0-9_.-]{1,128}\Z")
HEX = re.compile(r"[0-9a-f]{64}\Z")
BASE_GATES = frozenset(("integrity", "scope", "functional", "security"))
GROUP_GATES = frozenset(("integration", "regression", "delivery"))
ROLES = frozenset(("planner", "coder", "reviewer", "verifier", "builder", "assembler"))


def identifier(value):
    if type(value) is not str or not ID.fullmatch(value):
        raise ValueError("Invalid identifier")
    return value


def digest_value(value):
    if type(value) is not str or not HEX.fullmatch(value):
        raise ValueError("Invalid SHA-256 digest")
    return value


def integer(value, minimum, maximum):
    if type(value) is not int or not minimum <= value <= maximum:
        raise ValueError("Invalid integer")
    return value


def canonical(value):
    return json.dumps(value, ensure_ascii=True, sort_keys=True,
                      separators=(",", ":"), allow_nan=False).encode("ascii")


def commitment(domain, value):
    return sha256(("blackchpok/codemesh/v1/" + domain + "\0").encode("ascii")
                  + canonical(value)).hexdigest()


def blob_digest(blob):
    if type(blob) is not bytes or not 1 <= len(blob) <= MAX_PATCH_BYTES:
        raise ValueError("Invalid bounded piece")
    return sha256(blob).hexdigest()


def identifiers(values, limit, *, allow_empty=False):
    if type(values) is not tuple or not (0 if allow_empty else 1) <= len(values) <= limit:
        raise ValueError("Invalid immutable identifier collection")
    for value in values:
        identifier(value)
    if len(set(values)) != len(values):
        raise ValueError("Duplicate identifier")
    return values


@dataclass(frozen=True)
class PieceSpec:
    piece_id: str
    spec_digest: str
    dependencies: tuple[str, ...]
    required_gates: tuple[str, ...]
    max_bytes: int = MAX_PATCH_BYTES

    def __post_init__(self):
        identifier(self.piece_id)
        digest_value(self.spec_digest)
        identifiers(self.dependencies, MAX_PIECES, allow_empty=True)
        identifiers(self.required_gates, MAX_GATES)
        if not BASE_GATES.issubset(self.required_gates):
            raise ValueError("Missing mandatory piece gates")
        integer(self.max_bytes, 1, MAX_PATCH_BYTES)


@dataclass(frozen=True)
class Manifest:
    network: str
    job_id: str
    base_digest: str
    contract_digest: str
    policy_digest: str
    pieces: tuple[PieceSpec, ...]
    group_gates: tuple[str, ...]
    cap_micro: int
    deadline: int
    attempts: int = 3
    parallel_limit: int = 4

    def __post_init__(self):
        identifier(self.network)
        identifier(self.job_id)
        for value in (self.base_digest, self.contract_digest, self.policy_digest):
            digest_value(value)
        integer(self.cap_micro, 0, CAP_MICRO)
        integer(self.deadline, 1, 2**63 - 1)
        integer(self.attempts, 1, 8)
        integer(self.parallel_limit, 1, 16)
        identifiers(self.group_gates, MAX_GATES)
        if not GROUP_GATES.issubset(self.group_gates):
            raise ValueError("Missing mandatory group gates")
        if type(self.pieces) is not tuple or not 1 <= len(self.pieces) <= MAX_PIECES:
            raise ValueError("Invalid piece count")
        if any(type(piece) is not PieceSpec for piece in self.pieces):
            raise ValueError("Invalid piece spec")
        if sum(len(piece.dependencies) for piece in self.pieces) > 8192:
            raise ValueError("Dependency graph exceeds edge budget")
        topological_order(self.pieces)

    @cached_property
    def digest(self):
        return commitment("manifest", asdict(self))


def topological_order(pieces):
    from collections import deque
    ids = {piece.piece_id for piece in pieces}
    if len(ids) != len(pieces):
        raise ValueError("Duplicate piece ID")
    incoming = {}
    outgoing = {key: [] for key in ids}
    for piece in pieces:
        if not set(piece.dependencies).issubset(ids):
            raise ValueError("Unknown dependency")
        incoming[piece.piece_id] = len(piece.dependencies)
        for dependency in piece.dependencies:
            outgoing[dependency].append(piece.piece_id)
    ready = deque(sorted(key for key, count in incoming.items() if count == 0))
    order = []
    while ready:
        key = ready.popleft()
        order.append(key)
        for child in sorted(outgoing[key]):
            incoming[child] -= 1
            if not incoming[child]:
                ready.append(child)
    if len(order) != len(ids):
        raise ValueError("Cyclic piece dependencies")
    return tuple(order)


def merkle_root(entries):
    """Commit to ordered logical IDs and exact piece/evidence digests."""
    if type(entries) not in (list,tuple) or not 1<=len(entries)<=MAX_PIECES:
        raise ValueError("Invalid entry count")
    seen = set()
    leaves = []
    normalized=[]
    for item in entries:
        if type(item) not in (list,tuple) or len(item)!=3:
            raise ValueError("Invalid Merkle leaf")
        key,content,evidence=item
        normalized.append((identifier(key),digest_value(content),digest_value(evidence)))
    for key, content, evidence in sorted(normalized):
        identifier(key)
        if key in seen:
            raise ValueError("Duplicate leaf")
        seen.add(key)
        leaves.append(bytes.fromhex(commitment("leaf", [key, digest_value(content),
                                                        digest_value(evidence)])))
    count = len(leaves)
    while len(leaves) > 1:
        if len(leaves) % 2:
            leaves.append(leaves[-1])
        leaves = [sha256(b"blackchpok/codemesh/v1/node\0" + leaves[i] + leaves[i+1]).digest()
                  for i in range(0, len(leaves), 2)]
    return commitment("root", [count, leaves[0].hex()])


@dataclass(frozen=True)
class Evidence:
    manifest_digest: str
    subject_id: str
    attempt_id: str
    artifact_digest: str
    input_digest: str
    environment_digest: str
    verifier_key: str
    outcomes: tuple[tuple[str, str], ...]
    expires_at: int
    signature: str

    def message(self):
        payload = asdict(self)
        del payload["signature"]
        return bytes.fromhex(commitment("evidence", payload))

    @property
    def digest(self):
        return commitment("signed-evidence", asdict(self))


def verify_evidence(evidence, *, manifest, subject, attempt, artifact,
                    inputs, required_gates, trusted_keys, excluded_keys, now):
    """Fail closed; trust roots come from local policy, never the remote envelope."""
    try:
        if type(evidence) is not Evidence or type(manifest) is not Manifest:
            return False
        if (evidence.manifest_digest != manifest.digest
                or evidence.subject_id != subject or evidence.attempt_id != attempt
                or evidence.artifact_digest != artifact or evidence.input_digest != inputs):
            return False
        for value in (artifact, inputs, evidence.environment_digest, evidence.verifier_key):
            digest_value(value)
        identifier(subject)
        identifier(attempt)
        integer(now, 0, 2**63 - 1)
        integer(evidence.expires_at, 1, manifest.deadline)
        if now >= evidence.expires_at or evidence.verifier_key not in trusted_keys:
            return False
        if evidence.verifier_key in excluded_keys:
            return False
        if type(evidence.outcomes) is not tuple or not 1 <= len(evidence.outcomes) <= MAX_GATES:
            return False
        outcomes = {}
        for item in evidence.outcomes:
            if type(item) is not tuple or len(item) != 2:
                return False
            gate, status = item
            identifier(gate)
            if gate in outcomes or status not in ("PASS", "FAIL", "UNKNOWN", "N/A"):
                return False
            outcomes[gate] = status
        if type(required_gates) not in (tuple,list,set,frozenset) or not 1<=len(required_gates)<=MAX_GATES:
            return False
        for gate in required_gates:
            identifier(gate)
        if any(outcomes.get(gate) != "PASS" for gate in required_gates):
            return False
        if any(value in ("FAIL", "UNKNOWN") for value in outcomes.values()):
            return False
        if (type(evidence.signature) is not str or len(evidence.signature) != 128
                or not re.fullmatch(r"[0-9a-f]{128}", evidence.signature)):
            return False
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(evidence.verifier_key)).verify(
            bytes.fromhex(evidence.signature), evidence.message())
        return True
    except Exception:
        return False


def execution_location(mode, role, *, local_authorized=False):
    """No implicit heavy local fallback for a network consumer."""
    if type(mode) is not str or type(role) is not str or mode not in ("local","hybrid","network") or role not in ROLES:
        raise ValueError("Unknown mode or role")
    if type(local_authorized) is not bool:
        raise ValueError("Invalid authorization")
    if mode == "local":
        return "local"
    if mode == "network":
        return "remote"
    return "local" if local_authorized else "remote"


def payment_preview(manifest, *, accepted, agreed_micro):
    """Display-only quote; NEVER permission to spend or issue tokens."""
    if type(manifest) is not Manifest or type(accepted) is not bool:
        raise ValueError("Invalid preview")
    integer(agreed_micro, 0, manifest.cap_micro)
    amount = agreed_micro if accepted else 0
    return {"estimated_accepted_micro": amount,
            "estimated_release_micro": manifest.cap_micro - amount,
            "spend_authorized": False, "activation_authorized": False}
