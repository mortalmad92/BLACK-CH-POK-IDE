"""Orchestrator contract tests using a deterministic fake executor."""
import json
import unittest
from types import SimpleNamespace
from unittest.mock import patch

from blackchpok_ide import tool_orchestrator, tool_specs


def spec(name, risk=tool_specs.RISK_READ_ONLY):
    return tool_specs.ToolSpec(name=name, purpose=name, risk=risk,
                               retries=1)


class StructuredOrchestratorTests(unittest.TestCase):
    def test_retry_only_when_explicitly_retryable(self):
        calls = []

        def execute(name, args):
            calls.append(name)
            return SimpleNamespace(ok=False, output="temporary error",
                                   code="transient", retryable=True)

        engine = tool_orchestrator.Orchestrator(
            execute, {"read_file": spec("read_file")})
        with patch("blackchpok_ide.tool_orchestrator.time.sleep"):
            result = engine.run("read_file", {}, call_id="r")
        self.assertEqual(len(calls), 2)
        self.assertEqual(result.attempts, 2)
        self.assertEqual(json.loads(result.model_payload())["code"], "transient")

    def test_legacy_text_does_not_trigger_retry(self):
        calls = []

        def execute(name, args):
            calls.append(name)
            return False, "timeout 503 try again"

        engine = tool_orchestrator.Orchestrator(
            execute, {"read_file": spec("read_file")})
        self.assertFalse(engine.run("read_file", {}).ok)
        self.assertEqual(len(calls), 1)

    def test_mutating_tool_never_retried_by_runtime(self):
        calls = []

        def execute(name, args):
            calls.append(name)
            return SimpleNamespace(ok=False, output="timeout",
                                   code="timeout", retryable=True)

        engine = tool_orchestrator.Orchestrator(
            execute, {"write_file": spec("write_file")})
        result = engine.run("write_file", {})
        self.assertEqual(len(calls), 1)
        self.assertFalse(result.retryable)

    def test_invalid_arguments_and_unknown_tools_not_executed(self):
        def execute(name, args):
            self.fail("Rejected tool must not execute")

        engine = tool_orchestrator.Orchestrator(
            execute, {"read_file": spec("read_file")})
        invalid = engine.run("read_file", "not JSON", call_id="bad")
        unknown = engine.run("unknown", {}, call_id="missing")
        self.assertEqual(invalid.code, "invalid_arguments")
        self.assertEqual(unknown.code, "unknown_tool")
        self.assertEqual(invalid.attempts, 0)
        self.assertEqual(unknown.attempts, 0)

    def test_read_cache_reports_original_result_with_new_id(self):
        calls = []

        def execute(name, args):
            calls.append(name)
            return True, "data"

        engine = tool_orchestrator.Orchestrator(
            execute, {"read_file": spec("read_file")})
        engine.run("read_file", {}, call_id="a")
        observation = engine.run("read_file", {}, call_id="b")
        payload = json.loads(observation.model_payload())
        self.assertTrue(payload["cached"])
        self.assertEqual(payload["call_id"], "b")
        self.assertEqual(len(calls), 1)

    def test_batch_preserves_order_and_ids(self):
        engine = tool_orchestrator.Orchestrator(
            lambda name, args: (True, name),
            {"read_file": spec("read_file"), "list_dir": spec("list_dir")})
        results = engine.run_batch([("read_file", {}, "a"), ("list_dir", {}, "b")])
        self.assertEqual([item.call_id for item in results], ["a", "b"])


if __name__ == "__main__":
    unittest.main()
