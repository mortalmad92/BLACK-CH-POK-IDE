"""Language-independent turn states and conservative execution evidence."""
from __future__ import annotations

import json
from dataclasses import dataclass
from enum import Enum
from typing import Any, Iterable


class Phase(str, Enum):
    PREPARING = "preparing"
    MODEL = "model"
    EXECUTING = "executing"
    VALIDATING = "validating"
    RECOVERING = "recovering"
    FINALIZING = "finalizing"
    FINISHED = "finished"


class Status(str, Enum):
    REPLIED = "replied"
    RESULT_READY = "result_ready"
    PARTIAL = "partial"
    BLOCKED = "blocked"
    NEEDS_INPUT = "needs_input"
    FAILED = "failed"
    CANCELLED = "cancelled"
    DEGRADED = "degraded"


# Discovery/context tools do not themselves prove the requested work was done.
_SUPPORT_TOOLS = frozenset({"find_tools", "load_tools", "request_context"})
_BLOCKED_CODES = frozenset({"permission_denied"})


@dataclass(frozen=True)
class Evidence:
    successful: int = 0
    unresolved: int = 0
    blocked: int = 0
    changed_paths: tuple[str, ...] = ()


def collect(observations: Iterable[Any]) -> Evidence:
    """Summarize only runtime observations; never interpret generated prose."""
    pending = {}
    successful = 0
    paths = set()
    for item in observations:
        if item is None or getattr(item, "duplicate", False):
            continue
        name = str(getattr(item, "name", ""))
        arguments = getattr(item, "arguments", {})
        key = (name, json.dumps(arguments, sort_keys=True, ensure_ascii=False,
                                default=str))
        if getattr(item, "ok", False):
            pending.pop(key, None)
            if name not in _SUPPORT_TOOLS:
                successful += 1
            path = (getattr(item, "details", None) or {}).get("changed_path")
            if isinstance(path, str) and path:
                paths.add(path)
        else:
            pending[key] = str(getattr(item, "code", ""))
    return Evidence(successful, len(pending),
                    sum(code in _BLOCKED_CODES for code in pending.values()),
                    tuple(sorted(paths)))


@dataclass(frozen=True)
class Outcome:
    status: Status
    reason: str
    evidence: Evidence
    model_steps: int

    @property
    def ok(self) -> bool:
        return self.status in {Status.REPLIED, Status.RESULT_READY}

    def as_dict(self) -> dict[str, Any]:
        return {"status": self.status.value, "reason": self.reason,
                "model_steps": self.model_steps,
                "successful_tools": self.evidence.successful,
                "unresolved_calls": self.evidence.unresolved,
                "blocked_calls": self.evidence.blocked,
                "changed_paths": list(self.evidence.changed_paths)}


_ALLOWED = {
    Phase.PREPARING: {Phase.MODEL, Phase.EXECUTING, Phase.RECOVERING},
    Phase.MODEL: {Phase.EXECUTING, Phase.VALIDATING, Phase.RECOVERING},
    Phase.EXECUTING: {Phase.MODEL, Phase.VALIDATING, Phase.RECOVERING},
    Phase.VALIDATING: {Phase.MODEL, Phase.EXECUTING, Phase.RECOVERING},
    Phase.RECOVERING: {Phase.MODEL, Phase.EXECUTING, Phase.VALIDATING},
}


class TurnLifecycle:
    def __init__(self) -> None:
        self.phase = Phase.PREPARING
        self.model_steps = 0
        self.outcome: Outcome | None = None

    def advance(self, phase: Phase) -> None:
        if self.phase == phase and self.phase != Phase.FINISHED:
            return
        if phase not in _ALLOWED.get(self.phase, set()):
            raise ValueError(f"Invalid transition: {self.phase.value} -> {phase.value}")
        self.phase = phase

    def model_request(self) -> None:
        self.advance(Phase.MODEL)
        self.model_steps += 1

    def finish(self, observations: Iterable[Any], *, returned: bool,
               cancelled: bool = False, error: bool = False,
               degraded: bool = False, needs_input: bool = False,
               needs_tools: bool = False, has_answer: bool = False) -> Outcome:
        if self.outcome is not None:
            return self.outcome
        self.phase = Phase.FINALIZING
        evidence = collect(observations)
        if cancelled:
            status, reason = Status.CANCELLED, "cancel_requested"
        elif needs_input and not error:
            status, reason = Status.NEEDS_INPUT, "clarification_required"
        elif degraded:
            status, reason = Status.DEGRADED, "offline_fallback"
        elif evidence.blocked and not evidence.successful:
            status, reason = Status.BLOCKED, "permission_denied"
        elif error or not returned or evidence.unresolved:
            status = Status.PARTIAL if evidence.successful else Status.FAILED
            reason = "unresolved_tool_calls" if evidence.unresolved else "execution_incomplete"
        elif needs_tools and not evidence.successful:
            status, reason = Status.PARTIAL, "missing_execution_evidence"
        elif evidence.successful:
            status, reason = Status.RESULT_READY, "observed_tool_results"
        elif has_answer:
            status, reason = Status.REPLIED, "model_response"
        else:
            status, reason = Status.FAILED, "no_result"
        self.outcome = Outcome(status, reason, evidence, self.model_steps)
        self.phase = Phase.FINISHED
        return self.outcome
