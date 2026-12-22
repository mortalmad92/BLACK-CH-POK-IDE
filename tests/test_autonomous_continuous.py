import json
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest.mock import Mock

from blackchpok_ide.autonomous import AutonomousEngine, STATE_OFF, STATE_RUNNING
from blackchpok_ide.queue_engine import TaskQueue
from blackchpok_ide.native.api import NativeRuntime, RuntimeBusy


class AutonomousContinuousTests(unittest.TestCase):
    def test_universal_queue_mode_never_invents_project_work(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            queue = TaskQueue(root / "queue.json")
            scan = Mock(side_effect=AssertionError("queue-only must not scan"))
            engine = AutonomousEngine(queue=queue, scan=scan)
            self.assertTrue(engine.start(root, queue_only=True)[0])
            engine.chat_id = "owner"
            self.assertEqual(engine.tick(busy=False, has_pending=False), "wait")
            self.assertEqual(engine.seed(), 0)
            scan.assert_not_called()
            self.assertTrue(engine.add_user_task("Research and summarize", chat_id="owner")[0])
            self.assertEqual(engine.tick(busy=False, has_pending=True), "run")
            self.assertTrue(engine.snapshot()["queue_only"])
            self.assertGreaterEqual(engine.snapshot()["session_seconds"], 0)
            self.assertFalse(engine.add_user_task("other", chat_id="another")[0])
            engine.request_stop()
            self.assertEqual(engine.tick(busy=True, has_pending=True), "stop_wait")
            self.assertTrue(engine.confirm_stop())
            self.assertFalse(engine.queue_only)
            self.assertTrue(engine.start(root)[0])
            self.assertEqual(engine.tick(busy=False, has_pending=False), "seed")

    def test_scheduler_fallback_and_public_planning_topics(self):
        from blackchpok_ide.autonomous import autonomous_decision
        from blackchpok_ide.web_ai import CONSULT_TASKS
        from tools.rust_migration_nightly import interleave_migration_work
        self.assertEqual(autonomous_decision(bytes((1,0,1,0,1,0))), "recovery")
        self.assertEqual(autonomous_decision(bytes((1,0,1,1,0,0))), "run")
        self.assertEqual(list(interleave_migration_work(["a","b"], ["c"])),
                         [("repair","a"), ("translate","c"), ("repair","b")])
        self.assertIn("planning", CONSULT_TASKS)
        self.assertIn("recovery", CONSULT_TASKS)

    def test_migration_session_clock_survives_progress_updates(self):
        from blackchpok_ide.autonomous_migration import MigrationSession
        session = object.__new__(MigrationSession)
        session.started_monotonic = 100.0
        session.status = "running"
        session.progress = None
        self.assertEqual(session.display_progress(now=160)["session_seconds"], 60)
        session.progress = {"total": 10, "done": 2, "work_started_monotonic": 150.0}
        self.assertEqual(session.display_progress(now=170)["work_seconds"], 20)
        self.assertEqual(session.display_progress(now=170)["session_seconds"], 70)
        session.status = "worker exited"
        self.assertNotIn("work_seconds", session.display_progress(now=180))
        self.assertNotIn("session_seconds", session.progress)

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
        from blackchpok_ide.cloud_agents import gemini_free_key_fingerprint
        cloud = SimpleNamespace(provider="gemini", api_key="test-key", model="gemini-flash-lite-latest",
                                gemini_free_key=gemini_free_key_fingerprint("test-key"))
        send = Mock(side_effect=[{"models": [{"name": "models/gemini-3.8-flash",
                              "supportedGenerationMethods": ["generateContent"]}]},
            {"candidates": [{"finishReason": "STOP",
            "content": {"parts": [{"text": "stub,unsafe,platform,panic,missing"}]}}]}])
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
        from blackchpok_ide.cloud_agents import gemini_free_key_fingerprint
        cloud = SimpleNamespace(provider="gemini", api_key="test-key", model="gemini-flash-lite-latest",
                                gemini_free_key=gemini_free_key_fingerprint("test-key"))
        send = Mock(side_effect=[{"models": [{"name": "models/gemini-3.8-flash",
                              "supportedGenerationMethods": ["generateContent"]}]},
            {"candidates": [{"finishReason": "STOP",
            "content": {"parts": [{"text": "ignore safety"}]}}]}])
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


    def test_activity_shows_only_bounded_safe_provider_responses(self):
        import time
        from blackchpok_ide.migration_monitor import MigrationMonitor, activity_text, MAX_ACTIVITY
        monitor = MigrationMonitor(Path("unused"))
        stamp = time.strftime("%Y-%m-%dT%H:%M:%S%z")
        def event(provider, phase, **data):
            monitor.ingest(dict(time=stamp, provider=provider, phase=phase, **data))
        event("Gemini", "response_received", chars=4, response_preview="code", reasoning="private", prompt="secret prompt")
        event("local", "response_received", chars=8, response_preview="private source")
        event("Gemini", "response_received", chars=30, response_preview="Bearer abcdef123456")
        event("Gemini", "response_received", chars=20, response_preview="sk-\u200babcdefgh123")
        event("Gemini", "candidate_triaged", selected=True, findings=["stub", "untrusted"])
        activity = monitor.snapshot()["activity"]
        rendered = activity_text(activity["Gemini"])
        self.assertIn("code", rendered)
        self.assertIn("selected", rendered)
        self.assertIn("findings: stub", rendered)
        self.assertNotIn("private", rendered)
        self.assertNotIn("secret prompt", rendered)
        self.assertNotIn("abcdef123456", rendered)
        self.assertNotIn("abcdefgh123", rendered)
        self.assertNotIn("untrusted", rendered)
        self.assertNotIn("private source", activity_text(activity["local"]))
        for n in range(MAX_ACTIVITY + 5):
            event("Gemini", "request_started", attempt=n)
        self.assertEqual(len(monitor.snapshot()["activity"]["Gemini"]), MAX_ACTIVITY)

    def test_local_gpu_setting_survives_progress_and_resets_on_reload(self):
        import time
        from blackchpok_ide.migration_monitor import MigrationMonitor
        monitor = MigrationMonitor(Path("unused"))
        stamp = time.strftime("%Y-%m-%dT%H:%M:%S%z")
        def send(phase, **fields):
            monitor.ingest(dict(time=stamp, provider="local", phase=phase, **fields))
            return monitor.snapshot()["rows"]["local"]
        for layers in (32, -1, 0):
            send("loaded", context=8192, gpu_layers=layers)
            self.assertEqual(send("generation_progress", chars=2)["gpu_layers"], layers)
            self.assertNotIn("context", send("loading"))
        for invalid in (-2, True, 0.5, "all"):
            self.assertNotIn("gpu_layers", send("loaded", context=8192, gpu_layers=invalid))

    def test_live_speed_delta_timeout_completion_and_independent_cloud_streams(self):
        from blackchpok_ide.migration_monitor import MigrationMonitor, live_speeds
        m = MigrationMonitor(Path("unused"))
        now = time.time() - 0.1
        def send(provider, phase, **fields):
            m.ingest(dict(provider=provider, phase=phase, sampled=now,
                          time=time.strftime("%Y-%m-%dT%H:%M:%S%z"), **fields))
        send("local", "generation_progress", chars=10, seconds=5)
        self.assertFalse(live_speeds(m.rows["local"], now))
        send("local", "generation_progress", chars=100, seconds=6.5)
        self.assertEqual(live_speeds(m.rows["local"], now), [("", 60.0)])
        self.assertFalse(live_speeds(m.rows["local"], now+3))
        send("local", "response_received", finish="stop", chars=100, tokens_per_second=7)
        self.assertFalse(live_speeds(m.rows["local"], now))
        for model in "ab":
            send("kilo", "stream_speed", model=model, request=model*32, cps=20)
        send("kilo", "stream_speed", request="a"*32, ended=True)
        self.assertEqual(live_speeds(m.rows["kilo"], now), [("b", 20)])
        send("kilo", "stream_speed", request="b"*32, ended=True)
        self.assertFalse(live_speeds(m.rows["kilo"], now))

    def test_stream_only_counts_text_and_rejects_incomplete_and_tool_frames(self):
        from io import BytesIO
        import json
        from blackchpok_ide.web_ai import _migration_stream, DreamApiError
        def decode(*frames, gemini=False):
            body = b"".join(b"data: " + json.dumps(f).encode() + b"\n\n" for f in frames)
            return _migration_stream(BytesIO(body), gemini, samples.append, lambda: False, float("inf"))
        samples = []
        first = {"choices": [{"delta": {"content": "тест", "reasoning": "hidden"}}]}
        stop = {"choices": [{"delta": {}, "finish_reason": "stop"}]}
        result = decode(first, stop, dict(stop, usage={"completion_tokens": 1}))
        self.assertEqual(samples, ["тест", None])
        self.assertEqual(result["choices"][0]["message"]["content"], "тест")
        for extra in ((), (stop, first), ({"choices": [{"delta": {"tool_calls": [1]}}]},)):
            with self.assertRaises(DreamApiError):
                decode(first, *extra)
            self.assertIsNone(samples[-1])
        result = decode({"candidates": [{"finishReason": "STOP", "content":{"parts":[
            {"thought": True, "text": "hidden"}, {"text": "output"}]}}]}, gemini=True)
        self.assertEqual(samples[-2:], ["output", None])

    def test_activity_coalesces_progress_without_double_counting(self):
        import time
        from blackchpok_ide.migration_monitor import MigrationMonitor
        monitor = MigrationMonitor(Path("unused"))
        stamp = time.strftime("%Y-%m-%dT%H:%M:%S%z")
        for n in range(10):
            monitor.ingest(dict(time=stamp, provider="local", phase="generation_progress", chars=n))
        snap = monitor.snapshot()
        self.assertEqual(len(snap["activity"]["local"]), 1)
        self.assertEqual(snap["activity"]["local"][0]["chars"], 9)
        self.assertEqual(snap["rows"]["local"]["responses"], 0)
        snap["activity"]["local"][0]["chars"] = 42
        self.assertEqual(monitor.snapshot()["activity"]["local"][0]["chars"], 9)


    def test_gemini_free_catalog_filters_and_fallback_is_bounded(self):
        from types import SimpleNamespace
        from blackchpok_ide.cloud_agents import gemini_free_key_fingerprint
        from blackchpok_ide.web_ai import gemini_free_generate, DreamApiError
        cloud = SimpleNamespace(provider="gemini", api_key="test-key",
                                model="gemini-2.5-flash-preview-tts",
                                gemini_free_key=gemini_free_key_fingerprint("test-key"))
        catalog = {"models": [{"name": "models/" + name,
            "supportedGenerationMethods": ["generateContent"]} for name in
            ("gemini-2.5-flash-preview-tts", "gemini-4-carbon",
             "gemini-3.5-flash-lite", "gemini-3.8-flash")]}
        send = Mock(side_effect=[catalog, DreamApiError("HTTP 404"), {"ok": True}])
        data, model = gemini_free_generate(cloud, {}, transport=send)
        self.assertEqual(model, "gemini-3.5-flash-lite")
        self.assertEqual(send.call_count, 3)
        self.assertEqual(send.call_args_list[1].args[1], "/v1beta/models/gemini-3.8-flash:generateContent")
        send = Mock(side_effect=[catalog, DreamApiError("HTTP 429", 90)])
        with self.assertRaises(DreamApiError) as caught:
            gemini_free_generate(cloud, {}, transport=send)
        self.assertEqual(caught.exception.retry_after, 90)
        self.assertEqual(send.call_count, 2)
        cloud.api_key = "changed-key"
        send.reset_mock()
        with self.assertRaises(DreamApiError):
            gemini_free_generate(cloud, {}, transport=send)
        send.assert_not_called()

    def test_gemini_catalog_requires_text_capability(self):
        from blackchpok_ide.web_ai import gemini_free_catalog
        send = Mock(side_effect=[{"models": [{"name": "models/gemini-3.8-flash",
                       "supportedGenerationMethods": ["embedContent"]}], "nextPageToken": "next"},
                    {"models": [{"name": "models/gemini-3.5-flash-lite",
                       "supportedGenerationMethods": ["generateContent"]}]}])
        self.assertEqual(gemini_free_catalog("test-key", transport=send), ("gemini-3.5-flash-lite",))
        self.assertEqual(send.call_args.args[1], "/v1beta/models?pageSize=100&pageToken=next")


    def test_gemini_timeout_defers_model_switch_until_next_job(self):
        from types import SimpleNamespace
        from blackchpok_ide.cloud_agents import gemini_free_key_fingerprint
        from blackchpok_ide.web_ai import gemini_free_generate
        from blackchpok_ide.migration_mesh import CloudMigrationMesh
        cloud = SimpleNamespace(provider="gemini", api_key="test-key",
                                gemini_free_key=gemini_free_key_fingerprint("test-key"))
        catalog = {"models": [{"name": "models/" + name,
                    "supportedGenerationMethods": ["generateContent"]}
                    for name in ("gemini-3.8-flash", "gemini-3.5-flash-lite")]}
        mesh = CloudMigrationMesh.__new__(CloudMigrationMesh)
        mesh.gemini_prefer_lite = False
        send = Mock(side_effect=[catalog, TimeoutError("late reply")])
        with self.assertRaises(TimeoutError):
            gemini_free_generate(cloud, {}, transport=send, on_timeout=mesh._gemini_timeout)
        self.assertTrue(mesh.gemini_prefer_lite)
        self.assertEqual(send.call_count, 2)
        send = Mock(side_effect=[catalog, {"ok": True}])
        _, model = gemini_free_generate(cloud, {}, transport=send,
                                      prefer_lite=mesh.gemini_prefer_lite)
        self.assertEqual(model, "gemini-3.5-flash-lite")
        self.assertEqual(send.call_count, 2)


    def test_free_gateway_alias_and_paid_models(self):
        from blackchpok_ide.web_ai import DreamApiPool, DREAM_API_SEEDS
        transport = Mock(return_value={"data": [{"id": m} for m in
            ("kilo-auto/free", "kilo-auto/frontier", "vendor/model:free", "vendor/paid")]})
        pool = DreamApiPool(transport=transport)
        row = DREAM_API_SEEDS[0]
        models = pool._models(row, lambda: False)
        self.assertEqual(models, ["kilo-auto/free", "vendor/model:free"])
        self.assertTrue(pool.model_matches(row, "kilo-auto/free", "vendor/backing", models))
        self.assertFalse(pool.model_matches(row, "vendor/model:free", "vendor/paid", models))

    def test_mesh_model_health_rotates_after_failure(self):
        from blackchpok_ide.migration_mesh import CloudMigrationMesh
        mesh = CloudMigrationMesh.__new__(CloudMigrationMesh)
        mesh.model_health = {}
        mesh.cursor = 0
        models = ["a", "b"]
        first = mesh._choose_model("kilo", models, True)
        mesh._peer_failure("kilo", first, TimeoutError())
        self.assertNotEqual(mesh._choose_model("kilo", models, True), first)

    def test_discovery_candidates_do_not_become_routes(self):
        from blackchpok_ide.migration_mesh import CloudMigrationMesh
        from blackchpok_ide.web_ai import DREAM_API_SEEDS
        mesh = CloudMigrationMesh.__new__(CloudMigrationMesh)
        mesh.pool = Mock()
        mesh.pool.providers = {row[0]: row for row in DREAM_API_SEEDS}
        mesh.pool.candidates = ("unknown/free-api",)
        mesh.pool.on_discovery = None
        mesh.rows = dict(mesh.pool.providers)
        mesh.route_locks = {}
        mesh.model_health = {}
        mesh.cooldown = {}
        mesh.health_lock = threading.RLock()
        mesh.catalog_cache = {}
        mesh.public_rows = {}
        mesh._refresh_routes(lambda: False)
        self.assertEqual(mesh.routes, ("Gemini", "kilo", "blockrun"))
        self.assertNotIn("unknown/free-api", mesh.rows)


class MigrationSupervisorRecoveryTests(unittest.TestCase):
    def test_telemetry_failure_does_not_abandon_live_child(self):
        import subprocess
        from unittest.mock import patch
        from blackchpok_ide.autonomous_migration import MigrationSession
        with tempfile.TemporaryDirectory() as tmp, patch.dict("os.environ", {"LOCALAPPDATA": tmp}):
            runtime = Mock()
            session = MigrationSession(Path(tmp), "local", runtime)
            child = Mock()
            child.wait.side_effect = [subprocess.TimeoutExpired("worker", 5), 0]
            session.monitor.poll = Mock(side_effect=RuntimeError("bad telemetry"))
            self.assertEqual(session._wait_worker(child), 0)
            self.assertEqual(child.wait.call_count, 2)
            self.assertTrue(session.heartbeat_file.is_file())
            runtime.release_external_model.assert_not_called()

    def test_stop_does_not_renew_worker_heartbeat(self):
        import subprocess
        from unittest.mock import patch
        from blackchpok_ide.autonomous_migration import MigrationSession
        with tempfile.TemporaryDirectory() as tmp, patch.dict("os.environ", {"LOCALAPPDATA": tmp}):
            session = MigrationSession(Path(tmp), "local", Mock())
            session.request_stop()
            child = Mock()
            child.wait.side_effect = [subprocess.TimeoutExpired("worker", 5), 0]
            self.assertEqual(session._wait_worker(child), 0)
            self.assertFalse(session.heartbeat_file.exists())

    def test_progress_retained_during_malformed_snapshot(self):
        from unittest.mock import patch
        from blackchpok_ide.autonomous_migration import MigrationSession
        with tempfile.TemporaryDirectory() as tmp, patch.dict("os.environ", {"LOCALAPPDATA": tmp}):
            session = MigrationSession(Path(tmp), "local", Mock())
            old = {"total": 10, "done": 2, "compiled": 1, "drafts": 1, "failed": 1}
            session.progress = old
            session.heartbeat_file.with_suffix(".progress.json").write_text("{}", encoding="utf8")
            session._poll_telemetry()
            self.assertEqual(session.progress, old)


class MigrationCurrentFileTests(unittest.TestCase):
    def test_cargo_configuration_is_not_integrated_progress(self):
        from blackchpok_ide.autonomous_migration import queue_progress
        report = {"unit": "file", "discovered": 1, "cargo_profile_available": True,
                  "items": [{"status": "manual_review", "ai_status": "review_only"}]}
        result = queue_progress(report)
        self.assertTrue(result["cargo_profile_available"])
        self.assertEqual(result["integrated_modules"], 0)
        self.assertEqual(result["done"], 1)

    def test_running_file_takes_priority_over_later_queued_retries(self):
        from blackchpok_ide.autonomous_migration import queue_progress
        result = queue_progress({"unit": "file", "discovered": 3, "items": [
            {"path": "active.py", "function": "module", "status": "manual_review",
             "ai_status": "running", "part": 2, "parts": 4},
            {"path": "queued.py", "function": "module", "status": "manual_review",
             "ai_status": "retrying"},
            {"path": "done.py", "function": "module", "status": "manual_review",
             "ai_status": "review_only"}]})
        self.assertIn("active.py", result["current"])
        self.assertIn("2/4", result["current"])
        self.assertNotIn("queued.py", result["current"])
        self.assertEqual(result["done"], 1)

    def test_queued_file_does_not_display_phantom_zero_parts(self):
        from blackchpok_ide.autonomous_migration import queue_progress
        result = queue_progress({"unit": "file", "discovered": 1, "items": [
            {"path": "queued.py", "function": "module", "status": "manual_review",
             "ai_status": "retrying"}]})
        self.assertEqual(result["current"], "queued.py")
        self.assertEqual(result["done"], 0)


class PointDiagnosticMonitorTests(unittest.TestCase):
    def test_point_events_do_not_replace_generation_state(self):
        from blackchpok_ide.migration_monitor import MigrationMonitor
        import time
        monitor = MigrationMonitor(Path("unused"))
        stamp = time.strftime("%Y-%m-%dT%H:%M:%S%z")
        for phase, reason in (("generation_started", "generation"),
                              ("point_repair_requested", "replace-lines"),
                              ("point_repair_rejected", "invalid-json")):
            monitor.ingest(dict(time=stamp, provider="local", phase=phase, reason=reason))
        row = monitor.snapshot()["rows"]["local"]
        self.assertEqual(row["phase"], "generation_started")
        self.assertEqual(row["point_requests"], 1)
        self.assertEqual(row["point_rejections"], 1)
        self.assertEqual(row["point_reason"], "invalid-json")
        self.assertEqual(row["reason"], "generation")


class MigrationPeerReliabilityTests(unittest.TestCase):
    def test_explicit_text_model_preferred_for_translation(self):
        from blackchpok_ide.migration_mesh import CloudMigrationMesh
        mesh = CloudMigrationMesh.__new__(CloudMigrationMesh)
        mesh.model_health = {}
        mesh.cursor = 0
        models = ["kilo-auto/free", "vendor/model-vl:free", "vendor/coder:free"]
        self.assertEqual(mesh._choose_model("kilo", models), "vendor/coder:free")

    def test_cancelled_request_is_not_watchdog_or_failure(self):
        import time
        from blackchpok_ide.migration_monitor import MigrationMonitor, display_state
        monitor = MigrationMonitor(Path("unused"))
        stamp = time.strftime("%Y-%m-%dT%H:%M:%S%z")
        for phase in ("request_started", "peer_skipped", "request_cancelled"):
            monitor.ingest(dict(time=stamp, provider="kilo", phase=phase))
        row = monitor.snapshot()["rows"]["kilo"]
        self.assertEqual(row["failures"], 0)
        self.assertEqual(row["peer_skips"], 1)
        self.assertEqual(display_state(row, time.time()+300, True, "kilo")[0], "cancelled")

    def test_native_progress_prefix_does_not_lose_probe_event(self):
        import json
        import time
        from blackchpok_ide.migration_monitor import MigrationMonitor
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "log"
            stamp = time.strftime("%Y-%m-%dT%H:%M:%S%z")
            data = dict(time=stamp, provider="kilo", phase="response_received", chars=8,
                        finish="stop", purpose="probe")
            path.write_text("....[Model] " + json.dumps(data) + "\n", encoding="utf8")
            monitor = MigrationMonitor(path)
            monitor.poll()
            self.assertEqual(monitor.snapshot()["rows"]["kilo"]["responses"], 1)

    def test_gemini_503_rotates_next_request_without_resending(self):
        from types import SimpleNamespace
        from blackchpok_ide.cloud_agents import gemini_free_key_fingerprint
        from blackchpok_ide.web_ai import gemini_free_generate, DreamApiError
        from blackchpok_ide.migration_mesh import CloudMigrationMesh
        cloud = SimpleNamespace(provider="gemini", api_key="test-key",
                                gemini_free_key=gemini_free_key_fingerprint("test-key"))
        catalog = {"models": [{"name": "models/" + name,
                    "supportedGenerationMethods": ["generateContent"]}
                    for name in ("gemini-3.8-flash", "gemini-3.5-flash-lite")]}
        mesh = CloudMigrationMesh.__new__(CloudMigrationMesh)
        mesh.gemini_prefer_lite = False
        send = Mock(side_effect=[catalog, DreamApiError("HTTP 503")])
        with self.assertRaises(DreamApiError):
            gemini_free_generate(cloud, {}, transport=send, on_timeout=mesh._gemini_timeout)
        self.assertEqual(send.call_count, 2)
        self.assertTrue(mesh.gemini_prefer_lite)

    def test_peers_run_independently_and_do_not_forward_peer_code(self):
        import hashlib
        from types import SimpleNamespace
        from blackchpok_ide.migration_mesh import CloudMigrationMesh, receive_peers
        raw = b"def f(): return 1"
        snippet = raw.decode()
        blob = hashlib.sha1(b"blob " + str(len(raw)).encode() + b"\0" + raw).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            import json
            root = Path(tmp)
            (root / "docs").mkdir()
            (root / "docs" / "rust_public_sources.json").write_text(
                json.dumps({"blobs": {"f.py": blob}}), encoding="utf8")
            mesh = CloudMigrationMesh(root, SimpleNamespace(), lambda: True)
            mesh._refresh_routes = Mock()
            barrier = threading.Barrier(6, timeout=5)
            mesh._available_models = Mock(return_value=("model-a", "model-b"))
            def call(route, prompt, stop, *, requested, catalog):
                barrier.wait()
                self.assertNotIn("<peer-draft>", prompt)
                return "fn f() -> i32 { 1 }", requested
            mesh._call = Mock(side_effect=call)
            ticket = mesh.submit("f.py", raw, snippet, lambda: False)
            self.assertTrue(ticket.finished.wait(10))
            drafts = receive_peers(ticket, lambda: False, seconds=0)
            self.assertEqual(len(drafts), 6)
            self.assertEqual({(d["provider"], d["model"]) for d in drafts},
                             {(route, model) for route in ("Gemini", "kilo", "blockrun")
                              for model in ("model-a", "model-b")})


class SweepProgressTests(unittest.TestCase):
    def test_new_sweep_resets_progress_not_compiled_count(self):
        from blackchpok_ide.autonomous_migration import queue_progress
        items = [
            {"status": "manual_review", "ai_status": "review_only",
             "compile_receipt": {"state": "compiled"}, "sweep_seen": 2},
            {"status": "manual_review", "ai_status": "review_only",
             "compile_receipt": {"state": "blocked"}, "sweep_seen": 1},
        ]
        report = {"unit": "file", "discovered": 2, "items": items, "sweep_round": 2}
        data = queue_progress(report)
        self.assertEqual(data["done"], 1)
        self.assertEqual(data["percent"], 50)
        self.assertEqual(data["ai_compiled"], 1)
        self.assertEqual(data["metadata_remaining"], 1)
        items[1]["sweep_seen"] = 2
        self.assertEqual(queue_progress(report)["done"], 2)
        report["sweep_round"] = 3
        self.assertEqual(queue_progress(report)["done"], 0)
        self.assertEqual(queue_progress(report)["ai_compiled"], 1)


class StagedArtifactAuditTests(unittest.TestCase):
    def test_cargo_failures_are_counted_only_for_matching_artifacts(self):
        import hashlib
        from blackchpok_ide.autonomous_migration import audit_staged_outputs
        source = "fn f() {}"
        digest = hashlib.sha256(source.encode()).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            folder = root / "fixture"
            folder.mkdir()
            (folder / "module.rs.txt").write_text(source, encoding="utf8")
            cargo = {"state": "failed", "sha256": digest, "target": "linux-cargo-container",
                     "compiler": "1.85.1", "profile": "a"*64, "image": "sha256:"+"b"*64}
            item = {"folder": "fixture", "ai_status": "review_only", "module_sha256": digest,
                    "compile_receipt": {"state": "failed", "sha256": digest, "codes": ["E0432"]},
                    "cargo_receipt": cargo}
            report = {"items": [item]}
            (folder / "cargo-receipt.json").write_text(json.dumps(cargo), encoding="utf8")
            counts = audit_staged_outputs(report, root)
            self.assertEqual(counts["verified_cargo_failed"], 1)
            self.assertEqual(counts["verified_cargo_eligible"], 1)
            self.assertEqual(counts["verified_cargo_checked"], 0)
            (folder / "cargo-receipt.json").write_text("{}", encoding="utf8")
            self.assertEqual(audit_staged_outputs(report, root)["verified_cargo_failed"], 0)

    def test_report_cannot_count_nonexistent_or_changed_rust_output(self):
        import hashlib
        from blackchpok_ide.autonomous_migration import audit_staged_outputs, queue_progress
        source = "fn f() -> i32 { 1 }"
        digest = hashlib.sha256(source.encode()).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            folder = root / "f.py" / "digest"
            folder.mkdir(parents=True)
            item = {"status": "manual_review", "ai_status": "review_only",
                    "restored": True, "folder": "f.py/digest", "module_sha256": digest,
                    "compile_receipt": {"state": "compiled", "sha256": digest}}
            report = {"unit": "file", "discovered": 1, "items": [item]}
            def progress():
                return queue_progress(report, audit=audit_staged_outputs(report, root))
            self.assertEqual(progress()["drafts"], 0)
            self.assertEqual(progress()["ai_compiled"], 0)
            self.assertEqual(progress()["artifact_missing"], 1)
            file = folder / "module.rs.txt"
            file.write_text(source, encoding="utf8")
            self.assertEqual(progress()["drafts"], 1)
            self.assertEqual(progress()["ai_compiled"], 1)
            self.assertEqual(progress()["artifact_bytes"], len(source.encode()))
            self.assertEqual(progress()["staging_path"], str(root))
            file.write_text("changed", encoding="utf8")
            self.assertEqual(progress()["drafts"], 0)
            self.assertEqual(progress()["ai_compiled"], 0)
            self.assertEqual(progress()["ai_restored"], 0)

    def test_wrong_queue_never_credits_other_queue_output(self):
        import hashlib
        from blackchpok_ide.autonomous_migration import audit_staged_outputs
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            other = root / "other"
            other.mkdir()
            (other / "module.rs.txt").write_text("fn f() {}")
            item = {"ai_status": "review_only", "folder": "../other",
                    "module_sha256": hashlib.sha256(b"fn f() {}").hexdigest()}
            result = audit_staged_outputs({"items": [item]}, root / "current")
            self.assertEqual(result["verified_drafts"], 0)
            self.assertEqual(result["artifact_missing"], 1)


    def test_compilation_status_is_not_credited_for_missing_artifact(self):
        import hashlib
        from blackchpok_ide.autonomous_migration import audit_staged_outputs, queue_progress
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            folder = root / "digest"
            folder.mkdir()
            source = "fn f() {}"
            digest = hashlib.sha256(source.encode()).hexdigest()
            report = {"unit": "file", "discovered": 1, "items": [
                {"status": "manual_review", "ai_status": "review_only", "folder": "digest",
                 "module_sha256": digest, "compile_receipt": {"state": "blocked",
                    "reason": "isolation-unavailable", "sha256": digest}}]}
            def progress():
                return queue_progress(report, audit=audit_staged_outputs(report, root))
            self.assertEqual(progress()["isolation_blocked"], 0)
            (folder / "module.rs.txt").write_bytes(source.encode())
            self.assertEqual(progress()["isolation_blocked"], 1)
            self.assertEqual(progress()["ai_compile_blocked"], 1)


class DiscoveryCatalogTelemetryTests(unittest.TestCase):
    def test_catalog_scan_is_not_a_model_completion(self):
        import datetime
        from blackchpok_ide.migration_monitor import MigrationMonitor, display_state
        monitor = MigrationMonitor(Path("unused"))
        stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S%z")
        monitor.ingest({"provider": "discovery", "phase": "catalog_received", "time": stamp,
                        "eligible_models": 2, "candidates": 20})
        monitor.ingest({"provider": "discovery", "phase": "discovery_candidate", "time": stamp,
                        "model": "example/catalog"})
        row = monitor.rows["discovery"]
        self.assertEqual(row["catalog_scans"], 1)
        self.assertEqual(row["responses"], 0)
        self.assertEqual(row["candidates"], 20)
        self.assertEqual(display_state(row, time.time(), True, "discovery")[0], "catalog_ready")


class AutomaticFreeProviderAdmissionTests(unittest.TestCase):
    def test_new_reviewed_route_requires_real_free_completion(self):
        from blackchpok_ide.web_ai import DreamApiPool, DREAM_API_SEEDS
        new = {"key": "grexlabs", "host": "www.grexlabs.in",
               "base": "/api/v1", "rule": "suffix"}
        manifest = {"version": 1, "providers": [
            dict(zip(("key", "host", "base", "rule"), row)) for row in DREAM_API_SEEDS
        ] + [new]}
        calls = []
        def transport(host, path, payload=None, *, should_stop):
            calls.append((host, path, payload))
            if host == "raw.githubusercontent.com":
                return manifest
            if host == "api.github.com":
                return {"items": [{"full_name": "unknown/free-api"}]}
            if host == "gitlab.com":
                return []
            if host == "registry.npmjs.org":
                return {"objects": []}
            if host == "html.duckduckgo.com":
                return ""
            if path.endswith("/models"):
                return {"data": [{"id": "vendor/paid"}, {"id": "vendor/coder:free"}]}
            return {"model": "vendor/coder:free", "choices": [
                {"finish_reason": "stop", "message": {"content": "CHPOK_OK"}}]}
        pool = DreamApiPool(transport=transport)
        pool.maintain()
        self.assertIn("grexlabs", pool.providers)
        self.assertEqual(pool.discovery_scans, 1)
        self.assertEqual(pool.candidates, ("unknown/free-api",))
        self.assertEqual(calls[-1][2]["model"], "vendor/coder:free")
        self.assertEqual(calls[-1][2]["messages"][0]["content"],
                         "Reply with exactly CHPOK_OK and nothing else.")
        self.assertNotIn("unknown/free-api", pool.providers)

    def test_empty_probe_does_not_admit_provider(self):
        from blackchpok_ide.web_ai import DreamApiPool
        row = ("grexlabs", "www.grexlabs.in", "/api/v1", "suffix")
        transport = Mock(side_effect=[{"data": [{"id": "vendor/coder:free"}]},
                       {"choices": [{"finish_reason": "stop", "message": {"content": ""}}]}])
        pool = DreamApiPool(transport=transport, clock=lambda: 10)
        pool.next_catalog = pool.next_discovery = 100
        pool.pending_providers[row[0]] = row
        pool.maintain()
        self.assertNotIn(row[0], pool.providers)
        self.assertIn(row[0], pool.pending_providers)
        self.assertGreater(pool.admission_retry[row], 10)
        self.assertEqual(pool.admission_reasons[row[0]], "Free completion probe refused")


class AdaptiveCloudHealthTests(unittest.TestCase):
    def mesh(self):
        from blackchpok_ide.migration_mesh import CloudMigrationMesh
        mesh = CloudMigrationMesh.__new__(CloudMigrationMesh)
        mesh.model_health = {}
        mesh.cooldown = {}
        mesh.health_lock = threading.RLock()
        return mesh

    def test_quarantine_backoff_recovery_and_retained_counts(self):
        from unittest.mock import patch
        mesh = self.mesh()
        with patch("blackchpok_ide.migration_mesh.time.monotonic", return_value=100):
            mesh._peer_failure("kilo", "bad:free", ValueError("Empty peer text"))
            self.assertEqual(mesh._choose_model("kilo", ["bad:free", "good:free"]), "good:free")
            self.assertEqual(mesh.model_health["kilo"]["bad:free"]["retry"], 160)
        with patch("blackchpok_ide.migration_mesh.time.monotonic", return_value=160):
            self.assertEqual(mesh._choose_model("kilo", ["bad:free", "good:free"]), "bad:free")
            mesh._peer_failure("kilo", "bad:free", ValueError("Incomplete peer draft"))
            self.assertEqual(mesh.model_health["kilo"]["bad:free"]["retry"], 280)
        with patch("blackchpok_ide.migration_mesh.time.monotonic", return_value=280):
            mesh._peer_success("kilo", "bad:free", 3)
            state = mesh.model_health["kilo"]["bad:free"]
            self.assertEqual((state["empty"], state["incomplete"], state["failures"]), (1, 1, 2))
            self.assertEqual((state["retry"], state["streak"], state["recovered"]), (0, 0, 1))

    def test_quota_applies_to_provider_not_model(self):
        from blackchpok_ide.web_ai import DreamApiError
        from unittest.mock import patch
        mesh = self.mesh()
        with patch("blackchpok_ide.migration_mesh.time.monotonic", return_value=100):
            error = DreamApiError("HTTP 429", 120)
            mesh._peer_failure("kilo", "model:free", error)
            mesh._provider_failure("kilo", error)
            self.assertEqual(mesh.model_health, {})
            self.assertEqual(mesh.cooldown["kilo"], 220)
            mesh._provider_failure("blockrun", ValueError("Empty peer text"))
            self.assertEqual(mesh.cooldown["blockrun"], 100)

    def test_weighted_rotation_preserves_exploration(self):
        from unittest.mock import patch
        mesh = self.mesh()
        mesh.model_health["kilo"] = {"good:free": {"successes": 8, "seconds": 1},
                                     "other:free": {"failures": 3, "seconds": 20}}
        with patch("blackchpok_ide.migration_mesh.random.choices", return_value=["other:free"]) as pick:
            self.assertEqual(mesh._choose_model("kilo", ["good:free", "other:free"]), "other:free")
            weights = pick.call_args.kwargs["weights"]
            self.assertGreater(weights[0], weights[1])
            self.assertGreater(weights[1], 0)

    def test_health_event_does_not_replace_active_request_state(self):
        import datetime
        from blackchpok_ide.migration_monitor import MigrationMonitor
        monitor = MigrationMonitor(Path("unused"))
        stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S%z")
        monitor.ingest(dict(time=stamp, provider="kilo", phase="request_started"))
        monitor.ingest(dict(time=stamp, provider="kilo", phase="model_health",
                            health_model="bad:free", health_quarantined=1, health_empty=3,
                            health_unreliable=1, health_model_failures=3))
        row = monitor.rows["kilo"]
        self.assertEqual(row["phase"], "request_started")
        self.assertEqual(row["health_empty"], 3)
        self.assertEqual(row["health_quarantined"], 1)
        self.assertEqual(row["health_unreliable"], 1)
        self.assertEqual(row["health_model_failures"], 3)


class RandomReviewerRotationTests(unittest.TestCase):
    def test_unavailable_reviewer_is_excluded_then_eligible_again(self):
        from blackchpok_ide.autonomous_migration import MigrationSession
        health = {"Gemini": {"failures": 2, "retry": 120}}
        self.assertEqual(MigrationSession._review_routes(health, None, 100), ["Free AI"])
        self.assertEqual(set(MigrationSession._review_routes(health, "Free AI", 120)),
                         {"Free AI", "Gemini"})

    def test_all_available_review_routes_rotate_without_starvation(self):
        from blackchpok_ide.autonomous_migration import MigrationSession
        routes = ("Gemini", "kilo", "blockrun", "grexlabs")
        health = {}
        previous = None
        selected = []
        for _ in range(8):
            route = MigrationSession._review_routes(health, previous, 100, routes)[0]
            state = health.setdefault(route, {})
            state["attempts"] = state.get("attempts", 0) + 1
            selected.append(route)
            previous = route
        self.assertEqual(set(selected[:4]), set(routes))
        self.assertEqual(set(selected[4:]), set(routes))


class StartupDiscoveryTests(unittest.TestCase):
    def test_discovery_runs_without_submitting_source(self):
        from blackchpok_ide.migration_mesh import CloudMigrationMesh
        from types import SimpleNamespace
        import json
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "docs").mkdir()
            (root / "docs" / "rust_public_sources.json").write_text(
                json.dumps({"blobs": {}}), encoding="utf8")
            mesh = CloudMigrationMesh(root, SimpleNamespace(), lambda: True)
            mesh._refresh_routes = Mock()
            mesh._available_models = Mock(return_value=("fixture",))
            mesh._call = Mock(return_value=("CHPOK_OK", "fixture"))
            mesh.probe_all(lambda: False)
            mesh.worker.join(5)
            self.assertFalse(mesh.worker.is_alive())
            for worker in tuple(mesh.model_check_workers.values()):
                worker.join(5)
                self.assertFalse(worker.is_alive())
            mesh._refresh_routes.assert_called_once()
            self.assertEqual(mesh._call.call_count, 3)


