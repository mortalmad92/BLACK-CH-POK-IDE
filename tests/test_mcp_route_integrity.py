"""Regression cases for exact MCP advertised-name routing (no external server)."""
import unittest
from unittest.mock import Mock, patch

from blackchpok_ide.mcp_client import McpClient, McpError, McpManager, McpServerConfig


def _client(server, *names):
    client = McpClient(McpServerConfig(name=server))
    client.list_tools = Mock(return_value=[{"name": n} for n in names])
    client.refresh_tools()
    client.call_tool = Mock(return_value=(True, "ok"))
    return client


class TestMcpRouteIntegrity(unittest.TestCase):
    def test_unknown_and_stale_names_cannot_dispatch(self):
        client = _client("fs", "read-file")
        name = client.full_tool_name("read-file")
        self.assertEqual(client.call_namespaced(name, {}), (True, "ok"))
        client.call_tool.assert_called_once_with("read-file", {})
        client.call_tool.reset_mock()
        client.list_tools.return_value = [{"name": "other"}]
        client.refresh_tools()
        with self.assertRaises(McpError):
            client.call_namespaced(name, {})
        client.call_tool.assert_not_called()

    def test_colliding_aliases_are_not_advertised_or_called(self):
        client = _client("fs", "read-file", "read_file", "unique",
                         "x" * 80 + "a", "x" * 80 + "b")
        self.assertEqual([s["function"]["name"] for s in client.tool_schemas()],
                         [client.full_tool_name("unique")])
        with self.assertRaises(McpError):
            client.call_namespaced(client.full_tool_name("read-file"))
        client.call_tool.assert_not_called()

    def test_cross_server_collision_rejected(self):
        a, b = _client("a-b", "read"), _client("a_b", "read", "other")
        manager = McpManager()
        with patch.object(manager, "running_servers", return_value=[a, b]):
            name = a.full_tool_name("read")
            self.assertFalse(manager.handles(name))
            self.assertFalse(manager.call(name)[0])
            self.assertEqual([s["function"]["name"] for s in manager.tool_schemas()],
                             [b.full_tool_name("other")])
            self.assertEqual([s["full_name"] for s in manager.tool_catalog()],
                             [b.full_tool_name("other")])
        a.call_tool.assert_not_called()
        b.call_tool.assert_not_called()

    def test_long_server_name_and_mutable_catalog(self):
        client = _client("s" * 80, "read")
        name = client.full_tool_name("read")
        client.tools[0]["name"] = "changed"
        self.assertEqual(client.tools[0]["name"], "read")
        manager = McpManager()
        with patch.object(manager, "running_servers", return_value=[client]):
            self.assertTrue(manager.handles(name))
            self.assertEqual(manager.call(name), (True, "ok"))
            self.assertFalse(manager.handles(client.namespace_prefix + "unknown"))
        client.call_tool.assert_called_once_with("read", {})


if __name__ == "__main__":
    unittest.main()
