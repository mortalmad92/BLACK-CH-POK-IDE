"""Test only disposable encrypted payloads; never access a live wallet."""
import base64
import hashlib
import hmac
import json
import unittest
from types import SimpleNamespace
from unittest.mock import Mock

from blackchpok_ide import swarm_mesh as mesh
from blackchpok_ide.wallet_dialog import WalletCabinetDialog


class VaultCryptoTests(unittest.TestCase):
    def setUp(self):
        self.payload = {"fixture": "synthetic", "value": 42}
        self.password = "test-only high entropy fixture password"

    def test_v2_round_trip_and_randomized_ciphertext(self):
        a = mesh.encrypt_cloud_vault(self.payload, self.password)
        b = mesh.encrypt_cloud_vault(self.payload, self.password)
        self.assertNotEqual(a, b)
        env = json.loads(base64.b64decode(a))
        self.assertEqual(env["v"], 2)
        self.assertEqual(len(base64.b64decode(env["nonce"])), 12)
        self.assertEqual(mesh.decrypt_cloud_vault(a, self.password), self.payload)
        self.assertEqual(mesh.decrypt_cloud_vault(b, self.password), self.payload)

    def test_wrong_password_and_modified_ciphertext_rejected(self):
        blob = mesh.encrypt_cloud_vault(self.payload, self.password)
        with self.assertRaises(ValueError):
            mesh.decrypt_cloud_vault(blob, "wrong")
        env = json.loads(base64.b64decode(blob))
        raw = bytearray(base64.b64decode(env["cipher"]))
        raw[0] ^= 1
        env["cipher"] = base64.b64encode(raw).decode()
        modified = base64.b64encode(json.dumps(env).encode()).decode()
        with self.assertRaises(ValueError):
            mesh.decrypt_cloud_vault(modified, self.password)

    def test_legacy_v1_remains_readable(self):
        salt = b"s" * 16
        dk = hashlib.pbkdf2_hmac("sha256", self.password.encode(), salt, 200_000, dklen=32)
        raw = json.dumps(self.payload).encode()
        stream = b"".join(hashlib.sha256(dk + i.to_bytes(4, "big")).digest()
                          for i in range((len(raw) // 32) + 1))
        cipher = bytes(a ^ b for a, b in zip(raw, stream))
        env = {"v": 1, "salt": base64.b64encode(salt).decode(),
               "cipher": base64.b64encode(cipher).decode(),
               "mac": hmac.new(dk, salt + cipher, hashlib.sha256).hexdigest()}
        blob = base64.b64encode(json.dumps(env).encode()).decode()
        self.assertEqual(mesh.decrypt_cloud_vault(blob, self.password), self.payload)
        with self.assertRaises(ValueError):
            mesh.decrypt_cloud_vault(blob, "wrong")

    def test_unknown_version_and_downgrade_rejected(self):
        blob = mesh.encrypt_cloud_vault(self.payload, self.password)
        env = json.loads(base64.b64decode(blob))
        for v in (1, 99):
            env["v"] = v
            with self.assertRaises(ValueError):
                mesh.decrypt_cloud_vault(base64.b64encode(json.dumps(env).encode()).decode(), self.password)

    def test_member_does_not_display_owner_diagnostics(self):
        diagnostic = Mock()
        chain = Mock()
        ui = SimpleNamespace(_owner_access_allowed=lambda: False, _owner_page=None,
                             _owner_diagnostic=diagnostic, _role_badge=Mock(),
                             node=SimpleNamespace(chain=chain))
        self.assertFalse(WalletCabinetDialog._sync_owner_access(ui))
        diagnostic.configure.assert_called_once_with(text="")
        diagnostic.pack_forget.assert_called_once_with()
        chain.owner_access_status.assert_not_called()