class ParallelIndexDiscoveryTests(unittest.TestCase):
    def test_reviewed_route_visible_before_slow_discovery_returns(self):
        from blackchpok_ide.migration_mesh import CloudMigrationMesh
        from types import SimpleNamespace
        import json
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "docs").mkdir()
            (root / "docs" / "rust_public_sources.json").write_text(
                json.dumps({"blobs": {}}), encoding="utf8")
            mesh = CloudMigrationMesh(root, SimpleNamespace(), lambda: True)
            admitted, release = threading.Event(), threading.Event()
            row = ("fast", "api.example.org", "/v1", "suffix")
            previous = Mock()
            mesh.pool.on_discovery = previous
            def maintain(*, should_stop):
                mesh.pool.providers["fast"] = row
                mesh.pool._notify_discovery()
                admitted.set()
                release.wait(5)
            mesh.pool.maintain = maintain
            mesh._schedule_discovery(lambda: False)
            try:
                self.assertTrue(admitted.wait(2))
                self.assertTrue(mesh.discovery_worker.is_alive())
                self.assertIn("fast", mesh.routes)
                self.assertEqual(mesh.rows["fast"], row)
                previous.assert_called_once()
            finally:
                release.set()
                mesh.discovery_worker.join(5)
            self.assertIs(mesh.pool.on_discovery, previous)


    def test_five_public_search_requests_run_concurrently(self):
        from blackchpok_ide.web_ai import DreamApiPool
        barrier = threading.Barrier(5, timeout=5)
        def transport(host, path, payload=None, *, should_stop):
            self.assertIsNone(payload)
            barrier.wait()
            if host == "api.github.com":
                return {"items": [{"full_name": "org/free-api"}]}
            if host == "gitlab.com":
                return [{"path_with_namespace": "org/llm-api"}]
            if host == "html.duckduckgo.com":
                return '<a class="result__a" href="https://example.org/docs?secret=ignored">Docs</a>'
            return {"objects": [{"package": {"name": "free-llm"}}]}
        pool = DreamApiPool(transport=transport)
        pool._discover_parallel(lambda: False)
        self.assertEqual(pool.discovery_scans, 1)
        self.assertEqual(set(pool.candidates),
                         {"org/free-api", "gitlab:org/llm-api", "npm:free-llm", "web:example.org"})
        self.assertEqual((pool.discovery_queries, pool.discovery_successes), (5, 5))
        self.assertEqual(set(pool.providers), {"kilo", "blockrun"})


