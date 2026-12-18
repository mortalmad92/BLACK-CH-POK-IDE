# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-10/14/15 reject expired or clock-rollback verification and stop work beyond evidence lifetime.
"""Contract-bound verifier adapter for controlled testnet runners.

A registered check is trusted local code; never import or execute a command
supplied by a candidate. Functional/security/build/test gates need a real
isolated runner. This adapter does not manufacture missing PASS results.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass, replace
from time import time

from .codemesh_protocol import (Evidence, Manifest, MAX_GATES, blob_digest,
                                commitment, digest_value, identifier, integer)
from .codemesh_wire import public_key_hex
from .codemesh_sandbox import BackendReleaseUncertain


@dataclass(frozen=True)
class GateSpec:
    name: str
    implementation: str

    def __post_init__(self):
        identifier(self.name)
        digest_value(self.implementation)


@dataclass(frozen=True)
class VerificationPlan:
    subject: str
    environment: str
    gates: tuple[GateSpec, ...]

    def __post_init__(self):
        identifier(self.subject)
        digest_value(self.environment)
        if (type(self.gates) is not tuple or not 1<=len(self.gates)<=MAX_GATES
                or any(type(g) is not GateSpec for g in self.gates)
                or len({g.name for g in self.gates})!=len(self.gates)):
            raise ValueError("Invalid frozen verification plan")

    @property
    def digest(self):
        return commitment("verification-plan",asdict(self))


@dataclass(frozen=True)
class GateInput:
    manifest_digest: str
    subject: str
    attempt: str
    input_digest: str
    artifact_digest: str
    environment: str
    body: bytes
    verifier_key: str = ""
    worker_key: str = ""


@dataclass(frozen=True)
class GateVerdict:
    """Trusted checker result with a nonrenewable freshness bound."""
    status: str
    expires_at: int

    def __post_init__(self):
        if self.status not in ("PASS", "FAIL", "UNKNOWN"):
            raise ValueError("Invalid gate verdict")
        integer(self.expires_at,1,2**63-1)


def verify_piece(manifest, plan, *, attempt, inputs, body, worker_key,
                 signer, registry, stop=lambda:False, clock=time):
    """Run frozen checks in cheap-first order and sign exact gate outcomes.

    Registry maps locally approved implementation digests to callables
    (GateInput, stop) -> PASS/FAIL/UNKNOWN. Environment pinning, independent
    operator identity, actual sandbox and resource limits are enforced by
    the trusted remote runner outside this adapter. No missing gate passes.
    The v1 testnet manifest's piece spec_digest must equal plan.digest.
    """
    if type(manifest) is not Manifest or type(plan) is not VerificationPlan:
        raise ValueError("Expected frozen manifest and plan")
    identifier(attempt)
    digest_value(inputs)
    digest_value(worker_key)
    verifier = public_key_hex(signer)
    if verifier==worker_key:
        raise PermissionError("Worker cannot verify own piece")
    spec = next((p for p in manifest.pieces if p.piece_id==plan.subject),None)
    if (spec is None or spec.spec_digest!=plan.digest
            or {g.name for g in plan.gates}!=set(spec.required_gates)):
        raise PermissionError("Plan differs from contract")
    artifact = blob_digest(body)
    if len(body)>spec.max_bytes:
        raise ValueError("Piece exceeds declared size")
    now = integer(int(clock()),0,2**63-1)
    if now>=manifest.deadline or stop():
        return None
    subject = GateInput(manifest.digest,plan.subject,attempt,inputs,artifact,
                        plan.environment,body,verifier,worker_key)
    evidence_until = min(now+300,manifest.deadline)
    outcomes = []
    blocked = False
    last_observed = now
    for gate in plan.gates:
        gate_start = integer(int(clock()),0,2**63-1)
        if gate_start < last_observed:
            return None
        last_observed = gate_start
        if blocked or stop() or gate_start>=evidence_until:
            status = "UNKNOWN"
        else:
            check = registry.get(gate.implementation)
            if not callable(check):
                status = "UNKNOWN"
            else:
                try:
                    result = check(subject,stop)
                    checked_at = integer(int(clock()),0,2**63-1)
                    if checked_at < last_observed:
                        return None
                    last_observed = checked_at
                    if checked_at >= evidence_until:
                        return None
                    if type(result) is GateVerdict:
                        status = result.status if checked_at<result.expires_at else "UNKNOWN"
                        if status=="PASS":
                            evidence_until = min(evidence_until,result.expires_at)
                    else:
                        status = result
                    if type(status) is not str or status not in ("PASS","FAIL","UNKNOWN"):
                        status = "UNKNOWN"
                except BackendReleaseUncertain:
                    # Propagate uncertain teardown to the owner-first executor.
                    # An UNKNOWN verdict must not release a still-running slot.
                    raise
                except Exception:
                    status = "UNKNOWN"
        outcomes.append((gate.name,status))
        blocked = blocked or status!="PASS"
    now = integer(int(clock()),0,2**63-1)
    if stop() or now<last_observed or now>=evidence_until:
        return None
    evidence = Evidence(manifest.digest,plan.subject,attempt,artifact,
                        inputs,plan.environment,verifier,tuple(outcomes),
                        evidence_until,"")
    return replace(evidence,signature=signer.sign(evidence.message()).hex())


def python_syntax_only(subject, stop):
    """Optional syntax-only checker for complete Python source, not diffs.

    It is not a functional or security checker; use only under a frozen
    syntax gate in a remote resource-limited runner. Does not execute code.
    """
    if stop():
        return "UNKNOWN"
    try:
        source = subject.body.decode("utf-8",errors="strict")
        compile(source,"<candidate>","exec",dont_inherit=True)
    except (SyntaxError,UnicodeError,ValueError):
        return "FAIL"
    except (MemoryError,RecursionError):
        return "UNKNOWN"
    return "UNKNOWN" if stop() else "PASS"
