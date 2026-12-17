"""Real local file effects through AgentRunner's durable task boundary."""
from dataclasses import replace
from pathlib import Path
import tempfile
import threading
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch
from uuid import uuid4

from blackchpok_ide import permissions, task_lifecycle
from blackchpok_ide.agent import AgentRunner
from blackchpok_ide.agent_tools import ToolRegistry
from blackchpok_ide.task_operations import OperationBlocked, OperationContext, TaskOperationSession


class OperationDispatchTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name) / "workspace"
        self.root.mkdir()
        self.context = OperationContext(
            scope=uuid4().hex, task_id="task", chat_id="chat", workspace=self.root,
            dispatch_id=uuid4().hex, create=True,
            profile=Path(temporary.name) / "profile")
        self.runner = self.make_runner(self.context)

    def make_runner(self, context):
        runner = AgentRunner.__new__(AgentRunner)
        runner.workspace = self.root
        runner.registry = ToolRegistry(self.root)
        runner._cancel = threading.Event()
        runner._emit = Mock()
        runner.tools_enabled = True
        runner.permission_mode = permissions.WORKSPACE
        runner.agent_settings = SimpleNamespace(confirm_commands=False)
        runner.state = SimpleNamespace(constraints=[])
        runner.intent = runner.semantic_decision = runner.mcp_manager = None
        runner._touched_files = []
        runner._completion_requirements = Mock(return_value={task_lifecycle.Requirement.FILE_READBACK})
        runner._operation_context = context
        runner._operation_session = TaskOperationSession(context)
        self.addCleanup(runner._operation_session.close)
        return runner

    def reopen(self):
        self.runner._operation_session.close()
        self.runner = self.make_runner(replace(
            self.context, create=False, recovering=True, dispatch_id=uuid4().hex))

    def test_append_after_restart_is_verified_without_appending_twice(self):
        args = {"path": "notes.txt", "content": "one line\n"}
        first = self.runner.call_tool("append_file", args)
        self.assertTrue(first.ok, first.output)
        self.reopen()
        second = self.runner.call_tool("append_file", args)
        self.assertTrue(second.ok, second.output)
        self.assertEqual((self.root / "notes.txt").read_text(), "one line\n")
        self.assertTrue(second.details["operation_postcondition_verified"])
        self.assertNotIn("changed_path", second.details)
        read = self.runner.call_tool("read_file", {"path": "notes.txt"})
        observed = [SimpleNamespace(name=name, ok=result.ok, arguments=args,
                                    details=result.details or {}, code=result.code)
                    for name, result in (("append_file", second), ("read_file", read))]
        evidence = task_lifecycle.collect(observed)
        self.assertEqual(evidence.restored_paths, ("notes.txt",))
        self.assertEqual(evidence.successful_commands, 0)
        self.assertFalse(task_lifecycle.missing_evidence(evidence, {
            task_lifecycle.Requirement.FILE_CHANGE, task_lifecycle.Requirement.FILE_READBACK}))

    def test_interrupted_claim_blocks_different_write_but_allows_read(self):
        self.runner._operation_session.begin("append_file", {"path": "notes.txt", "content": "partial"})
        (self.root / "notes.txt").write_text("partial")
        self.reopen()
        result = self.runner.call_tool("write_file", {"path": "other.txt", "content": "new"})
        self.assertFalse(result.ok)
        self.assertEqual(result.details["operation_blocked"], "unresolved_operation")
        self.assertFalse((self.root / "other.txt").exists())
        self.assertTrue(self.runner.call_tool("read_file", {"path": "notes.txt"}).ok)
        self.assertEqual(self.runner._operation_session.summary()["pending"], 1)

    def test_permissions_and_human_refusal_do_not_create_receipts(self):
        self.runner.permission_mode = permissions.READ_ONLY
        result = self.runner.call_tool("write_file", {"path": "notes.txt", "content": "denied"})
        self.assertEqual(result.code, "permission_denied")
        self.runner.permission_mode = permissions.WORKSPACE
        self.runner.agent_settings.confirm_commands = True
        self.runner.registry.confirm_commands = True
        self.runner.registry.command_guard = Mock(return_value=False)
        result = self.runner.call_tool("run_command", {"command": "echo denied", "confirm": True})
        self.assertEqual(result.code, "permission_denied")
        self.runner.registry.command_guard.assert_called_once()
        self.assertEqual(self.runner._operation_session.summary(), {
            "status": "available", "pending": 0, "confirmed": 0, "uncertain": 0})

    def test_changed_workspace_cannot_use_old_task_receipts(self):
        other = self.root / "other"
        other.mkdir()
        self.runner.workspace = other
        result = self.runner.call_tool("write_file", {"path": "notes.txt", "content": "denied"})
        self.assertFalse(result.ok)
        self.assertEqual(result.details["operation_blocked"], "scope_mismatch")
        self.assertFalse((self.root / "notes.txt").exists())

    def test_unattended_reads_and_wrappers_require_original_workspace(self):
        self.runner._operation_context = replace(self.context, unattended=True)
        other = self.root / "other"
        other.mkdir()
        for owner, field in ((self.runner, "workspace"), (self.runner.registry, "root")):
            with self.subTest(field=field), patch.object(owner, field, other), \
                    patch.object(self.runner, "_dispatch_tool") as dispatch:
                for name, args in (
                    ("read_file", {"path": "notes.txt"}),
                    ("project_tree", {}),
                    ("run_tool", {"name": "read_file", "arguments": {"path": "notes.txt"}}),
                    ("write_file", {"path": "notes.txt", "content": "denied"}),
                ):
                    result = self.runner.call_tool(name, args)
                    self.assertEqual(result.details["operation_blocked"], "scope_mismatch")
                    self.assertTrue(result.details["not_executed"])
                dispatch.assert_not_called()
        self.assertEqual(self.runner._operation_session.summary()["confirmed"], 0)

    def test_unattended_local_read_continues_after_denied_command_without_dialog(self):
        self.runner._operation_context = replace(self.context, unattended=True)
        self.runner.permission_mode = "unrestricted"
        self.runner.agent_settings.confirm_commands = True
        self.runner.registry.confirm_commands = True
        guard = self.runner.registry.command_guard = Mock(return_value=True)
        (self.root / "notes.txt").write_text("local fixture", encoding="utf-8")
        result = self.runner.call_tool("run_command", {"command": "echo denied"})
        self.assertEqual(result.code, "permission_denied")
        self.assertTrue(result.details["not_executed"])
        guard.assert_not_called()
        read = self.runner.call_tool("read_file", {"path": "notes.txt"})
        self.assertTrue(read.ok, read.output)
        self.assertIn("local fixture", read.output)
        self.assertEqual(self.runner._operation_session.summary()["confirmed"], 0)

    def test_unattended_wrapper_refuses_disallowed_target_before_router_lookup(self):
        self.runner._operation_context = replace(self.context, unattended=True)
        router = Mock()
        self.runner.lazy_router = Mock(return_value=router)
        result = self.runner.call_tool("run_tool", {
            "name": "run_command", "arguments": {"command": "echo denied"}})
        self.assertFalse(result.ok)
        self.assertEqual(result.code, "permission_denied")
        self.assertTrue(result.details["not_executed"])
        router.knows.assert_not_called()
        router.schema_for.assert_not_called()
        self.assertEqual(self.runner._operation_session.summary()["confirmed"], 0)

    def test_unattended_isolated_test_respects_approval_and_no_test_constraint(self):
        from blackchpok_ide import guardian_sandbox, semantic_router
        self.runner._operation_context = replace(self.context, unattended=True)
        args = {"files": ["test_calc.py"], "test_file": "test_calc.py"}
        with patch.object(guardian_sandbox, "project_tests_available", return_value=False), \
             patch.object(guardian_sandbox, "run_python_snapshot") as run:
            self.assertFalse(self.runner.call_tool("isolated_python_tests", args).ok)
            run.assert_not_called()
        with patch.object(guardian_sandbox, "project_tests_available", return_value=True), \
             patch.object(guardian_sandbox, "run_python_snapshot") as run, \
             patch.object(self.runner, "_active_restrictions",
                          return_value=frozenset({semantic_router.Restriction.NO_TESTS})):
            self.assertFalse(self.runner.call_tool("isolated_python_tests", args).ok)
            run.assert_not_called()

    def test_unattended_isolated_test_dispatch_has_host_cancellation_and_no_shell(self):
        from blackchpok_ide import guardian_sandbox
        self.runner._operation_context = replace(self.context, unattended=True)
        args = {"files": ["test_calc.py"], "test_file": "test_calc.py"}
        details = {"isolated": True, "snapshot_current": True, "exit_code": 0,
                   "snapshot_sha256": {"test_calc.py": "a" * 64}, "test_file": "test_calc.py"}
        with patch.object(guardian_sandbox, "project_tests_available", return_value=True), \
             patch.object(guardian_sandbox, "run_python_snapshot",
                          return_value=(True, "fixture", details)) as run, \
             patch.object(self.runner.registry, "run_command") as shell:
            result = self.runner.call_tool("isolated_python_tests", args)
            self.assertTrue(result.ok, result.output)
            self.assertEqual(result.details, details)
            stop = run.call_args.kwargs["stop"]
            self.assertFalse(stop())
            self.runner._cancel.set()
            self.assertTrue(stop())
            shell.assert_not_called()
        self.assertEqual(self.runner._operation_session.summary()["confirmed"], 0)
        # A selected snapshot is not a generic successful build/shell command.
        evidence = task_lifecycle.collect([SimpleNamespace(
            name="isolated_python_tests", arguments=args, ok=True, details=details, code="ok")])
        self.assertEqual(evidence.successful_commands, 0)

    def test_unattended_github_review_is_denied_without_grant_or_with_no_network(self):
        from blackchpok_ide import git_repo, semantic_router
        self.runner._operation_context = replace(self.context, unattended=True)
        with patch.object(git_repo, "github_review_available", return_value=False), \
             patch.object(git_repo, "github_review") as review:
            self.assertFalse(self.runner.call_tool("github_review", {"branch": "main"}).ok)
            review.assert_not_called()
        with patch.object(git_repo, "github_review_available", return_value=True), \
             patch.object(git_repo, "github_review") as review, \
             patch.object(self.runner, "_active_restrictions",
                          return_value=frozenset({semantic_router.Restriction.NO_NETWORK})):
            self.assertFalse(self.runner.call_tool("github_review", {"branch": "main"}).ok)
            review.assert_not_called()
        with patch.object(git_repo, "github_review_available", return_value=True), \
             patch.object(git_repo, "github_review", return_value="fixture review") as review:
            self.assertTrue(self.runner.call_tool("github_review", {"branch": "main"}).ok)
            review.assert_called_once_with(self.runner.registry.root, "main", "")
        self.assertEqual(self.runner._operation_session.summary()["confirmed"], 0)

    def test_unattended_file_tools_cannot_touch_git_metadata_or_secret_paths(self):
        self.runner._operation_context = replace(self.context, unattended=True)
        (self.root / ".git").mkdir()
        config = self.root / ".git" / "config"
        config.write_text("fixture")
        secret = self.root / ".env"
        secret.write_text("fixture")
        for name, args in (
                ("read_file", {"file_path": ".env"}),
                ("read_file", {"path": ".git/config"}),
                ("list_dir", {"path": ".git"}),
                ("find_files", {"pattern": "*", "path": ".git"}),
                ("python_check", {"path": ".git/config"}),
                ("append_file", {"path": ".git/config", "content": "modified"}),
                ("write_file", {"path": ".env", "content": "modified"})):
            with self.subTest(name=name, args=args):
                result = self.runner.call_tool(name, args)
                self.assertFalse(result.ok, result.output)
                self.assertEqual(result.code, "permission_denied")
        self.assertEqual(config.read_text(), "fixture")
        self.assertEqual(secret.read_text(), "fixture")
        self.assertEqual(self.runner._operation_session.summary()["confirmed"], 0)

    def test_git_candidate_replay_uses_verified_commit_without_new_write(self):
        from blackchpok_ide import git_repo
        args = {"branch": "refs/heads/main", "expected_head": "a" * 40,
                "files": [{"path": "a.py", "sha256": "b" * 64}],
                "plan_sha256": "c" * 64, "message": "fixture"}
        details = {"git_commit": "d" * 40, "git_parent": "a" * 40, "git_tree": "e" * 40,
                   "git_plan_sha256": "c" * 64, "git_object_verified": True, "git_ref_updated": False}
        with patch.object(git_repo, "selected_commit_available", return_value=False), \
             patch.object(git_repo, "create_selected_commit") as create:
            self.assertFalse(self.runner.call_tool("git_create_commit", args).ok)
            create.assert_not_called()
        with patch.object(git_repo, "selected_commit_available", return_value=True), \
             patch.object(git_repo, "create_selected_commit", return_value=details) as create, \
             patch.object(git_repo, "verify_selected_commit", return_value=details) as verify:
            first = self.runner.call_tool("git_create_commit", args)
            self.assertTrue(first.ok, first.output)
            self.assertEqual(self.runner._operation_session.summary()["confirmed"], 1)
            self.reopen()
            second = self.runner.call_tool("git_create_commit", args)
            self.assertTrue(second.ok, second.output)
            self.assertIn(details["git_commit"], second.output)
            self.assertTrue(second.details["operation_postcondition_verified"])
            create.assert_called_once()
            verify.assert_called_once()
            verify.side_effect = git_repo.GitError("stale")
            self.assertFalse(self.runner.call_tool("git_create_commit", args).ok)
            create.assert_called_once()

    def test_github_publication_requires_task_evidence_and_never_replays_uncertain_write(self):
        from blackchpok_ide import git_repo
        args = {"branch": "refs/heads/main", "expected_head": "a" * 40,
                "files": [{"path": "a.py", "sha256": "b" * 64}],
                "plan_sha256": "c" * 64, "message": "fixture", "commit": "d" * 40}
        with patch.object(git_repo, "github_publish_available", return_value=True), \
             patch.object(git_repo, "publish_selected_candidate",
                          side_effect=git_repo.GitError("lost response")) as publish:
            self.assertFalse(self.runner.call_tool("github_publish_candidate", args).ok)
            publish.assert_not_called()
            with patch.object(self.runner, "_publication_evidence_matches", return_value=True):
                result = self.runner.call_tool("github_publish_candidate", args)
                self.assertFalse(result.ok)
                self.assertEqual(result.details["operation_blocked"], "unresolved_operation")
                self.reopen()
                with patch.object(self.runner, "_publication_evidence_matches", return_value=True):
                    self.assertFalse(self.runner.call_tool("github_publish_candidate", args).ok)
                publish.assert_called_once()

    def test_publication_preimages_require_contiguous_owned_mutations_and_fresh_tests(self):
        from blackchpok_ide.project_results import FileArtifact
        before, middle, after = "a" * 64, "b" * 64, "c" * 64
        path = "a.py"
        args = {"files": [{"path": path, "sha256": after}]}
        self.runner._project_artifacts = {path: FileArtifact(
            path, "present", after, 10, "changed", "passed", "current", "present", middle)}
        def change(first, last):
            return SimpleNamespace(name="edit_file", arguments={"path": path, "revision": first},
                ok=True, code="ok", details={"file_path": path, "changed_path": path,
                    "change_verified": True, "changed": True, "before_state": "present",
                    "after_state": "present", "before_sha256": first, "after_sha256": last})
        test = SimpleNamespace(name="isolated_python_tests", arguments={}, ok=True, code="ok",
            details={"isolated": True, "snapshot_current": True, "exit_code": 0,
                     "test_file": "test_a.py", "snapshot_sha256": {path: after, "test_a.py": "d" * 64}})
        self.runner._observations = [change(before, middle), change(middle, after), test]
        self.assertEqual(self.runner._publication_base_revisions(args), {path: before})
        self.assertTrue(self.runner._publication_evidence_matches(args))
        self.runner._observations = [change(before, middle), change("f" * 64, after), test]
        self.assertIsNone(self.runner._publication_base_revisions(args))
        self.assertFalse(self.runner._publication_evidence_matches(args))
        self.runner._observations = [change(before, middle), test, change(middle, after)]
        self.assertFalse(self.runner._publication_evidence_matches(args))

    def test_direct_registry_cannot_bypass_git_write_journal(self):
        from blackchpok_ide import git_repo
        with patch.object(git_repo, "create_selected_commit") as create, \
             patch.object(git_repo, "publish_selected_candidate") as publish:
            for name in ("git_create_commit", "github_publish_candidate"):
                result = self.runner.registry.call(name, {})
                self.assertFalse(result.ok)
                self.assertEqual(result.code, "permission_denied")
            create.assert_not_called()
            publish.assert_not_called()

    def test_unattended_full_alias_cannot_write_outside_workspace(self):
        self.runner._operation_context = replace(self.context, unattended=True)
        self.runner.permission_mode = "unrestricted"
        result = self.runner.call_tool("write_file", {
            "path": "../outside.txt", "content": "denied"})
        self.assertEqual(result.code, "permission_denied")
        self.assertFalse((self.root.parent / "outside.txt").exists())
        self.assertEqual(self.runner._operation_session.summary()["confirmed"], 0)

    def test_newer_file_is_not_overwritten_by_recorded_action(self):
        args = {"path": "notes.txt", "content": "first"}
        self.assertTrue(self.runner.call_tool("write_file", args).ok)
        (self.root / "notes.txt").write_text("newer user change")
        self.reopen()
        result = self.runner.call_tool("write_file", args)
        self.assertEqual(result.details["operation_blocked"], "stale_evidence")
        self.assertEqual((self.root / "notes.txt").read_text(), "newer user change")

    def test_failed_receipt_save_keeps_actual_file_effect_visible(self):
        with patch.object(self.runner._operation_session, "finish",
                          side_effect=OperationBlocked("storage_unavailable")):
            result = self.runner.call_tool("write_file", {"path": "notes.txt", "content": "written"})
        self.assertFalse(result.ok)
        self.assertEqual((self.root / "notes.txt").read_text(), "written")
        self.assertEqual(result.details["changed_path"], "notes.txt")
        self.assertNotIn("not_executed", result.details)
        self.assertTrue(result.details["operation_outcome_unconfirmed"])

    def test_command_preflight_refusal_allows_a_corrected_next_action(self):
        result = self.runner.call_tool("run_command", {"command": ""})
        self.assertFalse(result.ok)
        self.assertTrue(result.details["not_executed"])
        self.assertEqual(self.runner._operation_session.summary()["uncertain"], 0)
        self.assertTrue(self.runner.call_tool("write_file", {
            "path": "notes.txt", "content": "corrected action"}).ok)

    @patch("blackchpok_ide.endpoint_security.scan_findings", return_value=())
    def test_exact_command_confirmation_is_once_and_does_not_leak(self, scanner):
        self.runner.agent_settings.confirm_commands = True
        self.runner.registry.confirm_commands = True
        guard = self.runner.registry.command_guard = Mock(return_value=True)
        result = self.runner.call_tool("run_command", {"command": "echo approved"})
        self.assertTrue(result.ok, result.output)
        guard.assert_called_once_with("echo approved")
        guard.return_value = False
        # Tool JSON has no access to the trusted per-call keyword capability.
        result = self.runner.registry.call("run_command", {
            "command": "echo approved", "approved_command": "echo approved", "confirm": True})
        self.assertFalse(result.ok)
        self.assertEqual(guard.call_count, 2)
        scanner.assert_called_once_with("echo approved")

    def test_endpoint_failure_denies_even_human_approved_command(self):
        self.runner.agent_settings.confirm_commands = True
        self.runner.registry.confirm_commands = True
        guard = self.runner.registry.command_guard = Mock(return_value=True)
        with patch("blackchpok_ide.endpoint_security.scan_findings", return_value=("amsi-unavailable",)), \
                patch("blackchpok_ide.agent_tools.subprocess.Popen") as spawn:
            result = self.runner.call_tool("run_command", {"command": "echo approved"})
            self.assertFalse(result.ok)
            self.assertEqual(result.code, "permission_denied")
            self.assertTrue(result.details["not_executed"])
            spawn.assert_not_called()
        guard.assert_called_once_with("echo approved")
        self.assertEqual(self.runner._operation_session.summary()["uncertain"], 0)
        self.assertTrue(self.runner.call_tool("write_file", {"path": "notes.txt", "content": "safe action"}).ok)

    def test_cancel_during_confirmation_never_claims_or_executes(self):
        self.runner.agent_settings.confirm_commands = True
        def confirm(_):
            self.runner._cancel.set()
            return True
        self.runner.registry.command_guard = confirm
        result = self.runner.call_tool("run_command", {"command": "echo cancelled"})
        self.assertEqual(result.code, "cancelled")
        self.assertEqual(self.runner._operation_session.summary()["confirmed"], 0)
        self.assertEqual(self.runner._operation_session.summary()["pending"], 0)

    def test_failed_queue_acknowledgement_latches_before_dispatch(self):
        self.runner.on_operation_update = Mock(return_value=False)
        result = self.runner.call_tool("write_file", {"path": "notes.txt", "content": "denied"})
        self.assertFalse(result.ok)
        self.assertFalse((self.root / "notes.txt").exists())
        self.assertEqual(self.runner._operation_session.summary()["pending"], 1)
        self.runner.on_operation_update.return_value = True
        result = self.runner.call_tool("write_file", {"path": "other.txt", "content": "still denied"})
        self.assertEqual(result.details["operation_blocked"], "storage_unavailable")
        self.assertEqual(self.runner._publish_operation_summary()["status"], "unavailable")
        self.assertFalse((self.root / "other.txt").exists())


if __name__ == "__main__":
    unittest.main()
