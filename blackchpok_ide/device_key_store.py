"""Explicit opt-in OS credential-store adapter for portable encrypted keys.

No plaintext file fallback, no automatic enrollment, no production credential
access during tests. This adapter is not yet connected to wallet startup.
"""
from __future__ import annotations

import hashlib
import hmac
import importlib
import json
import platform
import re
import threading
from pathlib import Path

from . import portable_key_vault as vault
from .portable_key_vault import open_key
from .wallet_process_lock import wallet_process_lock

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


def _checkpoint_lock_path() -> Path:
    # A single stable per-user local lock protects the native checkpoint
    # namespace, independent of which mounted cloud folder is selected.
    from .swarm_mesh import default_chain_dir
    return default_chain_dir() / ".native_checkpoint.lock"


def _checkpoint_account(address: str) -> str:
    if not isinstance(address, str) or not re.fullmatch(r"chpok1[0-9a-f]{38,64}", address):
        raise ValueError("Invalid wallet address.")
    return "checkpoint:" + address


def _parse_checkpoint(value: str | None) -> tuple[str, str] | None:
    if value is None:
        return None
    try:
        data = json.loads(value)
        if (set(data) != {"revision", "manifest_sha256"}
                or not re.fullmatch(r"[0-9a-f]{32}", data["revision"])
                or not re.fullmatch(r"[0-9a-f]{64}", data["manifest_sha256"])):
            raise ValueError()
        return data["revision"], data["manifest_sha256"]
    except Exception:
        raise DeviceStoreUnavailable("Invalid stored recovery checkpoint.") from None


def load_checkpoint(address: str) -> tuple[str, str] | None:
    """Read a device's trusted revision, not a cloud-supplied latest pointer."""
    account = _checkpoint_account(address)
    with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
        return _parse_checkpoint(_call(_native_backend(), "get_password", account))


def pin_verified_revision(address: str, revision: str, recovery_passphrase: str,
                          local_dir, cloud_dir, *, consent: bool = False,
                          expected_previous: tuple[str, str] | None = None,
                          previous_passphrase: str | None = None) -> tuple[str, str]:
    """Pin a verified snapshot with explicit consent and compare-and-set.

    Existing checkpoints are never replaced implicitly. Advancement also
    verifies the previous pinned snapshot and preservation of its wallet
    identity, protected fields and owner credential, if present. A missing
    previous revision requires a separate deliberate recovery procedure.
    """
    if consent is not True:
        raise PermissionError("Explicit checkpoint consent required.")
    account = _checkpoint_account(address)
    with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
        backend = _native_backend()
        current = _parse_checkpoint(_call(backend, "get_password", account))
        if current != expected_previous:
            raise PermissionError("Trusted checkpoint changed or was not supplied.")
        local, cloud = vault._revision_dirs(local_dir, cloud_dir, revision)
        manifest, _, keys = vault._verified_revision(local, cloud, revision, recovery_passphrase)
        wallet = json.loads(keys["wallet"].decode("utf-8-sig"))
        if wallet.get("address") != address:
            raise PermissionError("Revision wallet identity mismatch.")
        new = (revision, hashlib.sha256(manifest).hexdigest())
        if current == new:
            return new
        if current is not None:
            old_local, old_cloud = vault._revision_dirs(local_dir, cloud_dir, current[0])
            _, _, old_keys = vault._verified_revision(
                old_local, old_cloud, current[0],
                recovery_passphrase if previous_passphrase is None else previous_passphrase,
                current[1])
            old_wallet = json.loads(old_keys["wallet"].decode("utf-8-sig"))
            from .swarm_mesh import _wallet_protection_preserved
            if not _wallet_protection_preserved(wallet, old_wallet):
                raise PermissionError("Revision would change identity or weaken wallet protection.")
            if "owner" in old_keys and ("owner" not in keys or
                    not hmac.compare_digest(keys["owner"], old_keys["owner"])):
                raise PermissionError("Revision would discard or change the pinned owner key.")
        encoded = json.dumps({"revision": new[0], "manifest_sha256": new[1]}, sort_keys=True)
        # Re-read before writing to detect changes during verification.
        if _parse_checkpoint(_call(backend, "get_password", account)) != current:
            raise PermissionError("Trusted checkpoint changed during verification.")
        _call(backend, "set_password", account, encoded)
        if _parse_checkpoint(_call(backend, "get_password", account)) != new:
            raise DeviceStoreUnavailable("Recovery checkpoint could not be verified.")
        return new


