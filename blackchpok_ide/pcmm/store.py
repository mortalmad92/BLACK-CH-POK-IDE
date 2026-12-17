# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-04 QA-01 atomic schema migration, nested savepoints and serialized connection lifecycle.
# Pass 106/109: verify snapshot schema, FTS content and non-overwriting publication.
# Remaining: repository read-modify-write atomicity, backup authenticity and physical platform acceptance.
"""Сховище PCMM: SQLite з WAL, версійованими міграціями й бекапами.

Вимоги, які тут реалізовані буквально:

* **WAL** — читачі не блокують запис, а запис не блокує агента;
* **synchronous=FULL для критичних транзакцій** — втрата останнього
  спогаду неприйнятна; швидкість запису PCMM не є вузьким місцем;
* **foreign_keys=ON**, ``busy_timeout``, явні транзакції;
* **версійовані міграції** — ``PRAGMA user_version`` і послідовні кроки;
* **резервне копіювання через SQLite Backup API** — копіювання файлу
  «в лоб» під час WAL дає биту базу, тому тільки API;
* **контроль цілісності** — ``PRAGMA integrity_check`` і перевірка
  вільного місця перед записом великих обсягів.

Кеші (FTS-індекси, вектори) перебудовуються з основного сховища й ніколи
не є єдиним джерелом істини.
"""

from __future__ import annotations

import logging
import os
import shutil
import sqlite3
import stat
import tempfile
import uuid
import threading
import time
from contextlib import closing, contextmanager
from pathlib import Path
from typing import Any, Iterator

LOG = logging.getLogger("blackchpok.pcmm.store")

#: Поточна версія схеми. Кожен крок міграції — окрема функція нижче.
SCHEMA_VERSION = 4

#: Скільки чекати на звільнення бази (секунди).
BUSY_TIMEOUT_MS = 8000


class StoreError(RuntimeError):
    """Сховище недоступне або зіпсоване."""


