# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-02 align failure preservation fixture with operation dispatch identity and check missing context cannot close task.
# Remaining: remaining project result tests not reviewed; full suite execution deferred.
"""Actual local file results, durable queue metadata and scoped runner events."""
from dataclasses import replace
import os
from pathlib import Path
from queue import Queue
import tempfile
import threading
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch
from uuid import uuid4

from blackchpok_ide import (file_evidence, permissions, project_result_actions,
                            project_results as results, tool_lazy, web_server)
from blackchpok_ide.agent import AgentRunner
from blackchpok_ide.agent_tools import ToolRegistry, ToolResult
from blackchpok_ide.app_control import AppController
from blackchpok_ide.queue_engine import FAILED, RUNNING, TaskQueue
from blackchpok_ide.task_executor import QueueExecutor, TaskValidator
from blackchpok_ide.task_operations import TaskOperationSession


class ProjectResultTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="blackchpok-project-results-")
        self.addCleanup(temporary.cleanup)
        # Windows temp paths may use 8.3 aliases; production binds resolved paths.
        self.root = Path(temporary.name).resolve()
        self.workspace = self.root / "project"
        self.workspace.mkdir()
        self.runner = self.make_runner()

    def make_runner(self, context=None):
        runner = AgentRunner.__new__(AgentRunner)
        runner.workspace = self.workspace
        runner.registry = ToolRegistry(self.workspace)
        runner.registry.confirm_commands = False
        runner._lazy_router = tool_lazy.LazyToolRouter()
        runner._lazy_router.update(runner.registry.tool_schemas())
        runner._cancel = threading.Event()
        runner._emit = Mock()
        runner.tools_enabled = True
        runner.permission_mode = permissions.WORKSPACE
        runner.agent_settings = SimpleNamespace(confirm_commands=False)
        runner.state = SimpleNamespace(constraints=[])
        runner.intent = runner.semantic_decision = runner.mcp_manager = None
        runner._touched_files = []
        runner._completion_requirements = Mock(return_value=frozenset())
        runner._operation_context = context
        runner._project_turn_id = uuid4().hex
        runner._project_workspace = self.workspace
        runner._project_chat_id = "fixture-chat"
        runner._project_artifacts = {}
        if context is not None:
            runner._operation_session = TaskOperationSession(context)
            self.addCleanup(runner._operation_session.close)
        return runner

    def write(self, path="result.txt", content="actual local result", runner=None):
        target = runner or self.runner
        result = target.call_tool("write_file", {"path": path, "content": content})
        self.assertTrue(result.ok, result.output)
        return target._project_artifacts[path]

    def queued_runner(self):
        queue = TaskQueue(self.root / "profile" / "queue.json")
        task = queue.add("Create result.txt", chat_id="fixture-chat")
        queue.mark_running(task.id)
        context = queue.prepare_operation_context(task.id, self.workspace, chat_id="fixture-chat")
        runner = self.make_runner(context)
        runner.on_project_result = queue.record_project_result
        runner.on_operation_update = queue.record_operation_summary
        return queue, task, context, runner

    def test_ordinary_real_write_emits_scoped_file_independently_of_auto_run(self):
        self.runner.agent_settings.confirm_commands = True
        artifact = self.write()
        self.assertEqual((artifact.path, artifact.origin, artifact.status),
                         ("result.txt", "changed", "current"))
        self.assertEqual(artifact.before_state, "missing")
        events = [call.kwargs for call in self.runner._emit.call_args_list
                  if call.args and call.args[0] == "project_result"]
        self.assertEqual(len(events), 1)
        self.assertEqual(events[0]["turn_id"], self.runner._project_turn_id)
        self.assertEqual(events[0]["workspace"], str(self.workspace))
        self.assertEqual(events[0]["chat_id"], "fixture-chat")
        self.assertEqual(events[0]["task_id"], "")
        self.assertFalse(events[0]["complete"])
        self.assertEqual(results.parse_artifacts(events[0]["artifacts"]), (artifact,))

    def ordinary_window(self):
        """Use real result handlers, chat storage and workers, without creating Tk."""
        from blackchpok_ide.chat_panel import ChatPanel
        from blackchpok_ide.chat_store import ChatStore
        from blackchpok_ide.main_window import BlackChpokIDE

        store = ChatStore(self.root / "profile" / "chats.json")
        self.addCleanup(store.flush)
        chat = store.create(workspace=str(self.workspace))
        chat.add("user", "Create the requested files")
        self.runner._project_chat_id = chat.id
        panel = SimpleNamespace(project_results_view=Mock(), _show_timeline=Mock(),
                                load_thoughts_for_chat=Mock())
        panel.show_history = lambda messages: ChatPanel.clear_project_results(panel)
        panel.show_project_results = ChatPanel.show_project_results.__get__(panel)
        panel.show_history([])
        callbacks = Queue()
        host = SimpleNamespace(
            chat_store=store, chat=panel, settings=SimpleNamespace(workspace=self.workspace),
            agent=SimpleNamespace(busy=False, _project_turn_id=self.runner._project_turn_id,
                                  _project_chat_id=chat.id),
            file_tree=Mock(), chat_list=Mock(), task_queue=Mock(), tabs=Mock(), app=Mock(),
            _ui_call=lambda f, *args: callbacks.put(lambda: f(*args)),
            _apply_workspace=lambda path: setattr(host.settings, "workspace", path),
            _autonomous_other_project=Mock(return_value=False), open_path=Mock(),
            _load_chat_context=Mock(), _save_chat_context=Mock(), _close_project_gate=Mock(),
            _hide_welcome=Mock(), _sync_chat_title=Mock(), _sync_chat_model=Mock(),
            _sync_chat_queue=Mock(), set_status=Mock(), _remember_layout=Mock(),
            _computer_session=Mock(),
        )
        for name in ("open_chat", "_active_chat_id", "_present_project_result",
                     "_restore_chat_project_result", "_project_result_scope_current",
                     "_refresh_project_results", "_project_result_action", "on_close",
                     "_revoke_computer"):
            setattr(host, name, getattr(BlackChpokIDE, name).__get__(host))
        return host, callbacks

    def test_ordinary_results_restore_after_switch_reload_and_external_changes(self):
        from blackchpok_ide.chat_store import ChatStore

        host, callbacks = self.ordinary_window()
        store = host.chat_store
        owner = store.active()
        self.write("keep.txt", "unchanged fixture")
        self.write("edited.html", "recorded fixture")
        self.write("missing.txt", "removed later")
        self.write("blocked.txt", "replaced by directory")
        self.runner._project_artifacts_truncated = True
        self.runner._emit_project_results(complete=True, task_status="partial")
        host._present_project_result(self.runner._emit.call_args.kwargs)
        self.assertTrue(store.flush())
        self.assertNotIn("unchanged fixture", store.path.read_text(encoding="utf-8"))
        other = store.create(workspace=str(self.root))
        host.open_chat(other.id)
        host._computer_session.stop.assert_called_once_with()
        self.assertFalse(host.chat._project_result_rows)
        host.open_chat(owner.id)
        self.assertTrue(all(row.status == "unavailable" for row in host.chat._project_result_rows))
        callbacks.get(timeout=3)()
        self.assertEqual([row.status for row in host.chat._project_result_rows], ["current"] * 4)
        self.assertTrue(store.flush())

        (self.workspace / "edited.html").write_text("user revision", encoding="utf-8")
        (self.workspace / "missing.txt").unlink()
        blocked = self.workspace / "blocked.txt"
        blocked.unlink()
        blocked.mkdir()
        host.chat_store = ChatStore(store.path)
        self.addCleanup(host.chat_store.flush)
        host.agent._project_turn_id = ""
        host.open_chat(owner.id)
        self.assertFalse(host.chat._project_result_scope["live"])
        self.assertTrue(host.chat._project_result_scope["truncated"])
        self.assertEqual(host.chat._project_result_status, "partial")
        self.assertTrue(all(row.status == "unavailable" for row in host.chat._project_result_rows))
        callbacks.get(timeout=3)()
        rows = {row.path: row for row in host.chat._project_result_rows}
        self.assertEqual({path: row.status for path, row in rows.items()}, {
            "keep.txt": "current", "edited.html": "stale", "missing.txt": "missing",
            "blocked.txt": "unavailable"})
        host.open_path.assert_not_called()
        for action in ("preview", "diff"):
            host._project_result_action(rows["edited.html"], action)
            callbacks.get(timeout=3)()
        host.app.start_static_preview.assert_not_called()
        host.chat.project_results_view.show_diff.assert_not_called()
        host.tabs.by_path.return_value = SimpleNamespace(modified=True)
        host._project_result_action(rows["keep.txt"], "open")
        callbacks.get(timeout=3)()
        host.open_path.assert_called_once_with(self.workspace / "keep.txt",
                                               content_snapshot=("unchanged fixture", "utf-8"))
        host.chat.project_results_view.show_status.assert_called_with(message_id="result.editor_unsaved")
        self.assertEqual((self.workspace / "edited.html").read_text(), "user revision")
        self.assertTrue(host.chat_store.clear_messages(owner.id))
        self.assertTrue(host.chat_store.flush())
        self.assertIsNone(ChatStore(store.path).active().project_result)

    def test_ordinary_results_reject_foreign_scopes_and_obsolete_callbacks(self):
        host, callbacks = self.ordinary_window()
        owner = host.chat_store.active()
        self.write()
        event = self.runner._emit.call_args.kwargs
        for update in ({"chat_id": "other"}, {"workspace": str(self.root)},
                       {"turn_id": uuid4().hex}, {"dispatch_id": "foreign"}):
            host._present_project_result(dict(event, **update))
            self.assertIsNone(owner.project_result)
        host.chat._project_result_scope = {"task_id": "viewed-task", "live": False}
        host._present_project_result(event)
        self.assertFalse(host.chat._project_result_rows)
        self.assertEqual(owner.project_result.outcome, "interrupted")
        first = owner.project_result
        host.open_chat(owner.id)
        finish = callbacks.get(timeout=3)
        host.agent._project_turn_id = uuid4().hex
        finish()
        self.assertEqual(host.chat._project_result_rows[0].status, "unavailable")
        host._present_project_result(event)
        host._present_project_result(dict(event, turn_id=host.agent._project_turn_id,
                                          artifacts=[], complete=True, task_status="replied"))
        self.assertIs(owner.project_result, first)
        host.open_chat(owner.id)
        finish = callbacks.get(timeout=3)
        other = host.chat_store.create(workspace=str(self.root))
        host.open_chat(other.id)
        finish()
        self.assertFalse(host.chat._project_result_rows)
        self.assertIsNone(other.project_result)
        host.open_chat(owner.id)
        finish = callbacks.get(timeout=3)
        host.settings.workspace = self.root
        finish()
        self.assertEqual(host.chat._project_result_rows[0].status, "unavailable")

    def test_invalid_or_oversized_ordinary_metadata_does_not_drop_messages(self):
        from blackchpok_ide.chat_store import Chat

        host, _ = self.ordinary_window()
        self.write()
        host._present_project_result(self.runner._emit.call_args.kwargs)
        raw = host.chat_store.active().to_dict()
        record = raw["project_result"]
        for update in ({"chat_id": "other"}, {"workspace": str(self.root)}, {"version": 2},
                       {"turn_id": ""}, {"outcome": "running"}, {"truncated": 1},
                       {"prompt": "unexpected"}, {"artifacts": record["artifacts"] * (results.MAX_FILES + 1)},
                       {"artifacts": [dict(record["artifacts"][0], path="../other")]}):
            restored = Chat.from_dict(dict(raw, project_result=dict(record, **update)))
            self.assertIsNone(restored.project_result)
            self.assertEqual(restored.message_count, 1)
        raw.pop("project_result")
        self.assertIsNone(Chat.from_dict(raw).project_result)

    def test_legacy_relative_binding_keeps_absolute_result_without_rebinding_chat(self):
        from blackchpok_ide.chat_store import Chat

        host, _ = self.ordinary_window()
        self.write()
        owner = host.chat_store.active()
        owner.workspace = "."
        host.settings.workspace = Path.cwd()
        event = dict(self.runner._emit.call_args.kwargs, workspace=str(host.settings.workspace))
        host._present_project_result(event)
        self.assertEqual(host.chat._project_result_rows[0].status, "current")
        restored = Chat.from_dict(owner.to_dict())
        self.assertEqual(restored.workspace, ".")
        self.assertEqual(restored.project_result.workspace, str(host.settings.workspace))
        moved = Chat.from_dict(dict(owner.to_dict(), workspace=str(self.root)))
        self.assertIsNone(moved.project_result)

    def test_chat_flush_serializes_with_inflight_write_and_fences_old_timer(self):
        from blackchpok_ide.chat_store import ChatStore
        from blackchpok_ide import durable_io

        store = ChatStore(self.root / "chats.json")
        in_replace, release = threading.Event(), threading.Event()
        publish_file = durable_io.publish_staged

        def publish(source, target, *, replace):
            in_replace.set()
            if not release.wait(3):
                raise OSError("timed out waiting for fixture")
            publish_file(source,target,replace=replace)

        with patch.object(durable_io,"publish_staged",side_effect=publish) as writer:
            owner = store.create(title="before")
            old = store._save_timer
            try:
                self.assertTrue(in_replace.wait(3))
                owner.title = "latest"
                store.save()
                # Let flush take responsibility for the newest generation.
                store._save_timer.cancel()
            finally:
                release.set()
            self.assertTrue(store.flush())
            old.join(3)
            self.assertTrue(store._write_pending(old))
            self.assertTrue(store.flush())
            self.assertEqual(writer.call_count, 2)
        self.assertEqual(ChatStore(store.path).active().title, "latest")

    def test_streamed_export_matches_legacy_format_and_preserves_destination_on_failure(self):
        from blackchpok_ide.chat_store import ChatStore
        store = ChatStore(self.root / "chats.json")
        owner = store.create(title="stream")
        store.append_many(owner.id, [("user", "first"), ("assistant", "second")])
        self.assertTrue(store.flush())
        target = self.root / "export.md"
        expected = store.export_markdown(owner.id)
        self.assertIn("first\n\n---\n\n", expected)
        self.assertTrue(expected.endswith("second\n\n---\n"))
        with patch.object(store, "export_markdown", side_effect=AssertionError("whole history copy")):
            store.write_markdown(owner.id, target)
        self.assertEqual(target.read_text(encoding="utf-8"), expected)

        def failed(_chat_id):
            yield "partial export"
            raise OSError("fixture")
        with patch.object(store, "iter_markdown", side_effect=failed):
            with self.assertRaises(OSError):
                store.write_markdown(owner.id, target)
        self.assertEqual(target.read_text(encoding="utf-8"), expected)
        self.assertEqual(list(self.root.glob(".chpok-export-*")), [])
        original = store.path.read_bytes()
        with self.assertRaises(OSError):
            store.write_markdown(owner.id, store.path)
        self.assertEqual(store.path.read_bytes(), original)

    def test_history_slash_command_is_local(self):
        from blackchpok_ide import slash_commands
        for query in ("/history", "/історія"):
            command, argument = slash_commands.parse(query)
            self.assertEqual(command.name, "історія")
            self.assertEqual(argument, "")

    def test_history_pages_have_stable_cursor_on_append(self):
        from blackchpok_ide.chat_store import ChatStore
        store = ChatStore(self.root / "chats.json")
        owner = store.create(title="paged")
        store.append_many(owner.id, [("user", str(i)) for i in range(501)])
        newest, cursor = store.history_page(owner.id, limit=10000)
        self.assertEqual([m.text for m in newest], [str(i) for i in range(301, 501)])
        store.append("assistant", "new")
        earlier, cursor = store.history_page(owner.id, before=cursor, limit=200)
        self.assertEqual([m.text for m in earlier], [str(i) for i in range(101, 301)])
        oldest, cursor = store.history_page(owner.id, before=cursor)
        self.assertEqual([m.text for m in oldest], [str(i) for i in range(1, 101)])
        first, cursor = store.history_page(owner.id, before=cursor)
        self.assertEqual([m.text for m in first], ["0"])
        self.assertEqual(cursor, 0)
        self.assertEqual(store.history_page(owner.id, before=0), ([], 0))
        self.assertEqual(store.history_page("missing"), ([], 0))
        self.assertTrue(store.flush())

    def test_context_fallback_does_not_scan_cold_messages(self):
        from blackchpok_ide.chat_store import ChatMessage
        from blackchpok_ide.main_window import BlackChpokIDE

        class GuardedList(list):
            def __iter__(self):
                raise AssertionError("unexpected full transcript scan")
            def __reversed__(self):
                for i in range(len(self) - 1, -1, -1):
                    if i < 100:
                        raise AssertionError("unexpected cold history scan")
                    yield self[i]

        rows = GuardedList([ChatMessage("user", str(i)) for i in range(140)])
        rows.append(ChatMessage("tool", "not part of chat fallback"))
        owner = SimpleNamespace(messages=rows)
        host = SimpleNamespace(chat_store=SimpleNamespace(get=lambda _: owner))
        result = BlackChpokIDE._context_from_messages(host, "fixture")
        self.assertEqual([item["content"] for item in result], [str(i) for i in range(100, 140)])

    def test_checkpoint_stages_trust_context_and_digest_together(self):
        from blackchpok_ide.chat_store import ChatStore

        store = ChatStore(self.root / "chats.json")
        owner = store.create(title="checkpoint")
        self.assertTrue(store.flush())
        messages = [{"role": "user", "content": "original goal"},
                    {"role": "assistant", "content": "restricted result",
                     "tool_calls": [{"id": "fixture"}]}]
        state = {"goal": "original goal", "guardian_reference_only": True}
        digest = {"entries": [{"role": "user", "text": "earlier goal", "at": 1.0}]}
        with patch.object(store, "save", wraps=store.save) as save:
            self.assertTrue(store.store_checkpoint(owner.id, messages=messages,
                                                  state=state, digest=digest))
            self.assertEqual(save.call_count, 1)
            self.assertFalse(store.store_checkpoint(owner.id, messages=messages,
                                                   state={}, digest=None))
            self.assertEqual(save.call_count, 1)
        messages[1]["tool_calls"][0]["id"] = "changed"
        self.assertTrue(store.flush())
        restored = ChatStore(store.path)
        self.assertEqual(restored.load_state(owner.id), state)
        self.assertEqual(restored.load_context(owner.id)[1]["tool_calls"][0]["id"], "fixture")
        self.assertEqual(restored.load_digest(owner.id)["entries"][0]["text"], "earlier goal")

    def test_chat_flush_follows_generation_replaced_while_waiting(self):
        from blackchpok_ide.chat_store import ChatStore

        store = ChatStore(self.root / "chats.json")
        owner = store.create(title="before")
        first = store._save_timer
        first.cancel()
        write_pending = store._write_pending

        def replace_generation(timer):
            if timer is first:
                owner.title = "latest"
                store.save()
                store._save_timer.cancel()
            return write_pending(timer)

        with patch.object(store, "_write_pending", side_effect=replace_generation) as writer:
            self.assertTrue(store.flush())
            self.assertEqual(writer.call_count, 2)
        self.assertIs(store._saved_timer, store._save_timer)
        self.assertEqual(ChatStore(store.path).active().title, "latest")

    def test_editor_veto_leaves_shutdown_retryable_without_teardown_or_prompt(self):
        from blackchpok_ide import main_window

        host, _ = self.ordinary_window()
        host.autonomous_engine = Mock(active=True)
        host._save_all_silently = Mock()
        host.tabs.close_all.return_value = False
        with patch.object(main_window.messagebox, "askyesno") as prompt:
            for attempt in (1, 2):
                host.on_close()
                self.assertFalse(host._closing)
                self.assertEqual(host._computer_session.stop.call_count, attempt)
                self.assertEqual(host.tabs.close_all.call_count, attempt)
                host.tabs.close_all.assert_called_with()
                self.assertEqual(host._save_all_silently.call_count, attempt)
                host.autonomous_engine.confirm_stop.assert_not_called()
                host.app.on_close.assert_not_called()
            prompt.assert_not_called()

    def test_chat_flush_failure_keeps_prior_state_and_aborts_close_before_teardown(self):
        from blackchpok_ide import i18n, main_window
        from blackchpok_ide.chat_store import ChatStore

        host, _ = self.ordinary_window()
        store = host.chat_store
        self.assertTrue(store.flush())
        previous = store.path.read_bytes()
        self.write()
        host._present_project_result(self.runner._emit.call_args.kwargs)
        with patch("blackchpok_ide.chat_store.durable_io.publish_staged", side_effect=OSError("fixture")), \
                patch.object(main_window.messagebox, "askyesno", return_value=False) as confirm, \
                self.assertLogs("blackchpok.chats", level="WARNING"):
            for language in ("uk", "en"):
                with patch.object(i18n, "_CURRENT_LANG", language):
                    host.on_close()
                    self.assertFalse(host._closing)
                    confirm.assert_called_with(i18n.tr("result.save_failed_title"),
                                               i18n.tr("result.save_failed_close"), parent=host,
                                               default="no", icon="warning")
            host.app.on_close.assert_not_called()
            host.tabs.close_all.assert_not_called()
            self.assertEqual(store.path.read_bytes(), previous)
        self.assertTrue(store.flush())
        self.assertIsNotNone(ChatStore(store.path).active().project_result)
        untouched = self.root / "broken.json"
        untouched.write_bytes(b"malformed")
        with self.assertLogs("blackchpok.chats", level="WARNING"):
            damaged=ChatStore(untouched)
            self.assertTrue(damaged.storage_fault)
            self.assertFalse(damaged.flush())
        self.assertEqual(untouched.read_bytes(), b"malformed")

    def test_wrapped_append_and_delete_record_actual_latest_result(self):
        self.write(content="first")
        appended = self.runner.call_tool("run_tool", {
            "name": "append_file", "arguments": {"path": "result.txt", "content": " second"}})
        self.assertTrue(appended.ok, appended.output)
        self.assertEqual((self.workspace / "result.txt").read_text(), "first\n second\n")
        artifact = self.runner._project_artifacts["result.txt"]
        self.assertEqual(artifact.before_state, "present")
        self.assertTrue(artifact.before_sha256)
        # The current registry has no delete handler; project the exact local
        # before/after deletion evidence without claiming a live tool exists.
        before = file_evidence.snapshot(self.workspace, "result.txt")
        (self.workspace / "result.txt").unlink()
        after = file_evidence.snapshot(self.workspace, "result.txt")
        artifact = results.artifact_from_details(
            "delete_file", True, file_evidence.describe_change(before, after))
        self.assertEqual((artifact.origin, artifact.state, artifact.status),
                         ("deleted", "missing", "current"))
        self.assertEqual(results.verify_artifact(self.workspace, artifact).status, "current")

    def test_queue_recovery_shows_restored_file_without_second_effect(self):
        queue, task, context, runner = self.queued_runner()
        artifact = self.write(runner=runner)
        runner._operation_session.close()
        retry = replace(context, create=False, recovering=True, dispatch_id=uuid4().hex)
        task.operation_dispatch_id = retry.dispatch_id
        recovered = self.make_runner(retry)
        recovered.on_project_result = queue.record_project_result
        result = recovered.call_tool("write_file", {
            "path": "result.txt", "content": "actual local result"})
        self.assertTrue(result.ok, result.output)
        self.assertNotIn("changed_path", result.details)
        restored = recovered._project_artifacts["result.txt"]
        self.assertEqual(restored.origin, "restored")
        self.assertEqual(restored.sha256, artifact.sha256)
        self.assertEqual(results.parse_artifacts(task.result_files)[0].origin, "restored")
        self.assertEqual(task.status, RUNNING)
        self.assertEqual(task.files_changed, [])

    def test_final_check_preserves_partial_file_but_marks_external_change_stale(self):
        artifact = self.write()
        (self.workspace / "result.txt").write_text("later edit", encoding="utf-8")
        self.runner._cancel.set()
        self.runner._refresh_project_artifacts()
        current = self.runner._project_artifacts["result.txt"]
        self.assertEqual(current.status, "stale")
        self.assertEqual(current.sha256, artifact.sha256)
        (self.workspace / "result.txt").unlink()
        self.assertEqual(results.verify_artifact(self.workspace, artifact).status, "missing")

    def test_exception_after_mutation_invalidates_prior_file_revision(self):
        self.write()
        def interrupted(*_args, **_kwargs):
            (self.workspace / "result.txt").write_text("partial interrupted effect", encoding="utf-8")
            raise OSError("synthetic interruption")
        with patch.object(self.runner.registry, "call", side_effect=interrupted):
            outcome = self.runner.call_tool("append_file", {"path": "result.txt", "content": "lost"})
        self.assertFalse(outcome.ok)
        artifact = self.runner._project_artifacts["result.txt"]
        self.assertEqual((artifact.origin, artifact.state, artifact.status),
                         ("unconfirmed", "unavailable", "unavailable"))
        self.runner._refresh_project_artifacts()
        self.assertEqual(self.runner._project_artifacts["result.txt"], artifact)
        self.assertEqual((self.workspace / "result.txt").read_text(), "partial interrupted effect")

    def test_queue_storage_failure_preserves_file_and_stops_subsequent_mutations(self):
        queue, task, context, runner = self.queued_runner()
        def failed_publication(context, artifact):
            with patch.object(queue, "save", side_effect=OSError("synthetic full disk")):
                return queue.record_project_result(context, artifact)
        runner.on_project_result = failed_publication
        outcome = runner.call_tool("write_file", {"path": "result.txt", "content": "partial"})
        self.assertFalse(outcome.ok)
        self.assertTrue(outcome.details["operation_outcome_unconfirmed"])
        self.assertEqual((self.workspace / "result.txt").read_text(), "partial")
        self.assertTrue(task.recovery_required)
        self.assertEqual(results.parse_artifacts(task.result_files)[0].path, "result.txt")
        runner.on_project_result = queue.record_project_result
        refused = runner.call_tool("write_file", {"path": "later.txt", "content": "blocked"})
        self.assertFalse(refused.ok)
        self.assertFalse((self.workspace / "later.txt").exists())
        self.assertTrue(runner.call_tool("read_file", {"path": "result.txt"}).ok)

    def test_queue_context_fence_and_loaded_metadata_needs_fresh_check(self):
        queue, task, context, runner = self.queued_runner()
        artifact = self.write(runner=runner)
        other = replace(context, dispatch_id=uuid4().hex)
        self.assertFalse(queue.record_project_result(other, results.unconfirmed_artifact(artifact.path)))
        self.assertEqual(results.parse_artifacts(task.result_files)[0], artifact)
        restored_queue = TaskQueue(queue.path)
        restored = results.parse_artifacts(restored_queue.get(task.id).result_files)[0]
        self.assertEqual(restored.status, "unavailable")
        self.assertEqual(restored.sha256, artifact.sha256)
        self.assertEqual(results.verify_artifact(self.workspace, restored).status, "current")

    def test_projection_rejects_prose_external_metadata_invalid_paths_and_limits(self):
        artifact = self.write()
        encoded = results.serialize_artifacts((artifact,))
        with patch.object(results.file_evidence, "snapshot", side_effect=AssertionError("unexpected I/O")):
            self.assertEqual(results.parse_artifacts(encoded), (artifact,))
            self.assertIsNone(results.artifact_from_details("mcp__foreign", True, {
                "effective_tool": "write_file", "file_path": "fake.txt", "changed_path": "fake.txt",
                "change_verified": True, "changed": True, "after_state": "present"}))
        for path in ("../outside.txt", "/absolute.txt", "C:/outside.txt", "a/../b.txt", "a\\b.txt"):
            with self.subTest(path=path), self.assertRaises(ValueError):
                replace(artifact, path=path)
        with self.assertRaises(ValueError):
            results.parse_artifacts(encoded * (results.MAX_FILES + 1))
        bad = dict(encoded[0], output="untrusted prose")
        with self.assertRaises(ValueError):
            results.parse_artifacts([bad])

    def test_unknown_later_observation_replaces_earlier_known_effect(self):
        artifact = self.write()
        first = SimpleNamespace(name="write_file", ok=True, details={
            "file_path": artifact.path, "changed_path": artifact.path,
            "change_verified": True, "changed": True, "before_state": "missing",
            "after_state": "present", "after_sha256": artifact.sha256, "after_size": artifact.size})
        later = SimpleNamespace(name="run_tool", ok=False, details={
            "effective_tool": "append_file", "file_path": artifact.path, "change_verified": False})
        projected = results.collect_artifacts([first, later])
        self.assertEqual(len(projected), 1)
        self.assertEqual(projected[0].origin, "unconfirmed")
        self.assertEqual(projected[0].sha256, "")

    def test_snapshot_checks_more_than_eight_small_files_without_exhausting_budget(self):
        artifacts = [self.write(f"file-{index}.txt", f"value-{index}") for index in range(12)]
        verified = results.verified_snapshot(self.workspace, artifacts)
        self.assertEqual(len(verified), 12)
        self.assertTrue(all(item.status == "current" for item in verified))

    def test_scoped_creation_cannot_pass_from_old_file_or_guessed_history(self):
        queue, task, context, runner = self.queued_runner()
        (self.workspace / "result.txt").write_text("old file", encoding="utf-8")
        task.files_changed = ["result.txt"]
        task.history.append({"kind": "tool", "text": "write_file result.txt completed"})
        verdict = TaskValidator(lambda: self.workspace).validate(
            task, "Created result.txt", changed=["result.txt"])
        self.assertFalse(verdict.ok)
        edited = runner.call_tool("edit_file", {"path":"result.txt","old_string":"old file",
                                                "new_string":"actual local result"})
        self.assertTrue(edited.ok, edited.output)
        self.assertTrue(TaskValidator(lambda: self.workspace).validate(task, "Done").ok)
        (self.workspace / "result.txt").write_text("newer user edit", encoding="utf-8")
        self.assertFalse(TaskValidator(lambda: self.workspace).validate(task, "Done").ok)

    def test_scoped_read_only_task_does_not_claim_answer_mentions_as_changes(self):
        queue, task, context, runner = self.queued_runner()
        task.text = "Inspect result.txt and explain its structure"
        (self.workspace / "result.txt").write_text("read-only input", encoding="utf-8")
        result = TaskValidator(lambda: self.workspace).validate(
            task, "result.txt contains read-only input.", changed=["result.txt"])
        self.assertTrue(result.ok)
        self.assertEqual(result.files, [])

    def test_scoped_expected_outputs_require_every_exact_observed_path(self):
        queue, task, context, runner = self.queued_runner()
        task.text = "Create index.html. The HTML should link app.js."
        self.write("index.html", "<html></html>", runner=runner)
        validator = TaskValidator(lambda: self.workspace)
        self.assertTrue(validator.validate(task, "Done").ok)
        task.text = "Create index.html and nested/app.js."
        self.write("app.js", "const value = 1;", runner=runner)
        self.assertFalse(validator.validate(task, "Done").ok)

    def test_failed_executor_preserves_recorded_partial_files_without_prose_guesses(self):
        queue, task, context, runner = self.queued_runner()
        self.write(runner=runner)
        task.files_changed = ["invented.py"]
        executor = QueueExecutor(queue, validator=TaskValidator(lambda: self.workspace))
        executor.current_id = task.id
        executor.finish(False,"Stale completion",changed=["another-invented.py"])
        self.assertTrue(task.active)
        executor.finish(False,"Could not finish",changed=["another-invented.py"],
                        operation_context=context)
        self.assertEqual(task.status,FAILED)
        self.assertEqual(task.files_changed, ["result.txt"])
        self.assertEqual(results.parse_artifacts(task.result_files)[0].path, "result.txt")

    def test_file_inspection_uses_exact_nested_revision_and_matching_backup(self):
        self.write("same.txt", "unrelated root file\n")
        self.write("nested/same.txt", "before\n")
        edited = self.runner.call_tool("edit_file", {
            "path": "nested/same.txt", "old_string": "before", "new_string": "after"})
        self.assertTrue(edited.ok, edited.output)
        artifact = self.runner._project_artifacts["nested/same.txt"]
        opened = project_result_actions.inspect_file(self.workspace, artifact, "open")
        self.assertEqual(opened.path, self.workspace / "nested" / "same.txt")
        self.assertEqual(opened.text, "after\n")
        diff = project_result_actions.inspect_file(self.workspace, artifact, "diff")
        self.assertEqual(diff.reason, "")
        self.assertIn("-before\n", diff.text)
        self.assertIn("+after\n", diff.text)
        (self.workspace / "nested" / "same.txt.bak").write_text("wrong backup", encoding="utf-8")
        self.assertEqual(project_result_actions.inspect_file(
            self.workspace, artifact, "diff").reason, "diff_unavailable")
        (self.workspace / "nested" / "same.txt").unlink()
        missing = project_result_actions.inspect_file(self.workspace, artifact, "open")
        self.assertEqual(missing.artifact.status, "missing")
        self.assertIsNone(missing.path)
        self.assertEqual(missing.text, "")
        self.assertTrue((self.workspace / "same.txt").is_file())

    def test_diff_race_marks_newer_file_stale_instead_of_current(self):
        artifact = self.write()
        def changed_during_diff(*_args, **_kwargs):
            (self.workspace / artifact.path).write_text("newer content", encoding="utf-8")
            return None
        with patch.object(file_evidence, "verified_diff", side_effect=changed_during_diff):
            inspection = project_result_actions.inspect_file(self.workspace, artifact, "diff")
        self.assertEqual(inspection.artifact.status, "stale")
        self.assertEqual(inspection.reason, "action_unavailable")
        self.assertEqual(inspection.text, "")

    def test_static_preview_serves_exact_nested_page_without_project_commands(self):
        import urllib.request
        self.write("index.html", "<h1>Unrelated root page</h1>")
        artifact = self.write("nested page/index.html", "<h1>Exact generated result</h1>")
        (self.workspace / "package.json").write_text(
            '{"scripts":{"dev":"must-never-run"}}', encoding="utf-8")
        controller = AppController(lambda: self.workspace)
        self.addCleanup(controller.stop)
        with patch.object(web_server, "detect", side_effect=AssertionError("dynamic detection")), \
                patch.object(web_server.subprocess, "Popen", side_effect=AssertionError("project execution")):
            self.assertTrue(controller.start_static_preview(
                artifact.path, workspace=self.workspace, expected_sha256=artifact.sha256))
            self.assertTrue(controller.url.endswith("/nested%20page/index.html"))
            with urllib.request.urlopen(controller.url, timeout=2) as response:
                self.assertEqual(response.read(4096).decode(), "<h1>Exact generated result</h1>")
            (self.workspace / artifact.path).write_text("newer page", encoding="utf-8")
            self.assertFalse(controller.start_static_preview(
                artifact.path, workspace=self.workspace, expected_sha256=artifact.sha256))

    def test_static_preview_rechecks_revision_scope_and_cancel_after_start(self):
        for change in ("file", "workspace", "cancel", "exception"):
            with self.subTest(change=change):
                artifact = self.write(f"{change}.html", "<h1>Original revision</h1>")
                selected = [self.workspace]
                cancel = threading.Event()
                controller = AppController(lambda: selected[0])
                fake = SimpleNamespace(running=False, stop=Mock())
                def create(recipe):
                    fake.recipe = recipe
                    fake.url = "http://127.0.0.1:8888/"
                    return fake
                def start():
                    fake.running = True
                    if change == "file":
                        (self.workspace / artifact.path).write_text("changed during startup", encoding="utf-8")
                    elif change == "workspace":
                        selected[0] = self.root
                    elif change == "cancel":
                        cancel.set()
                    else:
                        raise RuntimeError("failed after starting")
                    return True, "started"
                fake.start = start
                with patch.object(web_server, "DevServer", side_effect=create), \
                        patch.object(web_server, "free_port", return_value=8888):
                    self.assertFalse(controller.start_static_preview(
                        artifact.path, workspace=self.workspace, expected_sha256=artifact.sha256,
                        should_stop=cancel.is_set))
                fake.stop.assert_called_once()
                self.assertIsNone(controller.server)

    def test_static_preview_preserves_existing_dynamic_server(self):
        artifact = self.write("index.html", "<h1>Static result</h1>")
        controller = AppController(lambda: self.workspace)
        existing = SimpleNamespace(running=True, stop=Mock(), url="http://127.0.0.1:8888/",
                                   recipe=web_server.Recipe(web_server.NODE, cwd=str(self.workspace)))
        controller.server = existing
        with patch.object(web_server, "DevServer", side_effect=AssertionError("replacement server")):
            self.assertFalse(controller.start_static_preview(
                artifact.path, workspace=self.workspace, expected_sha256=artifact.sha256))
        self.assertIs(controller.server, existing)
        existing.stop.assert_not_called()

    def test_result_editor_snapshot_keeps_dirty_buffer_and_pending_modified_event(self):
        from blackchpok_ide.tabs import EditorTabs
        path = self.workspace / "result.txt"
        path.write_text("disk revision", encoding="utf-8")
        for modified, pending in ((True, False), (False, True)):
            with self.subTest(modified=modified, pending=pending):
                text = SimpleNamespace(edit_modified=Mock(return_value=pending), focus_set=Mock())
                editor = SimpleNamespace(modified=modified, text=text, set_text=Mock())
                tabs = SimpleNamespace(_by_path={str(path.resolve()): "file"},
                                       editors={"file": editor}, select=Mock())
                self.assertTrue(EditorTabs.open_file(tabs, path,
                                                    content_snapshot=("verified worker bytes", "utf-8")))
                editor.set_text.assert_not_called()


if __name__ == "__main__":
    unittest.main()
