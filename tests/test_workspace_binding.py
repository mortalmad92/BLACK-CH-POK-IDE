"""Regression: reopening the IDE must not transplant a chat to another project."""
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

from blackchpok_ide.chat_store import ChatStore
from blackchpok_ide.workspace_binding import (
    select_workspace_chat, startup_workspace, workspace_matches)


class WorkspaceBindingTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        # Windows CI can expose TEMP via its 8.3 alias (RUNNER~1).
        # Compare canonical paths, as startup_workspace deliberately resolves them.
        self.root = Path(tmp.name).resolve()
        self.a = self.root / "Проєкт A"
        self.b = self.root / "Проєкт B"
        self.install = self.root / "IDE"
        for path in (self.a, self.b, self.install):
            path.mkdir()
        self.store = ChatStore(self.root / "chats.json")
        self.store.save = Mock()

    def test_explicit_profile_isolates_shared_memory_from_portable_data(self):
        from blackchpok_ide.config import shared_memory_dir
        with patch.dict("os.environ", {"BLACKCHPOK_HOME": str(self.a)}):
            self.assertEqual(shared_memory_dir(), self.a)
        with patch.dict("os.environ", {"BLACKCHPOK_HOME": ""}), patch(
                "blackchpok_ide.config.resource_dir", return_value=self.install):
            self.assertEqual(shared_memory_dir(), self.install / "userdata")

    def test_autonomous_start_refuses_stopping_and_failed_queue_storage(self):
        from blackchpok_ide import autonomous
        queue = Mock(storage_fault=False, paused=False)
        engine = autonomous.AutonomousEngine(queue=queue)
        engine.state = autonomous.STATE_STOPPING
        self.assertFalse(engine.start(self.a)[0])
        queue.set_paused.assert_not_called()
        engine.state = autonomous.STATE_OFF
        queue.set_paused.return_value = False
        self.assertFalse(engine.start(self.a)[0])
        self.assertEqual(engine.state, autonomous.STATE_OFF)

    def test_autonomous_recovery_fences_only_own_chat_and_stop_still_works(self):
        from blackchpok_ide import autonomous
        scan = Mock(return_value=[])
        queue = Mock(storage_fault=False, paused=False, tasks=[
            SimpleNamespace(chat_id="one", recovery_required=True)])
        engine = autonomous.AutonomousEngine(queue=queue, scan=scan)
        engine.project = self.a
        engine.state = autonomous.STATE_RUNNING
        engine.chat_id = "one"
        self.assertEqual(engine.tick(busy=False, has_pending=True), "recovery")
        self.assertEqual(engine.seed(), 0)
        scan.assert_not_called()
        engine.chat_id = "two"
        self.assertEqual(engine.tick(busy=False, has_pending=True), "run")
        engine.chat_id = "one"
        engine.state = autonomous.STATE_STOPPING
        self.assertEqual(engine.tick(busy=False, has_pending=True), "stop_finish")

    def test_no_argument_restores_active_project_not_stale_setting(self):
        self.assertEqual(startup_workspace(saved=self.b, chosen=True,
                         active_binding=self.a, installation=self.install), self.a)

    def test_missing_active_project_never_falls_back(self):
        self.assertIsNone(startup_workspace(saved=self.b, chosen=True,
                          active_binding=self.root / "missing",
                          installation=self.install))

    def test_first_start_never_creates_fallback(self):
        self.assertIsNone(startup_workspace(saved=self.b, chosen=False))
        self.assertFalse((self.root / "BlackChpokProjects").exists())

    def test_explicit_project_wins_but_invalid_is_rejected(self):
        self.assertEqual(startup_workspace(explicit=self.b, active_binding=self.a), self.b)
        with self.assertRaises(ValueError):
            startup_workspace(explicit=self.root / "missing", saved=self.a, chosen=True)
        with self.assertRaises(ValueError):
            startup_workspace(explicit=self.install, installation=self.install)

    def test_saved_workspace_without_active_chat(self):
        self.assertEqual(startup_workspace(saved=self.a, chosen=True), self.a)
        self.assertIsNone(startup_workspace(saved=self.install, chosen=True,
                          installation=self.install))

    def test_switching_project_selects_its_chat_without_mutation(self):
        b = self.store.create(title="B", workspace=str(self.b))
        a = self.store.create(title="A", workspace=str(self.a))
        self.assertEqual(select_workspace_chat(self.store, self.b).id, b.id)
        self.assertEqual(a.workspace, str(self.a))
        self.assertEqual(b.workspace, str(self.b))
        self.assertEqual(self.store.active_id, b.id)

    def test_new_workspace_uses_draft_not_foreign_history(self):
        a = self.store.create(title="A", workspace=str(self.a))
        self.assertIsNone(select_workspace_chat(self.store, self.b))
        self.assertEqual(self.store.active_id, "")
        self.assertEqual(a.workspace, str(self.a))

    def test_runtime_identity_checks_every_participant(self):
        self.assertTrue(workspace_matches(self.a, self.a, self.a, self.a, self.a))
        self.assertFalse(workspace_matches(self.a, self.a, self.b, self.a))
        self.assertFalse(workspace_matches(self.a, self.a, ""))
        self.assertFalse(workspace_matches("", self.a))
        self.assertFalse(workspace_matches(self.root / "missing", self.root / "missing"))


    def test_scoped_case_event_uses_active_settings_workspace(self):
        """A live agent event must not fall through Tk's tkapp __getattr__."""
        from blackchpok_ide.main_window import BlackChpokIDE

        # Exercise the actual Tk subclass without starting a GUI/mainloop.
        window = BlackChpokIDE.__new__(BlackChpokIDE)
        window.settings = SimpleNamespace(workspace=str(self.a))
        window.agent = SimpleNamespace(_project_turn_id="turn-one")
        window._active_chat_id = lambda: "chat-one"
        window._plan_step_active = False
        window.case_book = Mock()
        event = SimpleNamespace(
            kind="status", text="Agent started",
            data={"workspace": str(self.a), "chat_id": "chat-one",
                  "task_id": "", "dispatch_id": "", "turn_id": "turn-one"},
        )
        window._case_on_event(event)
        window.case_book.add_step.assert_called_once_with("Agent started")

        # After switching projects, an old event cannot mutate the new case.
        window.settings.workspace = str(self.b)
        window._case_on_event(event)
        window.case_book.add_step.assert_called_once()


