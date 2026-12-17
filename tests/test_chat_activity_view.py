"""Deferred regression tests for the read-only chat activity projection."""
import unittest
from dataclasses import asdict
from blackchpok_ide.chat_activity_view import (activity_from_meta, activity_to_meta,
    project_activity, result_group, MAX_RECORDS, MAX_MARKS)


class ChatActivityViewTests(unittest.TestCase):
    def test_quick_agent_preferences_save_and_rollback_without_engine_restart(self):
        from types import SimpleNamespace
        from unittest.mock import Mock
        from blackchpok_ide.config import AgentSettings
        from blackchpok_ide.main_window import BlackChpokIDE
        from blackchpok_ide.chat_panel import QUICK_AGENT_FLAGS
        settings = SimpleNamespace(agent=AgentSettings(), save=Mock())
        agent = SimpleNamespace(agent_settings=settings.agent, busy=False,
                                learning=SimpleNamespace(enabled=True), _render_digest=Mock())
        window = SimpleNamespace(settings=settings, agent=agent, set_status=Mock())
        for key, _, _ in QUICK_AGENT_FLAGS:
            self.assertTrue(BlackChpokIDE._on_quick_agent_flag(window, key, False))
            self.assertFalse(getattr(settings.agent, key))
        self.assertFalse(agent.learning.enabled)
        agent._render_digest.assert_called_once()
        self.assertFalse(BlackChpokIDE._on_quick_agent_flag(window, "confirm_commands", False))
        settings.save.side_effect = OSError("fixture")
        self.assertFalse(BlackChpokIDE._on_quick_agent_flag(window, "memory_dream_web", True))
        self.assertFalse(settings.agent.memory_dream_web)


    def test_inline_activity_history_roundtrip_is_redacted(self):
        import json
        view = project_activity([{"name":"write_file","ok":True,"path":"secret.py",
                                  "arguments":"SECRET"}, {"name":"read_file","ok":None}])
        encoded = json.dumps(activity_to_meta(view))
        self.assertNotIn("secret.py", encoded)
        self.assertNotIn("SECRET", encoded)
        self.assertEqual(activity_from_meta(json.loads(encoded)), view)

    def test_inline_activity_rejects_invalid_saved_counts_and_marks(self):
        view = project_activity([{"name":"read_file","ok":True}])
        for key, value in (("version", True), ("retained", MAX_RECORDS+1),
                           ("succeeded", False), ("marks", [])):
            data = activity_to_meta(view)
            data[key] = value
            self.assertIsNone(activity_from_meta(data))
        data = activity_to_meta(view)
        data["marks"][0]["category"] = "<script>"
        self.assertIsNone(activity_from_meta(data))
        data = activity_to_meta(view)
        data["outcomes"]["checks_succeeded"] = 2
        self.assertIsNone(activity_from_meta(data))

    def test_empty(self):
        view=project_activity([])
        self.assertEqual(view.retained,0)
        self.assertEqual(view.marks,())

    def test_tool_outcomes_are_not_project_acceptance(self):
        rows=[{"name":"read_file","ok":True},
              {"name":"python_check","ok":False},
              {"name":"web_screenshot","ok":None}]
        view=project_activity(rows)
        self.assertEqual((view.succeeded,view.failed,view.pending),(1,1,1))
        self.assertEqual(tuple((m.category,m.state) for m in view.marks),
                         (("read","success"),("check","failed"),("vision","pending")))

    def test_bound_and_order(self):
        rows=[{"name":"read_file","ok":True} for _ in range(MAX_RECORDS+5)]
        rows[-1]={"name":"write_file","ok":False}
        view=project_activity(rows)
        self.assertEqual(view.retained,MAX_RECORDS)
        self.assertEqual(len(view.marks),MAX_MARKS)
        self.assertEqual(view.succeeded,MAX_RECORDS-1)
        self.assertEqual(view.marks[-1].number,MAX_RECORDS)
        self.assertEqual(view.marks[-1].category,"code")

    def test_raw_data_never_enters_projection(self):
        secret="SYNTHETIC_PRIVATE_FIXTURE"
        row={"name":secret,"ok":None,"arguments":secret,"id":secret,
             "command":secret,"result":secret,"path":secret}
        view=project_activity([row])
        self.assertEqual(view.marks[0].category,"other")
        self.assertNotIn(secret,repr(asdict(view)))
        self.assertEqual(row["path"],secret)

    def test_outcomes_deduplicate_paths_and_distinguish_tool_reports(self):
        rows=[
            {"name":"write_file","ok":True,"path":"fixture.py"},
            {"name":"edit_file","ok":True,"path":"fixture.py"},
            {"name":"edit_file","ok":False,"path":"other.py"},
            {"name":"web_screenshot","ok":True},
            {"name":"web_screenshot","ok":None},
            {"name":"get_image_dimensions","ok":True},
            {"name":"python_check","ok":True},
            {"name":"web_audit","ok":False},
            {"name":"run_command","ok":True,"command":"synthetic"},
            {"name":"run_command","ok":False},
        ]
        o=project_activity(rows).outcomes
        self.assertEqual((o.changed_files,o.captures_reported), (1,1))
        self.assertEqual((o.checks_succeeded,o.checks_failed),(1,1))
        self.assertEqual((o.commands_succeeded,o.commands_failed),(1,1))
        self.assertEqual(result_group(rows[0]),"files")
        self.assertEqual(result_group(rows[3]),"captures")
        self.assertEqual(result_group(rows[5]),"other")
        self.assertEqual(result_group(rows[6]),"checks")
        self.assertEqual(result_group(rows[8]),"commands")

    def test_outcome_summary_is_bounded_and_not_raw_data(self):
        secret="SYNTHETIC_PRIVATE_FIXTURE"
        rows=[{"name":"write_file","ok":True,"path":secret}]
        rows.extend({"name":"read_file","ok":True} for _ in range(MAX_RECORDS))
        view=project_activity(rows)
        self.assertEqual(view.outcomes.changed_files,0)
        self.assertNotIn(secret,repr(asdict(view)))

    def test_source_checks_are_separate_from_tool_success(self):
        from blackchpok_ide.agent import AgentEvent
        from blackchpok_ide.work_log import ActivityLedger
        ledger = ActivityLedger()
        for status in ("failed", "passed", "unavailable", "not_checked"):
            ledger.record(AgentEvent("tool_result", "fixture", {"name":"write_file",
                          "ok":True,"source_check":status}))
        view=project_activity(ledger.rows)
        self.assertEqual(view.succeeded,4)
        o=view.outcomes
        self.assertEqual((o.source_passed,o.source_failed,o.source_unavailable,
                          o.source_not_checked),(1,1,1,1))
        self.assertEqual(o.checks_succeeded,0)

    def test_invalid_outcome_is_not_success(self):
        with self.assertRaises(ValueError):
            project_activity([{"name":"run_command","ok":1}])
        with self.assertRaises(ValueError):
            project_activity([None])

    def test_result_preview_byte_budget_preserves_unicode(self):
        from blackchpok_ide.project_results_view import bounded_text, MAX_TEXT_BYTES

        source = "Привіт 🐈\n" * MAX_TEXT_BYTES
        shown, truncated = bounded_text(source)
        self.assertTrue(truncated)
        self.assertLessEqual(len(shown.encode("utf-8")), MAX_TEXT_BYTES)
        self.assertTrue(source.startswith(shown))
        self.assertNotIn("\ufffd", shown)
        self.assertEqual(bounded_text("код 🐈", len("код 🐈".encode("utf-8"))),
                         ("код 🐈", False))
        self.assertEqual(bounded_text("🐈", 3), ("", True))

    def test_result_preview_rejects_nontext_and_marks_large_ascii(self):
        from blackchpok_ide.project_results_view import bounded_text, MAX_TEXT_BYTES

        with self.assertRaises(TypeError):
            bounded_text(b"not decoded by the worker")
        shown, truncated = bounded_text("x" * (MAX_TEXT_BYTES + 1))
        self.assertTrue(truncated)
        self.assertEqual(len(shown), MAX_TEXT_BYTES)

    def test_task_result_action_keeps_task_identity_and_refuses_other_chat(self):
        from types import SimpleNamespace
        from unittest.mock import Mock
        from blackchpok_ide.task_center import TaskCenter

        task = SimpleNamespace(id="original", files_changed=[])
        other = SimpleNamespace(id="other", files_changed=[])
        visible = [task]
        host = SimpleNamespace(on_show_results=Mock(), on_open_file=Mock(),
                               _visible_tasks=lambda: visible, _selected=lambda: other,
                               _notify=Mock())
        TaskCenter._open_files(host, task)
        host.on_show_results.assert_called_once_with(task, "")
        TaskCenter._open_named(host, "nested/result.py", task)
        host.on_show_results.assert_called_with(task, "nested/result.py")
        self.assertEqual(host.on_show_results.call_count, 2)
        visible.clear()
        TaskCenter._open_files(host, task)
        TaskCenter._open_named(host, "nested/result.py", task)
        self.assertEqual(host.on_show_results.call_count, 2)
        self.assertEqual(host._notify.call_count, 2)
        host.on_open_file.assert_not_called()


