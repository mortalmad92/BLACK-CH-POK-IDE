# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-18 persisted transfer state, bounded artifacts and durable replay clock fences.
# Remaining: rollback of the database itself, legacy replay history and physical TLS acceptance.
"""Bounded durable replay protection and scoped content-addressed transfer.

Private job store only. Do not expose this object directly to arbitrary peers.
Caller authorizes each digest and recipient before reading or accepting blobs.
No filesystem execution, public seeding or payment authority.
"""
from __future__ import annotations

from contextlib import contextmanager
from hashlib import sha256
import sqlite3

from .codemesh_protocol import digest_value, integer
from .codemesh_wire import WireHeader, MAX_BODY
from .codemesh_storage import StorageCodec

MAX_BLOB = 8 * 1024 * 1024
MAX_CHUNK = 128 * 1024
MAX_STORE = 64 * 1024 * 1024
MAX_PENDING = 8
MAX_NONCES = 16384
MAX_ARTIFACTS = 4096


class TransferStore:
    def __init__(self, path, *, manifest, recipient, storage_key=None):
        self.path = str(path)
        self.manifest = digest_value(manifest)
        self.recipient = digest_value(recipient)
        self._codec = StorageCodec(manifest=self.manifest,store_kind="transfer-"+self.recipient,key=storage_key)
        with self._db() as db:
            self._codec.bind(db)
            db.execute("CREATE TABLE IF NOT EXISTS scope (id INTEGER PRIMARY KEY, manifest TEXT, recipient TEXT)")
            db.execute("""CREATE TABLE IF NOT EXISTS nonces (
                sender TEXT NOT NULL, nonce TEXT NOT NULL, expires INTEGER NOT NULL,
                PRIMARY KEY(sender,nonce))""")
            db.execute("CREATE INDEX IF NOT EXISTS nonces_expiry ON nonces(expires)")
            db.execute("CREATE TABLE IF NOT EXISTS claimed_jobs (digest TEXT PRIMARY KEY, expires INTEGER NOT NULL)")
            db.execute("""CREATE TABLE IF NOT EXISTS replay_clock (
                lane TEXT PRIMARY KEY CHECK(lane IN ('nonce','job')),
                high_water INTEGER NOT NULL CHECK(high_water >= 0))""")
            db.execute("""CREATE TABLE IF NOT EXISTS artifacts (
                digest TEXT PRIMARY KEY, size INTEGER NOT NULL,
                received INTEGER NOT NULL DEFAULT 0, complete INTEGER NOT NULL DEFAULT 0)""")
            db.execute("""CREATE TABLE IF NOT EXISTS chunks (
                digest TEXT NOT NULL, offset INTEGER NOT NULL, data BLOB NOT NULL,
                PRIMARY KEY(digest,offset), FOREIGN KEY(digest) REFERENCES artifacts(digest)
                ON DELETE CASCADE)""")
            rows=db.execute("SELECT id,manifest,recipient FROM scope LIMIT 2").fetchall()
            if not rows:
                db.execute("INSERT INTO scope VALUES (1,?,?)",(self.manifest,self.recipient))
            elif rows!=[(1,self.manifest,self.recipient)]:
                raise ValueError("Transfer database belongs to another scope")

    @contextmanager
    def _db(self):
        db = sqlite3.connect(self.path, timeout=2, isolation_level=None)
        try:
            db.execute("PRAGMA trusted_schema=OFF")
            db.execute("PRAGMA foreign_keys=ON")
            db.execute("PRAGMA synchronous=FULL")
            db.execute("BEGIN IMMEDIATE")
            yield db
            db.commit()
        except BaseException:
            db.rollback()
            raise
        finally:
            db.close()

    @staticmethod
    def _advance_clock(db, lane, now):
        """Fence expiry pruning against wall-clock rollback across reopen/processes.

        A legacy database cannot reconstruct already-pruned replay history.
        This fence protects pruning performed after this schema is introduced,
        not malicious rollback of the entire database.
        """
        row = db.execute("SELECT high_water FROM replay_clock WHERE lane=?", (lane,)).fetchone()
        if row is not None:
            high = integer(row[0], 0, 2**63 - 1)
            if now < high:
                return False
        db.execute("""INSERT INTO replay_clock VALUES (?,?)
            ON CONFLICT(lane) DO UPDATE SET high_water=MAX(high_water,excluded.high_water)""",
            (lane, now))
        return True

    def consume_nonce(self, header, now):
        """Call ONLY after open_frame authenticated the request."""
        if type(header) is not WireHeader or header.manifest != self.manifest or header.recipient != self.recipient:
            return False
        integer(now, 0, 2**63 - 1)
        if not header.issued <= now < header.expires:
            return False
        with self._db() as db:
            if not self._advance_clock(db, "nonce", now):
                return False
            db.execute("DELETE FROM nonces WHERE expires<=?", (now,))
            if db.execute("SELECT COUNT(*) FROM nonces").fetchone()[0] >= MAX_NONCES:
                return False
            cursor = db.execute("INSERT OR IGNORE INTO nonces VALUES (?,?,?)",
                                (header.sender, header.nonce, header.expires))
            return cursor.rowcount == 1

    def claim_job(self, digest, deadline, *, now):
        """At-most-once admission across restarts; a crash can lose a job.

        A fresh fenced attempt is required after interrupted admission.
        This is not an exactly-once execution or settlement proof.
        """
        digest_value(digest)
        integer(now, 0, 2**63-1)
        integer(deadline, 1, 2**63-1)
        with self._db() as db:
            if not self._advance_clock(db, "job", now) or now >= deadline:
                return False
            db.execute("DELETE FROM claimed_jobs WHERE expires<=?", (now,))
            if db.execute("SELECT COUNT(*) FROM claimed_jobs").fetchone()[0]>=16384:
                return False
            row = db.execute("INSERT OR IGNORE INTO claimed_jobs VALUES (?,?)", (digest,deadline))
            return row.rowcount == 1

    @staticmethod
    def _artifact(row):
        size,received,complete=row
        integer(size,1,MAX_BLOB)
        integer(received,0,size)
        integer(complete,0,1)
        if (bool(complete)!=(received==size) or (received<size and received%MAX_CHUNK)):
            raise ValueError("Invalid stored transfer state")
        return size,received,complete

    def begin(self, digest, size, *, authorized):
        """Reserve transfer space against a previously approved exact digest."""
        digest_value(digest)
        integer(size, 1, MAX_BLOB)
        if digest not in authorized:
            raise PermissionError("Blob outside approved scope")
        with self._db() as db:
            row=db.execute("SELECT size,received,complete FROM artifacts WHERE digest=?",(digest,)).fetchone()
            if row:
                previous,received,_=self._artifact(row)
                if previous!=size:
                    raise ValueError("Inconsistent artifact size")
                return received
            if db.execute("SELECT COUNT(*) FROM artifacts").fetchone()[0] >= MAX_ARTIFACTS:
                raise ValueError("Transfer artifact count quota exceeded")
            if db.execute("SELECT COUNT(*) FROM artifacts WHERE complete=0").fetchone()[0] >= MAX_PENDING:
                raise ValueError("Too many pending transfers")
            reserved = db.execute("SELECT COALESCE(SUM(size),0) FROM artifacts").fetchone()[0]
            if reserved + size > MAX_STORE:
                raise ValueError("Transfer storage quota exceeded")
            db.execute("INSERT INTO artifacts(digest,size) VALUES (?,?)", (digest,size))
            return 0

    def put(self, digest, offset, data, chunk_digest, *, authorized):
        """Resume at the durable contiguous offset; verify chunk and whole blob."""
        digest_value(digest)
        digest_value(chunk_digest)
        integer(offset, 0, MAX_BLOB)
        if digest not in authorized:
            raise PermissionError("Blob outside approved scope")
        if type(data) is not bytes or not 1 <= len(data) <= MAX_CHUNK:
            raise ValueError("Invalid chunk size")
        if sha256(data).hexdigest() != chunk_digest:
            raise ValueError("Chunk hash mismatch")
        with self._db() as db:
            row = db.execute("SELECT size,received,complete FROM artifacts WHERE digest=?", (digest,)).fetchone()
            if row is None:
                raise ValueError("Unknown transfer")
            size,received,complete=self._artifact(row)
            if offset < received:
                old = db.execute("SELECT data FROM chunks WHERE digest=? AND offset=?",
                                 (digest,offset)).fetchone()
                if old is not None and self._codec.decode("chunk",f"{digest}:{offset}",old[0]) == data:
                    return received, bool(complete)
                raise ValueError("Conflicting retransmission")
            if complete or offset != received or offset + len(data) > size:
                raise ValueError("Unexpected transfer offset")
            # Fixed chunk boundaries prevent tiny-chunk metadata amplification.
            if len(data) != min(MAX_CHUNK, size-offset):
                raise ValueError("Noncanonical chunk boundary")
            db.execute("INSERT INTO chunks VALUES (?,?,?)",
                       (digest,offset,self._codec.encode("chunk",f"{digest}:{offset}",data)))
            received += len(data)
            if received == size:
                actual = sha256()
                position = 0
                for start, body in db.execute("SELECT offset,data FROM chunks WHERE digest=? ORDER BY offset", (digest,)):
                    if start!=position or position>=size:
                        raise ValueError("Corrupted transfer sequence")
                    plain = self._codec.decode("chunk",f"{digest}:{start}",body)
                    if len(plain)!=min(MAX_CHUNK,size-position):
                        raise ValueError("Corrupted transfer chunk size")
                    actual.update(plain)
                    position+=len(plain)
                if position != size or actual.hexdigest() != digest:
                    # Roll back final chunk; caller may explicitly discard the
                    # failed transfer rather than bless a corrupted artifact.
                    raise ValueError("Whole artifact hash mismatch")
                complete = 1
            db.execute("UPDATE artifacts SET received=?,complete=? WHERE digest=?",
                       (received,complete,digest))
            return received, bool(complete)

    def complete_size(self, digests, *, authorized):
        """Return total bytes only when every approved input is complete."""
        if type(digests) is not tuple or not 1<=len(digests)<=256 or any(type(d) is not str for d in digests) or len(set(digests))!=len(digests):
            raise ValueError("Invalid input references")
        with self._db() as db:
            total = 0
            for digest in digests:
                digest_value(digest)
                if digest not in authorized:
                    raise PermissionError("Blob outside approved scope")
                row = db.execute("SELECT size,received,complete FROM artifacts WHERE digest=?", (digest,)).fetchone()
                if row is None:
                    return None
                size,_,complete=self._artifact(row)
                if not complete:
                    return None
                total+=size
                if total>MAX_BLOB:
                    raise ValueError("Aggregate input budget exceeded")
            return total

    def read_chunk(self, digest, offset, *, authorized):
        digest_value(digest)
        integer(offset, 0, MAX_BLOB)
        if digest not in authorized:
            raise PermissionError("Blob outside approved scope")
        with self._db() as db:
            row = db.execute("""SELECT c.data,a.size,a.received,a.complete FROM chunks c JOIN artifacts a
                ON c.digest=a.digest WHERE a.complete=1 AND c.digest=? AND c.offset=?""",
                             (digest,offset)).fetchone()
            if row is None:
                raise ValueError("Verified chunk unavailable")
            size,_,_=self._artifact(row[1:])
            if offset>=size or offset%MAX_CHUNK:
                raise ValueError("Invalid stored chunk offset")
            plain=self._codec.decode("chunk",f"{digest}:{offset}",row[0])
            if len(plain)!=min(MAX_CHUNK,size-offset):
                raise ValueError("Invalid stored chunk length")
            return plain,sha256(plain).hexdigest()

    def discard(self, digest):
        """Local owner cleanup only; not a remote command."""
        digest_value(digest)
        with self._db() as db:
            db.execute("DELETE FROM artifacts WHERE digest=?", (digest,))
