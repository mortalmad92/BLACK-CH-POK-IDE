"""Long chats survive context eviction and restart without copying quoted turns."""
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest

from blackchpok_ide.agent import AgentRunner, AgentSession
from blackchpok_ide.chat_store import ChatStore
from blackchpok_ide.config import AgentSettings
from blackchpok_ide.transcript_recall import TranscriptRecall


class TranscriptTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.store = ChatStore(self.root / "chats.json")
        self.addCleanup(self.store.flush)
        self.chat = self.store.create(workspace=str(self.root))
        self.query = "На якому порту працює портал Орбіта?"
        self.local = SimpleNamespace(base_url="http://127.0.0.1:8080/v1")
        self.runner = self.make_runner(self.store)

    def make_runner(self, store):
        runner = AgentRunner.__new__(AgentRunner)
        runner.workspace = self.root
        runner.agent_settings = AgentSettings()
        runner.session = AgentSession(runner.agent_settings, self.root)
        runner.state = SimpleNamespace(private=False)
        runner.transcript_recall = TranscriptRecall(store)
        runner._project_chat_id = self.chat.id
        runner._turn_user_text = self.query
        runner.session.context_limit = 8192
        runner.session.add_user(self.query)
        return runner

    def prompt(self, client=None):
        return self.runner._build_chat_request(client or self.local)

    def test_restore_early_decision_after_eviction_and_disk_restart(self):
        rows = [("user", "Портал Орбіта для тестування"),
                ("assistant", "Обрали порт 48173 для локального запуску.")]
        rows.extend(("user", "Обговорення іншого модуля " + str(i)) for i in range(1200))
        self.store.append_many(self.chat.id, rows)
        self.store.append("user", self.query)
        self.assertTrue(self.store.flush())
        reopened = ChatStore(self.store.path)
        self.runner = self.make_runner(reopened)
        session = self.runner.session
        session.messages = [dict(role=role, content=text) for role, text in rows]
        session.add_user(self.query)
        request = self.prompt()
        self.assertLess(len(session.messages), len(rows))
        self.assertNotIn("48173", repr(session.messages))
        self.assertNotIn("48173", repr(request[0]))
        self.assertIn("48173", request[-1]["content"])
        self.assertTrue(request[-1]["content"].endswith(self.query))
        self.assertEqual(session.messages[-1]["content"], self.query)
        self.assertEqual(session._recall_reserve, 0)
        self.assertNotIn("48173", repr(self.prompt(SimpleNamespace(base_url="https://example.org"))))

    def test_short_recall_is_not_rejected_by_second_pass_admission_floor(self):
        from unittest.mock import patch
        self.store.append("user", "Орбіта 48173")
        recall = self.runner.transcript_recall
        session = self.runner.session
        def counter(text):
            return max(1, (len(text) + 3) // 4)
        with patch.object(session, "_tokens_in", side_effect=counter):
            prefix = recall.find(self.chat.id, self.root, self.query,
                                 budget=819, count=counter)
            self.assertIn("48173", prefix)
            self.assertLess(counter(prefix), 96)
            self.assertIn("48173", self.prompt()[-1]["content"])
        self.assertEqual(session._recall_reserve, 0)

    def test_recall_does_not_repeat_evidence_still_visible_outside_recent_four(self):
        fact = "Портал Орбіта працює на порту 48173."
        self.store.append("user", fact)
        session = self.runner.session
        session.messages = [{"role": "user", "content": fact}]
        for i in range(6):
            session.add_assistant({"role": "assistant", "content": "Other discussion " + str(i)})
        session.add_user(self.query)
        request = self.prompt()
        self.assertEqual(repr(request).count("48173"), 1)
        self.assertEqual(request[-1]["content"], self.query)
        self.assertEqual(session._recall_reserve, 0)
        # Once the original evidence leaves the active window, recall is
        # available again; no persistent suppression or negative cache.
        session.messages = [{"role": "user", "content": self.query}]
        self.assertIn("48173", self.prompt()[-1]["content"])

    def test_local_only_private_and_independent_turn_gates(self):
        self.store.append("user", "Орбіта 48173")
        self.assertIn("48173", repr(self.prompt(SimpleNamespace(base_url="native://local"))))
        for url in ("https://127.0.0.1.example.org", "http://localhost@remote.test", "", "https://remote.test"):
            self.assertNotIn("48173", repr(self.prompt(SimpleNamespace(base_url=url))))
        for obj, key, value in ((self.runner.state, "private", True),
                                (self.runner, "_independent_turn", True),
                                (self.runner.agent_settings, "memory_participates", False),
                                (self.runner.agent_settings, "long_chat", False)):
            setattr(obj, key, value)
            self.assertNotIn("48173", repr(self.prompt()))
            setattr(obj, key, not value)

    def test_chat_workspace_clear_and_incremental_appends(self):
        self.store.append("user", "Орбіта 48173")
        self.assertIn("48173", repr(self.prompt()))
        other = self.store.create(workspace=str(self.root))
        self.store.append("user", "Орбіта 25991")
        self.assertNotIn("48173", repr(self.prompt()))
        self.runner._project_chat_id = other.id
        self.assertIn("25991", repr(self.prompt()))
        self.assertNotIn("48173", repr(self.prompt()))
        self.runner.workspace = self.root / "other"
        self.assertNotIn("25991", repr(self.prompt()))
        self.runner.workspace = self.root
        self.store.clear_messages(other.id)
        self.assertNotIn("25991", repr(self.prompt()))
        self.store.append("user", "Орбіта 16444")
        self.assertIn("16444", repr(self.prompt()))
        self.store.delete(other.id)
        self.assertNotIn("16444", repr(self.prompt()))

    def test_large_passage_and_excluded_records(self):
        self.store.append("user", "padding " * 3000 + "Орбіта 48173")
        self.store.append("tool", "Орбіта tool-dump")
        self.store.append("system", "Орбіта system-dump")
        self.store.append("assistant", "Орбіта private-dump", meta={"private": True})
        self.store.append("user", "Орбіта password=synthetic-dump")
        self.store.append("user", "Орбіта api_key=synthetic-dump")
        for window in (4096, 8192, 16384, 32768):
            self.runner.session.context_limit = window
            content = self.prompt()[-1]["content"]
            self.assertIn("48173", content)
            self.assertNotIn("-dump", content)
            self.assertLessEqual(self.runner.session._tokens_in(content), min(1024, window//10)+50)
        self.runner.session.context_limit = 0
        self.assertNotIn("48173", repr(self.prompt()))

    def test_first_turn_and_newest_correction_survive_common_terms(self):
        self.store.append("user", "Project Orbita original port 48173")
        self.store.append_many(self.chat.id, [("assistant", f"Orbita update {i}") for i in range(100)])
        self.store.append("user", "Orbita corrected port 23077")
        recall = self.runner.transcript_recall
        for question, expected in (("What was my first message?", "48173"),
                                   ("Orbita port?", "23077")):
            result = recall.find(self.chat.id, self.root, question, budget=400, count=len)
            self.assertIn(expected, result.splitlines()[1])
            self.assertLessEqual(len(result), 400)

    def test_evicted_rare_term_is_recovered_without_expanding_hot_index(self):
        from unittest.mock import patch
        self.store.append("user", "quartzvault original port 48173")
        self.store.append("assistant", "Verified local endpoint 48173")
        self.store.append_many(self.chat.id, [
            ("assistant", f"unrelatedtopic{i} otherwork{i}") for i in range(40)
        ])
        self.store.append("assistant", "quartzvault private marker", meta={"private": True})
        self.store.append("user", "quartzvault password=synthetic-dump")
        recall = self.runner.transcript_recall
        with patch("blackchpok_ide.transcript_recall.MAX_INDEX_TERMS", 8):
            result = recall.find(self.chat.id, self.root, "quartzvault",
                                 budget=400, count=len)
        self.assertIn("48173", result)
        self.assertNotIn("private marker", result)
        self.assertNotIn("synthetic-dump", result)
        self.assertLessEqual(len(recall._postings), 8)
        self.assertNotIn(hash("quartzvault"), recall._postings)
        self.assertLessEqual(len(result), 400)

    def test_cold_recall_can_find_term_beyond_per_message_index_limit(self):
        from unittest.mock import patch
        self.store.append("user", "alpha beta gamma " + "padding " * 20 + "zirconmarker 23917")
        recall = self.runner.transcript_recall
        with patch("blackchpok_ide.transcript_recall.MAX_TERMS_PER_MESSAGE", 2):
            result = recall.find(self.chat.id, self.root, "zirconmarker",
                                 budget=400, count=len)
        self.assertIn("23917", result)
        self.assertNotIn(hash("zirconmarker"), recall._postings)

    def test_cold_recall_reuses_scan_only_for_unchanged_transcript(self):
        from unittest.mock import patch
        self.store.append("user", "alpha beta zirconmarker 23917")
        recall = self.runner.transcript_recall
        with patch("blackchpok_ide.transcript_recall.MAX_TERMS_PER_MESSAGE", 2):
            with patch.object(recall, "_scan_cold", wraps=recall._scan_cold) as scan:
                def find():
                    return recall.find(self.chat.id, self.root, "zirconmarker",
                                       budget=400, count=len)
                self.assertIn("23917", find())
                self.assertIn("23917", find())
                self.assertEqual(scan.call_count, 1)
                self.store.append("user", "alpha beta zirconmarker 48173")
                self.assertIn("48173", find())
                self.assertEqual(scan.call_count, 2)
                self.store.clear_messages(self.chat.id)
                self.assertNotIn("23917", find())
                self.assertNotIn("48173", find())

    def test_chat_only_sends_recall_in_request_copy_and_never_in_system(self):
        from threading import Event
        from unittest.mock import Mock, patch
        from blackchpok_ide.llm_client import LLMClient

        self.store.append("user", "Орбіта 48173")
        client = LLMClient("http://127.0.0.1:1234/v1", model="fixture")
        runner = self.runner
        runner._cancel = Event()
        runner.lifecycle = Mock()
        runner._prepare_native_context = Mock()
        runner.refresh_budget_for_request = Mock()
        runner._announce_budget = Mock()
        runner._publish_stats = Mock()
        runner._emit = Mock()
        runner._answer_budget = Mock(return_value=80)
        response = {"choices": [{"message": {"role": "assistant", "content": "ok"}}]}
        with patch.object(client, "_request", return_value=response) as send:
            runner._chat_only(client)
        payload = send.call_args.args[1]
        self.assertIn("48173", payload["messages"][-1]["content"])
        self.assertNotIn("48173", repr(payload["messages"][:-1]))
        self.assertNotIn("48173", repr(runner.session.messages))
        self.assertEqual(runner._last_answer, "ok")
