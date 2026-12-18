# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: CHAIN-03 SEC-02 stable bounded canonical ledger read and redacted diagnostic validation.
"""Read-only, redacted historical ledger diagnostic. No wallet or native store access."""
from __future__ import annotations

import argparse
from dataclasses import fields
import json
import math
from pathlib import Path
import re
import stat

from . import swarm_mesh as mesh

MAX_LEDGER_BYTES = 64 * 1024 * 1024
_FIELD_NAMES = {field.name for field in fields(mesh.ChpokBlock)}
_TEXT_FIELDS = ("prev_hash", "sender", "recipient", "gpu_fingerprint", "signature", "block_hash")
_NUMERIC_FIELDS = ("timestamp", "amount_chpok", "fee_treasury", "burned_chpok")


def _report(code: str, *, count: int = 0, first: int | None = None, **counts) -> dict:
    return {"format": "blackchpok-ledger-audit-v1",
            "status": "PASS" if code == "OK" else "BLOCKED",
            "code": code, "block_count": count, "first_block": first,
            **counts}


def _valid_shape(item: dict) -> bool:
    return (isinstance(item, dict) and set(item) == _FIELD_NAMES
            and type(item["index"]) is int and type(item["tokens_computed"]) is int
            and all(isinstance(item[k], str) for k in _TEXT_FIELDS)
            and all(type(item[k]) in (int, float) and math.isfinite(item[k]) for k in _NUMERIC_FIELDS))


def _safe_reason(reason: str) -> str:
    # Never expose validator messages containing arbitrary ledger text.
    for prefix, code in (
        ("Missing Ed25519 signature", "LEGACY_OR_MISSING_SIGNATURE"),
        ("Invalid Owner Ed25519 signature", "OWNER_SIGNATURE_INVALID"),
        ("Invalid CHPOK_GOVERNANCE", "GOVERNANCE_AUTHORIZATION_INVALID"),
        ("Malformed Ed25519", "SIGNATURE_FORMAT_INVALID"),
        ("Malformed Owner Ed25519", "SIGNATURE_FORMAT_INVALID"),
        ("Invalid Ed25519 signature", "MEMBER_SIGNATURE_INVALID"),
        ("TX pubkey/sender mismatch", "MEMBER_ADDRESS_MISMATCH"),
        ("PoI pubkey/recipient mismatch", "POI_ADDRESS_MISMATCH"),
        ("Owner signature used", "OWNER_ADDRESS_MISMATCH"),
        ("Missing GPU allocation proof", "LEGACY_POI_ALLOCATION_MISSING"),
        ("Invalid authenticator binding", "BINDING_FIELDS_INVALID"),
        ("Malformed authenticator binding", "BINDING_FORMAT_INVALID"),
        ("Authenticator binding downgrade", "BINDING_DOWNGRADE_OR_REPLACEMENT"),
        ("Consensus 2FA proof", "TRANSACTION_BINDING_PROOF_INVALID"),
        ("Double-spend", "BALANCE_AUDIT_FAILED"),
        ("Hard cap exceeded", "SUPPLY_CAP_EXCEEDED"),
        ("Invalid genesis", "GENESIS_INVALID"),
        ("Invalid block position", "BLOCK_POSITION_INVALID"),
        ("Replay/Duplicate", "REPLAY_OR_DUPLICATE"),
    ):
        if reason.startswith(prefix):
            return code
    return "LEDGER_SECURITY_REJECTED"


