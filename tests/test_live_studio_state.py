"""Headless regression tests for truthful, bounded Studio session outcomes."""
import unittest

from blackchpok_ide.codemesh_mixed_coordinator import MixedCoordinator
from blackchpok_ide.codemesh_session import MeshSession
from blackchpok_ide.live_studio_state import MAX_ROWS, mixed_snapshot


class LiveStudioStateTests(unittest.TestCase):
    def test_actual_session_exception_preserves_error_without_graph(self):
        coordinator = object.__new__(MixedCoordinator)
        def fail(**kwargs):
            raise RuntimeError("synthetic private error")
        coordinator.tick = fail
        session = MeshSession(coordinator)
        session._loop()
        report = session.snapshot()
        self.assertEqual(report["state"], "error")
        self.assertNotIn("studio_nodes", report)
        snapshot = mixed_snapshot(report)
        self.assertEqual(snapshot.state, "error")
        self.assertIsNone(snapshot.total)
        self.assertEqual(snapshot.nodes, ())
        self.assertIsNone(snapshot.quote_micro)
        self.assertNotIn("private error", repr(snapshot))

    def test_empty_projection_never_claims_verified_work(self):
        for state in ("idle", "verified", "mixed_claims_complete"):
            with self.subTest(state=state):
                result = mixed_snapshot({"state": state})
                self.assertEqual(result.state, "unavailable")
                self.assertIsNone(result.total)
        for state in ("stopped", "blocked", "paused", "canceled", "rejected"):
            with self.subTest(state=state):
                self.assertEqual(mixed_snapshot({"state": state}).state, state)

    def test_cancel_confirmation_is_explicit_and_bounded(self):
        report = {"state": "canceled",
                  "studio_nodes": ((1, "code", "canceled", 1, ()),)}
        self.assertIsNone(mixed_snapshot(report).remote_cancel_unconfirmed)
        for count in (0, 2, MAX_ROWS*8):
            with self.subTest(count=count):
                snapshot = mixed_snapshot(dict(report, remote_cancel_unconfirmed=count))
                self.assertEqual(snapshot.state, "canceled")
                self.assertEqual(snapshot.remote_cancel_unconfirmed, count)
                self.assertEqual(snapshot.done, 0)
        for count in (-1, MAX_ROWS*8+1, True, "0", None):
            with self.subTest(invalid=count):
                with self.assertRaises(ValueError):
                    mixed_snapshot(dict(report, remote_cancel_unconfirmed=count))
        self.assertIsNone(mixed_snapshot(dict(report, state="stopped",
                              remote_cancel_unconfirmed=0)).remote_cancel_unconfirmed)

    def test_non_string_node_identifiers_fail_closed(self):
        for row in ((1, [], "leased", 1, ()), (1, "code", {}, 1, ())):
            with self.subTest(row=row):
                with self.assertRaises(ValueError):
                    mixed_snapshot({"studio_nodes": (row,)})
