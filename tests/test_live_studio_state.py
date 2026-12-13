"""Headless regression tests for truthful, bounded Studio session outcomes."""
import unittest
from types import SimpleNamespace

from blackchpok_ide import queue_engine as q
from blackchpok_ide.codemesh_mixed_coordinator import MixedCoordinator
from blackchpok_ide.codemesh_session import MeshSession
from blackchpok_ide.live_studio_state import (
    MAX_OPERATION_COUNT, MAX_ROWS, local_snapshot, mixed_snapshot, operation_snapshot,
)


class LiveStudioStateTests(unittest.TestCase):
    def test_code_session_totals_are_bounded_and_do_not_create_nodes(self):
        from blackchpok_ide.live_studio_state import code_snapshot
        report = dict(total=4, counts=dict(verified=1, leased=2, rejected=1),
                      state="waiting", quote_committed_micro=4, secret="private")
        view = code_snapshot(report)
        self.assertEqual((view.total, view.done, view.active, view.failed), (4, 1, 2, 1))
        self.assertEqual(view.nodes, ())
        self.assertIsNone(view.quote_micro)
        self.assertNotIn("private", repr(view))
        self.assertEqual(code_snapshot(dict(state="error")).state, "error")
        self.assertEqual(code_snapshot(dict(report, canceled=True)).state, "canceled")
        for invalid in (dict(total=True), dict(total=2049), dict(counts={"verified": True}),
                        dict(counts={"missing": 5}), dict(counts={"unknown": 4}),
                        dict(state="pieces_verified")):
            with self.assertRaises(ValueError):
                code_snapshot(dict(report, **invalid))

    def test_cached_receipts_are_chat_scoped_and_do_not_complete_a_task(self):
        recovering = q.QueueTask("private task text", chat_id="one", status=q.PENDING,
                                recovery_required=True)
        recovering.operation_summary = {"status": "available", "pending": 1,
                                        "confirmed": 3, "uncertain": 2,
                                        "private_path": "never displayed"}
        other = q.QueueTask("other private task", chat_id="two", status=q.DONE)
        other.operation_summary = {"status": "available", "pending": 0,
                                   "confirmed": 73, "uncertain": 0}
        queue = SimpleNamespace(tasks=[recovering, other], paused=False)
        snapshot = local_snapshot(queue, "one")
        self.assertEqual((snapshot.total, snapshot.done, snapshot.active, snapshot.failed), (1, 0, 0, 0))
        node = snapshot.nodes[0]
        self.assertEqual(node.state, "waiting")
        self.assertTrue(node.recovery_required)
        self.assertEqual((node.operations.pending, node.operations.confirmed, node.operations.uncertain), (1, 3, 2))
        for private in ("private task", "never displayed", "private_path", "73"):
            self.assertNotIn(private, repr(snapshot))
        self.assertEqual(local_snapshot(queue, "").nodes, ())

    def test_invalid_or_unavailable_cached_receipts_never_retain_counts(self):
        valid = {"status": "available", "pending": 0, "confirmed": 3, "uncertain": 0}
        invalid = [None, [], {"status": "invented"}, {"status": "available"},
                   dict(valid, pending=True), dict(valid, confirmed=-1),
                   dict(valid, pending=MAX_OPERATION_COUNT),
                   dict(valid, uncertain="2"), dict(valid, status="unavailable")]
        for value in invalid:
            with self.subTest(value=value):
                snapshot = operation_snapshot(value)
                self.assertEqual(snapshot.status, "unavailable")
                self.assertEqual((snapshot.pending, snapshot.confirmed, snapshot.uncertain), (0, 0, 0))
        self.assertEqual(operation_snapshot({}).status, "not_started")
        self.assertEqual(operation_snapshot(dict(valid, status="not_started")).confirmed, 0)
        self.assertEqual(operation_snapshot(dict(valid, confirmed=MAX_OPERATION_COUNT)).confirmed,
                         MAX_OPERATION_COUNT)

    def test_cached_count_changes_invalidate_snapshot_without_mutating_old_view(self):
        task = q.QueueTask("fixture", chat_id="one")
        task.operation_summary = {"status": "available", "pending": 1, "confirmed": 0, "uncertain": 0}
        queue = SimpleNamespace(tasks=[task], paused=False)
        before = local_snapshot(queue, "one")
        task.operation_summary.update(pending=0, confirmed=1)
        after = local_snapshot(queue, "one")
        self.assertNotEqual(before, after)
        self.assertEqual(before.nodes[0].operations.pending, 1)
        self.assertEqual(after.nodes[0].operations.confirmed, 1)
        self.assertEqual(after.done, 0)
        task.operation_summary = {"status": "unavailable"}
        self.assertEqual(local_snapshot(queue, "one").nodes[0].operations.confirmed, 0)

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
