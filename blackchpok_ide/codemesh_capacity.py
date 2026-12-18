# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-05 bounded CPU sample window, clock containment and epoch-fenced observation publication.
# Remaining: physical resource sampling and native GPU cancellation.
"""Conservative owner-first resource observations for CPU testnet providers.

Host sampling runs in a small background thread. Never use an observation
as a hard resource guarantee. GPU admission requires its own measured
backend capability; this module does not authorize GPU sharing.
"""
from __future__ import annotations

from dataclasses import dataclass
import math
from threading import Event, Lock, Thread
from time import monotonic

from .codemesh_protocol import integer
from .provider_admission import OwnerFirstAdmission


@dataclass(frozen=True)
class CapacityPolicy:
    max_cpu_percent: int = 25
    min_free_mib: int = 1024
    idle_samples: int = 3
    interval_ms: int = 1000

    def __post_init__(self):
        integer(self.max_cpu_percent,1,90)
        integer(self.min_free_mib,128,65536)
        integer(self.idle_samples,2,10)
        integer(self.interval_ms,500,5000)


class CpuSampler:
    """Optional psutil adapter; unavailable or invalid readings block jobs."""
    def __init__(self):
        import psutil
        self._psutil=psutil

    def __call__(self):
        # Nonblocking psutil readings use a per-thread baseline. The first
        # reading in the monitor thread may be meaningless even if the UI
        # thread primed it. Measure a real short interval on this worker.
        return (self._psutil.cpu_percent(interval=0.1),
                self._psutil.virtual_memory().available//(1024*1024))


class CapacityMonitor:
    """Manage only a CPU-specific admission gate with owner-first tickets.

    The local owner-demand callback is mandatory and must include the host
    IDE's active editor/inference/terminal policy. Sampling complements,
    never replaces, immediate local demand registration on the shared gate.
    Do not attach multiple monitors to the same gate.
    """
    def __init__(self,gate,*,sample,owner_busy,policy=CapacityPolicy()):
        if (not isinstance(gate,OwnerFirstAdmission) or type(policy) is not CapacityPolicy
                or not callable(sample) or not callable(owner_busy)):
            raise ValueError("Explicit local resource adapters required")
        self.gate,self.sample,self.owner_busy,self.policy=gate,sample,owner_busy,policy
        self._lock=Lock()
        self._observe_lock=Lock()
        self._stop=Event()
        self._thread=None
        self._good=0
        self._observed_at=None
        self._observation_epoch=None
        self._valid_for_s=3*self.policy.interval_ms/1000
        self._snapshot={"available":False,"reason":"not_started"}

    @staticmethod
    def _valid_clock(now):
        return type(now) in (int,float) and 0 <= now < 2**63-1 and math.isfinite(now)

    def _read_time(self):
        try:
            now=monotonic()
        except Exception:
            return None
        return now if self._valid_clock(now) else None

    def _expire_locked(self, now):
        if self._stop.is_set():
            return
        if not self._valid_clock(now):
            self._good=0
            self._observed_at=None
            self.gate.set_spare_capacity(False)
            self._snapshot={"available":False,"reason":"observation_unavailable"}
            return
        if self._observed_at is not None and (
                not self._valid_clock(now) or now < self._observed_at
                or now-self._observed_at>=self._valid_for_s
                or (self._snapshot["available"] and not self.gate.capacity_current())):
            self._good=0
            self._observed_at=None
            self.gate.set_spare_capacity(False)
            # Do not present historical CPU/RAM values as current readings.
            self._snapshot={"available":False,"reason":"observation_stale"}

    def snapshot(self):
        with self._lock:
            self._expire_locked(self._read_time())
            return dict(self._snapshot)

    def start(self):
        with self._lock:
            if self._thread is not None or self._stop.is_set():
                raise RuntimeError("Create a new monitor after stop")
            self.gate.set_spare_capacity(False)
            self._thread=Thread(target=self._loop,name="BlackChpokCapacity",daemon=True)
            try:
                self._thread.start()
            except BaseException:
                self._thread = None
                self._snapshot = {"available": False, "reason": "observation_unavailable"}
                raise

    def stop(self):
        # Immediately deny new remote work and request cooperative cancel.
        self._stop.set()
        with self._lock:
            self.gate.set_spare_capacity(False)
            self._good=0
            self._observed_at=None
            self._snapshot={"available":False,"reason":"stopped"}

    def _observe(self):
        if not self._observe_lock.acquire(blocking=False):
            return
        try:
            self._observe_once()
        finally:
            self._observe_lock.release()

    def _observe_once(self):
        epoch=self.gate.observation_epoch()
        try:
            started=self._read_time()
            if not self._valid_clock(started):
                raise ValueError("Invalid observation clock")
            cpu,free=self.sample()
            busy=self.owner_busy()
            if (type(cpu) not in (float,int) or not 0<=cpu<=100
                    or type(free) is not int or free<0 or type(busy) is not bool):
                raise ValueError("Invalid capacity observation")
            finished=self._read_time()
            if (not self._valid_clock(finished) or finished < started
                    or finished-started>self.policy.interval_ms/1000):
                raise ValueError("Stale capacity observation")
            reason=("owner_busy" if busy or self.gate.owner_active() else "cpu_pressure"
                    if cpu>self.policy.max_cpu_percent else "memory_pressure"
                    if free<self.policy.min_free_mib else "idle")
        except Exception:
            reason="observation_unavailable"
        with self._lock:
            if self._stop.is_set():
                return
            now=self._read_time()
            self._expire_locked(now)
            # Include time waiting for the monitor lock in the sample age.
            if reason!="observation_unavailable" and (
                    not self._valid_clock(now) or now < started
                    or now-started>self.policy.interval_ms/1000):
                reason="observation_unavailable"
            if self._observation_epoch!=epoch:
                self._good=0
                self._observation_epoch=epoch
            self._good=min(self._good+1,self.policy.idle_samples) if reason=="idle" else 0
            available=self._good>=self.policy.idle_samples
            if reason=="observation_unavailable":
                self._observed_at=None
                report={"available":False,"reason":reason}
            else:
                self._observed_at=started
                report={"available":available,
                        "reason":"idle_grace" if reason=="idle" and not available else reason,
                        "cpu_percent":cpu,"free_mib":free}
            lifetime = (self._valid_for_s - (now - started)
                        if reason != "observation_unavailable" else self._valid_for_s)
            published=self.gate.set_spare_capacity(available,valid_for_s=lifetime,
                                                   observation_epoch=epoch)
            if not published or (available and not self.gate.capacity_current()):
                self._good=0
                self._observed_at=None
                report={"available":False,"reason":"observation_unavailable"}
            self._snapshot=report

    def _loop(self):
        interval=self.policy.interval_ms/1000
        try:
            while not self._stop.is_set():
                self._observe()
                self._stop.wait(interval)
        finally:
            with self._lock:
                self.gate.set_spare_capacity(False)
                self._good=0
                self._observed_at=None
                self._snapshot={"available":False,"reason":
                                "stopped" if self._stop.is_set() else "observation_unavailable"}