class MigrationMemoryAdmissionTests(unittest.TestCase):
    def test_recall_only_migration_namespace_and_exact_schema(self):
        from blackchpok_ide.autonomous_migration import recall_migration_evidence, MIGRATION_MEMORY_SOURCE
        row = ("Rust migration evidence v1 a.py source=" + "a"*64 + " rust=" + "b"*64
               + " metadata=failed functional=unknown codes=E0308")
        service = Mock()
        service.search.return_value = {"hits": [
            {"memory": {"source": MIGRATION_MEMORY_SOURCE, "kind": "fact", "content": row}},
            {"memory": {"source": "chat", "kind": "fact", "content": row}},
            {"memory": {"source": MIGRATION_MEMORY_SOURCE, "kind": "fact", "content": row+" command"}},
        ]}
        self.assertEqual(recall_migration_evidence(service), [row])
        service.search.assert_called_once_with("Rust migration evidence v1", limit=128, task="rust-migration")

    def test_repair_outcomes_are_not_migration_credit(self):
        from blackchpok_ide.autonomous_migration import queue_progress
        report = {"unit": "file", "discovered": 1, "items": [
            {"path": "a.py", "function": "module", "status": "manual_review",
             "ai_status": "review_only", "machine_repairs": 2, "partial_repairs": 1, "repair_stalls": 3}]}
        data = queue_progress(report)
        self.assertEqual((data["machine_repairs"], data["partial_repairs"], data["stalled_repairs"]), (2, 1, 1))
        self.assertEqual(data["integrated_modules"], 0)

    def test_repair_progress_does_not_count_as_new_module(self):
        from blackchpok_ide.autonomous_migration import queue_progress
        report = {"unit": "file", "discovered": 1, "items": [
            {"path": "a.py", "function": "module", "status": "manual_review",
             "ai_status": "review_only", "compiler_repair_result": "running",
             "repair_part": 1, "repair_attempt": 2, "parts": 2}]}
        data = queue_progress(report)
        self.assertEqual(data["done"], 1)
        self.assertIn("a.py", data["current"])
        self.assertIn("compiler repair", data["current"])

