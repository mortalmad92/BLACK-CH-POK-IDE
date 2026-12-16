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
    def test_status_cannot_reach_another_workspace_in_the_same_chat(self):
        from blackchpok_ide.chat_panel import ChatPanel

        runner = object.__new__(AgentRunner)
        runner.events = queue.Queue()
        runner._project_turn_id = "turn"
        runner._project_chat_id = "chat"
        runner._project_workspace = Path.cwd()
        runner._operation_context = None
        panel = SimpleNamespace(
            runner=runner, settings=SimpleNamespace(workspace=Path.cwd() / "other"),
            chat_id_provider=lambda: "chat", on_event=Mock(), on_status=Mock(),
            _add_status=Mock())
        runner._emit("status", "queued")
        event = runner.events.get_nowait()
        ChatPanel._handle_event(panel, event)
        for sink in (panel.on_event, panel.on_status, panel._add_status):
            sink.assert_not_called()
        panel.settings.workspace = Path.cwd()
        ChatPanel._handle_event(panel, event)
        panel.on_event.assert_called_once_with(event)
        panel.on_status.assert_called_once_with("queued")
        panel._add_status.assert_called_once_with("queued")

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
