"""Host-independent tests of the diagnostic scope and evidence checks."""
import unittest
from pathlib import Path

from tools.local_agent_probe import EXPECTED, scoped_args, verify


class LocalAgentProbeTests(unittest.TestCase):
    def setUp(self):
        self.model = Path("Qwen3-Coder-Next-Q4_K_M.gguf").resolve()
        self.stats = {"model": str(self.model), "generations": 5, "tokens_generated": 294}
        self.events = [
            {"kind": "tool_result", "data": {"name": name, "ok": True}}
            for name in ("read_file", "edit_file", "python_check")
        ]
        self.events.append({"kind": "done", "data": {"ok": True, "degraded": False,
                            "outcome": {"unresolved_calls": 0, "blocked_calls": 0}}})

    def test_scope_accepts_only_literal_fixture(self):
        self.assertEqual(scoped_args("read_file", '{"path":"probe.py"}'), {"path": "probe.py"})
        for path in ("../probe.py", "/probe.py", "C:\\probe.py", "probe.py:stream", "other.py", ""):
            self.assertIsNone(scoped_args("edit_file", {"path": path}))

    def test_scope_rejects_unapproved_actions(self):
        for name in ("run_command", "git_publish", "self_repair", "search_web", "mcp__x", "run_tool"):
            self.assertIsNone(scoped_args(name, {"path": "probe.py"}))

    def test_scope_rejects_bad_arguments(self):
        for args in (None, [], "[]", "{", {"file": "probe.py"},
                     {"path": "probe.py", "new_string": "x" * 9000}):
            self.assertIsNone(scoped_args("edit_file", args))

    def test_success_needs_artifact_and_all_tools(self):
        self.assertTrue(verify(EXPECTED, self.events, self.stats, self.model)["ok"])
        self.assertFalse(verify("def add(a,b): return a-b", self.events, self.stats, self.model)["ok"])
        self.assertFalse(verify(EXPECTED, self.events[1:], self.stats, self.model)["ok"])

    def test_wrong_order_or_degraded_not_success(self):
        wrong = [self.events[1], self.events[0], *self.events[2:]]
        self.assertFalse(verify(EXPECTED, wrong, self.stats, self.model)["ok"])
        self.events[-1]["data"]["degraded"] = True
        self.assertFalse(verify(EXPECTED, self.events, self.stats, self.model)["ok"])

    def test_no_native_generation_not_success(self):
        self.stats["generations"] = 0
        self.assertFalse(verify(EXPECTED, self.events, self.stats, self.model)["ok"])

    def test_unresolved_or_duplicate_done_not_success(self):
        self.assertFalse(verify(EXPECTED, self.events + self.events[-1:], self.stats, self.model)["ok"])
        self.events[-1]["data"]["outcome"]["unresolved_calls"] = 1
        self.assertFalse(verify(EXPECTED, self.events, self.stats, self.model)["ok"])


if __name__ == "__main__":
    unittest.main()
