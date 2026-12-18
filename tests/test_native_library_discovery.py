"""Native library discovery with synthetic files; no DLL is executed."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from blackchpok_ide.native import _bindings as bindings


class NativeLibraryDiscoveryTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        # Discovery deliberately returns canonical paths. Windows TEMP may
        # use the 8.3 spelling RUNNER~1 while resolve() returns runneradmin.
        root = Path(tmp.name).resolve(strict=True)
        self.profile = root / "profile"
        self.portable = root / "portable"
        self.selected = self.profile / "runtime"
        self.selected.mkdir(parents=True)
        self.other = self.portable / "runtime"
        self.other.mkdir(parents=True)
        (self.selected / "version.txt").write_text("fixture", encoding="utf-8")
        p = patch.object(bindings, "runtime_dir", return_value=self.selected)
        p.start()
        self.addCleanup(p.stop)
        p = patch("blackchpok_ide.config.data_roots",
                  return_value=[self.profile, self.portable])
        p.start()
        self.addCleanup(p.stop)

    def library(self, folder):
        folder.mkdir(parents=True, exist_ok=True)
        path = folder / bindings.LLAMA_DLL
        path.write_bytes(b"synthetic-not-a-library")
        return path

    def test_incomplete_selected_runtime_does_not_shadow_portable(self):
        expected = self.library(self.other)
        self.assertEqual(bindings.find_library(), expected)

    def test_nested_portable_library(self):
        expected = self.library(self.other / "build")
        self.assertEqual(bindings.find_library(), expected)

    def test_selected_library_retains_priority(self):
        expected = self.library(self.selected)
        self.library(self.other)
        self.assertEqual(bindings.find_library(), expected)

    def test_explicit_root_does_not_fall_back(self):
        self.library(self.other)
        self.assertIsNone(bindings.find_library(self.selected))

    def test_directory_named_like_library_not_selected(self):
        (self.selected / bindings.LLAMA_DLL).mkdir()
        expected = self.library(self.other)
        self.assertEqual(bindings.find_library(), expected)

    def test_no_library_is_unavailable(self):
        self.assertIsNone(bindings.find_library())


if __name__ == "__main__":
    unittest.main()
