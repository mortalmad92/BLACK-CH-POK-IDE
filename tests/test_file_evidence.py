"""Actual file state, not tool prose, proves a workspace mutation."""
import tempfile
import unittest
from pathlib import Path

from blackchpok_ide.file_evidence import describe_change, snapshot, verified_diff


class FileEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.file = self.root / "main.py"

    def snap(self):
        return snapshot(self.root, "main.py")

    def test_created_and_unchanged(self):
        before = self.snap()
        self.file.write_text("print(1)", encoding="utf-8")
        after = self.snap()
        self.assertEqual(describe_change(before, after)["changed_path"], "main.py")
        self.assertFalse(describe_change(after, after)["changed"])
        self.assertNotIn("changed_path", describe_change(after, after))

    def test_same_size_change_detected(self):
        self.file.write_text("print(1)", encoding="utf-8")
        before = self.snap()
        self.file.write_text("print(2)", encoding="utf-8")
        after = self.snap()
        self.assertEqual(before.size, after.size)
        self.assertTrue(describe_change(before, after)["changed"])

    def test_deleted(self):
        self.file.write_text("pass", encoding="utf-8")
        before = self.snap()
        self.file.unlink()
        change = describe_change(before, self.snap())
        self.assertEqual(change["after_state"], "missing")
        self.assertTrue(change["changed"])

    def test_external_and_directory_unavailable(self):
        outside = snapshot(self.root, "../outside.py")
        directory = snapshot(self.root, ".")
        self.assertEqual(outside.state, "unavailable")
        self.assertEqual(directory.state, "unavailable")
        self.assertFalse(describe_change(outside, outside)["change_verified"])

    def test_verified_creation_and_revision_diff(self):
        self.file.write_text("print(1)", encoding="utf-8")
        before = self.snap()
        self.assertEqual(verified_diff(self.root, "main.py", "", before.digest,
                                       created=True), ("", "print(1)"))
        self.file.with_suffix(".py.bak").write_text("print(1)", encoding="utf-8")
        self.file.write_text("print(2)", encoding="utf-8")
        after = self.snap()
        self.assertEqual(verified_diff(self.root, "main.py", before.digest, after.digest),
                         ("print(1)", "print(2)"))
        self.file.write_text("print(3)", encoding="utf-8")
        self.assertIsNone(verified_diff(self.root, "main.py", before.digest, after.digest))

    def test_diff_refuses_stale_backup_and_filename_guess(self):
        self.file.write_text("pass", encoding="utf-8")
        after = self.snap()
        self.file.with_suffix(".py.bak").write_text("wrong", encoding="utf-8")
        self.assertIsNone(verified_diff(self.root, "main.py", "0" * 64, after.digest))
        self.assertIsNone(verified_diff(self.root, "missing/main.py", "", after.digest,
                                        created=True))
        self.assertIsNone(verified_diff(self.root, "../main.py", "", after.digest,
                                        created=True))

    def test_diff_bound(self):
        from unittest.mock import patch
        self.file.write_text("print(123)", encoding="utf-8")
        after = self.snap()
        with patch("blackchpok_ide.file_evidence.MAX_DIFF_BYTES", 4):
            self.assertIsNone(verified_diff(self.root, "main.py", "", after.digest,
                                            created=True))


if __name__ == "__main__":
    unittest.main()
