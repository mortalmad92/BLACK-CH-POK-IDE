"""Offline installer regressions: no pip downloads or native model installs."""
import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "install_ide", Path(__file__).resolve().parents[1] / "tools/install_ide.py")
installer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(installer)


class InstallerTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        for name in ("main.py", "requirements.txt"):
            (self.root / name).touch()

    def fake_venv(self):
        venv = self.root / ".venv"
        python = venv / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
        python.parent.mkdir(parents=True)
        python.touch()
        (venv / "pyvenv.cfg").touch()
        return python

    def test_existing_environment_and_check_only_do_not_install(self):
        python = self.fake_venv()
        with patch.object(installer, "_run") as run:
            installer.install(self.root, check_only=True)
        calls = run.call_args_list
        self.assertTrue(all(c.args[0] == python for c in calls))
        self.assertFalse(any("install" in c.args or "venv" in c.args for c in calls))
        self.assertTrue(any("check" in c.args for c in calls))
        self.assertIn("--selftest", calls[-1].args)
        self.assertNotEqual(calls[-1].kwargs["env"]["BLACKCHPOK_HOME"], str(self.root))

    def test_failed_preflight_does_not_create_venv(self):
        with patch.object(installer, "_run", side_effect=subprocess.CalledProcessError(1, "probe")) as run:
            with self.assertRaises(subprocess.CalledProcessError):
                installer.install(self.root)
        self.assertEqual(run.call_count, 1)
        self.assertFalse((self.root / ".venv").exists())

    def test_incomplete_environment_is_preserved(self):
        (self.root / ".venv").mkdir()
        marker = self.root / ".venv" / "keep"
        marker.write_text("preserve", encoding="utf-8")
        with patch.object(installer, "_run") as run:
            with self.assertRaises(ValueError):
                installer.install(self.root)
        run.assert_not_called()
        self.assertEqual(marker.read_text(encoding="utf-8"), "preserve")

    def test_linked_environment_is_rejected_without_mutation(self):
        outside = self.root / "other"
        outside.mkdir()
        try:
            (self.root / ".venv").symlink_to(outside, target_is_directory=True)
        except OSError:
            self.skipTest("Directory symlink unavailable")
        with patch.object(installer, "_run") as run:
            with self.assertRaises(ValueError):
                installer.install(self.root)
        run.assert_not_called()
        self.assertEqual(list(outside.iterdir()), [])

    def test_dependency_failure_blocks_success_and_selftest(self):
        self.fake_venv()
        with patch.object(installer, "_run",
                          side_effect=[None, subprocess.CalledProcessError(1, "pip")]) as run:
            with self.assertRaises(subprocess.CalledProcessError):
                installer.install(self.root)
        self.assertEqual(run.call_count, 2)
        self.assertIn("--require-virtualenv", run.call_args.args)
        self.assertIn("--only-binary=:all:", run.call_args.args)

    def test_non_windows_managed_download_is_blocked_before_network(self):
        from blackchpok_ide import runtime
        for system in ("Linux", "Darwin"):
            with patch.object(runtime.platform, "system", return_value=system), \
                    patch.object(runtime, "latest_runtime_releases") as releases, \
                    patch.object(runtime.EngineInstall, "_fetch_and_extract") as fetch:
                self.assertEqual(runtime.plan_engine_install(None), ([], []))
                self.assertFalse(runtime.EngineInstall({"name": "wrong.zip"}).run_blocking())
                releases.assert_not_called()
                fetch.assert_not_called()


if __name__ == "__main__":
    unittest.main()
