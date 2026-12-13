# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: GPU-04/07/14 validate signed transitive predecessors and their current input commitments before lease admission.
# Pass 97/99: durable cleanup ledger, fair restart-safe scheduling and bounded retry counters.
# Remaining: whole-database rollback, independent adapter integration; no live payment authorization.
"""Durable mixed graph control plane. Review/testnet only.

Trusted local adapters must independently validate modality-specific evidence,
enforce disclosure, and return signed result claims. This journal never
executes a model, opens a workspace, or authorizes payment.
"""
from __future__ import annotations

from contextlib import contextmanager
from dataclasses import asdict, dataclass
import math
import sqlite3
from time import time
from uuid import uuid4

from .codemesh_mixed_plan import MixedPlan
from .codemesh_protocol import canonical, commitment, digest_value, identifier, integer, merkle_root
from .codemesh_payment_contract import valid_signature
from .codemesh_wire import _strict_json


@dataclass(frozen=True)
class MixedReceipt:
    plan: str
    node: str
    attempt: str
    inputs: str
    artifact: str
    evidence: str
    reviewer: str
    worker: str
    route: str
    quote_micro: int
    expires: int
    signature: str=""

    def __post_init__(self):
        for value in (self.plan,self.inputs,self.artifact,self.evidence,self.reviewer,self.worker,self.route):
            digest_value(value)
        identifier(self.node)
        identifier(self.attempt)
        integer(self.quote_micro,0,2**63-1)
        integer(self.expires,1,2**63-1)

    def message(self):
        data=asdict(self)
        del data["signature"]
        return bytes.fromhex(commitment("mixed-receipt-v1",data))

    @property
    def digest(self):
        return commitment("mixed-signed-receipt-v1",asdict(self))


