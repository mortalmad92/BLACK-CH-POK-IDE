"""Offline member-key rotation review and encrypted recovery staging.

This format is deliberately incompatible with live consensus. Unknown funded
accounts are retained exactly, never assigned to the current member. A
certificate documents an explicit OWNER attribution decision and possession
of the old and new member keys; it is not transaction authorization.
"""
from __future__ import annotations

import base64
import hashlib
import json
from pathlib import Path
import secrets

from . import ledger_audit as audit
from . import ledger_migration as migration
from . import ledger_transition as transition
from . import portable_key_vault as vault
from . import swarm_mesh as mesh

DOMAIN = "BLACKCHPOK:MEMBER-ROTATION-REVIEW:v1"
STAGING = "member_rotation_staging"
REVIEW_FILE = "rotation.review.enc"
ROLES = ("OLD_MEMBER", "NEW_MEMBER", "OWNER")


def _public(secret: str) -> str:
    from cryptography.hazmat.primitives import serialization
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    return Ed25519PrivateKey.from_private_bytes(hashlib.sha256(secret.encode()).digest()
        ).public_key().public_bytes(serialization.Encoding.Raw,
                                    serialization.PublicFormat.Raw).hex()


def _sign(secret: str, message: str) -> str:
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    return Ed25519PrivateKey.from_private_bytes(hashlib.sha256(secret.encode()).digest()
        ).sign(message.encode()).hex()


def prepare_rotation(raw: bytes, receipt: dict, *, old_public: str,
                     legacy_address: str, new_public: str) -> dict:
    """Build a review-only opening-state proposal with no reassignment of unknown funds."""
    if not migration.verify_review_receipt(raw, receipt):
        raise PermissionError("Verified historical receipt required.")
    if not all(isinstance(p, str) and transition.HEX64.fullmatch(p)
               for p in (old_public, new_public)):
        raise ValueError("Invalid member public key.")
    if not isinstance(legacy_address, str) or not transition.ADDRESS.fullmatch(legacy_address):
        raise ValueError("Invalid legacy address.")
    old_address, new_address = map(mesh.address_from_pubkey, (old_public, new_public))
    known = {legacy_address, old_address, new_address}
    if (len(known) != 3 or not all(known) or known & mesh.TEST_SIMULATION_ADDRESSES
            or mesh.OWNER_TREASURY_ADDRESS in known
            or mesh.OWNER_PUBLIC_KEY_HEX in (old_public, new_public)):
        raise PermissionError("Independent member identities required.")
    proposal = migration.prepare_state_proposal(raw)
    accounts = proposal["accounts_micro_chpok"]
    if new_address in accounts:
        raise PermissionError("New member address already funded.")
    bindings = []
    observed_legacy = legacy_address in accounts
    for row in json.loads(raw):
        b = mesh.ChpokBlock(**row)
        if mesh.is_simulation_client_block(b):
            raise PermissionError("Reserved test identity in history.")
        if b.sender == new_address or b.recipient == new_address:
            raise PermissionError("New address already observed.")
        if b.recipient != "CHPOK_2FA_BIND":
            continue
        if b.sender not in (legacy_address, old_address):
            raise PermissionError("Unresolved historical authenticator binding.")
        parts = b.signature.split(":", 2)
        if (len(parts) != 3 or parts[:2] != ["ed25519", old_public]
                or audit._block_detail(b.index, b)["embedded_key_verification"]
                != "VALID_WITH_EMBEDDED_KEY"):
            raise PermissionError("Historical binding signature not verified.")
        version, commitment = mesh._parse_2fa_binding_payload(b.gpu_fingerprint)
        if bindings and commitment != bindings[-1][1]:
            raise PermissionError("Conflicting historical commitments.")
        if any(a == b.sender and v == 2 for a, _, v in bindings) and version != 2:
            raise PermissionError("Historical binding downgrade.")
        bindings.append((b.sender, commitment, version))
        observed_legacy |= b.sender == legacy_address
    if not observed_legacy:
        raise PermissionError("Legacy attribution not observed.")
    opening = dict(accounts)
    moved = opening.pop(legacy_address, 0) + opening.pop(old_address, 0)
    if moved:
        opening[new_address] = moved
    unresolved = {a: v for a, v in accounts.items()
                  if a not in (legacy_address, old_address, mesh.OWNER_TREASURY_ADDRESS)}
    if sum(opening.values()) != proposal["minted_micro_chpok"] - proposal["burned_micro_chpok"]:
        raise PermissionError("Opening state does not conserve supply.")
    return {"domain": DOMAIN, "archive_sha256": proposal["archive"]["archive_sha256"],
            "review_receipt_sha256": transition._hash(receipt),
            "historical_tip": proposal["archive"]["tip_hash"],
            "owner_public": mesh.OWNER_PUBLIC_KEY_HEX,
            "old_public": old_public, "legacy_address": legacy_address,
            "old_canonical_address": old_address, "new_public": new_public,
            "new_canonical_address": new_address,
            "opening_accounts_micro_chpok": opening,
            "unresolved_accounts_micro_chpok": unresolved,
            "minted_micro_chpok": proposal["minted_micro_chpok"],
            "burned_micro_chpok": proposal["burned_micro_chpok"],
            "retained_authenticator_commitment": bindings[-1][1] if bindings else None,
            "governance_policy": "FRESH_AUTHORIZATION_REQUIRED",
            "attribution_policy": "EXPLICIT_OWNER_TRUST_DECISION",
            "unresolved_policy": "PRESERVE_BLOCK_ACTIVATION",
            "activation_authorized": False}


