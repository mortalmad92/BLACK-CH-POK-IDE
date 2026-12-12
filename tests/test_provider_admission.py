"""Owner-first scheduler policy regressions (no live network or wallet)."""
import threading
import unittest
from unittest.mock import patch

from blackchpok_ide.codemesh_capacity import CapacityMonitor, CapacityPolicy
from blackchpok_ide.provider_admission import OwnerFirstAdmission


class ProviderAdmissionTests(unittest.TestCase):
    def setUp(self):
        self.now = 10.0
        self.gate = OwnerFirstAdmission(clock=lambda: self.now)

    def enable(self):
        self.gate.configure(enabled=True, cancellation_verified=True)
        self.gate.set_spare_capacity(True)

    def test_default_off_and_missing_capabilities(self):
        self.assertIsNone(self.gate.try_remote(64))
        self.gate.configure(enabled=True, cancellation_verified=False)
        self.gate.set_spare_capacity(True)
        self.assertIsNone(self.gate.try_remote(64))
        self.gate.configure(enabled=True, cancellation_verified=True)
        self.gate.set_spare_capacity(False)
        self.assertIsNone(self.gate.try_remote(64))

    def test_single_remote_and_bounded_tokens(self):
        self.enable()
        lease = self.gate.try_remote(64)
        self.assertIsNotNone(lease)
        self.assertEqual(lease.max_tokens, 64)
        self.assertIsNone(self.gate.try_remote(64))
        for bad in (True, 0, -1, 129, 1.5):
            with self.assertRaises(ValueError):
                self.gate.try_remote(bad)
        self.assertTrue(self.gate.finish_remote(lease))
        self.assertIsNotNone(self.gate.try_remote(128))

    def test_owner_preempts_but_waits_for_actual_backend_release(self):
        self.enable()
        lease = self.gate.try_remote(64)
        ticket = self.gate.request_local()
        self.assertTrue(lease.stop_requested)
        self.assertFalse(self.gate.local_ready(ticket))
        self.assertIsNone(self.gate.try_remote(64))
        self.assertTrue(self.gate.finish_remote(lease))
        self.assertTrue(self.gate.local_ready(ticket))
        self.assertIsNone(self.gate.try_remote(64))
        self.assertTrue(self.gate.finish_local(ticket))
        self.assertIsNone(self.gate.try_remote(64))
        self.now += 2.0
        self.assertIsNotNone(self.gate.try_remote(64))

    def test_multiple_local_tickets_and_stale_completion(self):
        self.enable()
        first = self.gate.request_local()
        second = self.gate.request_local()
        self.assertTrue(self.gate.local_ready(first))
        self.assertTrue(self.gate.finish_local(first))
        self.assertFalse(self.gate.finish_local(first))
        self.now += 10
        self.assertIsNone(self.gate.try_remote(64))
        self.assertTrue(self.gate.finish_local(second))
        self.now += 2
        old = self.gate.try_remote(64)
        self.assertTrue(self.gate.finish_remote(old))
        new = self.gate.try_remote(64)
        self.assertFalse(self.gate.finish_remote(old))
        self.assertIsNone(self.gate.try_remote(64))
        self.assertTrue(self.gate.finish_remote(new))

    def test_pressure_and_pause_cancel_without_premature_release(self):
        self.enable()
        old = self.gate.try_remote(64)
        self.gate.set_spare_capacity(False)
        self.assertTrue(old.stop_requested)
        self.gate.set_spare_capacity(True)
        self.assertIsNone(self.gate.try_remote(64))
        self.assertTrue(self.gate.finish_remote(old))
        new = self.gate.try_remote(64)
        self.gate.configure(enabled=False, cancellation_verified=True)
        self.assertTrue(new.stop_requested)
        self.assertTrue(self.gate.finish_remote(new))
        self.assertIsNone(self.gate.try_remote(64))

    def test_concurrent_remote_admission_is_single_slot(self):
        self.enable()
        barrier = threading.Barrier(8)
        results = [None] * 8

        def attempt(index):
            barrier.wait(timeout=5)
            results[index] = self.gate.try_remote(64)

        threads = [threading.Thread(target=attempt, args=(i,))
                   for i in range(len(results))]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join(timeout=6)
            self.assertFalse(thread.is_alive())
        self.assertEqual(sum(value is not None for value in results), 1)

    def test_refresh_after_expiry_cancels_old_lease_without_releasing_slot(self):
        self.enable()
        self.gate.set_spare_capacity(True, valid_for_s=3)
        lease = self.gate.try_remote(64)
        self.assertIsNotNone(lease)
        self.now += 3
        # No intervening polling or admission attempt at the deadline.
        self.gate.set_spare_capacity(True, valid_for_s=3)
        self.assertTrue(lease.stop_requested)
        self.assertTrue(self.gate.remote_should_stop(lease))
        self.assertIsNone(self.gate.try_remote(64))
        ticket = self.gate.request_local()
        self.assertFalse(self.gate.local_ready(ticket))
        self.assertTrue(self.gate.finish_remote(lease))
        self.assertTrue(self.gate.local_ready(ticket))

    def test_invalid_config_rejected(self):
        for kwargs in ({"token_cap": True}, {"token_cap": 1025},
                       {"idle_grace_s": float("nan")}, {"idle_grace_s": -1}):
            with self.assertRaises(ValueError):
                OwnerFirstAdmission(**kwargs)
        with self.assertRaises(ValueError):
            self.gate.configure(enabled=1, cancellation_verified=True)
        with self.assertRaises(ValueError):
            self.gate.set_spare_capacity("yes")


