import os
import hashlib
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from blackchpok_ide import native_menu as menu


class NativeMenuTests(unittest.TestCase):
    def test_black_theme_is_scoped_to_desktop(self):
        from unittest.mock import Mock
        desktop = object.__new__(menu._Desktop)
        desktop.app = Mock(_closing=False)
        desktop.app.settings.ui.theme = "light"
        import blackchpok_ide
        with patch.object(blackchpok_ide, "widgets", Mock(active_modal=lambda: None), create=True):
            desktop.dispatch(b"U", "black")
            desktop.dispatch(b"U", "unrecognized")
        self.assertEqual(desktop.app.settings.ui.native_theme, "black")
        self.assertEqual(desktop.app.settings.ui.theme, "light")
        desktop.app.settings.save.assert_called_once()

    def test_desktop_frames_are_bounded_and_typed(self):
        import io
        data = menu._packet(b"C", "привіт".encode())
        self.assertEqual(menu._read_request(io.BytesIO(data)), (b"C", "привіт"))
        for wire in (data[:-1], menu._packet(b"?", b""), menu._packet(b"C", b"\0"),
                     b"S\xff\xff\xff\xff"):
            with self.assertRaises(ValueError):
                menu._read_request(io.BytesIO(wire))

    def test_desktop_save_rechecks_host_file_and_tab(self):
        from types import SimpleNamespace
        from unittest.mock import Mock
        import tkinter as tk
        from blackchpok_ide import workspace
        try:
            root = tk.Tk()
        except tk.TclError:
            self.skipTest("No display")
        root.withdraw()
        self.addCleanup(root.destroy)
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder).resolve() / "sample.py"
            path.write_text("old", encoding="utf8")
            text = tk.Text(root, undo=True)
            text.insert("1.0", "old")
            editor = SimpleNamespace(text=text, path=path, get_text=lambda: text.get("1.0", "end-1c"))
            def save():
                workspace.write_text_file(path, editor.get_text())
                editor.modified = False
            # FileTree pulls the optional GUI image stack into the protocol job.
            # Retain the actual disk oracle and enforce the fixture boundary.
            def checked(candidate):
                self.assertEqual(candidate.resolve(strict=True), path)
                return candidate
            tree = SimpleNamespace(_checked=checked)
            app = SimpleNamespace(tabs=Mock(), save_file=save, file_tree=tree)
            base = editor, path, "old"
            self.assertFalse(menu._commit_buffer(app, base, "wrong tab"))
            app.tabs.current.return_value = editor
            path.write_text("external", encoding="utf8")
            self.assertFalse(menu._commit_buffer(app, base, "wrong revision"))
            self.assertEqual(editor.get_text(), "old")
            path.write_text("old", encoding="utf8")
            self.assertTrue(menu._commit_buffer(app, base, "нове\n"))
            self.assertEqual(path.read_text(encoding="utf8"), "нове\n")
            self.assertFalse(menu._commit_buffer(app, base, "replay"))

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
