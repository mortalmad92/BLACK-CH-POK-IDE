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


VERSION = "blackchpok.tool/v1"


def encode(payload: dict[str, Any], limit: int) -> str:
    """Bound the data field without producing invalid or partial JSON."""
    data = dict(payload)
    body = str(data.get("output") or "")
    data["output"] = body
    data.setdefault("truncated", False)
    def dump():
        return json.dumps(data, ensure_ascii=False, separators=(",", ":"))
    result = dump()
    if len(result) <= limit:
        return result
    data["truncated"] = True
    data["output"] = ""
    if len(dump()) >= limit:
        # Keep protocol identity and outcome even if optional metadata is large.
        data = {key: data[key] for key in
                ("protocol", "ok", "code", "output", "truncated") if key in data}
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
    except (ValueError, TypeError):
        return None
    if (isinstance(value, dict) and value.get("protocol") == VERSION
            and type(value.get("ok")) is bool and isinstance(value.get("output"), str)):
        return value
    return None


def clip(body: str, limit: int) -> str:
    payload = decode(body)
    if payload is not None:
        return encode(payload, limit)
    return body if len(body) <= limit else body[:limit] + "\n… (truncated)"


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
