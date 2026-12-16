"""Exercise the real agent loop and file registry with a scripted model."""
import json
import tempfile
import threading
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

from blackchpok_ide.agent import AgentRunner, AgentSession
from blackchpok_ide.agent_tools import ToolRegistry, TOOL_SCHEMAS
from blackchpok_ide.llm_client import ChatResult
from blackchpok_ide import permissions, semantic_router, task_lifecycle, tool_specs, tool_protocol


def call(token, name, **arguments):
    return {"id": token, "type": "function", "function": {
        "name": name, "arguments": json.dumps(arguments)}}


class RunnerLoopTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        runner = AgentRunner.__new__(AgentRunner)
        runner.workspace = Path(temp.name)
        runner.registry = ToolRegistry(runner.workspace)
        runner.agent_settings = SimpleNamespace(
            model_decides=True, max_steps=5, parallel_tools=False,
            confirm_commands=False, auto_open_site=False, context_char_limit=24000)
        runner.llm_settings = SimpleNamespace(model="scripted", max_tokens=512)
        runner.tools_enabled = True
        runner.permission_mode = permissions.WORKSPACE
        runner._cancel = threading.Event()
        runner._thread = SimpleNamespace(is_alive=lambda: True)
        runner.state = SimpleNamespace(constraints=[], private=False)
        runner.intent = None
        runner.semantic_decision = None
        runner.mcp_manager = None
        runner.lifecycle = task_lifecycle.TurnLifecycle()
        runner.session = AgentSession(runner.agent_settings, runner.workspace)
        runner.session.add_user("Create and verify main.py")
        runner._turn_user_text = "Create and verify main.py"
        runner.session.build = lambda: list(runner.session.messages)
        runner._observations = []
        runner._touched_files = []
        runner._error = ""
        runner._last_answer = ""
        runner._empty_turns = 0
        runner._pending_hint = []
        runner._syntax_repairs = 0
        runner._evidence_retry_used = False
        runner._schemas_dirty = False
        names = {"write_file", "edit_file", "read_file", "list_dir"}
        schemas = [item for item in TOOL_SCHEMAS if item["function"]["name"] in names]
        runner._specs = tool_specs.specs_for_schemas(schemas)
        runner.tool_schemas = Mock(return_value=schemas)
        runner.refresh_budget_for_request = Mock()
        runner._announce_budget = Mock()
        runner.auto_free_context = Mock(return_value=0)
        runner._render_digest = Mock()
        runner._publish_stats = Mock()
        runner._attach_capture = Mock()
        runner._emit = Mock()
        self.runner = runner

    def run_script(self, *results):
        self.runner._ask = Mock(side_effect=results)
        with patch("blackchpok_ide.agent.time.sleep"):
            self.runner._loop(Mock())

    def require_file(self):
        self.runner.semantic_decision = semantic_router.Decision(
            semantic_router.Intent.CREATE, "Create main.py", frozenset(),
            True, False, requirements=frozenset({task_lifecycle.Requirement.FILE_CHANGE}))

    def test_file_creation_then_final_answer(self):
        self.require_file()
        self.run_script(
            ChatResult("", [call("write-1", "write_file", path="main.py", content="print(1)\n")],
                       finish_reason="tool_calls"),
            ChatResult("Created main.py.", [], finish_reason="stop"))
        self.assertEqual((self.runner.workspace / "main.py").read_text().strip(), "print(1)")
        evidence = task_lifecycle.collect(self.runner._observations)
        self.assertEqual(evidence.changed_paths, ("main.py",))
        self.assertEqual(self.runner.lifecycle.model_steps, 2)
        self.assertEqual(self.runner._error, "")
        tools = [m for m in self.runner.session.messages if m["role"] == "tool"]
        self.assertEqual([m["tool_call_id"] for m in tools], ["write-1"])
        self.assertTrue(tool_protocol.decode(tools[0]["content"])["details"]["changed"])

    def test_actual_mutation_event_drives_inline_diff(self):
        from blackchpok_ide.chat_panel import ChatPanel
        self.require_file()
        self.run_script(
            ChatResult("", [call("write", "write_file", path="main.py", content="pass\n")],
                       finish_reason="tool_calls"),
            ChatResult("Created.", [], finish_reason="stop"))
        events = [c.kwargs for c in self.runner._emit.call_args_list
                  if c.args and c.args[0] == "tool_result"]
        self.assertEqual(len(events), 1)
        event = events[0]
        self.assertEqual(event["changed_path"], "main.py")
        self.assertEqual(event["diff_evidence"]["before_state"], "missing")
        ui = SimpleNamespace(_workspace_root=self.runner.workspace, _show_diff=Mock())
        ChatPanel._maybe_show_diff(ui, event)
        ui._show_diff.assert_called_once_with("main.py", "", "pass\n")
        ui._show_diff.reset_mock()
        ChatPanel._maybe_show_diff(ui, {"changed_path": "main.py"})
        (self.runner.workspace / "main.py").write_text("changed", encoding="utf-8")
        ChatPanel._maybe_show_diff(ui, event)
        ui._show_diff.assert_not_called()

    def test_validation_repair_before_completion(self):
        self.require_file()
        self.run_script(
            ChatResult("", [call("bad", "write_file", path="main.py", content="def bad(\n")],
                       finish_reason="tool_calls"),
            ChatResult("", [call("fix", "edit_file", path="main.py", old_string="def bad(", new_string="def good():\n    pass")],
                       finish_reason="tool_calls"),
            ChatResult("Repaired the file.", [], finish_reason="stop"))
        self.assertEqual(self.runner._error, "")
        self.assertEqual(self.runner.lifecycle.model_steps, 3)
        self.assertFalse(self.runner._observations[0].details["validation"]["ok"])
        self.assertTrue(self.runner._observations[1].details["validation"]["ok"])
        from blackchpok_ide.agent import AgentEvent
        from blackchpok_ide.work_log import ActivityLedger
        from blackchpok_ide.chat_activity_view import project_activity
        ledger = ActivityLedger()
        for item in self.runner._emit.call_args_list:
            if item.args and item.args[0] == "tool_result":
                ledger.record(AgentEvent("tool_result", item.args[1], item.kwargs))
        summary = project_activity(ledger.rows).outcomes
        self.assertEqual((summary.source_failed, summary.source_passed), (1, 1))

    def test_javascript_invalid_edit_requires_repair_before_completion(self):
        import shutil
        if not shutil.which("node"):
            self.skipTest("Node.js not installed")
        self.runner.semantic_decision = semantic_router.Decision(
            semantic_router.Intent.CREATE, "Create JavaScript", frozenset(),
            True, False, requirements=frozenset({task_lifecycle.Requirement.FILE_CHANGE}))
        self.run_script(
            ChatResult("", [call("bad", "write_file", path="main.js",
                                content="function calculate() { } catch(e) {}\n")],
                       finish_reason="tool_calls"),
            ChatResult("Done.", [], finish_reason="stop"),
            ChatResult("", [call("fix", "edit_file", path="main.js",
                                old_string="function calculate() { } catch(e) {}",
                                new_string="function calculate() { return 1; }")],
                       finish_reason="tool_calls"),
            ChatResult("Repaired.", [], finish_reason="stop"))
        self.assertEqual(self.runner._error, "")
        self.assertEqual(self.runner._observations[0].details["validation"]["diagnostics"][0]["code"],
                         "JAVASCRIPT_SYNTAX")
        self.assertTrue(self.runner._observations[1].details["validation"]["ok"])

    def test_unvalidated_large_source_cannot_complete_as_verified(self):
        self.require_file()
        with patch("blackchpok_ide.agent_runtime.MAX_VALIDATION_BYTES", 8):
            self.run_script(
                ChatResult("", [call("write", "write_file", path="main.py",
                                     content="print(123456789)\n")], finish_reason="tool_calls"),
                ChatResult("Done.", [], finish_reason="stop"),
                ChatResult("Done.", [], finish_reason="stop"))
        self.assertTrue(self.runner._error)
        self.assertTrue((self.runner.workspace / "main.py").is_file())
        self.assertFalse(self.runner._observations[0].details["validation"]["ok"])
        self.assertEqual(self.runner._observations[0].details["validation"]["diagnostics"][0]["code"],
                         "VALIDATION_LIMIT")
        events = [c.kwargs for c in self.runner._emit.call_args_list
                  if c.args and c.args[0] == "tool_result"]
        self.assertEqual(events[0]["source_check"], "unavailable")

    def test_repair_request_does_not_end_in_assistant_prefill(self):
        self.runner.agent_settings.stream = False
        self.runner.model_caps = None
        self.runner.tools_enabled = False
        self.runner.session.runtime_notice = "Missing evidence."
        history = [{"role": "user", "content": "Inspect the result."},
                   {"role": "assistant", "content": "Done."},
                   {"role": "system", "content": "Missing evidence."}]
        client = Mock()
        self.runner._ask(client, history, [])
        sent = client.chat.call_args.args[0]
        self.assertEqual([m["role"] for m in sent], ["system", "user", "assistant", "user"])
        self.assertEqual(sent[0]["content"], "Missing evidence.")
        self.assertEqual(len(history), 3)

    def test_debug_read_then_number_cannot_complete_as_a_fix(self):
        self.runner.semantic_decision = semantic_router.Decision(
            semantic_router.Intent.DEBUG, "Fix script.js", frozenset(), True, False)
        (self.runner.workspace / "script.js").write_text("broken", encoding="utf-8")
        self.run_script(
            ChatResult("", [call("read", "read_file", path="script.js")],
                       finish_reason="tool_calls"),
            ChatResult("2", [], finish_reason="stop"),
            ChatResult("2", [], finish_reason="stop"))
        self.assertTrue(self.runner._evidence_retry_used)
        self.assertIn("file_change", self.runner._error)
        self.assertNotEqual(self.runner._last_answer, "2")
        self.assertEqual((self.runner.workspace / "script.js").read_text(), "broken")
        self.assertEqual(len(self.runner._observations), 1)

    def test_edit_recovers_with_observed_mutation_when_classifier_omits_requirement(self):
        self.runner.semantic_decision = semantic_router.Decision(
            semantic_router.Intent.EDIT, "Fix main.py", frozenset(), True, False)
        (self.runner.workspace / "main.py").write_text("value = 1\n", encoding="utf-8")
        self.run_script(
            ChatResult("", [call("read", "read_file", path="main.py")],
                       finish_reason="tool_calls"),
            ChatResult("2", [], finish_reason="stop"),
            ChatResult("", [call("fix", "edit_file", path="main.py", old_string="value = 1", new_string="value = 2")],
                       finish_reason="tool_calls"),
            ChatResult("Fixed.", [], finish_reason="stop"))
        self.assertTrue(self.runner._evidence_retry_used)
        self.assertEqual(self.runner._error, "")
        self.assertEqual((self.runner.workspace / "main.py").read_text(), "value = 2\n")

    def test_requested_readback_retries_after_write_and_matches_revision(self):
        self.runner.semantic_decision = semantic_router.Decision(
            semantic_router.Intent.CREATE, "Create and read back main.py",
            frozenset(), True, False, requirements=frozenset({
                task_lifecycle.Requirement.FILE_CHANGE,
                task_lifecycle.Requirement.FILE_READBACK}))
        self.run_script(
            ChatResult("", [call("write", "write_file", path="main.py", content="pass\n")],
                       finish_reason="tool_calls"),
            ChatResult("Done.", [], finish_reason="stop"),
            ChatResult("", [call("read", "read_file", path="main.py")],
                       finish_reason="tool_calls"),
            ChatResult("Read back.", [], finish_reason="stop"))
        self.assertTrue(self.runner._evidence_retry_used)
        self.assertEqual(self.runner._error, "")
        write, read = self.runner._observations
        self.assertEqual(write.details["after_sha256"], read.details["read_sha256"])
        self.assertEqual(task_lifecycle.collect([write, read]).readback_paths, ("main.py",))

    def test_readback_not_claimed_when_model_stops_after_write(self):
        self.runner.semantic_decision = semantic_router.Decision(
            semantic_router.Intent.CREATE, "Create and read back main.py",
            frozenset(), True, False, requirements=frozenset({
                task_lifecycle.Requirement.FILE_CHANGE,
                task_lifecycle.Requirement.FILE_READBACK}))
        self.run_script(
            ChatResult("", [call("write", "write_file", path="main.py", content="pass\n")],
                       finish_reason="tool_calls"),
            ChatResult("Done.", [], finish_reason="stop"),
            ChatResult("Done.", [], finish_reason="stop"))
        self.assertIn("file_readback", self.runner._error)
        self.assertEqual(task_lifecycle.collect(self.runner._observations).readback_paths, ())

    def test_missing_evidence_recovers_without_automatic_write(self):
        self.require_file()
        self.run_script(
            ChatResult("I will create the file.", [], finish_reason="stop"),
            ChatResult("", [call("write", "write_file", path="main.py", content="pass\n")],
                       finish_reason="tool_calls"),
            ChatResult("Created main.py.", [], finish_reason="stop"))
        self.assertTrue(self.runner._evidence_retry_used)
        self.assertEqual(self.runner.lifecycle.model_steps, 3)
        self.assertTrue((self.runner.workspace / "main.py").is_file())

    def test_unresolved_read_recovered_after_file_requirement_met(self):
        self.require_file()
        self.run_script(
            ChatResult("", [call("read-before", "read_file", path="main.py")],
                       finish_reason="tool_calls"),
            ChatResult("", [call("write", "write_file", path="main.py", content="pass\n")],
                       finish_reason="tool_calls"),
            ChatResult("Created the file.", [], finish_reason="stop"),
            ChatResult("", [call("read-after", "read_file", path="main.py")],
                       finish_reason="tool_calls"),
            ChatResult("Created and read the file.", [], finish_reason="stop"))
        self.assertTrue(self.runner._evidence_retry_used)
        evidence = task_lifecycle.collect(self.runner._observations)
        self.assertEqual(evidence.unresolved, 0)
        self.assertEqual(evidence.changed_paths, ("main.py",))
        self.assertEqual(self.runner.lifecycle.model_steps, 5)
        self.assertEqual(self.runner._error, "")
        self.assertEqual((self.runner.workspace / "main.py").read_text(), "pass\n")

    def test_recovery_does_not_override_denial_or_cancellation(self):
        self.require_file()
        self.runner._observations = [
            SimpleNamespace(name="write_file", arguments={"path": "main.py"},
                            ok=False, code="permission_denied", details={},
                            duplicate=False)]
        self.assertFalse(self.runner._retry_missing_evidence(0, 5))
        self.runner._observations = []
        self.runner._cancel.set()
        self.assertFalse(self.runner._retry_missing_evidence(0, 5))
        self.assertFalse(self.runner._evidence_retry_used)

    def test_incomplete_provider_response_does_not_write(self):
        self.run_script(ChatResult("", [
            call("incomplete", "write_file", path="main.py", content="pass")],
            finish_reason="length"),
            ChatResult("", [
                call("still-incomplete", "write_file", path="main.py", content="pass")],
                finish_reason="length"))
        self.assertEqual(self.runner._ask.call_count, 2)
        self.assertFalse((self.runner.workspace / "main.py").exists())
        self.assertTrue(self.runner._error)
        self.assertEqual(self.runner._observations, [])

    def test_length_recovery_keeps_completed_work_and_discards_partial_calls(self):
        self.require_file()
        self.run_script(
            ChatResult("", [call("good", "write_file", path="main.py", content="pass\n")],
                       finish_reason="tool_calls"),
            ChatResult("", [call("partial", "write_file", path="main.py", content="broken")],
                       finish_reason="length"),
            ChatResult("Created main.py.", [], finish_reason="stop"))
        self.assertEqual((self.runner.workspace / "main.py").read_text().strip(), "pass")
        self.assertEqual(self.runner._error, "")
        self.assertEqual(self.runner.lifecycle.model_steps, 3)
        self.assertEqual(len(self.runner._observations), 1)
        self.assertEqual([m["tool_call_id"] for m in self.runner.session.messages
                          if m["role"] == "tool"], ["good"])

    def test_invalid_native_call_recovers_once_and_does_not_dispatch_bad_batch(self):
        self.require_file()
        self.run_script(
            ChatResult("", [call("invalid", "write_file", path="bad.py", content="pass")],
                       finish_reason="invalid_tool_call"),
            ChatResult("", [call("good", "write_file", path="main.py", content="pass\n")],
                       finish_reason="tool_calls"),
            ChatResult("Created main.py.", [], finish_reason="stop"))
        self.assertFalse((self.runner.workspace / "bad.py").exists())
        self.assertEqual((self.runner.workspace / "main.py").read_text().strip(), "pass")
        self.assertEqual(self.runner.lifecycle.model_steps, 3)
        self.assertEqual(len(self.runner._observations), 1)
        self.assertEqual(self.runner._error, "")

    def test_invalid_native_call_recovery_is_bounded(self):
        result = ChatResult("", [call("bad", "write_file", path="main.py", content="pass")],
                            finish_reason="invalid_tool_call")
        self.run_script(result, result)
        self.assertEqual(self.runner._ask.call_count, 2)
        self.assertFalse((self.runner.workspace / "main.py").exists())
        self.assertTrue(self.runner._error)
        self.assertEqual(self.runner._observations, [])

    def test_safety_stop_never_retries(self):
        self.run_script(ChatResult("", [
            call("blocked", "write_file", path="main.py", content="pass")],
            finish_reason="content_filter"))
        self.assertEqual(self.runner._ask.call_count, 1)
        self.assertFalse((self.runner.workspace / "main.py").exists())
        self.assertTrue(self.runner._error)

    def test_duplicate_call_ids_do_not_dispatch(self):
        repeated = call("same", "write_file", path="main.py", content="pass")
        self.run_script(
            ChatResult("", [repeated, repeated], finish_reason="tool_calls"),
            ChatResult("No action taken.", [], finish_reason="stop"))
        self.assertFalse((self.runner.workspace / "main.py").exists())
        self.assertFalse(any(m.get("tool_calls") for m in self.runner.session.messages))

    def test_no_stale_fallback_from_previous_turn(self):
        self.runner.session.add_tool_result(
            "old", "read_file",
            SimpleNamespace(ok=True, output="OLD TASK SECRET"))
        self.assertEqual(self.runner._answer_from_tools(), "")
        self.assertEqual(self.runner._summarise_tool_results(), "")


if __name__ == "__main__":
    unittest.main()
