# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-14/15 deny stale or rolled-back cache evidence and malformed context before hashing.
"""Verifier-local exact-input PASS cache for deterministic checks only.

The frozen gate implementation includes the cache policy. No cross-job
reuse, no remote cache imports, no payment authority. A cache hit cannot
extend the original check's expiry. Never cache integrity, scope, security,
delivery, challenge or integration verdicts.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass, replace
from hashlib import sha256
from contextlib import contextmanager
import sqlite3
from threading import Lock
from time import time

from .codemesh_protocol import canonical, commitment, digest_value, integer
from .codemesh_wire import public_key_hex
from .codemesh_verification import GateInput, GateVerdict

MAX_ROWS = 4096
MAX_CONTEXT = 8*1024*1024
CACHEABLE = frozenset(("syntax","functional","targeted_tests"))


@dataclass(frozen=True)
class CacheProfile:
    gate: str
    checker: str
    runtime: str
    ttl: int = 120

    def __post_init__(self):
        if self.gate not in CACHEABLE:
            raise ValueError("Gate is not eligible for deterministic cache")
        digest_value(self.checker)
        digest_value(self.runtime)
        integer(self.ttl,1,300)

    @property
    def implementation(self):
        return commitment("cache-enabled-checker-v1",asdict(self))


@dataclass(frozen=True)
class CachedPass:
    key: str
    issued: int
    expires: int
    signature: str = ""

    def message(self):
        return bytes.fromhex(commitment("cached-pass-v1",[self.key,self.issued,self.expires]))


class PassCache:
    def __init__(self,path,*,manifest,signer,clock=time):
        self.path=str(path)
        self.manifest=digest_value(manifest)
        self.signer=signer
        self.verifier=public_key_hex(signer)
        if not callable(clock):
            raise ValueError("Expected trusted clock")
        self.clock=clock
        self._clock_lock=Lock()
        self._highwater=None
        with self._db() as db:
            db.execute("CREATE TABLE IF NOT EXISTS scope (id INTEGER PRIMARY KEY CHECK(id=1), manifest TEXT, verifier TEXT)")
            row=db.execute("SELECT manifest,verifier FROM scope WHERE id=1").fetchone()
            if row is None:
                db.execute("INSERT INTO scope VALUES (1,?,?)",(self.manifest,self.verifier))
            elif row!=(self.manifest,self.verifier):
                raise ValueError("Cache scope mismatch")
            db.execute("""CREATE TABLE IF NOT EXISTS passes (
                key TEXT PRIMARY KEY, issued INTEGER NOT NULL,
                expires INTEGER NOT NULL, signature TEXT NOT NULL)""")
            db.execute("CREATE INDEX IF NOT EXISTS pass_expiry ON passes(expires)")

    @contextmanager
    def _db(self):
        db=sqlite3.connect(self.path,timeout=1,isolation_level=None)
        try:
            db.execute("BEGIN IMMEDIATE")
            yield db
            db.commit()
        except BaseException:
            db.rollback()
            raise
        finally:
            db.close()

    def now(self):
        with self._clock_lock:
            now=integer(int(self.clock()),0,2**63-301)
            if self._highwater is not None and now<self._highwater:
                raise ValueError("Cache clock rollback")
            self._highwater=now
            return now

    def read(self,key,ttl):
        digest_value(key)
        integer(ttl,1,300)
        now=self.now()
        with self._db() as db:
            row=db.execute("SELECT issued,expires,signature FROM passes WHERE key=?",(key,)).fetchone()
        if row is None:
            return None
        try:
            record=CachedPass(key,*row)
            integer(record.issued,0,now)
            integer(record.expires,now+1,record.issued+ttl)
            if type(record.signature) is not str or len(record.signature)!=128:
                return None
            self.signer.public_key().verify(bytes.fromhex(record.signature),record.message())
            return record if self.now()<record.expires else None
        except Exception:
            return None

    def record(self,key,ttl,*,started):
        digest_value(key)
        integer(ttl,1,300)
        now=self.now()
        integer(started,0,now)
        expires=started+ttl
        if expires<=now:
            return None
        record=CachedPass(key,started,expires)
        record=replace(record,signature=self.signer.sign(record.message()).hex())
        with self._db() as db:
            db.execute("DELETE FROM passes WHERE expires<=?",(now,))
            if db.execute("SELECT COUNT(*) FROM passes").fetchone()[0]>=MAX_ROWS:
                db.execute("DELETE FROM passes WHERE key=(SELECT key FROM passes ORDER BY expires,key LIMIT 1)")
            db.execute("INSERT OR REPLACE INTO passes VALUES (?,?,?,?)",
                       (key,record.issued,record.expires,record.signature))
        return record


class CachedGate:
    """Explicitly approved deterministic checker with full scoped input key.

    The checker must be hermetic and independent of attempt ID, time, mutable
    state and external services. The approved profile runtime digest commits
    the harness/toolchain/options. The registry must use implementation,
    not the underlying checker digest. The signer must match the actual
    verifier. Untrusted peers cannot configure this wrapper.
    """
    def __init__(self,profile,cache,check):
        if type(profile) is not CacheProfile or type(cache) is not PassCache or not callable(check):
            raise ValueError("Explicit trusted deterministic checker required")
        self.profile,self.cache,self.check=profile,cache,check

    @property
    def implementation(self):
        return self.profile.implementation

    def __call__(self,subject,context,stop):
        from collections.abc import Mapping
        if (type(subject) is not GateInput or type(subject.body) is not bytes
                or not isinstance(context,Mapping) or subject.manifest_digest!=self.cache.manifest
                or subject.verifier_key!=self.cache.verifier or stop()
                or sha256(subject.body).hexdigest()!=subject.artifact_digest
                or len(context)>256):
            return "UNKNOWN"
        total=0
        refs=[]
        items=tuple(context.items())
        if len(items)>256 or any(type(d) is not str or type(b) is not bytes for d,b in items):
            return "UNKNOWN"
        for digest,body in sorted(items):
            try:
                digest_value(digest)
            except ValueError:
                return "UNKNOWN"
            total+=len(body)
            if total>MAX_CONTEXT or sha256(body).hexdigest()!=digest:
                return "UNKNOWN"
            refs.append(digest)
        key=commitment("exact-gate-cache-v1",[subject.manifest_digest,subject.subject,
            subject.input_digest,subject.artifact_digest,subject.environment,
            subject.verifier_key,subject.worker_key,self.implementation,refs])
        try:
            cached=self.cache.read(key,self.profile.ttl)
        except sqlite3.Error:
            cached=None
        except (ValueError,TypeError,OverflowError):
            return "UNKNOWN"
        try:
            started=self.cache.now()
        except (ValueError,TypeError,OverflowError):
            return "UNKNOWN"
        if cached is not None and not stop() and started<cached.expires:
            return GateVerdict("PASS",cached.expires)
        result=self.check(subject,context,stop)
        if result!="PASS" or stop():
            return "UNKNOWN" if stop() else result
        expires=started+self.profile.ttl
        try:
            if self.cache.now()>=expires:
                return "UNKNOWN"
        except (ValueError,TypeError,OverflowError):
            return "UNKNOWN"
        try:
            self.cache.record(key,self.profile.ttl,started=started)
        except sqlite3.Error:
            pass  # A fresh real check may still supply a bounded verdict.
        except (ValueError,TypeError,OverflowError):
            return "UNKNOWN"
        try:
            return GateVerdict("PASS",expires) if not stop() and self.cache.now()<expires else "UNKNOWN"
        except (ValueError,TypeError,OverflowError):
            return "UNKNOWN"
