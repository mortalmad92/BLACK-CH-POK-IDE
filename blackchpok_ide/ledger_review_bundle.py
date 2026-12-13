# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-02 CHAIN-03 verify bounded exact archive reads and release temporary link before publication check.
"""Portable signed historical review archive. Never imports or activates state."""
from __future__ import annotations

import argparse
import base64
import binascii
import json
import os
from pathlib import Path
import tempfile

from . import ledger_audit as audit
from . import ledger_migration as migration
from . import swarm_mesh as mesh

FORMAT = "blackchpok-portable-history-review-v1"
FILENAME = "blackchpok-history.chpok-review.json"
MAX_BUNDLE_BYTES = ((audit.MAX_LEDGER_BYTES + 2) // 3) * 4 + 4096


def encode_bundle(raw: bytes, receipt: dict) -> bytes:
    if not migration.verify_review_receipt(raw, receipt):
        raise PermissionError("Verified historical receipt required.")
    return json.dumps({"format": FORMAT,
                       "ledger_base64": base64.b64encode(raw).decode("ascii"),
                       "receipt": receipt, "activation_authorized": False},
                      sort_keys=True, separators=(",", ":"), allow_nan=False).encode("ascii")


def decode_bundle(data: bytes) -> tuple[bytes, dict]:
    if type(data) is not bytes or not data or len(data) > MAX_BUNDLE_BYTES:
        raise ValueError("BUNDLE_SIZE_INVALID")
    try:
        doc = json.loads(data, object_pairs_hook=migration._unique_object,
                         parse_constant=migration._reject_constant)
        if (type(doc) is not dict
                or set(doc) != {"format", "ledger_base64", "receipt", "activation_authorized"}
                or doc["format"] != FORMAT or doc["activation_authorized"] is not False
                or type(doc["ledger_base64"]) is not str):
            raise ValueError()
        raw = base64.b64decode(doc["ledger_base64"], validate=True)
        if (len(raw) > audit.MAX_LEDGER_BYTES
                or base64.b64encode(raw).decode("ascii") != doc["ledger_base64"]
                or not migration.verify_review_receipt(raw, doc["receipt"])):
            raise ValueError()
        return raw, doc["receipt"]
    except (ValueError, TypeError, KeyError, UnicodeError, binascii.Error, RecursionError):
        raise ValueError("BUNDLE_INVALID_OR_UNVERIFIED") from None


def _read_bundle(path: Path) -> bytes:
    if not path.name.endswith(".chpok-review.json"):
        raise OSError("Review bundle unavailable.")
    from .skill_security import read_bounded_bytes
    return read_bounded_bytes(path,path.parent,limit=MAX_BUNDLE_BYTES)


def inspect_bundle(path: Path) -> dict:
    """Offline recovery check: validate exact bytes without restoring a live file."""
    result = {"format": "blackchpok-bundle-inspection-v1", "activation_authorized": False}
    try:
        raw, _ = decode_bundle(_read_bundle(Path(path)))
        state = migration.review_historical_state(raw)
        manifest, _ = migration.prepare_archive(raw)
        return {**result, "status": "VERIFIED_REVIEW_ONLY",
                "block_count": manifest["block_count"],
                "account_count": state["nonzero_balance_count"],
                "minted_micro_chpok": state["minted_micro_chpok"],
                "strict_audit_status": state["strict_audit_status"]}
    except (OSError, ValueError):
        return {**result, "status": "BLOCKED", "code": "BUNDLE_UNAVAILABLE_OR_INVALID"}


def _publish_new_bundle(folder: Path, data: bytes) -> Path:
    """Atomic no-overwrite publish via a same-filesystem hard link.

    Unsupported filesystems fail closed. A crash before publication may leave
    a temporary file; no existing archive is replaced or deleted.
    """
    folder = Path(folder)
    if not folder.is_dir() or folder.is_symlink():
        raise OSError("Review destination unavailable.")
    target = folder / FILENAME
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode="wb", dir=folder,
                                         prefix=".chpok-review-", delete=False) as stream:
            temporary = Path(stream.name)
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        os.link(temporary, target)
        temporary.unlink()
        temporary = None
        if _read_bundle(target) != data:
            raise OSError("Review bundle publication uncertain.")
        return target
    finally:
        if temporary is not None:
            try:
                temporary.unlink(missing_ok=True)
            except OSError:
                pass


def export_pinned_review(chain, folder: Path, *, consent: bool = False) -> Path:
    """Export only the current exact archive with its independently pinned receipt."""
    if (consent is not True or getattr(chain, "_isolated", False)
            or getattr(chain, "_force_non_owner", False)):
        raise PermissionError("Explicit historical export consent required.")
    from . import device_key_store as device
    with chain._lock, mesh._KEY_SYNC_LOCK:
        raw = migration._live_archive(chain)
        wallet = chain._read_wallet_data()
        if wallet.get("address") != chain.address or wallet.get("secret") != chain._secret:
            raise PermissionError("Active wallet identity mismatch.")
        receipt = device.require_review_receipt(chain.address, raw)
        data = encode_bundle(raw, receipt)
        if migration._live_archive(chain) != raw:
            raise PermissionError("Live history changed.")
        return _publish_new_bundle(folder, data)


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--verify", type=Path, required=True)
    result = inspect_bundle(parser.parse_args(argv).verify)
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0 if result["status"] == "VERIFIED_REVIEW_ONLY" else 2


if __name__ == "__main__":
    raise SystemExit(main())