MIGRATIONS: dict[int, tuple[str, ...]] = {
    1: (
        """
        CREATE TABLE IF NOT EXISTS memories (
            id          TEXT PRIMARY KEY,
            kind        TEXT NOT NULL,
            content     TEXT NOT NULL,
            summary     TEXT NOT NULL DEFAULT '',
            source      TEXT NOT NULL DEFAULT '',
            provenance  TEXT NOT NULL DEFAULT '',
            confidence  REAL NOT NULL DEFAULT 0.5,
            created_at  REAL NOT NULL,
            updated_at  REAL NOT NULL,
            accessed_at REAL NOT NULL DEFAULT 0,
            hits        INTEGER NOT NULL DEFAULT 0,
            task        TEXT NOT NULL DEFAULT '',
            files       TEXT NOT NULL DEFAULT '',
            tags        TEXT NOT NULL DEFAULT '',
            valid_from  REAL NOT NULL DEFAULT 0,
            valid_to    REAL NOT NULL DEFAULT 0,
            superseded_by TEXT NOT NULL DEFAULT '',
            fingerprint TEXT NOT NULL DEFAULT '',
            content_hash TEXT NOT NULL DEFAULT '',
            embedding   TEXT NOT NULL DEFAULT '',
            embed_model TEXT NOT NULL DEFAULT '',
            checksum    TEXT NOT NULL DEFAULT ''
        )
        """,
        "CREATE INDEX IF NOT EXISTS idx_mem_kind ON memories(kind)",
        "CREATE INDEX IF NOT EXISTS idx_mem_created ON memories(created_at DESC)",
        "CREATE INDEX IF NOT EXISTS idx_mem_task ON memories(task)",
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_mem_hash ON memories(content_hash)",
        """
        CREATE TABLE IF NOT EXISTS memory_links (
            id        INTEGER PRIMARY KEY AUTOINCREMENT,
            src       TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
            dst       TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
            relation  TEXT NOT NULL DEFAULT 'related',
            weight    REAL NOT NULL DEFAULT 0.5,
            created_at REAL NOT NULL,
            UNIQUE(src, dst, relation)
        )
        """,
        "CREATE INDEX IF NOT EXISTS idx_link_src ON memory_links(src)",
        "CREATE INDEX IF NOT EXISTS idx_link_dst ON memory_links(dst)",
        """
        CREATE TABLE IF NOT EXISTS memory_events (
            id        INTEGER PRIMARY KEY AUTOINCREMENT,
            memory_id TEXT NOT NULL DEFAULT '',
            action    TEXT NOT NULL,
            detail    TEXT NOT NULL DEFAULT '',
            actor     TEXT NOT NULL DEFAULT 'system',
            at        REAL NOT NULL
        )
        """,
        "CREATE INDEX IF NOT EXISTS idx_events_at ON memory_events(at DESC)",
        """
        CREATE TABLE IF NOT EXISTS task_history (
            id        INTEGER PRIMARY KEY AUTOINCREMENT,
            task      TEXT NOT NULL,
            action    TEXT NOT NULL,
            status    TEXT NOT NULL DEFAULT 'ok',
            detail    TEXT NOT NULL DEFAULT '',
            files     TEXT NOT NULL DEFAULT '',
            tools     TEXT NOT NULL DEFAULT '',
            at        REAL NOT NULL
        )
        """,
        "CREATE INDEX IF NOT EXISTS idx_task_history_at ON task_history(at DESC)",
        """
        CREATE TABLE IF NOT EXISTS predictions (
            id        INTEGER PRIMARY KEY AUTOINCREMENT,
            context   TEXT NOT NULL,
            predicted TEXT NOT NULL,
            actual    TEXT NOT NULL DEFAULT '',
            score     REAL NOT NULL DEFAULT 0,
            hit       INTEGER NOT NULL DEFAULT 0,
            at        REAL NOT NULL
        )
        """,
        """
        CREATE TABLE IF NOT EXISTS feedback (
            id        INTEGER PRIMARY KEY AUTOINCREMENT,
            memory_id TEXT NOT NULL,
            useful    INTEGER NOT NULL DEFAULT 1,
            note      TEXT NOT NULL DEFAULT '',
            at        REAL NOT NULL
        )
        """,
        """
        CREATE TABLE IF NOT EXISTS stats (
            key   TEXT PRIMARY KEY,
            value REAL NOT NULL DEFAULT 0,
            updated_at REAL NOT NULL
        )
        """,
    ),
    2: (
        # Повнотекстовий індекс: лексемний пошук без зовнішніх сервісів.
        """
        CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(
            content, summary, tags,
            content='memories', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2'
        )
        """,
        """
        CREATE TRIGGER IF NOT EXISTS memory_fts_ai AFTER INSERT ON memories BEGIN
            INSERT INTO memory_fts(rowid, content, summary, tags)
            VALUES (new.rowid, new.content, new.summary, new.tags);
        END
        """,
        """
        CREATE TRIGGER IF NOT EXISTS memory_fts_ad AFTER DELETE ON memories BEGIN
            INSERT INTO memory_fts(memory_fts, rowid, content, summary, tags)
            VALUES('delete', old.rowid, old.content, old.summary, old.tags);
        END
        """,
        """
        CREATE TRIGGER IF NOT EXISTS memory_fts_au AFTER UPDATE ON memories BEGIN
            INSERT INTO memory_fts(memory_fts, rowid, content, summary, tags)
            VALUES('delete', old.rowid, old.content, old.summary, old.tags);
            INSERT INTO memory_fts(rowid, content, summary, tags)
            VALUES (new.rowid, new.content, new.summary, new.tags);
        END
        """,
    ),
    3: (
        # Конфлікти й версії: історія змін фактів без втрати попередніх.
        """
        CREATE TABLE IF NOT EXISTS contradictions (
            id        INTEGER PRIMARY KEY AUTOINCREMENT,
            left_id   TEXT NOT NULL,
            right_id  TEXT NOT NULL,
            reason    TEXT NOT NULL DEFAULT '',
            resolved  INTEGER NOT NULL DEFAULT 0,
            resolution TEXT NOT NULL DEFAULT '',
            at        REAL NOT NULL,
            UNIQUE(left_id, right_id)
        )
        """,
        """
        CREATE TABLE IF NOT EXISTS memory_versions (
            id        INTEGER PRIMARY KEY AUTOINCREMENT,
            memory_id TEXT NOT NULL,
            content   TEXT NOT NULL,
            confidence REAL NOT NULL,
            at        REAL NOT NULL,
            reason    TEXT NOT NULL DEFAULT ''
        )
        """,
        "CREATE INDEX IF NOT EXISTS idx_versions_mem ON memory_versions(memory_id)",
    ),
    4: (
        # ``content_hash`` більше НЕ унікальний.
        #
        # Чому: унікальність забороняла консолідацію історичних дублікатів.
        # Коли нормалізація тексту змінюється (а вона змінювалась: кінцева
        # пунктуація, регістр), у спадковій базі вже лежать два рядки з тим
        # самим змістом — і CONSTRAINT не давав їх злити, кидаючи
        # ``UNIQUE constraint failed``. Дублікати тепер ловить застосунок
        # (``MemoryRepository.save``), а база гарантує лише швидкий пошук.
        "DROP INDEX IF EXISTS idx_mem_hash",
        "CREATE INDEX IF NOT EXISTS idx_mem_hash ON memories(content_hash)",
        "CREATE INDEX IF NOT EXISTS idx_mem_fingerprint ON memories(fingerprint, kind)",
    ),
}


