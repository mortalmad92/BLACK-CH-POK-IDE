# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: CHAIN-03 SEC-02 native verified Windows ledger read, retain digest conflict and exclusive publication.
"""Bounded exact-byte ledger I/O, with optimistic conflict detection.

The process lease serializes cooperating writers. Digest checks also detect
unexpected edits since load, but are not atomic CAS against a hostile writer.
No recovery path silently chooses an older ledger.
"""
from __future__ import annotations

import hashlib
import json
import os
import stat
from pathlib import Path
import tempfile

from . import ledger_audit as audit
from . import durable_io


class PublicationUncertain(RuntimeError):
    """Rename succeeded but durability/readback was not confirmed."""


def _unique(pairs):
    result = {}
    for name, value in pairs:
        if name in result:
            raise ValueError("Duplicate ledger field.")
        result[name] = value
    return result


def _constant(_):
    raise ValueError("Invalid JSON constant.")


def read_bytes(path: Path) -> bytes:
    path=Path(path)
    if os.name=="nt":
        from .skill_security import read_bounded_bytes
        raw=read_bounded_bytes(path,path.parent,limit=audit.MAX_LEDGER_BYTES)
        if not raw:
            raise ValueError("Invalid ledger file size.")
        return raw
    before=path.lstat()
    if not stat.S_ISREG(before.st_mode) or getattr(before, "st_file_attributes", 0) & 0x400:
        raise OSError("Ledger file unavailable or unsupported.")
    if not 0 < before.st_size <= audit.MAX_LEDGER_BYTES:
        raise ValueError("Invalid ledger file size.")
    flags = (os.O_RDONLY | getattr(os, "O_BINARY", 0)
             | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0))
    def revision(info):
        return (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns)
    with os.fdopen(os.open(path, flags), "rb") as stream:
        opened = os.fstat(stream.fileno())
        if not stat.S_ISREG(opened.st_mode) or revision(opened) != revision(before):
            raise PermissionError("Ledger changed before read.")
        raw = stream.read(audit.MAX_LEDGER_BYTES + 1)
        after = os.fstat(stream.fileno())
    if revision(opened) != revision(after) or revision(after) != revision(path.lstat()):
        raise PermissionError("Ledger changed during read.")
    if not raw or len(raw) != after.st_size or len(raw) > audit.MAX_LEDGER_BYTES:
        raise ValueError("Invalid ledger file size.")
    return raw


def decode_rows(raw: bytes) -> list[dict]:
    if type(raw) is not bytes or not 0 < len(raw) <= audit.MAX_LEDGER_BYTES:
        raise ValueError("Invalid ledger file size.")
    rows = json.loads(raw, object_pairs_hook=_unique, parse_constant=_constant)
    if type(rows) is not list or not rows or not all(audit._valid_shape(r) for r in rows):
        raise ValueError("Invalid ledger block structure.")
    return rows


def digest(raw: bytes) -> str:
    return hashlib.sha256(raw).hexdigest()


def require_current(path: Path, expected: str | None) -> None:
    if expected is None:
        if path.exists() or path.is_symlink():
            raise PermissionError("Ledger already exists; refusing initialization.")
    elif digest(read_bytes(path)) != expected:
        raise PermissionError("Ledger changed on disk; restart and reconcile.")


def publish(path: Path, raw: bytes, expected: str | None) -> str:
    """Flush before publication; never replace a changed or missing history."""
    path = Path(path)
    decode_rows(raw)
    require_current(path, expected)
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode="wb", dir=path.parent,
                                         prefix=".chpok-ledger-", delete=False) as stream:
            temporary = Path(stream.name)
            stream.write(raw)
            stream.flush()
            os.fsync(stream.fileno())
        require_current(path, expected)
        durable_io.publish_staged(temporary,path,replace=expected is not None)
        try:
            durable_io.sync_directory(path.parent)
            if digest(read_bytes(path))!=digest(raw):
                raise PermissionError("Ledger publication readback mismatch")
        except Exception as exc:
            raise PublicationUncertain("Ledger publication requires reconciliation; do not retry") from exc
    finally:
        if temporary is not None:
            # A cleanup failure cannot undo a completed publication.
            try:
                temporary.unlink(missing_ok=True)
            except OSError:
                pass
    return digest(raw)
