import unittest
import json
import tempfile
import time
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

from tools import rust_migration_nightly as nightly


class NightlyMigrationTests(unittest.TestCase):
    def test_small_gpu_context_recovers_before_drafting(self):
        from blackchpok_ide.native import bridge
        worker = nightly.LocalDrafts("local")
        with patch.object(bridge, "runtime") as runtime, patch.object(bridge, "load") as load, \
                patch.object(bridge, "unload") as unload, patch.object(nightly.time, "sleep") as sleep:
            runtime.return_value.engine.lib.supports_gpu_offload = True
            load.side_effect = [{"context_actual": size, "gpu_layers": -1} for size in (512, 8192)]
            worker.start()
            unload.assert_called_once()
            sleep.assert_called_once_with(5)
            load.assert_called_with("local", ctx=8192, gpu_layers=-1)
            runtime.return_value.engine.lib.supports_gpu_offload = False
            with self.assertRaisesRegex(RuntimeError, "GPU offload"):
                worker.start()
            self.assertEqual(load.call_count, 2)

    def test_exhausted_draft_does_not_block_next_function(self):
        tasks = [("fixture.py", b"x", name, "source") for name in ("bad", "good")]
        with tempfile.TemporaryDirectory() as tmp, patch.dict(nightly.os.environ, {"LOCALAPPDATA": tmp}), \
                patch.object(nightly, "discover", return_value=tasks), \
                patch.object(nightly, "generate", side_effect=ValueError), \
                patch.object(nightly, "WatchedDrafts") as factory:
            args = SimpleNamespace(continuous=True, no_ai=False, model="local", stop_file=None)
            factory.return_value.draft.side_effect = [TimeoutError()] * 3 + [("draft", "stop")]
            rev = "a" * 40
            self.assertEqual(nightly.run_pass(args, rev, float("inf")), 0)
            path = nightly.progress_root(args) / rev / "report.json"
            report = json.loads(path.read_text(encoding="utf8"))
            self.assertEqual([i["ai_status"] for i in report["items"]], ["failed", "review_only"])
            self.assertEqual(report["state"], "completed_with_errors")

    def test_cli_fallback_never_substitutes_explicit_model(self):
        fallback = "Qwen2.5-14B-Instruct-Q4_K_M"
        entry = SimpleNamespace(complete=True, error="", is_projector=False, is_embedding=False)
        with patch("blackchpok_ide.native.manager.ModelManager") as manager:
            manager.return_value.get.side_effect = lambda key: entry if key == fallback else None
            self.assertEqual(nightly.resolve_model(None), fallback)
            self.assertIsNone(nightly.resolve_model("missing"))
            with patch.object(nightly, "run_pass") as run:
                self.assertEqual(nightly.main(["--model", "missing"]), 1)
                run.assert_not_called()

    def test_session_restart_reuses_work_and_excludes_second_writer(self):
        from blackchpok_ide.wallet_process_lock import wallet_process_lock
        with tempfile.TemporaryDirectory() as tmp, patch.dict(nightly.os.environ, {"LOCALAPPDATA": tmp}):
            args = SimpleNamespace(continuous=True, no_ai=False, model="local", stop_file=Path(tmp)/"first")
            args.heartbeat_file = Path(tmp) / "heartbeat"
            root = nightly.progress_root(args)
            root.mkdir(parents=True)
            rev = "1" * 40
            with wallet_process_lock(root / "worker.lock"):
                self.assertEqual(nightly.run_pass(args, rev, float("inf")), 1)
            tasks = [("fixture.py", b"x", "one", "x"), ("fixture.py", b"y", "two", "y")]
            with patch.object(nightly, "discover", return_value=tasks), patch.object(
                    nightly, "generate", side_effect=ValueError), patch.object(
                    nightly, "WatchedDrafts") as factory, patch("builtins.input", side_effect=AssertionError):
                worker = factory.return_value
                worker.draft.side_effect = [("first draft", "stop"), KeyboardInterrupt(), ("second draft", "stop")]
                self.assertEqual(nightly.run_pass(args, rev, float("inf")), 0)
                args.stop_file = Path(tmp)/"second"
                self.assertEqual(nightly.run_pass(args, rev, float("inf")), 0)
                self.assertEqual(nightly.run_pass(args, rev, float("inf")), 0)
                self.assertEqual([c.args[1] for c in worker.draft.call_args_list], ["one", "two", "two"])
                report = json.loads((root / rev / "report.json").read_text(encoding="utf8"))
                self.assertEqual(report["state"], "finished")
                progress = json.loads((Path(tmp) / "heartbeat.progress.json").read_text(encoding="utf8"))
                self.assertEqual((progress["percent"], progress["drafts"]), (100, 2))
                self.assertFalse(report["interactive"])
                args.model = "other"
                self.assertNotEqual(nightly.progress_root(args), root)

    def test_manual_stop_does_not_exhaust_retries(self):
        local = Mock()
        local.draft.side_effect = TimeoutError()
        item = {"path": "fixture.py", "function": "f"}
        with patch.object(nightly, "stopped", side_effect=[False, True]):
            nightly.draft_with_retry(local, item, Path("."), "x", float("inf"), lambda: None)
        self.assertEqual(item["ai_attempts"], [])
        self.assertEqual(item["ai_status"], "interrupted")

    def test_no_interactive_tool_dispatch_even_if_model_requests_it(self):
        local = nightly.LocalDrafts("local")
        local.bridge = Mock()
        local.bridge.chat.return_value = {"choices": [{"finish_reason": "stop",
            "message": {"content": "approve?", "tool_calls": [{"name": "ask_user"}]}}]}
        with self.assertRaisesRegex(ValueError, "tool requests"):
            local.draft("fixture.py", "f", "x", time.monotonic()+10)
        self.assertIsNone(local.bridge.chat.call_args.kwargs["tools"])
        self.assertEqual(local.bridge.chat.call_args.kwargs["known_tools"], ())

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
