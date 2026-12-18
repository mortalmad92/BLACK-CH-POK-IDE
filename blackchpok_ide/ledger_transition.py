# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: CHAIN-02/03 SEC-02 enforce independent treasury and member attribution identities and exact historical row parsing.
"""Versioned offline transition certificate for the pre-launch single-owner chain.

Not accepted by the live network. Legacy account attribution is an explicit
canonical OWNER trust decision, not a publicly verifiable secret derivation.
The MEMBER signature proves possession of the destination key only.
"""
from __future__ import annotations

import hashlib
import json
import re

from . import ledger_migration as migration
from . import swarm_mesh as mesh

DOMAIN = "BLACKCHPOK:PRELAUNCH-STATE-TRANSITION:v1"
NETWORK = "blackchpok-prelaunch-v2"
HEX64 = re.compile(r"[0-9a-f]{64}")
HEX128 = re.compile(r"[0-9a-f]{128}")
ADDRESS = re.compile(r"chpok1[0-9a-f]{38}")


def _canonical(value: dict) -> str:
    return json.dumps(value, sort_keys=True, separators=(",", ":"),
                      ensure_ascii=True, allow_nan=False)


def _hash(value: dict) -> str:
    return hashlib.sha256(_canonical(value).encode()).hexdigest()


def prepare_transition(raw: bytes, receipt: dict, *, member_public: str,
                       legacy_address: str) -> dict:
    """Construct exact proposed opening state, never mutate the active ledger.

    Only treasury, canonical member and one explicitly attributed legacy
    address are supported. Other funded addresses or bindings fail closed.
    Historical governance is NOT imported; fresh governance must be authorized
    separately. Existing commitments are retained, never silently replaced.
    """
    from .ledger_disk import decode_rows
    rows=decode_rows(raw)
    if not migration.verify_review_receipt(raw,receipt):
        raise PermissionError("Verified historical review required.")
    if (not isinstance(member_public, str) or not HEX64.fullmatch(member_public)
            or not isinstance(legacy_address, str) or not ADDRESS.fullmatch(legacy_address)):
        raise ValueError("Invalid member identity.")
    canonical = mesh.address_from_pubkey(member_public)
    if (not canonical or legacy_address==canonical
            or mesh.OWNER_TREASURY_ADDRESS in (legacy_address,canonical)
            or canonical in mesh.TEST_SIMULATION_ADDRESSES
            or legacy_address in mesh.TEST_SIMULATION_ADDRESSES):
        raise ValueError("Unsupported member identity.")
    proposal = migration.prepare_state_proposal(raw)
    accounts = proposal["accounts_micro_chpok"]
    allowed = {legacy_address, canonical, mesh.OWNER_TREASURY_ADDRESS}
    if set(accounts) - allowed:
        raise PermissionError("Unattributed funded addresses.")
    bindings = {}
    for row in rows:
        if mesh.is_simulation_client_block(mesh.ChpokBlock(**row)):
            raise PermissionError("Reserved simulation identity in historical ledger.")
        if row["recipient"] != "CHPOK_2FA_BIND":
            continue
        # Treasury protection is independent; don't automatically merge it.
        if row["sender"] not in (legacy_address, canonical):
            raise PermissionError("Independent or unattributed authenticator binding.")
        block = mesh.ChpokBlock(**row)
        parts = block.signature.split(":", 2)
        # Legacy V1 did not sign the commitment itself, but its transaction
        # envelope must still be signed by the member whose key is migrating.
        message = mesh._2fa_binding_signature_message(
            block.index, block.prev_hash, block.sender, block.gpu_fingerprint)
        if (len(parts) != 3 or parts[0] != "ed25519" or parts[1] != member_public
                or not HEX128.fullmatch(parts[2])
                or not mesh.verify_ed25519_signature(member_public, message, parts[2])):
            raise PermissionError("Historical binding member signature not verified.")
        version, commitment = mesh._parse_2fa_binding_payload(row["gpu_fingerprint"])
        old = bindings.get(row["sender"])
        if old and (old[1] != commitment or (old[0] == 2 and version != 2)):
            raise PermissionError("Conflicting historical authenticator binding.")
        bindings[row["sender"]] = (version, commitment)
    if legacy_address not in accounts and legacy_address not in bindings:
        raise PermissionError("No historical legacy address to attribute.")
    commitments = {value[1] for value in bindings.values()}
    if len(commitments) > 1:
        raise PermissionError("Different historical authenticator commitments.")
    commitment = next(iter(commitments), None)
    opening = {
        mesh.OWNER_TREASURY_ADDRESS: accounts.get(mesh.OWNER_TREASURY_ADDRESS, 0),
        canonical: accounts.get(canonical, 0) + accounts.get(legacy_address, 0),
    }
    opening = {a: v for a, v in opening.items() if v}
    if sum(opening.values()) != proposal["minted_micro_chpok"] - proposal["burned_micro_chpok"]:
        raise PermissionError("Opening state does not conserve supply.")
    return {
        "domain": DOMAIN,
        "network": NETWORK,
        "archive_sha256": proposal["archive"]["archive_sha256"],
        "historical_tip": proposal["archive"]["tip_hash"],
        "review_receipt_sha256": _hash(receipt),
        "member_public": member_public,
        "legacy_address": legacy_address,
        "canonical_address": canonical,
        "owner_public": mesh.OWNER_PUBLIC_KEY_HEX,
        "opening_accounts_micro_chpok": opening,
        "minted_micro_chpok": proposal["minted_micro_chpok"],
        "burned_micro_chpok": proposal["burned_micro_chpok"],
        "binding_v2_commitment": commitment,
        "binding_policy": "RETAIN_COMMITMENT_REQUIRE_LOCAL_AUTHENTICATOR",
        "governance_policy": "FRESH_AUTHORIZATION_REQUIRED",
        "attribution_policy": "EXPLICIT_OWNER_TRUST_DECISION",
        "historical_signatures_reauthenticated": False,
        "activation_authorized": False,
    }


