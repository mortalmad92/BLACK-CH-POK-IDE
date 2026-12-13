# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-04/07 bound peer allowlists and exclude malformed role/blob or lease metadata.
"""Bounded remote execution planning for Network Only (review-only).

Produces requests and routes, not sockets or subprocesses. Observations must
come from a future authenticated measurement layer; caller-supplied records
are not proof of operator independence or resource availability.
"""
from __future__ import annotations

from dataclasses import dataclass

from .codemesh_protocol import (
    ROLES, Manifest, commitment, digest_value, execution_location, identifier, integer,
)
from .compute_market import CAP_MICRO, EFFORT_LIMITS, preview_total

MAX_PEERS = 4096
MAX_CONTEXT_BYTES = 8 * 1024 * 1024


@dataclass(frozen=True)
class ExecutionPeer:
    key: str
    operator_id: str
    roles: tuple[str, ...]
    environment: str
    free_slots: int
    queue_ms: int
    transfer_ms: int
    execution_ms: int
    reliability_bp: int
    quality_bp: int
    max_input_bytes: int
    max_charge_micro: int

    def __post_init__(self):
        digest_value(self.key)
        identifier(self.operator_id)
        digest_value(self.environment)
        if (type(self.roles) is not tuple or not self.roles
                or len(self.roles) > len(ROLES)
                or any(type(role) is not str for role in self.roles)
                or not set(self.roles).issubset(ROLES)
                or len(set(self.roles)) != len(self.roles)):
            raise ValueError("Invalid roles")
        integer(self.free_slots, 0, 1024)
        for value in (self.queue_ms, self.transfer_ms, self.execution_ms):
            integer(value, 0, 86_400_000)
        integer(self.reliability_bp, 0, 10000)
        integer(self.quality_bp, 0, 10000)
        integer(self.max_input_bytes, 1, MAX_CONTEXT_BYTES)
        integer(self.max_charge_micro, 0, CAP_MICRO)


def select_peer(peers, *, role, environment, input_bytes, remaining_micro,
                excluded_operators=(), allowed_keys=(), min_quality_bp=8000,
                min_reliability_bp=9000):
    """Select one candidate for a single logical job; no redundant fan-out."""
    if type(role) is not str or role not in ROLES:
        raise ValueError("Unknown role")
    digest_value(environment)
    integer(input_bytes, 1, MAX_CONTEXT_BYTES)
    integer(remaining_micro, 0, CAP_MICRO)
    integer(min_quality_bp, 1, 10000)
    integer(min_reliability_bp, 1, 10000)
    if type(peers) not in (list, tuple) or len(peers) > MAX_PEERS:
        raise ValueError("Invalid peer observations")
    if (type(allowed_keys) not in (tuple,list,set,frozenset)
            or type(excluded_operators) not in (tuple,list,set,frozenset)
            or len(allowed_keys)>MAX_PEERS or len(excluded_operators)>MAX_PEERS):
        raise ValueError("Invalid bounded trust scope")
    allow = frozenset(digest_value(key) for key in allowed_keys)
    exclude = frozenset(identifier(key) for key in excluded_operators)
    seen, candidates = set(), []
    for peer in peers:
        if type(peer) is not ExecutionPeer or peer.key in seen:
            raise ValueError("Invalid or duplicate peer")
        seen.add(peer.key)
        if (peer.key not in allow or peer.operator_id in exclude
                or role not in peer.roles or peer.environment != environment
                or not peer.free_slots or peer.max_input_bytes < input_bytes
                or peer.max_charge_micro > remaining_micro
                or peer.quality_bp < min_quality_bp
                or peer.reliability_bp < min_reliability_bp):
            continue
        # Integer expected-time heuristic; requires calibration against real
        # accepted outcomes and is not a claim of statistical independence.
        latency = peer.queue_ms + peer.transfer_ms + peer.execution_ms
        confidence = peer.quality_bp * peer.reliability_bp
        expected = (latency * 100_000_000 + confidence - 1) // confidence
        candidates.append((expected, peer.max_charge_micro, peer.key, peer))
    return min(candidates, key=lambda item: item[:3])[-1] if candidates else None


@dataclass(frozen=True)
class RemoteRequest:
    manifest_digest: str
    piece_id: str
    attempt_id: str
    input_digest: str
    role: str
    peer_key: str
    environment: str
    blob_digests: tuple[str, ...]
    input_bytes: int
    charge_cap_micro: int
    deadline: int

    def __post_init__(self):
        for value in (self.manifest_digest, self.input_digest, self.peer_key,
                      self.environment):
            digest_value(value)
        identifier(self.piece_id)
        identifier(self.attempt_id)
        if type(self.role) is not str or self.role not in ROLES:
            raise ValueError("Unknown remote role")
        if (type(self.blob_digests) is not tuple or not 1 <= len(self.blob_digests) <= 256
                or any(type(value) is not str for value in self.blob_digests)
                or len(set(self.blob_digests)) != len(self.blob_digests)):
            raise ValueError("Invalid scoped blob references")
        for value in self.blob_digests:
            digest_value(value)
        integer(self.input_bytes, 1, MAX_CONTEXT_BYTES)
        integer(self.charge_cap_micro, 0, CAP_MICRO)
        integer(self.deadline, 1, 2**63 - 1)

    @property
    def digest(self):
        from dataclasses import asdict
        return commitment("remote-request", asdict(self))


def plan_request(manifest, lease, peer, *, role, blob_digests, input_bytes,
                 mode="network", now, remaining_micro):
    """Construct a bounded, immutable request; only for authorized blob scope.

    Live adapter must check owner authorization for the actual blobs, sign
    this request, verify a funded reservation, and enforce the byte limit
    while streaming. A plan itself never grants access or dispatch rights.
    """
    if type(manifest) is not Manifest or type(peer) is not ExecutionPeer:
        raise ValueError("Expected manifest and selected peer")
    integer(now, 0, 2**63 - 1)
    integer(remaining_micro, 0, manifest.cap_micro)
    integer(input_bytes,1,MAX_CONTEXT_BYTES)
    if not isinstance(lease,dict) or not {"manifest_digest","piece_id","expires_at","worker_key","attempt_id","input_digest"}.issubset(lease):
        raise ValueError("Invalid lease shape")
    integer(lease["expires_at"],1,manifest.deadline)
    if execution_location(mode, role) != "remote":
        raise ValueError("Not a remote execution route")
    if (lease["manifest_digest"] != manifest.digest
            or lease["piece_id"] not in {p.piece_id for p in manifest.pieces}
            or not now < lease["expires_at"] <= manifest.deadline
            or role != "coder" or lease["worker_key"] != peer.key
            or role not in peer.roles or not peer.free_slots
            or peer.max_charge_micro > remaining_micro
            or input_bytes > peer.max_input_bytes):
        raise ValueError("Lease, route or budget mismatch")
    return RemoteRequest(manifest.digest, lease["piece_id"], lease["attempt_id"],
                         lease["input_digest"], role, peer.key, peer.environment,
                         blob_digests, input_bytes, peer.max_charge_micro,
                         lease["expires_at"])


def dispatch_preview(charges, *, manifest, available_micro, effort="medium"):
    """Aggregate quote only; no actual reservations or live dispatch."""
    if type(manifest) is not Manifest or effort not in EFFORT_LIMITS:
        raise ValueError("Invalid dispatch policy")
    report = preview_total(charges, available_micro=available_micro,
                           user_limit_micro=manifest.cap_micro)
    report.update(parallel_limit=min(manifest.parallel_limit, EFFORT_LIMITS[effort]),
                  dispatch_authorized=False, activation_authorized=False)
    return report
