# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-02 CHAIN-03 exact bounded backup reads and independent-copy recheck after publication and repair.
"""Encrypted, authenticated exact historical archives, separate from active state.

Uses the existing fixed Argon2id parameters and AES-256-GCM with a distinct
binary envelope. Only OWNER-signed historical review bundles are accepted.
No wallet keys are included. A ciphertext digest is a recovery identifier,
not independent evidence of freshness.
"""
from __future__ import annotations

import hashlib
import hmac
import os
from pathlib import Path
import re
import secrets
import stat
import tempfile

from . import ledger_review_bundle as bundle
from . import ledger_migration as migration
from . import swarm_mesh as mesh

MAGIC = b"BLACKCHPOK-HISTORY-BACKUP-V1\x00"
HEADER_SIZE = len(MAGIC) + 16 + 12
MAX_BYTES = HEADER_SIZE + bundle.MAX_BUNDLE_BYTES + 16
ROOT = "encrypted_history_backups"
HEX64 = re.compile(r"[0-9a-f]{64}")


def _phrase(passphrase: str) -> None:
    if not isinstance(passphrase, str) or not 16 <= len(passphrase) <= 1024:
        raise ValueError("Use a strong recovery passphrase of at least 16 characters.")


def seal(raw: bytes, receipt: dict, passphrase: str) -> bytes:
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM
    _phrase(passphrase)
    payload = bundle.encode_bundle(raw, receipt)
    salt, nonce = secrets.token_bytes(16), secrets.token_bytes(12)
    header = MAGIC + salt + nonce
    return header + AESGCM(mesh._vault_v2_key(passphrase, salt)).encrypt(nonce, payload, header)


def open_backup(encrypted: bytes, passphrase: str) -> tuple[bytes, dict]:
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM
    from cryptography.exceptions import InvalidTag
    _phrase(passphrase)
    if (type(encrypted) is not bytes or not HEADER_SIZE + 16 < len(encrypted) <= MAX_BYTES
            or not encrypted.startswith(MAGIC)):
        raise ValueError("Unsupported encrypted history backup.")
    salt = encrypted[len(MAGIC):len(MAGIC)+16]
    nonce = encrypted[len(MAGIC)+16:HEADER_SIZE]
    try:
        payload = AESGCM(mesh._vault_v2_key(passphrase, salt)).decrypt(
            nonce, encrypted[HEADER_SIZE:], encrypted[:HEADER_SIZE])
        return bundle.decode_bundle(payload)
    except (InvalidTag, ValueError, TypeError, OverflowError, RecursionError):
        raise ValueError("Encrypted history backup authentication failed.") from None


def _id(blob: bytes) -> str:
    return hashlib.sha256(blob).hexdigest()


def _paths(local: Path, cloud: Path | None, backup_id: str, *, create: bool = False,
           local_only: bool = False):
    if not isinstance(backup_id, str) or not HEX64.fullmatch(backup_id):
        raise ValueError("Invalid backup identifier.")
    if local_only is True:
        if cloud is not None or create:
            raise PermissionError("Local-only history verification cannot publish copies.")
        directories = (Path(local),)
    else:
        if cloud is None:
            raise PermissionError("Independent backup directories required.")
        directories = (Path(local), Path(cloud))
    if any(not p.is_dir() or p.is_symlink() for p in directories):
        raise ValueError("Independent backup directories required.")
    if len(directories) == 2 and directories[0].resolve() == directories[1].resolve():
        raise ValueError("Independent backup directories required.")
    if any(getattr(p.lstat(),"st_file_attributes",0)&0x400 for p in directories):
        raise ValueError("Reparse-point backup directory refused.")
    roots = tuple(p / ROOT for p in directories)
    for root in roots:
        if root.is_symlink():
            raise ValueError("Symbolic-link backup root refused.")
        if create:
            root.mkdir(mode=0o700, exist_ok=True)
        if root.exists() and (not root.is_dir() or getattr(root.lstat(),"st_file_attributes",0)&0x400):
            raise ValueError("Invalid backup root.")
    if len(roots) == 2 and roots[0].resolve() == roots[1].resolve():
        raise ValueError("Independent backup roots required.")
    paths = tuple(root / (backup_id + ".chpok-history.enc") for root in roots)
    if any(path.is_symlink() for path in paths):
        raise ValueError("Symbolic-link backup copy refused.")
    if len(paths) == 2 and all(path.exists() for path in paths) and os.path.samefile(*paths):
        raise ValueError("Backup copies must not reference the same file.")
    return paths


def _read(path: Path) -> bytes:
    path=Path(path)
    from .skill_security import read_bounded_bytes
    blob=read_bounded_bytes(path,path.parent,limit=MAX_BYTES)
    if not 0 < len(blob) <= MAX_BYTES:
        raise ValueError("Invalid backup size.")
    return blob


def verified_copy_count(local: Path, cloud: Path | None, backup_id: str) -> int:
    """Count readable exact ciphertext replicas, not remote durability or trust.

    Call only after authenticated archive recovery. A missing path is degraded;
    a present but unreadable, aliased or conflicting path is an error.
    """
    count = 0
    for path in _paths(local, cloud, backup_id, local_only=cloud is None):
        try:
            path.lstat()
        except FileNotFoundError:
            continue
        if not hmac.compare_digest(_id(_read(path)), backup_id):
            raise PermissionError("Backup differs from trusted identifier.")
        count += 1
    return count


