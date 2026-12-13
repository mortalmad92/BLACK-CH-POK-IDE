"""Preflight for shell commands and detected development servers.

Inspect the actual command and selected local launch inputs without executing
them. This is not dependency scanning, a shell parser or OS containment.
"""
from __future__ import annotations

import json
import logging
from pathlib import Path

from . import endpoint_security, skill_security

LOG = logging.getLogger("blackchpok.guardian")


def record_block(surface: str, findings: tuple[str, ...]) -> None:
    # Call sites supply only fixed surface and rule identifiers, never input.
    LOG.warning("Guardian blocked surface=%s rules=%s", surface, ",".join(findings))


def text_findings(text: str) -> tuple[str, ...]:
    return skill_security.command_findings(text) or endpoint_security.scan_findings(text)


def _unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON key")
        result[key] = value
    return result


def npm_findings(root: Path) -> tuple[str, ...]:
    try:
        source = skill_security.read_bounded_text(root / "package.json", root)
        data = json.loads(source, object_pairs_hook=_unique_object)
        if not isinstance(data, dict):
            return ("npm-invalid-manifest",)
        scripts = data.get("scripts", {})
        if not isinstance(scripts, dict) or len(scripts) > 256:
            return ("npm-invalid-scripts",)
        # Scan all root scripts, including pre/post lifecycle hooks. npm may
        # execute them implicitly; do not trust the detected script name alone.
        for name, script in scripts.items():
            if not isinstance(script, str):
                return ("npm-invalid-script",)
            if text_findings(script):
                return ("npm-script-blocked",)
        from .guardian_npm import lock_findings
        return lock_findings(root, data)
    except (OSError, ValueError, UnicodeError, RuntimeError):
        return ("npm-manifest-unavailable",)
    return ()


def managed_findings(command: tuple[str, ...], root: Path, *, kind: str,
                     entry: str = "") -> tuple[str, ...]:
    findings = text_findings(" ".join(command))
    if findings:
        return findings
    if kind == "node":
        return npm_findings(root)
    if entry:
        try:
            source = skill_security.read_bounded_text(root / entry, root)
        except (OSError, ValueError, UnicodeError, RuntimeError):
            return ("launch-entry-unavailable",)
        if text_findings(source.removeprefix("\ufeff")):
            return ("launch-entry-blocked",)
    elif kind == "python":
        return ("launch-entry-unavailable",)
    return ()
