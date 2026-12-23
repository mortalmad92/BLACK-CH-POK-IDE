"""Owner authorization regression tests using disposable keys only."""
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import threading
import time
import unittest
from unittest.mock import Mock, patch

from blackchpok_ide import swarm_mesh as mesh
from blackchpok_ide.wallet_dialog import WalletCabinetDialog


class OwnerPublicPinTests(unittest.TestCase):
    def test_canonical_public_pin_matches_owner_confirmed_public_key(self):
        self.assertEqual(mesh.OWNER_PUBLIC_KEY_HEX, "7eb67c2b757f40cf1a918a135a776b8e8a166868607d06ab803154c30a788146")
        self.assertNotEqual(mesh.OWNER_PUBLIC_KEY_HEX, "5cb2b8cf81eddc588a73904103ec59556d1df82f9a9d43ff97fac99968eb3bce")
        self.assertEqual(len(bytes.fromhex(mesh.OWNER_PUBLIC_KEY_HEX)), 32)


class WalletBackgroundSyncTests(unittest.TestCase):
    def test_encrypted_sync_worker_is_single_and_cancellable_without_gpu(self):
        entered, release, repeated = threading.Event(), threading.Event(), threading.Event()
        chain = Mock(_encrypted_wallet_mode=True, _uses_desktop_vault=True)
        def sync():
            entered.set()
            if not release.wait(5):
                raise RuntimeError("fixture timeout")
            repeated.set()
        chain.sync_wallet_storage.side_effect = sync
        with patch.object(mesh, "verify_swarm_eligibility", return_value=SimpleNamespace(
                eligible=False)), patch.object(mesh, "smart_sync_existing_gdrive_keys") as legacy:
            node = mesh.GlobalNeuroMeshNode(chain=chain)
            try:
                node.start_background_sync(60)
                self.assertTrue(entered.wait(5))
                worker = node._bg_sync_thread
                node.start_background_sync(60)
                self.assertIs(node._bg_sync_thread, worker)
                # A blocked provider cannot cause a duplicate worker.
                node.stop_background_sync()
                self.assertTrue(node._bg_sync_stop.is_set())
                node.start_background_sync(60)
                self.assertIs(node._bg_sync_thread, worker)
                release.set()
                worker.join(5)
                self.assertFalse(worker.is_alive())
                self.assertTrue(repeated.is_set())
                chain.sync_wallet_storage.assert_called_once()
                node.start_background_sync(60)
                self.assertIsNot(node._bg_sync_thread, worker)
                node.stop_background_sync()
                self.assertFalse(node._bg_sync_thread.is_alive())
                legacy.assert_not_called()
            finally:
                release.set()
                node.stop_background_sync()

    def test_sync_interval_validation(self):
        with patch.object(mesh, "verify_swarm_eligibility", return_value=SimpleNamespace(eligible=False)):
            node = mesh.GlobalNeuroMeshNode(chain=Mock())
            for interval in (0, -1, float("nan"), float("inf")):
                with self.assertRaises(ValueError):
                    node.start_background_sync(interval)
            self.assertIsNone(node._bg_sync_thread)


