"""Registry regressions: compact visibility must not delete capabilities."""
import unittest

from blackchpok_ide.tool_lazy import CONTROL_TOOLS, LazyToolRouter


def schema(name):
    return {
        "type": "function",
        "function": {
            "name": name,
            "description": "A tool for " + name,
            "parameters": {"type": "object", "properties": {}},
        },
    }


def names(schemas):
    return {item["function"]["name"] for item in schemas}


class ToolRegistryBudgetTests(unittest.TestCase):
    def test_full_registry_when_schemas_fit(self):
        router = LazyToolRouter()
        schemas = [schema("read_file"), schema("special_tool")]
        self.assertFalse(router.update(schemas, budget_tokens=1000,
                                       token_counter=lambda _: 100))
        self.assertEqual(names(router.all_schemas()), names(schemas))
        self.assertEqual(names(router.eager_schemas()), names(schemas))
        self.assertTrue(router.knows("special_tool"))
        self.assertEqual(router.total_count, 2)

    def test_small_budget_retains_discovery_and_hidden_tools(self):
        router = LazyToolRouter()
        schemas = [schema("read_file"), schema("special_tool"),
                   schema("mcp__demo__lookup")]
        self.assertTrue(router.update(schemas, budget_tokens=100,
                                      token_counter=lambda _: 100))
        self.assertEqual(names(router.all_schemas()), names(schemas))
        visible = names(router.eager_schemas())
        self.assertTrue(set(CONTROL_TOOLS) <= visible)
        self.assertNotIn("special_tool", visible)
        self.assertTrue(router.knows("special_tool"))
        self.assertEqual(router.find("special_tool")[0].name, "special_tool")
        self.assertEqual(router.activate(["special_tool", "missing"]),
                         (["special_tool"], ["missing"]))
        self.assertIn("special_tool", names(router.eager_schemas()))

    def test_optional_tools_fit_after_mandatory_and_discovery(self):
        import json
        router = LazyToolRouter()
        large, small = "mcp__demo__aaa", "mcp__demo__zzz"
        schemas = [schema(n) for n in ("read_file", large, small, "special_tool")]
        def count(raw):
            return 500 if json.loads(raw)["function"]["name"] == large else 10
        budget = 10 * (len(CONTROL_TOOLS) + 2)
        router.update(schemas, budget_tokens=budget, token_counter=count)
        self.assertEqual(names(router.eager_schemas()), set(CONTROL_TOOLS) | {"read_file", small})
        router.activate(["special_tool"])
        self.assertEqual(names(router.eager_schemas()), set(CONTROL_TOOLS) | {"read_file", "special_tool"})
        self.assertTrue(router.knows(large))
        self.assertTrue(router.knows(small))

    def test_economical_registry_keeps_every_tool_but_not_every_schema(self):
        router = LazyToolRouter()
        schemas = [schema("read_file")] + [schema(f"mcp__demo__tool_{i}") for i in range(100)]
        self.assertTrue(router.update(schemas, budget_tokens=100000,
                                      token_counter=lambda _: 10, economical=True))
        self.assertEqual(names(router.all_schemas()), names(schemas))
        self.assertEqual(names(router.eager_schemas()), set(CONTROL_TOOLS) | {"read_file"})
        for item in schemas:
            name = item["function"]["name"]
            self.assertTrue(router.knows(name))
            self.assertEqual(router.schema_for(name), item)
        hidden = "mcp__demo__tool_99"
        self.assertEqual(router.find(hidden)[0].name, hidden)
        router.activate([hidden])
        self.assertIn(hidden, names(router.eager_schemas()))
        router.activate([f"mcp__demo__tool_{i}" for i in range(100)])
        self.assertLessEqual(len(router.eager_schemas()), 12 + len(CONTROL_TOOLS))
        self.assertEqual(len(router.all_schemas()), 101)
        self.assertLessEqual(len(router.compact_text(max_chars=800)), 800)

    def test_economical_active_schemas_rotate_without_losing_discovery(self):
        router = LazyToolRouter()
        schemas = [schema("read_file")] + [schema(f"mcp__demo__lookup_{i}") for i in range(30)]
        router.update(schemas, budget_tokens=100000,
                      token_counter=lambda _: 10, economical=True)
        for item in schemas[1:]:
            router.activate([item["function"]["name"]])
        self.assertEqual(router.loaded_count, 12)
        self.assertIn("mcp__demo__lookup_29", names(router.eager_schemas()))
        self.assertNotIn("mcp__demo__lookup_0", names(router.eager_schemas()))
        self.assertEqual(router.find("mcp__demo__lookup_0", limit=10000)[0].name,
                         "mcp__demo__lookup_0")
        self.assertLessEqual(len(router.find("", limit=10000)), 24)
        router.activate(["mcp__demo__lookup_0"])
        self.assertIn("mcp__demo__lookup_0", names(router.eager_schemas()))
        router.reset_active()
        self.assertEqual(router.loaded_count, 0)
        self.assertEqual(names(router.all_schemas()), names(schemas))
        self.assertTrue(router.knows("mcp__demo__lookup_29"))

    def test_removed_tool_is_not_retained(self):
        router = LazyToolRouter()
        router.update([schema("read_file"), schema("special_tool")],
                      budget_tokens=100, token_counter=lambda _: 100)
        router.activate(["special_tool"])
        router.update([schema("read_file")], budget_tokens=100,
                      token_counter=lambda _: 100)
        self.assertFalse(router.knows("special_tool"))
        self.assertEqual(router.loaded_count, 0)

    def test_force_full_for_prevalidated_compressed_budget(self):
        router = LazyToolRouter()
        schemas = [schema("read_file"), schema("special_tool")]
        self.assertFalse(router.update(schemas, budget_tokens=50,
                                       token_counter=lambda _: 100,
                                       force_full=True))
        self.assertEqual(names(router.eager_schemas()), names(schemas))


