"""Retention must depend on structured intent and observed task state."""
import unittest

from blackchpok_ide.context_policy import Retention, retention


class ContextPolicyTests(unittest.TestCase):
    def test_user_mode_wins(self):
        self.assertEqual(retention(mode="fresh", continuation=True), Retention.SHALLOW)
        self.assertEqual(retention(mode="full", intent="converse"), Retention.DEEP)

    def test_continuation_and_partial_work(self):
        self.assertEqual(retention(continuation=True), Retention.DEEP)
        self.assertEqual(retention(unfinished=True), Retention.DEEP)

    def test_long_turn_preserves_context(self):
        self.assertEqual(retention(steps_used=6), Retention.DEEP)

    def test_known_edit_and_unknown_intent(self):
        self.assertEqual(retention(intent="edit", semantic_known=True), Retention.MEDIUM)
        self.assertEqual(retention(), Retention.MEDIUM)
        self.assertEqual(retention(has_files=True), Retention.MEDIUM)

    def test_chat_and_research(self):
        self.assertEqual(retention(intent="converse", semantic_known=True), Retention.SHALLOW)
        self.assertEqual(retention(intent="research", semantic_known=True), Retention.SHALLOW)


if __name__ == "__main__":
    unittest.main()
