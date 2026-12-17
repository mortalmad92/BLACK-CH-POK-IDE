"""Desktop session contracts. Synthetic targets; no real user data."""
import os
import threading
import unittest
from types import SimpleNamespace
from unittest.mock import Mock, patch

from blackchpok_ide.computer_use import DesktopError, DesktopSession, Node, Snapshot


class Backend:
    def __init__(self):
        self.node = Node((1,), "Edit", "Synthetic field", True, False, (0, 0, 10, 10))
        self.calls = 0
    def bind(self, choice):
        return choice
    def inspect(self, binding):
        return Snapshot((self.node,))
    def perform(self, binding, node, action, text, direction, guard):
        guard()
        if node != self.node:
            raise DesktopError("changed")
        self.calls += 1
        return "observed", self.inspect(binding)
    def screenshot(self, binding):
        return b"\x89PNG\r\n\x1a\nsynthetic"


class DesktopTests(unittest.TestCase):
    def setUp(self):
        self.backend = Backend()
        self.scope = ("chat", "project", "native")
        self.approve = Mock(return_value=True)
        self.approve_image = Mock(return_value=True)
        self.session = DesktopSession(self.backend, lambda: self.scope, self.approve,
                                      approve_image=self.approve_image)
        self.addCleanup(self.session.stop)

    def grant(self):
        lease = self.session.begin_grant()
        self.session.activate(lease, "synthetic")

    def observe(self):
        return self.session.execute("computer_observe", {})

    def action(self, snap, **kwargs):
        return self.session.execute("computer_action", {"revision": snap["revision"],
            "element": snap["nodes"][0]["id"], "action": "click", **kwargs})

    def test_no_grant_no_control(self):
        with self.assertRaises(DesktopError):
            self.observe()

    def test_approval_and_fresh_revision(self):
        self.grant()
        snap = self.observe()
        out = self.action(snap)
        self.assertEqual(out["verification"], "observed")
        self.assertNotEqual(snap["revision"], out["revision"])
        self.assertEqual(self.backend.calls, 1)
        with self.assertRaises(DesktopError):
            self.action(snap)

    def test_denial_and_scope_change(self):
        self.grant()
        snap = self.observe()
        self.approve.return_value = False
        with self.assertRaises(DesktopError):
            self.action(snap)
        self.assertEqual(self.backend.calls, 0)
        self.scope = ("another-chat", "project", "native")
        with self.assertRaises(DesktopError):
            self.observe()

    def test_revocation_is_latched_until_explicit_stop(self):
        self.grant()
        self.scope = ("different", "project", "native")
        self.assertEqual(self.session.status()["state"], "revoked")
        self.scope = ("chat", "project", "native")
        self.assertEqual(self.session.status()["state"], "revoked")
        with self.assertRaises(DesktopError):
            self.observe()
        self.session.stop()
        self.assertEqual(self.session.status()["state"], "stopped")
        self.grant()
        self.assertEqual(self.session.status()["state"], "active")

    def test_stop_during_approval(self):
        self.grant()
        snap = self.observe()
        def stop(_):
            self.session.stop()
            return True
        self.approve.side_effect = stop
        with self.assertRaises(DesktopError):
            self.action(snap)
        self.assertEqual(self.backend.calls, 0)

    def test_password_and_journal(self):
        self.backend.node = Node((1,), "Edit", "test-secret", True, True, (0,0,10,10))
        self.grant()
        snap = self.observe()
        self.assertEqual(snap["nodes"][0]["label"], "[protected]")
        with self.assertRaises(DesktopError):
            self.action(snap)
        with self.assertRaises(DesktopError):
            self.session.execute("computer_screenshot", {})
        self.assertNotIn("test-secret", repr(self.session.journal()))

    def test_guardian_blocks_text_without_dispatch(self):
        self.grant()
        snap = self.observe()
        with patch("blackchpok_ide.computer_use.guardian_launch.text_findings", return_value=("blocked",)):
            with self.assertRaises(DesktopError):
                self.session.execute("computer_action", {"revision": snap["revision"],
                    "element": snap["nodes"][0]["id"], "action": "type", "text": "synthetic"})
        self.assertEqual(self.backend.calls, 0)
        self.assertNotIn("synthetic", repr(self.session.journal()))

    def test_amsi_unavailable_denies_input_even_with_human_approval(self):
        from blackchpok_ide import endpoint_security
        self.grant()
        snap = self.observe()
        with patch.object(endpoint_security.sys, "platform", "win32"), \
             patch.object(endpoint_security, "_amsi_result", side_effect=OSError("synthetic scanner unavailable")):
            with self.assertRaisesRegex(DesktopError, "AMSI unavailable"):
                self.session.execute("computer_action", {"revision": snap["revision"],
                    "element": snap["nodes"][0]["id"], "action": "type", "text": "synthetic"})
        self.assertEqual(self.backend.calls, 0)
        self.assertEqual(self.approve.call_count, 1)  # observation only
        self.assertNotIn("synthetic", repr(self.session.journal()))

    def test_native_literal_route_requires_exact_target_and_human_approval(self):
        self.backend.restricted_text_target = Mock(return_value=True)
        self.backend.perform_restricted_text = Mock(side_effect=lambda binding, node, text, guard:
            self.backend.perform(binding, node, "type", text, "", guard))
        self.grant()
        snap = self.observe()
        with patch("blackchpok_ide.computer_use.guardian_launch.text_findings",
                   return_value=("amsi-unavailable",)):
            self.approve.return_value = False
            with self.assertRaises(DesktopError):
                self.action(snap, action="type", text="Synthetic content")
            self.backend.perform_restricted_text.assert_not_called()
            self.approve.return_value = True
            snap = self.observe()
            result = self.action(snap, action="type", text="Тест 123")
            self.assertEqual(result["protection"], "guardian-native-restricted")
            self.assertEqual(self.session.status()["protection"], "restricted")
            self.assertEqual(self.backend.calls, 1)
            self.assertIn("AMSI unavailable", self.approve.call_args.args[0])
        self.assertNotIn("Тест 123", repr(self.session.journal()))

    def test_native_literal_denies_scripts_and_untrusted_targets(self):
        self.backend.restricted_text_target = Mock(return_value=False)
        self.backend.perform_restricted_text = Mock()
        self.grant()
        with patch("blackchpok_ide.computer_use.guardian_launch.text_findings",
                   return_value=("amsi-unavailable",)):
            for text in ("ordinary text", "echo & example", "https://example.invalid", "a\\b"):
                snap = self.observe()
                with self.assertRaises(DesktopError):
                    self.action(snap, action="type", text=text)
        self.backend.perform_restricted_text.assert_not_called()
        self.assertEqual(self.backend.calls, 0)

    def test_restricted_editor_requires_system_path_class_and_identity(self):
        from dataclasses import replace
        from blackchpok_ide import computer_use_windows as win
        editor = win.Choice(10, 20, "created", "notepad.exe", "Editor", False,
                            r"C:\Windows\System32\notepad.exe")
        binding = win.Binding(editor, (1,))
        backend = win.WindowsBackend()
        api = SimpleNamespace(GetSystemDirectory=lambda: r"C:\Windows\System32")
        gui = SimpleNamespace(GetClassName=Mock(return_value="Notepad"))
        node = self.backend.node
        with patch.dict("sys.modules", {"win32api": api, "win32gui": gui}), \
                patch.object(win, "_identity", return_value=editor) as identity, \
                patch.object(backend, "_root") as root:
            self.assertTrue(backend.restricted_text_target(binding, node))
            root.assert_called_once_with(binding)
            for changed in (replace(editor, image_path=r"C:\Temp\notepad.exe"),
                            replace(editor, created="new"), replace(editor, browser=True),
                            replace(editor, executable="cmd.exe")):
                identity.return_value = changed
                self.assertFalse(backend.restricted_text_target(binding, node))
            identity.return_value = editor
            gui.GetClassName.return_value = "OtherWindow"
            self.assertFalse(backend.restricted_text_target(binding, node))
            gui.GetClassName.return_value = "Notepad"
            self.assertFalse(backend.restricted_text_target(binding, replace(node, password=True)))

    def test_manual_input_block_is_not_reported_as_completed(self):
        from blackchpok_ide.computer_use import DesktopManualInput
        from blackchpok_ide.computer_use_agent import run
        session = Mock()
        session.execute.side_effect = DesktopManualInput("fixture")
        response = SimpleNamespace(finish_reason="tool_calls", content="", tool_calls=[
            {"function":{"name":"computer_action","arguments":'{"action":"type","text":"fixture"}'}}])
        notify = Mock()
        outcome = run("Synthetic task", session, lambda: None, lambda *args: response, Mock(), notify)
        self.assertFalse(outcome.ok)
        self.assertIn("manually", outcome.summary)
        notify.assert_called_once_with("computer_action", False)

    def test_changed_element_not_executed(self):
        self.grant()
        snap = self.observe()
        self.backend.node = Node((1,), "Edit", "changed", True, False, (0,0,10,10))
        with self.assertRaises(DesktopError):
            self.action(snap)
        self.assertEqual(self.backend.calls, 0)

    def test_cancel_pending_grant(self):
        lease = self.session.begin_grant()
        self.session.stop()
        with self.assertRaises(DesktopError):
            self.session.activate(lease, "synthetic")

    def test_screenshot_requires_exact_preview_and_never_writes_file(self):
        self.grant()
        result = self.session.execute("computer_screenshot", {})
        self.assertEqual(result["image"], self.backend.screenshot("synthetic"))
        self.approve_image.assert_called_once_with(result["image"])
        self.approve_image.return_value = False
        with self.assertRaises(DesktopError):
            self.session.execute("computer_screenshot", {})
        self.assertNotIn("synthetic", repr(self.session.journal()))

    def test_revocation_during_image_review(self):
        self.grant()
        def revoke(_raw):
            self.session.stop()
            return True
        self.approve_image.side_effect = revoke
        with self.assertRaises(DesktopError):
            self.session.execute("computer_screenshot", {})

    def test_desktop_permissions_require_full(self):
        from blackchpok_ide import permissions
        for name in ("computer_observe", "computer_screenshot", "computer_action"):
            for mode in (permissions.READ_ONLY, permissions.WORKSPACE):
                self.assertFalse(permissions.check_tool(name, {}, mode=mode).allowed)
            self.assertTrue(permissions.check_tool(name, {}, mode=permissions.FULL).allowed)


