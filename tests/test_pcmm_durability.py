"""Disposable SQLite regressions for NEUROMESH durability."""
import sqlite3
from contextlib import closing
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from blackchpok_ide.pcmm.store import MemoryStore, StoreError, MIGRATIONS, SCHEMA_VERSION


class MemoryStoreDurabilityTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.path = Path(folder.name) / "memory.db"
        self.store = MemoryStore(self.path)
        self.addCleanup(self.store.close)

    def test_outer_rollback_does_not_commit_nested_success(self):
        with self.assertRaises(ValueError):
            with self.store.transaction() as conn:
                conn.execute("INSERT INTO stats VALUES ('outer',1,1)")
                with self.store.transaction() as nested:
                    nested.execute("INSERT INTO stats VALUES ('inner',2,2)")
                raise ValueError("fixture")
        self.assertEqual(self.store.query("SELECT key FROM stats"), [])
        with closing(sqlite3.connect(self.path)) as reader:
            self.assertEqual(reader.execute("SELECT key FROM stats").fetchall(), [])

    def test_nested_failure_can_be_caught_without_losing_outer_work(self):
        with self.store.transaction() as conn:
            conn.execute("INSERT INTO stats VALUES ('outer',1,1)")
            with self.assertRaises(ValueError):
                with self.store.transaction() as nested:
                    nested.execute("INSERT INTO stats VALUES ('inner',2,2)")
                    raise ValueError("fixture")
            conn.execute("INSERT INTO stats VALUES ('last',3,3)")
        self.assertEqual([r[0] for r in self.store.query("SELECT key FROM stats ORDER BY key")],
                         ["last", "outer"])

    def test_close_rejects_active_transaction_and_rolls_back_unmanaged_write(self):
        with self.store.transaction():
            with self.assertRaises(StoreError):
                self.store.close()
        self.store.execute("INSERT INTO stats VALUES ('uncommitted',1,1)")
        self.store.close()
        with closing(sqlite3.connect(self.path)) as reader:
            self.assertEqual(reader.execute("SELECT key FROM stats").fetchall(), [])

    def test_failed_migration_rolls_back_schema_and_version(self):
        self.store.close()
        other = self.path.with_name("broken.db")
        with patch.dict(MIGRATIONS, {1: ("CREATE TABLE transient (value INTEGER)",
                                       "INVALID SQL")}, clear=False):
            with self.assertRaises(StoreError):
                MemoryStore(other)
        with closing(sqlite3.connect(other)) as reader:
            self.assertEqual(reader.execute("PRAGMA user_version").fetchone()[0], 0)
            self.assertIsNone(reader.execute(
                "SELECT name FROM sqlite_master WHERE name='transient'").fetchone())

    def test_backup_never_overwrites_existing_or_live_files(self):
        target = self.path.with_name("saved.db")
        target.write_bytes(b"existing backup")
        for path in (target, self.path, Path(str(self.path) + "-journal")):
            with self.subTest(path=path.name), self.assertRaises(StoreError):
                self.store.backup(path)
        self.assertEqual(target.read_bytes(), b"existing backup")
        self.assertEqual(self.store.version, SCHEMA_VERSION)

    def test_backup_and_restore_include_committed_wal_records(self):
        with self.store.transaction() as conn:
            conn.execute("INSERT INTO stats VALUES ('saved',1,1)")
        target = self.store.backup(self.path.with_name("saved.db"))
        with self.store.transaction() as conn:
            conn.execute("INSERT INTO stats VALUES ('later',2,2)")
        self.assertTrue(self.store.restore(target))
        self.assertEqual([r[0] for r in self.store.query("SELECT key FROM stats")], ["saved"])
        safety = list(self.path.parent.glob("memory.db.before-restore-*.db"))
        self.assertEqual(len(safety), 1)
        with closing(sqlite3.connect(safety[0])) as reader:
            self.assertEqual(reader.execute("SELECT key FROM stats ORDER BY key").fetchall(),
                             [("later",), ("saved",)])

    def test_restore_rejects_unrelated_database_without_modifying_live(self):
        other = self.path.with_name("unrelated.db")
        with closing(sqlite3.connect(other)) as conn:
            conn.execute(f"PRAGMA user_version={SCHEMA_VERSION}")
            conn.execute("CREATE TABLE unrelated(value INTEGER)")
            conn.commit()
        with self.store.transaction() as conn:
            conn.execute("INSERT INTO stats VALUES ('keep',1,1)")
        with self.assertRaises(StoreError):
            self.store.restore(other)
        self.assertEqual(self.store.one("SELECT key FROM stats")[0], "keep")
        self.assertEqual(list(self.path.parent.glob("*.before-restore-*.db")), [])

    def test_snapshot_operations_refuse_active_transaction(self):
        with self.store.transaction():
            with self.assertRaises(StoreError):
                self.store.backup(self.path.with_name("saved.db"))
            with self.assertRaises(StoreError):
                self.store.restore(self.path)
        self.assertFalse(self.path.with_name("saved.db").exists())

    def test_newer_schema_is_not_silently_opened(self):
        self.store.close()
        with closing(sqlite3.connect(self.path)) as conn, conn:
            conn.execute(f"PRAGMA user_version={SCHEMA_VERSION+1}")
        with self.assertRaises(StoreError):
            MemoryStore(self.path)
        with closing(sqlite3.connect(self.path)) as reader:
            self.assertEqual(reader.execute("PRAGMA user_version").fetchone()[0],
                             SCHEMA_VERSION+1)


if __name__ == "__main__":
    unittest.main()
