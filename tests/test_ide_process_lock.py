"""Synthetic single-instance and crash recovery regressions."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

from blackchpok_ide import lockfile


# Load the real native-lock modules without running unrelated IDE startup
# side effects in the child process. The only profile is the temporary one.
_CHILD = """
import sys, types, pathlib, json, os, time
package = types.ModuleType('blackchpok_ide')
package.__path__ = [sys.argv[1]]
sys.modules[package.__name__] = package
config = types.ModuleType('blackchpok_ide.config')
profile = pathlib.Path(sys.argv[2])
config.app_data_dir = lambda: profile
def write_json_atomic(path, data):
    tmp = path.with_suffix('.child.tmp')
    tmp.write_text(json.dumps(data), encoding='utf-8')
    os.replace(tmp, path)
config.write_json_atomic = write_json_atomic
sys.modules[config.__name__] = config
from blackchpok_ide.lockfile import Lock
with Lock('synthetic') as owner:
    if not owner:
        sys.exit(2)
    if sys.argv[3] == 'hold':
        (profile / 'child-ready').write_text('ready', encoding='utf-8')
        time.sleep(60)
"""


class IDEProcessLockTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.profile = Path(temp.name)
        p = patch.object(lockfile, 'lock_path', return_value=self.profile / lockfile.LOCK_NAME)
        p.start()
        self.addCleanup(p.stop)

    def child_args(self, mode):
        return [sys.executable, '-c', _CHILD,
                str(Path(lockfile.__file__).resolve().parent), str(self.profile), mode]

    def test_single_owner_and_failed_contender_cannot_remove_metadata(self):
        first, second = lockfile.Lock('first'), lockfile.Lock('second')
        with first as acquired:
            self.assertTrue(acquired)
            before = lockfile.lock_path().read_bytes()
            with second as contender:
                self.assertFalse(contender)
            self.assertFalse(lockfile.clear_stale())
            self.assertEqual(lockfile.lock_path().read_bytes(), before)
            child = subprocess.run(self.child_args('try'), capture_output=True, timeout=15)
            self.assertEqual(child.returncode, 2, child.stderr)
        self.assertFalse(lockfile.lock_path().exists())
        self.assertTrue((self.profile / 'ide.lock.guard').is_file())
        with second as acquired:
            self.assertTrue(acquired)

    def test_crashed_process_releases_native_guard(self):
        child = subprocess.Popen(self.child_args('hold'), stdout=subprocess.DEVNULL,
                                 stderr=subprocess.DEVNULL)
        try:
            deadline = time.monotonic() + 15
            while not (self.profile / 'child-ready').exists():
                if child.poll() is not None or time.monotonic() > deadline:
                    self.fail('Synthetic owner did not acquire the lock')
                time.sleep(0.02)
            with lockfile.Lock() as blocked:
                self.assertFalse(blocked)
            child.kill()
            child.wait(timeout=15)
            self.assertTrue(lockfile.lock_path().exists())
            with lockfile.Lock('recovered') as recovered:
                self.assertTrue(recovered)
                self.assertEqual(lockfile.read().pid, os.getpid())
        finally:
            if child.poll() is None:
                child.kill()
                child.wait(timeout=15)

    def test_guard_failure_and_metadata_failure_are_closed(self):
        (self.profile / 'ide.lock.guard').mkdir()
        with lockfile.Lock() as blocked:
            self.assertFalse(blocked)
        (self.profile / 'ide.lock.guard').rmdir()
        with patch('blackchpok_ide.config.write_json_atomic', side_effect=OSError):
            with lockfile.Lock() as blocked:
                self.assertFalse(blocked)
        with lockfile.Lock() as recovered:
            self.assertTrue(recovered)

    def test_live_legacy_metadata_is_not_overwritten(self):
        path = lockfile.lock_path()
        path.write_text(json.dumps({'pid': 98765, 'workspace': 'legacy'}), encoding='utf-8')
        original = path.read_bytes()
        with patch.object(lockfile, '_pid_alive', return_value=True):
            with lockfile.Lock() as blocked:
                self.assertFalse(blocked)
            self.assertFalse(lockfile.clear_stale())
        self.assertEqual(path.read_bytes(), original)
        with patch.object(lockfile, '_pid_alive', return_value=False):
            self.assertTrue(lockfile.clear_stale())
        self.assertFalse(path.exists())


    def test_import_does_not_start_diagnostics_or_create_chain_directory(self):
        home = self.profile / "isolated-home"
        home.mkdir()
        env = dict(os.environ, HOME=str(home), USERPROFILE=str(home),
                   APPDATA=str(home), BLACKCHPOK_HOME=str(home / "profile"),
                   BLACKCHPOK_NO_SAVE="1")
        script = (
            "import threading; import blackchpok_ide; "
            "assert not any(t.name == 'BlackChpokSelfDiag' "
            "for t in threading.enumerate()); "
            "from blackchpok_ide.swarm_mesh import default_chain_dir; "
            "assert not default_chain_dir(create=False).exists()"
        )
        result = subprocess.run([sys.executable, "-c", script],
                                cwd=Path(lockfile.__file__).resolve().parents[1],
                                env=env, capture_output=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_duplicate_run_does_not_start_diagnostics(self):
        from blackchpok_ide import run, self_diagnostics
        with lockfile.Lock("fixture") as owner:
            self.assertTrue(owner)
            with patch.object(self_diagnostics, "start_background_diagnostics") as start, \
                 patch("blackchpok_ide.setup_logging") as setup:
                self.assertEqual(run("fixture"), 2)
                start.assert_not_called()
                setup.assert_not_called()

    def test_diagnostics_started_only_under_owned_profile(self):
        from contextlib import nullcontext
        from blackchpok_ide import run, self_diagnostics, telemetry_store, main_window
        from blackchpok_ide.config import Settings
        workspace = self.profile / "project"
        workspace.mkdir()
        settings = Settings()
        settings.remember_workspace(str(workspace))

        from unittest.mock import Mock
        worker = Mock()

        def check_owned(path):
            self.assertEqual(path, self.profile / "diagnostic_report.log")
            with lockfile.Lock() as contender:
                self.assertFalse(contender)
            return worker

        def check_cancel():
            with lockfile.Lock() as contender:
                self.assertFalse(contender)

        worker.cancel_publication.side_effect = check_cancel
        with patch.dict(os.environ, {"BLACKCHPOK_NO_SAVE": "0"}), \
             patch.object(Settings, "load", return_value=settings), \
             patch.object(telemetry_store, "telemetry_session", return_value=nullcontext(False)), \
             patch.object(self_diagnostics, "start_background_diagnostics", side_effect=check_owned) as start, \
             patch.object(main_window, "launch", return_value=0):
            self.assertEqual(run(str(workspace)), 0)
            start.assert_called_once()
            worker.cancel_publication.assert_called_once()
        with lockfile.Lock() as reopened:
            self.assertTrue(reopened)

        with patch.dict(os.environ, {"BLACKCHPOK_NO_SAVE": "yes"}), \
             patch.object(Settings, "load", return_value=settings), \
             patch.object(telemetry_store, "telemetry_session", return_value=nullcontext(False)), \
             patch.object(self_diagnostics, "start_background_diagnostics") as start, \
             patch.object(main_window, "launch", return_value=0):
            self.assertEqual(run(str(workspace)), 0)
            start.assert_not_called()

if __name__ == '__main__':
    unittest.main()
