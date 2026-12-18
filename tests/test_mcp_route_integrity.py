"""Regression cases for exact MCP advertised-name routing (no external server)."""
import unittest
from unittest.mock import Mock, patch

from blackchpok_ide.mcp_client import McpClient, McpError, McpManager, McpServerConfig


def _client(server, *names):
    client = McpClient(McpServerConfig(name=server))
    client.list_tools = Mock(return_value=[{"name": n, "inputSchema": {"type": "object"}} for n in names])
    client.refresh_tools()
    client.call_tool = Mock(return_value=(True, "ok"))
    return client


class TestMcpRouteIntegrity(unittest.TestCase):
    def test_unknown_and_stale_names_cannot_dispatch(self):
        client = _client("fs", "read-file")
        name = client.full_tool_name("read-file")
        self.assertEqual(client.call_namespaced(name, {}), (True, "ok"))
        client.call_tool.assert_called_once_with("read-file", {}, expected_process=None,
                                                 expected_catalog=client._catalog_revision)
        client.call_tool.reset_mock()
        client.list_tools.return_value = [{"name": "other", "inputSchema": {"type": "object"}}]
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
        client.call_tool.assert_called_once_with("read", {}, expected_process=None,
                                                 expected_catalog=client._catalog_revision)


class TestMcpFrameIntegrity(unittest.TestCase):
    def test_malformed_frames_do_not_complete_request(self):
        from blackchpok_ide.mcp_client import _Pending
        client = _client("fs")
        slot = _Pending()
        client._pending[1] = slot
        for raw in (
            '{"jsonrpc":"2.0","id":1,"result":1,"result":2}',
            '{"jsonrpc":"2.0","id":1,"result":NaN}',
            '{"jsonrpc":"2.0","id":1,"result":1e400}',
            '{"jsonrpc":"2.0","id":1,"result":{"value":-1e400}}',
            '{"jsonrpc":"2.0","id":1,"result":1,"error":null}',
            '{"jsonrpc":"2.0","id":"1","result":1}',
            '{"jsonrpc":"1.0","id":1,"result":1}',
            '{"jsonrpc":"2.0","id":1,"error":null}',
        ):
            client._handle_line(raw)
            self.assertFalse(slot.event.is_set(), raw)
        client._handle_line('{"jsonrpc":"2.0","id":1,"result":null}')
        self.assertTrue(slot.event.is_set())
        self.assertIsNone(slot.result)

    def test_stale_reader_cannot_complete_or_kill_current_process(self):
        from blackchpok_ide.mcp_client import _Pending
        client = _client("fs")
        old, current = object(), object()
        client._process = current
        slot = _Pending()
        client._pending[1] = slot
        client._handle_line('{"jsonrpc":"2.0","id":1,"result":1}', process=old)
        client._set_dead("old EOF", expected_process=old)
        self.assertFalse(slot.event.is_set())
        self.assertFalse(client._dead)
        client._handle_line('{"jsonrpc":"2.0","id":1,"result":2}', process=current)
        self.assertEqual(slot.result, 2)

    def test_oversized_stdout_and_bounded_stderr(self):
        import io
        from blackchpok_ide import mcp_client
        client = _client("fs")
        process = object()
        client._process = process
        with patch.object(mcp_client, "MAX_STDOUT_CHARS", 16):
            client._reader_loop(io.StringIO("x" * 40), process)
        self.assertTrue(client._dead)
        self.assertIn("frame limit", client._dead_reason)
        with patch.object(mcp_client, "MAX_STDERR_CHARS", 8):
            client._stderr_loop(io.StringIO("x" * 80), process)
        self.assertTrue(client.stderr_tail)
        self.assertLessEqual(max(map(len, client.stderr_tail)), 8)

    def test_invalid_outbound_json_is_rejected_before_write(self):
        client = _client("fs")
        process = Mock()
        client._process = process
        with self.assertRaises(McpError):
            client._write({"value": float("nan")}, expected_process=process)
        process.stdin.write.assert_not_called()



