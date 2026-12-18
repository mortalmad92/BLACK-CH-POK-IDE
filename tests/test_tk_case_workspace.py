"""Run from the IDE checkout with python -m unittest discover -s tests -p test_tk_case_workspace.py."""
import queue
import tempfile
import tkinter as tk
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, call, patch

from blackchpok_ide.agent import AgentRunner
from blackchpok_ide.main_window import BlackChpokIDE


class FollowUpTests(unittest.TestCase):
    def setUp(self):
        from blackchpok_ide.chat_panel import ChatPanel

        panel = self.panel = object.__new__(ChatPanel)
        panel.settings = SimpleNamespace(workspace=Path.cwd())
        panel.chat_id_provider = Mock(return_value="first")
        panel.runner = SimpleNamespace(busy=True, session=SimpleNamespace(
            messages=[{"role": "user", "content": "original"}]))
        panel._cards = [Mock(is_user=True)]
        panel.transcript = Mock()
        panel.on_status = None
        for name in ("_new_card", "_body_text", "_show_card_thumbs",
                     "_pending_image_paths", "_remember", "_scroll_to_end", "_note"):
            setattr(panel, name, Mock())
        panel._pending_image_paths.return_value = []
        panel._activity = Mock()
        panel._refresh_attachments = Mock()
        panel._flush_activity_visual = Mock()

    def prepare_completion(self):
        panel = self.panel
        panel._busy = True
        panel._send = Mock(return_value=True)
        for name in ("set_busy", "_finish_work_log", "end_deep", "finish_stages",
                     "_settle_scroll", "on_event"):
            setattr(panel, name, Mock())
        panel._queue_hot("next")

    def test_stop_waits_for_worker_outcome_and_keeps_followup_for_manual_resume(self):
        from threading import Event
        from blackchpok_ide.config import AgentSettings, LLMSettings
        from blackchpok_ide.agent_tools import ToolRegistry

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            panel = self.panel
            panel.settings.workspace = root
            runner = panel.runner = AgentRunner(
                ToolRegistry(root, confirm_commands=True), LLMSettings(),
                AgentSettings(memory_participates=False, self_learning=False,
                              save_traces=False, git_offer_publish=False), root)
            self.prepare_completion()
            release = Event()

            def worker(*args):
                release.wait(5)
                runner._finish_turn(False)

            runner._run = worker
            self.assertTrue(runner.start("fixture", chat_id="first"))
            try:
                panel.stop()
                premature = panel.set_busy.called
            finally:
                release.set()
                runner._thread.join(5)
            self.assertFalse(runner.busy)
            done = next(e for e in runner.events.queue if e.kind == "done")
            self.assertEqual(done.data["outcome"]["status"], "cancelled")
            panel._handle_event(done)
            self.assertFalse(premature)
            panel.set_busy.assert_called_once_with(False)
            panel._send.assert_not_called()
            self.assertEqual(panel.hot_pending, 1)
            self.assertFalse(panel._run_hot_next())
            self.assertTrue(panel._run_hot_next(manual=True))
            panel._send.assert_called_once_with("next", hot=True)

    def test_external_cancellation_pauses_followups_but_success_advances(self):
        from blackchpok_ide.agent import AgentEvent

        self.prepare_completion()
        panel = self.panel
        panel.runner.busy = False
        panel._handle_event(AgentEvent("done", "", dict(ok=False, outcome={"status": "cancelled"})))
        panel._send.assert_not_called()
        panel.chat_id_provider.return_value = "second"
        panel._queue_hot("other")
        panel._handle_event(AgentEvent("done", "", dict(ok=True, outcome={"status": "replied"})))
        panel._send.assert_called_once_with("other", hot=True)
        panel.chat_id_provider.return_value = "first"
        self.assertEqual(panel.take_hot_request(), "next")

    def test_manual_launch_after_stop_runs_only_one_item(self):
        from blackchpok_ide.agent import AgentEvent

        self.prepare_completion()
        panel = self.panel
        panel._queue_hot("later")
        panel.runner.cancel = Mock()
        panel.stop()
        panel.runner.busy = False
        panel._handle_event(AgentEvent("done", "", dict(ok=True, outcome={"status": "replied"})))
        panel._send.assert_not_called()
        panel._send.return_value = False
        self.assertFalse(panel._run_hot_next(manual=True))
        self.assertFalse(panel._run_hot_next())
        self.assertEqual(panel.hot_pending, 2)
        panel._send.reset_mock()
        panel._send.return_value = True
        self.assertTrue(panel._run_hot_next(manual=True))
        panel._handle_event(AgentEvent("done", "", dict(ok=True, outcome={"status": "replied"})))
        panel._send.assert_called_once_with("next", hot=True)
        self.assertEqual(panel.take_hot_request(), "later")

    def test_stop_during_worker_exit_fences_pending_retry(self):
        self.prepare_completion()
        panel = self.panel
        panel.runner.cancel = Mock()
        panel.after = Mock()
        panel._run_hot_next()
        retry = panel.after.call_args.args[1]
        panel.stop()
        panel.runner.busy = False
        retry()
        panel._send.assert_not_called()
        self.assertEqual(panel.hot_pending, 1)

    def test_old_workspace_done_cannot_run_current_queue(self):
        from blackchpok_ide.agent import AgentEvent

        self.prepare_completion()
        panel = self.panel
        panel.runner.busy = False
        panel.runner._project_turn_id = "turn"
        panel._handle_event(AgentEvent("done", "", dict(ok=True, chat_id="first",
                            turn_id="turn", workspace=str(Path.cwd() / "previous"))))
        panel._send.assert_not_called()
        panel.set_busy.assert_not_called()

    def test_busy_followup_preserves_active_request(self):
        panel = self.panel
        card = panel._cards[0]
        self.assertFalse(panel._send("follow up"))
        self.assertEqual(panel._cards, [card])
        card.destroy.assert_not_called()
        self.assertEqual(panel.runner.session.messages,
                         [{"role": "user", "content": "original"}])
        self.assertEqual(panel.take_hot_request(), "follow up")

    def test_queued_text_cannot_consume_new_image_draft(self):
        panel = self.panel
        panel._queue_hot("queued text")
        panel.runner.busy = False
        panel._pending_image_paths.return_value = ["new-draft.png"]
        panel._send = Mock(return_value=True)
        self.assertFalse(panel._run_hot_next())
        self.assertFalse(panel._run_hot_next(manual=True))
        panel._send.assert_not_called()
        self.assertEqual(panel.take_hot_request(), "queued text")

    def test_pending_followups_are_private_to_chat_and_workspace(self):
        panel = self.panel
        panel._queue_hot("first request")
        panel._queue_hot("second request")
        panel.chat_id_provider.return_value = "other"
        self.assertEqual(panel.hot_pending, 0)
        self.assertFalse(panel._run_hot_next())
        panel._queue_hot("other request")
        panel.chat_id_provider.return_value = "first"
        panel.settings.workspace = Path.cwd() / "different"
        self.assertEqual(panel.take_hot_request(), "")
        panel.settings.workspace = Path.cwd()
        self.assertEqual(panel.take_hot_request(), "first request")
        self.assertEqual(panel.take_hot_request(), "second request")
        panel.chat_id_provider.return_value = "other"
        self.assertEqual(panel.take_hot_request(), "other request")

    def test_unavailable_project_keeps_draft_and_followup_separate(self):
        panel = self.panel
        panel._queue_hot("queued")
        panel.runner.busy = False
        panel.project_ready = Mock(return_value=False)
        panel.on_need_project = Mock()
        panel.set_text = Mock()
        self.assertFalse(panel._run_hot_next())
        panel.set_text.assert_not_called()
        panel.on_need_project.assert_called_once()
        self.assertEqual(panel.take_hot_request(), "queued")

    def test_project_switch_in_folder_guard_does_not_dispatch(self):
        panel = self.panel
        panel._queue_hot("queued")
        panel.runner.busy = False
        panel.project_ready = lambda: True
        panel.before_send = None
        panel._show_local_stages = Mock()
        panel.auto_split = True
        panel.on_split_task = Mock()

        def switch():
            panel.settings.workspace = Path.cwd() / "new"
            return True

        panel.folder_guard = switch
        with patch("blackchpok_ide.chat_panel.planner.is_big_task", return_value=True):
            self.assertFalse(panel._run_hot_next())
        panel.on_split_task.assert_not_called()
        panel.settings.workspace = Path.cwd()
        self.assertEqual(panel.take_hot_request(), "queued")

    def test_nested_dispatch_and_failed_start_preserve_single_request(self):
        panel = self.panel
        panel._queue_hot("queued")
        panel.runner.busy = False

        def nested(*args, **kwargs):
            self.assertFalse(panel._run_hot_next())
            raise RuntimeError("start failed")

        panel._send = Mock(side_effect=nested)
        with self.assertRaisesRegex(RuntimeError, "start failed"):
            panel._run_hot_next()
        panel._send.assert_called_once()
        panel._send = Mock(return_value=True)
        self.assertTrue(panel._run_hot_next())
        self.assertEqual(panel.hot_pending, 0)

    def test_resume_menu_checks_chat_head_and_busy_state_at_click(self):
        panel = self.panel
        panel._queue_hot("one")
        panel._queue_hot("two")
        panel.runner.busy = False
        panel._busy = False
        panel._send = Mock(return_value=True)
        panel.mode_label = Mock()
        panel.mode_label.winfo_rooty.return_value = 0
        panel.mode_label.winfo_height.return_value = 1
        panel._chat_menu = Mock()
        panel._refresh_queue_badge = Mock()
        panel.on_open_queue = None

        def menu(language):
            with patch("blackchpok_ide.i18n.get_lang", return_value=language):
                panel._show_hot_queue_popup()
            return dict(panel._chat_menu.call_args.args[1])

        resume = menu("en")["Run next follow-up"]
        panel.runner.busy = True
        resume()
        self.assertNotIn("Run next follow-up", menu("en"))
        panel.runner.busy = False
        panel.chat_id_provider.return_value = "other"
        resume()
        panel.chat_id_provider.return_value = "first"
        self.assertEqual(panel.take_hot_request(), "one")
        resume()
        panel._send.assert_not_called()
        menu("uk")["Запустити наступний запит"]()
        panel._send.assert_called_once_with("two", hot=True)
        self.assertEqual(panel.hot_pending, 0)

    def test_refused_dispatch_keeps_queue_order_and_history(self):
        panel = self.panel
        panel._queue_hot("first")
        panel._queue_hot("second")
        panel.runner.busy = False
        panel._project_ok = Mock(return_value=False)
        self.assertFalse(panel._run_hot_next())
        self.assertEqual(panel.take_hot_request(), "first")
        self.assertEqual(panel.take_hot_request(), "second")
        self.assertEqual(panel._remember.call_count, 2)

    def test_done_before_thread_exit_does_not_requeue_or_switch_chat(self):
        panel = self.panel
        panel.after = Mock()
        panel._send = Mock(return_value=True)
        panel._queue_hot("next")
        self.assertFalse(panel._run_hot_next())
        panel._send.assert_not_called()
        retry = panel.after.call_args.args[1]
        panel.chat_id_provider.return_value = "second"
        panel._queue_hot("different")
        panel.runner.busy = False
        retry()
        panel._send.assert_not_called()
        panel.chat_id_provider.return_value = "first"
        self.assertEqual(panel.hot_pending, 1)
        panel.runner.busy = True
        panel._run_hot_next()
        panel.runner.busy = False
        panel.after.call_args.args[1]()
        panel._send.assert_called_once_with("next", hot=True)
        self.assertEqual(panel.hot_pending, 0)

    def test_only_an_accepted_restart_clears_an_interrupted_stream(self):
        panel = self.panel
        panel.stage_strip = SimpleNamespace(stages=[])
        panel.runner.start = Mock(side_effect=[False, True])
        panel.clear_project_results = Mock()
        panel._stream_parts = ["partial"]
        panel._stream_reasoning = ["old"]
        panel._stream_dirty = True
        panel._stream_card = None
        with patch("blackchpok_ide.chat_panel.task_plan.split_into_stages", return_value=[]):
            self.assertFalse(panel._start_with_stages("new"))
            self.assertEqual(panel._stream_parts, ["partial"])
            self.assertTrue(panel._start_with_stages("new"))
        panel._on_token("fresh")
        self.assertEqual(panel._stream_parts, ["fresh"])
        self.assertEqual(panel._stream_reasoning, [])

    def test_dispatch_does_not_duplicate_saved_message(self):
        panel = self.panel
        panel._queue_hot("follow up")
        panel.runner.busy = False
        panel.auto_split = True
        panel.before_send = None
        panel._project_ok = Mock(return_value=True)
        panel.on_split_task = Mock()
        panel._show_local_stages = Mock()
        with patch("blackchpok_ide.chat_panel.planner.is_big_task", return_value=True):
            self.assertTrue(panel._run_hot_next())
        panel.on_split_task.assert_called_once_with("follow up")
        panel._remember.assert_called_once_with("user", "follow up")
        panel.transcript.add.assert_called_once()
        panel._new_card.assert_called_once()