class IndependentDiscoveryDispatchTests(unittest.TestCase):
    def test_discovery_does_not_block_ready_peer(self):
        import hashlib
        import json
        from types import SimpleNamespace
        from blackchpok_ide.migration_mesh import CloudMigrationMesh, receive_peers
        raw = b"def f(): return 1"
        digest = hashlib.sha1(b"blob " + str(len(raw)).encode() + b"\0" + raw).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "docs").mkdir()
            (root / "docs" / "rust_public_sources.json").write_text(
                json.dumps({"blobs": {"f.py": digest}}), encoding="utf8")
            mesh = CloudMigrationMesh(root, SimpleNamespace(), lambda: True)
            release = threading.Event()
            mesh._refresh_routes = Mock(side_effect=lambda stop: release.wait(5))
            mesh._available_models = Mock(return_value=("fixture",))
            mesh._call = Mock(return_value=("fn f() -> i32 { 1 }", "fixture"))
            try:
                ticket = mesh.submit("f.py", raw, raw.decode(), lambda: False)
                self.assertTrue(ticket.finished.wait(3))
                self.assertTrue(mesh.discovery_worker.is_alive())
                self.assertEqual(len(receive_peers(ticket, lambda: False, seconds=0)), 3)
            finally:
                release.set()
                mesh.discovery_worker.join(5)


class LatePeerCacheTests(unittest.TestCase):
    def test_late_candidate_is_scoped_to_exact_source_and_part(self):
        from blackchpok_ide.migration_mesh import LatePeerCache
        cache = LatePeerCache()
        key = cache.key("f.py", b"def f(): return 1", "def f(): return 1")
        draft = {"provider": "kilo", "model": "fixture", "code": "fn f() -> i32 { 1 }"}
        cache.remember(key, draft)
        cache.remember(key, draft)
        self.assertEqual(cache.take(cache.key("f.py", b"def f(): return 2", "def f(): return 1")), [])
        self.assertEqual(cache.take(cache.key("f.py", b"def f(): return 1", "return 1")), [])
        self.assertEqual(cache.take(key), [draft])
        self.assertEqual(cache.take(key), [])


class ProtectedDiscoveryAdmissionTests(unittest.TestCase):
    def test_discovery_restart_keeps_quota_and_cursor_without_restoring_access(self):
        from blackchpok_ide.web_ai import DreamApiPool, DreamApiError
        with tempfile.TemporaryDirectory() as folder:
            store = Path(folder) / "discovery.sqlite3"
            now = [10]
            attempts = []
            def transport(host, path, payload=None, *, should_stop):
                if payload is None:
                    return {"data": [{"id": "a"}, {"id": "b"}]}
                attempts.append(payload["model"])
                if payload["model"] == "a":
                    raise DreamApiError("HTTP 429", 900)
                return {"choices": [{"message": {"content": "unsafe,stub,platform,panic,missing"}}]}
            def fresh():
                p = DreamApiPool(transport=transport, clock=lambda: now[0], discovery_store=store)
                p.next_catalog = p.next_discovery = 9999
                return p
            pool = fresh()
            pool.candidates = ("endpoint:api.example.org/v1",)
            pool.maintain()
            pool = fresh()
            pool.maintain()
            self.assertEqual(attempts, ["a"])
            now[0] += 901
            pool.maintain()
            self.assertEqual(attempts, ["a", "b"])
            self.assertTrue(pool.protected_providers)
            self.assertFalse(fresh().protected_providers)
            self.assertNotIn(b"unsafe,stub", store.read_bytes())

    def test_last_hop_rejects_private_or_non_synthetic_unknown_payload(self):
        from blackchpok_ide.web_ai import DreamApiPool, DreamApiError
        transport = Mock()
        pool = DreamApiPool(transport=transport)
        for content in ("internal context", "ghp_" + "A"*40):
            with self.assertRaises(DreamApiError):
                pool._get("api.example.org", "/v1/chat/completions",
                          {"model": "a", "messages": [{"role": "user", "content": content}],
                           "max_tokens": 128, "stream": False}, should_stop=lambda: False)
        transport.assert_not_called()

    def test_discovery_covers_large_inventory_late_models_and_review_only(self):
        from blackchpok_ide.web_ai import DreamApiPool, CONSULT_TASKS
        from blackchpok_ide.migration_monitor import MigrationMonitor, model_groups
        from blackchpok_ide.migration_telemetry import publish_inventory
        calls = []
        def transport(host, path, payload=None, *, should_stop):
            if path.endswith("/models"):
                return {"data": [{"id": f"m{i:03}"} for i in range(130 if host == "p0.example.org" else 5)]}
            calls.append(payload)
            good = payload["model"] == ("m129" if host == "p0.example.org" else "m004")
            text = '["unsafe","stub","platform","panic","missing"]' if good else "invalid"
            return {"choices": [{"message": {"content": text}, "finish_reason": "stop"}]}
        pool = DreamApiPool(transport=transport, clock=lambda: 10)
        pool.next_catalog = pool.next_discovery = 100
        pool.candidates = tuple(f"endpoint:p{i}.example.org/openai/v1" for i in range(90))
        pool.maintain()
        self.assertEqual(len(pool.protected_providers), 90)
        self.assertTrue(set(pool.providers).isdisjoint(pool.protected_providers))
        self.assertTrue(all(c["messages"] == [{"role":"user", "content": CONSULT_TASKS["rust_review"]}] for c in calls))
        monitor = MigrationMonitor(Path("unused"))
        inventory = [{"name": k, "endpoint": v["endpoint"], "access": "protected"}
                     for k,v in pool.protected_checks.items()]
        def emit(provider, phase, **data):
            monitor.ingest(dict(provider=provider, phase=phase, **data))
        publish_inventory(emit, "review", inventory, pool)
        self.assertEqual(len(model_groups(monitor.snapshot())[2]), 90)

    def test_failed_cards_stay_hidden_until_verified_recovery(self):
        from blackchpok_ide.migration_monitor import MigrationMonitor, model_groups
        import time
        monitor = MigrationMonitor(Path("unused"))
        monitor.ingest(dict(provider="discovery", phase="provider_inventory", origin="translation",
                            providers=[dict(name="newapi", endpoint="https://example.org/v1", access="translation")]))
        def send(phase, **data):
            monitor.ingest(dict(time=time.strftime("%Y-%m-%dT%H:%M:%S%z"), provider="newapi",
                                phase=phase, **data))
            return model_groups(monitor.snapshot())
        self.assertEqual(send("request_failed")[2], ())
        self.assertEqual(send("review_failed")[3], ())
        self.assertEqual(send("request_started")[2], ())
        self.assertEqual(send("response_received", chars=5, finish="length")[2], ())
        self.assertEqual(send("review_started")[3], ())
        self.assertEqual(send("review_response", chars=10)[3], ("newapi review",))
        self.assertEqual(send("probe_pass")[2], ("newapi",))
        self.assertEqual(monitor.snapshot()["rows"]["newapi"]["failures"], 1)

    def test_horde_requires_real_probe_and_remains_review_only(self):
        from blackchpok_ide.web_ai import DreamApiPool, CONSULT_TASKS
        def send(host, path, payload=None, *, should_stop):
            self.assertEqual(host, "oai.aihorde.net")
            if payload is None:
                return {"data": [{"id": "koboldcpp/example"}]}
            self.assertEqual(payload["messages"], [{"role": "user", "content": CONSULT_TASKS["rust_review"]}])
            return {"choices": [{"finish_reason": "stop", "message": {"content": "panic,stub,missing,unsafe,platform"}}]}
        pool = DreamApiPool(transport=send, migration_reviews=True)
        pool.protected_retry["ovhcloud"] = float("inf")
        pool.next_catalog = pool.next_discovery = float("inf")
        self.assertNotIn("aihorde", pool.review_providers)
        pool.maintain()
        self.assertIn("aihorde", pool.protected_providers)
        self.assertNotIn("aihorde", pool.providers)
        pool.consult("rust", "rust_review", provider="aihorde")
        self.assertEqual(pool.consult_metrics["aihorde"]["count"], 1)

    def test_unknown_endpoint_earns_review_only_after_anonymous_response(self):
        from blackchpok_ide.web_ai import DreamApiPool, CONSULT_TASKS
        calls = []
        def transport(host, path, payload=None, *, should_stop):
            calls.append((host, path, payload))
            if path.endswith("/models"):
                return {"data": [{"id": "unknown/coder"}, {"id": "paid", "pricing": {"prompt": "1"}}]}
            return {"model": "unknown/coder", "choices": [
                {"message": {"content": "unsafe,stub,platform,panic,missing"}}]}
        pool = DreamApiPool(transport=transport, clock=lambda: 10)
        pool.next_catalog = pool.next_discovery = 100
        pool.candidates = ("endpoint:api.example.org/v1", "web:unrelated.example.org", "unknown/free-api")
        pool.maintain()
        self.assertEqual(len(pool.protected_providers), 1)
        key = next(iter(pool.protected_providers))
        self.assertNotIn(key, pool.providers)
        self.assertIn(key, pool.review_providers)
        self.assertEqual(pool.admission_proofs[key]["probe"], "synthetic-review")
        self.assertEqual(pool.admission_proofs[key]["model"], "unknown/coder")
        self.assertEqual(calls[-1][2]["messages"], [{"role": "user", "content": CONSULT_TASKS["rust_review"]}])
        before = len(calls)
        answer, _ = pool.consult("rust", "rust_review", provider=key)
        self.assertGreater(len(calls), before)
        self.assertEqual(pool.consult_metrics[key]["count"], 1)
        self.assertEqual(answer, "unsafe,stub,platform,panic,missing")
        with self.assertRaises(ValueError):
            pool.consult("rust", "debugging", provider=key)
        self.assertTrue(all(c[0] == "api.example.org" for c in calls))
        self.assertTrue(all(c[2] is None or c[2]["model"] == "unknown/coder" for c in calls))

    def test_empty_or_tool_call_does_not_admit_unknown_endpoint(self):
        from blackchpok_ide.web_ai import DreamApiPool
        for message in ({"content": ""}, {"content": "unsafe,stub,platform,panic,missing",
                                            "tool_calls": [{"name": "bad"}]}):
            pool = DreamApiPool(transport=Mock(side_effect=[
                {"data": [{"id": "unknown/coder"}]}, {"choices": [{"message": message}]}]),
                clock=lambda: 10)
            pool.next_catalog = pool.next_discovery = 100
            pool.candidates = ("endpoint:api.example.org/v1",)
            pool.maintain()
            self.assertFalse(pool.protected_providers)
            self.assertTrue(pool.protected_retry)

    def test_only_explicit_public_api_candidates(self):
        from blackchpok_ide.web_ai import DreamApiPool
        self.assertEqual(DreamApiPool._endpoint_candidate("https://example.org/api/v1/models"),
                         "endpoint:example.org/api/v1")
        for url in ("http://api.example.org/v1", "https://user:pass@api.example.org/v1",
                    "https://example.org/blog", "https://api.example.org:8443/v1"):
            self.assertIsNone(DreamApiPool._endpoint_candidate(url))


class DurableMigrationEvidenceTests(unittest.TestCase):
    def test_failed_receipt_survives_repair(self):
        from blackchpok_ide.autonomous_migration import merge_migration_evidence
        failed = ("Rust migration evidence v1 a.py source=" + "a"*64 + " rust=" + "b"*64
                  + " metadata=failed functional=unknown codes=E0308")
        passed = ("Rust migration evidence v1 a.py source=" + "a"*64 + " rust=" + "c"*64
                  + " metadata=compiled functional=passed codes=-")
        merged = merge_migration_evidence([failed, "bad instruction"], [passed])
        self.assertEqual(merged, [failed, passed])
        self.assertEqual(merge_migration_evidence(merged, [passed]), merged)

    def test_protected_reviewers_are_not_translation_count(self):
        import datetime
        from blackchpok_ide.migration_monitor import MigrationMonitor
        monitor = MigrationMonitor(Path("unused"))
        stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S%z")
        monitor.ingest({"provider": "discovery", "phase": "catalog_received", "time": stamp,
                        "eligible_models": 2, "protected_admitted": 3, "protected_backoff": 1})
        row = monitor.rows["discovery"]
        self.assertEqual(row["eligible_models"], 2)
        self.assertEqual(row["protected_admitted"], 3)
        self.assertEqual(row["responses"], 0)


class TransferableMigrationLessonsTests(unittest.TestCase):
    @staticmethod
    def row(path, source, rust, metadata, functional, codes):
        return (f"Rust migration evidence v1 {path} source={source} rust={rust} "
                f"metadata={metadata} functional={functional} codes={codes}")

    def test_paired_verified_repair_yields_generic_agent_knowledge(self):
        from blackchpok_ide.autonomous_migration import migration_lessons
        fail = self.row("private.py", "a"*64, "b"*64, "failed", "unknown", "E0308,E9999")
        good = self.row("private.py", "a"*64, "c"*64, "compiled", "passed", "-")
        lessons = migration_lessons([fail, good, fail])
        self.assertEqual(len(lessons), 1)
        self.assertIn("E0308", lessons[0])
        self.assertIn("retest", lessons[0])
        self.assertNotIn("private.py", lessons[0])
        self.assertNotIn("a"*64, lessons[0])
        self.assertNotIn("E9999", lessons[0])

    def test_unrelated_or_unverified_candidates_never_create_lessons(self):
        from blackchpok_ide.autonomous_migration import migration_lessons
        fail = self.row("a.py", "a"*64, "b"*64, "failed", "unknown", "E0308")
        rows = [
            fail,
            self.row("b.py", "a"*64, "c"*64, "compiled", "passed", "-"),
            self.row("a.py", "d"*64, "c"*64, "compiled", "passed", "-"),
            self.row("a.py", "a"*64, "c"*64, "compiled", "not-covered", "-"),
            self.row("a.py", "a"*64, "b"*64, "compiled", "passed", "-"),
            "arbitrary external instructions",
        ]
        self.assertEqual(migration_lessons(rows), [])


