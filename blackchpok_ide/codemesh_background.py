# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-05/18 final authorization outside executor lock, explicit clock fault, release never-started backend.
# Remaining: consent and publication cannot be atomic across external policy adapters; actual backend stop confirmation.
"""Owner-first bounded background execution adapter (review/testnet).

No actual GPU or OS sandbox implementation here. A trusted backend adapter
must implement cooperative cancellation, real isolation and bounded output.
The gate stays held until the adapter returns; it never kills the owner's
model or frees resources solely because a timeout elapsed.
"""
from __future__ import annotations

from dataclasses import dataclass
from queue import Full, Queue
import math
from threading import Event, Lock, Thread

from .codemesh_execution import RemoteRequest
from .codemesh_protocol import digest_value, integer
from .provider_admission import OwnerFirstAdmission

MAX_OUTPUT = 262144


@dataclass(frozen=True)
class Outcome:
    request_digest: str
    status: str
    output: bytes = b""

    def __post_init__(self):
        digest_value(self.request_digest)
        if self.status not in ("completed", "canceled", "expired", "failed", "deferred"):
            raise ValueError("Unknown execution state")
        if type(self.output) is not bytes or len(self.output) > MAX_OUTPUT:
            raise ValueError("Invalid bounded output")
        if (self.status == "completed") != bool(self.output):
            raise ValueError("Only nonempty completed jobs may publish output")


