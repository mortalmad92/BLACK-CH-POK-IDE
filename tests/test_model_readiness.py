# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: pass 45 native provider attachment validation and no-request regression fixtures.
# Remaining: other model readiness and runtime tests; actual provider compatibility.
"""Selected-runtime readiness with disposable HTTP/process fixtures; no model downloads."""
import json
import subprocess
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

from blackchpok_ide import auto_setup, power, runtime, server_state


class CatalogLabelTests(unittest.TestCase):
    def test_alignment_and_age_metadata_are_distinct(self):
        from blackchpok_ide import model_caps as caps
        model = caps.detect("fixture-uncensored")
        self.assertTrue(model.has(caps.UNCENSORED))
        self.assertFalse(model.has(caps.MATURE_CATALOG))
        self.assertIn("⚑", model.icons())
        mature = caps.from_hit({"name": "fixture", "mature_catalog": True})
        self.assertTrue(mature.has(caps.MATURE_CATALOG))
        self.assertFalse(mature.has(caps.UNCENSORED))
        self.assertIn("18+", mature.icons())

    def test_catalog_claims_do_not_follow_families_or_truthy_strings(self):
        from blackchpok_ide import model_caps as caps
        for name in ("fixture-dolphin", "fixture-nous-hermes", "fixture-notuncensored"):
            self.assertFalse(caps.detect(name).has(caps.UNCENSORED))
        self.assertFalse(caps.from_hit({"mature_catalog": "true"}).has(caps.MATURE_CATALOG))
        self.assertTrue(caps.from_hit({"tags": ["nsfw"],
            "capabilities": {"mature_catalog": False}}).has(caps.MATURE_CATALOG))
        self.assertFalse(caps.from_hit({"capabilities": {"uncensored": True}}).has(caps.UNCENSORED))

    def test_obsolete_search_callbacks_cannot_modify_current_results(self):
        from blackchpok_ide.model_hub_panel import ModelHubPanel
        current, old = object(), object()
        host = SimpleNamespace(search_job=current)
        callback = Mock()
        ModelHubPanel._search_callback(host, old, callback, "stale")
        callback.assert_not_called()
        ModelHubPanel._search_callback(host, current, callback, "current")
        callback.assert_called_once_with("current")
        host.search_job = None
        ModelHubPanel._search_callback(host, current, callback, "cleared")
        callback.assert_called_once_with("current")

    def test_mature_catalog_visibility_is_metadata_only(self):
        from blackchpok_ide.model_hub_panel import ModelHubPanel
        from blackchpok_ide.model_hub import ModelHit
        hit = ModelHit("huggingface", "fixture", mature_catalog=True)
        host = SimpleNamespace(settings=SimpleNamespace(ui=SimpleNamespace(show_mature_catalog=False)))
        self.assertFalse(ModelHubPanel._catalog_visible(host, hit))
        host.settings.ui.show_mature_catalog = True
        self.assertTrue(ModelHubPanel._catalog_visible(host, hit))
        host.settings.ui.show_mature_catalog = "true"
        self.assertFalse(ModelHubPanel._catalog_visible(host, hit))


class MetadataServerTests(unittest.TestCase):
    def setUp(self):
        self.models = [{"id": "fixture-model", "context_length": 131072}]
        self.props = {"default_generation_settings": {"model": "fixture-model", "n_ctx": 4096}}
        self.status = 200
        self.redirect = False
        self.requests = []
        fixture = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                fixture.requests.append((self.path, self.headers.get("Authorization")))
                if self.path == "/health":
                    status, payload = 200, {"status": "ok"}
                elif fixture.redirect and self.path == "/v1/models":
                    self.send_response(302)
                    self.send_header("Location", "/different/models")
                    self.end_headers()
                    return
                elif self.headers.get("Authorization") != "Bearer fixture-key":
                    status, payload = 401, {"error": "authentication"}
                elif self.path == "/v1/models":
                    status, payload = fixture.status, {"data": fixture.models}
                elif self.path == "/props":
                    status, payload = 200, fixture.props
                else:
                    status, payload = 404, {}
                body = json.dumps(payload).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *args):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.daemon_threads = True
        self.thread = threading.Thread(target=self.server.serve_forever,
                                       kwargs={"poll_interval": 0.02}, daemon=True)
        self.thread.start()
        self.addCleanup(self.close)
        self.url = f"http://127.0.0.1:{self.server.server_port}/v1"

    def close(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(2)

    def probe(self, **kwargs):
        return runtime.model_readiness(self.url, model="fixture-model",
                                       api_key=kwargs.pop("api_key", "fixture-key"), **kwargs)

    def test_authenticated_selected_model_and_actual_slot_context(self):
        result = self.probe()
        self.assertTrue(result.ok)
        self.assertEqual((result.model, result.context, result.context_observed),
                         ("fixture-model", 4096, True))
        self.assertNotIn(("/health", None), self.requests)
        self.assertTrue(all(key == "Bearer fixture-key" for _, key in self.requests))

    def test_healthy_listener_and_authentication_failure_are_not_readiness(self):
        self.assertTrue(runtime.server_responds(self.url, api_key="wrong", use_cache=False))
        self.requests.clear()
        result = self.probe(api_key="wrong")
        self.assertFalse(result.ok)
        self.assertEqual(result.reason, "authentication_failed")
        self.assertEqual(self.requests, [("/v1/models", "Bearer wrong")])
        self.assertFalse(runtime.model_answers(self.url, api_key="wrong"))

    def test_wrong_or_missing_model_never_passes_by_substring(self):
        for rows, reason in (([{"id": "fixture-model-v2"}], "model_mismatch"),
                             ([], "model_not_loaded")):
            with self.subTest(rows=rows):
                self.models = rows
                result = self.probe()
                self.assertFalse(result.ok)
                self.assertEqual(result.reason, reason)
                state = server_state.probe_server(self.url, model="fixture-model",
                                                  api_key="fixture-key")
                self.assertFalse(state.online)

    def test_selected_model_can_be_later_in_authenticated_listing(self):
        self.models.insert(0, {"id": "another-model"})
        self.assertTrue(self.probe().ok)

    def test_bare_local_origin_uses_the_same_api_root_as_generation(self):
        from blackchpok_ide.llm_client import LLMClient

        origin = self.url.removesuffix("/v1")
        ready = runtime.model_readiness(origin, model="fixture-model", api_key="fixture-key")
        self.assertTrue(ready.ok)
        self.assertEqual(ready.base_url, origin)
        self.assertEqual(LLMClient(origin).base_url, self.url)
        self.assertEqual(self.requests[0], ("/v1/models", "Bearer fixture-key"))

    def test_training_maximum_is_not_reported_as_loaded_context(self):
        self.props = {}
        result = self.probe()
        self.assertTrue(result.ok)
        self.assertEqual(result.context, 0)
        self.assertFalse(result.context_observed)

    def test_redirect_and_cancellation_never_probe_another_route(self):
        self.redirect = True
        self.assertFalse(self.probe().ok)
        self.assertEqual([path for path, _ in self.requests], ["/v1/models"])
        self.requests.clear()
        self.assertEqual(self.probe(should_stop=lambda: True).status, "cancelled")
        self.assertEqual(self.requests, [])


class ProviderReadinessTests(unittest.TestCase):
    def probe(self, url, model, payload):
        response = Mock(status=200)
        response.read.return_value = json.dumps(payload).encode()
        response.__enter__ = Mock(return_value=response)
        response.__exit__ = Mock(return_value=False)
        opener = Mock()
        opener.open.return_value = response
        with patch.object(runtime.urllib.request, "build_opener", return_value=opener):
            ready = runtime.model_readiness(url, model=model, api_key="fixture-secret")
        self.assertEqual(opener.open.call_count, 1)
        return ready, opener.open.call_args.args[0]

    def test_anthropic_uses_native_auth_and_exact_model_id(self):
        ready, request = self.probe("https://api.anthropic.com/v1", "claude-fixture",
                                    {"data": [{"id": "claude-fixture"}]})
        self.assertTrue(ready.ok)
        self.assertEqual(request.full_url, "https://api.anthropic.com/v1/models")
        self.assertEqual(request.get_header("X-api-key"), "fixture-secret")
        self.assertEqual(request.get_header("Anthropic-version"), "2023-06-01")
        self.assertIsNone(request.get_header("Authorization"))
        self.assertFalse(ready.context_observed)
        wrong, _ = self.probe("https://api.anthropic.com/v1", "claude-fixture",
                               {"data": [{"id": "claude-fixture-new"}]})
        self.assertEqual(wrong.reason, "model_mismatch")

    def test_native_gemini_uses_resource_id_and_header_without_bearer(self):
        url = "https://generativelanguage.googleapis.com/v1beta"
        payload = {"models": [{"name": "models/gemini-fixture",
                                "supportedGenerationMethods": ["generateContent"],
                                "inputTokenLimit": 1000000}]}
        for selected in ("gemini-fixture", "models/gemini-fixture"):
            with self.subTest(selected=selected):
                ready, request = self.probe(url, selected, payload)
                self.assertTrue(ready.ok)
                self.assertEqual((ready.model, ready.base_url, ready.context), (selected, url, 0))
                self.assertEqual(request.full_url, url + "/models")
                self.assertEqual(request.get_header("X-goog-api-key"), "fixture-secret")
                self.assertIsNone(request.get_header("Authorization"))
        wrong, _ = self.probe(url, "gemini-fixture-new", payload)
        self.assertEqual(wrong.reason, "model_mismatch")
        payload["models"][0]["supportedGenerationMethods"] = None
        malformed, _ = self.probe(url, "gemini-fixture", payload)
        self.assertFalse(malformed.ok)

    def test_gemini_generation_keeps_credentials_out_of_every_request_url(self):
        import io
        from urllib.parse import parse_qs, urlsplit
        from blackchpok_ide import llm_client

        key = "synthetic-key-must-stay-in-header"
        answer = json.dumps({"candidates": [{"content": {"parts": [{"text": "fixture answer"}]},
                                               "finishReason": "STOP"}]}).encode()
        for mode in ("plain", "stream", "stream_fallback"):
            with self.subTest(mode=mode):
                client = llm_client.LLMClient("https://generativelanguage.googleapis.com/v1beta",
                    model="gemini-fixture", api_key=key, timeout=7)
                bodies = ([answer] if mode == "plain" else
                          [b"data: " + answer + b"\n\n"] if mode == "stream" else
                          [b"", answer])
                with patch.object(llm_client.urllib.request, "urlopen",
                                  side_effect=[io.BytesIO(body) for body in bodies]) as opened:
                    method = client.chat if mode == "plain" else client.chat_stream
                    result = method([{"role": "user", "content": "synthetic prompt"}])
                self.assertEqual(result.content, "fixture answer")
                self.assertEqual(opened.call_count, len(bodies))
                for index, call in enumerate(opened.call_args_list):
                    request = call.args[0]
                    self.assertNotIn(key, request.full_url)
                    streaming = mode != "plain" and index == 0
                    self.assertEqual(parse_qs(urlsplit(request.full_url).query),
                                     {"alt": ["sse"]} if streaming else {})
                    self.assertEqual(request.get_header("X-goog-api-key"), key)
                    self.assertIsNone(request.get_header("Authorization"))
                    self.assertEqual(call.kwargs["timeout"], 7)

    def test_selected_provider_paths_survive_config_and_client_normalisation(self):
        from blackchpok_ide.config import LLMSettings
        from blackchpok_ide.llm_client import LLMClient

        cases = (
            ("http://localhost:11434", "http://localhost:11434/v1"),
            ("https://api.anthropic.com", "https://api.anthropic.com/v1"),
            ("https://generativelanguage.googleapis.com", "https://generativelanguage.googleapis.com/v1beta"),
            ("https://generativelanguage.googleapis.com/v1beta", "https://generativelanguage.googleapis.com/v1beta"),
            ("https://generativelanguage.googleapis.com/v1beta/openai", "https://generativelanguage.googleapis.com/v1beta/openai"),
            ("https://fixture.example/custom/gateway", "https://fixture.example/custom/gateway"),
            ("native://blackchpok", "native://blackchpok"),
        )
        for raw, expected in cases:
            with self.subTest(raw=raw):
                self.assertEqual(LLMSettings(base_url=raw).normalise().base_url, expected)
                self.assertEqual(LLMClient(raw).base_url, expected)


class RuntimeStartupTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        patched = patch.object(runtime, "runtime_dir", return_value=self.root)
        patched.start()
        self.addCleanup(patched.stop)

    def test_cancelled_wait_stops_only_its_actual_owned_process(self):
        owned = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(30)"])
        unrelated = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(30)"])
        for process in (owned, unrelated):
            self.addCleanup(self.stop_process, process)
        server = runtime.LocalServer(runtime.ServerConfig("fixture.gguf", alias="fixture-model"))
        server.process = owned
        with patch.object(runtime, "forget_process"):
            result = server.wait_readiness(should_stop=lambda: True)
        self.assertEqual(result.status, "cancelled")
        self.assertIsNotNone(owned.poll())
        self.assertIsNone(unrelated.poll())

    @staticmethod
    def stop_process(process):
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=5)

    def test_cancel_before_launch_creates_no_process_or_runtime(self):
        with patch.object(runtime, "LocalServer") as factory:
            result = runtime.launch_with_readiness(self.root / "model.gguf",
                                                   should_stop=lambda: True)
        self.assertEqual(result.status, "cancelled")
        factory.assert_not_called()

    def test_cancel_after_launch_does_not_attempt_another_gpu_plan(self):
        stop = threading.Event()
        owned = SimpleNamespace()
        server = Mock(process=owned)
        def wait(**kwargs):
            stop.set()
            return runtime.ModelReadiness(reason="startup_failed", detail="out of memory")
        server.wait_readiness.side_effect = wait
        plan = Mock(summary=Mock(return_value="fixture plan"))
        with patch.object(runtime, "LocalServer", return_value=server) as factory, \
                patch.object(runtime, "recovery_steps", return_value=[plan, plan]), \
                patch.object(runtime, "free_port", return_value=12345):
            result = runtime.launch_with_readiness(self.root / "model.gguf", choice=Mock(),
                                                   should_stop=stop.is_set)
        self.assertEqual(result.status, "cancelled")
        self.assertEqual(factory.call_count, 1)
        server.stop.assert_called_once()

    def test_native_readiness_requires_loaded_exact_model_and_actual_context(self):
        engine = SimpleNamespace(loaded=True, model_path=str(self.root / "model.gguf"),
                                 context=SimpleNamespace(n_ctx=8192))
        native = SimpleNamespace(engine=engine)
        self.assertTrue(runtime.native_readiness(native, model="model").ok)
        self.assertFalse(runtime.native_readiness(native, model="model-v2").ok)
        engine.context.n_ctx = 0
        self.assertFalse(runtime.native_readiness(native, model="model").ok)
        engine.context.n_ctx = 8192
        engine.loaded = False
        self.assertFalse(runtime.native_readiness(native, model="model").ok)

    def test_keeper_requires_observed_state_and_propagates_typed_failure(self):
        start = Mock(return_value=runtime.StartupResult(reason="startup_failed"))
        keeper = power.ModelKeeper(start_provider=start)
        keeper.tracker.last_touch = 1.0
        result = keeper.reload_result()
        self.assertFalse(result.ok)
        self.assertEqual(result.reason, "startup_failed")
        self.assertEqual(keeper.tracker.last_touch, 1.0)
        start.return_value = runtime.StartupResult(True, "ready", "ready")
        self.assertFalse(keeper.reload())  # A callback claim is not a loaded engine.

    def test_idle_keeper_rechecks_touch_and_never_claims_failed_release(self):
        native = SimpleNamespace(loaded=True, try_unload_idle_model=Mock(return_value=False))
        server = SimpleNamespace(running=True, stop=Mock())
        keeper = power.ModelKeeper(native_provider=lambda: native, server_provider=lambda: server)
        keeper.tracker.last_touch = 1.0
        self.assertFalse(keeper.poll(busy=False, autonomous=False, expected_touch=0.0))
        native.try_unload_idle_model.assert_not_called()
        with keeper._reload_lock:
            self.assertFalse(keeper.poll(busy=False, autonomous=False, expected_touch=1.0))
        self.assertFalse(keeper.poll(busy=False, autonomous=False, expected_touch=1.0))
        server.stop.assert_not_called()
        self.assertEqual(keeper.tracker.unload_count, 0)
        def release():
            native.loaded = False
            return True
        native.try_unload_idle_model.side_effect = release
        self.assertTrue(keeper.poll(busy=False, autonomous=False, expected_touch=1.0))
        self.assertEqual(keeper.tracker.unload_count, 1)
        # An external stop callback returning does not prove the process exited.
        self.assertFalse(keeper.unload())
        self.assertEqual(keeper.tracker.unload_count, 1)

    def test_native_idle_unload_fences_pending_requests_and_lifetime(self):
        from contextlib import nullcontext
        from blackchpok_ide.native import api
        from blackchpok_ide.native.engine import NativeEngine, EngineError
        engine = Mock(spec=NativeEngine)
        engine.loaded = True
        engine._model_access.return_value = nullcontext()
        runtime_ = api.NativeRuntime(manager=Mock(), engine=engine)
        runtime_._embedder = object()
        ticket = runtime_._enter("fixture")
        self.assertFalse(runtime_.try_unload_idle_model())
        engine._model_access.assert_not_called()
        runtime_._leave()
        engine._model_access.side_effect = EngineError("busy")
        self.assertFalse(runtime_.try_unload_idle_model())
        engine._unload_locked.assert_not_called()
        engine._model_access.side_effect = None
        def release():
            engine.loaded = False
            return True
        engine._unload_locked.side_effect = release
        self.assertTrue(runtime_.try_unload_idle_model())
        self.assertIsNone(runtime_._embedder)
        self.assertFalse(runtime_.try_unload_idle_model())
        engine._unload_locked.assert_called_once()

    def test_keeper_propagates_cancellation_to_provider_without_resetting_idle(self):
        stop = threading.Event()
        def start(*, should_stop):
            self.assertIs(should_stop.__self__, stop)
            stop.set()
            return runtime.StartupResult(status="cancelled", reason="cancelled")
        keeper = power.ModelKeeper(start_provider=start)
        keeper.tracker.last_touch = 1.0
        result = keeper.reload_result(should_stop=stop.is_set)
        self.assertEqual(result.status, "cancelled")
        self.assertEqual(keeper.tracker.last_touch, 1.0)

    def test_native_bootstrap_does_not_require_standalone_server(self):
        settings = SimpleNamespace(llm=SimpleNamespace(base_url="native://blackchpok", model="model"),
            engine=SimpleNamespace(managed=True, native=True, model_path="model.gguf"))
        plan = auto_setup.describe_model_setup(settings, engine_installed=False,
            native_available=True, local_models=["model.gguf"], server_alive=False)
        self.assertEqual(plan.action, "native-ready")
        settings.llm.base_url = "http://127.0.0.1:1234/v1"
        plan = auto_setup.describe_model_setup(settings, engine_installed=True,
            native_available=True, local_models=["model.gguf"], server_alive=False)
        self.assertEqual(plan.action, "external-unavailable")
        self.assertEqual(plan.base_url, settings.llm.base_url)

    def test_owned_server_matching_never_uses_wrong_key_or_foreign_service(self):
        server = SimpleNamespace(running=True, base_url="http://127.0.0.1:8081/v1",
            config=SimpleNamespace(alias="model", model_path="model.gguf", api_key="fixture-key"))
        selected = runtime.RuntimeSelection("http://127.0.0.1:8080/v1", "model", "fixture-key")
        self.assertIs(runtime.owned_server_for(selected, [server]), server)
        self.assertIsNone(runtime.owned_server_for(runtime.RuntimeSelection(
            selected.base_url, "model-v2", "fixture-key"), [server]))
        self.assertIsNone(runtime.owned_server_for(runtime.RuntimeSelection(
            selected.base_url, "model", "different-key"), [server]))
        self.assertIsNone(runtime.owned_server_for(runtime.RuntimeSelection(
            "https://provider.invalid/v1", "model", "fixture-key"), [server]))
        self.assertNotIn("fixture-key", repr(selected))


