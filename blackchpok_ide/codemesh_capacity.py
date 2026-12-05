"""Conservative owner-first resource observations for CPU testnet providers.

Host sampling runs in a small background thread. Never use an observation
as a hard resource guarantee. GPU admission requires its own measured
backend capability; this module does not authorize GPU sharing.
"""
from __future__ import annotations

from dataclasses import dataclass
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
        psutil.cpu_percent(interval=None)  # Prime the first nonblocking sample.

    def __call__(self):
        return (self._psutil.cpu_percent(interval=None),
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
        self._stop=Event()
        self._thread=None
        self._good=0
        self._snapshot={"available":False,"reason":"not_started"}

    def snapshot(self):
        with self._lock:
            return dict(self._snapshot)

    def start(self):
        with self._lock:
            if self._thread is not None or self._stop.is_set():
                raise RuntimeError("Create a new monitor after stop")
            self.gate.set_spare_capacity(False)
            self._thread=Thread(target=self._loop,name="BlackChpokCapacity",daemon=True)
            self._thread.start()

    def stop(self):
        # Immediately deny new remote work and request cooperative cancel.
        self._stop.set()
        with self._lock:
            self.gate.set_spare_capacity(False)
            self._snapshot={"available":False,"reason":"stopped"}

    def _observe(self):
        try:
            started=monotonic()
            cpu,free=self.sample()
            busy=self.owner_busy()
            if (type(cpu) not in (float,int) or not 0<=cpu<=100
                    or type(free) is not int or free<0 or type(busy) is not bool):
                raise ValueError("Invalid capacity observation")
            if monotonic()-started>self.policy.interval_ms/1000:
                raise ValueError("Stale capacity observation")
            reason=("owner_busy" if busy else "cpu_pressure"
                    if cpu>self.policy.max_cpu_percent else "memory_pressure"
                    if free<self.policy.min_free_mib else "idle")
            self._good=min(self._good+1,self.policy.idle_samples) if reason=="idle" else 0
            available=self._good>=self.policy.idle_samples
            report={"available":available,"reason":"idle_grace" if reason=="idle" and not available else reason,
                    "cpu_percent":cpu,"free_mib":free}
        except Exception:
            self._good=0
            report={"available":False,"reason":"observation_unavailable"}
        with self._lock:
            if self._stop.is_set():
                return
            self.gate.set_spare_capacity(report["available"],
                valid_for_s=3*self.policy.interval_ms/1000)
            self._snapshot=report

    def _loop(self):
        interval=self.policy.interval_ms/1000
        try:
            while not self._stop.is_set():
                self._observe()
                self._stop.wait(interval)
        finally:
            self.gate.set_spare_capacity(False)