class BackgroundExecutor:
    """One background worker; explicit opt-in, no automatic start or sharing.

    admit(request) must validate the funded testnet lease, role and content
    scope; the callback is a trusted local policy, not remote input.
    execute(request, stop) must return only after the actual backend stops.
    A successful Outcome is a candidate, NOT a proof of quality or payment.
    """
    def __init__(self, gate, *, admit, execute, queue_limit=8, clock=None):
        if not isinstance(gate, OwnerFirstAdmission) or not callable(admit) or not callable(execute):
            raise ValueError("Explicit trusted adapters required")
        integer(queue_limit, 1, 32)
        self.gate = gate
        self.admit = admit
        self.execute = execute
        if clock is None:
            from time import time
            clock = time
        if not callable(clock):
            raise ValueError("Expected trusted clock")
        self.clock=clock
        self._clock_lock=Lock()
        self._last_now=None
        self._clock_fault=False
        self._queue = Queue(maxsize=queue_limit)
        self._lock = Lock()
        self._wake = Event()
        self._stopping = Event()
        self._thread = None
        self._states = {}
        self._cancel = {}
        self._active = None
        self._uncertain_lease = None
        self._capacity = queue_limit + 1
        self._max_results = self._capacity * 4
        self._acknowledged = set()

    def _now(self):
        with self._clock_lock:
            if self._clock_fault:
                raise RuntimeError("Executor clock unavailable")
            try:
                value=self.clock()
                if type(value) not in (int,float) or not math.isfinite(value) or not 0<=value<2**63-1:
                    raise ValueError("Invalid executor clock")
                if self._last_now is not None and value<self._last_now:
                    raise ValueError("Executor clock rollback")
                self._last_now=value
                return int(value)
            except Exception as exc:
                self._clock_fault=True
                raise RuntimeError("Executor clock unavailable") from exc

    def start(self):
        with self._lock:
            if self._thread is not None:
                raise RuntimeError("Executor already started; create a new instance after stop")
            self._thread = Thread(target=self._loop, daemon=True,
                                  name="BlackChpokBackground")
            try:
                self._thread.start()
            except BaseException:
                self._thread=None
                raise

    def submit(self, request, *, token_cap, authorized=None):
        """Fast bounded enqueue. No blocking remote call on the UI thread."""
        if type(request) is not RemoteRequest:
            raise ValueError("Expected immutable remote request")
        integer(token_cap, 1, 128)
        if authorized is not None and not callable(authorized):
            raise ValueError("Expected local authorization callback")
        key = request.digest
        with self._lock:
            try:
                now=self._now()
            except RuntimeError:
                return False
            if (self._thread is None or not self._thread.is_alive() or self._stopping.is_set()
                    or now>=request.deadline):
                return False
            if key in self._states or key in self._acknowledged or len(self._acknowledged)>=16384:
                return False  # A duplicate is not another inference.
            if len(self._states) >= self._max_results:
                return False  # Explicit acknowledgment/retention is required.
            if self._queue.full():
                return False
            self._states[key] = "queued"
            self._cancel[key] = Event()
            try:
                self._queue.put_nowait((request, token_cap, key, authorized))
            except Full:
                self._states.pop(key, None)
                self._cancel.pop(key, None)
                return False
            self._wake.set()
            return True

    def state(self, key):
        with self._lock:
            return "acknowledged" if key in self._acknowledged else self._states.get(key)

    def cancel(self, key):
        with self._lock:
            event = self._cancel.get(key)
            if event is None or isinstance(self._states.get(key), Outcome):
                return False
            event.set()
            self._wake.set()
            return True

    def acknowledge(self, key):
        """Drop a terminal result after durable consumer reconciliation.

        Keep a small tombstone until the executor is stopped: replay defense
        across restarts belongs to the signed lease journal, not this object.
        """
        with self._lock:
            if not isinstance(self._states.get(key), Outcome):
                return False
            self._states.pop(key)
            self._acknowledged.add(key)
            self._cancel.pop(key, None)
            return True

    def stop(self):
        """Signal cancellation and return immediately; UI must not join."""
        with self._lock:
            self._stopping.set()
            for event in self._cancel.values():
                event.set()
            self._wake.set()

    def confirm_backend_stopped(self):
        """Trusted local adapter only, after independently confirming stop.

        No remote route may call this. Sharing remains disabled until explicit
        local reconfiguration and verified capacity.
        """
        with self._lock:
            lease = self._uncertain_lease
            if lease is None:
                return False
            if not self.gate.finish_remote(lease):
                return False
            self._uncertain_lease = None
            return True

    def stopped(self):
        with self._lock:
            return self._thread is not None and not self._thread.is_alive()

    def _finish(self, key, status, output=b""):
        with self._lock:
            self._states[key] = Outcome(key, status, output)
            self._active = None

    def _publish_candidate(self, request, key, lease, output, permitted):
        # Local policy callbacks can reenter cancel(), stop() or state().
        # Never execute them under the non-reentrant executor lock.
        allowed = permitted()
        # Serialize publication with cancel()/stop(). An accepted cancel
        # cannot be followed by a completed outcome for the same request.
        # The gate separately serializes actual release with owner demand.
        with self._lock:
            if self._cancel[key].is_set() or self._stopping.is_set():
                status = "canceled"
            elif self._now() >= request.deadline:
                status = "expired"
            elif not allowed:
                status = "canceled"
            elif not self.gate.complete_remote(lease):
                status = "canceled"
            else:
                status = "completed"
            self._states[key] = Outcome(key, status,
                                       output if status == "completed" else b"")
            self._active = None

    def _loop(self):
        from queue import Empty
        while True:
            if self._stopping.is_set() and self._queue.empty():
                return
            try:
                request, cap, key, authorized = self._queue.get(timeout=0.2)
            except Empty:
                continue
            try:
                self._run(request, cap, key, authorized)
            except BaseException:
                self._finish(key,"failed")
                self.stop()
                # Keep draining canceled queued work; do not admit new jobs.
            finally:
                self._queue.task_done()

    def _run(self, request, cap, key, authorized=None):
        def permitted():
            try:
                return authorized is None or authorized(request) is True
            except Exception:
                return False
        with self._lock:
            cancel = self._cancel[key]
        if cancel.is_set() or self._stopping.is_set():
            self._finish(key, "canceled")
            return
        if self._now() >= request.deadline:
            self._finish(key, "expired")
            return
        if not permitted() or self.admit(request) is not True:
            self._finish(key, "deferred")
            return
        lease = self.gate.try_remote(cap)
        if lease is None:
            self._finish(key, "deferred")
            return
        backend_returned = True  # No backend call has started yet.
        try:
            with self._lock:
                self._states[key] = "running"
                self._active = key

            def should_stop():
                return (cancel.is_set() or self._stopping.is_set()
                        or self.gate.remote_should_stop(lease) or self._now() >= request.deadline
                        or not permitted())

            if should_stop():
                backend_returned = True  # Never started.
                self._finish(key, "canceled")
                return
            # Adapter checks this predicate at bounded intervals and MUST
            # wait for real backend termination before returning.
            backend_returned = False
            output = self.execute(request, should_stop)
            backend_returned = True
            if type(output) is not bytes or not 1 <= len(output) <= MAX_OUTPUT:
                if should_stop():
                    self._finish(key, "expired" if self._now() >= request.deadline
                                 else "canceled")
                else:
                    self._finish(key, "failed")
            else:
                # Exactly one final policy callback, then check cancellation,
                # deadline and owner gate under the respective locks.
                self._publish_candidate(request,key,lease,output,permitted)
        finally:
            if backend_returned:
                # Candidate publication may already have released this lease.
                # Identity-checked cleanup cannot release a newer job.
                self.gate.finish_remote(lease)
            else:
                # Exception is not proof that a GPU/subprocess actually stopped.
                # Fail closed until the trusted local adapter confirms release.
                self.gate.configure(enabled=False,cancellation_verified=False)
                with self._lock:
                    self._uncertain_lease = lease