class MixedJournal:
    """One job, one immutable trusted reviewer registry, one bounded graph.

    Receipt signer is a trusted acceptance adapter, not the author. The
    signature authenticates an assertion; it cannot prove the adapter ran
    the required checks. The host must independently establish this trust.
    """
    def __init__(self,path,plan,*,reviewers,clock=time):
        if type(plan) is not MixedPlan or type(reviewers) is not dict or set(reviewers)!=set(n.piece_id for n in plan.nodes):
            raise ValueError("Explicit per-node acceptance registry required")
        if not callable(clock):
            raise ValueError("Expected local clock")
        self.path,self.plan,self.clock=str(path),plan,clock
        self.nodes={n.piece_id:n for n in plan.nodes}
        self.reviewers={}
        for node,keys in reviewers.items():
            if type(keys) is not tuple or not 1<=len(keys)<=32:
                raise ValueError("Invalid local reviewer registry")
            self.reviewers[node]=frozenset(digest_value(k) for k in keys)
        if commitment("mixed-review-policy-v1",[(k,sorted(v)) for k,v in sorted(self.reviewers.items())])!=plan.policy_digest:
            raise ValueError("Reviewer registry differs from frozen plan")
        self.children={k:[] for k in self.nodes}
        for n in plan.nodes:
            for parent in n.dependencies:
                self.children[parent].append(n.piece_id)
        with self._db() as db:
            db.execute("CREATE TABLE IF NOT EXISTS mixed_meta (id INTEGER PRIMARY KEY CHECK(id=1), plan TEXT, highwater INTEGER, canceled INTEGER)")
            rows=db.execute("SELECT id,plan FROM mixed_meta LIMIT 2").fetchall()
            if not rows:
                db.execute("INSERT INTO mixed_meta VALUES (1,?,0,0)",(plan.digest,))
            elif rows!=[(1,plan.digest)]:
                raise ValueError("Mixed journal plan mismatch")
            db.execute("""CREATE TABLE IF NOT EXISTS mixed_nodes (
                id TEXT PRIMARY KEY, state TEXT NOT NULL, attempts INTEGER NOT NULL,
                attempt TEXT, worker TEXT, inputs TEXT, deadline INTEGER,
                receipt BLOB, artifact TEXT, evidence TEXT, expires INTEGER,
                quoted INTEGER NOT NULL DEFAULT 0, active_quote INTEGER, route TEXT)""")
            db.execute("""CREATE TABLE IF NOT EXISTS mixed_cleanup (
                attempt TEXT PRIMARY KEY, node TEXT NOT NULL, worker TEXT NOT NULL,
                inputs TEXT NOT NULL, deadline INTEGER NOT NULL, quote INTEGER NOT NULL,
                route TEXT NOT NULL, tries INTEGER NOT NULL DEFAULT 0)""")
            columns={row[1] for row in db.execute("PRAGMA table_info(mixed_cleanup)")}
            if "tries" not in columns:
                db.execute("ALTER TABLE mixed_cleanup ADD COLUMN tries INTEGER NOT NULL DEFAULT 0")
            db.execute("CREATE INDEX IF NOT EXISTS mixed_cleanup_order ON mixed_cleanup(tries,attempt)")
            db.executemany("INSERT OR IGNORE INTO mixed_nodes(id,state,attempts) VALUES (?,'missing',0)",
                           [(k,) for k in self.nodes])
            if {r[0] for r in db.execute("SELECT id FROM mixed_nodes")}!=set(self.nodes):
                raise ValueError("Journal node set mismatch")

    @contextmanager
    def _db(self):
        db=sqlite3.connect(self.path,timeout=2,isolation_level=None)
        try:
            db.execute("PRAGMA trusted_schema=OFF")
            db.execute("PRAGMA synchronous=FULL")
            db.execute("BEGIN IMMEDIATE")
            yield db
            db.commit()
        except BaseException:
            db.rollback()
            raise
        finally:
            db.close()

    def _meta(self,db):
        rows=db.execute("SELECT plan,highwater,canceled FROM mixed_meta LIMIT 2").fetchall()
        if len(rows)!=1 or rows[0][0]!=self.plan.digest:
            raise ValueError("Mixed journal scope mismatch")
        _,last,canceled=rows[0]
        integer(last,0,2**63-1)
        integer(canceled,0,1)
        return last, bool(canceled)

    def _now(self,db):
        value = self.clock()
        if (type(value) not in (int,float) or not 0 <= value < 2**63-1
                or not math.isfinite(value)):
            raise ValueError("Invalid mixed journal clock")
        now = int(value)
        last,canceled = self._meta(db)
        if now<last:
            raise ValueError("Mixed journal clock rollback")
        db.execute("UPDATE mixed_meta SET highwater=? WHERE id=1",(now,))
        return now,bool(canceled)

    def _invalidate(self,db,roots):
        affected=set(roots)
        todo=list(roots)
        while todo:
            for child in self.children[todo.pop()]:
                if child not in affected:
                    affected.add(child)
                    todo.append(child)
        for key in affected:
            self._queue_cleanup(db,key)
        db.executemany("""UPDATE mixed_nodes SET
            state=CASE WHEN attempts>=? THEN 'rejected' ELSE 'missing' END,
            attempt=NULL,worker=NULL,inputs=NULL,deadline=NULL,receipt=NULL,
            artifact=NULL,evidence=NULL,expires=NULL,active_quote=NULL,route=NULL WHERE id=?""",
            [(self.plan.attempts,k) for k in affected])

    def _queue_cleanup(self,db,node):
        db.execute("""INSERT OR IGNORE INTO mixed_cleanup(attempt,node,worker,inputs,deadline,quote,route)
            SELECT attempt,id,worker,inputs,deadline,active_quote,route
            FROM mixed_nodes WHERE id=? AND state='leased'""",(node,))

    def pending_cleanup(self,limit=64,*,reserve=False):
        integer(limit,1,64)
        if type(reserve) is not bool:
            raise ValueError("Expected explicit cleanup reservation flag")
        with self._db() as db:
            self._meta(db)
            rows = db.execute("""SELECT attempt,node,worker,inputs,deadline,quote,route,tries
                FROM mixed_cleanup ORDER BY tries,attempt LIMIT ?""",(limit,)).fetchall()
            result=[]
            for attempt,node,worker,inputs,deadline,quote,route,tries in rows:
                identifier(attempt)
                integer(tries,0,2**63-2)
                if node not in self.nodes:
                    raise ValueError("Unknown cleanup node")
                for value in (worker,inputs,route):
                    digest_value(value)
                integer(deadline,1,self.plan.deadline)
                integer(quote,0,self.nodes[node].cap_micro)
                result.append(dict(plan=self.plan.digest,node=node,attempt=attempt,
                    worker=worker,inputs=inputs,deadline=deadline,quote_micro=quote,route=route))
            if reserve:
                # Count dispatch attempts before I/O so crashes and failures
                # cannot starve later records. This is ordering, not ownership.
                db.executemany("UPDATE mixed_cleanup SET tries=tries+1 WHERE attempt=?",
                               [(lease["attempt"],) for lease in result])
            return tuple(result)

    def acknowledge_cleanup(self,attempt):
        identifier(attempt)
        with self._db() as db:
            self._meta(db)
            return db.execute("DELETE FROM mixed_cleanup WHERE attempt=?",(attempt,)).rowcount==1

    def _refresh(self,db,now):
        roots=[r[0] for r in db.execute("""SELECT id FROM mixed_nodes WHERE
            (state='leased' AND deadline<=?) OR (state='verified' AND expires<=?)""",(now,now))]
        if roots:
            self._invalidate(db,roots)

    def _inputs(self,db,node):
        # Verify only the transitive predecessors, in topological order,
        # with one validated commitment per predecessor per call.
        ancestors=set()
        pending=list(self.nodes[node].dependencies)
        while pending:
            dep=pending.pop()
            if dep not in ancestors:
                ancestors.add(dep)
                pending.extend(self.nodes[dep].dependencies)
        accepted={}
        def expected(key):
            refs=[(dep,*accepted[dep]) for dep in sorted(self.nodes[key].dependencies)]
            return commitment("mixed-inputs-v1",[self.plan.digest,key,self.nodes[key].spec_digest,refs])
        for dep in self.plan.order:
            if dep not in ancestors:
                continue
            row=db.execute("SELECT state,artifact,evidence,receipt,attempt,worker,inputs,route,active_quote,expires FROM mixed_nodes WHERE id=?",(dep,)).fetchone()
            if row is None or row[0]!="verified":
                return None
            _,artifact,evidence,raw,attempt,worker,inputs,route,quote,expires=row
            try:
                if type(raw) is not bytes or not 0<len(raw)<=8192:
                    return None
                decoded=_strict_json(raw)
                if type(decoded) is not dict or canonical(decoded)!=raw:
                    return None
                receipt=MixedReceipt(**decoded)
                if (receipt.plan!=self.plan.digest or receipt.node!=dep
                        or receipt.artifact!=artifact or receipt.digest!=evidence
                        or receipt.attempt!=attempt or receipt.worker!=worker
                        or receipt.inputs!=inputs or inputs!=expected(dep)
                        or receipt.route!=route or receipt.quote_micro!=quote
                        or receipt.expires!=expires or receipt.reviewer==worker
                        or receipt.reviewer not in self.reviewers[dep]
                        or not valid_signature(receipt.reviewer,receipt.message(),receipt.signature)):
                    return None
                accepted[dep]=(digest_value(artifact),digest_value(evidence))
            except (ValueError,TypeError,KeyError,RecursionError):
                return None
        return expected(node)

    def ready(self):
        with self._db() as db:
            now,canceled=self._now(db)
            self._refresh(db,now)
            if canceled or now>=self.plan.deadline:
                return ()
            states=dict(db.execute("SELECT id,state FROM mixed_nodes"))
            slots=self.plan.parallel_limit-sum(s=="leased" for s in states.values())
            if slots<=0:
                return ()
            return tuple(k for k in self.plan.order if states[k]=="missing"
                         and all(states[d]=="verified" for d in self.nodes[k].dependencies)
                         and self._inputs(db,k) is not None)

    def lease(self,node,worker,*,quote_micro,route_digest,expected_inputs,ttl=120,expires=None):
        if node not in self.nodes:
            raise ValueError("Unknown mixed node")
        digest_value(worker)
        digest_value(route_digest)
        digest_value(expected_inputs)
        integer(ttl,1,600)
        if expires is not None:
            integer(expires,1,self.plan.deadline)
        integer(quote_micro,0,self.nodes[node].cap_micro)
        if worker in self.reviewers[node]:
            raise PermissionError("Author cannot be enrolled as own acceptance reviewer")
        with self._db() as db:
            now,canceled=self._now(db)
            self._refresh(db,now)
            if canceled or now>=self.plan.deadline:
                return None
            state,count,quoted=db.execute("SELECT state,attempts,quoted FROM mixed_nodes WHERE id=?",(node,)).fetchone()
            total=db.execute("SELECT COALESCE(SUM(quoted),0) FROM mixed_nodes").fetchone()[0]
            if quoted+quote_micro>self.nodes[node].cap_micro or total+quote_micro>self.plan.cap_micro:
                return None
            if state!="missing" or count>=self.plan.attempts:
                return None
            if db.execute("SELECT COUNT(*) FROM mixed_nodes WHERE state='leased'").fetchone()[0]>=self.plan.parallel_limit:
                return None
            inputs=self._inputs(db,node)
            if inputs is None or inputs!=expected_inputs:
                return None
            attempt=uuid4().hex
            deadline=min(now+ttl,self.plan.deadline,expires if expires is not None else self.plan.deadline)
            if deadline<=now:
                return None
            db.execute("""UPDATE mixed_nodes SET state='leased',attempts=attempts+1,
                attempt=?,worker=?,inputs=?,deadline=?,quoted=quoted+?,active_quote=?,route=? WHERE id=?""",
                (attempt,worker,inputs,deadline,quote_micro,quote_micro,route_digest,node))
            return {"plan":self.plan.digest,"node":node,"attempt":attempt,"worker":worker,
                    "inputs":inputs,"deadline":deadline,"quote_micro":quote_micro,"route":route_digest}

    def active(self):
        with self._db() as db:
            now,canceled=self._now(db)
            self._refresh(db,now)
            if canceled or now>=self.plan.deadline:
                return ()
            return tuple({"plan":self.plan.digest,"node":k,"attempt":a,"worker":w,
                          "inputs":i,"deadline":d,"quote_micro":q,"route":r}
                         for k,a,w,i,d,q,r in db.execute("SELECT id,attempt,worker,inputs,deadline,active_quote,route FROM mixed_nodes WHERE state='leased' ORDER BY id"))

    def accept(self,receipt):
        if type(receipt) is not MixedReceipt or receipt.plan!=self.plan.digest or receipt.node not in self.nodes:
            return False
        with self._db() as db:
            now,canceled=self._now(db)
            self._refresh(db,now)
            row=db.execute("SELECT state,attempt,worker,inputs,deadline,route,active_quote FROM mixed_nodes WHERE id=?",(receipt.node,)).fetchone()
            if (canceled or now>=self.plan.deadline or row[0]!="leased"
                    or row[1]!=receipt.attempt or row[2]==receipt.reviewer
                    or row[2]!=receipt.worker or row[5]!=receipt.route or row[6]!=receipt.quote_micro
                    or row[3]!=receipt.inputs or receipt.inputs!=self._inputs(db,receipt.node)
                    or not now<receipt.expires<=self.plan.deadline
                    or receipt.reviewer not in self.reviewers[receipt.node]
                    or not valid_signature(receipt.reviewer,receipt.message(),receipt.signature)):
                return False
            db.execute("""UPDATE mixed_nodes SET state='verified',receipt=?,artifact=?,evidence=?,expires=? WHERE id=?""",
                       (canonical(asdict(receipt)),receipt.artifact,receipt.digest,receipt.expires,receipt.node))
            return True

    def node_budget(self,node):
        if node not in self.nodes:
            raise ValueError("Unknown mixed node")
        with self._db() as db:
            quoted=db.execute("SELECT quoted FROM mixed_nodes WHERE id=?",(node,)).fetchone()[0]
            integer(quoted,0,self.nodes[node].cap_micro)
            return self.nodes[node].cap_micro-quoted

    def dependency_refs(self,node):
        """Return only current accepted dependency commitments, never payloads."""
        if node not in self.nodes:
            raise ValueError("Unknown mixed node")
        with self._db() as db:
            now,canceled=self._now(db)
            self._refresh(db,now)
            if canceled or now>=self.plan.deadline or self._inputs(db,node) is None:
                return None
            return tuple((k,*db.execute("SELECT artifact,evidence FROM mixed_nodes WHERE id=?",(k,)).fetchone())
                         for k in sorted(self.nodes[node].dependencies))

    def fail(self,node,attempt):
        with self._db() as db:
            now,canceled=self._now(db)
            self._refresh(db,now)
            row=db.execute("SELECT state,attempt FROM mixed_nodes WHERE id=?",(node,)).fetchone()
            if canceled or row!=("leased",attempt):
                return False
            self._invalidate(db,(node,))
            return True

    def cancel(self):
        with self._db() as db:
            self._meta(db)
            for node in self.nodes:
                self._queue_cleanup(db,node)
            db.execute("UPDATE mixed_meta SET canceled=1 WHERE id=1")
            db.execute("UPDATE mixed_nodes SET state='canceled' WHERE state!='verified'")

    def snapshot(self):
        with self._db() as db:
            now,canceled=self._meta(db)
            if not canceled:
                now,canceled=self._now(db)
                self._refresh(db,now)
            rows=db.execute("SELECT id,state,artifact,evidence,expires FROM mixed_nodes").fetchall()
            counts={}
            for _,state,*_ in rows:
                counts[state]=counts.get(state,0)+1
            quoted=db.execute("SELECT COALESCE(SUM(quoted),0) FROM mixed_nodes").fetchone()[0]
            if {r[0] for r in rows}!=set(self.nodes) or len(rows)!=len(self.nodes):
                raise ValueError("Mixed journal node set mismatch")
            integer(quoted,0,self.plan.cap_micro)
            complete=(not canceled and now<self.plan.deadline and all(r[1]=="verified" for r in rows))
            if complete:
                for key,attempt,worker,inputs,raw,artifact,evidence,expires,route,quote in db.execute(
                    "SELECT id,attempt,worker,inputs,receipt,artifact,evidence,expires,route,active_quote FROM mixed_nodes"):
                    try:
                        if type(raw) is not bytes or not 0<len(raw)<=8192:
                            raise ValueError("Invalid receipt encoding")
                        decoded=_strict_json(raw)
                        if type(decoded) is not dict or canonical(decoded)!=raw:
                            raise ValueError("Noncanonical receipt")
                        receipt=MixedReceipt(**decoded)
                        valid=(receipt.plan==self.plan.digest and receipt.node==key
                               and receipt.attempt==attempt and receipt.inputs==inputs==self._inputs(db,key)
                               and receipt.artifact==artifact and receipt.digest==evidence
                               and receipt.expires==expires and now<expires<=self.plan.deadline
                               and receipt.worker==worker and receipt.route==route and receipt.quote_micro==quote
                               and receipt.reviewer!=worker and receipt.reviewer in self.reviewers[key]
                               and valid_signature(receipt.reviewer,receipt.message(),receipt.signature))
                    except (ValueError,TypeError,KeyError,RecursionError):
                        valid=False
                    if not valid:
                        complete=False
                        break
            numbers={key:i+1 for i,key in enumerate(self.plan.order)}
            states={key:(state,attempts) for key,state,attempts in db.execute("SELECT id,state,attempts FROM mixed_nodes")}
            studio_nodes=tuple((numbers[key],self.nodes[key].kind,*states[key],
                tuple(sorted(numbers[d] for d in self.nodes[key].dependencies))) for key in self.plan.order)
            cleanup=db.execute("SELECT COUNT(*) FROM mixed_cleanup").fetchone()[0]
            return {"counts":counts,"total":len(rows),"canceled":canceled,
                    "remote_cancel_unconfirmed":cleanup,
                    "studio_nodes":studio_nodes,
                    "expired":now>=self.plan.deadline,"claims_complete":complete,
                    "quote_committed_micro":quoted,"quote_remaining_micro":self.plan.cap_micro-quoted,
                    "root":merkle_root([(k,a,e) for k,_,a,e,_ in rows]) if complete else None,
                    "spend_authorized":False,"activation_authorized":False}
