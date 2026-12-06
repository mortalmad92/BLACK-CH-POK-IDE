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

        def reference(query, limit):
            words = [part for part in re.split(r"[^\w\u0400-\u04FF]+",
                                               str(query or "").lower()) if part]
            scored = []
            for card in router._cards:
                haystack = card.searchable()
                if not words:
                    scored.append((card.tier, 0, card.name, card))
                    continue
                low_name = card.name.lower()
                hits = sum(1 for word in words if word in haystack)
                if not hits:
                    continue
                bonus = 2 if any(word in low_name for word in words) else 0
                if str(query or "").strip().lower() in low_name:
                    bonus = 4
                scored.append((card.tier - bonus, -hits, card.name, card))
            scored.sort()
            return [item[3] for item in scored[:max(1, int(limit or 8))]]

        for query in ("", "  ", "!!!", "LOOKUP", "read lookup", "пошук",
                      "mcp__demo", "  read  ", "missing", "lookup lookup",
                      "read/lookup", "files", "memory"):
            for limit in (-3, 0, 1, 8, 40, 1000):
                with self.subTest(query=query, limit=limit):
                    self.assertEqual(router.find(query, limit=limit),
                                     reference(query, limit))
        self.assertEqual(names(router.all_schemas()), names(registry))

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