class AgentContextNegotiationTests(unittest.TestCase):
    def runner(self):
        from types import SimpleNamespace
        from unittest.mock import Mock
        from blackchpok_ide.agent import AgentRunner
        from blackchpok_ide.context_budget import Budget, Window
        runner = AgentRunner.__new__(AgentRunner)
        runner.session = SimpleNamespace(
            context_limit=65536,
            system_message=lambda: {"content": "synthetic system"},
            _tools_tokens=lambda: 589,
            _tokens_in=lambda text: 731,
        )
        from blackchpok_ide.context_stats import ContextStats
        runner.stats = ContextStats(context_limit=65536)
        runner.agent_settings = SimpleNamespace(context_mode="auto", working_context=0)
        runner._needed_tokens = lambda **kwargs: 1342
        runner._context_window = Window(tokens=65536, source="configured")
        runner._context_budget = Budget(
            window=65536, working=18432, answer=4608, safety=1843,
            system=731, tools=589, history=9637)
        return runner

    def test_unattended_catalog_does_not_enumerate_external_capabilities(self):
        from types import SimpleNamespace
        from unittest.mock import Mock, patch
        from blackchpok_ide import permissions
        runner = self.runner()
        runner._operation_context = SimpleNamespace(unattended=True)
        runner.registry_memory_schemas = Mock(side_effect=AssertionError("memory catalog"))
        runner.mcp_manager = Mock()
        with patch("blackchpok_ide.agent.extensions_module.custom_tool_schemas",
                   side_effect=AssertionError("custom catalog")), \
             patch("blackchpok_ide.agent.skills_module.tool_schemas",
                   side_effect=AssertionError("skill catalog")):
            available = names(runner._available_schemas())
        self.assertTrue({"read_file", "edit_file", "python_check"} <= available)
        self.assertLessEqual(available, permissions.UNATTENDED_TOOLS)
        runner.registry_memory_schemas.assert_not_called()
        runner.mcp_manager.capture_turn_routes.assert_not_called()

    def test_unattended_test_schema_requires_configured_sandbox(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        runner = self.runner()
        runner._operation_context = SimpleNamespace(unattended=True)
        with patch("blackchpok_ide.guardian_sandbox.project_tests_available", return_value=False):
            self.assertNotIn("isolated_python_tests", names(runner._available_schemas()))
        with patch("blackchpok_ide.guardian_sandbox.project_tests_available", return_value=True):
            self.assertIn("isolated_python_tests", names(runner._available_schemas()))

    def test_runner_preserves_catalog_even_with_legacy_narrowing_preference(self):
        from unittest.mock import Mock
        runner = self.runner()
        runner.tools_enabled = True
        runner.agent_settings.full_tools = False
        runner._specs = {}
        runner._emit = Mock()
        schemas = [schema("read_file")] + [schema(f"special_{i}") for i in range(50)]
        runner._available_schemas = Mock(return_value=schemas)
        runner._select_schemas = Mock(side_effect=AssertionError("catalog narrowed"))
        runner._fit_schemas = lambda rows, **kwargs: rows
        visible = runner.tool_schemas(probe_window=False)
        self.assertTrue(set(CONTROL_TOOLS) <= names(visible))
        self.assertEqual(names(runner.lazy_router().all_schemas()), names(schemas))
        runner._select_schemas.assert_not_called()

    def test_history_reserve_uses_working_not_requested_window(self):
        runner = self.runner()
        self.assertEqual(runner._schema_budget(), 4608)
        self.assertLessEqual(runner._history_floor(), 18432 - 4608 - 1843 - 731)

    def test_native_load_updates_actual_context_before_schemas(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        runner = self.runner()
        client = SimpleNamespace(base_url="native://blackchpok", model="fixture")
        with patch("blackchpok_ide.native.bridge.prepare_context", return_value=16384) as prepare, \
             patch("blackchpok_ide.agent._gguf_context", return_value=65536):
            self.assertTrue(runner._prepare_native_context(client))
            self.assertEqual(runner.session.context_limit, 16384)
            self.assertEqual(runner._context_budget.window, 16384)
            self.assertIs(runner.session._context_budget, runner._context_budget)
            prepare.assert_called_with("fixture")
            self.assertFalse(runner._prepare_native_context(client))
        budget = runner.refresh_budget_for_request()
        self.assertLessEqual(budget.effective, 16384)
        self.assertIs(runner.session._context_budget, budget)

    def test_first_native_turn_negotiates_before_any_advisory_probe(self):
        from types import SimpleNamespace
        from unittest.mock import Mock, patch
        runner = self.runner()
        runner._emit = Mock()
        runner.probe_context_window = Mock(side_effect=AssertionError("stale probe"))
        client = SimpleNamespace(base_url="native://blackchpok", model="fixture")
        with patch("blackchpok_ide.native.bridge.prepare_context", return_value=16384), \
             patch("blackchpok_ide.agent._gguf_context", return_value=65536):
            runner._prepare_turn_context(client)
        self.assertEqual(runner.session.context_limit, 16384)
        self.assertEqual(runner._context_budget.window, 16384)
        runner.probe_context_window.assert_not_called()

    def test_http_turn_retains_advisory_probe(self):
        from types import SimpleNamespace
        from unittest.mock import Mock, patch
        runner = self.runner()
        runner._emit = Mock()
        runner.probe_context_window = Mock(return_value=runner._context_budget)
        with patch("blackchpok_ide.native.bridge.prepare_context") as prepare:
            runner._prepare_turn_context(SimpleNamespace(base_url="http://localhost:8080"))
        prepare.assert_not_called()
        runner.probe_context_window.assert_called_once_with()

    def test_native_reasserts_context_after_stale_ui_update(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        runner = self.runner()
        client = SimpleNamespace(base_url="native://blackchpok", model="fixture")
        with patch("blackchpok_ide.native.bridge.prepare_context", return_value=16384), \
             patch("blackchpok_ide.agent._gguf_context", return_value=65536):
            self.assertTrue(runner._prepare_native_context(client))
            runner.set_context_limit(65536)
            self.assertTrue(runner._prepare_native_context(client))
            self.assertEqual(runner.stats.context_limit, 16384)
            self.assertEqual(runner.session.context_limit, 16384)

    def test_stats_bar_uses_negotiated_limit_without_mutating_worker(self):
        from types import SimpleNamespace
        from unittest.mock import Mock
        from blackchpok_ide.context_stats import ContextStats, StepStats
        from blackchpok_ide.stats_bar import StatsBar
        source = ContextStats(context_limit=16384, last_prompt_tokens=8300,
                              steps=[StepStats(prompt_tokens=8300)])
        bar = SimpleNamespace(_limit=65536, render=Mock(), _refresh_popover=Mock())
        StatsBar.set_stats(bar, source)
        self.assertEqual(bar._limit, 16384)
        self.assertAlmostEqual(bar.stats.fill_percent, 100 * 8300 / 16384)
        self.assertIsNot(bar.stats, source)
        StatsBar.set_limit(bar, 65536)
        self.assertEqual(source.context_limit, 16384)
        bar.stats.reset()
        self.assertEqual(source.step_count, 1)

    def test_http_provider_does_not_prepare_native_model(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        runner = self.runner()
        with patch("blackchpok_ide.native.bridge.prepare_context") as prepare:
            self.assertFalse(runner._prepare_native_context(
                SimpleNamespace(base_url="http://127.0.0.1:8080", model="fixture")))
            prepare.assert_not_called()
        self.assertEqual(runner.session.context_limit, 65536)

    def test_bridge_preparation_uses_selected_model_and_actual_context(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        from blackchpok_ide.native import bridge
        runtime = SimpleNamespace(engine=SimpleNamespace(
            context=SimpleNamespace(n_ctx=16384)))
        with patch.object(bridge, "_ensure_loaded", return_value=runtime) as load:
            self.assertEqual(bridge.prepare_context("fixture"), 16384)
            load.assert_called_once_with("fixture")


class ToolSearchRankingTests(unittest.TestCase):
    def test_search_matches_full_sort_reference(self):
        import re
        router = LazyToolRouter()
        registry = [schema("read_file"), schema("memory_lookup")]
        registry.extend(schema(f"mcp__demo__{i:03d}_{word}")
                        for i in range(60)
                        for word in ("read", "lookup", "пошук"))
        router.update(registry, budget_tokens=100,
                      token_counter=lambda _: 100)

        def reference(query, limit, offset=0):
            phrase = str(query or "")[:512].strip().lower()
            words = list(dict.fromkeys(part for part in re.split(
                r"[^\w\u0400-\u04FF]+", phrase) if part))[:32]
            scored = []
            for card in router._cards:
                haystack = card.searchable()
                if not words:
                    scored.append((1, card.tier, 0, card.name, card))
                    continue
                low_name = card.name.lower()
                hits = sum(1 for word in words if word in haystack)
                if not hits:
                    continue
                bonus = 2 if any(word in low_name for word in words) else 0
                if phrase in low_name:
                    bonus = 4
                scored.append((0 if low_name == phrase else 1,
                               card.tier - bonus, -hits, card.name, card))
            scored.sort()
            count = max(1, min(24, int(limit or 8)))
            return [item[4] for item in scored[offset:offset + count]]

        for query in ("", "  ", "!!!", "LOOKUP", "read lookup", "пошук",
                      "mcp__demo", "  read  ", "missing", "lookup lookup",
                      "read/lookup", "files", "memory"):
            for limit in (-3, 0, 1, 8, 40, 1000):
                with self.subTest(query=query, limit=limit):
                    self.assertEqual(router.find(query, limit=limit),
                                     reference(query, limit))
                    self.assertEqual(router.find(query, limit=limit, offset=24),
                                     reference(query, limit, offset=24))
        self.assertEqual(names(router.all_schemas()), names(registry))

    def test_catalog_paging_reaches_every_tool_without_expanding_page(self):
        router = LazyToolRouter()
        registry = [schema(f"mcp__demo__lookup_{i:03d}") for i in range(100)]
        router.update(registry, economical=True)
        result = []
        for offset in range(0, 120, 24):
            page = router.find("lookup", limit=1000, offset=offset)
            self.assertLessEqual(len(page), 24)
            result.extend(card.name for card in page)
        self.assertEqual(len(result), 100)
        self.assertEqual(set(result), names(registry))
        self.assertEqual(router.find("mcp__demo__lookup_099", limit=1)[0].name,
                         "mcp__demo__lookup_099")
        self.assertEqual(router.find("lookup", offset=100), [])

    def test_empty_search_does_not_build_search_text(self):
        from unittest.mock import patch
        from blackchpok_ide.tool_lazy import ToolCard
        router = LazyToolRouter()
        router.update([schema("mcp__demo__lookup"), schema("read_file")])
        with patch.object(ToolCard, "searchable", side_effect=AssertionError):
            self.assertEqual([card.name for card in router.find("")],
                             ["read_file", "mcp__demo__lookup"])
            self.assertEqual(router.find("!!!", limit=1)[0].name, "read_file")

    def test_empty_and_invalidated_registry(self):
        router = LazyToolRouter()
        self.assertEqual(router.find(""), [])
        self.assertEqual(router.find("lookup"), [])
        router.update([schema("mcp__demo__lookup")])
        self.assertTrue(router.find("lookup"))
        router.invalidate()
        self.assertEqual(router.find(""), [])
        self.assertEqual(router.find("lookup"), [])


if __name__ == "__main__":
    unittest.main()


class CoreKnowledgeTests(unittest.TestCase):
    def test_no_ordinary_chat_or_unrelated_coding_injection(self):
        from blackchpok_ide.knowledge_pack import core_knowledge_for_request
        for query in ("Привіт", "Hello", "write a Rust function", "how does sorting work"):
            self.assertEqual(core_knowledge_for_request(query), "")

    def test_relevant_offline_cards_and_live_backend(self):
        from unittest.mock import patch
        from blackchpok_ide import point_edit
        from blackchpok_ide.knowledge_pack import core_knowledge_for_request
        with patch.object(point_edit, "runtime_backend", return_value="rust"):
            result = core_knowledge_for_request("Як працює Point Edit?")
        self.assertIn("selected backend: rust", result)
        self.assertIn("point_edit.py", result)
        self.assertNotIn("NativeEngine.load", result)
        with patch.object(point_edit, "runtime_backend", return_value="python"):
            self.assertIn("selected backend: python",
                          core_knowledge_for_request("Що таке Point Edit?"))

    def test_core_paging_is_bounded_and_separate(self):
        from blackchpok_ide.knowledge_pack import CORE_KNOWLEDGE, core_knowledge_text
        first = core_knowledge_text("", limit=100)
        second = core_knowledge_text("", offset=3)
        self.assertLessEqual(len(first), 1500)
        self.assertIn("offset=3", first)
        self.assertNotIn(CORE_KNOWLEDGE[0].source, second)
        self.assertEqual(core_knowledge_text("no matching module"), "")
        self.assertEqual(core_knowledge_text("", offset=10000), "")

    def test_existing_discovery_route_keeps_normal_tool_search(self):
        from types import SimpleNamespace
        from blackchpok_ide.agent import AgentRunner
        router = LazyToolRouter()
        router.update([schema("read_file")], budget_tokens=1000,
                      token_counter=lambda _: 10)
        runner = SimpleNamespace(lazy_router=lambda: router)
        card = AgentRunner._call_lazy_control(runner, "find_tools", {"query": "core:NEUROMESH"})
        self.assertTrue(card.ok)
        self.assertIn("Neuromesh.remember", card.output)
        self.assertNotIn("read_file", card.output)
        tool = AgentRunner._call_lazy_control(runner, "find_tools", {"query": "read_file"})
        self.assertTrue(tool.ok)
        self.assertIn("read_file", tool.output)