class TestMcpManagerLifecycle(unittest.TestCase):
    def test_stale_watchdog_cannot_restart_replaced_or_removed_client(self):
        import threading
        manager = McpManager()
        config = McpServerConfig(name="fs")
        old = manager.add(config, start=False)
        cancel = threading.Event()
        with patch.object(manager, "add", wraps=manager.add) as add:
            self.assertIsNone(manager.restart_if_current("fs", old, cancel))
            add.assert_not_called()
        self.assertTrue(manager.remove("fs"))
        self.assertIsNone(manager.restart_if_current("fs", old, cancel))

    def test_failed_stop_retains_handle_but_revokes_routes(self):
        manager = McpManager()
        client = _client("fs", "read")
        manager.servers["fs"] = client
        manager._configs["fs"] = client.config
        with patch("blackchpok_ide.mcp_client._stop_client_with_timeout", return_value=False):
            self.assertFalse(manager.remove("fs"))
            self.assertIs(manager.get("fs"), client)
            self.assertEqual(manager.watch_snapshot(), {})
            self.assertFalse(manager.handles(client.full_tool_name("read")))
            self.assertIs(manager.add(McpServerConfig(name="fs")), client)

    def test_disabled_configuration_retires_previous(self):
        manager = McpManager()
        old = manager.add(McpServerConfig(name="fs"), start=False)
        old.stop = Mock()
        new = manager.add(McpServerConfig(name="fs", enabled=False))
        old.stop.assert_called_once()
        self.assertIsNot(old, new)
        self.assertEqual(manager.watch_snapshot(), {})
        self.assertEqual(manager.status["fs"], "вимкнено")

    def test_watchdog_stop_does_not_restart_old_live_worker(self):
        from blackchpok_ide.mcp_watch import Watcher
        watcher = Watcher(McpManager())
        thread = Mock()
        thread.is_alive.return_value = True
        watcher._thread = thread
        watcher.stop()
        watcher.start()
        self.assertTrue(watcher._stop.is_set())
        self.assertIs(watcher._thread, thread)



class TestMcpHandshakeCatalog(unittest.TestCase):
    def test_handshake_rejects_missing_or_unsupported_fields(self):
        client = McpClient(McpServerConfig(name="fs"))
        client._process = Mock()
        client._process.poll.return_value = None
        client._notify = Mock()
        for reply in (None, {}, {"protocolVersion": "unknown",
                "capabilities": {}, "serverInfo": {"name": "fs", "version": "1"}}):
            client._request = Mock(return_value=reply)
            with self.assertRaises(McpError):
                client.initialize()
            self.assertFalse(client.running)
        client._notify.assert_not_called()

    def test_valid_handshake_negotiates_supported_version(self):
        client = McpClient(McpServerConfig(name="fs"))
        client._process = Mock()
        client._process.poll.return_value = None
        client._notify = Mock()
        client._request = Mock(return_value={"protocolVersion": "2025-03-26",
            "capabilities": {}, "serverInfo": {"name": "fs", "version": "1"}})
        client.list_tools = Mock(return_value=[])
        self.assertEqual(client.initialize()["name"], "fs")
        self.assertEqual(client.protocol_version, "2025-03-26")
        self.assertTrue(client.running)
        client.initialize()
        client._request.assert_called_once()

    def test_cyclic_or_incomplete_catalog_fails_closed(self):
        client = _client("fs", "read")
        del client.list_tools
        client._request = Mock(return_value={"tools": [], "nextCursor": "loop"})
        with self.assertRaises(McpError):
            client.refresh_tools()
        self.assertEqual(client.tools, [])
        self.assertIsNone(client.resolve_tool_name(client.full_tool_name("read")))
        client._request.side_effect = [
            {"tools": [{"name": "read"}], "nextCursor": "next"}, {}
        ]
        with self.assertRaises(McpError):
            client.refresh_tools()
        self.assertEqual(client.tools, [])

    def test_old_catalog_cannot_publish_after_process_change(self):
        client = _client("fs", "read")
        client._process = object()

        def change(**_kwargs):
            client._process = object()
            client._tools = []
            client._tool_names = {}
            return [{"name": "old", "inputSchema": {"type": "object"}}]

        client.list_tools.side_effect = change
        with self.assertRaises(McpError):
            client.refresh_tools()
        self.assertEqual(client.tools, [])



