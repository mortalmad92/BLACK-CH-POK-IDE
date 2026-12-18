"""Regression cases for CodeMesh review primitives; not a live-network test."""
from contextlib import closing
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
from blackchpok_ide.codemesh_delivery import (
    ChangedFile, DeliveryManifest, EditorFileState, preflight_delivery,
    revalidate_preflight, EditScope, ScopeContract, prepare_delivery,
    prepare_recovery, assess_recovery,
)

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

    def test_durable_journal_clock_refuses_rollback_after_reopen(self):
        self.assertIsNotNone(self.journal.lease("first", WORKER, ttl=10))
        self.now = 200
        self.assertEqual(self.journal.active_leases(), ())
        self.now = 101
        reopened = self.open_journal()
        with self.assertRaises(PermissionError):
            reopened.lease("first", WORKER)
        self.now = 200
        self.assertIsNotNone(reopened.lease("first", WORKER))

    def test_journal_rejects_invalid_clock_type(self):
        self.now = True
        with self.assertRaises(PermissionError):
            self.journal.ready()

    def test_persisted_coordinator_request_requires_exact_canonical_object(self):
        from dataclasses import asdict
        from blackchpok_ide.codemesh_coordinator import _decode_request
        from blackchpok_ide.codemesh_execution import RemoteRequest
        from blackchpok_ide.codemesh_protocol import canonical
        request = RemoteRequest(self.manifest.digest,"first","attempt",D,"coder",
                                WORKER,D,(D,),1,0,200)
        raw = canonical(asdict(request))
        self.assertEqual(_decode_request(raw), request)
        for malformed in (raw+b" ", b'{"blob_digests":"invalid"}',
                          b'{"blob_digests":[],"blob_digests":[]}', []):
            with self.assertRaises((ValueError,TypeError)):
                _decode_request(malformed)

    def test_local_cancellation_remains_visible_during_clock_fault(self):
        self.assertIsNotNone(self.journal.lease("first", WORKER))
        self.now = 99
        self.journal.cancel()
        report = self.journal.progress()
        self.assertTrue(report["canceled"])
        self.assertFalse(report["spend_authorized"])

    def test_coordinator_preserves_unconfirmed_cancel_across_reopen(self):
        from dataclasses import asdict
        from unittest.mock import Mock
        from blackchpok_ide.codemesh_coordinator import MeshCoordinator
        from blackchpok_ide.codemesh_execution import RemoteRequest
        from blackchpok_ide.codemesh_protocol import canonical
        lease = self.journal.lease("first", WORKER)
        attempt = lease["attempt_id"]
        request = RemoteRequest(self.manifest.digest,"first",attempt,
                                lease["input_digest"],"coder",WORKER,D,
                                (D,),1,0,lease["expires_at"])
        client = Mock()
        client.cancel.side_effect = [
            {"job":request.digest,"state":"failed","payment_authorized":False},
            {"job":request.digest,"state":"acknowledged","payment_authorized":False},
        ]
        def coordinator():
            return MeshCoordinator(Path(self.tmp.name)/"coordinator.db",self.open_journal(),
                inputs=lambda piece:(b"synthetic",),peers=lambda:(),
                client_for=lambda req:client,allowed_keys=(WORKER,),
                environment=D,clock=lambda:self.now)
        first = coordinator()
        with first._db() as db:
            db.execute("INSERT INTO attempts VALUES (?,?,?,?,?,?,NULL,NULL)",
                       (attempt,"first","code_poll",
                        first._pack("coder",attempt,canonical(asdict(request))),b"{}",0))
        self.assertEqual(first.cancel(),1)
        self.assertFalse(first._set(attempt,"code_poll"))
        self.assertEqual(first.progress()["remote_cancel_unconfirmed"],1)
        reopened = coordinator()
        self.now = 99
        self.assertEqual(reopened.tick(),"paused")
        self.assertEqual(reopened.progress()["remote_cancel_unconfirmed"],1)
        self.assertEqual(reopened.cancel(),0)
        self.assertEqual(reopened.progress()["remote_cancel_unconfirmed"],0)
        self.assertEqual(client.cancel.call_count,2)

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



