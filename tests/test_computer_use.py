"""Desktop session contracts. Synthetic targets; no real user data."""
import threading
import unittest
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
        return b"synthetic"


class DesktopTests(unittest.TestCase):
    def setUp(self):
        self.backend = Backend()
        self.scope = ("chat", "project", "native")
        self.approve = Mock(return_value=True)
        self.session = DesktopSession(self.backend, lambda: self.scope, self.approve)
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

    def test_screenshot_requires_approval_and_cleanup(self):
        self.grant()
        from pathlib import Path
        result = self.session.execute("computer_screenshot", {})
        path = Path(result["image"])
        self.assertTrue(path.exists())
        self.session.stop()
        self.assertFalse(path.exists())


if __name__ == "__main__":
    unittest.main()
