"""Non-blocking session wrapper for the testnet coordinator.

UI adapters can read the small progress snapshot without performing SQLite
or network work on their event thread. No startup hook or automatic sharing.
"""
from __future__ import annotations

from threading import Event, Lock, Thread

from .codemesh_coordinator import MeshCoordinator


class MeshSession:
    def __init__(self, coordinator, *, poll_seconds=1.0):
        from .codemesh_mixed_coordinator import MixedCoordinator
        if not isinstance(coordinator,(MeshCoordinator,MixedCoordinator)):
            raise ValueError("Expected configured coordinator")
        if type(poll_seconds) not in (float,int) or not 0.25<=poll_seconds<=30:
            raise ValueError("Invalid polling interval")
        self.coordinator = coordinator
        self.interval = poll_seconds
        self._lock = Lock()
        self._stop = Event()
        self._pause = Event()
        self._wake = Event()
        self._cancel = Event()
        self._thread = None
        self._snapshot = {"state":"idle","spend_authorized":False}

    def start(self):
        with self._lock:
            if self._thread is not None:
                raise RuntimeError("Session already started")
            self._thread = Thread(target=self._loop,name="BlackChpokMeshSession",daemon=True)
            self._thread.start()

    def snapshot(self):
        with self._lock:
            result = dict(self._snapshot)
            if "counts" in result:
                result["counts"] = dict(result["counts"])
            return result

    def pause(self):
        self._pause.set()
        self._wake.set()

    def resume(self):
        if not self._cancel.is_set() and not self._stop.is_set():
            self._pause.clear()
            self._wake.set()

    def cancel(self):
        """Schedule durable local cancellation; no network or DB on UI thread."""
        self._cancel.set()
        self._wake.set()

    def stop(self):
        """Stop local scheduling, preserving the job for restart."""
        self._stop.set()
        self._wake.set()

    def stopped(self):
        with self._lock:
            return self._thread is not None and not self._thread.is_alive()

    def _publish(self,state,report=None):
        with self._lock:
            self._snapshot = dict(report or {},state=state,spend_authorized=False)

    def _loop(self):
        while not self._stop.is_set() or self._cancel.is_set():
            self._wake.clear()
            try:
                if self._cancel.is_set():
                    unconfirmed = self.coordinator.cancel()
                    report = self.coordinator.progress()
                    report["remote_cancel_unconfirmed"] = unconfirmed
                    self._publish("canceled",report)
                    return
                if self._pause.is_set():
                    self._publish("paused",self.coordinator.progress())
                    self._wake.wait(max(1,self.interval))
                    continue
                state = self.coordinator.tick(stop=lambda:
                    self._stop.is_set() or self._pause.is_set() or self._cancel.is_set())
                report = self.coordinator.progress()
                counts = report.get("counts",{})
                if report["canceled"]:
                    self._publish("canceled",report)
                    return
                if "claims_complete" in report:
                    if report["claims_complete"]:
                        self._publish("mixed_claims_complete",report)
                        return
                    if report["expired"] or counts.get("verified",0)==report["total"]:
                        self._publish("blocked",report)
                        return
                elif counts.get("verified",0)==report["total"]:
                    self._publish("pieces_verified",report)
                    return
                if self._cancel.is_set() or self._pause.is_set() or self._stop.is_set():
                    continue
                if counts.get("rejected",0) or state=="paused":
                    self._publish("blocked",report)
                    return
                self._publish(state,report)
            except Exception:
                # Do not dump private context/remote error bodies into UI logs.
                self._publish("error")
                return
            self._wake.wait(self.interval)
        self._publish("stopped",self.snapshot())