class DeliveryPreflightTests(unittest.TestCase):
    def fixture(self, paths=("src/a.py", "src/b.py")):
        current = {p: ("before " + p).encode() for p in paths}
        bodies = {p: ("after " + p).encode() for p in paths}
        h = lambda value: sha256(value).hexdigest()
        files = tuple(ChangedFile(p, h(current[p]), h(bodies[p]), len(bodies[p]))
                      for p in sorted(paths))
        delivery = DeliveryManifest(D, WORKER, ASSEMBLER, files)
        staged = {h(body): body for body in bodies.values()}
        editor = {p: EditorFileState(False) for p in paths}
        return delivery, current, staged, editor

    def check(self, delivery, current, staged, editor, **kwargs):
        args = dict(expected_delivery_digest=delivery.digest,
                    allowed_paths=tuple(f.path for f in delivery.files),
                    read_current=current.get, editor_states=editor,
                    read_staged=staged.get)
        args.update(kwargs)
        return preflight_delivery(delivery, **args)

    def test_all_files_ready_and_exact_staged_snapshot(self):
        delivery, current, staged, editor = self.fixture()
        first = delivery.files[0]
        editor[first.path] = EditorFileState(True, False, first.before, "rev-7")
        result = self.check(delivery, current, staged, editor)
        self.assertTrue(result.ok)
        self.assertEqual(result.delivery_digest, delivery.digest)
        self.assertEqual(tuple(f.entry for f in result.files), delivery.files)
        self.assertEqual(result.files[0].editor.revision, "rev-7")
        expected = staged[first.after]
        staged[first.after] = b"substituted"
        self.assertEqual(result.files[0].staged_body, expected)
        self.assertEqual(current[first.path], b"before src/a.py")

    def test_rejects_all_partial_results_and_reports_multiple_paths(self):
        delivery, current, staged, editor = self.fixture()
        a, b = delivery.files
        current[a.path] = b"changed on disk"
        editor[b.path] = EditorFileState(True, True, b.before, "rev-8")
        staged.pop(b.after)
        result = self.check(delivery, current, staged, editor)
        self.assertFalse(result.ok)
        self.assertEqual(result.files, ())
        self.assertEqual({(c.path, c.reason) for c in result.conflicts},
                         {(a.path, "current_stale"), (b.path, "editor_dirty"),
                          (b.path, "staged_missing")})

    def test_missing_and_stale_editor_state_fail_closed(self):
        delivery, current, staged, editor = self.fixture()
        a, b = delivery.files
        editor.pop(a.path)
        editor[b.path] = EditorFileState(True, False, D, "rev-9")
        result = self.check(delivery, current, staged, editor)
        self.assertFalse(result.ok)
        self.assertEqual(result.files, ())
        self.assertEqual({(c.path, c.reason) for c in result.conflicts},
                         {(a.path, "editor_state_missing"), (b.path, "editor_stale")})
        with self.assertRaises(ValueError):
            EditorFileState(False, True)
        with self.assertRaises(ValueError):
            EditorFileState(True, False, D)

    def test_missing_and_tampered_bytes_fail_closed(self):
        delivery, current, staged, editor = self.fixture()
        a, b = delivery.files
        current.pop(a.path)
        staged[b.after] = b"X" * b.size  # same length, wrong digest
        result = self.check(delivery, current, staged, editor)
        self.assertFalse(result.ok)
        self.assertEqual(result.files, ())
        self.assertEqual({(c.path, c.reason) for c in result.conflicts},
                         {(a.path, "current_missing"), (b.path, "staged_mismatch")})

    def test_unapproved_and_ambiguous_paths_are_never_read(self):
        for paths in (("Src/a.py", "src/b.py"), ("src/a", "src/a/b.py")):
            with self.subTest(paths=paths):
                delivery, current, staged, editor = self.fixture(paths)
                def forbidden(_):
                    self.fail("ambiguous path reached a read adapter")
                result = self.check(delivery, current, staged, editor,
                                    read_current=forbidden, read_staged=forbidden)
                self.assertEqual(result.files, ())
                self.assertEqual({c.reason for c in result.conflicts}, {"path_alias"})
                self.assertEqual({c.path for c in result.conflicts}, set(paths))
        delivery, current, staged, editor = self.fixture()
        result = self.check(delivery, current, staged, editor,
                            allowed_paths=(), read_current=forbidden, read_staged=forbidden)
        self.assertEqual({c.reason for c in result.conflicts}, {"not_allowed"})
        self.assertFalse(result.ok)

    def test_manifest_binding_and_read_errors(self):
        delivery, current, staged, editor = self.fixture()
        def forbidden(_):
            self.fail("mismatched manifest reached a read adapter")
        result = self.check(delivery, current, staged, editor,
                            expected_delivery_digest=D,
                            read_current=forbidden, read_staged=forbidden)
        self.assertEqual(result.files, ())
        self.assertEqual([(c.path, c.reason) for c in result.conflicts],
                         [(None, "manifest_mismatch")])
        def unreadable(_):
            raise PermissionError("test adapter error")
        result = self.check(delivery, current, staged, editor,
                            read_current=unreadable, read_staged=unreadable)
        self.assertFalse(result.ok)
        self.assertEqual(len(result.conflicts), 4)
        self.assertEqual({c.reason for c in result.conflicts},
                         {"current_unreadable", "staged_unreadable"})

    def test_recheck_refuses_changed_editor_revision_even_if_bytes_match(self):
        delivery,current,staged,editor=self.fixture()
        a=delivery.files[0]
        editor[a.path]=EditorFileState(True,False,a.before,"rev-1")
        prepared=self.check(delivery,current,staged,editor)
        self.assertTrue(prepared.ok)
        editor[a.path]=EditorFileState(True,False,a.before,"rev-2")
        result=revalidate_preflight(delivery,prepared,expected_delivery_digest=delivery.digest,
                  allowed_paths=tuple(editor),read_current=current.get,editor_states=editor)
        self.assertFalse(result.ok)
        self.assertEqual(result.files,())
        self.assertEqual([(c.path,c.reason) for c in result.conflicts],
                         [(a.path,"editor_revision_changed")])

    def test_recheck_uses_pinned_bytes_and_rejects_changed_disk(self):
        delivery,current,staged,editor=self.fixture()
        prepared=self.check(delivery,current,staged,editor)
        staged.clear()
        def recheck():
            return revalidate_preflight(delivery,prepared,expected_delivery_digest=delivery.digest,
                 allowed_paths=tuple(editor),read_current=current.get,editor_states=editor)
        self.assertTrue(recheck().ok)
        a=delivery.files[0]
        current[a.path]=b"new content"
        result=recheck()
        self.assertEqual(result.files,())
        self.assertEqual([(c.path,c.reason) for c in result.conflicts],[(a.path,"current_stale")])

    def test_recheck_rejects_wrong_preflight_before_io(self):
        delivery,current,staged,editor=self.fixture()
        prepared=self.check(delivery,current,staged,editor)
        def forbidden(_):
            self.fail("invalid preflight reached read adapter")
        result=revalidate_preflight(delivery,replace(prepared,delivery_digest=D),
            expected_delivery_digest=delivery.digest,allowed_paths=tuple(editor),
            read_current=forbidden,editor_states=editor)
        self.assertEqual(result.files,())
        self.assertEqual(result.conflicts[0].reason,"preflight_mismatch")

    def recovery_fixture(self):
        delivery,current,staged,editor=self.fixture()
        prepared=self.check(delivery,current,staged,editor)
        blobs={}
        record=prepare_recovery(delivery,prepared,workspace=WORKER,
            expected_delivery_digest=delivery.digest,allowed_paths=tuple(editor),
            read_current=current.get,editor_states=editor,save_blob=blobs.__setitem__,
            read_blob=blobs.get)
        def assess(**kwargs):
            args=dict(workspace=WORKER,expected_recovery_digest=record.digest,
                expected_delivery_digest=delivery.digest,allowed_paths=tuple(editor),
                read_current=current.get,editor_states=editor,read_blob=blobs.get)
            args.update(kwargs)
            return assess_recovery(delivery,record,**args)
        return delivery,current,staged,editor,blobs,assess

    def test_recovery_distinguishes_before_mixed_and_after_without_writes(self):
        delivery,current,staged,editor,blobs,assess=self.recovery_fixture()
        self.assertEqual(assess().state,"all_before")
        a,b=delivery.files
        current[a.path]=staged[a.after]
        self.assertEqual(assess().state,"mixed")
        current[b.path]=staged[b.after]
        self.assertEqual(assess().state,"all_after")

    def test_recovery_refuses_conflicting_disk_and_dirty_editor(self):
        delivery,current,staged,editor,blobs,assess=self.recovery_fixture()
        a,b=delivery.files
        current[a.path]=b"unrelated user edit"
        editor[b.path]=EditorFileState(True,True,b.before,"revision")
        result=assess()
        self.assertEqual(result.state,"manual_review")
        self.assertEqual(result.files[0].disk,"conflict")
        self.assertEqual(result.files[1].editor,"dirty")

    def test_recovery_identity_and_paths_checked_before_io(self):
        delivery,current,staged,editor,blobs,assess=self.recovery_fixture()
        def forbidden(_):
            self.fail("unapproved recovery reached read adapter")
        for args in (dict(workspace=D),dict(expected_recovery_digest=D),
                     dict(allowed_paths=())):
            with self.assertRaises(PermissionError):
                assess(read_blob=forbidden,read_current=forbidden,**args)

    def test_recovery_rejects_missing_or_tampered_backup(self):
        delivery,current,staged,editor,blobs,assess=self.recovery_fixture()
        a=delivery.files[0]
        blobs[a.before]=b"tampered"
        result=assess()
        self.assertEqual(result.state,"recovery_storage_invalid")
        self.assertEqual(result.files,())

    def test_recovery_preparation_refuses_stale_preflight_before_storage(self):
        from unittest.mock import Mock
        delivery,current,staged,editor=self.fixture()
        prepared=self.check(delivery,current,staged,editor)
        current[delivery.files[0].path]=b"new local content"
        save=Mock()
        with self.assertRaises(PermissionError):
            prepare_recovery(delivery,prepared,workspace=WORKER,
                expected_delivery_digest=delivery.digest,allowed_paths=tuple(editor),
                read_current=current.get,editor_states=editor,save_blob=save,read_blob=staged.get)
        save.assert_not_called()

    def test_recovery_preimage_budget_refuses_storage(self):
        from unittest.mock import Mock,patch
        delivery,current,staged,editor=self.fixture()
        prepared=self.check(delivery,current,staged,editor)
        save=Mock()
        with patch("blackchpok_ide.codemesh_delivery.MAX_DELIVERY",20):
            with self.assertRaises(PermissionError):
                prepare_recovery(delivery,prepared,workspace=WORKER,
                    expected_delivery_digest=delivery.digest,allowed_paths=tuple(editor),
                    read_current=current.get,editor_states=editor,save_blob=save,read_blob=staged.get)
        save.assert_not_called()

    def test_recovery_preparation_requires_verified_storage_readback(self):
        delivery,current,staged,editor=self.fixture()
        prepared=self.check(delivery,current,staged,editor)
        with self.assertRaises(OSError):
            prepare_recovery(delivery,prepared,workspace=WORKER,
                expected_delivery_digest=delivery.digest,allowed_paths=tuple(editor),
                read_current=current.get,editor_states=editor,save_blob=lambda *_:None,
                read_blob=lambda _:None)

    def test_mutable_inputs_are_not_accepted(self):
        delivery, current, staged, editor = self.fixture()
        a, b = delivery.files
        current[a.path] = bytearray(current[a.path])
        staged[b.after] = bytearray(staged[b.after])
        result = self.check(delivery, current, staged, editor)
        self.assertFalse(result.ok)
        self.assertEqual({(c.path, c.reason) for c in result.conflicts},
                         {(a.path, "current_invalid"), (b.path, "staged_invalid")})


