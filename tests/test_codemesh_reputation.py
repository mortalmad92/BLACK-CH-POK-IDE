"""Deferred tests for evidence-based provider reputation. Synthetic only."""
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path

from blackchpok_ide.codemesh_reputation import (
    ProviderIdentity, Evaluator, Benchmark, Assessment, ReputationBook,
)
from blackchpok_ide.codemesh_reputation_router import ReputationRouter
from blackchpok_ide.codemesh_execution import ExecutionPeer, select_peer
from blackchpok_ide.codemesh_wire import public_key_hex

D="a"*64
P="b"*64
M="c"*64


class ReputationTests(unittest.TestCase):
    def setUp(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        self.a=Ed25519PrivateKey.generate()
        self.b=Ed25519PrivateKey.generate()
        self.evaluators=(Evaluator(public_key_hex(self.a),"independent-a"),
                         Evaluator(public_key_hex(self.b),"independent-b"))
        self.provider=ProviderIdentity(P,"provider",M,"coder",D)
        self.benchmark=Benchmark(D,"python-small",10)
        self.now=100
        self.tmp=tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path=Path(self.tmp.name)/"reputation.sqlite"
        self.book=self.open()

    def open(self):
        return ReputationBook(self.path,scope=D,providers=(self.provider,),
                              evaluators=self.evaluators,benchmarks=(self.benchmark,),
                              clock=lambda:self.now)

    def issue(self,signer=None):
        return self.book.issue(self.provider.digest,self.benchmark.digest,
                               public_key_hex(signer or self.a))

    def assessment(self,c,signer=None,outcome="accepted"):
        signer=signer or self.a
        item=Assessment(c.digest,public_key_hex(signer),outcome,
                        10 if outcome=="accepted" else 0,10,100)
        return replace(item,signature=signer.sign(item.message()).hex())

    def score(self):
        return self.book.scores((self.provider.digest,),self.benchmark.digest)[self.provider.digest]

    def peer(self):
        return ExecutionPeer(P,"provider",("coder",),D,1,5,5,10,10000,10000,1024,5)

    def test_signed_challenge_once_and_rate_limit_after_restart(self):
        c=self.issue()
        ev=self.assessment(c)
        self.assertFalse(self.book.record(replace(ev,signature="0"*128)))
        self.assertTrue(self.book.record(ev))
        self.book=self.open()
        self.assertFalse(self.book.record(ev))
        self.assertIsNone(self.issue())
        self.assertEqual(self.score()["accepted"],1)
        self.assertLess(self.score()["quality_bp"],10000)

    def test_same_operator_and_expired_or_wrong_evaluator(self):
        other=ProviderIdentity(P,"independent-a",M,"coder",D)
        book=ReputationBook(Path(self.tmp.name)/"other.sqlite",scope=D,
            providers=(other,),evaluators=self.evaluators,benchmarks=(self.benchmark,),
            clock=lambda:self.now)
        with self.assertRaises(PermissionError):
            book.issue(other.digest,self.benchmark.digest,self.evaluators[0].key)
        c=self.issue()
        self.assertFalse(self.book.record(self.assessment(c,self.b)))
        self.now=c.deadline
        self.assertFalse(self.book.record(self.assessment(c)))

    def test_owner_busy_neutral_and_rejection_separate_from_unavailable(self):
        for outcome in ("owner_busy","rejected","unavailable","accepted","canceled"):
            c=self.issue()
            self.assertTrue(self.book.record(self.assessment(c,outcome=outcome)))
            self.now+=86400
        s=self.score()
        self.assertEqual(s["samples"],3)
        self.assertEqual(s["quality_samples"],2)
        self.assertEqual((s["accepted"],s["rejected"],s["unavailable"]),(1,1,1))

    def test_router_ignores_advertised_rating_and_respects_quarantine(self):
        router=ReputationRouter(self.book,benchmarks_by_role={"coder":self.benchmark.digest})
        self.assertEqual(router.ranked((self.peer(),),"coder"),())
        for i in range(8):
            signer=self.a if i%2==0 else self.b
            self.assertTrue(self.book.record(self.assessment(self.issue(signer),signer)))
            self.now+=86400
        ranked=router.ranked((self.peer(),),"coder")
        self.assertEqual(len(ranked),1)
        self.assertEqual(ranked[0].quality_bp,9000)
        self.assertEqual(ranked[0].execution_ms,100)
        self.assertIsNotNone(select_peer(ranked,role="coder",environment=D,
            input_bytes=10,remaining_micro=5,allowed_keys=(P,)))
        self.assertEqual(router.ranked((replace(self.peer(),operator_id="imposter"),),"coder"),())
        self.book.quarantine(self.provider.digest,"manual_review")
        self.assertEqual(router.ranked((self.peer(),),"coder"),())
        with self.assertRaises(PermissionError):
            self.book.restore(self.provider.digest)
        self.assertTrue(self.book.restore(self.provider.digest,confirmed=True))
        self.assertEqual(len(router.ranked((self.peer(),),"coder")),1)

    def test_clock_rollback_and_age_window(self):
        c=self.issue()
        self.assertTrue(self.book.record(self.assessment(c)))
        self.now=99
        with self.assertRaises(ValueError):
            self.score()
        self.now=100+31*86400
        self.assertEqual(self.score()["samples"],0)

    def test_registry_change_requires_new_scope(self):
        with self.assertRaises(ValueError):
            ReputationBook(self.path,scope=D,providers=(self.provider,),
                           evaluators=(self.evaluators[0],),benchmarks=(self.benchmark,),
                           clock=lambda:self.now)


if __name__=="__main__":
    unittest.main()
