# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: SEC-01/02 preserve encrypted reader error contract for unavailable copies without plaintext fallback.
# Remaining: full portable vault publication, revision selection and recovery audit; runtime checks pending.
"""Portable encrypted key format and non-destructive encrypted-copy staging.

This module does not discover or migrate live keys automatically. The caller
supplies authorized key bytes and explicitly selected encrypted destinations.
No OS-specific credential store or network service is required.
"""
from __future__ import annotations

import base64
import hashlib
import hmac
import json
import os
import re
import secrets
import stat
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
    if (not directory.is_dir() or directory.is_symlink()
            or getattr(directory.lstat(),"st_file_attributes",0)&0x400):
        raise ValueError("Encrypted vault directory is unavailable.")
    target = directory / _NAMES[kind]
    if target.is_symlink():
        raise ValueError("Symbolic-link key destinations are not supported.")
    return target


def _read(path: Path) -> bytes:
    path=Path(path)
    from .skill_security import read_bounded_bytes
    try:
        raw=read_bounded_bytes(path,path.parent,limit=_MAX_ENVELOPE_BYTES)
    except FileNotFoundError as exc:
        raise ValueError("Encrypted key copy unavailable.") from exc
    if not raw or len(raw)>_MAX_ENVELOPE_BYTES:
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
                   create: bool = False, owner: bool = False) -> tuple[Path, Path]:
    if not re.fullmatch(r"[0-9a-f]{32}", revision):
        raise ValueError("Invalid backup revision identifier.")
    local_dir, cloud_dir = Path(local_dir), Path(cloud_dir)
    if (not local_dir.is_dir() or not cloud_dir.is_dir()
            or any(p.is_symlink() or getattr(p.lstat(),"st_file_attributes",0)&0x400
                   for p in (local_dir,cloud_dir))):
        raise ValueError("Vault directory unavailable.")
    if local_dir.resolve() == cloud_dir.resolve():
        raise ValueError("Independent vault directories required.")
    result = []
    for directory in (local_dir, cloud_dir):
        root = directory / ("encrypted_owner_revisions" if owner else _REVISION_ROOT)
        dest = root / revision
        if any(p.is_symlink() or (p.exists() and getattr(p.lstat(),"st_file_attributes",0)&0x400)
               for p in (root,dest)):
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
    roles = ("wallet", "owner") if owner_raw is not None else ("wallet",)
    digests = {kind: hashlib.sha256(_read(local / _NAMES[kind])).hexdigest()
               for kind in roles}
    manifest = mesh.encrypt_cloud_vault(
        {"format": "blackchpok-revision-v1", "revision": revision, "keys": digests},
        recovery_passphrase).encode("ascii")
    # Publish the authenticated completion record only after all keys exist.
    for directory in (local, cloud):
        _publish(directory / _MANIFEST, manifest)
    _verified_revision(local, cloud, revision, recovery_passphrase)
    return revision


_MANIFEST = "revision.manifest.enc"


def _matching_copy(local: Path, cloud: Path, filename: str) -> bytes:
    targets=(local/filename,cloud/filename)
    if all(p.exists() for p in targets) and os.path.samefile(*targets):
        raise ValueError("Revision copies share one file identity.")
    copies = [_read(p / filename) for p in (local, cloud)
              if (p / filename).exists() or (p / filename).is_symlink()]
    if not copies:
        raise FileNotFoundError("Required revision file unavailable.")
    if any(not hmac.compare_digest(copies[0], item) for item in copies[1:]):
        raise ValueError("Encrypted revision copies conflict.")
    return copies[0]


