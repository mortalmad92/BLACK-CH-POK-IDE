# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01: fence interrupted encrypted wallet operations and require session reopening.
"""Explicit encrypted member-wallet storage session.

No plaintext fallback or identity creation. Explicit constructor integration only. Session
operations use the trusted checkpoint and the native credential store.
"""
from __future__ import annotations

from pathlib import Path
import threading

from . import device_key_store as device


class EncryptedWalletStorage:
    """Read/write backend for an already enrolled wallet-only revision.

    Each operation verifies the expected checkpoint. A failed update closes
    the session so an uncertain commit cannot be retried against stale state.
    No passphrase or decrypted wallet is retained by this object.
    """

    def __init__(self, address: str, local_dir: Path, cloud_dir: Path, *,
                 consent: bool = False):
        if consent is not True:
            raise PermissionError("Explicit encrypted storage opt-in required.")
        self.address = address
        self.local_dir = Path(local_dir)
        self.cloud_dir = Path(cloud_dir)
        self._lock = threading.RLock()
        self._closed = False
        self._checkpoint = device.load_checkpoint(address)
        if self._checkpoint is None:
            raise PermissionError("Trusted checkpoint missing.")
        self.read()

    def _require_open(self) -> None:
        if self._closed:
            raise PermissionError("Encrypted storage session closed; reopen required.")

    def read(self) -> dict:
        with self._lock:
            self._require_open()
            try:
                return device.open_pinned_wallet_data(
                    self.address, self.local_dir, self.cloud_dir,
                    expected_checkpoint=self._checkpoint, wallet_only=True, require_pair=True)
            except BaseException:
                # Interruptions also invalidate the session: a commit may have started.
                self._closed = True
                raise

    def update_preferences(self, changes: dict) -> dict:
        with self._lock:
            self._require_open()
            try:
                self.read()
                self._checkpoint = device.commit_pinned_wallet_preferences(
                    self.address, changes, self.local_dir, self.cloud_dir,
                    expected_checkpoint=self._checkpoint, wallet_only=True)
                return self.read()
            except BaseException:
                # Interruptions also invalidate the session: a commit may have started.
                self._closed = True
                raise

    def rotate_password(self, *, current_password: str, current_pin: str,
                        new_password: str, new_pin: str, totp_code: str = "",
                        vault_pin: str = "", ledger_commitment: str = "",
                        consent: bool = False) -> None:
        with self._lock:
            self._require_open()
            try:
                self.read()
                self._checkpoint = device.rotate_pinned_wallet_password(
                    self.address, self.local_dir, self.cloud_dir,
                    expected_checkpoint=self._checkpoint, current_password=current_password,
                    current_pin=current_pin, new_password=new_password, new_pin=new_pin,
                    totp_code=totp_code, vault_pin=vault_pin,
                    ledger_commitment=ledger_commitment, consent=consent)
                self.read()
            except BaseException:
                # Interruptions also invalidate the session: a commit may have started.
                self._closed = True
                raise

    def rotate_authenticator_protection(self, **credentials) -> None:
        with self._lock:
            self._require_open()
            try:
                self.read()
                self._checkpoint = device.rotate_pinned_authenticator_protection(
                    self.address, self.local_dir, self.cloud_dir,
                    expected_checkpoint=self._checkpoint, **credentials)
                self.read()
            except BaseException:
                # Interruptions also invalidate the session: a commit may have started.
                self._closed = True
                raise

    def close(self) -> None:
        with self._lock:
            self._closed = True
