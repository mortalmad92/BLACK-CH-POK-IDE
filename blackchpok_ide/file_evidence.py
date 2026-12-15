# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-02/08 verified native streaming hashes, reject linked evidence and pin workspace identity.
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


def _root_identity(root):
    info=root.lstat()
    if (not stat.S_ISDIR(info.st_mode) or getattr(info,"st_file_attributes",0)&0x400
            or not info.st_ino or root.resolve(strict=True)!=root):
        raise PermissionError("Workspace identity unavailable")
    return info.st_dev,info.st_ino


def _evidence_target(root,relative):
    from .skill_security import checked_skill_path
    if type(relative) is not str or not relative:
        raise ValueError("Invalid evidence path")
    raw=Path(relative)
    if ".." in raw.parts:
        raise PermissionError("Ambiguous evidence path")
    target=checked_skill_path(root/raw,root)
    rel=target.relative_to(root)
    if not rel.parts:
        raise PermissionError("Expected a file below the workspace")
    if os.name=="nt" and any(":" in part or part.endswith((".", " "))
                             or Path(part).is_reserved() for part in rel.parts):
        raise PermissionError("Unsupported Windows evidence path")
    return target


def _regular(info):
    return (stat.S_ISREG(info.st_mode) and info.st_nlink==1
            and bool(info.st_ino) and not getattr(info,"st_file_attributes",0)&0x400)


def snapshot(root: Path, relative: str, *, max_bytes: int | None = None) -> FileState:
    """Hash exact unaliased regular files, never resolve a child link as evidence."""
    try:
        if max_bytes is not None and (type(max_bytes) is not int or max_bytes<0):
            raise ValueError("Invalid evidence byte limit")
        root=Path(root).resolve(strict=True)
        identity=_root_identity(root)
        target=_evidence_target(root,relative)
        path=target.relative_to(root).as_posix()
        def recheck():
            if _root_identity(root)!=identity or _evidence_target(root,relative)!=target:
                raise PermissionError("Workspace or evidence path changed")
        try:
            before=target.lstat()
        except FileNotFoundError:
            recheck()
            try:
                target.lstat()
            except FileNotFoundError:
                return FileState(path,"missing")
            raise PermissionError("Missing evidence target changed")
        if not _regular(before) or (max_bytes is not None and before.st_size>max_bytes):
            return FileState(path,"unavailable")
        digest=hashlib.sha256()
        total=0
        if os.name=="nt":
            from .skill_security import verified_windows_reader
            with verified_windows_reader(target,root,limit=max_bytes) as (stream,size):
                for block in iter(lambda:stream.read(1024*1024),b""):
                    total+=len(block)
                    if total>size or (max_bytes is not None and total>max_bytes):
                        raise PermissionError("Evidence file changed")
                    digest.update(block)
                if total!=size:
                    raise PermissionError("Evidence file changed")
        else:
            def revision(info):
                return (info.st_dev,info.st_ino,info.st_mode,info.st_nlink,
                        info.st_size,info.st_mtime_ns,info.st_ctime_ns)
            flags=os.O_RDONLY|getattr(os,"O_NOFOLLOW",0)|getattr(os,"O_NONBLOCK",0)
            with os.fdopen(os.open(target,flags),"rb") as stream:
                opened=os.fstat(stream.fileno())
                if not _regular(opened) or revision(opened)!=revision(before):
                    raise PermissionError("Evidence file changed")
                for block in iter(lambda:stream.read(1024*1024),b""):
                    total+=len(block)
                    if total>opened.st_size or (max_bytes is not None and total>max_bytes):
                        raise PermissionError("Evidence file changed")
                    digest.update(block)
                finished=os.fstat(stream.fileno())
                if revision(finished)!=revision(opened) or total!=finished.st_size:
                    raise PermissionError("Evidence file changed")
            recheck()
            after=target.lstat()
            if not _regular(after) or revision(after)!=revision(finished):
                raise PermissionError("Evidence file changed")
        recheck()
        return FileState(path,"present",digest.hexdigest(),total)
    except (OSError,RuntimeError,ValueError,TypeError):
        return FileState(relative,"unavailable")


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
        root=Path(root).resolve(strict=True)
        identity=_root_identity(root)
        target=_evidence_target(root,relative)

        def read_exact(path: Path, expected: str) -> str | None:
            selected=_evidence_target(root,path.relative_to(root).as_posix())
            if selected!=path or _root_identity(root)!=identity:
                return None
            info=path.lstat()
            if not _regular(info) or info.st_size>MAX_DIFF_BYTES:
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
        if (old is None or new is None or old==new
                or _root_identity(root)!=identity or _evidence_target(root,relative)!=target):
            return None
        return old, new
    except (OSError, ValueError, RuntimeError, TypeError):
        return None
