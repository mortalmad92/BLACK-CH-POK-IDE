# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: GPU-04/14/18 durable lease clock, bounded local trust policy and cancellation fence.
# Remaining: database rollback resistance, full evidence lifecycle and physical acceptance.
"""Durable, bounded CodeMesh staging journal; review-only.

Stores opaque candidate bytes, not executable files. No sandbox, transport,
wallet, workspace write, or production acceptance authority. Use one database
per locally approved job in a private directory (not inside a Git workspace).
"""
from __future__ import annotations

from contextlib import contextmanager
from dataclasses import asdict
import json
import math
import sqlite3
from time import time
from uuid import uuid4

from .codemesh_protocol import (
    Evidence, Manifest, blob_digest, canonical, commitment, digest_value,
    identifier, integer, merkle_root, payment_preview, verify_evidence,
)

from .codemesh_storage import StorageCodec
from .codemesh_wire import validate_trusted_keys

MAX_STORAGE = 64 * 1024 * 1024


class PieceJournal:
    def __init__(self, path, manifest: Manifest, *, trusted_keys,
                 allowed_environments, clock=time, storage_key=None):
        if type(manifest) is not Manifest:
            raise ValueError("Expected approved manifest")
        self.path = str(path)
        self.manifest = manifest
        self.manifest_digest = manifest.digest
        self._codec = StorageCodec(manifest=self.manifest_digest,store_kind="piece-journal",key=storage_key)
        self.specs = {p.piece_id: p for p in manifest.pieces}
        self.trusted_keys = validate_trusted_keys(trusted_keys)
        self.environments = validate_trusted_keys(allowed_environments)
        if not callable(clock):
            raise ValueError("Expected trusted journal clock")
        self.clock = clock
        self.dependents = {key: [] for key in self.specs}
        for piece in manifest.pieces:
            for dependency in piece.dependencies:
                self.dependents[dependency].append(piece.piece_id)
        self.policy = commitment("journal-policy", [sorted(self.trusted_keys),
                                                    sorted(self.environments)])
        # This digest is a prototype policy format; callers must explicitly
        # freeze it in the approved manifest rather than let peers supply it.
        if manifest.policy_digest != self.policy:
            raise ValueError("Trust policy differs from frozen manifest")
        with self._transaction() as db:
            self._codec.bind(db)
            db.execute("CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
            db.execute("""CREATE TABLE IF NOT EXISTS pieces (
                id TEXT PRIMARY KEY, state TEXT NOT NULL, count INTEGER NOT NULL DEFAULT 0,
                attempt TEXT, worker TEXT, until_ts INTEGER, inputs TEXT,
                content TEXT, evidence TEXT, evidence_digest TEXT, reason TEXT
            )""")
            db.execute("CREATE TABLE IF NOT EXISTS blobs (digest TEXT PRIMARY KEY, body BLOB NOT NULL)")
            if "evidence_until" not in {row[1] for row in db.execute("PRAGMA table_info(pieces)")}:
                db.execute("ALTER TABLE pieces ADD COLUMN evidence_until INTEGER")
                for key, raw in db.execute("SELECT id,evidence FROM pieces WHERE state=\'verified\'").fetchall():
                    try:
                        until = integer(json.loads(raw)["expires_at"], 1, manifest.deadline)
                    except (ValueError, TypeError, KeyError):
                        until = 0
                    db.execute("UPDATE pieces SET evidence_until=? WHERE id=?", (until,key))
            row = db.execute("SELECT value FROM meta WHERE key='manifest'").fetchone()
            if row is None:
                db.execute("INSERT INTO meta VALUES ('manifest', ?)", (self.manifest_digest,))
                db.executemany("INSERT INTO pieces(id,state) VALUES (?, 'missing')",
                               [(key,) for key in self.specs])
            elif row[0] != self.manifest_digest:
                raise ValueError("Journal is bound to another manifest")
            if {r[0] for r in db.execute("SELECT id FROM pieces")} != set(self.specs):
                raise ValueError("Journal piece set mismatch")

    @contextmanager
    def _transaction(self):
        db = sqlite3.connect(self.path, timeout=2.0, isolation_level=None)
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

    def _now(self, db):
        """Advance a durable clock fence before using time-sensitive evidence."""
        value = self.clock()
        if (type(value) not in (int, float) or not 0 <= value < 2**63 - 1
                or not math.isfinite(value)):
            raise PermissionError("Invalid journal clock")
        now = int(value)
        row = db.execute("SELECT value FROM meta WHERE key='clock_high_water'").fetchone()
        if row is not None:
            try:
                previous = integer(int(row[0]), 0, 2**63 - 1)
            except (ValueError, TypeError, OverflowError) as exc:
                raise PermissionError("Invalid journal clock fence") from exc
            if now < previous:
                raise PermissionError("Journal clock rollback")
        db.execute("""INSERT INTO meta VALUES ('clock_high_water',?)
            ON CONFLICT(key) DO UPDATE SET value=excluded.value""", (str(now),))
        return now

    def _expire(self, db, now):
        expired_leases = db.execute("""UPDATE pieces SET state=CASE WHEN count>=? THEN 'rejected' ELSE 'missing' END,
            attempt=NULL, worker=NULL, until_ts=NULL, inputs=NULL, content=NULL,
            evidence=NULL,evidence_digest=NULL,evidence_until=NULL,reason='lease_expired'
            WHERE state='leased' AND until_ts<=?""", (self.manifest.attempts, now))
        expired = [row[0] for row in db.execute("SELECT id FROM pieces WHERE state='verified' AND (evidence_until IS NULL OR evidence_until<=?)", (now,))]
        if expired:
            self._invalidate(db, expired, "evidence_expired", retain_expired=True)
        elif expired_leases.rowcount:
            db.execute("DELETE FROM blobs WHERE digest NOT IN (SELECT content FROM pieces WHERE content IS NOT NULL)")

    def _invalidate(self, db, roots, reason, *, retain_expired=False):
        """Invalidate affected descendants only; preserve unrelated verified pieces."""
        affected, queue = set(roots), list(roots)
        while queue:
            for child in self.dependents[queue.pop()]:
                if child not in affected:
                    affected.add(child)
                    queue.append(child)
        retained = []
        if retain_expired:
            for key in roots:
                row = db.execute("SELECT attempt,worker,inputs,content,evidence,evidence_digest,evidence_until,count FROM pieces WHERE id=? AND state='verified'",(key,)).fetchone()
                if row and row[-1]<self.manifest.attempts and all(v is not None for v in row):
                    retained.append((*row[:-1],key))
        db.executemany("""UPDATE pieces SET
            state=CASE WHEN count>=? THEN 'rejected' ELSE 'missing' END,
            attempt=NULL,worker=NULL,until_ts=NULL,inputs=NULL,content=NULL,
            evidence=NULL,evidence_digest=NULL,evidence_until=NULL,reason=? WHERE id=?""",
            [(self.manifest.attempts,reason,key) for key in sorted(affected)])
        # Retained bytes are NOT accepted, only eligible for a new verifier
        # lease with identical inputs and historical author attribution.
        db.executemany("""UPDATE pieces SET attempt=?,worker=?,inputs=?,content=?,
            evidence=?,evidence_digest=?,evidence_until=? WHERE id=? AND state='missing'""",retained)
        db.execute("DELETE FROM meta WHERE key='assembly'")
        db.execute("DELETE FROM blobs WHERE digest NOT IN (SELECT content FROM pieces WHERE content IS NOT NULL)")

    def invalidate(self, piece_ids, reason="dependency_changed"):
        """Local authorized invalidation within the same immutable contract.

        A new base/contract requires a new manifest, not this operation.
        """
        if type(piece_ids) not in (tuple,list) or not piece_ids or len(piece_ids)>len(self.specs):
            raise ValueError("Invalid invalidation set")
        identifier(reason)
        if any(key not in self.specs for key in piece_ids):
            raise ValueError("Unknown piece")
        with self._transaction() as db:
            if db.execute("SELECT 1 FROM meta WHERE key='canceled'").fetchone():
                return False
            self._invalidate(db,piece_ids,reason)
            return True

    def _refresh_candidate(self, db, piece_id):
        row = db.execute("""SELECT p.attempt,p.worker,p.inputs,p.content,p.evidence,
            p.evidence_digest,p.evidence_until,b.body FROM pieces p JOIN blobs b ON p.content=b.digest
            WHERE p.id=? AND p.state='missing' AND p.reason='evidence_expired'""",(piece_id,)).fetchone()
        if row is None:
            return None
        attempt,worker,inputs,digest,raw,ev_digest,until,stored=row
        if inputs!=self._inputs(db,piece_id) or not until or until<1:
            return None
        body=self._codec.decode("piece",digest,stored)
        if blob_digest(body)!=digest:
            return None
        if not self._codec.encrypted and type(raw) is str:
            raw=raw.encode("ascii")
        data=json.loads(self._codec.decode("evidence",piece_id+":"+attempt,raw))
        data["outcomes"]=tuple(tuple(item) for item in data["outcomes"])
        evidence=Evidence(**data)
        # Historical verification is solely provenance, never current PASS.
        if (evidence.digest!=ev_digest or evidence.expires_at!=until
                or evidence.environment_digest not in self.environments
                or not verify_evidence(evidence,manifest=self.manifest,subject=piece_id,
                    attempt=attempt,artifact=digest,inputs=inputs,
                    required_gates=self.specs[piece_id].required_gates,
                    trusted_keys=self.trusted_keys,excluded_keys={worker},now=until-1)):
            return None
        return {"source_attempt":attempt,"worker_key":worker,"input_digest":inputs,
                "digest":digest,"body":body}

    def refresh_candidate(self,piece_id):
        """Retrieve unaccepted expired bytes for a fresh remote check only."""
        if piece_id not in self.specs:
            raise ValueError("Unknown piece")
        with self._transaction() as db:
            now=self._now(db)
            self._expire(db,now)
            if now>=self.manifest.deadline or db.execute("SELECT 1 FROM meta WHERE key='canceled'").fetchone():
                return None
            return self._refresh_candidate(db,piece_id)

    def active_leases(self):
        """Recover current live leases after client restart."""
        with self._transaction() as db:
            now = self._now(db)
            self._expire(db,now)
            if now>=self.manifest.deadline or db.execute("SELECT 1 FROM meta WHERE key='canceled'").fetchone():
                return ()
            return tuple({"piece_id":key,"attempt_id":attempt,"worker_key":worker,
                          "expires_at":until,"input_digest":inputs,
                          "manifest_digest":self.manifest_digest,"reuse_digest":content if reason=="reverify" else None}
                         for key,attempt,worker,until,inputs,content,reason in db.execute(
                             "SELECT id,attempt,worker,until_ts,inputs,content,reason FROM pieces WHERE state='leased' ORDER BY id"))

    def verified_blob(self, piece_id):
        """Read one current verified fragment; never treat it as executable."""
        if piece_id not in self.specs:
            raise ValueError("Unknown piece")
        with self._transaction() as db:
            now = self._now(db)
            self._expire(db,now)
            if now>=self.manifest.deadline or db.execute("SELECT 1 FROM meta WHERE key='canceled'").fetchone():
                return None
            row = db.execute("""SELECT p.content,b.body FROM pieces p JOIN blobs b
                ON p.content=b.digest WHERE p.id=? AND p.state='verified'""",(piece_id,)).fetchone()
            if row is None:
                return None
            body = self._codec.decode("piece",row[0],row[1])
            return body if blob_digest(body)==row[0] else None

    def _inputs(self, db, piece_id):
        entries = []
        for dep in sorted(self.specs[piece_id].dependencies):
            row = db.execute("SELECT state,content,evidence_digest FROM pieces WHERE id=?",
                             (dep,)).fetchone()
            if row is None or row[0] != "verified":
                return None
            entries.append([dep, digest_value(row[1]), digest_value(row[2])])
        return commitment("inputs", [self.manifest_digest, piece_id,
                                     self.specs[piece_id].spec_digest, entries])

    def ready(self, limit=16):
        integer(limit, 1, 64)
        with self._transaction() as db:
            now = self._now(db)
            self._expire(db, now)
            if now >= self.manifest.deadline:
                return ()
            if db.execute("SELECT 1 FROM meta WHERE key='canceled'").fetchone():
                return ()
            active = db.execute("SELECT COUNT(*) FROM pieces WHERE state='leased'").fetchone()[0]
            limit = min(limit, self.manifest.parallel_limit - active)
            if limit <= 0:
                return ()
            rows = db.execute("SELECT id FROM pieces WHERE state='missing' AND count<? ORDER BY id",
                              (self.manifest.attempts,))
            result = []
            for (key,) in rows:
                if self._inputs(db, key) is not None:
                    result.append(key)
                    if len(result) >= limit:
                        break
            return tuple(result)

    def lease(self, piece_id, worker_key, *, ttl=120, reuse_attempt=None):
        identifier(piece_id)
        digest_value(worker_key)
        integer(ttl, 1, 3600)
        if piece_id not in self.specs:
            raise ValueError("Unknown piece")
        with self._transaction() as db:
            now = self._now(db)
            self._expire(db, now)
            if now >= self.manifest.deadline or db.execute(
                    "SELECT 1 FROM meta WHERE key='canceled'").fetchone():
                return None
            active = db.execute("SELECT COUNT(*) FROM pieces WHERE state='leased'").fetchone()[0]
            if active >= self.manifest.parallel_limit:
                return None
            row = db.execute("SELECT state,count FROM pieces WHERE id=?", (piece_id,)).fetchone()
            if row[0] != "missing" or row[1] >= self.manifest.attempts:
                return None
            inputs = self._inputs(db, piece_id)
            if inputs is None:
                return None
            retained = None
            if reuse_attempt is not None:
                retained=self._refresh_candidate(db,piece_id)
                if (retained is None or retained["source_attempt"]!=reuse_attempt
                        or retained["worker_key"]!=worker_key):
                    return None
            attempt = uuid4().hex
            expiry = min(now + ttl, self.manifest.deadline)
            db.execute("""UPDATE pieces SET state='leased',count=count+1,
                attempt=?,worker=?,until_ts=?,inputs=?,reason=?,content=?,
                evidence=NULL,evidence_digest=NULL,evidence_until=NULL WHERE id=?""",
                       (attempt, worker_key, expiry, inputs,
                        "reverify" if retained else None,retained["digest"] if retained else None,piece_id))
            if retained is None:
                db.execute("DELETE FROM blobs WHERE digest NOT IN (SELECT content FROM pieces WHERE content IS NOT NULL)")
            return {"piece_id": piece_id, "attempt_id": attempt,
                    "input_digest": inputs, "expires_at": expiry, "worker_key": worker_key,
                    "manifest_digest": self.manifest_digest, "reuse_digest": retained["digest"] if retained else None}

    def accept(self, piece_id, attempt, blob, evidence: Evidence):
        """Accept only verified bytes for the live attempt; never execute them."""
        identifier(piece_id)
        identifier(attempt)
        spec = self.specs[piece_id]
        digest = blob_digest(blob)
        if len(blob) > spec.max_bytes:
            return False
        with self._transaction() as db:
            now = self._now(db)
            self._expire(db, now)
            if now >= self.manifest.deadline or db.execute(
                    "SELECT 1 FROM meta WHERE key='canceled'").fetchone():
                return False
            row = db.execute("""SELECT state,attempt,worker,until_ts,inputs,reason,content
                                FROM pieces WHERE id=?""", (piece_id,)).fetchone()
            if (row[0] != "leased" or row[1] != attempt or now >= row[3]
                    or row[4] != self._inputs(db, piece_id)
                    or (row[5]=="reverify" and row[6]!=digest)
                    or type(evidence) is not Evidence
                    or evidence.environment_digest not in self.environments):
                return False
            if not verify_evidence(evidence, manifest=self.manifest, subject=piece_id,
                                   attempt=attempt, artifact=digest, inputs=row[4],
                                   required_gates=spec.required_gates,
                                   trusted_keys=self.trusted_keys, excluded_keys={row[2]}, now=now):
                return False
            old = db.execute("SELECT body FROM blobs WHERE digest=?", (digest,)).fetchone()
            if old is None:
                size = db.execute("SELECT COALESCE(SUM(length(body)),0) FROM blobs").fetchone()[0]
                stored = self._codec.encode("piece",digest,blob)
                if size + len(stored) > MAX_STORAGE:
                    return False
                db.execute("INSERT INTO blobs VALUES (?,?)", (digest, stored))
            elif self._codec.decode("piece",digest,old[0]) != blob:
                raise ValueError("Corrupt blob store")
            db.execute("""UPDATE pieces SET state='verified',content=?,evidence=?,
                evidence_digest=?,evidence_until=?,reason=NULL WHERE id=?""",
                       (digest, self._codec.encode("evidence",piece_id+":"+attempt,canonical(asdict(evidence))),
                        evidence.digest, evidence.expires_at, piece_id))
            return True

    def fail(self, piece_id, attempt, reason):
        identifier(piece_id)
        identifier(attempt)
        identifier(reason)
        with self._transaction() as db:
            self._expire(db, self._now(db))
            result = db.execute("""UPDATE pieces SET
                state=CASE WHEN count>=? THEN 'rejected' ELSE 'missing' END,
                attempt=NULL,worker=NULL,until_ts=NULL,inputs=NULL,content=NULL,
                evidence=NULL,evidence_digest=NULL,evidence_until=NULL,reason=?
                WHERE id=? AND state='leased' AND attempt=?""",
                                (self.manifest.attempts, reason, piece_id, attempt))
            db.execute("DELETE FROM blobs WHERE digest NOT IN (SELECT content FROM pieces WHERE content IS NOT NULL)")
            return result.rowcount == 1

    def cancel(self):
        with self._transaction() as db:
            db.execute("INSERT OR IGNORE INTO meta VALUES ('canceled','1')")
            db.execute("UPDATE pieces SET state='rejected',reason='canceled' WHERE state!='verified'")

    def is_canceled(self):
        """Read durable local denial without consulting a possibly faulty clock."""
        with self._transaction() as db:
            return bool(db.execute("SELECT 1 FROM meta WHERE key='canceled'").fetchone())

    def progress(self):
        with self._transaction() as db:
            canceled = bool(db.execute("SELECT 1 FROM meta WHERE key='canceled'").fetchone())
            if not canceled:
                self._expire(db, self._now(db))
            counts = dict(db.execute("SELECT state,COUNT(*) FROM pieces GROUP BY state"))
            return {"total": len(self.specs), "counts": counts,
                    "canceled": canceled, "spend_authorized": False}

    def _verified_entries(self, db, now):
        if now >= self.manifest.deadline or db.execute(
                "SELECT 1 FROM meta WHERE key='canceled'").fetchone():
            return None
        rows = db.execute("""SELECT id,state,attempt,worker,inputs,content,evidence,evidence_digest
                             FROM pieces ORDER BY id""").fetchall()
        entries, workers = [], set()
        for key, state, attempt, worker, inputs, digest, raw, evidence_digest in rows:
            if state != "verified" or inputs != self._inputs(db, key):
                return None
            body = db.execute("SELECT body FROM blobs WHERE digest=?", (digest,)).fetchone()
            if body is None or blob_digest(self._codec.decode("piece",digest,body[0])) != digest:
                return None
            if not self._codec.encrypted and type(raw) is str:
                raw = raw.encode("ascii")  # Legacy public fixture only.
            data = json.loads(self._codec.decode("evidence",key+":"+attempt,raw))
            data["outcomes"] = tuple(tuple(item) for item in data["outcomes"])
            evidence = Evidence(**data)
            if (evidence.digest != evidence_digest
                    or evidence.environment_digest not in self.environments
                    or not verify_evidence(evidence, manifest=self.manifest,
                            subject=key, attempt=attempt, artifact=digest, inputs=inputs,
                            required_gates=self.specs[key].required_gates,
                            trusted_keys=self.trusted_keys, excluded_keys={worker}, now=now)):
                return None
            entries.append((key, digest, evidence_digest))
            workers.add(worker)
        return entries, workers

    def assembly_request(self, assembler_key):
        """Return a persistent, fenced assembly challenge once all pieces pass."""
        digest_value(assembler_key)
        with self._transaction() as db:
            now = self._now(db)
            self._expire(db,now)
            verified = self._verified_entries(db, now)
            if verified is None:
                return None
            entries, _ = verified
            root = merkle_root(entries)
            row = db.execute("SELECT value FROM meta WHERE key='assembly'").fetchone()
            if row:
                existing = json.loads(row[0])
                if existing["piece_root"] == root and existing["assembler_key"] == assembler_key:
                    return existing
            request = {"attempt_id": uuid4().hex, "piece_root": root,
                       "assembler_key": assembler_key,
                       "manifest_digest": self.manifest_digest}
            db.execute("INSERT OR REPLACE INTO meta VALUES ('assembly',?)",
                       (canonical(request).decode("ascii"),))
            return request

    def synthetic_group_binding(self, delivery, final_tree_digest, evidence):
        """Validate live piece/group claims in one journal transaction.

        A binding is not a payment authorization or proof of physical work.
        The separate synthetic ledger requires independent service and buyer
        delivery signatures. No actual wallet or workspace apply here.
        """
        from .codemesh_delivery import DeliveryManifest, group_delivery_digest
        from .codemesh_payment_contract import GroupBinding
        if (self.manifest.network!="testnet" or type(delivery) is not DeliveryManifest
                or delivery.job_digest!=self.manifest_digest
                or delivery.base_digest!=self.manifest.base_digest
                or type(evidence) is not Evidence):
            return None
        artifact=group_delivery_digest(delivery,final_tree_digest)
        with self._transaction() as db:
            now=self._now(db)
            self._expire(db,now)
            verified=self._verified_entries(db,now)
            row=db.execute("SELECT value FROM meta WHERE key='assembly'").fetchone()
            if verified is None or row is None:
                return None
            entries,workers=verified
            root=merkle_root(entries)
            request=json.loads(row[0])
            assembler=request["assembler_key"]
            if (request["manifest_digest"]!=self.manifest_digest
                    or root!=delivery.piece_root or root!=request["piece_root"]
                    or evidence.environment_digest not in self.environments
                    or not verify_evidence(evidence,manifest=self.manifest,
                        subject="group",attempt=request["attempt_id"],artifact=artifact,
                        inputs=root,required_gates=self.manifest.group_gates,
                        trusted_keys=self.trusted_keys,excluded_keys=workers|{assembler},now=now)):
                return None
            contributors={("coder",key) for key in workers}
            contributors.add(("assembler",assembler))
            contributors.add(("verifier",evidence.verifier_key))
            until=evidence.expires_at
            for key,attempt,raw,expiry in db.execute(
                    "SELECT id,attempt,evidence,evidence_until FROM pieces WHERE state='verified'"):
                if not self._codec.encrypted and type(raw) is str:
                    raw=raw.encode("ascii")
                data=json.loads(self._codec.decode("evidence",key+":"+attempt,raw))
                contributors.add(("verifier",data["verifier_key"]))
                until=min(until,expiry)
            if len({key for role,key in contributors})!=len(contributors):
                return None  # Conservative distinct-role policy for this simulator.
            return GroupBinding(self.manifest_digest,root,delivery.digest,
                                final_tree_digest,evidence.digest,until,
                                tuple(sorted(contributors)))

    def delivery_preview(self, delivery, final_tree_digest, evidence, agreed_micro):
        """Bind both exact changed-file delivery and full remote tree to evidence.

        Still a preview, not actual delivery, wallet authority or finality.
        """
        from .codemesh_delivery import DeliveryManifest, group_delivery_digest
        if (type(delivery) is not DeliveryManifest
                or delivery.job_digest != self.manifest_digest
                or delivery.base_digest != self.manifest.base_digest):
            raise ValueError("Delivery scope mismatch")
        return self.group_preview(group_delivery_digest(delivery,final_tree_digest),
                                  evidence,agreed_micro,expected_piece_root=delivery.piece_root)

    def group_preview(self, final_tree_digest, evidence, agreed_micro, *, expected_piece_root=None):
        """Check integrated-tree attestation; return NO actual spending authority.

        Delivery/preimage reconciliation and real escrow/finality are not yet
        implemented. Even a positive preview must not trigger a payment.
        """
        digest_value(final_tree_digest)
        if expected_piece_root is not None:
            digest_value(expected_piece_root)
        with self._transaction() as db:
            now = self._now(db)
            self._expire(db,now)
            verified = self._verified_entries(db, now)
            row = db.execute("SELECT value FROM meta WHERE key='assembly'").fetchone()
            accepted = False
            if verified is not None and row and type(evidence) is Evidence:
                entries, workers = verified
                request = json.loads(row[0])
                root = merkle_root(entries)
                accepted = (request["piece_root"] == root
                    and (expected_piece_root is None or expected_piece_root==root)
                    and evidence.environment_digest in self.environments
                    and verify_evidence(evidence, manifest=self.manifest,
                        subject="group", attempt=request["attempt_id"],
                        artifact=final_tree_digest, inputs=root,
                        required_gates=self.manifest.group_gates,
                        trusted_keys=self.trusted_keys,
                        excluded_keys=workers | {request["assembler_key"]}, now=now))
            report = payment_preview(self.manifest, accepted=accepted, agreed_micro=agreed_micro)
            report["evidence_accepted"] = accepted
            return report