def _publish(path: Path, blob: bytes) -> None:
    # Exclusive creation works on virtual cloud drives lacking hard links.
    # A partial copy after a crash is a conflict, never silently overwritten.
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0)
    fd = os.open(path, flags, 0o600)
    with os.fdopen(fd, "wb") as stream:
        stream.write(blob)
        stream.flush()
        os.fsync(stream.fileno())
    if not hmac.compare_digest(_read(path), blob):
        raise OSError("Encrypted backup publication uncertain.")


def create_backup(raw: bytes, receipt: dict, passphrase: str,
                  local: Path, cloud: Path, *, consent: bool = False) -> str:
    if consent is not True:
        raise PermissionError("Explicit encrypted backup consent required.")
    blob = seal(raw, receipt, passphrase)
    if open_backup(blob, passphrase) != (raw, receipt):
        raise ValueError("Backup round-trip verification failed.")
    backup_id = _id(blob)
    paths = _paths(local, cloud, backup_id, create=True)
    for path in paths:
        _publish(path, blob)
    for path in _paths(local,cloud,backup_id):
        if not hmac.compare_digest(_read(path),blob):
            raise PermissionError("Backup copies changed during publication.")
    return backup_id


def recover_backup(backup_id: str, passphrase: str, local: Path, cloud: Path | None, *,
                   expected_receipt: dict, repair: bool = False) -> tuple[bytes, dict]:
    """An independently retained ID and receipt are mandatory; never pick latest.

    A missing cloud provider permits only read-only authentication of the local
    replica. It does not establish independent replication or authorize repair.
    """
    if cloud is None and repair is not False:
        raise PermissionError("Cloud provider required for backup repair.")
    paths = _paths(local, cloud, backup_id, local_only=cloud is None)
    copies = []
    for path in paths:
        try:
            path.lstat()
        except FileNotFoundError:
            continue
        blob = _read(path)
        if not hmac.compare_digest(_id(blob), backup_id):
            raise PermissionError("Backup differs from trusted identifier.")
        copies.append(blob)
    if not copies:
        raise FileNotFoundError("Both encrypted backup copies missing.")
    if any(not hmac.compare_digest(copies[0], c) for c in copies[1:]):
        raise PermissionError("Encrypted history backup copies conflict.")
    raw, receipt = open_backup(copies[0], passphrase)
    if receipt != expected_receipt:
        raise PermissionError("Backup differs from independently pinned historical review.")
    if repair is True:
        for path in _paths(local, cloud, backup_id, create=True):
            if not path.exists() and not path.is_symlink():
                _publish(path, copies[0])
            if not hmac.compare_digest(_read(path), copies[0]):
                raise PermissionError("Backup repair uncertain.")
    if repair is True:
        for path in _paths(local,cloud,backup_id):
            if not hmac.compare_digest(_read(path),copies[0]):
                raise PermissionError("Backup repair copies changed.")
    return raw, receipt


def export_live_backup(chain, passphrase: str, local: Path, cloud: Path, *,
                       consent: bool = False) -> str:
    """Copy the pinned historical archive, never keys or active ledger writes."""
    from . import device_key_store as device
    if (consent is not True or getattr(chain, "_isolated", False)
            or getattr(chain, "_force_non_owner", False)):
        raise PermissionError("Explicit historical backup consent required.")
    with chain._lock, mesh._KEY_SYNC_LOCK:
        raw = migration._live_archive(chain)
        wallet = chain._read_wallet_data()
        if wallet.get("address") != chain.address or wallet.get("secret") != chain._secret:
            raise PermissionError("Wallet identity mismatch.")
        receipt = device.require_review_receipt(chain.address, raw)
        result = create_backup(raw, receipt, passphrase, local, cloud, consent=True)
        if migration._live_archive(chain) != raw or device.require_review_receipt(chain.address, raw) != receipt:
            raise PermissionError("Live review changed while backing up.")
        return result


def extract_for_review(backup_id: str, passphrase: str, local: Path, cloud: Path,
                       destination: Path, *, expected_receipt: dict,
                       consent: bool = False) -> Path:
    """Recover into a distinct review file, never the active ledger filename."""
    if consent is not True:
        raise PermissionError("Explicit archive extraction consent required.")
    raw, _ = recover_backup(backup_id, passphrase, local, cloud, expected_receipt=expected_receipt)
    folder = Path(destination)
    if folder.is_symlink() or not folder.is_dir():
        raise ValueError("Review destination unavailable.")
    target = folder / "historical-review-only.json"
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode="wb", dir=folder,
                                         prefix=".history-extract-", delete=False) as stream:
            temporary = Path(stream.name)
            stream.write(raw)
            stream.flush()
            os.fsync(stream.fileno())
        os.link(temporary, target)
        temporary.unlink()
        temporary=None
        from .ledger_disk import read_bytes
        if read_bytes(target) != raw:
            raise OSError("Review extraction uncertain.")
        return target
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)
