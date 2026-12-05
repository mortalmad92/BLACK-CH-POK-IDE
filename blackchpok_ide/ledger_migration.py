"""Offline historical archive review; NOT a consensus or activation mechanism."""
from __future__ import annotations

import argparse
import hashlib
from decimal import Decimal, InvalidOperation
import math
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



def _units(value) -> int:
    """Exact six-decimal accounting; do not round an unsupported legacy value."""
    # Bound before conversion to avoid enormous integer operations.
    amount = Decimal(str(value))
    if not amount.is_finite() or amount < 0 or amount > Decimal(str(mesh.MAX_SUPPLY_CHPOK)):
        raise ValueError("STATE_AMOUNT_INVALID")
    scaled = amount * 1_000_000
    if scaled != scaled.to_integral_value():
        raise ValueError("STATE_PRECISION_UNSUPPORTED")
    return int(scaled)


def _legacy_governance_shape(block: mesh.ChpokBlock) -> bool:
    """Syntax/range review only. Never apply unauthenticated parameters."""
    try:
        if not block.gpu_fingerprint.startswith("GOV:"):
            return False
        pairs = [part.split("=", 1) for part in block.gpu_fingerprint[4:].split(":")]
        fields = dict(pairs)
        if len(fields) != len(pairs) or not {"w", "t", "b"} <= fields.keys():
            return False
        if not fields.keys() <= {"w", "t", "b", "r", "v", "cf"}:
            return False
        values = {k: float(v) for k, v in fields.items()}
        if not all(math.isfinite(v) for v in values.values()):
            return False
        if not all(0 <= values[k] <= 100 for k in ("w", "t", "b")):
            return False
        if abs(sum(values[k] for k in ("w", "t", "b")) - 100) > 0.05:
            return False
        return (0.0001 <= values.get("r", 0.5) <= 5
                and values.get("v", 6) >= 6 and values.get("cf", 0.0000034) >= 0.0000001)
    except (TypeError, ValueError, OverflowError):
        return False


