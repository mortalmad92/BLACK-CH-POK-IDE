"""Offline historical archive review; NOT a consensus or activation mechanism."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re

from . import ledger_audit as audit
from . import swarm_mesh as mesh

DOMAIN = "BLACKCHPOK:LEGACY-ARCHIVE-ATTESTATION:v1"
PURPOSE = "ARCHIVE_ONLY_NO_STATE_AUTHORIZATION"


def _unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("Duplicate JSON key")
        result[key] = value
    return result


def _reject_constant(value):
    raise ValueError("Non-finite JSON constant")


def prepare_archive(raw: bytes) -> tuple[dict, dict]:
    """Bind the exact archive bytes, not a normalized or rewritten history.

    A successful preparation establishes only structural integrity. It neither
    authenticates legacy transactions nor approves balances, governance, 2FA,
    or owner startup. No wallet, key provider or disk writer is involved.
    """
    if type(raw) is not bytes or not raw or len(raw) > audit.MAX_LEDGER_BYTES:
        raise ValueError("ARCHIVE_SIZE_INVALID")
    try:
        rows = json.loads(raw, object_pairs_hook=_unique_object,
                          parse_constant=_reject_constant)
        if not isinstance(rows, list) or not rows:
            raise ValueError("Invalid rows")
        if not all(audit._valid_shape(row) for row in rows):
            raise ValueError("Invalid block")
        blocks = [mesh.ChpokBlock(**row) for row in rows]
        verifier = mesh.BlackChpokChain.__new__(mesh.BlackChpokChain)
        verifier._isolated = False
        if not verifier.verify_chain(blocks):
            raise ValueError("Invalid chain links")
        if any(b.index != i or (b.sender == "GENESIS") != (i == 0)
               or min(b.amount_chpok, b.fee_treasury, b.burned_chpok, b.tokens_computed) < 0
               for i, b in enumerate(blocks)):
            raise ValueError("Invalid block position or value")
        genesis = blocks[0]
        if (genesis.prev_hash != "0"*64 or genesis.recipient != mesh.OWNER_TREASURY_ADDRESS
                or genesis.amount_chpok not in (0.0, 1_000_000.0)
                or genesis.fee_treasury or genesis.burned_chpok):
            raise ValueError("Invalid genesis")
        if len({b.block_hash for b in blocks}) != len(blocks):
            raise ValueError("Duplicate blocks")
    except (ValueError, TypeError, OverflowError, AttributeError, RecursionError):
        raise ValueError("ARCHIVE_STRUCTURE_INVALID") from None
    report = audit.audit_blocks(blocks)
    if report["code"] in ("HASH_LINK_INVALID", "LEDGER_VALIDATION_ERROR"):
        raise ValueError("ARCHIVE_AUDIT_UNAVAILABLE")
    manifest = {
        "domain": DOMAIN,
        "purpose": PURPOSE,
        "owner_public_key": mesh.OWNER_PUBLIC_KEY_HEX,
        "archive_sha256": hashlib.sha256(raw).hexdigest(),
        "genesis_hash": genesis.block_hash,
        "tip_hash": blocks[-1].block_hash,
        "block_count": len(blocks),
    }
    return manifest, report


def archive_message(manifest: dict) -> str:
    """Domain-separated message; never valid as a transaction signature."""
    return DOMAIN + ":" + json.dumps(manifest, sort_keys=True, separators=(",", ":"),
                                     ensure_ascii=True, allow_nan=False)


def verify_archive_attestation(raw: bytes, manifest: dict, signature: str) -> bool:
    """Verify only an archive attestation against the built-in canonical key.

    A true result is not authorization to import a ledger or grant a role.
    The caller cannot select a different public key.
    """
    try:
        expected, _ = prepare_archive(raw)
        if type(manifest) is not dict or archive_message(manifest) != archive_message(expected):
            return False
        if not isinstance(signature, str) or not re.fullmatch(r"[0-9a-f]{128}", signature):
            return False
        return bool(mesh.verify_governance_command(archive_message(expected), signature))
    except (ValueError, TypeError, OverflowError, AttributeError, RecursionError):
        return False


def review_file(path: Path) -> dict:
    """Return only redacted review status; do not expose archive fingerprints."""
    result = {"format": "blackchpok-archive-review-v1", "status": "BLOCKED",
              "activation_authorized": False, "attestation_created": False}
    path = Path(path)
    try:
        if path.name != "chpok_ledger.json" or path.is_symlink() or not path.is_file():
            raise OSError("Invalid archive path")
        with path.open("rb") as stream:
            raw = stream.read(audit.MAX_LEDGER_BYTES + 1)
        manifest, report = prepare_archive(raw)
    except OSError:
        return {**result, "code": "ARCHIVE_UNAVAILABLE"}
    except ValueError as exc:
        return {**result, "code": str(exc)}
    return {**result, "status": "REVIEW_REQUIRED", "code": "ARCHIVE_PREPARED",
            "block_count": manifest["block_count"], "strict_audit_code": report["code"],
            "strict_audit_status": report["status"],
            "state_review_required": True, "owner_confirmation_required": True}


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ledger", type=Path, required=True)
    result = review_file(parser.parse_args(argv).ledger)
    print(json.dumps(result, indent=2, sort_keys=True))
    # No preparation is an activation approval.
    return 0 if result["status"] == "REVIEW_REQUIRED" else 2


if __name__ == "__main__":
    raise SystemExit(main())
