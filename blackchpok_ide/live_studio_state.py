# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-08 GPU-04 validate unique local identities and reject inconsistent mixed completion evidence.
"""Small read-only UI projection. No prompts, hashes, paths, logs or network.

Local queue reads are bounded and use the existing UI-owned task list.
Mixed rows are immutable, sanitized observations from the background session.
Neither view grants acceptance, disclosure or spending authority.
"""
from __future__ import annotations

from dataclasses import dataclass
from . import queue_engine as q

MAX_SCAN = 2048
MAX_ROWS = 128
MAX_OPERATION_COUNT = 4096
LOCAL_STATES = {
    q.PENDING:"waiting", q.ANALYZING:"analyzing", q.RUNNING:"running",
    q.VERIFYING:"checking", q.DONE:"done", q.FAILED:"failed",
    q.PAUSED:"paused", q.CANCELLED:"canceled",
}
MIXED_STATES = {"missing":"waiting","leased":"assigned","verified":"verified",
                "rejected":"failed","canceled":"canceled"}
KINDS = frozenset(("code","vision","ocr","image_generate","image_edit",
                   "visual_qa","assemble","preview","final_verify"))


@dataclass(frozen=True)
class OperationSnapshot:
    """Cached local receipts, never task acceptance or current file evidence."""
    status: str = "not_started"
    pending: int = 0
    confirmed: int = 0
    uncertain: int = 0


def operation_snapshot(value) -> OperationSnapshot:
    """Copy only bounded counters published by the trusted task executor.

    Missing legacy fields do not prove that an earlier operation had no effect.
    Unavailable or malformed observations discard previous counts rather than
    presenting stale evidence. This projection never opens a journal.
    """
    if type(value) is not dict:
        return OperationSnapshot("unavailable")
    if not value:
        return OperationSnapshot()
    status = value.get("status")
    if status in ("not_started", "unavailable"):
        return OperationSnapshot(status)
    if status != "available":
        return OperationSnapshot("unavailable")
    counts = tuple(value.get(key) for key in ("pending", "confirmed", "uncertain"))
    if (any(type(count) is not int or not 0 <= count <= MAX_OPERATION_COUNT
            for count in counts) or sum(counts) > MAX_OPERATION_COUNT):
        return OperationSnapshot("unavailable")
    return OperationSnapshot(status, *counts)


@dataclass(frozen=True)
class StudioNode:
    number: int
    kind: str
    state: str
    attempts: int
    dependencies: tuple[int,...]
    operations: OperationSnapshot = OperationSnapshot()
    recovery_required: bool = False


@dataclass(frozen=True)
class StudioSnapshot:
    source: str
    total: int | None
    done: int
    active: int
    failed: int
    nodes: tuple[StudioNode,...]
    state: str
    truncated: bool = False
    quote_micro: int | None = None
    remaining_micro: int | None = None
    remote_cancel_unconfirmed: int | None = None


def local_snapshot(queue, chat_id):
    # No implicit cross-chat aggregation, even if no active chat exists.
    if not chat_id:
        return StudioSnapshot("local",0,0,0,0,(),"no_chat")
    tasks=queue.tasks
    if len(tasks)>MAX_SCAN:
        return StudioSnapshot("local",None,0,0,0,(),"limit")
    mine=[t for t in tasks if t.chat_id==chat_id]
    numbers={t.id:i+1 for i,t in enumerate(mine)}
    if len(numbers)!=len(mine):
        return StudioSnapshot("local",None,0,0,0,(),"unavailable")
    rows=[]
    done=active=failed=0
    for i,t in enumerate(mine):
        state=("interrupted" if t.status==q.PAUSED and getattr(t,"recovery_required",False)
               else LOCAL_STATES.get(t.status,"unknown") if isinstance(t.status,str) else "unknown")
        done+=state=="done"
        active+=state in ("running","analyzing","checking")
        failed+=state=="failed"
        if i<MAX_ROWS:
            # Do not display task text, IDs or private filenames.
            raw_deps=t.depends_on
            deps=tuple(sorted({numbers[d] for d in raw_deps[:32]
                               if isinstance(d,str) and d in numbers and d!=t.id})) if isinstance(raw_deps,(list,tuple)) else ()
            attempts=t.attempts if type(t.attempts) is int and 0<=t.attempts<=100000 else 0
            rows.append(StudioNode(i+1,"local_task",state,attempts,deps,
                operation_snapshot(getattr(t,"operation_summary",{})),
                getattr(t,"recovery_required",False) is True))
    return StudioSnapshot("local",len(mine),done,active,failed,tuple(rows),
                          "paused" if queue.paused else "observed",len(mine)>MAX_ROWS)


