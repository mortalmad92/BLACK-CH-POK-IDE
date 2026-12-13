# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-18 durable consent clock fence, strict local clock and revocation capacity exhaustion.
# Remaining: whole-database rollback and atomic external send/consent revocation.
"""Fail-closed disclosure grants for CodeMesh review/testnet.

This is a local consent boundary, NOT a TEE or an automatic secret scanner.
Only explicitly classified public/synthetic artifacts may leave the client
through this adapter. Private/confidential work remains blocked until an
audited protected-execution/key-release path exists. Never export credentials.
A remote worker, model, or discovery advertisement cannot issue these grants.
"""
from __future__ import annotations

from dataclasses import dataclass
from hashlib import sha256
import math
from time import time
from types import MappingProxyType
from threading import Lock
from contextlib import contextmanager
import sqlite3

from .codemesh_execution import RemoteRequest
from .codemesh_protocol import digest_value, integer
from .codemesh_transfer import MAX_BLOB, MAX_CHUNK

CLASSES = frozenset(("public", "synthetic", "private", "confidential", "secret", "unknown"))
EXPORTABLE = frozenset(("public", "synthetic"))
MAX_REVOKED = 16384


def _consent_clock(clock):
    value = clock()
    if (type(value) not in (int, float) or not 0 <= value < 2**63 - 1
            or not math.isfinite(value)):
        raise ValueError("Invalid consent clock")
    return value


def inherited_classification(classes):
    """Derived artifacts must not silently become less confidential.

    Public/synthetic are both exportable only with separate explicit grants.
    Unknown or absent provenance is blocked, not treated as public.
    """
    if type(classes) is not tuple or not 1<=len(classes)<=256:
        return "unknown"
    if any(type(c) is not str or c not in CLASSES for c in classes):
        return "unknown"
    for classification in ("secret","unknown","confidential","private","synthetic","public"):
        if classification in classes:
            return classification
    return "unknown"


class RevocationStore:
    """Local durable deny list, scoped to one immutable manifest.

    Call from a background worker. No remote actor may revoke or restore
    grants. Never prune revocations before their approved expiry. If a
    database fails, authorization must fail closed; it is not a rollback
    proof against a malicious local administrator.
    """
    def __init__(self,path,*,manifest):
        self.path = str(path)
        self.manifest = digest_value(manifest)
        with self._db() as db:
            db.execute("CREATE TABLE IF NOT EXISTS scope (id INTEGER PRIMARY KEY CHECK(id=1), manifest TEXT NOT NULL)")
            rows=db.execute("SELECT id,manifest FROM scope LIMIT 2").fetchall()
            if not rows:
                db.execute("INSERT INTO scope VALUES (1,?)",(self.manifest,))
            elif rows!=[(1,self.manifest)]:
                raise ValueError("Revocation database scope mismatch")
            db.execute("CREATE TABLE IF NOT EXISTS revoked (request TEXT PRIMARY KEY, expires INTEGER NOT NULL)")
            db.execute("""CREATE TABLE IF NOT EXISTS consent_clock (
                id INTEGER PRIMARY KEY CHECK(id=1), high_water INTEGER NOT NULL)""")

    @contextmanager
    def _db(self):
        db = sqlite3.connect(self.path,timeout=1,isolation_level=None)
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

    def revoke(self,request_digest,expires_at):
        digest_value(request_digest)
        integer(expires_at,1,2**63-1)
        with self._db() as db:
            # Never prune from a caller-controlled or rolled-back clock.
            # Job-specific store may be removed only when the job is retired.
            if db.execute("SELECT COUNT(*) FROM revoked").fetchone()[0]>=MAX_REVOKED:
                if db.execute("SELECT 1 FROM revoked WHERE request=?",(request_digest,)).fetchone() is None:
                    raise PermissionError("Revocation capacity exhausted; stop disclosure")
            db.execute("""INSERT INTO revoked VALUES (?,?) ON CONFLICT(request)
                DO UPDATE SET expires=MAX(expires,excluded.expires)""",(request_digest,expires_at))

    def is_revoked(self,request_digest,*,now=None):
        digest_value(request_digest)
        with self._db() as db:
            if now is not None:
                integer(now, 0, 2**63 - 1)
                row = db.execute("SELECT high_water FROM consent_clock WHERE id=1").fetchone()
                if row is not None and now < integer(row[0], 0, 2**63 - 1):
                    raise PermissionError("Durable consent clock rollback")
                db.execute("""INSERT INTO consent_clock VALUES (1,?)
                    ON CONFLICT(id) DO UPDATE SET high_water=MAX(high_water,excluded.high_water)""", (now,))
            if db.execute("SELECT COUNT(*) FROM revoked").fetchone()[0]>=MAX_REVOKED:
                return True  # Saturation must not reopen consent in another process.
            return db.execute("SELECT 1 FROM revoked WHERE request=?",(request_digest,)).fetchone() is not None