class OperationDispatchBindingTests(unittest.TestCase):
    def setUp(self):
        from blackchpok_ide.main_window import BlackChpokIDE
        from blackchpok_ide import autonomous, queue_engine, task_executor

        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name).resolve()
        self.workspace = root / "workspace"
        self.workspace.mkdir()
        self.queue = queue_engine.TaskQueue(root / "profile" / "queue.json")
        self.task = self.queue.add("Inspect project", chat_id="one")
        self.window = SimpleNamespace(
            task_queue=self.queue, settings=SimpleNamespace(workspace=self.workspace),
            autonomous_engine=autonomous.AutonomousEngine(queue=self.queue),
            _active_chat_id=lambda: "one", _chat_folder_ready=lambda: True,
            agent=SimpleNamespace(busy=False), chat=SimpleNamespace(_send=Mock(return_value=True)),
            set_status=Mock(), _update_queue_badge=Mock(),
            _ui_call=lambda function, *args: function(*args),
            _on_agent_finished=Mock(), _running_task_id="",
            _running_operation_dispatch_id="", _plan_step_active=False)
        self.window.executor = task_executor.QueueExecutor(
            self.queue, on_run_step=lambda task, prompt:
            BlackChpokIDE._run_plan_step(self.window, task, prompt))
        self.window._pause_operation_task = lambda *args, **kwargs: (
            BlackChpokIDE._pause_operation_task(self.window, *args, **kwargs))
        self.window._on_operation_update = lambda *args: (
            BlackChpokIDE._on_operation_update(self.window, *args))

    def activate(self):
        self.queue.mark_running(self.task.id)
        context = self.queue.prepare_operation_context(
            self.task.id, self.workspace, chat_id="one")
        self.window.executor.current_id = self.task.id
        self.window._running_task_id = self.task.id
        self.window._running_operation_dispatch_id = context.dispatch_id
        self.window._plan_step_active = True
        return context

    def test_storage_failure_pauses_before_any_agent_launch(self):
        from blackchpok_ide import queue_engine as q

        original=self.queue.path.read_bytes()
        with patch("blackchpok_ide.queue_engine.os.fsync", side_effect=OSError("storage failure")):
            self.assertIsNone(self.window.executor.start(self.task))
        self.window.chat._send.assert_not_called()
        self.assertEqual(self.task.status, q.PAUSED)
        self.assertTrue(self.task.recovery_required)
        self.assertEqual(self.task.operation_scope, "")
        self.assertEqual(self.window.executor.current_id, "")
        # A pre-publication flush failure cannot persist a new pause either.
        # Preserve the last durable PENDING record; no operation was started.
        self.assertEqual(self.queue.path.read_bytes(),original)
        restored=q.TaskQueue(self.queue.path).get(self.task.id)
        self.assertEqual(restored.status,q.PENDING)
        self.assertEqual(restored.operation_scope,"")
        self.assertTrue(self.queue.storage_fault)
        self.assertTrue(self.queue.paused)
        self.assertFalse(self.window.executor.resume())

    def test_post_publication_failure_preserves_uncertain_dispatch_for_recovery(self):
        from blackchpok_ide import queue_engine as q
        from blackchpok_ide import durable_io
        with patch.object(durable_io,"sync_directory",side_effect=OSError("post publication flush failure")):
            self.assertIsNone(self.window.executor.start(self.task))
        self.window.chat._send.assert_not_called()
        self.assertTrue(self.queue.storage_fault)
        self.assertTrue(self.queue.paused)
        recovered=q.TaskQueue(self.queue.path).get(self.task.id)
        self.assertEqual(recovered.status,q.PAUSED)
        self.assertTrue(recovered.recovery_required)
        self.assertEqual(recovered.operation_scope,"")

    def test_legacy_interrupted_step_stays_paused_on_explicit_retry(self):
        from blackchpok_ide import queue_engine as q
        from blackchpok_ide import i18n

        self.task.recovery_required = True
        self.assertIsNone(self.window.executor.start(self.task))
        self.assertEqual(self.task.status, q.PAUSED)
        self.assertEqual(self.task.operation_scope, "")
        self.window.chat._send.assert_not_called()
        self.assertIn(i18n.tr("operation.legacy_recovery_unavailable"), self.task.error)

    def test_refused_host_dispatch_releases_scope_before_retry(self):
        from blackchpok_ide import queue_engine as q

        self.window.show_chat = Mock()
        self.window._set_agent_state = Mock()
        self.window.chat_store = SimpleNamespace(active=lambda: None)
        self.window.task_center = SimpleNamespace(refresh=Mock())
        self.window.chat._send.return_value = False
        self.assertIsNone(self.window.executor.start(self.task))
        rejected = self.window.chat._send.call_args.kwargs["operation_context"]
        self.assertTrue(rejected.create)
        self.assertFalse(rejected.unattended)
        self.assertEqual(self.task.status, q.PENDING)
        self.assertEqual(self.task.operation_scope, "")
        self.assertEqual(q.TaskQueue(self.queue.path).get(self.task.id).operation_scope, "")

        def accepted(prompt, **kwargs):
            context = kwargs["operation_context"]
            # The launch boundary observes the binding already on disk.
            persisted = q.TaskQueue(self.queue.path).get(self.task.id)
            self.assertEqual(persisted.operation_scope, context.scope)
            self.assertEqual(persisted.operation_dispatch_id, context.dispatch_id)
            return True

        self.window.chat._send.side_effect = accepted
        self.assertIs(self.window.executor.start(self.task), self.task)
        accepted_context = self.window.chat._send.call_args.kwargs["operation_context"]
        self.assertTrue(accepted_context.create)
        self.assertNotEqual(accepted_context.scope, rejected.scope)
        self.assertEqual(self.window._running_operation_dispatch_id,
                         accepted_context.dispatch_id)

    def test_autonomous_dispatch_binds_unattended_authority(self):
        self.window.show_chat = Mock()
        self.window._set_agent_state = Mock()
        self.window.chat_store = SimpleNamespace(active=lambda: None)
        self.window.task_center = SimpleNamespace(refresh=Mock())
        engine = self.window.autonomous_engine
        engine.chat_id = "one"
        ok, reason = engine.start(self.workspace)
        self.assertTrue(ok, reason)
        self.assertIs(self.window.executor.start(self.task), self.task)
        context = self.window.chat._send.call_args.kwargs["operation_context"]
        self.assertTrue(context.unattended)
        self.assertEqual(context.chat_id, "one")
        self.assertEqual(context.workspace, self.workspace.resolve())

    def test_direct_dispatch_cannot_escape_active_autonomous_scope(self):
        from blackchpok_ide import autonomous, queue_engine as q
        engine = self.window.autonomous_engine
        engine.chat_id = "foreign"
        ok, reason = engine.start(self.workspace)
        self.assertTrue(ok, reason)
        self.assertIsNone(self.window.executor.start(self.task))
        self.window.chat._send.assert_not_called()
        self.assertEqual(self.task.status, q.PENDING)
        self.assertEqual(self.task.operation_scope, "")
        engine.chat_id = "one"
        engine.state = autonomous.STATE_STOPPING
        self.assertIsNone(self.window.executor.start(self.task))
        self.window.chat._send.assert_not_called()
        self.assertEqual(self.task.status, q.PENDING)

    def test_old_callback_cannot_complete_or_overwrite_new_dispatch(self):
        from blackchpok_ide.main_window import BlackChpokIDE

        first = self.activate()
        self.queue.mark_paused(self.task.id)
        self.queue.retry(self.task.id)
        current = self.activate()
        BlackChpokIDE._on_operation_finished(
            self.window, first, True, "Old result", {"status": "available", "confirmed": 99})
        self.window._on_agent_finished.assert_not_called()
        self.assertEqual(self.task.operation_summary["status"], "not_started")
        BlackChpokIDE._on_operation_finished(
            self.window, current, True, "Current result", {"status": "available", "confirmed": 1})
        self.window._on_agent_finished.assert_called_once_with(
            True, "Current result", operation_context=current)
        self.assertEqual(self.task.operation_summary["confirmed"], 1)

    def test_unresolved_receipt_pauses_even_with_successful_model_answer(self):
        from blackchpok_ide.main_window import BlackChpokIDE
        from blackchpok_ide import queue_engine as q

        context = self.activate()
        BlackChpokIDE._on_operation_finished(
            self.window, context, True, "Review required",
            {"status": "available", "confirmed": 1, "uncertain": 1})
        self.window._on_agent_finished.assert_not_called()
        self.assertEqual(self.task.status, q.PAUSED)
        self.assertTrue(self.task.recovery_required)
        self.assertEqual(self.task.operation_summary["uncertain"], 1)

    def test_changed_active_chat_blocks_completion_and_unscoped_callback_is_ignored(self):
        from blackchpok_ide.main_window import BlackChpokIDE
        from blackchpok_ide import queue_engine as q

        context = self.activate()
        # An ordinary chat callback must not complete this operation dispatch.
        BlackChpokIDE._on_agent_finished(self.window, True, "Unrelated chat")
        self.assertEqual(self.window._running_task_id, self.task.id)
        self.window._active_chat_id = lambda: "two"
        BlackChpokIDE._on_operation_finished(
            self.window, context, True, "Done", {"status": "available", "confirmed": 1})
        self.window._on_agent_finished.assert_not_called()
        self.assertEqual(self.task.status, q.PAUSED)
        self.assertEqual(self.task.operation_summary["status"], "available")

    def test_busy_plan_or_context_is_never_copied_to_hot_queue(self):
        from blackchpok_ide.chat_panel import ChatPanel

        panel = SimpleNamespace(runner=SimpleNamespace(busy=True),
                                _queue_hot=Mock(), _post_answer_quiet=True)
        for kwargs in ({"plan_step": True}, {"operation_context": object()}):
            self.assertFalse(ChatPanel._send(panel, "queued work", **kwargs))
        panel._queue_hot.assert_not_called()
        self.assertTrue(panel._post_answer_quiet)

    def test_stage_dispatch_passes_exact_context_without_mutable_side_channel(self):
        from blackchpok_ide.chat_panel import ChatPanel

        panel = SimpleNamespace(stage_strip=SimpleNamespace(stages=[]),
                                runner=SimpleNamespace(start=Mock(return_value=True)),
                                clear_project_results=Mock())
        context = self.activate()
        with patch("blackchpok_ide.chat_panel.task_plan.split_into_stages", return_value=[]):
            self.assertTrue(ChatPanel._start_with_stages(
                panel, "Inspect project", fresh=True, operation_context=context))
            self.assertIs(panel.runner.start.call_args.kwargs["operation_context"], context)
            self.assertTrue(panel.runner.start.call_args.kwargs["fresh"])
            self.assertTrue(ChatPanel._start_with_stages(panel, "Hello"))
            self.assertNotIn("operation_context", panel.runner.start.call_args.kwargs)
            self.assertEqual(panel.clear_project_results.call_count, 2)


