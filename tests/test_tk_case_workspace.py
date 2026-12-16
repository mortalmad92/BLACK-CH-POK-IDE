"""Run from the IDE checkout with python -m unittest discover -s tests -p test_tk_case_workspace.py."""
import queue
import tempfile
import tkinter as tk
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, call

from blackchpok_ide.agent import AgentRunner
from blackchpok_ide.main_window import BlackChpokIDE


class CaseWorkspaceTkTests(unittest.TestCase):
    def test_queued_case_events_follow_settings_workspace(self):
        # Use the real Tk attribute fallback without starting services or a model.
        window = BlackChpokIDE.__new__(BlackChpokIDE)
        try:
            tk.Tk.__init__(window)
        except tk.TclError as exc:
            self.skipTest(f"Tk display unavailable: {exc}")
        window.withdraw()
        self.addCleanup(tk.Tk.destroy, window)
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        first, second = (Path(directory.name) / name for name in ("Проєкт A", "Проєкт B"))
        first.mkdir()
        second.mkdir()
        window.settings = SimpleNamespace(workspace=first)
        window._active_chat_id = lambda: "chat"
        window.case_book = Mock()
        runner = window.agent = object.__new__(AgentRunner)
        runner.events = queue.Queue()
        runner._project_turn_id = "turn"
        runner._project_chat_id = "chat"
        runner._project_workspace = first
        runner._operation_context = None
        errors = []
        window.report_callback_exception = lambda _, exc, tb: errors.append(exc)

        def deliver():
            window.after(0, window._case_on_event, runner.events.get_nowait())
            window.update()
            if errors:
                raise errors[0]

        runner._emit("tool_call", "read", name="read_file", call_id="1")
        deliver()
        runner._emit("status", "first")
        deliver()
        runner._emit("status", "delayed")
        window.settings.workspace = second
        deliver()
        runner._project_workspace = second
        runner._emit("status", "second")
        deliver()
        self.assertEqual(window.case_book.add_step.call_args_list,
                         [call("read", key="1"), call("first"), call("second")])
