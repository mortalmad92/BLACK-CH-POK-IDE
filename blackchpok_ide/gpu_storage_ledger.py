"""Local review-only persistent weight reservation accounting.

Use a single trusted host-owned database for all ordinary NeuralMesh workers.
The caller must enforce this ledger before any I/O and reconcile actual
files/temporary copies before release. This module stores no weight bytes,
does not authenticate grants, and is not a filesystem quota or GPU lease.
No production dispatch, download, or payment authority.
"""
from __future__ import annotations

from contextlib import closing, contextmanager
from pathlib import Path
import sqlite3
from shutil import disk_usage
from uuid import uuid4

from .codemesh_protocol import digest_value, integer, identifier
from .gpu_weight_artifact import WeightArtifact

# SQLite signed INTEGER; deliberately leave space for arithmetic.
MAX_STORAGE = 2**60
MAX_ROWS = 131072


def local_free_bytes(root, *, headroom_bytes):
    """Measure disk space at a trusted, existing local cache directory.

    This is a conservative observation, not a physical filesystem reservation.
    The caller must still check actual writes, errors and owned staging bytes.
    """
    integer(headroom_bytes, 0, MAX_STORAGE)
    directory = Path(root)
    if not directory.is_dir():
        raise ValueError("Existing approved cache directory required")
    free = disk_usage(directory).free
    integer(free, 0, MAX_STORAGE)
    return max(0, free-headroom_bytes)