class DesktopAgentTests(unittest.TestCase):
    def test_normal_start_cannot_consume_desktop_grant(self):
        from blackchpok_ide.agent import AgentRunner
        for state in ("active", "selecting", "revoked"):
            runner = AgentRunner.__new__(AgentRunner)
            runner._thread = None
            runner.desktop_session = Mock()
            runner.desktop_session.status.return_value = {"state": state}
            runner.events = Mock()
            self.assertFalse(runner.start("ordinary request"))
            self.assertFalse(runner.busy)

    def test_desktop_start_cannot_run_without_explicit_grant(self):
        from blackchpok_ide.agent import AgentRunner
        runner = AgentRunner.__new__(AgentRunner)
        runner._thread = None
        runner.desktop_session = Mock()
        runner.desktop_session.status.return_value = {"state": "stopped"}
        self.assertFalse(runner.start_desktop("synthetic", Mock()))
        self.assertFalse(runner.busy)

    def response(self, name=None, raw="{}", *, reason="tool_calls"):
        return SimpleNamespace(finish_reason=reason,
            content="Observed state" if name is None else "",
            tool_calls=[] if name is None else [
                {"function": {"name": name, "arguments": raw}}])

    def test_private_loop_rejects_other_tools_and_duplicate_keys(self):
        from blackchpok_ide.computer_use_agent import run, DesktopTurnError
        for response in (self.response("run_command", '{"command":"echo synthetic"}'),
                         self.response("computer_action", '{"action":"click","action":"type"}')):
            session = Mock()
            with self.assertRaises(DesktopTurnError):
                run("Synthetic task", session, lambda: None,
                    lambda _m, _s: response, Mock(), Mock())
            session.execute.assert_not_called()

    def test_private_loop_observe_action_and_only_desktop_schemas(self):
        from blackchpok_ide.computer_use_agent import run
        session = Mock()
        session.execute.side_effect = [
            {"revision": "r", "nodes": [{"id": "e"}], "notice": "UNTRUSTED"},
            {"revision": "s", "nodes": [], "verification": "invoked; state changed"},
        ]
        responses = iter((self.response("computer_observe"),
            self.response("computer_action", '{"revision":"r","element":"e","action":"click"}'),
            self.response(reason="stop")))
        def ask(messages, schemas):
            self.assertEqual({s["function"]["name"] for s in schemas},
                             {"computer_observe", "computer_action", "computer_screenshot"})
            self.assertIn("UNTRUSTED DATA", messages[0]["content"])
            return next(responses)
        outcome = run("Synthetic task", session, lambda: None, ask, Mock(), Mock())
        self.assertTrue(outcome.ok)
        self.assertEqual(session.execute.call_count, 2)

    def test_desktop_text_protocol_uses_same_host_dispatch(self):
        from blackchpok_ide.computer_use_agent import run
        session = Mock()
        session.execute.return_value = {"revision": "r", "nodes": []}
        replies = iter(('{"name":"computer_observe","arguments":{}}',
                        '{"summary":"Observed state"}'))
        def ask(messages, tools):
            self.assertIsNone(tools)
            if len(messages) > 2:
                self.assertIn("UNTRUSTED TOOL RESULT", messages[-1]["content"])
            return SimpleNamespace(finish_reason="stop", tool_calls=[], content=next(replies))
        self.assertTrue(run("Fixture", session, lambda: None, ask, Mock(), Mock(),
                            native_tools=False, vision=False).ok)
        session.execute.assert_called_once_with("computer_observe", {})

    def test_desktop_text_protocol_rejects_ambiguous_or_forbidden_calls(self):
        from blackchpok_ide.computer_use_agent import run, DesktopTurnError
        for body in ('{"name":"computer_observe","name":"computer_action","arguments":{}}',
                     '{"name":"run_command","arguments":{}}',
                     '{"name":"computer_screenshot","arguments":{}}',
                     'prefix {"name":"computer_observe","arguments":{}}'):
            session = Mock()
            response = SimpleNamespace(finish_reason="stop", tool_calls=[], content=body)
            with self.assertRaises(DesktopTurnError):
                run("Fixture", session, lambda: None, lambda *_: response, Mock(), Mock(),
                    native_tools=False, vision=False)
            session.execute.assert_not_called()

    def test_unverified_click_cannot_be_repeated_or_reported_as_success(self):
        from blackchpok_ide.computer_use_agent import run
        for verification in ("invoked; state unchanged", "", None):
            session = Mock()
            session.execute.side_effect = [
                {"revision": "r", "nodes": [{"id": "e"}]},
                {"revision": "s", "nodes": [], "verification": verification}]
            replies = iter((self.response("computer_observe"),
                self.response("computer_action", '{"revision":"r","element":"e","action":"click"}')))
            ask = Mock(side_effect=lambda *_: next(replies))
            notify = Mock()
            result = run("Fixture", session, lambda: None, ask, Mock(), notify)
            self.assertFalse(result.ok)
            self.assertEqual(ask.call_count, 2)
            self.assertEqual(session.execute.call_count, 2)
            notify.assert_called_with("computer_action", False)

    def test_incomplete_model_reply_has_no_effect(self):
        from blackchpok_ide.computer_use_agent import run, DesktopTurnError
        session = Mock()
        with self.assertRaises(DesktopTurnError):
            run("Synthetic task", session, lambda: None,
                lambda _m, _s: self.response("computer_observe", reason="length"), Mock(), Mock())
        session.execute.assert_not_called()

    def test_image_passes_only_as_ephemeral_inline_data(self):
        from blackchpok_ide.computer_use_agent import run, image_parts
        session = Mock()
        session.execute.return_value = {"image": b"synthetic", "notice": "UNTRUSTED"}
        requests = []
        responses = iter((self.response("computer_screenshot"), self.response(reason="stop")))
        def ask(messages, schemas):
            requests.append(messages)
            return next(responses)
        self.assertTrue(run("Synthetic image", session, lambda: None, ask, image_parts, Mock()).ok)
        self.assertIn("data:image/png;base64,", str(requests[1]))
        self.assertNotIn("b'synthetic'", str(requests[1]))


