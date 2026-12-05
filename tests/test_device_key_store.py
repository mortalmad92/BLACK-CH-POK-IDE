"""Native credential-store contract tests; never touch the real OS keyring."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from blackchpok_ide import device_key_store as device
from blackchpok_ide import portable_key_vault as vault
from blackchpok_ide import swarm_mesh as mesh


class DeviceKeyStoreTests(unittest.TestCase):
    def setUp(self):
        self.password = "synthetic recovery phrase 88"
        secret = "a" * 64
        _, pub = mesh.generate_ed25519_keypair(secret)
        self.raw = json.dumps({"address": mesh.address_from_pubkey(pub),
                               "secret": secret}).encode()
        self.encrypted = vault.seal_key(self.raw, "wallet", self.password)
        self.entries = {}
        self.backend = Mock()
        self.backend.get_password.side_effect = lambda service, account: self.entries.get((service, account))
        self.backend.set_password.side_effect = lambda service, account, pw: self.entries.__setitem__((service, account), pw)
        self.backend.delete_password.side_effect = lambda service, account: self.entries.pop((service, account))
        native = patch.object(device, "_native_backend", return_value=self.backend)
        self.native = native.start()
        self.addCleanup(native.stop)

    def test_enrollment_requires_consent_and_valid_recovery(self):
        with self.assertRaises(PermissionError):
            device.remember_unlock(self.encrypted, "wallet", self.password)
        with self.assertRaises(ValueError):
            device.remember_unlock(self.encrypted, "wallet", "wrong", consent=True)
        self.native.assert_not_called()
        self.assertEqual(self.entries, {})

    def test_enrollment_unlock_and_revocation(self):
        self.assertIsNone(device.unlock_remembered(self.encrypted, "wallet"))
        device.remember_unlock(self.encrypted, "wallet", self.password, consent=True)
        device.remember_unlock(self.encrypted, "wallet", self.password, consent=True)
        self.backend.set_password.assert_called_once()
        self.assertEqual(device.unlock_remembered(self.encrypted, "wallet"), self.raw)
        device.forget_unlock(self.encrypted, "wallet")
        device.forget_unlock(self.encrypted, "wallet")
        self.backend.delete_password.assert_called_once()
        self.assertIsNone(device.unlock_remembered(self.encrypted, "wallet"))
        self.assertEqual(vault.open_key(self.encrypted, "wallet", self.password), self.raw)

    def test_enrollment_is_bound_to_ciphertext_and_role(self):
        device.remember_unlock(self.encrypted, "wallet", self.password, consent=True)
        other = vault.seal_key(self.raw, "wallet", self.password)
        self.assertIsNone(device.unlock_remembered(other, "wallet"))
        self.assertIsNone(device.unlock_remembered(self.encrypted, "owner"))
        self.assertEqual(len(self.entries), 1)

    def test_conflicting_saved_credential_is_not_overwritten(self):
        account = device._account(self.encrypted, "wallet")
        self.entries[device._SERVICE, account] = "different"
        with self.assertRaises(device.DeviceStoreUnavailable):
            device.remember_unlock(self.encrypted, "wallet", self.password, consent=True)
        self.backend.set_password.assert_not_called()
        with self.assertRaises(ValueError):
            device.unlock_remembered(self.encrypted, "wallet")

    def test_backend_error_is_not_success_or_plaintext_fallback(self):
        self.backend.get_password.side_effect = RuntimeError("synthetic provider failure")
        with self.assertRaisesRegex(device.DeviceStoreUnavailable, "^System credential store operation failed"):
            device.unlock_remembered(self.encrypted, "wallet")
        self.backend.set_password.assert_not_called()

    def test_failed_readback_is_not_success(self):
        self.backend.set_password.side_effect = lambda *args: None
        with self.assertRaises(device.DeviceStoreUnavailable):
            device.remember_unlock(self.encrypted, "wallet", self.password, consent=True)


    def test_control_session_rotates_and_does_not_touch_wallet_credentials(self):
        from blackchpok_ide import chain_control as control
        wallet_account = device._account(self.encrypted, "wallet")
        self.entries[device._SERVICE, wallet_account] = self.password
        with control.native_session(39930) as first:
            self.assertEqual(len(first), 32)
            self.assertEqual(control.load_session(39930), first)
            with self.assertRaises(ValueError):
                control.load_session(39931)
        with self.assertRaises(ValueError):
            control.load_session(39930)
        with control.native_session(39930) as second:
            self.assertNotEqual(first, second)
        self.assertEqual(self.entries, {(device._SERVICE, wallet_account): self.password})

    def test_control_cleanup_never_deletes_other_session_credential(self):
        from blackchpok_ide import chain_control as control
        account = control._account(39930)
        with control.native_session(39930):
            self.entries[device._SERVICE, account] = "b"*64
        self.assertEqual(control.load_session(39930), bytes.fromhex("b"*64))
        self.backend.delete_password.assert_not_called()


class NativeBackendSelectionTests(unittest.TestCase):
    def test_native_backend_mapping_for_three_platforms(self):
        for os_name, module_name, cls_name in (
            ("Windows", "keyring.backends.Windows", "WinVaultKeyring"),
            ("Linux", "keyring.backends.SecretService", "Keyring"),
            ("Darwin", "keyring.backends.macOS", "Keyring"),
        ):
            with self.subTest(os=os_name):
                cls = Mock()
                cls.priority = 5
                with patch.object(device.platform, "system", return_value=os_name), patch.object(
                        device.importlib, "import_module", return_value=SimpleNamespace(**{cls_name: cls})) as imp:
                    self.assertIs(device._native_backend(), cls.return_value)
                    imp.assert_called_once_with(module_name)

    def test_linux_tries_only_native_alternative_when_secret_service_unavailable(self):
        cls = Mock()
        cls.priority = 3
        with patch.object(device.platform, "system", return_value="Linux"), patch.object(
                device.importlib, "import_module", side_effect=[ImportError(), SimpleNamespace(DBusKeyring=cls)]) as imp:
            self.assertIs(device._native_backend(), cls.return_value)
            self.assertEqual([c.args[0] for c in imp.call_args_list],
                             ["keyring.backends.SecretService", "keyring.backends.kwallet"])

    def test_unknown_os_and_unavailable_native_stores_fail_closed(self):
        for os_name in ("Unknown", "Windows", "Linux", "Darwin"):
            with self.subTest(os=os_name), patch.object(device.platform, "system", return_value=os_name), patch.object(
                    device.importlib, "import_module", side_effect=ImportError()):
                with self.assertRaises(device.DeviceStoreUnavailable):
                    device._native_backend()


class RecoveryCheckpointTests(unittest.TestCase):
    def setUp(self):
        DeviceKeyStoreTests.setUp(self)
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.local = Path(tmp.name) / "local"
        self.cloud = Path(tmp.name) / "cloud"
        self.local.mkdir()
        self.cloud.mkdir()
        self.address = json.loads(self.raw)["address"]
        lock_patch = patch.object(device, "_checkpoint_lock_path", return_value=self.local / "test-checkpoint.lock")
        lock_patch.start()
        self.addCleanup(lock_patch.stop)

    def revision(self, raw=None):
        return vault.create_encrypted_revision(self.raw if raw is None else raw,
                    self.password, self.local, self.cloud)

    def pin(self, revision, **kwargs):
        return device.pin_verified_revision(self.address, revision, self.password,
                    self.local, self.cloud, **kwargs)

    def test_checkpoint_requires_explicit_consent_and_authenticated_revision(self):
        revision = self.revision()
        with self.assertRaises(PermissionError):
            self.pin(revision)
        with self.assertRaises(ValueError):
            device.pin_verified_revision(self.address, revision, "wrong",
                                          self.local, self.cloud, consent=True)
        self.backend.set_password.assert_not_called()

    def test_checkpoint_recovery_refuses_missing_or_unavailable_store(self):
        with self.assertRaises(PermissionError):
            device.recover_pinned_revision(self.address, "wallet", self.password,
                                           self.local, self.cloud)
        self.backend.get_password.side_effect = OSError()
        with self.assertRaises(device.DeviceStoreUnavailable):
            device.recover_pinned_revision(self.address, "wallet", self.password,
                                           self.local, self.cloud)

    def test_checkpoint_advance_and_recover_only_selected_revision(self):
        first = self.revision()
        old = self.pin(first, consent=True)
        data = json.loads(self.raw)
        data["gpu_allocation_pct"] = 50
        updated = json.dumps(data).encode()
        second = self.revision(updated)
        with self.assertRaises(PermissionError):
            self.pin(second, consent=True)
        new = self.pin(second, consent=True, expected_previous=old)
        self.assertEqual(device.load_checkpoint(self.address), new)
        self.assertEqual(device.recover_pinned_revision(self.address, "wallet",
                         self.password, self.local, self.cloud), updated)
        with self.assertRaises(ValueError):
            vault.recover_encrypted_revision(first, "wallet", self.password,
                         self.local, self.cloud, expected_manifest_sha256=new[1])

    def test_checkpoint_rejects_identity_change_and_2fa_downgrade(self):
        data = json.loads(self.raw)
        data["totp_confirmed"] = True
        data["totp_secret_enc"] = "synthetic"
        first = self.revision(json.dumps(data).encode())
        old = self.pin(first, consent=True)
        weaker = self.revision()
        with self.assertRaises(PermissionError):
            self.pin(weaker, consent=True, expected_previous=old)
        self.assertEqual(device.load_checkpoint(self.address), old)
        secret = "b" * 64
        _, pub = mesh.generate_ed25519_keypair(secret)
        another = self.revision(json.dumps({"address": mesh.address_from_pubkey(pub),
                                            "secret": secret}).encode())
        with self.assertRaises(PermissionError):
            self.pin(another, consent=True, expected_previous=old)
        self.assertEqual(device.load_checkpoint(self.address), old)

    def test_corrupted_checkpoint_is_not_treated_as_first_enrollment(self):
        self.entries[device._SERVICE, device._checkpoint_account(self.address)] = "broken"
        with self.assertRaises(device.DeviceStoreUnavailable):
            self.pin(self.revision(), consent=True)
        self.backend.set_password.assert_not_called()


    def test_pinned_wallet_reader_manual_and_remembered_without_plaintext_files(self):
        revision = self.revision()
        self.pin(revision, consent=True)
        with self.assertRaises(PermissionError):
            device.open_pinned_wallet_data(self.address, self.local, self.cloud)
        self.assertEqual(device.open_pinned_wallet_data(self.address, self.local, self.cloud,
                         recovery_passphrase=self.password), json.loads(self.raw))
        with self.assertRaises(PermissionError):
            device.enroll_pinned_wallet(self.address, self.password, self.local, self.cloud)
        device.enroll_pinned_wallet(self.address, self.password, self.local, self.cloud, consent=True)
        self.assertEqual(device.open_pinned_wallet_data(self.address, self.local, self.cloud),
                         json.loads(self.raw))
        self.assertFalse((self.local / "chpok_wallet.key").exists())
        self.assertFalse((self.cloud / "chpok_wallet.key").exists())

    def test_reader_does_not_repair_or_fall_back_to_plaintext(self):
        import shutil
        revision = self.revision()
        self.pin(revision, consent=True)
        path = self.local / "encrypted_key_revisions" / revision
        shutil.rmtree(path)
        self.assertEqual(device.open_pinned_wallet_data(self.address, self.local, self.cloud,
                         recovery_passphrase=self.password), json.loads(self.raw))
        self.assertFalse(path.exists())
        (self.local / "chpok_wallet.key").write_bytes(self.raw)
        manifest = self.cloud / "encrypted_key_revisions" / revision / "revision.manifest.enc"
        manifest.write_bytes(b"tampered")
        with self.assertRaises(PermissionError):
            device.open_pinned_wallet_data(self.address, self.local, self.cloud,
                                            recovery_passphrase=self.password)
        self.assertFalse(path.exists())

    def test_remembered_unlock_rejects_new_revision_until_enrolled(self):
        first = self.revision()
        old = self.pin(first, consent=True)
        device.enroll_pinned_wallet(self.address, self.password, self.local, self.cloud, consent=True)
        second = self.revision()
        self.pin(second, consent=True, expected_previous=old)
        with self.assertRaises(PermissionError):
            device.open_pinned_wallet_data(self.address, self.local, self.cloud)
        self.assertEqual(device.open_pinned_wallet_data(self.address, self.local, self.cloud,
                         recovery_passphrase=self.password), json.loads(self.raw))

    def test_chain_preflight_refuses_stale_snapshot_and_preserves_live_data(self):
        import threading
        revision = self.revision()
        self.pin(revision, consent=True)
        chain = mesh.BlackChpokChain.__new__(mesh.BlackChpokChain)
        chain.wallet_path = self.local / "chpok_wallet.key"
        chain.wallet_path.write_bytes(self.raw)
        chain.address = self.address
        chain._secret = json.loads(self.raw)["secret"]
        chain._isolated = False
        chain._lock = threading.Lock()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            self.assertEqual(chain.verify_encrypted_wallet_startup(
                recovery_passphrase=self.password), "ENCRYPTED_STARTUP_VERIFIED")
            updated = json.loads(self.raw)
            updated["totp_confirmed"] = True
            updated["totp_secret_enc"] = "synthetic"
            changed = json.dumps(updated).encode()
            chain.wallet_path.write_bytes(changed)
            with self.assertRaises(PermissionError):
                chain.verify_encrypted_wallet_startup(recovery_passphrase=self.password)
            self.assertEqual(chain.wallet_path.read_bytes(), changed)

    def test_wrong_passphrase_cannot_enroll_pinned_wallet(self):
        revision = self.revision()
        self.pin(revision, consent=True)
        self.backend.set_password.reset_mock()
        with self.assertRaises(ValueError):
            device.enroll_pinned_wallet(self.address, "wrong", self.local, self.cloud, consent=True)
        self.backend.set_password.assert_not_called()


    def test_encrypted_preferences_commit_preserves_full_state_and_previous_revision(self):
        first = self.revision()
        old = self.pin(first, consent=True)
        new = device.commit_pinned_wallet_preferences(
            self.address, {"gpu_allocation_pct": 60, "chat_require_2fa": True},
            self.local, self.cloud, expected_checkpoint=old, recovery_passphrase=self.password)
        self.assertNotEqual(new, old)
        self.assertEqual(device.load_checkpoint(self.address), new)
        expected = dict(json.loads(self.raw), gpu_allocation_pct=60, chat_require_2fa=True)
        self.assertEqual(device.open_pinned_wallet_data(self.address, self.local, self.cloud,
                         recovery_passphrase=self.password), expected)
        self.assertEqual(vault.recover_encrypted_revision(first, "wallet", self.password,
                         self.local, self.cloud, expected_manifest_sha256=old[1]), self.raw)
        self.assertFalse((self.local / "chpok_wallet.key").exists())
        self.assertFalse((self.cloud / "chpok_wallet.key").exists())

    def test_encrypted_preferences_reject_stale_checkpoint_and_identity_changes(self):
        old = self.pin(self.revision(), consent=True)
        for changes in ({"secret": "b"*64}, {"totp_confirmed": False}, {"gpu_allocation_pct": True}):
            with self.assertRaises((PermissionError, ValueError)):
                device.commit_pinned_wallet_preferences(self.address, changes,
                    self.local, self.cloud, expected_checkpoint=old, recovery_passphrase=self.password)
        with self.assertRaises(PermissionError):
            device.commit_pinned_wallet_preferences(self.address, {"gpu_allocation_pct": 60},
                self.local, self.cloud, expected_checkpoint=("0"*32, "0"*64),
                recovery_passphrase=self.password)
        self.assertEqual(device.load_checkpoint(self.address), old)

    def test_encrypted_preferences_cannot_weaken_authentication(self):
        raw = json.dumps(dict(json.loads(self.raw), auto_lock_minutes=1, chat_require_2fa=True)).encode()
        old = self.pin(self.revision(raw), consent=True)
        for changes in ({"auto_lock_minutes": 0}, {"auto_lock_minutes": 3},
                        {"chat_require_2fa": False}):
            with self.assertRaises(PermissionError):
                device.commit_pinned_wallet_preferences(self.address, changes,
                    self.local, self.cloud, expected_checkpoint=old, recovery_passphrase=self.password)
        self.assertEqual(device.load_checkpoint(self.address), old)

    def test_interrupted_encrypted_update_keeps_previous_checkpoint(self):
        old = self.pin(self.revision(), consent=True)
        with patch.object(vault, "create_encrypted_revision", side_effect=OSError("fixture interruption")):
            with self.assertRaises(OSError):
                device.commit_pinned_wallet_preferences(self.address, {"gpu_allocation_pct": 60},
                    self.local, self.cloud, expected_checkpoint=old, recovery_passphrase=self.password)
        self.assertEqual(device.load_checkpoint(self.address), old)
        self.assertEqual(device.open_pinned_wallet_data(self.address, self.local, self.cloud,
                         recovery_passphrase=self.password), json.loads(self.raw))

    def test_native_checkpoint_write_failure_retains_previous_revision(self):
        old = self.pin(self.revision(), consent=True)
        self.backend.set_password.side_effect = OSError("fixture store failure")
        with self.assertRaises(device.DeviceStoreUnavailable):
            device.commit_pinned_wallet_preferences(self.address, {"gpu_allocation_pct": 60},
                self.local, self.cloud, expected_checkpoint=old, recovery_passphrase=self.password)
        self.assertEqual(device.load_checkpoint(self.address), old)

    def test_remembered_wallet_update_enrolls_new_ciphertext_before_commit(self):
        old = self.pin(self.revision(), consent=True)
        device.enroll_pinned_wallet(self.address, self.password, self.local, self.cloud, consent=True)
        new = device.commit_pinned_wallet_preferences(self.address, {"gpu_allocation_pct": 60},
                    self.local, self.cloud, expected_checkpoint=old)
        self.assertEqual(device.load_checkpoint(self.address), new)
        self.assertEqual(device.open_pinned_wallet_data(self.address, self.local, self.cloud),
                         dict(json.loads(self.raw), gpu_allocation_pct=60))


    def test_checkpoint_operations_fail_closed_when_process_lock_unavailable(self):
        revision = self.revision()
        from blackchpok_ide.wallet_process_lock import WalletProcessLockError
        with patch.object(device, "_checkpoint_lock_path", return_value=self.local / "missing" / "lock"):
            with self.assertRaises(WalletProcessLockError):
                self.pin(revision, consent=True)
            with self.assertRaises(WalletProcessLockError):
                device.load_checkpoint(self.address)
        self.backend.set_password.assert_not_called()

    def test_checkpoint_transaction_releases_lock_on_failure(self):
        revision = self.revision()
        with self.assertRaises(ValueError):
            device.pin_verified_revision(self.address, revision, "wrong",
                                          self.local, self.cloud, consent=True)
        checkpoint = self.pin(revision, consent=True)
        self.assertEqual(device.load_checkpoint(self.address), checkpoint)


    def _enrolled_storage(self):
        from blackchpok_ide.encrypted_wallet_storage import EncryptedWalletStorage
        checkpoint = self.pin(self.revision(), consent=True)
        device.enroll_pinned_wallet(self.address, self.password, self.local, self.cloud, consent=True)
        return EncryptedWalletStorage(self.address, self.local, self.cloud, consent=True), checkpoint

    def test_encrypted_storage_session_reads_and_writes_without_plaintext(self):
        storage, old = self._enrolled_storage()
        self.assertEqual(storage.read(), json.loads(self.raw))
        data = storage.update_preferences({"gpu_allocation_pct": 65})
        self.assertEqual(data, dict(json.loads(self.raw), gpu_allocation_pct=65))
        self.assertNotEqual(device.load_checkpoint(self.address), old)
        self.assertFalse((self.local / "chpok_wallet.key").exists())
        self.assertFalse((self.cloud / "chpok_wallet.key").exists())
        storage.close()
        with self.assertRaises(PermissionError):
            storage.read()

    def test_encrypted_storage_refuses_stale_session(self):
        storage, old = self._enrolled_storage()
        device.commit_pinned_wallet_preferences(self.address, {"gpu_allocation_pct": 65},
                    self.local, self.cloud, expected_checkpoint=old)
        with self.assertRaises(PermissionError):
            storage.update_preferences({"gpu_allocation_pct": 70})
        with self.assertRaises(PermissionError):
            storage.read()

    def test_encrypted_storage_requires_both_copies(self):
        storage, checkpoint = self._enrolled_storage()
        path = self.cloud / "encrypted_key_revisions" / checkpoint[0] / "chpok_wallet.key.enc"
        path.unlink()
        with self.assertRaises((ValueError, FileNotFoundError, PermissionError)):
            storage.read()
        self.assertFalse(path.exists())
        with self.assertRaises(PermissionError):
            storage.read()

    def test_encrypted_storage_refuses_unenrolled_and_unconsented_open(self):
        from blackchpok_ide.encrypted_wallet_storage import EncryptedWalletStorage
        self.pin(self.revision(), consent=True)
        for consent in (False, True):
            with self.assertRaises(PermissionError):
                EncryptedWalletStorage(self.address, self.local, self.cloud, consent=consent)

    def test_encrypted_storage_closes_after_failed_commit(self):
        storage, old = self._enrolled_storage()
        with patch.object(device, "commit_pinned_wallet_preferences", side_effect=OSError("fixture")):
            with self.assertRaises(OSError):
                storage.update_preferences({"gpu_allocation_pct": 65})
        with self.assertRaises(PermissionError):
            storage.read()
        self.assertEqual(device.load_checkpoint(self.address), old)

    def test_owner_snapshot_cannot_enroll_as_member_storage(self):
        import hashlib
        credential = "synthetic-owner-storage-fixture"
        legacy = hashlib.sha256(("CHPOK_OWNER_PUB:" + credential).encode()).hexdigest()
        _, public = mesh.generate_ed25519_keypair(credential)
        treasury = "chpok1owner" + legacy[:32]
        owner = json.dumps({"private_key": credential, "public_key": legacy,
                            "treasury_address": treasury}).encode()
        with patch.multiple(mesh, OWNER_PUBLIC_KEY=legacy, OWNER_PUBLIC_KEY_HEX=public,
                            OWNER_TREASURY_ADDRESS=treasury):
            revision = vault.create_encrypted_revision(self.raw, self.password,
                        self.local, self.cloud, owner_raw=owner)
            self.pin(revision, consent=True)
            self.backend.set_password.reset_mock()
            with self.assertRaises(PermissionError):
                device.enroll_pinned_wallet(self.address, self.password,
                                            self.local, self.cloud, consent=True)
            self.backend.set_password.assert_not_called()


    def test_initial_enrollment_pins_exact_wallet_and_opens_without_phrase(self):
        revision = self.revision()
        checkpoint = device.enroll_current_wallet_revision(
            self.address, revision, self.password, self.local, self.cloud,
            expected_wallet=json.loads(self.raw), consent=True)
        self.assertEqual(device.load_checkpoint(self.address), checkpoint)
        self.assertEqual(device.open_pinned_wallet_data(self.address, self.local, self.cloud,
                         require_pair=True, wallet_only=True), json.loads(self.raw))
        self.assertEqual(device.enroll_current_wallet_revision(
            self.address, revision, self.password, self.local, self.cloud,
            expected_wallet=json.loads(self.raw), consent=True), checkpoint)

    def test_initial_enrollment_rejects_stale_snapshot_and_missing_copy(self):
        revision = self.revision()
        for expected in (dict(json.loads(self.raw), gpu_allocation_pct=60),):
            with self.assertRaises(PermissionError):
                device.enroll_current_wallet_revision(self.address, revision, self.password,
                    self.local, self.cloud, expected_wallet=expected, consent=True)
        (self.cloud / "encrypted_key_revisions" / revision / "chpok_wallet.key.enc").unlink()
        with self.assertRaises((ValueError, PermissionError, FileNotFoundError)):
            device.enroll_current_wallet_revision(self.address, revision, self.password,
                self.local, self.cloud, expected_wallet=json.loads(self.raw), consent=True)
        self.backend.set_password.assert_not_called()

    def test_initial_enrollment_cannot_replace_existing_checkpoint(self):
        old = self.pin(self.revision(), consent=True)
        revision = self.revision()
        with self.assertRaises(PermissionError):
            device.enroll_current_wallet_revision(self.address, revision, self.password,
                self.local, self.cloud, expected_wallet=json.loads(self.raw), consent=True)
        self.assertEqual(device.load_checkpoint(self.address), old)

    def test_initial_enrollment_failure_does_not_publish_checkpoint(self):
        revision = self.revision()
        self.backend.set_password.side_effect = OSError("fixture")
        with self.assertRaises(device.DeviceStoreUnavailable):
            device.enroll_current_wallet_revision(self.address, revision, self.password,
                self.local, self.cloud, expected_wallet=json.loads(self.raw), consent=True)
        self.assertIsNone(device.load_checkpoint(self.address))

    def test_live_enrollment_requires_bound_authenticator_and_preserves_files(self):
        import hashlib
        import threading
        chain = mesh.BlackChpokChain.__new__(mesh.BlackChpokChain)
        chain.wallet_path = self.local / "chpok_wallet.key"
        chain.address, chain._secret = self.address, json.loads(self.raw)["secret"]
        chain._isolated = False
        chain._lock = threading.Lock()
        chain.totp_secret = mesh.generate_totp_secret()
        raw = json.dumps(dict(json.loads(self.raw), totp_confirmed=True,
                             totp_secret=chain.totp_secret)).encode()
        chain.wallet_path.write_bytes(raw)
        (self.cloud / chain.wallet_path.name).write_bytes(raw)
        chain.get_onchain_2fa_commitment = Mock(return_value=hashlib.sha256(
            f"CHPOK_2FA_COMMIT:{chain.totp_secret}".encode()).hexdigest())
        revision = self.revision(raw)
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises(PermissionError):
                chain.enroll_encrypted_wallet_device(revision, self.password, consent=True)
            self.assertIsNone(device.load_checkpoint(self.address))
            code = mesh.compute_totp_code(chain.totp_secret)
            self.assertEqual(chain.enroll_encrypted_wallet_device(
                revision, self.password, consent=True, totp_code=code), "DEVICE_ENROLLED")
            self.assertEqual(chain.verify_encrypted_wallet_startup(), "ENCRYPTED_STARTUP_VERIFIED")
        self.assertEqual(chain.wallet_path.read_bytes(), raw)
        self.assertEqual((self.cloud / chain.wallet_path.name).read_bytes(), raw)


    def _encrypted_startup_fixture(self):
        # Create a wholly disposable legacy wallet and ledger in the test dir.
        chain = mesh.BlackChpokChain(data_dir=self.local, isolated=True)
        raw = chain.wallet_path.read_bytes()
        data = json.loads(raw)
        self.address = data["address"]
        revision = self.revision(raw)
        device.enroll_current_wallet_revision(self.address, revision, self.password,
            self.local, self.cloud, expected_wallet=data, consent=True)
        return chain, raw

    def test_explicit_encrypted_chain_startup_without_plaintext_wallet(self):
        legacy, raw = self._encrypted_startup_fixture()
        legacy.wallet_path.unlink()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud), patch.object(
                mesh, "smart_sync_existing_gdrive_keys") as old_sync:
            chain = mesh.BlackChpokChain(data_dir=self.local, encrypted_wallet_address=self.address)
            self.assertEqual(chain.address, legacy.address)
            self.assertEqual(chain.blocks, legacy.blocks)
            self.assertTrue(chain.has_physical_key())
            self.assertEqual(chain._read_wallet_data(), json.loads(raw))
            self.assertEqual(chain.prepare_wallet_cabinet()["wallet"], "SYNCED")
            self.assertEqual(chain.set_gpu_allocation_pct(65), 65)
            self.assertEqual(chain.get_gpu_allocation_pct(), 65)
            old_sync.assert_not_called()
            self.assertFalse(chain.wallet_path.exists())
            self.assertFalse((self.cloud / chain.wallet_path.name).exists())

    def test_encrypted_startup_never_falls_back_to_retained_plaintext(self):
        legacy, raw = self._encrypted_startup_fixture()
        checkpoint = device.load_checkpoint(self.address)
        path = self.cloud / "encrypted_key_revisions" / checkpoint[0] / "chpok_wallet.key.enc"
        path.unlink()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises((PermissionError, FileNotFoundError, ValueError)):
                mesh.BlackChpokChain(data_dir=self.local, encrypted_wallet_address=self.address)
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)
        self.assertFalse(path.exists())

    def test_encrypted_startup_rejects_unsupported_credential_write_before_ledger_change(self):
        legacy, raw = self._encrypted_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            chain = mesh.BlackChpokChain(data_dir=self.local, encrypted_wallet_address=self.address)
            before = chain.chain_path.read_bytes()
            with self.assertRaises(PermissionError):
                chain.confirm_2fa_binding(mesh.compute_totp_code(chain.totp_secret))
            with self.assertRaises(PermissionError):
                chain.set_pin_password("synthetic-password", "1234")
            self.assertEqual(chain.chain_path.read_bytes(), before)
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)

    def test_encrypted_startup_requires_existing_ledger_and_disallows_isolated_mode(self):
        legacy, raw = self._encrypted_startup_fixture()
        legacy.chain_path.unlink()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises(PermissionError):
                mesh.BlackChpokChain(data_dir=self.local, encrypted_wallet_address=self.address)
            with self.assertRaises(PermissionError):
                mesh.BlackChpokChain(data_dir=self.local, isolated=True,
                                     encrypted_wallet_address=self.address)
        self.assertFalse(legacy.chain_path.exists())
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)


    def test_encrypted_authenticator_dialog_and_login_without_plaintext(self):
        legacy, raw = self._encrypted_startup_fixture()
        legacy.wallet_path.unlink()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            chain = mesh.BlackChpokChain(data_dir=self.local, encrypted_wallet_address=self.address)
            self.assertEqual(chain.authenticator_dialog_state(), "READY")
            code = mesh.compute_totp_code(chain.totp_secret)
            self.assertTrue(chain.verify_authenticator_login(code))
            chain.totp_secret = mesh.generate_totp_secret()
            with self.assertRaises(PermissionError):
                chain.verify_authenticator_login(mesh.compute_totp_code(chain.totp_secret))
        self.assertFalse(legacy.wallet_path.exists())


    def _password_rotation_fixture(self, bound=False):
        import hashlib
        data = json.loads(self.raw)
        salt = "fixture-salt"
        old_password, old_pin = "old synthetic password", "1234"
        data.update(auth_salt=salt, auth_verifier=hashlib.pbkdf2_hmac(
            "sha256", f"{old_password}:{old_pin}".encode(), salt.encode(), 200_000).hex())
        if bound:
            data.update(totp_confirmed=True, totp_secret=mesh.generate_totp_secret())
        raw = json.dumps(data).encode()
        revision = self.revision(raw)
        checkpoint = device.enroll_current_wallet_revision(self.address, revision, self.password,
            self.local, self.cloud, expected_wallet=data, consent=True)
        return data, checkpoint

    def _rotate_password(self, checkpoint, **overrides):
        params = dict(current_password="old synthetic password", current_pin="1234",
                      new_password="new synthetic password", new_pin="5678", consent=True)
        params.update(overrides)
        return device.rotate_pinned_wallet_password(self.address, self.local, self.cloud,
            expected_checkpoint=checkpoint, **params)

    def test_password_rotation_upgrades_verifier_without_changing_identity(self):
        data, old = self._password_rotation_fixture()
        new = self._rotate_password(old)
        self.assertNotEqual(new, old)
        result = device.open_pinned_wallet_data(self.address, self.local, self.cloud)
        self.assertEqual(result["auth_kdf"], "argon2id-v1")
        self.assertTrue(mesh._wallet_password_matches(result, "new synthetic password", "5678"))
        self.assertFalse(mesh._wallet_password_matches(result, "old synthetic password", "1234"))
        for field in ("address", "secret"):
            self.assertEqual(result[field], data[field])
        self.assertFalse((self.local / "chpok_wallet.key").exists())

    def test_password_rotation_rejects_wrong_credentials_and_stale_checkpoint(self):
        _, old = self._password_rotation_fixture()
        for checkpoint, overrides in ((old, {"current_pin": "0000"}),
                                      (old, {"consent": False}),
                                      (("0"*32, "0"*64), {})):
            with self.assertRaises(PermissionError):
                self._rotate_password(checkpoint, **overrides)
        self.assertEqual(device.load_checkpoint(self.address), old)

    def test_password_rotation_requires_bound_2fa_and_preserves_it(self):
        data, old = self._password_rotation_fixture(bound=True)
        with self.assertRaises(PermissionError):
            self._rotate_password(old)
        code = mesh.compute_totp_code(data["totp_secret"])
        with self.assertRaises(PermissionError):
            self._rotate_password(old, totp_code=code, ledger_commitment="0"*64)
        self._rotate_password(old, totp_code=code)
        result = device.open_pinned_wallet_data(self.address, self.local, self.cloud)
        self.assertEqual(result["totp_secret"], data["totp_secret"])
        self.assertTrue(result["totp_confirmed"])

    def test_password_rotation_failed_staging_leaves_previous_checkpoint(self):
        _, old = self._password_rotation_fixture()
        with patch.object(vault, "create_encrypted_revision", side_effect=OSError("fixture")):
            with self.assertRaises(OSError):
                self._rotate_password(old)
        self.assertEqual(device.load_checkpoint(self.address), old)

    def test_chain_password_rotation_uses_encrypted_storage_only(self):
        legacy, raw = self._encrypted_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            chain = mesh.BlackChpokChain(data_dir=self.local, encrypted_wallet_address=self.address)
            chain.rotate_encrypted_wallet_password(current_password="", current_pin="",
                new_password="new synthetic password", new_pin="5678", consent=True)
            self.assertTrue(chain.verify_pin_password("new synthetic password", "5678"))
            with self.assertRaises(ValueError):
                chain.verify_pin_password("wrong", "5678")
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)


    def test_authenticator_protection_rotation_preserves_secret_and_binding(self):
        data, old = self._password_rotation_fixture(bound=True)
        code = mesh.compute_totp_code(data["totp_secret"])
        phrase = "independent synthetic authenticator phrase"
        new = device.rotate_pinned_authenticator_protection(
            self.address, self.local, self.cloud, expected_checkpoint=old,
            current_password="old synthetic password", current_pin="1234",
            current_vault_pin="", new_vault_phrase=phrase, totp_code=code, consent=True)
        self.assertNotEqual(old, new)
        updated = device.open_pinned_wallet_data(self.address, self.local, self.cloud)
        self.assertNotIn("totp_secret", updated)
        self.assertEqual(updated["totp_vault_format"], "passphrase-v1")
        self.assertEqual(mesh.decrypt_cloud_vault(updated["totp_secret_enc"], phrase)["totp_secret"],
                         data["totp_secret"])
        for key in ("address", "secret", "auth_salt", "auth_verifier", "totp_confirmed"):
            self.assertEqual(data[key], updated[key])

    def test_authenticator_protection_rejects_wrong_code_and_weak_phrase(self):
        data, old = self._password_rotation_fixture(bound=True)
        params = dict(current_password="old synthetic password", current_pin="1234",
                      current_vault_pin="", new_vault_phrase="independent synthetic phrase",
                      totp_code=mesh.compute_totp_code(data["totp_secret"]), consent=True)
        for override in ({"totp_code": ""}, {"current_pin": "0000"},
                         {"new_vault_phrase": "1234"}, {"ledger_commitment": "0"*64}):
            with self.assertRaises((ValueError, PermissionError)):
                device.rotate_pinned_authenticator_protection(
                    self.address, self.local, self.cloud, expected_checkpoint=old,
                    **dict(params, **override))
        self.assertEqual(device.load_checkpoint(self.address), old)

    def test_authenticator_protection_rewrap_requires_previous_vault_credential(self):
        data, old = self._password_rotation_fixture(bound=True)
        params = dict(current_password="old synthetic password", current_pin="1234",
                      totp_code=mesh.compute_totp_code(data["totp_secret"]), consent=True)
        first_phrase = "independent first synthetic phrase"
        second_phrase = "independent second synthetic phrase"
        new = device.rotate_pinned_authenticator_protection(
            self.address, self.local, self.cloud, expected_checkpoint=old,
            current_vault_pin="", new_vault_phrase=first_phrase, **params)
        with self.assertRaises(PermissionError):
            device.rotate_pinned_authenticator_protection(
                self.address, self.local, self.cloud, expected_checkpoint=new,
                current_vault_pin="", new_vault_phrase=second_phrase, **params)
        self.assertEqual(device.load_checkpoint(self.address), new)
        device.rotate_pinned_authenticator_protection(
            self.address, self.local, self.cloud, expected_checkpoint=new,
            current_vault_pin=first_phrase, new_vault_phrase=second_phrase, **params)
        updated = device.open_pinned_wallet_data(self.address, self.local, self.cloud)
        self.assertEqual(mesh.decrypt_cloud_vault(updated["totp_secret_enc"], second_phrase)["totp_secret"],
                         data["totp_secret"])


    def test_native_ledger_anchor_is_independent_and_monotonic(self):
        hashes = ["a"*64, "b"*64]
        old = device.pin_audited_ledger_anchor(self.address, hashes, consent=True)
        self.assertEqual(device.require_ledger_anchor(self.address, hashes), old)
        for fork in (["a"*64], ["a"*64, "c"*64, "d"*64]):
            with self.assertRaises(PermissionError):
                device.require_ledger_anchor(self.address, fork)
            with self.assertRaises(PermissionError):
                device.pin_audited_ledger_anchor(self.address, fork,
                    expected_previous=old, consent=True)
        self.assertEqual(device.pin_audited_ledger_anchor(self.address, hashes + ["e"*64],
                    expected_previous=old, consent=True), (2, "e"*64))


    def test_review_receipt_native_pin_is_immutable_and_separate(self):
        from blackchpok_ide import ledger_migration as migration
        receipt = {"format": "blackchpok-signed-state-review-v1",
                   "proposal_sha256": "a"*64, "signature": "b"*128,
                   "activation_authorized": False}
        with patch.object(migration, "verify_review_receipt", side_effect=lambda raw, r: raw == b"fixture"):
            with self.assertRaises(PermissionError):
                device.pin_review_receipt(self.address, b"fixture", receipt)
            with self.assertRaises(PermissionError):
                device.pin_review_receipt(self.address, b"other", receipt, consent=True)
            self.assertEqual(device.pin_review_receipt(self.address, b"fixture", receipt, consent=True), receipt)
            self.assertEqual(device.require_review_receipt(self.address, b"fixture"), receipt)
            self.assertEqual(device.pin_review_receipt(self.address, b"fixture", receipt, consent=True), receipt)
            with self.assertRaises(PermissionError):
                device.pin_review_receipt(self.address, b"fixture",
                    dict(receipt, proposal_sha256="c"*64), consent=True)
            with self.assertRaises(PermissionError):
                device.require_review_receipt(self.address, b"other")
        self.assertEqual(device.load_review_receipt(self.address), receipt)
        self.assertIsNone(device.load_ledger_anchor(self.address))
        self.assertFalse(device.startup_marker_present(self.local))

    def test_review_receipt_corruption_and_failed_publication_refused(self):
        from blackchpok_ide import ledger_migration as migration
        receipt = {"format": "blackchpok-signed-state-review-v1",
                   "proposal_sha256": "a"*64, "signature": "b"*128,
                   "activation_authorized": False}
        account = (device._SERVICE, device._review_receipt_account(self.address))
        self.entries[account] = "invalid"
        with self.assertRaises(device.DeviceStoreUnavailable):
            device.load_review_receipt(self.address)
        self.entries.pop(account)
        with patch.object(migration, "verify_review_receipt", return_value=True):
            self.backend.set_password.side_effect = OSError("synthetic failure")
            with self.assertRaises(device.DeviceStoreUnavailable):
                device.pin_review_receipt(self.address, b"fixture", receipt, consent=True)
        self.assertNotIn(account, self.entries)

    def test_ledger_anchor_corruption_refused(self):
        self.entries[device._SERVICE, device._ledger_anchor_account(self.address)] = "broken"
        with self.assertRaises(device.DeviceStoreUnavailable):
            device.load_ledger_anchor(self.address)

    def _prepare_startup_fixture(self):
        legacy, raw = self._encrypted_startup_fixture()
        legacy._isolated = False
        legacy.owner_key_path = self.local / "owner_master.key"
        (self.cloud / legacy.wallet_path.name).write_bytes(raw)
        return legacy, raw

    def test_explicit_startup_selection_drives_default_constructor(self):
        legacy, raw = self._prepare_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud), patch.object(
                mesh, "default_chain_dir", return_value=self.local):
            self.assertEqual(legacy.prepare_encrypted_startup(consent=True),
                             "ENCRYPTED_STARTUP_SELECTED_RESTART_REQUIRED")
            with patch.object(mesh, "smart_sync_existing_gdrive_keys") as old_sync:
                reopened = mesh.BlackChpokChain()
                self.assertEqual(reopened.address, self.address)
                self.assertTrue(reopened._encrypted_wallet_mode)
                self.assertEqual(reopened._read_wallet_data(), json.loads(raw))
                old_sync.assert_not_called()
            self.assertEqual(reopened.advance_encrypted_ledger_anchor(consent=True),
                             (0, reopened.blocks[0].block_hash))
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)

    def test_startup_selection_refuses_missing_native_anchor_without_fallback(self):
        legacy, raw = self._prepare_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            legacy.prepare_encrypted_startup(consent=True)
            self.entries.pop((device._SERVICE, device._ledger_anchor_account(self.address)))
            with self.assertRaises(PermissionError):
                mesh.BlackChpokChain(data_dir=self.local)
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)

    def test_startup_selection_corruption_blocks_legacy_entry_points(self):
        legacy, raw = self._prepare_startup_fixture()
        path = self.local / device._STARTUP_MARKER
        path.write_text("invalid", encoding="utf-8")
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises(PermissionError):
                mesh.BlackChpokChain(data_dir=self.local)
            self.assertEqual(mesh.smart_sync_existing_gdrive_keys(self.local)["wallet"],
                             "ENCRYPTED_MODE_REQUIRED")
            self.assertFalse(mesh.verify_dual_keys_and_hashes(self.local)[0])
            with self.assertRaises(PermissionError):
                mesh.atomic_safe_write_wallet_json(legacy.wallet_path, json.loads(raw))
            with self.assertRaises(PermissionError):
                mesh.discover_existing_key_files(self.local)
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)

    def test_owner_activation_is_not_silent_member_demotion(self):
        legacy, raw = self._prepare_startup_fixture()
        (self.local / "owner_master.key").write_bytes(b"synthetic owner marker")
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises(PermissionError):
                legacy.prepare_encrypted_startup(consent=True)
        self.assertFalse(device.startup_marker_present(self.local))
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)

    def test_repair_missing_encrypted_copy_uses_only_pinned_revision(self):
        revision = self.revision()
        checkpoint = device.enroll_current_wallet_revision(self.address, revision, self.password,
            self.local, self.cloud, expected_wallet=json.loads(self.raw), consent=True)
        local, cloud = vault._revision_dirs(self.local, self.cloud, revision)
        original = (local / vault._NAMES["wallet"]).read_bytes()
        (cloud / vault._NAMES["wallet"]).unlink()
        (cloud / vault._MANIFEST).unlink()
        self.assertEqual(device.repair_pinned_wallet_copies(self.address, self.local, self.cloud,
                         consent=True), checkpoint)
        self.assertEqual((cloud / vault._NAMES["wallet"]).read_bytes(), original)
        self.assertFalse((self.local / "chpok_wallet.key").exists())
        self.assertFalse((self.cloud / "chpok_wallet.key").exists())

    def test_repair_refuses_conflicting_encrypted_copy(self):
        revision = self.revision()
        device.enroll_current_wallet_revision(self.address, revision, self.password,
            self.local, self.cloud, expected_wallet=json.loads(self.raw), consent=True)
        _, cloud = vault._revision_dirs(self.local, self.cloud, revision)
        path = cloud / vault._NAMES["wallet"]
        path.write_bytes(b"synthetic conflicting ciphertext")
        with self.assertRaises(ValueError):
            device.repair_pinned_wallet_copies(self.address, self.local, self.cloud, consent=True)
        self.assertEqual(path.read_bytes(), b"synthetic conflicting ciphertext")


    def test_startup_selection_survives_marker_loss_and_blocks_legacy_paths(self):
        legacy, raw = self._prepare_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud), patch.object(
                mesh, "default_chain_dir", return_value=self.local):
            legacy.prepare_encrypted_startup(consent=True)
            (self.local / device._STARTUP_MARKER).unlink()
            self.assertTrue(device.startup_marker_present(self.local))
            self.assertEqual(device.load_startup_selection(self.local), self.address)
            (self.local / device._STARTUP_FENCE).unlink()
            self.assertEqual(device.load_startup_selection(self.local), self.address)
            self.assertTrue(device.legacy_startup_blocked(self.local))
            self.assertEqual(mesh.smart_sync_existing_gdrive_keys(self.local)["wallet"],
                             "ENCRYPTED_MODE_REQUIRED")
            with self.assertRaises(PermissionError):
                legacy._read_wallet_data()
            chain = mesh.BlackChpokChain()
            self.assertTrue(chain._encrypted_wallet_mode)
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)

    def test_missing_marker_and_unavailable_native_store_never_select_legacy(self):
        legacy, raw = self._prepare_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            legacy.prepare_encrypted_startup(consent=True)
            (self.local / device._STARTUP_MARKER).unlink()
            with patch.object(device, "_native_backend", side_effect=device.DeviceStoreUnavailable("fixture")):
                with self.assertRaises(PermissionError):
                    mesh.BlackChpokChain(data_dir=self.local)
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)

    def test_staged_backup_without_native_selection_remains_unactivated(self):
        self.revision()
        self.assertIsNone(device.load_startup_selection(self.local))
        self.assertFalse(device.startup_marker_present(self.local))

    def test_native_selection_survives_interrupted_marker_publication(self):
        legacy, raw = self._prepare_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with patch.object(vault, "_publish", side_effect=OSError("fixture interrupted marker")):
                with self.assertRaises(OSError):
                    legacy.prepare_encrypted_startup(consent=True)
            self.assertEqual(device.load_startup_selection(self.local), self.address)
            chain = mesh.BlackChpokChain(data_dir=self.local)
            self.assertTrue(chain._encrypted_wallet_mode)
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)

    def test_configured_repair_restores_only_missing_encrypted_copy(self):
        legacy, raw = self._prepare_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            legacy.prepare_encrypted_startup(consent=True)
            checkpoint = device.load_checkpoint(self.address)
            local, cloud = vault._revision_dirs(self.local, self.cloud, checkpoint[0])
            original = (local / vault._NAMES["wallet"]).read_bytes()
            (cloud / vault._NAMES["wallet"]).unlink()
            with self.assertRaises((PermissionError, ValueError)):
                mesh.BlackChpokChain(data_dir=self.local)
            device.repair_configured_wallet(self.local, self.cloud, consent=True)
            self.assertEqual((cloud / vault._NAMES["wallet"]).read_bytes(), original)
            chain = mesh.BlackChpokChain(data_dir=self.local)
            self.assertEqual(chain.address, self.address)
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)

    def test_active_encrypted_repair_reopens_only_same_checkpoint(self):
        legacy, raw = self._prepare_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            legacy.prepare_encrypted_startup(consent=True)
            chain = mesh.BlackChpokChain(data_dir=self.local)
            old = chain._encrypted_wallet_storage
            checkpoint = device.load_checkpoint(self.address)
            _, cloud = vault._revision_dirs(self.local, self.cloud, checkpoint[0])
            (cloud / vault._MANIFEST).unlink()
            self.assertNotEqual(chain.sync_wallet_storage()["wallet"], "SYNCED")
            self.assertEqual(chain.repair_encrypted_wallet_storage(consent=True),
                             "ENCRYPTED_WALLET_REPAIRED")
            self.assertEqual(chain.sync_wallet_storage()["wallet"], "SYNCED")
            self.assertTrue(old._closed)
            self.assertEqual(device.load_checkpoint(self.address), checkpoint)
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)


    def _owner_startup_fixture(self):
        import hashlib
        credential = "disposable owner startup fixture"
        _, public = mesh.generate_ed25519_keypair(credential)
        legacy_hash = hashlib.sha256(("CHPOK_OWNER_PUB:" + credential).encode()).hexdigest()
        owner_addr = "chpok1owner" + legacy_hash[:32]
        pins = patch.multiple(mesh, OWNER_PUBLIC_KEY=legacy_hash, OWNER_PUBLIC_KEY_HEX=public,
                              OWNER_TREASURY_ADDRESS=owner_addr)
        pins.start()
        self.addCleanup(pins.stop)
        legacy, raw = self._prepare_startup_fixture()
        owner_raw = json.dumps({"private_key": credential, "public_key": legacy_hash,
                                "treasury_address": owner_addr}).encode()
        legacy.owner_key_path.write_bytes(owner_raw)
        (self.cloud / legacy.owner_key_path.name).write_bytes(owner_raw)
        phrase = "independent synthetic owner phrase for startup"
        revision, digest = vault.create_owner_revision(owner_raw, phrase, self.local, self.cloud,
                                                        wallet_passphrase=self.password)
        return legacy, raw, owner_raw, (revision, digest, phrase)

    def test_owner_startup_pins_independent_revision_without_saving_phrase(self):
        legacy, raw, owner_raw, auth = self._owner_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            self.assertEqual(legacy.prepare_encrypted_startup(consent=True, owner_authorization=auth),
                             "ENCRYPTED_STARTUP_SELECTED_RESTART_REQUIRED")
            selected, owner_pin = device.load_startup_policy(self.local)
            self.assertEqual(selected, self.address)
            self.assertEqual(owner_pin[:2], auth[:2])
            self.assertNotIn(auth[2], repr(self.entries))
            self.assertEqual(legacy.owner_key_path.read_bytes(), owner_raw)
            self.assertEqual(legacy.wallet_path.read_bytes(), raw)
            # Delete only disposable fixture plaintext to prove independence.
            legacy.owner_key_path.unlink()
            (self.cloud / legacy.owner_key_path.name).unlink()
            legacy.wallet_path.unlink()
            (self.cloud / legacy.wallet_path.name).unlink()
            chain = mesh.BlackChpokChain(data_dir=self.local)
            self.assertEqual(chain.configured_owner_checkpoint(), auth[:2])
            self.assertFalse(chain.is_owner())  # public metadata is not a login
            session = chain.authorize_encrypted_owner_session(*auth, consent=True)
            self.assertTrue(chain.encrypted_owner_session_valid(session))
            chain.owner_mint_tokens(recipient=chain.address, amount=1, encrypted_owner=auth)
            self.assertEqual(chain.balance(chain.address), 1.0)

    def test_owner_startup_wrong_phrase_and_missing_copy_refused(self):
        legacy, raw, owner_raw, auth = self._owner_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            with self.assertRaises((ValueError, PermissionError)):
                legacy.prepare_encrypted_startup(consent=True,
                    owner_authorization=auth[:2] + ("wrong synthetic phrase",))
            self.assertIsNone(device.load_startup_policy(self.local))
            (self.cloud / legacy.owner_key_path.name).unlink()
            with self.assertRaises((ValueError, PermissionError, FileNotFoundError)):
                legacy.prepare_encrypted_startup(consent=True, owner_authorization=auth)
            self.assertIsNone(device.load_startup_policy(self.local))
        self.assertEqual(legacy.owner_key_path.read_bytes(), owner_raw)
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)

    def test_configured_owner_cannot_use_unpinned_revision_or_missing_copy(self):
        legacy, raw, owner_raw, auth = self._owner_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            legacy.prepare_encrypted_startup(consent=True, owner_authorization=auth)
            chain = mesh.BlackChpokChain(data_dir=self.local)
            revision, digest = vault.create_owner_revision(owner_raw, auth[2], self.local,
                self.cloud, wallet_passphrase=self.password)
            with self.assertRaises(PermissionError):
                chain.authorize_encrypted_owner_session(revision, digest, auth[2], consent=True)
            session = chain.authorize_encrypted_owner_session(*auth, consent=True)
            path = self.cloud / "encrypted_owner_revisions" / auth[0] / "owner_master.key.enc"
            path.unlink()
            self.assertFalse(chain.encrypted_owner_session_valid(session))
            with self.assertRaises((PermissionError, ValueError, FileNotFoundError)):
                mesh.BlackChpokChain(data_dir=self.local)
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)

    def test_old_member_native_startup_policy_remains_readable(self):
        legacy, raw = self._prepare_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            legacy.prepare_encrypted_startup(consent=True)
            self.entries[device._SERVICE, device._startup_account(self.local)] = self.address
            self.assertEqual(device.load_startup_policy(self.local), (self.address, None))
            self.assertTrue(mesh.BlackChpokChain(data_dir=self.local)._encrypted_wallet_mode)


    def test_configured_owner_repair_restores_only_missing_ciphertext(self):
        legacy, raw, owner_raw, auth = self._owner_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            legacy.prepare_encrypted_startup(consent=True, owner_authorization=auth)
            chain = mesh.BlackChpokChain(data_dir=self.local)
            local, cloud = vault._revision_dirs(self.local, self.cloud, auth[0], owner=True)
            encrypted = (local / vault._NAMES["owner"]).read_bytes()
            (cloud / vault._NAMES["owner"]).unlink()
            (cloud / vault._MANIFEST).unlink()
            with self.assertRaises(ValueError):
                device.repair_configured_owner(self.local, self.cloud, "wrong synthetic phrase", consent=True)
            self.assertFalse((cloud / vault._NAMES["owner"]).exists())
            self.assertEqual(chain.repair_encrypted_owner_storage(auth[2], consent=True),
                             "ENCRYPTED_OWNER_REPAIRED")
            self.assertEqual((cloud / vault._NAMES["owner"]).read_bytes(), encrypted)
            self.assertEqual(chain.configured_owner_checkpoint(), auth[:2])
            self.assertFalse(chain.is_owner())
            self.assertNotIn(auth[2], repr(self.entries))
        self.assertEqual(legacy.wallet_path.read_bytes(), raw)
        self.assertEqual(legacy.owner_key_path.read_bytes(), owner_raw)

    def test_owner_repair_checks_native_cipher_pin_before_writing(self):
        legacy, _, _, auth = self._owner_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            legacy.prepare_encrypted_startup(consent=True, owner_authorization=auth)
            _, cloud = vault._revision_dirs(self.local, self.cloud, auth[0], owner=True)
            path = cloud / vault._NAMES["owner"]
            path.unlink()
            account = (device._SERVICE, device._startup_account(self.local))
            policy = json.loads(self.entries[account])
            policy["owner"][2] = "0"*64
            self.entries[account] = json.dumps(policy)
            with self.assertRaises(PermissionError):
                device.repair_configured_owner(self.local, self.cloud, auth[2], consent=True)
            self.assertFalse(path.exists())

    def test_member_policy_does_not_allow_owner_recovery(self):
        legacy, _ = self._prepare_startup_fixture()
        with patch.object(mesh, "find_desktop_gdrive_vault", return_value=self.cloud):
            legacy.prepare_encrypted_startup(consent=True)
            with self.assertRaises(PermissionError):
                device.repair_configured_owner(self.local, self.cloud, self.password, consent=True)

    def test_simulation_node_uses_injected_chain_without_live_constructor(self):
        from blackchpok_ide import swarm_p2p
        chain = mesh.BlackChpokChain(data_dir=self.local, isolated=True)
        with patch.object(mesh, "verify_swarm_eligibility", return_value=Mock()), patch.object(
                mesh, "BlackChpokChain", side_effect=AssertionError("Unexpected live chain")) as live:
            node = mesh.GlobalNeuroMeshNode(chain=chain)
            self.assertIs(node.chain, chain)
            live.assert_not_called()
        engine = swarm_p2p.SwarmP2PEngine(node)
        self.assertTrue(engine.disable_background_discovery)
        self.assertEqual(engine.peers, {})
        self.assertTrue(engine._allow_peer_subnet("http://127.0.0.1:39931"))
        for peer in ("http://example.invalid:39931", "http://localhost:39931",
                     "http://127.0.0.1:39931/path", "http://127.0.0.1:39931@evil.invalid"):
            self.assertFalse(engine._allow_peer_subnet(peer))
            self.assertFalse(engine.sync_with_peer(peer))


class WalletProcessLockTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name) / "wallet.lock"


    def test_live_chain_session_lock_excludes_an_independent_entrypoint(self):
        import subprocess
        import sys
        from blackchpok_ide import chain_process
        from blackchpok_ide.wallet_process_lock import WalletProcessLockError
        folder = self.path.parent
        code = ("import sys; from pathlib import Path; "
                "from blackchpok_ide.chain_process import claim_chain_directory\n"
                "try: claim_chain_directory(Path(sys.argv[1]))\n"
                "except Exception: sys.exit(73)\n")
        with patch.object(chain_process, "_HELD", {}):
            try:
                chain_process.claim_chain_directory(folder)
                with self.assertRaises(PermissionError):
                    chain_process.claim_chain_directory(folder)
                child = subprocess.run([sys.executable, "-c", code, str(folder)],
                                       capture_output=True, timeout=15)
                self.assertEqual(child.returncode, 73)
            finally:
                chain_process._release_at_exit()
            child = subprocess.run([sys.executable, "-c", code, str(folder)],
                                   capture_output=True, timeout=15)
            self.assertEqual(child.returncode, 0, child.stderr.decode(errors="replace"))
        self.assertTrue((folder / ".chain-process.lock").is_file())

    def test_lock_excludes_an_independent_process(self):
        import subprocess
        import sys
        from blackchpok_ide.wallet_process_lock import wallet_process_lock
        code = ("import sys; from pathlib import Path; "
                "from blackchpok_ide.wallet_process_lock import wallet_process_lock, WalletProcessLockError\n"
                "try:\n"
                "    with wallet_process_lock(Path(sys.argv[1])): pass\n"
                "except WalletProcessLockError: sys.exit(73)\n")
        def run_child():
            return subprocess.run([sys.executable, "-c", code, str(self.path)],
                                  capture_output=True, timeout=15).returncode
        with wallet_process_lock(self.path):
            self.assertEqual(run_child(), 73)
        self.assertEqual(run_child(), 0)
        self.assertTrue(self.path.is_file())

    def test_crashed_process_releases_native_lock(self):
        import subprocess
        import sys
        from blackchpok_ide.wallet_process_lock import wallet_process_lock
        code = ("import os, sys; from pathlib import Path; "
                "from blackchpok_ide.wallet_process_lock import wallet_process_lock\n"
                "with wallet_process_lock(Path(sys.argv[1])): os._exit(19)\n")
        child = subprocess.run([sys.executable, "-c", code, str(self.path)],
                               capture_output=True, timeout=15)
        self.assertEqual(child.returncode, 19, child.stderr.decode(errors="replace"))
        with wallet_process_lock(self.path):
            self.assertTrue(self.path.is_file())

    def test_lock_is_released_after_exception_without_unlinking(self):
        from blackchpok_ide.wallet_process_lock import wallet_process_lock
        with self.assertRaises(ValueError):
            with wallet_process_lock(self.path):
                raise ValueError("synthetic transaction failure")
        self.assertTrue(self.path.is_file())
        with wallet_process_lock(self.path):
            self.assertTrue(self.path.is_file())