def transition_message(plan: dict, role: str) -> str:
    if role not in ("MEMBER", "OWNER"):
        raise ValueError("Unknown transition signing role.")
    return DOMAIN + ":" + role + ":" + _canonical(plan)


def verify_transition_certificate(raw: bytes, receipt: dict, certificate: dict) -> bool:
    """Offline cryptographic review only; not a consensus acceptance rule."""
    try:
        if (type(certificate) is not dict
                or set(certificate) != {"plan", "member_signature", "owner_signature"}):
            return False
        plan=certificate["plan"]
        if type(plan) is not dict or len(plan)>32:
            return False
        expected= prepare_transition(raw, receipt, member_public=plan["member_public"],
                                      legacy_address=plan["legacy_address"])
        if _canonical(plan) != _canonical(expected):
            return False
        member, owner = certificate["member_signature"], certificate["owner_signature"]
        if not (isinstance(member, str) and HEX128.fullmatch(member)
                and isinstance(owner, str) and HEX128.fullmatch(owner)):
            return False
        return (mesh.verify_ed25519_signature(expected["member_public"],
                    transition_message(expected, "MEMBER"), member)
                and mesh.verify_governance_command(transition_message(expected, "OWNER"), owner))
    except (PermissionError, ValueError, TypeError, KeyError, AttributeError,
            OverflowError, RecursionError):
        return False


def _local_plan(chain, raw: bytes, receipt: dict) -> dict:
    """Establish legacy derivation locally; no seed or private key is exported."""
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    from cryptography.hazmat.primitives import serialization
    seed = hashlib.sha256(chain._secret.encode("utf-8")).digest()
    public = Ed25519PrivateKey.from_private_bytes(seed).public_key().public_bytes(
        serialization.Encoding.Raw, serialization.PublicFormat.Raw).hex()
    legacy = "chpok1" + seed.hex()[:38]
    if public != chain.public_key_hex or chain.address not in (
            legacy, mesh.address_from_pubkey(public)):
        raise PermissionError("Current wallet derivation mismatch.")
    return prepare_transition(raw, receipt, member_public=public, legacy_address=legacy)


def _wallet_matches(chain):
    wallet = chain._read_wallet_data()
    if wallet.get("address") != chain.address or wallet.get("secret") != chain._secret:
        raise PermissionError("Active wallet identity mismatch.")
    return wallet