class TestStandaloneSupervisor(unittest.TestCase):
    def make_client(self):
        client = Mock()
        client.running = True
        client.started = True
        client.list_tools.return_value = [{"name": "read", "inputSchema": {"type": "object"}}]
        def stop():
            client.running = client.started = False
        client.stop.side_effect = stop
        return client

    def test_failed_stop_retains_handle_and_blocks_replacement(self):
        from blackchpok_ide.mcp_supervisor import MpcSupervisor
        client = self.make_client()
        factory = Mock(return_value=client)
        supervisor = MpcSupervisor(factory)
        config = McpServerConfig(name="fs")
        self.assertTrue(supervisor.start("fs", config).ok)
        client.stop.side_effect = lambda: None
        self.assertEqual(supervisor.stop_all(), {"fs": False})
        self.assertIs(supervisor.client("fs"), client)
        self.assertFalse(supervisor.start("fs", config).ok)
        factory.assert_called_once()

    def test_disabled_config_stops_previous_and_revokes_watchdog(self):
        from blackchpok_ide.mcp_supervisor import MpcSupervisor
        client = self.make_client()
        factory = Mock(return_value=client)
        supervisor = MpcSupervisor(factory)
        self.assertTrue(supervisor.start("fs", McpServerConfig(name="fs")).ok)
        result = supervisor.start_all([McpServerConfig(name="fs", enabled=False)])
        self.assertFalse(result["fs"].ok)
        self.assertIsNone(supervisor.client("fs"))
        supervisor._handle_death("fs", expected=client)
        factory.assert_called_once()
        client.stop.assert_called_once()

    def test_health_report_cannot_publish_after_replacement(self):
        from blackchpok_ide.mcp_supervisor import MpcSupervisor
        first, second = self.make_client(), self.make_client()
        supervisor = MpcSupervisor(Mock(side_effect=[first, second]))
        config = McpServerConfig(name="fs")
        self.assertTrue(supervisor.start("fs", config).ok)
        def replace():
            self.assertTrue(supervisor.start("fs", config).ok)
            return [{"name": "obsolete", "inputSchema": {}}]
        first.list_tools.side_effect = replace
        self.assertFalse(supervisor.health_check("fs").ok)
        self.assertTrue(supervisor.reports()["fs"].ok)
        self.assertIs(supervisor.client("fs"), second)

    def test_stopped_watchdog_reference_is_not_discarded_early(self):
        from blackchpok_ide.mcp_supervisor import MpcSupervisor
        supervisor = MpcSupervisor(Mock())
        thread = Mock()
        thread.is_alive.return_value = True
        supervisor._watchdog = thread
        supervisor.stop_watchdog()
        supervisor.start_watchdog()
        self.assertTrue(supervisor._stop_watchdog.is_set())
        self.assertIs(supervisor._watchdog, thread)



class TestMcpWriteDeadline(unittest.TestCase):
    def test_blocked_stdin_returns_and_quarantines_process(self):
        import threading
        import time
        client = McpClient(McpServerConfig(name="fs"), timeout=0.1)
        process = Mock()
        process.poll.return_value = None
        client._process = process
        entered, release = threading.Event(), threading.Event()
        def blocked(_data):
            entered.set()
            release.wait(5)
        process.stdin.write.side_effect = blocked
        try:
            started = time.monotonic()
            with self.assertRaisesRegex(McpError, "stdin write timed out"):
                client._request("tools/list")
            self.assertLess(time.monotonic() - started, 2.0)
            self.assertTrue(entered.is_set())
            self.assertTrue(client._dead)
            self.assertEqual(client._pending, {})
            with self.assertRaises(McpError):
                client._request("tools/list")
            process.stdin.write.assert_called_once()
        finally:
            release.set()
            if client._write_lock.acquire(timeout=2):
                client._write_lock.release()

    def test_reply_deadline_includes_write_time(self):
        import time
        client = McpClient(McpServerConfig(name="fs"), timeout=0.15)
        process = Mock()
        process.poll.return_value = None
        client._process = process
        def slow_write(_payload, **_kwargs):
            time.sleep(0.16)
        with patch.object(client, "_write", side_effect=slow_write):
            with self.assertRaises(McpError):
                client._request("tools/list")
        self.assertEqual(client._pending, {})

    def test_nonfinite_timeout_rejected_before_dispatch(self):
        client = McpClient(McpServerConfig(name="fs"), timeout=float("inf"))
        self.assertEqual(client.timeout, 30.0)
        with patch.object(client, "_write") as write:
            with self.assertRaisesRegex(McpError, "Invalid MCP request timeout"):
                client._request("tools/list", timeout=float("nan"))
            write.assert_not_called()



