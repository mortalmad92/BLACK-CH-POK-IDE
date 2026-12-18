import unittest
from unittest.mock import patch

from tools import rust_migration_nightly as nightly


class NightlyMigrationTests(unittest.TestCase):
    def test_discovery_does_not_import_or_execute_source(self):
        raw = b"raise RuntimeError('never execute')\n\ndef arithmetic(x: int) -> int:\n    # a deliberately long enough source fragment for the discovery filter to retain it\n    return x + 1\n\ndef bad(x: str) -> str:\n    return open(x).read() # forbidden filesystem access even in a candidate\n"
        with patch.object(nightly, "MODULES", ("fixture.py",)):
            tasks = nightly.discover(lambda _: raw)
        self.assertEqual([x[2] for x in tasks], ["arithmetic"])

    def test_duplicate_functions_are_not_candidates(self):
        raw = b"def twice(x: int) -> int:\n    # a deliberately long enough source fragment for the discovery filter to retain it\n    return x + 1\n\ndef twice(x: int) -> int:\n    # another deliberately long enough source fragment for the discovery filter to retain it\n    return x + 2\n"
        with patch.object(nightly, "MODULES", ("fixture.py",)):
            self.assertEqual(nightly.discover(lambda _: raw), [])


    def test_retry_recovers_without_input(self):
        import tempfile
        import time
        from pathlib import Path
        from unittest.mock import Mock
        local = Mock()
        local.draft.side_effect = [TimeoutError("stalled"), ("fn candidate() {}", "stop")]
        item = {"path": "fixture.py", "function": "f"}
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            nightly.draft_with_retry(local, item, folder, "source", time.monotonic() + 30, lambda: None)
            self.assertEqual(item["ai_status"], "review_only")
            self.assertEqual((folder / "ai-draft.rs.txt").read_text(), "fn candidate() {}")
        self.assertEqual(local.close.call_count, 1)
        self.assertEqual(len(item["ai_attempts"]), 2)

    def test_exhausted_attempts_do_not_abort_queue(self):
        import tempfile
        import time
        from pathlib import Path
        from unittest.mock import Mock
        local = Mock()
        local.draft.side_effect = RuntimeError("model error")
        item = {"path": "fixture.py", "function": "f"}
        with tempfile.TemporaryDirectory() as tmp:
            nightly.draft_with_retry(local, item, Path(tmp), "source", time.monotonic() + 30, lambda: None)
        self.assertEqual(item["ai_status"], "failed")
        self.assertEqual(len(item["ai_attempts"]), nightly.MAX_ATTEMPTS)


    def test_resumed_attempts_do_not_reuse_completed_attempt_numbers(self):
        import tempfile
        import time
        from pathlib import Path
        from unittest.mock import Mock
        local = Mock()
        local.draft.return_value = ("fn candidate() {}", "stop")
        item = {"path": "fixture.py", "function": "f",
                "ai_attempts": [{"number": 1, "state": "running"}]}
        with tempfile.TemporaryDirectory() as tmp:
            nightly.draft_with_retry(local, item, Path(tmp), "source", time.monotonic() + 30, lambda: None)
        self.assertEqual([x["number"] for x in item["ai_attempts"]], [1, 2])
        self.assertEqual(item["ai_attempts"][0]["state"], "interrupted")

    def test_owner_heartbeat_expiry_requests_stop(self):
        import tempfile
        import os
        import time
        from pathlib import Path
        with tempfile.TemporaryDirectory() as tmp:
            beat = Path(tmp) / "heartbeat"
            beat.touch()
            with patch.object(nightly, "_STOP_FILE", None), patch.object(nightly, "_HEARTBEAT_FILE", beat):
                self.assertFalse(nightly.stopped())
                os.utime(beat, (time.time() - 60, time.time() - 60))
                self.assertTrue(nightly.stopped())