def _reconstruct_historical_state(raw: bytes, *, include_accounts: bool = False) -> dict:
    """Reconstruct untrusted accounting; never grant authority or import state."""
    manifest, strict = prepare_archive(raw)
    rows = json.loads(raw)
    blocks = [mesh.ChpokBlock(**row) for row in rows]
    balances: dict[str, int] = {}
    minted = burned = 0
    bindings: dict[str, tuple[int, str]] = {}
    issues = []
    issue_count = 0
    governance = 0

    def issue(position, code):
        nonlocal issue_count
        issue_count += 1
        if len(issues) < 256:
            issues.append({"position": position, "code": code})

    def credit(address, amount):
        if amount:
            balances[address] = balances.get(address, 0) + amount

    for i, b in enumerate(blocks):
        try:
            amt, fee, burn = (_units(v) for v in (b.amount_chpok, b.fee_treasury, b.burned_chpok))
        except (ValueError, InvalidOperation):
            issue(i, "STATE_AMOUNT_OR_PRECISION_INVALID")
            break
        gross = amt + fee + burn
        if b.sender in (mesh.TEST_SIMULATION_CLIENT_ADDRESS,) or b.recipient == mesh.TEST_SIMULATION_CLIENT_ADDRESS:
            issue(i, "SIMULATION_ADDRESS")
            break
        if b.recipient in ("CHPOK_GOVERNANCE", "CHPOK_2FA_BIND", "CHPOK_GLOBAL_CHAT"):
            # Control events must never carry monetary credits into pseudo-addresses.
            if amt or (b.recipient != "CHPOK_GLOBAL_CHAT" and (fee or burn or b.tokens_computed)):
                issue(i, "CONTROL_EVENT_VALUE_INVALID")
                break
            if not b.sender.startswith("chpok1"):
                issue(i, "CONTROL_EVENT_SENDER_INVALID")
                break
            if b.recipient == "CHPOK_GOVERNANCE":
                governance += 1
                if not _legacy_governance_shape(b):
                    issue(i, "GOVERNANCE_PAYLOAD_INVALID")
                try:
                    mesh.BlackChpokChain._governance_params(b)
                except (ValueError, TypeError, KeyError, AttributeError, OverflowError):
                    issue(i, "GOVERNANCE_NOT_AUTHENTICATED")
            elif b.recipient == "CHPOK_2FA_BIND":
                try:
                    version, commitment = mesh._parse_2fa_binding_payload(b.gpu_fingerprint)
                    old = bindings.get(b.sender)
                    if old and (old[0] == 2 and version != 2 or old[1] != commitment):
                        issue(i, "BINDING_CONFLICT")
                    bindings[b.sender] = (version, commitment)
                    detail = audit._block_detail(i, b)
                    if version == 1:
                        issue(i, "BINDING_V1_COMMITMENT_NOT_SIGNED")
                    if (detail["embedded_key_verification"] != "VALID_WITH_EMBEDDED_KEY"
                            or detail["member_address"] != "MATCH"):
                        issue(i, "BINDING_IDENTITY_UNVERIFIED")
                except (ValueError, TypeError):
                    issue(i, "BINDING_INVALID")
        elif not b.recipient.startswith("chpok1"):
            issue(i, "RECIPIENT_UNSUPPORTED")
            break
        if b.sender in ("GENESIS", "OWNER_MINT", "COINBASE_POI"):
            minted += gross
            if minted > _units(mesh.MAX_SUPPLY_CHPOK):
                issue(i, "SUPPLY_CAP_EXCEEDED")
                break
            credit(b.recipient, amt)
        elif b.sender.startswith("chpok1"):
            if b.sender == b.recipient or balances.get(b.sender, 0) < gross:
                issue(i, "SELF_TRANSFER_OR_INSUFFICIENT_BALANCE")
                break
            credit(b.sender, -gross)
            credit(b.recipient, amt)
        else:
            issue(i, "SENDER_UNSUPPORTED")
            break
        credit(mesh.OWNER_TREASURY_ADDRESS, fee)
        burned += burn
    else:
        # Complete arithmetic, not a determination of historical legitimacy.
        conserved = sum(balances.values()) == minted - burned
        result = {"accounting_status": "RECONSTRUCTED_UNTRUSTED" if conserved else "BLOCKED",
                "minted_micro_chpok": minted, "burned_micro_chpok": burned,
                "circulating_micro_chpok": sum(balances.values()),
                "treasury_micro_chpok": balances.get(mesh.OWNER_TREASURY_ADDRESS, 0),
                "balance_conserved": conserved,
                "nonzero_balance_count": sum(v != 0 for v in balances.values()),
                "governance_event_count": governance, "binding_count": len(bindings),
                "issues": issues, "issues_truncated": issue_count > len(issues),
                "strict_audit_status": strict["status"], "state_authorized": False}
        if include_accounts and conserved:
            result["accounts"] = dict(sorted((address, value) for address, value in balances.items() if value))
        return result
    return {"accounting_status": "BLOCKED", "issues": issues,
            "issues_truncated": issue_count > len(issues), "strict_audit_status": strict["status"],
            "state_authorized": False}



def review_historical_state(raw: bytes) -> dict:
    """Public diagnostic never includes account identifiers."""
    return _reconstruct_historical_state(raw)


STATE_DOMAIN = "BLACKCHPOK:LEGACY-STATE-PROPOSAL:v1"
STATE_PURPOSE = "REVIEW_ONLY_NOT_CONSENSUS_ACTIVATION"


def prepare_state_proposal(raw: bytes) -> dict:
    """Bind an untrusted monetary snapshot to an exact archive for local review.

    No address remapping, legacy governance, or legacy authenticator commitment
    is implicitly accepted. This is NOT a network checkpoint.
    """
    archive, strict = prepare_archive(raw)
    state = _reconstruct_historical_state(raw, include_accounts=True)
    if (state["accounting_status"] != "RECONSTRUCTED_UNTRUSTED"
            or state["issues_truncated"]):
        raise ValueError("STATE_PROPOSAL_UNAVAILABLE")
    accounts = state.pop("accounts")
    return {
        "domain": STATE_DOMAIN,
        "purpose": STATE_PURPOSE,
        "archive": archive,
        "accounts_micro_chpok": accounts,
        "minted_micro_chpok": state["minted_micro_chpok"],
        "burned_micro_chpok": state["burned_micro_chpok"],
        "strict_audit_code": strict["code"],
        "historical_issues": state["issues"],
        "strict_audit_passed": strict["status"] == "PASS",
        "address_policy": "PRESERVE_NO_AUTOMATIC_REMAP",
        "governance_policy": "REAUTHORIZE_SEPARATELY",
        "authenticator_policy": "PRESERVE_ACCESS_REQUIRE_SEPARATE_PROOF",
        "activation_authorized": False,
    }