class ProjectResultHostTests(unittest.TestCase):
    """Real worker inspection and host fencing, without Tk or a model."""

    def setUp(self):
        import hashlib
        from blackchpok_ide.chat_panel import ChatPanel
        from blackchpok_ide.main_window import BlackChpokIDE
        from blackchpok_ide.project_results import FileArtifact
        from blackchpok_ide.tabs import EditorTabs

        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.workspace = Path(temp.name).resolve()
        self.path = self.workspace / "nested" / "result.py"
        self.path.parent.mkdir()
        self.recorded = "print('recorded result')\n"
        # The recorded digest describes these exact bytes on every platform.
        self.path.write_bytes(self.recorded.encode("utf-8"))
        self.artifact = FileArtifact("nested/result.py", "present",
            hashlib.sha256(self.recorded.encode()).hexdigest(), len(self.recorded.encode()),
            before_state="missing")
        self.view = SimpleNamespace(set_busy=Mock(), set_results=Mock(), clear=Mock(),
            show_status=Mock(), show_text=Mock(), show_diff=Mock(), select_path=Mock(return_value=True))
        self.chat = SimpleNamespace(project_results_view=self.view,
            _project_result_scope={}, _project_result_rows=(), _project_result_status="",
            _project_result_revision=0, _show_timeline=Mock())
        self.chat.show_project_results = lambda *args, **kwargs: ChatPanel.show_project_results(
            self.chat, *args, **kwargs)
        self.chat.clear_project_results = lambda: ChatPanel.clear_project_results(self.chat)
        self.scope = dict(workspace=str(self.workspace), chat_id="one", task_id="",
                          dispatch_id="", turn_id="turn-one", live=True, truncated=False)
        self.chat.show_project_results((self.artifact,), scope=self.scope, task_status="paused")
        self.editor = SimpleNamespace(modified=False, text=Mock(), set_text=Mock(), encoding="utf-8")
        # A user's new keystroke may precede the editor's modified callback.
        self.editor.text.edit_modified.return_value = True
        self.editor.text.get.return_value = "unsaved user buffer"
        self.tabs = SimpleNamespace(_by_path={str(self.path): "existing"},
            editors={"existing": self.editor}, select=Mock(), current=lambda: self.editor)
        self.tabs.by_path = lambda path: EditorTabs.by_path(self.tabs, path)
        self.tabs.open_file = lambda path, **kwargs: EditorTabs.open_file(self.tabs, path, **kwargs)
        self.workers = []
        self.ui_callbacks = []
        self.window = SimpleNamespace(settings=SimpleNamespace(workspace=self.workspace), chat=self.chat, app=None,
            agent=SimpleNamespace(_project_turn_id="turn-one"), _active_chat_id=lambda: "one",
            tabs=self.tabs, task_queue=SimpleNamespace(get=Mock(return_value=None)),
            _ui_call=lambda function, *args: self.ui_callbacks.append((function, args)),
            _browser_focused=False, _dock_maximized=False, _view="workspace", set_view=Mock(),
            _hide_welcome=Mock(), file_tree=Mock(), _remember_tab=Mock(), outline=Mock(),
            _refresh_context=Mock())
        self.window._project_result_scope_current = lambda scope: BlackChpokIDE._project_result_scope_current(
            self.window, scope)
        self.window.open_path = lambda *args, **kwargs: BlackChpokIDE.open_path(
            self.window, *args, **kwargs)

    def start_inspection(self):
        from blackchpok_ide.main_window import BlackChpokIDE

        def thread(*, target, **kwargs):
            return SimpleNamespace(start=lambda: self.workers.append(target))
        with patch("blackchpok_ide.main_window.threading.Thread", side_effect=thread):
            BlackChpokIDE._project_result_action(self.window, self.artifact, "open")
        self.assertEqual(len(self.workers), 1)
        self.workers.pop()()
        self.assertEqual(len(self.ui_callbacks), 1)

    def test_clear_project_results_discards_a_completed_old_worker_callback(self):
        self.start_inspection()
        count = self.view.set_results.call_count
        self.chat.clear_project_results()
        callback, args = self.ui_callbacks.pop()
        callback(*args)
        self.view.show_text.assert_not_called()
        self.tabs.select.assert_not_called()
        self.assertEqual(self.view.set_results.call_count, count)
        self.assertEqual(self.chat._project_result_rows, ())
        self.assertEqual(self.path.read_text(encoding="utf-8"), self.recorded)

    def test_worker_result_keeps_dirty_editor_and_shows_exact_recorded_text(self):
        self.start_inspection()
        callback, args = self.ui_callbacks.pop()
        with patch("blackchpok_ide.workspace.read_text_file",
                   side_effect=AssertionError("Worker snapshot must not be reread by the editor")):
            callback(*args)
        self.view.show_text.assert_called_once_with(self.recorded, title="nested/result.py")
        self.view.show_status.assert_called_with(message_id="result.editor_unsaved")
        self.editor.set_text.assert_not_called()
        self.assertEqual(self.editor.text.get(), "unsaved user buffer")
        self.tabs.select.assert_called_once_with("existing")
        self.assertEqual(self.path.read_text(encoding="utf-8"), self.recorded)

    def test_live_scope_uses_settings_and_rejects_previous_workspace(self):
        self.assertTrue(self.window._project_result_scope_current(self.scope))
        self.window.settings.workspace = self.workspace / "different"
        self.assertFalse(self.window._project_result_scope_current(self.scope))

    def test_scoped_tool_and_done_events_reject_old_turn_or_other_chat(self):
        import queue
        from blackchpok_ide.agent import AgentEvent, AgentRunner
        from blackchpok_ide.chat_panel import ChatPanel

        runner = object.__new__(AgentRunner)
        runner.events = queue.Queue()
        runner._project_turn_id = "turn-one"
        runner._project_workspace = self.workspace
        runner._project_chat_id = "one"
        runner._operation_context = SimpleNamespace(task_id="task", dispatch_id="dispatch")
        panel = SimpleNamespace(runner=runner, chat_id_provider=lambda: "one", on_event=Mock(),
                                _add_tool_result=Mock(), _add_reasoning=Mock())
        for kind in ("tool_call", "tool_result", "edit_delta", "done"):
            AgentRunner._emit(runner, kind, "fixture", name="write_file", ok=True)
            event = runner.events.get_nowait()
            self.assertEqual((event.data["workspace"], event.data["chat_id"],
                              event.data["task_id"], event.data["dispatch_id"]),
                             (str(self.workspace), "one", "task", "dispatch"))
            for field, value in (("turn_id", "older-turn"), ("chat_id", "other-chat")):
                stale = AgentEvent(kind, event.text, dict(event.data, **{field: value}))
                ChatPanel._handle_event(panel, stale)
        panel.on_event.assert_not_called()
        panel._add_tool_result.assert_not_called()
        AgentRunner._emit(runner, "tool_result", "fixture", name="write_file", ok=True)
        event = runner.events.get_nowait()
        ChatPanel._handle_event(panel, event)
        panel.on_event.assert_called_once_with(event)
        panel._add_tool_result.assert_called_once_with(event)


