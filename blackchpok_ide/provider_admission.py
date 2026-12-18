# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-05 epoch-fenced capacity observations and owner-first admission.
# Remaining: physical CPU/GPU cancellation and resource accounting acceptance.
"""Owner-first admission gate for the future shared execution scheduler.

Review-only: no runtime hooks, threads, model loading, wallet or network access.
All callers must share ONE gate and keep local tickets until local work finishes.
A remote lease is held until the backend actually stops, not merely until cancel.
Only trusted runtime adapters may configure measured cancellation/capacity.
"""
from __future__ import annotations

from dataclasses import dataclass, field
import math
from threading import Event, Lock
from time import monotonic
from typing import Callable


@dataclass(frozen=True, eq=False)
class RemoteLease:
    max_tokens: int
    _stop: Event = field(default_factory=Event, repr=False)

    @property
    def stop_requested(self) -> bool:
        return self._stop.is_set()

    def wait_for_stop(self, timeout: float | None = None) -> bool:
        return self._stop.wait(timeout)


class OwnerFirstAdmission:
    """Conservative idle-only admission; no claim of physical preemption.

    Runtime integration must register local demand BEFORE backend admission,
    and use local_ready() before starting conflicting local inference. The
    cancellation event is cooperative; the backend must acknowledge actual
    completion via finish_remote(). No automatic expiry frees a busy slot.
    """

    def __init__(self, *, token_cap: int = 128, idle_grace_s: float = 2.0,
                 clock: Callable[[], float] = monotonic):
        if type(token_cap) is not int or not 1 <= token_cap <= 1024:
            raise ValueError("Invalid remote token cap")
        if (type(idle_grace_s) not in (int, float)
                or not 0 <= idle_grace_s <= 60):
            raise ValueError("Invalid idle grace")
        self._lock = Lock()
        self._clock = clock
        self._grace = idle_grace_s
        self._token_cap = token_cap
        self._enabled = False
        self._cancellation_verified = False
        self._spare = False
        self._observation_epoch = 0
        self._capacity_until: float | None = None
        self._local = set()
        self._remote: RemoteLease | None = None
        if not callable(clock):
            raise ValueError("Expected monotonic clock")
        self._clock_fault = False
        self._last_now = self._read_clock()
        self._not_before = self._last_now

    def _read_clock(self) -> float:
        value = self._clock()
        if type(value) not in (float,int) or not math.isfinite(value) or value<0:
            raise ValueError("Invalid monotonic clock")
        return float(value)

    def _now_locked(self) -> float | None:
        # A broken clock cannot safely establish observation expiry or grace.
        # Local demand/release still works. Recreate the gate after repair.
        if self._clock_fault:
            return None
        try:
            value = self._read_clock()
            if value < self._last_now:
                raise ValueError("Monotonic clock rollback")
        except Exception:
            self._clock_fault = True
            self._spare = False
            self._cancel_locked()
            return None
        self._last_now = value
        return value

    def _cancel_locked(self) -> None:
        if self._remote is not None:
            self._remote._stop.set()

    def configure(self, *, enabled: bool, cancellation_verified: bool) -> None:
        if type(enabled) is not bool or type(cancellation_verified) is not bool:
            raise ValueError("Expected explicit boolean runtime policy")
        with self._lock:
            was_authorized = self._enabled and self._cancellation_verified
            self._enabled = enabled
            self._cancellation_verified = cancellation_verified
            if not enabled or not cancellation_verified or not was_authorized:
                self._observation_epoch += 1
                # Policy changes invalidate observations, including samples
                # collected while disabled. Never free a live backend here.
                self._spare = False
                self._capacity_until = None
                self._cancel_locked()

    def observation_epoch(self) -> int:
        """Capture before starting a resource measurement."""
        with self._lock:
            return self._observation_epoch

    def set_spare_capacity(self, available: bool, *, valid_for_s: float | None = None,
                           observation_epoch: int | None = None) -> bool:
        if type(available) is not bool:
            raise ValueError("Expected explicit capacity observation")
        if valid_for_s is not None and (type(valid_for_s) not in (int,float)
                or not 0 < valid_for_s <= 60):
            raise ValueError("Invalid observation lifetime")
        if observation_epoch is not None and (type(observation_epoch) is not int or observation_epoch < 0):
            raise ValueError("Invalid observation epoch")
        with self._lock:
            if observation_epoch is not None and observation_epoch != self._observation_epoch:
                return False
            # A new observation must not revive a running lease that
            # crossed the previous observation's deadline without polling.
            now=self._now_locked()
            self._expire_capacity_locked(now)
            if available and self._local:
                return False
            self._spare = available and now is not None
            self._capacity_until = now+valid_for_s if self._spare and valid_for_s is not None else None
            if not self._spare:
                self._cancel_locked()
            return True

    def _capacity_current_locked(self) -> bool:
        return self._expire_capacity_locked(self._now_locked())

    def _expire_capacity_locked(self,now):
        if now is None or (self._capacity_until is not None and now>=self._capacity_until):
            self._spare = False
            self._cancel_locked()
        return self._spare

    def capacity_current(self) -> bool:
        """Whether the resource observation is still valid, not admission.

        Expiration requests cooperative cancellation without freeing a slot.
        Owner demand, policy and verified cancellation remain separate gates.
        """
        with self._lock:
            return self._capacity_current_locked()

    def remote_should_stop(self, lease: RemoteLease) -> bool:
        """Check observation freshness even if a sampler has stalled."""
        with self._lock:
            return (lease is not self._remote or not self._capacity_current_locked()
                    or lease.stop_requested)

    def owner_active(self) -> bool:
        """Any registered owner task, including tool and remote-result waits."""
        with self._lock:
            return bool(self._local)

    def _invalidate_observation_locked(self):
        self._observation_epoch += 1
        self._spare = False
        self._capacity_until = None
        self._cancel_locked()

    def request_local(self) -> object:
        """Register owner demand without waiting for backend cancellation."""
        with self._lock:
            ticket = object()
            self._local.add(ticket)
            self._invalidate_observation_locked()
            return ticket

    def local_ready(self, ticket: object) -> bool:
        with self._lock:
            return ticket in self._local and self._remote is None

    def finish_local(self, ticket: object) -> bool:
        with self._lock:
            if ticket not in self._local:
                return False
            self._local.remove(ticket)
            if not self._local:
                # No pre-request or during-request sample may enable sharing.
                self._invalidate_observation_locked()
                now = self._now_locked()
                self._not_before = now + self._grace if now is not None else float("inf")
            return True

    def try_remote(self, max_tokens: int) -> RemoteLease | None:
        if type(max_tokens) is not int or not 1 <= max_tokens <= self._token_cap:
            raise ValueError("Remote request exceeds bounded token policy")
        with self._lock:
            if (not self._enabled or not self._cancellation_verified
                    or not self._capacity_current_locked() or self._local or self._remote is not None
                    or self._last_now < self._not_before):
                return None
            self._remote = RemoteLease(max_tokens)
            return self._remote

    def complete_remote(self, lease: RemoteLease) -> bool:
        """Release a returned backend and atomically qualify its candidate.

        Only the trusted executor may call after actual backend termination.
        Unlike finish_remote(), success requires the live observation and a
        lease not canceled by owner demand, pressure or policy. A rejected
        candidate still releases this exact returned backend's slot.
        """
        with self._lock:
            if lease is not self._remote or self._remote is None:
                return False
            accepted = (self._capacity_current_locked()
                        and self._enabled and self._cancellation_verified
                        and not self._local and not lease.stop_requested)
            self._remote = None
            return accepted

    def finish_remote(self, lease: RemoteLease) -> bool:
        """Call only after actual backend completion/cancellation."""
        with self._lock:
            if self._remote is None or lease is not self._remote:
                return False
            self._remote = None
            return True