def recover_pinned_revision(address: str, kind: str, recovery_passphrase: str,
                            local_dir, cloud_dir) -> bytes:
    """Recover only the revision pinned in the native credential store.

    Missing/unavailable checkpoint is an error, never a cloud fallback.
    """
    _checkpoint_account(address)
    with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
        backend = _native_backend()
        checkpoint = _parse_checkpoint(_call(backend, "get_password", _checkpoint_account(address)))
        if checkpoint is None:
            raise PermissionError("No trusted recovery checkpoint on this device.")
        local, cloud = vault._revision_dirs(local_dir, cloud_dir, checkpoint[0])
        _, _, keys = vault._verified_revision(local, cloud, checkpoint[0],
                                               recovery_passphrase, checkpoint[1])
        if json.loads(keys["wallet"].decode("utf-8-sig")).get("address") != address:
            raise PermissionError("Pinned wallet identity mismatch.")
        return vault.recover_encrypted_revision(
            checkpoint[0], kind, recovery_passphrase, local_dir, cloud_dir,
            expected_manifest_sha256=checkpoint[1])


def _pinned_wallet_material(backend, address: str, local_dir: Path, cloud_dir: Path):
    checkpoint = _parse_checkpoint(_call(backend, "get_password", _checkpoint_account(address)))
    if checkpoint is None:
        raise PermissionError("No trusted recovery checkpoint on this device.")
    local, cloud = vault._revision_dirs(local_dir, cloud_dir, checkpoint[0])
    manifest = vault._matching_copy(local, cloud, vault._MANIFEST)
    if not hmac.compare_digest(hashlib.sha256(manifest).hexdigest(), checkpoint[1]):
        raise PermissionError("Pinned revision does not match its trusted checkpoint.")
    encrypted = vault._matching_copy(local, cloud, vault._NAMES["wallet"])
    return checkpoint, local, cloud, encrypted


def _open_pinned_wallet(checkpoint, local: Path, cloud: Path, encrypted: bytes,
                        address: str, recovery_passphrase: str, *,
                        wallet_only: bool = False, require_pair: bool = False) -> dict:
    manifest, blobs, keys = vault._verified_revision(local, cloud, checkpoint[0],
                                              recovery_passphrase, checkpoint[1])
    if not hmac.compare_digest(blobs[vault._NAMES["wallet"]], encrypted):
        raise PermissionError("Encrypted wallet changed during verification.")
    if wallet_only and "owner" in keys:
        raise PermissionError("Owner snapshots require a separate owner unlock flow.")
    if require_pair:
        for filename, blob in (*blobs.items(), (vault._MANIFEST, manifest)):
            for directory in (local, cloud):
                if not hmac.compare_digest(vault._read(directory / filename), blob):
                    raise PermissionError("Encrypted wallet copies differ.")
    data = json.loads(keys["wallet"].decode("utf-8-sig"))
    if data.get("address") != address:
        raise PermissionError("Pinned wallet identity mismatch.")
    return data


def enroll_pinned_wallet(address: str, recovery_passphrase: str,
                          local_dir: Path, cloud_dir: Path, *,
                          consent: bool = False) -> None:
    """Enroll the wallet unlock credential only for the independently pinned revision.

    Does not grant owner privileges, bypass wallet 2FA, or modify wallet files.
    A shared revision passphrase can also decrypt its owner envelope; enrollment
    therefore must not be presented as hardware isolation of the owner secret.
    """
    if consent is not True:
        raise PermissionError("Explicit device enrollment consent is required.")
    with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
        backend = _native_backend()
        checkpoint, local, cloud, encrypted = _pinned_wallet_material(
            backend, address, local_dir, cloud_dir)
        _open_pinned_wallet(checkpoint, local, cloud, encrypted, address,
                            recovery_passphrase, wallet_only=True)
        if _parse_checkpoint(_call(backend, "get_password", _checkpoint_account(address))) != checkpoint:
            raise PermissionError("Trusted checkpoint changed during enrollment.")
        remember_unlock(encrypted, "wallet", recovery_passphrase, consent=True)


def open_pinned_wallet_data(address: str, local_dir: Path, cloud_dir: Path, *,
                            recovery_passphrase: str | None = None,
                            expected_checkpoint: tuple[str, str] | None = None,
                            wallet_only: bool = False, require_pair: bool = False) -> dict:
    """Read authenticated wallet data into memory, without any filesystem writes.

    An explicit passphrase works without device enrollment. Otherwise the
    exact wallet ciphertext must have a remembered native unlock credential.
    This is a storage reader, not authorization for a transaction or cabinet.
    """
    with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
        backend = _native_backend()
        checkpoint, local, cloud, encrypted = _pinned_wallet_material(
            backend, address, local_dir, cloud_dir)
        if expected_checkpoint is not None and checkpoint != expected_checkpoint:
            raise PermissionError("Trusted checkpoint changed; reopen wallet.")
        password = recovery_passphrase
        if password is None:
            password = _call(backend, "get_password", _account(encrypted, "wallet"))
        if not isinstance(password, str) or not password:
            raise PermissionError("Device not enrolled; recovery passphrase required.")
        result = _open_pinned_wallet(checkpoint, local, cloud, encrypted, address, password,
                                     wallet_only=wallet_only, require_pair=require_pair)
        if _parse_checkpoint(_call(backend, "get_password", _checkpoint_account(address))) != checkpoint:
            raise PermissionError("Trusted checkpoint changed during unlock.")
        return result