if __name__ == "__main__":
    unittest.main()

class McpReviewUiTests(unittest.TestCase):
    def setUp(self):
        from blackchpok_ide.main_window import BlackChpokIDE
        from blackchpok_ide.mcp_client import McpManager, McpServerConfig
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.root.mkdir(exist_ok=True)
        self.config = McpServerConfig(name="fixture", command="fixture")
        self.manager = Mock(spec=McpManager)
        self.manager.workspace_review_epoch.return_value = 7
        self.manager.review_workspace_executables.return_value = {
            "fixture": SimpleNamespace(path=self.root / "fixture", sha256="a"*64, inputs=())}
        self.manager.approve_workspace.return_value = 8
        self.manager.workspace_grant_current.return_value = True
        self.manager.start_all.return_value = {"fixture": "працює"}
        self.workers = []
        self.callbacks = []
        self.window = SimpleNamespace(
            _mcp_busy=False, _mcp_loaded=False, _closing=False, mcp_manager=self.manager,
            _project_root=lambda: self.root,
            settings=SimpleNamespace(mcp=SimpleNamespace(enabled=True, servers=[])),
            set_status=Mock(), _ui_call=lambda fn, *a: self.callbacks.append((fn, a)),
            _after_mcp=Mock(), after=Mock(), _load_mcp_async=Mock())
        self.review = lambda: BlackChpokIDE._review_workspace_mcp(self.window)
        self.thread = patch("blackchpok_ide.main_window.threading.Thread",
                            side_effect=lambda *, target, daemon:
                            SimpleNamespace(start=lambda: self.workers.append(target)))
        self.loader = patch("blackchpok_ide.mcp_client.McpManager.load_workspace_configs",
                            return_value=[self.config])
        self.prompt = patch("blackchpok_ide.main_window.messagebox.askyesno", return_value=True)
        for patcher in (self.thread, self.loader, self.prompt):
            self.addCleanup(patcher.stop)
        self.thread.start()
        self.load = self.loader.start()
        self.ask = self.prompt.start()

    def drain_one(self):
        fn, args = self.callbacks.pop(0)
        fn(*args)

    def test_hashing_is_deferred_and_prompt_runs_only_in_ui_callback(self):
        self.review()
        self.load.assert_not_called()
        self.ask.assert_not_called()
        self.assertTrue(self.window._mcp_busy)
        self.workers.pop(0)()
        self.manager.review_workspace_executables.assert_called_once()
        self.ask.assert_not_called()
        self.drain_one()
        self.ask.assert_called_once()
        self.manager.approve_workspace.assert_called_once()
        self.manager.start_all.assert_not_called()
        self.workers.pop(0)()
        self.drain_one()
        self.assertFalse(self.window._mcp_busy)
        self.window._after_mcp.assert_called_once()

    def test_stale_review_is_discarded_before_prompt(self):
        self.review()
        self.workers.pop(0)()
        self.manager.workspace_review_epoch.return_value = 8
        self.drain_one()
        self.ask.assert_not_called()
        self.manager.approve_workspace.assert_not_called()
        self.assertFalse(self.window._mcp_busy)

    def test_workspace_change_during_modal_discards_approval(self):
        self.review()
        self.workers.pop(0)()
        def changed(*args, **kwargs):
            self.window._project_root = lambda: self.root / "other"
            self.window._mcp_loaded = False
            return True
        self.ask.side_effect = changed
        self.drain_one()
        self.manager.approve_workspace.assert_not_called()
        self.assertFalse(self.window._mcp_busy)
        self.window.after.assert_called_once()

    def test_close_during_preparation_never_prompts_or_launches(self):
        self.review()
        self.window._closing = True
        self.workers.pop(0)()
        self.drain_one()
        self.ask.assert_not_called()
        self.manager.approve_workspace.assert_not_called()
        self.window.after.assert_not_called()

    def test_declined_reload_revokes_old_grant_and_does_not_retry(self):
        self.review()
        self.manager.revoke_workspace.assert_called_once()
        self.workers.pop(0)()
        self.ask.return_value = False
        self.drain_one()
        self.manager.approve_workspace.assert_not_called()
        self.manager.start_all.assert_not_called()
        self.window.after.assert_not_called()
        self.assertFalse(self.window._mcp_busy)


