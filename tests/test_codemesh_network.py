"""Deferred regressions for CodeMesh testnet transport and execution adapters."""
import io
import tempfile
import unittest
from dataclasses import replace
from hashlib import sha256
from pathlib import Path

from blackchpok_ide.codemesh_wire import seal, open_frame, public_key_hex
from blackchpok_ide.codemesh_transfer import TransferStore, MAX_CHUNK
from blackchpok_ide.codemesh_impact import DependencyIndex, IndexedFile, verification_plan
from blackchpok_ide.codemesh_protocol import Manifest, PieceSpec, verify_evidence
from blackchpok_ide.codemesh_verification import GateSpec, VerificationPlan, verify_piece

D = "a"*64
GATES = ("integrity","scope","functional","security")
GROUP = ("integration","regression","delivery")


class MeshNetworkTests(unittest.TestCase):
    def setUp(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        self.sender = Ed25519PrivateKey.generate()
        self.receiver = Ed25519PrivateKey.generate()
        self.a = public_key_hex(self.sender)
        self.b = public_key_hex(self.receiver)
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path = Path(self.tmp.name)/"transfer.db"
        self.store = TransferStore(self.path,manifest=D,recipient=self.b)

    def test_signed_frame_scope_expiry_and_durable_replay(self):
        header, raw = seal(self.sender,network="testnet",manifest=D,
                           recipient=self.b,kind="status",body=b"hello",now=100)
        def parse(data, now=100, manifest=D):
            return open_frame(data,network="testnet",manifest=manifest,
                              recipient=self.b,trusted_keys={self.a},now=now)
        self.assertEqual(parse(raw),(header,b"hello"))
        self.assertTrue(self.store.consume_nonce(header,100))
        again = TransferStore(self.path,manifest=D,recipient=self.b)
        self.assertFalse(again.consume_nonce(header,100))
        for data, now, manifest in ((raw,130,D),(raw,100,"b"*64),
                                     (raw.replace(b"aGVsbG8=",b"aGVsbG9="),100,D)):
            with self.assertRaises(ValueError):
                parse(data,now,manifest)

    def test_resumable_transfer_exact_hash_and_scope(self):
        first,second = b"x"*MAX_CHUNK,b"tail"
        digest = sha256(first+second).hexdigest()
        allowed = {digest}
        self.assertEqual(self.store.begin(digest,len(first+second),authorized=allowed),0)
        self.assertEqual(self.store.put(digest,0,first,sha256(first).hexdigest(),
                                         authorized=allowed),(MAX_CHUNK,False))
        self.store = TransferStore(self.path,manifest=D,recipient=self.b)
        self.assertEqual(self.store.begin(digest,len(first+second),authorized=allowed),MAX_CHUNK)
        with self.assertRaises(ValueError):
            self.store.put(digest,MAX_CHUNK,b"fail",sha256(b"fail").hexdigest(),
                           authorized=allowed)
        self.assertEqual(self.store.put(digest,MAX_CHUNK,second,sha256(second).hexdigest(),
                                         authorized=allowed),(len(first+second),True))
        self.assertEqual(self.store.complete_size((digest,),authorized=allowed),len(first+second))
        self.assertEqual(self.store.read_chunk(digest,MAX_CHUNK,authorized=allowed)[0],second)
        with self.assertRaises(PermissionError):
            self.store.read_chunk(digest,0,authorized=set())

    def test_durable_job_claim(self):
        self.assertTrue(self.store.claim_job(D,200,now=100))
        self.store = TransferStore(self.path,manifest=D,recipient=self.b)
        self.assertFalse(self.store.claim_job(D,200,now=101))
        self.assertFalse(self.store.claim_job(D,200,now=200))

    def test_dependency_impact_and_unknown_escalation(self):
        idx = DependencyIndex(D,D,True,(
            IndexedFile("a.py",D,(),("test_a",)),
            IndexedFile("b.py",D,("a.py",),("test_b",)),
            IndexedFile("c.py",D,(),("test_c",)),
        ))
        plan = verification_plan(idx,["a.py"],expected_snapshot=D)
        self.assertEqual(plan["files"],("a.py","b.py"))
        self.assertEqual(plan["tests"],("test_a","test_b"))
        self.assertEqual(plan["execution"],"remote")
        self.assertEqual(verification_plan(idx,["new.py"],expected_snapshot=D)["scope"],"full")
        self.assertEqual(verification_plan(replace(idx,complete=False),["a.py"],
                                           expected_snapshot=D)["scope"],"full")

    def test_missing_gate_blocks_and_signed_evidence_binds_exact_bytes(self):
        gates = tuple(GateSpec(name,sha256(name.encode()).hexdigest()) for name in GATES)
        plan = VerificationPlan("piece",D,gates)
        manifest = Manifest("testnet","job",D,D,D,
            (PieceSpec("piece",plan.digest,(),GATES),),GROUP,100,1000)
        body = b"candidate"
        registry = {gate.implementation:lambda subject,stop:"PASS" for gate in gates}
        def issue(reg):
            return verify_piece(manifest,plan,attempt="attempt",inputs=D,body=body,
                worker_key=self.a,signer=self.receiver,registry=reg,clock=lambda:100)
        def verify(ev):
            return verify_evidence(ev,manifest=manifest,subject="piece",attempt="attempt",
                artifact=sha256(body).hexdigest(),inputs=D,required_gates=GATES,
                trusted_keys={self.b},excluded_keys={self.a},now=100)
        # Synthetic callbacks test the adapter, NOT functional quality of code.
        self.assertTrue(verify(issue(registry)))
        registry.pop(gates[2].implementation)
        self.assertFalse(verify(issue(registry)))
        with self.assertRaises(PermissionError):
            verify_piece(manifest,plan,attempt="attempt",inputs=D,body=body,
                worker_key=self.b,signer=self.receiver,registry=registry,clock=lambda:100)


if __name__=="__main__":
    unittest.main()
