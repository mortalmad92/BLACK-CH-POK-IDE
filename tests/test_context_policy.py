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


class MemoryRecallTests(unittest.TestCase):
    def test_structured_payload_and_bounded_provenance(self):
        from types import SimpleNamespace as NS
        from blackchpok_ide.memory_bridge import MemoryBridge
        def piece(kind, content, **kw):
            return NS(kind="memory", text="database migration", payload={"kind": kind, "content": content}, **kw)
        report = NS(pieces=[
            piece("constraint", "Preserve backups"),
            piece("task", "Keyboard setup"),
            piece("task", "Database migration completed"),
            piece("fact", "Database migration " * 50, label="x" * 500),
        ], dropped=[], used=40)
        service = NS(project_context=lambda **kw: NS(report=report))
        snap = MemoryBridge(service).snapshot("database migration", window=8192)
        self.assertEqual(len(snap.constraints), 1)
        self.assertEqual(len(snap.episodes), 1)
        self.assertEqual(len(snap.memories), 1)
        self.assertLessEqual(len(snap.memories[0]), 220)
        self.assertNotIn("????", snap.prompt_block())

    def test_empty_governed_context_is_authoritative(self):
        from types import SimpleNamespace as NS
        from blackchpok_ide.memory_bridge import MemoryBridge
        def search(*args, **kwargs):
            self.fail("raw search bypassed budget")
        service = NS(project_context=lambda **kw: NS(report=NS(pieces=[], dropped=[], used=0)), search=search)
        self.assertTrue(MemoryBridge(service).snapshot("database migration", window=8192).empty)

    def test_failed_governed_lookup_never_bypasses_budget(self):
        from types import SimpleNamespace as NS
        from blackchpok_ide.memory_bridge import MemoryBridge
        def fail(**kwargs):
            raise RuntimeError("fixture")
        def search(*args, **kwargs):
            self.fail("unbudgeted search")
        snap = MemoryBridge(NS(project_context=fail, search=search)).snapshot(
            "database migration", window=8192)
        self.assertTrue(snap.empty)
        self.assertTrue(snap.note)

    def test_final_prompt_recount_preserves_complete_rules_and_limits(self):
        from types import SimpleNamespace as NS
        from blackchpok_ide.memory_bridge import MemoryBridge
        from blackchpok_ide.pcmm.budget import BudgetGovernor
        rule = "Preserve backups " + "until verification succeeds. " * 12
        def piece(kind, content, critical=False):
            return NS(kind="memory", text=content, critical=critical,
                      payload={"kind":kind, "content":content})
        report = NS(pieces=[piece("constraint", rule),
                            piece("fact", "Database migration " * 20, True)],
                    dropped=[], used=999, budget=520)
        service = NS(project_context=lambda **kw: NS(report=report),
                     governor=lambda: BudgetGovernor(counter=len))
        snap = MemoryBridge(service).snapshot("database migration", window=8192)
        self.assertEqual(snap.constraints, [rule])
        self.assertLessEqual(snap.tokens, 520)
        self.assertEqual(snap.tokens, len(snap.prompt_block()))
        self.assertTrue(snap.tokens_exact)
        self.assertGreater(snap.dropped, 0)

    def test_constraint_search_adapter_cannot_elevate_facts(self):
        from types import SimpleNamespace as NS
        from blackchpok_ide.memory_bridge import MemoryBridge
        def search(query, limit):
            return {"hits":[{"memory":{"kind":"fact","content":"ordinary fact"}},
                            {"memory":{"kind":"constraint","content":"Keep backups"}}]}
        self.assertEqual(MemoryBridge(NS(search=search)).constraints(), ["Keep backups"])

    def test_budget_default_is_approximate_and_zero_count_degrades(self):
        from blackchpok_ide.pcmm.budget import BudgetGovernor, ContextPiece
        for governor in (BudgetGovernor(), BudgetGovernor(counter=lambda text:0)):
            report = governor.fit([ContextPiece("nonempty")], window=4096)
            self.assertFalse(report.exact)
            self.assertGreater(report.used, 0)

    def test_budget_preserves_case_and_whitespace_distinctions(self):
        from blackchpok_ide.pcmm.budget import BudgetGovernor, ContextPiece
        pieces = [ContextPiece("Read File.py"), ContextPiece("Read file.py"),
                  ContextPiece("  Read file.py"), ContextPiece("Read file.py")]
        report = BudgetGovernor(counter=len).fit(pieces, window=4096)
        self.assertEqual(len(report.pieces), 3)
        self.assertEqual(report.used, len(report.text))

    def test_web_fact_freshness_uses_producer_label(self):
        from types import SimpleNamespace as NS
        from blackchpok_ide.pcmm.service import _is_stale_web_fact
        memory = NS(source="інтернет", tags=[], updated_at=1)
        self.assertTrue(_is_stale_web_fact(memory, now=46801))
        self.assertFalse(_is_stale_web_fact(memory, now=3601))


if __name__ == "__main__":
    unittest.main()
