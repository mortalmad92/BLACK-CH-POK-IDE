# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01/02: apply owner-only revision separation on actual signing path.
"""Independent owner signing session, for explicit preflight use only.

The recovery phrase is supplied for each operation; it is never stored here
or enrolled in the ordinary wallet credential store. No plaintext fallback.
"""
from __future__ import annotations

import hashlib
import hmac
import json
import re
from pathlib import Path
from . import portable_key_vault as vault
from . import swarm_mesh as mesh


class EncryptedOwnerSigner:
    def __init__(self, revision: str, checkpoint: str, local_dir: Path,
                 cloud_dir: Path, *, consent: bool = False):
        if consent is not True:
            raise PermissionError("Explicit owner signing consent required.")
        if not isinstance(checkpoint, str) or not re.fullmatch(r"[0-9a-f]{64}", checkpoint):
            raise ValueError("Trusted owner checkpoint required.")
        self._local, self._cloud = vault._revision_dirs(local_dir, cloud_dir, revision, owner=True)
        self._revision = revision
        self._checkpoint = checkpoint

    def ciphertext_digest(self) -> str:
        """Check both copies and pinned manifest without decrypting or repairing."""
        manifest = vault._matching_copy(self._local, self._cloud, vault._MANIFEST)
        if not hmac.compare_digest(hashlib.sha256(manifest).hexdigest(), self._checkpoint):
            raise PermissionError("Owner checkpoint mismatch.")
        encrypted = vault._matching_copy(self._local, self._cloud, vault._NAMES["owner"])
        for directory in (self._local, self._cloud):
            for filename, blob in ((vault._MANIFEST, manifest), (vault._NAMES["owner"], encrypted)):
                if not hmac.compare_digest(vault._read(directory / filename), blob):
                    raise PermissionError("Owner copies differ.")
            wallet = directory / vault._NAMES["wallet"]
            if wallet.exists() or wallet.is_symlink():
                raise PermissionError("Unexpected wallet in owner revision.")
        return hashlib.sha256(encrypted).hexdigest()

    def _private_key(self, owner_passphrase: str) -> str:
        # Verify both mounted copies before exposing the signing credential,
        # with no repair or writes on the signing path.
        manifest, encrypted, raw = vault._owner_revision_material(
            self._revision, owner_passphrase, self._local, self._cloud, self._checkpoint)
        for directory in (self._local, self._cloud):
            for filename, blob in ((vault._MANIFEST, manifest), (vault._NAMES["owner"], encrypted)):
                if not hmac.compare_digest(vault._read(directory / filename), blob):
                    raise PermissionError("Owner revision copies differ.")
            wallet = directory / vault._NAMES["wallet"]
            if wallet.exists() or wallet.is_symlink():
                raise PermissionError("Unexpected wallet in owner revision.")
        return mesh._verified_owner_private_key(json.loads(raw.decode("utf-8-sig")))

    def sign(self, message: str, owner_passphrase: str, *,
             google_email: str = "") -> str:
        """Sign only with the pinned owner identity; no ledger mutation.

        Application-level account, TOTP and operation authorization must be
        enforced by the caller before any real ledger transaction.
        """
        mail = str(google_email or "").strip().lower()
        if mail and not hmac.compare_digest(
                hashlib.sha256(mail.encode()).hexdigest(), mesh.OWNER_EMAIL_HASH):
            raise PermissionError("Owner account mismatch.")
        private = self._private_key(owner_passphrase)
        signature = mesh.sign_ed25519_message(private, message)
        if not mesh.verify_governance_command(message, signature):
            raise PermissionError("Owner signature verification failed.")
        return f"owner_ed25519:{mesh.OWNER_PUBLIC_KEY_HEX}:{signature}"
