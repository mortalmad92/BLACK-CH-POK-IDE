"""Regression for the foreground server that timed out in a live IDE run."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

from blackchpok_ide import command_guard
from blackchpok_ide.agent_tools import ToolRegistry
from blackchpok_ide.tool_protocol import Code


class ForegroundServerTests(unittest.TestCase):
    def test_simple_python_http_server(self):
        for command in ("python -m http.server 8000", "py -3 -m http.server",
                        "python.exe -m http.server 9000"):
            self.assertTrue(command_guard.foreground_server(command), command)

    def test_does_not_interpret_other_commands(self):
        for command in ("python -m http.server --help", "python -m unittest",
                        "echo python -m http.server", "python -m http.server && echo done"):
            self.assertFalse(command_guard.foreground_server(command), command)

    def test_managed_preview_hint_without_starting_any_process(self):
        with tempfile.TemporaryDirectory() as tmp:
            registry = ToolRegistry(Path(tmp))
            registry.app_controller = Mock()
            with patch("blackchpok_ide.agent_tools.subprocess.Popen") as popen:
                result = registry.call("run_command", {"command": "python -m http.server 8000"})
            self.assertFalse(result.ok)
            self.assertEqual(result.code, Code.INVALID_ARGUMENTS.value)
            self.assertTrue(result.details["not_executed"])
            self.assertIn("app_start", result.output)
            popen.assert_not_called()
            registry.app_controller.start.assert_not_called()


if __name__ == "__main__":
    unittest.main()