class RuntimeDispatchTests(unittest.TestCase):
    def make_runner(self, base_url="http://127.0.0.1:8080/v1"):
        from blackchpok_ide.agent import AgentRunner
        from blackchpok_ide.config import LLMSettings
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        runner = AgentRunner.__new__(AgentRunner)
        runner.workspace = Path(temporary.name)
        runner.session = SimpleNamespace(add_user=Mock())
        runner.llm_settings = LLMSettings(base_url=base_url, model="fixture-model")
        runner.agent_settings = SimpleNamespace(offline_fallback=True)
        runner.mcp_manager = None
        runner.tools_enabled = True
        runner._cancel = threading.Event()
        runner._emit = Mock()
        runner._finish_turn = Mock()
        runner._loop = Mock()
        runner._offline = Mock()
        runner._retry_once = Mock()
        runner._prepare_native_context = Mock()
        runner._observations = []
        runner._error = ""
        return runner

    def test_preparation_failure_cannot_use_model_or_executable_offline_fallback(self):
        runner = self.make_runner()
        runner.prepare_runtime = Mock(return_value=runtime.ModelReadiness(reason="authentication_failed"))
        client = SimpleNamespace(base_url=runner.llm_settings.base_url)
        with patch("blackchpok_ide.agent.LLMClient", return_value=client):
            runner._run("Create main.py")
        runner.prepare_runtime.assert_called_once()
        runner._loop.assert_not_called()
        runner._offline.assert_not_called()
        runner._retry_once.assert_not_called()
        runner._finish_turn.assert_called_once_with(False, operation_context=None)
        self.assertTrue(runner._error)

    def test_unavailable_mcp_catalog_does_not_abort_runtime_preparation(self):
        runner = self.make_runner()
        runner.mcp_manager = Mock()
        runner.mcp_manager.capture_turn_routes.side_effect = RuntimeError("synthetic catalog failure")
        runner.prepare_runtime = Mock(return_value=runtime.ModelReadiness(reason="authentication_failed"))
        with patch("blackchpok_ide.agent.LLMClient", return_value=SimpleNamespace(
                base_url=runner.llm_settings.base_url)):
            runner._run("Create main.py")
        runner.mcp_manager.capture_turn_routes.assert_called_once_with()
        runner.prepare_runtime.assert_called_once()
        runner._loop.assert_not_called()
        runner._offline.assert_not_called()
        self.assertIsNone(runner._mcp_turn_routes)

    def test_native_load_failure_cannot_enter_recovery_or_offline_dispatch(self):
        from blackchpok_ide.llm_client import LLMError
        runner = self.make_runner("native://blackchpok")
        runner.prepare_runtime = Mock()
        runner._prepare_native_context.side_effect = LLMError("synthetic load failure")
        with patch("blackchpok_ide.agent.LLMClient", return_value=SimpleNamespace(
                base_url=runner.llm_settings.base_url)):
            runner._run("Create main.py")
        runner.prepare_runtime.assert_not_called()
        runner._offline.assert_not_called()
        runner._retry_once.assert_not_called()
        runner._finish_turn.assert_called_once_with(False, operation_context=None)

    def test_native_blank_selection_accepts_only_the_resolved_default(self):
        runner = self.make_runner("native://blackchpok")
        runner.llm_settings.model = ""
        original = runtime.RuntimeSelection.capture(runner.llm_settings)
        resolved_model = str(runner.workspace / "resolved-model.gguf")
        runner.prepare_runtime = Mock(return_value=runtime.ModelReadiness(
            True, "ready", "ready", resolved_model, original.base_url, 4096, True))
        runner._route_conversation = Mock(return_value=True)
        client = SimpleNamespace(base_url=original.base_url, model=resolved_model,
                                 _use_embedded_default_model=lambda: True)
        with patch("blackchpok_ide.agent.LLMClient", return_value=client), \
                patch("blackchpok_ide.agent.semantic_router.standalone_probe", return_value=None), \
                patch("blackchpok_ide.agent.semantic_router.conversational", return_value=True):
            runner._run("hello", runtime_selection=original)
        accepted = runtime.RuntimeSelection(original.base_url, resolved_model, original.api_key)
        self.assertEqual(runner.prepare_runtime.call_args.args[0], accepted)
        self.assertEqual(runner._turn_runtime_selection, accepted)
        self.assertEqual(runner._error, "")
        runner._route_conversation.assert_called_once_with(client)
        runner._finish_turn.assert_called_once_with(True, operation_context=None)

    def test_native_default_resolution_cannot_adopt_changed_credentials(self):
        runner = self.make_runner("native://blackchpok")
        runner.llm_settings.model = ""
        original = runtime.RuntimeSelection.capture(runner.llm_settings)
        runner.prepare_runtime = Mock()
        def resolve():
            runner.llm_settings.api_key = "new-fixture-key"
            return True
        client = SimpleNamespace(base_url=original.base_url, model="resolved-model.gguf",
                                 _use_embedded_default_model=resolve)
        with patch("blackchpok_ide.agent.LLMClient", return_value=client):
            runner._run("hello", runtime_selection=original)
        self.assertEqual(runner.llm_settings.model, "")
        runner.prepare_runtime.assert_not_called()
        runner._prepare_native_context.assert_not_called()
        runner._offline.assert_not_called()
        runner._finish_turn.assert_called_once_with(False, operation_context=None)

    def test_changed_selection_is_rejected_before_client_or_tools(self):
        runner = self.make_runner()
        old = runtime.RuntimeSelection.capture(runner.llm_settings)
        runner.llm_settings.api_key = "new-fixture-key"
        runner.prepare_runtime = Mock()
        with patch("blackchpok_ide.agent.LLMClient") as client:
            runner._run("Create main.py", runtime_selection=old)
        client.assert_not_called()
        runner.prepare_runtime.assert_not_called()
        runner._offline.assert_not_called()
        runner._finish_turn.assert_called_once_with(False, operation_context=None)

    def test_ui_before_send_does_not_wait_for_model_loading(self):
        from blackchpok_ide.main_window import BlackChpokIDE
        window = SimpleNamespace(model_keeper=SimpleNamespace(touch=Mock()),
                                 _wake_model_if_needed=Mock())
        BlackChpokIDE._before_agent_request(window)
        window.model_keeper.touch.assert_called_once()
        window._wake_model_if_needed.assert_not_called()

    def test_model_change_during_retry_wait_cannot_use_the_old_client(self):
        from blackchpok_ide.agent import AgentRunner
        runner = self.make_runner()
        runner.prepare_runtime = Mock()
        runner._turn_runtime_selection = runtime.RuntimeSelection.capture(runner.llm_settings)
        def wait(_seconds):
            runner.llm_settings.api_key = "changed-fixture-key"
            return False
        runner._cancel = SimpleNamespace(is_set=lambda: False, wait=wait)
        self.assertFalse(AgentRunner._retry_once(runner, Mock()))
        runner._loop.assert_not_called()
        self.assertTrue(runner._error)

    def test_recovery_refuses_new_selection_in_an_old_turn(self):
        from blackchpok_ide.agent import AgentRunner
        runner = self.make_runner()
        runner.prepare_runtime = Mock()
        runner._turn_runtime_selection = runtime.RuntimeSelection.capture(runner.llm_settings)
        runner.llm_settings.model = "new-fixture-model"
        self.assertFalse(AgentRunner._recover_server_url(runner, Mock()))
        runner.prepare_runtime.assert_not_called()

    def test_stale_model_tool_cannot_claim_or_execute_and_keeps_prior_artifacts(self):
        from blackchpok_ide.agent import AgentRunner
        runner = self.make_runner()
        runner.prepare_runtime = Mock()
        runner._turn_runtime_selection = runtime.RuntimeSelection.capture(runner.llm_settings)
        runner._operation_session = Mock()
        runner.registry = Mock()
        original = {"existing.txt": object()}
        runner._project_artifacts = dict(original)
        runner.llm_settings.model = "new-fixture-model"
        result = AgentRunner.call_tool(runner, "write_file", {"path": "new.txt", "content": "blocked"})
        self.assertFalse(result.ok)
        self.assertEqual(result.code, "cancelled")
        self.assertTrue(result.details["not_executed"])
        self.assertEqual(result.details["runtime_blocked"], "selection_changed")
        runner._operation_session.begin.assert_not_called()
        runner.registry.call.assert_not_called()
        self.assertEqual(runner._project_artifacts, original)
        self.assertTrue(runner._cancel.is_set())


class RuntimeAdoptionTests(unittest.TestCase):
    def setUp(self):
        from blackchpok_ide.config import LLMSettings
        self.selected = runtime.RuntimeSelection("http://127.0.0.1:8080/v1", "fixture-model", "")
        self.server = SimpleNamespace(running=True, base_url="http://127.0.0.1:8081/v1",
            config=SimpleNamespace(alias="fixture-model", model_path="fixture-model.gguf",
                                   api_key="", port=8081))
        self.ready = runtime.ModelReadiness(True, "ready", "ready", "fixture-model",
                                            self.server.base_url, 4096, True)
        self.window = SimpleNamespace(
            settings=SimpleNamespace(llm=LLMSettings(base_url=self.selected.base_url,
                model=self.selected.model, api_key=self.selected.api_key),
                engine=SimpleNamespace(ctx_size=0), save=Mock()),
            _apply_context_limit=Mock(), _invalidate_model_state=Mock(),
            refresh_agent_vision=Mock(), _closing=False)

    def test_owned_adoption_preserves_even_an_explicit_empty_key(self):
        from blackchpok_ide.main_window import BlackChpokIDE
        result = BlackChpokIDE._adopt_runtime_result(self.window, self.selected, self.ready,
                                                   server=self.server, model_path="fixture-model.gguf")
        self.assertTrue(result.ok)
        self.assertEqual(self.window.settings.llm.api_key, "")
        self.assertEqual(self.window.settings.llm.base_url, self.server.base_url)
        self.assertEqual(self.window.settings.engine.ctx_size, 4096)

    def test_late_worker_result_cannot_overwrite_a_new_selection(self):
        from blackchpok_ide.main_window import BlackChpokIDE
        scheduled = threading.Event()
        callbacks = []
        result = []
        def enqueue(callback):
            callbacks.append(callback)
            scheduled.set()
        self.window._ui_call = enqueue
        worker = threading.Thread(target=lambda: result.append(
            BlackChpokIDE._adopt_runtime_result(self.window, self.selected, self.ready,
                                               server=self.server)), daemon=True)
        worker.start()
        self.assertTrue(scheduled.wait(2))
        self.window.settings.llm.base_url = "https://selected.invalid/v1"
        self.window.settings.llm.api_key = "new-fixture-key"
        callbacks[0]()  # Tk consumes the earlier result after the new selection.
        worker.join(2)
        self.assertFalse(worker.is_alive())
        self.assertEqual(result[0].reason, "selection_changed")
        self.assertEqual(self.window.settings.llm.base_url, "https://selected.invalid/v1")
        self.assertEqual(self.window.settings.llm.api_key, "new-fixture-key")
        self.window.settings.save.assert_not_called()

    def test_cancelled_wait_fences_a_later_ui_acknowledgement(self):
        from blackchpok_ide.main_window import BlackChpokIDE
        queued = threading.Event()
        cancelled = threading.Event()
        callbacks = []
        results = []
        def enqueue(callback):
            callbacks.append(callback)
            queued.set()
        self.window._ui_call = enqueue
        worker = threading.Thread(target=lambda: results.append(
            BlackChpokIDE._adopt_runtime_result(self.window, self.selected, self.ready,
                server=self.server, should_stop=cancelled.is_set)), daemon=True)
        worker.start()
        self.assertTrue(queued.wait(2))
        cancelled.set()
        worker.join(2)
        self.assertFalse(worker.is_alive())
        self.assertEqual(results[0].status, "cancelled")
        callbacks[0]()
        self.assertEqual(self.window.settings.llm.base_url, self.selected.base_url)
        self.window.settings.save.assert_not_called()


if __name__ == "__main__":
    unittest.main()


class NativeProviderImageTests(unittest.TestCase):
    @staticmethod
    def message(url):
        return {"role":"user","content":[{"type":"image_url","image_url":{"url":url}}]}

    def test_valid_inline_image_preserves_payload(self):
        from blackchpok_ide import provider_adapters as p
        messages=[self.message("data:image/png;base64,YWJj")]
        a=p.anthropic_payload(messages,model="fixture",max_tokens=16)
        g=p.gemini_payload(messages)
        self.assertEqual(a["messages"][0]["content"][0]["source"]["data"],"YWJj")
        self.assertEqual(g["contents"][0]["parts"][0]["inline_data"]["data"],"YWJj")

    def test_invalid_attachments_never_silently_disappear(self):
        from blackchpok_ide import provider_adapters as p
        for url in ("https://fixture.invalid/a.png","data:image/png,abc",
                    "data:image/png;base64,%%%","data:image/png;base64,",
                    "data:text/plain;base64,YWJj"):
            for builder in (lambda m:p.anthropic_payload(m,model="fixture",max_tokens=16),
                            p.gemini_payload):
                with self.subTest(url=url), self.assertRaises(p.InlineImageError):
                    builder([self.message(url)])

    def test_native_image_budget_spans_conversation(self):
        from blackchpok_ide import provider_adapters as p
        messages=[self.message("data:image/png;base64,YWJj") for _ in range(2)]
        for builder in (lambda m:p.anthropic_payload(m,model="fixture",max_tokens=16),
                        p.gemini_payload):
            with patch.object(p,"MAX_INLINE_TOTAL_BYTES",5):
                with self.assertRaises(p.InlineImageError):
                    builder(messages)
            with patch.object(p,"MAX_INLINE_IMAGES",1):
                with self.assertRaises(p.InlineImageError):
                    builder(messages)

    def test_invalid_native_image_is_refused_before_network(self):
        from blackchpok_ide import llm_client
        for base in ("https://api.anthropic.com/v1",
                     "https://generativelanguage.googleapis.com/v1beta"):
            client=llm_client.LLMClient(base,model="fixture",api_key="fixture")
            for method in (client.chat,client.chat_stream):
                with patch.object(llm_client.urllib.request,"urlopen") as opened:
                    with self.assertRaises(llm_client.LLMError):
                        method([self.message("data:image/png;base64,%%%")])
                    opened.assert_not_called()


