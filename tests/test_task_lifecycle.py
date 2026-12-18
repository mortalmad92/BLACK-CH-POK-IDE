# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: pass 42 append-only queue and pause persistence regression fixtures.
# Remaining: pre-existing lifecycle tests and physical dispatch acceptance.
"""State/evidence tests independent of providers and GUI."""
import unittest
from types import SimpleNamespace

from blackchpok_ide.task_lifecycle import Phase, Status, TurnLifecycle, collect


def obs(name="read_file", ok=True, code="ok", duplicate=False, **details):
    return SimpleNamespace(name=name, ok=ok, code=code, duplicate=duplicate,
                           arguments={"path": "main.py"}, details=details)


class LifecycleTests(unittest.TestCase):
    def test_state_transitions_and_terminal_idempotence(self):
        turn = TurnLifecycle()
        turn.model_request()
        turn.advance(Phase.EXECUTING)
        turn.advance(Phase.VALIDATING)
        turn.model_request()
        outcome = turn.finish([obs()], returned=True, needs_tools=True)
        self.assertEqual(outcome.status, Status.RESULT_READY)
        self.assertEqual(outcome.model_steps, 2)
        self.assertIs(turn.finish([], returned=False), outcome)
        with self.assertRaises(ValueError):
            turn.model_request()

    def test_chat_is_not_work(self):
        result = TurnLifecycle().finish([], returned=True, has_answer=True)
        self.assertEqual(result.status, Status.REPLIED)
        self.assertTrue(result.ok)
        self.assertEqual(result.evidence.successful, 0)

    def test_missing_evidence_and_discovery(self):
        for rows in ([], [obs("find_tools")], [obs("load_tools")]):
            result = TurnLifecycle().finish(rows, returned=True, needs_tools=True,
                                            has_answer=True)
            self.assertEqual(result.status, Status.PARTIAL)
            self.assertFalse(result.ok)

    def test_cancel_overrides_success(self):
        result = TurnLifecycle().finish([obs()], returned=True, cancelled=True)
        self.assertEqual(result.status, Status.CANCELLED)
        self.assertFalse(result.ok)
        self.assertEqual(result.evidence.successful, 1)

    def test_permission_denied(self):
        result = TurnLifecycle().finish([obs(ok=False, code="permission_denied")],
                                        returned=True, has_answer=True)
        self.assertEqual(result.status, Status.BLOCKED)

    def test_partial_after_failure(self):
        result = TurnLifecycle().finish([obs(), obs("write_file", ok=False)],
                                        returned=True, has_answer=True)
        self.assertEqual(result.status, Status.PARTIAL)
        self.assertEqual(result.evidence.unresolved, 1)

    def test_exact_retry_closes_failed_call(self):
        evidence = collect([obs(ok=False), obs(), obs(duplicate=True)])
        self.assertEqual(evidence.successful, 1)
        self.assertEqual(evidence.unresolved, 0)

    def test_actual_paths_and_no_fake_completion(self):
        result = TurnLifecycle().finish([obs("write_file", changed_path="main.py")],
                                        returned=True, error=True)
        self.assertEqual(result.status, Status.PARTIAL)
        self.assertEqual(result.as_dict()["changed_paths"], ["main.py"])

    def test_offline_and_clarification_are_not_completion(self):
        self.assertEqual(TurnLifecycle().finish([], returned=True, degraded=True).status,
                         Status.DEGRADED)
        self.assertEqual(TurnLifecycle().finish([], returned=True, needs_input=True).status,
                         Status.NEEDS_INPUT)

    def test_empty_return_is_failed(self):
        self.assertEqual(TurnLifecycle().finish([], returned=True).status, Status.FAILED)


    def test_required_effects_not_satisfied_by_reading(self):
        from blackchpok_ide.task_lifecycle import Requirement

        result = TurnLifecycle().finish([obs()], returned=True, requirements={
            Requirement.FILE_CHANGE, Requirement.COMMAND_SUCCESS})
        self.assertEqual(result.status, Status.PARTIAL)
        self.assertEqual(set(result.missing_requirements),
                         {"file_change", "command_success"})

    def test_required_effects_present(self):
        from blackchpok_ide.task_lifecycle import Requirement

        result = TurnLifecycle().finish([
            obs("write_file", changed_path="main.py", after_sha256="revision-a"),
            obs("read_file", read_path="main.py", read_sha256="revision-a"),
            obs("run_command", exit_code=0),
        ], returned=True, requirements=set(Requirement) - {Requirement.ISOLATED_TEST_SUCCESS})
        self.assertEqual(result.status, Status.RESULT_READY)
        self.assertEqual(result.missing_requirements, ())

    def test_readback_must_follow_latest_revision_and_cover_every_changed_file(self):
        from blackchpok_ide.task_lifecycle import Requirement, missing_evidence
        req = {Requirement.FILE_READBACK}
        read = obs("read_file", read_path="main.py", read_sha256="a")
        write = obs("write_file", changed_path="main.py", after_sha256="a")
        self.assertEqual(missing_evidence(collect([read, write]), req), ("file_readback",))
        self.assertFalse(missing_evidence(collect([write, read]), req))
        stale = obs("read_file", read_path="main.py", read_sha256="a", duplicate=True)
        self.assertTrue(missing_evidence(collect([write, stale]), req))
        self.assertTrue(missing_evidence(collect([write, read,
            obs("edit_file", changed_path="main.py", after_sha256="b")]), req))
        self.assertTrue(missing_evidence(collect([write, read,
            obs("write_file", changed_path="other.py", after_sha256="c")]), req))
        wrapped = obs("run_tool", effective_tool="read_file", read_path="main.py", read_sha256="a")
        self.assertFalse(missing_evidence(collect([write, wrapped]), req))

    def test_readback_accepts_mixed_write_and_observed_deletion(self):
        from blackchpok_ide.task_lifecycle import Requirement
        rows = [
            obs("write_file", changed_path="new.py", after_sha256="new-revision"),
            obs("delete_file", changed_path="old.py", change_verified=True, changed=True,
                before_state="present", after_state="missing"),
            obs("read_file", read_path="new.py", read_sha256="new-revision"),
        ]
        result = TurnLifecycle().finish(rows, returned=True, requirements={
            Requirement.FILE_CHANGE, Requirement.FILE_READBACK})
        self.assertEqual(result.status, Status.RESULT_READY)
        self.assertEqual(result.evidence.readback_paths, ("new.py",))
        self.assertEqual(result.as_dict()["deleted_paths"], ["old.py"])

    def test_readback_does_not_trust_an_unverified_deletion(self):
        from blackchpok_ide.task_lifecycle import Requirement, missing_evidence
        prefix = [obs("write_file", changed_path="old.py", after_sha256="old-revision")]
        for details in ({}, {"after_state": "missing"},
                        {"change_verified": False, "changed": True,
                         "before_state": "present", "after_state": "missing"},
                        {"change_verified": True, "changed": False,
                         "before_state": "present", "after_state": "missing"},
                        {"change_verified": True, "changed": True,
                         "before_state": "unavailable", "after_state": "missing"}):
            with self.subTest(details=details):
                deletion = obs("delete_file", changed_path="old.py", **details)
                self.assertEqual(missing_evidence(collect([*prefix, deletion]),
                    {Requirement.FILE_READBACK}), ("file_readback",))

    def test_recreated_or_unknown_file_invalidates_deletion_and_prior_readback(self):
        from blackchpok_ide.task_lifecycle import Requirement, missing_evidence
        from blackchpok_ide.file_evidence import FileState, describe_change
        read = obs("read_file", read_path="main.py", read_sha256="a")
        prefix = [
            obs("write_file", changed_path="main.py", after_sha256="a"), read,
            obs("delete_file", changed_path="main.py", change_verified=True, changed=True,
                before_state="present", after_state="missing"),
        ]
        # Recreating identical bytes still requires a read after this mutation.
        rewrite = obs("write_file", changed_path="main.py", after_state="present",
                      after_sha256="a")
        unknown_change = describe_change(FileState("main.py", "missing"),
                                         FileState("main.py", "unavailable"))
        self.assertNotIn("changed_path", unknown_change)
        for latest in (rewrite, obs("write_file", changed_path="main.py",
                                    after_state="unavailable"),
                       obs("write_file", **unknown_change)):
            with self.subTest(latest=latest.details):
                rows = [*prefix, latest]
                evidence = collect(rows)
                self.assertEqual(evidence.deleted_paths, ())
                self.assertEqual(evidence.readback_paths, ())
                self.assertEqual(missing_evidence(evidence,
                    {Requirement.FILE_READBACK}), ("file_readback",))
        self.assertFalse(missing_evidence(collect([*prefix, rewrite, read]),
                                         {Requirement.FILE_READBACK}))
        stale = obs("read_file", read_path="main.py", read_sha256="a", duplicate=True)
        self.assertTrue(missing_evidence(collect([*prefix, rewrite, stale]),
                                        {Requirement.FILE_READBACK}))

    def test_command_evidence_must_follow_last_observed_change(self):
        from blackchpok_ide.task_lifecycle import Requirement, missing_evidence
        req = {Requirement.FILE_CHANGE, Requirement.COMMAND_SUCCESS}
        command = obs("run_command", exit_code=0)
        write = obs("write_file", changed_path="main.py")
        second = obs("edit_file", changed_path="other.py")
        for rows in ([command, write], [write, command, second],
                     [write, command, obs("edit_file", ok=False, changed_path="main.py")],
                     [write, obs("run_command", exit_code=0, duplicate=True)]):
            with self.subTest(rows=rows):
                self.assertIn("command_success", missing_evidence(collect(rows), req))
        evidence = collect([command, write, command, second, command])
        self.assertEqual(evidence.successful_commands, 3)
        self.assertEqual(evidence.commands_after_change, 1)
        self.assertFalse(missing_evidence(evidence, req))
        self.assertFalse(missing_evidence(collect([command]), {Requirement.COMMAND_SUCCESS}))

    def test_command_evidence_rejects_unrelated_tools_and_failed_calls(self):
        from blackchpok_ide.task_lifecycle import Requirement, missing_evidence
        req = {Requirement.COMMAND_SUCCESS}
        for item in (obs("read_file", exit_code=0), obs("run_command", exit_code=False),
                     obs("run_command", exit_code=0, ok=False),
                     obs("run_command", exit_code="0")):
            self.assertTrue(missing_evidence(collect([item]), req))
        wrapped = obs("run_tool", effective_tool="terminal_run", exit_code=0)
        self.assertFalse(missing_evidence(collect([wrapped]), req))

    def test_isolated_test_evidence_requires_fresh_complete_snapshot(self):
        from blackchpok_ide.task_lifecycle import Requirement, missing_evidence
        req = {Requirement.FILE_CHANGE, Requirement.ISOLATED_TEST_SUCCESS}
        digest = "a" * 64
        write = obs("write_file", changed_path="main.py", after_sha256=digest)
        details = {"isolated": True, "snapshot_current": True, "exit_code": 0,
                   "test_file": "test_main.py",
                   "snapshot_sha256": {"main.py": digest, "test_main.py": "b" * 64}}
        passed = obs("isolated_python_tests", **details)
        self.assertFalse(missing_evidence(collect([write, passed]), req))
        self.assertTrue(missing_evidence(collect([passed, write]), req))
        self.assertTrue(missing_evidence(collect([write, passed,
            obs("edit_file", changed_path="main.py", after_sha256="c" * 64)]), req))
        self.assertTrue(missing_evidence(collect([write, passed,
            obs("edit_file", changed_path="other.py", after_sha256="d" * 64)]), req))
        self.assertTrue(missing_evidence(collect([write, passed]),
                                         {Requirement.COMMAND_SUCCESS}))
        for invalid in (dict(details, snapshot_current=False), dict(details, exit_code=False),
                        dict(details, snapshot_sha256={"test_main.py": "b" * 64}),
                        dict(details, snapshot_sha256={"main.py": "bad", "test_main.py": "b" * 64})):
            self.assertTrue(missing_evidence(collect([write, obs("isolated_python_tests", **invalid)]), req))
        self.assertTrue(missing_evidence(collect([write, obs("read_file", **details)]), req))
        wrapped = obs("run_tool", effective_tool="isolated_python_tests", **details)
        self.assertFalse(missing_evidence(collect([write, wrapped]), req))

    def test_combined_contract_rejects_early_command_at_terminal_outcome(self):
        from blackchpok_ide.task_lifecycle import Requirement
        result = TurnLifecycle().finish([
            obs("run_command", exit_code=0),
            obs("edit_file", changed_path="main.py"),
        ], returned=True, requirements={Requirement.FILE_CHANGE, Requirement.COMMAND_SUCCESS})
        self.assertEqual(result.status, Status.PARTIAL)
        self.assertEqual(result.missing_requirements, ("command_success",))
        self.assertEqual(result.as_dict()["commands_after_change"], 0)

    def test_failed_write_with_effect_is_partial(self):
        result = TurnLifecycle().finish([
            obs("write_file", ok=False, changed_path="main.py"),
        ], returned=False)
        self.assertEqual(result.status, Status.PARTIAL)
        self.assertEqual(result.evidence.changed_paths, ("main.py",))


