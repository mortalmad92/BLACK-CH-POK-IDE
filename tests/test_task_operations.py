"""Synthetic durable task receipt integration; no models or public network."""
from dataclasses import replace
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from uuid import uuid4

from blackchpok_ide.agent_tools import ToolResult
from blackchpok_ide.task_operations import OperationBlocked, OperationContext, TaskOperationSession


class TaskOperationTests(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory(prefix="blackchpok-task-operations-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.workspace = self.root / "project"
        self.workspace.mkdir()
        self.context = OperationContext(uuid4().hex, "task-fixture", "chat-fixture",
                                        self.workspace, uuid4().hex, create=True,
                                        profile=self.root / "profile")
        self.session = TaskOperationSession(self.context)
        self.addCleanup(self.session.close)

    def reopen(self, **changes):
        context = replace(self.context, create=False, dispatch_id=uuid4().hex, **changes)
        session = TaskOperationSession(context)
        self.addCleanup(session.close)
        return session

    def assert_blocked(self, reason, callback):
        with self.assertRaises(OperationBlocked) as error:
            callback()
        self.assertEqual(error.exception.reason, reason)

    def create_file(self, name="result.txt", content="synthetic result"):
        args = {"path": name, "content": content}
        permit = self.session.begin("write_file", args)
        (self.workspace / name).write_text(content, encoding="utf-8")
        self.session.finish(permit, ToolResult(True, "synthetic output"))
        return args

    def test_file_receipt_reopens_and_verifies_existing_effect_without_rewriting(self):
        args = self.create_file()
        result = self.reopen(recovering=True).begin("write_file", args)
        self.assertTrue(result.replayed)
        self.assertTrue(result.details["operation_postcondition_verified"])
        self.assertTrue(result.details["operation_recorded_ok"])
        self.assertTrue(result.details["operation_recorded_changed"])
        self.assertEqual(result.details["operation_recorded_before_state"], "missing")
        self.assertEqual(result.details["file_path"], "result.txt")
        self.assertFalse(result.details["changed"])
        self.assertNotIn("changed_path", result.details)
        self.assertEqual(self.session.summary(),
                         {"status": "available", "pending": 0, "confirmed": 1, "uncertain": 0})
        (self.workspace / "result.txt").write_text("later user edit", encoding="utf-8")
        self.assert_blocked("stale_evidence", lambda: self.session.begin("write_file", args))

    def test_append_and_delete_replay_preserve_recorded_current_postconditions(self):
        target = self.workspace / "append.txt"
        target.write_text("first", encoding="utf-8")
        args = {"path": "append.txt", "content": " second"}
        permit = self.session.begin("append_file", args)
        target.write_text("first second", encoding="utf-8")
        self.session.finish(permit, ToolResult(True, "appended"))
        self.assertTrue(self.reopen().begin("append_file", args).replayed)
        self.assertEqual(target.read_text(encoding="utf-8"), "first second")
        delete = self.session.begin("delete_file", {"path": "append.txt"})
        target.unlink()
        self.session.finish(delete, ToolResult(True, "deleted"))
        restored = self.reopen().begin("delete_file", {"path": "append.txt"})
        self.assertTrue(restored.replayed)
        self.assertEqual(restored.details["after_state"], "missing")

    def test_pending_receipt_blocks_different_mutations_across_sessions(self):
        self.session.begin("append_file", {"path": "a.txt", "content": "one"})
        reopened = self.reopen(recovering=True)
        self.assert_blocked("unresolved_operation", lambda: reopened.begin(
            "write_file", {"path": "different.txt", "content": "two"}))
        self.assertEqual(reopened.summary()["pending"], 1)

    def test_exception_after_file_effect_is_uncertain_and_not_replayed(self):
        args = {"path": "a.txt", "content": "first"}
        permit = self.session.begin("write_file", args)
        (self.workspace / "a.txt").write_text("first", encoding="utf-8")
        self.assert_blocked("unresolved_operation", lambda: self.session.finish(permit,
            ToolResult(False, "synthetic exception", "execution_failed",
                       details={"operation_exception": True})))
        reopened = self.reopen(recovering=True)
        self.assertEqual(reopened.summary()["uncertain"], 1)
        self.assert_blocked("unresolved_operation", lambda: reopened.begin("write_file", args))

    def test_known_file_failure_without_effect_allows_different_repair(self):
        args = {"path": "missing.txt", "old": "absent", "new": "changed"}
        permit = self.session.begin("edit_file", args)
        self.session.finish(permit, ToolResult(False, "not found", "execution_failed"))
        replay = self.reopen().begin("edit_file", args)
        self.assertTrue(replay.replayed)
        self.assertFalse(replay.details["operation_recorded_ok"])
        self.assertFalse(replay.details["operation_recorded_changed"])
        self.create_file("missing.txt", "repaired")
        self.assertEqual(self.session.summary()["confirmed"], 2)

    def test_generic_replay_requires_new_live_file_change_and_never_restores_command(self):
        args = {"command": "synthetic-test-command"}
        first = self.session.begin("run_command", args)
        self.session.finish(first, ToolResult(False, "test failed", "command_failed",
                                            details={"exit_code": 1}))
        self.assert_blocked("unverifiable_replay", lambda: self.session.begin("run_command", args))
        self.create_file("fixed.txt", "fixed source")
        next_attempt = self.session.begin("run_command", args)
        self.assertFalse(next_attempt.replayed)
        self.session.finish(next_attempt, ToolResult(True, "tests passed", details={"exit_code": 0}))
        self.assert_blocked("unverifiable_replay", lambda: self.reopen(recovering=True).begin(
            "run_command", args))
        self.assertEqual(self.session.summary()["confirmed"], 3)

    def test_uncertain_generic_failure_blocks_following_file_mutation(self):
        permit = self.session.begin("run_command", {"command": "synthetic-command"})
        self.assert_blocked("unresolved_operation", lambda: self.session.finish(
            permit, ToolResult(False, "timed out", "timeout")))
        self.assert_blocked("unresolved_operation", lambda: self.create_file())

    def test_file_repair_does_not_authorize_repeating_other_generic_mutations(self):
        args = {"request": "synthetic-effect"}
        permit = self.session.begin("extension_effect", args)
        self.session.finish(permit, ToolResult(True, "effect observed"))
        self.create_file("fixed.txt", "fixed source")
        self.assert_blocked("unverifiable_replay", lambda: self.session.begin("extension_effect", args))
        self.assertEqual(self.session.summary()["confirmed"], 2)

    def test_local_command_preflight_refusal_allows_corrected_action(self):
        for name, code in (("run_command", "invalid_arguments"),
                           ("terminal_run", "permission_denied")):
            permit = self.session.begin(name, {"command": "synthetic-invalid-command"})
            self.session.finish(permit, ToolResult(False, "refused before execution", code,
                                                 details={"not_executed": True}))
        self.create_file("repair.txt", "source repair")
        self.assertEqual(self.session.summary(),
                         {"status": "available", "pending": 0, "confirmed": 3, "uncertain": 0})

    def test_external_no_effect_claim_does_not_make_unknown_failure_confirmed(self):
        permit = self.session.begin("extension_effect", {"request": "synthetic"})
        self.assert_blocked("unresolved_operation", lambda: self.session.finish(
            permit, ToolResult(False, "external refusal", "permission_denied",
                               details={"not_executed": True})))
        self.assertEqual(self.session.summary()["uncertain"], 1)

    def test_evidence_write_failure_cannot_confirm_success(self):
        args = {"path": "a.txt", "content": "written"}
        permit = self.session.begin("write_file", args)
        (self.workspace / "a.txt").write_text("written", encoding="utf-8")
        with patch.object(self.session, "_persist_evidence", side_effect=OSError("synthetic full disk")):
            self.assert_blocked("storage_unavailable", lambda: self.session.finish(
                permit, ToolResult(True, "write completed")))
        self.assertEqual(self.reopen().summary(),
                         {"status": "available", "pending": 0, "confirmed": 0, "uncertain": 1})

    def test_scope_binding_rejects_other_task_chat_and_workspace(self):
        other = self.root / "other-project"
        other.mkdir()
        for changes in ({"task_id": "another-task"}, {"chat_id": "another-chat"}, {"workspace": other}):
            with self.subTest(changes=changes):
                self.assert_blocked("scope_mismatch", lambda: self.reopen(**changes))
        self.assert_blocked("scope_mismatch", lambda: TaskOperationSession(replace(
            self.context, scope=uuid4().hex, profile=self.workspace)))

    def test_private_storage_omits_arguments_paths_output_and_raw_content_digest(self):
        content = "synthetic private content NEVER-PERSIST-THIS"
        name = "private-name-never-persist.txt"
        args = {"path": name, "content": content}
        permit = self.session.begin("write_file", args)
        (self.workspace / name).write_text(content, encoding="utf-8")
        self.session.finish(permit, ToolResult(True, "PRIVATE-OUTPUT-NEVER-PERSIST"))
        import hashlib
        stored = b"".join(path.read_bytes() for path in self.session.directory.rglob("*") if path.is_file())
        for private in (content, name, str(self.workspace), self.context.task_id,
                        self.context.chat_id, "PRIVATE-OUTPUT-NEVER-PERSIST",
                        hashlib.sha256(content.encode()).hexdigest()):
            self.assertNotIn(private.encode(), stored)

    def test_missing_or_modified_evidence_blocks_and_missing_journal_is_not_recreated(self):
        args = self.create_file()
        evidence = next((self.session.directory / "evidence").glob("*.json"))
        data = json.loads(evidence.read_text())
        data["payload"]["ok"] = False
        evidence.write_text(json.dumps(data, sort_keys=True, separators=(",", ":")), encoding="utf-8")
        self.assert_blocked("stale_evidence", lambda: self.session.begin("write_file", args))
        evidence.unlink()
        self.assert_blocked("stale_evidence", lambda: self.session.begin("write_file", args))
        journal = self.session.directory / "operations.sqlite"
        journal.unlink()
        self.assert_blocked("storage_unavailable", self.reopen)
        self.assertFalse(journal.exists())

    def test_foreign_permit_cannot_record_outcome(self):
        permit = self.session.begin("write_file", {"path": "a.txt", "content": "x"})
        other = self.reopen()
        self.assert_blocked("invalid_operation", lambda: other.finish(permit, ToolResult(True, "fake")))
        self.assertEqual(other.summary()["pending"], 1)


if __name__ == "__main__":
    unittest.main()
