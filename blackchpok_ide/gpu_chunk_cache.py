"""Local, review-only durable cache for independently approved weight chunks.

No downloader, model loader, remote execution or redistribution. A trusted
application must provision ONE private, dedicated local root per host, use
this facade for all owned weight files, authenticate approvals and reconcile
filesystem limits. The root must not be writable by untrusted local actors.
SQLite serializes participating processes, not arbitrary filesystem writers.
A crash may leave a counted pending piece; it is never automatically admitted.
"""
from __future__ import annotations

import os
from pathlib import Path
import re
import stat

from .gpu_storage_ledger import StorageLedger, local_free_bytes, MAX_ROWS
from .gpu_weight_artifact import _admit, verify_chunk, verify_range_response
from .codemesh_protocol import integer


def _plain(info, *, directory=False):
    mode = info.st_mode
    kind = stat.S_ISDIR(mode) if directory else stat.S_ISREG(mode)
    reparse = getattr(info, "st_file_attributes", 0) & getattr(
        stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0x400)
    if not kind or reparse or (not directory and info.st_nlink != 1):
        raise PermissionError("Expected private plain cache entry")
    return info


def _identity(info):
    return info.st_dev, info.st_ino


class ChunkCache:
    """Reserve before writing; publish only after bounded reread and sync.

    Each file is named by a unique local reservation, not peer-supplied
    paths. A database transaction fences all participating cache operations.
    On Windows directory fsync is not provided; reopen/read always verifies
    content again. No claim of physical power-loss durability on every OS.
    """

    def __init__(self, root, *, headroom_bytes=0):
        path = Path(root).absolute()
        self.root = path.resolve(strict=True)
        if path != self.root:
            raise PermissionError("Use the canonical private cache root")
        self._root_id = _identity(_plain(self.root.lstat(), directory=True))
        self.headroom_bytes = integer(headroom_bytes, 0, 2**60)
        self._check_root()
        self.ledger = StorageLedger(self.root / "weight-ledger.sqlite3")
        self.records()  # Fail closed on unaccounted chunk files after restart.

    def _check_root(self):
        if _identity(_plain(self.root.lstat(), directory=True)) != self._root_id:
            raise PermissionError("Cache directory changed")
        for suffix in ("", "-journal", "-wal", "-shm"):
            entry = self.root / ("weight-ledger.sqlite3" + suffix)
            try:
                _plain(entry.lstat())
            except FileNotFoundError:
                pass

    def _path(self, reservation):
        if type(reservation) is not str or not re.fullmatch(r"[0-9a-f]{32}", reservation):
            raise ValueError("Invalid local reservation identity")
        return self.root / (reservation + ".piece")

    def _sync_root(self):
        if os.name == "posix":
            fd = os.open(self.root, os.O_RDONLY | getattr(os, "O_DIRECTORY", 0)
                         | getattr(os, "O_NOFOLLOW", 0))
            try:
                if _identity(os.fstat(fd)) != self._root_id:
                    raise PermissionError("Cache directory changed")
                os.fsync(fd)
            finally:
                os.close(fd)

    def _read(self, path, size, *, sync=False):
        before = _plain(path.lstat())
        if before.st_size != size:
            raise ValueError("Wrong stored chunk length")
        flags = ((os.O_RDWR if sync else os.O_RDONLY) | getattr(os, "O_BINARY", 0)
                 | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0))
        fd = os.open(path, flags)
        with os.fdopen(fd, "r+b" if sync else "rb") as file:
            opened = _plain(os.fstat(file.fileno()))
            if _identity(before) != _identity(opened) or opened.st_size != size:
                raise PermissionError("Cache entry changed")
            data = file.read(size + 1)
            after = _plain(path.lstat())
            if (_identity(opened) != _identity(after)
                    or _plain(os.fstat(file.fileno())).st_size != size
                    or after.st_size != size or len(data) != size):
                raise PermissionError("Cache entry changed")
            if sync:
                os.fsync(file.fileno())
        return data

    def _row(self, db, artifact, index, reservation):
        self._path(reservation)
        size = artifact.size_at(index)
        row = db.execute(
            "SELECT size,peak,state FROM pieces WHERE artifact=? AND idx=? AND reservation=?",
            (artifact.digest, index, reservation)).fetchone()
        if row is None or row[0] != size or row[1] < size:
            raise PermissionError("Missing or stale reservation")
        if row[2] not in ("stored", "reserved"):
            raise PermissionError("Unknown reservation state")
        return row

    def _within_grant(self, db):
        limit, used, reserved, _ = self.ledger._totals(db)
        if not limit or used + reserved > limit:
            raise PermissionError("Storage grant withdrawn or draining")

    def set_limit(self, ceiling):
        """Trusted settings caller only."""
        self._check_root()
        return self.ledger.set_limit(ceiling)

    def reserve(self, model, artifact, index, *, approved_digest, approved_license_digest):
        _admit(model, artifact, approved_digest, approved_license_digest)
        self._check_root()
        # One exclusive file, no duplicate on-disk staging copy.
        return self.ledger.reserve(
            artifact, index, approved_digest=approved_digest,
            peak_bytes=artifact.size_at(index),
            free_bytes=local_free_bytes(self.root, headroom_bytes=self.headroom_bytes))

    def records(self):
        """Local recovery inventory, not verified executable availability."""
        self._check_root()
        with self.ledger._write() as db:
            self.ledger._totals(db)
            rows = db.execute(
                "SELECT artifact,idx,reservation,state FROM pieces ORDER BY artifact,idx").fetchall()
            if len(rows) > MAX_ROWS:
                raise ValueError("Too many recovery records")
            known = {self._path(row[2]).name for row in rows}
            with os.scandir(self.root) as entries:
                for count, entry in enumerate(entries, 1):
                    if count > MAX_ROWS + 8:
                        raise PermissionError("Unbounded or non-dedicated cache root")
                    if entry.name.endswith(".piece") and entry.name not in known:
                        raise PermissionError("Unaccounted weight file; reconcile cache offline")
            return tuple(rows)

    def store_range(self, model, artifact, index, reservation, data, **headers):
        """Accept only already bounded, approved response bytes."""
        verify_range_response(model, artifact, index, data, **headers)
        self._check_root()
        path = self._path(reservation)
        approvals = {key: headers[key] for key in ("approved_digest", "approved_license_digest")}
        with self.ledger._write() as db:
            size, _, state = self._row(db, artifact, index, reservation)
            self._within_grant(db)
            if state != "reserved":
                raise PermissionError("Reservation is not pending")
            # Recheck actual free space; a failed write leaves its reservation
            # intact for explicit recovery or discard.
            if local_free_bytes(self.root, headroom_bytes=self.headroom_bytes) < size:
                raise PermissionError("Insufficient current disk headroom")
            flags = (os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0)
                     | getattr(os, "O_NOFOLLOW", 0))
            fd = os.open(path, flags, 0o600)
            with os.fdopen(fd, "wb") as file:
                _plain(os.fstat(file.fileno()))
                if file.write(data) != size:
                    raise OSError("Short cache write")
                file.flush()
                os.fsync(file.fileno())
            self._verify_and_publish(db, model, artifact, index, reservation, **approvals)
        return True

    def _verify_and_publish(self, db, model, artifact, index, reservation, **approvals):
        size, _, state = self._row(db, artifact, index, reservation)
        if state != "reserved":
            raise PermissionError("Reservation is not pending")
        data = self._read(self._path(reservation), size, sync=True)
        verify_chunk(model, artifact, index, data, **approvals)
        self._sync_root()
        changed = db.execute(
            "UPDATE pieces SET state='stored',peak=size WHERE artifact=? AND idx=? AND reservation=? AND state='reserved'",
            (artifact.digest, index, reservation)).rowcount
        if changed != 1:
            raise PermissionError("Reservation changed")

    def recover(self, model, artifact, index, reservation, *, approved_digest, approved_license_digest):
        """Explicitly reverify a pending file after interruption, never replay I/O."""
        _admit(model, artifact, approved_digest, approved_license_digest)
        self._check_root()
        with self.ledger._write() as db:
            self._within_grant(db)
            self._verify_and_publish(db, model, artifact, index, reservation,
                                     approved_digest=approved_digest,
                                     approved_license_digest=approved_license_digest)
        return True

    def read_verified(self, model, artifact, index, reservation, *, approved_digest, approved_license_digest):
        """Return verified bytes only; no inference or redistribution authority."""
        _admit(model, artifact, approved_digest, approved_license_digest)
        self._check_root()
        with self.ledger._write() as db:
            self._within_grant(db)
            size, _, state = self._row(db, artifact, index, reservation)
            if state != "stored":
                raise PermissionError("Pending chunk is not usable")
            data = self._read(self._path(reservation), size)
            verify_chunk(model, artifact, index, data, approved_digest=approved_digest,
                         approved_license_digest=approved_license_digest)
        return data

    def discard(self, model, artifact, index, reservation, *, approved_digest, approved_license_digest):
        """Delete only the exact owned file; a missing file may be reconciled."""
        _admit(model, artifact, approved_digest, approved_license_digest)
        self._check_root()
        with self.ledger._write() as db:
            self._row(db, artifact, index, reservation)
            path = self._path(reservation)
            try:
                _plain(path.lstat())
            except FileNotFoundError:
                pass
            else:
                path.unlink()
            self._sync_root()
            db.execute("DELETE FROM pieces WHERE artifact=? AND idx=? AND reservation=?",
                       (artifact.digest, index, reservation))
