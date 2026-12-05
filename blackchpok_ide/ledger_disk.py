"""Bounded exact-byte ledger I/O, with optimistic conflict detection.

The process lease serializes cooperating writers. Digest checks also detect
unexpected edits since load, but are not atomic CAS against a hostile writer.
No recovery path silently chooses an older ledger.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import tempfile

from . import ledger_audit as audit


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
    path = Path(path)
    if path.is_symlink() or not path.is_file():
        raise OSError("Ledger file unavailable or unsupported.")
    with path.open("rb") as stream:
        raw = stream.read(audit.MAX_LEDGER_BYTES + 1)
    if not raw or len(raw) > audit.MAX_LEDGER_BYTES:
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
        if expected is None:
            # Exclusive first publication; never overwrite a competing genesis.
            os.link(temporary, path)
        else:
            temporary.replace(path)
    finally:
        if temporary is not None:
            # A cleanup failure cannot undo a completed publication.
            try:
                temporary.unlink(missing_ok=True)
            except OSError:
                pass
    return digest(raw)
