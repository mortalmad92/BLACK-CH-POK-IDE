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
import re
import secrets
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


_REVISION_ROOT = "encrypted_key_revisions"


def has_encrypted_wallet_artifacts(directory: Path) -> bool:
    """Conservatively detect recovery evidence without reading key contents."""
    directory = Path(directory)
    for name in (_NAMES["wallet"], _REVISION_ROOT):
        path = directory / name
        if path.exists() or path.is_symlink():
            return True
    return False


def _revision_dirs(local_dir: Path, cloud_dir: Path, revision: str, *,
                   create: bool = False) -> tuple[Path, Path]:
    if not re.fullmatch(r"[0-9a-f]{32}", revision):
        raise ValueError("Invalid backup revision identifier.")
    local_dir, cloud_dir = Path(local_dir), Path(cloud_dir)
    if not local_dir.is_dir() or not cloud_dir.is_dir():
        raise ValueError("Vault directory unavailable.")
    if local_dir.resolve() == cloud_dir.resolve():
        raise ValueError("Independent vault directories required.")
    result = []
    for directory in (local_dir, cloud_dir):
        root = directory / _REVISION_ROOT
        dest = root / revision
        if root.is_symlink() or dest.is_symlink():
            raise ValueError("Symbolic-link revision paths are unsupported.")
        result.append(dest)
    if create:
        # Reserve new revision directories exclusively. A partial operation
        # does not remove previous snapshots or overwrite an existing revision.
        for dest in result:
            dest.parent.mkdir(mode=0o700, exist_ok=True)
            dest.mkdir(mode=0o700, exist_ok=False)
    return result[0], result[1]


def create_encrypted_revision(wallet_raw: bytes, recovery_passphrase: str,
                              local_dir: Path, cloud_dir: Path, *,
                              owner_raw: bytes | None = None) -> str:
    """Create a new immutable snapshot; never overwrite an older backup."""
    _validate(wallet_raw, "wallet")
    if owner_raw is not None:
        _validate(owner_raw, "owner")
    if not isinstance(recovery_passphrase, str) or len(recovery_passphrase) < 16:
        raise ValueError("Use a strong recovery passphrase of at least 16 characters.")
    revision = secrets.token_hex(16)
    local, cloud = _revision_dirs(local_dir, cloud_dir, revision, create=True)
    stage_encrypted_pair(wallet_raw, "wallet", recovery_passphrase, local, cloud)
    if owner_raw is not None:
        stage_encrypted_pair(owner_raw, "owner", recovery_passphrase, local, cloud)
    return revision


def recover_encrypted_revision(revision: str, kind: str, recovery_passphrase: str,
                               local_dir: Path, cloud_dir: Path) -> bytes:
    """Recover a specifically selected revision, never an inferred latest one."""
    local, cloud = _revision_dirs(local_dir, cloud_dir, revision)
    _role(kind)
    if not any((p / _NAMES[kind]).is_file() for p in (local, cloud)):
        raise FileNotFoundError("Requested revision key unavailable.")
    # Authenticate an existing copy before creating any missing directory.
    existing = [(p, _read(p / _NAMES[kind])) for p in (local, cloud)
                if (p / _NAMES[kind]).exists() or (p / _NAMES[kind]).is_symlink()]
    encrypted = existing[0][1]
    if any(not hmac.compare_digest(encrypted, other) for _, other in existing):
        raise ValueError("Encrypted copies conflict.")
    raw = open_key(encrypted, kind, recovery_passphrase)
    for dest in (local, cloud):
        dest.parent.mkdir(mode=0o700, exist_ok=True)
        dest.mkdir(mode=0o700, exist_ok=True)
    stage_encrypted_pair(raw, kind, recovery_passphrase, local, cloud)
    return raw
