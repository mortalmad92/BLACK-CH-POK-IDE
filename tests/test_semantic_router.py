"""Semantic routing contract tests; no live model or network is required."""
import json
import unittest
from types import SimpleNamespace

from blackchpok_ide.semantic_router import (
    Intent, Restriction, blocked_action, classify, legacy_restrictions,
    parse_decision, standalone_probe, conversational,
)


def payload(**overrides):
    values = {"intent": "edit", "goal": "Update code", "restrictions": [],
              "needs_tools": True, "continuation": False, "steps": []}
    values.update(overrides)
    return json.dumps(values, ensure_ascii=False)


class FakeClient:
    def __init__(self, content, finish_reason="stop", tool_calls=None):
        self.result = SimpleNamespace(content=content, finish_reason=finish_reason,
                                      tool_calls=tool_calls or [])
        self.calls = []

    def chat(self, messages, **kwargs):
        self.calls.append((messages, kwargs))
        return self.result


class SemanticRouterTests(unittest.TestCase):
    def test_bare_probes_do_not_authorize_project_actions(self):
        for text in ("тест", "ТЕСТ!", "test", "Привіт!", "hello", "ping",
                     "Ну привіт привіт! це просто тест", "Hi! Just a test",
                     "привіт, привіт!"):
            with self.subTest(text=text):
                decision = standalone_probe(text)
                self.assertTrue(conversational(decision))
                self.assertFalse(decision.needs_tools)
                self.assertFalse(decision.requirements)

    def test_capability_questions_are_not_tool_requests(self):
        for request in ("ти вмієш шукати в інтернеті?", "що ти вмієш як агент?",
                        "Can you search the web?", "ти умеешь искать в интернете?"):
            with self.subTest(request=request):
                decision = standalone_probe(request)
                self.assertTrue(conversational(decision))
                self.assertEqual(decision.intent, Intent.EXPLAIN)
        for request in ("ти вмієш шукати в інтернеті? Знайди ціни BTC",
                        "can you search the web for Python releases?", "Знайди ціни на Binance"):
            self.assertIsNone(standalone_probe(request))

    def test_explicit_requests_and_continuations_are_not_probes(self):
        for text in ("Запусти тест", "Run tests", "test app.py", "test.py",
                     "Привіт, створи файл", "ping localhost", "продовжуй", "+",
                     "Привіт! Запусти тест", "це просто тест app.py", "hello test.py"):
            with self.subTest(text=text):
                self.assertIsNone(standalone_probe(text))
        self.assertFalse(conversational(parse_decision(payload(
            intent="converse", needs_tools=True))))
        self.assertFalse(conversational(parse_decision(payload(
            intent="explain", needs_tools=False, continuation=True))))
        self.assertFalse(conversational(parse_decision(payload(
            intent="test", needs_tools=False))))

    def test_typed_decision_and_model_plan(self):
        decision = parse_decision(payload(
            restrictions=["no_tests"], continuation=True,
            steps=["Inspect the file", "Apply the patch"]))
        self.assertEqual(decision.intent, Intent.EDIT)
        self.assertEqual(decision.restrictions, {Restriction.NO_TESTS})
        self.assertEqual(decision.steps, ("Inspect the file", "Apply the patch"))
        self.assertTrue(decision.continuation)

    def test_multilingual_input_sent_unchanged(self):
        for text in ("Виправ код, але не запускай тести",
                     "Fix code, but do not run tests",
                     "Napraw kod, ale nie uruchamiaj testów",
                     "コードを修正して、テストは実行しないで"):
            with self.subTest(text=text):
                client = FakeClient(payload(restrictions=["no_tests"]))
                decision = classify(client, text, ["Earlier requirement"], "main.rs")
                self.assertEqual(decision.restrictions, {Restriction.NO_TESTS})
                self.assertEqual(len(client.calls), 1)
                messages, options = client.calls[0]
                data = json.loads(messages[1]["content"])
                self.assertEqual(data["current_request"], text)
                self.assertEqual(data["active_path"], "main.rs")
                self.assertIsNone(options["tools"])
                self.assertLessEqual(options["max_tokens"], 384)

    def test_chat_is_not_an_edit_request(self):
        decision = parse_decision(payload(
            intent="explain", needs_tools=False, steps=[],
            goal="Explain a code example without changing files"))
        self.assertEqual(decision.intent, Intent.EXPLAIN)
        self.assertFalse(decision.needs_tools)

    def test_invalid_output_rejected(self):
        malformed = [
            payload(intent="unknown"),
            payload(restrictions=["grant_full_access"]),
            payload(needs_tools="false"),
            payload(continuation=1),
            payload(steps=[""] * 6),
            payload(extra=True),
            '{"intent":"edit","intent":"run"}',
            "plain text",
            payload()[:-1],
        ]
        for text in malformed:
            with self.subTest(text=text):
                with self.assertRaises(ValueError):
                    parse_decision(text)

    def test_reject_incomplete_or_tool_call_response(self):
        for client in (FakeClient(payload(), finish_reason="length"),
                       FakeClient(payload(), tool_calls=[{"id": "call"}])):
            with self.assertRaises(ValueError):
                classify(client, "task")

    def test_restrictions_apply_to_tool_capabilities(self):
        cases = [
            (Restriction.NO_COMMANDS, "run_command", {}, "no_commands"),
            (Restriction.NO_TESTS, "run_command", {"is_test": True}, "no_tests"),
            (Restriction.NO_READ_FILES, "read_file", {}, "no_read_files"),
            (Restriction.NO_WRITE_FILES, "write_file", {}, "no_write_files"),
            (Restriction.NO_MODIFY_EXISTING, "edit_file", {"existing": True}, "no_modify_existing"),
            (Restriction.NO_DELETE_EXISTING, "delete_file", {}, "no_delete_existing"),
            (Restriction.NO_NETWORK, "search_web", {}, "no_network"),
            (Restriction.NO_PUBLISH, "git_publish", {}, "no_publish"),
        ]
        for restriction, name, flags, expected in cases:
            with self.subTest(restriction=restriction):
                self.assertEqual(blocked_action(frozenset({restriction}), name, **flags),
                                 expected)

    def test_new_file_not_existing_file_and_opaque_tools(self):
        restrictions = frozenset({Restriction.NO_MODIFY_EXISTING})
        self.assertEqual(blocked_action(restrictions, "write_file", existing=False), "")
        self.assertEqual(blocked_action(restrictions, "read_file"), "")
        self.assertEqual(blocked_action(restrictions, "custom:tool"),
                         "restricted_capability_unknown")
        self.assertEqual(blocked_action(restrictions, "mcp__server__tool"),
                         "restricted_capability_unknown")

    def test_legacy_labels_are_exact_compatibility_ids(self):
        self.assertEqual(legacy_restrictions([
            "не запускати команди й перевірки", "no_network", "ordinary prose"]),
            {Restriction.NO_COMMANDS, Restriction.NO_NETWORK})


    def test_optional_evidence_requirements(self):
        from blackchpok_ide.task_lifecycle import Requirement

        decision = parse_decision(payload(requirements=["file_change", "command_success"]))
        self.assertEqual(decision.requirements,
                         {Requirement.FILE_CHANGE, Requirement.COMMAND_SUCCESS})
        decision = parse_decision(payload(requirements=["file_change", "file_readback"]))
        self.assertIn(Requirement.FILE_READBACK, decision.requirements)
        with self.assertRaises(ValueError):
            parse_decision(payload(requirements=["pretend_success"]))
        with self.assertRaises(ValueError):
            parse_decision(payload(requirements="file_change"))


if __name__ == "__main__":
    unittest.main()