def state_proposal_message(proposal: dict) -> str:
    return STATE_DOMAIN + ":" + json.dumps(proposal, sort_keys=True, separators=(",", ":"),
                                           ensure_ascii=True, allow_nan=False)


def verify_state_proposal_attestation(raw: bytes, proposal: dict, signature: str) -> bool:
    """Authenticate review of this exact proposal; never authorize migration."""
    try:
        expected = prepare_state_proposal(raw)
        if type(proposal) is not dict or state_proposal_message(proposal) != state_proposal_message(expected):
            return False
        if not isinstance(signature, str) or not re.fullmatch(r"[0-9a-f]{128}", signature):
            return False
        return bool(mesh.verify_governance_command(state_proposal_message(expected), signature))
    except (ValueError, TypeError, OverflowError, AttributeError, RecursionError):
        return False



def _live_archive(chain) -> bytes:
    path = Path(chain.chain_path)
    if path.name != "chpok_ledger.json" or path.is_symlink() or not path.is_file():
        raise PermissionError("Live ledger unavailable.")
    with path.open("rb") as stream:
        raw = stream.read(audit.MAX_LEDGER_BYTES + 1)
    prepare_archive(raw)
    if [mesh.ChpokBlock(**row) for row in json.loads(raw)] != chain.blocks:
        raise PermissionError("Live ledger differs from disk.")
    return raw


def prepare_live_review(chain) -> tuple[str, dict]:
    """Capture an exact proposal digest and a redacted summary for local review."""
    if getattr(chain, "_isolated", False) or getattr(chain, "_force_non_owner", False):
        raise PermissionError("Live owner review unavailable.")
    with chain._lock:
        raw = _live_archive(chain)
        proposal = prepare_state_proposal(raw)
        digest = hashlib.sha256(state_proposal_message(proposal).encode()).hexdigest()
        return digest, {"block_count": proposal["archive"]["block_count"],
                        "account_count": len(proposal["accounts_micro_chpok"]),
                        "minted_micro_chpok": proposal["minted_micro_chpok"],
                        "burned_micro_chpok": proposal["burned_micro_chpok"],
                        "strict_audit_code": proposal["strict_audit_code"],
                        "historical_issues": proposal["historical_issues"],
                        "activation_authorized": False}


def sign_live_review(chain, expected_digest: str, *, consent: bool = False,
                     encrypted_owner: tuple[str, str, str], current_password: str = "",
                     current_pin: str = "", totp_code: str = "") -> dict:
    """Create a review-only receipt using the independently encrypted OWNER.

    No receipt is a consensus checkpoint. No ledger writes or key migration
    take place. Existing lockout bookkeeping may be updated by authentication.
    """
    if (consent is not True or getattr(chain, "_isolated", False)
            or getattr(chain, "_force_non_owner", False)
            or not isinstance(expected_digest, str)
            or not re.fullmatch(r"[0-9a-f]{64}", expected_digest)
            or not isinstance(encrypted_owner, tuple) or len(encrypted_owner) != 3
            or not all(isinstance(v, str) and v for v in encrypted_owner)):
        raise PermissionError("Explicit encrypted owner review required.")
    with chain._lock, mesh._KEY_SYNC_LOCK:
        raw = _live_archive(chain)
        proposal = prepare_state_proposal(raw)
        message = state_proposal_message(proposal)
        digest = hashlib.sha256(message.encode()).hexdigest()
        if not mesh.hmac.compare_digest(expected_digest, digest):
            raise PermissionError("Reviewed proposal changed.")
        wallet = chain._read_wallet_data()
        if wallet.get("address") != chain.address or wallet.get("secret") != chain._secret:
            raise PermissionError("Active wallet identity mismatch.")
        chain._check_lockout()
        if not mesh._wallet_password_matches(wallet, current_password, current_pin):
            chain._record_failed_attempt()
            raise PermissionError("Wallet authentication required.")
        # Historical binding may be under an old address. Never skip TOTP
        # merely because the current wallet address has no binding.
        commitments = {mesh._parse_2fa_binding_payload(b.gpu_fingerprint)[1]
                       for b in chain.blocks if b.recipient == "CHPOK_2FA_BIND"}
        if commitments or wallet.get("totp_confirmed") or wallet.get("onchain_2fa_commitment"):
            if chain.verify_authenticator_login(totp_code) is not True:
                raise PermissionError("Authenticator verification required.")
            secret = str(chain.totp_secret or "")
            current = hashlib.sha256(f"CHPOK_2FA_COMMIT:{secret}".encode()).hexdigest()
            if not secret or any(not mesh.hmac.compare_digest(c, current) for c in commitments):
                raise PermissionError("Historical authenticator differs; separate review required.")
        signature = chain._sign_authorized_owner_operation(message, totp_code, encrypted_owner)
        prefix, public, sig = signature.split(":", 2)
        if (prefix != "owner_ed25519" or public != mesh.OWNER_PUBLIC_KEY_HEX
                or not verify_state_proposal_attestation(raw, proposal, sig)
                or _live_archive(chain) != raw or chain._read_wallet_data() != wallet):
            raise PermissionError("Review signature or current state changed.")
        return {"format": "blackchpok-signed-state-review-v1",
                "proposal_sha256": digest, "signature": sig,
                "activation_authorized": False}