class CaseWorkspaceTkTests(unittest.TestCase):
    def test_cancelled_turn_cannot_write_to_a_restarted_chat(self):
        import threading
        from blackchpok_ide.chat_panel import ChatPanel

        runner = object.__new__(AgentRunner)
        runner.events = queue.Queue()
        runner._thread = None
        runner._cancel = threading.Event()
        runner._project_turn_id = "old"
        runner._project_chat_id = "chat"
        runner._project_workspace = Path.cwd()
        runner._operation_context = None
        runner._may_override_model = lambda: False
        panel = Mock(runner=runner, settings=SimpleNamespace(workspace=Path.cwd()))
        panel.chat_id_provider.return_value = "chat"
        for kind in ("token", "reasoning_token", "assistant", "reasoning", "error"):
            runner._emit(kind, "old text")
        runner.cancel()
        # Model a new accepted turn before Tk drains the old event queue.
        runner._project_turn_id = "new"
        runner._cancel.clear()
        while not runner.events.empty():
            ChatPanel._handle_event(panel, runner.events.get_nowait())
        panel.on_event.assert_not_called()
        panel._on_token.assert_not_called()
        panel._on_reasoning_token.assert_not_called()
        panel._add_assistant.assert_not_called()
        panel._add_reasoning.assert_not_called()
        panel.end_deep.assert_not_called()
        runner._emit("token", "current")
        ChatPanel._handle_event(panel, runner.events.get_nowait())
        panel._on_token.assert_called_once_with("current")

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