class DeliveryRecoveryStoreTests(unittest.TestCase):
    def setUp(self):
        from blackchpok_ide.codemesh_delivery_recovery import DeliveryRecoveryStore
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path=Path(tmp.name)/"recovery.sqlite"
        self.key=b"k"*32
        fixture=DeliveryPreflightTests()
        self.delivery,self.current,self.staged,self.editor=fixture.fixture()
        self.preflight=fixture.check(self.delivery,self.current,self.staged,self.editor)
        self.store_type=DeliveryRecoveryStore

    def store(self,create=False,**kwargs):
        args=dict(workspace=WORKER,delivery=self.delivery,storage_key=self.key,create=create)
        args.update(kwargs)
        return self.store_type(self.path,**args)

    def prepare(self,store):
        return store.prepare(self.preflight,expected_delivery_digest=self.delivery.digest,
            allowed_paths=tuple(self.editor),read_current=self.current.get,editor_states=self.editor)

    def assess(self,store,record):
        return store.assess(expected_recovery_digest=record.digest,
            expected_delivery_digest=self.delivery.digest,allowed_paths=tuple(self.editor),
            read_current=self.current.get,editor_states=self.editor)

    def test_encrypted_recovery_reopens_and_observes_mixed_state(self):
        record=self.prepare(self.store(create=True))
        self.assertEqual(self.assess(self.store(),record).state,"all_before")
        entry=self.delivery.files[0]
        self.current[entry.path]=self.staged[entry.after]
        self.assertEqual(self.assess(self.store(),record).state,"mixed")
        raw=self.path.read_bytes()
        self.assertNotIn(b"before src/a.py",raw)
        self.assertNotIn(b"after src/a.py",raw)
        self.assertNotIn(b"src/a.py",raw)

    def test_recovery_store_requires_key_scope_and_exclusive_creation(self):
        record=self.prepare(self.store(create=True))
        with self.assertRaises(ValueError):
            self.store(storage_key=b"x"*32)
        with self.assertRaises(ValueError):
            self.store(workspace=D)
        with self.assertRaises(FileExistsError):
            self.store(create=True)
        with self.assertRaises(PermissionError):
            self.prepare(self.store())
        self.assertEqual(self.assess(self.store(),record).state,"all_before")

    def test_missing_store_not_silently_created(self):
        with self.assertRaises(FileNotFoundError):
            self.store()
        self.assertFalse(self.path.exists())

    def test_stale_preflight_leaves_no_committed_recovery(self):
        import sqlite3
        store=self.store(create=True)
        entry=self.delivery.files[0]
        self.current[entry.path]=b"changed"
        with self.assertRaises(PermissionError):
            self.prepare(store)
        with closing(sqlite3.connect(self.path)) as db, db:
            self.assertEqual(db.execute("SELECT COUNT(*) FROM recovery_record").fetchone()[0],0)
            self.assertEqual(db.execute("SELECT COUNT(*) FROM recovery_blobs").fetchone()[0],0)

    def test_failed_blob_insert_rolls_back_the_whole_prepare(self):
        import sqlite3
        from unittest.mock import patch
        store=self.store(create=True)
        original=store._codec.encode
        count=0
        def encode(label,row,body):
            nonlocal count
            if label=="recovery-blob":
                count+=1
                if count==2:
                    raise OSError("synthetic storage failure")
            return original(label,row,body)
        with patch.object(store._codec,"encode",side_effect=encode):
            with self.assertRaises(OSError):
                self.prepare(store)
        with closing(sqlite3.connect(self.path)) as db, db:
            self.assertEqual(db.execute("SELECT COUNT(*) FROM recovery_record").fetchone()[0],0)
            self.assertEqual(db.execute("SELECT COUNT(*) FROM recovery_blobs").fetchone()[0],0)
        record=self.prepare(self.store())
        self.assertEqual(self.assess(self.store(),record).state,"all_before")

    def test_tampered_blob_cannot_be_assessed_as_clean(self):
        import sqlite3
        record=self.prepare(self.store(create=True))
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("UPDATE recovery_blobs SET body=? WHERE digest=?",
                       (b"x"*32,self.delivery.files[0].before))
        with self.assertRaises(ValueError):
            self.assess(self.store(),record)


