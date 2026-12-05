"""Runner contracts, using disposable test files rather than production state."""
import contextlib
import io
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import run_tests


class SuiteRunnerTests(unittest.TestCase):
    def test_repository_group_manifest_is_complete(self):
        run_tests.validate_groups()
        names = [name for group in run_tests.GROUPS.values() for name in group]
        self.assertEqual(len(names), len(set(names)))

    def test_manifest_rejects_unclassified_missing_and_duplicate_modules(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "test_fixture.py").touch()
            with patch.object(run_tests, "GROUPS", {"ui": ("test_fixture.py",)}):
                run_tests.validate_groups(root)
                (root / "test_unknown.py").touch()
                with self.assertRaisesRegex(ValueError, "unclassified"):
                    run_tests.validate_groups(root)
                (root / "test_unknown.py").unlink()
                (root / "test_fixture.py").unlink()
                with self.assertRaisesRegex(ValueError, "missing"):
                    run_tests.validate_groups(root)
            (root / "test_fixture.py").touch()
            with patch.object(run_tests, "GROUPS", {"ui": ("test_fixture.py",),
                                                    "runtime": ("test_fixture.py",)}):
                with self.assertRaisesRegex(ValueError, "duplicates"):
                    run_tests.validate_groups(root)

    def test_group_selection_does_not_import_other_modules(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "test_runner_fixture_selected.py").write_text(
                "import unittest\nclass Fixture(unittest.TestCase):\n"
                "    def test_ok(self): pass\n", encoding="utf-8")
            (root / "test_runner_fixture_other.py").write_text(
                "raise RuntimeError('must not import')\n", encoding="utf-8")
            import sys
            previous_path = sys.path[:]
            try:
                with patch.object(run_tests, "GROUPS", {
                    "ui": ("test_runner_fixture_selected.py",),
                    "blockchain": ("test_runner_fixture_other.py",),
                }):
                    suite = run_tests.load_suite("ui", root)
                    self.assertEqual(suite.countTestCases(), 1)
                    self.assertTrue(unittest.TextTestRunner(stream=io.StringIO()).run(suite).wasSuccessful())
                    self.assertNotIn("test_runner_fixture_other", sys.modules)
            finally:
                sys.path[:] = previous_path
                sys.modules.pop("test_runner_fixture_selected", None)
                sys.modules.pop("test_runner_fixture_other", None)

    def test_cli_returns_nonzero_for_failure_and_empty_suite(self):
        class Broken(unittest.TestCase):
            def runTest(self):
                self.fail("fixture failure")
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            with patch.object(run_tests, "load_suite", return_value=unittest.TestSuite([Broken()])):
                self.assertEqual(run_tests.main(["blockchain"]), 1)
            with patch.object(run_tests, "load_suite", return_value=unittest.TestSuite()):
                self.assertEqual(run_tests.main(["ui"]), 2)
