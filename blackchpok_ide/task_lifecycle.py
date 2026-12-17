# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-02 reject malformed runtime evidence without turning interrupted observations into acceptance.
"""Language-independent turn states and conservative execution evidence."""
from __future__ import annotations

import json
import re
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


class Requirement(str, Enum):
    TOOL_RESULT = "tool_result"
    FILE_CHANGE = "file_change"
    COMMAND_SUCCESS = "command_success"
    ISOLATED_TEST_SUCCESS = "isolated_test_success"
    FILE_READBACK = "file_readback"


# Discovery/context tools do not themselves prove the requested work was done.
_SUPPORT_TOOLS = frozenset({"find_tools", "load_tools", "request_context"})
_BLOCKED_CODES = frozenset({"permission_denied"})


@dataclass(frozen=True)
class Evidence:
    successful: int = 0
    unresolved: int = 0
    blocked: int = 0
    changed_paths: tuple[str, ...] = ()
    successful_commands: int = 0
    readback_paths: tuple[str, ...] = ()
    commands_after_change: int = 0
    deleted_paths: tuple[str, ...] = ()
    restored_paths: tuple[str, ...] = ()
    successful_isolated_tests: int = 0
    isolated_tests_after_change: int = 0


def _verified_test_snapshot(details: dict) -> dict[str, str] | None:
    if (details.get("isolated") is not True or details.get("snapshot_current") is not True
            or type(details.get("exit_code")) is not int or details["exit_code"] != 0):
        return None
    snapshot = details.get("snapshot_sha256")
    test = details.get("test_file")
    if (type(snapshot) is not dict or not 1 <= len(snapshot) <= 32
            or type(test) is not str or test not in snapshot
            or not test.rsplit("/", 1)[-1].startswith("test_")):
        return None
    if any(type(path) is not str or not path.endswith(".py")
           or type(digest) is not str or re.fullmatch(r"[0-9a-f]{64}", digest) is None
           for path, digest in snapshot.items()):
        return None
    return snapshot


def collect(observations: Iterable[Any]) -> Evidence:
    """Summarize only runtime observations; never interpret generated prose."""
    pending = {}
    successful = 0
    commands = 0
    commands_after_change = 0
    isolated_tests = 0
    isolated_tests_after_change = 0
    paths = set()
    deleted_paths = set()
    restored_paths = set()
    revisions: dict[str, str] = {}
    readbacks: dict[str, str] = {}
    for index,item in enumerate(observations):
        if item is None or getattr(item,"duplicate",False) is True:
            continue
        name = str(getattr(item, "name", ""))
        arguments = getattr(item, "arguments", {})
        try:
            key = (name,json.dumps(arguments,sort_keys=True,ensure_ascii=False,
                                   default=str,allow_nan=False))
        except (TypeError,ValueError,RecursionError,OverflowError):
            pending[("malformed",index)]="invalid_observation"
            continue
        details = getattr(item, "details", None)
        if details is None:
            details={}
        if not isinstance(details,dict) or type(getattr(item,"ok",None)) is not bool:
            pending[("malformed",index)]="invalid_observation"
            continue
        effective = str(details.get("effective_tool") or name)
        path = details.get("changed_path")
        if details.get("change_verified") is False or details.get("changed") is False:
            path=None
        restored = (
            effective in {"write_file", "edit_file", "append_file", "delete_file"}
            and getattr(item, "ok", False)
            and details.get("operation_replayed") is True
            and details.get("operation_postcondition_verified") is True
            and details.get("operation_recorded_ok") is True
            and details.get("operation_recorded_changed") is True)
        if restored:
            path = details.get("file_path")
            if isinstance(path, str) and path:
                restored_paths.add(path)
        if isinstance(path, str) and path:
            paths.add(path)
            commands_after_change = 0
            isolated_tests_after_change = 0
            readbacks.pop(path, None)
            # Deletion or unknown revision cannot be read back as a file.
            revisions[path] = str(details.get("after_sha256") or "")
            deleted_paths.discard(path)
            # Exempt only a verified present-to-missing transition, never a
            # deletion request, tool success, or unavailable file observation.
            observed_deletion = (
                details.get("change_verified") is True and details.get("changed") is True
                and details.get("before_state") == "present")
            restored_deletion = (restored
                                 and details.get("operation_recorded_before_state") == "present")
            if ((observed_deletion or restored_deletion)
                    and details.get("after_state") == "missing"):
                deleted_paths.add(path)
                revisions[path] = ""
        elif (effective in {"write_file", "edit_file", "append_file", "delete_file"}
                and details.get("change_verified") is False):
            # An unavailable snapshot has no changed_path. It proves no new
            # change, but invalidates older certainty about this tracked file.
            uncertain_path = details.get("file_path")
            if isinstance(uncertain_path, str) and uncertain_path in paths:
                commands_after_change = 0
                isolated_tests_after_change = 0
                readbacks.pop(uncertain_path, None)
                deleted_paths.discard(uncertain_path)
                revisions[uncertain_path] = ""
        if getattr(item, "ok", False):
            pending.pop(key, None)
            if effective == "read_file":
                read_path = details.get("read_path")
                digest = details.get("read_sha256")
                if isinstance(read_path,str) and isinstance(digest,str) and digest and revisions.get(read_path)==digest:
                    readbacks[read_path] = digest
            if effective not in _SUPPORT_TOOLS:
                successful += 1
            if (effective in {"run_command", "terminal_run"}
                    and type(details.get("exit_code")) is int and details["exit_code"] == 0):
                commands += 1
                if paths:
                    commands_after_change += 1
            if (name == "isolated_python_tests" or
                    name == "run_tool" and effective == "isolated_python_tests"):
                snapshot = _verified_test_snapshot(details)
                if snapshot is not None:
                    isolated_tests += 1
                    if paths and all(revisions.get(path)
                                     and snapshot.get(path) == revisions[path]
                                     for path in paths):
                        isolated_tests_after_change += 1
        else:
            pending[key] = str(getattr(item, "code", ""))
    return Evidence(successful, len(pending),
                    sum(code in _BLOCKED_CODES for code in pending.values()),
                    tuple(sorted(paths)), commands, tuple(sorted(readbacks)),
                    commands_after_change, tuple(sorted(deleted_paths)),
                    tuple(sorted(restored_paths)), isolated_tests,
                    isolated_tests_after_change)


