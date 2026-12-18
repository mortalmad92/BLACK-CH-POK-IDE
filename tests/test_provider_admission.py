"""Owner-first scheduler policy regressions (no live network or wallet)."""
import threading
import unittest
from unittest.mock import patch

from blackchpok_ide.codemesh_background import BackgroundExecutor, Outcome
from blackchpok_ide.codemesh_capacity import CapacityMonitor, CapacityPolicy
from blackchpok_ide.codemesh_execution import RemoteRequest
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
        self.assertIsNone(self.gate.try_remote(64))
        self.gate.set_spare_capacity(True)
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
        self.gate.set_spare_capacity(True)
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

    def test_complete_remote_releases_only_exact_returned_lease(self):
        self.enable()
        old = self.gate.try_remote(64)
        self.assertTrue(self.gate.complete_remote(old))
        new = self.gate.try_remote(64)
        self.assertFalse(self.gate.complete_remote(old))
        self.assertIsNone(self.gate.try_remote(64))
        ticket = self.gate.request_local()
        self.assertFalse(self.gate.local_ready(ticket))
        self.assertFalse(self.gate.complete_remote(new))
        self.assertTrue(self.gate.local_ready(ticket))

    def test_reenable_requires_fresh_observation_without_releasing_backend(self):
        self.enable()
        lease = self.gate.try_remote(64)
        self.gate.configure(enabled=False, cancellation_verified=True)
        self.assertTrue(lease.stop_requested)
        self.gate.configure(enabled=True, cancellation_verified=True)
        self.assertFalse(self.gate.capacity_current())
        self.assertTrue(self.gate.finish_remote(lease))
        self.assertIsNone(self.gate.try_remote(64))
        self.gate.set_spare_capacity(True)
        self.assertIsNotNone(self.gate.try_remote(64))

    def test_observation_during_disabled_policy_cannot_enable_sharing(self):
        self.enable()
        self.gate.configure(enabled=False,cancellation_verified=True)
        self.gate.set_spare_capacity(True)
        self.gate.configure(enabled=True,cancellation_verified=True)
        self.assertIsNone(self.gate.try_remote(64))
        self.gate.set_spare_capacity(True)
        self.assertIsNotNone(self.gate.try_remote(64))

    def test_stale_epoch_does_not_revive_capacity(self):
        self.enable()
        epoch=self.gate.observation_epoch()
        self.gate.configure(enabled=False,cancellation_verified=True)
        self.gate.configure(enabled=True,cancellation_verified=True)
        self.assertFalse(self.gate.set_spare_capacity(True,observation_epoch=epoch))
        self.assertIsNone(self.gate.try_remote(64))
        self.assertTrue(self.gate.set_spare_capacity(
            True,observation_epoch=self.gate.observation_epoch()))
        self.assertIsNotNone(self.gate.try_remote(64))

    def test_owner_activity_invalidates_pre_and_inflight_observation(self):
        self.enable()
        before=self.gate.observation_epoch()
        first=self.gate.request_local()
        second=self.gate.request_local()
        during=self.gate.observation_epoch()
        self.assertTrue(self.gate.owner_active())
        self.assertFalse(self.gate.set_spare_capacity(True,observation_epoch=before))
        self.assertFalse(self.gate.set_spare_capacity(True,observation_epoch=during))
        self.assertFalse(self.gate.capacity_current())
        self.gate.finish_local(first)
        self.assertTrue(self.gate.owner_active())
        self.gate.finish_local(second)
        self.assertFalse(self.gate.owner_active())
        self.now+=2
        self.assertFalse(self.gate.set_spare_capacity(True,observation_epoch=during))
        self.assertIsNone(self.gate.try_remote(64))
        self.assertTrue(self.gate.set_spare_capacity(
            True,observation_epoch=self.gate.observation_epoch()))
        self.assertIsNotNone(self.gate.try_remote(64))

    def test_invalid_config_rejected(self):
        for kwargs in ({"token_cap": True}, {"token_cap": 1025},
                       {"idle_grace_s": float("nan")}, {"idle_grace_s": -1}):
            with self.assertRaises(ValueError):
                OwnerFirstAdmission(**kwargs)
        with self.assertRaises(ValueError):
            self.gate.configure(enabled=1, cancellation_verified=True)
        with self.assertRaises(ValueError):
            self.gate.set_spare_capacity("yes")


