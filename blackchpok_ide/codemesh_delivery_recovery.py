# CHPOK-STABLE-REVIEW: 2026-12-15 | implementation; runtime-tests=pending
# Scope: GPU-11/14 local encrypted durable recovery record; no workspace apply.
"""One private encrypted recovery store per approved delivery attempt.

The trusted host owns the workspace/editor mutation fence, profile ACLs,
key management and independent expected commitments. This module neither
executes a patch nor authorizes replay, rollback, settlement or remote access.
It does not defend against rollback of the entire database or a privileged
operator. Do not place the database inside a Git workspace.
"""
from __future__ import annotations

from contextlib import contextmanager
from dataclasses import asdict
from hashlib import sha256
from pathlib import Path
import os
import sqlite3
import stat

from .codemesh_delivery import (
    ChangedFile, DeliveryManifest, DeliveryRecovery, RecoveryFile,
    MAX_DELIVERY, MAX_FILES, MAX_FILE_BYTES, prepare_recovery, assess_recovery,
)
from .codemesh_protocol import canonical, commitment, digest_value
from .codemesh_storage import StorageCodec
from .codemesh_wire import _strict_json

MAX_RECORD = 256 * 1024


def _decode_record(raw):
    if type(raw) is not bytes or not 1<=len(raw)<=MAX_RECORD:
        raise ValueError("Invalid bounded recovery record")
    data=_strict_json(raw)
    if (type(data) is not dict or set(data)!={"workspace","delivery","files"}
            or type(data["files"]) is not list or not 1<=len(data["files"])<=MAX_FILES
            or canonical(data)!=raw):
        raise ValueError("Invalid canonical recovery record")
    files=[]
    for item in data["files"]:
        if (type(item) is not dict or set(item)!={"entry","before_size"}
                or type(item["entry"]) is not dict
                or set(item["entry"])!={"path","before","after","size"}):
            raise ValueError("Invalid recovery file")
        files.append(RecoveryFile(ChangedFile(**item["entry"]),item["before_size"]))
    return DeliveryRecovery(data["workspace"],data["delivery"],tuple(files))


