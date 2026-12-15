# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: GPU-04/14 durable coordinator request/lease fences and cooperative cancellation.
# Pass 94–95: retain cancellation reconciliation requests, prevent stale phase resurrection and expose pending cleanup.
# Remaining: multi-process orchestration, exact recovery and physical remote acceptance.
"""Bounded durable orchestration for CodeMesh testnet jobs.

Run tick() in a background worker. The trusted host supplies approved
immutable inputs, authenticated peer observations and preprovisioned
ThinClient grants. No local inference, subprocesses, wallet or live payment.
"""
from __future__ import annotations

from dataclasses import asdict
from hashlib import sha256
from io import BytesIO
import sqlite3
from contextlib import contextmanager
from time import time

from .codemesh_client import ThinClient
from .codemesh_execution import ExecutionPeer, RemoteRequest, select_peer, plan_request
from .codemesh_journal import PieceJournal
from .codemesh_protocol import Evidence, canonical, digest_value, integer, blob_digest
from .codemesh_wire import _strict_json, validate_trusted_keys
from .codemesh_transfer import MAX_BLOB

from .codemesh_storage import StorageCodec
from .scoped_code_edit import grants_from_blobs, validate_patch

MAX_INPUTS = 254
TERMINAL = frozenset(("failed","expired","canceled","deferred","acknowledged"))


def approved_bundle(values):
    if type(values) is not tuple or not 1<=len(values)<=MAX_INPUTS+2:
        raise ValueError("Invalid scoped input bundle")
    result = {}
    total = 0
    for body in values:
        if type(body) is not bytes or not 1<=len(body)<=MAX_BLOB:
            raise ValueError("Invalid immutable input")
        digest = sha256(body).hexdigest()
        if digest not in result:
            total += len(body)
            if total>MAX_BLOB:
                raise ValueError("Input budget exceeded")
            result[digest] = body
    return result,total


def decode_evidence(raw):
    data = _strict_json(raw)
    if type(data) is not dict or canonical(data)!=raw:
        raise ValueError("Invalid evidence encoding")
    if type(data.get("outcomes")) is not list or len(data["outcomes"])>32:
        raise ValueError("Invalid gate collection")
    data["outcomes"] = tuple(tuple(item) for item in data["outcomes"])
    return Evidence(**data)


def _object(raw):
    if type(raw) is not bytes or not 1 <= len(raw) <= 262144:
        raise ValueError("Invalid persisted coordinator payload")
    data = _strict_json(raw)
    if type(data) is not dict or canonical(data) != raw:
        raise ValueError("Noncanonical persisted coordinator payload")
    return data


def _request(data):
    if type(data) is not dict or type(data.get("blob_digests")) is not list:
        raise ValueError("Invalid persisted blob references")
    data = dict(data)
    data["blob_digests"] = tuple(data["blob_digests"])
    return RemoteRequest(**data)


def _decode_request(raw):
    return _request(_object(raw))


def _peer(raw):
    data = _object(raw)
    if type(data.get("roles")) is not list:
        raise ValueError("Invalid persisted peer roles")
    data["roles"] = tuple(data["roles"])
    return ExecutionPeer(**data)