class OwnerAuthorizationTests(unittest.TestCase):
    def setUp(self):
        self.temp = TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.path = Path(self.temp.name) / "owner_master.key"
        # No live wallet, network, cloud sync or production private key.
        self.chain = mesh.BlackChpokChain.__new__(mesh.BlackChpokChain)
        self.chain.owner_key_path = self.path
        self.chain.address = "chpok1fixture-member"
        self.chain.google_email = ""
        self.chain._isolated = False
        self.chain._force_non_owner = False
        self.chain.is_2fa_confirmed = Mock(return_value=False)
        self.chain._save_chain = Mock()
        self.credential = "disposable-owner-regression-fixture"
        self.private, public = mesh.generate_ed25519_keypair(self.credential)
        legacy = hashlib.sha256(
            ("CHPOK_OWNER_PUB:" + self.credential).encode()).hexdigest()
        address = "chpok1owner" + legacy[:32]
        self.data = {"private_key": self.credential, "public_key": legacy,
                     "treasury_address": address}
        self.owner_email = "test-owner@example.invalid"
        keys = patch.multiple(mesh, OWNER_PUBLIC_KEY=legacy, OWNER_PUBLIC_KEY_HEX=public,
                              OWNER_TREASURY_ADDRESS=address,
                              OWNER_EMAIL_HASH=hashlib.sha256(
                                  self.owner_email.encode()).hexdigest())
        keys.start()
        self.addCleanup(keys.stop)

    def write(self, data=None):
        self.path.write_text(json.dumps(self.data if data is None else data),
                             encoding="utf-8")

    def assert_denied(self):
        self.assertFalse(self.chain.is_owner())
        with self.assertRaises(PermissionError):
            self.chain._sign_owner_block("test")
        with self.assertRaises(PermissionError):
            self.chain.owner_mint_tokens(recipient="chpok1exampleaddress0000", amount=1)
        with self.assertRaises(PermissionError):
            self.chain.owner_update_economics(worker_pct=90, treasury_pct=7,
                burn_pct=3, reward_per_1k=.5, min_vram=6)
        self.chain._save_chain.assert_not_called()

    def test_missing_key_even_with_correct_email_and_treasury_address(self):
        self.chain.google_email = self.owner_email
        self.chain.address = mesh.OWNER_TREASURY_ADDRESS
        self.assert_denied()

    def test_public_metadata_and_empty_or_wrong_private_key_are_denied(self):
        for credential in ("", None, "another-member-key"):
            with self.subTest(credential=credential):
                self.write(dict(self.data, private_key=credential))
                self.assert_denied()
                self.assertFalse(mesh.verify_single_key_hashes(self.path, True)[0])

    def test_valid_legacy_identity_without_canonical_signing_key_is_denied(self):
        self.write()
        _, unrelated_public = mesh.generate_ed25519_keypair("other-fixture")
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", unrelated_public):
            self.assert_denied()
            self.assertFalse(mesh.verify_single_key_hashes(self.path, True)[0])

    def test_valid_owner_key_signs_then_revocation_blocks_every_entry_point(self):
        self.write()
        self.assertTrue(self.chain.is_owner())
        self.assertTrue(mesh.verify_single_key_hashes(self.path, True)[0])
        prefix, pub, sig = self.chain._sign_owner_block("owner-test").split(":")
        self.assertEqual(prefix, "owner_ed25519")
        self.assertTrue(mesh.verify_ed25519_signature(pub, "owner-test", sig))
        self.path.unlink()
        self.assert_denied()

    def test_valid_key_cannot_bypass_account_and_isolation_restrictions(self):
        self.write()
        self.chain.google_email = "member@example.invalid"
        self.assert_denied()
        self.chain.google_email = self.owner_email
        self.assertTrue(self.chain.is_owner())
        self.chain._isolated = True
        self.assert_denied()
        self.chain._isolated = False
        self.chain._force_non_owner = True
        self.assert_denied()

    def test_invalid_json_and_modified_owner_metadata_fail_closed(self):
        self.path.write_text("{", encoding="utf-8")
        self.assert_denied()
        for field in ("public_key", "treasury_address"):
            self.write(dict(self.data, **{field: "modified"}))
            self.assert_denied()

    def test_mint_and_governance_require_current_canonical_signature(self):
        self.write()
        chain = self.chain
        chain._lock = threading.Lock()
        chain.address = mesh.OWNER_TREASURY_ADDRESS
        chain.params = dict(mesh.DEFAULT_NETWORK_PARAMS)
        ts = time.time() - 1
        prev = "0" * 64
        sender, recipient = "GENESIS", mesh.OWNER_TREASURY_ADDRESS
        sig = "test-genesis"
        bh = chain._compute_hash(0, ts, prev, sender, recipient,
                                 1_000_000.0, 0.0, 0.0, "GENESIS", 0, sig)
        chain.blocks = [mesh.ChpokBlock(0, ts, prev, sender, recipient,
                                       1_000_000.0, 0.0, 0.0, "GENESIS", 0, sig, bh)]
        minted = chain.owner_mint_tokens(recipient=recipient, amount=1)
        self.assertTrue(minted.signature.startswith("owner_ed25519:" + mesh.OWNER_PUBLIC_KEY_HEX + ":"))
        chain.owner_update_economics(worker_pct=80, treasury_pct=15,
                                    burn_pct=5, reward_per_1k=.5, min_vram=6)
        self.assertEqual(chain.validate_ledger_security(chain.blocks), (True, "OK"))
        self.assertEqual(chain._governance_params(chain.blocks[-1])["worker_share_pct"], 80.0)
        # A different public pin must not authorize even otherwise valid blocks.
        _, unrelated = mesh.generate_ed25519_keypair("unrelated-previous-pin-fixture")
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", unrelated):
            self.assertFalse(chain.validate_ledger_security(chain.blocks)[0])
            self.assertFalse(chain.is_owner())

    def test_existing_2fa_still_blocks_owner_operations(self):
        self.write()
        self.chain.is_2fa_confirmed.return_value = True
        with self.assertRaises(PermissionError):
            self.chain.owner_mint_tokens(recipient="chpok1exampleaddress0000", amount=1)
        with self.assertRaises(PermissionError):
            self.chain.owner_update_economics(worker_pct=90, treasury_pct=7,
                burn_pct=3, reward_per_1k=.5, min_vram=6)
        self.chain._save_chain.assert_not_called()

    def test_owner_restore_from_drive_does_not_replace_either_copy(self):
        vault = self.path.parent / "drive"
        vault.mkdir()
        cloud = vault / self.path.name
        cloud.write_text(json.dumps(self.data), encoding="utf-8-sig")
        original = cloud.read_bytes()
        self.assertTrue(mesh.restore_missing_owner_key(self.path.parent, vault))
        self.assertTrue(self.chain.is_owner())
        self.assertEqual(cloud.read_bytes(), original)
        self.path.write_text("invalid local file", encoding="utf-8")
        self.assertFalse(mesh.restore_missing_owner_key(self.path.parent, vault))
        self.assertEqual(self.path.read_text(), "invalid local file")
        self.assertEqual(cloud.read_bytes(), original)
        self.assertFalse(self.chain.is_owner())

    def test_invalid_drive_owner_file_is_not_imported(self):
        vault = self.path.parent / "drive"
        vault.mkdir()
        cloud = vault / self.path.name
        cloud.write_text(json.dumps(dict(self.data, private_key="not-owner")),
                         encoding="utf-8")
        self.assertFalse(mesh.restore_missing_owner_key(self.path.parent, vault))
        self.assertFalse(self.path.exists())

    def test_safe_diagnostics_distinguish_key_failures(self):
        self.assertEqual(self.chain.owner_access_status(), "OWNER_LOCAL_KEY_MISSING")
        self.path.write_text("{", encoding="utf-8")
        self.assertEqual(self.chain.owner_access_status(), "OWNER_KEY_FORMAT_INVALID")
        self.write(dict(self.data, public_key="wrong"))
        self.assertEqual(self.chain.owner_access_status(), "OWNER_IDENTITY_MISMATCH")
        self.write()
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", "0" * 64):
            self.assertEqual(self.chain.owner_access_status(), "OWNER_SIGNATURE_MISMATCH")
        self.chain.google_email = "member@example.invalid"
        self.assertEqual(self.chain.owner_access_status(), "OWNER_ACCOUNT_MISMATCH")
        self.chain.google_email = self.owner_email
        self.assertEqual(self.chain.owner_access_status(), "OWNER_VERIFIED")

    def test_owner_page_is_created_when_verified_key_becomes_available(self):
        ui = SimpleNamespace(node=SimpleNamespace(chain=self.chain),
                             _wallet_authorized=True, _login_identity=self.chain.address,
                             _vault_owner_status="SYNCED", _owner_page=None, _role_badge=None)
        ui._owner_access_allowed = lambda: WalletCabinetDialog._owner_access_allowed(ui)
        def build_page():
            ui._owner_page = object()
        ui._build_owner_page = Mock(side_effect=build_page)
        self.assertFalse(WalletCabinetDialog._sync_owner_access(ui))
        ui._build_owner_page.assert_not_called()
        self.write()
        self.assertTrue(WalletCabinetDialog._sync_owner_access(ui))
        self.assertTrue(WalletCabinetDialog._sync_owner_access(ui))
        ui._build_owner_page.assert_called_once_with()

    def _sync_fixture(self):
        vault = self.path.parent / "drive"
        vault.mkdir()
        p = patch.object(mesh, "find_desktop_gdrive_vault", return_value=vault)
        p.start()
        self.addCleanup(p.stop)
        return vault

    def _wallet_fixture(self):
        secret = "a" * 64
        _, pub = mesh.generate_ed25519_keypair(secret)
        return {"secret": secret, "address": mesh.address_from_pubkey(pub)}

    def test_both_keys_backup_and_restore_in_both_directions(self):
        vault = self._sync_fixture()
        wallet = self.path.parent / "chpok_wallet.key"
        wallet.write_text(json.dumps(self._wallet_fixture()), encoding="utf-8")
        self.write()
        first = mesh.smart_sync_existing_gdrive_keys(self.path.parent)
        self.assertEqual((first["wallet"], first["owner"], first["updated"]), ("SYNCED", "SYNCED", 2))
        for local in (self.path, wallet):
            cloud = vault / local.name
            self.assertEqual(local.read_bytes(), cloud.read_bytes())
            local.unlink()
        second = mesh.smart_sync_existing_gdrive_keys(self.path.parent)
        self.assertEqual((second["wallet"], second["owner"], second["updated"]), ("SYNCED", "SYNCED", 2))
        self.assertTrue(self.chain.is_owner())

    def test_member_wallet_sync_without_owner_key(self):
        vault = self._sync_fixture()
        wallet = self.path.parent / "chpok_wallet.key"
        wallet.write_text(json.dumps(self._wallet_fixture()), encoding="utf-8")
        result = mesh.smart_sync_existing_gdrive_keys(self.path.parent)
        self.assertEqual(result["wallet"], "SYNCED")
        self.assertEqual(result["owner"], "ABSENT")
        self.assertFalse((vault / self.path.name).exists())
        self.assertFalse(self.chain.is_owner())

    def test_conflicting_owner_copies_are_not_overwritten(self):
        vault = self._sync_fixture()
        self.write()
        cloud = vault / self.path.name
        cloud.write_text(json.dumps(dict(self.data, note="different")), encoding="utf-8")
        old = (self.path.read_bytes(), cloud.read_bytes())
        result = mesh.smart_sync_existing_gdrive_keys(self.path.parent)
        self.assertEqual(result["owner"], "CONFLICT")
        self.assertEqual((self.path.read_bytes(), cloud.read_bytes()), old)

    def test_wallet_sync_does_not_replace_identity_or_downgrade_2fa(self):
        vault = self._sync_fixture()
        local = self.path.parent / "chpok_wallet.key"
        cloud = vault / local.name
        plain = self._wallet_fixture()
        protected = dict(plain, totp_confirmed=True, totp_secret_enc="fixture")
        local.write_text(json.dumps(plain), encoding="utf-8")
        cloud.write_text(json.dumps(protected), encoding="utf-8")
        self.assertEqual(mesh.smart_sync_existing_gdrive_keys(self.path.parent)["wallet"], "SYNCED")
        self.assertEqual(json.loads(local.read_text()), protected)
        local.write_text(json.dumps(plain), encoding="utf-8")
        self.assertEqual(mesh.smart_sync_existing_gdrive_keys(self.path.parent, allow_wallet_pull=False)["wallet"], "REOPEN_REQUIRED")
        self.assertEqual(json.loads(cloud.read_text()), protected)
        secret = "b" * 64
        _, pub = mesh.generate_ed25519_keypair(secret)
        local.write_text(json.dumps({"secret": secret, "address": mesh.address_from_pubkey(pub)}), encoding="utf-8")
        self.assertEqual(mesh.smart_sync_existing_gdrive_keys(self.path.parent)["wallet"], "CONFLICT")
        self.assertEqual(json.loads(cloud.read_text()), protected)

    def test_cabinet_requires_drive_and_matching_wallet(self):
        data = self._wallet_fixture()
        self.chain.wallet_path = self.path.parent / "chpok_wallet.key"
        self.chain.wallet_path.write_text(json.dumps(data), encoding="utf-8")
        self.chain.address, self.chain._secret = data["address"], data["secret"]
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=None):
            self.assertEqual(self.chain.prepare_wallet_cabinet()["wallet"], "DRIVE_OFFLINE")
        self._sync_fixture()
        result = self.chain.prepare_wallet_cabinet()
        self.assertEqual(result["wallet"], "SYNCED")
        self.chain.address = "different"
        self.assertEqual(self.chain.prepare_wallet_cabinet()["wallet"], "RESTART_REQUIRED")

    def test_owner_tab_requires_synced_owner_copies(self):
        self.write()
        ui = SimpleNamespace(node=SimpleNamespace(chain=self.chain), _vault_owner_status="CONFLICT",
                             _wallet_authorized=True, _login_identity=self.chain.address)
        self.assertFalse(WalletCabinetDialog._owner_access_allowed(ui))
        ui._vault_owner_status = "SYNCED"
        self.assertTrue(WalletCabinetDialog._owner_access_allowed(ui))

    def test_personal_cabinet_opt_out_cannot_promote_later_owner_sync(self):
        self.write()
        ui = SimpleNamespace(node=SimpleNamespace(chain=self.chain),
                             _wallet_authorized=True, _login_identity=self.chain.address,
                             _vault_owner_status="ABSENT", _cabinet_entry_bypassed=True)
        self.assertFalse(WalletCabinetDialog._owner_access_allowed(ui))
        ui._vault_owner_status = "SYNCED"
        self.assertFalse(WalletCabinetDialog._owner_access_allowed(ui))
        ui._cabinet_entry_bypassed = False
        self.assertTrue(WalletCabinetDialog._owner_access_allowed(ui))

    def test_owner_cabinet_denies_missing_login_sync_and_wrong_identity(self):
        self.write()
        ui = SimpleNamespace(node=SimpleNamespace(chain=self.chain))
        self.assertFalse(WalletCabinetDialog._owner_access_allowed(ui))
        ui._wallet_authorized = True
        ui._login_identity = self.chain.address
        self.assertFalse(WalletCabinetDialog._owner_access_allowed(ui))
        ui._vault_owner_status = "SYNCED"
        self.assertTrue(WalletCabinetDialog._owner_access_allowed(ui))
        ui._login_identity = "different"
        self.assertFalse(WalletCabinetDialog._owner_access_allowed(ui))

    def test_revoked_key_removes_open_owner_page_and_badge(self):
        import tkinter as tk
        from tkinter import ttk
        try:
            root = tk.Tk()
        except tk.TclError as exc:
            self.skipTest(f"Tk display unavailable: {exc}")
        self.addCleanup(root.destroy)
        nb = ttk.Notebook(root)
        member = ttk.Frame(nb)
        owner = ttk.Frame(nb)
        nb.add(member, text="Wallet")
        nb.add(owner, text="Owner")
        nb.select(owner)
        badge = tk.Label(root, text="OWNER")
        ui = SimpleNamespace(node=SimpleNamespace(chain=self.chain), nb=nb,
                             _wallet_authorized=True, _login_identity=self.chain.address,
                             _vault_owner_status="SYNCED", _owner_page=owner, _role_badge=badge)
        ui._owner_access_allowed = lambda: WalletCabinetDialog._owner_access_allowed(ui)
        ui._sync_owner_access = lambda: WalletCabinetDialog._sync_owner_access(ui)
        self.write()
        self.assertTrue(ui._sync_owner_access())
        self.assertIn(str(owner), nb.tabs())
        self.path.unlink()
        self.assertFalse(ui._sync_owner_access())
        self.assertEqual(nb.tabs(), (str(member),))
        self.assertFalse(owner.winfo_exists())
        self.assertIsNone(ui._owner_page)
        self.assertEqual(badge.cget("text"), "MEMBER")
        self.assertFalse(ui._sync_owner_access())


