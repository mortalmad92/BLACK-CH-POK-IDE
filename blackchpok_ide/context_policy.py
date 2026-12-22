# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-02/05 conservative fallback when task metadata is malformed.
"""Retention policy based on structured task facts, not user-text keywords."""
from __future__ import annotations

from enum import Enum

from . import point_edit


class Retention(str, Enum):
    MINIMAL = "minimal"
    SHALLOW = "shallow"
    MEDIUM = "medium"
    DEEP = "deep"


def retention(*, mode: str = "auto", intent: str = "", continuation: bool = False,
              steps_used: int = 0, has_files: bool = False,
              unfinished: bool = False, semantic_known: bool = False) -> Retention:
    native = point_edit.local_retention
    if (native is not None and type(mode) is str and type(intent) is str
            and type(steps_used) is int and -(2**31) <= steps_used < 2**31
            and type(continuation) is type(unfinished) is type(has_files) is type(semantic_known) is bool):
        flags = continuation | unfinished << 1 | has_files << 2 | semantic_known << 3
        category = 2 if intent in {"create", "edit", "debug", "run", "test", "continue", "revise"} else 0
        level = native(1 if mode == "fresh" else 2 if mode == "full" else 0,
                       category, steps_used, flags)
        if level not in (1, 2, 3):
            raise RuntimeError("Invalid native context policy result")
        return (Retention.SHALLOW, Retention.MEDIUM, Retention.DEEP)[level-1]
    if mode == "fresh":
        return Retention.SHALLOW
    if mode == "full":
        return Retention.DEEP
    if type(steps_used) is not int or steps_used < 0:
        return Retention.DEEP
    if continuation or unfinished or steps_used >= 6:
        return Retention.DEEP
    if has_files or not semantic_known or not isinstance(intent, str):
        return Retention.MEDIUM
    if intent in {"create", "edit", "debug", "run", "test", "continue", "revise"}:
        return Retention.MEDIUM
    if intent in {"research", "inspect"}:
        return Retention.SHALLOW
    return Retention.SHALLOW
