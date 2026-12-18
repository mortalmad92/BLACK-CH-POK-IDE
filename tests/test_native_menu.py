import os
import hashlib
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from blackchpok_ide import native_menu as menu


class NativeMenuTests(unittest.TestCase):
    def test_protocol_unicode_and_exact_callback_index(self):
        calls = []
        rows = [("Відкрити", lambda: calls.append(0)), ("", None),
                ("Недоступно", None), ("Зберегти", lambda: calls.append(3))]
        wire = menu.encode_menu("Файл", rows, True)
        self.assertTrue(wire.startswith(menu.MAGIC + b"\x01\x00"))
        self.assertTrue(menu.encode_menu("Файл", rows, True, "uk").startswith(menu.MAGIC + b"\x01\x01"))
        with self.assertRaises(ValueError):
            menu.encode_menu("Menu", rows, True, "invalid")
        self.assertIn("Відкрити".encode(), wire)
        self.assertEqual(menu.selected_index(b"SELECT 3\n", rows), 3)
        self.assertEqual(calls, [])  # parsing never runs commands
        self.assertIsNone(menu.selected_index(b"CANCEL\n", rows))
        for invalid in (b"SELECT 1\n", b"SELECT 2\n", b"SELECT 4\n",
                        b"SELECT -1\n", b"SELECT 03\n", b"SELECT 0\nSELECT 3\n",
                        b"SELECT 3\nextra", b""):
            with self.assertRaises(ValueError):
                menu.selected_index(invalid, rows)

    def test_bounded_payload_and_explicit_pin(self):
        for rows in ([], [("x"*4097, None)], [("x", None)]*513):
            with self.assertRaises(ValueError):
                menu.encode_menu("Menu", rows, True)
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp).resolve() / "blackchpok-menu"
            path.write_bytes(b"fixture")
            digest = hashlib.sha256(b"fixture").hexdigest()
            with patch.dict(os.environ, {"BLACKCHPOK_RUST_MENU": str(path),
                                         "BLACKCHPOK_RUST_MENU_SHA256": digest}):
                self.assertEqual(menu.configured_binary(), path)
                path.write_bytes(b"modified")
                with self.assertRaisesRegex(ValueError, "digest mismatch"):
                    menu.configured_binary()
        with patch.dict(os.environ, {"BLACKCHPOK_RUST_MENU": "", "BLACKCHPOK_RUST_MENU_SHA256": ""}):
            self.assertIsNone(menu.configured_binary())


if __name__ == "__main__":
    unittest.main()