def message(plan: dict, role: str) -> str:
    if role not in ROLES:
        raise ValueError("Unknown signing role.")
    return DOMAIN + ":" + role + ":" + transition._canonical(plan)


def verify_rotation(raw: bytes, receipt: dict, certificate: dict) -> bool:
    try:
        if type(certificate) is not dict or set(certificate) != {"plan", "signatures"}:
            return False
        plan, signatures = certificate["plan"], certificate["signatures"]
        expected = prepare_rotation(raw, receipt, old_public=plan["old_public"],
                    legacy_address=plan["legacy_address"], new_public=plan["new_public"])
        if (transition._canonical(plan) != transition._canonical(expected)
                or type(signatures) is not dict or set(signatures) != set(ROLES)
                or not all(isinstance(s, str) and transition.HEX128.fullmatch(s)
                           for s in signatures.values())):
            return False
        return (mesh.verify_ed25519_signature(plan["old_public"], message(plan, "OLD_MEMBER"),
                    signatures["OLD_MEMBER"])
                and mesh.verify_ed25519_signature(plan["new_public"], message(plan, "NEW_MEMBER"),
                    signatures["NEW_MEMBER"])
                and mesh.verify_governance_command(message(plan, "OWNER"), signatures["OWNER"]))
    except (ValueError, TypeError, KeyError, PermissionError, AttributeError,
            OverflowError, RecursionError):
        return False


def _staging_dirs(local_dir: Path, cloud_dir: Path, *, create: bool = False,
                  allow_missing: bool = False):
    local, cloud = Path(local_dir), Path(cloud_dir)
    if (not local.is_dir() or not cloud.is_dir() or local.is_symlink() or cloud.is_symlink()
            or local.resolve() == cloud.resolve()):
        raise ValueError("Independent vault directories required.")
    roots = (local / STAGING, cloud / STAGING)
    for root in roots:
        if root.is_symlink():
            raise ValueError("Symbolic-link staging directory refused.")
        if create:
            root.mkdir(mode=0o700, exist_ok=True)
        if not root.is_dir() and (not allow_missing or root.exists()):
            raise ValueError("Rotation staging unavailable.")
    return roots


