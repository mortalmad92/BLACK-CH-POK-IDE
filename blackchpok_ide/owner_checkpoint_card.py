# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01/02 bounded exact-file read, reject reparse and concurrently changed recovery inputs.
"""Portable, non-secret OWNER checkpoint cards and explicit recovery TXT import."""
from __future__ import annotations
import os
import re
import stat
from pathlib import Path
from . import recovery_phrase

HEADER = "BlackChpok OWNER checkpoint v1"


def validate_pair(revision: str, digest: str) -> tuple[str, str]:
    if type(revision) is not str or type(digest) is not str:
        raise ValueError("Invalid OWNER checkpoint.")
    revision, digest = revision.strip().lower(), digest.strip().lower()
    if not re.fullmatch(r"[0-9a-f]{32}", revision) or not re.fullmatch(r"[0-9a-f]{64}", digest):
        raise ValueError("Invalid OWNER checkpoint.")
    return revision, digest


def format_card(revision: str, digest: str) -> str:
    revision, digest = validate_pair(revision, digest)
    return f"{HEADER}\nRevision: {revision}\nSHA256: {digest}\n"


def _read_text(path: Path) -> str:
    path = Path(path)
    before = path.lstat()
    def valid(info):
        return (stat.S_ISREG(info.st_mode) and info.st_nlink == 1
                and not getattr(info, "st_file_attributes", 0) & 0x400)
    def revision(info):
        return (info.st_dev,info.st_ino,info.st_size,info.st_mtime_ns,info.st_ctime_ns)
    if not valid(before) or not 0 < before.st_size <= 8192:
        raise ValueError("Expected a bounded regular file.")
    flags = (os.O_RDONLY | getattr(os, "O_BINARY", 0)
             | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0))
    with os.fdopen(os.open(path,flags),"rb") as stream:
        opened = os.fstat(stream.fileno())
        if not valid(opened) or revision(opened)!=revision(before):
            raise ValueError("File changed before read.")
        raw = stream.read(8193)
        after = os.fstat(stream.fileno())
    current = path.lstat()
    if not valid(current) or revision(current)!=revision(after) or revision(after)!=revision(opened):
        raise ValueError("File changed during read.")
    if len(raw) > 8192 or len(raw)!=after.st_size:
        raise ValueError("File too large.")
    return raw.decode("utf-8-sig")


def load_card(path: Path) -> tuple[str, str]:
    lines = _read_text(path).strip().splitlines()
    if (len(lines) != 3 or lines[0] != HEADER or not lines[1].startswith("Revision: ")
            or not lines[2].startswith("SHA256: ")):
        raise ValueError("Invalid checkpoint card.")
    return validate_pair(lines[1][10:], lines[2][8:])


def save_card(path: Path, revision: str, digest: str) -> None:
    data = format_card(revision, digest).encode("utf-8")
    path = Path(path)
    if path.suffix.lower() != ".txt":
        raise ValueError("Expected TXT destination.")
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0), 0o600)
    with os.fdopen(fd, "wb") as stream:
        stream.write(data)
        stream.flush()
        os.fsync(stream.fileno())


def load_recovery_phrase(path: Path, role: str) -> str:
    """Read exact generated role-specific words; never store or log them."""
    if role not in ("MEMBER", "OWNER", "HISTORY", "NEW_MEMBER"):
        raise ValueError("Unknown recovery role.")
    lines = _read_text(path).strip().splitlines()
    if lines[:3] != ["BlackChpok Recovery Phrase", f"Role: {role}", "Words: 24"]:
        raise ValueError("Expected a numbered recovery file for the selected role.")
    words = []
    for index, line in enumerate(lines[-24:], 1):
        match = re.fullmatch(rf"{index:02d}\. ([a-z]+)", line)
        if match is None:
            raise ValueError("Invalid recovery word order.")
        words.append(match[1])
    phrase = " ".join(words)
    recovery_phrase._words(phrase)
    # Verify BIP39 checksum, without deriving wallet keys.
    value = 0
    for word in words:
        value = (value << 11) | recovery_phrase.WORDS.index(word)
    if recovery_phrase.encode_entropy((value >> 8).to_bytes(32, "big")) != phrase:
        raise ValueError("Invalid recovery checksum.")
    return phrase


def load_owner_phrase(path: Path) -> str:
    return load_recovery_phrase(path, "OWNER")
