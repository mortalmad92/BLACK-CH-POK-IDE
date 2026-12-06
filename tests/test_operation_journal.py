"""Synthetic regressions for durable local operation receipts."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import sqlite3
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from uuid import uuid4

from blackchpok_ide.operation_journal import OperationJournal, Summary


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


if __name__ == "__main__":
    unittest.main()