def verify_review_receipt(raw: bytes, receipt: dict) -> bool:
    """Verify a review receipt without keys or account access."""
    try:
        proposal = prepare_state_proposal(raw)
        expected = hashlib.sha256(state_proposal_message(proposal).encode()).hexdigest()
        return (type(receipt) is dict
                and set(receipt) == {"format", "proposal_sha256", "signature", "activation_authorized"}
                and receipt["format"] == "blackchpok-signed-state-review-v1"
                and receipt["activation_authorized"] is False
                and receipt["proposal_sha256"] == expected
                and verify_state_proposal_attestation(raw, proposal, receipt["signature"]))
    except (ValueError, TypeError, OverflowError, AttributeError, RecursionError):
        return False



def persist_live_review(chain, receipt: dict, *, consent: bool = False) -> dict:
    """Persist a verified receipt for the exact current archive, not an activation."""
    if (consent is not True or getattr(chain, "_isolated", False)
            or getattr(chain, "_force_non_owner", False)):
        raise PermissionError("Explicit live review storage required.")
    from . import device_key_store as device
    with chain._lock, mesh._KEY_SYNC_LOCK:
        raw = _live_archive(chain)
        wallet = chain._read_wallet_data()
        if wallet.get("address") != chain.address or wallet.get("secret") != chain._secret:
            raise PermissionError("Active wallet identity mismatch.")
        return device.pin_review_receipt(chain.address, raw, receipt, consent=True)



def _local_identity_evidence(chain, proposal: dict) -> dict:
    """Compare documented old/new derivations locally, without exporting secrets.

    Matching a derivation is not retrospective transaction authorization.
    Never remap a balance or modify the existing authenticator here.
    """
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    from cryptography.hazmat.primitives import serialization
    derived_public = Ed25519PrivateKey.from_private_bytes(
        hashlib.sha256(chain._secret.encode("utf-8")).digest()).public_key().public_bytes(
            serialization.Encoding.Raw, serialization.PublicFormat.Raw).hex()
    canonical = mesh.address_from_pubkey(derived_public)
    legacy = "chpok1" + hashlib.sha256(chain._secret.encode("utf-8")).hexdigest()[:38]
    key_matches = bool(canonical and derived_public == chain.public_key_hex)
    derived_addresses = {canonical, legacy, mesh.OWNER_TREASURY_ADDRESS}
    accounts = proposal["accounts_micro_chpok"]
    bindings = [b for b in chain.blocks if b.recipient == "CHPOK_2FA_BIND"]
    legacy_binding_matches = 0
    other_binding_count = 0
    for b in bindings:
        detail = audit._block_detail(b.index, b)
        main = b.signature.partition("|2FA:")[0].split(":", 2)
        if (key_matches and b.sender == legacy and len(main) == 3
                and main[0] == "ed25519" and main[1] == derived_public
                and detail["embedded_key_verification"] == "VALID_WITH_EMBEDDED_KEY"):
            legacy_binding_matches += 1
        if b.sender not in derived_addresses:
            other_binding_count += 1
    # This is a commitment comparison only, not a fresh TOTP login.
    secret = str(getattr(chain, "totp_secret", "") or "")
    if not bindings:
        commitment_status = "NOT_BOUND"
    elif not secret:
        commitment_status = "LOCKED_OR_UNAVAILABLE"
    else:
        current = hashlib.sha256(f"CHPOK_2FA_COMMIT:{secret}".encode()).hexdigest()
        try:
            commitment_status = ("MATCH" if all(mesh.hmac.compare_digest(
                mesh._parse_2fa_binding_payload(b.gpu_fingerprint)[1], current)
                for b in bindings) else "MISMATCH")
        except (ValueError, TypeError):
            commitment_status = "INVALID_HISTORICAL_PAYLOAD"
    return {
        "historical_authenticator_commitments": commitment_status,
        "fresh_authenticator_verified": False,
        "loaded_member_public_key_matches": key_matches,
        "wallet_matches_documented_legacy_derivation": key_matches and chain.address == legacy,
        "wallet_matches_canonical_derivation": key_matches and chain.address == canonical,
        "funded_addresses_outside_documented_derivations": (
            sum(a not in derived_addresses for a in accounts) if key_matches else None),
        "legacy_bindings_matching_current_member_key": legacy_binding_matches,
        "bindings_outside_documented_derivations": other_binding_count if key_matches else None,
        "address_remap_authorized": False,
    }