if __name__ == "__main__":
    unittest.main()


class EncryptedOwnerSigningTests(unittest.TestCase):
    def setUp(self):
        OwnerAuthorizationTests.setUp(self)
        self.cloud = self.path.parent / "cloud"
        self.cloud.mkdir()
        self.phrase = "independent synthetic owner recovery phrase"
        self.wallet_phrase = "independent synthetic wallet recovery phrase"
        self.chain._lock = threading.Lock()
        self.chain.get_onchain_2fa_commitment = Mock(return_value="")

    def create_revision(self):
        from blackchpok_ide import portable_key_vault
        return portable_key_vault.create_owner_revision(
            json.dumps(self.data).encode(), self.phrase, self.path.parent, self.cloud,
            wallet_passphrase=self.wallet_phrase)

    def signer(self, revision, digest):
        from blackchpok_ide.encrypted_owner_storage import EncryptedOwnerSigner
        return EncryptedOwnerSigner(revision, digest, self.path.parent, self.cloud, consent=True)

    def test_independent_encrypted_owner_signs_without_plaintext(self):
        revision, digest = self.create_revision()
        signer = self.signer(revision, digest)
        signature = signer.sign("synthetic-message", self.phrase, google_email=self.owner_email)
        prefix, pub, sig = signature.split(":")
        self.assertEqual(prefix, "owner_ed25519")
        self.assertEqual(pub, mesh.OWNER_PUBLIC_KEY_HEX)
        self.assertTrue(mesh.verify_governance_command("synthetic-message", sig))
        self.assertFalse(self.path.exists())
        self.assertFalse((self.cloud / self.path.name).exists())

    def test_encrypted_owner_refuses_wallet_phrase_and_wrong_account(self):
        revision, digest = self.create_revision()
        signer = self.signer(revision, digest)
        with self.assertRaises(ValueError):
            signer.sign("synthetic-message", self.wallet_phrase)
        with self.assertRaises(PermissionError):
            signer.sign("synthetic-message", self.phrase, google_email="member@example.invalid")

    def test_signing_rejects_missing_copy_and_checkpoint_mismatch_without_repair(self):
        revision, digest = self.create_revision()
        with self.assertRaises(ValueError):
            self.signer(revision, "0"*64).sign("synthetic-message", self.phrase)
        path = self.cloud / "encrypted_owner_revisions" / revision / "owner_master.key.enc"
        path.unlink()
        with self.assertRaises((FileNotFoundError, ValueError, PermissionError)):
            self.signer(revision, digest).sign("synthetic-message", self.phrase)
        self.assertFalse(path.exists())

    def test_owner_signing_preview_requires_existing_role_and_bound_2fa(self):
        revision, digest = self.create_revision()
        chain = self.chain
        chain.is_2fa_confirmed.return_value = True
        chain.totp_secret = mesh.generate_totp_secret()
        code = mesh.compute_totp_code(chain.totp_secret)
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises(PermissionError):
                chain.verify_encrypted_owner_signing(revision, digest, self.phrase,
                                                    consent=True, totp_code=code)
            self.path.write_text(json.dumps(self.data), encoding="utf-8")
            with self.assertRaises(PermissionError):
                chain.verify_encrypted_owner_signing(revision, digest, self.phrase, consent=True)
            chain.get_onchain_2fa_commitment.return_value = "0"*64
            with self.assertRaises(PermissionError):
                chain.verify_encrypted_owner_signing(revision, digest, self.phrase,
                                                    consent=True, totp_code=code)
            chain.get_onchain_2fa_commitment.return_value = hashlib.sha256(
                f"CHPOK_2FA_COMMIT:{chain.totp_secret}".encode()).hexdigest()
            self.assertEqual(chain.verify_encrypted_owner_signing(
                revision, digest, self.phrase, consent=True, totp_code=code),
                "ENCRYPTED_OWNER_SIGNING_VERIFIED")
        chain._save_chain.assert_not_called()


    def _operation_fixture(self):
        chain = self.chain
        secret = "a" * 64
        _, public = mesh.generate_ed25519_keypair(secret)
        chain.address = mesh.address_from_pubkey(public)
        chain._secret = secret
        chain.wallet_path = self.path.parent / "chpok_wallet.key"
        chain.wallet_path.write_text(json.dumps({"address": chain.address, "secret": secret,
                                     "google_email": self.owner_email}), encoding="utf-8")
        chain.google_email = self.owner_email
        chain.totp_secret = mesh.generate_totp_secret()
        chain.params = dict(mesh.DEFAULT_NETWORK_PARAMS)
        ts = time.time() - 1
        sender, recipient, prev, sig = "GENESIS", mesh.OWNER_TREASURY_ADDRESS, "0"*64, "fixture-genesis"
        bh = chain._compute_hash(0, ts, prev, sender, recipient, 1_000_000., 0., 0., "GENESIS", 0, sig)
        chain.blocks = [mesh.ChpokBlock(0, ts, prev, sender, recipient,
                                       1_000_000., 0., 0., "GENESIS", 0, sig, bh)]
        revision, digest = self.create_revision()
        return chain, (revision, digest, self.phrase)


    def test_signed_state_review_uses_real_encrypted_owner_without_plaintext(self):
        from dataclasses import asdict
        from blackchpok_ide import ledger_migration as migration
        chain, auth = self._operation_fixture()
        chain.chain_path = self.path.parent / "chpok_ledger.json"
        chain.chain_path.write_text(json.dumps([asdict(b) for b in chain.blocks]), encoding="utf-8")
        raw = chain.chain_path.read_bytes()
        digest, _ = migration.prepare_live_review(chain)
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises(ValueError):
                migration.sign_live_review(chain, digest, consent=True,
                    encrypted_owner=(auth[0], auth[1], "wrong"))
            receipt = migration.sign_live_review(chain, digest, consent=True, encrypted_owner=auth)
        self.assertTrue(migration.verify_review_receipt(raw, receipt))
        self.assertFalse(receipt["activation_authorized"])
        self.assertFalse(self.path.exists())
        self.assertEqual(chain.chain_path.read_bytes(), raw)
        chain._save_chain.assert_not_called()


    def test_transition_review_real_encrypted_owner_and_independent_member(self):
        from dataclasses import asdict
        from blackchpok_ide import ledger_migration as migration
        from blackchpok_ide import ledger_transition as transition, device_key_store as device
        chain, auth = self._operation_fixture()
        _, chain.public_key_hex = mesh.generate_ed25519_keypair(chain._secret)
        legacy = "chpok1" + hashlib.sha256(chain._secret.encode()).hexdigest()[:38]
        previous = chain.blocks[-1].block_hash
        ts = time.time() - 1
        sig = "a"*64
        bh = chain._compute_hash(1, ts, previous, "OWNER_MINT", legacy,
                                 1., 0., 0., "OWNER_GOVERNANCE", 0, sig)
        chain.blocks.append(mesh.ChpokBlock(1, ts, previous, "OWNER_MINT", legacy,
                                            1., 0., 0., "OWNER_GOVERNANCE", 0, sig, bh))
        chain.chain_path = self.path.parent / "chpok_ledger.json"
        chain.chain_path.write_text(json.dumps([asdict(b) for b in chain.blocks]), encoding="utf-8")
        raw = chain.chain_path.read_bytes()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            digest, _ = migration.prepare_live_review(chain)
            receipt = migration.sign_live_review(chain, digest, consent=True, encrypted_owner=auth)
            with patch.object(device, "require_review_receipt", return_value=receipt):
                digest, _ = transition.prepare_live_transition_review(chain)
                with self.assertRaises(ValueError):
                    transition.sign_live_transition_review(chain, digest, consent=True,
                        encrypted_owner=(auth[0], auth[1], "wrong"))
                cert = transition.sign_live_transition_review(chain, digest, consent=True,
                    encrypted_owner=auth)
        self.assertTrue(transition.verify_transition_certificate(raw, receipt, cert))
        self.assertEqual(cert["plan"]["opening_accounts_micro_chpok"][chain.address], 1_000_000)
        self.assertFalse(self.path.exists())
        self.assertEqual(chain.chain_path.read_bytes(), raw)
        chain._save_chain.assert_not_called()

    def test_encrypted_owner_mint_and_governance_without_legacy_key(self):
        chain, auth = self._operation_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            block = chain.owner_mint_tokens(recipient=chain.address, amount=1, encrypted_owner=auth)
            self.assertTrue(block.signature.startswith("owner_ed25519:"))
            chain.owner_update_economics(worker_pct=80, treasury_pct=15, burn_pct=5,
                reward_per_1k=.5, min_vram=6, encrypted_owner=auth)
        self.assertEqual(chain.validate_ledger_security(chain.blocks), (True, "OK"))
        self.assertFalse(self.path.exists())

    def test_encrypted_owner_bad_phrase_never_falls_back_to_legacy(self):
        chain, auth = self._operation_fixture()
        self.path.write_text(json.dumps(self.data), encoding="utf-8")
        before = list(chain.blocks)
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises(ValueError):
                chain.owner_mint_tokens(recipient=chain.address, amount=1,
                                       encrypted_owner=(auth[0], auth[1], "wrong"))
        self.assertEqual(chain.blocks, before)
        chain._save_chain.assert_not_called()

    def test_encrypted_owner_requires_bound_authenticator(self):
        chain, auth = self._operation_fixture()
        wallet = json.loads(chain.wallet_path.read_text())
        wallet["totp_confirmed"] = True
        wallet["totp_secret"] = chain.totp_secret
        chain.wallet_path.write_text(json.dumps(wallet), encoding="utf-8")
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises(PermissionError):
                chain.owner_mint_tokens(recipient=chain.address, amount=1, encrypted_owner=auth)
            code = mesh.compute_totp_code(chain.totp_secret)
            chain.owner_mint_tokens(recipient=chain.address, amount=1,
                                   encrypted_owner=auth, totp_code=code)
        self.assertEqual(len(chain.blocks), 2)

    def test_encrypted_owner_transfer_signs_treasury_and_audits_ledger(self):
        chain, auth = self._operation_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises(PermissionError):
                chain.transfer(recipient=chain.address, amount=1, encrypted_owner=auth)
            self.assertEqual(len(chain.blocks), 1)
            wallet = json.loads(chain.wallet_path.read_text(encoding="utf-8"))
            wallet.update(totp_confirmed=True, totp_secret=chain.totp_secret)
            chain.wallet_path.write_text(json.dumps(wallet), encoding="utf-8")
            chain.is_2fa_confirmed.return_value = True
            with self.assertRaises(PermissionError):
                chain.transfer(recipient=chain.address, amount=1, encrypted_owner=auth)
            self.assertEqual(len(chain.blocks), 1)
            block = chain.transfer(recipient=chain.address, amount=1, encrypted_owner=auth,
                                   totp_code=mesh.compute_totp_code(chain.totp_secret))
        self.assertEqual(block.sender, mesh.OWNER_TREASURY_ADDRESS)
        self.assertTrue(block.signature.startswith("owner_ed25519:"))
        self.assertEqual(chain.validate_ledger_security(chain.blocks), (True, "OK"))
        self.assertFalse(self.path.exists())


    def test_encrypted_owner_session_without_legacy_file(self):
        chain, auth = self._operation_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            session = chain.authorize_encrypted_owner_session(*auth, consent=True)
            self.assertTrue(chain.encrypted_owner_session_valid(session))
            self.assertNotIn(self.phrase, repr(session))
            self.assertFalse(self.path.exists())
            with patch.object(mesh.time, "monotonic", return_value=session[4] + 1):
                self.assertFalse(chain.encrypted_owner_session_valid(session))
            self.assertFalse(chain.encrypted_owner_session_valid(session[:-1] + ("forged",)))
        chain._save_chain.assert_not_called()

    def test_encrypted_owner_session_revoked_by_copy_change(self):
        chain, auth = self._operation_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            session = chain.authorize_encrypted_owner_session(*auth, consent=True)
            path = self.cloud / "encrypted_owner_revisions" / auth[0] / "owner_master.key.enc"
            path.unlink()
            self.assertFalse(chain.encrypted_owner_session_valid(session))
            self.assertFalse(path.exists())

    def test_encrypted_owner_session_requires_authenticator_when_bound(self):
        chain, auth = self._operation_fixture()
        wallet = json.loads(chain.wallet_path.read_text())
        wallet.update(totp_confirmed=True, totp_secret=chain.totp_secret)
        chain.wallet_path.write_text(json.dumps(wallet), encoding="utf-8")
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises(PermissionError):
                chain.authorize_encrypted_owner_session(*auth, consent=True)
            code = mesh.compute_totp_code(chain.totp_secret)
            session = chain.authorize_encrypted_owner_session(*auth, consent=True, totp_code=code)
            self.assertTrue(chain.encrypted_owner_session_valid(session))
            chain.google_email = "different@example.invalid"
            self.assertFalse(chain.encrypted_owner_session_valid(session))