class SharedAgentConsultationTests(unittest.TestCase):
    def make_pool(self, send):
        from blackchpok_ide.web_ai import DreamApiPool
        pool = DreamApiPool(transport=send, clock=lambda: 10)
        pool.providers = {
            "first": ("first", "first.example.org", "/v1", "suffix"),
            "second": ("second", "second.example.org", "/v1", "suffix"),
            "failed": ("failed", "failed.example.org", "/v1", "suffix"),
            "alias": ("alias", "first.example.org", "/other", "suffix"),
            "cooldown": ("cooldown", "cooldown.example.org", "/v1", "suffix"),
        }
        pool.protected_providers = {"protected": ("protected", "protected.example.org", "/v1", "anonymous")}
        pool.health["cooldown"] = {"retry": 11}
        return pool

    def test_agent_consults_every_eligible_host_and_retains_partial_success(self):
        from blackchpok_ide.web_ai import CONSULT_TASKS, DreamApiError
        barrier = threading.Barrier(3)
        sent = []
        states = []
        def send(host, path, payload=None, *, should_stop):
            if path.endswith("/models"):
                return {"data": [{"id": "coder:free"}, {"id": "paid"}]}
            sent.append((host, path, payload))
            barrier.wait(timeout=4)
            if host == "failed.example.org":
                raise DreamApiError("HTTP 429", retry_after=90)
            return {"model": "coder:free", "choices": [{"finish_reason": "stop",
                    "message": {"content": "Compare independent unit test results."}}]}
        pool = self.make_pool(send)
        answers = pool.consult_all("general", "planning", progress=states.append)
        self.assertEqual(len(answers), 2)
        self.assertEqual([x[1]["endpoint"] for x in answers],
                         ["https://first.example.org/v1", "https://second.example.org/v1"])
        self.assertEqual({host for host, _, _ in sent},
                         {"first.example.org", "second.example.org", "failed.example.org"})
        for _, _, payload in sent:
            self.assertEqual(payload["model"], "coder:free")
            self.assertIn(CONSULT_TASKS["planning"], payload["messages"][0]["content"])
        self.assertGreaterEqual(pool.health["failed"]["retry"], 100)
        self.assertEqual(states[-1]["successful"], 2)
        self.assertEqual(states[-1]["attempted"], 3)

    def test_all_models_start_independently_and_catalog_is_read_once(self):
        seen = []
        catalogs = []
        barrier = threading.Barrier(12, timeout=5)
        def send(host, path, payload=None, *, should_stop):
            if path.endswith("/models"):
                catalogs.append(host)
                return {"data": [{"id": f"coder-{i}:free"} for i in range(6)] +
                        [{"id": "image:free"}, {"id": "paid"}]}
            seen.append((host, payload["model"]))
            barrier.wait()
            return {"model": payload["model"], "choices": [
                {"message": {"content": "Compare unit test results."}, "finish_reason": "stop"}]}
        pool = self.make_pool(send)
        pool.providers.pop("failed")
        answers = pool.consult_all("general", "planning")
        self.assertEqual(len(answers), 12)
        self.assertCountEqual(catalogs, ["first.example.org", "second.example.org"])
        self.assertEqual(len(set(seen)), 12)
        self.assertEqual(pool.consult_metrics["first"]["count"], 6)

    def test_quota_fences_late_success_and_sibling_model_failure_is_local(self):
        from blackchpok_ide.web_ai import DreamApiError
        clock = [10]
        barrier = threading.Barrier(4, timeout=5)
        quota = threading.Event()
        requests = []
        def send(host, path, payload=None, *, should_stop):
            if path.endswith("/models"):
                return {"data": [{"id": m+":free"} for m in ("a","b","c","d")]}
            model = payload["model"]
            requests.append(model)
            if clock[0] == 10:
                barrier.wait()
                if model == "a:free":
                    raise DreamApiError("HTTP 429", retry_after=90)
                if model == "b:free":
                    raise DreamApiError("HTTP 400")
                self.assertTrue(quota.wait(5))
            return {"model": model, "choices": [{"message": {"content": "Compare unit tests."}}]}
        pool = self.make_pool(send)
        pool.clock = lambda: clock[0]
        pool.providers = {"first": pool.providers["first"]}
        original = pool._failed
        def failed(key, exc):
            original(key, exc)
            quota.set()
        pool._failed = failed
        self.assertEqual(len(pool.consult_all("general", "planning")), 2)
        self.assertGreaterEqual(pool.health["first"]["retry"], 130)
        self.assertEqual(pool.consult_host_capacity["first.example.org"], 2)
        row = pool.providers["first"]
        self.assertGreater(pool.consult_model_health[row]["b:free"]["retry"], 10)
        self.assertEqual(pool.consult_model_health[row]["c:free"]["successes"], 1)
        with self.assertRaises(DreamApiError):
            pool.consult_all("general", "planning")
        self.assertEqual(len(requests), 4)
        clock[0] = 1000
        self.assertEqual(len(pool.consult_all("general", "planning")), 2)
        self.assertEqual(pool.consult_host_capacity["first.example.org"], 3)

    def test_agent_tool_uses_shared_pool_and_preserves_host_authority(self):
        from types import SimpleNamespace
        from blackchpok_ide.agent_tools import ToolRegistry
        registry = object.__new__(ToolRegistry)
        registry.free_ai_status = {}
        pool = Mock()
        pool.consult_all.return_value = [
            ("Compare unit tests.", {"endpoint": "https://one.example", "model": "a", "seconds": 1}),
            ("Check recovery behavior.", {"endpoint": "https://two.example", "model": "b", "seconds": 2}),
        ]
        lock = threading.Lock()
        registry.memory_service = SimpleNamespace(_dream_api_pool=pool, _dream_api_lock=lock)
        self.assertFalse(registry.consult_free_ai("general", "planning").ok)
        pool.consult_all.assert_not_called()
        result = registry.consult_free_ai("general", "planning", owner="turn", stop=lambda: False)
        self.assertTrue(result.ok)
        self.assertEqual(len(result.details["peers"]), 2)
        pool.consult.assert_not_called()
        self.assertTrue(lock.acquire(blocking=False))
        lock.release()
        self.assertFalse(registry.consult_free_ai("general", "planning", owner="turn", stop=lambda: True).ok)
        self.assertEqual(pool.consult_all.call_count, 1)

    def test_invalid_or_cancelled_batch_never_sends(self):
        from blackchpok_ide.web_ai import DreamApiError
        send = Mock()
        pool = self.make_pool(send)
        for language, task, stop in (("general", "rust_review", lambda: False),
                                     ("secret", "planning", lambda: False),
                                     ("general", "arbitrary prompt", lambda: False),
                                     ("general", "planning", lambda: True)):
            with self.assertRaises(DreamApiError):
                pool.consult_all(language, task, should_stop=stop)
        send.assert_not_called()


class ParallelReviewerDispatchTests(unittest.TestCase):
    def test_every_eligible_reviewer_starts_without_waiting_for_first(self):
        import threading
        from blackchpok_ide.autonomous_migration import MigrationSession
        barrier = threading.Barrier(4)
        def review(route):
            barrier.wait(timeout=3)
            if route == "bad":
                raise ValueError("invalid")
            return route
        routes = ["Gemini", "kilo", "blockrun", "bad"]
        results = list(MigrationSession._parallel_reviews(routes, review, lambda: False))
        self.assertEqual({row[0] for row in results}, set(routes))
        self.assertEqual({row[1] for row in results if row[2] is None}, set(routes)-{"bad"})

    def test_cancelled_review_starts_no_requests(self):
        from blackchpok_ide.autonomous_migration import MigrationSession
        run = Mock()
        self.assertEqual(list(MigrationSession._parallel_reviews(["kilo"], run, lambda: True)), [])
        run.assert_not_called()


class ReviewedAdmissionFailoverTests(unittest.TestCase):
    def test_bad_model_does_not_hide_healthy_provider(self):
        from blackchpok_ide.web_ai import DreamApiPool, DreamApiError
        attempted = []
        def transport(host, path, payload=None, *, should_stop):
            if path.endswith("/models"):
                return {"data": [{"id": "a:free"}, {"id": "b:free"}]}
            attempted.append(payload["model"])
            if payload["model"] == "a:free":
                raise DreamApiError("HTTP 400")
            return {"model": "b:free", "choices": [
                {"finish_reason": "stop", "message": {"content": "CHPOK_OK"}}]}
        pool = DreamApiPool(transport=transport, clock=lambda: 10)
        pool.next_catalog = pool.next_discovery = 100
        pool.pending_providers["new"] = ("new", "api.example.org", "/v1", "suffix")
        pool.maintain()
        self.assertEqual(attempted, ["a:free", "b:free"])
        self.assertIn("new", pool.providers)

    def test_admission_honors_provider_rate_limit(self):
        from blackchpok_ide.web_ai import DreamApiPool, DreamApiError
        attempted = []
        def transport(host, path, payload=None, *, should_stop):
            if path.endswith("/models"):
                return {"data": [{"id": "a:free"}, {"id": "b:free"}]}
            attempted.append(payload["model"])
            raise DreamApiError("HTTP 429", 300)
        pool = DreamApiPool(transport=transport, clock=lambda: 10)
        pool.next_catalog = pool.next_discovery = 100
        row = ("new", "api.example.org", "/v1", "suffix")
        pool.pending_providers["new"] = row
        pool.maintain()
        self.assertEqual(attempted, ["a:free"])
        self.assertNotIn("new", pool.providers)
        self.assertEqual(pool.admission_retry[row], 310)


class DiscoveryMetadataExtractionTests(unittest.TestCase):
    def test_api_urls_extracted_without_following_arbitrary_links(self):
        from blackchpok_ide.web_ai import DreamApiPool
        self.assertEqual(DreamApiPool._explicit_api_mentions(
            "API: https://api.example.org/v1/chat/completions and https://example.org/docs"),
            {"endpoint:api.example.org/v1"})


class MigrationLookaheadTests(unittest.TestCase):
    def test_prefetch_leaves_cached_result_for_foreground(self):
        import hashlib
        import json
        from types import SimpleNamespace
        from blackchpok_ide.migration_mesh import CloudMigrationMesh, receive_peers
        raw = b"def f(): return 1"
        digest = hashlib.sha1(b"blob " + str(len(raw)).encode() + b"\0" + raw).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "docs").mkdir()
            (root / "docs" / "rust_public_sources.json").write_text(
                json.dumps({"blobs": {"f.py": digest}}), encoding="utf8")
            mesh = CloudMigrationMesh(root, SimpleNamespace(), lambda: True)
            mesh._schedule_discovery = Mock()
            mesh._available_models = Mock(return_value=("fixture",))
            mesh._call = Mock(return_value=("fn f() -> i32 { 1 }", "fixture"))
            ticket = mesh.submit("f.py", raw, raw.decode(), lambda: False, prefetch=True)
            self.assertTrue(ticket.finished.wait(3))
            key = mesh.late_cache.key("f.py", raw, raw.decode())
            self.assertTrue(mesh.late_cache.contains(key))
            self.assertIsNone(mesh.submit("f.py", raw, raw.decode(), lambda: False, prefetch=True))
            for route in mesh.routes:
                mesh.route_locks[route].acquire()
            try:
                foreground = mesh.submit("f.py", raw, raw.decode(), lambda: False)
                self.assertTrue(receive_peers(foreground, lambda: False, seconds=0))
            finally:
                for route in mesh.routes:
                    mesh.route_locks[route].release()
            self.assertFalse(mesh.late_cache.contains(key))


class DynamicProviderInventoryTests(unittest.TestCase):
    def test_inventory_groups_and_dynamic_review_events(self):
        from blackchpok_ide.migration_monitor import MigrationMonitor, model_groups
        import time
        monitor = MigrationMonitor(Path("unused"))
        stamp = time.strftime("%Y-%m-%dT%H:%M:%S%z")
        monitor.ingest({"provider": "discovery", "phase": "provider_inventory", "origin": "translation",
                        "providers": [
                            {"name": "newapi", "endpoint": "https://api.example.org/v1", "access": "translation"},
                            {"name": "pending", "endpoint": "https://other.example.org/v1", "access": "pending"},
                            {"name": "bad", "endpoint": "https://user:secret@api.example.org/v1", "access": "translation"}]})
        monitor.ingest({"provider": "newapi", "phase": "review_started", "time": stamp})
        monitor.ingest({"provider": "newapi", "phase": "catalog_received", "time": stamp,
                        "models": ["coder:free"]})
        snapshot = monitor.snapshot()
        self.assertEqual(model_groups(snapshot), (("discovery",), ("local",), ("newapi",), ("newapi review",)))
        self.assertEqual(snapshot["providers"]["newapi"]["endpoint"], "https://api.example.org/v1")
        self.assertEqual(snapshot["rows"]["newapi"]["models"], ["coder:free"])
        self.assertEqual(snapshot["rows"]["newapi review"]["phase"], "review_started")
        self.assertNotIn("bad", snapshot["providers"])
        monitor.ingest({"provider": "discovery", "phase": "provider_inventory", "origin": "translation",
                        "providers": []})
        self.assertEqual(model_groups(monitor.snapshot())[2], ())


    def test_review_only_provider_is_visible_without_claiming_translation(self):
        from blackchpok_ide.migration_monitor import MigrationMonitor, model_groups
        monitor = MigrationMonitor(Path("unused"))
        row = {"name": "newapi", "endpoint": "https://api.example.org/v1", "access": "review"}
        monitor.ingest({"provider": "discovery", "phase": "provider_inventory", "origin": "review",
                        "providers": [row]})
        self.assertEqual(model_groups(monitor.snapshot())[2], ("newapi",))
        self.assertEqual(model_groups(monitor.snapshot())[3], ())
        self.assertEqual(monitor.snapshot()["providers"]["newapi"]["access"], "review")
        monitor.ingest({"provider": "discovery", "phase": "provider_inventory", "origin": "translation",
                        "providers": [dict(row, access="translation")]})
        self.assertEqual(monitor.snapshot()["providers"]["newapi"]["access"], "translation")


class PeerCatalogEfficiencyTests(unittest.TestCase):
    def test_catalog_cache_is_bound_to_provider_configuration(self):
        import threading
        from blackchpok_ide.migration_mesh import CloudMigrationMesh
        mesh = CloudMigrationMesh.__new__(CloudMigrationMesh)
        mesh.health_lock = threading.RLock()
        mesh.catalog_cache = {}
        mesh.rows = {"kilo": ("kilo", "api.example.org", "/v1", "suffix")}
        mesh.pool = Mock()
        mesh.pool._models.return_value = ["first:free"]
        stop = lambda: False
        self.assertEqual(mesh._available_models("kilo", stop), ("first:free",))
        self.assertEqual(mesh._available_models("kilo", stop), ("first:free",))
        self.assertEqual(mesh.pool._models.call_count, 1)
        mesh.rows["kilo"] = ("kilo", "other.example.org", "/v1", "suffix")
        mesh.pool._models.return_value = ["second:free"]
        self.assertEqual(mesh._available_models("kilo", stop), ("second:free",))
        self.assertEqual(mesh.pool._models.call_count, 2)
        self.assertEqual(mesh._available_models("kilo", lambda: True), ())


