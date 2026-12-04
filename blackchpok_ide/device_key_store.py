"""Explicit opt-in OS credential-store adapter for portable encrypted keys.

No plaintext file fallback, no automatic enrollment, no production credential
access during tests. This adapter is not yet connected to wallet startup.
"""
from __future__ import annotations

import hashlib
import hmac
import importlib
import platform
import re
import threading

from .portable_key_vault import open_key

_SERVICE = "BlackChpokIDE.PortableKeyVault.v1"
_BACKENDS = {
    "Windows": (("keyring.backends.Windows", "WinVaultKeyring"),),
    "Darwin": (("keyring.backends.macOS", "Keyring"),),
    "Linux": (("keyring.backends.SecretService", "Keyring"),
              ("keyring.backends.kwallet", "DBusKeyring")),
}
_LOCK = threading.RLock()


class DeviceStoreUnavailable(RuntimeError):
    """The selected native store is unavailable or failed."""


def _native_backend():
    # Instantiate only the vetted native backends, not keyring's global
    # configured/default backend or a third-party plaintext fallback.
    for module_name, class_name in _BACKENDS.get(platform.system(), ()):
        try:
            cls = getattr(importlib.import_module(module_name), class_name)
            if cls.priority > 0:
                return cls()
        except Exception:
            continue
    raise DeviceStoreUnavailable("No supported system credential store is available.")


def _account(encrypted: bytes, kind: str) -> str:
    if kind not in ("wallet", "owner") or not isinstance(encrypted, bytes) or not encrypted:
        raise ValueError("Invalid encrypted key identity.")
    # Bind the saved unlock credential to this exact ciphertext and role.
    # The account name contains no private material or recovery password.
    return kind + ":" + hashlib.sha256(encrypted).hexdigest()


def _call(backend, method: str, *args):
    try:
        return getattr(backend, method)(_SERVICE, *args)
    except Exception:
        raise DeviceStoreUnavailable("System credential store operation failed.") from None


def remember_unlock(encrypted: bytes, kind: str, recovery_passphrase: str, *,
                    consent: bool = False) -> None:
    """Remember an unlock credential only after opt-in and authenticated recovery.

    Owner enrollment is a separate explicit operation; remembering a wallet
    does not remember the owner key. No file or environment fallback exists.
    """
    if consent is not True:
        raise PermissionError("Explicit device enrollment consent is required.")
    account = _account(encrypted, kind)
    open_key(encrypted, kind, recovery_passphrase)
    with _LOCK:
        backend = _native_backend()
        existing = _call(backend, "get_password", account)
        if existing is not None:
            if not isinstance(existing, str) or not hmac.compare_digest(
                    existing.encode("utf-8"), recovery_passphrase.encode("utf-8")):
                raise DeviceStoreUnavailable("Existing device enrollment conflicts.")
            return
        _call(backend, "set_password", account, recovery_passphrase)
        stored = _call(backend, "get_password", account)
        if not isinstance(stored, str) or not hmac.compare_digest(
                stored.encode("utf-8"), recovery_passphrase.encode("utf-8")):
            raise DeviceStoreUnavailable("Device enrollment could not be verified.")


def unlock_remembered(encrypted: bytes, kind: str) -> bytes | None:
    """Return verified key bytes in memory, or None if not enrolled.

    A locked or unavailable store, invalid saved credential, or corrupted
    envelope is an error, not authorization and not a request to create keys.
    """
    account = _account(encrypted, kind)
    with _LOCK:
        backend = _native_backend()
        password = _call(backend, "get_password", account)
        if password is None:
            return None
        if not isinstance(password, str) or not password:
            raise DeviceStoreUnavailable("Invalid stored unlock credential.")
        return open_key(encrypted, kind, password)


def forget_unlock(encrypted: bytes, kind: str) -> None:
    """Remove only this device enrollment, not the encrypted key or backups."""
    account = _account(encrypted, kind)
    with _LOCK:
        backend = _native_backend()
        if _call(backend, "get_password", account) is not None:
            _call(backend, "delete_password", account)
        if _call(backend, "get_password", account) is not None:
            raise DeviceStoreUnavailable("Device enrollment could not be removed.")
