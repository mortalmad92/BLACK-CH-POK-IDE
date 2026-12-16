"""Synthetic regressions for durable local operation receipts."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from uuid import uuid4

from blackchpok_ide.operation_journal import OperationJournal, Receipt, Summary


class OperationJournalTests(unittest.TestCase):
    def setUp(self):
        self.folder = TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        self.path = Path(self.folder.name) / "receipts.sqlite"
        self.scope, self.op, self.binding = (uuid4().hex for _ in range(3))
        self.journal = OperationJournal(self.path, self.scope, create=True)

    def reopen(self):
        return OperationJournal(self.path, self.scope)

    def test_interrupted_claim_is_not_reissued_after_reopen(self):
        first = self.journal.begin(self.op, self.binding)
        self.assertTrue(first.acquired)
        second = self.reopen().begin(self.op, self.binding)
        self.assertFalse(second.acquired)
        self.assertEqual(second.state, "pending")
        self.assertEqual(self.reopen().summary(), Summary(pending=1))

    def test_confirmed_receipt_survives_and_is_never_reissued(self):
        claim = self.journal.begin(self.op, self.binding)
        self.assertTrue(self.journal.finish(self.op, claim.token, evidence_id=uuid4().hex))
        second = self.reopen().begin(self.op, self.binding)
        self.assertEqual(second.state, "confirmed")
        self.assertFalse(second.acquired)
        self.assertFalse(self.reopen().finish(self.op, claim.token))
        self.assertEqual(self.reopen().summary(), Summary(confirmed=1))

    def test_uncertain_and_wrong_token_cannot_replay_or_overwrite(self):
        claim = self.journal.begin(self.op, self.binding)
        self.assertFalse(self.journal.finish(self.op, uuid4().hex, evidence_id=uuid4().hex))
        self.assertTrue(self.journal.finish(self.op, claim.token))
        self.assertFalse(self.journal.finish(self.op, claim.token, evidence_id=uuid4().hex))
        second = self.reopen().begin(self.op, self.binding)
        self.assertEqual(second.state, "uncertain")
        self.assertFalse(second.acquired)
        self.assertEqual(self.reopen().summary(), Summary(uncertain=1))

    def test_concurrent_claim_has_one_owner(self):
        with ThreadPoolExecutor(max_workers=4) as pool:
            results = list(pool.map(lambda _: self.reopen().begin(self.op, self.binding), range(8)))
        self.assertEqual(sum(c.acquired for c in results), 1)
        self.assertEqual(self.reopen().summary(), Summary(pending=1))

    def test_busy_begin_is_retried_without_replaying_body(self):
        real_connect = sqlite3.connect
        attempts = []
        class Connection(sqlite3.Connection):
            def execute(self, sql, *args):
                if sql == "BEGIN IMMEDIATE":
                    attempts.append(sql)
                    if len(attempts) < 3:
                        exc = sqlite3.OperationalError("database is locked")
                        exc.sqlite_errorcode = sqlite3.SQLITE_BUSY
                        raise exc
                return super().execute(sql, *args)
        def connect(*args, **kwargs):
            return real_connect(*args, factory=Connection, **kwargs)
        with patch("blackchpok_ide.operation_journal.sqlite3.connect", side_effect=connect), patch("blackchpok_ide.operation_journal.time.sleep") as sleep:
            claim = self.journal.begin(self.op, self.binding)
        self.assertTrue(claim.acquired)
        self.assertEqual(len(attempts), 3)
        self.assertEqual(sleep.call_count, 2)
        self.assertEqual(self.reopen().summary(), Summary(pending=1))
        self.assertFalse(self.reopen().begin(self.op, self.binding).acquired)

    def test_busy_exhaustion_and_nonbusy_error_leave_no_claim(self):
        real_connect = sqlite3.connect
        for code, expected in ((sqlite3.SQLITE_BUSY, 3), (sqlite3.SQLITE_IOERR, 1)):
            with self.subTest(code=code):
                attempts = []
                class Connection(sqlite3.Connection):
                    def execute(self, sql, *args):
                        if sql == "BEGIN IMMEDIATE":
                            attempts.append(sql)
                            exc = sqlite3.OperationalError("synthetic failure")
                            exc.sqlite_errorcode = code
                            raise exc
                        return super().execute(sql, *args)
                def connect(*args, **kwargs):
                    return real_connect(*args, factory=Connection, **kwargs)
                with patch("blackchpok_ide.operation_journal.sqlite3.connect", side_effect=connect), patch("blackchpok_ide.operation_journal.time.sleep"):
                    with self.assertRaises(sqlite3.OperationalError):
                        self.journal.begin(self.op, self.binding)
                self.assertEqual(len(attempts), expected)
                self.assertEqual(self.reopen().summary(), Summary())

    def test_scope_binding_and_missing_journal_fail_closed(self):
        self.journal.begin(self.op, self.binding)
        with self.assertRaises(ValueError):
            OperationJournal(self.path, uuid4().hex)
        with self.assertRaises(ValueError):
            self.journal.begin(self.op, uuid4().hex)
        with self.assertRaises(FileExistsError):
            OperationJournal(self.path, self.scope, create=True)
        missing = self.path.with_name("missing.sqlite")
        with self.assertRaises(sqlite3.Error):
            OperationJournal(missing, self.scope)
        self.assertFalse(missing.exists())

    def test_capacity_and_raw_inputs_refused(self):
        with self.assertRaises(ValueError):
            self.journal.begin(self.op, "private/file.py")
        with patch("blackchpok_ide.operation_journal.MAX_OPERATIONS", 1):
            self.journal.begin(self.op, self.binding)
            with self.assertRaises(RuntimeError):
                self.journal.begin(uuid4().hex, uuid4().hex)
            self.assertFalse(self.journal.begin(self.op, self.binding).acquired)
        self.assertEqual(self.journal.summary(), Summary(pending=1))


    def test_receipt_lookup_never_claims_or_returns_token(self):
        self.assertIsNone(self.journal.read_receipt(self.op, self.binding))
        self.assertEqual(self.journal.summary(), Summary())
        claim = self.journal.begin(self.op, self.binding)
        self.assertTrue(claim.acquired)
        receipt = self.reopen().read_receipt(self.op, self.binding)
        self.assertEqual(receipt, Receipt("pending"))
        self.assertFalse(hasattr(receipt, "token"))
        with self.assertRaises(ValueError):
            self.reopen().read_receipt(self.op, uuid4().hex)
        self.assertTrue(self.journal.finish(self.op, claim.token))
        self.assertEqual(self.reopen().read_receipt(self.op, self.binding), Receipt("uncertain"))
        self.assertEqual(self.journal.summary(), Summary(uncertain=1))

    def test_confirmed_evidence_reference_is_exact_and_immutable(self):
        evidence = uuid4().hex
        claim = self.journal.begin(self.op, self.binding)
        self.assertTrue(self.journal.finish(self.op, claim.token, evidence_id=evidence))
        self.assertFalse(self.reopen().finish(self.op, claim.token, evidence_id=uuid4().hex))
        self.assertEqual(self.reopen().read_receipt(self.op, self.binding), Receipt("confirmed", evidence))
        self.assertFalse(self.reopen().begin(self.op, self.binding).acquired)
        # A locally damaged evidence reference must not look confirmed.
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("UPDATE operations SET evidence=? WHERE id=?", ("invalid", self.op))
        for method in (self.reopen().read_receipt, self.reopen().begin):
            with self.assertRaises(ValueError):
                method(self.op, self.binding)

    @unittest.skipUnless(os.name == "posix", "POSIX mode bits; Windows ACLs are caller-owned")
    def test_new_journal_private_and_permissive_existing_file_refused(self):
        self.assertEqual(self.path.stat().st_mode & 0o777, 0o600)
        self.path.chmod(0o644)
        with self.assertRaises(PermissionError):
            self.reopen()
        with self.assertRaises(PermissionError):
            self.journal.begin(self.op, self.binding)
        self.assertEqual(self.path.stat().st_mode & 0o777, 0o644)

    def test_hard_link_refused_without_changing_original(self):
        alias = self.path.with_name("alias.sqlite")
        try:
            os.link(self.path, alias)
        except (OSError, NotImplementedError) as exc:
            self.skipTest(f"Hard links unavailable: {type(exc).__name__}")
        with self.assertRaises(PermissionError):
            OperationJournal(alias, self.scope)
        with self.assertRaises(PermissionError):
            self.journal.begin(self.op, self.binding)
        alias.unlink()
        self.assertEqual(self.reopen().summary(), Summary())

    def test_symlink_and_directory_refused(self):
        with self.assertRaises(PermissionError):
            OperationJournal(self.path.parent, self.scope)
        alias = self.path.with_name("symlink.sqlite")
        try:
            alias.symlink_to(self.path)
        except (OSError, NotImplementedError) as exc:
            self.skipTest(f"Symlinks unavailable: {type(exc).__name__}")
        with self.assertRaises(PermissionError):
            OperationJournal(alias, self.scope)
        self.assertEqual(self.reopen().summary(), Summary())

    def test_existing_instance_refuses_replaced_same_scope_database(self):
        self.assertTrue(self.journal.begin(self.op, self.binding).acquired)
        replacement = self.path.with_name("replacement.sqlite")
        OperationJournal(replacement, self.scope, create=True)
        os.replace(replacement, self.path)
        for method in (self.journal.begin, self.journal.read_receipt):
            with self.assertRaises(PermissionError):
                method(self.op, self.binding)
        # A new instance cannot detect rollback without a separately pinned
        # identity. This test checks containment of the existing instance only.
        self.assertEqual(self.reopen().summary(), Summary())

    def test_process_exit_preserves_claim_and_recorded_evidence(self):
        script = """