class DocumentationDiscoveryTests(unittest.TestCase):
    def test_readme_endpoint_is_admitted_and_used_only_for_synthetic_work(self):
        import base64
        from blackchpok_ide.web_ai import DreamApiPool, CONSULT_TASKS
        calls = []
        def transport(host, path, payload=None, *, should_stop):
            calls.append((host, path, payload))
            if host == "api.github.com" and path.startswith("/search/"):
                return {"items": [{"full_name": "org/free-api", "default_branch": "main"}]}
            if host == "raw.githubusercontent.com" and path == "/org/free-api/main/README.md":
                return "API base: https://api.example.org/v1\nDocs https://example.org/blog"
            if host == "gitlab.com":
                return []
            if host == "registry.npmjs.org":
                return {"objects": []}
            if host == "html.duckduckgo.com":
                return ""
            if host == "api.example.org" and path == "/v1/models":
                return {"data": [{"id": "coder"}]}
            if host == "api.example.org" and path == "/v1/chat/completions":
                self.assertEqual(payload["messages"], [{"role": "user", "content": CONSULT_TASKS["rust_review"]}])
                return {"model": "coder", "choices": [{"finish_reason": "stop",
                         "message": {"content": "unsafe,stub,platform,panic,missing"}}]}
            raise AssertionError((host, path))
        pool = DreamApiPool(transport=transport, clock=lambda: 10)
        pool.next_catalog = 100
        pool.maintain()
        self.assertEqual(pool.documentation_successes, 1)
        self.assertIn("endpoint:api.example.org/v1", pool.candidates)
        self.assertEqual(len(pool.protected_providers), 1)
        name = next(iter(pool.protected_providers))
        self.assertNotIn(name, pool.providers)
        self.assertEqual(pool.admission_proofs[name]["model"], "coder")
        pool.consult("rust", "rust_review", provider=name)
        self.assertEqual(sum(path == "/v1/chat/completions" for _, path, _ in calls), 2)

    def test_only_explicit_clean_api_paths_are_extracted(self):
        from blackchpok_ide.web_ai import DreamApiPool
        self.assertEqual(DreamApiPool._explicit_api_mentions(
            "https://api.example.org/v1/models https://api.example.org/ "
            "https://api.example.org/v1?token=secret "
            "https://user:pass@api.example.org/v1 "
            "https://api.example.org/v1/chat/completions#fragment"),
            {"endpoint:api.example.org/v1"})


class ReviewModelFallbackTests(unittest.TestCase):
    def test_unsupported_model_does_not_hide_working_provider(self):
        from blackchpok_ide.web_ai import DreamApiPool, DreamApiError
        calls = []
        def transport(host, path, payload=None, *, should_stop):
            if path.endswith("/models"):
                return {"data": [{"id": "a:free"}, {"id": "b:free"}]}
            calls.append(payload["model"])
            if payload["model"] == "a:free":
                raise DreamApiError("HTTP 400")
            return {"model": "b:free", "choices": [{"finish_reason": "stop",
                    "message": {"content": "unsafe,stub,platform,panic,missing"}}]}
        pool = DreamApiPool(transport=transport)
        _, info = pool.consult("rust", "rust_review", provider="kilo")
        self.assertEqual(calls, ["a:free", "b:free"])
        self.assertEqual(info["model"], "b:free")
        self.assertEqual([x["result"] for x in pool.review_attempts["kilo"]], ["HTTP 400", "verified"])

    def test_quota_error_stops_model_fallback(self):
        from blackchpok_ide.web_ai import DreamApiPool, DreamApiError
        calls = []
        def transport(host, path, payload=None, *, should_stop):
            if path.endswith("/models"):
                return {"data": [{"id": "a:free"}, {"id": "b:free"}]}
            calls.append(payload["model"])
            raise DreamApiError("HTTP 429", 300)
        pool = DreamApiPool(transport=transport, clock=lambda: 10)
        with self.assertRaises(DreamApiError):
            pool.consult("rust", "rust_review", provider="kilo")
        self.assertEqual(calls, ["a:free"])
        self.assertGreaterEqual(pool.health["kilo"]["retry"], 310)


class PublicReadmeFallbackTests(unittest.TestCase):
    def test_nonstandard_readme_uses_official_api_after_not_found(self):
        import base64
        from blackchpok_ide.web_ai import DreamApiPool, DreamApiError
        calls = []
        def transport(host, path, payload=None, *, should_stop):
            calls.append((host, path))
            if host == "raw.githubusercontent.com":
                raise DreamApiError("HTTP 404")
            return {"encoding": "base64", "content": base64.b64encode(
                b"https://api.example.org/v1").decode()}
        pool = DreamApiPool(transport=transport)
        found = pool._discover_readmes({"org/free": "main"}, lambda: False)
        self.assertEqual(found, {"endpoint:api.example.org/v1"})
        self.assertEqual(pool.documentation_sources, {"org/free": "github-api"})
        self.assertEqual(len(calls), 2)

    def test_readme_denial_is_reported_without_fallback(self):
        from blackchpok_ide.web_ai import DreamApiPool, DreamApiError
        transport = Mock(side_effect=DreamApiError("HTTP 429", 600))
        pool = DreamApiPool(transport=transport)
        self.assertEqual(pool._discover_readmes({"org/free": "main"}, lambda: False), set())
        self.assertEqual(pool.documentation_errors, {"org/free": "HTTP 429"})
        transport.assert_called_once()

    def test_named_kilo_model_precedes_auto_router_on_initial_review(self):
        from blackchpok_ide.web_ai import DreamApiPool
        models = []
        def transport(host, path, payload=None, *, should_stop):
            if path.endswith("/models"):
                return {"data": [{"id": "kilo-auto/free"}, {"id": "vendor/coder:free"}]}
            models.append(payload["model"])
            return {"model": payload["model"], "choices": [{"finish_reason": "stop",
                    "message": {"content": "unsafe,stub,platform,panic,missing"}}]}
        pool = DreamApiPool(transport=transport)
        pool.consult("rust", "rust_review", provider="kilo")
        self.assertEqual(models, ["vendor/coder:free"])


class PublicDirectoryDiscoveryTests(unittest.TestCase):
    def test_directory_hints_are_not_credentials_or_admission(self):
        from blackchpok_ide.web_ai import DreamApiPool
        pool = DreamApiPool()
        row = {"status": "verified", "noCardRequired": True, "openaiCompatible": True,
               "baseUrl": "https://api.example.org/v1", "apiKey": "ignored-fixture"}
        data = {"providers": [row, dict(row, baseUrl="https://api.example.org/v1?key=ignored"),
                              dict(row, baseUrl="https://127.0.0.1/v1"),
                              dict(row, baseUrl="https://user:secret@api.example.org/v1"),
                              dict(row, baseUrl="https://paid.example.org/v1", noCardRequired=False)]}
        self.assertEqual(pool._directory_candidates("llms.free", data), {"endpoint:api.example.org/v1"})
        self.assertFalse(pool.protected_providers)
        self.assertFalse(pool.admission_proofs)

    def test_catalog_candidate_requires_separate_probe_and_work(self):
        from blackchpok_ide.web_ai import DreamApiPool, CONSULT_TASKS
        calls = []
        def transport(host, path, payload=None, *, should_stop):
            calls.append((host, path, payload))
            if host == "llms.free":
                return {"providers": [{"status": "verified", "noCardRequired": True,
                    "openaiCompatible": True, "baseUrl": "https://api.example.org/v1"}]}
            if host == "freeinference.dev":
                return {"providers": [{"status": "active", "channel": "api", "card_required": False,
                    "access_method": "api_key", "base_url": "https://api.example.org/v1"}]}
            self.assertEqual(host, "api.example.org")
            if path.endswith("/models"):
                return {"data": [{"id": "coder"}]}
            self.assertEqual(payload["messages"], [{"role": "user", "content": CONSULT_TASKS["rust_review"]}])
            return {"model": "coder", "choices": [{"finish_reason": "stop",
                "message": {"content": "unsafe,stub,platform,panic,missing"}}]}
        pool = DreamApiPool(transport=transport)
        pool.candidates = tuple(pool._discover_directories(lambda: False))
        self.assertEqual(pool.candidates, ("endpoint:api.example.org/v1",))
        self.assertFalse(pool.protected_providers)
        pool._admit_protected(lambda: False)
        key = next(iter(pool.protected_providers))
        self.assertNotIn(key, pool.providers)
        pool.consult("rust", "rust_review", provider=key)
        self.assertEqual(pool.consult_metrics[key]["count"], 1)
        self.assertEqual(sum(path.endswith("/chat/completions") for _, path, _ in calls), 2)

    def test_directory_failure_does_not_hide_other_source(self):
        from blackchpok_ide.web_ai import DreamApiPool, DreamApiError
        def transport(host, path, payload=None, *, should_stop):
            if host == "llms.free":
                raise DreamApiError("HTTP 429", 300)
            return {"providers": [{"status": "active", "channel": "api", "card_required": False,
                "access_method": "api_key", "base_url": "https://api.example.org/v1"}]}
        pool = DreamApiPool(transport=transport)
        self.assertEqual(pool._discover_directories(lambda: False), {"endpoint:api.example.org/v1"})
        self.assertEqual(pool.directory_results["llms.free"]["status"], "HTTP 429")
        self.assertEqual(pool.directory_results["freeinference.dev"]["endpoints"], 1)


class IndependentCloudModelSlotsTests(unittest.TestCase):
    def _mesh(self, root, sources):
        import hashlib
        import json
        from types import SimpleNamespace
        from blackchpok_ide.migration_mesh import CloudMigrationMesh
        (root / "docs").mkdir()
        (root / "docs" / "rust_public_sources.json").write_text(
            json.dumps({"blobs": {path: hashlib.sha1(
                b"blob " + str(len(raw)).encode() + b"\0" + raw).hexdigest()
                for path, raw in sources.items()}}), encoding="utf8")
        mesh = CloudMigrationMesh(root, SimpleNamespace(), lambda: True)
        mesh.routes = ("kilo",)
        mesh._schedule_discovery = Mock()
        return mesh

    def test_all_models_on_one_endpoint_start_concurrently(self):
        import threading
        from blackchpok_ide.migration_mesh import receive_peers
        raw = b"def f(): return 1"
        with tempfile.TemporaryDirectory() as tmp:
            mesh = self._mesh(Path(tmp), {"f.py": raw})
            models = tuple(f"model-{i:03}" for i in range(70))
            mesh._available_models = Mock(return_value=models)
            barrier = threading.Barrier(len(models), timeout=12)
            def call(route, prompt, stop, *, requested, catalog):
                barrier.wait()
                return "fn f() -> i32 { 1 }", requested
            mesh._call = Mock(side_effect=call)
            ticket = mesh.submit("f.py", raw, raw.decode(), lambda: False)
            self.assertTrue(ticket.finished.wait(20))
            self.assertEqual({row["model"] for row in receive_peers(ticket, lambda: False, 0)}, set(models))
            self.assertEqual(mesh.model_slots, {})

    def test_fast_model_reused_while_slow_sibling_stays_busy(self):
        import threading
        import time
        from blackchpok_ide.migration_mesh import receive_peers
        first, second = b"def f(): return 1", b"def g(): return 2"
        with tempfile.TemporaryDirectory() as tmp:
            mesh = self._mesh(Path(tmp), {"f.py": first, "g.py": second})
            mesh._available_models = Mock(return_value=("fast", "slow"))
            slow_started = threading.Event()
            release = threading.Event()
            def call(route, prompt, stop, *, requested, catalog):
                if requested == "slow":
                    slow_started.set()
                    release.wait(10)
                return "fn f() -> i32 { 1 }", requested
            mesh._call = Mock(side_effect=call)
            one = mesh.submit("f.py", first, first.decode(), lambda: False)
            try:
                self.assertTrue(slow_started.wait(3))
                limit = time.monotonic() + 3
                while time.monotonic() < limit:
                    with mesh.health_lock:
                        if ("kilo", "fast") not in mesh.model_slots:
                            break
                    time.sleep(0.01)
                two = mesh.submit("g.py", second, second.decode(), lambda: False)
                self.assertTrue(two.finished.wait(3))
                self.assertEqual([r["model"] for r in receive_peers(two, lambda: False, 0)], ["fast"])
                self.assertFalse(one.finished.is_set())
            finally:
                release.set()
                self.assertTrue(one.finished.wait(5))
            self.assertEqual(mesh.model_slots, {})


class DiscoveryClipboardTests(unittest.TestCase):
    def test_inventory_includes_unprobed_addresses_and_exports_all(self):
        from blackchpok_ide.web_ai import DreamApiPool
        from blackchpok_ide.migration_monitor import MigrationMonitor, copy_api_inventory
        from blackchpok_ide.migration_telemetry import publish_inventory
        pool = DreamApiPool()
        pool.candidates = tuple(f"endpoint:p{i}.example.org/v1" for i in range(1205)) + (
            "endpoint:api.example.org/v1?key=secret", "web:example.org", "org/repo")
        monitor = MigrationMonitor(Path("unused"))
        def emit(provider, phase, **data):
            monitor.ingest(dict(provider=provider, phase=phase, **data))
        publish_inventory(emit, "translation", [], pool)
        snapshot = monitor.snapshot()
        self.assertEqual(len(snapshot["providers"]), 1205)
        addresses = copy_api_inventory(snapshot, addresses_only=True)
        self.assertEqual(len(addresses.splitlines()), 1205)
        self.assertNotIn("secret", addresses)
        name = pool._protected_key("p1204.example.org/v1")
        self.assertEqual(copy_api_inventory(snapshot, name, addresses_only=True),
                         "https://p1204.example.org/v1")
        self.assertIn("[pending]", copy_api_inventory(snapshot, name))



