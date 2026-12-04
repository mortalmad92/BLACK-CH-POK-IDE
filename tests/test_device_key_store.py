"""Native credential-store contract tests; never touch the real OS keyring."""
import json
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
