# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-02/08 verified native Windows streaming file hashes and bounded exact diff reads.
"""Read-only evidence for explicit workspace file operations."""
from __future__ import annotations

import hashlib
import os
import stat
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class FileState:
    path: str
    state: str
    digest: str = ""
    size: int = 0


def snapshot(root: Path, relative: str, *, max_bytes: int | None = None) -> FileState:
    """Hash regular files within the workspace, never follow an external target."""
    try:
        root = Path(root).resolve()
        target = (root / relative).resolve()
        if not target.is_relative_to(root):
            return FileState(relative, "unavailable")
        path = target.relative_to(root).as_posix()
        if not target.exists():
            return FileState(path, "missing")
        if not target.is_file():
            return FileState(path, "unavailable")
        if os.name=="nt":
            from .skill_security import verified_windows_reader
            digest=hashlib.sha256()
            total=0
            with verified_windows_reader(target,root,limit=max_bytes) as (stream,size):
                for block in iter(lambda:stream.read(1024*1024),b""):
                    total+=len(block)
                    if total>size or (max_bytes is not None and total>max_bytes):
                        raise PermissionError("Evidence file changed")
                    digest.update(block)
                if total!=size:
                    raise PermissionError("Evidence file changed")
            return FileState(path,"present",digest.hexdigest(),total)
        def revision(info):
            return (info.st_dev, info.st_ino, info.st_size,
                    info.st_mtime_ns, info.st_ctime_ns)

        before = target.stat()
        if max_bytes is not None and before.st_size > max_bytes:
            return FileState(path, "unavailable")
        digest = hashlib.sha256()
        total = 0
        with target.open("rb") as stream:
            opened = os.fstat(stream.fileno())
            if not stat.S_ISREG(opened.st_mode) or revision(opened) != revision(before):
                return FileState(path, "unavailable")
            for block in iter(lambda: stream.read(1024 * 1024), b""):
                total += len(block)
                if max_bytes is not None and total > max_bytes:
                    return FileState(path, "unavailable")
                digest.update(block)
            finished = os.fstat(stream.fileno())
        after = target.stat()
        if (revision(before) != revision(finished) or revision(finished) != revision(after)
                or total != after.st_size):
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


MAX_DIFF_BYTES = 128 * 1024


def verified_diff(root: Path, relative: str, before_sha256: str,
                  after_sha256: str, *, created: bool = False) -> tuple[str, str] | None:
    """Read only the exact observed revision and its matching local backup.

    A stale/missing backup or changed target is not evidence for a diff.
    Do not search by filename, parse tool prose, or follow external paths.
    This is a bounded local preview, not a concurrent-adversary sandbox.
    """
    if not relative or not after_sha256 or (not created and not before_sha256):
        return None
    try:
        root = Path(root).resolve()
        target = (root / relative).resolve()
        if not target.is_relative_to(root):
            return None

        def read_exact(path: Path, expected: str) -> str | None:
            path = path.resolve()
            if not path.is_relative_to(root):
                return None
            info = path.stat()
            if not stat.S_ISREG(info.st_mode) or info.st_size > MAX_DIFF_BYTES:
                return None
            from .skill_security import read_bounded_bytes
            data=read_bounded_bytes(path,root,limit=MAX_DIFF_BYTES)
            if len(data) > MAX_DIFF_BYTES or hashlib.sha256(data).hexdigest() != expected:
                return None
            if b"\x00" in data:
                return None
            return data.decode("utf-8")

        new = read_exact(target, after_sha256)
        old = "" if created else read_exact(Path(str(target) + ".bak"), before_sha256)
        if old is None or new is None or old == new:
            return None
        return old, new
    except (OSError, ValueError, RuntimeError):
        return None