class ImagePreparationSafetyTests(unittest.TestCase):
    @staticmethod
    def png(width,height,plain,*,interlace=0):
        import struct
        import zlib
        def chunk(tag,data):
            return struct.pack(">I",len(data))+tag+data+struct.pack(">I",zlib.crc32(tag+data)&0xffffffff)
        return (b"\x89PNG\r\n\x1a\n"+chunk(b"IHDR",struct.pack(">IIBBBBB",width,height,8,2,0,0,interlace))
                +chunk(b"IDAT",zlib.compress(plain))+chunk(b"IEND",b""))

    def test_png_decode_rejects_overlong_and_truncated_pixel_streams(self):
        from blackchpok_ide import screenshot as s
        for plain in (b"\0"*5,b"\0"*3,b"\x05\0\0\0"):
            self.assertIsNone(s.decode_png(self.png(1,1,plain)))
        self.assertEqual(s.decode_png(self.png(1,1,b"\0\x01\x02\x03")),(1,1,b"\x03\x02\x01\xff"))

    def test_png_geometry_and_crc_before_decompression(self):
        from blackchpok_ide import screenshot as s
        with patch.object(s.zlib,"decompressobj") as decoder:
            self.assertIsNone(s.decode_png(self.png(100000,100000,b"x")))
            self.assertIsNone(s.decode_png(self.png(1,1,b"\0"*4,interlace=1)))
            bad=bytearray(self.png(1,1,b"\0"*4))
            bad[-1]^=1
            self.assertIsNone(s.decode_png(bytes(bad)))
            decoder.assert_not_called()

    def test_small_geometry_reduction_does_not_read_past_buffer(self):
        from blackchpok_ide import screenshot as s
        result=s.shrink_png(4,4,b"\xff"*64,step=8)
        self.assertEqual(result,(1,1,b"\xff"*4))

    def test_attachment_reduction_never_overwrites_sibling(self):
        import random
        from blackchpok_ide import llm_client,screenshot
        with tempfile.TemporaryDirectory() as folder:
            path=Path(folder)/"photo.png"
            sibling=path.with_name("photo.small.png")
            sibling.write_bytes(b"keep")
            raw=screenshot.to_png(32,32,random.Random(42).randbytes(32*32*4))
            path.write_bytes(raw)
            result=llm_client.image_message("fixture",[path],limit_mb=0.001)
            self.assertEqual(result["content"][1]["type"],"image_url")
            self.assertEqual(sibling.read_bytes(),b"keep")
            self.assertEqual(path.read_bytes(),raw)

    def test_attachment_read_and_output_limits_fail_explicitly(self):
        from blackchpok_ide import llm_client, screenshot
        with tempfile.TemporaryDirectory() as folder:
            path=Path(folder)/"fixture.png"
            path.write_bytes(b"x"*128)
            with patch.object(screenshot,"MAX_PNG_BYTES",64):
                with self.assertRaises(llm_client.LLMError):
                    llm_client.image_message("",[path])
            with self.assertRaises(llm_client.LLMError):
                llm_client.image_message("",[path],limit_mb=0.00001)
            with self.assertRaises(llm_client.LLMError):
                llm_client.image_message("",[path.with_name("missing.png")])


class SharedImageAdmissionTests(unittest.TestCase):
    def test_openai_and_embedded_reject_invalid_images_before_dispatch(self):
        from blackchpok_ide import llm_client
        message=NativeProviderImageTests.message("data:image/png;base64,%%%")
        for endpoint in ("http://127.0.0.1:8080/v1","native://blackchpok"):
            client=llm_client.LLMClient(endpoint,model="fixture")
            with patch.object(client,"_chat_embedded") as embedded, \
                    patch.object(client,"_stream_embedded") as streaming, \
                    patch.object(llm_client.urllib.request,"urlopen") as opened:
                for method in (client.chat,client.chat_stream):
                    with self.assertRaises(llm_client.AttachmentError):
                        method([message])
                embedded.assert_not_called()
                streaming.assert_not_called()
                opened.assert_not_called()

    def test_no_image_role_silently_discarded_by_native_adapters(self):
        from blackchpok_ide import provider_adapters as p
        message=NativeProviderImageTests.message("data:image/png;base64,YWJj")
        for role in ("system","tool"):
            message["role"]=role
            for builder in (lambda m:p.anthropic_payload(m,model="fixture",max_tokens=16),
                            p.gemini_payload):
                with self.assertRaises(p.InlineImageError):
                    builder([message])

    def test_agent_preserves_image_only_request_and_refuses_missing_image(self):
        from blackchpok_ide import agent,llm_client,screenshot
        with tempfile.TemporaryDirectory() as folder:
            path=Path(folder)/"image.png"
            path.write_bytes(screenshot.to_png(1,1,b"\xff"*4))
            messages=[{"role":"user","content":""}]
            result=agent._attach_images(messages,[str(path)])
            self.assertEqual(result[0]["content"][0]["type"],"image_url")
            self.assertEqual(messages[0]["content"],"")
            with self.assertRaises(llm_client.AttachmentError):
                agent._attach_images(messages,[str(path.with_name("missing.png"))])
            with self.assertRaises(llm_client.AttachmentError):
                agent._attach_images([], [str(path)])

    def test_failed_preparation_retains_pending_images(self):
        from blackchpok_ide import agent,llm_client
        with tempfile.TemporaryDirectory() as folder:
            session=agent.AgentSession(SimpleNamespace(),Path(folder))
            session.messages=[{"role":"user","content":"fixture"}]
            session.pending_images=[str(Path(folder)/"missing.png")]
            with patch.object(session,"trim"), \
                    patch.object(session,"system_message",return_value={"role":"system","content":""}), \
                    patch.object(session,"context_tail",return_value=None):
                with self.assertRaises(llm_client.AttachmentError):
                    session.build()
            self.assertEqual(session.pending_images,[str(Path(folder)/"missing.png")])


class TurnImageOwnershipTests(unittest.TestCase):
    def session(self,root):
        from blackchpok_ide import agent
        session=agent.AgentSession(SimpleNamespace(),root)
        session.messages=[{"role":"user","content":"original"}]
        for name,value in (("trim",None),("system_message",{"role":"system","content":""}),("context_tail",None)):
            mocked=patch.object(session,name,return_value=value)
            mocked.start()
            self.addCleanup(mocked.stop)
        return session

    def test_acknowledgment_keeps_bytes_only_for_current_turn(self):
        from blackchpok_ide import screenshot
        with tempfile.TemporaryDirectory() as folder:
            root=Path(folder)
            path=root/"image.png"
            path.write_bytes(screenshot.to_png(1,1,b"\xff"*4))
            session=self.session(root)
            session.pending_images=[str(path)]
            first=session.build()
            self.assertEqual(session.pending_images,[str(path)])
            session.acknowledge_images()
            self.assertEqual(session.pending_images,[])
            path.unlink()
            session.messages.append({"role":"assistant","content":"next"})
            self.assertEqual(session.build()[1]["content"],first[1]["content"])
            self.assertEqual(session.snapshot()[0]["content"],"original")
            session.finish_image_turn()
            self.assertEqual(session.build()[1]["content"],"original")

    def test_chat_reset_and_restore_clear_pending_images(self):
        with tempfile.TemporaryDirectory() as folder:
            for method in ("reset","restore"):
                session=self.session(Path(folder))
                session.pending_images=["old.png"]
                session._image_parts={"old.png":[{"type":"image_url"}]}
                if method=="reset":
                    session.reset()
                else:
                    session.restore([])
                self.assertEqual(session.pending_images,[])
                self.assertEqual(session._image_parts,{})

    def test_missing_original_message_cannot_retarget_image(self):
        from blackchpok_ide import screenshot,llm_client
        with tempfile.TemporaryDirectory() as folder:
            root=Path(folder)
            path=root/"image.png"
            path.write_bytes(screenshot.to_png(1,1,b"\xff"*4))
            session=self.session(root)
            session.pending_images=[str(path)]
            session.build()
            session.messages=[{"role":"user","content":"different"}]
            with self.assertRaises(llm_client.AttachmentError):
                session.build()

    def test_unacknowledged_tool_capture_does_not_cross_turn(self):
        with tempfile.TemporaryDirectory() as folder:
            session=self.session(Path(folder))
            session.pending_images=["draft.png","capture.png"]
            session._capture_images.add("capture.png")
            session.finish_image_turn()
            self.assertEqual(session.pending_images,["draft.png"])


class GeminiContinuationTests(unittest.TestCase):
    def test_native_function_signature_and_identity_roundtrip(self):
        from blackchpok_ide import provider_adapters as p
        response={"candidates":[{"content":{"parts":[
            {"functionCall":{"name":"read_file","args":{"path":"a.py"},"id":"call_42"},
             "thoughtSignature":"opaque-provider-signature"},
            {"functionCall":{"name":"read_file","args":{"path":"b.py"},"id":"real-2"}}
        ]},"finishReason":"STOP"}]}
        content,calls,reason,thought=p.gemini_result_split(response)
        messages=[{"role":"user","content":"inspect"},
                  {"role":"assistant","content":content,"tool_calls":calls},
                  {"role":"tool","name":"read_file","tool_call_id":"call_42","content":"A"},
                  {"role":"tool","name":"read_file","tool_call_id":"real-2","content":"B"}]
        result=p.gemini_payload(messages)["contents"]
        self.assertEqual(result[1]["parts"],response["candidates"][0]["content"]["parts"])
        self.assertEqual([part["functionResponse"]["id"] for part in result[2]["parts"]],["call_42","real-2"])

    def test_synthetic_id_not_sent_as_native_identity(self):
        from blackchpok_ide import provider_adapters as p
        response={"candidates":[{"content":{"parts":[{"functionCall":{"name":"read_file","args":{}}}]}}]}
        _,calls,_,_=p.gemini_result_split(response)
        result=p.gemini_payload([{"role":"assistant","content":"","tool_calls":calls},
                                 {"role":"tool","name":"read_file","tool_call_id":calls[0]["id"],"content":"ok"}])["contents"]
        self.assertNotIn("id",result[0]["parts"][0]["functionCall"])
        self.assertNotIn("thoughtSignature",result[0]["parts"][0])
        self.assertNotIn("id",result[1]["parts"][0]["functionResponse"])

    def test_no_recursive_signature_injection_into_other_provider_arguments(self):
        from blackchpok_ide import llm_client
        client=llm_client.LLMClient("http://127.0.0.1:8080/v1",model="fixture")
        payload={"messages":[{"role":"assistant","tool_calls":[{"id":"fixture","function":{"name":"fixture","arguments":"{}"}}]}],
                 "nested":{"tool_calls":[{"arbitrary":"data"}]}}
        original=json.loads(json.dumps(payload))
        with patch.object(llm_client.urllib.request,"urlopen") as opened:
            client._open("http://127.0.0.1:8080/v1/chat/completions",payload)
            self.assertEqual(json.loads(opened.call_args.args[0].data),original)
        self.assertEqual(payload,original)

    def test_stream_keeps_explicit_call_prefix_identity(self):
        import io
        from blackchpok_ide import llm_client
        client=llm_client.LLMClient("https://generativelanguage.googleapis.com/v1beta",model="fixture")
        response={"candidates":[{"content":{"parts":[{"functionCall":{"name":"read_file","args":{},"id":"call_42"},"thoughtSignature":"fixture"}]},"finishReason":"STOP"}]}
        with patch.object(llm_client.urllib.request,"urlopen",return_value=io.BytesIO(("data: "+json.dumps(response)+"\n\n").encode())):
            result=client.chat_stream([{"role":"user","content":"inspect"}])
        self.assertEqual(result.tool_calls[0]["id"],"call_42")
        self.assertEqual(result.tool_calls[0]["extra_content"]["google"]["thought_signature"],"fixture")


class GeminiScopedMetadataTests(unittest.TestCase):
    def test_provider_switch_strips_metadata_without_mutating_history(self):
        from blackchpok_ide import llm_client
        old=llm_client.LLMClient("https://generativelanguage.googleapis.com/v1beta/openai",model="gemini-a")
        call={"id":"call_1","function":{"name":"read_file","arguments":"{}"},
              "_chpok_gemini_scope":old._gemini_scope(),
              "extra_content":{"google":{"thought_signature":"opaque"},"other":{"keep":True}}}
        messages=[{"role":"assistant","tool_calls":[call]}]
        same=old._scoped_messages(messages)[0]["tool_calls"][0]
        self.assertEqual(same["extra_content"]["google"]["thought_signature"],"opaque")
        self.assertNotIn("_chpok_gemini_scope",same)
        for client in (llm_client.LLMClient("https://generativelanguage.googleapis.com/v1beta/openai",model="gemini-b"),
                       llm_client.LLMClient("https://generativelanguage.googleapis.com/v1beta",model="gemini-a"),
                       llm_client.LLMClient("http://127.0.0.1:8080/v1",model="gemini-a")):
            scoped=client._scoped_messages(messages)[0]["tool_calls"][0]
            self.assertNotIn("google",scoped["extra_content"])
            self.assertEqual(scoped["extra_content"]["other"],{"keep":True})
        self.assertEqual(call["extra_content"]["google"]["thought_signature"],"opaque")

    def test_openai_compatible_plain_reply_retains_scoped_signature(self):
        from blackchpok_ide import llm_client
        client=llm_client.LLMClient("https://generativelanguage.googleapis.com/v1beta/openai",model="fixture")
        response={"choices":[{"message":{"tool_calls":[{"id":"a","function":{"name":"read_file","arguments":"{}"},"extra_content":{"google":{"thought_signature":"opaque"}}}]},"finish_reason":"tool_calls"}]}
        with patch.object(client,"_request",return_value=response):
            result=client.chat([{"role":"user","content":"fixture"}])
        self.assertEqual(result.tool_calls[0]["_chpok_gemini_scope"],client._gemini_scope())
        self.assertEqual(client._scoped_messages([result.message()])[0]["tool_calls"][0]["extra_content"]["google"]["thought_signature"],"opaque")
        plain=llm_client._parse_plain(json.dumps(response),gemini_scope=client._gemini_scope())
        self.assertEqual(plain.tool_calls[0]["extra_content"]["google"]["thought_signature"],"opaque")

    def test_unscoped_signature_never_reaches_provider(self):
        from blackchpok_ide import llm_client
        client=llm_client.LLMClient("https://generativelanguage.googleapis.com/v1beta/openai",model="fixture")
        message={"role":"assistant","tool_calls":[{"id":"a","extra_content":{"google":{"thought_signature":"old"}}}]}
        self.assertNotIn("extra_content",client._scoped_messages([message])[0]["tool_calls"][0])

    def test_simple_stream_checks_images_before_request(self):
        from blackchpok_ide import llm_client
        client=llm_client.LLMClient("http://127.0.0.1:8080/v1",model="fixture")
        with patch.object(llm_client.urllib.request,"urlopen") as opened:
            with self.assertRaises(llm_client.AttachmentError):
                list(client.stream([NativeProviderImageTests.message("data:image/png;base64,%%%")]))
            opened.assert_not_called()


class GeminiBatchIsolationTests(unittest.TestCase):
    def test_old_or_duplicate_tool_response_is_rejected(self):
        from blackchpok_ide import provider_adapters as p
        call={"role":"assistant","content":"","tool_calls":[{"id":"a","function":{"name":"read_file","arguments":"{}"}}]}
        result={"role":"tool","tool_call_id":"a","name":"read_file","content":"ok"}
        for messages in ([call,result,result],[call,result,{"role":"user","content":"next"},result],[result]):
            with self.subTest(messages=messages),self.assertRaises(ValueError):
                p.gemini_payload(messages)
        p.gemini_payload([call,result,{"role":"user","content":"next"},call,result])

    def test_duplicate_native_call_ids_rejected_before_request(self):
        from blackchpok_ide import llm_client
        client=llm_client.LLMClient("https://generativelanguage.googleapis.com/v1beta",model="fixture")
        calls=[{"id":identity,"function":{"name":"read_file","arguments":"{}"},
                "_chpok_gemini_scope":client._gemini_scope(),
                "extra_content":{"google":{"native_call_id":"same"}}} for identity in ("a","b")]
        with patch.object(llm_client.urllib.request,"urlopen") as opened:
            with self.assertRaises(llm_client.LLMError):
                client.chat([{"role":"assistant","content":"","tool_calls":calls}])
            opened.assert_not_called()

    def test_same_endpoint_different_credentials_do_not_share_signatures(self):
        from blackchpok_ide import llm_client
        url="https://generativelanguage.googleapis.com/v1beta/openai"
        a=llm_client.LLMClient(url,model="fixture",api_key="fixture-account-a")
        b=llm_client.LLMClient(url,model="fixture",api_key="fixture-account-b")
        same=llm_client.LLMClient(url,model="fixture",api_key="fixture-account-a")
        self.assertNotEqual(a._gemini_scope(),b._gemini_scope())
        self.assertEqual(a._gemini_scope(),same._gemini_scope())
        call={"id":"a","_chpok_gemini_scope":a._gemini_scope(),"extra_content":{"google":{"thought_signature":"opaque"}}}
        self.assertNotIn("extra_content",b._scoped_messages([{"role":"assistant","tool_calls":[call]}])[0]["tool_calls"][0])

    def test_incomplete_native_reply_cannot_release_tool_calls(self):
        from blackchpok_ide import llm_client
        client=llm_client.LLMClient("https://generativelanguage.googleapis.com/v1beta",model="fixture")
        response={"candidates":[{"content":{"parts":[{"functionCall":{"name":"read_file","args":{}}}]},"finishReason":"MAX_TOKENS"}]}
        with patch.object(client,"_request",return_value=response):
            result=client.chat([{"role":"user","content":"inspect"}])
        self.assertEqual(result.tool_calls,[])
        self.assertEqual(result.finish_reason,"MAX_TOKENS")


