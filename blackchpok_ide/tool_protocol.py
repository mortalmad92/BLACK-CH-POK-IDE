# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Preserve untrusted tool boundary in restored envelopes and respect plain-text clipping budget.
"""Structured tool observations for the model; human output remains separate."""
from __future__ import annotations

import json
from enum import Enum
from typing import Any


class Code(str, Enum):
    OK = "ok"
    INVALID_ARGUMENTS = "invalid_arguments"
    UNKNOWN_TOOL = "unknown_tool"
    PERMISSION_DENIED = "permission_denied"
    CANCELLED = "cancelled"
    TIMEOUT = "timeout"
    TRANSIENT = "transient"
    COMMAND_FAILED = "command_failed"
    VALIDATION_FAILED = "validation_failed"
    EXECUTION_FAILED = "execution_failed"
    INVALID_CALL_BATCH = "invalid_call_batch"


VERSION = "blackchpok.tool/v1"


def encode(payload: dict[str, Any], limit: int) -> str:
    """Clip output, preserving protocol and trust metadata.

    Limits smaller than the minimum valid envelope are best-effort: never
    emit invalid JSON or remove the untrusted-data marker to fit them.
    """
    data = dict(payload)
    body = str(data.get("output") or "")
    data["output"] = body
    data.setdefault("truncated", False)
    # No caller-supplied field may elevate tool output to trusted instructions.
    data["untrusted"] = True
    def dump():
        return json.dumps(data, ensure_ascii=False, separators=(",", ":"))
    result = dump()
    if len(result) <= limit:
        return result
    data["truncated"] = True
    data["output"] = ""
    if len(dump()) > limit:
        # Drop bulky optional metadata before trust or outcome information.
        original = data
        data = {key: original[key] for key in
                ("protocol", "ok", "code", "output", "truncated", "untrusted")
                if key in original}
        # Retain call identity and execution flags when the budget permits.
        for key in ("tool", "call_id", "cached", "retryable", "rejected", "attempts"):
            if key in original:
                data[key] = original[key]
                if len(dump()) > limit:
                    del data[key]
    low, high = 0, min(len(body), max(0, limit))
    while low < high:
        mid = (low + high + 1) // 2
        data["output"] = body[:mid]
        if len(dump()) <= limit:
            low = mid
        else:
            high = mid - 1
    data["output"] = body[:low]
    return dump()


def decode(body: str) -> dict[str, Any] | None:
    """Read our envelope, leaving legacy plain-text histories intact."""
    try:
        value = json.loads(body)
    except (ValueError, TypeError, RecursionError):
        return None
    if (isinstance(value, dict) and value.get("protocol") == VERSION
            and type(value.get("ok")) is bool and isinstance(value.get("output"), str)):
        value["untrusted"] = True
        return value
    return None


def clip(body: str, limit: int) -> str:
    payload = decode(body)
    if payload is not None:
        return encode(payload, limit)
    limit = max(0, limit)
    if len(body) <= limit:
        return body
    suffix = "\n… (truncated)"
    if limit <= len(suffix):
        return suffix[:limit]
    return body[:limit - len(suffix)] + suffix


def observation_payload(observation: Any) -> dict[str, Any]:
    code = getattr(observation, "code", "") or (
        Code.OK.value if observation.ok else Code.EXECUTION_FAILED.value)
    return {
        "protocol": VERSION,
        "ok": observation.ok,
        "code": code,
        "tool": observation.name,
        "call_id": observation.call_id,
        "attempts": observation.attempts,
        "cached": observation.duplicate,
        "retryable": bool(getattr(observation, "retryable", False)),
        "rejected": observation.rejected,
        "output": observation.output if observation.ok else (
            observation.error or observation.output),
        "untrusted": True,
        "truncated": False,
        "details": getattr(observation, "details", None) or {},
    }


def valid_call_batch(calls: Any) -> bool:
    """Reject ambiguous or missing call IDs before any execution or history write."""
    if not isinstance(calls, list):
        return False
    seen = set()
    for call in calls:
        if not isinstance(call, dict):
            return False
        token = call.get("id")
        function = call.get("function")
        if not isinstance(token, str) or not token.strip() or token in seen:
            return False
        if not isinstance(function, dict):
            return False
        name = function.get("name")
        if not isinstance(name, str) or not name.strip():
            return False
        seen.add(token)
    return True
