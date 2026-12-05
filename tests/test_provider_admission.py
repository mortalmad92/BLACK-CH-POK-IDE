"""Owner-first scheduler policy regressions (no live network or wallet)."""
import threading
import unittest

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

    def test_invalid_config_rejected(self):
        for kwargs in ({"token_cap": True}, {"token_cap": 1025},
                       {"idle_grace_s": float("nan")}, {"idle_grace_s": -1}):
            with self.assertRaises(ValueError):
                OwnerFirstAdmission(**kwargs)
        with self.assertRaises(ValueError):
            self.gate.configure(enabled=1, cancellation_verified=True)
        with self.assertRaises(ValueError):
            self.gate.set_spare_capacity("yes")


if __name__ == "__main__":
    unittest.main()