class DeliveryControllerTests(unittest.TestCase):
    def setUp(self):
        from blackchpok_ide.codemesh_delivery_controller import (
            apply_prepared_delivery,recovery_journal_scope)
        from blackchpok_ide.operation_journal import OperationJournal
        from unittest.mock import Mock
        from contextlib import nullcontext
        fixture=DeliveryRecoveryStoreTests()
        fixture.setUp()
        self.addCleanup(fixture.doCleanups)
        self.fixture=fixture
        self.store=fixture.store(create=True)
        self.record=fixture.prepare(self.store)
        self.journal=OperationJournal(fixture.path.with_name("operations.sqlite"),
            recovery_journal_scope(WORKER),create=True)
        self.apply=apply_prepared_delivery
        self.confirm=Mock(return_value=True)
        self.writer=Mock(side_effect=self.write)
        self.fence=Mock(side_effect=nullcontext)
        self.workspace=WORKER
        from blackchpok_ide.codemesh_payment_contract import GroupBinding
        self.group=GroupBinding(fixture.delivery.job_digest,fixture.delivery.piece_root,
            fixture.delivery.digest,D,ASSEMBLER,1000,(("verifier",WORKER),))
        self.review_group=Mock(return_value=self.group)

    def write(self,path,before,after):
        self.assertEqual(self.fixture.current[path],before)
        self.fixture.current[path]=after
        return True

    def run_apply(self,**kwargs):
        f=self.fixture
        args=dict(expected_recovery_digest=self.record.digest,
            expected_delivery_digest=f.delivery.digest,expected_group_digest=self.group.digest,
            review_group=self.review_group,allowed_paths=tuple(f.editor),
            current_workspace=lambda:self.workspace,editor_states=lambda _:dict(f.editor),
            read_current=f.current.get,replace_verified=self.writer,mutation_fence=self.fence,
            confirm=self.confirm)
        args.update(kwargs)
        return self.apply(self.store,self.journal,**args)

    def test_local_readback_committed_and_duplicate_never_writes(self):
        result=self.run_apply()
        self.assertEqual(result.state,"confirmed_local_readback")
        self.assertEqual(result.verified_files,2)
        self.assertEqual(self.writer.call_count,2)
        self.assertEqual(self.run_apply().state,"already_confirmed")
        self.assertEqual(self.writer.call_count,2)
        self.assertEqual(self.confirm.call_count,1)

    def test_decline_does_not_claim_or_write(self):
        self.confirm.return_value=False
        self.assertEqual(self.run_apply().state,"declined")
        self.writer.assert_not_called()
        self.fence.assert_not_called()
        self.assertEqual(self.journal.summary().pending,0)

    def test_modal_workspace_change_rejected_before_claim(self):
        def changed(_):
            self.workspace=D
            return True
        self.confirm.side_effect=changed
        with self.assertRaises(PermissionError):
            self.run_apply()
        self.writer.assert_not_called()
        self.assertEqual(self.journal.summary().pending,0)

    def test_open_buffer_refused_even_when_clean(self):
        entry=self.fixture.delivery.files[0]
        self.fixture.editor[entry.path]=EditorFileState(True,False,entry.before,"rev")
        with self.assertRaises(PermissionError):
            self.run_apply()
        self.confirm.assert_not_called()
        self.writer.assert_not_called()

    def test_second_write_failure_is_uncertain_and_never_retried(self):
        def partial(path,before,after):
            if self.writer.call_count==2:
                raise OSError("synthetic interruption")
            return self.write(path,before,after)
        self.writer.side_effect=partial
        with self.assertRaises(OSError):
            self.run_apply()
        self.assertEqual(self.journal.summary().uncertain,1)
        self.assertEqual(self.run_apply().state,"already_uncertain")
        self.assertEqual(self.writer.call_count,2)
        self.assertEqual(self.fixture.assess(self.store,self.record).state,"mixed")

    def test_missing_group_evidence_refuses_before_confirmation(self):
        self.review_group.return_value=None
        with self.assertRaises(PermissionError):
            self.run_apply()
        self.confirm.assert_not_called()
        self.writer.assert_not_called()

    def test_group_revocation_during_confirmation_refuses_before_claim(self):
        def revoke(_):
            self.review_group.return_value=None
            return True
        self.confirm.side_effect=revoke
        with self.assertRaises(PermissionError):
            self.run_apply()
        self.writer.assert_not_called()
        self.assertEqual(self.journal.summary().pending,0)

    def test_group_revocation_after_first_write_blocks_remaining_files(self):
        def revoke(path,before,after):
            result=self.write(path,before,after)
            self.review_group.return_value=None
            return result
        self.writer.side_effect=revoke
        with self.assertRaises(PermissionError):
            self.run_apply()
        self.assertEqual(self.writer.call_count,1)
        self.assertEqual(self.journal.summary().uncertain,1)

    def test_group_binding_is_displayed_and_changed_binding_refuses(self):
        self.confirm.side_effect=lambda consent: self.assertEqual(consent.group,self.group.digest) or False
        self.assertEqual(self.run_apply().state,"declined")
        self.review_group.return_value=replace(self.group,tree=WORKER)
        with self.assertRaises(PermissionError):
            self.run_apply()
        self.writer.assert_not_called()

    def test_writer_claim_without_actual_write_is_not_confirmed(self):
        self.writer.side_effect=None
        self.writer.return_value=True
        with self.assertRaises(PermissionError):
            self.run_apply()
        self.assertEqual(self.journal.summary().uncertain,1)
        self.assertEqual(self.writer.call_count,1)