# Preference changes are intentionally distinct from credential rotation.
# PIN/password and authenticator changes need their own authenticated flow.
_SAFE_WALLET_PREFERENCES = {"gpu_allocation_pct", "auto_lock_minutes", "chat_require_2fa"}


def commit_pinned_wallet_preferences(address: str, changes: dict,
                                     local_dir: Path, cloud_dir: Path, *,
                                     expected_checkpoint: tuple[str, str],
                                     recovery_passphrase: str | None = None,
                                     wallet_only: bool = False
                                     ) -> tuple[str, str]:
    """Persist a new encrypted wallet revision, then advance its native checkpoint.

    The old revision is never overwritten. Until the checkpoint is advanced,
    interrupted writes leave it authoritative. A native write/readback error
    is an uncertain commit; the caller must reopen from the actual checkpoint.
    This is a storage API, not permission to change security preferences.
    """
    if not isinstance(changes, dict) or not set(changes) <= _SAFE_WALLET_PREFERENCES:
        raise PermissionError("Credential or identity changes require a separate authorization flow.")
    if ("gpu_allocation_pct" in changes and
            (type(changes["gpu_allocation_pct"]) is not int
             or not 10 <= changes["gpu_allocation_pct"] <= 100)):
        raise ValueError("Invalid GPU allocation.")
    if ("auto_lock_minutes" in changes and
            (type(changes["auto_lock_minutes"]) is not int
             or changes["auto_lock_minutes"] not in (0, 1, 2, 3))):
        raise ValueError("Invalid auto-lock preference.")
    if "chat_require_2fa" in changes and type(changes["chat_require_2fa"]) is not bool:
        raise ValueError("Invalid chat authentication preference.")
    return _commit_pinned_wallet_update(address, lambda old: dict(old, **changes),
        local_dir, cloud_dir, expected_checkpoint=expected_checkpoint,
        recovery_passphrase=recovery_passphrase, wallet_only=wallet_only, preferences=changes)


def _commit_pinned_wallet_update(address, transform, local_dir, cloud_dir, *,
                                 expected_checkpoint, recovery_passphrase=None,
                                 wallet_only=True, preferences=None):
    account = _checkpoint_account(address)
    with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
        backend = _native_backend()
        current, local, cloud, encrypted = _pinned_wallet_material(
            backend, address, local_dir, cloud_dir)
        if current != expected_checkpoint:
            raise PermissionError("Trusted checkpoint changed; reopen wallet.")
        remembered = recovery_passphrase is None
        password = recovery_passphrase if not remembered else _call(
            backend, "get_password", _account(encrypted, "wallet"))
        if not isinstance(password, str) or not password:
            raise PermissionError("Recovery passphrase required.")
        _, blobs, keys = vault._verified_revision(local, cloud, current[0], password, current[1])
        if not hmac.compare_digest(blobs[vault._NAMES["wallet"]], encrypted):
            raise PermissionError("Encrypted wallet changed during verification.")
        if wallet_only and "owner" in keys:
            raise PermissionError("Owner snapshots require a separate owner unlock flow.")
        old = json.loads(keys["wallet"].decode("utf-8-sig"))
        if old.get("address") != address:
            raise PermissionError("Pinned wallet identity mismatch.")
        # Ordinary settings updates cannot weaken existing authentication.
        if preferences is not None:
            if old.get("chat_require_2fa") and preferences.get("chat_require_2fa") is False:
                raise PermissionError("Disabling authentication requires separate authorization.")
            old_lock = old.get("auto_lock_minutes", 2)
            new_lock = preferences.get("auto_lock_minutes", old_lock)
            if old_lock in (1, 2, 3) and (new_lock == 0 or new_lock > old_lock):
                raise PermissionError("Weakening auto-lock requires separate authorization.")
        updated = transform(old)
        if any(updated.get(k) != old.get(k) for k in ("address", "secret")):
            raise PermissionError("Wallet identity replacement refused.")
        if updated == old:
            return current
        if remembered and "owner" in keys:
            raise PermissionError("Owner revision updates require explicit recovery credentials.")
        raw = json.dumps(updated, ensure_ascii=False).encode("utf-8")
        revision = vault.create_encrypted_revision(raw, password, local_dir, cloud_dir,
                                                     owner_raw=keys.get("owner"))
        new_local, new_cloud = vault._revision_dirs(local_dir, cloud_dir, revision)
        manifest, new_blobs, new_keys = vault._verified_revision(
            new_local, new_cloud, revision, password)
        if new_keys["wallet"] != raw or new_keys.get("owner") != keys.get("owner"):
            raise PermissionError("New encrypted revision did not preserve wallet state.")
        # Require complete identical copies at both mounted destinations before
        # committing the pointer, not just successful decryption of one copy.
        for filename, blob in (*new_blobs.items(), (vault._MANIFEST, manifest)):
            for directory in (new_local, new_cloud):
                if not hmac.compare_digest(vault._read(directory / filename), blob):
                    raise ValueError("New encrypted revision is incomplete.")
        new = (revision, hashlib.sha256(manifest).hexdigest())
        if remembered:
            # Extend previously explicit device enrollment to the replacement
            # ciphertext before publishing its checkpoint. Keep the old record
            # so an interruption cannot lock the user out of the old revision.
            unlock_account = _account(new_blobs[vault._NAMES["wallet"]], "wallet")
            existing = _call(backend, "get_password", unlock_account)
            if existing is not None:
                raise DeviceStoreUnavailable("New revision enrollment conflicts.")
            _call(backend, "set_password", unlock_account, password)
            stored = _call(backend, "get_password", unlock_account)
            if not isinstance(stored, str) or not hmac.compare_digest(
                    stored.encode("utf-8"), password.encode("utf-8")):
                raise DeviceStoreUnavailable("New revision enrollment could not be verified.")
        if _parse_checkpoint(_call(backend, "get_password", account)) != current:
            raise PermissionError("Trusted checkpoint changed during update.")
        encoded = json.dumps({"revision": new[0], "manifest_sha256": new[1]}, sort_keys=True)
        _call(backend, "set_password", account, encoded)
        if _parse_checkpoint(_call(backend, "get_password", account)) != new:
            raise DeviceStoreUnavailable("Checkpoint commit uncertain; reopen wallet.")
        return new


