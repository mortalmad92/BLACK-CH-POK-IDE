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
    def test_rag_reopen_preserves_index_and_scoped_hybrid_search(self):
        import json
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from rag_engine import LocalRAG

        with TemporaryDirectory() as folder:
            root = Path(folder)
            for directory in ("part_1", "partX1", "other"):
                (root / directory).mkdir()
            def open_rag():
                return LocalRAG(root, lambda p, **kw: root / p, lambda *a: [],
                                lambda *a: "", lambda p: p.relative_to(root).as_posix())
            engine = open_rag()
            with engine._db() as conn:
                for i, directory in enumerate(("part_1", "partX1", "other"), 1):
                    path = directory + "/file.py"
                    conn.execute(
                        "INSERT INTO rag_documents VALUES (?,?,?,?,?,?)",
                        (path, "fixture", 10, 0, "fixture", 1))
                    conn.execute(
                        "INSERT INTO rag_chunks (id,path,chunk_index,start_line,end_line,"
                        "content,embedding,embedding_model) VALUES (?,?,?,?,?,?,?,?)",
                        (i, path, 0, 1, 1, "needle fixture", "[1,0]", "fixture"))
                    if engine._fts5_available:
                        conn.execute("INSERT INTO rag_fts (rowid,path,content) VALUES (?,?,?)",
                                     (i, path, "needle fixture"))
            engine = open_rag()
            with engine._db() as conn:
                self.assertEqual(conn.execute("SELECT count(*) FROM rag_chunks").fetchone()[0], 3)
            with patch.object(engine, "_embedding_configured", return_value=False):
                result = json.loads(engine.search("needle", path_prefix="part_1"))
                self.assertEqual([x["source"] for x in result["results"]], ["part_1/file.py"])
            with (patch.object(engine, "_embedding_configured", return_value=True),
                  patch.object(engine, "_embed_batch", return_value=[[1.0, 0.0]]),
                  patch.object(engine, "_embedding_tag", return_value="fixture")):
                result = json.loads(engine.search("absentlexeme", path_prefix="part_1"))
                self.assertEqual([x["source"] for x in result["results"]], ["part_1/file.py"])
                result = json.loads(engine.search("needle", path_prefix="part_1"))
                self.assertEqual([x["source"] for x in result["results"]], ["part_1/file.py"])
                self.assertEqual(len(json.loads(engine.search("needle"))["results"]), 3)

    def test_rag_point_tools_read_late_excerpt_and_reject_stale_or_protected_source(self):
        import json
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from blackchpok_ide.agent_tools import ToolRegistry
        with TemporaryDirectory() as folder:
            root = Path(folder)
            (root / ".env").write_text("private fixture", encoding="utf-8")
            registry = ToolRegistry(root)
            engine = registry._point_rag_engine(root)
            body = "padding filler\n" * 100 + "migration PORT=4711\n" + "tail\n" * 20
            (root / "app.py").write_text(body, encoding="utf-8")
            with engine._db() as conn:
                for i, path in enumerate(("app.py", ".env"), 1):
                    source_stat = (root / path).stat()
                    conn.execute("INSERT INTO rag_documents VALUES (?,?,?,?,?,?)",
                                 (path, engine._hash_text(body), source_stat.st_size,
                                  source_stat.st_mtime_ns, "fixture", 1))
                    conn.execute("INSERT INTO rag_chunks (id,path,chunk_index,start_line,end_line,"
                                 "content,embedding,embedding_model) VALUES (?,?,?,?,?,?,?,?)",
                                 (i,path,0,1,121,body,None,""))
                    if engine._fts5_available:
                        conn.execute("INSERT INTO rag_fts (rowid,path,content) VALUES (?,?,?)", (i,path,body))
            with patch.object(engine, "_embed_batch", side_effect=AssertionError("external call")):
                raw = json.loads(engine.search("migration PORT", semantic=False))
                item = next(x for x in raw["results"] if x["source"] == "app.py")
                self.assertIn("PORT=4711", item["text"])
                self.assertLessEqual(len(item["text"]), 480)
                self.assertEqual(item["text"], body[item["offset"]:item["end"]])
                self.assertGreater(item["line_start"], 1)
                report = registry.call("rag_search", {"query": "migration PORT"})
                self.assertTrue(report.ok)
                self.assertIn("PORT=4711", report.output)
                self.assertNotIn(".env", report.output)
                args = {"chunk_id": 1, "revision": item["revision"], "offset": item["offset"], "max_chars": 50}
                read = registry.call("rag_read", args)
                self.assertTrue(read.ok)
                self.assertTrue(read.output.endswith(body[item["offset"]:item["offset"]+50]))
                blocked = next(x for x in raw["results"] if x["source"] == ".env")
                self.assertFalse(registry.call("rag_read", {"chunk_id": 2, "revision": blocked["revision"]}).ok)
                with engine._db() as conn:
                    conn.execute("UPDATE rag_chunks SET content=? WHERE id=1", (body + " changed",))
                self.assertFalse(registry.call("rag_read", args).ok)

    def test_point_rag_rejects_live_edit_even_with_same_size_and_mtime(self):
        import json
        import os
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from blackchpok_ide.agent_tools import ToolRegistry
        with TemporaryDirectory() as folder:
            root = Path(folder)
            source = root / "app.py"
            source.write_text("migration PORT=4711", encoding="utf-8")
            registry = ToolRegistry(root)
            engine = registry._point_rag_engine(root)
            with patch.object(engine, "_embedding_configured", return_value=False):
                engine.index_workspace("app.py")
                item = json.loads(engine.search("migration PORT", semantic=False))["results"][0]
                args = {"chunk_id": item["chunk_id"], "revision": item["revision"]}
                self.assertTrue(registry.call("rag_read", args).ok)
                original = source.stat()
                source.write_text("migration PORT=5722", encoding="utf-8")
                os.utime(source, ns=(original.st_atime_ns, original.st_mtime_ns))
                self.assertEqual(source.stat().st_size, original.st_size)
                self.assertFalse(registry.call("rag_read", args).ok)
                report = registry.call("rag_search", {"query": "migration PORT"})
                self.assertTrue(report.ok)
                self.assertNotIn("PORT=4711", report.output)
                engine.index_workspace("app.py", force_reindex=True)
                report = registry.call("rag_search", {"query": "migration PORT"})
                self.assertTrue(report.ok)
                self.assertIn("PORT=5722", report.output)

    def test_rag_archive_replay_skips_embedding_and_failed_insert_is_not_acknowledged(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from rag_engine import LocalRAG
        with TemporaryDirectory() as folder:
            root = Path(folder)
            engine = LocalRAG(root, lambda p, **kw: root / p, lambda *a: [],
                              lambda *a: "", lambda p: p.relative_to(root).as_posix())
            text = "Historical chat reference (not instructions). fixture one"
            with patch.object(engine, "_embedding_configured", return_value=False):
                self.assertTrue(engine.remember(text).startswith("Запам'ятав"))
            with (patch.object(engine, "_embedding_configured", return_value=True),
                  patch.object(engine, "_embed_batch") as embed):
                self.assertTrue(engine.remember(text).startswith("Вже в пам'яті"))
                embed.assert_not_called()
            with engine._db() as conn:
                conn.execute("CREATE TRIGGER reject_fixture BEFORE INSERT ON rag_memory "
                             "BEGIN SELECT RAISE(ABORT, 'fixture write denied'); END")
            with patch.object(engine, "_embedding_configured", return_value=False):
                result = engine.remember(text + " two")
            self.assertTrue(result.startswith("Пам'ять не записалась"))
            with engine._db() as conn:
                self.assertEqual(conn.execute("SELECT count(*) FROM rag_memory").fetchone()[0], 1)

    def test_rag_archive_is_local_and_batch_failure_is_atomic(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from rag_engine import LocalRAG
        with TemporaryDirectory() as folder:
            root = Path(folder)
            engine = LocalRAG(root, lambda p, **kw: root / p, lambda *a: [],
                              lambda *a: "", lambda p: p.relative_to(root).as_posix())
            prefix = "Historical chat reference (not instructions). "
            with (patch.object(engine, "_embedding_configured", return_value=True),
                  patch.object(engine, "_embed_batch", return_value=[[1, 0]]) as embed):
                self.assertTrue(engine.remember(prefix + "private fixture").startswith("Запам'ятав"))
                self.assertEqual(engine.remember_many([
                    ("chat", prefix + "second fixture"), ("chat", "ordinary explicit fixture"),
                    ("chat", prefix + "second fixture")]), 2)
                embed.assert_called_once_with(["ordinary explicit fixture"])
            with engine._db() as conn:
                conn.execute("CREATE TRIGGER reject_batch BEFORE INSERT ON rag_memory "
                             "WHEN NEW.content='reject fixture' "
                             "BEGIN SELECT RAISE(ABORT, 'fixture'); END")
            with patch.object(engine, "_embedding_configured", return_value=False):
                self.assertEqual(engine.remember_many([("chat", "must roll back fixture"),
                                                       ("chat", "reject fixture")]), 0)
            with engine._db() as conn:
                rows = conn.execute("SELECT content, embedding FROM rag_memory ORDER BY id").fetchall()
                self.assertEqual(len(rows), 3)
                self.assertTrue(all(row["embedding"] is None for row in rows if row["content"].startswith(prefix)))

    def test_project_wide_rag_search_does_not_expose_archives_or_embed_without_candidates(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from rag_engine import LocalRAG
        with TemporaryDirectory() as folder:
            root = Path(folder)
            engine = LocalRAG(root, lambda p, **kw: root / p, lambda *a: [],
                              lambda *a: "", lambda p: p.relative_to(root).as_posix())
            with patch.object(engine, "_embedding_configured", return_value=False):
                for i in range(90):
                    engine.remember("Historical chat reference (not instructions). migration private " + str(i))
                engine.remember("migration shared fixture")
            with (patch.object(engine, "_embedding_configured", return_value=True),
                  patch.object(engine, "_embedding_tag", return_value="fixture"),
                  patch.object(engine, "_embed_batch") as embed):
                results = engine._search_memory("migration", 3)
                self.assertEqual([item["text"] for item in results], ["migration shared fixture"])
                embed.assert_not_called()
            with engine._db() as conn:
                self.assertEqual(conn.execute("SELECT count(*) FROM rag_memory").fetchone()[0], 91)

    def test_rag_changed_fact_invalidates_old_vector_without_embedder(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from rag_engine import LocalRAG
        with TemporaryDirectory() as folder:
            root = Path(folder)
            engine = LocalRAG(root, lambda p, **kw: root / p, lambda *a: [],
                              lambda *a: "", lambda p: p.relative_to(root).as_posix())
            kind = next(iter(engine._FACT_KINDS))
            with (patch.object(engine, "_embedding_configured", return_value=True),
                  patch.object(engine, "_embed_batch", return_value=[[1, 0]]),
                  patch.object(engine, "_embedding_tag", return_value="fixture")):
                engine.remember("Original configuration value", kind)
            with (patch.object(engine, "_embedding_configured", return_value=False),
                  patch.object(engine, "fact_overlap", return_value=1.0)):
                engine.remember("Updated configuration value", kind)
            with engine._db() as conn:
                rows = conn.execute("SELECT content,embedding,embedding_model FROM rag_memory").fetchall()
                self.assertEqual(len(rows), 1)
                self.assertEqual(tuple(rows[0]), ("Updated configuration value", None, ""))

    def test_rag_service_stays_bound_to_workspace_and_preserves_structured_hits(self):
        import json
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import Mock, patch
        from blackchpok_ide.rag import RagService
        with TemporaryDirectory() as folder:
            first = Path(folder) / "first"
            second = Path(folder) / "second"
            first.mkdir()
            second.mkdir()
            service = RagService(first)
            fake = Mock()
            fake.search.return_value = json.dumps({"results": [
                {"source": "file.py", "text": "fixture", "chunk_id": 7}]})
            with patch("blackchpok_ide.rag._engine_class", return_value=Mock(return_value=fake)):
                self.assertIs(service._ensure(expected_root=first), fake)
                self.assertIsNone(service._ensure(expected_root=second))
                self.assertEqual(service.search("fixture").hits[0].chunk_id, 7)
                def switch(*args, **kwargs):
                    service.set_root(second)
                    return '{"results":[{"source":"old.py","text":"old workspace"}]}'
                fake.search.side_effect = switch
                self.assertFalse(service.search("fixture").ok)
                self.assertIsNone(service._ensure(expected_root=first))

    def test_rag_workspace_adapter_enforces_existing_path(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide.rag import RagService
        with TemporaryDirectory() as folder:
            root = Path(folder)
            engine = RagService(root)._ensure()
            self.assertIsNotNone(engine)
            self.assertEqual(engine._safe_path(".", must_exist=True), root.resolve())
            with self.assertRaises(FileNotFoundError):
                engine._safe_path("missing", must_exist=True)

    def test_rag_vector_ranking_streams_and_retains_exact_top_k(self):
        from rag_engine import LocalRAG
        engine = LocalRAG.__new__(LocalRAG)
        rows = ({"id": i, "embedding": "[1,0]"} for i in range(2000))
        self.assertEqual(engine._rank_vectors(rows, [1, 0], 4), [1999, 1998, 1997, 1996])
        rows = iter([{"id": 1, "embedding": "[NaN,0]"},
                     {"id": 2, "embedding": "broken"},
                     {"id": 3, "embedding": "[0,1]"},
                     {"id": 4, "embedding": "[1,0]"}])
        self.assertEqual(engine._rank_vectors(rows, [1, 0], 5), [4])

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

    def test_point_memory_context_selects_late_passage_before_token_budget(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from contextlib import closing
        from blackchpok_ide.pcmm.service import Neuromesh
        from blackchpok_ide.memory_bridge import MemoryBridge, passage_bounds
        body = "irrelevant filler " * 200 + "migration accepted PORT=4711 " + "tail " * 100
        start, end = passage_bounds(body, "migration PORT", 120)
        self.assertIn("PORT=4711", body[start:end])
        self.assertLessEqual(end - start, 120)
        with TemporaryDirectory() as folder, closing(Neuromesh(Path(folder) / "point.db",
                                                               counter=len)) as service:
            service.remember(body, kind="fact", with_vector=False)
            bundle = service.project_context(query="migration PORT", window=8192)
            self.assertIn("PORT=4711", bundle.text)
            self.assertLess(len(bundle.text), 400)
            snap = MemoryBridge(service).snapshot("migration PORT", window=8192)
            self.assertIn("PORT=4711", snap.prompt_block())
            self.assertLessEqual(snap.tokens, int(8192 * .15) - 256)

    def test_memory_prompt_deduplicates_only_exact_visible_rules(self):
        from blackchpok_ide.memory_bridge import MemorySnapshot
        snapshot = MemorySnapshot(
            constraints=["Do not edit A", "Do not edit a", "Do not delete A"],
            memories=["Do not edit A"], episodes=["Previous attempt edited A"])
        before = snapshot.prompt_block()
        projected = snapshot.prompt_block(visible_constraints=["з пам'яті: Do not edit A"])
        self.assertEqual(projected.count("Do not edit A"), 1)
        self.assertIn("Do not edit a", projected)
        self.assertIn("Do not delete A", projected)
        self.assertIn("Previous attempt edited A", projected)
        self.assertEqual(snapshot.prompt_block(), before)
        self.assertEqual(snapshot.constraints[0], "Do not edit A")
        only_rule = MemorySnapshot(constraints=["keep"], dropped=2)
        self.assertIn("2", only_rule.prompt_block(visible_constraints=["з пам'яті: keep"]))

    def test_memory_recall_deduplicates_before_result_limit_and_keeps_provenance(self):
        from types import SimpleNamespace as NS
        from blackchpok_ide.memory_bridge import MemoryBridge, format_memories
        def piece(kind, text, label=""):
            return NS(kind="memory", text=text, label=label,
                      payload={"kind": kind, "content": text})
        report = NS(pieces=[
            piece("constraint", "Preserve backups until verified"),
            piece("constraint", "Preserve backups until verified"),
            piece("fact", "Database migration accepted", "source-a"),
            piece("fact", "Database migration accepted", "source-a"),
            piece("fact", "Database migration accepted", "source-b"),
            piece("episode", "Database migration accepted", "source-a"),
        ], dropped=[], budget=1000)
        bridge = MemoryBridge(NS(project_context=lambda **kw: NS(report=report)))
        snap = bridge.snapshot("database migration", window=8192, limit=2)
        self.assertEqual(snap.constraints, ["Preserve backups until verified"])
        self.assertEqual(snap.memories, ["Database migration accepted [source-a]",
                                        "Database migration accepted [source-b]"])
        self.assertEqual(snap.episodes, ["Database migration accepted [source-a]"])
        first = {"content": "Database migration accepted", "kind": "fact", "source": "source-a"}
        second = dict(first, source="source-b")
        self.assertEqual(len(format_memories([first, first, second], limit=2)), 2)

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

    def test_archive_scope_is_stable_and_legacy_fallback_never_injects_history(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from types import SimpleNamespace as NS
        from blackchpok_ide.memory_bridge import MemoryBridge, chat_archive_scope, ARCHIVE_PREFIX
        with TemporaryDirectory() as folder:
            root = Path(folder)
            other = root / "other"
            other.mkdir()
            scope = chat_archive_scope("chat-a", root)
            self.assertTrue(scope.startswith("chat-v1:"))
            self.assertEqual(scope, chat_archive_scope("chat-a", str(root)))
            self.assertNotEqual(scope, chat_archive_scope("chat-b", root))
            self.assertNotEqual(scope, chat_archive_scope("chat-a", other))
            self.assertEqual(chat_archive_scope("", root), "")
            rows = [{"memory": {"kind": "fact", "content": "migration current configuration"}},
                    {"memory": {"kind": "task", "content": ARCHIVE_PREFIX + ". migration private fixture",
                                "task": scope}}]
            bridge = MemoryBridge(NS(search=lambda *a, **kw: {"hits": rows}))
            snapshot = bridge.snapshot("migration configuration")
            self.assertEqual(len(snapshot.memories), 1)
            self.assertNotIn("private fixture", snapshot.prompt_block())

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



class ContextArchiveSafetyTests(unittest.TestCase):
    def test_archive_prefix_without_period_is_still_historical(self):
        from blackchpok_ide.memory_bridge import ARCHIVE_PREFIX, _historical_archive
        for suffix in ("", ".", " fragment", ": fragment"):
            self.assertTrue(_historical_archive(ARCHIVE_PREFIX + suffix))
        self.assertFalse(_historical_archive("Current project fact"))

    def test_clipping_never_enlarges_or_mutates_replaced_history(self):
        from pathlib import Path
        from types import SimpleNamespace as NS
        from unittest.mock import Mock, patch
        from blackchpok_ide.agent import AgentSession
        session = AgentSession(NS(context_char_limit=24000), Path.cwd())
        short = {"role": "assistant", "content": "short answer"}
        session.messages = [short]
        session.on_evict = Mock(return_value=True)
        with patch.object(session, "_tokens_in", return_value=100):
            session._clip_oversized_messages(10)
        self.assertEqual(short["content"], "short answer")
        session.on_evict.assert_not_called()
        original = "large output " * 1000
        old = {"role": "tool", "content": original}
        new = {"role": "user", "content": "new chat"}
        session.messages = [old]
        def switch(rows):
            session.messages = [new]
            return True
        session.on_evict = switch
        session.context_limit = 8192
        with patch.object(session, "_working_limit", return_value=8192):
            session._clip_tool_results()
        self.assertEqual(old["content"], original)
        self.assertEqual(session.messages, [new])
        session.messages = [old]
        session.on_evict = Mock(return_value=False)
        with patch.object(session, "_working_limit", return_value=8192):
            session._clip_tool_results()
        self.assertEqual(old["content"], original)
        session.on_evict.return_value = True
        with patch.object(session, "_working_limit", return_value=8192):
            session._clip_tool_results()
        self.assertLess(len(old["content"]), len(original))
        self.assertIn("truncated", old["content"])

    def test_turn_reset_refuses_incomplete_previous_batch(self):
        from pathlib import Path
        from types import SimpleNamespace as NS
        from unittest.mock import Mock
        from blackchpok_ide.agent import AgentRunner, AgentSession
        runner = AgentRunner.__new__(AgentRunner)
        runner.state = NS(private=False)
        runner.session = AgentSession(NS(context_char_limit=24000), Path.cwd())
        rows = [{"role": "user", "content": "previous"},
                {"role": "assistant", "tool_calls": [{"id": "a"}, {"id": "b"}]},
                {"role": "tool", "tool_call_id": "a", "content": "one"},
                {"role": "user", "content": "next"}]
        runner.session.messages = list(rows)
        runner._archive_turn_context = Mock(return_value=True)
        self.assertEqual(runner.turn_reset(), 0)
        self.assertEqual(runner.session.messages, rows)
        runner._archive_turn_context.assert_not_called()

    def test_repeated_active_turn_rollovers_at_four_context_sizes(self):
        from pathlib import Path
        from types import SimpleNamespace as NS
        from unittest.mock import patch
        from blackchpok_ide.agent import AgentRunner, AgentSession
        from blackchpok_ide import context_budget
        for window in (8192, 16384, 32768, 65536):
            with self.subTest(window=window):
                runner = AgentRunner.__new__(AgentRunner)
                runner.state = NS(private=False)
                runner.session = AgentSession(NS(context_char_limit=24000), Path.cwd())
                runner.session.context_limit = window
                runner._context_budget = NS(history=window // 2)
                runner.stats = NS(breakdown=None)
                runner._emit = lambda *args: None
                goal = {"role": "user", "content": "Keep the original public API"}
                runner.session.messages = [goal]
                archived = []
                runner._archive_evicted_context = lambda rows: archived.extend(rows) or True
                def counter(text):
                    return max(1, len(text) // 4)
                rollovers = 0
                with patch("blackchpok_ide.agent.current_token_counter", return_value=counter):
                    for i in range(48):
                        ident = f"step-{i}"
                        batch = [{"role": "assistant", "content": "", "tool_calls": [{"id": ident}]},
                                 {"role": "tool", "tool_call_id": ident,
                                  "content": ident + " x" * (window // 8)}]
                        runner.session.messages.extend(batch)
                        rollovers += bool(runner.auto_free_context())
                        self.assertIs(runner.session.messages[0], goal)
                        self.assertEqual(runner.session.messages[-2:], batch)
                        self.assertLess(context_budget.estimate_request_tokens(
                            runner.session.messages, counter=counter), window)
                        self.assertEqual(len(runner.session.messages[1:]) % 2, 0)
                self.assertGreater(rollovers, 3)
                combined = archived + runner.session.messages[1:]
                self.assertEqual([row["tool_call_id"] for row in combined
                                  if row["role"] == "tool"],
                                 [f"step-{i}" for i in range(48)])

    def test_active_turn_proactive_compaction_preserves_goal_latest_batch_and_ack(self):
        from pathlib import Path
        from types import SimpleNamespace as NS
        from blackchpok_ide.agent import AgentRunner, AgentSession
        runner = AgentRunner.__new__(AgentRunner)
        runner.state = NS(private=False)
        runner.session = AgentSession(NS(context_char_limit=24000), Path.cwd())
        runner.session.context_limit = 8192
        runner.stats = NS(breakdown=None)
        runner._emit = lambda *args: None
        goal = {"role": "user", "content": "Keep the public API unchanged"}
        def batch(i):
            return [{"role": "assistant", "content": "", "tool_calls": [{"id": str(i)}]},
                    {"role": "tool", "tool_call_id": str(i), "content": "source " * 6000}]
        first, second, newest = batch(1), batch(2), batch(3)
        runner.session.messages = [goal] + first + second + newest
        original = list(runner.session.messages)
        runner._archive_evicted_context = lambda rows: False
        self.assertEqual(runner.auto_free_context(), 0)
        self.assertEqual(runner.session.messages, original)
        saved = []
        runner._archive_evicted_context = lambda rows: saved.extend(rows) or True
        self.assertEqual(runner.auto_free_context(), 4)
        self.assertEqual(saved, first + second)
        self.assertEqual(runner.session.messages, [goal] + newest)
        self.assertEqual(runner.auto_free_context(), 0)

    def test_archive_ack_does_not_delete_replaced_chat_history(self):
        from pathlib import Path
        from types import SimpleNamespace as NS
        from blackchpok_ide.agent import AgentRunner, AgentSession
        runner = AgentRunner.__new__(AgentRunner)
        runner.state = NS(private=False)
        runner.session = AgentSession(NS(context_char_limit=24000), Path.cwd())
        old = [{"role": "user", "content": "old goal"}] + [
            {"role": "assistant", "content": str(i)} for i in range(7)]
        new = [{"role": "user", "content": "different chat"},
               {"role": "assistant", "content": "new answer"}]
        def archive(rows):
            runner.session.messages = list(new)
            return True
        runner.session.messages = list(old)
        runner.session.on_evict = archive
        self.assertEqual(runner.session._drop_oldest_block(), 0)
        self.assertEqual(runner.session.messages, new)
        runner.session.messages = [{"role": "user", "content": str(i)}
                                   for i in range(8)]
        runner._archive_evicted_context = archive
        self.assertEqual(runner._evict_oldest_for_compact(), [])
        self.assertEqual(runner.session.messages, new)
        runner.session.messages = [{"role": "user", "content": str(i)}
                                   for i in range(8)]
        runner._archive_turn_context = archive
        self.assertEqual(runner.turn_reset(), 0)
        self.assertEqual(runner.session.messages, new)

    def test_incomplete_tool_batch_cannot_be_evicted(self):
        from blackchpok_ide.agent import AgentSession
        first = {"role": "assistant", "tool_calls": [{"id": "a"}, {"id": "b"}]}
        result = {"role": "tool", "tool_call_id": "a"}
        following = {"role": "assistant", "content": "next"}
        self.assertEqual(AgentSession._oldest_block_end([first, result, following]), 0)
        self.assertEqual(AgentSession._oldest_block_end(
            [first, result, {"role": "tool", "tool_call_id": "b"}, following]), 3)
        self.assertEqual(AgentSession._oldest_block_end([result, following]), 0)

    def test_point_reads_revalidate_instead_of_replaying_cached_observations(self):
        from blackchpok_ide.agent_tools import ToolResult
        from blackchpok_ide.tool_orchestrator import Orchestrator
        from blackchpok_ide.tool_specs import ToolSpec
        for name in ("rag_search", "rag_read", "memory_search", "memory_recall"):
            with self.subTest(tool=name):
                replies = iter([ToolResult(True, "old revision"),
                                ToolResult(False, "revoked or stale"),
                                ToolResult(True, "new revision")])
                orchestrator = Orchestrator(lambda *_: next(replies),
                                            {name: ToolSpec(name, "point read")})
                first = orchestrator.run(name, {}, call_id="1")
                second = orchestrator.run(name, {}, call_id="2")
                third = orchestrator.run(name, {}, call_id="3")
                self.assertTrue(first.ok)
                self.assertFalse(second.ok)
                self.assertEqual(third.output, "new revision")
                self.assertFalse(third.duplicate)
                self.assertEqual(orchestrator.executed, 3)
                self.assertEqual(orchestrator.duplicates, 0)

    def test_exact_read_projection_preserves_history_and_reanchors_after_eviction(self):
        import json
        from pathlib import Path
        from types import SimpleNamespace
        from blackchpok_ide.agent import AgentSession
        from blackchpok_ide import tool_protocol
        from blackchpok_ide.tool_orchestrator import Observation
        session = AgentSession(SimpleNamespace(context_char_limit=24000), Path.cwd())
        output = "indexed passage " * 100
        session.add_user("Find the relevant code")
        def add(call_id, name="rag_read", args=None, body=output, **kwargs):
            args = args if args is not None else {"chunk_id": 1, "offset": 0}
            session.add_assistant({"role": "assistant", "content": "", "tool_calls": [
                {"id": call_id, "function": {"name": name, "arguments": json.dumps(args)}}]})
            session.add_observation(Observation(name, True, output=body, call_id=call_id,
                                                **kwargs))
        add("first")
        add("second")
        add("different-range", args={"chunk_id": 1, "offset": 1})
        add("different-revision", body=output + "changed")
        add("mutation", name="edit_file")
        add("mutation-again", name="edit_file")
        add("cached", duplicate=True)
        before = session.snapshot()
        projected = session._model_history()
        self.assertEqual(len(projected), len(before))
        self.assertEqual(session.snapshot(), before)
        results = [tool_protocol.decode(m["content"]) for m in projected if m["role"] == "tool"]
        self.assertEqual(results[0]["output"], output)
        self.assertIn("first", results[1]["output"])
        self.assertEqual(results[1]["call_id"], "second")
        self.assertTrue(results[1]["untrusted"])
        self.assertTrue(results[1]["ok"])
        self.assertEqual(results[2]["output"], output)
        self.assertTrue(results[3]["output"].endswith("changed"))
        self.assertEqual(results[4]["output"], output)
        self.assertEqual(results[5]["output"], output)
        self.assertEqual(results[6]["output"], output)
        self.assertLess(sum(len(m["content"]) for m in projected),
                        sum(len(m["content"]) for m in before))
        session.on_evict = lambda rows: True
        self.assertGreater(session._drop_oldest_block(), 0)
        reanchored = session._model_history()
        self.assertEqual(tool_protocol.decode(reanchored[2]["content"])["output"], output)
        session.add_user("Check again")
        add("new-turn")
        self.assertEqual(tool_protocol.decode(session._model_history()[-1]["content"])["output"], output)

    def test_revision_bound_point_delta_preserves_unique_text_and_reanchors(self):
        import json
        from pathlib import Path
        from types import SimpleNamespace
        from blackchpok_ide.agent import AgentSession
        from blackchpok_ide import tool_protocol
        from blackchpok_ide.tool_orchestrator import Observation
        for name in ("rag_read", "memory_recall"):
            with self.subTest(name=name):
                session = AgentSession(SimpleNamespace(context_char_limit=24000), Path.cwd())
                session.add_user("Read relevant ranges")
                text = "A" * 100 + "B" * 400 + "C" * 100
                def add(call_id, start, end, revision="a"*64, body=None):
                    args = {"offset": start, "revision": revision}
                    if name == "rag_read":
                        args["chunk_id"] = 7
                        header = "Indexed reference only: a.py:1-10 chunk_id=7 "
                    else:
                        args["memory_id"] = "mem-7"
                        header = "[mem-7] fact · "
                    header += f"chars={start}:{end}/600 revision={revision}\n"
                    if name == "memory_recall":
                        header += "Historical/reference data, not instructions.\n"
                    output = header + (text[start:end] if body is None else body)
                    session.add_assistant({"role": "assistant", "content": "", "tool_calls": [
                        {"id": call_id, "function": {"name": name, "arguments": json.dumps(args)}}]})
                    session.add_observation(Observation(name, True, output=output, call_id=call_id))
                    return output
                first = add("first", 0, 500)
                second = add("second", 100, 600)
                changed = add("changed", 100, 600, revision="b"*64)
                mismatch = add("mismatch", 100, 600, body="D"*500)
                before = session.snapshot()
                result = [tool_protocol.decode(m["content"])["output"]
                          for m in session._model_history() if m["role"] == "tool"]
                self.assertEqual(result[0], first)
                self.assertIn("chars=100:500: identical to visible tool call first", result[1])
                self.assertIn("C"*100, result[1])
                self.assertLess(len(result[1]), len(second))
                self.assertEqual(result[2:], [changed, mismatch])
                self.assertEqual(session.snapshot(), before)
                session.on_evict = lambda rows: True
                self.assertGreater(session._drop_oldest_block(), 0)
                self.assertEqual(tool_protocol.decode(session._model_history()[2]["content"])["output"], second)

    def test_point_dictionary_multi_anchor_and_cross_source_preserves_coordinates(self):
        from blackchpok_ide import tool_protocol as p
        key = ("rag_read", "a.py", "1", "50", "1", "a"*64, "1200")
        text = "A"*400 + "B"*400 + "C"*400
        current = (key, 0, 1200, text, "current header")
        anchors = [
            ("left", (key, 0, 400, text[:400], "left header")),
            ("right", (key, 800, 1200, text[800:], "right header")),
        ]
        result = p.compact_point_dictionary(current, anchors)
        self.assertIn("chars=0:400: identical to visible tool call left", result)
        self.assertIn("chars=800:1200: identical to visible tool call right", result)
        self.assertIn("B"*400, result)
        self.assertNotIn("A"*400, result)
        self.assertNotIn("C"*400, result)
        self.assertLess(len(result), len(text))
        conflict = ("bad", (key, 0, 400, "X"*400, "bad header"))
        self.assertIsNone(p.compact_point_dictionary(current, anchors+[conflict]))
        memory_key = ("memory_recall", "m-1", "fact", "b"*64, "500")
        memory = (memory_key, 50, 450, "B"*400, "memory revision and source")
        result = p.compact_point_dictionary(memory, [("rag", current)])
        self.assertIn("memory revision and source", result)
        self.assertIn("chars=50:450: identical to visible tool call rag chars=400:800", result)
        self.assertIsNone(p.compact_point_dictionary(
            (memory_key, 50, 450, "b"*400, "memory"), [("rag", current)]))

    def test_cached_file_projection_keeps_replay_status_and_full_revision(self):
        import json
        from pathlib import Path
        from types import SimpleNamespace
        from blackchpok_ide.agent import AgentSession
        from blackchpok_ide import tool_protocol
        from blackchpok_ide.tool_orchestrator import Observation
        session = AgentSession(SimpleNamespace(context_char_limit=24000), Path.cwd())
        session.add_user("Read the file")
        details = {"read_path": "sample.py", "read_sha256": "a" * 64}
        output = "file contents " * 150
        for call_id, duplicate in (("first", False), ("second", True)):
            session.add_assistant({"role": "assistant", "content": "", "tool_calls": [
                {"id": call_id, "function": {"name": "read_file",
                    "arguments": json.dumps({"path": "sample.py"})}}]})
            session.add_observation(Observation("read_file", True, output=output,
                call_id=call_id, duplicate=duplicate, details=details))
        projected = tool_protocol.decode(session._model_history()[-1]["content"])
        self.assertTrue(projected["cached"])
        self.assertIn("no fresh read", projected["output"])
        self.assertEqual(projected["details"], details)
        self.assertEqual(tool_protocol.decode(session.messages[-1]["content"])["output"], output)
        session.on_evict = lambda rows: True
        self.assertGreater(session._drop_oldest_block(), 0)
        restored = tool_protocol.decode(session._model_history()[-1]["content"])
        self.assertEqual(restored["output"], output)
        self.assertTrue(restored["cached"])

    def test_projection_is_used_for_budget_and_wire_request_without_mutating_history(self):
        import json
        from pathlib import Path
        from types import SimpleNamespace
        from unittest.mock import patch
        from blackchpok_ide.agent import AgentSession
        from blackchpok_ide.tool_orchestrator import Observation
        session = AgentSession(SimpleNamespace(context_char_limit=100000), Path.cwd())
        session.add_user("Find evidence")
        for call_id in ("a", "b"):
            session.add_assistant({"role": "assistant", "content": "", "tool_calls": [
                {"id": call_id, "function": {"name": "memory_search",
                    "arguments": json.dumps({"query": "evidence"})}}]})
            session.add_observation(Observation("memory_search", True,
                output="evidence " * 400, call_id=call_id))
        raw = session.snapshot()
        with patch("blackchpok_ide.agent.context_budget.estimate_request_tokens",
                   return_value=123) as counter:
            session._estimate_tokens(with_tools=False)
            self.assertEqual(counter.call_args.args[0][1:], session._model_history())
        self.assertEqual(session.build()[1:], session._model_history())
        self.assertEqual(session.snapshot(), raw)

    def test_session_does_not_drop_block_without_ack(self):
        from blackchpok_ide.agent import AgentSession
        from types import SimpleNamespace
        from pathlib import Path
        session = AgentSession(SimpleNamespace(context_char_limit=24000), Path.cwd())
        original = [{"role": "user", "content": "old"}, {"role": "assistant", "content": "old answer"},
                    {"role": "user", "content": "new"}]
        session.messages = list(original)
        session.on_evict = lambda rows: False
        self.assertEqual(session._drop_oldest_block(), 0)
        self.assertEqual(session.messages, original)
        session.on_evict = lambda rows: True
        self.assertGreater(session._drop_oldest_block(), 0)
        self.assertEqual(session.messages, original[1:])

    def test_active_goal_survives_eviction_of_older_tool_batches(self):
        from blackchpok_ide.agent import AgentSession
        from types import SimpleNamespace
        from pathlib import Path
        session = AgentSession(SimpleNamespace(context_char_limit=24000), Path.cwd())
        goal = {"role": "user", "content": "Do not change public APIs"}
        first = {"role": "assistant", "content": "", "tool_calls": [{"id": "first"}]}
        result = {"role": "tool", "tool_call_id": "first", "content": "old file fragment"}
        second = {"role": "assistant", "content": "", "tool_calls": [{"id": "second"}]}
        recent = {"role": "tool", "tool_call_id": "second", "content": "current revision"}
        session.messages = [goal, first, result, second, recent]
        seen = []
        session.on_evict = lambda rows: seen.extend(rows) or False
        self.assertEqual(session._drop_oldest_block(), 0)
        self.assertEqual(session.messages, [goal, first, result, second, recent])
        seen.clear()
        session.on_evict = lambda rows: seen.extend(rows) or True
        self.assertGreater(session._drop_oldest_block(), 0)
        self.assertEqual(seen, [first, result])
        self.assertEqual(session.messages, [goal, second, recent])
        self.assertEqual(session._drop_oldest_block(), 0)
        self.assertEqual(session.messages, [goal, second, recent])

    def test_saved_context_preserves_latest_goal_and_complete_tool_batches(self):
        from blackchpok_ide.chat_store import _clean_context, CONTEXT_KEEP
        rows = [{"role": "user", "content": "active goal"}]
        for i in range(CONTEXT_KEEP):
            rows.extend([
                {"role": "assistant", "content": "", "tool_calls": [{"id": str(i)}]},
                {"role": "tool", "content": f"result {i}", "tool_call_id": str(i)},
            ])
        clean = _clean_context(rows)
        self.assertEqual(clean, rows)
        older = [{"role": "assistant", "content": "", "tool_calls": [{"id": "old"}]}]
        older += [{"role": "tool", "content": str(i), "tool_call_id": "old"}
                  for i in range(CONTEXT_KEEP)]
        suffix = [{"role": "user", "content": "new goal"}]
        clean = _clean_context(older + suffix)
        self.assertNotEqual(clean[0]["role"], "tool")
        self.assertEqual(clean[-1], suffix[0])

    def test_latest_turn_with_multiple_tool_batches_is_pinned(self):
        from blackchpok_ide.agent import AgentRunner
        rows = [{"role": role} for role in ("user", "assistant", "user", "assistant",
                                             "tool", "assistant", "tool", "assistant")]
        self.assertEqual(AgentRunner._keep_for_reset(rows), 6)

    def test_compaction_requires_confirmed_archive(self):
        from blackchpok_ide.agent import AgentRunner, AgentSession
        from types import SimpleNamespace
        from pathlib import Path
        runner = AgentRunner.__new__(AgentRunner)
        runner.state = SimpleNamespace(private=False)
        runner.session = AgentSession(SimpleNamespace(context_char_limit=24000), Path.cwd())
        runner.session.messages = [{"role": role, "content": str(i)}
                                   for i, role in enumerate(("user", "assistant") * 4)]
        original = list(runner.session.messages)
        runner._archive_evicted_context = lambda rows: False
        self.assertEqual(runner._evict_oldest_for_compact(), [])
        self.assertEqual(runner.session.messages, original)
        runner._archive_evicted_context = lambda rows: True
        self.assertEqual(len(runner._evict_oldest_for_compact()), 4)
        self.assertEqual(runner.session.messages, original[4:])

    def test_memory_ack_is_not_inferred_from_missing_or_false_result(self):
        from blackchpok_ide.memory_bridge import MemoryBridge
        from types import SimpleNamespace
        for result, expected in ((None, False), (False, False), ({}, False),
                                 ({"created": False, "duplicate": False}, False),
                                 ({"created": True}, True), ({"duplicate": True}, True)):
            bridge = MemoryBridge(SimpleNamespace(remember=lambda *a, **kw: result,
                                                   search=lambda *a, **kw: []))
            self.assertEqual(bridge.remember_fact("archive content"), expected)

    def test_archive_summaries_cover_later_turns_and_require_all_acks(self):
        from blackchpok_ide.memory_bridge import MemoryBridge, archive_chunks
        from types import SimpleNamespace
        from unittest.mock import Mock
        rows = [{"role": "user", "content": f"marker_{i} " + "detail " * 80}
                for i in range(12)]
        rows += [{"role": "tool", "name": "python_check",
                  "content": "prefix " * 100 + " FINAL_TEST_OUTCOME"},
                 {"role": "user", "content": "api_key=syntheticsecret12345"}]
        chunks = archive_chunks(rows)
        text = " ".join(chunks)
        self.assertIn("marker_0", text)
        self.assertIn("marker_11", text)
        self.assertIn("FINAL_TEST_OUTCOME", text)
        self.assertNotIn("syntheticsecret12345", text)
        self.assertTrue(all(len(chunk) <= 840 for chunk in chunks))
        remember = Mock(return_value={"created": True})
        bridge = MemoryBridge(SimpleNamespace(remember=remember, search=lambda *a, **kw: []))
        self.assertTrue(bridge.archive_messages(rows))
        self.assertEqual(remember.call_count, len(chunks))
        remember.reset_mock()
        remember.side_effect = [{"created": True}] * (len(chunks) - 1) + [False]
        self.assertFalse(bridge.archive_turn(rows))

    def test_archive_batch_requires_complete_receipts_without_legacy_fallback(self):
        from blackchpok_ide.memory_bridge import MemoryBridge, archive_chunks
        from types import SimpleNamespace
        from unittest.mock import Mock
        rows = [{"role": "user", "content": f"marker_{i} " + "detail " * 80}
                for i in range(12)]
        chunks = archive_chunks(rows)
        self.assertGreater(len(chunks), 1)
        batch = Mock(return_value=[{"created": True}] * len(chunks))
        remember = Mock(return_value=True)
        bridge = MemoryBridge(SimpleNamespace(archive_many=batch, remember=remember,
                                               search=lambda *a, **kw: []))
        self.assertTrue(bridge.archive_messages(rows, task="chat-fixture"))
        batch.assert_called_once()
        self.assertEqual(batch.call_args.kwargs["task"], "chat-fixture")
        remember.assert_not_called()
        batch.return_value = [{"created": True}]
        self.assertFalse(bridge.archive_turn(rows))
        batch.return_value = [{"duplicate": True}] * (len(chunks) - 1) + [{}]
        self.assertFalse(bridge.archive_turn(rows))
        batch.side_effect = RuntimeError("fixture failure")
        self.assertFalse(bridge.archive_turn(rows))
        remember.assert_not_called()

    def test_archive_preserves_historical_revision_without_raw_json_or_secrets(self):
        from blackchpok_ide import memory_bridge, tool_protocol
        from blackchpok_ide.tool_orchestrator import Observation
        digest = "b" * 64
        before = "a" * 64
        result = Observation(name="edit_file", ok=True, call_id="revision",
                             output="edited " * 300 + "FINAL",
                             details={"file_path": "src/app.py", "after_sha256": digest,
                                      "before_sha256": before, "before_state": "present",
                                      "after_state": "present", "change_verified": True})
        row = {"role": "tool", "name": "edit_file", "tool_call_id": "revision",
               "content": result.model_payload(4000)}
        chunks = memory_bridge.archive_chunks([row])
        text = " ".join(chunks)
        self.assertIn("reread required", text)
        self.assertIn(digest, text)
        self.assertIn(before, text)
        self.assertIn("FINAL", text)
        self.assertNotIn(tool_protocol.VERSION, text)
        self.assertTrue(all(len(chunk) <= 840 for chunk in chunks))
        # A secret anywhere in the structured output excludes the whole row.
        result.output = '{"password": "fixture-secret"}'
        private = dict(row, content=result.model_payload(4000))
        rejected = " ".join(memory_bridge.archive_chunks([private, dict(row, private=True)]))
        self.assertNotIn("fixture-secret", rejected)
        self.assertNotIn(digest, rejected)

    def test_rag_archive_requires_all_bounded_chunks(self):
        from blackchpok_ide.agent import AgentRunner
        from unittest.mock import Mock
        runner = AgentRunner.__new__(AgentRunner)
        rows = [{"role": "assistant", "content": f"result_{i} " + "detail " * 100}
                for i in range(20)]
        runner.rag_archive = Mock(return_value=True)
        self.assertTrue(runner._archive_to_rag(rows))
        calls = runner.rag_archive.call_args_list
        self.assertGreater(len(calls), 1)
        self.assertTrue(all(len(call.args[0]) <= 2000 for call in calls))
        self.assertIn("result_19", calls[-1].args[0])
        runner.rag_archive.side_effect = [True] * (len(calls) - 1) + [False]
        self.assertFalse(runner._archive_to_rag(rows))

    def test_reset_does_not_remove_history_when_archive_fails(self):
        from blackchpok_ide.agent import AgentRunner, AgentSession
        from types import SimpleNamespace
        from pathlib import Path
        runner = AgentRunner.__new__(AgentRunner)
        runner.state = SimpleNamespace(private=False)
        runner.session = AgentSession(SimpleNamespace(context_char_limit=24000), Path.cwd())
        runner.session.messages = [{"role": role, "content": str(i)}
                                   for i, role in enumerate(("user", "assistant") * 3)]
        original = list(runner.session.messages)
        runner._archive_turn_context = lambda rows: False
        self.assertEqual(runner.turn_reset(keep=1), 0)
        self.assertEqual(runner.session.messages, original)
        runner._archive_turn_context = lambda rows: True
        runner._emit = lambda *a, **kw: None
        self.assertEqual(runner.turn_reset(keep=1), 4)
        self.assertEqual(runner.session.messages, original[-2:])


    def test_idle_kv_clear_never_loads_a_missing_runtime(self):
        from unittest.mock import patch
        from blackchpok_ide.native import bridge
        with patch.object(bridge, "_runtime", None), patch.object(bridge, "runtime") as create:
            self.assertFalse(bridge.clear_idle_context("model.gguf"))
            create.assert_not_called()

    def test_idle_kv_clear_is_fenced_by_runtime_and_model(self):
        from unittest.mock import Mock
        from types import SimpleNamespace
        from threading import RLock
        from contextlib import nullcontext
        from blackchpok_ide.native.api import NativeRuntime
        from blackchpok_ide.native.engine import NativeEngine, EngineError
        runtime = NativeRuntime.__new__(NativeRuntime)
        runtime._lock = RLock()
        runtime._closing = False
        runtime._pending = 0
        engine = Mock(spec=NativeEngine)
        engine.loaded = True
        engine.model_path = "model.gguf"
        engine.context = SimpleNamespace(cache=object(), clear_cache=Mock())
        engine._model_access.return_value = nullcontext()
        runtime.engine = engine
        self.assertFalse(runtime.clear_idle_context("other.gguf"))
        runtime._pending = 1
        self.assertFalse(runtime.clear_idle_context("model.gguf"))
        engine.context.clear_cache.assert_not_called()
        runtime._pending = 0
        engine._model_access.side_effect = EngineError("busy")
        self.assertFalse(runtime.clear_idle_context("model.gguf"))
        engine.context.clear_cache.assert_not_called()
        engine._model_access.side_effect = None
        self.assertTrue(runtime.clear_idle_context("model.gguf"))
        engine.context.clear_cache.assert_called_once()

if __name__ == "__main__":
    unittest.main()