class ClosedFileHostTests(unittest.TestCase):
    def setUp(self):
        from blackchpok_ide.codemesh_delivery_host import ClosedFileHost
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root=Path(tmp.name).resolve()
        self.path=self.root/"fixture.py"
        self.path.write_bytes(b"before")
        self.host=ClosedFileHost(self.root)

    def test_reader_checks_scope_and_sensitive_paths(self):
        self.assertEqual(self.host.read_current("fixture.py"),b"before")
        for path in ("../fixture.py",".env","id_ed25519"):
            with self.subTest(path=path),self.assertRaises((ValueError,PermissionError)):
                self.host.read_current(path)

    def test_cooperative_fence_rejects_nested_or_unfenced_writer(self):
        with self.assertRaises(PermissionError):
            self.host.replace_verified("fixture.py",b"before",b"after")
        with self.host.mutation_fence():
            with self.assertRaises(PermissionError):
                with self.host.mutation_fence():
                    self.fail("nested fence")
        self.assertEqual(self.path.read_bytes(),b"before")

    def test_unsupported_native_writer_fails_closed(self):
        from unittest.mock import patch
        with self.host.mutation_fence(),patch("blackchpok_ide.codemesh_delivery_host.sys.platform","win32"):
            with self.assertRaises(PermissionError):
                self.host.replace_verified("fixture.py",b"before",b"after")
        self.assertEqual(self.path.read_bytes(),b"before")

    def test_linux_exact_replacement_and_mode_preserved(self):
        import sys
        import stat
        from unittest.mock import patch
        if sys.platform!="linux":
            self.skipTest("Linux-specific guarded writer")
        self.path.chmod(0o640)
        with self.host.mutation_fence(),patch("blackchpok_ide.codemesh_delivery_host.endpoint_security.scan_findings",return_value=()):
            self.assertTrue(self.host.replace_verified("fixture.py",b"before",b"after"))
        self.assertEqual(self.host.read_current("fixture.py"),b"after")
        self.assertEqual(stat.S_IMODE(self.path.stat().st_mode),0o640)
        self.assertEqual(list(self.root.glob(".chpok-delivery-*")),[])

    def test_linux_stale_preimage_and_scanner_refusal_preserve_file(self):
        import sys
        from unittest.mock import patch
        if sys.platform!="linux":
            self.skipTest("Linux-specific guarded writer")
        with self.host.mutation_fence(),patch("blackchpok_ide.codemesh_delivery_host.endpoint_security.scan_findings",return_value=()):
            with self.assertRaises(PermissionError):
                self.host.replace_verified("fixture.py",b"stale",b"after")
        with self.host.mutation_fence(),patch("blackchpok_ide.codemesh_delivery_host.endpoint_security.scan_findings",return_value=("fixture-block",)):
            with self.assertRaises(PermissionError):
                self.host.replace_verified("fixture.py",b"before",b"after")
        self.assertEqual(self.path.read_bytes(),b"before")
        self.assertEqual(list(self.root.glob(".chpok-delivery-*")),[])

    def test_linux_hardlink_and_extended_metadata_refused(self):
        import sys
        import os
        from unittest.mock import patch
        if sys.platform!="linux":
            self.skipTest("Linux-specific guarded writer")
        alias=self.root/"alias.py"
        os.link(self.path,alias)
        with self.host.mutation_fence(),patch("blackchpok_ide.codemesh_delivery_host.endpoint_security.scan_findings",return_value=()):
            with self.assertRaises(PermissionError):
                self.host.replace_verified("fixture.py",b"before",b"after")
        alias.unlink()
        with self.host.mutation_fence(),patch("blackchpok_ide.codemesh_delivery_host.os.listxattr",return_value=["user.fixture"]),patch("blackchpok_ide.codemesh_delivery_host.endpoint_security.scan_findings",return_value=()):
            with self.assertRaises(PermissionError):
                self.host.replace_verified("fixture.py",b"before",b"after")
        self.assertEqual(self.path.read_bytes(),b"before")


