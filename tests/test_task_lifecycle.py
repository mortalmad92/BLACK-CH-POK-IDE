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
            obs("write_file", changed_path="main.py"),
            obs("run_command", exit_code=0),
        ], returned=True, requirements=set(Requirement))
        self.assertEqual(result.status, Status.RESULT_READY)
        self.assertEqual(result.missing_requirements, ())

    def test_failed_write_with_effect_is_partial(self):
        result = TurnLifecycle().finish([
            obs("write_file", ok=False, changed_path="main.py"),
        ], returned=False)
        self.assertEqual(result.status, Status.PARTIAL)
        self.assertEqual(result.evidence.changed_paths, ("main.py",))


if __name__ == "__main__":
    unittest.main()