class MeshCoordinator:
    """One coordinator per journal; tick is non-reentrant by contract.

    inputs(piece_id) returns approved immutable context bytes including all
    required dependency artifacts, not arbitrary workspace data.
    client_for(request) must provision exact per-request permissions on the
    selected testnet peer and return a ThinClient. It must not grant access
    beyond the user's frozen contract. peers() supplies trusted observations.
    The aggregate budget below is a conservative cumulative quote ceiling,
    not a wallet reservation. Failed attempts never authorize payment.
    """
    def __init__(self, path, journal, *, inputs, peers, client_for,
                 allowed_keys, environment, clock=time, storage_key=None, reputation=None,
                 require_scoped_edits=False):
        if not isinstance(journal,PieceJournal) or journal.manifest.network!="testnet":
            raise ValueError("Only approved testnet journal supported")
        if not all(callable(x) for x in (inputs,peers,client_for,clock)):
            raise ValueError("Explicit host adapters required")
        self.path = str(path)
        self.journal = journal
        self.manifest = journal.manifest
        self._codec = StorageCodec(manifest=self.manifest.digest,store_kind="coordinator",key=storage_key)
        if self._codec.encrypted != journal._codec.encrypted:
            raise ValueError("Coordinator and journal protection must match")
        self.inputs,self.peers,self.client_for,self.clock = inputs,peers,client_for,clock
        from .codemesh_reputation_router import ReputationRouter
        if reputation is not None and type(reputation) is not ReputationRouter:
            raise ValueError("Expected explicit local reputation router")
        self.reputation = reputation
        if type(require_scoped_edits) is not bool:
            raise ValueError("Explicit scoped editing policy required")
        self.require_scoped_edits = require_scoped_edits
        if type(allowed_keys) not in (tuple, list, set, frozenset):
            raise ValueError("Invalid coordinator trust scope")
        self.allowed = validate_trusted_keys(allowed_keys) if allowed_keys else frozenset()
        self.environment = digest_value(environment)
        if self.environment not in journal.environments:
            raise ValueError("Unapproved verifier environment")
        self._cursor = 0
        self._ready_cursor = 0
        from threading import Event, Lock
        self._tick_lock = Lock()
        self._cancelled = Event()
        with self._db() as db:
            self._codec.bind(db)
            db.execute("CREATE TABLE IF NOT EXISTS scope (id INTEGER PRIMARY KEY, digest TEXT NOT NULL)")
            row = db.execute("SELECT digest FROM scope WHERE id=1").fetchone()
            from .codemesh_protocol import commitment
            scope = commitment("coordinator-scope",[self.manifest.digest,self.environment,sorted(self.allowed)])
            if self.reputation is not None:
                scope = commitment("coordinator-ranked-scope",[scope,self.reputation.digest])
            if self.require_scoped_edits:
                scope = commitment("coordinator-scoped-edits-v1", scope)
            if row is None:
                db.execute("INSERT INTO scope VALUES (1,?)",(scope,))
            elif row[0]!=scope:
                raise ValueError("Coordinator scope changed")
            db.execute("""CREATE TABLE IF NOT EXISTS attempts (
                attempt TEXT PRIMARY KEY, piece TEXT NOT NULL,
                phase TEXT NOT NULL, coder TEXT NOT NULL, verifier TEXT NOT NULL,
                quote INTEGER NOT NULL, candidate BLOB, verify_request TEXT
            )""")

    @contextmanager
    def _db(self):
        db = sqlite3.connect(self.path,timeout=2,isolation_level=None)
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

    def _remaining(self,db):
        used = db.execute("SELECT COALESCE(SUM(quote),0) FROM attempts").fetchone()[0]
        return max(0,self.manifest.cap_micro-used)

    def _pack(self,label,attempt,value):
        if value is None:
            return None
        raw = value.encode("ascii") if type(value) is str else value
        return self._codec.encode(label,attempt,raw)

    def _unpack(self,label,attempt,value):
        if value is None:
            return None
        if not self._codec.encrypted and type(value) is str:
            value = value.encode("ascii")  # Legacy fixture only.
        return self._codec.decode(label,attempt,value)

    def _set(self,attempt,phase,*,candidate=None,verify_request=None):
        with self._db() as db:
            if self._cancelled.is_set():
                return False
            result = db.execute("""UPDATE attempts SET phase=?,candidate=?,verify_request=?
                WHERE attempt=? AND phase IN ('code_submit','code_poll','verify_submit','verify_poll')""",
                       (phase,self._pack("candidate",attempt,candidate),
                        self._pack("verify-request",attempt,verify_request),attempt))
            return result.rowcount == 1

    def _fail(self,lease,reason):
        self.journal.fail(lease["piece_id"],lease["attempt_id"],reason)
        self._set(lease["attempt_id"],"failed")

    def _ranked(self,observations,role):
        # Unranked compatibility is synthetic review-only. An enabled
        # router never falls back to advertised scores on failure.
        return observations if self.reputation is None else self.reputation.ranked(observations,role)

    def _scoped_grants(self, piece, blobs):
        grants = grants_from_blobs(blobs.values(),
            contract_digest=self.manifest.contract_digest, piece=piece)
        if self.require_scoped_edits and (not grants or len(grants) != len(blobs)):
            raise PermissionError("Scoped coding requires only approved fragment envelopes")
        return grants

    def _validate_scoped_candidate(self, piece, candidate, blobs):
        grants = self._scoped_grants(piece, blobs)
        if grants:
            validate_patch(candidate, grants, contract_digest=self.manifest.contract_digest,
                           piece=piece)

    def _start(self,piece):
        raw = self.inputs(piece)
        if type(raw) is not tuple or len(raw)>MAX_INPUTS:
            raise ValueError("Invalid approved context")
        blobs,size = approved_bundle(raw)
        self._scoped_grants(piece, blobs)
        observations = self.peers()
        with self._db() as db:
            remaining = self._remaining(db)
        retained = self.journal.refresh_candidate(piece)
        if retained is not None and self._start_refresh(piece,retained,raw,blobs,size,observations,remaining):
            return True
        coder = select_peer(self._ranked(observations,"coder"),role="coder",environment=self.environment,
            input_bytes=size,remaining_micro=remaining,allowed_keys=self.allowed)
        if coder is None:
            return False
        # Reserve headroom for a candidate and a small verifier metadata blob.
        maximum = size+self.journal.specs[piece].max_bytes+32768
        if maximum>MAX_BLOB:
            return False
        verifier = select_peer(self._ranked(observations,"verifier"),role="verifier",environment=self.environment,
            input_bytes=maximum,remaining_micro=remaining-coder.max_charge_micro,
            excluded_operators=(coder.operator_id,),
            allowed_keys=(self.allowed & self.journal.trusted_keys)-{coder.key})
        if verifier is None:
            return False
        lease = self.journal.lease(piece,coder.key,ttl=600)
        if lease is None:
            return False
        request = plan_request(self.manifest,lease,coder,role="coder",
            blob_digests=tuple(blobs),input_bytes=size,now=int(self.clock()),
            remaining_micro=remaining)
        quote = coder.max_charge_micro+verifier.max_charge_micro
        with self._db() as db:
            if self._cancelled.is_set() or quote>self._remaining(db):
                # Lease remains fenced and will expire; no dispatch occurred.
                return False
            db.execute("INSERT INTO attempts VALUES (?,?,?,?,?,?,NULL,NULL)",
                (lease["attempt_id"],piece,"code_submit",
                 self._pack("coder",lease["attempt_id"],canonical(asdict(request))),
                 self._pack("verifier",lease["attempt_id"],canonical(asdict(verifier))),quote))
        return True

    def _start_refresh(self,piece,retained,original,base,size,observations,remaining):
        """Reverify the exact old artifact without dispatching any coder."""
        with self._db() as db:
            row=db.execute("SELECT coder FROM attempts WHERE attempt=? AND piece=? AND phase='verified'",
                           (retained["source_attempt"],piece)).fetchone()
        if row is None:
            return False
        coder=_decode_request(self._unpack("coder",retained["source_attempt"],row[0]))
        if (coder.role!="coder" or coder.manifest_digest!=self.manifest.digest
                or coder.piece_id!=piece or coder.peer_key!=retained["worker_key"]
                or coder.input_digest!=retained["input_digest"]
                or coder.blob_digests!=tuple(base) or coder.input_bytes!=size):
            return False
        author=next((p for p in observations if p.key==coder.peer_key),None)
        if author is None or coder.peer_key not in self.allowed:
            return False  # No reliable current operator identity.
        if self.reputation is not None and self.reputation.operator(
                coder.peer_key,"coder",coder.environment)!=author.operator_id:
            return False
        maximum=size+len(retained["body"])+32768
        if maximum>MAX_BLOB:
            return False
        verifier=select_peer(self._ranked(observations,"verifier"),role="verifier",environment=self.environment,
            input_bytes=maximum,remaining_micro=remaining,excluded_operators=(author.operator_id,),
            allowed_keys=(self.allowed & self.journal.trusted_keys)-{coder.peer_key})
        if verifier is None:
            return False
        lease=self.journal.lease(piece,coder.peer_key,ttl=600,reuse_attempt=retained["source_attempt"])
        if lease is None:
            return False
        attempt=lease["attempt_id"]
        candidate=retained["body"]
        self._validate_scoped_candidate(piece, candidate, base)
        metadata=canonical({"manifest":self.manifest.digest,"piece":piece,
            "attempt":attempt,"inputs":lease["input_digest"],"worker":coder.peer_key,
            "artifact":blob_digest(candidate),"context":list(coder.blob_digests)})
        if sha256(metadata).hexdigest() in base or metadata==candidate:
            self.journal.fail(piece,attempt,"ambiguous_metadata")
            return False
        blobs,total=approved_bundle(original+(candidate,metadata))
        request=RemoteRequest(self.manifest.digest,piece,attempt,lease["input_digest"],
            "verifier",verifier.key,verifier.environment,tuple(blobs),total,
            verifier.max_charge_micro,lease["expires_at"])
        with self._db() as db:
            if self._cancelled.is_set() or verifier.max_charge_micro>self._remaining(db):
                self.journal.fail(piece,attempt,"budget_changed")
                return False
            db.execute("INSERT INTO attempts VALUES (?,?,?,?,?,?,?,?)",
                (attempt,piece,"verify_submit",self._pack("coder",attempt,canonical(asdict(coder))),
                 self._pack("verifier",attempt,canonical(asdict(verifier))),verifier.max_charge_micro,
                 self._pack("candidate",attempt,candidate),self._pack("verify-request",attempt,canonical(asdict(request)))))
        return True

    def _upload_submit(self,request,blobs,stop):
        if tuple(blobs)!=request.blob_digests or sum(map(len,blobs.values()))!=request.input_bytes:
            raise ValueError("Immutable approved input changed")
        client = self.client_for(request)
        if not isinstance(client,ThinClient):
            raise ValueError("Expected scoped thin client")
        client._disclosure(request)
        for digest,body in blobs.items():
            if stop() or not client.upload(digest,len(body),BytesIO(body),request=request,should_stop=stop):
                return None
        if stop():
            return None
        return client.submit(request)

    def _advance(self,lease,row,stop):
        attempt,piece = lease["attempt_id"],lease["piece_id"]
        phase,coder_raw,verifier_raw,candidate,verify_raw = row
        coder_raw = self._unpack("coder",attempt,coder_raw)
        verifier_raw = self._unpack("verifier",attempt,verifier_raw)
        candidate = self._unpack("candidate",attempt,candidate)
        verify_raw = self._unpack("verify-request",attempt,verify_raw)
        coder = _decode_request(coder_raw)
        verifier = _peer(verifier_raw)
        reused=lease.get("reuse_digest")
        if reused is not None and (phase not in ("verify_submit","verify_poll")
                or blob_digest(candidate)!=reused):
            raise ValueError("Refresh lease requires exact retained bytes")
        if (coder.manifest_digest != self.manifest.digest or coder.role != "coder"
                or coder.peer_key not in self.allowed or coder.environment != self.environment
                or (reused is None and (coder.attempt_id != attempt
                                        or coder.deadline != lease["expires_at"]))
                or coder.piece_id != piece or coder.peer_key != lease["worker_key"]
                or coder.input_digest != lease["input_digest"]
                or verifier.key == coder.peer_key or verifier.key not in self.allowed
                or verifier.key not in self.journal.trusted_keys
                or verifier.environment != self.environment or "verifier" not in verifier.roles):
            raise ValueError("Persisted request differs from live lease")
        if stop():
            return
        if phase=="code_submit":
            blobs,_ = approved_bundle(self.inputs(piece))
            report = self._upload_submit(coder,blobs,stop)
            if report is None:
                return
            if report["state"] in TERMINAL:
                self._fail(lease,"coder_unavailable")
            else:
                self._set(attempt,"code_poll")
            return
        if phase=="code_poll":
            client = self.client_for(coder)
            report = client.status(coder.digest)
            if report["state"] in TERMINAL:
                self._fail(lease,"coder_failed")
                return
            if report["state"]!="completed":
                return
            candidate = client.result(coder.digest,should_stop=stop)
            if candidate is None:
                return
            if len(candidate)>self.journal.specs[piece].max_bytes:
                self._fail(lease,"oversized_piece")
                return
            artifact = blob_digest(candidate)
            original = self.inputs(piece)
            base,_ = approved_bundle(original)
            if tuple(base)!=coder.blob_digests:
                raise ValueError("Approved context changed")
            self._validate_scoped_candidate(piece, candidate, base)
            metadata = canonical({"manifest":self.manifest.digest,"piece":piece,
                "attempt":attempt,"inputs":lease["input_digest"],
                "worker":coder.peer_key,"artifact":artifact,
                "context":list(coder.blob_digests)})
            if sha256(metadata).hexdigest() in base or metadata==candidate:
                raise ValueError("Ambiguous verifier metadata reference")
            blobs,size = approved_bundle(original+(candidate,metadata))
            request = RemoteRequest(self.manifest.digest,piece,attempt,
                lease["input_digest"],"verifier",verifier.key,verifier.environment,
                tuple(blobs),size,verifier.max_charge_micro,lease["expires_at"])
            self._set(attempt,"verify_submit",candidate=candidate,
                      verify_request=canonical(asdict(request)).decode("ascii"))
            return
        if phase not in ("verify_submit","verify_poll"):
            self._fail(lease,"unknown_phase")
            return
        request = _decode_request(verify_raw)
        if (request.manifest_digest != self.manifest.digest or request.role != "verifier"
                or request.deadline != lease["expires_at"]
                or request.attempt_id != attempt or request.piece_id != piece
                or request.input_digest != lease["input_digest"]
                or request.peer_key != verifier.key or request.environment != verifier.environment
                or request.charge_cap_micro != verifier.max_charge_micro):
            raise ValueError("Verifier request mismatch")
        # Revalidate the exact immutable grant and patch on recovery too.
        original = self.inputs(piece)
        base,_ = approved_bundle(original)
        if tuple(base) != coder.blob_digests:
            raise ValueError("Approved context changed")
        self._validate_scoped_candidate(piece, candidate, base)
        if phase=="verify_submit":
            metadata = canonical({"manifest":self.manifest.digest,"piece":piece,
                "attempt":attempt,"inputs":lease["input_digest"],"worker":coder.peer_key,
                "artifact":blob_digest(candidate),"context":list(coder.blob_digests)})
            blobs,_ = approved_bundle(original+(candidate,metadata))
            report = self._upload_submit(request,blobs,stop)
            if report is None:
                return
            if report["state"] in TERMINAL:
                self._fail(lease,"verifier_unavailable")
            else:
                self._set(attempt,"verify_poll",candidate=candidate,verify_request=verify_raw)
            return
        client = self.client_for(request)
        report = client.status(request.digest)
        if report["state"] in TERMINAL:
            self._fail(lease,"verification_failed")
            return
        if report["state"]!="completed":
            return
        raw = client.result(request.digest,should_stop=stop)
        if raw is None:
            return
        if stop():
            return
        evidence = decode_evidence(raw)
        if stop():
            return
        if evidence.verifier_key!=request.peer_key or not self.journal.accept(
                piece,attempt,candidate,evidence):
            self._fail(lease,"quality_rejected")
            return
        self._set(attempt,"verified")

    def tick(self,*,stop=lambda:False):
        """Advance at most one logical action. Never run on the UI thread."""
        if not self._tick_lock.acquire(blocking=False):
            return "busy"
        original_stop = stop
        def stop():
            return self._cancelled.is_set() or original_stop()
        try:
            if self.journal.is_canceled():
                self._cancelled.set()
                return "paused"
            if stop() or int(self.clock())>=self.manifest.deadline:
                return "paused"
            leases = self.journal.active_leases()
            live = {lease["attempt_id"] for lease in leases}
            with self._db() as db:
                rows = db.execute("SELECT attempt FROM attempts WHERE phase NOT IN ('verified','failed','stale','cancel_pending')").fetchall()
                db.executemany("""UPDATE attempts SET phase='stale',candidate=NULL,verify_request=NULL
                    WHERE attempt=? AND phase IN ('code_submit','code_poll','verify_submit','verify_poll')""",
                               [(key,) for (key,) in rows if key not in live])
            ready = self.journal.ready(limit=16)
            if ready:
                piece = ready[self._ready_cursor%len(ready)]
                self._ready_cursor += 1
                try:
                    if self._start(piece):
                        return "planned"
                except (ConnectionError,TimeoutError,OSError):
                    if not leases:
                        return "network_wait"
            if not leases:
                return "waiting"
            lease = leases[self._cursor%len(leases)]
            self._cursor += 1
            with self._db() as db:
                row = db.execute("SELECT phase,coder,verifier,candidate,verify_request FROM attempts WHERE attempt=?",
                                 (lease["attempt_id"],)).fetchone()
            if row is None:
                self._fail(lease,"orphaned_lease")
                return "requeued"
            try:
                self._advance(lease,row,stop)
            except (ValueError,TypeError,KeyError,PermissionError):
                self._fail(lease,"invalid_result")
                return "rejected"
            except (ConnectionError,TimeoutError,OSError):
                return "network_wait"  # Exact request resumes until lease expiry.
            return "advanced"
        finally:
            self._tick_lock.release()

    def cancel(self):
        """Persist local denial first; retain uncertain remote cleanup requests.

        A failed or expired remote reply does not prove the backend stopped.
        Retry only cancellation of already-known exact request identities.
        """
        self._cancelled.set()
        self.journal.cancel()
        with self._db() as db:
            rows = db.execute("""SELECT attempt,phase,coder,verify_request FROM attempts
                WHERE phase IN ('code_submit','code_poll','verify_submit','verify_poll','cancel_pending')""").fetchall()
            db.execute("""UPDATE attempts SET phase='cancel_pending',candidate=NULL
                WHERE phase IN ('code_submit','code_poll','verify_submit','verify_poll')""")
        unconfirmed = 0
        for attempt, phase, coder, verifier in rows:
            try:
                is_verify = phase.startswith("verify_") or (phase == "cancel_pending" and verifier is not None)
                label = "verify-request" if is_verify else "coder"
                raw = self._unpack(label, attempt, verifier if is_verify else coder)
                request = _decode_request(raw)
                if (request.manifest_digest != self.manifest.digest
                        or request.peer_key not in self.allowed
                        or request.attempt_id != attempt
                        or request.role != ("verifier" if is_verify else "coder")):
                    raise PermissionError("Cancellation request scope mismatch")
                report = self.client_for(request).cancel(request.digest)
                # Only explicit cleanup acknowledgment settles this control
                # message; it is never proof that the backend has stopped.
                if (report.get("job") != request.digest
                        or report.get("payment_authorized") is not False
                        or report.get("state") not in ("acknowledged","canceled")):
                    unconfirmed += 1
                    continue
                with self._db() as db:
                    db.execute("""UPDATE attempts SET phase='stale',verify_request=NULL
                        WHERE attempt=? AND phase='cancel_pending'""", (attempt,))
            except Exception:
                unconfirmed += 1
        return unconfirmed

    def progress(self):
        report = self.journal.progress()
        with self._db() as db:
            report["quote_remaining_micro"] = self._remaining(db)
            if report["canceled"]:
                report["remote_cancel_unconfirmed"] = db.execute(
                    "SELECT COUNT(*) FROM attempts WHERE phase IN "
                    "('code_submit','code_poll','verify_submit','verify_poll','cancel_pending')"
                ).fetchone()[0]
        report["spend_authorized"] = False
        return report