def _unattributed_balance_evidence(chain, proposal: dict, identity: dict) -> dict:
    """Report monetary provenance without addresses, keys, or raw signatures.

    An incoming transfer or a valid signature by another key is not evidence
    that the currently loaded wallet owns the recipient's private key.
    """
    if not identity["loaded_member_public_key_matches"]:
        return {"status": "CURRENT_KEY_UNVERIFIED", "accounts": [],
                "truncated": False, "remap_authorized": False}
    canonical = mesh.address_from_pubkey(chain.public_key_hex)
    legacy = "chpok1" + hashlib.sha256(chain._secret.encode("utf-8")).hexdigest()[:38]
    known = {canonical, legacy, mesh.OWNER_TREASURY_ADDRESS}
    accounts = proposal["accounts_micro_chpok"]
    unknown = sorted(a for a in accounts if a not in known)
    selected = {a: {"account_number": i + 1, "balance_micro_chpok": accounts[a],
                    "events": [], "event_count": 0, "ownership_confirmed": False}
                for i, a in enumerate(unknown[:32])}
    # Historical simulation keypair was returned as (private, public);
    # derive the actual test public key instead of trusting the swapped label.
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    from cryptography.hazmat.primitives import serialization
    simulation_public = Ed25519PrivateKey.from_private_bytes(
        hashlib.sha256(mesh.TEST_SIMULATION_CLIENT_SEED.encode("utf-8")).digest()
    ).public_key().public_bytes(serialization.Encoding.Raw,
                                serialization.PublicFormat.Raw).hex()
    truncated = len(unknown) > len(selected)
    for b in chain.blocks:
        affected = {a for a in (b.sender, b.recipient) if a in selected}
        if not affected:
            continue
        detail = audit._block_detail(b.index, b)
        parts = b.signature.partition("|2FA:")[0].split(":", 2)
        signer = "NOT_VERIFIED"
        if detail["embedded_key_verification"] == "VALID_WITH_EMBEDDED_KEY" and len(parts) == 3:
            pub = parts[1].lower()
            signer = ("CURRENT_MEMBER" if pub == chain.public_key_hex
                      else "CANONICAL_OWNER" if pub == mesh.OWNER_PUBLIC_KEY_HEX
                      else "KNOWN_TEST_KEY" if pub == simulation_public
                      else "OTHER_VERIFIED_KEY")
        for a in affected:
            item = selected[a]
            item["event_count"] += 1
            if len(item["events"]) >= 32:
                truncated = True
                continue
            item["events"].append({
                "position": b.index, "kind": detail["kind"],
                "direction": ("SELF" if b.sender == b.recipient else
                              "CREDIT" if b.recipient == a else "DEBIT"),
                "amount_micro_chpok": _units(b.amount_chpok),
                "signature_format": detail["signature_format"],
                "embedded_key_verification": detail["embedded_key_verification"],
                "signer_relation": signer,
                "member_address": detail["member_address"],
                "known_test_address": a == mesh.address_from_pubkey(simulation_public),
            })
    return {"status": "UNATTRIBUTED_FUNDS" if unknown else "NO_UNATTRIBUTED_FUNDS",
            "accounts": list(selected.values()), "account_count": len(unknown),
            "truncated": truncated, "remap_authorized": False}