def missing_evidence(evidence: Evidence, requirements: Iterable[Requirement]) -> tuple[str, ...]:
    requirements = frozenset(requirements)
    # A combined change + command contract requires a fresh command after
    # the latest observed mutation. Standalone command requests are unchanged.
    command_count = (evidence.commands_after_change
                     if Requirement.FILE_CHANGE in requirements
                     else evidence.successful_commands)
    checks = {
        Requirement.TOOL_RESULT: evidence.successful > 0,
        Requirement.FILE_CHANGE: bool(evidence.changed_paths),
        Requirement.COMMAND_SUCCESS: command_count > 0,
        Requirement.ISOLATED_TEST_SUCCESS: (
            evidence.isolated_tests_after_change if Requirement.FILE_CHANGE in requirements
            else evidence.successful_isolated_tests) > 0,
        Requirement.FILE_READBACK: bool(evidence.changed_paths) and (
            set(evidence.changed_paths) - set(evidence.deleted_paths)
            <= set(evidence.readback_paths)),
    }
    return tuple(sorted({requirement.value for requirement in requirements
                         if not checks[requirement]}))


@dataclass(frozen=True)
class Outcome:
    status: Status
    reason: str
    evidence: Evidence
    model_steps: int
    missing_requirements: tuple[str, ...] = ()

    @property
    def ok(self) -> bool:
        return self.status in {Status.REPLIED, Status.RESULT_READY}

    def as_dict(self) -> dict[str, Any]:
        return {"status": self.status.value, "reason": self.reason,
                "model_steps": self.model_steps,
                "successful_tools": self.evidence.successful,
                "unresolved_calls": self.evidence.unresolved,
                "blocked_calls": self.evidence.blocked,
                "changed_paths": list(self.evidence.changed_paths),
                "successful_commands": self.evidence.successful_commands,
                "commands_after_change": self.evidence.commands_after_change,
                "successful_isolated_tests": self.evidence.successful_isolated_tests,
                "isolated_tests_after_change": self.evidence.isolated_tests_after_change,
                "readback_paths": list(self.evidence.readback_paths),
                "deleted_paths": list(self.evidence.deleted_paths),
                "restored_paths": list(self.evidence.restored_paths),
                "missing_requirements": list(self.missing_requirements)}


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
               needs_tools: bool = False, has_answer: bool = False,
               requirements: Iterable[Requirement] = ()) -> Outcome:
        if self.outcome is not None:
            return self.outcome
        self.phase = Phase.FINALIZING
        evidence = collect(observations)
        missing = missing_evidence(evidence, requirements)
        has_effects = bool(evidence.successful or evidence.changed_paths)
        if cancelled:
            status, reason = Status.CANCELLED, "cancel_requested"
        elif needs_input and not error:
            status, reason = Status.NEEDS_INPUT, "clarification_required"
        elif degraded:
            status, reason = Status.DEGRADED, "offline_fallback"
        elif evidence.blocked and not has_effects:
            status, reason = Status.BLOCKED, "permission_denied"
        elif error or not returned or evidence.unresolved:
            status = Status.PARTIAL if has_effects else Status.FAILED
            reason = "unresolved_tool_calls" if evidence.unresolved else "execution_incomplete"
        elif needs_tools and not evidence.successful:
            status, reason = Status.PARTIAL, "missing_execution_evidence"
        elif missing:
            status, reason = Status.PARTIAL, "missing_required_evidence"
        elif evidence.successful:
            status, reason = Status.RESULT_READY, "observed_tool_results"
        elif has_answer:
            status, reason = Status.REPLIED, "model_response"
        else:
            status, reason = Status.FAILED, "no_result"
        self.outcome = Outcome(status, reason, evidence, self.model_steps, missing)
        self.phase = Phase.FINISHED
        return self.outcome