def enroll_current_wallet_revision(address: str, revision: str, recovery_passphrase: str,
                                   local_dir: Path, cloud_dir: Path, *,
                                   expected_wallet: dict, consent: bool = False) -> tuple[str, str]:
    """Pin and enroll an exact, current wallet-only snapshot in a single lock.

    The caller must authenticate the active wallet and obtain explicit consent.
    Existing different checkpoints cannot be replaced by this initial enrollment.
    A failed checkpoint publication may leave a staged native unlock record;
    it is not an active checkpoint and must never be treated as successful login.
    """
    if consent is not True:
        raise PermissionError("Explicit device enrollment consent required.")
    account = _checkpoint_account(address)
    with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
        backend = _native_backend()
        current = _parse_checkpoint(_call(backend, "get_password", account))
        local, cloud = vault._revision_dirs(local_dir, cloud_dir, revision)
        manifest, blobs, keys = vault._verified_revision(local, cloud, revision, recovery_passphrase)
        if set(keys) != {"wallet"}:
            raise PermissionError("Only independent wallet revisions may be enrolled.")
        data = json.loads(keys["wallet"].decode("utf-8-sig"))
        if data.get("address") != address or data != expected_wallet:
            raise PermissionError("Snapshot differs from the current wallet.")
        for filename, blob in (*blobs.items(), (vault._MANIFEST, manifest)):
            for directory in (local, cloud):
                if not hmac.compare_digest(vault._read(directory / filename), blob):
                    raise PermissionError("Both verified encrypted copies are required.")
        new = (revision, hashlib.sha256(manifest).hexdigest())
        if current is not None and current != new:
            raise PermissionError("Existing trusted checkpoint requires explicit advancement.")
        encrypted = blobs[vault._NAMES["wallet"]]
        unlock_account = _account(encrypted, "wallet")
        existing = _call(backend, "get_password", unlock_account)
        if existing is None:
            _call(backend, "set_password", unlock_account, recovery_passphrase)
        elif not isinstance(existing, str) or not hmac.compare_digest(
                existing.encode("utf-8"), recovery_passphrase.encode("utf-8")):
            raise DeviceStoreUnavailable("Conflicting device enrollment.")
        stored = _call(backend, "get_password", unlock_account)
        if not isinstance(stored, str) or not hmac.compare_digest(
                stored.encode("utf-8"), recovery_passphrase.encode("utf-8")):
            raise DeviceStoreUnavailable("Device enrollment could not be verified.")
        # Confirm the enrolled credential can open the exact authenticated
        # revision before publishing its trusted pointer.
        if _open_pinned_wallet(new, local, cloud, encrypted, address, stored,
                               wallet_only=True, require_pair=True) != expected_wallet:
            raise PermissionError("Enrollment verification failed.")
        if _parse_checkpoint(_call(backend, "get_password", account)) != current:
            raise PermissionError("Trusted checkpoint changed during enrollment.")
        if current != new:
            _call(backend, "set_password", account,
                  json.dumps({"revision": new[0], "manifest_sha256": new[1]}, sort_keys=True))
        if _parse_checkpoint(_call(backend, "get_password", account)) != new:
            raise DeviceStoreUnavailable("Checkpoint publication uncertain; reopen wallet.")
        return new


