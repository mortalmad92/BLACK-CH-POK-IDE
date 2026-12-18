# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-02/05 conservative fallback when task metadata is malformed.
"""Retention policy based on structured task facts, not user-text keywords."""
from __future__ import annotations

from enum import Enum


class Retention(str, Enum):
    MINIMAL = "minimal"
    SHALLOW = "shallow"
    MEDIUM = "medium"
    DEEP = "deep"


def retention(*, mode: str = "auto", intent: str = "", continuation: bool = False,
              steps_used: int = 0, has_files: bool = False,
              unfinished: bool = False, semantic_known: bool = False) -> Retention:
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
