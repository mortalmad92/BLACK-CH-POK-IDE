# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-02 CHAIN-03 bounded exact wallet recovery reads, noncreating recovery CLI and selected archive recheck.
"""Offline encrypted historical recovery commands, without opening the IDE.

No command activates consensus, signs transactions or writes the live ledger.
Recovery phrases are read with getpass, never passed on the command line.
"""
from __future__ import annotations

import argparse
import hashlib
import getpass
import json
from pathlib import Path
import threading
from types import SimpleNamespace
import warnings

from . import device_key_store as device
from . import history_backup as history
from . import ledger_disk
from . import ledger_migration as migration
from . import migration_checkpoint as checkpoint
from . import member_rotation as rotation
from . import portable_key_vault as vault
from . import swarm_mesh as mesh

MODES = ("status", "readiness", "backup", "select-backup", "repair-unselected", "verify", "repair",
         "select-rotation", "verify-rotation", "repair-rotation", "extract")
MUTATING = {"backup", "select-backup", "repair-unselected", "repair", "select-rotation", "repair-rotation", "extract"}


def _read_wallet(local: Path) -> dict:
    policy = device.load_startup_policy(local)
    if policy is not None:
        cloud = mesh.find_desktop_gdrive_vault()
        if cloud is None:
            raise PermissionError("Configured vault unavailable.")
        return device.open_pinned_wallet_data(policy[0], local, cloud,
                                             wallet_only=True, require_pair=True)
    # No discovery, synchronization or wallet initialization.
    path = local / "chpok_wallet.key"
    from .skill_security import read_bounded_bytes
    raw=read_bounded_bytes(path,local,limit=vault._MAX_KEY_BYTES)
    vault._validate(raw, "wallet")
    return mesh._validate_key_bytes(raw, False)


def _wallet_address(local: Path, explicit: str | None) -> str:
    if explicit is not None:
        device._checkpoint_account(explicit)
        return explicit
    policy = device.load_startup_policy(local)
    address = policy[0] if policy is not None else _read_wallet(local)["address"]
    device._checkpoint_account(address)
    return address


def readiness(local: Path) -> dict:
    """Use a disposable disk-only identity view, never instantiate a live node."""
    path = local / "chpok_ledger.json"
    raw = ledger_disk.read_bytes(path)
    migration.prepare_archive(raw)
    wallet = _read_wallet(local)
    public = rotation._public(wallet["secret"])
    legacy = "chpok1" + hashlib.sha256(wallet["secret"].encode()).hexdigest()[:38]
    if wallet["address"] not in (legacy, mesh.address_from_pubkey(public)):
        raise PermissionError("Wallet derivation mismatch.")
    view = SimpleNamespace(chain_path=path,
        blocks=[mesh.ChpokBlock(**row) for row in ledger_disk.decode_rows(raw)],
        address=wallet["address"], _secret=wallet["secret"], public_key_hex=public,
        totp_secret="" if wallet.get("totp_secret_enc") else str(wallet.get("totp_secret") or ""),
        _lock=threading.RLock(), _read_wallet_data=lambda: wallet)
    result = migration.live_migration_readiness(view)
    if ledger_disk.read_bytes(path) != raw or _read_wallet(local) != wallet:
        raise PermissionError("Local recovery inputs changed.")
    result["identity_source"] = "DISK_WALLET_DERIVATION_NOT_RUNNING_NODE"
    return result


def _prompt(label: str) -> str:
    # getpass can fall back to visible input in a noninteractive terminal.
    # Refuse that fallback instead of risking an echoed recovery phrase.
    with warnings.catch_warnings():
        warnings.simplefilter("error", getpass.GetPassWarning)
        return getpass.getpass(label)


