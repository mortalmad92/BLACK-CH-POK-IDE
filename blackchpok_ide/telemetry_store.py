# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01 IDE-05: publish complete telemetry integrity key without overwriting; deny reparse points.
"""Independent local TPS integrity-key lifecycle, not a wallet credential.

Never use chain paths, cloud vaults, native wallet enrollment or real rewards.
The telemetry record is not encrypted or rollback-proof; same-user processes
can change it. POSIX key files must be private; Windows uses existing DPAPI
with UI forbidden. Unavailable storage leaves explicitly logged memory-only
telemetry. This module does not access the filesystem at import.
"""
from __future__ import annotations

from contextlib import ExitStack, contextmanager
import logging
import os
from pathlib import Path
import secrets
import stat
import tempfile

from .wallet_process_lock import WalletProcessLockError, wallet_process_lock

LOG = logging.getLogger("blackchpok.telemetry")
_DIRECTORY = "telemetry-local-v2"
_RECORD = "tps_telemetry_v2.json"
_KEY = "integrity.key"


def _private(info, *, directory=False):
    expected = stat.S_ISDIR if directory else stat.S_ISREG
    if (not expected(info.st_mode) or (not directory and info.st_nlink != 1)
            or getattr(info, "st_file_attributes", 0) & 0x400):
        raise OSError("Invalid telemetry storage type")
    if os.name == "posix":
        if info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode) & 0o077:
            raise OSError("Telemetry storage permissions are not private")


def _encode(key):
    if os.name == "nt":
        from . import secrets as dpapi
        value = dpapi.encrypt(key.hex())
        if not dpapi.is_encrypted(value):
            raise ValueError("Telemetry DPAPI protection unavailable")
        return value.encode("ascii")
    if os.name == "posix":
        return key
    raise OSError("Unsupported platform")


def _decode(raw):
    if os.name == "nt":
        from . import secrets as dpapi
        value = raw.decode("ascii")
        if not dpapi.is_encrypted(value):
            raise ValueError("Unprotected telemetry key")
        key = bytes.fromhex(dpapi.decrypt(value))
    elif os.name == "posix":
        key = raw
    else:
        raise OSError("Unsupported platform")
    if len(key) != 32:
        raise ValueError("Invalid telemetry key")
    return key


def _load_or_create(directory: Path) -> bytes:
    path = directory / _KEY
    flags = (getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_BINARY", 0)
             | getattr(os, "O_NOINHERIT", 0) | getattr(os, "O_NONBLOCK", 0))
    if os.path.lexists(path):
        _private(path.lstat())
        fd = os.open(path, os.O_RDONLY | flags)
        with os.fdopen(fd, "rb") as stream:
            _private(os.fstat(stream.fileno()))
            raw = stream.read(8193)
        if len(raw) > 8192:
            raise ValueError("Telemetry key too large")
        return _decode(raw)
    # Never generate a replacement key if authenticated history exists.
    if os.path.lexists(directory / _RECORD):
        raise ValueError("Existing telemetry has no integrity key")
    key = secrets.token_bytes(32)
    raw = _encode(key)
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(dir=directory, prefix=".integrity-",
                                         delete=False) as stream:
            temporary = Path(stream.name)
            _private(os.fstat(stream.fileno()))
            stream.write(raw)
            stream.flush()
            os.fsync(stream.fileno())
        # A crash before publication cannot leave a partial canonical key.
        # Never overwrite another key, including on unsupported filesystems.
        os.link(temporary, path)
    finally:
        if temporary is not None:
            try:
                temporary.unlink(missing_ok=True)
            except OSError:
                LOG.warning("Local TPS temporary key cleanup unavailable")
    return key


@contextmanager
def telemetry_session(profile: Path, tracker, *, enabled: bool | None = None):
    """Attach one profile writer for the IDE lifetime, then detach before unlock.

    The normal caller owns the IDE profile lock. A separate stable guard
    protects cooperating explicit session callers too. Direct fixture calls
    to tracker.enable_persistence still require external serialization.
    """
    if enabled is None:
        enabled = os.environ.get("BLACKCHPOK_NO_SAVE", "").strip().lower() not in {"1", "true", "yes"}
    if not enabled:
        yield False
        return
    with ExitStack() as resources:
        attached = False
        try:
            directory = Path(profile) / _DIRECTORY
            directory.mkdir(mode=0o700, exist_ok=True)
            _private(directory.lstat(), directory=True)
            resources.enter_context(wallet_process_lock(directory / ".writer.guard"))
            key = _load_or_create(directory)
            tracker.enable_persistence(directory, key)
            resources.callback(tracker.disable_persistence)
            attached = True
        except (OSError, ValueError, RuntimeError, WalletProcessLockError):
            LOG.warning("Local TPS history unavailable; telemetry is memory-only for this session")
        yield attached