def _review_paths(local: Path, cloud: Path, revision: str):
    """Resolve an explicit staged revision even if one complete root was lost."""
    if (not isinstance(revision, str) or len(revision) != 32
            or any(c not in "0123456789abcdef" for c in revision)):
        raise ValueError("Invalid staged revision identifier.")
    # The vault's format is unchanged: derive its exact subdirectory from
    # the existing private constant, but do not create directories on read.
    paths = tuple(root / vault._REVISION_ROOT / revision for root in (local, cloud))
    for path in paths:
        for part in (path.parent, path):
            if part.is_symlink() or (part.exists() and not part.is_dir()):
                raise ValueError("Invalid staged revision path.")
    return paths


def stage_rotation(chain, *, encrypted_owner: tuple[str, str, str],
                   recovery_passphrase: str, current_password: str = "",
                   current_pin: str = "", totp_code: str = "",
                   consent: bool = False) -> dict:
    """Generate and sign a fresh MEMBER, then stage encrypted copies only.

    Never pins a startup selection or replaces a wallet. The caller must
    explicitly review the signed historical receipt before invoking this API.
    Not exposed as a production GUI action yet.
    """
    if (consent is not True or getattr(chain, "_isolated", False)
            or getattr(chain, "_force_non_owner", False)
            or not isinstance(encrypted_owner, tuple) or len(encrypted_owner) != 3
            or not all(isinstance(v, str) and v for v in encrypted_owner)
            or not isinstance(recovery_passphrase, str) or len(recovery_passphrase) < 16
            or recovery_passphrase == encrypted_owner[2]):
        raise PermissionError("Explicit separate recovery credentials required.")
    from . import device_key_store as device
    cloud = mesh.find_desktop_gdrive_vault()
    if cloud is None:
        raise PermissionError("Synchronized vault unavailable.")
    with chain._lock, mesh._KEY_SYNC_LOCK:
        raw = migration._live_archive(chain)
        wallet = transition._wallet_matches(chain)
        receipt = device.require_review_receipt(chain.address, raw)
        old_public = _public(chain._secret)
        legacy = "chpok1" + hashlib.sha256(chain._secret.encode()).hexdigest()[:38]
        if old_public != chain.public_key_hex or chain.address not in (
                legacy, mesh.address_from_pubkey(old_public)):
            raise PermissionError("Current member derivation mismatch.")
        chain._check_lockout()
        if not mesh._wallet_password_matches(wallet, current_password, current_pin):
            chain._record_failed_attempt()
            raise PermissionError("Wallet authentication required.")
        new_secret = secrets.token_hex(32)
        plan = prepare_rotation(raw, receipt, old_public=old_public,
                                legacy_address=legacy, new_public=_public(new_secret))
        commitment = plan["retained_authenticator_commitment"]
        if commitment or wallet.get("totp_confirmed") or wallet.get("onchain_2fa_commitment"):
            if chain.verify_authenticator_login(totp_code) is not True:
                raise PermissionError("Fresh authenticator verification required.")
            digest = hashlib.sha256(f"CHPOK_2FA_COMMIT:{chain.totp_secret}".encode()).hexdigest()
            if not commitment or not mesh.hmac.compare_digest(commitment, digest):
                raise PermissionError("Historical authenticator requires separate review.")
        owner = chain._sign_authorized_owner_operation(message(plan, "OWNER"),
                                                        totp_code, encrypted_owner)
        prefix, public, signature = owner.split(":", 2)
        certificate = {"plan": plan, "signatures": {
            "OLD_MEMBER": _sign(chain._secret, message(plan, "OLD_MEMBER")),
            "NEW_MEMBER": _sign(new_secret, message(plan, "NEW_MEMBER")),
            "OWNER": signature}}
        if (prefix != "owner_ed25519" or public != mesh.OWNER_PUBLIC_KEY_HEX
                or not verify_rotation(raw, receipt, certificate)
                or migration._live_archive(chain) != raw or transition._wallet_matches(chain) != wallet
                or device.require_review_receipt(chain.address, raw) != receipt):
            raise PermissionError("Rotation review changed.")
        # Preserve all protection and independent user identity metadata.
        updated = dict(wallet, secret=new_secret, address=plan["new_canonical_address"])
        if "wallet" in updated:
            updated["wallet"] = updated["address"]
        if commitment:
            updated["onchain_2fa_commitment"] = commitment
        if len(transition._canonical(certificate).encode()) > 256 * 1024:
            raise ValueError("Rotation certificate too large for staging.")
        local_dir, cloud_dir = _staging_dirs(chain.wallet_path.parent, cloud, create=True)
        wallet_raw = json.dumps(updated, sort_keys=True, allow_nan=False).encode()
        revision = vault.create_encrypted_revision(wallet_raw, recovery_passphrase, local_dir, cloud_dir)
        checkpoint = vault.verify_revision_checkpoint(revision, recovery_passphrase, local_dir, cloud_dir)
        staged = {"certificate": certificate, "revision": revision,
                  "checkpoint": checkpoint, "activation_authorized": False}
        backup_message = recovery_message(staged)
        # Bind the exact encrypted revision to the certified new key. A
        # substituted valid backup of the same address must not be accepted.
        staged["recovery_signature"] = _sign(new_secret, backup_message)
        if not verify_recovery_metadata(raw, receipt, staged):
            raise PermissionError("Rotation backup authentication failed.")
        _store_recovery_metadata(staged, recovery_passphrase, local_dir, cloud_dir)
        return staged


