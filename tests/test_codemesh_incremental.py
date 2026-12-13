"""Deferred CodeMesh incremental verification regressions; synthetic only."""
import sqlite3
from contextlib import closing
import tempfile
import unittest
from dataclasses import replace
from hashlib import sha256
from pathlib import Path

from blackchpok_ide.codemesh_impact import DependencyIndex, IndexedFile, verification_plan
from blackchpok_ide.codemesh_cache import CacheProfile, PassCache, CachedGate
from blackchpok_ide.codemesh_oracle import IntegerCase, ExpressionContract, IntegerExpressionOracle
from blackchpok_ide.codemesh_protocol import Manifest, PieceSpec, Evidence, commitment
from blackchpok_ide.codemesh_verification import GateInput, GateSpec, VerificationPlan, verify_piece
from blackchpok_ide.codemesh_journal import PieceJournal
from blackchpok_ide.codemesh_wire import public_key_hex

D="a"*64
W="b"*64
GATES=("integrity","scope","functional","security")
GROUP=("integration","regression","delivery")


class IncrementalQualityTests(unittest.TestCase):
    def setUp(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        self.signer=Ed25519PrivateKey.generate()
        self.key=public_key_hex(self.signer)
        self.now=100
        self.tmp=tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root=Path(self.tmp.name)

    def test_cache_exact_input_and_nonrenewable_expiry(self):
        cache=PassCache(self.root/"cache.sqlite",manifest=D,signer=self.signer,clock=lambda:self.now)
        calls=[]
        def check(subject,context,stop):
            calls.append(subject.attempt)
            return "PASS"
        gate=CachedGate(CacheProfile("syntax",D,D,ttl=30),cache,check)
        body=b"x+1"
        context={sha256(b"fixture").hexdigest():b"fixture"}
        subject=GateInput(D,"piece","first",D,sha256(body).hexdigest(),D,body,self.key,W)
        self.assertEqual(gate(subject,context,lambda:False).expires_at,130)
        self.now=110
        self.assertEqual(gate(replace(subject,attempt="second"),context,lambda:False).expires_at,130)
        self.assertEqual(len(calls),1)
        other={sha256(b"new").hexdigest():b"new"}
        self.assertEqual(gate(subject,other,lambda:False).expires_at,140)
        self.assertEqual(len(calls),2)
        self.now=130
        self.assertEqual(gate(subject,context,lambda:False).expires_at,160)
        self.assertEqual(len(calls),3)
        with self.assertRaises(ValueError):
            CacheProfile("security",D,D)

    def test_corrupted_cache_never_supplies_pass(self):
        cache=PassCache(self.root/"cache.sqlite",manifest=D,signer=self.signer,clock=lambda:self.now)
        calls=[]
        def check(subject,context,stop):
            calls.append(1)
            return "PASS" if len(calls)==1 else "FAIL"
        gate=CachedGate(CacheProfile("functional",D,D),cache,check)
        body=b"x"
        subject=GateInput(D,"piece","first",D,sha256(body).hexdigest(),D,body,self.key,W)
        self.assertEqual(gate(subject,{},lambda:False).status,"PASS")
        with closing(sqlite3.connect(cache.path)) as db, db:
            db.execute("UPDATE passes SET signature=?",("0"*128,))
        self.assertEqual(gate(subject,{},lambda:False),"FAIL")
        self.assertEqual(len(calls),2)

    def test_oracle_rejects_wrong_result_and_unsupported_code(self):
        oracle=IntegerExpressionOracle(ExpressionContract(("x",),(
            IntegerCase((0,),1),IntegerCase((4,),5),IntegerCase((-2,),-1))))
        def run(body):
            return oracle(GateInput(D,"piece","try",D,sha256(body).hexdigest(),D,body),{},lambda:False)
        self.assertEqual(run(b"x+1"),"PASS")
        self.assertEqual(run(b"x+2"),"FAIL")
        self.assertEqual(run(b"f(x)"),"UNKNOWN")
        self.assertEqual(run(b"x**1000"),"UNKNOWN")

    def test_new_evidence_does_not_extend_cached_expiration(self):
        profile=CacheProfile("functional",D,D,ttl=30)
        plan=VerificationPlan("piece",D,tuple(GateSpec(g,profile.implementation if g=="functional"
                    else sha256(g.encode()).hexdigest()) for g in GATES))
        manifest=Manifest("testnet","job",D,D,D,(
            PieceSpec("piece",plan.digest,(),GATES),),GROUP,100,1000)
        cache=PassCache(self.root/"cache.sqlite",manifest=manifest.digest,signer=self.signer,
                        clock=lambda:self.now)
        cached=CachedGate(profile,cache,lambda subject,context,stop:"PASS")
        registry={g.implementation:lambda subject,stop:"PASS" for g in plan.gates}
        registry[profile.implementation]=lambda subject,stop:cached(subject,{},stop)
        def issue(attempt):
            return verify_piece(manifest,plan,attempt=attempt,inputs=D,body=b"x",
                worker_key=W,signer=self.signer,registry=registry,clock=lambda:self.now)
        self.assertEqual(issue("first").expires_at,130)
        self.now=110
        self.assertEqual(issue("second").expires_at,130)

    def test_expired_piece_retained_but_requires_new_exact_evidence(self):
        policy=commitment("journal-policy",[[self.key],[D]])
        manifest=Manifest("testnet","job",D,D,policy,(
            PieceSpec("a",D,(),GATES),PieceSpec("b",D,("a",),GATES),
            PieceSpec("unrelated",D,(),GATES)),GROUP,100,1000)
        journal=PieceJournal(self.root/"journal.sqlite",manifest,trusted_keys=(self.key,),
                            allowed_environments=(D,),clock=lambda:self.now,storage_key=b"k"*32)
        def evidence(lease,body,until):
            ev=Evidence(manifest.digest,lease["piece_id"],lease["attempt_id"],
                        sha256(body).hexdigest(),lease["input_digest"],D,self.key,
                        tuple((g,"PASS") for g in GATES),until,"")
            return replace(ev,signature=self.signer.sign(ev.message()).hex())
        a=journal.lease("a",W)
        self.assertTrue(journal.accept("a",a["attempt_id"],b"a",evidence(a,b"a",120)))
        b=journal.lease("b",W)
        self.assertTrue(journal.accept("b",b["attempt_id"],b"b",evidence(b,b"b",160)))
        u=journal.lease("unrelated",W)
        self.assertTrue(journal.accept("unrelated",u["attempt_id"],b"u",evidence(u,b"u",160)))
        self.now=120
        self.assertIsNone(journal.verified_blob("a"))
        self.assertIsNone(journal.verified_blob("b"))
        self.assertEqual(journal.verified_blob("unrelated"),b"u")
        old=journal.refresh_candidate("a")
        self.assertEqual(old["body"],b"a")
        fresh=journal.lease("a",W,reuse_attempt=old["source_attempt"])
        self.assertNotEqual(fresh["attempt_id"],a["attempt_id"])
        self.assertEqual(fresh["reuse_digest"],sha256(b"a").hexdigest())
        self.assertFalse(journal.accept("a",fresh["attempt_id"],b"changed",
                                       evidence(fresh,b"changed",180)))
        self.assertTrue(journal.accept("a",fresh["attempt_id"],b"a",evidence(fresh,b"a",180)))
        self.assertEqual(journal.verified_blob("a"),b"a")
        self.assertIsNone(journal.refresh_candidate("b"))
        self.assertIn("b",journal.ready())



class ImpactGateTests(unittest.TestCase):
    def test_path_critical_reverse_dependencies_escalate(self):
        for critical in ("wallet/sign.py", "SECURITY/check.py", "config/requirements-dev.txt",
                         "db/schema.sql", "package-lock.json"):
            for transitive in (False, True):
                with self.subTest(critical=critical, transitive=transitive):
                    files = [IndexedFile("src/shared.py", D, (), ("shared-test",))]
                    parent = "src/shared.py"
                    if transitive:
                        files.append(IndexedFile("src/adapter.py", D, (parent,), ("adapter-test",)))
                        parent = "src/adapter.py"
                    files.append(IndexedFile(critical, D, (parent,), ("critical-test",)))
                    index = DependencyIndex(D, W, True, tuple(files))
                    self.assertEqual(verification_plan(index, ["src/shared.py"], expected_snapshot=D),
                        {"scope": "full", "reason": "critical_dependency", "files": (), "tests": (),
                         "required_gates": GATES+("integration", "regression", "build"),
                         "execution": "remote", "accepted": False})

    def test_unrelated_critical_path_preserves_targeted_plan(self):
        index = DependencyIndex(D, W, True, (
            IndexedFile("src/shared.py", D, (), ("shared-test",)),
            IndexedFile("src/adapter.py", D, ("src/shared.py",), ("adapter-test",)),
            IndexedFile("wallet/sign.py", D, (), ("critical-test",)),
        ))
        self.assertEqual(verification_plan(index, ["src/shared.py"], expected_snapshot=D),
            {"scope": "targeted", "reason": "known_impact",
             "files": ("src/adapter.py", "src/shared.py"), "tests": ("adapter-test", "shared-test"),
             "required_gates": GATES+("targeted_tests", "contract_tests", "integration"),
             "execution": "remote", "accepted": False})
        self.assertEqual(verification_plan(index, ["wallet/sign.py"], expected_snapshot=D)["reason"],
                         "unknown_or_critical_impact")

    def test_unknown_stale_and_budget_still_require_full_gates(self):
        files = (IndexedFile("src/shared.py", D, (), ("shared-test",)),
                 IndexedFile("src/adapter.py", D, ("src/shared.py",), (), risk="unknown"))
        index = DependencyIndex(D, W, True, files)
        for candidate, snapshot, limit, reason in (
                (index, D, 2, "critical_dependency"),
                (index, D, 1, "impact_scope_exceeds_budget"),
                (index, W, 2, "index_unavailable_or_stale"),
                (DependencyIndex(D, W, False, files), D, 2, "index_unavailable_or_stale")):
            with self.subTest(reason=reason):
                plan = verification_plan(candidate, ["src/shared.py"], expected_snapshot=snapshot,
                                         max_scope=limit)
                self.assertEqual(plan["scope"], "full")
                self.assertEqual(plan["reason"], reason)
                self.assertEqual(plan["required_gates"], GATES+("integration", "regression", "build"))
                self.assertEqual(plan["execution"], "remote")
                self.assertIs(plan["accepted"], False)


if __name__=="__main__":
    unittest.main()
