"""Cross-platform portable key format tests using only synthetic credentials."""
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from blackchpok_ide import portable_key_vault as vault
from blackchpok_ide import swarm_mesh as mesh


class PortableKeyVaultTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.local = Path(tmp.name) / "local"
        self.cloud = Path(tmp.name) / "cloud"
        self.local.mkdir()
        self.cloud.mkdir()
        self.password = "synthetic recovery phrase 41"
        secret = "a" * 64
        _, pub = mesh.generate_ed25519_keypair(secret)
        self.raw = json.dumps({"secret": secret, "address": mesh.address_from_pubkey(pub),
                               "totp_confirmed": True, "totp_secret_enc": "synthetic",
                               "auth_verifier": "fixture"}, indent=2).encode()

    def stage(self, raw=None, password=None):
        return vault.stage_encrypted_pair(self.raw if raw is None else raw, "wallet",
                                          self.password if password is None else password,
                                          self.local, self.cloud)

    def test_round_trip_preserves_exact_wallet_bytes_and_2fa(self):
        blob = vault.seal_key(self.raw, "wallet", self.password)
        self.assertNotIn(b'"secret"', blob)
        self.assertEqual(vault.open_key(blob, "wallet", self.password), self.raw)
        self.assertNotEqual(vault.seal_key(self.raw, "wallet", self.password), blob)

    def test_wrong_password_role_and_tampering_fail_closed(self):
        blob = vault.seal_key(self.raw, "wallet", self.password)
        for changed, kind, password in (
            (blob, "wallet", "wrong passphrase"),
            (blob, "owner", self.password),
            (blob[:-8], "wallet", self.password),
        ):
            with self.assertRaises(ValueError):
                vault.open_key(changed, kind, password)

    def test_invalid_identity_and_short_passphrase_are_rejected(self):
        for raw, password in ((b"{}", self.password), (self.raw, "123456")):
            with self.assertRaises(ValueError):
                self.stage(raw, password)
        self.assertEqual(list(self.local.iterdir()), [])
        self.assertEqual(list(self.cloud.iterdir()), [])

    def test_owner_requires_canonical_signing_identity(self):
        credential = "synthetic-owner-portable-fixture"
        legacy = hashlib.sha256(("CHPOK_OWNER_PUB:" + credential).encode()).hexdigest()
        _, public = mesh.generate_ed25519_keypair(credential)
        treasury = "chpok1owner" + legacy[:32]
        raw = json.dumps({"private_key": credential, "public_key": legacy,
                          "treasury_address": treasury}).encode()
        with patch.multiple(mesh, OWNER_PUBLIC_KEY=legacy, OWNER_PUBLIC_KEY_HEX=public,
                            OWNER_TREASURY_ADDRESS=treasury):
            blob = vault.seal_key(raw, "owner", self.password)
            self.assertEqual(vault.open_key(blob, "owner", self.password), raw)
            with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", "0" * 64):
                with self.assertRaises(ValueError):
                    vault.open_key(blob, "owner", self.password)

    def test_stage_and_restore_both_directions_without_touching_legacy(self):
        legacy = self.local / "chpok_wallet.key"
        legacy.write_bytes(self.raw)
        self.assertEqual(self.stage(), "SYNCED")
        local = self.local / "chpok_wallet.key.enc"
        cloud = self.cloud / "chpok_wallet.key.enc"
        encrypted = local.read_bytes()
        self.assertEqual(cloud.read_bytes(), encrypted)
        for missing in (local, cloud):
            missing.unlink()
            self.assertEqual(self.stage(), "SYNCED")
            self.assertEqual(missing.read_bytes(), encrypted)
        self.assertEqual(legacy.read_bytes(), self.raw)

    def test_conflict_and_partial_write_preserve_existing_files(self):
        local = self.local / "chpok_wallet.key.enc"
        cloud = self.cloud / "chpok_wallet.key.enc"
        local.write_bytes(vault.seal_key(self.raw, "wallet", self.password))
        cloud.write_bytes(vault.seal_key(self.raw, "wallet", self.password))
        for existing in (cloud.read_bytes(), b"partial ciphertext"):
            cloud.write_bytes(existing)
            before = local.read_bytes()
            with self.assertRaises(ValueError):
                self.stage()
            self.assertEqual(local.read_bytes(), before)
            self.assertEqual(cloud.read_bytes(), existing)

    def test_interrupted_second_copy_can_resume_from_first(self):
        original = vault._publish
        def fail_cloud(path, data):
            if path.parent == self.cloud:
                raise OSError("synthetic interruption")
            original(path, data)
        with patch.object(vault, "_publish", side_effect=fail_cloud):
            with self.assertRaises(OSError):
                self.stage()
        local = self.local / "chpok_wallet.key.enc"
        cloud = self.cloud / "chpok_wallet.key.enc"
        self.assertTrue(local.is_file())
        self.assertFalse(cloud.exists())
        self.assertEqual(self.stage(), "SYNCED")
        self.assertEqual(local.read_bytes(), cloud.read_bytes())

    def test_same_directory_is_not_two_backups(self):
        with self.assertRaises(ValueError):
            vault.stage_encrypted_pair(self.raw, "wallet", self.password,
                                       self.local, self.local)
        self.assertEqual(list(self.local.iterdir()), [])


    def test_recover_without_any_plaintext_and_restore_missing_copy(self):
        self.stage()
        local = self.local / "chpok_wallet.key.enc"
        cloud = self.cloud / "chpok_wallet.key.enc"
        for missing in (local, cloud):
            missing.unlink()
            self.assertEqual(vault.recover_encrypted_pair("wallet", self.password,
                             self.local, self.cloud), self.raw)
            self.assertEqual(local.read_bytes(), cloud.read_bytes())
        self.assertFalse((self.local / "chpok_wallet.key").exists())
        self.assertFalse((self.cloud / "chpok_wallet.key").exists())

    def test_recovery_wrong_password_does_not_create_missing_copy(self):
        self.stage()
        local = self.local / "chpok_wallet.key.enc"
        local.unlink()
        with self.assertRaises(ValueError):
            vault.recover_encrypted_pair("wallet", "wrong password", self.local, self.cloud)
        self.assertFalse(local.exists())

    def _live_fixture(self):
        import threading
        chain = mesh.BlackChpokChain.__new__(mesh.BlackChpokChain)
        chain.wallet_path = self.local / "chpok_wallet.key"
        chain.owner_key_path = self.local / "owner_master.key"
        chain.wallet_path.write_bytes(self.raw)
        (self.cloud / "chpok_wallet.key").write_bytes(self.raw)
        data = json.loads(self.raw)
        chain.address, chain._secret = data["address"], data["secret"]
        chain._isolated = False
        chain.totp_secret = mesh.generate_totp_secret()
        chain._lock = threading.Lock()
        return chain

    def test_chain_backup_requires_consent_and_matching_identity(self):
        chain = self._live_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises(PermissionError):
                chain.prepare_encrypted_key_backup(self.password)
            chain.address = "different"
            with self.assertRaises(PermissionError):
                chain.prepare_encrypted_key_backup(self.password, consent=True)
        self.assertFalse((self.local / "chpok_wallet.key.enc").exists())

    def test_chain_backup_preserves_plaintext_and_does_not_grant_owner(self):
        chain = self._live_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises(PermissionError):
                chain.prepare_encrypted_key_backup(self.password, consent=True, include_owner=True,
                                                   totp_code=mesh.compute_totp_code(chain.totp_secret))
            self.assertFalse((self.local / "chpok_wallet.key.enc").exists())
            self.assertEqual(chain.prepare_encrypted_key_backup(self.password, consent=True,
                             totp_code=mesh.compute_totp_code(chain.totp_secret)),
                             {"wallet": "SYNCED"})
        self.assertEqual(chain.wallet_path.read_bytes(), self.raw)
        self.assertFalse((self.local / "owner_master.key.enc").exists())
        self.assertEqual(vault.recover_encrypted_pair("wallet", self.password,
                         self.local, self.cloud), self.raw)

    def test_explicit_vault_path_is_authoritative_on_all_platforms(self):
        with patch.object(mesh, "default_chain_dir", return_value=self.local):
            for system in ("Windows", "Linux", "Darwin"):
                with patch.object(mesh.platform, "system", return_value=system), patch.dict(
                        mesh.os.environ, {"BLACKCHPOK_VAULT_DIR": str(self.cloud)}):
                    self.assertEqual(mesh.find_desktop_gdrive_vault(), self.cloud)
            for invalid in (str(self.cloud / "missing"), str(self.local), "relative"):
                with patch.dict(mesh.os.environ, {"BLACKCHPOK_VAULT_DIR": invalid}):
                    self.assertIsNone(mesh.find_desktop_gdrive_vault())


    def test_macos_encrypted_vault_discovery_refuses_ambiguous_accounts(self):
        with TemporaryDirectory() as folder:
            home = Path(folder)
            provider = home / "Library" / "CloudStorage"
            first = provider / "GoogleDrive-first" / "My Drive" / "BlackChpokIDE_Vault"
            first.mkdir(parents=True)
            (first / "encrypted_key_revisions").mkdir()
            second = provider / "GoogleDrive-second" / "My Drive" / "BlackChpokIDE_Vault"
            with patch.object(mesh.Path, "home", return_value=home), patch.object(
                    mesh.platform, "system", return_value="Darwin"), patch.object(
                    mesh, "default_chain_dir", return_value=self.local), patch.dict(
                    mesh.os.environ, {"BLACKCHPOK_VAULT_DIR": ""}):
                self.assertEqual(mesh.find_desktop_gdrive_vault(), first)
                second.mkdir(parents=True)
                self.assertIsNone(mesh.find_desktop_gdrive_vault())
                with patch.dict(mesh.os.environ, {"BLACKCHPOK_VAULT_DIR": str(first)}):
                    self.assertEqual(mesh.find_desktop_gdrive_vault(), first)

    def test_desktop_wallet_creation_requires_connected_vault(self):
        from types import SimpleNamespace
        host = SimpleNamespace(wallet_path=self.local / "chpok_wallet.key",
                               chain_path=self.local / "chpok_ledger.json",
                               _uses_desktop_vault=True)
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=None), patch.object(
                mesh.secrets, "token_hex") as generate:
            with self.assertRaises(PermissionError):
                mesh.BlackChpokChain._load_wallet(host)
            generate.assert_not_called()
        self.assertFalse(host.wallet_path.exists())

    def test_configured_cloud_vault_cannot_overlap_local_chain(self):
        nested = self.local / "cloud"
        nested.mkdir()
        with patch.object(mesh, "default_chain_dir", return_value=self.local):
            for path in (nested, self.local.parent):
                with patch.dict(mesh.os.environ, {"BLACKCHPOK_VAULT_DIR": str(path)}):
                    self.assertIsNone(mesh.find_desktop_gdrive_vault())

    def test_confirmed_2fa_requires_fresh_code_before_staging(self):
        chain = self._live_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises(PermissionError):
                chain.prepare_encrypted_key_backup(self.password, consent=True)
        self.assertFalse((self.local / "chpok_wallet.key.enc").exists())
        self.assertFalse((self.cloud / "chpok_wallet.key.enc").exists())


    def test_new_revision_preserves_old_snapshot_after_wallet_update(self):
        chain = self._live_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            first = chain.prepare_encrypted_key_backup(self.password, consent=True,
                         totp_code=mesh.compute_totp_code(chain.totp_secret), new_revision=True)
            changed = json.loads(self.raw)
            changed["gpu_allocation_pct"] = 60
            raw2 = json.dumps(changed).encode()
            chain.wallet_path.write_bytes(raw2)
            (self.cloud / "chpok_wallet.key").write_bytes(raw2)
            second = chain.prepare_encrypted_key_backup(self.password, consent=True,
                         totp_code=mesh.compute_totp_code(chain.totp_secret), new_revision=True)
        self.assertNotEqual(first["revision"], second["revision"])
        self.assertEqual(vault.recover_encrypted_revision(first["revision"], "wallet",
                         self.password, self.local, self.cloud), self.raw)
        self.assertEqual(vault.recover_encrypted_revision(second["revision"], "wallet",
                         self.password, self.local, self.cloud), raw2)

    def test_revision_recovery_recreates_missing_directory_only_after_authentication(self):
        import shutil
        revision = vault.create_encrypted_revision(self.raw, self.password, self.local, self.cloud)
        local = self.local / "encrypted_key_revisions" / revision
        cloud = self.cloud / "encrypted_key_revisions" / revision
        shutil.rmtree(local)
        with self.assertRaises(ValueError):
            vault.recover_encrypted_revision(revision, "wallet", "wrong", self.local, self.cloud)
        self.assertFalse(local.exists())
        self.assertEqual(vault.recover_encrypted_revision(revision, "wallet", self.password,
                         self.local, self.cloud), self.raw)
        self.assertEqual((local / "chpok_wallet.key.enc").read_bytes(),
                         (cloud / "chpok_wallet.key.enc").read_bytes())

    def test_revision_path_traversal_rejected(self):
        with self.assertRaises(ValueError):
            vault.recover_encrypted_revision("../outside", "wallet", self.password,
                                             self.local, self.cloud)

    def test_encrypted_artifact_blocks_fresh_wallet_creation(self):
        from unittest.mock import Mock
        chain = mesh.BlackChpokChain.__new__(mesh.BlackChpokChain)
        chain.wallet_path = self.local / "chpok_wallet.key"
        chain.chain_path = self.local / "chpok_ledger.json"
        chain._uses_desktop_vault = True
        chain._save_wallet_fields = Mock()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            for directory in (self.local, self.cloud):
                artifact = directory / "chpok_wallet.key.enc"
                artifact.write_bytes(b"synthetic recovery evidence")
                with self.assertRaises(PermissionError):
                    chain._load_wallet()
                artifact.unlink()
            (self.cloud / "encrypted_key_revisions").mkdir()
            with self.assertRaises(PermissionError):
                chain._load_wallet()
        chain._save_wallet_fields.assert_not_called()


    def test_manifest_binds_revision_and_ciphertext(self):
        first = vault.create_encrypted_revision(self.raw, self.password, self.local, self.cloud)
        second = vault.create_encrypted_revision(self.raw, self.password, self.local, self.cloud)
        for root in (self.local, self.cloud):
            base = root / "encrypted_key_revisions"
            (base / second / "chpok_wallet.key.enc").write_bytes(
                (base / first / "chpok_wallet.key.enc").read_bytes())
        with self.assertRaises(ValueError):
            vault.recover_encrypted_revision(second, "wallet", self.password, self.local, self.cloud)

    def test_manifest_substitution_between_revision_ids_rejected(self):
        first = vault.create_encrypted_revision(self.raw, self.password, self.local, self.cloud)
        second = vault.create_encrypted_revision(self.raw, self.password, self.local, self.cloud)
        for root in (self.local, self.cloud):
            base = root / "encrypted_key_revisions"
            for name in ("chpok_wallet.key.enc", "revision.manifest.enc"):
                (base / second / name).write_bytes((base / first / name).read_bytes())
        with self.assertRaises(ValueError):
            vault.recover_encrypted_revision(second, "wallet", self.password, self.local, self.cloud)

    def test_independent_checkpoint_rejects_old_revision(self):
        first = vault.create_encrypted_revision(self.raw, self.password, self.local, self.cloud)
        second = vault.create_encrypted_revision(self.raw, self.password, self.local, self.cloud)
        checkpoint = vault.verify_revision_checkpoint(second, self.password, self.local, self.cloud)
        self.assertEqual(len(checkpoint), 64)
        with self.assertRaises(ValueError):
            vault.recover_encrypted_revision(first, "wallet", self.password, self.local, self.cloud,
                                             expected_manifest_sha256=checkpoint)
        self.assertEqual(vault.recover_encrypted_revision(second, "wallet", self.password,
                         self.local, self.cloud, expected_manifest_sha256=checkpoint), self.raw)

    def test_missing_manifest_requires_explicit_legacy_opt_in(self):
        revision = vault.create_encrypted_revision(self.raw, self.password, self.local, self.cloud)
        checkpoint = vault.verify_revision_checkpoint(revision, self.password, self.local, self.cloud)
        for root in (self.local, self.cloud):
            (root / "encrypted_key_revisions" / revision / "revision.manifest.enc").unlink()
        with self.assertRaises(ValueError):
            vault.recover_encrypted_revision(revision, "wallet", self.password, self.local, self.cloud)
        with self.assertRaises(ValueError):
            vault.recover_encrypted_revision(revision, "wallet", self.password, self.local, self.cloud,
                                             allow_legacy=True, expected_manifest_sha256=checkpoint)
        self.assertEqual(vault.recover_encrypted_revision(revision, "wallet", self.password,
                         self.local, self.cloud, allow_legacy=True), self.raw)

    def test_missing_manifest_copy_restored_only_after_authentication(self):
        revision = vault.create_encrypted_revision(self.raw, self.password, self.local, self.cloud)
        local = self.local / "encrypted_key_revisions" / revision / "revision.manifest.enc"
        cloud = self.cloud / "encrypted_key_revisions" / revision / "revision.manifest.enc"
        local.unlink()
        with self.assertRaises(ValueError):
            vault.recover_encrypted_revision(revision, "wallet", "wrong", self.local, self.cloud)
        self.assertFalse(local.exists())
        self.assertEqual(vault.recover_encrypted_revision(revision, "wallet", self.password,
                         self.local, self.cloud), self.raw)
        self.assertEqual(local.read_bytes(), cloud.read_bytes())

    def test_incomplete_owner_revision_does_not_restore_wallet(self):
        credential = "synthetic-owner-portable-fixture"
        legacy = hashlib.sha256(("CHPOK_OWNER_PUB:" + credential).encode()).hexdigest()
        _, public = mesh.generate_ed25519_keypair(credential)
        treasury = "chpok1owner" + legacy[:32]
        raw = json.dumps({"private_key": credential, "public_key": legacy,
                          "treasury_address": treasury}).encode()
        with patch.multiple(mesh, OWNER_PUBLIC_KEY=legacy, OWNER_PUBLIC_KEY_HEX=public,
                            OWNER_TREASURY_ADDRESS=treasury):
            revision = vault.create_encrypted_revision(self.raw, self.password,
                        self.local, self.cloud, owner_raw=raw)
            local = self.local / "encrypted_key_revisions" / revision
            cloud = self.cloud / "encrypted_key_revisions" / revision
            for root in (local, cloud):
                (root / "owner_master.key.enc").unlink()
            (local / "chpok_wallet.key.enc").unlink()
            with self.assertRaises(FileNotFoundError):
                vault.recover_encrypted_revision(revision, "wallet", self.password,
                                                 self.local, self.cloud)
            self.assertFalse((local / "chpok_wallet.key.enc").exists())


    def _separate_owner_fixture(self):
        credential = "synthetic-separate-owner-revision"
        legacy = hashlib.sha256(("CHPOK_OWNER_PUB:" + credential).encode()).hexdigest()
        _, public = mesh.generate_ed25519_keypair(credential)
        treasury = "chpok1owner" + legacy[:32]
        fixture = patch.multiple(mesh, OWNER_PUBLIC_KEY=legacy, OWNER_PUBLIC_KEY_HEX=public,
                                 OWNER_TREASURY_ADDRESS=treasury)
        fixture.start()
        self.addCleanup(fixture.stop)
        return json.dumps({"private_key": credential, "public_key": legacy,
                           "treasury_address": treasury}).encode()

    def test_owner_revision_uses_independent_password_and_namespace(self):
        owner = self._separate_owner_fixture()
        phrase = "synthetic separate owner phrase"
        revision, digest = vault.create_owner_revision(owner, phrase, self.local, self.cloud,
                                                        wallet_passphrase=self.password)
        folder = self.local / "encrypted_owner_revisions" / revision
        self.assertFalse((folder / "chpok_wallet.key.enc").exists())
        with self.assertRaises(ValueError):
            vault.open_key((folder / "owner_master.key.enc").read_bytes(), "owner", self.password)
        with self.assertRaises(ValueError):
            vault.recover_owner_revision(revision, self.password, self.local, self.cloud,
                                         expected_manifest_sha256=digest)
        self.assertEqual(vault.recover_owner_revision(revision, phrase, self.local, self.cloud,
                         expected_manifest_sha256=digest), owner)

    def test_owner_revision_rejects_shared_phrase_before_writing(self):
        owner = self._separate_owner_fixture()
        with self.assertRaises(ValueError):
            vault.create_owner_revision(owner, self.password, self.local, self.cloud,
                                        wallet_passphrase=self.password)
        self.assertEqual(list(self.local.iterdir()), [])
        self.assertEqual(list(self.cloud.iterdir()), [])

    def test_owner_revision_recovers_missing_copy_only_with_trusted_digest(self):
        owner = self._separate_owner_fixture()
        phrase = "synthetic separate owner phrase"
        revision, digest = vault.create_owner_revision(owner, phrase, self.local, self.cloud,
                                                        wallet_passphrase=self.password)
        path = self.local / "encrypted_owner_revisions" / revision / "owner_master.key.enc"
        path.unlink()
        with self.assertRaises(ValueError):
            vault.recover_owner_revision(revision, phrase, self.local, self.cloud,
                                         expected_manifest_sha256="0"*64)
        self.assertFalse(path.exists())
        self.assertEqual(vault.recover_owner_revision(revision, phrase, self.local, self.cloud,
                         expected_manifest_sha256=digest), owner)
        self.assertTrue(path.exists())

    def test_live_backup_separates_owner_and_wallet_revisions(self):
        owner = self._separate_owner_fixture()
        chain = self._live_fixture()
        chain.google_email = ""
        chain.owner_key_path.write_bytes(owner)
        (self.cloud / "owner_master.key").write_bytes(owner)
        phrase = "synthetic separate owner phrase"
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            code = mesh.compute_totp_code(chain.totp_secret)
            with self.assertRaises(PermissionError):
                chain.prepare_encrypted_key_backup(self.password, consent=True, include_owner=True,
                                                   totp_code=code, new_revision=True)
            result = chain.prepare_encrypted_key_backup(self.password, consent=True, include_owner=True,
                        totp_code=code, new_revision=True, owner_recovery_passphrase=phrase)
        self.assertFalse((self.local / "encrypted_key_revisions" / result["revision"]
                          / "owner_master.key.enc").exists())
        self.assertEqual(vault.recover_owner_revision(result["owner_revision"], phrase,
                         self.local, self.cloud, expected_manifest_sha256=result["owner_checkpoint"]), owner)
        self.assertEqual(chain.owner_key_path.read_bytes(), owner)
