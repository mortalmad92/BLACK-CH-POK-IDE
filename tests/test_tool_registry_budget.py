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


if __name__ == "__main__":
    unittest.main()
