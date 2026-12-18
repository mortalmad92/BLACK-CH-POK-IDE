# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-11/14 reject portable reserved aliases and NUL-bearing text during assembly.
"""Deterministic scoped byte-edit assembly for a single immutable file snapshot.

Transport chunks and semantic pieces are separate: this module only combines
non-overlapping edits of the SAME base file. Cross-file semantic verification
and safe filesystem apply remain separate gates. It never executes or writes
candidate code. Run remotely for large inputs in Network Only.
"""
from __future__ import annotations

from dataclasses import dataclass
from hashlib import sha256
import re
from pathlib import PurePosixPath

from .codemesh_protocol import MAX_PATCH_BYTES, digest_value, identifier, integer

MAX_FILE_BYTES = 8 * 1024 * 1024
MAX_EDITS = 256
_COMPONENT = re.compile(r"[A-Za-z0-9_. -]{1,255}\Z")
_DEVICE = re.compile(r"(?:CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(?:\..*)?\Z", re.I)


def safe_relative_path(value):
    """Conservative portable textual path policy, NOT a filesystem sandbox."""
    if type(value) is not str or not 1 <= len(value) <= 1024:
        raise ValueError("Invalid path length")
    components = value.split("/")
    for component in components:
        if (not _COMPONENT.fullmatch(component) or component in (".", "..")
                or component.endswith((" ", ".")) or _DEVICE.fullmatch(component)
                or _DEVICE.fullmatch(component.split(".",1)[0].rstrip(" "))
                or component.casefold() in (".git", ".env", ".ssh")):
            raise ValueError("Unsafe or unsupported path")
    if PurePosixPath(value).is_absolute():
        raise ValueError("Absolute path")
    return value


@dataclass(frozen=True)
class ByteEdit:
    piece_id: str
    path: str
    base_digest: str
    start: int
    end: int
    preimage_digest: str
    replacement: bytes

    def __post_init__(self):
        identifier(self.piece_id)
        safe_relative_path(self.path)
        digest_value(self.base_digest)
        digest_value(self.preimage_digest)
        integer(self.start, 0, MAX_FILE_BYTES)
        integer(self.end, self.start, MAX_FILE_BYTES)
        if type(self.replacement) is not bytes or len(self.replacement) > MAX_PATCH_BYTES:
            raise ValueError("Oversized replacement")
        if self.start == self.end and not self.replacement:
            raise ValueError("Empty edit")


def assemble_file(path, base, edits, *, allowed_pieces):
    """Reject stale bases, wrong preimages, scope violations and overlaps.

    The allowed piece IDs must come from the trusted manifest's file/symbol
    scope adapter, not the remote worker. Caller must also enforce path
    aliasing/symlink/reparse rules, actual byte ranges and semantic contracts.
    This helper is not an authorization or a final PoQ verdict.
    """
    safe_relative_path(path)
    if type(base) is not bytes or len(base) > MAX_FILE_BYTES:
        raise ValueError("Invalid bounded base file")
    if type(edits) not in (tuple, list) or not 1 <= len(edits) <= MAX_EDITS:
        raise ValueError("Invalid edit count")
    allowed = frozenset(identifier(piece) for piece in allowed_pieces)
    base_hash = sha256(base).hexdigest()
    base.decode("utf-8", errors="strict")
    if b"\0" in base:
        raise ValueError("Binary base is not a text snapshot")
    for edit in edits:
        if (type(edit) is not ByteEdit or edit.piece_id not in allowed
                or edit.path != path or edit.base_digest != base_hash
                or edit.end > len(base)):
            raise ValueError("Stale or out-of-scope edit")
        if sha256(base[edit.start:edit.end]).hexdigest() != edit.preimage_digest:
            raise ValueError("Wrong preimage")
        if base[edit.start:edit.end] == edit.replacement:
            raise ValueError("No-op edit")
        edit.replacement.decode("utf-8", errors="strict")
        if b"\0" in edit.replacement:
            raise ValueError("Binary replacement is not a text edit")
        # UTF-8 continuation bytes cannot begin a valid semantic boundary.
        for offset in (edit.start, edit.end):
            if offset < len(base) and base[offset] & 0xC0 == 0x80:
                raise ValueError("Edit splits UTF-8 character")
    ordered = sorted(edits, key=lambda item: (item.start, item.end, item.piece_id))
    previous = None
    output_size = len(base)
    for edit in ordered:
        if previous is not None:
            if (edit.start < previous.end or edit.start == previous.start
                    or (edit.start == previous.end and
                        (edit.start == edit.end or previous.start == previous.end))):
                raise ValueError("Overlapping or ambiguous edits")
        output_size += len(edit.replacement) - (edit.end - edit.start)
        previous = edit
    if not 0 <= output_size <= MAX_FILE_BYTES:
        raise ValueError("Output exceeds file budget")
    chunks, cursor = [], 0
    for edit in ordered:
        chunks.extend((base[cursor:edit.start], edit.replacement))
        cursor = edit.end
    chunks.append(base[cursor:])
    result = b"".join(chunks)
    result.decode("utf-8", errors="strict")
    return result
