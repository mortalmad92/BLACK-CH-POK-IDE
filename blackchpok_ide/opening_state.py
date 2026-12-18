# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: CHAIN-02/03 SEC-02 reject overlapping rotation identities and structurally invalid summary inputs.
"""Deterministic, review-only opening state derived from a verified staged rotation.

The signed rotation certifies a proposed accounting state, not authorization
to activate consensus. Quarantined funds remain attributed to their original
addresses and no live wallet or ledger is changed by this module.
"""
from __future__ import annotations

import hashlib
from pathlib import Path

from . import ledger_transition as transition
from . import ledger_migration as migration
from . import member_rotation as rotation
from . import swarm_mesh as mesh

FORMAT = "blackchpok-opening-state-review-v1"


def _amount(value):
    if type(value) is not int or not 0 <= value <= mesh.MAX_SUPPLY_CHPOK * 1_000_000:
        raise ValueError("Invalid integer micro-CHPOK amount.")
    return value


def prepare(raw: bytes, receipt: dict, staged: dict) -> dict:
    if not rotation.verify_recovery_metadata(raw, receipt, staged):
        raise PermissionError("Verified staged rotation required.")
    plan = staged["certificate"]["plan"]
    historical = migration.prepare_state_proposal(raw)
    before = historical["accounts_micro_chpok"]
    new_address = plan["new_canonical_address"]
    old_addresses = (plan["legacy_address"], plan["old_canonical_address"])
    treasury = mesh.OWNER_TREASURY_ADDRESS
    if new_address in (*old_addresses,treasury) or treasury in old_addresses or len(set(old_addresses))!=2:
        raise PermissionError("Rotation identities overlap.")
    unresolved = {address: _amount(value) for address, value in before.items()
                  if address not in (*old_addresses, treasury)}
    if unresolved != plan["unresolved_accounts_micro_chpok"]:
        raise PermissionError("Unresolved balance attribution differs.")
    attributed = sum(_amount(before.get(address, 0)) for address in old_addresses)
    available = {treasury: _amount(before.get(treasury, 0)), new_address: attributed}
    available = {address: value for address, value in available.items() if value}
    if set(available) & set(unresolved):
        raise PermissionError("Quarantined and attributed addresses overlap.")
    opening = dict(available, **unresolved)
    if opening != plan["opening_accounts_micro_chpok"]:
        raise PermissionError("Opening accounts differ from signed rotation.")
    minted = _amount(historical["minted_micro_chpok"])
    burned = _amount(historical["burned_micro_chpok"])
    if (minted != plan["minted_micro_chpok"] or burned != plan["burned_micro_chpok"]
            or sum(opening.values()) != minted - burned or sum(before.values()) != minted - burned):
        raise PermissionError("Opening supply does not reconcile.")
    return {
        "format": FORMAT,
        "archive_sha256": hashlib.sha256(raw).hexdigest(),
        "receipt_sha256": transition._hash(receipt),
        "rotation_sha256": transition._hash(staged),
        "historical_tip": plan["historical_tip"],
        "new_member_address": new_address,
        "new_member_public": plan["new_public"],
        "retired_member_addresses": sorted(old_addresses),
        "attributed_accounts_micro_chpok": available,
        "quarantined_accounts_micro_chpok": unresolved,
        "minted_micro_chpok": minted,
        "burned_micro_chpok": burned,
        "authenticator_commitment": plan["retained_authenticator_commitment"],
        "governance_policy": "FRESH_AUTHORIZATION_REQUIRED",
        "unresolved_policy": "PRESERVE_BLOCK_ACTIVATION",
        "historical_signatures_reauthenticated": False,
        "activation_authorized": False,
    }


def verify(raw: bytes, receipt: dict, staged: dict, candidate: dict) -> bool:
    try:
        return transition._canonical(candidate) == transition._canonical(prepare(raw, receipt, staged))
    except (PermissionError, ValueError, TypeError, KeyError, AttributeError, OverflowError, RecursionError):
        return False


