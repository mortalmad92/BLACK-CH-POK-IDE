# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-02 bound native checkpoint parsing and recheck selected evidence after repair.
"""Native immutable review-only recovery checkpoint.

Stores one selected encrypted historical backup and optionally one selected
staged MEMBER rotation. Separate from wallet startup and live ledger anchors.
No selection grants permission to activate consensus or change balances.
"""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
import re

from . import device_key_store as device
from . import history_backup as history
from . import ledger_migration as migration
from . import member_rotation as rotation
from . import ledger_transition as transition
from .wallet_process_lock import wallet_process_lock

FORMAT = "blackchpok-migration-recovery-checkpoint-v1"
HEX64 = re.compile(r"[0-9a-f]{64}")
HEX32 = re.compile(r"[0-9a-f]{32}")


def _account(address: str) -> str:
    return "migration-recovery:" + device._checkpoint_account(address).split(":", 1)[1]


def _valid_hex(value, pattern):
    return isinstance(value, str) and bool(pattern.fullmatch(value))


def _parse(value: str | None) -> dict | None:
    if value is None:
        return None
    try:
        if type(value) is not str or not 0<len(value)<=8192:
            raise ValueError()
        doc = json.loads(value, object_pairs_hook=migration._unique_object,
                         parse_constant=migration._reject_constant)
        if (type(doc) is not dict or set(doc) != {
                "format", "archive_sha256", "receipt_sha256", "backup_id",
                "rotation", "activation_authorized"}
                or doc["format"] != FORMAT or doc["activation_authorized"] is not False
                or not all(_valid_hex(doc[k], HEX64)
                           for k in ("archive_sha256", "receipt_sha256", "backup_id"))):
            raise ValueError()
        item = doc["rotation"]
        if item is not None and (type(item) is not dict
                or set(item) != {"revision", "checkpoint", "staged_sha256"}
                or not _valid_hex(item["revision"], HEX32)
                or not _valid_hex(item["checkpoint"], HEX64)
                or not _valid_hex(item["staged_sha256"], HEX64)):
            raise ValueError()
        return doc
    except (ValueError, TypeError, KeyError, RecursionError):
        raise device.DeviceStoreUnavailable("Invalid native migration recovery checkpoint.") from None


def load(address: str) -> dict | None:
    with device._LOCK, wallet_process_lock(device._checkpoint_lock_path()):
        backend = device._native_backend()
        return _parse(device._call(backend, "get_password", _account(address)))


def _store(address: str, doc: dict, receipt: dict, *, expected_previous: dict | None) -> dict:
    encoded = json.dumps(doc, sort_keys=True, separators=(",", ":"), allow_nan=False)
    doc = _parse(encoded)
    with device._LOCK, wallet_process_lock(device._checkpoint_lock_path()):
        backend = device._native_backend()
        pinned = device._parse_review_receipt(device._call(
            backend, "get_password", device._review_receipt_account(address)))
        if pinned != receipt:
            raise PermissionError("Historical review receipt changed or is missing.")
        account = _account(address)
        current = _parse(device._call(backend, "get_password", account))
        if current != expected_previous:
            raise PermissionError("Migration recovery checkpoint changed.")
        if current is not None:
            # One-way enrichment of the same backup with one verified rotation.
            # No automatic replacement of an earlier backup or staged key.
            if any(current[k] != doc[k] for k in ("archive_sha256", "receipt_sha256", "backup_id")):
                raise PermissionError("Different historical backup already selected.")
            if current["rotation"] is not None and current["rotation"] != doc["rotation"]:
                raise PermissionError("Different rotation already selected.")
        if current != doc:
            device._call(backend, "set_password", account, encoded)
        if _parse(device._call(backend, "get_password", account)) != doc:
            raise device.DeviceStoreUnavailable("Migration recovery publication uncertain.")
    return doc


def pin_backup(address: str, backup_id: str, passphrase: str, local: Path, cloud: Path, *,
               consent: bool = False) -> dict:
    if consent is not True:
        raise PermissionError("Explicit native backup selection required.")
    receipt = device.load_review_receipt(address)
    if receipt is None:
        raise PermissionError("Historical review receipt missing.")
    raw, _ = history.recover_backup(backup_id, passphrase, local, cloud,
                                    expected_receipt=receipt)
    # Require two fully verified independent copies before native selection.
    for path in history._paths(local, cloud, backup_id):
        if history._id(history._read(path)) != backup_id:
            raise PermissionError("Both encrypted copies required before selection.")
    doc = {"format": FORMAT, "archive_sha256": hashlib.sha256(raw).hexdigest(),
           "receipt_sha256": transition._hash(receipt), "backup_id": backup_id,
           "rotation": None, "activation_authorized": False}
    current = load(address)
    if current is not None and current["rotation"] is not None:
        doc["rotation"] = current["rotation"]
    return _store(address, doc, receipt, expected_previous=current)