class McpPolicyUiTests(unittest.TestCase):
    def test_disabling_running_mcp_revokes_and_schedules_retirement(self):
        from blackchpok_ide.main_window import BlackChpokIDE
        manager = Mock()
        window = SimpleNamespace(
            _mcp_policy=(True, frozenset()), _mcp_busy=False, _mcp_loaded=True,
            _closing=False, settings=SimpleNamespace(mcp=SimpleNamespace(enabled=False, servers=[])),
            mcp_manager=manager, after=Mock(), _load_mcp_async=Mock())
        with patch("blackchpok_ide.main_window.threading.Thread") as thread:
            BlackChpokIDE._sync_mcp_policy(window)
        manager.revoke_workspace.assert_called_once()
        thread.assert_called_once_with(target=manager.stop_revoked, daemon=True)
        thread.return_value.start.assert_called_once()
        window.after.assert_not_called()
        self.assertFalse(window._mcp_loaded)

    def test_policy_filter_change_revokes_pending_review_before_it_can_publish(self):
        from blackchpok_ide.main_window import BlackChpokIDE
        manager = Mock()
        window = SimpleNamespace(
            _mcp_policy=(True, frozenset()), _mcp_busy=True, _mcp_loaded=True,
            _closing=False, settings=SimpleNamespace(mcp=SimpleNamespace(enabled=True, servers=["fs"])),
            mcp_manager=manager, after=Mock(), _load_mcp_async=Mock())
        with patch("blackchpok_ide.main_window.threading.Thread"):
            BlackChpokIDE._sync_mcp_policy(window)
            BlackChpokIDE._sync_mcp_policy(window)
        manager.revoke_workspace.assert_called_once()
        self.assertFalse(window._mcp_loaded)
        window.after.assert_not_called()