def rotate_pinned_wallet_password(address: str, local_dir: Path, cloud_dir: Path, *,
                                  expected_checkpoint: tuple[str, str],
                                  current_password: str, current_pin: str,
                                  new_password: str, new_pin: str,
                                  totp_code: str = "", vault_pin: str = "",
                                  ledger_commitment: str = "", consent: bool = False) -> tuple[str, str]:
    """Authenticate the current encrypted revision before replacing its verifier.

    This rotates the application password/PIN, not the recovery phrase or
    authenticator vault PIN. Existing authenticator data is never modified.
    """
    if consent is not True:
        raise PermissionError("Explicit password rotation consent required.")
    from . import swarm_mesh as mesh

    def transform(old):
        if not mesh._wallet_password_matches(old, current_password, current_pin):
            raise PermissionError("Current wallet credentials not verified.")
        if old.get("totp_confirmed") or old.get("onchain_2fa_commitment") or ledger_commitment:
            secret = str(old.get("totp_secret") or "")
            if old.get("totp_secret_enc"):
                if not vault_pin:
                    raise PermissionError("Authenticator vault PIN required.")
                secret = str(mesh.decrypt_cloud_vault(old["totp_secret_enc"], vault_pin).get("totp_secret") or "")
            if not secret or not re.fullmatch(r"[0-9]{6}", totp_code or "") or not mesh.verify_totp_code(secret, totp_code):
                raise PermissionError("Current authenticator verification required.")
            digest = hashlib.sha256(f"CHPOK_2FA_COMMIT:{secret}".encode()).hexdigest()
            for expected in (ledger_commitment, old.get("onchain_2fa_commitment")):
                if expected and not hmac.compare_digest(str(expected), digest):
                    raise PermissionError("Authenticator commitment mismatch.")
        fields = mesh._new_wallet_password_fields(new_password, new_pin)
        return dict(old, **fields)

    return _commit_pinned_wallet_update(address, transform, local_dir, cloud_dir,
        expected_checkpoint=expected_checkpoint, wallet_only=True)


def rotate_pinned_authenticator_protection(address: str, local_dir: Path, cloud_dir: Path, *,
                                           expected_checkpoint: tuple[str, str],
                                           current_password: str, current_pin: str,
                                           current_vault_pin: str, new_vault_phrase: str,
                                           totp_code: str, ledger_commitment: str = "",
                                           consent: bool = False) -> tuple[str, str]:
    """Re-encrypt the existing bound TOTP secret; never replace its identity.

    The outer wallet recovery credential is unchanged. The new inner vault
    uses a long independent phrase instead of a short numeric PIN.
    """
    if consent is not True:
        raise PermissionError("Explicit authenticator protection consent required.")
    if not isinstance(new_vault_phrase, str) or len(new_vault_phrase) < 16:
        raise ValueError("Use an independent authenticator vault phrase of at least 16 characters.")
    if new_vault_phrase in (current_password, current_pin, current_vault_pin):
        raise ValueError("Authenticator vault phrase must be independent.")
    from . import swarm_mesh as mesh

    def transform(old):
        if not mesh._wallet_password_matches(old, current_password, current_pin):
            raise PermissionError("Current wallet credentials not verified.")
        if not (old.get("totp_confirmed") or ledger_commitment or old.get("onchain_2fa_commitment")):
            raise PermissionError("No existing authenticator binding to protect.")
        secret = str(old.get("totp_secret") or "")
        if old.get("totp_secret_enc"):
            if not current_vault_pin:
                raise PermissionError("Current authenticator vault credential required.")
            secret = str(mesh.decrypt_cloud_vault(old["totp_secret_enc"],
                                                   current_vault_pin).get("totp_secret") or "")
        if not secret or not re.fullmatch(r"[0-9]{6}", totp_code or "") or not mesh.verify_totp_code(secret, totp_code):
            raise PermissionError("Current authenticator verification required.")
        digest = hashlib.sha256(f"CHPOK_2FA_COMMIT:{secret}".encode()).hexdigest()
        for expected in (ledger_commitment, old.get("onchain_2fa_commitment")):
            if expected and not hmac.compare_digest(str(expected), digest):
                raise PermissionError("Authenticator commitment mismatch.")
        updated = dict(old)
        updated["totp_secret_enc"] = mesh.encrypt_cloud_vault({"totp_secret": secret}, new_vault_phrase)
        updated["totp_vault_format"] = "passphrase-v1"
        updated.pop("totp_secret", None)
        return updated

    return _commit_pinned_wallet_update(address, transform, local_dir, cloud_dir,
        expected_checkpoint=expected_checkpoint, wallet_only=True)


# Independent ledger anchors and opt-in startup policy. Only public hashes,
# addresses and format metadata are stored by these functions.
_STARTUP_MARKER = ".encrypted_wallet_startup.json"
_STARTUP_FENCE = ".encrypted_wallet_required"


def _ledger_anchor_account(address: str) -> str:
    return "ledger-anchor:" + _checkpoint_account(address).split(":", 1)[1]