class MemoryStore:
    """Обгортка над SQLite-файлом пам'яті NEUROMESH."""

    def __init__(self, path: str | Path | None = None, *, critical: bool = True) -> None:
        self.path = Path(path) if path else default_db_path()
        self.critical = critical
        self._lock = threading.RLock()
        self._tx_depth = 0
        self._conn: sqlite3.Connection | None = None
        self._closed = False
        self.last_error = ""
        self._open()

    # ── відкриття ─────────────────────────────────────────────────────────
    def _open(self) -> None:
        self.path.parent.mkdir(parents=True, exist_ok=True)
        try:
            conn = sqlite3.connect(str(self.path), timeout=BUSY_TIMEOUT_MS / 1000.0,
                                   check_same_thread=False)
        except sqlite3.Error as exc:
            raise StoreError(f"Не вдалось відкрити {self.path}: {exc}") from exc
        conn.row_factory = sqlite3.Row
        self._conn = conn
        try:
            self._configure()
            self.migrate()
        except BaseException:
            conn.close()
            self._conn = None
            self._closed = True
            raise

    def _configure(self) -> None:
        conn = self._connection()
        pragmas = [
            "PRAGMA journal_mode=WAL",
            "PRAGMA foreign_keys=ON",
            f"PRAGMA busy_timeout={BUSY_TIMEOUT_MS}",
            # Критичні записи: хай повільно, зате не втрачаються.
            "PRAGMA synchronous=FULL" if self.critical else "PRAGMA synchronous=NORMAL",
            "PRAGMA temp_store=MEMORY",
            "PRAGMA cache_size=-16000",
            "PRAGMA wal_autocheckpoint=500",
        ]
        for statement in pragmas:
            try:
                conn.execute(statement)
            except sqlite3.Error:
                LOG.warning("Не застосовано %s", statement, exc_info=True)

    def _connection(self) -> sqlite3.Connection:
        if self._conn is None or self._closed:
            raise StoreError("Сховище закрито.")
        return self._conn

    # ── міграції ──────────────────────────────────────────────────────────
    @property
    def version(self) -> int:
        with self._lock:
            row = self._connection().execute("PRAGMA user_version").fetchone()
            return int(row[0] if row else 0)

    def migrate(self) -> int:
        """Commit the schema changes and version together, under a write lock."""
        with self.transaction() as conn:
            current = int(conn.execute("PRAGMA user_version").fetchone()[0])
            if not 0 <= current <= SCHEMA_VERSION:
                raise StoreError("Unsupported NEUROMESH schema version")
            for version in range(current + 1, SCHEMA_VERSION + 1):
                LOG.info("Міграція пам'яті → версія %d", version)
                try:
                    for statement in MIGRATIONS[version]:
                        conn.execute(statement)
                    if version == 2:
                        # FTS triggers only index future writes. Populate the
                        # external-content index for all preexisting v1 rows.
                        conn.execute("INSERT INTO memory_fts(memory_fts) VALUES('rebuild')")
                    conn.execute(f"PRAGMA user_version={version}")
                except sqlite3.Error as exc:
                    raise StoreError(
                        f"Міграція до версії {version} не вдалась: {exc}") from exc
            return SCHEMA_VERSION

    @contextmanager
    def idle_access(self) -> Iterator[bool]:
        """Do not queue optional work behind foreground access or external writers."""
        if not self._lock.acquire(blocking=False):
            yield False
            return
        try:
            if self._closed or self._tx_depth:
                yield False
                return
            conn = self._connection()
            previous = int(conn.execute("PRAGMA busy_timeout").fetchone()[0])
            conn.execute("PRAGMA busy_timeout=25")
            try:
                yield True
            finally:
                conn.execute(f"PRAGMA busy_timeout={previous}")
        finally:
            self._lock.release()

    # ── транзакції ────────────────────────────────────────────────────────
    @contextmanager
    def transaction(self) -> Iterator[sqlite3.Connection]:
        """Nested work uses savepoints; only the outer scope commits."""
        with self._lock:
            conn = self._connection()
            depth = self._tx_depth
            marker = f"pcmm_nested_{depth}"
            try:
                if depth:
                    conn.execute(f"SAVEPOINT {marker}")
                else:
                    if conn.in_transaction:
                        raise StoreError("Unmanaged pending transaction")
                    conn.execute("BEGIN IMMEDIATE")
            except sqlite3.Error as exc:
                raise StoreError(f"Не вдалось почати транзакцію: {exc}") from exc
            self._tx_depth += 1
            try:
                yield conn
                if depth:
                    conn.execute(f"RELEASE SAVEPOINT {marker}")
                else:
                    conn.commit()
            except BaseException:
                if depth:
                    conn.execute(f"ROLLBACK TO SAVEPOINT {marker}")
                    conn.execute(f"RELEASE SAVEPOINT {marker}")
                else:
                    conn.rollback()
                raise
            finally:
                self._tx_depth -= 1

    def execute(self, sql: str, params: tuple | list = ()) -> sqlite3.Cursor:
        """Low-level cursor; writes belong in transaction(), reads in query/one."""
        with self._lock:
            return self._connection().execute(sql, params)

    def query(self, sql: str, params: tuple | list = ()) -> list[sqlite3.Row]:
        with self._lock:
            return list(self._connection().execute(sql, params).fetchall())

    def one(self, sql: str, params: tuple | list = ()) -> sqlite3.Row | None:
        with self._lock:
            return self._connection().execute(sql, params).fetchone()

    # ── здоров'я ──────────────────────────────────────────────────────────
    def integrity(self) -> dict[str, Any]:
        """``PRAGMA integrity_check`` + розміри файлів."""
        result: dict[str, Any] = {"ok": False, "problems": [], "path": str(self.path)}
        try:
            with self._lock:
                row = self._connection().execute("PRAGMA integrity_check").fetchone()
            verdict = str(row[0]) if row else "?"
            result["verdict"] = verdict
            result["ok"] = verdict.lower() == "ok"
            if not result["ok"]:
                result["problems"].append(verdict)
        except sqlite3.Error as exc:
            result["problems"].append(str(exc))
        for suffix, label in (("", "db"), ("-wal", "wal"), ("-shm", "shm")):
            candidate = Path(str(self.path) + suffix)
            size = candidate.stat().st_size if candidate.exists() else 0
            result[f"{label}_bytes"] = size
        result["version"] = self.version
        return result

    def checkpoint(self) -> bool:
        """Перенести WAL у основний файл (щоб бекап був компактним)."""
        try:
            with self._lock:
                if self._tx_depth:
                    return False
                row = self._connection().execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()
                return bool(row is not None and row[0] == 0)
        except sqlite3.Error:
            LOG.warning("WAL checkpoint не вдався", exc_info=True)
            return False

    def vacuum(self) -> bool:
        try:
            with self._lock:
                if self._tx_depth:
                    return False
                self._connection().execute("VACUUM")
                return True
        except sqlite3.Error:
            LOG.warning("VACUUM не вдався", exc_info=True)
            return False

    # ── бекапи ────────────────────────────────────────────────────────────
    @staticmethod
    def _copy_snapshot(source: sqlite3.Connection, target: sqlite3.Connection) -> None:
        deadline = time.monotonic() + 120.0

        def progress(status, remaining, total):
            if status != sqlite3.SQLITE_DONE and time.monotonic() >= deadline:
                raise StoreError("NEUROMESH backup deadline exceeded")

        source.backup(target, pages=256, progress=progress, sleep=0.05)

    @staticmethod
    def _schema_objects(conn: sqlite3.Connection) -> dict:
        return {(kind, name): (table, " ".join(sql.split()) if sql else None)
                for kind, name, table, sql in conn.execute(
                    "SELECT type,name,tbl_name,sql FROM sqlite_master "
                    "WHERE substr(name,1,7) != 'sqlite_'")}

    @classmethod
    def _validate_snapshot(cls, conn: sqlite3.Connection) -> None:
        """Accept only known current-schema local backups, not arbitrary SQLite."""
        if conn.in_transaction:
            raise StoreError("Unfinished NEUROMESH snapshot transaction")
        conn.execute("PRAGMA trusted_schema=OFF")
        version = conn.execute("PRAGMA user_version").fetchone()[0]
        if version != SCHEMA_VERSION:
            raise StoreError("Unsupported NEUROMESH backup schema")
        actual = cls._schema_objects(conn)
        # Derive expected core schema from the same migration definitions.
        # A legacy installation may share its database with the embedding
        # cache. Accept only the known cache schema, not arbitrary objects.
        with closing(sqlite3.connect(":memory:")) as reference:
            for number in range(1, SCHEMA_VERSION + 1):
                for statement in MIGRATIONS[number]:
                    reference.execute(statement)
            if ("table", "embed_cache") in actual:
                reference.execute("""CREATE TABLE IF NOT EXISTS embed_cache (
                    key TEXT PRIMARY KEY,
                    model TEXT NOT NULL,
                    dim INTEGER NOT NULL,
                    vector TEXT NOT NULL,
                    created_at REAL NOT NULL
                )""")
                reference.execute(
                    "CREATE INDEX IF NOT EXISTS idx_embed_model ON embed_cache(model, dim)")
                if ("index", "idx_embed_created") in actual:
                    reference.execute(
                        "CREATE INDEX IF NOT EXISTS idx_embed_created ON embed_cache(created_at, key)")
            expected = cls._schema_objects(reference)
        if actual != expected:
            raise StoreError("Unexpected NEUROMESH backup schema objects")
        if (any(row[0] != "ok" for row in conn.execute("PRAGMA integrity_check"))
                or conn.execute("PRAGMA foreign_key_check").fetchone() is not None):
            raise StoreError("NEUROMESH backup integrity check failed")
        # FTS5's external content index can disagree with the memories table
        # even when SQLite's ordinary integrity_check succeeds.
        try:
            conn.execute("INSERT INTO memory_fts(memory_fts,rank) VALUES('integrity-check',1)")
        except sqlite3.Error as exc:
            raise StoreError("NEUROMESH FTS index integrity check failed") from exc
        finally:
            conn.rollback()

    def _idle_connection(self) -> sqlite3.Connection:
        conn = self._connection()
        if self._tx_depth or conn.in_transaction:
            raise StoreError("Cannot snapshot unfinished NEUROMESH transaction")
        return conn

    def backup(self, target: str | Path) -> Path:
        """Publish a verified new SQLite snapshot, without replacing files."""
        destination = Path(target)
        with self._lock:
            conn = self._idle_connection()
            try:
                def destination_clear():
                    return not any(Path(str(destination) + suffix).exists()
                                   or Path(str(destination) + suffix).is_symlink()
                                   for suffix in ("", "-wal", "-shm", "-journal"))
                if not destination_clear():
                    raise StoreError("Backup destination or sidecar already exists")
                # Do not create a live SQLite sidecar as a backup target.
                if destination.resolve() in {
                    Path(str(self.path) + suffix).resolve()
                    for suffix in ("", "-wal", "-shm", "-journal")
                }:
                    raise StoreError("Backup destination overlaps live database")
                destination.parent.mkdir(parents=True, exist_ok=True)
                with tempfile.TemporaryDirectory(prefix=".pcmm-backup-",
                                                 dir=destination.parent) as folder:
                    stage = Path(folder) / "snapshot.db"
                    with closing(sqlite3.connect(str(stage))) as backup_conn:
                        self._copy_snapshot(conn, backup_conn)
                        # Publish a standalone rollback-journal snapshot.
                        mode = backup_conn.execute("PRAGMA journal_mode=DELETE").fetchone()
                        if mode is None or mode[0].lower() != "delete":
                            raise StoreError("Cannot finalize standalone backup")
                        self._validate_snapshot(backup_conn)
                    # Windows FlushFileBuffers requires a writable handle.
                    with stage.open("r+b") as stream:
                        os.fsync(stream.fileno())
                    # Atomic no-replace publication on filesystems supporting
                    # hard links. No unsafe overwrite fallback.
                    if not destination_clear():
                        raise StoreError("Backup destination changed during snapshot")
                    os.link(stage, destination)
            except (OSError, sqlite3.Error) as exc:
                raise StoreError("NEUROMESH backup failed") from exc
        LOG.info("Бекап пам'яті: %s", destination)
        return destination

    def restore(self, source: str | Path) -> bool:
        """Restore a checked snapshot through SQLite, retaining a safety copy."""
        origin = Path(source)
        with self._lock:
            live = self._idle_connection()
            try:
                info = origin.lstat()
                if (not stat.S_ISREG(info.st_mode)
                        or getattr(info, "st_file_attributes", 0) & 0x400
                        or (self.path.exists() and origin.samefile(self.path))):
                    raise StoreError("Invalid NEUROMESH restore source")
                with tempfile.TemporaryDirectory(prefix=".pcmm-restore-",
                                                 dir=self.path.parent) as folder:
                    stage = Path(folder) / "snapshot.db"
                    # Include committed WAL data via Backup API, never raw copy
                    # or deletion of live sidecars. Source is opened read-only.
                    uri = origin.resolve(strict=True).as_uri() + "?mode=ro"
                    with closing(sqlite3.connect(uri, uri=True)) as source_conn, closing(
                            sqlite3.connect(str(stage))) as candidate:
                        self._copy_snapshot(source_conn, candidate)
                        self._validate_snapshot(candidate)
                        safety = self.path.with_name(
                            self.path.name + ".before-restore-" + uuid.uuid4().hex + ".db")
                        self.backup(safety)
                        self._copy_snapshot(candidate, live)
                return True
            except (OSError, sqlite3.Error) as exc:
                raise StoreError("NEUROMESH restore failed") from exc

    def free_space_gb(self) -> float:
        try:
            return shutil.disk_usage(self.path.parent).free / 1024 ** 3
        except OSError:
            return 0.0

    # ── закриття ──────────────────────────────────────────────────────────
    def close(self) -> None:
        with self._lock:
            if self._tx_depth:
                raise StoreError("Cannot close NEUROMESH during a managed transaction")
            conn = self._conn
            if conn is not None:
                try:
                    # A shutdown is not permission to commit unfinished work.
                    if conn.in_transaction:
                        conn.rollback()
                    conn.execute("PRAGMA optimize")
                except sqlite3.Error:
                    LOG.warning("NEUROMESH shutdown maintenance failed", exc_info=True)
                finally:
                    conn.close()
            self._conn = None
            self._closed = True

    def __enter__(self) -> "MemoryStore":
        return self

    def __exit__(self, *_exc: object) -> None:
        self.close()

    def __del__(self) -> None:                       # pragma: no cover
        try:
            self.close()
        except Exception:                            # noqa: BLE001
            pass