@unittest.skipUnless(os.name == "nt" and os.environ.get("BLACKCHPOK_WINDOWS_DESKTOP_SMOKE") == "1",
                     "explicit real Windows desktop smoke gate")
class WindowsDesktopSmoke(unittest.TestCase):
    def test_actual_endpoint_scans_text_and_buffer(self):
        from blackchpok_ide import endpoint_security
        self.assertEqual(endpoint_security.scan_findings("BlackChpok synthetic scan probe"), (),
                         "Real AMSI text provider unavailable; restore endpoint protection")
        self.assertEqual(endpoint_security.scan_findings(b"BlackChpok synthetic buffer probe"), (),
                         "Real AMSI buffer provider unavailable; restore endpoint protection")

    def test_native_fixture_observe_type_click_scroll_and_capture(self):
        import subprocess
        import sys
        import time
        from pathlib import Path
        from blackchpok_ide.computer_use_windows import WindowsBackend, choices
        fixture = Path(__file__).parent / "fixtures" / "windows_desktop_fixture.py"
        process = subprocess.Popen([sys.executable, str(fixture)],
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.addCleanup(lambda: process.wait(timeout=10))
        self.addCleanup(process.terminate)
        deadline = time.monotonic() + 20
        choice = None
        while time.monotonic() < deadline:
            if process.poll() is not None:
                self.fail("Synthetic fixture exited before showing a window")
            choice = next((c for c in choices() if c.pid == process.pid
                           and c.title == "BlackChpok Synthetic Desktop Fixture"), None)
            if choice:
                break
            time.sleep(0.25)
        self.assertIsNotNone(choice, "Windows interactive desktop / fixture unavailable")
        service = DesktopSession(WindowsBackend(), lambda: ("synthetic",),
                                 lambda _description: True, approve_image=lambda _raw: True)
        self.addCleanup(service.stop)
        service.activate(service.begin_grant(), choice)
        snapshot = service.execute("computer_observe", {})
        self.assertTrue(snapshot["complete"])
        def action(snapshot, role, verb, label=None, **kwargs):
            node = next((n for n in snapshot["nodes"] if n["role"] == role
                         and n["enabled"] and (label is None or n["label"] == label)), None)
            self.assertIsNotNone(node, f"Required native UIA role unavailable: {role}")
            return service.execute("computer_action", {
                "revision": snapshot["revision"], "element": node["id"],
                "action": verb, **kwargs})
        snapshot = action(snapshot, "Edit", "type", text="Synthetic content")
        self.assertEqual(snapshot["verification"], "value verified")
        snapshot = action(snapshot, "Button", "click", label="Apply")
        for _ in range(10):
            if any(n["label"] == "Applied synthetic content" for n in snapshot["nodes"]):
                break
            time.sleep(0.15)
            snapshot = service.execute("computer_observe", {})
        self.assertTrue(any(n["label"] == "Applied synthetic content" for n in snapshot["nodes"]))
        snapshot = action(snapshot, "List", "scroll", direction="down")
        self.assertEqual(snapshot["verification"], "scroll changed")
        capture = service.execute("computer_screenshot", {})
        self.assertTrue(capture["image"].startswith(b"\x89PNG\r\n\x1a\n"))
        service.stop()
        with self.assertRaises(DesktopError):
            service.execute("computer_observe", {})


if __name__ == "__main__":
    unittest.main()
