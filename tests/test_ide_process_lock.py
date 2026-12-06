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


if __name__ == '__main__':
    unittest.main()
