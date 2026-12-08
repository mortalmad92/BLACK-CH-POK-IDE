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


class OperationDispatchBindingTests(unittest.TestCase):
    def setUp(self):
        from blackchpok_ide.main_window import BlackChpokIDE
        from blackchpok_ide import queue_engine, task_executor

        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name).resolve()
        self.workspace = root / "workspace"
        self.workspace.mkdir()
        self.queue = queue_engine.TaskQueue(root / "profile" / "queue.json")
        self.task = self.queue.add("Inspect project", chat_id="one")
        self.window = SimpleNamespace(
            task_queue=self.queue, workspace=self.workspace,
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

        with patch("blackchpok_ide.queue_engine.os.fsync", side_effect=OSError("storage failure")):
            self.assertIsNone(self.window.executor.start(self.task))
        self.window.chat._send.assert_not_called()
        self.assertEqual(self.task.status, q.PAUSED)
        self.assertTrue(self.task.recovery_required)
        self.assertEqual(self.task.operation_scope, "")
        self.assertEqual(self.window.executor.current_id, "")
        self.assertEqual(q.TaskQueue(self.queue.path).get(self.task.id).status, q.PAUSED)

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
                                runner=SimpleNamespace(start=Mock(return_value=True)))
        context = self.activate()
        with patch("blackchpok_ide.chat_panel.task_plan.split_into_stages", return_value=[]):
            self.assertTrue(ChatPanel._start_with_stages(
                panel, "Inspect project", fresh=True, operation_context=context))
            self.assertIs(panel.runner.start.call_args.kwargs["operation_context"], context)
            self.assertTrue(panel.runner.start.call_args.kwargs["fresh"])
            self.assertTrue(ChatPanel._start_with_stages(panel, "Hello"))
            self.assertNotIn("operation_context", panel.runner.start.call_args.kwargs)


if __name__ == "__main__":
    unittest.main()