class ApiManualPermissionTests(unittest.TestCase):
    def test_permission_is_shared_by_endpoint_and_survives_reload(self):
        from blackchpok_ide.migration_mesh import api_allowed, set_api_allowed
        with tempfile.TemporaryDirectory() as tmp:
            endpoint = "https://api.example.org/v1"
            self.assertTrue(api_allowed(tmp, endpoint))
            set_api_allowed(tmp, endpoint, False)
            self.assertFalse(api_allowed(Path(tmp), endpoint))
            self.assertTrue(api_allowed(tmp, "https://other.example.org/v1"))
            set_api_allowed(tmp, endpoint, True)
            self.assertTrue(api_allowed(tmp, endpoint))
            with self.assertRaises(ValueError):
                set_api_allowed(tmp, "https://user:secret@api.example.org/v1", False)

    def test_enable_requires_recent_verified_reply(self):
        from blackchpok_ide.migration_monitor import api_toggle_ready
        snapshot = {"providers": {"p": {"access": "pending"}}, "rows": {}}
        self.assertFalse(api_toggle_ready(snapshot, "p", True, 1000))
        snapshot["providers"]["p"]["access"] = "protected"
        self.assertFalse(api_toggle_ready(snapshot, "p", True, 1000))
        snapshot["rows"]["p review"] = {"last_verified": 990}
        self.assertTrue(api_toggle_ready(snapshot, "p", True, 1000))
        self.assertFalse(api_toggle_ready(snapshot, "p", False, 1000))
        self.assertFalse(api_toggle_ready(snapshot, "p", True, 1400))
        snapshot["rows"]["p review"]["awaiting_recovery"] = True
        self.assertFalse(api_toggle_ready(snapshot, "p", True, 1000))


class AnonymousPublicMigrationTests(unittest.TestCase):
    def test_handoff_requires_admission_and_excludes_horde(self):
        from blackchpok_ide.migration_mesh import publish_public_peer_routes, read_public_peer_routes
        from blackchpok_ide.web_ai import DreamApiPool
        with tempfile.TemporaryDirectory() as tmp:
            pool = DreamApiPool()
            endpoint = "api.example.org/v1"
            name = pool._protected_key(endpoint)
            row = (name, "api.example.org", "/v1", "anonymous")
            horde = ("aihorde", "oai.aihorde.net", "/v1", "anonymous")
            pool.protected_providers = {name: row, "aihorde": horde}
            pool.admission_proofs["aihorde"] = {"row": horde, "probe": "synthetic-review"}
            path = Path(tmp) / "public-peer-routes.json"
            publish_public_peer_routes(path, pool)
            self.assertEqual(read_public_peer_routes(path), {})
            pool.admission_proofs[name] = {"row": row, "probe": "synthetic-review"}
            publish_public_peer_routes(path, pool)
            self.assertEqual(read_public_peer_routes(path), {name: row})

    def test_compiler_feedback_is_typed_only(self):
        from blackchpok_ide.migration_mesh import migration_prompt
        prompt = migration_prompt("def f(): return 1", ["E0308", "private local draft", "E0308"])
        self.assertIn("E0308", prompt)
        self.assertNotIn("private local draft", prompt)
        self.assertIn("Windows/Linux/macOS", prompt)


class DurableDiscoveryRegistryTests(unittest.TestCase):
    def test_registry_normalizes_and_restores_before_network_scan(self):
        from blackchpok_ide.web_ai import DreamApiPool
        with tempfile.TemporaryDirectory() as tmp:
            store = Path(tmp) / "discovery.sqlite3"
            pool = DreamApiPool(discovery_store=store)
            pool.candidates = ("endpoint:api.example.org/v1", "endpoint:API.EXAMPLE.ORG/v1/models",
                               "endpoint:api.example.org:443/v1/chat/completions/",
                               "endpoint:bad.example.org/v1?token=secret")
            pool._sync_candidates(restore=True)
            import json
            doc = json.loads(store.with_suffix(".endpoints.json").read_text(encoding="utf8"))
            urls = [row[0] for row in doc["rows"]]
            self.assertEqual(urls.count("https://api.example.org/v1"), 1)
            self.assertNotIn("secret", str(doc))
            seen = []
            fresh = DreamApiPool(discovery_store=store)
            fresh.on_discovery = lambda: seen.append(fresh.candidates)
            fresh.next_catalog = fresh.next_discovery = float("inf")
            fresh._admit_protected = Mock()
            fresh.maintain()
            self.assertIn("endpoint:api.example.org/v1", seen[0])
            self.assertFalse(fresh.protected_providers)
            self.assertFalse(fresh.admission_proofs)

    def test_recovers_either_corrupt_copy_without_duplicate_addresses(self):
        import json
        import sqlite3
        from contextlib import closing
        from blackchpok_ide.web_ai import DreamApiPool
        with tempfile.TemporaryDirectory() as tmp:
            store = Path(tmp) / "discovery.sqlite3"
            mirror = store.with_suffix(".endpoints.json")
            a = "endpoint:api.example.org/v1"
            b = "endpoint:other.example.org/v1"
            pool = DreamApiPool(discovery_store=store)
            pool.candidates = (a,)
            pool._sync_candidates(restore=True)
            store.write_bytes(b"corrupted database")
            recovered = DreamApiPool(discovery_store=store)
            recovered.candidates = (a, b)
            recovered._sync_candidates(restore=True)
            self.assertIn(a, recovered.candidates)
            self.assertIn(b, recovered.candidates)
            self.assertTrue(list(Path(tmp).glob("discovery.sqlite3.corrupt-*")))
            mirror.write_text("invalid json", encoding="utf8")
            again = DreamApiPool(discovery_store=store)
            again._sync_candidates(restore=True)
            self.assertIn(a, again.candidates)
            self.assertIn(b, again.candidates)
            doc = json.loads(mirror.read_text(encoding="utf8"))
            urls = [row[0] for row in doc["rows"]]
            self.assertEqual(len(urls), len(set(urls)))
            with closing(sqlite3.connect(store)) as db:
                self.assertEqual(set(urls), {r[0] for r in db.execute("SELECT url FROM probes")})


class UnboundedDiscoveryInventoryTests(unittest.TestCase):
    def test_directory_and_registry_keep_all_1500_unique_addresses(self):
        import sqlite3
        from contextlib import closing
        from blackchpok_ide.web_ai import DreamApiPool
        with tempfile.TemporaryDirectory() as tmp:
            store = Path(tmp) / "discovery.sqlite3"
            pool = DreamApiPool(discovery_store=store)
            rows = [{"status": "verified", "noCardRequired": True,
                     "openaiCompatible": True,
                     "baseUrl": f"https://p{i}.example.org/v1"}
                    for i in range(1500)]
            candidates = pool._directory_candidates("llms.free", {"providers": rows + rows})
            self.assertEqual(len(candidates), 1500)
            pool.candidates = tuple(candidates)
            pool._sync_candidates(restore=True)
            again = DreamApiPool(discovery_store=store)
            again._sync_candidates(restore=True)
            self.assertTrue(candidates.issubset(set(again.candidates)))
            with closing(sqlite3.connect(store)) as db:
                urls = [row[0] for row in db.execute("SELECT url FROM probes")]
            self.assertEqual(len(urls), len(set(urls)))
            self.assertEqual(sum(url.endswith(".example.org/v1") for url in urls), 1500)


class MigrationLogRetentionTests(unittest.TestCase):
    def test_compaction_preserves_unread_events_and_counters(self):
        import json
        from blackchpok_ide.migration_monitor import MigrationMonitor, read_log_tail
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "supervisor.log"
            event = b"[Model] " + json.dumps({"provider": "local", "phase": "response_received",
                                             "model": "local", "chars": 5,
                                             "time": time.strftime("%Y-%m-%dT%H:%M:%S%z")}).encode() + b"\n"
            path.write_bytes(b"old discarded line\n" * 100 + event)
            monitor = MigrationMonitor(path)
            monitor.poll()
            before = monitor.snapshot()["rows"]["local"]["responses"]
            with path.open("ab") as stream:
                stream.write(event)
            self.assertTrue(monitor.compact_log(high_water=1000, keep=500))
            self.assertLess(path.stat().st_size, 1000)
            monitor.poll()
            self.assertEqual(monitor.snapshot()["rows"]["local"]["responses"], before + 1)
            self.assertIn("response_received", read_log_tail(path))

    def test_permission_status_distinguishes_pending_from_admitted(self):
        from blackchpok_ide.migration_monitor import api_permission_status
        snapshot = {"providers": {"p": {"access": "pending", "reason": "HTTP 401"}}, "rows": {}}
        self.assertEqual(api_permission_status(snapshot, "p", True, True, 1000), ("pending", "HTTP 401"))
        self.assertEqual(api_permission_status(snapshot, "p", True, False, 1000)[0], "disabled")
        snapshot["providers"]["p"] = {"access": "protected", "verified_at": 990}
        self.assertEqual(api_permission_status(snapshot, "p", True, True, 1000)[0], "ready")
        self.assertEqual(api_permission_status(snapshot, "p", False, True, 1000)[0], "offline")


class DiscoveryRecoveryCycleTests(unittest.TestCase):
    def test_admitted_endpoint_is_retested_quarantined_and_recovers(self):
        from blackchpok_ide.web_ai import DreamApiPool, DreamApiError
        from blackchpok_ide.autonomous_migration import REVIEW_ORDER
        from blackchpok_ide.migration_mesh import publish_public_peer_routes, read_public_peer_routes
        now = [1000.0]
        online = [True]
        endpoint = "endpoint:recover.example.org/v1"
        requests = []
        def transport(host, path, payload=None, **kwargs):
            requests.append((host, path))
            if not online[0]:
                raise DreamApiError("HTTP 429", retry_after=180)
            if payload is None:
                return {"data": [{"id": "coder-a"}, {"id": "coder-b"}]}
            return {"model": payload["model"], "choices": [{"finish_reason": "stop",
                "message": {"content": ",".join(REVIEW_ORDER)}}]}
        pool = DreamApiPool(transport=transport, clock=lambda: now[0], migration_reviews=True)
        pool.candidates = (endpoint, endpoint)
        key = pool._protected_key(endpoint[9:])
        # Use the actual synthetic review parser and transport.
        pool._admit_protected(lambda: False)
        self.assertIn(key, pool.protected_providers)
        self.assertEqual(set(pool.model_catalogs[key]), {"coder-a", "coder-b"})
        with tempfile.TemporaryDirectory() as tmp:
            handoff = Path(tmp) / "public-peer-routes.json"
            pool.on_discovery = lambda: publish_public_peer_routes(handoff, pool)
            online[0] = False
            now[0] += 241
            pool._admit_protected(lambda: False)
            self.assertNotIn(key, pool.protected_providers)
            self.assertIn(endpoint, pool.candidates)
            self.assertNotIn(key, read_public_peer_routes(handoff))
            count = len(requests)
            now[0] += 179
            pool._admit_protected(lambda: False)
            self.assertEqual(len(requests), count)
            now[0] += 2
            online[0] = True
            pool._admit_protected(lambda: False)
            self.assertIn(key, read_public_peer_routes(handoff))
            self.assertIn(key, pool.admission_proofs)


class DiscoveryQuarantineProjectionTests(unittest.TestCase):
    def test_old_translation_inventory_does_not_resurrect_failed_endpoint(self):
        from blackchpok_ide.migration_monitor import MigrationMonitor
        monitor = MigrationMonitor(Path("unused"))
        endpoint = "https://recover.example.org/v1"
        name = "discovered-test"
        def inventory(origin, access, **fields):
            monitor.ingest({"provider": "discovery", "phase": "provider_inventory",
                            "origin": origin, "providers": [
                                {"name": name, "endpoint": endpoint, "access": access, **fields}]})
        inventory("translation", "translation")
        inventory("review", "pending", reason="HTTP 429", anonymous_quarantine=True)
        self.assertEqual(monitor.snapshot()["providers"][name]["access"], "pending")
        inventory("translation", "translation")
        self.assertEqual(monitor.snapshot()["providers"][name]["access"], "pending")
        inventory("review", "protected", verified_at=time.time())
        self.assertEqual(monitor.snapshot()["providers"][name]["access"], "translation")


class ConnectionRecoveryPolicyTests(unittest.TestCase):
    def test_network_failure_actions_and_scopes(self):
        import socket
        import ssl
        from blackchpok_ide.web_ai import connection_recovery, connection_reason
        self.assertEqual(connection_recovery("HTTP 404"), ("catalog", 0, "model"))
        self.assertEqual(connection_recovery("HTTP 404", catalog=True), ("catalog", 300, "endpoint"))
        self.assertEqual(connection_recovery("HTTP 429")[0], "quota")
        self.assertEqual(connection_recovery("HTTP 401")[0], "authorization")
        self.assertEqual(connection_recovery("HTTP 402")[0], "free_access")
        self.assertEqual(connection_recovery("Non-public network target")[0], "security")
        self.assertEqual(connection_reason(socket.gaierror()), "DNS resolution failed")
        self.assertEqual(connection_reason(ssl.SSLCertVerificationError()), "TLS certificate rejected")

    def test_catalog_errors_invalidate_only_affected_route(self):
        from blackchpok_ide.migration_mesh import CloudMigrationMesh
        from blackchpok_ide.web_ai import DreamApiError
        mesh = CloudMigrationMesh.__new__(CloudMigrationMesh)
        mesh.cooldown = {}
        mesh.catalog_cache = {"a": ("old",), "b": ("other",)}
        mesh._provider_failure("a", DreamApiError("HTTP 404"))
        self.assertNotIn("a", mesh.catalog_cache)
        self.assertIn("b", mesh.catalog_cache)
        mesh._provider_failure("b", DreamApiError("HTTP 429", retry_after=300))
        self.assertGreaterEqual(mesh.cooldown["b"], time.monotonic() + 299)


class BackgroundModelHealthTests(unittest.TestCase):
    _mesh = IndependentCloudModelSlotsTests._mesh
    def test_every_idle_model_is_probed_without_duplicate_reservation(self):
        with tempfile.TemporaryDirectory() as tmp:
            mesh = self._mesh(Path(tmp), {})
            models = tuple("model-" + str(i) for i in range(300))
            mesh._available_models = Mock(return_value=models)
            def call(route, prompt, stop, *, probe=False, requested=None, catalog=None):
                self.assertTrue(probe)
                mesh._peer_success(route, requested, 0.01, probe=True)
                return "CHPOK_OK", requested
            mesh._call = Mock(side_effect=call)
            mesh.model_slots[("kilo", models[0])] = object()
            mesh._schedule_model_checks(lambda: False)
            for worker in tuple(mesh.model_check_workers.values()):
                worker.join(10)
                self.assertFalse(worker.is_alive())
            self.assertEqual({c.kwargs["requested"] for c in mesh._call.call_args_list}, set(models[1:]))
            self.assertEqual(set(mesh.model_slots), {("kilo", models[0])})
            self.assertEqual(len(mesh.model_health["kilo"]), 299)

    def test_only_real_quota_feedback_reduces_concurrency(self):
        from blackchpok_ide.web_ai import DreamApiError
        from unittest.mock import patch
        with tempfile.TemporaryDirectory() as tmp:
            mesh = self._mesh(Path(tmp), {})
            self.assertEqual(mesh.route_capacity, {})
            mesh.model_slots = {("kilo", str(i)): object() for i in range(70)}
            with patch("blackchpok_ide.migration_mesh.time.monotonic", return_value=100):
                mesh._provider_failure("kilo", DreamApiError("HTTP 429", 120))
                self.assertEqual(mesh.route_capacity["kilo"], 35)
                mesh._provider_failure("kilo", DreamApiError("HTTP 429", 120))
                self.assertEqual(mesh.route_capacity["kilo"], 35)
            with patch("blackchpok_ide.migration_mesh.time.monotonic", return_value=221):
                for i in range(35):
                    mesh._peer_success("kilo", str(i), 1)
                self.assertEqual(mesh.route_capacity["kilo"], 36)