def _verified_revision(local: Path, cloud: Path, revision: str, passphrase: str,
                       expected_manifest_sha256: str | None = None
                       ) -> tuple[bytes, dict[str, bytes], dict[str, bytes]]:
    manifest = _matching_copy(local, cloud, _MANIFEST)
    digest = hashlib.sha256(manifest).hexdigest()
    if expected_manifest_sha256 is not None:
        if (not re.fullmatch(r"[0-9a-f]{64}", expected_manifest_sha256)
                or not hmac.compare_digest(digest, expected_manifest_sha256)):
            raise ValueError("Revision does not match trusted recovery checkpoint.")
    try:
        encoded = manifest.decode("ascii")
        envelope = json.loads(base64.b64decode(encoded, validate=True))
        if envelope.get("v") != 2:
            raise ValueError("Unsupported manifest encryption.")
        data = mesh.decrypt_cloud_vault(encoded, passphrase)
        if (set(data) != {"format", "revision", "keys"}
                or data["format"] != "blackchpok-revision-v1"
                or data["revision"] != revision
                or not isinstance(data["keys"], dict)
                or set(data["keys"]) not in ({"wallet"}, {"wallet", "owner"})):
            raise ValueError("Invalid manifest.")
    except Exception:
        raise ValueError("Revision manifest authentication failed.") from None
    encrypted, plaintext = {}, {}
    for kind, filename in _NAMES.items():
        if kind not in data["keys"]:
            if any((p / filename).exists() or (p / filename).is_symlink()
                   for p in (local, cloud)):
                raise ValueError("Unexpected key in encrypted revision.")
            continue
        key = _matching_copy(local, cloud, filename)
        claimed = data["keys"][kind]
        if (not isinstance(claimed, str) or not re.fullmatch(r"[0-9a-f]{64}", claimed)
                or not hmac.compare_digest(hashlib.sha256(key).hexdigest(), claimed)):
            raise ValueError("Encrypted key does not match revision manifest.")
        encrypted[filename] = key
        plaintext[kind] = open_key(key, kind, passphrase)
    return manifest, encrypted, plaintext


def verify_revision_checkpoint(revision: str, recovery_passphrase: str,
                               local_dir: Path, cloud_dir: Path) -> str:
    """Return a verified public ciphertext digest for independent safe storage.

    This is not a trusted freshness proof until retained outside the vault.
    """
    local, cloud = _revision_dirs(local_dir, cloud_dir, revision)
    manifest, _, _ = _verified_revision(local, cloud, revision, recovery_passphrase)
    return hashlib.sha256(manifest).hexdigest()


def recover_encrypted_revision(revision: str, kind: str, recovery_passphrase: str,
                               local_dir: Path, cloud_dir: Path, *,
                               expected_manifest_sha256: str | None = None,
                               allow_legacy: bool = False) -> bytes:
    """Recover an explicit authenticated revision, optionally pinned externally.

    Legacy snapshots lacking a manifest require explicit opt-in and cannot
    satisfy a trusted checkpoint. No automatic rollback or latest selection.
    """
    local, cloud = _revision_dirs(local_dir, cloud_dir, revision)
    _role(kind)
    if any((p / _MANIFEST).exists() or (p / _MANIFEST).is_symlink()
           for p in (local, cloud)):
        manifest, encrypted, plaintext = _verified_revision(
            local, cloud, revision, recovery_passphrase, expected_manifest_sha256)
        if kind not in plaintext:
            raise FileNotFoundError("Requested role not present in revision.")
        # Validate every declared key before restoring any missing file.
        for dest in (local, cloud):
            dest.parent.mkdir(mode=0o700, exist_ok=True)
            dest.mkdir(mode=0o700, exist_ok=True)
        for filename, blob in (*encrypted.items(), (_MANIFEST, manifest)):
            for dest in (local, cloud):
                path = dest / filename
                if not path.exists():
                    _publish(path, blob)
                if not hmac.compare_digest(_read(path), blob):
                    raise ValueError("Restored revision verification failed.")
        _verified_revision(local, cloud, revision, recovery_passphrase,
                           expected_manifest_sha256)
        return plaintext[kind]
    if not allow_legacy or expected_manifest_sha256 is not None:
        raise ValueError("Authenticated revision manifest missing; recovery refused.")
    return _recover_legacy_revision(local, cloud, kind, recovery_passphrase)


def _recover_legacy_revision(local: Path, cloud: Path, kind: str,
                             recovery_passphrase: str) -> bytes:
    """Compatibility path only; old snapshots have no revision binding."""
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