def recovery_message(staged: dict) -> str:
    return DOMAIN + ":RECOVERY:" + transition._canonical({
        "certificate_sha256": transition._hash(staged["certificate"]),
        "revision": staged["revision"], "checkpoint": staged["checkpoint"],
        "activation_authorized": False,
    })


def verify_recovery_metadata(raw: bytes, receipt: dict, staged: dict) -> bool:
    try:
        return (type(staged) is dict
                and set(staged) == {"certificate", "revision", "checkpoint",
                                    "activation_authorized", "recovery_signature"}
                and staged["activation_authorized"] is False
                and isinstance(staged["revision"], str)
                and len(staged["revision"]) == 32
                and all(c in "0123456789abcdef" for c in staged["revision"])
                and isinstance(staged["checkpoint"], str)
                and bool(transition.HEX64.fullmatch(staged["checkpoint"]))
                and isinstance(staged["recovery_signature"], str)
                and bool(transition.HEX128.fullmatch(staged["recovery_signature"]))
                and verify_rotation(raw, receipt, staged["certificate"])
                and mesh.verify_ed25519_signature(
                    staged["certificate"]["plan"]["new_public"],
                    recovery_message(staged), staged["recovery_signature"]))
    except (ValueError, TypeError, KeyError, AttributeError, OverflowError, RecursionError):
        return False