class DeliveryRecoveryStore:
    """Explicit create/open, encrypted blobs and one atomic prepared record."""

    def __init__(self,path,*,workspace,delivery,storage_key,create=False):
        if type(delivery) is not DeliveryManifest or type(create) is not bool:
            raise ValueError("Expected approved delivery and explicit creation mode")
        self.workspace=digest_value(workspace)
        self.delivery=delivery
        self.path=Path(path).absolute()
        if type(storage_key) is not bytes or len(storage_key)!=32:
            raise ValueError("A separately managed 256-bit recovery key is required")
        scope=commitment("delivery-recovery-store-v1",[self.workspace,delivery.digest])
        self._codec=StorageCodec(manifest=scope,store_kind="delivery-recovery",key=storage_key)
        parent=self.path.parent.lstat()
        if (not stat.S_ISDIR(parent.st_mode) or getattr(parent,"st_file_attributes",0)&0x400
                or (os.name=="posix" and (parent.st_uid!=os.getuid() or parent.st_mode&0o077))):
            raise PermissionError("Expected trusted private recovery directory")
        if create:
            fd=os.open(self.path,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
            try:
                info=os.fstat(fd)
                self._identity=(info.st_dev,info.st_ino)
            finally:
                os.close(fd)
        else:
            self._identity=self._file_identity(self.path)
        with self._transaction() as db:
            if create:
                self._codec.bind(db)
                db.execute("""CREATE TABLE recovery_record (
                    id INTEGER PRIMARY KEY CHECK(id=1),
                    digest TEXT NOT NULL, body BLOB NOT NULL)""")
                db.execute("""CREATE TABLE recovery_blobs (
                    digest TEXT PRIMARY KEY, body BLOB NOT NULL)""")
            self._check_schema(db)

    @staticmethod
    def _file_identity(path):
        info=path.lstat()
        if (not stat.S_ISREG(info.st_mode) or info.st_nlink!=1
                or getattr(info,"st_file_attributes",0)&0x400 or not info.st_ino
                or (os.name=="posix" and (info.st_uid!=os.getuid() or info.st_mode&0o077))):
            raise PermissionError("Untrusted recovery storage file")
        return info.st_dev,info.st_ino

    def _check_files(self):
        if self._file_identity(self.path)!=self._identity:
            raise PermissionError("Recovery store replaced")
        for suffix in ("-journal","-wal","-shm"):
            try:
                self._file_identity(self.path.with_name(self.path.name+suffix))
            except FileNotFoundError:
                continue

    @contextmanager
    def _transaction(self):
        self._check_files()
        db=sqlite3.connect(self.path.as_uri()+"?mode=rw",uri=True,
                           timeout=2,isolation_level=None)
        try:
            db.execute("PRAGMA trusted_schema=OFF")
            db.execute("PRAGMA synchronous=FULL")
            if hasattr(db,"setlimit"):
                db.setlimit(sqlite3.SQLITE_LIMIT_LENGTH,MAX_FILE_BYTES+65536)
            db.execute("BEGIN IMMEDIATE")
            self._check_files()
            yield db
            self._check_files()
            db.commit()
            self._check_files()
        except BaseException:
            if db.in_transaction:
                db.rollback()
            raise
        finally:
            db.close()

    def _check_schema(self,db):
        tables={row[0] for row in db.execute(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")}
        if tables!={"payload_protection","recovery_record","recovery_blobs"}:
            raise ValueError("Recovery store schema missing or ambiguous")
        self._codec.bind(db)

    def _read_blob(self,db,digest):
        digest_value(digest)
        row=db.execute("SELECT body FROM recovery_blobs WHERE digest=?",(digest,)).fetchone()
        if row is None:
            return None
        body=self._codec.decode("recovery-blob",digest,row[0])
        if sha256(body).hexdigest()!=digest:
            raise ValueError("Recovery blob commitment mismatch")
        return body

    def prepare(self,preflight,*,expected_delivery_digest,allowed_paths,
                read_current,editor_states):
        """Commit all backups and the record together before any host mutation.

        Call under the external host mutation fence. After failure do not apply
        anything; reopen and inspect the known local attempt rather than
        silently creating a replacement database.
        """
        with self._transaction() as db:
            self._check_schema(db)
            if (db.execute("SELECT 1 FROM recovery_record LIMIT 1").fetchone()
                    or db.execute("SELECT 1 FROM recovery_blobs LIMIT 1").fetchone()):
                raise PermissionError("Recovery attempt already prepared or inconsistent")
            def save(digest,body):
                digest_value(digest)
                if (type(body) is not bytes or len(body)>MAX_FILE_BYTES
                        or sha256(body).hexdigest()!=digest):
                    raise ValueError("Invalid recovery blob")
                db.execute("INSERT INTO recovery_blobs VALUES (?,?)",
                           (digest,self._codec.encode("recovery-blob",digest,body)))
            record=prepare_recovery(self.delivery,preflight,workspace=self.workspace,
                expected_delivery_digest=expected_delivery_digest,allowed_paths=allowed_paths,
                read_current=read_current,editor_states=editor_states,save_blob=save,
                read_blob=lambda digest:self._read_blob(db,digest))
            raw=canonical(asdict(record))
            if len(raw)>MAX_RECORD:
                raise ValueError("Recovery record byte budget exceeded")
            db.execute("INSERT INTO recovery_record VALUES (1,?,?)",
                       (record.digest,self._codec.encode("recovery-record",record.digest,raw)))
        return record

    def _load(self,db,expected_recovery_digest):
        digest_value(expected_recovery_digest)
        self._check_schema(db)
        rows=db.execute("SELECT id,digest,body FROM recovery_record LIMIT 2").fetchall()
        if len(rows)!=1 or rows[0][:2]!=(1,expected_recovery_digest):
            raise PermissionError("Recovery record missing or differs from local commitment")
        record=_decode_record(self._codec.decode("recovery-record",rows[0][1],rows[0][2]))
        if (record.digest!=expected_recovery_digest or record.workspace!=self.workspace
                or record.delivery!=self.delivery.digest
                or tuple(item.entry for item in record.files)!=self.delivery.files):
            raise PermissionError("Recovery record identity mismatch")
        expected={digest for item in record.files for digest in (item.entry.before,item.entry.after)}
        actual={row[0] for row in db.execute("SELECT digest FROM recovery_blobs LIMIT ?",(2*MAX_FILES+1,))}
        if expected!=actual:
            raise ValueError("Recovery blob set differs from record")
        return record

    def verified_snapshot(self,*,expected_recovery_digest):
        """Return the exact record and authenticated immutable before/after bytes.

        Trusted local controller only. No network export or mutation authority.
        The complete set is checked before returning any bytes.
        """
        with self._transaction() as db:
            record=self._load(db,expected_recovery_digest)
            blobs={}
            for item in record.files:
                for digest,size in ((item.entry.before,item.before_size),
                                    (item.entry.after,item.entry.size)):
                    if digest not in blobs:
                        blobs[digest]=self._read_blob(db,digest)
                    if type(blobs[digest]) is not bytes or len(blobs[digest])!=size:
                        raise ValueError("Recovery snapshot size mismatch")
            return record,tuple((item.entry,blobs[item.entry.before],blobs[item.entry.after])
                                for item in record.files)

    def assess(self,*,expected_recovery_digest,expected_delivery_digest,allowed_paths,
               read_current,editor_states):
        """Read-only recovery observation; no workspace writes or replay."""
        with self._transaction() as db:
            record=self._load(db,expected_recovery_digest)
            return assess_recovery(self.delivery,record,workspace=self.workspace,
                expected_recovery_digest=expected_recovery_digest,
                expected_delivery_digest=expected_delivery_digest,allowed_paths=allowed_paths,
                read_current=read_current,editor_states=editor_states,
                read_blob=lambda digest:self._read_blob(db,digest))