def default_db_path() -> Path:
    """Типовий шлях бази пам'яті: ``<app_data>/neuromesh/memory.db``."""
    from ..config import app_data_dir

    return app_data_dir() / "neuromesh" / "memory.db"


def backup_dir() -> Path:
    folder = default_db_path().parent / "backups"
    folder.mkdir(parents=True, exist_ok=True)
    return folder


def timestamped_backup(store: MemoryStore, *, keep: int = 8) -> Path:
    """Бекап із міткою часу + ротація старих."""
    stamp = time.strftime("%Y%m%d-%H%M%S")
    target = backup_dir() / f"memory-{stamp}-{uuid.uuid4().hex}.db"
    store.backup(target)
    # Always retain the newly published snapshot even for same-second
    # backups (UUID lexical order is not creation order).
    backups = sorted((item for item in target.parent.glob("memory-*.db")
                      if item != target and item.is_file() and not item.is_symlink()),
                     key=lambda item: (item.stat().st_mtime_ns, item.name), reverse=True)
    for stale in backups[max(0, keep - 1):] if keep > 0 else []:
        try:
            stale.unlink()
        except OSError:
            pass
    return target


__all__ = [
    "BUSY_TIMEOUT_MS",
    "MIGRATIONS",
    "MemoryStore",
    "SCHEMA_VERSION",
    "StoreError",
    "backup_dir",
    "default_db_path",
    "timestamped_backup",
]