def _owner_revision_material(revision: str, owner_passphrase: str,
                             local: Path, cloud: Path, expected_digest: str | None = None
                             ) -> tuple[bytes, bytes, bytes]:
    manifest = _matching_copy(local, cloud, _MANIFEST)
    digest = hashlib.sha256(manifest).hexdigest()
    if expected_digest is not None and (
            not re.fullmatch(r"[0-9a-f]{64}", expected_digest)
            or not hmac.compare_digest(digest, expected_digest)):
        raise ValueError("Owner revision checkpoint mismatch.")
    try:
        encoded = manifest.decode("ascii")
        if json.loads(base64.b64decode(encoded, validate=True)).get("v") != 2:
            raise ValueError("Unsupported manifest format.")
        data = mesh.decrypt_cloud_vault(encoded, owner_passphrase)
        if (set(data) != {"format", "revision", "owner_public", "key_sha256"}
                or data["format"] != "blackchpok-owner-revision-v1"
                or data["revision"] != revision
                or data["owner_public"] != mesh.OWNER_PUBLIC_KEY_HEX):
            raise ValueError("Owner manifest identity mismatch.")
        if any((p / _NAMES["wallet"]).exists() or (p / _NAMES["wallet"]).is_symlink()
               for p in (local, cloud)):
            raise ValueError("Unexpected wallet data in owner revision.")
        encrypted = _matching_copy(local, cloud, _NAMES["owner"])
        if not hmac.compare_digest(hashlib.sha256(encrypted).hexdigest(), data["key_sha256"]):
            raise ValueError("Owner key digest mismatch.")
        raw = open_key(encrypted, "owner", owner_passphrase)
        return manifest, encrypted, raw
    except Exception:
        raise ValueError("Owner revision authentication failed.") from None


def create_owner_revision(owner_raw: bytes, owner_passphrase: str,
                          local_dir: Path, cloud_dir: Path, *,
                          wallet_passphrase: str) -> tuple[str, str]:
    """Stage OWNER-only data in a separate namespace with a distinct phrase."""
    _validate(owner_raw, "owner")
    if not isinstance(owner_passphrase, str) or len(owner_passphrase) < 16:
        raise ValueError("Use a strong independent owner recovery phrase.")
    if not isinstance(wallet_passphrase, str) or len(wallet_passphrase) < 16:
        raise ValueError("Wallet recovery phrase required for separation check.")
    if hmac.compare_digest(owner_passphrase.encode("utf-8"),
                           wallet_passphrase.encode("utf-8")):
        raise ValueError("Owner and wallet recovery phrases must differ.")
    revision = secrets.token_hex(16)
    local, cloud = _revision_dirs(local_dir, cloud_dir, revision, create=True, owner=True)
    stage_encrypted_pair(owner_raw, "owner", owner_passphrase, local, cloud)
    encrypted = _read(local / _NAMES["owner"])
    manifest = mesh.encrypt_cloud_vault({
        "format": "blackchpok-owner-revision-v1", "revision": revision,
        "owner_public": mesh.OWNER_PUBLIC_KEY_HEX,
        "key_sha256": hashlib.sha256(encrypted).hexdigest(),
    }, owner_passphrase).encode("ascii")
    for directory in (local, cloud):
        _publish(directory / _MANIFEST, manifest)
    verified, blob, raw = _owner_revision_material(revision, owner_passphrase, local, cloud)
    if not hmac.compare_digest(raw, owner_raw):
        raise ValueError("Owner revision verification failed.")
    for directory in (local, cloud):
        for filename, expected in ((_MANIFEST, verified), (_NAMES["owner"], blob)):
            if not hmac.compare_digest(_read(directory / filename), expected):
                raise ValueError("Owner revision copy verification failed.")
    return revision, hashlib.sha256(verified).hexdigest()


def recover_owner_revision(revision: str, owner_passphrase: str,
                           local_dir: Path, cloud_dir: Path, *,
                           expected_manifest_sha256: str) -> bytes:
    """Recover independently authenticated owner bytes with a trusted digest.

    The digest must be retained outside the synchronized vault. No wallet
    password, native wallet enrollment or legacy fallback is consulted.
    """
    if not isinstance(expected_manifest_sha256, str) or not re.fullmatch(
            r"[0-9a-f]{64}", expected_manifest_sha256):
        raise ValueError("Trusted owner checkpoint required.")
    local, cloud = _revision_dirs(local_dir, cloud_dir, revision, owner=True)
    manifest, encrypted, raw = _owner_revision_material(
        revision, owner_passphrase, local, cloud, expected_manifest_sha256)
    for directory in (local, cloud):
        directory.parent.mkdir(mode=0o700, exist_ok=True)
        directory.mkdir(mode=0o700, exist_ok=True)
        for filename, blob in ((_NAMES["owner"], encrypted), (_MANIFEST, manifest)):
            path = directory / filename
            if not path.exists():
                _publish(path, blob)
            if not hmac.compare_digest(_read(path), blob):
                raise ValueError("Owner revision restoration failed.")
    _owner_revision_material(revision, owner_passphrase, local, cloud, expected_manifest_sha256)
    return raw
