"""Disposable SQLite regressions for NEUROMESH durability."""
import sqlite3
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
        with sqlite3.connect(self.path) as reader:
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
        with sqlite3.connect(self.path) as reader:
            self.assertEqual(reader.execute("SELECT key FROM stats").fetchall(), [])

    def test_failed_migration_rolls_back_schema_and_version(self):
        self.store.close()
        other = self.path.with_name("broken.db")
        with patch.dict(MIGRATIONS, {1: ("CREATE TABLE transient (value INTEGER)",
                                       "INVALID SQL")}, clear=False):
            with self.assertRaises(StoreError):
                MemoryStore(other)
        with sqlite3.connect(other) as reader:
            self.assertEqual(reader.execute("PRAGMA user_version").fetchone()[0], 0)
            self.assertIsNone(reader.execute(
                "SELECT name FROM sqlite_master WHERE name='transient'").fetchone())

    def test_newer_schema_is_not_silently_opened(self):
        self.store.close()
        with sqlite3.connect(self.path) as conn:
            conn.execute(f"PRAGMA user_version={SCHEMA_VERSION+1}")
        with self.assertRaises(StoreError):
            MemoryStore(self.path)
        with sqlite3.connect(self.path) as reader:
            self.assertEqual(reader.execute("PRAGMA user_version").fetchone()[0],
                             SCHEMA_VERSION+1)


if __name__ == "__main__":
    unittest.main()