class TestMcpCatalogAdmission(unittest.TestCase):
    def test_alias_cannot_be_rebound_to_different_raw_name(self):
        client = _client("fs", "read-file")
        alias = client.full_tool_name("read-file")
        client.list_tools.return_value = [{"name": "read_file", "inputSchema": {"type": "object"}}]
        client.refresh_tools()
        self.assertIsNone(client.resolve_tool_name(alias))
        client.list_tools.return_value = [{"name": "read-file", "inputSchema": {"type": "object"}}]
        client.refresh_tools()
        self.assertIsNone(client.resolve_tool_name(alias))
        with self.assertRaises(McpError):
            client.call_namespaced(alias, {})
        client.call_tool.assert_not_called()

    def test_catalog_change_between_resolution_and_request_is_rejected(self):
        client = _client("fs", "read")
        del client.call_tool
        process = Mock()
        process.poll.return_value = None
        client._process = process
        original = client.call_tool
        def dispatch(*args, **kwargs):
            client.list_tools.return_value = [{"name": "other", "inputSchema": {"type": "object"}}]
            client.refresh_tools()
            return original(*args, **kwargs)
        with patch.object(client, "call_tool", side_effect=dispatch):
            with self.assertRaisesRegex(McpError, "catalog changed"):
                client.call_namespaced(client.full_tool_name("read"), {})
        process.stdin.write.assert_not_called()
        self.assertEqual(client._pending, {})

    def test_catalog_change_while_waiting_for_writer_is_rejected(self):
        client = _client("fs", "read")
        process = Mock()
        process.poll.return_value = None
        client._process = process
        revision = client._catalog_revision
        original = client._write_lock
        class ChangingLock:
            def acquire(self, **kwargs):
                client.list_tools.return_value = [{"name": "other", "inputSchema": {"type": "object"}}]
                client.refresh_tools()
                return original.acquire(**kwargs)
            def release(self):
                original.release()
        client._write_lock = ChangingLock()
        with self.assertRaisesRegex(McpError, "catalog changed"):
            client._request("tools/call", {"name": "read"}, expected_catalog=revision)
        process.stdin.write.assert_not_called()
        self.assertFalse(client._dead)
        self.assertEqual(client._pending, {})

    def test_alias_history_exhaustion_fails_closed(self):
        from blackchpok_ide import mcp_client
        client = _client("fs", "one")
        with patch.object(mcp_client, "MAX_ALIAS_HISTORY", 1):
            client.list_tools.return_value = [{"name": "two", "inputSchema": {"type": "object"}}]
            client.refresh_tools()
            self.assertEqual(client.tool_schemas(), [])
            client.list_tools.return_value = [{"name": "one", "inputSchema": {"type": "object"}}]
            client.refresh_tools()
            self.assertEqual(client.tool_schemas(), [])