class StorageLedger:
    """Durable serialized accounting, including reserved staging copies.

    A reservation is tied to one approved artifact/chunk and its peak bytes.
    The trusted application owns the database path and explicit limit changes.
    Never release a reservation merely because a lease expired or a process died.
    """

    def __init__(self, path):
        self.path = Path(path)
        with self._write() as db:
            db.execute("CREATE TABLE IF NOT EXISTS budget (id INTEGER PRIMARY KEY CHECK(id=1), ceiling INTEGER NOT NULL)")
            db.execute("INSERT OR IGNORE INTO budget VALUES (1,0)")
            db.execute("""CREATE TABLE IF NOT EXISTS pieces (
                artifact TEXT NOT NULL, model TEXT NOT NULL, idx INTEGER NOT NULL,
                size INTEGER NOT NULL, peak INTEGER NOT NULL, state TEXT NOT NULL, reservation TEXT NOT NULL UNIQUE,
                PRIMARY KEY(artifact,idx))""")

    @contextmanager
    def _write(self):
        with closing(sqlite3.connect(self.path, timeout=5, isolation_level=None)) as db:
            db.execute("PRAGMA synchronous=FULL")
            db.execute("BEGIN IMMEDIATE")
            try:
                yield db
                db.commit()
            except BaseException:
                db.rollback()
                raise

    def _totals(self, db):
        ceiling = db.execute("SELECT ceiling FROM budget WHERE id=1").fetchone()[0]
        integer(ceiling, 0, MAX_STORAGE)
        used = reserved = count = 0
        for size, peak, state in db.execute("SELECT size,peak,state FROM pieces"):
            integer(size, 1, MAX_STORAGE)
            integer(peak, size, MAX_STORAGE)
            if state == "stored":
                used += size
            elif state == "reserved":
                reserved += peak
            else:
                raise ValueError("Invalid reservation state")
            count += 1
            if used + reserved > MAX_STORAGE or count > MAX_ROWS:
                raise ValueError("Invalid aggregate storage accounting")
        return ceiling, used, reserved, count

    def snapshot(self):
        with self._write() as db:
            ceiling, used, reserved, _ = self._totals(db)
            return {"limit_bytes": ceiling, "used_bytes": used,
                    "reserved_bytes": reserved,
                    "available_bytes": max(0, ceiling-used-reserved),
                    "draining": used+reserved>ceiling,
                    "execution_authorized": False}

    def set_limit(self, ceiling):
        integer(ceiling, 0, MAX_STORAGE)
        with self._write() as db:
            db.execute("UPDATE budget SET ceiling=? WHERE id=1", (ceiling,))
        return self.snapshot()

    def offer(self, artifact, candidates, *, approved_digest, free_bytes, staging_copies=2):
        """Plan a bounded partial contribution in trusted demand priority order.

        Not a grant or reservation; reserve each selected piece atomically
        before any I/O, using a fresh disk observation. Transport chunks
        are not proof of executable tensor coverage.
        """
        if type(artifact) is not WeightArtifact:
            raise ValueError("Pinned artifact required")
        digest_value(approved_digest)
        if artifact.digest != approved_digest:
            raise PermissionError("Unapproved artifact")
        integer(free_bytes, 0, MAX_STORAGE)
        integer(staging_copies, 1, 3)
        if type(candidates) is not tuple or len(candidates)>MAX_ROWS:
            raise ValueError("Bounded candidate order required")
        for index in candidates:
            artifact.size_at(index)
        if len(set(candidates)) != len(candidates):
            raise ValueError("Duplicate candidate")
        with self._write() as db:
            ceiling, used, reserved, count = self._totals(db)
            remaining = max(0, min(ceiling-used-reserved, free_bytes-reserved))
            existing = db.execute("SELECT DISTINCT artifact FROM pieces WHERE model=?",
                                  (artifact.model_digest,)).fetchall()
            if any(row[0] != artifact.digest for row in existing):
                raise PermissionError("Conflicting artifact for model")
            present = {row[0] for row in db.execute(
                "SELECT idx FROM pieces WHERE artifact=?", (artifact.digest,))}
            slots = min(MAX_ROWS-count, len(artifact.chunks)-1-len(present))
            pieces = []
            for index in candidates:
                if len(pieces)>=slots:
                    break
                if index in present:
                    continue
                size = artifact.size_at(index)
                peak = size*staging_copies
                if peak>remaining:
                    continue
                pieces.append({"index": index, "bytes": size, "peak_bytes": peak})
                remaining -= peak
            return {"artifact_digest": artifact.digest, "pieces": pieces,
                    "download_bytes": sum(row["bytes"] for row in pieces),
                    "peak_bytes": sum(row["peak_bytes"] for row in pieces),
                    "reservation_authorized": False, "execution_authorized": False}

    def reserve(self, artifact, index, *, approved_digest, peak_bytes, free_bytes):
        if type(artifact) is not WeightArtifact:
            raise ValueError("Pinned artifact required")
        digest_value(approved_digest)
        if artifact.digest != approved_digest:
            raise PermissionError("Unapproved artifact")
        size = artifact.size_at(index)
        integer(peak_bytes, size, MAX_STORAGE)
        integer(free_bytes, 0, MAX_STORAGE)
        with self._write() as db:
            ceiling, used, reserved, count = self._totals(db)
            if (not ceiling or count >= MAX_ROWS or peak_bytes + reserved > free_bytes
                    or used+reserved+peak_bytes > ceiling):
                raise PermissionError("Insufficient approved storage")
            existing = db.execute("SELECT DISTINCT artifact FROM pieces WHERE model=?",
                                  (artifact.model_digest,)).fetchall()
            if any(row[0] != artifact.digest for row in existing):
                raise PermissionError("Conflicting artifact for model")
            rows = db.execute("SELECT idx FROM pieces WHERE artifact=?",
                              (artifact.digest,)).fetchall()
            if index in {row[0] for row in rows}:
                raise PermissionError("Chunk already reserved or stored")
            if len(rows)+1 >= len(artifact.chunks):
                raise PermissionError("Ordinary node cannot retain complete artifact")
            reservation = uuid4().hex
            db.execute("INSERT INTO pieces VALUES (?,?,?,?,?,?,?)",
                       (artifact.digest, artifact.model_digest, index, size, peak_bytes, "reserved", reservation))
            return reservation

    def mark_stored(self, artifact_digest, index, *, reservation, verified_and_staging_removed):
        """Trusted local assertion only, not a proof of file integrity."""
        digest_value(artifact_digest)
        integer(index, 0, MAX_ROWS-1)
        identifier(reservation)
        if verified_and_staging_removed is not True:
            raise PermissionError("Verify durable bytes and remove staging first")
        with self._write() as db:
            changed = db.execute("UPDATE pieces SET state='stored',peak=size WHERE artifact=? AND idx=? AND reservation=? AND state='reserved'",
                                 (artifact_digest,index,reservation)).rowcount
            if changed != 1:
                raise PermissionError("No pending reservation")

    def release(self, artifact_digest, index, *, reservation, all_bytes_removed):
        digest_value(artifact_digest)
        integer(index, 0, MAX_ROWS-1)
        identifier(reservation)
        if all_bytes_removed is not True:
            raise PermissionError("Reconcile and remove all owned bytes first")
        with self._write() as db:
            changed = db.execute("DELETE FROM pieces WHERE artifact=? AND idx=? AND reservation=?",
                                 (artifact_digest,index,reservation)).rowcount
            if changed != 1:
                raise PermissionError("Unknown reservation")