def audit_blocks(blocks: list[mesh.ChpokBlock]) -> dict:
    """Use the actual live-network validator, without constructing a wallet."""
    if not blocks:
        return _report("EMPTY_LEDGER")
    if type(blocks) is not list or any(type(b) is not mesh.ChpokBlock for b in blocks):
        return _report("BLOCK_FORMAT_INVALID")
    counts = dict(legacy_signatures=0, owner_noncanonical_public_keys=0,
                  legacy_2fa_bindings=0, v2_2fa_bindings=0,
                  poi_without_allocation=0)
    try:
        for i, b in enumerate(blocks):
            sig = b.signature.partition("|2FA:")[0]
            if i and not sig.startswith(("ed25519:", "owner_ed25519:")):
                counts["legacy_signatures"] += 1
            if sig.startswith("owner_ed25519:"):
                parts = sig.split(":", 2)
                if len(parts) != 3 or parts[1] != mesh.OWNER_PUBLIC_KEY_HEX:
                    counts["owner_noncanonical_public_keys"] += 1
            if b.recipient == "CHPOK_2FA_BIND":
                if b.gpu_fingerprint.startswith("2FA_COMMIT:"):
                    counts["legacy_2fa_bindings"] += 1
                elif b.gpu_fingerprint.startswith("2FA_COMMIT_V2:"):
                    counts["v2_2fa_bindings"] += 1
            if b.sender == "COINBASE_POI" and not re.search(r"\|ALLOC:(\d{1,3})%", b.gpu_fingerprint):
                counts["poi_without_allocation"] += 1
        verifier = mesh.BlackChpokChain.__new__(mesh.BlackChpokChain)
        verifier._isolated = False
        # Report a broken hash link by position, without including any hash.
        for i, b in enumerate(blocks):
            expected = verifier._compute_hash(b.index, b.timestamp, b.prev_hash, b.sender,
                b.recipient, b.amount_chpok, b.fee_treasury, b.burned_chpok,
                b.gpu_fingerprint, b.tokens_computed, b.signature)
            if b.block_hash != expected or (i and b.prev_hash != blocks[i-1].block_hash):
                return _report("HASH_LINK_INVALID", count=len(blocks), first=i, **counts)
        ok, reason = verifier.validate_ledger_security(blocks)
        if ok:
            return _report("OK", count=len(blocks), **counts)
        match = re.search(r" at #(\d+)$", reason)
        first = int(match.group(1)) if match and int(match.group(1)) < len(blocks) else None
        return _report(_safe_reason(reason), count=len(blocks), first=first, **counts)
    except Exception:
        return _report("LEDGER_VALIDATION_ERROR", count=len(blocks), **counts)



# Detailed output is opt-in and bounded. Only fixed labels and positions
# leave this process; the embedded key is used for diagnosis, not trust.
MAX_DETAIL_BLOCKS = 256


def _block_detail(position: int, b: mesh.ChpokBlock) -> dict:
    if b.sender == "GENESIS":
        kind = "GENESIS"
    elif b.recipient == "CHPOK_GOVERNANCE":
        kind = "GOVERNANCE"
    elif b.recipient == "CHPOK_2FA_BIND":
        kind = "AUTHENTICATOR_BINDING"
    elif b.sender == "OWNER_MINT":
        kind = "OWNER_MINT"
    elif b.sender == "COINBASE_POI":
        kind = "PROOF_OF_INFERENCE"
    elif b.recipient == "CHPOK_GLOBAL_CHAT":
        kind = "CHAT"
    elif b.sender == mesh.OWNER_TREASURY_ADDRESS:
        kind = "TREASURY_TRANSFER"
    elif b.sender.startswith("chpok1"):
        kind = "MEMBER_TRANSFER"
    else:
        kind = "OTHER"

    main, _, _ = b.signature.partition("|2FA:")
    prefix, _, rest = main.partition(":")
    key_match = "NOT_APPLICABLE"
    member_address = "NOT_APPLICABLE"
    key_shape = "NOT_APPLICABLE"
    signature_shape = "NOT_APPLICABLE"
    verification = "NOT_CHECKED"
    historical_message = "NOT_CHECKED"
    if prefix in ("ed25519", "owner_ed25519"):
        scheme = "OWNER_ED25519" if prefix == "owner_ed25519" else "MEMBER_ED25519"
        pub, sep, sig = rest.partition(":")
        valid_pub = bool(re.fullmatch(r"[0-9a-fA-F]{64}", pub))
        valid_sig = bool(re.fullmatch(r"[0-9a-fA-F]{128}", sig))
        key_shape = "HEX_64" if valid_pub else ("MISSING" if not pub else "OTHER")
        signature_shape = "HEX_128" if valid_sig else (
            "HEX_64" if re.fullmatch(r"[0-9a-fA-F]{64}", sig) else ("MISSING" if not sig else "OTHER"))
        if prefix == "owner_ed25519":
            key_match = ("CANONICAL" if pub == mesh.OWNER_PUBLIC_KEY_HEX else
                         "NONCANONICAL" if valid_pub else "MALFORMED")
        if not sep or not valid_pub or not valid_sig:
            verification = "MALFORMED"
        else:
            # Verify the signature with its stated key under the *current*
            # message format. A valid result is NOT owner authorization.
            try:
                if kind == "GOVERNANCE":
                    message = (f"TX:{b.index}:{b.prev_hash}:{b.sender}:"
                               f"CHPOK_GOVERNANCE:0.0:0.0:0.0:{b.gpu_fingerprint}")
                elif kind == "PROOF_OF_INFERENCE":
                    message = (f"POI:{b.index}:{b.prev_hash}:{b.recipient}:"
                               f"{float(b.amount_chpok)}:{float(b.fee_treasury)}:"
                               f"{float(b.burned_chpok)}:{int(b.tokens_computed)}")
                elif kind == "AUTHENTICATOR_BINDING":
                    message = mesh._2fa_binding_signature_message(
                        b.index, b.prev_hash, b.sender, b.gpu_fingerprint)
                else:
                    message = (f"TX:{b.index}:{b.prev_hash}:{b.sender}:{b.recipient}:"
                               f"{float(b.amount_chpok)}:{float(b.fee_treasury)}:"
                               f"{float(b.burned_chpok)}")
                verification = ("VALID_WITH_EMBEDDED_KEY" if
                                mesh.verify_ed25519_signature(pub, message, sig)
                                else "INVALID_CURRENT_MESSAGE")
                if prefix == "ed25519":
                    expected_address = b.recipient if kind == "PROOF_OF_INFERENCE" else b.sender
                    member_address = ("MATCH" if mesh.address_from_pubkey(pub) == expected_address
                                      else "MISMATCH")
                if prefix == "owner_ed25519" and kind == "GOVERNANCE":
                    # Historical governance signed the transaction without its
                    # parameter payload. Diagnostic only: never authorization.
                    legacy_message = (f"TX:{b.index}:{b.prev_hash}:{b.sender}:"
                                      "CHPOK_GOVERNANCE:0.0:0.0:0.0")
                    historical_message = ("VALID_WITH_EMBEDDED_KEY" if
                        mesh.verify_ed25519_signature(pub, legacy_message, sig)
                        else "INVALID_HISTORICAL_MESSAGE")
            except (TypeError, ValueError, OverflowError, AttributeError):
                verification = "UNVERIFIABLE"
    elif not main:
        scheme = "MISSING"
    elif re.fullmatch(r"[0-9a-fA-F]{64}", main):
        scheme = "LEGACY_HEX_64"
    elif re.fullmatch(r"[0-9a-fA-F]{128}", main):
        scheme = "LEGACY_HEX_128"
    else:
        scheme = "LEGACY_OTHER"

    binding = "NOT_APPLICABLE"
    if kind == "AUTHENTICATOR_BINDING":
        try:
            version, _ = mesh._parse_2fa_binding_payload(b.gpu_fingerprint)
            binding = "V2" if version == 2 else "V1"
        except (TypeError, ValueError):
            binding = "INVALID"
    return {"position": position, "kind": kind, "signature_format": scheme,
            "owner_key": key_match, "embedded_key_verification": verification,
            "binding": binding, "member_address": member_address,
            "public_key_shape": key_shape, "signature_shape": signature_shape,
            "historical_governance_message": historical_message}