def _parse_ledger_anchor(value) -> tuple[int, str] | None:
    if value is None:
        return None
    try:
        data = json.loads(value)
        if (not isinstance(data, dict) or set(data) != {"height", "block_hash"}
                or type(data["height"]) is not int or data["height"] < 0
                or not re.fullmatch(r"[0-9a-f]{64}", data["block_hash"])):
            raise ValueError()
        return data["height"], data["block_hash"]
    except Exception:
        raise DeviceStoreUnavailable("Invalid native ledger anchor.") from None


def load_ledger_anchor(address: str) -> tuple[int, str] | None:
    with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
        return _parse_ledger_anchor(_call(_native_backend(), "get_password",
                                           _ledger_anchor_account(address)))


def require_ledger_anchor(address: str, hashes: list[str]) -> tuple[int, str]:
    """Check an independently pinned prefix of an already audited ledger."""
    anchor = load_ledger_anchor(address)
    if anchor is None or anchor[0] >= len(hashes) or hashes[anchor[0]] != anchor[1]:
        raise PermissionError("Ledger does not contain the native trusted anchor.")
    return anchor


def pin_audited_ledger_anchor(address: str, hashes: list[str], *,
                              expected_previous: tuple[int, str] | None = None,
                              consent: bool = False) -> tuple[int, str]:
    """Caller must audit the ledger and authorize pinning before this call.

    This stores a local trust decision, not proof of distributed consensus.
    A previously pinned history can only be extended, never replaced.
    """
    if consent is not True:
        raise PermissionError("Explicit ledger anchor consent required.")
    if not isinstance(hashes, list) or not hashes or any(
            not isinstance(h, str) or not re.fullmatch(r"[0-9a-f]{64}", h) for h in hashes):
        raise ValueError("Invalid ledger hashes.")
    account = _ledger_anchor_account(address)
    with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
        backend = _native_backend()
        current = _parse_ledger_anchor(_call(backend, "get_password", account))
        if current != expected_previous:
            raise PermissionError("Trusted ledger anchor changed or was not supplied.")
        if current is not None and (current[0] >= len(hashes) or hashes[current[0]] != current[1]):
            raise PermissionError("Ledger rollback or fork before trusted anchor.")
        new = (len(hashes) - 1, hashes[-1])
        if new == current:
            return new
        _call(backend, "set_password", account,
              json.dumps({"height": new[0], "block_hash": new[1]}, sort_keys=True))
        if _parse_ledger_anchor(_call(backend, "get_password", account)) != new:
            raise DeviceStoreUnavailable("Ledger anchor publication uncertain.")
        return new



def _review_receipt_account(address: str) -> str:
    return "historical-review:" + _checkpoint_account(address).split(":", 1)[1]


def _parse_review_receipt(value: str | None) -> dict | None:
    if value is None:
        return None
    try:
        data = json.loads(value)
        if (type(data) is not dict
                or set(data) != {"format", "proposal_sha256", "signature", "activation_authorized"}
                or data["format"] != "blackchpok-signed-state-review-v1"
                or data["activation_authorized"] is not False
                or not re.fullmatch(r"[0-9a-f]{64}", data["proposal_sha256"])
                or not re.fullmatch(r"[0-9a-f]{128}", data["signature"])):
            raise ValueError()
        return data
    except (ValueError, TypeError, KeyError, RecursionError):
        raise DeviceStoreUnavailable("Invalid native historical review receipt.") from None


def load_review_receipt(address: str) -> dict | None:
    """Read review-only metadata. Never treated as an activation marker."""
    with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
        return _parse_review_receipt(_call(_native_backend(), "get_password",
                                            _review_receipt_account(address)))


def pin_review_receipt(address: str, raw: bytes, receipt: dict, *,
                       consent: bool = False) -> dict:
    """Pin one exact authenticated historical review; no replacement or fallback.

    This is intentionally a separate namespace from live ledger anchors and
    startup selection. A different history requires a future explicit review
    lifecycle, not silent overwriting. Native store is not a malware sandbox.
    """
    from .ledger_migration import verify_review_receipt
    if consent is not True or not verify_review_receipt(raw, receipt):
        raise PermissionError("Verified review receipt and explicit consent required.")
    account = _review_receipt_account(address)
    document = json.dumps(receipt, sort_keys=True, separators=(",", ":"))
    validated = _parse_review_receipt(document)
    with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
        backend = _native_backend()
        current = _parse_review_receipt(_call(backend, "get_password", account))
        if current is not None and current != validated:
            raise PermissionError("A different historical review is already pinned.")
        if current is None:
            _call(backend, "set_password", account, document)
        if _parse_review_receipt(_call(backend, "get_password", account)) != validated:
            raise DeviceStoreUnavailable("Historical review publication uncertain.")
        return validated


def require_review_receipt(address: str, raw: bytes) -> dict:
    from .ledger_migration import verify_review_receipt
    receipt = load_review_receipt(address)
    if receipt is None or not verify_review_receipt(raw, receipt):
        raise PermissionError("Historical review missing or no longer matches archive.")
    return receipt


