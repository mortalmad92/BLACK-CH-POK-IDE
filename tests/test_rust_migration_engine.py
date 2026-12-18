import unittest
from pathlib import Path
from tools.rust_migration_engine import generate


class MigrationEngineTests(unittest.TestCase):
    def test_real_generated_paeth_matches_checked_in_candidate(self):
        root = Path(__file__).resolve().parents[1]
        rust, manifest = generate((root / "blackchpok_ide/multiscale.py").read_bytes(), ["_paeth"])
        self.assertEqual(rust, (root / "rust/generated_paeth.rs").read_text(encoding="utf-8"))
        self.assertFalse(manifest["accepted"])

    def test_refuses_unsupported_operation(self):
        with self.assertRaises(ValueError):
            generate(b"def f(a: int) -> int:\n    return a / 2\n", ["f"])

    def test_no_native_candidate_keeps_python(self):
        from unittest.mock import patch
        from blackchpok_ide import point_edit
        with patch.object(point_edit, "_rust_candidate", None):
            self.assertIsNone(point_edit.native_png_row(b"abc", b"abc", 3, 4))