class DeliveryAssemblyAtomicTests(unittest.TestCase):
    def fixture(self):
        from blackchpok_ide.codemesh_protocol import canonical
        import base64
        base=b"before"
        digest=sha256(base).hexdigest()
        contract=ScopeContract(D,WORKER,(
            EditScope("first","a.py",digest,0,len(base)),
            EditScope("second","b.py",digest,0,len(base)),
        ))
        manifest=Manifest("testnet","assembly",D,contract.digest,ASSEMBLER,(
            PieceSpec("first",D,(),GATES),PieceSpec("second",D,(),GATES),
        ),GROUP,100,1000)
        def raw(path):
            return canonical([{"path":path,"base_digest":digest,"start":0,"end":len(base),
                  "preimage_digest":digest,"replacement":base64.b64encode(b"after").decode("ascii")}])
        return manifest,contract,{"first":raw("a.py"),"second":raw("b.py")},base

    def test_late_invalid_base_never_publishes_partial_staging(self):
        from unittest.mock import Mock
        manifest,contract,pieces,base=self.fixture()
        emit=Mock()
        with self.assertRaises(ValueError):
            prepare_delivery(manifest,contract,piece_root=D,pieces=pieces,
                read_base=lambda path:base if path=="a.py" else b"wrong",emit=emit)
        emit.assert_not_called()

    def test_complete_valid_assembly_publishes_only_after_all_base_reads(self):
        manifest,contract,pieces,base=self.fixture()
        events=[]
        def read(path):
            events.append(("read",path))
            return base
        def emit(digest,body):
            events.append(("emit",digest,body))
        delivery=prepare_delivery(manifest,contract,piece_root=D,pieces=pieces,
                                 read_base=read,emit=emit)
        self.assertEqual(events[:2],[("read","a.py"),("read","b.py")])
        self.assertEqual([event[0] for event in events[2:]],["emit","emit"])
        self.assertEqual(tuple(f.path for f in delivery.files),("a.py","b.py"))


if __name__ == "__main__":
    unittest.main()