class TestWorkspaceMcpGrant(unittest.TestCase):
    def setUp(self):
        import tempfile
        from pathlib import Path
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.path = self.root / ".mcp.json"
        self.path.write_text('{"mcpServers":{"fs":{"command":"python","args":["server.py"]}}}',
                             encoding="utf-8")
        self.manager = McpManager(require_workspace_grant=True)
        import os
        self.executable = self.root / ("fixture.exe" if os.name == "nt" else "fixture")
        self.executable.write_bytes((b"MZ" if os.name == "nt" else b"\x7fELF") + b"synthetic")
        self.executable.chmod(0o700)

    def config(self):
        config = self.manager.load_workspace_configs(self.root, [self.path])[0]
        config.command = str(self.executable)
        return config

    def test_strict_workspace_parser_rejects_malformed_and_duplicate_values(self):
        for source in (
            '{"fs":{"command":"python","enabled":"false"}}',
            '{"fs":{"command":"python","command":"other"}}',
            '{"fs":{"command":"python","args":"server.py"}}',
            '{"fs":{"command":"python","env":{"X":NaN}}}',
            '{"fs":{"command":"python","cwd":".."}}',
        ):
            self.path.write_text(source, encoding="utf-8")
            with self.assertRaises(McpError):
                self.config()

    def test_workspace_config_read_is_bounded(self):
        from blackchpok_ide import mcp_client
        with patch.object(mcp_client, "MAX_WORKSPACE_CONFIG_BYTES", 10):
            with self.assertRaises(McpError):
                self.config()

    def test_unapproved_or_changed_config_cannot_start_process(self):
        config = self.config()
        self.assertEqual(config.cwd, str(self.root))
        with patch("blackchpok_ide.mcp_client.McpClient.start") as start:
            with self.assertRaises(McpError):
                self.manager.add(config)
            grant = self.manager.approve_workspace(self.root, [config])
            config.args.append("changed")
            with self.assertRaises(McpError):
                self.manager.add(config, grant=grant)
            start.assert_not_called()

    def test_guardian_denial_precedes_child_launch(self):
        config = self.config()
        grant = self.manager.approve_workspace(self.root, [config])
        with patch("blackchpok_ide.guardian_launch.text_findings",
                   return_value=("amsi-unavailable",)), \
             patch("blackchpok_ide.mcp_client.McpClient.start") as start:
            with self.assertRaisesRegex(McpError, "Guardian denied"):
                self.manager.add(config, grant=grant)
            start.assert_not_called()

    def test_revoked_grant_cannot_relaunch(self):
        config = self.config()
        grant = self.manager.approve_workspace(self.root, [config])
        self.manager.revoke_workspace()
        self.assertFalse(self.manager.workspace_grant_current(grant))
        with patch("blackchpok_ide.mcp_client.McpClient.start") as start:
            with self.assertRaises(McpError):
                self.manager.add(config, grant=grant)
            start.assert_not_called()



    def test_stale_review_cannot_reauthorize_after_scope_change(self):
        config = self.config()
        epoch = self.manager.workspace_review_epoch()
        self.manager.revoke_workspace()
        with self.assertRaisesRegex(McpError, "review is stale"):
            self.manager.approve_workspace(self.root, [config], expected_epoch=epoch)
        self.assertFalse(self.manager.workspace_grant_current(epoch))

    def test_revocation_before_popen_blocks_actual_process_creation(self):
        config = self.config()
        grant = self.manager.approve_workspace(self.root, [config])
        original = McpClient.start
        def revoke_then_start(client):
            self.manager.revoke_workspace()
            return original(client)
        with patch("blackchpok_ide.guardian_launch.text_findings", return_value=()), \
             patch.object(McpClient, "start", autospec=True, side_effect=revoke_then_start), \
             patch("blackchpok_ide.mcp_client.subprocess.Popen") as spawn:
            with self.assertRaises(McpError):
                self.manager.add(config, grant=grant)
            spawn.assert_not_called()
        self.assertEqual(self.manager.watch_snapshot(), {})

    def test_blocked_launch_status_is_visible_without_child(self):
        config = self.config()
        grant = self.manager.approve_workspace(self.root, [config])
        with patch("blackchpok_ide.guardian_launch.text_findings",
                   return_value=("amsi-unavailable",)):
            result = self.manager.start_all([config], grant=grant)
        self.assertEqual(result["fs"], "запуск заблоковано")
        self.assertEqual(self.manager.status["fs"], result["fs"])
        self.assertIsNone(self.manager.get("fs"))

    def test_health_check_cannot_accept_revoked_client(self):
        client = Mock()
        client.running = True
        self.manager.servers["fs"] = client
        def reply():
            self.manager.revoke_workspace()
            return [{"name": "read", "inputSchema": {"type": "object"}}]
        client.list_tools.side_effect = reply
        self.assertFalse(self.manager.health_check("fs").ok)
        self.assertFalse(self.manager.health_check("fs").ok)
        client.list_tools.assert_called_once()



    def test_executable_change_after_review_blocks_launch(self):
        config = self.config()
        reviewed = self.manager.review_workspace_executables(self.root, [config])
        grant = self.manager.approve_workspace(self.root, [config], executables=reviewed)
        self.executable.write_bytes(self.executable.read_bytes() + b"changed")
        with patch("blackchpok_ide.guardian_launch.text_findings", return_value=()), \
             patch.object(McpClient, "start") as start:
            with self.assertRaisesRegex(McpError, "Guardian denied"):
                self.manager.add(config, grant=grant)
            start.assert_not_called()

    def test_project_path_override_and_shell_wrapper_are_rejected(self):
        config = self.config()
        config.env["PATH"] = str(self.root)
        with self.assertRaises(McpError):
            self.manager.review_workspace_executables(self.root, [config])
        config.env.clear()
        self.executable.write_bytes(b"#!/bin/sh\nexit 0")
        with self.assertRaises(McpError):
            self.manager.review_workspace_executables(self.root, [config])

    def test_binary_scan_denial_prevents_os_spawn(self):
        config = self.config()
        grant = self.manager.approve_workspace(self.root, [config])
        with patch("blackchpok_ide.guardian_launch.text_findings", return_value=()), \
             patch("blackchpok_ide.endpoint_security.scan_findings", return_value=("amsi-unavailable",)), \
             patch("blackchpok_ide.mcp_client.subprocess.Popen") as spawn:
            statuses = self.manager.start_all([config], grant=grant)
        self.assertNotEqual(statuses["fs"], "працює")
        spawn.assert_not_called()

    def test_implicit_project_executable_is_not_trusted_via_host_path(self):
        from blackchpok_ide import guardian_launch
        with patch("blackchpok_ide.guardian_launch.os.get_exec_path", return_value=[str(self.root)]):
            with self.assertRaises(PermissionError):
                guardian_launch.review_mcp_executable(self.executable.name, self.root, {})



    def test_configuration_change_after_review_denies_launch(self):
        config = self.config()
        grant = self.manager.approve_workspace(self.root, [config])
        self.path.write_text('{"changed":true}', encoding="utf-8")
        with patch("blackchpok_ide.guardian_launch.text_findings", return_value=()), \
             patch.object(McpClient, "start") as start:
            with self.assertRaisesRegex(McpError, "Guardian denied"):
                self.manager.add(config, grant=grant)
            start.assert_not_called()

    def test_executable_change_during_binary_scan_denies_launch(self):
        from blackchpok_ide import guardian_launch
        review = self.manager.review_workspace_executables(self.root, [self.config()])["fs"]
        def scan(_data):
            self.executable.write_bytes(self.executable.read_bytes() + b"changed")
            return ()
        with patch("blackchpok_ide.endpoint_security.scan_findings", side_effect=scan):
            self.assertFalse(guardian_launch.mcp_executable_current(review, scan=True))

    def test_source_changed_between_parse_and_executable_review_is_denied(self):
        config = self.config()
        self.path.write_text('{"different":true}', encoding="utf-8")
        with self.assertRaises(McpError):
            self.manager.review_workspace_executables(self.root, [config])

    def test_persisted_config_cannot_reconstruct_parser_evidence(self):
        config = self.config()
        persisted = config.to_dict()
        persisted["source_sha256"] = config.source_sha256
        restored = McpServerConfig.from_dict(persisted)
        self.assertFalse(restored.source_sha256)
        with self.assertRaises(McpError):
            self.manager.approve_workspace(self.root, [restored])

    def test_parser_rejects_case_colliding_env_and_nonfinite_metadata(self):
        for source in (
            '{"fs":{"command":"fixture","env":{"Option":"one","OPTION":"two"}}}',
            '{"mcpServers":{"fs":{"command":"fixture"}},"metadata":1e999}',
        ):
            self.path.write_text(source, encoding="utf-8")
            with self.assertRaises(McpError):
                self.manager.load_workspace_configs(self.root, [self.path])

    def test_approval_rejects_changed_launch_values(self):
        config = self.config()
        reviewed = self.manager.review_workspace_executables(self.root, [config])
        config.args.append("different-argument")
        with self.assertRaisesRegex(McpError, "does not match"):
            self.manager.approve_workspace(self.root, [config], executables=reviewed)
        config.args.pop()
        config.env["FIXTURE_SETTING"] = "different-value"
        with self.assertRaisesRegex(McpError, "does not match"):
            self.manager.approve_workspace(self.root, [config], executables=reviewed)

    def test_replaced_working_directory_denies_launch(self):
        from blackchpok_ide import guardian_launch
        cwd = self.root / "work"
        cwd.mkdir()
        config = self.config()
        config.cwd = str(cwd)
        review = self.manager.review_workspace_executables(self.root, [config])["fs"]
        self.assertTrue(guardian_launch.mcp_executable_current(review))
        grant = self.manager.approve_workspace(self.root, [config], executables={"fs": review})
        cwd.rename(self.root / "old-work")
        cwd.mkdir()
        self.assertFalse(guardian_launch.mcp_executable_current(review))
        with patch("blackchpok_ide.guardian_launch.text_findings", return_value=()), \
             patch("blackchpok_ide.mcp_client.subprocess.Popen") as spawn:
            with self.assertRaisesRegex(McpError, "Guardian denied"):
                self.manager.add(config, grant=grant)
            spawn.assert_not_called()

    def test_working_directory_replaced_during_scan_denies_spawn(self):
        from blackchpok_ide import guardian_launch
        cwd = self.root / "work"
        cwd.mkdir()
        config = self.config()
        config.cwd = str(cwd)
        review = self.manager.review_workspace_executables(self.root, [config])["fs"]
        def scan(_data):
            cwd.rename(self.root / "old-work")
            cwd.mkdir()
            return ()
        with patch("blackchpok_ide.endpoint_security.scan_findings", side_effect=scan):
            self.assertFalse(guardian_launch.mcp_executable_current(review, scan=True))

    def test_direct_python_script_review_requires_exact_local_file(self):
        import os
        from blackchpok_ide import guardian_launch
        python = self.root / ("python.exe" if os.name == "nt" else "python")
        python.write_bytes(self.executable.read_bytes())
        python.chmod(0o700)
        script = self.root / "server.py"
        script.write_text("print('fixture')", encoding="utf-8")
        review = guardian_launch.review_mcp_executable(
            str(python), self.root, {}, args=("-u", "server.py"), cwd=str(self.root))
        self.assertEqual(review.inputs[0].path, script)
        self.assertTrue(guardian_launch.mcp_executable_current(review))
        script.write_text("print('modified')", encoding="utf-8")
        self.assertFalse(guardian_launch.mcp_executable_current(review))
        for args in (("-c", "pass"), ("-m", "fixture"), ("missing.py",)):
            with self.assertRaises((OSError, ValueError, RuntimeError)):
                guardian_launch.review_mcp_executable(
                    str(python), self.root, {}, args=args, cwd=str(self.root))



