# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-02 use shared exact bounded reader for recovery cards and phrases.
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
    from .skill_security import read_bounded_bytes
    path=Path(path)
    try:
        raw=read_bounded_bytes(path,path.parent,limit=8192)
    except PermissionError as exc:
        raise ValueError("Expected a bounded regular file.") from exc
    if not raw:
        raise ValueError("Expected a bounded regular file.")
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


def load_recovery_phrase(path: Path, role: str, *, user_selected: bool = False) -> str:
    """Read exact generated role-specific words; never store or log them.

    Only a local explicit file picker may set user_selected. This does not
    authorize recovery, a checkpoint, account changes or payment.
    """
    if role not in ("MEMBER", "OWNER", "HISTORY", "NEW_MEMBER"):
        raise ValueError("Unknown recovery role.")
    if user_selected is True:
        from .skill_security import _read_selected_recovery_bytes
        try:
            text = _read_selected_recovery_bytes(Path(path)).decode("utf-8-sig")
        except PermissionError as exc:
            raise ValueError("Expected a bounded recovery TXT.") from exc
    else:
        text = _read_text(path)
    lines = text.replace("\r\n", "\n").rstrip("\n").split("\n")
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
    # Do not silently ignore extra lines, injected headers or alternate roles.
    if text.replace("\r\n", "\n").rstrip("\n") != recovery_phrase.numbered_text(phrase, role).rstrip("\n"):
        raise ValueError("Invalid recovery file format.")
    # Verify BIP39 checksum, without deriving wallet keys.
    value = 0
    for word in words:
        value = (value << 11) | recovery_phrase.WORDS.index(word)
    if recovery_phrase.encode_entropy((value >> 8).to_bytes(32, "big")) != phrase:
        raise ValueError("Invalid recovery checksum.")
    return phrase


def load_owner_phrase(path: Path, *, user_selected: bool = False) -> str:
    return load_recovery_phrase(path, "OWNER", user_selected=user_selected)
