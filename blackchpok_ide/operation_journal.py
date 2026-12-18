# CHPOK-STABLE-REVIEW: 2026-12-16 | static-reviewed; runtime-tests=pending
# Scope: IDE-02 reject untrusted SQLite sidecars and expose bounded read-only unresolved operation IDs; bounded retry of pre-transaction SQLITE_BUSY.
"""Local, review-only operation receipt primitive for agent recovery.

One database per stable local task scope, outside the Git workspace.
The trusted caller must retain operation IDs and bind them to exact approved
operations. No prompts, arguments, paths, output, or credentials are stored.
A receipt is evidence of a recorded outcome, not proof of current file state
or exactly-once effects in an external system.
"""
from __future__ import annotations

from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
import os
import re
import sqlite3
import stat
import time
from uuid import uuid4

MAX_OPERATIONS = 4096
_ID = re.compile(r"[0-9a-f]{32}")


def _opaque(value: str) -> str:
    if not isinstance(value, str) or not _ID.fullmatch(value):
        raise ValueError("Expected opaque local operation identifier")
    return value


@dataclass(frozen=True)
class Claim:
    state: str
    token: str | None = None

    @property
    def acquired(self) -> bool:
        return self.token is not None


@dataclass(frozen=True)
class Receipt:
    """Recorded state only; never a dispatch claim or current postcondition."""
    state: str
    evidence_id: str | None = None


@dataclass(frozen=True)
class Summary:
    pending: int = 0
    confirmed: int = 0
    uncertain: int = 0