import os
import sys
from pathlib import Path
from blackchpok_ide.operation_journal import OperationJournal
path, scope, op, binding, evidence = sys.argv[1:]
journal = OperationJournal(Path(path), scope)
claim = journal.begin(op, binding)
if not claim.acquired:
    raise RuntimeError("claim unavailable")
if evidence and not journal.finish(op, claim.token, evidence_id=evidence):
    raise RuntimeError("finish unavailable")
os._exit(23)
"""
        for evidence in ("", uuid4().hex):
            with self.subTest(confirmed=bool(evidence)):
                op = uuid4().hex
                result = subprocess.run(
                    [sys.executable, "-c", script, str(self.path), self.scope,
                     op, self.binding, evidence], timeout=15, capture_output=True)
                self.assertEqual(result.returncode, 23, result.stderr.decode(errors="replace"))
                state = "confirmed" if evidence else "pending"
                self.assertEqual(self.reopen().read_receipt(op, self.binding), Receipt(state, evidence or None))
                duplicate = self.reopen().begin(op, self.binding)
                self.assertFalse(duplicate.acquired)
                self.assertEqual(duplicate.state, state)
        self.assertEqual(self.reopen().summary(), Summary(pending=1, confirmed=1))


if __name__ == "__main__":
    unittest.main()
