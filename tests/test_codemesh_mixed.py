"""Deferred mixed graph regressions; synthetic claims only, no model/TLS."""
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path

from blackchpok_ide.codemesh_protocol import commitment
from blackchpok_ide.codemesh_wire import public_key_hex
from blackchpok_ide.codemesh_mixed_plan import MixedNode, MixedPlan
from blackchpok_ide.codemesh_mixed_journal import MixedJournal, MixedReceipt
from blackchpok_ide.codemesh_mixed_coordinator import MixedCoordinator, Route
from blackchpok_ide.codemesh_mixed_media import MediaNodeSpec, VisualBundle
from blackchpok_ide.codemesh_media_protocol import MediaRef

D="a"*64
W="b"*64
R="c"*64


class MixedGraphTests(unittest.TestCase):
    def setUp(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        self.signer=Ed25519PrivateKey.generate()
        self.key=public_key_hex(self.signer)
        self.tmp=tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path=Path(self.tmp.name)/"mixed.sqlite"
        self.now=100
        self.nodes=(
            MixedNode("code","code",D,(),40),
            MixedNode("art","image_generate",D,(),40),
            MixedNode("artqa","visual_qa",D,("art",),20),
            MixedNode("assembly","assemble",D,("code","art","artqa"),20),
            MixedNode("preview","preview",D,("assembly",),20),
            MixedNode("uiqa","visual_qa",D,("preview",),20),
            MixedNode("final","final_verify",D,("uiqa",),20),
        )
        self.plan=self.make_plan(self.nodes)
        self.journal=self.open()

    def make_plan(self,nodes,parallel=2):
        registry=commitment("mixed-review-policy-v1",
                            [(n.piece_id,[self.key]) for n in sorted(nodes,key=lambda n:n.piece_id)])
        return MixedPlan("fixture",D,registry,nodes,180,1000,parallel_limit=parallel)

    def open(self):
        return MixedJournal(self.path,self.plan,reviewers={n.piece_id:(self.key,) for n in self.plan.nodes},
                            clock=lambda:self.now)

    def lease(self,key,quote=5):
        refs=self.journal.dependency_refs(key)
        inputs=commitment("mixed-inputs-v1",
            [self.plan.digest,key,self.journal.nodes[key].spec_digest,refs])
        return self.journal.lease(key,W,quote_micro=quote,route_digest=R,expected_inputs=inputs,ttl=60)

    def receipt(self,lease,expires=800):
        r=MixedReceipt(lease["plan"],lease["node"],lease["attempt"],lease["inputs"],
                       D,D,self.key,lease["worker"],lease["route"],lease["quote_micro"],expires)
        return replace(r,signature=self.signer.sign(r.message()).hex())

    def test_parallel_dependencies_and_fenced_recovery(self):
        self.assertEqual(set(self.journal.ready()),{"code","art"})
        art=self.lease("art")
        code=self.lease("code")
        self.assertEqual(self.journal.ready(),())
        self.journal=self.open()
        self.assertEqual({l["attempt"] for l in self.journal.active()},{art["attempt"],code["attempt"]})
        self.assertTrue(self.journal.accept(self.receipt(art)))
        self.assertIn("artqa",self.journal.ready())
        self.assertNotIn("assembly",self.journal.ready())
        self.assertTrue(self.journal.accept(self.receipt(code)))
        self.assertFalse(self.journal.accept(self.receipt(code)))

    def test_expired_dependency_invalidates_descendants_only(self):
        self.assertTrue(self.journal.accept(self.receipt(self.lease("code"),expires=700)))
        self.assertTrue(self.journal.accept(self.receipt(self.lease("art"),expires=150)))
        qa=self.lease("artqa")
        self.assertTrue(self.journal.accept(self.receipt(qa,expires=600)))
        self.now=150
        self.assertEqual(self.journal.snapshot()["counts"]["verified"],1)
        self.assertEqual(self.journal.ready(),("art",))
        self.assertFalse(self.journal.accept(self.receipt(qa)))

    def test_retry_budget_and_wrong_route(self):
        first=self.lease("code",quote=30)
        forged=replace(self.receipt(first),route=D)
        forged=replace(forged,signature=self.signer.sign(forged.message()).hex())
        self.assertFalse(self.journal.accept(forged))
        self.assertTrue(self.journal.fail("code",first["attempt"]))
        self.assertIsNone(self.lease("code",quote=11))
        second=self.lease("code",quote=10)
        self.assertEqual(self.journal.node_budget("code"),0)
        self.assertTrue(self.journal.accept(self.receipt(second)))
        self.assertEqual(self.journal.snapshot()["quote_committed_micro"],40)

    def test_expired_lease_cleanup_survives_restart(self):
        lease=self.lease("code")
        self.now=160
        self.assertEqual(self.journal.active(),())
        reopened=self.open()
        self.assertEqual(reopened.pending_cleanup(),(lease,))
        self.assertTrue(reopened.acknowledge_cleanup(lease["attempt"]))
        self.assertEqual(self.open().pending_cleanup(),())

    def test_cancel_with_rolled_back_clock_retains_cleanup(self):
        lease=self.lease("code")
        self.now=99
        self.journal.cancel()
        reopened=self.open()
        self.assertTrue(reopened.snapshot()["canceled"])
        self.assertEqual(reopened.pending_cleanup(),(lease,))
        self.assertEqual(reopened.snapshot()["remote_cancel_unconfirmed"],1)

    def test_mixed_cleanup_retry_requires_exact_adapter_acknowledgment(self):
        from unittest.mock import Mock
        lease=self.lease("code")
        adapter=Mock()
        adapter.cancel.side_effect=[False,True]
        adapters={n.kind:adapter for n in self.nodes}
        first=MixedCoordinator(self.journal,adapters=adapters)
        self.assertEqual(first.cancel(),1)
        reopened=MixedCoordinator(self.open(),adapters=adapters)
        self.assertEqual(reopened.cancel(),0)
        self.assertEqual(adapter.cancel.call_count,2)
        self.assertEqual(adapter.cancel.call_args.args[1],lease)

    def test_cleanup_fairness_across_restart_and_old_schema_migration(self):
        from unittest.mock import Mock
        # Simulate the old table shape and more than one dispatch page.
        with self.journal._db() as db:
            db.execute("DROP TABLE mixed_cleanup")
            db.execute("""CREATE TABLE mixed_cleanup (
                attempt TEXT PRIMARY KEY,node TEXT NOT NULL,worker TEXT NOT NULL,
                inputs TEXT NOT NULL,deadline INTEGER NOT NULL,quote INTEGER NOT NULL,
                route TEXT NOT NULL)""")
            db.executemany("INSERT INTO mixed_cleanup VALUES (?,?,?,?,?,?,?)",
                [(f"attempt-{i:03d}","code",W,D,160,0,R) for i in range(65)])
        adapter=Mock()
        adapter.cancel.return_value=False
        adapters={n.kind:adapter for n in self.nodes}
        first=MixedCoordinator(self.open(),adapters=adapters)
        self.assertEqual(first.cancel(),65)
        self.assertEqual(adapter.cancel.call_count,64)
        reopened=MixedCoordinator(self.open(),adapters=adapters)
        adapter.cancel.return_value=True
        reopened._reconcile()
        self.assertEqual(adapter.cancel.call_args.args[1]["attempt"],"attempt-064")
        self.assertEqual(reopened.progress()["remote_cancel_unconfirmed"],64)

    def test_visual_qa_and_integrated_assembly_cannot_be_omitted(self):
        bad=tuple(replace(n,dependencies=("code",)) if n.piece_id=="assembly" else n
                  for n in self.nodes)
        with self.assertRaises(ValueError):
            self.make_plan(bad)
        bad=tuple(replace(n,dependencies=("assembly",)) if n.piece_id=="uiqa" else n
                  for n in self.nodes)
        with self.assertRaises(ValueError):
            self.make_plan(bad)

    def test_coordinator_runs_all_dependencies_without_payment_authority(self):
        outer=self
        class FixtureAdapter:
            def choose(self,node,refs,budget):
                return Route(W,R,5)
            def advance(self,node,lease,refs,stop):
                return outer.receipt(lease)
            def cancel(self,node,lease):
                return True
        adapter=FixtureAdapter()
        coordinator=MixedCoordinator(self.journal,adapters={n.kind:adapter for n in self.nodes})
        for _ in range(30):
            coordinator.tick()
            if coordinator.progress()["claims_complete"]:
                break
        report=coordinator.progress()
        self.assertTrue(report["claims_complete"])
        self.assertIsNotNone(report["root"])
        self.assertFalse(report["spend_authorized"])
        self.assertFalse(report["activation_authorized"])

    def test_dynamic_visual_reference_bound_to_accepted_bundle(self):
        spec=MediaNodeSpec("visual_qa",D,D,W,D,(R,),((self.key,"reviewer",D),),
                           reference_sources=("preview",))
        nodes=tuple(replace(n,spec_digest=spec.digest) if n.piece_id=="uiqa" else n for n in self.nodes)
        plan=self.make_plan(nodes)
        node=next(n for n in nodes if n.piece_id=="uiqa")
        bundle=VisualBundle(D,(MediaRef(D,70,1,1),),tree=R)
        refs=(("preview",bundle.digest,D),)
        task=spec.task(plan,node,refs,lambda _:bundle)
        self.assertEqual(task.references,bundle.references)
        with self.assertRaises(ValueError):
            spec.task(plan,node,refs,lambda _:replace(bundle,tree=D))


class MixedMediaRecoveryTests(unittest.TestCase):
    """Control-flow regressions with synthetic transport, consent and QA."""

    def setUp(self):
        from types import SimpleNamespace as NS
        from unittest.mock import Mock, patch
        from blackchpok_ide import codemesh_mixed_media as media
        from blackchpok_ide.codemesh_media_backends import MediaOutput
        from blackchpok_ide.codemesh_media_quality import MediaEvidence, VISION_GATES

        self.now=100
        self.revoked=False
        self.canceled=False
        self.output_type=MediaOutput
        self.request=NS(digest=D,capability=NS(peer=W),
                        task=NS(modality="vision",max_output_bytes=1024),expires=160)
        self.output=MediaOutput(D,text=b"synthetic observation")
        self.evidence=MediaEvidence(D,self.output.digest,D,R,D,140,
                                    tuple(sorted((gate,"PASS") for gate in VISION_GATES)))

        class FixtureClient:
            pass

        self.client=FixtureClient()
        self.client.request=self.request
        self.client.policy=NS(authorize=Mock(side_effect=self.authorize))
        self.client.status=self.status
        client_patch=patch.object(media,"MediaClient",FixtureClient)
        qa_patch=patch.object(media,"acceptance_preview",
                              return_value={"evidence_accepted":True})
        client_patch.start()
        self.addCleanup(client_patch.stop)
        qa_patch.start()
        self.addCleanup(qa_patch.stop)

        self.adapter=object.__new__(media.MixedMediaAdapter)
        self.adapter._request=Mock(return_value=self.request)
        self.adapter.client_for=Mock(return_value=self.client)
        self.adapter.candidate_for=Mock(return_value=self.output)
        self.adapter.review=Mock(return_value=(self.evidence,""))
        self.adapter.publish=Mock(return_value=True)
        self.adapter.specs={"vision":NS(reviewers=(),buyer=R)}
        self.adapter.plan=NS(digest=D)
        self.adapter.acceptor="f"*64
        self.adapter.signer=Mock()
        self.adapter.signer.sign.return_value=b"synthetic signature"
        self.adapter.clock=lambda:self.now
        self.node=NS(piece_id="vision")
        self.lease={"attempt":"attempt","inputs":D,"worker":W,
                    "route":R,"quote_micro":1}

    def authorize(self,*,recipient):
        if self.revoked or self.now>=145 or recipient!=self.request.capability.peer:
            raise PermissionError("Fixture consent denied")

    def status(self):
        self.authorize(recipient=self.request.capability.peer)
        return {"state":"completed","result":self.output.digest}

    def advance(self):
        return self.adapter.advance(self.node,self.lease,(),lambda:self.canceled)

    def mutate(self,attribute,value,result):
        def callback(*args):
            setattr(self,attribute,value)
            return result
        return callback

    def test_revoked_recovery_cannot_reach_review(self):
        self.adapter.candidate_for.side_effect=self.mutate("revoked",True,self.output)
        with self.assertRaises(PermissionError):
            self.advance()
        self.adapter.review.assert_not_called()
        self.adapter.signer.sign.assert_not_called()

    def test_invalid_recovered_image_never_reaches_review(self):
        import struct
        import zlib
        from blackchpok_ide.codemesh_media_artifacts import SIGNATURE
        def chunk(kind,body):
            return (struct.pack(">I",len(body))+kind+body+
                    struct.pack(">I",zlib.crc32(kind+body)&0xffffffff))
        raw=(SIGNATURE+chunk(b"IHDR",struct.pack(">IIBBBBB",1,1,8,2,0,0,0))
             +chunk(b"IDAT",b"invalid zlib")+chunk(b"IEND",b""))
        self.request.task.modality="image_generate"
        self.request.task.output_count=1
        self.request.task.output_width=self.request.task.output_height=1
        self.output=self.output_type(D,images=(raw,))
        self.adapter.candidate_for.return_value=self.output
        with self.assertRaises(ValueError):
            self.advance()
        self.adapter.review.assert_not_called()
        self.adapter.publish.assert_not_called()
        self.adapter.signer.sign.assert_not_called()

    def test_mismatched_recovered_bytes_rejected(self):
        self.adapter.candidate_for.return_value=self.output_type(D,text=b"other")
        with self.assertRaises(ValueError):
            self.advance()
        self.adapter.review.assert_not_called()

    def test_revoked_publication_cannot_sign_receipt(self):
        self.adapter.publish.side_effect=self.mutate("revoked",True,True)
        with self.assertRaises(PermissionError):
            self.advance()
        self.adapter.signer.sign.assert_not_called()

    def test_cancel_during_publication_cannot_sign_receipt(self):
        self.adapter.publish.side_effect=self.mutate("canceled",True,True)
        self.assertIsNone(self.advance())
        self.adapter.signer.sign.assert_not_called()

    def test_expiry_during_publication_cannot_sign_receipt(self):
        self.adapter.publish.side_effect=self.mutate("now",140,True)
        with self.assertRaises(PermissionError):
            self.advance()
        self.adapter.signer.sign.assert_not_called()

    def test_review_revocation_blocks_publish(self):
        self.adapter.review.side_effect=self.mutate("revoked",True,(self.evidence,""))
        with self.assertRaises(PermissionError):
            self.advance()
        self.adapter.publish.assert_not_called()

    def test_valid_recovery_signs_receipt(self):
        receipt=self.advance()
        self.assertEqual(receipt.artifact,self.output.digest)
        self.assertEqual(receipt.expires,140)
        self.adapter.signer.sign.assert_called_once()


if __name__=="__main__":
    unittest.main()
