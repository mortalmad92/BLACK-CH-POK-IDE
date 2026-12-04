"""Read-only evidence for explicit workspace file operations."""
from __future__ import annotations

import hashlib
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class FileState:
    path: str
    state: str
    digest: str = ""
    size: int = 0


def snapshot(root: Path, relative: str) -> FileState:
    """Hash regular files within the workspace, never follow an external target."""
    root = Path(root).resolve()
    try:
        target = (root / relative).resolve()
        if not target.is_relative_to(root):
            return FileState(relative, "unavailable")
        path = target.relative_to(root).as_posix()
        if not target.exists():
            return FileState(path, "missing")
        if not target.is_file():
            return FileState(path, "unavailable")
        before = target.stat()
        digest = hashlib.sha256()
        with target.open("rb") as stream:
            for block in iter(lambda: stream.read(1024 * 1024), b""):
                digest.update(block)
        after = target.stat()
        if (before.st_size, before.st_mtime_ns) != (after.st_size, after.st_mtime_ns):
            return FileState(path, "unavailable")
        return FileState(path, "present", digest.hexdigest(), after.st_size)
    except (OSError, RuntimeError, ValueError):
        return FileState(relative, "unavailable")


def describe_change(before: FileState, after: FileState) -> dict[str, object]:
    """Distinguish actual changes, no-ops, and unavailable evidence."""
    known = before.path == after.path and "unavailable" not in (before.state, after.state)
    changed = known and (before.state, before.digest) != (after.state, after.digest)
    result: dict[str, object] = {
        "file_path": after.path,
        "change_verified": known,
        "changed": changed,
        "before_state": before.state,
        "after_state": after.state,
    }
    if changed:
        result["changed_path"] = after.path
    if before.state == "present":
        result["before_sha256"] = before.digest
        result["before_size"] = before.size
    if after.state == "present":
        result["after_sha256"] = after.digest
        result["after_size"] = after.size
    return result