def startup_marker_present(local_dir: Path) -> bool:
    """Local activation evidence; either file is enough to fence legacy paths."""
    return any((Path(local_dir) / name).exists() or (Path(local_dir) / name).is_symlink()
               for name in (_STARTUP_MARKER, _STARTUP_FENCE))


def _startup_account(local_dir: Path) -> str:
    import os
    path = os.path.normcase(str(Path(local_dir).resolve()))
    return "startup:" + hashlib.sha256(path.encode("utf-8")).hexdigest()


def _startup_document(path: Path) -> str:
    if path.is_symlink() or not path.is_file() or path.stat().st_nlink != 1:
        raise ValueError("Invalid startup marker.")
    with path.open("rb") as stream:
        raw = stream.read(513)
    if len(raw) > 512:
        raise ValueError("Invalid startup marker size.")
    data = json.loads(raw)
    if set(data) != {"format", "address"} or data["format"] != "encrypted-wallet-startup-v1":
        raise ValueError("Invalid startup marker format.")
    address = data["address"]
    _checkpoint_account(address)
    return address


def _validate_owner_startup_pin(pin) -> tuple[str, str, str] | None:
    if pin is None:
        return None
    if (not isinstance(pin, (list, tuple)) or len(pin) != 3
            or not all(isinstance(value, str) for value in pin)
            or not re.fullmatch(r"[0-9a-f]{32}", pin[0])
            or any(not re.fullmatch(r"[0-9a-f]{64}", value) for value in pin[1:])):
        raise ValueError("Invalid native owner revision pin.")
    return tuple(pin)


def _parse_startup_policy(value):
    if value is None:
        return None
    if isinstance(value, str) and value.startswith("chpok1"):
        _checkpoint_account(value)
        return value, None
    data = json.loads(value)
    if not isinstance(data, dict) or set(data) != {"format", "address", "owner"} or data["format"] != 2:
        raise ValueError("Invalid startup policy.")
    _checkpoint_account(data["address"])
    return data["address"], _validate_owner_startup_pin(data["owner"])


def load_startup_selection(local_dir: Path) -> str | None:
    policy = load_startup_policy(local_dir)
    return policy[0] if policy is not None else None


def load_startup_policy(local_dir: Path) -> tuple[str, tuple[str, str, str] | None] | None:
    """Verify native startup policy even if local activation markers were lost.

    For existing encrypted revisions, absence of both local markers is not
    enough to choose the legacy backend. A native selection is authoritative;
    an unavailable native provider in this situation fails closed.
    """
    local_dir = Path(local_dir)
    if not startup_marker_present(local_dir) and not vault.has_encrypted_wallet_artifacts(local_dir):
        return None
    try:
        addresses = [_startup_document(local_dir / name) for name in (_STARTUP_MARKER, _STARTUP_FENCE)
                     if (local_dir / name).exists() or (local_dir / name).is_symlink()]
        with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
            backend = _native_backend()
            policy = _parse_startup_policy(_call(backend, "get_password", _startup_account(local_dir)))
            if policy is None and not addresses:
                # Staged encrypted backups are not an activation.
                return None
            if policy is None:
                raise PermissionError("Native startup policy missing.")
            address, owner_pin = policy
            _checkpoint_account(address)
            if any(value != address for value in addresses):
                raise PermissionError("Startup selection mismatch.")
            if (_parse_checkpoint(_call(backend, "get_password", _checkpoint_account(address))) is None
                    or _parse_ledger_anchor(_call(backend, "get_password", _ledger_anchor_account(address))) is None):
                raise PermissionError("Startup checkpoints unavailable.")
            return address, owner_pin
    except Exception:
        raise PermissionError("Encrypted startup selection could not be verified.") from None


def legacy_startup_blocked(local_dir: Path) -> bool:
    """Fence legacy entry points, including a missing activation marker.

    A default live directory with encrypted evidence is checked against the
    native selection. Alternate/test directories use their physical fence;
    their constructor still validates native selection when opening revisions.
    """
    if startup_marker_present(local_dir):
        return True
    from .swarm_mesh import default_chain_dir
    if Path(local_dir).resolve() != default_chain_dir().resolve():
        return False
    try:
        return load_startup_selection(local_dir) is not None
    except PermissionError:
        return True


