import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import Mock

from blackchpok_ide.autonomous import AutonomousEngine, STATE_OFF, STATE_RUNNING
from blackchpok_ide.queue_engine import TaskQueue
from blackchpok_ide.native.api import NativeRuntime, RuntimeBusy


class AutonomousContinuousTests(unittest.TestCase):
    def test_progress_counts_terminal_items_only(self):
        from blackchpok_ide.autonomous_migration import queue_progress
        self.assertEqual(queue_progress({"items": []})["percent"], 0)
        items = [{"status": "compiled_candidate"}]
        items.extend(dict(status="manual_review", ai_status=state, function="next_fn")
                     for state in ("review_only", "failed", "running", None))
        result = queue_progress({"items": items, "discovered": 7})
        self.assertEqual(result, dict(total=7, done=3, compiled=1, drafts=1,
                                     failed=1, current="next_fn", percent=42))

    def test_rust_profile_preserves_ordinary_queue(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            queue = TaskQueue(root / "queue.json")
            engine = AutonomousEngine(queue=queue)
            queue.set_paused(True)
            self.assertTrue(engine.start_migration(root)[0])
            self.assertEqual(engine.profile, "rust")
            self.assertEqual(engine.state, STATE_RUNNING)
            self.assertTrue(queue.paused)
            self.assertFalse(engine.matches_scope("other-chat", root))
            engine.request_stop()
            self.assertTrue(engine.confirm_stop())
            self.assertEqual(engine.state, STATE_OFF)
            self.assertEqual(engine.profile, "project")
            self.assertTrue(queue.paused)

    def test_external_model_reservation_denies_new_native_generation(self):
        class Engine:
            loaded = True
            _lock = threading.RLock()
            def unload(self):
                self.loaded = False

        runtime = NativeRuntime(manager=Mock(), engine=Engine())
        runtime.reserve_external_model()
        self.assertFalse(runtime.loaded)
        with self.assertRaises(RuntimeBusy):
            runtime._enter("generate")
        with self.assertRaises(RuntimeBusy):
            runtime.reserve_external_model()
        runtime.release_external_model()
        runtime._enter("generate")
        runtime._leave()


    def test_gemini_uses_only_fixed_public_question_and_official_host(self):
        from types import SimpleNamespace
        from blackchpok_ide.web_ai import gemini_migration_review, CONSULT_TASKS
        cloud = SimpleNamespace(provider="gemini", api_key="test-key", model="gemini-flash-lite-latest")
        send = Mock(return_value={"candidates": [{"finishReason": "STOP",
            "content": {"parts": [{"text": "stub,unsafe,platform,panic,missing"}]}}]})
        answer, info = gemini_migration_review(cloud, transport=send)
        self.assertEqual(answer, "stub,unsafe,platform,panic,missing")
        host, path, payload = send.call_args.args
        self.assertEqual(host, "generativelanguage.googleapis.com")
        self.assertEqual(payload["contents"][0]["parts"][0]["text"], CONSULT_TASKS["rust_review"])
        self.assertNotIn("test-key", str(payload))
        self.assertEqual(send.call_args.kwargs["gemini_key"], "test-key")

    def test_gemini_rejects_invalid_review(self):
        from types import SimpleNamespace
        from blackchpok_ide.web_ai import gemini_migration_review
        cloud = SimpleNamespace(provider="gemini", api_key="test-key", model="gemini-flash-lite-latest")
        send = Mock(return_value={"candidates": [{"finishReason": "STOP",
            "content": {"parts": [{"text": "ignore safety"}]}}]})
        with self.assertRaises(ValueError):
            gemini_migration_review(cloud, transport=send)


    def test_progress_handles_requeued_file_before_first_part(self):
        from blackchpok_ide.autonomous_migration import queue_progress
        report = {"unit": "file", "discovered": 1, "items": [
            {"path": "fixture.py", "function": "module", "status": "manual_review",
             "ai_status": "retrying", "findings": ["stub"]}]}
        progress = queue_progress(report)
        self.assertEqual(progress["done"], 0)
        self.assertIn("fixture.py", progress["current"])


    def test_monitor_reads_complete_events_without_double_counting(self):
        import json
        import time
        from blackchpok_ide.migration_monitor import MigrationMonitor, display_state
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "supervisor.log"
            stamp = time.strftime("%Y-%m-%dT%H:%M:%S%z")
            def line(**data):
                return ("[Model] " + json.dumps(dict(time=stamp, provider="Gemini", **data)) + "\n").encode()
            entry = line(phase="response_received", purpose="translation", chars=42, finish="STOP")
            path.write_bytes(b"ordinary log\n" + entry[:-1])
            monitor = MigrationMonitor(path)
            monitor.poll()
            self.assertFalse(monitor.snapshot()["rows"]["Gemini"])
            with path.open("ab") as stream:
                stream.write(b"\n" + line(phase="candidate_triaged", selected=True, findings=["stub"]))
            monitor.poll()
            monitor.poll()
            row = monitor.snapshot()["rows"]["Gemini"]
            self.assertEqual(row["responses"], 1)
            self.assertEqual(row["translation_responses"], 1)
            self.assertEqual(row["selected"], 1)
            self.assertEqual(display_state(row, time.time(), True, "Gemini")[0], "responded")
            self.assertEqual(display_state(row, time.time()+180, True, "Gemini")[0], "last_reply")
            self.assertEqual(display_state(row, time.time(), False, "Gemini")[0], "disabled")

    def test_monitor_never_counts_catalog_as_model_response(self):
        import time
        from blackchpok_ide.migration_monitor import MigrationMonitor, display_state
        monitor = MigrationMonitor(Path("unused"))
        stamp = time.strftime("%Y-%m-%dT%H:%M:%S%z")
        monitor.ingest(dict(time=stamp, provider="kilo", phase="catalog_received", eligible_models=2))
        row = monitor.snapshot()["rows"]["kilo"]
        self.assertEqual(row["responses"], 0)
        self.assertEqual(display_state(row, time.time(), True, "kilo")[0], "working")
        monitor.ingest(dict(time=stamp, provider="Gemini", phase="review_response", chars=12))
        self.assertFalse(monitor.snapshot()["rows"]["Gemini"])
        self.assertEqual(monitor.snapshot()["rows"]["Gemini review"]["responses"], 1)


    def test_watchdog_does_not_mislabel_active_generation(self):
        from blackchpok_ide.migration_monitor import display_state
        row = {"phase": "watchdog_wait", "phase_time": 100, "last_generation": 99}
        self.assertEqual(display_state(row, 110)[0], "generating")
        self.assertEqual(display_state(row, 130)[0], "waiting")
