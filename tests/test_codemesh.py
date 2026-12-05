"""Regression cases for CodeMesh review primitives; not a live-network test."""
import tempfile
import unittest
from dataclasses import replace
from hashlib import sha256
from pathlib import Path

from blackchpok_ide.codemesh_protocol import (
    Evidence, Manifest, PieceSpec, blob_digest, commitment, merkle_root,
    execution_location, topological_order,
)
from blackchpok_ide.codemesh_journal import PieceJournal
from blackchpok_ide.codemesh_execution import ExecutionPeer, select_peer, plan_request
from blackchpok_ide.codemesh_assembly import ByteEdit, assemble_file

D = "a" * 64
WORKER = "b" * 64
ASSEMBLER = "c" * 64
GATES = ("integrity", "scope", "functional", "security")
GROUP = ("integration", "regression", "delivery")


class CodeMeshTests(unittest.TestCase):
    def setUp(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from cryptography.hazmat.primitives import serialization
        self.signer = Ed25519PrivateKey.generate()
        self.verifier = self.signer.public_key().public_bytes(
            serialization.Encoding.Raw, serialization.PublicFormat.Raw).hex()
        self.now = 100
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path = Path(self.tmp.name) / "pieces.sqlite"
        policy = commitment("journal-policy", [[self.verifier], [D]])
        self.manifest = Manifest("testnet", "job1", D, D, policy, (
            PieceSpec("first", D, (), GATES),
            PieceSpec("second", D, ("first",), GATES),
        ), GROUP, 100, 1000, attempts=2)
        self.journal = self.open_journal()

    def open_journal(self):
        return PieceJournal(self.path, self.manifest,
                            trusted_keys=[self.verifier], allowed_environments=[D],
                            clock=lambda: self.now)

    def evidence(self, subject, attempt, artifact, inputs, gates):
        ev = Evidence(self.manifest.digest, subject, attempt, artifact,
                      inputs, D, self.verifier, tuple((g, "PASS") for g in gates),
                      900, "")
        return replace(ev, signature=self.signer.sign(ev.message()).hex())

    def accept(self, key, blob):
        lease = self.journal.lease(key, WORKER)
        ev = self.evidence(key, lease["attempt_id"], blob_digest(blob),
                           lease["input_digest"], GATES)
        self.assertTrue(self.journal.accept(key, lease["attempt_id"], blob, ev))
        return lease, ev

    def test_dependency_resume_and_group_preview(self):
        self.assertEqual(self.journal.ready(), ("first",))
        self.accept("first", b"first")
        self.journal = self.open_journal()
        self.assertEqual(self.journal.ready(), ("second",))
        self.accept("second", b"second")
        request = self.journal.assembly_request(ASSEMBLER)
        ev = self.evidence("group", request["attempt_id"], D,
                           request["piece_root"], GROUP)
        preview = self.journal.group_preview(D, ev, 80)
        self.assertTrue(preview["evidence_accepted"])
        self.assertEqual(preview["estimated_accepted_micro"], 80)
        self.assertFalse(preview["spend_authorized"])
        self.assertEqual(self.journal.group_preview("e"*64, ev, 80)
                         ["estimated_accepted_micro"], 0)
        self.journal.cancel()
        self.assertEqual(self.journal.group_preview(D, ev, 80)
                         ["estimated_accepted_micro"], 0)

    def test_late_attempt_and_changed_blob_are_rejected(self):
        lease = self.journal.lease("first", WORKER, ttl=2)
        ev = self.evidence("first", lease["attempt_id"], blob_digest(b"ok"),
                           lease["input_digest"], GATES)
        self.assertFalse(self.journal.accept("first", lease["attempt_id"], b"bad", ev))
        self.now += 2
        self.assertFalse(self.journal.accept("first", lease["attempt_id"], b"ok", ev))
        current = self.journal.lease("first", WORKER)
        self.assertNotEqual(current["attempt_id"], lease["attempt_id"])
        self.assertTrue(self.journal.fail("first", current["attempt_id"], "failed"))
        self.assertEqual(self.journal.ready(), ())

    def test_worker_cannot_attest_own_piece(self):
        lease = self.journal.lease("first", self.verifier)
        ev = self.evidence("first", lease["attempt_id"], blob_digest(b"ok"),
                           lease["input_digest"], GATES)
        self.assertFalse(self.journal.accept("first", lease["attempt_id"], b"ok", ev))

    def test_missing_gate_and_invalid_signature(self):
        lease = self.journal.lease("first", WORKER)
        ev = self.evidence("first", lease["attempt_id"], blob_digest(b"ok"),
                           lease["input_digest"], GATES[:-1])
        self.assertFalse(self.journal.accept("first", lease["attempt_id"], b"ok", ev))
        ev = self.evidence("first", lease["attempt_id"], blob_digest(b"ok"),
                           lease["input_digest"], GATES)
        self.assertFalse(self.journal.accept("first", lease["attempt_id"], b"ok",
                                            replace(ev, signature="0"*128)))

    def test_dag_and_merkle(self):
        with self.assertRaises(ValueError):
            topological_order((PieceSpec("a", D, ("b",), GATES),
                               PieceSpec("b", D, ("a",), GATES)))
        entries = [("a", D, D), ("b", WORKER, D)]
        self.assertEqual(merkle_root(entries), merkle_root(entries[::-1]))
        self.assertNotEqual(merkle_root(entries), merkle_root([("a", D, D)]))

    def test_thin_client_and_peer_budget(self):
        self.assertEqual(execution_location("network", "builder",
                                           local_authorized=True), "remote")
        peer = ExecutionPeer(WORKER, "operator", ("coder",), D, 1, 5, 10, 20,
                             9900, 9900, 1024, 40)
        self.assertIsNone(select_peer([peer], role="coder", environment=D,
                                      input_bytes=20, remaining_micro=39,
                                      allowed_keys=[WORKER]))
        self.assertEqual(select_peer([peer], role="coder", environment=D,
                                    input_bytes=20, remaining_micro=40,
                                    allowed_keys=[WORKER]), peer)
        lease = self.journal.lease("first", WORKER)
        req = plan_request(self.manifest, lease, peer, role="coder",
                           blob_digests=(D,), input_bytes=20, now=self.now,
                           remaining_micro=40)
        self.assertEqual(req.peer_key, WORKER)
        with self.assertRaises(ValueError):
            plan_request(self.manifest, lease, replace(peer, key=ASSEMBLER),
                         role="coder", blob_digests=(D,), input_bytes=20,
                         now=self.now, remaining_micro=40)

    def test_non_overlapping_assembly_and_preimage(self):
        base = b"abcdef"
        h = lambda b: sha256(b).hexdigest()
        a = ByteEdit("first", "src/a.py", h(base), 0, 2, h(b"ab"), b"AB")
        b = ByteEdit("second", "src/a.py", h(base), 4, 6, h(b"ef"), b"EF")
        self.assertEqual(assemble_file("src/a.py", base, [b,a],
                                       allowed_pieces=("first","second")), b"ABcdEF")
        with self.assertRaises(ValueError):
            assemble_file("src/a.py", base, [a, replace(b, start=1, preimage_digest=h(b"bcdef"))],
                          allowed_pieces=("first","second"))
        with self.assertRaises(ValueError):
            assemble_file("src/a.py", base, [replace(a, preimage_digest=D)],
                          allowed_pieces=("first",))


if __name__ == "__main__":
    unittest.main()