def code_snapshot(report):
    """Project journal counts only. A count never identifies an individual piece."""
    from .codemesh_protocol import MAX_PIECES
    if type(report) is not dict:
        raise ValueError("Expected code session snapshot")
    state = report.get("state")
    if type(state) is not str or state not in (
            "waiting", "network_wait", "paused", "blocked", "stopped", "error",
            "canceled", "pieces_verified", "rejected", "terminal"):
        state = "observed"
    if "counts" not in report and "total" not in report:
        return StudioSnapshot("code", None, 0, 0, 0, (),
                              state if state in ("error", "stopped") else "unavailable")
    counts, total = report.get("counts"), report.get("total")
    allowed = ("verified", "leased", "missing", "rejected")
    if (type(total) is not int or not 1 <= total <= MAX_PIECES
            or type(counts) is not dict or len(counts) > len(allowed)
            or any(type(k) is not str or k not in allowed or type(v) is not int
                   or not 0 <= v <= total for k, v in counts.items())
            or sum(counts.values()) != total):
        raise ValueError("Invalid code progress counts")
    done = counts.get("verified", 0)
    if report.get("canceled") is True:
        state = "canceled"
    if state == "pieces_verified" and done != total:
        raise ValueError("Inconsistent code progress")
    return StudioSnapshot("code", total, done, counts.get("leased", 0),
                          counts.get("rejected", 0), (), state)


def mixed_snapshot(report):
    """Validate the bounded numeric projection; never trust a raw remote payload."""
    if type(report) is not dict:
        raise ValueError("Expected session snapshot")
    state=report.get("state","observed")
    if type(state) is not str or state not in (
            "idle","planned","advanced","waiting","verified","network_wait",
            "terminal","blocked","paused","canceled","stopped","error",
            "mixed_claims_complete","busy","rejected","observed"):
        state="observed"
    # A local cancellation is authoritative only for the local journal.
    # Missing confirmation is not evidence that a remote worker stopped.
    unconfirmed=None
    if state=="canceled" and "remote_cancel_unconfirmed" in report:
        unconfirmed=report["remote_cancel_unconfirmed"]
        if type(unconfirmed) is not int or not 0<=unconfirmed<=MAX_ROWS*8:
            raise ValueError("Invalid remote cancellation count")
    raw=report.get("studio_nodes")
    if raw is None:
        # The session intentionally publishes no graph on an exception.
        # Preserve negative/stop states, but never claim verification without rows.
        empty_state=state if state in ("error","stopped","canceled","blocked",
                                     "paused","network_wait","rejected") else "unavailable"
        return StudioSnapshot("mixed",None,0,0,0,(),empty_state,
                              remote_cancel_unconfirmed=unconfirmed)
    if type(raw) is not tuple or not 1<=len(raw)<=MAX_ROWS:
        raise ValueError("Invalid bounded projection")
    rows=[]
    for index,row in enumerate(raw,1):
        if type(row) is not tuple or len(row)!=5:
            raise ValueError("Invalid studio node")
        number,kind,node_state,attempts,deps=row
        if (type(number) is not int or number!=index or type(kind) is not str
                or kind not in KINDS or type(node_state) is not str
                or node_state not in MIXED_STATES or type(attempts) is not int
                or not 0<=attempts<=8 or type(deps) is not tuple or len(deps)>32
                or any(type(d) is not int or not 1<=d<number for d in deps)
                or len(set(deps))!=len(deps)):
            raise ValueError("Invalid studio node scope")
        rows.append(StudioNode(number,kind,MIXED_STATES[node_state],attempts,deps))
    if state=="mixed_claims_complete" and any(n.state!="verified" for n in rows):
        raise ValueError("Inconsistent mixed completion evidence")
    def amount(key):
        v=report.get(key)
        return v if type(v) is int and 0<=v<=21_000_000_000_000 else None
    return StudioSnapshot("mixed",len(rows),sum(n.state=="verified" for n in rows),
        sum(n.state=="assigned" for n in rows),sum(n.state=="failed" for n in rows),
        tuple(rows),state,False,amount("quote_committed_micro"),
        amount("quote_remaining_micro"),unconfirmed)
