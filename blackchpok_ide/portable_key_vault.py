"""Portable encrypted key format and non-destructive encrypted-copy staging.

This module does not discover or migrate live keys automatically. The caller
supplies authorized key bytes and explicitly selected encrypted destinations.
No OS-specific credential store or network service is required.
"""
from __future__ import annotations

import base64
import hmac
import json
import os
from pathlib import Path

from . import swarm_mesh as mesh

_FORMAT = "blackchpok-key-v1"
_MAX_KEY_BYTES = 256 * 1024
_MAX_ENVELOPE_BYTES = 1024 * 1024
_NAMES = {"wallet": "chpok_wallet.key.enc", "owner": "owner_master.key.enc"}


def _role(kind: str) -> bool:
    if kind not in _NAMES:
        raise ValueError("Unknown key kind.")
    return kind == "owner"


def _validate(raw: bytes, kind: str) -> None:
    owner = _role(kind)
    if not isinstance(raw, bytes) or not 0 < len(raw) <= _MAX_KEY_BYTES:
        raise ValueError("Invalid key size.")
    try:
        mesh._validate_key_bytes(raw, owner)
    except Exception:
        raise ValueError("Key identity or format verification failed.") from None


def seal_key(raw: bytes, kind: str, recovery_passphrase: str) -> bytes:
    """Encrypt exact legacy bytes without altering identity or 2FA fields."""
    _validate(raw, kind)
    if not isinstance(recovery_passphrase, str) or len(recovery_passphrase) < 16:
        raise ValueError("Use a strong recovery passphrase of at least 16 characters.")
    payload = {"format": _FORMAT, "kind": kind,
               "key": base64.b64encode(raw).decode("ascii")}
    return mesh.encrypt_cloud_vault(payload, recovery_passphrase).encode("ascii")


def open_key(encrypted: bytes, kind: str, recovery_passphrase: str) -> bytes:
    """Authenticate and validate exact bytes in memory; never write plaintext."""
    _role(kind)
    try:
        if not isinstance(encrypted, bytes) or not 0 < len(encrypted) <= _MAX_ENVELOPE_BYTES:
            raise ValueError("Invalid encrypted key size.")
        encoded = encrypted.decode("ascii")
        envelope = json.loads(base64.b64decode(encoded, validate=True))
        if not isinstance(envelope, dict) or envelope.get("v") != 2:
            raise ValueError("Unsupported encrypted key version.")
        payload = mesh.decrypt_cloud_vault(encoded, recovery_passphrase)
        if (set(payload) != {"format", "kind", "key"}
                or payload["format"] != _FORMAT or payload["kind"] != kind):
            raise ValueError("Encrypted key type mismatch.")
        raw = base64.b64decode(payload["key"], validate=True)
        _validate(raw, kind)
        return raw
    except Exception:
        raise ValueError("Encrypted key verification failed.") from None


def _destination(directory: Path, kind: str) -> Path:
    _role(kind)
    directory = Path(directory)
    if not directory.is_dir():
        raise ValueError("Encrypted vault directory is unavailable.")
    target = directory / _NAMES[kind]
    if target.is_symlink():
        raise ValueError("Symbolic-link key destinations are not supported.")
    return target


def _read(path: Path) -> bytes:
    if not path.is_file() or path.is_symlink():
        raise ValueError("Invalid encrypted key file.")
    with path.open("rb") as stream:
        raw = stream.read(_MAX_ENVELOPE_BYTES + 1)
    if len(raw) > _MAX_ENVELOPE_BYTES:
        raise ValueError("Encrypted key file too large.")
    return raw


def _publish(path: Path, encrypted: bytes) -> None:
    # Exclusive creation prevents overwriting a concurrent or existing copy.
    # A crash may leave a partial encrypted file; it must fail validation on
    # the next attempt rather than silently replace an existing destination.
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0)
    fd = os.open(path, flags, 0o600)
    with os.fdopen(fd, "wb") as stream:
        stream.write(encrypted)
        stream.flush()
        os.fsync(stream.fileno())


def stage_encrypted_pair(raw: bytes, kind: str, recovery_passphrase: str,
                         local_dir: Path, cloud_dir: Path) -> str:
    """Stage or resume matching encrypted copies without touching legacy files.

    Existing ciphertext is authenticated and compared with the supplied
    identity before any write. Divergent copies are never overwritten.
    Both directories must already exist and be explicitly selected.
    """
    _validate(raw, kind)
    if not isinstance(recovery_passphrase, str) or len(recovery_passphrase) < 16:
        raise ValueError("Use a strong recovery passphrase of at least 16 characters.")
    local, cloud = _destination(local_dir, kind), _destination(cloud_dir, kind)
    if local.resolve() == cloud.resolve() or (
            local.exists() and cloud.exists() and os.path.samefile(local, cloud)):
        raise ValueError("Two independent vault paths are required.")
    copies = {}
    for path in (local, cloud):
        if path.exists():
            encrypted = _read(path)
            if not hmac.compare_digest(open_key(encrypted, kind, recovery_passphrase), raw):
                raise ValueError("Existing encrypted key conflicts with the supplied identity.")
            copies[path] = encrypted
    if len(copies) == 2 and not hmac.compare_digest(copies[local], copies[cloud]):
        raise ValueError("Encrypted copies conflict; manual recovery required.")
    encrypted = next(iter(copies.values())) if copies else seal_key(raw, kind, recovery_passphrase)
    # Prove that recovery is possible before creating the first copy.
    if not hmac.compare_digest(open_key(encrypted, kind, recovery_passphrase), raw):
        raise ValueError("Encrypted key round-trip verification failed.")
    for path in (local, cloud):
        if path not in copies:
            _publish(path, encrypted)
    for path in (local, cloud):
        if not hmac.compare_digest(_read(path), encrypted):
            raise ValueError("Encrypted copy verification failed.")
    return "SYNCED"


def recover_encrypted_pair(kind: str, recovery_passphrase: str,
                           local_dir: Path, cloud_dir: Path) -> bytes:
    """Recover exact key bytes in memory without a legacy plaintext source.

    Check both ciphertexts before returning anything; restore a missing copy
    using the authenticated envelope, never a new randomized encryption.
    This does not write plaintext or activate a wallet.
    """
    local, cloud = _destination(local_dir, kind), _destination(cloud_dir, kind)
    if local.resolve() == cloud.resolve() or (
            local.exists() and cloud.exists() and os.path.samefile(local, cloud)):
        raise ValueError("Two independent vault paths are required.")
    copies = {p: _read(p) for p in (local, cloud) if p.exists()}
    if not copies:
        raise FileNotFoundError("No encrypted key copy is available.")
    encrypted = next(iter(copies.values()))
    if any(not hmac.compare_digest(encrypted, other) for other in copies.values()):
        raise ValueError("Encrypted copies conflict; manual recovery required.")
    raw = open_key(encrypted, kind, recovery_passphrase)
    stage_encrypted_pair(raw, kind, recovery_passphrase, local_dir, cloud_dir)
    return raw