def prepare_live_transition_review(chain) -> tuple[str, dict]:
    """Redacted review of a proposed future transition; requires pinned receipt."""
    if getattr(chain, "_isolated", False) or getattr(chain, "_force_non_owner", False):
        raise PermissionError("Transition review unavailable.")
    from . import device_key_store as device
    with chain._lock, mesh._KEY_SYNC_LOCK:
        raw = migration._live_archive(chain)
        _wallet_matches(chain)
        receipt = device.require_review_receipt(chain.address, raw)
        plan = _local_plan(chain, raw, receipt)
        return _hash(plan), {
            "status": "TRANSITION_DRAFT_REVIEW_ONLY",
            "opening_account_count": len(plan["opening_accounts_micro_chpok"]),
            "minted_micro_chpok": plan["minted_micro_chpok"],
            "burned_micro_chpok": plan["burned_micro_chpok"],
            "authenticator_commitment_retained": plan["binding_v2_commitment"] is not None,
            "governance_policy": plan["governance_policy"],
            "activation_authorized": False,
        }


def sign_live_transition_review(chain, expected_digest: str, *,
                                encrypted_owner: tuple[str, str, str],
                                consent: bool = False, current_password: str = "",
                                current_pin: str = "", totp_code: str = "") -> dict:
    """Dual-sign a reviewed draft, never publish it as active consensus.

    Existing account credentials and authenticator must be verified locally.
    The certificate does not prove TOTP knowledge to a remote verifier.
    """
    if (consent is not True or getattr(chain, "_isolated", False)
            or getattr(chain, "_force_non_owner", False)
            or not isinstance(expected_digest, str) or not HEX64.fullmatch(expected_digest)
            or not isinstance(encrypted_owner, tuple) or len(encrypted_owner) != 3
            or not all(isinstance(v, str) and v for v in encrypted_owner)):
        raise PermissionError("Explicit encrypted owner transition review required.")
    from . import device_key_store as device
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    with chain._lock, mesh._KEY_SYNC_LOCK:
        raw = migration._live_archive(chain)
        wallet = _wallet_matches(chain)
        receipt = device.require_review_receipt(chain.address, raw)
        plan = _local_plan(chain, raw, receipt)
        if not mesh.hmac.compare_digest(_hash(plan), expected_digest):
            raise PermissionError("Reviewed transition changed.")
        chain._check_lockout()
        if not mesh._wallet_password_matches(wallet, current_password, current_pin):
            chain._record_failed_attempt()
            raise PermissionError("Wallet authentication required.")
        commitment = plan["binding_v2_commitment"]
        if commitment or wallet.get("totp_confirmed") or wallet.get("onchain_2fa_commitment"):
            if chain.verify_authenticator_login(totp_code) is not True:
                raise PermissionError("Authenticator verification required.")
            secret = str(chain.totp_secret or "")
            digest = hashlib.sha256(f"CHPOK_2FA_COMMIT:{secret}".encode()).hexdigest()
            if not secret or (commitment and not mesh.hmac.compare_digest(commitment, digest)):
                raise PermissionError("Historical authenticator mismatch.")
            if commitment is None:
                raise PermissionError("Local-only binding requires separate review.")
        member = Ed25519PrivateKey.from_private_bytes(hashlib.sha256(
            chain._secret.encode("utf-8")).digest()).sign(
                transition_message(plan, "MEMBER").encode()).hex()
        owner = chain._sign_authorized_owner_operation(
            transition_message(plan, "OWNER"), totp_code, encrypted_owner)
        prefix, public, signature = owner.split(":", 2)
        certificate = {"plan": plan, "member_signature": member, "owner_signature": signature}
        if (prefix != "owner_ed25519" or public != mesh.OWNER_PUBLIC_KEY_HEX
                or not verify_transition_certificate(raw, receipt, certificate)
                or migration._live_archive(chain) != raw or _wallet_matches(chain) != wallet
                or device.require_review_receipt(chain.address, raw) != receipt):
            raise PermissionError("Transition review verification failed.")
        return certificate
