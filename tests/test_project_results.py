"""Actual local file results, durable queue metadata and scoped runner events."""
from dataclasses import replace
from pathlib import Path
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
        self.write(runner=runner)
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
        executor.finish(False, "Could not finish", changed=["another-invented.py"])
        self.assertEqual(task.status, FAILED)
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
                artifact = self.write("index.html", "<h1>Original revision</h1>")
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