def summarize(candidate: dict) -> dict:
    """Redacted summary of an already verified candidate, not a consensus decision."""
    attributed = candidate["attributed_accounts_micro_chpok"]
    quarantined = candidate["quarantined_accounts_micro_chpok"]
    if (candidate.get("format")!=FORMAT or candidate.get("activation_authorized") is not False
            or candidate.get("governance_policy")!="FRESH_AUTHORIZATION_REQUIRED"
            or type(attributed) is not dict or type(quarantined) is not dict
            or set(attributed)&set(quarantined)):
        raise ValueError("Invalid opening review summary.")
    total = sum(_amount(value) for value in attributed.values()) + sum(
        _amount(value) for value in quarantined.values())
    if total != _amount(candidate["minted_micro_chpok"])-_amount(candidate["burned_micro_chpok"]):
        raise ValueError("Opening supply does not reconcile.")
    return {
        "status": "OPENING_STATE_REHEARSAL_VERIFIED",
        "opening_state_sha256": transition._hash(candidate),
        "member_micro_chpok": attributed.get(candidate["new_member_address"], 0),
        "treasury_micro_chpok": attributed.get(mesh.OWNER_TREASURY_ADDRESS, 0),
        "quarantined_micro_chpok": sum(quarantined.values()),
        "unresolved_account_count": len(quarantined),
        "total_micro_chpok": total,
        "minted_micro_chpok": candidate["minted_micro_chpok"],
        "burned_micro_chpok": candidate["burned_micro_chpok"],
        "balance_conserved": total == candidate["minted_micro_chpok"] - candidate["burned_micro_chpok"],
        "authenticator_commitment_retained": candidate["authenticator_commitment"] is not None,
        "governance_policy": candidate["governance_policy"],
        "consensus_transition_implemented": False,
        "activation_authorized": False,
    }


def review_pinned(chain, history_passphrase: str, rotation_passphrase: str,
                  local: Path, cloud: Path) -> dict:
    """Verify both independent archives, staged copies and unchanged native pin."""
    from . import migration_checkpoint as checkpoint, history_backup as history
    from . import device_key_store as device
    if getattr(chain, "_isolated", False) or getattr(chain, "_force_non_owner", False):
        raise PermissionError("Live review unavailable.")
    with chain._lock, mesh._KEY_SYNC_LOCK:
        address = chain.address
        raw, receipt, pin = checkpoint.recover_pinned(address, history_passphrase, local, cloud)
        selected = pin["rotation"]
        if selected is None or raw != migration._live_archive(chain):
            raise PermissionError("Current signed history and selected rotation required.")
        wallet = transition._wallet_matches(chain)
        for path in history._paths(local, cloud, pin["backup_id"]):
            if history._id(history._read(path)) != pin["backup_id"]:
                raise PermissionError("Both history archive copies required.")
        staged = rotation.recover_staged_review(raw, receipt, selected["revision"],
            recovery_passphrase=rotation_passphrase, local_dir=local, cloud_dir=cloud)
        if (staged["checkpoint"] != selected["checkpoint"]
                or transition._hash(staged) != selected["staged_sha256"]):
            raise PermissionError("Staged rotation differs from native selection.")
        rotation.verify_staged_rotation(raw, receipt, staged,
            recovery_passphrase=rotation_passphrase, local_dir=local, cloud_dir=cloud,
            repair=False, require_both=True)
        plan = staged["certificate"]["plan"]
        if (address not in (plan["legacy_address"], plan["old_canonical_address"])
                or rotation._public(wallet["secret"]) != plan["old_public"]
                or chain.public_key_hex != plan["old_public"]):
            raise PermissionError("Live member identity differs from rotation.")
        candidate = prepare(raw, receipt, staged)
        if (checkpoint.load(address) != pin or device.require_review_receipt(address, raw) != receipt
                or migration._live_archive(chain) != raw or transition._wallet_matches(chain) != wallet):
            raise PermissionError("Review inputs changed.")
        return dict(summarize(candidate), native_checkpoint_verified=True,
                    history_copies_verified=2, rotation_copies_verified=2)