@dataclass(frozen=True)
class BlobDisclosure:
    digest: str
    size: int
    classification: str
    chunks: tuple[str, ...]

    def __post_init__(self):
        digest_value(self.digest)
        integer(self.size, 1, MAX_BLOB)
        if type(self.classification) is not str or self.classification not in CLASSES:
            raise ValueError("Unknown disclosure classification")
        count = (self.size + MAX_CHUNK - 1) // MAX_CHUNK
        if type(self.chunks) is not tuple or len(self.chunks) != count:
            raise ValueError("Invalid immutable chunk commitments")
        for item in self.chunks:
            digest_value(item)

    @classmethod
    def from_approved_bytes(cls, body, *, classification):
        """Trusted local consent adapter only; never classify by model output."""
        if type(body) is not bytes or not 1 <= len(body) <= MAX_BLOB:
            raise ValueError("Invalid bounded immutable artifact")
        return cls(sha256(body).hexdigest(), len(body), classification,
                   tuple(sha256(body[i:i+MAX_CHUNK]).hexdigest()
                         for i in range(0, len(body), MAX_CHUNK)))

    def verify_chunk(self, offset, body):
        integer(offset, 0, self.size-1)
        if offset % MAX_CHUNK:
            return False
        return (type(body) is bytes
                and len(body) == min(MAX_CHUNK, self.size-offset)
                and sha256(body).hexdigest() == self.chunks[offset//MAX_CHUNK])


@dataclass(frozen=True)
class DisclosureGrant:
    request_digest: str
    recipient: str
    expires_at: int
    blobs: tuple[BlobDisclosure, ...]

    def __post_init__(self):
        digest_value(self.request_digest)
        digest_value(self.recipient)
        integer(self.expires_at, 1, 2**63-1)
        if (type(self.blobs) is not tuple or not 1 <= len(self.blobs) <= 256
                or any(type(b) is not BlobDisclosure for b in self.blobs)
                or len({b.digest for b in self.blobs}) != len(self.blobs)
                or sum(b.size for b in self.blobs) > MAX_BLOB):
            raise ValueError("Invalid bounded disclosure scope")


class DisclosurePolicy:
    """Immutable per-manifest local grants; fail closed on missing consent.

    Do not pass grants constructed from network input. A trusted local UI
    must obtain explicit consent for each recipient, role and artifact.
    Request digest binds the role, peer, manifest, inputs and deadline.
    This gate intentionally has no "attested=True" bypass.
    """
    def __init__(self, manifest, grants, *, clock=time, revocations=None):
        self.manifest = digest_value(manifest)
        if (type(grants) is not tuple or len(grants)>4096
                or any(type(grant) is not DisclosureGrant for grant in grants)
                or len({g.request_digest for g in grants})!=len(grants)):
            raise ValueError("Invalid local disclosure grants")
        if not callable(clock):
            raise ValueError("Expected local clock")
        self._grants = MappingProxyType({g.request_digest:g for g in grants})
        self._clock = clock
        if revocations is not None and (type(revocations) is not RevocationStore
                or revocations.manifest!=self.manifest):
            raise ValueError("Revocation scope mismatch")
        self._revocations = revocations
        self._lock = Lock()
        self._denied = set()
        self._closed = False
        self._last_now=None

    def revoke(self, request_digest):
        """Local consent withdrawal. In-flight bytes cannot be recalled."""
        digest_value(request_digest)
        grant = self._grants.get(request_digest)
        if grant is None:
            return False
        with self._lock:
            self._denied.add(request_digest)
            if self._revocations is not None:
                try:
                    self._revocations.revoke(request_digest,grant.expires_at)
                except Exception:
                    self._closed = True
                    raise
        return True

    def close(self):
        """Stop future exports from this policy instance."""
        with self._lock:
            self._closed = True

    def _check_revocation(self, request_digest):
        with self._lock:
            try:
                observed = _consent_clock(self._clock)
                if self._last_now is not None and observed < self._last_now:
                    raise ValueError("Clock rollback")
                self._last_now = observed
                now = int(observed)
            except Exception as exc:
                self._closed=True
                raise PermissionError("Disclosure clock unavailable") from exc
            if self._closed or request_digest in self._denied:
                raise PermissionError("Disclosure consent withdrawn")
            if self._revocations is not None:
                try:
                    denied = self._revocations.is_revoked(request_digest, now=now)
                except Exception as exc:
                    self._closed = True
                    raise PermissionError("Revocation state unavailable") from exc
                if denied:
                    raise PermissionError("Disclosure consent withdrawn")
            return now

    def authorize(self, request, *, recipient):
        if type(request) is not RemoteRequest:
            raise PermissionError("Explicit approved request required")
        now=self._check_revocation(request.digest)
        grant = self._grants.get(request.digest)
        if (grant is None or request.manifest_digest!=self.manifest
                or request.peer_key!=recipient or grant.recipient!=recipient
                or now>=min(grant.expires_at,request.deadline)
                or tuple(b.digest for b in grant.blobs)!=request.blob_digests
                or sum(b.size for b in grant.blobs)!=request.input_bytes):
            raise PermissionError("No current exact disclosure consent")
        if any(b.classification not in EXPORTABLE for b in grant.blobs):
            raise PermissionError("Private, secret or unknown data blocked on ordinary workers")
        return grant

    def authorize_blob(self, request, *, recipient, digest, size):
        digest_value(digest)
        integer(size,1,MAX_BLOB)
        grant = self.authorize(request,recipient=recipient)
        for blob in grant.blobs:
            if blob.digest==digest and blob.size==size:
                return blob
        raise PermissionError("Artifact outside current disclosure scope")