def _add_details(report: dict, blocks: list[mesh.ChpokBlock]) -> dict:
    # A bounded diagnostic cannot be mistaken for a full independent audit.
    report["details"] = [_block_detail(i, b) for i, b in
                         enumerate(blocks[:MAX_DETAIL_BLOCKS])]
    report["details_truncated"] = len(blocks) > MAX_DETAIL_BLOCKS
    return report


def audit_file(path: Path, *, details: bool = False) -> dict:
    """Read only the canonical ledger filename; never inspect other files."""
    path = Path(path)
    if path.name!="chpok_ledger.json":
        return _report("LEDGER_FILE_UNAVAILABLE")
    try:
        info=path.lstat()
        if not stat.S_ISREG(info.st_mode) or getattr(info,"st_file_attributes",0)&0x400:
            return _report("LEDGER_FILE_UNAVAILABLE")
        if info.st_size>MAX_LEDGER_BYTES:
            return _report("LEDGER_TOO_LARGE")
        from .ledger_disk import _unique,_constant,read_bytes
        raw=read_bytes(path)
        rows = json.loads(raw, object_pairs_hook=_unique, parse_constant=_constant)
        if not isinstance(rows, list):
            return _report("LEDGER_FORMAT_INVALID")
        for i, item in enumerate(rows):
            if not _valid_shape(item):
                return _report("BLOCK_FORMAT_INVALID", count=len(rows), first=i)
        blocks = [mesh.ChpokBlock(**item) for item in rows]
        report = audit_blocks(blocks)
        return _add_details(report, blocks) if details else report
    except (ValueError, TypeError, OverflowError, RecursionError):
        return _report("LEDGER_FORMAT_INVALID")
    except OSError:
        return _report("LEDGER_FILE_UNAVAILABLE")


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ledger", type=Path, required=True)
    parser.add_argument("--details", action="store_true", help="Report bounded, redacted per-block format diagnostics")
    args = parser.parse_args(argv)
    result = audit_file(args.ledger, details=args.details)
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0 if result["status"] == "PASS" else 2


if __name__ == "__main__":
    raise SystemExit(main())