class EphemeralHistoryTests(unittest.TestCase):
    def test_snapshot_restore_and_memory_evict_strip_provider_metadata(self):
        from blackchpok_ide import agent
        with tempfile.TemporaryDirectory() as folder:
            session=agent.AgentSession(SimpleNamespace(),Path(folder))
            message={"role":"assistant","content":"","tool_calls":[
                {"id":"a","function":{"name":"read_file","arguments":"{}"},
                 "_chpok_gemini_scope":"process",
                 "extra_content":{"google":{"thought_signature":"private"},"other":{"keep":True}}}]}
            session.messages=[message]
            snapshot=session.snapshot()
            call=snapshot[0]["tool_calls"][0]
            self.assertNotIn("_chpok_gemini_scope",call)
            self.assertEqual(call["extra_content"],{"other":{"keep":True}})
            self.assertIn("google",message["tool_calls"][0]["extra_content"])
            session.on_evict=Mock()
            session._notify_evict([message])
            self.assertEqual(session.on_evict.call_args.args[0],snapshot)
            with patch.object(session,"trim"):
                session.restore([message])
            self.assertEqual(session.snapshot(),snapshot)

    def test_visual_user_message_is_pinned_during_trimming(self):
        from blackchpok_ide import agent
        with tempfile.TemporaryDirectory() as folder:
            session=agent.AgentSession(SimpleNamespace(),Path(folder))
            older={"role":"user","content":"old"}
            target={"role":"user","content":"inspect image"}
            session.messages=[older,target,{"role":"assistant","content":"working"}]
            session.pending_images=["draft.png"]
            self.assertGreater(session._drop_oldest_block(),0)
            self.assertIs(session.messages[0],target)
            self.assertEqual(session._drop_oldest_block(),0)
            session.pending_images=[]
            session._image_target=target
            self.assertEqual(session._drop_oldest_block(),0)
            session.finish_image_turn()
            # Releasing image bytes must not release the current user goal.
            self.assertEqual(session._drop_oldest_block(),0)
            self.assertIs(session.messages[0],target)
            session.messages.extend([{"role":"user","content":"next request"},
                                     {"role":"assistant","content":"next reply"}])
            self.assertGreater(session._drop_oldest_block(),0)
            self.assertNotIn(target,session.messages)

    def test_image_count_rejected_before_reading_any_file(self):
        from blackchpok_ide import agent,llm_client,provider_adapters
        with tempfile.TemporaryDirectory() as folder:
            session=agent.AgentSession(SimpleNamespace(),Path(folder))
            session.messages=[{"role":"user","content":"inspect"}]
            session.pending_images=[f"file-{i}.png" for i in range(provider_adapters.MAX_INLINE_IMAGES+1)]
            with patch.object(llm_client,"image_message") as read:
                with self.assertRaises(llm_client.AttachmentError):
                    session._build_image_request(session.messages)
                read.assert_not_called()


class ContextHardCeilingTests(unittest.TestCase):
    def test_measured_small_window_is_not_inflated(self):
        from blackchpok_ide import context_budget as c
        self.assertEqual(c.resolve_window(props_ctx=1024).tokens,1024)
        self.assertEqual(c.resolve_window(props_ctx=4096,gguf_ctx=512).tokens,512)
        self.assertEqual(c.resolve_window(gguf_ctx=768).tokens,768)

    def test_all_working_modes_honor_small_hard_limits(self):
        from blackchpok_ide import context_budget as c
        for mode in ("max","fast","auto"):
            for needed in (0,100000):
                self.assertLessEqual(c.working_window(window=1024,mode=mode,needed=needed),1024)
                self.assertLessEqual(c.working_window(window=32768,ceiling=1000,mode=mode,needed=needed),1000)

    def test_small_budget_reserves_are_bounded_and_report_limitation(self):
        from blackchpok_ide import context_budget as c
        for size in (1,128,512,1024,2048):
            budget=c.plan(size)
            self.assertLessEqual(budget.effective,size)
            self.assertLessEqual(budget.answer+budget.safety+budget.history+budget.payload,size)
            if size<c.MIN_USABLE_WINDOW:
                self.assertTrue(any("замалий" in note for note in budget.notes))
        with patch.object(c,"WORKING_LIMIT_OFF",True):
            self.assertEqual(c.plan(32768,ceiling=1024).effective,1024)


class ContextEvictionBoundaryTests(unittest.TestCase):
    def session(self,root):
        from blackchpok_ide import agent
        return agent.AgentSession(SimpleNamespace(),root)

    @staticmethod
    def batch():
        return [{"role":"assistant","content":"","tool_calls":[{"id":"a"},{"id":"b"}]},
                {"role":"tool","tool_call_id":"a","content":"A"},
                {"role":"tool","tool_call_id":"b","content":"B"}]

    def test_automatic_compaction_never_splits_parallel_results(self):
        from blackchpok_ide import agent
        with tempfile.TemporaryDirectory() as folder:
            session=self.session(Path(folder))
            batch=self.batch()
            suffix=[{"role":"user","content":"one"},
                    {"role":"assistant","content":"two"},
                    {"role":"user","content":"three"}]
            session.messages=batch+suffix
            runner=agent.AgentRunner.__new__(agent.AgentRunner)
            runner.session=session
            runner.state=SimpleNamespace(private=False)
            runner._archive_evicted_context=Mock(return_value=True)
            self.assertEqual(agent.AgentRunner._evict_oldest_for_compact(runner,share=.05),batch)
            self.assertEqual(session.messages,suffix)
            runner._archive_evicted_context.assert_called_once_with(batch)

    def test_auto_compaction_stops_at_visual_request(self):
        from blackchpok_ide import agent
        with tempfile.TemporaryDirectory() as folder:
            session=self.session(Path(folder))
            old={"role":"user","content":"old"}
            target={"role":"user","content":"inspect"}
            suffix=[target]+self.batch()+[{"role":"assistant","content":"working"}]
            session.messages=[old]+suffix
            session._image_target=target
            runner=agent.AgentRunner.__new__(agent.AgentRunner)
            runner.session=session
            runner.state=SimpleNamespace(private=False)
            runner._archive_evicted_context=Mock(return_value=True)
            self.assertEqual(agent.AgentRunner._evict_oldest_for_compact(runner,share=.9),[old])
            self.assertEqual(session.messages,suffix)

    def test_turn_reset_keeps_assistant_call_with_tool_results(self):
        from blackchpok_ide import agent
        with tempfile.TemporaryDirectory() as folder:
            session=self.session(Path(folder))
            old={"role":"user","content":"old"}
            batch=self.batch()
            session.messages=[old]+batch
            runner=agent.AgentRunner.__new__(agent.AgentRunner)
            runner.session=session
            runner.state=SimpleNamespace(private=False)
            runner._archive_turn_context=Mock(return_value=True)
            runner._emit=Mock()
            # The only user request belongs to the active tool batch.
            self.assertEqual(runner.turn_reset(keep=1),0)
            self.assertEqual(session.messages,[old]+batch)
            runner._archive_turn_context.assert_not_called()
            earlier=[{"role":"user","content":"previous"},{"role":"assistant","content":"done"}]
            session.messages=earlier+[old]+batch
            self.assertEqual(runner.turn_reset(keep=1),2)
            self.assertEqual(session.messages,[old]+batch)
            runner._archive_turn_context.assert_called_once_with(earlier)

    def test_direct_archive_paths_remove_provider_metadata(self):
        from blackchpok_ide import agent
        message={"role":"assistant","content":"","tool_calls":[
            {"id":"a","_chpok_gemini_scope":"process",
             "extra_content":{"google":{"thought_signature":"private"}}}]}
        runner=agent.AgentRunner.__new__(agent.AgentRunner)
        runner.state=SimpleNamespace(private=False,goal="fixture")
        runner.digest=Mock()
        runner.agent_settings=SimpleNamespace(long_chat=True)
        runner.memory_bridge=Mock()
        runner._archive_to_rag=Mock(return_value=True)
        runner._emit=Mock()
        for archive in (agent.AgentRunner._archive_evicted_context,
                        agent.AgentRunner._archive_turn_context):
            self.assertTrue(archive(runner,[message]))
            stored=runner._archive_to_rag.call_args.args[0][0]["tool_calls"][0]
            self.assertEqual(stored,{"id":"a"})
        self.assertIn("extra_content",message["tool_calls"][0])


class RequestBudgetAdmissionTests(unittest.TestCase):
    def test_vision_estimate_does_not_tokenize_base64_or_provider_signatures(self):
        from blackchpok_ide import context_budget as c
        tokenized=[]
        def counter(text):
            tokenized.append(text)
            return len(text)
        message={"role":"user","content":[{"type":"text","text":"inspect"},
            {"type":"image_url","image_url":{"url":"data:image/png;base64,"+"A"*10000}}]}
        call={"role":"assistant","content":"","tool_calls":[
            {"id":"a","type":"function","function":{"name":"read_file","arguments":"fixture path"},
             "extra_content":{"google":{"thought_signature":"opaque-secret"}}}]}
        estimate=c.estimate_request_tokens([message,call],counter=counter)
        self.assertGreater(estimate,c.IMAGE_TOKEN_RESERVE)
        self.assertTrue(any("fixture path" in text for text in tokenized))
        self.assertFalse(any("base64" in text or "opaque-secret" in text for text in tokenized))

    def test_response_capacity_accounts_for_final_prompt_and_safety(self):
        from blackchpok_ide import context_budget as c
        self.assertEqual(c.bounded_output_tokens(4096,3500,2048,safety=128),468)
        self.assertEqual(c.bounded_output_tokens(4096,1000,256,safety=128),256)
        with self.assertRaises(ValueError):
            c.bounded_output_tokens(1024,1000,2048,safety=128)

    def test_agent_caps_request_to_user_ceiling_and_refuses_no_room(self):
        from blackchpok_ide import agent
        runner=SimpleNamespace(session=SimpleNamespace(context_limit=4096),
            agent_settings=SimpleNamespace(working_context=1024),_token_counter=len)
        messages=[{"role":"user","content":"x"*500}]
        self.assertLess(agent.AgentRunner._limit_request_answer(runner,messages,None,2048),512)
        with self.assertRaises(agent.ContextBudgetError):
            agent.AgentRunner._limit_request_answer(runner,[{"role":"user","content":"x"*1024}],None,2048)
        runner.session.context_limit=0
        self.assertIsNone(agent.AgentRunner._limit_request_answer(runner,messages,None,None,default=None))


class ContextTelemetryBoundaryTests(unittest.TestCase):
    def test_scaled_breakdown_matches_measured_total_for_small_values(self):
        from blackchpok_ide import context_stats as s
        for target in range(1,30):
            for weights in ((1,1,0),(10,9,1),(100,0,10)):
                result=s.ContextBreakdown(*weights).scaled(target)
                self.assertEqual(result.estimated_total,target)
                self.assertEqual(result.total_tokens,target)
                self.assertGreaterEqual(result.messages_tokens,0)

    def test_missing_usage_does_not_reuse_previous_measurement(self):
        from blackchpok_ide import context_stats as s
        stats=s.ContextStats()
        stats.add(s.StepStats(prompt_tokens=100))
        stats.update_breakdown(system_prompt="fixture")
        stats.add(s.StepStats())
        self.assertEqual(stats.last_prompt_tokens,0)
        self.assertEqual(stats.breakdown.total_tokens,0)

    def test_multimodal_stats_exclude_encoded_bytes(self):
        from blackchpok_ide import context_stats as s,context_budget as c
        messages=[{"role":"user","content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,"+"A"*100000}}]}]
        with patch.object(s,"_TOKEN_COUNTER",side_effect=AssertionError("encoded bytes counted")) as counter:
            self.assertEqual(s.estimate_messages(messages),c.IMAGE_TOKEN_RESERVE+c.PER_MESSAGE_OVERHEAD)
            counter.assert_not_called()

    def test_trimming_does_not_convert_structured_content_to_text(self):
        from blackchpok_ide import agent
        with tempfile.TemporaryDirectory() as folder:
            session=agent.AgentSession(SimpleNamespace(),Path(folder))
            parts=[{"type":"text","text":"x"*1000},{"type":"image_url","image_url":{"url":"fixture"}}]
            target={"role":"user","content":"y"*1000}
            session.messages=[{"role":"user","content":parts},target]
            session.pending_images=["fixture.png"]
            session._clip_oversized_messages(10)
            self.assertIs(session.messages[0]["content"],parts)
            self.assertEqual(target["content"],"y"*1000)


class NativeTerminalBoundaryTests(unittest.TestCase):
    def test_blocking_client_preserves_full_lazy_registry_to_native_runtime(self):
        from blackchpok_ide import llm_client
        from blackchpok_ide.native import bridge, api
        with tempfile.TemporaryDirectory() as folder:
            model = str(Path(folder) / "fixture.gguf")
            known = ["read_file", "edit_file"]
            schemas = [{"type": "function", "function": {"name": "read_file"}}]
            stats = SimpleNamespace(to_dict=lambda: {})
            fake = SimpleNamespace(_lock=threading.RLock(), model_path=model,
                                   generate=Mock(return_value=SimpleNamespace(
                                       text="", tool_calls=[{"id": "fixture", "type": "function",
                                           "function": {"name": "edit_file", "arguments": "{}"}}],
                                       finish_reason="tool_calls", stats=stats, model=model)))
            manager = Mock()
            manager.get.return_value = None
            runtime = api.NativeRuntime(manager=manager, engine=fake)
            client = llm_client.LLMClient("native://blackchpok", model=model)
            with patch.object(bridge, "_ensure_loaded", return_value=runtime):
                result = client.chat([{"role": "user", "content": "inspect"}],
                                     tools=schemas, known_tools=known)
            self.assertEqual(fake.generate.call_args.kwargs["known_tools"], known)
            self.assertEqual(fake.generate.call_args.kwargs["tools"], schemas)
            self.assertEqual(result.tool_calls[0]["function"]["name"], "edit_file")

    def test_blocking_engine_forwards_registry_to_stream_parser(self):
        from blackchpok_ide.native import engine
        native = engine.NativeEngine()
        known = ["read_file", "edit_file"]
        def chunks(*args, **kwargs):
            self.assertEqual(kwargs["known_tools"], known)
            yield engine.StreamChunk(done=True, finish_reason="stop")
        with patch.object(native, "generate_stream", side_effect=chunks) as stream:
            native.generate("fixture", known_tools=known)
        stream.assert_called_once()

    def test_blocking_native_timeout_and_incomplete_status_never_release_tools(self):
        from blackchpok_ide.native import bridge
        call={"id":"a","function":{"name":"read_file","arguments":"{}"}}
        rt=SimpleNamespace(engine=SimpleNamespace(model_path="fixture.gguf"),generate=Mock())
        for status,timed_out,expected in (("stop",True,"cancelled"),("length",False,"length"),
                                         ("error",False,"error"),("",False,"incomplete"),
                                         ("stop",False,"tool_calls")):
            rt.generate.return_value={"text":"fixture","tool_calls":[call],"finish_reason":status,
                                      "stats":{},"timed_out":timed_out}
            with patch.object(bridge,"_ensure_loaded",return_value=rt):
                result=bridge.chat([{"role":"user","content":"inspect"}])
            choice=result["choices"][0]
            self.assertEqual(choice["finish_reason"],expected)
            self.assertEqual(bool(choice["message"].get("tool_calls")),expected=="tool_calls")
            if timed_out:
                self.assertTrue(result["usage"]["timed_out"])

    def test_native_stream_closes_generator_and_preserves_terminal_failure(self):
        from blackchpok_ide.native import bridge
        call={"id":"a","function":{"name":"read_file","arguments":"{}"}}
        for terminal,expected in (({"done":True,"finish_reason":"stop","timed_out":True,"tool_calls":[call]},"cancelled"),
                                  ({"done":True,"finish_reason":"length","tool_calls":[call]},"length"),
                                  (None,"incomplete"),
                                  ({"done":True,"finish_reason":"stop","tool_calls":[call]},"tool_calls")):
            closed=[]
            def chunks():
                try:
                    yield {"text":"fixture"}
                    if terminal is not None:
                        yield terminal
                finally:
                    closed.append(True)
            rt=SimpleNamespace(engine=SimpleNamespace(model_path="fixture.gguf"),
                               generate_stream=lambda *args,**kwargs:chunks())
            with patch.object(bridge,"_ensure_loaded",return_value=rt):
                result=bridge.chat_stream([{"role":"user","content":"inspect"}])
            choice=result["choices"][0]
            self.assertEqual(closed,[True])
            self.assertEqual(choice["finish_reason"],expected)
            self.assertEqual(bool(choice["message"].get("tool_calls")),expected=="tool_calls")

    def test_native_oversized_prompt_is_rejected_before_cache_or_decode(self):
        from blackchpok_ide.native import engine
        rt=engine.NativeEngine()
        rt.model=SimpleNamespace(tokenizer=SimpleNamespace(encode=Mock(return_value=list(range(10))),adds_bos=False))
        rt.context=SimpleNamespace(n_ctx=10,cache=Mock(),decode=Mock())
        with patch.object(rt,"_prepare_prompt",return_value="system instructions and request"):
            with self.assertRaisesRegex(engine.EngineError,"does not fit"):
                next(rt.generate_stream([{"role":"user","content":"fixture"}]))
        rt.context.cache.prepare.assert_not_called()
        rt.context.decode.assert_not_called()


