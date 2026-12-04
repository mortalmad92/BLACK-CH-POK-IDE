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
