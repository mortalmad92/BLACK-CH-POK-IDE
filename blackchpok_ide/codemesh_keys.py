# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01 GPU-18 serialize credential operations across managers and verify exact stored key.
"""Local CodeMesh job-key lifecycle; no wallet keys or remote key release.

The OS credential store is accessed only by an explicit trusted local host
adapter, outside the UI thread. No plaintext fallback. A missing key never
causes regeneration while opening an existing job. Deleting a credential is
not proof that all copies of a key or plaintext have been erased.
"""
from __future__ import annotations

import base64
import os
import hmac
from threading import Lock

from .codemesh_protocol import digest_value

SERVICE = "BlackChpokIDE.CodeMesh.Storage.v1"
CHAT_HISTORY_SERVICE = "BlackChpokIDE.ChatHistory.v1"
_CREDENTIAL_LOCK = Lock()
# Deliberately reject generic/chained/third-party or file-based backends.
NATIVE_BACKENDS = frozenset((
    ("keyring.backends.Windows", "WinVaultKeyring"),
    ("keyring.backends.macOS", "Keyring"),
    ("keyring.backends.SecretService", "Keyring"),
))


class KeyUnavailable(RuntimeError):
    pass


class NativeCredentialStore:
    """Conservative platform adapter; actual availability must be tested."""
    def __init__(self, *, service=SERVICE):
        if service not in (SERVICE, CHAT_HISTORY_SERVICE):
            raise ValueError("Unknown credential namespace")
        self._service = service
        try:
            import keyring
            backend = keyring.get_keyring()
            kind = (type(backend).__module__,type(backend).__name__)
            if kind not in NATIVE_BACKENDS or backend.priority <= 0:
                raise KeyUnavailable("Approved OS credential backend unavailable")
        except Exception:
            raise KeyUnavailable("Approved OS credential backend unavailable") from None
        self._backend = backend

    def read(self, account):
        try:
            return self._backend.get_password(self._service,account)
        except Exception:
            raise KeyUnavailable("Credential read unavailable") from None

    def write(self, account, value):
        try:
            self._backend.set_password(self._service,account,value)
        except Exception:
            raise KeyUnavailable("Credential write unavailable") from None

    def delete(self, account):
        try:
            self._backend.delete_password(self._service,account)
        except Exception:
            raise KeyUnavailable("Credential deletion unavailable") from None


class JobKeys:
    """One local key manager per application process.

    Host must additionally serialize create/open/retire across processes and
    verify that a new job directory does not already exist. No automatic
    rotation of an existing encrypted database; use a separate future
    transactional migration with explicit approval.
    """
    def __init__(self, backend):
        if not all(callable(getattr(backend,method,None)) for method in ("read","write","delete")):
            raise ValueError("Explicit credential adapter required")
        self._backend = backend
        self._lock = _CREDENTIAL_LOCK

    @classmethod
    def native(cls):
        return cls(NativeCredentialStore())

    @staticmethod
    def account(manifest, recipient):
        return digest_value(manifest)+":"+digest_value(recipient)

    def _read(self, account):
        value = self._backend.read(account)
        if value is None:
            return None
        try:
            if type(value) is not str or len(value)!=44:
                raise ValueError()
            raw = base64.b64decode(value,validate=True)
            if len(raw)!=32 or base64.b64encode(raw).decode("ascii")!=value:
                raise ValueError()
            return raw
        except Exception:
            raise KeyUnavailable("Invalid credential format") from None

    def create(self, manifest, recipient):
        """Explicitly create for a NEW job; never overwrite an existing key."""
        account = self.account(manifest,recipient)
        with self._lock:
            if self._read(account) is not None:
                raise KeyUnavailable("Job key already exists; open instead")
            raw = os.urandom(32)
            self._backend.write(account,base64.b64encode(raw).decode("ascii"))
            verified = self._read(account)
            if verified is None or not hmac.compare_digest(verified,raw):
                raise KeyUnavailable("Credential verification failed")
            return raw

    def open(self, manifest, recipient):
        with self._lock:
            raw = self._read(self.account(manifest,recipient))
            if raw is None:
                raise KeyUnavailable("Existing job key unavailable; no fallback")
            return raw

    def retire(self, manifest, recipient, *, confirmed=False):
        """Irreversible credential removal requires explicit local consent.

        Caller must stop and close every active worker/store first and resolve
        any needed recovery. Python cannot guarantee wiping process memory.
        """
        if confirmed is not True:
            raise PermissionError("Explicit retirement consent required")
        account = self.account(manifest,recipient)
        with self._lock:
            if self._read(account) is None:
                return False
            self._backend.delete(account)
            if self._read(account) is not None:
                raise KeyUnavailable("Credential remains present")
            return True