def publish_startup_selection(address: str, local_dir: Path, *, consent: bool = False,
                              owner_pin: tuple[str, str, str] | None = None) -> None:
    """Publish a nonsecret marker after an authenticated activation preflight."""
    if consent is not True:
        raise PermissionError("Explicit encrypted startup consent required.")
    path = Path(local_dir) / _STARTUP_MARKER
    account = _startup_account(local_dir)
    policy = (address, _validate_owner_startup_pin(owner_pin))
    encoded = json.dumps({"format": 2, "address": address, "owner": policy[1]}, sort_keys=True)
    with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
        backend = _native_backend()
        if (_parse_checkpoint(_call(backend, "get_password", _checkpoint_account(address))) is None
                or _parse_ledger_anchor(_call(backend, "get_password", _ledger_anchor_account(address))) is None):
            raise PermissionError("Wallet and ledger checkpoints are required.")
        if startup_marker_present(local_dir):
            raise PermissionError("Startup selection already exists; explicit recovery required.")
        old = _parse_startup_policy(_call(backend, "get_password", account))
        if old is not None and old != policy:
            raise PermissionError("Existing native startup selection conflicts.")
        if old is None:
            _call(backend, "set_password", account, encoded)
        if _parse_startup_policy(_call(backend, "get_password", account)) != policy:
            raise DeviceStoreUnavailable("Native startup selection not verified.")
        raw = json.dumps({"format": "encrypted-wallet-startup-v1", "address": address},
                         sort_keys=True).encode()
        # The verified native selection is authoritative before either file
        # is published. The second independent local fence survives ordinary
        # marker deletion and prevents legacy sync while the provider is down.
        vault._publish(Path(local_dir) / _STARTUP_FENCE, raw)
        vault._publish(path, raw)


def repair_pinned_wallet_copies(address: str, local_dir: Path, cloud_dir: Path, *,
                                consent: bool = False) -> tuple[str, str]:
    """Restore only missing authenticated ciphertexts using native enrollment.

    No plaintext key file is produced and existing conflicting copies are
    never overwritten. This is explicit recovery, not automatic polling.
    """
    if consent is not True:
        raise PermissionError("Explicit encrypted repair consent required.")
    with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
        backend = _native_backend()
        checkpoint, local, cloud, encrypted = _pinned_wallet_material(
            backend, address, local_dir, cloud_dir)
        phrase = _call(backend, "get_password", _account(encrypted, "wallet"))
        if not isinstance(phrase, str) or not phrase:
            raise PermissionError("Device enrollment unavailable.")
        _open_pinned_wallet(checkpoint, local, cloud, encrypted, address, phrase, wallet_only=True)
        vault.recover_encrypted_revision(checkpoint[0], "wallet", phrase, local_dir, cloud_dir,
                                         expected_manifest_sha256=checkpoint[1])
        _open_pinned_wallet(checkpoint, local, cloud, encrypted, address, phrase,
                            wallet_only=True, require_pair=True)
        if _parse_checkpoint(_call(backend, "get_password", _checkpoint_account(address))) != checkpoint:
            raise PermissionError("Trusted checkpoint changed during repair.")
        return checkpoint


def repair_configured_wallet(local_dir: Path, cloud_dir: Path, *,
                             consent: bool = False) -> tuple[str, str]:
    """Recover missing encrypted copies of the configured wallet only.

    Does not unlock a cabinet, modify the ledger, create new identity material,
    or overwrite malformed local markers. The next startup repeats all checks.
    """
    if consent is not True:
        raise PermissionError("Explicit configured wallet recovery consent required.")
    address = load_startup_selection(local_dir)
    if address is None:
        raise PermissionError("No configured encrypted wallet.")
    return repair_pinned_wallet_copies(address, local_dir, cloud_dir, consent=True)


def repair_configured_owner(local_dir: Path, cloud_dir: Path, owner_passphrase: str, *,
                            consent: bool = False) -> tuple[str, str]:
    """Repair only the native-pinned owner revision, without granting a session."""
    if consent is not True:
        raise PermissionError("Explicit owner recovery consent required.")
    policy = load_startup_policy(local_dir)
    if policy is None or policy[1] is None:
        raise PermissionError("No configured owner revision.")
    revision, digest, cipher = policy[1]
    with _LOCK, wallet_process_lock(_checkpoint_lock_path()):
        backend = _native_backend()
        account = _startup_account(local_dir)
        if _parse_startup_policy(_call(backend, "get_password", account)) != policy:
            raise PermissionError("Native owner policy changed.")
        local, cloud = vault._revision_dirs(local_dir, cloud_dir, revision, owner=True)
        _, encrypted, _ = vault._owner_revision_material(revision, owner_passphrase,
                                                            local, cloud, digest)
        if not hmac.compare_digest(hashlib.sha256(encrypted).hexdigest(), cipher):
            raise PermissionError("Owner ciphertext differs from native pin.")
        vault.recover_owner_revision(revision, owner_passphrase, local_dir, cloud_dir,
                                      expected_manifest_sha256=digest)
        from .encrypted_owner_storage import EncryptedOwnerSigner
        signer = EncryptedOwnerSigner(revision, digest, local_dir, cloud_dir, consent=True)
        if not hmac.compare_digest(signer.ciphertext_digest(), cipher):
            raise PermissionError("Owner recovery verification failed.")
        if _parse_startup_policy(_call(backend, "get_password", account)) != policy:
            raise PermissionError("Native owner policy changed during recovery.")
        return revision, digest
