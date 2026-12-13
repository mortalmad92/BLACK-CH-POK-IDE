"""Integration regressions for actual AgentRunner dispatch with fake I/O."""
import json
import tempfile
import threading
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock

from blackchpok_ide.agent import AgentRunner
from blackchpok_ide.agent_tools import ToolResult
from blackchpok_ide import permissions, semantic_router, task_lifecycle, tool_lazy


def schema(name, properties, required):
    return {"type": "function", "function": {
        "name": name, "description": name, "parameters": {
            "type": "object", "properties": properties, "required": required}}}


class RunnerDispatchTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        runner = AgentRunner.__new__(AgentRunner)
        runner.workspace = Path(tmp.name)
        runner.tools_enabled = True
        runner._cancel = threading.Event()
        runner._emit = Mock()
        runner.permission_mode = permissions.WORKSPACE
        runner.agent_settings = SimpleNamespace(confirm_commands=False)
        runner.registry = SimpleNamespace(
            confirm_commands=False, command_guard=None,
            handled_names=lambda: {"read_file", "write_file", "run_command", "git_publish"},
            call=Mock(return_value=ToolResult(True, "data")))
        runner.state = SimpleNamespace(constraints=[], private=False)
        runner.intent = None
        runner.semantic_decision = None
        runner.mcp_manager = None
        runner._touched_files = []
        runner._observations = []
        runner.lifecycle = task_lifecycle.TurnLifecycle()
        runner.session = SimpleNamespace(runtime_notice="")
        runner._turn_user_text = "synthetic conversation"
        runner._prepare_understanding = Mock()
        runner._evidence_retry_used = False
        router = tool_lazy.LazyToolRouter()
        router.update([
            schema("read_file", {"path": {"type": "string"}}, ["path"]),
            schema("write_file", {"path": {"type": "string"},
                                 "content": {"type": "string"}}, ["path", "content"]),
        ], budget_tokens=10000)
        runner._lazy_router = router
        self.runner = runner

    def wrapped(self, name, args):
        return self.runner.call_tool("run_tool", {"name": name, "arguments": args})

    def test_wrapped_invalid_arguments_never_dispatch(self):
        for args in ({}, {"path": 42}, "not an object"):
            with self.subTest(args=args):
                result = self.wrapped("read_file", args)
                self.assertFalse(result.ok)
                self.assertEqual(result.code, "invalid_arguments")
        self.runner.registry.call.assert_not_called()

    def test_wrapped_read_uses_canonical_arguments_and_identity(self):
        self.runner.permission_mode = permissions.READ_ONLY
        result = self.wrapped("read_file", {"file_path": "main.py"})
        self.assertTrue(result.ok)
        self.assertEqual(result.details["effective_tool"], "read_file")
        self.runner.registry.call.assert_called_once_with("read_file", {"path": "main.py"})

    def test_read_only_wrapper_cannot_write(self):
        self.runner.permission_mode = permissions.READ_ONLY
        result = self.wrapped("write_file", {"path": "main.py", "content": "pass"})
        self.assertFalse(result.ok)
        self.assertEqual(result.code, "permission_denied")
        self.runner.registry.call.assert_not_called()

    def test_persisted_restriction_blocks_opaque_shell(self):
        self.runner.state.constraints = ["no_tests"]
        result = self.runner.call_tool("run_command", {"command": "python script.py"})
        self.assertFalse(result.ok)
        self.assertEqual(result.code, "permission_denied")
        self.runner.registry.call.assert_not_called()

    def test_model_confirmation_does_not_approve_publication(self):
        result = self.runner.call_tool("git_publish", {"confirm": True})
        self.assertFalse(result.ok)
        self.assertEqual(result.code, "permission_denied")
        self.runner.registry.command_guard = Mock(return_value=False)
        result = self.runner.call_tool("git_publish", {"confirm": True})
        self.assertFalse(result.ok)
        self.runner.registry.command_guard.assert_called_once()
        self.runner.registry.call.assert_not_called()

    def test_cancelled_or_disabled_never_dispatch(self):
        self.runner.tools_enabled = False
        self.assertFalse(self.wrapped("read_file", {"path": "main.py"}).ok)
        self.runner.tools_enabled = True
        self.runner._cancel.set()
        self.assertEqual(self.runner.call_tool("read_file", {"path": "main.py"}).code,
                         "cancelled")
        self.runner.registry.call.assert_not_called()

    def test_untrusted_mcp_not_assumed_read_only(self):
        decision = permissions.check_tool("mcp__demo__lookup", {},
                                          mode=permissions.READ_ONLY)
        self.assertFalse(decision.allowed)
        self.assertTrue(permissions.check_tool("mcp__demo__lookup", {},
                                               mode=permissions.FULL).allowed)

    def test_conversation_uses_text_path_without_disabling_future_tools(self):
        runner = self.runner
        runner.semantic_decision = semantic_router.standalone_probe("тест")
        runner._chat_only = Mock()
        runner._loop = Mock()
        runner.session.context_tail_text = "stale action context"
        runner.session.skill_prompt = "stale skill"
        client = Mock()
        self.assertTrue(runner._route_conversation(client))
        self.assertEqual(runner.session.context_tail_text, "")
        self.assertEqual(runner.session.skill_prompt, "")
        runner._prepare_understanding.assert_called_once_with(runner._turn_user_text)
        runner._chat_only.assert_called_once_with(client)
        runner._loop.assert_not_called()
        runner.registry.call.assert_not_called()
        self.assertTrue(runner.tools_enabled)
        runner.semantic_decision = semantic_router.Decision(
            semantic_router.Intent.TEST, "Run the suite", frozenset(), True, False)
        self.assertFalse(runner._route_conversation(client))

    def test_conversation_model_error_never_falls_into_action_loop(self):
        from blackchpok_ide.llm_client import LLMError
        runner = self.runner
        runner.semantic_decision = semantic_router.standalone_probe("test")
        runner._chat_only = Mock(side_effect=LLMError("synthetic unavailable"))
        runner._loop = Mock()
        self.assertTrue(runner._route_conversation(Mock()))
        self.assertIn("synthetic unavailable", runner._error)
        runner._loop.assert_not_called()
        runner.registry.call.assert_not_called()

    def test_image_keeps_normal_route(self):
        runner = self.runner
        runner.semantic_decision = semantic_router.standalone_probe("test")
        runner.session.pending_images = ["synthetic-image"]
        runner._chat_only = Mock()
        self.assertFalse(runner._route_conversation(Mock()))
        runner._chat_only.assert_not_called()

    def test_fallback_and_inherited_edit_require_real_change(self):
        runner = self.runner
        runner.intent = SimpleNamespace(intent_type="edit", constraints=[])
        expected = {task_lifecycle.Requirement.FILE_CHANGE, task_lifecycle.Requirement.TOOL_RESULT}
        self.assertEqual(runner._completion_requirements(), expected)
        runner.semantic_decision = semantic_router.Decision(
            semantic_router.Intent.CONTINUE, "Resume repair", frozenset(), True, True)
        self.assertEqual(runner._completion_requirements(), expected)

    def test_read_only_debug_never_demands_a_mutation(self):
        runner = self.runner
        runner.semantic_decision = semantic_router.Decision(
            semantic_router.Intent.DEBUG, "Diagnose only",
            frozenset({semantic_router.Restriction.NO_WRITE_FILES}), True, False)
        self.assertEqual(runner._completion_requirements(),
                         {task_lifecycle.Requirement.TOOL_RESULT})
        runner.semantic_decision = semantic_router.standalone_probe("тест")
        self.assertFalse(runner._completion_requirements())

    def test_one_evidence_recovery_then_stop(self):
        self.runner.semantic_decision = semantic_router.Decision(
            semantic_router.Intent.EDIT, "Modify a file", frozenset(), True, False,
            requirements=frozenset({task_lifecycle.Requirement.FILE_CHANGE}))
        self.runner.lifecycle.model_request()
        self.runner.lifecycle.advance(task_lifecycle.Phase.VALIDATING)
        self.assertTrue(self.runner._retry_missing_evidence(0, 4))
        payload = json.loads(self.runner.session.runtime_notice)
        self.assertIn("file_change", payload["missing"])
        self.assertEqual(self.runner.lifecycle.phase, task_lifecycle.Phase.RECOVERING)
        self.assertFalse(self.runner._retry_missing_evidence(1, 4))


if __name__ == "__main__":
    unittest.main()