class OperationJournal:
    """Explicit creation/open; durable claim before a side effect.

    Reopening never grants another claim to a previously claimed operation.
    A pending row may represent a running operation OR an interrupted one.
    Only the original claim holder can record its outcome. A caller must
    reconcile uncertain effects separately; this class never retries them.

    The caller must supply a trusted private local profile directory (including
    Windows ACLs). File identity checks detect ordinary replacement during this
    instance, not hostile same-user races or rollback across process restarts.
    """

    def __init__(self, path: Path, scope: str, *, create: bool = False):
        self.path = Path(path).absolute()
        self.scope = _opaque(scope)
        if create:
            # Never replace an old journal or silently recreate a lost one.
            fd = os.open(self.path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            try:
                info = os.fstat(fd)
                self._identity = (info.st_dev, info.st_ino)
            finally:
                os.close(fd)
        else:
            self._identity = self._file_identity()
        with self._transaction() as db:
            if create:
                db.execute("CREATE TABLE metadata (version INTEGER NOT NULL, scope TEXT NOT NULL)")
                db.execute("INSERT INTO metadata VALUES (1, ?)", (self.scope,))
                db.execute("""CREATE TABLE operations (
                    id TEXT PRIMARY KEY NOT NULL,
                    binding TEXT NOT NULL,
                    claim TEXT NOT NULL UNIQUE,
                    state TEXT NOT NULL CHECK(state IN ('pending','confirmed','uncertain')),
                    evidence TEXT,
                    CHECK((state='confirmed' AND evidence IS NOT NULL) OR
                          (state!='confirmed' AND evidence IS NULL))
                )""")
            self._check_scope(db)
            # Fail closed if an expected table is absent.
            db.execute("SELECT id, binding, claim, state, evidence FROM operations LIMIT 0")

    def _file_identity(self) -> tuple[int, int]:
        try:
            info = self.path.lstat()
        except FileNotFoundError as exc:
            raise sqlite3.OperationalError("Operation journal missing") from exc
        if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
                or getattr(info, "st_file_attributes", 0)
                & getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0)):
            raise PermissionError("Operation journal must be a regular unaliased file")
        if os.name == "posix" and (info.st_uid != os.getuid() or info.st_mode & 0o077):
            raise PermissionError("Operation journal requires owner-only permissions")
        if not info.st_ino:
            raise PermissionError("Operation journal file identity unavailable")
        return info.st_dev, info.st_ino

    def _check_file(self):
        if self._file_identity() != self._identity:
            raise PermissionError("Operation journal replaced; recovery required")
        for suffix in ("-journal","-wal","-shm"):
            path=self.path.with_name(self.path.name+suffix)
            try:
                info=path.lstat()
            except FileNotFoundError:
                continue
            if (not stat.S_ISREG(info.st_mode) or info.st_nlink!=1
                    or getattr(info,"st_file_attributes",0)&0x400
                    or (os.name=="posix" and (info.st_uid!=os.getuid() or info.st_mode&0o077))):
                raise PermissionError("Untrusted operation journal sidecar")

    @contextmanager
    def _transaction(self):
        # rw forbids accidental creation if the receipt file disappears.
        self._check_file()
        db = sqlite3.connect(self.path.as_uri() + "?mode=rw", uri=True,
                             timeout=2.0, isolation_level=None)
        try:
            db.execute("PRAGMA trusted_schema=OFF")
            db.execute("PRAGMA synchronous=FULL")
            # Windows SQLite may return BUSY before its busy timeout expires.
            # Retry only lock acquisition, never a transaction body or commit.
            for attempt in range(3):
                self._check_file()
                try:
                    db.execute("BEGIN IMMEDIATE")
                    break
                except sqlite3.OperationalError as exc:
                    code = getattr(exc, "sqlite_errorcode", None)
                    if (attempt == 2 or code is None
                            or (code & 0xff) != sqlite3.SQLITE_BUSY
                            or db.in_transaction):
                        raise
                    time.sleep(0.05 * (attempt + 1))
            self._check_file()
            yield db
            self._check_file()
            db.commit()
            self._check_file()
        except BaseException:
            if db.in_transaction:
                db.rollback()
            raise
        finally:
            db.close()

    def _check_scope(self, db):
        if db.execute("SELECT version, scope FROM metadata LIMIT 2").fetchall() != [(1, self.scope)]:
            raise ValueError("Journal version or scope mismatch")

    @staticmethod
    def _receipt(db, operation_id: str, binding: str) -> Receipt | None:
        row = db.execute("SELECT binding,state,evidence FROM operations WHERE id=?",
                         (operation_id,)).fetchone()
        if row is None:
            return None
        stored_binding, state, evidence = row
        if stored_binding != binding:
            raise ValueError("Operation identity conflict")
        if state not in ("pending", "confirmed", "uncertain"):
            raise ValueError("Invalid receipt state")
        if state == "confirmed":
            _opaque(evidence)
        elif evidence is not None:
            raise ValueError("Unexpected receipt evidence")
        return Receipt(state, evidence)

    def read_receipt(self, operation_id: str, binding: str) -> Receipt | None:
        """Look up recorded evidence without claiming, retrying or changing state.

        None means no record, not permission to execute. A confirmed receipt
        only identifies the stored local evidence: the caller must retrieve it
        and verify the current postcondition independently before resuming.
        Claim tokens are deliberately not returned, even for pending records.
        """
        operation_id, binding = _opaque(operation_id), _opaque(binding)
        with self._transaction() as db:
            self._check_scope(db)
            return self._receipt(db, operation_id, binding)

    def begin(self, operation_id: str, binding: str) -> Claim:
        """Claim a stable ID once, before dispatch; duplicates never own it.

        binding is an opaque locally retained identity for the exact approved
        call, not a user path, raw argument or model-generated identifier.
        The caller must enforce that mapping and permissions.
        """
        operation_id, binding = _opaque(operation_id), _opaque(binding)
        with self._transaction() as db:
            self._check_scope(db)
            receipt = self._receipt(db, operation_id, binding)
            if receipt is not None:
                return Claim(receipt.state)
            if db.execute("SELECT COUNT(*) FROM operations").fetchone()[0] >= MAX_OPERATIONS:
                raise RuntimeError("Operation journal capacity reached")
            token = uuid4().hex
            db.execute("INSERT INTO operations VALUES (?, ?, ?, 'pending', NULL)",
                       (operation_id, binding, token))
            return Claim("pending", token)

    def finish(self, operation_id: str, token: str, *, evidence_id: str | None = None) -> bool:
        """Record a trusted outcome once; no evidence means uncertain.

        Evidence ID refers to locally verified executor evidence; it is not
        generated by the model and must not be treated as project acceptance.
        """
        operation_id, token = _opaque(operation_id), _opaque(token)
        if evidence_id is not None:
            evidence_id = _opaque(evidence_id)
        state = "confirmed" if evidence_id is not None else "uncertain"
        with self._transaction() as db:
            self._check_scope(db)
            return db.execute(
                "UPDATE operations SET state=?, evidence=? WHERE id=? AND claim=? AND state='pending'",
                (state, evidence_id, operation_id, token)).rowcount == 1

    def unresolved(self, *, limit: int = 100) -> tuple[tuple[str, Receipt], ...]:
        """Read-only recovery candidates; never return claim tokens or retry.

        Caller must reconcile the exact operation independently. Pending can
        still be active; this list does not infer interruption.
        """
        if type(limit) is not int or not 1<=limit<=MAX_OPERATIONS:
            raise ValueError("Invalid recovery query limit")
        with self._transaction() as db:
            self._check_scope(db)
            rows=db.execute("SELECT id,state,evidence FROM operations WHERE state!='confirmed' ORDER BY id LIMIT ?",(limit,)).fetchall()
            result=[]
            for operation_id,state,evidence in rows:
                _opaque(operation_id)
                if state not in ("pending","uncertain") or evidence is not None:
                    raise ValueError("Invalid recovery receipt")
                result.append((operation_id,Receipt(state)))
            return tuple(result)

    def summary(self) -> Summary:
        """Bounded aggregate for a future trusted Studio snapshot adapter."""
        with self._transaction() as db:
            self._check_scope(db)
            counts = dict(db.execute("SELECT state,COUNT(*) FROM operations GROUP BY state"))
            if set(counts)-{"pending","confirmed","uncertain"} or sum(counts.values())>MAX_OPERATIONS:
                raise ValueError("Invalid journal summary")
            return Summary(counts.get("pending", 0), counts.get("confirmed", 0),
                           counts.get("uncertain", 0))
