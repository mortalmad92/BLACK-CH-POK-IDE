# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Enforce bounded diff work for all supported line separator formats.
"""Bounded worker-side inspection of an exact recorded file revision.

No path discovery, execution, task acceptance or Tk calls belong here. The
host fences the returned snapshot to the chat and attempt before displaying it.
"""
from __future__ import annotations

from dataclasses import dataclass, replace
import difflib
import hashlib
from pathlib import Path
import stat

from . import file_evidence, project_results
from .project_results import FileArtifact

MAX_TEXT_BYTES = file_evidence.MAX_DIFF_BYTES
MAX_DIFF_LINES = 6000


@dataclass(frozen=True)
class FileInspection:
    artifact: FileArtifact
    action: str
    path: Path | None = None
    text: str = ""
    reason: str = ""


def inspect_file(workspace: Path, artifact: FileArtifact, action: str) -> FileInspection:
    """Read a current revision once in a worker, with bounded exact evidence."""
    if action not in {"open", "diff", "preview"}:
        return FileInspection(artifact, action, reason="action_unavailable")
    current = project_results.verify_artifact(workspace, artifact)
    if current.status != "current" or current.state != "present":
        return FileInspection(current, action, reason="action_unavailable")
    try:
        root = Path(workspace).resolve()
        target = (root / current.path).resolve()
        if not target.is_relative_to(root):
            return FileInspection(replace(current, status="unavailable"), action,
                                  reason="action_unavailable")
        if action == "preview":
            if target.suffix.lower() not in {".html", ".htm"}:
                return FileInspection(current, action, reason="web_preview_unavailable")
            return FileInspection(current, action, path=target)
        if action == "diff":
            pair = file_evidence.verified_diff(
                root, current.path, current.before_sha256, current.sha256,
                created=current.before_state == "missing")
            if pair is None:
                # The target can change after the initial check while a backup
                # is read. Preserve the distinction from a missing old revision.
                latest = project_results.verify_artifact(root, current)
                reason = "diff_unavailable" if latest.status == "current" else "action_unavailable"
                return FileInspection(latest, action, reason=reason)
            # splitlines also recognizes CR-only files and Unicode line
            # separators. Count the same lines that the diff will consume.
            before, after = pair
            old_lines = before.splitlines(keepends=True)
            new_lines = after.splitlines(keepends=True)
            if (len(old_lines) + len(new_lines) > MAX_DIFF_LINES
                    or len(old_lines) * len(new_lines) > 2_000_000):
                return FileInspection(current, action, reason="diff_unavailable")
            lines = difflib.unified_diff(old_lines, new_lines,
                                        fromfile=current.path + " (before)",
                                        tofile=current.path + " (after)", n=3)
            chunks: list[str] = []
            length = 0
            for line in lines:
                length += len(line.encode("utf-8"))
                if length > MAX_TEXT_BYTES:
                    return FileInspection(current, action, reason="diff_unavailable")
                chunks.append(line)
            return FileInspection(current, action, path=target, text="".join(chunks))
        info = target.stat()
        if not stat.S_ISREG(info.st_mode) or info.st_size > MAX_TEXT_BYTES:
            return FileInspection(current, action, reason="preview_unavailable")
        with target.open("rb") as stream:
            data = stream.read(MAX_TEXT_BYTES + 1)
        if len(data) > MAX_TEXT_BYTES or b"\0" in data:
            return FileInspection(current, action, reason="preview_unavailable")
        if hashlib.sha256(data).hexdigest() != current.sha256:
            return FileInspection(replace(current, status="stale"), action,
                                  reason="action_unavailable")
        return FileInspection(current, action, path=target, text=data.decode("utf-8"))
    except (OSError, ValueError, RuntimeError):
        return FileInspection(replace(current, status="unavailable"), action,
                              reason="preview_unavailable")
