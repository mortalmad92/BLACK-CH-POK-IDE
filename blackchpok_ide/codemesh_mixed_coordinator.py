# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-04/07 pass absolute observation expiration through route admission.
"""Bounded mixed task coordinator for controlled synthetic testnet jobs.

Adapters are explicitly provisioned by the trusted host, not constructed
from agent output or DHT advertisements. Advance must be idempotent for the
same lease, including restart. No local execution fallback or wallet access.
"""
from __future__ import annotations

from dataclasses import dataclass
from threading import Lock

from .codemesh_mixed_journal import MixedJournal, MixedReceipt
from .codemesh_protocol import commitment, digest_value, integer


@dataclass(frozen=True)
class Route:
    worker: str
    digest: str
    quote_micro: int
    ttl: int=120
    expires: int|None=None

    def __post_init__(self):
        digest_value(self.worker)
        digest_value(self.digest)
        integer(self.quote_micro,0,2**63-1)
        integer(self.ttl,1,600)
        if self.expires is not None:
            integer(self.expires,1,2**63-1)


class MixedCoordinator:
    """One bounded control action per tick; call on a background thread.

    Each registered adapter supplies choose(node, refs, budget), advance(
    node, lease, refs, stop), cancel(node, lease). advance returns None
    while waiting or an independently validated signed MixedReceipt.
    Adapter failures never imply acceptance. Real remote cancellation is
    best effort; the journal fences all late results regardless.
    """
    def __init__(self,journal,*,adapters):
        if type(journal) is not MixedJournal or type(adapters) is not dict:
            raise ValueError("Explicit local mixed execution configuration required")
        if set(adapters)!={n.kind for n in journal.plan.nodes}:
            raise ValueError("Every task kind requires a registered adapter")
        for adapter in adapters.values():
            if not all(callable(getattr(adapter,m,None)) for m in ("choose","advance","cancel")):
                raise ValueError("Incomplete mixed adapter")
        self.journal=journal
        self.adapters=dict(adapters)
        self._lock=Lock()
        self._ready_cursor=0
        self._active_cursor=0
        self._prefer_active=False
        self._known={}

    def _reconcile(self,leases):
        active={l["attempt"]:l for l in leases}
        for attempt,lease in tuple(self._known.items()):
            if attempt not in active:
                node=self.journal.nodes[lease["node"]]
                try:
                    self.adapters[node.kind].cancel(node,lease)
                except Exception:
                    pass  # Local fencing is authoritative; remote expiry remains.
                self._known.pop(attempt,None)
        self._known.update(active)

    def _start(self,ready,stop):
        if not ready:
            return False
        key=ready[self._ready_cursor%len(ready)]
        self._ready_cursor+=1
        node=self.journal.nodes[key]
        refs=self.journal.dependency_refs(key)
        if refs is None or stop():
            return False
        try:
            route=self.adapters[node.kind].choose(node,refs,self.journal.node_budget(key))
        except OSError:
            # A transient route lookup must not stop other ready/active tasks.
            return False
        if route is None or stop():
            return False
        if type(route) is not Route:
            raise ValueError("Unapproved route descriptor")
        inputs=commitment("mixed-inputs-v1",[self.journal.plan.digest,key,node.spec_digest,refs])
        lease=self.journal.lease(key,route.worker,quote_micro=route.quote_micro,
            route_digest=route.digest,expected_inputs=inputs,ttl=route.ttl,expires=route.expires)
        if lease is None:
            return False
        self._known[lease["attempt"]]=lease
        return True

    def _advance(self,leases,stop):
        lease=leases[self._active_cursor%len(leases)]
        self._active_cursor+=1
        node=self.journal.nodes[lease["node"]]
        refs=self.journal.dependency_refs(node.piece_id)
        if refs is None or stop():
            return "waiting"
        try:
            if commitment("mixed-inputs-v1",[self.journal.plan.digest,node.piece_id,node.spec_digest,refs])!=lease["inputs"]:
                raise ValueError("Dependency scope changed")
            result=self.adapters[node.kind].advance(node,lease,refs,stop)
            if result is None or stop():
                return "waiting"
            if (type(result) is not MixedReceipt or result.node!=node.piece_id
                    or result.attempt!=lease["attempt"] or not self.journal.accept(result)):
                raise ValueError("Invalid mixed acceptance claim")
            self._known.pop(lease["attempt"],None)
            return "verified"
        except PermissionError:
            self.journal.fail(node.piece_id,lease["attempt"])
            return "blocked"
        except (ValueError,TypeError,KeyError):
            self.journal.fail(node.piece_id,lease["attempt"])
            return "rejected"
        except OSError:
            return "network_wait"

    def tick(self,*,stop=lambda:False):
        if not self._lock.acquire(blocking=False):
            return "busy"
        try:
            if stop():
                return "paused"
            report=self.journal.snapshot()
            leases=self.journal.active()
            self._reconcile(leases)
            if report["canceled"] or report["expired"] or report["claims_complete"]:
                return "terminal"
            if report["counts"].get("rejected"):
                return "blocked"
            ready=self.journal.ready()
            self._prefer_active=not self._prefer_active
            if leases and self._prefer_active:
                return self._advance(leases,stop)
            if self._start(ready,stop):
                return "planned"
            if leases:
                return self._advance(leases,stop)
            return "waiting"
        finally:
            self._lock.release()

    def cancel(self):
        with self._lock:
            leases=self.journal.active()
            self.journal.cancel()
            self._known.update({l["attempt"]:l for l in leases})
            unconfirmed=0
            for lease in self._known.values():
                node=self.journal.nodes[lease["node"]]
                try:
                    if self.adapters[node.kind].cancel(node,lease) is not True:
                        unconfirmed+=1
                except Exception:
                    unconfirmed+=1
            self._known.clear()
            return unconfirmed

    def progress(self):
        return self.journal.snapshot()