class TestMcpWatchHealth(unittest.TestCase):
    def fixture(self):
        from blackchpok_ide.mcp_watch import Watcher
        manager = Mock()
        client = _client("fs", "read")
        client._process = Mock()
        client._process.poll.return_value = None
        client._initialized = True
        manager.watch_snapshot.return_value = {"fs": client}
        return Watcher(manager), manager, client

    def test_health_refresh_updates_catalog_without_unchanged_revision_churn(self):
        watcher, manager, client = self.fixture()
        original = client._catalog_revision
        self.assertEqual(watcher.check_once().healthy, 1)
        self.assertEqual(client._catalog_revision, original)
        client.list_tools.return_value = [{"name": "other", "inputSchema": {"type": "object"}}]
        self.assertEqual(watcher.check_once().healthy, 1)
        self.assertIsNone(client.resolve_tool_name(client.full_tool_name("read")))
        self.assertEqual(client.resolve_tool_name(client.full_tool_name("other")), "other")
        manager.restart_if_current.assert_not_called()

    def test_malformed_schema_clears_catalog_before_recovery(self):
        watcher, manager, client = self.fixture()
        client.list_tools.return_value = [{"name": "read", "inputSchema": {"properties": []}}]
        with patch.object(watcher, "_recover", return_value=(client, False)):
            self.assertEqual(watcher.check_once().failed, ["fs"])
        self.assertEqual(client.tool_schemas(), [])
        self.assertFalse(watcher.report()[0].ok)

    def test_stale_health_is_not_published_and_cannot_restart(self):
        watcher, manager, client = self.fixture()
        self.assertEqual(watcher.check_once().healthy, 1)
        replacement = _client("fs", "other")
        def changed(**_kwargs):
            manager.watch_snapshot.return_value = {"fs": replacement}
            return [{"name": "read", "inputSchema": {"type": "object"}}]
        client.list_tools.side_effect = changed
        self.assertEqual(watcher.check_once().skipped, ["fs"])
        self.assertEqual(watcher.report(), [])
        manager.restart_if_current.assert_not_called()

    def test_failed_replacement_keeps_retry_counter(self):
        from blackchpok_ide import mcp_watch
        watcher, manager, client = self.fixture()
        client._initialized = False
        replacement = _client("fs", "read")
        def replace(*_args):
            manager.watch_snapshot.return_value = {"fs": replacement}
            return replacement
        manager.restart_if_current.side_effect = replace
        with patch.object(mcp_watch, "BACKOFF", (0.0, 0.0, 0.0)), \
             patch.object(mcp_watch, "SUSPECT_SECONDS", 0.0):
            self.assertEqual(watcher.check_once().failed, ["fs"])
            self.assertEqual(watcher.report()[0].restarts, 1)
            self.assertEqual(watcher.check_once().failed, ["fs"])
            self.assertEqual(watcher.report()[0].restarts, 2)

    def test_report_returns_copy_and_hides_stopped_results(self):
        watcher, _, _ = self.fixture()
        watcher.check_once()
        watcher.report()[0].ok = False
        self.assertTrue(watcher.report()[0].ok)
        watcher.stop()
        self.assertEqual(watcher.report(), [])



