# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-12 bound current signed reputation history and reject corrupted challenge records.
"""Local evidence-backed benchmark reputation, controlled testnet only.

The local operator enrolls model/operator identities and trusted independent
evaluators. Signatures authenticate their claims, not the truth of the
benchmark or physical operator independence. No blockchain, spending,
disclosure or execution authorization is conferred by reputation.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass
from functools import lru_cache
from contextlib import contextmanager
import json
import sqlite3
from time import time
from uuid import uuid4

from .codemesh_protocol import canonical, commitment, digest_value, identifier, integer, ROLES
from .codemesh_wire import public_key_hex

MAX_ROWS=8192
MAX_AGE=30*86400
MAX_TTL=900
MAX_PEERS=4096
OUTCOMES=frozenset(("accepted","rejected","unavailable","owner_busy","canceled"))


@dataclass(frozen=True)
class ProviderIdentity:
    key: str
    operator: str
    model: str
    role: str
    environment: str

    def __post_init__(self):
        for value in (self.key,self.model,self.environment):
            digest_value(value)
        identifier(self.operator)
        if self.role not in ROLES:
            raise ValueError("Invalid provider role")

    @property
    def digest(self):
        return commitment("reputation-identity-v1",asdict(self))


@dataclass(frozen=True)
class Evaluator:
    key: str
    operator: str

    def __post_init__(self):
        digest_value(self.key)
        identifier(self.operator)


@dataclass(frozen=True)
class Benchmark:
    suite: str
    workload: str
    cases: int

    def __post_init__(self):
        digest_value(self.suite)
        identifier(self.workload)
        integer(self.cases,1,4096)

    @property
    def digest(self):
        return commitment("reputation-benchmark-v1",asdict(self))


@dataclass(frozen=True)
class Challenge:
    scope: str
    nonce: str
    identity: str
    benchmark: str
    evaluator: str
    issued: int
    deadline: int

    def __post_init__(self):
        for v in (self.scope,self.identity,self.benchmark,self.evaluator):
            digest_value(v)
        identifier(self.nonce)
        integer(self.issued,0,2**63-1)
        integer(self.deadline,self.issued+1,min(self.issued+MAX_TTL,2**63-1))

    @property
    def digest(self):
        return commitment("reputation-challenge-v1",asdict(self))


@dataclass(frozen=True)
class Assessment:
    challenge: str
    evaluator: str
    outcome: str
    passed: int
    total: int
    elapsed_ms: int
    signature: str=""

    def __post_init__(self):
        digest_value(self.challenge)
        digest_value(self.evaluator)
        if self.outcome not in OUTCOMES:
            raise ValueError("Unknown assessment outcome")
        integer(self.total,1,4096)
        integer(self.passed,0,self.total)
        integer(self.elapsed_ms,0,86400000)
        if self.outcome=="accepted" and (self.passed!=self.total or self.elapsed_ms==0):
            raise ValueError("Accepted benchmark must pass every case")
        if self.outcome=="rejected" and (self.passed==self.total or self.elapsed_ms==0):
            raise ValueError("Rejected benchmark must contain a failed case")
        if self.outcome not in ("accepted","rejected") and self.passed!=0:
            raise ValueError("Unavailable work is not functional evidence")

    def message(self):
        payload=asdict(self)
        del payload["signature"]
        return bytes.fromhex(commitment("reputation-assessment-v1",payload))


class ReputationBook:
    """One local trust-policy scope; synthetic/public benchmark data only.

    One challenge per operator/model/role/benchmark/day, including key
    changes within the same operator. This limits score farming but cannot
    prevent Sybil identities or colluding trusted evaluators. Assessments
    are accepted once, only against locally issued challenges. No imported
    ratings, user reviews, or peer-supplied counters.
    """
    def __init__(self,path,*,scope,providers,evaluators,benchmarks,clock=time):
        self.path=str(path)
        self.scope=digest_value(scope)
        self.clock=clock
        self.providers=self._mapping(providers,ProviderIdentity,lambda p:p.digest)
        self.evaluators=self._mapping(evaluators,Evaluator,lambda e:e.key)
        self.benchmarks=self._mapping(benchmarks,Benchmark,lambda b:b.digest)
        key_operators={}
        for obj in (*self.providers.values(),*self.evaluators.values()):
            if key_operators.setdefault(obj.key,obj.operator)!=obj.operator:
                raise ValueError("Inconsistent operator attribution")
        # Only exact immutable signed claims are memoized; time windows and
        # local quarantine are still checked on every scoring pass.
        self._valid_cached=lru_cache(maxsize=MAX_ROWS)(self._valid)
        self.registry_digest=commitment("reputation-registry-v1",[
            sorted(self.providers),sorted((e.key,e.operator) for e in self.evaluators.values()),
            sorted(self.benchmarks)])
        with self._db() as db:
            db.execute("CREATE TABLE IF NOT EXISTS scope (id INTEGER PRIMARY KEY CHECK(id=1), digest TEXT, highwater INTEGER, registry TEXT)")
            row=db.execute("SELECT digest,registry FROM scope WHERE id=1").fetchone()
            if row is None:
                db.execute("INSERT INTO scope VALUES (1,?,0,?)",(self.scope,self.registry_digest))
            elif row!=(self.scope,self.registry_digest):
                raise ValueError("Reputation scope mismatch")
            db.execute("""CREATE TABLE IF NOT EXISTS challenges (
                digest TEXT PRIMARY KEY, payload BLOB NOT NULL, bucket TEXT NOT NULL UNIQUE,
                deadline INTEGER NOT NULL, issued INTEGER NOT NULL,
                assessment BLOB, recorded INTEGER)""")
            db.execute("CREATE INDEX IF NOT EXISTS challenge_age ON challenges(issued)")
            db.execute("""CREATE TABLE IF NOT EXISTS quarantined (
                identity TEXT PRIMARY KEY, reason TEXT NOT NULL)""")

    @staticmethod
    def _mapping(values,kind,key):
        from types import MappingProxyType
        if type(values) is not tuple or not 1<=len(values)<=MAX_PEERS:
            raise ValueError("Invalid local trust registry")
        if any(type(v) is not kind for v in values):
            raise ValueError("Invalid registry member")
        mapping={key(v):v for v in values}
        if len(mapping)!=len(values):
            raise ValueError("Duplicate registry member")
        return MappingProxyType(mapping)

    @contextmanager
    def _db(self):
        db=sqlite3.connect(self.path,timeout=1,isolation_level=None)
        try:
            db.execute("PRAGMA synchronous=FULL")
            db.execute("BEGIN IMMEDIATE")
            yield db
            db.commit()
        except BaseException:
            db.rollback()
            raise
        finally:
            db.close()

    def _now(self,db):
        now=integer(int(self.clock()),0,2**63-1-MAX_TTL)
        last=db.execute("SELECT highwater FROM scope WHERE id=1").fetchone()[0]
        if now<last:
            raise ValueError("Clock rollback: reputation unavailable")
        db.execute("UPDATE scope SET highwater=? WHERE id=1",(now,))
        return now

    def issue(self,identity,benchmark,evaluator,*,ttl=300):
        if (identity not in self.providers or benchmark not in self.benchmarks
                or evaluator not in self.evaluators):
            raise PermissionError("Unenrolled benchmark participants")
        provider=self.providers[identity]
        auditor=self.evaluators[evaluator]
        if provider.key==auditor.key or provider.operator==auditor.operator:
            raise PermissionError("Self/same-operator assessment forbidden")
        integer(ttl,1,MAX_TTL)
        with self._db() as db:
            now=self._now(db)
            if db.execute("SELECT 1 FROM quarantined WHERE identity=?",(identity,)).fetchone():
                return None
            db.execute("DELETE FROM challenges WHERE issued<?",(max(0,now-MAX_AGE),))
            if db.execute("SELECT COUNT(*) FROM challenges").fetchone()[0]>=MAX_ROWS:
                return None
            bucket=commitment("benchmark-rate-v1",[provider.operator,provider.model,
                   provider.role,provider.environment,benchmark,now//86400])
            if db.execute("SELECT 1 FROM challenges WHERE bucket=?",(bucket,)).fetchone():
                return None
            challenge=Challenge(self.scope,uuid4().hex,identity,benchmark,evaluator,now,now+ttl)
            db.execute("INSERT INTO challenges VALUES (?,?,?,?,?,NULL,NULL)",
                       (challenge.digest,canonical(asdict(challenge)),bucket,challenge.deadline,now))
            return challenge

    def _valid(self,challenge,assessment):
        if (challenge.scope!=self.scope or assessment.challenge!=challenge.digest
                or assessment.evaluator!=challenge.evaluator
                or challenge.identity not in self.providers
                or challenge.benchmark not in self.benchmarks
                or challenge.evaluator not in self.evaluators
                or assessment.total!=self.benchmarks[challenge.benchmark].cases
                or assessment.elapsed_ms>(challenge.deadline-challenge.issued)*1000):
            return False
        provider=self.providers[challenge.identity]
        auditor=self.evaluators[challenge.evaluator]
        if provider.key==auditor.key or provider.operator==auditor.operator:
            return False
        try:
            if type(assessment.signature) is not str or len(assessment.signature)!=128:
                return False
            from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
            Ed25519PublicKey.from_public_bytes(bytes.fromhex(auditor.key)).verify(
                bytes.fromhex(assessment.signature),assessment.message())
            return True
        except Exception:
            return False

    def record(self,assessment):
        if type(assessment) is not Assessment:
            return False
        with self._db() as db:
            now=self._now(db)
            row=db.execute("SELECT payload,assessment FROM challenges WHERE digest=?",
                           (assessment.challenge,)).fetchone()
            if row is None or row[1] is not None:
                return False
            try:
                challenge=Challenge(**json.loads(row[0]))
            except (ValueError,TypeError,KeyError,RecursionError):
                return False
            if (challenge.digest!=assessment.challenge or not challenge.issued<=now<challenge.deadline
                    or not self._valid(challenge,assessment)):
                return False
            db.execute("UPDATE challenges SET assessment=?,recorded=? WHERE digest=?",
                       (canonical(asdict(assessment)),now,assessment.challenge))
            return True

    def quarantine(self,identity,reason):
        """Explicit local operator decision, not automatic fraud accusation."""
        if identity not in self.providers:
            raise ValueError("Unknown identity")
        identifier(reason)
        with self._db() as db:
            db.execute("INSERT OR REPLACE INTO quarantined VALUES (?,?)",(identity,reason))

    def restore(self,identity,*,confirmed=False):
        if confirmed is not True or identity not in self.providers:
            raise PermissionError("Explicit local review required")
        with self._db() as db:
            return db.execute("DELETE FROM quarantined WHERE identity=?",(identity,)).rowcount==1

    def scores(self,identities,benchmark):
        """Bounded local summary; old observations decay by a 30-day window.

        Quality and availability are separate. Owner-busy/canceled outcomes
        are neutral. Conservative two-observation prior avoids a perfect
        rating after a single success. No score grants access or payment.
        """
        if (type(identities) is not tuple or len(identities)>MAX_PEERS
                or benchmark not in self.benchmarks
                or any(i not in self.providers for i in identities)):
            raise ValueError("Unknown reputation scope")
        from statistics import median_low
        wanted=set(identities)
        counts={i:{"accepted":0,"rejected":0,"unavailable":0,"latencies":[],
                   "evaluators":set()} for i in wanted}
        with self._db() as db:
            now=self._now(db)
            rows=db.execute("SELECT digest,payload,assessment,recorded FROM challenges WHERE assessment IS NOT NULL AND issued>=? LIMIT ?",
                            (max(0,now-MAX_AGE),MAX_ROWS+1)).fetchall()
            if len(rows)>MAX_ROWS:
                raise ValueError("Reputation history exceeds local limit")
            denied={r[0] for r in db.execute("SELECT identity FROM quarantined")}
        for digest,raw,result,recorded in rows:
            try:
                challenge=Challenge(**json.loads(raw))
                if (challenge.identity not in wanted or challenge.benchmark!=benchmark
                        or challenge.digest!=digest or not challenge.issued<=recorded<challenge.deadline
                        or recorded>now or challenge.issued<max(0,now-MAX_AGE)):
                    continue
                evidence=Assessment(**json.loads(result))
                if not self._valid_cached(challenge,evidence):
                    continue
            except (ValueError,TypeError,KeyError,RecursionError):
                continue
            if evidence.outcome not in ("accepted","rejected","unavailable"):
                continue
            c=counts[challenge.identity]
            c[evidence.outcome]+=1
            if evidence.outcome in ("accepted","rejected"):
                c["evaluators"].add(self.evaluators[evidence.evaluator].operator)
            if evidence.outcome=="accepted":
                c["latencies"].append(evidence.elapsed_ms)
        result={}
        for identity,c in counts.items():
            quality=c["accepted"]+c["rejected"]
            total=quality+c["unavailable"]
            result[identity]={"samples":total,"quality_samples":quality,
                "evaluator_operators":len(c["evaluators"]),
                "quality_bp":10000*(c["accepted"]+1)//(quality+2),
                "reliability_bp":10000*(quality+1)//(total+2),
                "median_ms":median_low(c["latencies"]) if c["latencies"] else None,
                "quarantined":identity in denied,
                "accepted":c["accepted"],"rejected":c["rejected"],"unavailable":c["unavailable"]}
        return result