def status(local: Path, address: str) -> dict:
    receipt = device.load_review_receipt(address)
    pin = checkpoint.load(address)
    try:
        raw = ledger_disk.read_bytes(local / "chpok_ledger.json")
        manifest, audit = migration.prepare_archive(raw)
        if receipt is None:
            review, ledger_status = "MISSING", "PRESENT_UNREVIEWED"
        elif migration.verify_review_receipt(raw, receipt):
            review, ledger_status = "MATCH", "PRESENT_REVIEWED"
        else:
            review, ledger_status = "MISMATCH", "PRESENT_REVIEW_MISMATCH"
        matches = pin is not None and manifest["archive_sha256"] == pin["archive_sha256"]
        audit_code = audit["code"]
    except FileNotFoundError:
        review, matches, audit_code = "LEDGER_UNAVAILABLE_OR_INVALID", False, "LEDGER_UNAVAILABLE_OR_INVALID"
        ledger_status = "MISSING_RECOVERY_REQUIRED"
    except (OSError, ValueError, OverflowError, RecursionError):
        review, matches, audit_code = "LEDGER_UNAVAILABLE_OR_INVALID", False, "LEDGER_UNAVAILABLE_OR_INVALID"
        ledger_status = "UNAVAILABLE_OR_INVALID"
    else:
        # Like readiness() and recover_pinned(), reject a changed input
        # rather than returning a mixed-time authenticated snapshot.
        if ledger_disk.read_bytes(local / "chpok_ledger.json") != raw:
            raise PermissionError("Historical recovery inputs changed.")
    if device.load_review_receipt(address) != receipt or checkpoint.load(address) != pin:
        raise PermissionError("Historical recovery selection changed.")
    return {"status": "REVIEW_ONLY", "receipt_status": review, "ledger_status": ledger_status,
            "backup_selected": pin is not None,
            "selected_archive_matches_live": matches,
            "rotation_selected": pin is not None and pin["rotation"] is not None,
            "strict_audit_code": audit_code, "activation_authorized": False}


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=MODES)
    parser.add_argument("--wallet", help="Explicit existing wallet address for offline recovery")
    parser.add_argument("--backup-id", help="Previously recorded encrypted backup identifier")
    parser.add_argument("--revision", help="Explicit staged rotation revision")
    parser.add_argument("--destination", type=Path, help="Existing private extraction directory")
    parser.add_argument("--consent", action="store_true", help="Authorize the specified recovery-only operation")
    args = parser.parse_args(argv)
    if args.mode == "readiness" and args.wallet is not None:
        parser.error("Readiness uses only the current disk wallet.")
    if args.mode in MUTATING and not args.consent:
        parser.error("Explicit --consent is required for this recovery-only operation.")
    if args.mode in ("select-backup", "repair-unselected") and not args.backup_id:
        parser.error("--backup-id is required.")
    if args.mode == "select-rotation" and not args.revision:
        parser.error("--revision is required.")
    if args.mode == "extract" and args.destination is None:
        parser.error("--destination is required; extracted history is plaintext.")
    try:
        local=mesh.default_chain_dir(create=False)
        if not local.is_dir():
            raise OSError("Existing recovery directory unavailable.")
        if args.mode == "readiness":
            print(json.dumps(readiness(local), indent=2, sort_keys=True))
            return 0
        address = _wallet_address(local, args.wallet)
        if args.mode == "status":
            result = status(local, address)
        else:
            cloud = mesh.find_desktop_gdrive_vault()
            if cloud is None and args.mode != "verify":
                raise PermissionError("Configured vault unavailable.")
            if args.mode == "backup" and checkpoint.load(address) is not None:
                raise PermissionError("A backup is already selected; verify or repair it.")
            phrase = _prompt("Historical backup recovery phrase: ")
            if args.mode == "backup":
                if phrase != _prompt("Repeat historical backup recovery phrase: "):
                    raise ValueError("Passphrase confirmation mismatch.")
                raw = ledger_disk.read_bytes(local / "chpok_ledger.json")
                receipt = device.require_review_receipt(address, raw)
                backup_id = history.create_backup(raw, receipt, phrase, local, cloud, consent=True)
                # This identifier is public recovery metadata, not a key. If
                # pinning fails, keep the copies and allow explicit selection.
                print(json.dumps({"status": "BACKUP_COPIES_CREATED", "backup_id": backup_id,
                                  "activation_authorized": False}), flush=True)
                if ledger_disk.read_bytes(local / "chpok_ledger.json") != raw:
                    raise PermissionError("Historical ledger changed.")
                checkpoint.pin_backup(address, backup_id, phrase, local, cloud, consent=True)
                result = {"status": "BACKUP_SELECTED"}
            elif args.mode == "select-backup":
                checkpoint.pin_backup(address, args.backup_id, phrase, local, cloud, consent=True)
                result = {"status": "BACKUP_SELECTED"}
            elif args.mode == "repair-unselected":
                # A crash during two-copy creation may leave only one copy.
                # Recover exactly the manually selected signed archive first;
                # do not change the native selection automatically.
                receipt = device.load_review_receipt(address)
                if receipt is None:
                    raise PermissionError("Historical receipt missing.")
                pin = checkpoint.load(address)
                if pin is not None and pin["backup_id"] != args.backup_id:
                    raise PermissionError("A different backup is already selected.")
                history.recover_backup(args.backup_id,phrase,local,cloud,
                                       expected_receipt=receipt,repair=True)
                if checkpoint.load(address)!=pin or device.load_review_receipt(address)!=receipt:
                    raise PermissionError("Recovery selection changed.")
                result = {"status": "BACKUP_COPIES_VERIFIED", "selection_changed": False}
            elif args.mode in ("verify", "repair"):
                raw, receipt, pin = checkpoint.recover_pinned(address, phrase, local, cloud,
                                                        repair=args.mode == "repair")
                copies = history.verified_copy_count(local, cloud, pin["backup_id"])
                if (copies == 0 or (args.mode == "repair" and copies != 2)
                        or checkpoint.load(address) != pin
                        or device.load_review_receipt(address) != receipt):
                    raise PermissionError("Recovery copies or selection changed.")
                result = {"status": ("BACKUP_LOCAL_VERIFIED_CLOUD_UNAVAILABLE" if cloud is None
                                     else "BACKUP_VERIFIED" if copies == 2 else "BACKUP_COPY_MISSING"),
                          "block_count": len(ledger_disk.decode_rows(raw)),
                          "verified_copies": copies, "native_checkpoint_verified": True,
                          "cloud_copy_checked": cloud is not None}
            elif args.mode == "extract":
                _,receipt,pin=checkpoint.recover_pinned(address,phrase,local,cloud)
                if checkpoint.load(address)!=pin or device.load_review_receipt(address)!=receipt:
                    raise PermissionError("Recovery selection changed.")
                history.extract_for_review(pin["backup_id"], phrase, local, cloud,
                    args.destination, expected_receipt=receipt, consent=True)
                result = {"status": "PLAINTEXT_REVIEW_COPY_EXTRACTED"}
            else:
                rotation_phrase = _prompt("Staged MEMBER recovery phrase: ")
                if args.mode == "select-rotation":
                    checkpoint.pin_rotation(address, history_passphrase=phrase,
                        rotation_passphrase=rotation_phrase, revision=args.revision,
                        local=local, cloud=cloud, consent=True)
                    result = {"status": "ROTATION_SELECTED"}
                else:
                    result = checkpoint.verify_pinned_rotation(address, history_passphrase=phrase,
                        rotation_passphrase=rotation_phrase, local=local, cloud=cloud,
                        repair=args.mode == "repair-rotation")
        print(json.dumps(dict(result, activation_authorized=False), indent=2, sort_keys=True))
        return 0
    except (OSError, RuntimeError, ValueError, TypeError, KeyError, OverflowError, RecursionError, getpass.GetPassWarning, EOFError):
        print(json.dumps({"status": "BLOCKED", "code": "RECOVERY_OPERATION_REFUSED",
                          "activation_authorized": False}))
        return 2
    except KeyboardInterrupt:
        return 130


if __name__ == "__main__":
    raise SystemExit(main())
