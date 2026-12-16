"""Run against the extracted independent Chain, not IDE or user wallets."""
import sys
from pathlib import Path
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from blackchpok_light import reward_binding as rb, transfer_review as tr
from transfer_ledger_review import TransferLedgerReview

class TransferReviewTests(unittest.TestCase):
    def setUp(self):
        folder=tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder=folder.name
        self.scope="a"*64
        self.sender,self.receiver,self.other=[Ed25519PrivateKey.generate() for _ in range(3)]
        self.a,self.b,self.c=[rb.address(rb.public_hex(k)) for k in (self.sender,self.receiver,self.other)]
        self.ledger=TransferLedgerReview(self.folder,scope=self.scope,genesis={self.a:1000})
        self.params=dict(scope=self.scope,recipient=self.b,amount=400,fee=10,nonce=0,issued=1,expires=10)

    def test_signed_transfer_and_exact_retry_after_restart(self):
        tx=tr.sign(self.sender,**self.params)
        result=self.ledger.submit(tx,minute=1)
        self.assertFalse(result["broadcast_allowed"])
        self.assertFalse(result["finality_verified"])
        self.assertEqual(self.ledger.balance(self.a)["balance_micro"],590)
        self.assertEqual(self.ledger.balance(self.b)["balance_micro"],400)
        reopened=TransferLedgerReview(self.folder,scope=self.scope)
        self.assertTrue(reopened.submit(tx,minute=20)["already_recorded"])
        self.assertEqual(reopened.balance(self.b)["balance_micro"],400)
        self.assertEqual(reopened.balance(self.a)["next_nonce"],1)
        with self.assertRaises(FileExistsError):
            TransferLedgerReview(self.folder,scope=self.scope,genesis={self.a:1000})
        with self.assertRaises(PermissionError):
            TransferLedgerReview(self.folder,scope="b"*64)

    def test_tamper_wrong_scope_expiry_and_insufficient_balance(self):
        tx=tr.sign(self.sender,**self.params)
        variants=[dict(tx,body=dict(tx["body"],amount=1)),
                  tr.sign(self.sender,**dict(self.params,scope="b"*64)),
                  tr.sign(self.sender,**dict(self.params,amount=1000)),
                  tr.sign(self.sender,**dict(self.params,nonce=1))]
        for bad in variants:
            with self.assertRaises(PermissionError):
                self.ledger.submit(bad,minute=1)
        with self.assertRaises(PermissionError):
            self.ledger.submit(tx,minute=10)
        self.assertEqual(self.ledger.balance(self.a)["balance_micro"],1000)
        self.assertEqual(self.ledger.balance(self.b)["balance_micro"],0)

    def test_concurrent_conflicting_nonce_only_one_debits(self):
        txs=[tr.sign(self.sender,**dict(self.params,recipient=recipient)) for recipient in (self.b,self.c)]
        def submit(tx):
            try:
                return self.ledger.submit(tx,minute=1)["status"]
            except PermissionError:
                return "REFUSED"
        with ThreadPoolExecutor(max_workers=2) as pool:
            outcomes=list(pool.map(submit,txs))
        self.assertCountEqual(outcomes,["SYNTHETIC_TRANSFER_RECORDED","REFUSED"])
        self.assertEqual(self.ledger.balance(self.a)["balance_micro"],590)
        self.assertEqual(sum(self.ledger.balance(addr)["balance_micro"] for addr in (self.b,self.c)),400)