class NativeVisionAdmissionTests(unittest.TestCase):
    def image(self):
        return {"role":"user","content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,YWJj"}}]}

    def test_direct_native_image_path_is_never_read(self):
        from blackchpok_ide.native import vision
        with tempfile.TemporaryDirectory() as folder:
            path=Path(folder)/"private.txt"
            path.write_text("private",encoding="utf-8")
            self.assertEqual(vision.MtmdVision._decode_image_url(str(path)),b"")
            self.assertEqual(vision.MtmdVision._decode_image_url("data:image/png;base64,%%%"),b"")

    def test_missing_projector_refuses_visual_request_before_prompt(self):
        from blackchpok_ide.native import engine
        rt=engine.NativeEngine()
        rt.model=SimpleNamespace(tokenizer=Mock())
        rt.context=SimpleNamespace()
        with patch.object(rt,"_prepare_prompt") as render:
            with self.assertRaises(engine.NativeInputError):
                next(rt.generate_stream([self.image()]))
            render.assert_not_called()

    def test_failed_vision_prefill_keeps_full_prompt_and_never_decodes_text(self):
        from blackchpok_ide.native import engine
        rt=engine.NativeEngine()
        rt.model=SimpleNamespace(tokenizer=SimpleNamespace(encode=Mock(return_value=[1,2]),adds_bos=False))
        rt.context=SimpleNamespace(n_ctx=32,cache=Mock(),decode=Mock(),
            clear_cache=Mock(),reset_cancel=Mock(),_lock=threading.RLock(),
            options=SimpleNamespace(n_batch=8),handle=1)
        rt._vision=SimpleNamespace(ready=True,marker="<media>",
            extract_images=Mock(return_value=([{"role":"system","content":"rules"},{"role":"user","content":"<media>"}],[b"abc"])),
            eval_prompt_with_images=Mock(return_value=-1))
        prompt="system rules and tool definitions <media>"
        with patch.object(rt,"_prepare_prompt",return_value=prompt) as render:
            with self.assertRaises(engine.NativeInputError):
                next(rt.generate_stream([{"role":"system","content":"rules"},self.image()],tools=[{"type":"function"}]))
            render.assert_called_once()
        self.assertEqual(rt._vision.eval_prompt_with_images.call_args.kwargs["prompt"],prompt)
        rt.context.cache.prepare.assert_not_called()
        rt.context.decode.assert_not_called()

    def test_native_input_error_preserves_no_retry_contract(self):
        from blackchpok_ide import llm_client
        from blackchpok_ide.native import bridge,engine
        client=llm_client.LLMClient("native://blackchpok",model="fixture")
        for method,api in ((client.chat,"chat"),(client.chat_stream,"chat_stream")):
            with patch.object(bridge,api,side_effect=engine.NativeInputError("fixture")):
                with self.assertRaises(llm_client.RequestAdmissionError):
                    method([{"role":"user","content":"inspect"}])

    def test_native_decoder_rejects_excessive_png_geometry(self):
        from blackchpok_ide.native import vision
        raw=ImagePreparationSafetyTests.png(100000,100000,b"x")
        self.assertEqual(vision._decode_to_rgb(raw),(0,0,b""))


class NativeLifetimeBoundaryTests(unittest.TestCase):
    def test_explicit_paths_with_same_basename_are_not_same_model(self):
        from blackchpok_ide.native import bridge
        with tempfile.TemporaryDirectory() as folder:
            root=Path(folder)
            a=root/"one"/"model.gguf"
            b=root/"two"/"model.gguf"
            for path in (a,b):
                path.parent.mkdir()
                path.touch()
            self.assertFalse(bridge.same_model(str(a),str(b)))
            self.assertTrue(bridge.same_model(str(a),str(a)))
            self.assertTrue(bridge.same_model(str(a),"model"))

    def test_native_handles_cannot_be_freed_while_stream_is_active(self):
        from blackchpok_ide.native import engine
        rt=engine.NativeEngine()
        rt.model=Mock()
        rt.context=SimpleNamespace(_lock=threading.RLock(),cancel=Mock(),free=Mock())
        rt._vision=Mock()
        def chunks(*args,**kwargs):
            yield engine.StreamChunk(text="fixture")
        with patch.object(rt,"_generate_stream_locked",side_effect=chunks):
            stream=rt.generate_stream("fixture")
            self.assertEqual(next(stream).text,"fixture")
            with self.assertRaises(engine.EngineError):
                rt.unload()
            errors=[]
            def unload():
                try:
                    rt.unload()
                except engine.EngineError as exc:
                    errors.append(str(exc))
            worker=threading.Thread(target=unload)
            worker.start()
            worker.join(2)
            self.assertFalse(worker.is_alive())
            self.assertEqual(len(errors),1)
            rt._vision.free.assert_not_called()
            rt.context.free.assert_not_called()
            vision,context,model=rt._vision,rt.context,rt.model
            stream.close()
            self.assertTrue(rt.unload())
            vision.free.assert_called_once()
            context.free.assert_called_once()
            model.free.assert_called_once()

    def test_isolated_embedding_context_preserves_primary_kv_and_frees_on_failure(self):
        from blackchpok_ide.native import engine
        rt = engine.NativeEngine()
        rt._lib = Mock()
        rt._lib.llama_model_n_embd.return_value = 2
        rt._lib.llama_pooling_type.return_value = engine._abi.POOLING["none"]
        rt._lib.llama_n_batch.return_value = 4
        rt._lib.llama_get_embeddings_ith.return_value = [1.0, 0.0]
        options = engine.LoadOptions(n_ctx=32, n_batch=4, n_ubatch=4)
        tokenizer = SimpleNamespace(size=16, encode=Mock(return_value=[1, 2]))
        rt.model = SimpleNamespace(handle=1, tokenizer=tokenizer)
        primary = SimpleNamespace(handle=2, n_ctx=32, cache=Mock(length=12),
                                  options=options, _lock=threading.RLock())
        isolated = SimpleNamespace(handle=3, n_ctx=32, cache=Mock(length=0),
                                   options=options, _lock=threading.RLock(),
                                   reset_cancel=Mock(), cancel=Mock(), cancelled=False, free=Mock())
        rt.context = primary
        with (patch.object(rt, "_embedding_headroom", return_value=True),
              patch.object(engine, "EngineContext", return_value=isolated) as create,
              patch.object(rt, "_decode_all_outputs", return_value=True) as decode):
            self.assertEqual(rt.embed(["fixture"]), [[1.0, 0.0]])
            create.assert_called_once()
            self.assertIs(create.call_args.args[0], rt.model)
            self.assertTrue(create.call_args.kwargs["options"].embeddings)
            self.assertIs(decode.call_args.args[0], isolated)
            primary.cache.clear.assert_not_called()
            isolated.free.assert_called_once()
            self.assertIsNone(rt._embedding_context)
            isolated.free.reset_mock()
            decode.side_effect = engine.EngineError("fixture")
            with self.assertRaises(engine.EngineError):
                rt.embed(["fixture"])
            isolated.free.assert_called_once()
            primary.cache.clear.assert_not_called()
            self.assertIsNone(rt._embedding_context)

    def test_embedding_scope_falls_back_when_budget_unavailable_and_routes_cancel(self):
        from blackchpok_ide.native import engine
        rt = engine.NativeEngine()
        primary = SimpleNamespace(cache=Mock(length=12), cancel=Mock())
        rt.context = primary
        with (patch.object(rt, "_embedding_headroom", return_value=False),
              patch.object(engine, "EngineContext") as create):
            with rt._embedding_scope(object(), primary, 0, None) as context:
                self.assertIs(context, primary)
            create.assert_not_called()
        isolated = SimpleNamespace(cancel=Mock())
        rt._embedding_context = isolated
        self.assertTrue(rt.request_cancel())
        isolated.cancel.assert_called_once()
        primary.cancel.assert_not_called()

    def test_optional_embedding_falls_back_without_destroying_generation_kv(self):
        from blackchpok_ide.native import engine, embeddings
        rt = engine.NativeEngine()
        primary = SimpleNamespace(cache=Mock(length=12))
        rt.context = primary
        with patch.object(rt, "_embedding_headroom", return_value=False):
            with embeddings.preserve_generation_kv():
                with self.assertRaisesRegex(engine.EngineError, "preserve generation KV"):
                    with rt._embedding_scope(object(), primary, 0, None):
                        self.fail("shared cache must not be admitted")
            self.assertFalse(embeddings.PRESERVE_GENERATION_KV.get())
            primary.cache.clear.assert_not_called()
            self.assertEqual(rt._stats["embedding_deferred_batches"], 1)
            self.assertEqual(rt._stats["embedding_shared_batches"], 0)
            with rt._embedding_scope(object(), primary, 0, None) as chosen:
                self.assertIs(chosen, primary)

    def test_tagged_optional_embedding_uses_cached_vectors_and_restores_scope(self):
        from blackchpok_ide.native import embeddings
        def embed(texts, **kwargs):
            self.assertTrue(embeddings.PRESERVE_GENERATION_KV.get())
            return [[1.0, 0.0] for _ in texts]
        fake = SimpleNamespace(loaded=True, embed=Mock(side_effect=embed))
        with tempfile.TemporaryDirectory() as folder:
            service = embeddings.EmbeddingService(fake, Path(folder) / "cache.db",
                                                 model_tag="fixture")
            self.assertEqual(embeddings.encode_tagged_one(service, "x", preserve_kv=True)[0],
                             [1.0, 0.0])
            fake.embed.side_effect = AssertionError("disk cache should answer")
            self.assertEqual(embeddings.encode_tagged_batch(service, ["x"], preserve_kv=True)[0],
                             [[1.0, 0.0]])
            self.assertEqual(fake.embed.call_count, 1)
            self.assertFalse(embeddings.PRESERVE_GENERATION_KV.get())

    def test_invalid_embedding_batch_does_not_clear_generation_cache(self):
        from blackchpok_ide.native import engine
        rt = engine.NativeEngine()
        rt._lib = Mock()
        rt._lib.llama_model_n_embd.return_value = 2
        rt._lib.llama_pooling_type.return_value = engine._abi.POOLING["none"]
        rt._lib.llama_n_batch.return_value = 4
        tokenizer = SimpleNamespace(size=16, encode=Mock(side_effect=[[1], [1,2,3,4,5]]))
        rt.model = SimpleNamespace(handle=1, tokenizer=tokenizer)
        rt.context = SimpleNamespace(handle=2, n_ctx=32, cache=Mock(), reset_cancel=Mock())
        with self.assertRaises(engine.NativeInputError):
            rt.embed(["valid", "too long"])
        rt.context.cache.clear.assert_not_called()
        rt.context.reset_cancel.assert_not_called()
        rt._lib.llama_set_embeddings.assert_not_called()

    def test_embedding_and_generation_cannot_reenter_same_context(self):
        from blackchpok_ide.native import engine
        rt=engine.NativeEngine()
        with rt._model_access("fixture"):
            with self.assertRaises(engine.EngineError):
                next(rt.generate_stream("fixture"))
            with self.assertRaises(engine.EngineError):
                rt.embed(["fixture"])
        self.assertEqual(rt._active_operation,"")

    def test_stream_exception_releases_lifetime_ownership(self):
        from blackchpok_ide.native import engine
        rt=engine.NativeEngine()
        def fail(*args,**kwargs):
            yield engine.StreamChunk(text="fixture")
            raise engine.EngineError("fixture failure")
        with patch.object(rt,"_generate_stream_locked",side_effect=fail):
            stream=rt.generate_stream("fixture")
            next(stream)
            with self.assertRaises(engine.EngineError):
                next(stream)
        self.assertEqual(rt._active_operation,"")
        self.assertFalse(rt.unload())


class NativeDispatchOwnershipTests(unittest.TestCase):
    def test_runtime_refuses_changed_model_under_dispatch_guard(self):
        from blackchpok_ide.native import api,engine
        with tempfile.TemporaryDirectory() as folder:
            one=Path(folder)/"one"/"model.gguf"
            two=Path(folder)/"two"/"model.gguf"
            fake=SimpleNamespace(_lock=threading.RLock(),model_path=str(two),
                                 generate=Mock(),generate_stream=Mock())
            rt=api.NativeRuntime(manager=Mock(),engine=fake)
            with self.assertRaises(engine.NativeInputError):
                rt.generate("fixture",expected_model=str(one))
            with self.assertRaises(engine.NativeInputError):
                next(rt.generate_stream("fixture",expected_model=str(one)))
            fake.generate.assert_not_called()
            fake.generate_stream.assert_not_called()
            self.assertEqual(rt._pending,0)

    def test_bridge_binds_canonical_path_for_dispatch(self):
        from blackchpok_ide.native import bridge
        with tempfile.TemporaryDirectory() as folder:
            model=Path(folder)/"fixture.gguf"
            rt=SimpleNamespace(engine=SimpleNamespace(model_path=str(model)),
                generate=Mock(return_value={"text":"ok","finish_reason":"stop","stats":{}}))
            with patch.object(bridge,"_ensure_loaded",return_value=rt):
                result=bridge.chat("fixture",model=str(model))
            self.assertEqual(rt.generate.call_args.kwargs["expected_model"],str(model.resolve()))
            self.assertEqual(result["model"],str(model.resolve()))

    def test_runtime_stream_close_propagates_to_engine(self):
        from blackchpok_ide.native import api,engine
        closed=[]
        def chunks(*args,**kwargs):
            try:
                yield engine.StreamChunk(text="fixture")
            finally:
                closed.append(True)
        fake=SimpleNamespace(generate_stream=chunks)
        rt=api.NativeRuntime(manager=Mock(),engine=fake)
        stream=rt.generate_stream("fixture")
        self.assertEqual(next(stream)["text"],"fixture")
        stream.close()
        self.assertEqual(closed,[True])
        self.assertEqual(rt._pending,0)

    def test_vision_cache_scope_clears_on_early_failure(self):
        from blackchpok_ide.native import engine
        context=SimpleNamespace(clear_cache=Mock())
        with self.assertRaisesRegex(RuntimeError,"fixture"):
            with engine.NativeEngine._vision_cache_scope(context,True):
                raise RuntimeError("fixture")
        context.clear_cache.assert_called_once()

    def test_switch_does_not_unload_before_validating_target(self):
        from blackchpok_ide.native import api
        manager=Mock()
        manager.get.return_value=None
        fake=SimpleNamespace(unload=Mock())
        rt=api.NativeRuntime(manager=manager,engine=fake)
        with self.assertRaises(api.RuntimeError_):
            rt.switch_model("missing")
        fake.unload.assert_not_called()


class NativeEmbeddingCacheTests(unittest.TestCase):
    def test_duplicate_uncached_texts_decode_once_and_return_independent_vectors(self):
        from blackchpok_ide.native.embeddings import EmbeddingService, EmbeddingUnavailable
        engine = SimpleNamespace(loaded=True, embed=Mock(side_effect=lambda texts, **kw:
            [[float(ord(text[0])), 1.0] for text in texts]))
        service = EmbeddingService(engine, model_tag="fixture")
        progress = Mock()
        vectors = service.encode(["a", "b", "a", "b"], use_cache=False, on_progress=progress)
        self.assertEqual(vectors, [[97.0, 1.0], [98.0, 1.0], [97.0, 1.0], [98.0, 1.0]])
        engine.embed.assert_called_once_with(["a", "b"], normalize=True)
        progress.assert_called_once_with(4, 4)
        vectors[0][0] = 0
        self.assertEqual(vectors[2], [97.0, 1.0])
        with patch("blackchpok_ide.native.embeddings.MAX_VECTOR_VALUES", 5):
            with self.assertRaises(EmbeddingUnavailable):
                service.encode(["a", "a", "a"], use_cache=False)

    def test_partial_cache_hits_do_not_overwrite_unrelated_text(self):
        from blackchpok_ide.native.embeddings import EmbeddingService
        with tempfile.TemporaryDirectory() as folder:
            engine = SimpleNamespace(loaded=True, embed=Mock(side_effect=lambda texts, **kw:
                [[float(ord(text[0])), 1.0] for text in texts]))
            service = EmbeddingService(engine, Path(folder) / "vectors.db", model_tag="fixture")
            self.assertEqual(service.encode(["a"]), [[97.0, 1.0]])
            self.assertEqual(service.encode(["a", "b", "a"]), [[97.0, 1.0], [98.0, 1.0], [97.0, 1.0]])
            engine.embed.reset_mock()
            self.assertEqual(service.encode(["b", "a"]), [[98.0, 1.0], [97.0, 1.0]])
            engine.embed.assert_not_called()

    def test_cache_namespace_separates_paths_and_normalization(self):
        from blackchpok_ide.native.embeddings import EmbeddingService, model_revision, EmbeddingUnavailable
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            first, second = root / "a" / "model.gguf", root / "b" / "model.gguf"
            for path in (first, second):
                path.parent.mkdir()
                path.write_bytes(b"fixture")
            engine = SimpleNamespace(loaded=True, model_path=str(first),
                                     model=SimpleNamespace(revision=model_revision(first)))
            service = EmbeddingService(engine)
            first_tag = service.model_tag
            self.assertNotEqual(first_tag, EmbeddingService(engine, normalize=False).model_tag)
            engine.model_path = str(second)
            engine.model = SimpleNamespace(revision=model_revision(second))
            self.assertNotEqual(first_tag, service.model_tag)
            second.write_bytes(b"changed fixture")
            with self.assertRaises(EmbeddingUnavailable):
                service.model_tag

    def test_invalid_backend_vectors_never_enter_cache(self):
        from blackchpok_ide.native.embeddings import EmbeddingService, EmbeddingUnavailable
        with tempfile.TemporaryDirectory() as folder:
            engine = SimpleNamespace(loaded=True, embed=Mock(return_value=[[float("nan")]]))
            service = EmbeddingService(engine, Path(folder) / "vectors.db", model_tag="fixture")
            with self.assertRaises(EmbeddingUnavailable):
                service.encode(["a"])
            self.assertEqual(service.stats()["cached_vectors"], 0)
            engine.embed.return_value = []
            with self.assertRaises(EmbeddingUnavailable):
                service.encode(["a"])
            engine.embed.return_value = [[1.0]]
            self.assertEqual(service.encode(["a"]), [[1.0]])

    def test_embedding_callback_switch_refuses_mixed_model_result(self):
        from blackchpok_ide.native.embeddings import EmbeddingService, EmbeddingUnavailable
        engine = SimpleNamespace(loaded=True, model=object(), context=object(),
                                 _lock=threading.RLock(), embed=Mock(return_value=[[1.0]]))
        service = EmbeddingService(engine, model_tag="fixture")
        def switch(*args):
            engine.model = object()
        with self.assertRaises(EmbeddingUnavailable):
            service.encode(["a"], on_progress=switch)