def recover_pinned(address: str, passphrase: str, local: Path, cloud: Path | None, *,
                   repair: bool = False) -> tuple[bytes, dict, dict]:
    if cloud is None and repair is not False:
        raise PermissionError("Cloud provider required for backup repair.")
    pin = load(address)
    receipt = device.load_review_receipt(address)
    if pin is None or receipt is None or transition._hash(receipt) != pin["receipt_sha256"]:
        raise PermissionError("Native recovery checkpoint or review unavailable.")
    raw, actual = history.recover_backup(pin["backup_id"], passphrase, local, cloud,
                                          expected_receipt=receipt)
    if hashlib.sha256(raw).hexdigest() != pin["archive_sha256"]:
        raise PermissionError("Backup does not match native archive digest.")
    if load(address) != pin or device.load_review_receipt(address) != receipt:
        raise PermissionError("Native recovery selection changed.")
    if repair is True:
        repaired=history.recover_backup(pin["backup_id"], passphrase, local, cloud,
                               expected_receipt=receipt, repair=True)
        if repaired!=(raw,actual) or load(address)!=pin or device.load_review_receipt(address)!=receipt:
            raise PermissionError("Native recovery selection changed during repair.")
    return raw, actual, pin


def pin_rotation(address: str, *, history_passphrase: str, rotation_passphrase: str,
                 revision: str, local: Path, cloud: Path, consent: bool = False) -> dict:
    if consent is not True:
        raise PermissionError("Explicit native rotation selection required.")
    raw, receipt, previous = recover_pinned(address, history_passphrase, local, cloud)
    staged = rotation.recover_staged_review(raw, receipt, revision,
        recovery_passphrase=rotation_passphrase, local_dir=local, cloud_dir=cloud)
    plan = staged["certificate"]["plan"]
    if address not in (plan["legacy_address"], plan["old_canonical_address"]):
        raise PermissionError("Staged rotation differs from selected member.")
    rotation.verify_staged_rotation(raw, receipt, staged, recovery_passphrase=rotation_passphrase,
                                    local_dir=local, cloud_dir=cloud, repair=False,
                                    require_both=True)
    doc = dict(previous, rotation={"revision": revision, "checkpoint": staged["checkpoint"],
                                   "staged_sha256": transition._hash(staged)})
    return _store(address, doc, receipt, expected_previous=previous)


def verify_pinned_rotation(address: str, *, history_passphrase: str, rotation_passphrase: str,
                           local: Path, cloud: Path, repair: bool = False) -> dict:
    raw, receipt, pin = recover_pinned(address, history_passphrase, local, cloud)
    selected = pin["rotation"]
    if selected is None:
        raise PermissionError("No independently selected rotation.")
    staged = rotation.recover_staged_review(raw, receipt, selected["revision"],
        recovery_passphrase=rotation_passphrase, local_dir=local, cloud_dir=cloud)
    if (staged["checkpoint"] != selected["checkpoint"]
            or transition._hash(staged) != selected["staged_sha256"]):
        raise PermissionError("Staged rotation differs from native checkpoint.")
    result = rotation.verify_staged_rotation(raw, receipt, staged, recovery_passphrase=rotation_passphrase,
                                              local_dir=local, cloud_dir=cloud, repair=False)
    if load(address) != pin or device.load_review_receipt(address) != receipt:
        raise PermissionError("Native recovery selection changed.")
    if repair is True:
        repaired=rotation.recover_staged_review(raw, receipt, selected["revision"],
            recovery_passphrase=rotation_passphrase, local_dir=local, cloud_dir=cloud, repair=True)
        if (transition._hash(repaired)!=selected["staged_sha256"]
                or load(address)!=pin or device.load_review_receipt(address)!=receipt):
            raise PermissionError("Native rotation selection changed during repair.")
        result=rotation.verify_staged_rotation(raw,receipt,repaired,
            recovery_passphrase=rotation_passphrase,local_dir=local,cloud_dir=cloud,
            repair=False,require_both=True)
    return dict(result, native_checkpoint_verified=True, activation_authorized=False)