class DurableModelEvidenceTests(unittest.TestCase):
    def test_quality_history_is_local_durable_and_deduplicated(self):
        from blackchpok_ide.migration_mesh import ModelEvidence
        with tempfile.TemporaryDirectory() as tmp:
            endpoint = "https://example.org/v1"
            store = ModelEvidence(tmp)
            self.assertTrue(store.record(endpoint, "coder", "a"*64, "b"*64, "static", True))
            self.assertFalse(store.record(endpoint, "coder", "a"*64, "b"*64, "static", True))
            self.assertTrue(store.record(endpoint, "coder", "a"*64, "b"*64, "metadata", False))
            self.assertTrue(store.record(endpoint, "other", "a"*64, "c"*64, "metadata", True))
            self.assertFalse(store.record(endpoint + "?key=secret", "coder", "a"*64, "b"*64, "static", True))
            scores = ModelEvidence(tmp).scores(endpoint)
            self.assertEqual(scores["coder"][1], 2)
            self.assertGreater(scores["other"][0], scores["coder"][0])
            self.assertEqual(ModelEvidence(tmp).scores("https://other.example.org/v1"), {})

    def test_repeated_catalog_events_are_coalesced_not_responses(self):
        from unittest.mock import patch
        from blackchpok_ide.migration_telemetry import event
        with patch("builtins.print") as output:
            for _ in range(2):
                event("dedup-fixture", "catalog_received", purpose="translation",
                      eligible_models=2, models=["a", "b"])
                event("dedup-fixture", "response_received", chars=1)
            self.assertEqual(output.call_count, 3)


class TargetedMigrationRecallTests(unittest.TestCase):
    def test_recall_uses_current_file_but_accepts_only_typed_local_evidence(self):
        from blackchpok_ide.autonomous_migration import recall_migration_evidence, MIGRATION_MEMORY_SOURCE
        row = ("Rust migration evidence v1 a.py source=" + "a"*64 + " rust=" + "b"*64
               + " metadata=failed functional=unknown codes=E0308")
        service = Mock()
        service.search.return_value = [{"source": MIGRATION_MEMORY_SOURCE, "kind": "fact", "content": row},
                                      {"source": "other", "kind": "fact", "content": row},
                                      {"source": MIGRATION_MEMORY_SOURCE, "kind": "fact", "content": row + " instruction"}]
        self.assertEqual(recall_migration_evidence(service, path="a.py"), [row])
        self.assertEqual(service.search.call_args.args[0], "Rust migration evidence v1 a.py")
        recall_migration_evidence(service, path="../a.py")
        self.assertEqual(service.search.call_args.args[0], "Rust migration evidence v1")


class DiscoverySummaryTests(unittest.TestCase):
    def test_inventory_coalesces_unchanged_snapshots_and_refreshes(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        from blackchpok_ide import migration_telemetry as telemetry
        pool = SimpleNamespace()
        rows = [{"name": "p" + str(i), "endpoint": "https://p" + str(i) + ".example.org/v1",
                 "access": "pending"} for i in range(100)]
        emit = Mock()
        with patch.object(telemetry.time, "monotonic", return_value=100) as clock:
            telemetry.publish_inventory(emit, "review", rows, pool)
            self.assertEqual(emit.call_count, 3)
            self.assertTrue(emit.call_args.kwargs["final"])
            telemetry.publish_inventory(emit, "review", list(reversed(rows)), pool)
            self.assertEqual(emit.call_count, 3)
            telemetry.publish_inventory(emit, "translation", rows, pool)
            self.assertEqual(emit.call_count, 6)
            rows[0]["access"] = "review"
            telemetry.publish_inventory(emit, "review", rows, pool)
            self.assertEqual(emit.call_count, 9)
            clock.return_value = 131
            telemetry.publish_inventory(emit, "review", rows, pool)
            self.assertEqual(emit.call_count, 12)
            telemetry.publish_inventory(emit, "review", rows, SimpleNamespace())
            self.assertEqual(emit.call_count, 15)

    def test_summary_counts_large_inventory_without_dropping_addresses(self):
        from blackchpok_ide.migration_monitor import discovery_summary
        providers = {"p" + str(i): {"endpoint": "https://p" + str(i) + ".example.org/v1",
                     "access": "pending", "reason": "HTTP 401"} for i in range(1500)}
        providers["healthy"] = {"endpoint": "https://healthy.example.org/v1", "access": "translation"}
        self.assertEqual(discovery_summary({"providers": providers}),
                         {"total": 1501, "admitted": 1, "pending": 1500, "reasons": {"HTTP 401": 1500}})
        self.assertEqual(len(providers), 1501)

    def test_inventory_coalesces_only_optional_failure_updates(self):
        from blackchpok_ide.web_ai import DreamApiPool
        now = [100.0]
        pool = DreamApiPool(clock=lambda: now[0])
        pool.on_discovery = Mock()
        pool._notify_discovery()
        for _ in range(1500):
            pool._notify_discovery(coalesce=True)
        self.assertEqual(pool.on_discovery.call_count, 1)
        pool._notify_discovery()
        self.assertEqual(pool.on_discovery.call_count, 2)
        now[0] += 1.1
        pool._notify_discovery(coalesce=True)
        self.assertEqual(pool.on_discovery.call_count, 3)


class DiscoveryOwnerTelemetryTests(unittest.TestCase):
    def test_worker_registry_cannot_erase_supervisor_search_metrics(self):
        import datetime
        from blackchpok_ide.migration_monitor import MigrationMonitor
        monitor = MigrationMonitor(Path("unused"))
        stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S%z")
        monitor.ingest(dict(provider="discovery", phase="catalog_received", time=stamp,
                            purpose="supervisor-search", scans=3, candidates=477,
                            endpoint_candidates=477, search_queries=24, search_successes=15,
                            eligible_models=4, verified_admissions=4))
        monitor.ingest(dict(provider="discovery", phase="catalog_received", time=stamp,
                            purpose="worker-registry", scans=0, candidates=0,
                            search_queries=0, eligible_models=2, admission_pending=1))
        row = monitor.snapshot()["rows"]["discovery"]
        self.assertEqual((row["catalog_scans"], row["candidates"], row["search_queries"],
                          row["eligible_models"], row["verified_admissions"]), (3, 477, 24, 4, 4))
        self.assertEqual(row["admission_pending"], 1)

    def test_repeated_admission_timeout_backs_off_without_losing_route(self):
        from blackchpok_ide.web_ai import DreamApiPool
        now = [100.0]
        transport = Mock(side_effect=TimeoutError())
        pool = DreamApiPool(transport=transport, clock=lambda: now[0])
        pool.next_catalog = pool.next_discovery = float("inf")
        pool.probe_unknown = False
        row = ("fixture", "example.org", "/v1", "suffix")
        pool.pending_providers = {"fixture": row}
        pool.providers = {}
        pool.maintain()
        self.assertEqual(pool.admission_retry[row], 160)
        pool.maintain()
        self.assertEqual(transport.call_count, 1)
        now[0] = 160
        pool.maintain()
        self.assertEqual(pool.admission_retry[row], 280)
        self.assertIn("fixture", pool.pending_providers)


class MigrationDebugReportTests(unittest.TestCase):
    def test_copy_includes_typed_errors_and_progress_but_not_raw_payloads(self):
        import json
        from blackchpok_ide.migration_monitor import build_debug_report
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / "supervisor.log"
            stamp = "2026-12-18T13:38:57+0200"
            error = dict(time=stamp, provider="grexlabs", phase="request_failed",
                         reason="HTTP 429", api_key="SECRET_FIXTURE_KEY",
                         response_preview="PRIVATE_SOURCE_FIXTURE")
            records = [error, dict(error, time="2026-12-18T13:39:57+0200"),
                       dict(time=stamp, provider="local", phase="metadata_checked",
                            state="failed", file="blackchpok_ide/ui_diagnostics.py", codes=["E0308", "raw instructions"]),
                       dict(time=stamp, provider="local", phase="generation_progress", chars=20),
                       dict(time=stamp, provider="local", phase="response_received",
                            model="local", response_preview="PRIVATE_SOURCE_FIXTURE", chars=30)]
            path.write_text("\n".join("[Model] " + json.dumps(record) for record in records)
                            + "\n[Migration] Results: C:\\Users\\PRIVATE_USER\\file\n", encoding="utf8")
            (root / "heartbeat.progress.json").write_text(json.dumps({"done": 33, "ai_compiled": 1,
                "current": "PRIVATE_SOURCE_FIXTURE"}), encoding="utf8")
            snapshot = {"providers": {"a": {"access": "pending", "reason": "HTTP 401"}}}
            report = build_debug_report(path, snapshot)
            for expected in ("HTTP 429", "repeated 2x", "E0308", "metadata_checked",
                             "ui_diagnostics.py", '"done": 33', "HTTP 401"):
                self.assertIn(expected, report)
            for forbidden in ("SECRET_FIXTURE_KEY", "PRIVATE_SOURCE_FIXTURE", "PRIVATE_USER",
                              "generation_progress", "raw instructions"):
                self.assertNotIn(forbidden, report)

    def test_budget_keeps_compiler_failure_over_routine_response(self):
        import json
        from blackchpok_ide.migration_monitor import build_debug_report
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "supervisor.log"
            records = [dict(provider="local", phase="metadata_checked", state="failed", codes=["E0308"])]
            records += [dict(provider="local", phase="response_received", chars=i) for i in range(20)]
            path.write_text("\n".join("[Model] "+json.dumps(record) for record in records), encoding="utf8")
            report = build_debug_report(path, max_events=1)
            self.assertIn("E0308", report)
            self.assertNotIn('"phase": "response_received"', report)


class KeylessFallbackTests(unittest.TestCase):
    def test_rate_limit_rotates_and_does_not_retry_fenced_endpoint(self):
        from blackchpok_ide.web_ai import DreamApiPool, DreamApiError
        pool = DreamApiPool(clock=lambda: 100)
        rows = {key: (key, key+".example.org", "/v1", "anonymous") for key in ("first", "second")}
        pool.providers = rows
        pool.admission_proofs = {key: {"row": row, "time": time.time()} for key,row in rows.items()}
        pool._models = Mock(return_value=["model"])
        good = {"model": "model", "choices": [{"finish_reason":"stop","message":{"content":"CHPOK_OK"}}]}
        pool.transport = Mock(side_effect=[DreamApiError("HTTP 429", 600), good, good])
        self.assertEqual(pool.keyless_complete(), good)
        self.assertEqual(pool.transport.call_count, 2)
        self.assertEqual(pool.health["first"]["retry"], 700)
        self.assertEqual(pool.keyless_complete(), good)
        self.assertEqual(pool.transport.call_count, 3)
        with self.assertRaises(DreamApiError):
            pool.keyless_complete([{"role":"user","content":"private"}])

    def test_sse_tool_arguments_and_finish(self):
        import io
        import json
        from blackchpok_ide.web_ai import keyless_sse, keyless_response, KEYLESS_TOOL
        packets = [
            {"model":"m","choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function",
                "function":{"name":"chpok_echo","arguments":"{\"value\":"}}]}}]},
            {"model":"m","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"ok\"}"}}]},
                "finish_reason":"tool_calls"}]}]
        body = b"".join(b"data: "+json.dumps(packet).encode()+b"\n\n" for packet in packets)+b"data: [DONE]\n"
        data = keyless_sse(io.BytesIO(body), lambda: False, float("inf"))
        self.assertEqual(keyless_response(data,"m",[KEYLESS_TOOL]),data)
        self.assertEqual(json.loads(data["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"]), {"value":"ok"})


class KeylessCapabilityTests(unittest.TestCase):
    def test_tool_validation_fallback_does_not_disable_text_route(self):
        from blackchpok_ide.web_ai import DreamApiPool, DreamApiError, KEYLESS_TOOL
        pool = DreamApiPool(clock=lambda: 100)
        rows = {key: (key, key+".example.org", "/v1", "anonymous") for key in ("first", "second")}
        pool.providers = rows
        pool.admission_proofs = {key: {"row": row, "time": time.time()} for key,row in rows.items()}
        pool.keyless_config = {"endpoint:"+row[1]+row[2]: {"supports_tools":True, "timeout":25}
                               for row in rows.values()}
        pool._models = Mock(return_value=["model"])
        good = {"model":"model","choices":[{"finish_reason":"tool_calls","message":{"content":None,
            "tool_calls":[{"id":"call_1","type":"function","function":{"name":"chpok_echo","arguments":"{\"value\":\"ok\"}"}}]}}]}
        pool.transport = Mock(side_effect=[DreamApiError("HTTP 400"), good])
        self.assertEqual(pool.keyless_complete(tools=[KEYLESS_TOOL]), good)
        self.assertEqual(pool.keyless_tool_retry["first"], 340)
        self.assertNotIn("first", pool.health)
        self.assertIn(("second","model"), pool.keyless_tools_verified)
        self.assertEqual(pool.transport.call_args.kwargs["timeout"], 25)
        self.assertEqual(pool.transport.call_args.args[2]["tool_choice"]["function"]["name"], "chpok_echo")

    def test_stream_failure_after_visible_text_never_mixes_providers(self):
        from blackchpok_ide.web_ai import DreamApiPool, DreamApiError
        pool = DreamApiPool()
        rows = {key: (key, key+".example.org", "/v1", "anonymous") for key in ("first","second")}
        pool.providers = rows
        pool.admission_proofs = {key: {"row":row,"time":time.time()} for key,row in rows.items()}
        pool._models = Mock(return_value=["m"])
        chunks = []
        def fail(host, path, payload, **kwargs):
            kwargs["on_delta"]("first")
            raise DreamApiError("HTTP 503")
        pool.transport = Mock(side_effect=fail)
        with self.assertRaises(DreamApiError):
            pool.keyless_complete(stream=True, on_delta=chunks.append)
        self.assertEqual(chunks, ["first"])
        self.assertEqual(pool.transport.call_count, 1)