class NativeRecoveryBoundaryTests(unittest.TestCase):
    def test_unconfirmed_delete_does_not_touch_loaded_model(self):
        from blackchpok_ide.native import api
        fake = SimpleNamespace(unload=Mock())
        manager = Mock()
        rt = api.NativeRuntime(manager=manager, engine=fake)
        self.assertFalse(rt.delete_model("fixture", confirm=False)["ok"])
        fake.unload.assert_not_called()
        manager.get.assert_not_called()
        manager.delete.assert_not_called()

    def test_confirmed_alias_delete_unloads_exact_loaded_path(self):
        from blackchpok_ide.native import api
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            manager = Mock(folder=folder)
            manager.get.return_value = SimpleNamespace(path=str(path))
            manager.mutable_path.return_value = path.resolve()
            fake = SimpleNamespace(model_path=str(path), _lock=threading.RLock(), unload=Mock())
            rt = api.NativeRuntime(manager=manager, engine=fake)
            rt.delete_model("fixture", confirm=True)
            fake.unload.assert_called_once()
            manager.delete.assert_called_once_with(str(path.resolve()), confirm=True)

    def test_shutdown_cancels_and_defers_unload_until_requests_leave(self):
        from blackchpok_ide.native import api
        fake = SimpleNamespace(context=SimpleNamespace(cancel=Mock()),
                               _lock=threading.RLock(), unload=Mock())
        rt = api.NativeRuntime(manager=Mock(), engine=fake)
        rt._enter("fixture")
        rt.shut_down()
        fake.context.cancel.assert_called_once()
        fake.unload.assert_not_called()
        with self.assertRaises(api.RuntimeBusy):
            rt._enter("new")
        rt._leave()
        fake.unload.assert_called_once()

    def test_failed_load_attempt_releases_context_before_model(self):
        from blackchpok_ide.native import engine
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            path.touch()
            rt = engine.NativeEngine()
            rt._lib = Mock()
            released = []
            model = Mock()
            model.free.side_effect = lambda: released.append("model")
            context = Mock()
            context.free.side_effect = lambda: released.append("context")
            vision = Mock()
            vision.free.side_effect = lambda: released.append("vision")
            with patch.object(engine.inspect_mod, "inspect", return_value=Mock(layer_count=1, context_train=4096)), \
                 patch.object(engine.inspect_mod, "verify_integrity", return_value={"ok": True}), \
                 patch.object(engine, "LoadedModel", return_value=model), \
                 patch.object(engine, "EngineContext", return_value=context), \
                 patch.object(engine, "MtmdVision", return_value=vision), \
                 patch.object(rt, "describe", side_effect=ValueError("fixture")):
                with self.assertRaisesRegex(ValueError, "fixture"):
                    rt.load(path, engine.LoadOptions(n_ctx=512))
            self.assertEqual(released, ["vision", "context", "model"])
            self.assertFalse(rt.loaded)
            self.assertEqual(rt._active_operation, "")


class NeuromeshVectorOwnershipTests(unittest.TestCase):
    def test_tag_change_never_labels_vector_as_new_model(self):
        from blackchpok_ide.native.embeddings import encode_tagged_one, EmbeddingUnavailable
        fake = SimpleNamespace(model_tag="first")
        def encode(text):
            fake.model_tag = "second"
            return [1.0, 0.0]
        fake.encode_one = encode
        with self.assertRaises(EmbeddingUnavailable):
            encode_tagged_one(fake, "fixture")

    def test_batch_vectors_persist_and_content_edit_invalidates_old_vector(self):
        from blackchpok_ide.pcmm.service import Neuromesh
        with tempfile.TemporaryDirectory() as folder:
            service = Neuromesh(Path(folder) / "memory.db")
            try:
                fake = SimpleNamespace(model_tag="fixture",
                                       encode_one=Mock(return_value=[1.0, 0.0]))
                service.attach_embedder(fake)
                items = service.remember_many([{"content": "initial distinctive fixture"}])
                ident = items[0]["memory"]["id"]
                self.assertTrue(service.repository.get(ident).embedding)
                fake.encode_one.assert_called_once()
                fake.encode_one.side_effect = RuntimeError("fixture backend unavailable")
                service.update(ident, content="changed distinctive fixture")
                current = service.repository.get(ident)
                self.assertEqual(current.embedding, [])
                self.assertEqual(current.embed_model, "")
            finally:
                service.close()

    def test_memory_write_discards_vector_from_replaced_embedder(self):
        from blackchpok_ide.pcmm.service import Neuromesh
        from blackchpok_ide.native.embeddings import PRESERVE_GENERATION_KV
        with tempfile.TemporaryDirectory() as folder:
            service = Neuromesh(Path(folder) / "memory.db")
            try:
                replacement = SimpleNamespace(model_tag="second")
                def encode(text):
                    self.assertTrue(PRESERVE_GENERATION_KV.get())
                    service.attach_embedder(replacement)
                    return [1.0, 0.0]
                old = SimpleNamespace(model_tag="first", encode_one=encode)
                service.attach_embedder(old)
                ident = service.remember("initial distinct fixture")["memory"]["id"]
                self.assertEqual(service.repository.get(ident).embedding, [])
                service.attach_embedder(old)
                service.update(ident, content="changed distinct fixture")
                current = service.repository.get(ident)
                self.assertEqual(current.content, "changed distinct fixture")
                self.assertEqual(current.embedding, [])
                self.assertFalse(PRESERVE_GENERATION_KV.get())
            finally:
                service.close()

    def test_native_reindex_batches_and_reports_failed_rows(self):
        from blackchpok_ide.pcmm.service import Neuromesh
        from blackchpok_ide.native.embeddings import EmbeddingService, BATCH
        with tempfile.TemporaryDirectory() as folder:
            service = Neuromesh(Path(folder) / "memory.db")
            try:
                for i in range(BATCH + 1):
                    service.remember(f"unique fixture {i}", with_vector=False)
                fake = SimpleNamespace(loaded=True, embed=Mock(side_effect=lambda texts, **kw:
                                       [[1.0, 0.0] for _ in texts]))
                embedder = EmbeddingService(fake, model_tag="fixture")
                service.attach_embedder(embedder)
                result = service.reindex_vectors()
                self.assertTrue(result["ok"])
                self.assertEqual(result["updated"], BATCH + 1)
                self.assertEqual(fake.embed.call_count, 2)
                service.remember("another unique fixture", with_vector=False)
                fake.embed.side_effect = RuntimeError("backend unavailable")
                result = service.reindex_vectors()
                self.assertFalse(result["ok"])
                self.assertEqual(result["failed"], 1)
                self.assertEqual(result["updated"], 0)
            finally:
                service.close()

    def test_reindex_updates_old_namespace_without_deleting_text(self):
        from blackchpok_ide.pcmm.service import Neuromesh
        with tempfile.TemporaryDirectory() as folder:
            service = Neuromesh(Path(folder) / "memory.db")
            try:
                fake = SimpleNamespace(model_tag="old", encode_one=Mock(return_value=[1.0]))
                service.attach_embedder(fake)
                ident = service.remember("preserved fixture")["memory"]["id"]
                fake.model_tag = "new"
                fake.encode_one.return_value = [0.0, 1.0]
                self.assertEqual(service.reindex_vectors()["updated"], 1)
                current = service.repository.get(ident)
                self.assertEqual(current.content, "preserved fixture")
                self.assertEqual(current.embed_model, "new")
                self.assertEqual(current.embedding, [0.0, 1.0])
            finally:
                service.close()


class NativeModelFileAdmissionTests(unittest.TestCase):
    def test_empty_and_non_gguf_paths_are_not_models(self):
        from blackchpok_ide.native.manager import ModelManager
        with tempfile.TemporaryDirectory() as folder:
            manager = ModelManager(folder)
            other = Path(folder) / "fixture.txt"
            other.touch()
            self.assertIsNone(manager.get(""))
            self.assertIsNone(manager.get(folder))
            self.assertIsNone(manager.get(str(other)))

    def test_ambiguous_alias_requires_full_path(self):
        from blackchpok_ide.native.manager import ModelManager, ModelEntry, ModelManagerError
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            one, two = root / "one" / "model.gguf", root / "two" / "model.gguf"
            for path in (one, two):
                path.parent.mkdir()
                path.touch()
            manager = ModelManager(one.parent)
            manager._cache[str(two)] = ModelEntry(path=str(two))
            with self.assertRaises(ModelManagerError):
                manager.get("model")

    def test_unsafe_download_names_rejected_before_network(self):
        from blackchpok_ide.native.manager import ModelManager, ModelManagerError
        with tempfile.TemporaryDirectory() as folder:
            manager = ModelManager(folder)
            with patch("urllib.request.urlopen") as request:
                for name in ("../outside.gguf", "C:/outside.gguf", "NUL.gguf", "file:stream"):
                    with self.subTest(name=name), self.assertRaises(ModelManagerError):
                        manager.download("https://example.invalid/model", filename=name)
                request.assert_not_called()

    def test_existing_model_not_overwritten_by_download(self):
        from blackchpok_ide.native.manager import ModelManager, ModelManagerError
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            path.write_bytes(b"preserve")
            manager = ModelManager(folder)
            with patch("urllib.request.urlopen") as request:
                with self.assertRaises(ModelManagerError):
                    manager.download("https://example.invalid/model", filename=path.name)
                request.assert_not_called()
            self.assertEqual(path.read_bytes(), b"preserve")


class NativeVocabularyLifetimeTests(unittest.TestCase):
    def test_count_cache_separates_special_token_policy(self):
        from blackchpok_ide.native.tokenizer import Tokenizer
        lib = Mock()
        lib.llama_vocab_n_tokens.return_value = 10
        tokenizer = Tokenizer(lib, 1)
        with patch.object(tokenizer, "_encode_uncached", side_effect=lambda text, **kw:
                          [1, 2] if kw["add_special"] else [2]):
            self.assertEqual(tokenizer.count("x", add_special=False), 1)
            self.assertEqual(tokenizer.count("x", add_special=True), 2)

    def test_retained_tokenizer_refuses_native_calls_after_invalidation(self):
        from blackchpok_ide.native.tokenizer import Tokenizer, TokenizerError
        lib = Mock()
        lib.llama_vocab_n_tokens.return_value = 10
        tokenizer = Tokenizer(lib, 1)
        tokenizer.invalidate()
        with self.assertRaises(TokenizerError):
            tokenizer.count("x")
        with self.assertRaises(TokenizerError):
            tokenizer.is_eog(1)
        lib.llama_tokenize.assert_not_called()
        lib.llama_vocab_is_eog.assert_not_called()

    def test_budget_recalculates_after_native_counter_loss(self):
        from blackchpok_ide.pcmm.budget import BudgetGovernor, ContextPiece
        def counter(text):
            raise RuntimeError("model changed")
        governor = BudgetGovernor(counter)
        report = governor.fit([ContextPiece("fixture text", tokens=-100)], window=1024)
        self.assertFalse(report.exact)
        self.assertGreater(report.used, 0)
        self.assertLessEqual(report.used, report.budget)


class NativeDiagnosticOwnershipTests(unittest.TestCase):
    def test_busy_description_does_not_read_native_handles(self):
        from blackchpok_ide.native.engine import NativeEngine
        engine = NativeEngine()
        engine._description_snapshot = {"loaded": True, "path": "fixture", "kv": {"capacity": 123}}
        ready, release = threading.Event(), threading.Event()
        def hold():
            with engine._lock:
                ready.set()
                release.wait(2)
        worker = threading.Thread(target=hold)
        worker.start()
        try:
            self.assertTrue(ready.wait(1))
            with patch.object(engine, "_describe_locked", side_effect=AssertionError("native read")):
                result = engine.describe()
            self.assertTrue(result["stale"])
            self.assertEqual(result["path"], "fixture")
            result["kv"]["capacity"] = 1
            self.assertEqual(engine._description_snapshot["kv"]["capacity"], 123)
        finally:
            release.set()
            worker.join(2)

    def test_benchmark_reentrant_callback_cannot_clear_active_kv(self):
        from blackchpok_ide.native.engine import NativeEngine, EngineError
        engine = NativeEngine()
        engine.context = SimpleNamespace(cache=Mock())
        with engine._model_access("generate"):
            with self.assertRaises(EngineError):
                engine.benchmark()
        engine.context.cache.clear.assert_not_called()

    def test_incomplete_benchmark_is_not_successful_sample(self):
        from blackchpok_ide.native.engine import NativeEngine, GenerationResult, GenerationCancelled
        engine = NativeEngine()
        engine.model = Mock()
        engine.context = SimpleNamespace(cache=Mock())
        with patch.object(engine, "generate", return_value=GenerationResult(finish_reason="cancelled")):
            with self.assertRaises(GenerationCancelled):
                engine.benchmark(runs=2)


class NativeDownloadRevisionTests(unittest.TestCase):
    def test_unowned_partial_retained_without_network(self):
        from blackchpok_ide.native.manager import ModelManager, ModelManagerError
        with tempfile.TemporaryDirectory() as folder:
            partial = Path(folder) / "fixture.gguf.part"
            partial.write_bytes(b"original")
            manager = ModelManager(folder)
            with patch("urllib.request.urlopen") as request:
                with self.assertRaises(ModelManagerError):
                    manager.download("https://example.invalid/fixture.gguf")
                request.assert_not_called()
            self.assertEqual(partial.read_bytes(), b"original")

    def test_changed_etag_rejected_before_appending(self):
        from blackchpok_ide.native import manager as mod
        with tempfile.TemporaryDirectory() as folder:
            url = "https://example.invalid/fixture.gguf"
            partial = Path(folder) / "fixture.gguf.part"
            partial.write_bytes(b"123")
            mod._write_resume_record(partial.with_suffix(".part.meta"), {
                "source": mod._url_identity(url), "final": mod._url_identity(url, redirected=True),
                "etag": '"old"', "total": 6,
            })
            head, get = Mock(), Mock()
            head.headers = {"Content-Length": "6"}
            get.headers = {"ETag": '"new"', "Content-Range": "bytes 3-5/6"}
            get.geturl.return_value = url
            get.getcode.return_value = 206
            from contextlib import nullcontext
            with patch.object(mod, "_free_gb", return_value=100), patch(
                    "urllib.request.urlopen", side_effect=[nullcontext(head), nullcontext(get)]):
                with self.assertRaises(mod.ModelManagerError):
                    mod.ModelManager(folder).download(url)
            self.assertEqual(partial.read_bytes(), b"123")
            get.read.assert_not_called()

    def test_weak_etag_not_accepted_for_resume(self):
        from blackchpok_ide.native.manager import _strong_etag
        self.assertEqual(_strong_etag('W/"abc"'), "")
        self.assertEqual(_strong_etag('"abc"'), '"abc"')


class NativeKVRecoveryTests(unittest.TestCase):
    def test_full_prefix_reserves_logits_and_counts_actual_reuse(self):
        from blackchpok_ide.native.kv import CacheManager
        lib = Mock()
        lib.llama_get_memory.return_value = 2
        lib.llama_memory_seq_pos_max.side_effect = [3, 3, 2]
        lib.llama_memory_seq_rm.return_value = True
        cache = CacheManager(lib, 1, capacity=128)
        cache.set_tokens([1, 2, 3, 4])
        self.assertEqual(cache.prepare([1, 2, 3, 4], reserve_logits=True), 3)
        self.assertEqual(cache.state.tokens, [1, 2, 3])
        self.assertEqual(cache.stats()["saved_tokens"], 3)
        self.assertEqual(cache.stats()["recomputed_tokens"], 1)
        lib.llama_memory_seq_rm.assert_called_once_with(2, 0, 3, -1)

    def test_rejected_prefix_truncation_counts_full_recompute(self):
        from blackchpok_ide.native.kv import CacheManager
        lib = Mock()
        lib.llama_get_memory.return_value = 2
        lib.llama_memory_seq_pos_max.side_effect = [3, 3, -1]
        lib.llama_memory_seq_rm.return_value = False
        cache = CacheManager(lib, 1, capacity=128)
        cache.set_tokens([1, 2, 3, 4])
        self.assertEqual(cache.prepare([1, 2, 3, 4], reserve_logits=True), 0)
        self.assertEqual(cache.stats()["saved_tokens"], 0)
        self.assertEqual(cache.stats()["recomputed_tokens"], 4)
        self.assertEqual(cache.stats()["reuse_hits"], 0)

    def test_retained_cache_cannot_use_freed_context(self):
        from blackchpok_ide.native.kv import CacheManager, CacheError
        lib = Mock()
        cache = CacheManager(lib, 1, capacity=128)
        cache.invalidate()
        with self.assertRaises(CacheError):
            cache.prepare([1, 2])
        with self.assertRaises(CacheError):
            cache.clear()
        lib.llama_get_memory.assert_not_called()

    def test_abort_clears_even_when_shadow_length_matches(self):
        from blackchpok_ide.native.kv import CacheManager
        lib = Mock()
        lib.llama_get_memory.return_value = 2
        lib.llama_memory_seq_pos_max.return_value = -1
        cache = CacheManager(lib, 1, capacity=128)
        cache.set_tokens([1, 2])
        self.assertEqual(cache.resync(), 0)
        lib.llama_memory_clear.assert_called_once_with(2, True)
        self.assertEqual(cache.length, 0)

    def test_unverified_clear_does_not_allow_cache_reuse(self):
        from blackchpok_ide.native.kv import CacheManager, CacheError
        lib = Mock()
        lib.llama_get_memory.return_value = 2
        lib.llama_memory_seq_pos_max.return_value = 1
        cache = CacheManager(lib, 1, capacity=128)
        cache.set_tokens([1, 2])
        with self.assertRaises(CacheError):
            cache.clear()
        with self.assertRaises(CacheError):
            cache.prepare([1, 2])
        self.assertEqual(cache.length, 0)

    def test_overflow_is_not_silently_truncated(self):
        from blackchpok_ide.native.kv import CacheManager, CacheError
        lib = Mock()
        lib.llama_get_memory.return_value = 2
        lib.llama_memory_seq_pos_max.return_value = -1
        cache = CacheManager(lib, 1, capacity=2)
        with self.assertRaises(CacheError):
            cache.prepare([1, 2, 3])