class QueueRecoveryTests(unittest.TestCase):
    def test_recovered_step_checks_all_outputs_but_not_a_later_reference(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide.queue_engine import QueueTask
        from blackchpok_ide.task_executor import TaskValidator
        with TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "index.html").write_text("synthetic", encoding="utf-8")
            validator = TaskValidator(lambda: root)
            task = QueueTask(text="Create index.html. The HTML should link app.js.")
            self.assertTrue(validator.validate(task, "Already exists").ok)
            task.text = "Create index.html and app.js."
            self.assertFalse(validator.validate(task, "Done", changed=["index.html"]).ok)

    def test_required_output_uses_exact_workspace_path_in_both_validators(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide.main_window import BlackChpokIDE
        from blackchpok_ide.queue_engine import QueueTask
        from blackchpok_ide.task_executor import TaskValidator

        with TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "app.js").touch()
            task = QueueTask(text="Create assets/app.js")
            window = SimpleNamespace(settings=SimpleNamespace(workspace=folder),
                                     task_queue={task.id: task},
                                     _file_exists_anywhere=BlackChpokIDE._file_exists_anywhere)
            validator = TaskValidator(lambda: root)
            for expected in (False, True):
                self.assertEqual(validator.validate(task, "Done").ok, expected)
                self.assertEqual(BlackChpokIDE._verify_task_result(
                    window, "Done", task_id=task.id)[0], expected)
                if not expected:
                    (root / "assets").mkdir()
                    (root / "assets" / "app.js").touch()

    def test_restart_preserves_interrupted_task_and_blocks_dependents(self):
        from tempfile import TemporaryDirectory
        from pathlib import Path
        from blackchpok_ide import queue_engine as q, task_executor, task_planner
        from blackchpok_ide.live_studio_state import local_snapshot
        with TemporaryDirectory() as folder:
            path = Path(folder) / "queue.json"
            queue = q.TaskQueue(path)
            first = queue.add("Create main.py", chat_id="one")
            second = queue.add("Verify", chat_id="one")
            second.depends_on = [first.id]
            queue.mark_running(first.id)
            first.files_changed = ["main.py"]
            queue.save()
            recovered = q.TaskQueue(path)
            task = recovered.get(first.id)
            self.assertEqual(task.status, q.PAUSED)
            self.assertTrue(task.recovery_required)
            self.assertEqual(task.attempts, 1)
            self.assertEqual(task.files_changed, ["main.py"])
            self.assertIsNone(recovered.next_pending(chat_id="one"))
            self.assertEqual(local_snapshot(recovered, "one").nodes[0].state, "interrupted")
            executor = task_executor.QueueExecutor(recovered)
            self.assertIsNone(executor.start(task))
            self.assertTrue(recovered.retry(task.id))
            self.assertIn("Do not blindly repeat", task_planner.step_prompt(task))
            self.assertEqual(recovered.next_pending(chat_id="one").id, task.id)
            recovered.mark_running(task.id)
            recovered.mark_done(task.id)
            self.assertFalse(task.recovery_required)
            self.assertEqual(recovered.next_pending(chat_id="one").id, second.id)

    def test_resume_in_one_chat_preserves_other_interrupted_tasks(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import queue_engine as q, task_executor

        with TemporaryDirectory() as folder:
            queue = q.TaskQueue(Path(folder) / "queue.json")
            tasks = [queue.add("Inspect output", chat_id=chat) for chat in ("one", "two")]
            for task in tasks:
                task.recovery_required = True
                queue.mark_paused(task.id)
            executor = task_executor.QueueExecutor(queue, chat_id_provider=lambda: "one")
            self.assertTrue(executor.resume())
            self.assertEqual(tasks[0].status, q.PENDING)
            self.assertEqual(tasks[1].status, q.PAUSED)
            self.assertIsNone(q.TaskQueue(queue.path).next_pending(chat_id="two"))

    def test_inconclusive_recovery_keeps_dependents_for_manual_retry(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import queue_engine as q, task_executor

        with TemporaryDirectory() as folder:
            queue = q.TaskQueue(Path(folder) / "queue.json")
            task = queue.add("Create missing.js")
            dependent = queue.add("Check result", depends_on=[task.id])
            task.recovery_required = True
            executor = task_executor.QueueExecutor(queue, on_run_step=lambda *_: True)
            executor.start(task)
            executor.finish(True, "Done")
            restored = q.TaskQueue(queue.path)
            self.assertEqual(restored.get(task.id).status, q.FAILED)
            self.assertTrue(restored.get(task.id).recovery_required)
            self.assertEqual(restored.get(dependent.id).status, q.PENDING)
            self.assertIsNone(restored.next_pending())

    def test_retry_attempt_is_persisted_before_agent_dispatch(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import queue_engine as q, task_executor

        with TemporaryDirectory() as folder:
            root = Path(folder)
            queue = q.TaskQueue(root / "queue.json")
            task = queue.add("Create missing.js")
            attempts = []

            def dispatch(task, prompt):
                # Read a crash snapshot before any agent events are delivered.
                snapshot = root / "snapshot.json"
                snapshot.write_bytes(queue.path.read_bytes())
                restored = q.TaskQueue(snapshot).get(task.id)
                attempts.append((restored.attempts, restored.recovery_required))
                return True

            executor = task_executor.QueueExecutor(
                queue, on_run_step=dispatch, validator=task_executor.TaskValidator(lambda: root))
            executor.start(task)
            executor.finish(True, "Done")
            self.assertEqual(attempts, [(1, True), (2, True)])

    def test_dispatch_exception_after_side_effect_preserves_dependency(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import queue_engine as q, task_executor

        with TemporaryDirectory() as folder:
            root = Path(folder)
            queue = q.TaskQueue(root / "queue.json")
            task = queue.add("Record operation")
            dependent = queue.add("Verify operation", depends_on=[task.id])
            receipt = root / "operations.txt"

            def dispatch(task, prompt):
                with receipt.open("a", encoding="utf-8") as stream:
                    stream.write("executed\n")
                raise RuntimeError("Lost callback after write")

            executor = task_executor.QueueExecutor(queue, on_run_step=dispatch)
            self.assertIsNone(executor.start(task))
            restored = q.TaskQueue(queue.path)
            self.assertTrue(restored.get(task.id).recovery_required)
            self.assertEqual(restored.get(task.id).status, q.PAUSED)
            self.assertEqual(restored.get(dependent.id).status, q.PENDING)
            self.assertIsNone(executor.next_task())
            self.assertEqual(receipt.read_text(encoding="utf-8"), "executed\n")

    def test_manual_stop_requires_recovery_before_resume(self):
        from tempfile import TemporaryDirectory
        from pathlib import Path
        from blackchpok_ide import queue_engine as q, task_executor, task_planner

        with TemporaryDirectory() as folder:
            root = Path(folder)
            queue = q.TaskQueue(root / "queue.json")
            task = queue.add("Record operation", chat_id="one")
            dependent = queue.add("Verify operation", chat_id="one", depends_on=[task.id])
            receipt = root / "operations.txt"
            def dispatch(task, prompt):
                receipt.write_text("synthetic effect", encoding="utf-8")
                return True

            executor = task_executor.QueueExecutor(queue, on_run_step=dispatch,
                                                   chat_id_provider=lambda: "one")
            self.assertIsNotNone(executor.start(task))
            self.assertTrue(executor.stop())
            restored = q.TaskQueue(queue.path)
            paused = restored.get(task.id)
            self.assertEqual(paused.status, q.PAUSED)
            self.assertTrue(paused.recovery_required)
            self.assertEqual(paused.attempts, 1)
            self.assertIsNone(restored.next_pending(chat_id="one"))
            resumed = task_executor.QueueExecutor(restored, chat_id_provider=lambda: "one")
            self.assertTrue(resumed.resume())
            self.assertIn("Do not blindly repeat", task_planner.step_prompt(paused))
            self.assertEqual(restored.next_pending(chat_id="one").id, task.id)
            self.assertFalse(restored.is_ready(restored.get(dependent.id)))
            self.assertEqual(receipt.read_text(encoding="utf-8"), "synthetic effect")

    def test_cancelled_active_task_requires_recovery_on_explicit_retry(self):
        from tempfile import TemporaryDirectory
        from pathlib import Path
        from blackchpok_ide import queue_engine as q, task_planner

        with TemporaryDirectory() as folder:
            queue = q.TaskQueue(Path(folder) / "queue.json")
            task = queue.add("Record operation")
            untouched = queue.add("Not started")
            self.assertTrue(queue.cancel(untouched.id))
            self.assertFalse(untouched.recovery_required)
            queue.mark_running(task.id)
            self.assertTrue(queue.cancel(task.id))
            restored = q.TaskQueue(queue.path)
            cancelled = restored.get(task.id)
            self.assertEqual(cancelled.status, q.CANCELLED)
            self.assertTrue(cancelled.recovery_required)
            self.assertIsNone(restored.next_pending())
            self.assertTrue(restored.retry(cancelled.id))
            self.assertIn("Do not blindly repeat", task_planner.step_prompt(cancelled))
            self.assertEqual(restored.next_pending().id, cancelled.id)

    def test_uncertain_stale_step_pauses_but_confirmed_nonstart_requeues(self):
        from tempfile import TemporaryDirectory
        from pathlib import Path
        from blackchpok_ide import queue_engine as q
        with TemporaryDirectory() as folder:
            queue = q.TaskQueue(Path(folder) / "queue.json")
            task = queue.add("Work")
            queue.mark_running(task.id)
            queue.requeue_running(confirmed_unstarted=True)
            self.assertEqual(task.status, q.PENDING)
            self.assertFalse(task.recovery_required)
            queue.mark_running(task.id)
            queue.requeue_running()
            self.assertEqual(task.status, q.PAUSED)
            self.assertTrue(task.recovery_required)
            self.assertIsNone(queue.next_pending())


class QueueOperationContextTests(unittest.TestCase):
    def setUp(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import queue_engine

        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.workspace = self.root / "project"
        self.workspace.mkdir()
        self.queue = queue_engine.TaskQueue(self.root / "profile" / "queue.json")
        self.task = self.queue.add("Inspect project", chat_id="one")

    def prepare(self):
        return self.queue.prepare_operation_context(
            self.task.id, self.workspace, chat_id="one")

    def test_binding_is_durable_before_dispatch_and_reused_after_restart(self):
        import json
        from blackchpok_ide import queue_engine as q

        self.queue.mark_running(self.task.id)
        first = self.prepare()
        persisted = json.loads(self.queue.path.read_text(encoding="utf-8"))["tasks"][0]
        self.assertEqual(persisted["operation_scope"], first.scope)
        self.assertEqual(persisted["operation_dispatch_id"], first.dispatch_id)
        self.assertEqual(persisted["operation_workspace"], str(self.workspace))
        self.assertTrue(first.create)
        self.assertFalse(first.recovering)
        self.assertFalse((first.profile / "task-operations-v1").exists())

        self.queue = q.TaskQueue(self.queue.path)
        self.task = self.queue.get(self.task.id)
        self.assertEqual(self.task.status, q.PAUSED)
        self.assertTrue(self.queue.retry(self.task.id))
        self.queue.mark_running(self.task.id)
        second = self.prepare()
        self.assertEqual(second.scope, first.scope)
        self.assertNotEqual(second.dispatch_id, first.dispatch_id)
        self.assertFalse(second.create)
        self.assertTrue(second.recovering)
        self.assertFalse(self.queue.record_operation_summary(
            first, {"status": "available", "confirmed": 99}))
        self.assertTrue(self.queue.record_operation_summary(
            second, {"status": "available", "confirmed": 1}))
        self.assertEqual(self.task.operation_summary["confirmed"], 1)

    def test_foreign_chat_and_workspace_cannot_rekey_existing_receipts(self):
        first = self.prepare()
        other = self.root / "other"
        other.mkdir()
        for workspace, chat_id in ((other, "one"), (self.workspace, "two")):
            with self.subTest(workspace=workspace, chat=chat_id):
                with self.assertRaises(ValueError):
                    self.queue.prepare_operation_context(
                        self.task.id, workspace, chat_id=chat_id)
                self.assertEqual(self.task.operation_scope, first.scope)
                self.assertEqual(self.task.operation_dispatch_id, first.dispatch_id)

    def test_autonomous_recovery_requires_actual_empty_journal(self):
        from blackchpok_ide import queue_engine as q
        from blackchpok_ide.task_operations import TaskOperationSession
        self.queue.mark_running(self.task.id)
        context = self.prepare()
        with TaskOperationSession(context):
            pass
        restored = q.TaskQueue(self.queue.path)
        self.assertFalse(restored.admit_empty_journal_recovery(
            chat_id="foreign", workspace=self.workspace))
        self.assertTrue(restored.admit_empty_journal_recovery(
            chat_id="one", workspace=self.workspace))
        self.assertEqual(restored.next_recovery(chat_id="one").id, self.task.id)
        self.assertEqual(restored.get(self.task.id).attempts, 1)
        restored.mark_running(self.task.id)
        context = restored.prepare_operation_context(self.task.id, self.workspace, chat_id="one")
        with TaskOperationSession(context) as journal:
            journal.begin("write_file", {"path": "a.txt", "content": "fixture"})
        again = q.TaskQueue(restored.path)
        self.assertFalse(again.admit_empty_journal_recovery(
            chat_id="one", workspace=self.workspace))
        self.assertEqual(again.get(self.task.id).status, q.PAUSED)

    def test_stale_worker_recovery_requires_empty_journal_and_not_user_pause(self):
        from blackchpok_ide import queue_engine as q
        from blackchpok_ide.task_operations import TaskOperationSession
        self.queue.mark_running(self.task.id)
        context = self.prepare()
        with TaskOperationSession(context):
            pass
        self.queue.requeue_running()
        self.assertEqual(self.task.status, q.PAUSED)
        self.assertTrue(self.queue.admit_empty_journal_recovery(
            chat_id="one", workspace=self.workspace))
        self.queue.mark_running(self.task.id)
        self.queue.mark_paused(self.task.id)
        self.assertFalse(self.queue.admit_empty_journal_recovery(
            chat_id="one", workspace=self.workspace))

    def test_stale_worker_with_claimed_effect_stays_paused(self):
        from blackchpok_ide import queue_engine as q
        from blackchpok_ide.task_operations import TaskOperationSession
        self.queue.mark_running(self.task.id)
        context = self.prepare()
        with TaskOperationSession(context) as journal:
            journal.begin("write_file", {"path": "a.txt", "content": "fixture"})
        self.queue.requeue_running()
        self.assertFalse(self.queue.admit_empty_journal_recovery(
            chat_id="one", workspace=self.workspace))
        self.assertEqual(self.task.status, q.PAUSED)
        self.assertTrue(self.task.recovery_required)

    def test_unattended_capabilities_are_explicit_and_local(self):
        from blackchpok_ide import permissions
        self.assertTrue({"read_file", "edit_file", "python_check", "git_branches"}
                        <= permissions.UNATTENDED_TOOLS)
        self.assertFalse({"run_command", "terminal_run", "delete_file", "git_publish",
                          "self_repair", "read_skill", "computer_action", "fetch_url"}
                         & permissions.UNATTENDED_TOOLS)

    def test_missing_journal_for_legacy_interruption_cannot_create_empty_history(self):
        self.task.recovery_required = True
        with self.assertRaises(RuntimeError):
            self.prepare()
        self.assertEqual(self.task.operation_scope, "")
        self.assertFalse((self.queue.path.parent / "task-operations-v1").exists())

    def test_explicit_nonstart_can_release_new_scope_but_live_summary_cannot(self):
        from blackchpok_ide import queue_engine as q

        first = self.prepare()
        self.queue.release_unstarted_operation(first)
        self.assertEqual(q.TaskQueue(self.queue.path).get(self.task.id).operation_scope, "")
        second = self.prepare()
        self.assertTrue(second.create)
        self.assertNotEqual(first.scope, second.scope)
        self.queue.record_operation_summary(second, {"status": "available"})
        with self.assertRaises(ValueError):
            self.queue.release_unstarted_operation(second)
        self.assertEqual(self.task.operation_scope, second.scope)

    def test_failed_persistence_preserves_original_identity(self):
        from unittest.mock import patch

        first = self.prepare()
        with patch("blackchpok_ide.config.write_json_atomic", side_effect=OSError("disk unavailable")):
            with self.assertRaises(OSError):
                self.prepare()
        self.assertEqual(self.task.operation_scope, first.scope)
        self.assertEqual(self.task.operation_dispatch_id, first.dispatch_id)

    def test_summary_is_bounded_and_never_persists_tool_arguments(self):
        import json

        context = self.prepare()
        self.queue.record_operation_summary(context, {
            "status": "available", "confirmed": 2, "pending": 1,
            "arguments": {"path": "private-fixture.py"}, "text": "private-fixture"})
        self.assertEqual(self.task.operation_summary,
                         dict(status="available", confirmed=2, pending=1, uncertain=0))
        persisted = json.loads(self.queue.path.read_text(encoding="utf-8"))["tasks"][0]
        self.assertEqual(persisted["operation_summary"], self.task.operation_summary)
        self.queue.record_operation_summary(context, {"status": "available", "uncertain": 4097})
        self.assertEqual(self.task.operation_summary,
                         dict(status="unavailable", confirmed=0, pending=0, uncertain=0))
        self.assertTrue(self.task.recovery_required)



class AutonomousDispatchTests(unittest.TestCase):
    def test_scope_requires_exact_owner_and_existing_workspace(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide.autonomous import AutonomousEngine
        from blackchpok_ide.queue_engine import TaskQueue
        with TemporaryDirectory() as folder:
            root = Path(folder)
            other = root / "other"
            other.mkdir()
            engine = AutonomousEngine(queue=TaskQueue(root / "queue.json"))
            engine.project = root
            engine.chat_id = "owner"
            self.assertTrue(engine.matches_scope("owner", root))
            self.assertFalse(engine.matches_scope("another", root))
            self.assertFalse(engine.matches_scope("owner", other))
            self.assertFalse(engine.matches_scope("", root))
            engine.chat_id = ""
            self.assertFalse(engine.matches_scope("", root))

    def test_idle_backoff_never_delays_ready_task_or_stop(self):
        from unittest.mock import patch
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import autonomous as a
        from blackchpok_ide.queue_engine import TaskQueue
        with TemporaryDirectory() as folder:
            engine = a.AutonomousEngine(queue=TaskQueue(Path(folder) / "queue.json"))
            engine.state = a.STATE_RUNNING
            with patch.object(a.time, "monotonic", return_value=100):
                self.assertEqual(engine.tick(busy=False, has_pending=False), "seed")
                engine.scan_finished(0)
                self.assertEqual(engine.tick(busy=False, has_pending=False), "wait")
                self.assertEqual(engine.tick(busy=False, has_pending=True), "run")
            with patch.object(a.time, "monotonic", return_value=161):
                self.assertEqual(engine.tick(busy=False, has_pending=False), "seed")
                engine.scan_finished(1)
                self.assertEqual(engine.tick(busy=False, has_pending=False), "seed")
                engine.request_stop()
                self.assertEqual(engine.tick(busy=False, has_pending=False), "stop_finish")

    def test_stop_only_cancels_own_pending_agent_ideas(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import autonomous as a, queue_engine as q
        with TemporaryDirectory() as folder:
            queue = q.TaskQueue(Path(folder) / "queue.json")
            engine = a.AutonomousEngine(queue=queue)
            engine.chat_id = "owner"
            engine.state = a.STATE_RUNNING
            own = queue.add("own idea", chat_id="owner", origin=q.ORIGIN_AGENT)
            other = queue.add("other idea", chat_id="other", origin=q.ORIGIN_AGENT)
            user = queue.add("user task", chat_id="owner", origin=q.ORIGIN_USER)
            engine.confirm_stop()
            self.assertEqual(own.status, q.CANCELLED)
            self.assertEqual(other.status, q.PENDING)
            self.assertEqual(user.status, q.PENDING)

    def test_owned_dispatch_waits_for_busy_workers_or_recovery(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import Mock
        from blackchpok_ide import autonomous as a, queue_engine as q
        from blackchpok_ide.main_window import BlackChpokIDE
        with TemporaryDirectory() as folder:
            root = Path(folder)
            queue = q.TaskQueue(root / "queue.json")
            engine = a.AutonomousEngine(queue=queue)
            engine.chat_id, engine.project, engine.state = "owner", root, a.STATE_RUNNING
            task = queue.add("work", chat_id="owner")
            lookup = Mock(return_value=task)
            win = SimpleNamespace(autonomous_engine=engine,
                                  settings=SimpleNamespace(workspace=root),
                                  _active_chat_id=lambda: "owner",
                                  _chat_folder_ready=lambda: True,
                                  agent=SimpleNamespace(busy=True),
                                  executor=SimpleNamespace(busy=False),
                                  _agent_working=lambda: False,
                                  task_queue=SimpleNamespace(next_pending=lookup),
                                  autonomous_panel=Mock(), run_next_task=Mock())
            BlackChpokIDE._autonomous_run_next(win)
            lookup.assert_not_called()
            win.agent.busy = False
            task.recovery_required = True
            BlackChpokIDE._autonomous_run_next(win)
            lookup.assert_not_called()
            task.recovery_required = False
            BlackChpokIDE._autonomous_run_next(win)
            lookup.assert_called_once_with(chat_id="owner")
            win.run_next_task.assert_called_once_with(task)

    def test_user_task_requires_explicit_owner_even_when_engine_is_off(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import autonomous as a, queue_engine as q
        with TemporaryDirectory() as folder:
            root = Path(folder)
            queue = q.TaskQueue(root / "queue.json")
            engine = a.AutonomousEngine(queue=queue)
            engine.chat_id = "old"
            self.assertFalse(engine.add_user_task("unbound")[0])
            self.assertTrue(engine.add_user_task("current", chat_id="new")[0])
            self.assertEqual([task.chat_id for task in queue.tasks], ["new"])
            engine.state = a.STATE_RUNNING
            self.assertFalse(engine.add_user_task("foreign", chat_id="new")[0])
            self.assertEqual(len(queue.tasks), 1)

    def test_recovery_candidate_requires_explicit_retry_and_exact_owner(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import autonomous as a, queue_engine as q
        with TemporaryDirectory() as folder:
            root = Path(folder)
            queue = q.TaskQueue(root / "queue.json")
            engine = a.AutonomousEngine(queue=queue)
            engine.chat_id, engine.project, engine.state = "owner", root, a.STATE_RUNNING
            task = queue.add("recover", chat_id="owner")
            queue.prepare_operation_context(task.id, root, chat_id="owner")
            queue.mark_running(task.id)
            self.assertTrue(queue.mark_paused(task.id))
            queue.add("ordinary work", chat_id="owner")
            self.assertIsNone(queue.next_recovery(chat_id="owner"))
            self.assertEqual(engine.tick(busy=False, has_pending=True), "recovery")
            self.assertTrue(queue.retry(task.id))
            self.assertIsNone(queue.next_recovery(chat_id="foreign"))
            self.assertIs(queue.next_recovery(chat_id="owner"), task)
            self.assertEqual(engine.tick(busy=False, has_pending=False, has_recovery=True), "run")
            self.assertTrue(engine.confirm_stop())
            restored = q.TaskQueue(queue.path)
            self.assertEqual(restored.get(task.id).status, q.PAUSED)
            self.assertTrue(restored.get(task.id).recovery_required)
            self.assertIsNone(restored.next_recovery(chat_id="owner"))

    def test_autonomous_stop_reports_external_queue_conflict(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import autonomous as a, queue_engine as q
        with TemporaryDirectory() as folder:
            root = Path(folder)
            queue = q.TaskQueue(root / "queue.json")
            engine = a.AutonomousEngine(queue=queue)
            engine.chat_id, engine.project, engine.state = "owner", root, a.STATE_RUNNING
            queue.add("work", chat_id="owner")
            external = '{"tasks":[],"paused":false}'
            queue.path.write_text(external, encoding="utf-8")
            self.assertFalse(engine.confirm_stop())
            self.assertTrue(queue.storage_fault)
            self.assertTrue(queue.paused)
            self.assertEqual(engine.state, a.STATE_OFF)
            self.assertEqual(queue.path.read_text(encoding="utf-8"), external)

    def test_dispatch_never_queries_foreign_chat(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import Mock
        from blackchpok_ide import autonomous as a, queue_engine as q
        from blackchpok_ide.main_window import BlackChpokIDE
        with TemporaryDirectory() as folder:
            root = Path(folder)
            engine = a.AutonomousEngine(queue=q.TaskQueue(root / "queue.json"))
            engine.chat_id = "owner"
            engine.project = root
            engine.state = a.STATE_RUNNING
            lookup = Mock()
            run = Mock()
            win = SimpleNamespace(autonomous_engine=engine,
                                  settings=SimpleNamespace(workspace=root),
                                  _active_chat_id=lambda: "another",
                                  _chat_folder_ready=lambda: True,
                                  task_queue=SimpleNamespace(next_pending=lookup),
                                  run_next_task=run)
            BlackChpokIDE._autonomous_run_next(win)
            lookup.assert_not_called()
            run.assert_not_called()


class AutonomousSeedSafetyTests(unittest.TestCase):
    def test_scope_or_stop_change_during_scan_cannot_seed_tasks(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import autonomous as a, queue_engine as q
        with TemporaryDirectory() as folder:
            root = Path(folder)
            queue = q.TaskQueue(root / "queue.json")
            engine = a.AutonomousEngine(queue=queue)
            engine.project, engine.chat_id, engine.state = root, "owner", a.STATE_RUNNING
            def scan(*args, **kwargs):
                engine.request_stop()
                return [a.Candidate(title="fix", instruction="fix", path="a.py")]
            engine.scan = scan
            self.assertEqual(engine.seed(), 0)
            self.assertFalse(queue.tasks)

    def test_empty_scan_is_idle_without_remote_requests(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from blackchpok_ide import autonomous as a, queue_engine as q
        with TemporaryDirectory() as folder:
            root = Path(folder)
            engine = a.AutonomousEngine(queue=q.TaskQueue(root / "queue.json"),
                                        scan=lambda *args, **kwargs: [])
            engine.project = root
            engine.chat_id = "owner"
            engine.state = a.STATE_RUNNING
            with patch("urllib.request.urlopen") as remote:
                self.assertEqual(engine.seed(), 0)
                remote.assert_not_called()

    def test_seed_requires_owner_and_does_not_repeat_completed_idea_after_restart(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import autonomous as a, queue_engine as q
        with TemporaryDirectory() as folder:
            root = Path(folder)
            candidate = a.Candidate(title="fix", instruction="fix", path="a.py")
            queue = q.TaskQueue(root / "queue.json")
            engine = a.AutonomousEngine(queue=queue, scan=lambda *args, **kwargs: [candidate])
            engine.project = root
            engine.state = a.STATE_RUNNING
            self.assertEqual(engine.seed(), 0)
            engine.chat_id = "owner"
            self.assertEqual(engine.seed(), 1)
            task = queue.next_pending(chat_id="owner")
            self.assertIsNotNone(queue.mark_running(task.id))
            self.assertTrue(queue.mark_done(task.id, "verified"))
            restarted = a.AutonomousEngine(queue=q.TaskQueue(root / "queue.json"),
                                           scan=lambda *args, **kwargs: [candidate])
            restarted.project = root
            restarted.state = a.STATE_RUNNING
            restarted.chat_id = "owner"
            self.assertEqual(restarted.seed(), 0)
            restarted.chat_id = "other"
            self.assertEqual(restarted.seed(), 1)

    def test_marker_verification_fails_closed_and_checks_exact_marker(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide.autonomous import goal_problem
        with TemporaryDirectory() as folder:
            root = Path(folder)
            key = "marker|a.py|TODO"
            self.assertTrue(goal_problem(root, idea_key=key, path="a.py"))
            (root / "a.py").write_text("# FIXME unrelated\n", encoding="utf-8")
            self.assertEqual(goal_problem(root, idea_key=key, path="a.py"), "")
            (root / "a.py").write_text("# TODO still here\n", encoding="utf-8")
            self.assertTrue(goal_problem(root, idea_key=key, path="a.py"))
            self.assertTrue(goal_problem(root, idea_key="marker|../a.py|TODO", path="../a.py"))

    def test_scan_ignores_dependency_dirs_and_symlink_targets(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide.autonomous import analyse_project
        with TemporaryDirectory() as folder:
            root = Path(folder) / "project"
            root.mkdir()
            (root / "node_modules").mkdir()
            (root / "node_modules" / "ignored.py").write_text("# TODO ignore", encoding="utf-8")
            (root / "real.py").write_text("# TODO real", encoding="utf-8")
            outside = Path(folder) / "outside.py"
            outside.write_text("# TODO outside", encoding="utf-8")
            try:
                (root / "link.py").symlink_to(outside)
            except OSError:
                pass
            ideas = analyse_project(root)
            self.assertEqual([item.path for item in ideas], ["real.py"])


class ToolPresentationTests(unittest.TestCase):
    def test_structured_tool_result_is_summary_not_raw_json(self):
        from blackchpok_ide.response_engine import tool_display_preview, answer_from_observations
        from blackchpok_ide.tool_orchestrator import Observation
        raw = '{"symbol":"BTCUSDT","price":"123.45","api_key":"private"}'
        summary = tool_display_preview(raw)
        self.assertIn("BTCUSDT", summary)
        self.assertIn("123.45", summary)
        self.assertNotIn("private", summary)
        self.assertNotIn("{", summary)
        draft = answer_from_observations([Observation(name="fetch_url", ok=True, output=raw)])
        self.assertIn("123.45", draft.text)
        self.assertNotIn(raw, draft.text)

    def test_internal_and_partial_envelopes_not_rendered(self):
        from blackchpok_ide.response_engine import tool_display_preview, clean_for_chat
        for raw in ('{"name":"read_file","arguments":{"path":"secret"}}',
                    '{"symbol":"BTCUSDT","price":',
                    '```json\n{"tool_calls":[{"id":"abc"}]}\n```'):
            summary = tool_display_preview(raw)
            self.assertNotIn("{", summary)
            self.assertNotIn("secret", summary)
            self.assertNotIn("tool_calls", summary)
        # Legitimate JSON provided as an assistant answer is not a tool preview.
        self.assertEqual(clean_for_chat('{"symbol":"BTCUSDT","price":"123.45"}'),
                         '{"symbol":"BTCUSDT","price":"123.45"}')

    def test_incomplete_plan_never_marked_successful(self):
        from unittest.mock import Mock
        from blackchpok_ide.main_window import BlackChpokIDE
        from blackchpok_ide import queue_engine as q
        for status, recovery, storage_fault, expected in (
            (q.DONE, False, False, True),
            (q.FAILED, False, False, False),
            (q.CANCELLED, False, False, False),
            (q.DONE, True, False, False),
            (q.DONE, False, True, False),
        ):
            task = SimpleNamespace(status=status, recovery_required=recovery)
            win = SimpleNamespace(_active_chat_id=lambda: "owner", executor=Mock(),
                                  chat=Mock(), task_center=Mock(), set_status=Mock(),
                                  task_queue=SimpleNamespace(plan_tasks=lambda **kw: [task],
                                     storage_fault=storage_fault, progress=lambda **kw: {"errors": 0}))
            BlackChpokIDE._finish_plan(win)
            win.chat.finish_stages.assert_called_once_with(ok=expected)

if __name__ == "__main__":
    unittest.main()


class ExternalQueueReconciliationTests(unittest.TestCase):
    def test_external_append_preserves_original_rows(self):
        import json
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import queue_engine as q
        with TemporaryDirectory() as folder:
            path=Path(folder)/"queue.json"
            queue=q.TaskQueue(path)
            first=queue.add("Inspect first",chat_id="one")
            data=json.loads(path.read_text(encoding="utf-8"))
            new=q.QueueTask(text="Inspect second",chat_id="one")
            data["tasks"].append(new.to_dict())
            path.write_text(json.dumps(data),encoding="utf-8")
            self.assertEqual(queue._hot_sync_disk(),1)
            self.assertFalse(queue.storage_fault)
            self.assertEqual([task.id for task in queue.tasks],[first.id,new.id])

    def test_external_mutation_or_pause_change_blocks_reconciliation(self):
        import json
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import queue_engine as q
        for change in ("task","pause","order"):
            with self.subTest(change=change), TemporaryDirectory() as folder:
                path=Path(folder)/"queue.json"
                queue=q.TaskQueue(path)
                first=queue.add("Inspect first",chat_id="one")
                queue.add("Inspect second",chat_id="one")
                data=json.loads(path.read_text(encoding="utf-8"))
                if change=="task":
                    data["tasks"][0]["chat_id"]="different"
                elif change=="pause":
                    data["paused"]=True
                else:
                    data["tasks"].reverse()
                changed=json.dumps(data)
                path.write_text(changed,encoding="utf-8")
                self.assertIsNone(queue.next_pending(chat_id="one"))
                self.assertTrue(queue.storage_fault)
                self.assertEqual(first.chat_id,"one")
                self.assertEqual(path.read_text(encoding="utf-8"),changed)

    def test_stop_does_not_claim_durable_pause_after_external_change(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import queue_engine as q, task_executor
        with TemporaryDirectory() as folder:
            path=Path(folder)/"queue.json"
            queue=q.TaskQueue(path)
            task=queue.add("Inspect output")
            queue.mark_running(task.id)
            executor=task_executor.QueueExecutor(queue)
            executor.current_id=task.id
            path.write_text('{"tasks":[],"paused":false}',encoding="utf-8")
            self.assertFalse(executor.stop())
            self.assertTrue(queue.storage_fault)
            self.assertTrue(task.recovery_required)
            self.assertEqual(path.read_text(encoding="utf-8"),'{"tasks":[],"paused":false}')


class PlannerDependencyNormalizationTests(unittest.TestCase):
    def test_cycle_is_not_hidden_by_identical_step_deduplication(self):
        from blackchpok_ide.task_planner import PlanStep, _finalise
        steps=[PlanStep("Inspect output",depends_on=[2]),
               PlanStep("Inspect output",depends_on=[1])]
        self.assertEqual(_finalise(steps),[])

    def test_identical_step_after_another_step_is_preserved(self):
        from blackchpok_ide.task_planner import PlanStep, _finalise
        steps=[PlanStep("Check output"),PlanStep("Change output",depends_on=[1]),
               PlanStep("Check output",depends_on=[2])]
        result=_finalise(steps)
        self.assertEqual(len(result),3)
        self.assertEqual([step.depends_on for step in result],[[],[1],[2]])

    def test_path_spelling_is_not_collapsed(self):
        from blackchpok_ide.task_planner import PlanStep, _finalise
        for names in (("app.py","App.py"),("a-b.py","ab.py")):
            steps=[PlanStep("Edit "+name) for name in names]
            self.assertEqual(len(_finalise(steps)),2)

    def test_strict_order_rejects_invalid_single_step_dependency(self):
        from blackchpok_ide.task_planner import PlanStep, order_by_dependencies
        for dep in (True,0,1,2):
            with self.assertRaises(ValueError):
                order_by_dependencies([PlanStep("Inspect",depends_on=[dep])],strict=True)


class PermissionBoundaryTests(unittest.TestCase):
    def test_invalid_mode_never_grants_write(self):
        from blackchpok_ide import permissions as p
        for mode in (None,17,"","unknown","ful"):
            self.assertEqual(p.normalise_mode(mode),p.READ_ONLY)
            self.assertFalse(p.check_tool("write_file",{"path":"app.py"},mode=mode))

    def test_invalid_write_path_denied_even_with_full_access(self):
        from blackchpok_ide import permissions as p
        for path in (None,42,""," ","bad\x00path"):
            self.assertFalse(p.check_tool("write_file",{"path":path},mode=p.FULL))

    def test_workspace_tool_visibility_matches_mcp_mutation_gate(self):
        from blackchpok_ide import permissions as p
        names=["read_file","mcp__router__save_rule","mcp__service__deploy","mcp__service__search"]
        self.assertEqual(p.allowed_tools(p.WORKSPACE,names),["read_file","mcp__service__search"])
        self.assertFalse(p.check_tool(names[1],{},mode=p.WORKSPACE))


class MalformedQueueRecoveryTests(unittest.TestCase):
    def test_malformed_unicode_and_overflow_in_unknown_fields_block_startup_dispatch(self):
        import json
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import queue_engine as q
        for fragment in ('"\\ud800"','1e999','-1e999','{"\\udfff":1}'):
            with self.subTest(fragment=fragment), TemporaryDirectory() as folder:
                path=Path(folder)/"queue.json"
                row=json.dumps(q.QueueTask(text="Inspect").to_dict())
                raw='{"tasks":['+row[:-1]+',"unknown":'+fragment+'}],"paused":false}'
                path.write_text(raw,encoding="utf-8")
                queue=q.TaskQueue(path)
                self.assertTrue(queue.storage_fault)
                self.assertTrue(queue.paused)
                self.assertIsNone(queue.next_pending())
                self.assertFalse(queue.save())
                self.assertEqual(path.read_text(encoding="utf-8"),raw)

    def test_external_append_with_malformed_unicode_retains_original_memory(self):
        import json
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import queue_engine as q
        with TemporaryDirectory() as folder:
            path=Path(folder)/"queue.json"
            queue=q.TaskQueue(path)
            first=queue.add("Inspect",chat_id="one")
            data=json.loads(path.read_text(encoding="utf-8"))
            new=q.QueueTask(text="External",chat_id="one").to_dict()
            new["unknown"]="\ud800"
            data["tasks"].append(new)
            raw=json.dumps(data)
            path.write_text(raw,encoding="utf-8")
            self.assertEqual(queue._hot_sync_disk(),0)
            self.assertTrue(queue.storage_fault)
            self.assertEqual(queue.tasks,[first])
            self.assertEqual(path.read_text(encoding="utf-8"),raw)

    def test_valid_supplementary_unicode_survives_queue_roundtrip(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import queue_engine as q
        with TemporaryDirectory() as folder:
            path=Path(folder)/"queue.json"
            queue=q.TaskQueue(path)
            task=queue.add("Перевірка \U0001f680")
            loaded=q.TaskQueue(path)
            self.assertFalse(loaded.storage_fault)
            self.assertEqual(loaded.get(task.id).text,task.text)


class QueueDurableTransitionTests(unittest.TestCase):
    def test_pending_and_cancelled_tasks_cannot_be_completed_by_late_callback(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import queue_engine as q
        with TemporaryDirectory() as folder:
            queue = q.TaskQueue(Path(folder) / "queue.json")
            task = queue.add("Inspect")
            self.assertFalse(queue.mark_done(task.id))
            queue.mark_running(task.id)
            self.assertTrue(queue.cancel(task.id))
            self.assertFalse(queue.mark_done(task.id))
            self.assertFalse(queue.mark_failed(task.id, "late"))
            self.assertEqual(q.TaskQueue(queue.path).get(task.id).status, q.CANCELLED)

    def test_dispatch_requires_strict_persistence(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from blackchpok_ide import queue_engine as q
        with TemporaryDirectory() as folder:
            queue = q.TaskQueue(Path(folder) / "queue.json")
            task = queue.add("Inspect")
            with patch.object(queue, "save", side_effect=OSError("fixture")) as save:
                self.assertIsNone(queue.mark_running(task.id))
                save.assert_called_once_with(strict=True)
            self.assertTrue(queue.storage_fault)
            self.assertTrue(task.recovery_required)
            self.assertEqual(task.status, q.PAUSED)
            self.assertEqual(queue.running_id, "")

    def test_failed_retry_does_not_report_success(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from blackchpok_ide import queue_engine as q
        with TemporaryDirectory() as folder:
            queue = q.TaskQueue(Path(folder) / "queue.json")
            task = queue.add("Inspect")
            queue.cancel(task.id)
            with patch.object(queue, "save", return_value=False):
                self.assertFalse(queue.retry(task.id))

    def test_corrupted_task_fields_block_recovery_without_overwriting(self):
        import json
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import queue_engine as q
        with TemporaryDirectory() as folder:
            path = Path(folder) / "queue.json"
            raw = json.dumps({"tasks": [{"id": "fixture", "text": "Inspect",
                                         "current_step": {"invalid": True}}], "paused": False})
            path.write_text(raw, encoding="utf-8")
            queue = q.TaskQueue(path)
            self.assertTrue(queue.storage_fault)
            self.assertTrue(queue.paused)
            self.assertIsNone(queue.add("New work"))
            self.assertEqual(path.read_text(encoding="utf-8"), raw)