class ChatProtocolPresentationTests(unittest.TestCase):
    def test_partial_protocol_never_visible_during_stream(self):
        from blackchpok_ide.response_engine import stream_preview
        for call in ('{"name":"unknown","arguments":{"path":"x"}}',
                     '<tool_call>{"name":"read_file","arguments":{}}</tool_call>',
                     '[TOOL_CALLS]read_file[ARGS]{"path":"x"}',
                     '<|DSML| invoke name="read_file">'):
            full = "Перевіряю. " + call
            for end in range(len("Перевіряю. ") + 1, len(full) + 1):
                self.assertEqual(stream_preview(full[:end]), "Перевіряю.")

    def test_final_removes_protocol_but_preserves_ordinary_json(self):
        from blackchpok_ide.response_engine import clean_for_chat
        for raw in ('[{"name":"read_file","arguments":{}},{"name":"unknown","arguments":{}}]',
                    '{"name":"read_file","arguments":{"path":"x"',
                    '{"protocol":"blackchpok.tool/v1","ok":true,"output":"internal"}',
                    '<tool_call>{"name":"read_file","arguments":{}}'):
            self.assertEqual(clean_for_chat("Готово.\n" + raw), "Готово.")
        for raw in ('{"arguments":["ordinary data"]}', '[{"title":"one"},{"title":"two"}]'):
            self.assertEqual(clean_for_chat(raw), raw)

    def test_empty_authoritative_answer_does_not_reuse_stream(self):
        from types import SimpleNamespace
        from blackchpok_ide.chat_panel import ChatPanel
        panel = SimpleNamespace(_stream_parts=['{"name":"unknown","arguments":{}}'],
                                _stream_reasoning=[], _stream_card=None, _stream_dirty=True)
        self.assertEqual(ChatPanel._end_stream(panel, ""), "")
        self.assertEqual(panel._stream_parts, [])



if __name__=="__main__":
    unittest.main()
