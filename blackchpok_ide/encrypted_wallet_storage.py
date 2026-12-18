# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01: fence interrupted encrypted wallet operations and require session reopening.
"""Explicit encrypted member-wallet storage session.

No plaintext fallback or identity creation. Explicit constructor integration only. Session
operations use the trusted checkpoint and the native credential store.
"""
from __future__ import annotations

from pathlib import Path
import hashlib
import json
import os
import re
import threading

from . import device_key_store as device


# One existing wallet root; these fixed domains do not create stored credentials.
PROFILE_DATA_DOMAINS = frozenset(("chat-history", "settings", "memory", "rag", "media", "backup"))
MAX_PROFILE_DATA_BYTES = 64 * 1024 * 1024
_PROFILE_FORMAT = b"CHPOK-PROFILE-1\x00"


def _profile_material(wallet: dict, address: str, domain: str, record: str):
    """Derive a domain-specific AEAD key without exposing the signing key.

    Only canonical wallets with an existing 256-bit root secret qualify.
    Legacy or noncanonical identities require reviewed migration, never
    a replacement wallet. The address and record are authenticated, not secret.
    """
    if (type(wallet) is not dict or type(address) is not str
            or not re.fullmatch(r"chpok1[0-9a-f]{38}", address)
            or wallet.get("address") != address
            or type(domain) is not str or domain not in PROFILE_DATA_DOMAINS
            or type(record) is not str or not 1 <= len(record) <= 256
            or any(ord(ch) < 32 for ch in record)):
        raise ValueError("Invalid wallet profile scope")
    secret = wallet.get("secret")
    if type(secret) is not str or not re.fullmatch(r"[0-9a-f]{64}", secret):
        raise PermissionError("Canonical wallet root unavailable")
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    from cryptography.hazmat.primitives.kdf.hkdf import HKDF
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM
    # Verify the current canonical address without the legacy fallback signer.
    signing_seed = hashlib.sha256(secret.encode("ascii")).digest()
    public = Ed25519PrivateKey.from_private_bytes(signing_seed).public_key().public_bytes(
        serialization.Encoding.Raw, serialization.PublicFormat.Raw)
    if "chpok1" + hashlib.sha256(public).hexdigest()[:38] != address:
        raise PermissionError("Canonical wallet identity mismatch")
    # Derive from the original wallet root, NOT the Ed25519 signing seed,
    # password, PIN, address, TOTP code or a new persistent key.
    key = HKDF(algorithm=hashes.SHA256(), length=32,
               salt=hashlib.sha256(b"blackchpok/profile-root/v1").digest(),
               info=b"blackchpok/profile-data/v1/" + domain.encode("ascii")).derive(
                   bytes.fromhex(secret))
    aad = json.dumps(["blackchpok-profile-v1", address, domain, record],
                     ensure_ascii=True, separators=(",", ":")).encode("ascii")
    return AESGCM(key), aad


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

    @property
    def closed(self) -> bool:
        with self._lock:
            return self._closed

    def matches_checkpoint(self, checkpoint) -> bool:
        """Compare only public checkpoint identity; never expose root material."""
        with self._lock:
            return not self._closed and checkpoint is not None and self._checkpoint == checkpoint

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

    def seal_profile_data(self, domain: str, record: str, raw: bytes) -> bytes:
        """Trusted local caller only; no token transfer or owner authorization.

        Revalidate the pinned wallet on every operation. Do not pass this
        storage object or root material to models, peers, MCP or public RPC.
        """
        if type(raw) is not bytes or len(raw) > MAX_PROFILE_DATA_BYTES:
            raise ValueError("Invalid bounded profile payload")
        with self._lock:
            wallet = self.read()
            cipher, aad = _profile_material(wallet, self.address, domain, record)
            nonce = os.urandom(12)
            return _PROFILE_FORMAT + nonce + cipher.encrypt(nonce, raw, aad)

    def open_profile_data(self, domain: str, record: str, stored: bytes) -> bytes:
        minimum = len(_PROFILE_FORMAT) + 28
        if (type(stored) is not bytes or not minimum <= len(stored) <= MAX_PROFILE_DATA_BYTES + minimum
                or not stored.startswith(_PROFILE_FORMAT)):
            raise ValueError("Invalid protected profile payload")
        with self._lock:
            wallet = self.read()
            cipher, aad = _profile_material(wallet, self.address, domain, record)
            data = stored[len(_PROFILE_FORMAT):]
            from cryptography.exceptions import InvalidTag
            try:
                return cipher.decrypt(data[:12], data[12:], aad)
            except InvalidTag:
                raise ValueError("Profile data authentication failed") from None

    def close(self) -> None:
        with self._lock:
            self._closed = True