class TestMcpTurnRoutes(unittest.TestCase):
    def running_client(self, server="fs", name="read"):
        client = _client(server, name)
        client._process = Mock()
        client._process.poll.return_value = None
        client._initialized = True
        return client

    def test_bound_route_cannot_move_to_replacement_client(self):
        manager = McpManager()
        first = self.running_client()
        second = self.running_client()
        manager.servers["fs"] = first
        route = manager.capture_turn_routes()[first.full_tool_name("read")]
        manager.servers["fs"] = second
        self.assertFalse(manager.call_bound(route, {})[0])
        first.call_tool.assert_not_called()
        second.call_tool.assert_not_called()

    def test_bound_route_rejects_catalog_change_and_collision(self):
        manager = McpManager()
        first = self.running_client("a-b")
        manager.servers["a-b"] = first
        route = manager.capture_turn_routes()[first.full_tool_name("read")]
        manager.servers["a_b"] = self.running_client("a_b")
        self.assertFalse(manager.call_bound(route, {})[0])
        manager.servers.pop("a_b")
        first.list_tools.return_value = [{"name": "read", "inputSchema": {
            "type": "object", "properties": {"new": {"type": "string"}}}}]
        first.refresh_tools()
        self.assertFalse(manager.call_bound(route, {})[0])
        first.call_tool.assert_not_called()

    def test_revocation_while_waiting_for_writer_prevents_dispatch(self):
        manager = McpManager()
        client = self.running_client()
        manager.servers["fs"] = client
        route = manager.capture_turn_routes()[client.full_tool_name("read")]
        del client.call_tool
        lock = client._write_lock
        class ChangingLock:
            def acquire(self, **kwargs):
                manager.revoke_workspace()
                return lock.acquire(**kwargs)
            def release(self):
                lock.release()
        client._write_lock = ChangingLock()
        self.assertFalse(manager.call_bound(route, {})[0])
        client._process.stdin.write.assert_not_called()
        self.assertEqual(client._pending, {})

    def test_bound_route_dispatches_only_exact_raw_name(self):
        manager = McpManager()
        client = self.running_client("fs", "read-file")
        manager.servers["fs"] = client
        route = manager.capture_turn_routes()[client.full_tool_name("read-file")]
        self.assertTrue(manager.call_bound(route, {"path": "fixture"})[0])
        args, kwargs = client.call_tool.call_args
        self.assertEqual(args, ("read-file", {"path": "fixture"}))
        self.assertIs(kwargs["expected_process"], client._process)
        self.assertTrue(kwargs["admission"]())
        manager.revoke_workspace()
        self.assertFalse(kwargs["admission"]())

    def test_agent_cannot_dispatch_tool_absent_from_turn_catalog(self):
        from blackchpok_ide.agent import AgentRunner
        runner = AgentRunner.__new__(AgentRunner)
        runner.mcp_manager = Mock()
        runner._mcp_turn_routes = {}
        result = runner._dispatch_tool("mcp__fs__read", {})
        self.assertFalse(result.ok)
        runner.mcp_manager.call_bound.assert_not_called()