class NativeCancellationTicketTests(unittest.TestCase):
    def test_native_terminal_releases_lifetime_before_consumer_stops(self):
        from blackchpok_ide.native.engine import NativeEngine, StreamChunk
        engine = NativeEngine()
        def chunks(*args, **kwargs):
            yield StreamChunk(done=True, finish_reason="stop")
        with patch.object(engine, "_generate_stream_locked", side_effect=chunks):
            stream = engine.generate_stream("fixture")
            self.assertTrue(next(stream).done)
            self.assertEqual(engine._active_operation, "")
            self.assertFalse(engine.unload())
            stream.close()

    def test_cancel_fences_admitted_but_not_future_requests(self):
        from blackchpok_ide.native.api import NativeRuntime
        from blackchpok_ide.native.engine import NativeEngine
        engine = NativeEngine()
        runtime = NativeRuntime(manager=Mock(), engine=engine)
        first = runtime._enter("fixture")
        native = engine.cancellation_ticket()
        runtime.cancel_generation()
        self.assertTrue(runtime._request_stopped(first))
        self.assertNotEqual(engine.cancellation_ticket(), native)
        second = runtime._enter("fixture")
        self.assertFalse(runtime._request_stopped(second))
        runtime._leave()
        runtime._leave()

    def test_api_terminal_releases_pending_and_nested_stream(self):
        from blackchpok_ide.native.api import NativeRuntime
        from blackchpok_ide.native.engine import StreamChunk
        closed = []
        def chunks(*args, **kwargs):
            try:
                yield StreamChunk(done=True, finish_reason="stop")
            finally:
                closed.append(True)
        fake = SimpleNamespace(generate_stream=chunks, model_path="fixture")
        runtime = NativeRuntime(manager=Mock(), engine=fake)
        stream = runtime.generate_stream("fixture")
        self.assertTrue(next(stream)["done"])
        self.assertEqual(runtime._pending, 0)
        self.assertEqual(closed, [True])
        stream.close()

    def test_missing_terminal_record_is_not_successful(self):
        from blackchpok_ide.native.api import NativeRuntime
        from blackchpok_ide.native.engine import StreamChunk
        fake = SimpleNamespace(generate_stream=lambda *a, **kw: iter([StreamChunk(text="x")]))
        runtime = NativeRuntime(manager=Mock(), engine=fake)
        self.assertEqual(len(list(runtime.generate_stream("fixture"))), 1)
        self.assertFalse(runtime._requests[-1].ok)
        self.assertEqual(runtime._pending, 0)

    def test_embedding_batch_cancellation_never_publishes_partial_vectors(self):
        from blackchpok_ide.native.embeddings import EmbeddingService, EmbeddingUnavailable
        stop = threading.Event()
        fake = SimpleNamespace(loaded=True, embed=Mock(side_effect=lambda texts, **kw:
                               [[1.0] for _ in texts]))
        service = EmbeddingService(fake, model_tag="fixture")
        with self.assertRaises(EmbeddingUnavailable):
            service.encode(["x"] * 9, should_stop=stop.is_set,
                           on_progress=lambda *args: stop.set())
        fake.embed.assert_called_once()


class NativeShutdownOwnershipTests(unittest.TestCase):
    def test_shutdown_waits_for_direct_stream_and_closes_admission(self):
        from blackchpok_ide.native.engine import NativeEngine, StreamChunk, EngineError
        engine = NativeEngine()
        engine.model = Mock()
        context = SimpleNamespace(_lock=threading.RLock(), cancel=Mock(), free=Mock())
        engine.context = context
        model = engine.model
        def chunks(*args, **kwargs):
            yield StreamChunk(text="fixture")
        with patch.object(engine, "_generate_stream_locked", side_effect=chunks):
            stream = engine.generate_stream("fixture")
            next(stream)
            engine.request_shutdown()
            self.assertTrue(engine.closing)
            self.assertFalse(engine.wait_shutdown(0))
            context.free.assert_not_called()
            with self.assertRaises(EngineError):
                engine.embed(["new"])
            stream.close()
            self.assertTrue(engine.wait_shutdown(2))
            context.free.assert_called_once()
            model.free.assert_called_once()
            self.assertFalse(engine.loaded)
            self.assertTrue(engine.shutdown_status()["released"])

    def test_shutdown_failure_is_not_reported_as_resource_release(self):
        from blackchpok_ide.native.engine import NativeEngine
        engine = NativeEngine()
        with patch.object(engine, "_unload_locked", side_effect=RuntimeError("fixture failure")):
            engine.request_shutdown()
            self.assertTrue(engine._shutdown_done.wait(2))
            self.assertFalse(engine.wait_shutdown(0))
            self.assertIn("fixture failure", engine.shutdown_status()["error"])
            self.assertFalse(engine.shutdown_status()["released"])

    def test_runtime_shutdown_closes_direct_engine_admission(self):
        from blackchpok_ide.native.engine import NativeEngine, EngineError
        from blackchpok_ide.native.api import NativeRuntime
        engine = NativeEngine()
        runtime = NativeRuntime(manager=Mock(), engine=engine)
        runtime.shut_down()
        self.assertTrue(engine.wait_shutdown(2))
        with self.assertRaises(EngineError):
            next(engine.generate_stream("fixture"))
        with self.assertRaises(EngineError):
            engine.benchmark()


class NativeGGUFMetadataBoundsTests(unittest.TestCase):
    @staticmethod
    def fixture(path, values=b"", *, version=3, kv=0, tensors=1):
        import struct
        path.write_bytes(b"GGUF" + struct.pack("<IQQ", version, tensors, kv) + values)

    @staticmethod
    def field(key, kind, value):
        import struct
        raw = key.encode("utf-8")
        return struct.pack("<Q", len(raw)) + raw + struct.pack("<I", kind) + value

    def test_unknown_and_nested_metadata_types_rejected(self):
        import struct
        from blackchpok_ide.native import gguf
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            for field in (self.field("unknown", 999, b"\0"),
                          self.field("nested", 9, struct.pack("<IQ", 9, 0))):
                self.fixture(path, field, kv=1)
                with self.assertRaises(gguf.GgufError):
                    gguf.read_meta(path)

    def test_duplicate_and_oversized_metadata_rejected(self):
        import struct
        from blackchpok_ide.native import gguf
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            field = self.field("same", 4, struct.pack("<I", 7))
            self.fixture(path, field * 2, kv=2)
            self.assertIn("_error", gguf.read_meta_safe(path).values)
            self.fixture(path, self.field("array", 9, struct.pack("<IQ", 8, 10**12)), kv=1)
            self.assertIn("_error", gguf.read_meta_safe(path).values)

    def test_nonfinite_and_nonregular_metadata_refused(self):
        import struct
        from blackchpok_ide.native import gguf
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            self.fixture(path, self.field("arch.block_count", 12, struct.pack("<d", float("inf"))), kv=1)
            self.assertIn("_error", gguf.read_meta_safe(path).values)
            self.assertFalse(gguf.looks_like_gguf(folder))

    def test_metadata_only_read_uses_bounded_array_skip(self):
        import struct
        from blackchpok_ide.native import gguf
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            item = struct.pack("<Q", 1) + b"a"
            self.fixture(path, self.field("tokenizer.ggml.tokens", 9,
                         struct.pack("<IQ", 8, 2) + item * 2), kv=1)
            self.assertEqual(gguf.read_meta(path).vocab_size, 2)
            self.assertEqual(gguf.read_meta(path, keep_arrays=True).values["tokenizer.ggml.tokens"], ["a", "a"])


class NativeGGUFTensorLayoutTests(unittest.TestCase):
    @staticmethod
    def file(path, tensors, data=b"", alignment=32):
        import struct
        header = b"GGUF" + struct.pack("<IQQ", 3, len(tensors), 1)
        key = b"general.alignment"
        header += struct.pack("<Q", len(key)) + key + struct.pack("<II", 4, alignment)
        for name, dims, kind, offset in tensors:
            name = name.encode()
            header += struct.pack("<Q", len(name)) + name
            header += struct.pack("<I", len(dims))
            header += b"".join(struct.pack("<Q", dim) for dim in dims)
            header += struct.pack("<IQ", kind, offset)
        if alignment:
            header += bytes((-len(header)) % alignment)
        path.write_bytes(header + data)

    def test_exact_quantized_tensor_extent_is_accepted(self):
        from blackchpok_ide.native import gguf, inspect as inspect_mod
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            self.file(path, [("weight", [256], 12, 0)], bytes(144))
            meta = gguf.read_meta(path, validate_layout=True)
            self.assertTrue(meta.layout_verified)
            self.assertEqual(meta.tensor_data_bytes, 144)
            result = inspect_mod.verify_integrity(path)
            self.assertTrue(result["ok"])
            self.assertFalse(result["content_authenticated"])

    def test_header_only_and_truncated_weight_fail_integrity(self):
        from blackchpok_ide.native import inspect as inspect_mod
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            self.file(path, [("weight", [256], 12, 0)], bytes(143))
            self.assertFalse(inspect_mod.verify_integrity(path)["ok"])
            self.file(path, [("weight", [256], 12, 0)])
            self.assertFalse(inspect_mod.verify_integrity(path)["ok"])

    def test_overlaps_invalid_dimensions_and_types_are_rejected(self):
        from blackchpok_ide.native import gguf
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            cases = (
                [("a", [16], 0, 0), ("b", [16], 0, 32)],
                [("a", [31], 2, 0)],
                [("a", [16], 999, 0)],
                [("a", [0], 0, 0)],
                [("a", [16], 0, 1)],
                [("a", [16], 0, 0), ("a", [16], 0, 64)],
            )
            for tensors in cases:
                with self.subTest(tensors=tensors):
                    self.file(path, tensors, bytes(128))
                    with self.assertRaises(gguf.GgufError):
                        gguf.read_meta(path, validate_layout=True)

    def test_invalid_candidate_does_not_evict_working_model(self):
        from blackchpok_ide.native import engine
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            path.write_bytes(b"not gguf")
            runtime = engine.NativeEngine()
            runtime._lib = Mock()
            model, context = Mock(), Mock()
            runtime.model, runtime.context = model, context
            with self.assertRaises(engine.NativeInputError):
                runtime.load(path, engine.LoadOptions(n_ctx=512))
            self.assertIs(runtime.model, model)
            self.assertIs(runtime.context, context)
            model.free.assert_not_called()
            context.free.assert_not_called()


class NativeGGUFCacheSafetyTests(unittest.TestCase):
    def test_metadata_revision_uses_consistent_descriptor_observations(self):
        from blackchpok_ide.native import gguf
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            NativeGGUFMetadataBoundsTests.fixture(path)
            # The reader must not mix path-stat and descriptor-stat identity.
            with patch.object(Path, "stat", side_effect=AssertionError("mixed stat APIs")):
                self.assertEqual(gguf.read_meta(path).tensor_count, 1)
                self.assertTrue(gguf._fingerprint(path))

    def test_poisoned_cache_reparses_real_metadata(self):
        from blackchpok_ide.native import gguf
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            NativeGGUFMetadataBoundsTests.fixture(path)
            key = str(path.resolve())
            fake = {"stamp": gguf._fingerprint(path),
                    "meta": {"version": 3, "tensor_count": "invalid",
                             "kv_count": 0, "values": {}, "arrays": {}}}
            with patch.object(gguf, "_META_CACHE", {key: fake}), \
                 patch.object(gguf, "_META_CACHE_LOADED", True), \
                 patch.object(gguf, "_META_CACHE_DIRTY", False), \
                 patch.object(gguf, "_cache_path", return_value=Path(folder) / "cache.json"):
                result = gguf.read_meta_cached(path)
                self.assertEqual(result.tensor_count, 1)
                self.assertFalse(result.layout_verified)

    def test_oversized_cache_is_not_parsed(self):
        from blackchpok_ide.native import gguf
        with tempfile.TemporaryDirectory() as folder:
            cache = Path(folder) / "cache.json"
            cache.write_bytes(b"x" * 65)
            with patch.object(gguf, "_META_CACHE", {}), \
                 patch.object(gguf, "_META_CACHE_LOADED", False), \
                 patch.object(gguf, "_CACHE_FILE_BYTES", 64), \
                 patch.object(gguf, "_cache_path", return_value=cache), \
                 patch.object(gguf.json, "loads") as loads:
                gguf._load_cache()
                loads.assert_not_called()

    def test_failed_publication_retains_dirty_state_and_old_file(self):
        from blackchpok_ide.native import gguf
        with tempfile.TemporaryDirectory() as folder:
            cache = Path(folder) / "cache.json"
            cache.write_bytes(b"old")
            with patch.object(gguf, "_META_CACHE", {}), \
                 patch.object(gguf, "_META_CACHE_DIRTY", True), \
                 patch.object(gguf, "_cache_path", return_value=cache), \
                 patch.object(gguf.os, "replace", side_effect=OSError("fixture")):
                gguf._save_cache()
                self.assertTrue(gguf._META_CACHE_DIRTY)
                self.assertEqual(cache.read_bytes(), b"old")
                self.assertEqual(list(Path(folder).iterdir()), [cache])


class NativeSamplerSafetyTests(unittest.TestCase):
    def test_normalization_is_finite_and_request_local(self):
        from blackchpok_ide.native.sampling import SamplingParams
        original = SamplingParams(temperature=float("nan"), repeat_penalty=0,
                                  seed=2**80, stop=["END", "END"])
        result = original.normalised()
        self.assertEqual(result.temperature, 0.7)
        self.assertEqual(result.repeat_penalty, 1.0)
        self.assertTrue(0 <= result.seed < 0xffffffff)
        self.assertEqual(result.stop, ("END",))
        self.assertEqual(original.seed, 2**80)

    def test_stop_matcher_uses_earliest_match_and_latches(self):
        from blackchpok_ide.native.sampling import StopMatcher
        matcher = StopMatcher(("LATE", "EARLY"))
        self.assertEqual(matcher.feed("ok EAR"), "ok ")
        self.assertEqual(matcher.feed("LY hidden LATE"), "")
        self.assertEqual(matcher.matched, "EARLY")
        self.assertEqual(matcher.feed("never show"), "")
        self.assertEqual(matcher.flush(), "")

    def test_null_child_sampler_frees_parent_without_native_add(self):
        from blackchpok_ide.native.sampling import SamplerChain, SamplingParams
        lib = Mock()
        lib.llama_sampler_chain_init.return_value = 1
        lib.llama_sampler_init_greedy.return_value = 0
        with self.assertRaises(RuntimeError):
            SamplerChain(lib, SamplingParams(temperature=0, repeat_penalty=1))
        lib.llama_sampler_chain_add.assert_not_called()
        lib.llama_sampler_free.assert_called_once_with(1)

    def test_grammar_initialization_failure_never_uses_unconstrained_sampler(self):
        from blackchpok_ide.native.sampling import SamplerChain, SamplingParams, GrammarUnsupported
        lib = Mock()
        lib.llama_sampler_chain_init.return_value = 1
        lib.llama_sampler_init_grammar.return_value = 0
        with self.assertRaises(GrammarUnsupported):
            SamplerChain(lib, SamplingParams(grammar="root ::= [A]", temperature=0),
                         vocab=2, n_vocab=10)
        lib.llama_sampler_init_greedy.assert_not_called()
        lib.llama_sampler_free.assert_called_once_with(1)

    def test_released_sampler_never_enters_native_backend(self):
        from blackchpok_ide.native.sampling import SamplerChain, SamplingParams
        lib = Mock()
        lib.llama_sampler_chain_init.return_value = 1
        lib.llama_sampler_init_greedy.return_value = 2
        sampler = SamplerChain(lib, SamplingParams(temperature=0, repeat_penalty=1))
        sampler.free()
        with self.assertRaises(RuntimeError):
            sampler.sample(3)
        lib.llama_sampler_sample.assert_not_called()
        lib.llama_sampler_free.assert_called_once_with(1)


class NativeBindingAdmissionTests(unittest.TestCase):
    def test_explicit_native_root_rejects_ambiguous_nested_binaries(self):
        from blackchpok_ide.native import _bindings as bindings
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for name in ("one", "two"):
                (root / name).mkdir()
                (root / name / bindings.LLAMA_DLL).touch()
            with self.assertRaises(bindings.NativeUnavailable):
                bindings.find_library(root)
            direct = root / bindings.LLAMA_DLL
            direct.touch()
            self.assertEqual(bindings.find_library(root), direct.resolve())

    def test_required_export_failure_has_exact_missing_symbols(self):
        from blackchpok_ide.native import _bindings as bindings
        bound = dict.fromkeys(bindings._REQUIRED_EXPORTS, object())
        bound.pop("llama_decode")
        with self.assertRaisesRegex(bindings.NativeUnavailable, "llama_decode"):
            bindings._require_exports(bound)

    def test_loaded_library_cannot_be_silently_reset(self):
        from blackchpok_ide.native import _bindings as bindings
        with patch.object(bindings.LlamaLibrary, "_instance", object()):
            with self.assertRaises(bindings.NativeUnavailable):
                bindings.reset_library()

    def test_backend_initialization_is_idempotent(self):
        from blackchpok_ide.native import _bindings as bindings
        lib = bindings.LlamaLibrary.__new__(bindings.LlamaLibrary)
        lib._backend_lock = threading.RLock()
        lib._initialized = False
        with patch.object(lib, "_backend_init_locked") as initialize:
            lib.backend_init()
            lib.backend_init()
            initialize.assert_called_once()


