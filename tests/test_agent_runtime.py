"""Regression checks for language-neutral agent runtime."""
import json
import tempfile
import unittest
from pathlib import Path

from blackchpok_ide.agent_runtime import (
    incomplete_reason,
    validation_feedback,
    workspace_diagnostics,
)


class AgentRuntimeTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)

    def write(self, name, source):
        (self.root / name).write_text(source, encoding="utf-8")

    def test_valid_sources_in_multiple_languages(self):
        self.write("main.py", "print('Привіт, 世界')\n")
        self.write("data.json", '{"message":"こんにちは"}')
        self.write("main.js", "const value = 1;")
        self.assertEqual(workspace_diagnostics(
            self.root, ["main.py", "data.json", "main.js"]), [])

    def test_all_changed_files_checked_and_not_modified(self):
        self.write("first.py", "def broken(:\n")
        for index in range(4):
            self.write(f"valid{index}.py", "pass\n")
        self.write("data.json", '{"broken":}')
        names = ["first.py", "valid0.py", "valid1.py", "valid2.py",
                 "valid3.py", "data.json", "first.py"]
        before = (self.root / "first.py").read_bytes()
        errors = workspace_diagnostics(self.root, names)
        self.assertEqual([item.code for item in errors],
                         ["PYTHON_SYNTAX", "JSON_SYNTAX"])
        self.assertEqual(errors[0].line, 1)
        self.assertEqual((self.root / "first.py").read_bytes(), before)
        self.write("first.py", "def fixed():\n    return 1\n")
        self.write("data.json", "{}")
        self.assertEqual(workspace_diagnostics(self.root, names), [])

    def test_workspace_boundary(self):
        errors = workspace_diagnostics(self.root, ["../outside.py"])
        self.assertEqual(len(errors), 1)
        self.assertEqual(errors[0].code, "OUTSIDE_WORKSPACE")

    def test_missing_file_can_be_deleted_intentionally(self):
        self.assertEqual(workspace_diagnostics(self.root, ["removed.py"]), [])

    def test_structured_feedback(self):
        self.write("broken.py", "if:\n")
        payload = json.loads(validation_feedback(
            workspace_diagnostics(self.root, ["broken.py"])))
        self.assertEqual(payload["event"], "workspace_validation")
        self.assertFalse(payload["ok"])
        self.assertEqual(payload["diagnostics"][0]["path"], "broken.py")
        self.assertEqual(payload["diagnostics"][0]["code"], "PYTHON_SYNTAX")
        self.assertTrue(json.loads(validation_feedback([]))["ok"])

    def test_provider_stop_reasons(self):
        for reason in ("length", "max_tokens", "MAX_OUTPUT_TOKENS",
                       "content_filter", "SAFETY", "cancelled", "error",
                       "incomplete"):
            with self.subTest(reason=reason):
                self.assertTrue(incomplete_reason(reason))
        for reason in ("stop", "end_turn", "tool_calls", "tool_use", ""):
            with self.subTest(reason=reason):
                self.assertFalse(incomplete_reason(reason))


if __name__ == "__main__":
    unittest.main()