class CandidateCompletionTests(unittest.TestCase):
    def setUp(self):
        self.now = 10.0
        self.gate = OwnerFirstAdmission(clock=lambda: self.now, idle_grace_s=0)
        self.gate.configure(enabled=True, cancellation_verified=True)
        self.gate.set_spare_capacity(True, valid_for_s=3)
        d = "a" * 64
        self.request = RemoteRequest(d, "piece", "attempt", d, "coder", d, d,
                                     (d,), 1, 0, 100)
        self.returned = False
        self.ticket = None

        def execute(request, should_stop):
            self.returned = True
            return b"synthetic candidate"

        self.executor = BackgroundExecutor(
            self.gate, admit=lambda req: True, execute=execute,
            clock=lambda: self.now)
        self.executor._states[self.request.digest] = "queued"
        self.executor._cancel[self.request.digest] = threading.Event()

    def run_candidate(self, during_final_authorization=lambda: None):
        # Deterministically inject a competing action after the last gate
        # poll but before the result is published. No sleeps or live backend.
        def authorize(request):
            if self.returned:
                during_final_authorization()
            return True

        self.executor._run(self.request, 64, self.request.digest, authorize)
        outcome = self.executor.state(self.request.digest)
        self.assertIsInstance(outcome, Outcome)
        return outcome

    def test_cancel_accepted_after_last_stop_poll_wins(self):
        accepted = []

        def cancel():
            accepted.append(self.executor.cancel(self.request.digest))

        outcome = self.run_candidate(cancel)
        # Assert outside authorization: permitted() catches exceptions.
        self.assertEqual(accepted, [True])
        self.assertEqual((outcome.status, outcome.output), ("canceled", b""))
        self.assertIsNotNone(self.gate.try_remote(64))

    def test_owner_demand_after_last_gate_poll_wins(self):
        readiness = []

        def demand():
            self.ticket = self.gate.request_local()
            readiness.append(self.gate.local_ready(self.ticket))

        outcome = self.run_candidate(demand)
        self.assertEqual(readiness, [False])
        self.assertEqual((outcome.status, outcome.output), ("canceled", b""))
        self.assertTrue(self.gate.local_ready(self.ticket))
        self.assertIsNone(self.gate.try_remote(64))

    def test_executor_stop_after_last_poll_wins(self):
        outcome = self.run_candidate(self.executor.stop)
        self.assertTrue(self.executor._stopping.is_set())
        self.assertEqual((outcome.status, outcome.output), ("canceled", b""))
        self.assertIsNotNone(self.gate.try_remote(64))

    def test_final_policy_can_read_state_without_deadlock(self):
        observed = []
        def read_state():
            observed.append(self.executor.state(self.request.digest))
        # A daemon thread prevents a regressed lock from hanging the suite.
        outcomes = []
        thread = threading.Thread(target=lambda: outcomes.append(
            self.run_candidate(read_state)), daemon=True)
        thread.start()
        thread.join(2)
        self.assertFalse(thread.is_alive(), "Final policy callback deadlocked")
        self.assertEqual(observed, ["running"])
        self.assertEqual(outcomes[0].status, "completed")

    def test_backend_exception_requires_confirmed_release(self):
        def execute(request, should_stop):
            raise RuntimeError("synthetic uncertain backend termination")

        self.executor.execute = execute
        with self.assertRaises(RuntimeError):
            self.executor._run(self.request, 64, self.request.digest)
        self.assertIsNotNone(self.executor._uncertain_lease)
        ticket = self.gate.request_local()
        self.assertFalse(self.gate.local_ready(ticket))
        self.assertTrue(self.executor.confirm_backend_stopped())
        self.assertTrue(self.gate.local_ready(ticket))
        self.gate.finish_local(ticket)
        self.assertIsNone(self.gate.try_remote(64))

    def test_observation_expiry_after_last_gate_poll_wins(self):
        def expire():
            self.now += 3

        outcome = self.run_candidate(expire)
        self.assertEqual((outcome.status, outcome.output), ("canceled", b""))
        self.assertIsNone(self.gate.try_remote(64))
        self.gate.set_spare_capacity(True, valid_for_s=3)
        self.assertIsNotNone(self.gate.try_remote(64))

    def test_deadline_after_last_poll_wins(self):
        def expire():
            self.now = self.request.deadline

        outcome = self.run_candidate(expire)
        self.assertEqual((outcome.status, outcome.output), ("expired", b""))

    def test_uncanceled_candidate_releases_backend_and_is_terminal(self):
        outcome = self.run_candidate()
        self.assertEqual((outcome.status, outcome.output),
                         ("completed", b"synthetic candidate"))
        self.assertFalse(self.executor.cancel(self.request.digest))
        self.assertIsNotNone(self.gate.try_remote(64))

    def test_pre_backend_clock_error_does_not_fence_owner(self):
        # Admission succeeded, but the deadline clock failed before execute.
        calls = 0

        def clock():
            nonlocal calls
            calls += 1
            if calls == 2:
                raise RuntimeError("synthetic clock failure")
            return self.now

        self.executor.clock = clock
        with self.assertRaises(RuntimeError):
            self.executor._run(self.request, 64, self.request.digest)
        self.assertFalse(self.returned)
        self.assertIsNone(self.executor._uncertain_lease)
        ticket = self.gate.request_local()
        self.assertTrue(self.gate.local_ready(ticket))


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

    def test_backwards_sample_clock_does_not_publish_capacity(self):
        self.idle()
        lease = self.gate.try_remote(64)
        def rollback():
            self.now -= 1
            return self.reading
        self.monitor.sample = rollback
        self.assertEqual(self.observe(),
                         {"available":False,"reason":"observation_unavailable"})
        self.assertTrue(lease.stop_requested)

    def test_overlapping_samples_do_not_count_as_idle_streak(self):
        self.monitor._observe_lock.acquire()
        try:
            self.monitor._observe()
            self.assertEqual(self.monitor.snapshot()["reason"],"not_started")
        finally:
            self.monitor._observe_lock.release()
        self.assertEqual(self.observe()["reason"],"idle_grace")

    def test_clock_exception_during_snapshot_revokes_capacity(self):
        self.idle()
        lease = self.gate.try_remote(64)
        with patch("blackchpok_ide.codemesh_capacity.monotonic",side_effect=RuntimeError("clock")):
            self.assertEqual(self.monitor.snapshot(),
                {"available":False,"reason":"observation_unavailable"})
        self.assertTrue(lease.stop_requested)

    def test_clock_exception_during_observation_denies_capacity(self):
        self.idle()
        lease = self.gate.try_remote(64)
        with patch("blackchpok_ide.codemesh_capacity.monotonic",side_effect=RuntimeError("clock")):
            self.monitor._observe()
            self.assertEqual(self.monitor.snapshot(),
                {"available":False,"reason":"observation_unavailable"})
        self.assertTrue(lease.stop_requested)

    def test_cpu_sampler_measures_real_interval_without_constructor_prime(self):
        from types import SimpleNamespace
        from unittest.mock import Mock
        from blackchpok_ide.codemesh_capacity import CpuSampler
        fake=Mock()
        fake.cpu_percent.return_value=12.5
        fake.virtual_memory.return_value=SimpleNamespace(available=1024**3)
        with patch.dict("sys.modules",{"psutil":fake}):
            sampler=CpuSampler()
            fake.cpu_percent.assert_not_called()
            self.assertEqual(sampler(),(12.5,1024))
            fake.cpu_percent.assert_called_once_with(interval=0.1)

    def test_sample_crossing_policy_transition_is_not_reused(self):
        self.idle()
        def changed_policy():
            self.gate.configure(enabled=False,cancellation_verified=True)
            self.gate.configure(enabled=True,cancellation_verified=True)
            return self.reading
        self.monitor.sample=changed_policy
        self.assertEqual(self.observe(),
                         {"available":False,"reason":"observation_unavailable"})
        self.assertIsNone(self.gate.try_remote(64))
        self.monitor.sample=lambda:self.reading
        self.now+=1
        self.assertEqual(self.observe()["reason"],"idle_grace")
        self.now+=1
        self.assertTrue(self.observe()["available"])

    def test_gate_owner_tickets_override_idle_sampler_and_reset_streak(self):
        self.idle()
        ticket=self.gate.request_local()
        self.assertEqual(self.observe()["reason"],"owner_busy")
        self.assertIsNone(self.gate.try_remote(64))
        self.gate.finish_local(ticket)
        self.assertEqual(self.observe()["reason"],"idle_grace")
        self.now+=1
        self.assertTrue(self.observe()["available"])
        self.assertIsNotNone(self.gate.try_remote(64))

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