class NativeChatBoundaryTests(unittest.TestCase):
    def test_native_chat_uses_writable_utf8_buffer(self):
        from blackchpok_ide.native.chatfmt import ChatFormatter
        lib = Mock()
        content = "Привіт".encode("utf-8")
        def render(template, array, count, add, buffer, size):
            self.assertEqual(array[0].content, content)
            self.assertGreater(size, len(content))
            buffer[:len(content)] = content
            return len(content)
        lib.llama_chat_apply_template.side_effect = render
        formatter = ChatFormatter(lib, 1, template="{% for m in messages %}{% endfor %}")
        self.assertEqual(formatter.render([{"role": "user", "content": "Привіт"}]), "Привіт")
        with self.assertRaises(ValueError):
            formatter.render([{"role": "user", "content": "a\x00b"}])

    def test_no_tool_registry_means_plain_text_not_call(self):
        from blackchpok_ide.native.chatfmt import ToolCallParser
        from blackchpok_ide import tool_dialect
        body = '<tool_call>{"name":"read_file","arguments":{"path":"x"}}</tool_call>'
        parser = ToolCallParser(known=set())
        self.assertEqual(parser.feed(body), body)
        self.assertEqual(parser.native_calls(), [])
        self.assertEqual(tool_dialect.extract_native_calls(body, []), [])

    def test_malformed_and_duplicate_arguments_never_become_empty_call(self):
        from blackchpok_ide.native.chatfmt import extract_tool_calls
        from blackchpok_ide import tool_dialect
        cases = (
            '{"tool":"read_file","arguments":"invalid"}',
            '{"tool":"read_file","arguments":[]}',
            '{"tool":"read_file","arguments":{"path":"a","path":"b"}}',
            '{"tool":"read_file","arguments":{"value":NaN}}',
        )
        for body in cases:
            with self.subTest(body=body):
                self.assertEqual(extract_tool_calls(body, known={"read_file"}), [])
                self.assertEqual(tool_dialect.extract_native_calls(
                    "<tool_call>" + body + "</tool_call>", {"read_file"}), [])
        self.assertEqual(len(extract_tool_calls(
            '{"tool":"read_file","arguments":{"path":"a"}}', known={"read_file"})), 1)

    def test_incomplete_dsml_call_not_dispatched(self):
        from blackchpok_ide import tool_dialect
        body = '<|DSML| invoke name="read_file"><|DSML| parameter name="path" string="true">a'
        self.assertEqual(tool_dialect.extract_native_calls(body, {"read_file"}), [])


class NativeVisionLifecycleTests(unittest.TestCase):
    def test_vision_uses_requested_bos_and_batch_without_expansion(self):
        import ctypes
        from blackchpok_ide.native import vision
        projector = vision.MtmdVision(Path("."), "", 1)
        lib = Mock()
        projector.lib, projector.ctx = lib, 2
        lib.mtmd_bitmap_init.return_value = 3
        lib.mtmd_input_chunks_init.return_value = 4
        lib.mtmd_tokenize.return_value = 0
        def tokenize(ctx, chunks, inp, bitmaps, count):
            data = ctypes.cast(inp, ctypes.POINTER(vision._MtmdInputText)).contents
            self.assertFalse(data.add_special)
            return 0
        def evaluate(ctx, model, chunks, pos, seq, batch, last, past):
            self.assertEqual(batch, 8)
            ctypes.cast(past, ctypes.POINTER(ctypes.c_int32)).contents.value = 5
            return 0
        lib.mtmd_tokenize.side_effect = tokenize
        lib.mtmd_helper_eval_chunks.side_effect = evaluate
        with patch.object(vision, "_decode_to_rgb", return_value=(1, 1, b"abc")):
            self.assertEqual(projector.eval_prompt_with_images(
                context_handle=1, prompt=projector.marker, image_blobs=[b"fixture"],
                n_batch=8, add_bos=False), 5)
        lib.mtmd_input_chunks_free.assert_called_once()
        lib.mtmd_bitmap_free.assert_called_once()

    def test_cancel_before_vision_allocation(self):
        from blackchpok_ide.native import vision
        projector = vision.MtmdVision(Path("."), "", 1)
        projector.lib, projector.ctx = Mock(), 2
        self.assertEqual(projector.eval_prompt_with_images(
            context_handle=1, prompt=projector.marker, image_blobs=[b"fixture"],
            should_stop=lambda: True), -1)
        projector.lib.mtmd_bitmap_init.assert_not_called()

    def test_freed_vision_does_not_enter_backend(self):
        from blackchpok_ide.native import vision
        projector = vision.MtmdVision(Path("."), "", 1)
        lib = Mock()
        projector.lib, projector.ctx = lib, 2
        projector.free()
        projector.free()
        self.assertFalse(projector.ready)
        self.assertEqual(projector.eval_prompt_with_images(
            context_handle=1, prompt=projector.marker, image_blobs=[b"fixture"]), -1)
        lib.mtmd_free.assert_called_once()
        lib.mtmd_bitmap_init.assert_not_called()


class NativeEmbeddingResourceTests(unittest.TestCase):
    def test_oversized_request_never_reaches_native_engine(self):
        from blackchpok_ide.native.embeddings import EmbeddingService, EmbeddingUnavailable, MAX_REQUEST_TEXTS
        fake = SimpleNamespace(loaded=True, embed=Mock())
        service = EmbeddingService(fake, model_tag="fixture")
        with self.assertRaises(EmbeddingUnavailable):
            service.encode(["x"] * (MAX_REQUEST_TEXTS + 1))
        fake.embed.assert_not_called()

    def test_cache_retention_preserves_shared_database_tables(self):
        import sqlite3
        from contextlib import closing
        from blackchpok_ide.native import embeddings
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "shared.db"
            fake = SimpleNamespace(loaded=True, embed=Mock(side_effect=lambda texts, **kw:
                                   [[float(ord(text[0])), 1.0] for text in texts]))
            with patch.object(embeddings, "MAX_CACHE_ROWS", 2):
                service = embeddings.EmbeddingService(fake, path, model_tag="fixture")
                with closing(sqlite3.connect(path)) as conn, conn:
                    conn.execute("CREATE TABLE unrelated (value TEXT)")
                    conn.execute("INSERT INTO unrelated VALUES ('retain')")
                service.encode(["a", "b", "c"])
                self.assertEqual(service.stats()["cached_vectors"], 2)
                with closing(sqlite3.connect(path)) as conn:
                    self.assertEqual(conn.execute("SELECT value FROM unrelated").fetchone()[0], "retain")

    def test_cosine_remains_finite_for_extreme_vectors(self):
        from blackchpok_ide.native.embeddings import cosine, top_k
        self.assertAlmostEqual(cosine([1e300, 1e300], [1e300, 1e300]), 1.0)
        self.assertAlmostEqual(cosine([1e-300, 1e-300], [-1e-300, -1e-300]), -1.0)
        self.assertEqual(cosine([float("nan")], [1.0]), 0.0)
        self.assertEqual(top_k([1.0], iter([("a", [-1.0]), ("b", [1.0])]), 1), [("b", 1.0)])


class NativeLoadAndBatchAdmissionTests(unittest.TestCase):
    def test_load_options_are_validated_and_copied_before_native_access(self):
        from blackchpok_ide.native import engine
        options = engine.LoadOptions(n_ctx=512, n_batch=1024, n_ubatch=768)
        result = options.validated()
        self.assertEqual((result.n_batch, result.n_ubatch), (512, 512))
        self.assertEqual((options.n_batch, options.n_ubatch), (1024, 768))
        for invalid in (engine.LoadOptions(n_ctx=-1), engine.LoadOptions(n_batch=2**32),
                        engine.LoadOptions(n_threads=True), engine.LoadOptions(cache_type_k="unknown")):
            with self.assertRaises(engine.NativeInputError):
                invalid.validated()

    def test_invalid_load_options_do_not_evict_model_or_touch_backend(self):
        from blackchpok_ide.native import engine
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "model.gguf"
            path.touch()
            runtime = engine.NativeEngine()
            runtime.model, runtime.context = Mock(), Mock()
            with patch.object(engine, "load_library") as library:
                with self.assertRaises(engine.NativeInputError):
                    runtime.load(path, engine.LoadOptions(n_batch=-1))
                library.assert_not_called()
                runtime.model.free.assert_not_called()
                runtime.context.free.assert_not_called()

    def test_incomplete_batch_is_freed_before_decode(self):
        from blackchpok_ide.native import engine
        context = engine.EngineContext.__new__(engine.EngineContext)
        context.lib = Mock()
        context.handle = 1
        batch = SimpleNamespace(token=None)
        context.lib.llama_batch_init.return_value = batch
        with self.assertRaises(engine.EngineError):
            context._decode_chunk([1], 0, last_logits=True)
        context.lib.llama_batch_free.assert_called_once_with(batch)
        context.lib.llama_decode.assert_not_called()

    def test_retry_context_clamps_batch_without_mutating_caller(self):
        from blackchpok_ide.native.engine import LoadOptions, _replace_ctx
        initial = LoadOptions(n_ctx=4096, n_batch=2048, n_ubatch=1024)
        retry = _replace_ctx(initial, 512)
        self.assertEqual((retry.n_batch, retry.n_ubatch), (512, 512))
        self.assertEqual(initial.n_batch, 2048)


class NativePublicationAndSelectionTests(unittest.TestCase):
    def test_new_pending_selection_survives_previous_model_load(self):
        from blackchpok_ide.native import bridge
        fake = SimpleNamespace(engine=SimpleNamespace(loaded=False))
        fake.load_model = Mock(side_effect=lambda target: bridge.remember_model("second"))
        with patch.object(bridge, "_pending_model", "first"), \
             patch.object(bridge, "_selection_epoch", 0), \
             patch.object(bridge, "runtime", return_value=fake):
            self.assertIs(bridge._ensure_loaded("first"), fake)
            fake.load_model.assert_called_once_with("first")
            self.assertEqual(bridge.pending_model(), "second")

    def test_loaded_model_revision_change_refused_before_dispatch(self):
        from blackchpok_ide.native import engine, api
        from blackchpok_ide.native.embeddings import model_revision
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            path.write_bytes(b"old")
            rt_engine = engine.NativeEngine()
            rt_engine.model = SimpleNamespace(path=path, revision=model_revision(path))
            rt_engine.context = object()
            runtime = api.NativeRuntime(manager=Mock(), engine=rt_engine)
            path.write_bytes(b"changed")
            with self.assertRaises(engine.NativeInputError):
                with runtime._dispatch_guard(str(path)):
                    self.fail("Changed model admitted")

    def test_complete_staged_download_recovers_without_network(self):
        from blackchpok_ide.native import manager
        with tempfile.TemporaryDirectory() as folder:
            url = "https://example.invalid/fixture.gguf"
            partial = Path(folder) / "fixture.gguf.part"
            NativeGGUFTensorLayoutTests.file(partial, [("weight", [1], 0, 0)], bytes(4))
            sidecar = partial.with_suffix(".part.meta")
            manager._write_resume_record(sidecar, {
                "source": manager._url_identity(url), "final": manager._url_identity(url, redirected=True),
                "etag": '"fixture"', "total": partial.stat().st_size,
            })
            with patch("urllib.request.urlopen") as request:
                result = manager.ModelManager(folder).download(url)
                request.assert_not_called()
            self.assertTrue(Path(result["path"]).is_file())
            self.assertFalse(partial.exists())
            self.assertFalse(sidecar.exists())

    def test_invalid_complete_partial_is_retained(self):
        from blackchpok_ide.native import manager
        with tempfile.TemporaryDirectory() as folder:
            url = "https://example.invalid/fixture.gguf"
            partial = Path(folder) / "fixture.gguf.part"
            partial.write_bytes(b"unverified")
            sidecar = partial.with_suffix(".part.meta")
            manager._write_resume_record(sidecar, {
                "source": manager._url_identity(url), "final": manager._url_identity(url, redirected=True),
                "etag": '"fixture"', "total": partial.stat().st_size,
            })
            with patch("urllib.request.urlopen") as request:
                with self.assertRaises(manager.ModelManagerError):
                    manager.ModelManager(folder).download(url)
                request.assert_not_called()
            self.assertEqual(partial.read_bytes(), b"unverified")
            self.assertTrue(sidecar.exists())

    def test_bridge_preserves_prose_with_json_examples(self):
        from blackchpok_ide.native import bridge
        text = 'Example: {"tool":"read_file","arguments":{"path":"a"}}'
        calls = [{"function": {"name": "read_file", "arguments": '{"path":"a"}'}}]
        self.assertEqual(bridge._strip_calls(text, calls), text)


class HardwareObservationSafetyTests(unittest.TestCase):
    def test_zero_free_memory_never_falls_back_to_total(self):
        from blackchpok_ide.hardware import HardwareProfile, GpuInfo
        profile = HardwareProfile(ram_total_gb=64, ram_available_gb=0,
                                  ram_available_known=True,
                                  gpus=[GpuInfo("GPU", 12, backend="cuda", vram_available_gb=0)])
        self.assertEqual(profile.ram_budget_gb, 0)
        self.assertEqual(profile.vram_budget_gb, 0)

    def test_selected_backend_and_budget_belong_to_same_device(self):
        from blackchpok_ide.hardware import HardwareProfile, GpuInfo
        profile = HardwareProfile(gpus=[
            GpuInfo("busy CUDA", 24, backend="cuda", vram_available_gb=1),
            GpuInfo("free ROCm", 12, backend="rocm", vram_available_gb=10)])
        self.assertEqual(profile.backend, "rocm")
        self.assertEqual(profile.vram_budget_gb, 9)

    def test_nvidia_observations_keep_identical_model_devices_distinct(self):
        from blackchpok_ide import hardware
        with patch.object(hardware, "_run", return_value=(
                "GPU, 12288, 580.0, 1024, GPU-a\nGPU, 12288, 580.0, 8192, GPU-b")):
            devices = hardware._merge_gpus(hardware._nvidia_gpus(), [])
        self.assertEqual(len(devices), 2)
        self.assertEqual(devices[1].vram_available_gb, 8)

    def test_hardware_snapshot_refreshes_free_memory_without_aliasing(self):
        from blackchpok_ide import hardware
        with patch.object(hardware, "_CACHED_STATIC_HW", None), \
             patch.object(hardware, "_cpu_name", return_value="CPU"), \
             patch.object(hardware, "_windows_registry_gpus", return_value=[]), \
             patch.object(hardware, "_memory_gb", return_value=(64, 32)), \
             patch.object(hardware, "_nvidia_gpus", side_effect=[
                 [hardware.GpuInfo("GPU", 12, backend="cuda", vram_available_gb=8)],
                 [hardware.GpuInfo("GPU", 12, backend="cuda", vram_available_gb=3)]]):
            first, second = hardware.detect(), hardware.detect()
            self.assertEqual(first.vram_budget_gb, 7)
            self.assertEqual(second.vram_budget_gb, 2)
            first.gpus[0].vram_gb = 99
            self.assertEqual(second.gpus[0].vram_gb, 12)


class HardwarePlacementSafetyTests(unittest.TestCase):
    def test_unified_memory_is_one_pool_and_never_double_counted(self):
        from blackchpok_ide import hardware as hw
        from dataclasses import replace
        profile = hw.HardwareProfile(ram_total_gb=128, ram_available_gb=32,
            ram_available_known=True, arch="aarch64",
            gpus=[hw.GpuInfo("NVIDIA GB10", 128, vendor="nvidia", backend="cuda",
                 vram_available_gb=32, shared_system_memory=True)])
        self.assertEqual(profile.usable_gb, profile.ram_budget_gb)
        choice = replace(hw.MODEL_CATALOG[0], approx_gb=profile.ram_budget_gb+2)
        self.assertFalse(hw.fit(profile, choice, target_ctx=1024).fits_memory)
        profile.ram_available_known = False
        self.assertEqual(profile.vram_budget_gb, 0)

    def test_cpu_target_is_hard_ceiling(self):
        from blackchpok_ide import hardware as hw
        profile = hw.HardwareProfile(ram_total_gb=32, ram_available_gb=24)
        result = hw.fit(profile, hw.MODEL_CATALOG[0], target_ctx=777)
        self.assertTrue(result.fits_memory)
        self.assertLessEqual(result.plan.ctx_size, 777)
        self.assertLessEqual(result.plan.batch, result.plan.ctx_size)

    def test_insufficient_memory_is_not_a_launchable_plan(self):
        from blackchpok_ide import hardware as hw
        profile = hw.HardwareProfile(ram_total_gb=64, ram_available_known=True)
        result = hw.fit(profile, hw.MODEL_CATALOG[0])
        self.assertFalse(result.fits_memory)
        with self.assertRaises(ValueError):
            result.plan.args()

    def test_hybrid_checks_both_memory_budgets(self):
        from blackchpok_ide import hardware as hw
        profile = hw.HardwareProfile(ram_available_gb=16, ram_total_gb=32,
            gpus=[hw.GpuInfo("GPU", 8, backend="cuda", vram_available_gb=8)])
        choice = hw.MODEL_CATALOG[5]
        result = hw.fit(profile, choice, target_ctx=4096)
        self.assertTrue(result.fits_memory)
        self.assertEqual(result.speed, "hybrid")
        self.assertLessEqual(result.ram_needed_gb, profile.ram_budget_gb)
        self.assertLessEqual(result.vram_needed_gb, profile.vram_budget_gb)

    def test_ram_kv_cannot_make_oversized_gpu_weights_fit(self):
        from blackchpok_ide import hardware as hw
        profile = hw.HardwareProfile(ram_available_gb=8, ram_total_gb=8,
            gpus=[hw.GpuInfo("GPU", 4, backend="cuda")])
        result = hw.fit(profile, hw.MODEL_CATALOG[-1], target_ctx=4096)
        self.assertFalse(result.fits_memory)
        self.assertFalse(result.fits_vram)