def verify_staged_rotation(raw: bytes, receipt: dict, staged: dict, *,
                           recovery_passphrase: str, local_dir: Path,
                           cloud_dir: Path, repair: bool = True,
                           require_both: bool = False) -> dict:
    """Verify staged identity before any optional missing-copy repair."""
    if not verify_recovery_metadata(raw, receipt, staged):
        raise PermissionError("Invalid rotation recovery metadata.")
    local, cloud = _staging_dirs(local_dir, cloud_dir, allow_missing=True)
    left, right = _review_paths(local, cloud, staged["revision"])
    manifest, encrypted, plaintext = vault._verified_revision(
        left, right, staged["revision"], recovery_passphrase, staged["checkpoint"])
    if set(plaintext) != {"wallet"}:
        raise PermissionError("Unexpected role in staged member revision.")
    wallet = json.loads(plaintext["wallet"])
    plan = staged["certificate"]["plan"]
    if (wallet.get("address") != plan["new_canonical_address"]
            or _public(wallet["secret"]) != plan["new_public"]
            or (wallet.get("onchain_2fa_commitment") or None) != plan["retained_authenticator_commitment"]):
        raise PermissionError("Recovered rotation identity or binding mismatch.")
    if require_both:
        for directory in (left, right):
            for filename, blob in (*encrypted.items(), (vault._MANIFEST, manifest)):
                if vault._read(directory / filename) != blob:
                    raise PermissionError("Both staged revision copies required.")
            if not (directory / REVIEW_FILE).is_file() or (directory / REVIEW_FILE).is_symlink():
                raise PermissionError("Both staged review metadata copies required.")
        confirmed = recover_staged_review(raw, receipt, staged["revision"],
            recovery_passphrase=recovery_passphrase, local_dir=local_dir, cloud_dir=cloud_dir)
        if confirmed != staged:
            raise PermissionError("Staged metadata differs from verified rotation.")
    if repair is True:
        local, cloud = _staging_dirs(local_dir, cloud_dir, create=True)
        recovered = vault.recover_encrypted_revision(staged["revision"], "wallet",
            recovery_passphrase, local, cloud, expected_manifest_sha256=staged["checkpoint"])
        if recovered != plaintext["wallet"]:
            raise PermissionError("Staged wallet changed during repair.")
    return {"status": "STAGED_ROTATION_VERIFIED", "activation_authorized": False,
            "unresolved_account_count": len(plan["unresolved_accounts_micro_chpok"])}


def _store_recovery_metadata(staged: dict, passphrase: str, local: Path, cloud: Path) -> None:
    paths = vault._revision_dirs(local, cloud, staged["revision"])
    encrypted = mesh.encrypt_cloud_vault(
        {"format": "blackchpok-rotation-recovery-v1", "staged": staged}, passphrase).encode("ascii")
    if len(encrypted) > vault._MAX_ENVELOPE_BYTES:
        raise ValueError("Rotation metadata too large.")
    for directory in paths:
        vault._publish(directory / REVIEW_FILE, encrypted)
    if vault._matching_copy(*paths, REVIEW_FILE) != encrypted:
        raise ValueError("Rotation metadata publication uncertain.")


def recover_staged_review(raw: bytes, receipt: dict, revision: str, *,
                          recovery_passphrase: str, local_dir: Path,
                          cloud_dir: Path, repair: bool = False) -> dict:
    """Read authenticated review metadata; optionally repair missing staging copies.

    An explicit revision is required. Conflicting copies and unknown versions
    fail closed; nothing is written to the current wallet or live ledger.
    """
    local, cloud = _staging_dirs(local_dir, cloud_dir, allow_missing=True)
    paths = _review_paths(local, cloud, revision)
    encrypted = vault._matching_copy(*paths, REVIEW_FILE)
    try:
        encoded = encrypted.decode("ascii")
        envelope = json.loads(base64.b64decode(encoded, validate=True))
        if envelope.get("v") != 2:
            raise ValueError()
        data = mesh.decrypt_cloud_vault(encoded, recovery_passphrase)
        if (type(data) is not dict or set(data) != {"format", "staged"}
                or data["format"] != "blackchpok-rotation-recovery-v1"
                or data["staged"]["revision"] != revision
                or not verify_recovery_metadata(raw, receipt, data["staged"])):
            raise ValueError()
        staged = data["staged"]
    except (ValueError, TypeError, KeyError, AttributeError, UnicodeError, RecursionError):
        raise ValueError("Rotation metadata authentication failed.") from None
    if repair is True:
        verify_staged_rotation(raw, receipt, staged, recovery_passphrase=recovery_passphrase,
                               local_dir=local_dir, cloud_dir=cloud_dir)
        for path in paths:
            target = path / REVIEW_FILE
            if not target.exists() and not target.is_symlink():
                vault._publish(target, encrypted)
            if vault._read(target) != encrypted:
                raise ValueError("Rotation metadata repair uncertain.")
    return staged