def live_migration_readiness(chain) -> dict:
    """Redacted local readiness checks. Never authorize or change live state."""
    if getattr(chain, "_isolated", False) or getattr(chain, "_force_non_owner", False):
        raise PermissionError("Live owner review unavailable.")
    from . import device_key_store as device
    with chain._lock, mesh._KEY_SYNC_LOCK:
        raw = _live_archive(chain)
        proposal = prepare_state_proposal(raw)
        wallet = chain._read_wallet_data()
        if wallet.get("address") != chain.address or wallet.get("secret") != chain._secret:
            raise PermissionError("Active wallet identity mismatch.")
        canonical = mesh.address_from_pubkey(chain.public_key_hex)
        balances = proposal["accounts_micro_chpok"]
        known = {chain.address, canonical, mesh.OWNER_TREASURY_ADDRESS}
        unmatched = sum(a not in known for a in balances)
        bindings = [b for b in chain.blocks if b.recipient == "CHPOK_2FA_BIND"]
        receipt_status = "MISSING"
        try:
            receipt = device.load_review_receipt(chain.address)
            if receipt is not None:
                receipt_status = "MATCH" if verify_review_receipt(raw, receipt) else "MISMATCH"
        except device.DeviceStoreUnavailable:
            receipt_status = "STORE_UNAVAILABLE_OR_INVALID"
        identity = _local_identity_evidence(chain, proposal)
        return {
            "status": "REVIEW_REQUIRED",
            "activation_authorized": False,
            "receipt_status": receipt_status,
            "wallet_address_is_canonical": chain.address == canonical,
            "account_count": len(balances),
            "accounts_outside_current_wallet_and_treasury": unmatched,
            "historical_binding_count": len(bindings),
            "bindings_outside_canonical_member_address": sum(b.sender != canonical for b in bindings),
            "strict_audit_code": proposal["strict_audit_code"],
            "governance_policy": proposal["governance_policy"],
            "authenticator_policy": proposal["authenticator_policy"],
            "consensus_transition_implemented": False,
            "local_identity_evidence": identity,
            "unattributed_balance_evidence": _unattributed_balance_evidence(chain, proposal, identity),
            "member_key_security": {
                "legacy_address_derivation_exposes_seed_prefix": (
                    identity["wallet_matches_documented_legacy_derivation"]
                    or identity["legacy_bindings_matching_current_member_key"] > 0),
                "fresh_independent_member_key_recommended": True,
                "key_rotation_authorized": False,
            },
        }


def review_file(path: Path, *, state_review: bool = False, proposal_review: bool = False) -> dict:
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
        state = review_historical_state(raw) if state_review or proposal_review else None
        proposal = prepare_state_proposal(raw) if proposal_review else None
    except OSError:
        return {**result, "code": "ARCHIVE_UNAVAILABLE"}
    except ValueError as exc:
        return {**result, "code": str(exc)}
    if state is not None:
        result["state_review"] = state
    if proposal is not None:
        result["proposal_review"] = {
            "status": "PROPOSAL_PREPARED_UNSIGNED",
            "account_count": len(proposal["accounts_micro_chpok"]),
            "address_policy": proposal["address_policy"],
            "governance_policy": proposal["governance_policy"],
            "authenticator_policy": proposal["authenticator_policy"],
            "strict_audit_passed": proposal["strict_audit_passed"],
            "activation_authorized": False,
        }
    return {**result, "status": "REVIEW_REQUIRED", "code": "ARCHIVE_PREPARED",
            "block_count": manifest["block_count"], "strict_audit_code": report["code"],
            "strict_audit_status": report["status"],
            "state_review_required": True, "owner_confirmation_required": True}


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ledger", type=Path, required=True)
    parser.add_argument("--state-review", action="store_true", help="Reconstruct untrusted historical accounting")
    parser.add_argument("--proposal-review", action="store_true", help="Prepare an unsigned state proposal without exposing addresses")
    args = parser.parse_args(argv)
    result = review_file(args.ledger, state_review=args.state_review, proposal_review=args.proposal_review)
    print(json.dumps(result, indent=2, sort_keys=True))
    # No preparation is an activation approval.
    return 0 if (result["status"] == "REVIEW_REQUIRED" and
                 result.get("state_review", {}).get("accounting_status") != "BLOCKED") else 2


if __name__ == "__main__":
    raise SystemExit(main())