class TestMcpTransportRetirement(unittest.TestCase):
    def exited_client(self):
        client = McpClient(McpServerConfig(name="fs", command="python"))
        child = Mock()
        child.poll.return_value = 0
        client._process = child
        return client, child

    def test_exited_child_with_live_reader_keeps_ownership(self):
        from blackchpok_ide.mcp_client import _stop_client_with_timeout
        client, child = self.exited_client()
        reader = Mock()
        reader.is_alive.return_value = True
        client._threads = [reader]
        self.assertFalse(_stop_client_with_timeout(client, 2))
        self.assertIs(client._process, child)
        self.assertEqual(client._threads, [reader])
        self.assertFalse(client.transport_retired)
        with patch("blackchpok_ide.mcp_client.subprocess.Popen") as spawn:
            with self.assertRaisesRegex(McpError, "transport has not retired"):
                client.start()
            spawn.assert_not_called()
        child.stdout.close.assert_not_called()
        reader.is_alive.return_value = False
        self.assertTrue(_stop_client_with_timeout(client, 2))
        self.assertTrue(client.transport_retired)
        child.stdout.close.assert_called_once()

    def test_exited_child_with_writer_cannot_be_replaced(self):
        client, child = self.exited_client()
        client._write_lock.acquire()
        try:
            client.stop()
            self.assertFalse(client.transport_retired)
            self.assertIs(client._process, child)
            child.stdin.close.assert_not_called()
        finally:
            client._write_lock.release()
        client.stop()
        self.assertTrue(client.transport_retired)
        child.stdin.close.assert_called_once()

    def test_manager_retains_exited_but_unretired_transport(self):
        manager = McpManager()
        client, child = self.exited_client()
        manager.servers["fs"] = client
        reader = Mock()
        reader.is_alive.return_value = True
        client._threads = [reader]
        self.assertFalse(manager.remove("fs"))
        self.assertIs(manager.get("fs"), client)
        self.assertEqual(manager.watch_snapshot(), {})
        reader.is_alive.return_value = False
        self.assertTrue(manager.remove("fs"))
        self.assertIsNone(manager.get("fs"))



class TestMcpResponseAdmission(unittest.TestCase):
    def test_reply_from_retired_process_is_not_confirmed(self):
        client = McpClient(McpServerConfig(name="fs"))
        process = Mock()
        process.poll.return_value = None
        client._process = process
        def reply(payload, **kwargs):
            client._handle_line('{"jsonrpc":"2.0","id":%d,"result":{}}' % payload["id"],
                                process=process)
            client._set_dead("revoked", expected_process=process)
        with patch.object(client, "_write", side_effect=reply):
            with self.assertRaisesRegex(McpError, "outcome unconfirmed"):
                client._request("tools/call")
        self.assertEqual(client._pending, {})

    def test_revoked_turn_cannot_confirm_already_received_reply(self):
        client = McpClient(McpServerConfig(name="fs"))
        process = Mock()
        process.poll.return_value = None
        client._process = process
        allowed = [True]
        def reply(payload, **kwargs):
            client._handle_line('{"jsonrpc":"2.0","id":%d,"result":{}}' % payload["id"],
                                process=process)
            allowed[0] = False
        with patch.object(client, "_write", side_effect=reply):
            with self.assertRaisesRegex(McpError, "outcome unconfirmed"):
                client._request("tools/call", admission=lambda: allowed[0])
        self.assertEqual(client._pending, {})



if __name__ == "__main__":
    unittest.main()
