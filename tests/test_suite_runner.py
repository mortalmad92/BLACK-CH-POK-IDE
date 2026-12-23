"""Runner contracts, using disposable test files rather than production state."""
import contextlib
import io
import subprocess
import sys
import threading
import tomllib
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import run_tests
from tools import ci_test_watchdog


class SuiteRunnerTests(unittest.TestCase):
    def test_repository_group_manifest_is_complete(self):
        run_tests.validate_groups()
        names = [name for group in run_tests.GROUPS.values() for name in group]
        self.assertEqual(len(names), len(set(names)))

    def test_bridge_license_is_exact_and_workspace_local(self):
        root = Path(run_tests.__file__).resolve().parent
        bridge = root / "rust" / "python_bridge"
        cargo = tomllib.loads((bridge / "Cargo.toml").read_text(encoding="utf-8"))
        project = tomllib.loads((bridge / "pyproject.toml").read_text(encoding="utf-8"))
        self.assertEqual(cargo["package"]["license-file"], "LICENSE")
        self.assertEqual(project["project"]["license"], {"file": "LICENSE"})
        self.assertFalse(cargo["package"]["publish"])
        self.assertIn("workspace", cargo)
        local = bridge / "LICENSE"
        self.assertFalse(local.is_symlink())
        self.assertEqual(local.resolve(strict=True).parent, bridge.resolve(strict=True))
        self.assertEqual(local.read_text(encoding="utf-8"),
                         (root / "LICENSE").read_text(encoding="utf-8"))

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


class WatchdogTests(unittest.TestCase):
    def test_watchdog_preserves_runner_exit_codes_and_cleans_up(self):
        for code in (0, 1, 2):
            before = {thread.ident for thread in threading.enumerate()}
            with self.subTest(code=code), \
                    patch.object(ci_test_watchdog.faulthandler, "is_enabled", return_value=True), \
                    patch.object(ci_test_watchdog.faulthandler, "enable") as enable, \
                    patch.object(ci_test_watchdog.faulthandler, "disable") as disable, \
                    patch.object(ci_test_watchdog.faulthandler, "dump_traceback_later",
                                 side_effect=AssertionError("No asynchronous C walker")), \
                    patch.object(ci_test_watchdog.run_tests, "main", return_value=code) as run:
                self.assertEqual(ci_test_watchdog.main(["ui", "-v"]), code)
                run.assert_called_once_with(["ui", "-v"])
                enable.assert_not_called()
                disable.assert_not_called()
            self.assertFalse(any(thread.name == ci_test_watchdog.WATCHDOG_NAME
                                 and thread.ident not in before for thread in threading.enumerate()))

    def test_watchdog_cleans_up_when_runner_raises(self):
        from tempfile import TemporaryFile

        for usable_stream in (True, False):
            before = {thread.ident for thread in threading.enumerate()}
            with TemporaryFile(mode="w+", encoding="utf-8") as output, \
                    contextlib.redirect_stderr(output if usable_stream else io.StringIO()), \
                    patch.object(ci_test_watchdog.faulthandler, "is_enabled", return_value=False), \
                    patch.object(ci_test_watchdog.faulthandler, "enable") as enable, \
                    patch.object(ci_test_watchdog.faulthandler, "disable") as disable, \
                    patch.object(ci_test_watchdog.run_tests, "main", side_effect=RuntimeError("fixture")):
                with self.assertRaisesRegex(RuntimeError, "fixture"):
                    ci_test_watchdog.main(["ui"])
                self.assertEqual(enable.call_count, int(usable_stream))
                self.assertEqual(disable.call_count, int(usable_stream))
            self.assertFalse(any(thread.name == ci_test_watchdog.WATCHDOG_NAME
                                 and thread.ident not in before for thread in threading.enumerate()))

    def test_watchdog_emits_real_stall_trace_without_changing_failure(self):
        # Wait for a real diagnostic write, not a guessed scheduler delay.
        # A busy Windows runner must not turn a passing watchdog red.
        script = (
            "import os, sys, threading\n"
            "from tools import ci_test_watchdog as w\n"
            "class RawDiagnosticStream:\n"
            "    def fileno(self): return sys.__stderr__.fileno()\n"
            "    def write(self, text): raise AssertionError('No buffered diagnostic writes')\n"
            "    def flush(self): pass\n"
            "sys.stderr = RawDiagnosticStream()\n"
            "observed = threading.Event()\n"
            "original_write = os.write\n"
            "tail = b''\n"
            "def observe_write(fd, data):\n"
            "    global tail\n"
            "    written = original_write(fd, data)\n"
            "    if fd == sys.__stderr__.fileno() and written > 0:\n"
            "        sample = tail + bytes(data[:written])\n"
            "        if b'synthetic_stall' in sample: observed.set()\n"
            "        tail = sample[-32:]\n"
            "    return written\n"
            "os.write = observe_write\n"
            "def synthetic_stall(argv):\n"
            "    private_fixture_local = 'must-not-appear-in-diagnostics'\n"
            "    return 1 if observed.wait(8) else 3\n"
            "w.run_tests.main = synthetic_stall\n"
            "try:\n"
            "    code = w.main(['ui'], timeout=0.1)\n"
            "finally:\n"
            "    os.write = original_write\n"
            "assert not any(t.name == w.WATCHDOG_NAME for t in threading.enumerate())\n"
            "raise SystemExit(code)\n"
        )
        result = subprocess.run([sys.executable, "-c", script],
                                capture_output=True, text=True, timeout=15)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("Timeout (", result.stderr)
        self.assertIn("synthetic_stall", result.stderr)
        self.assertNotIn("must-not-appear-in-diagnostics", result.stderr)