class CapacityMonitorTests(unittest.TestCase):
    def setUp(self):
        self.now = 10.0
        self.busy = False
        self.reading = (5, 4096)
        self.gate = OwnerFirstAdmission(clock=lambda: self.now, idle_grace_s=0)
        self.gate.configure(enabled=True, cancellation_verified=True)
        clock = patch("blackchpok_ide.codemesh_capacity.monotonic", lambda: self.now)
        clock.start()
        self.addCleanup(clock.stop)
        self.monitor = CapacityMonitor(
            self.gate, sample=lambda: self.reading, owner_busy=lambda: self.busy,
            policy=CapacityPolicy(idle_samples=2, interval_ms=1000))
        self.addCleanup(self.monitor.stop)

    def observe(self):
        self.monitor._observe()
        return self.monitor.snapshot()

    def idle(self):
        self.assertEqual(self.observe()["reason"], "idle_grace")
        self.now += 1
        self.assertTrue(self.observe()["available"])

    def test_snapshot_expires_and_recovery_requires_new_idle_streak(self):
        self.assertEqual(self.monitor.snapshot()["reason"], "not_started")
        self.idle()
        lease = self.gate.try_remote(64)
        self.assertIsNotNone(lease)
        self.now += 2.99
        self.assertTrue(self.monitor.snapshot()["available"])
        self.now += .01
        self.assertEqual(self.monitor.snapshot(),
                         {"available": False, "reason": "observation_stale"})
        self.assertTrue(lease.stop_requested)
        self.assertIsNone(self.gate.try_remote(64))
        self.idle()
        self.assertIsNone(self.gate.try_remote(64))
        self.assertTrue(self.gate.finish_remote(lease))
        self.assertIsNotNone(self.gate.try_remote(64))

    def test_recovery_without_snapshot_does_not_reuse_expired_streak(self):
        self.idle()
        lease = self.gate.try_remote(64)
        self.now += 3
        self.assertEqual(self.observe()["reason"], "idle_grace")
        self.assertTrue(lease.stop_requested)
        self.now += 1
        self.assertTrue(self.observe()["available"])
        self.assertIsNone(self.gate.try_remote(64))

    def test_stale_partial_streak_is_not_continuous_idle(self):
        self.assertEqual(self.observe()["reason"], "idle_grace")
        self.now += 3
        self.assertEqual(self.observe()["reason"], "idle_grace")
        self.now += 1
        self.assertTrue(self.observe()["available"])

    def test_owner_busy_invalid_observation_and_stop_fail_closed(self):
        self.idle()
        lease = self.gate.try_remote(64)
        self.busy = True
        self.assertEqual(self.observe()["reason"], "owner_busy")
        self.assertTrue(lease.stop_requested)
        self.gate.finish_remote(lease)
        self.busy = False
        self.assertEqual(self.observe()["reason"], "idle_grace")
        self.reading = (float("nan"), 4096)
        self.assertEqual(self.observe(),
                         {"available": False, "reason": "observation_unavailable"})
        self.reading = (5, 4096)
        self.idle()
        lease = self.gate.try_remote(64)
        # Stop while a sampling callback is in flight.
        def stop_during_sample():
            self.monitor.stop()
            return (5, 4096)
        self.monitor.sample = stop_during_sample
        self.assertEqual(self.observe(), {"available": False, "reason": "stopped"})
        self.assertTrue(lease.stop_requested)
        self.assertIsNone(self.gate.try_remote(64))


if __name__ == "__main__":
    unittest.main()
