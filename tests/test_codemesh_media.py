"""Deferred regressions for multimodal contracts. No real model or network."""
import struct
import zlib
import tempfile
import unittest
from dataclasses import replace
from hashlib import sha256
from pathlib import Path

from blackchpok_ide.codemesh_media_protocol import (
    MediaTask,MediaCapability,MediaObservation,MediaRequest,select_media_peer,
)
from blackchpok_ide.codemesh_media_artifacts import (
    SIGNATURE,inspect_png,decode_png_worker,Asset,AssetDelivery,validate_delivery,
    preflight_asset_delivery,
)
from blackchpok_ide.codemesh_media_privacy import prepare_media_grant,MediaDisclosure
from blackchpok_ide.codemesh_media_quality import (
    MediaEvidence,IMAGE_GATES,acceptance_preview,approval_message,
)
from blackchpok_ide.codemesh_privacy import RevocationStore
from blackchpok_ide.codemesh_wire import public_key_hex

D="a"*64
P="b"*64
PROMPT=b"Create a synthetic red square."


def chunk(kind,body):
    return struct.pack(">I",len(body))+kind+body+struct.pack(">I",zlib.crc32(kind+body)&0xffffffff)


def png():
    return (SIGNATURE+chunk(b"IHDR",struct.pack(">IIBBBBB",1,1,8,2,0,0,0))
            +chunk(b"IDAT",zlib.compress(b"\x00\xff\x00\x00"))+chunk(b"IEND",b""))


class MultimodalTests(unittest.TestCase):
    def setUp(self):
        self.task=MediaTask(D,"asset","image_generate",sha256(PROMPT).hexdigest(),D,
            (),300,100,output_width=1,output_height=1,output_count=1,
            max_output_bytes=4096,steps=20)
        self.cap=MediaCapability(P,"operator",D,D,D,"image_generate",
            0,0,1024,1,0,4096,30)
        self.request=MediaRequest(self.task,"attempt",self.cap,70,200)

    def test_capability_routing_rejects_wrong_modality_limits_and_stale(self):
        obs=MediaObservation(self.cap,D,9500,9800,1000,70,200,1)
        def choose(observations,now=100,budget=100):
            return select_media_peer(self.task,observations,
                approved_capabilities=(self.cap.digest,),benchmark=D,
                now=now,remaining_micro=budget)
        self.assertEqual(choose((obs,)),obs)
        self.assertIsNone(choose((obs,),now=200))
        self.assertIsNone(choose((obs,),budget=69))
        self.assertIsNone(choose((replace(obs,capability=replace(self.cap,modality="vision")),)))
        self.assertFalse(replace(self.cap,max_steps=10).supports(self.task))

    def test_png_profile_and_delivery(self):
        raw=png()
        ref=inspect_png(raw)
        self.assertEqual((ref.width,ref.height),(1,1))
        self.assertEqual(decode_png_worker(raw,ref),ref)
        for invalid in (raw+b"x",raw[:-1],raw[:33]+chunk(b"tEXt",b"note\x00private")+raw[33:]):
            with self.assertRaises(ValueError):
                inspect_png(invalid)
        delivery=AssetDelivery(self.task.digest,(Asset("assets/red.png",ref),))
        self.assertTrue(validate_delivery(self.task,delivery,allowed_paths=("assets/red.png",),
                                          read_blob=lambda _:raw))
        self.assertFalse(validate_delivery(self.task,delivery,allowed_paths=("assets/other.png",),
                                           read_blob=lambda _:raw))

    def test_worker_preflight_pins_exact_decoded_bytes(self):
        from unittest.mock import Mock
        raw=png()
        task=replace(self.task,output_count=2)
        ref=inspect_png(raw)
        delivery=AssetDelivery(task.digest,(Asset("assets/a.png",ref),Asset("assets/b.png",ref)))
        read=Mock(return_value=raw)
        result=preflight_asset_delivery(task,delivery,expected_delivery_digest=delivery.digest,
                                       allowed_paths=("assets/a.png","assets/b.png"),read_blob=read)
        self.assertEqual(result.delivery_digest,delivery.digest)
        self.assertEqual(tuple(item.body for item in result.files),(raw,raw))
        read.assert_called_once_with(ref.digest)

    def test_worker_preflight_refuses_unapproved_digest_before_read(self):
        from unittest.mock import Mock
        ref=inspect_png(png())
        delivery=AssetDelivery(self.task.digest,(Asset("assets/red.png",ref),))
        read=Mock()
        with self.assertRaises(ValueError):
            preflight_asset_delivery(self.task,delivery,expected_delivery_digest=P,
                                     allowed_paths=("assets/red.png",),read_blob=read)
        read.assert_not_called()

    def test_worker_preflight_rejects_invalid_pixels_despite_structural_match(self):
        raw=PNGWorkerRegressions.image((b"bad compressed data",))
        ref=inspect_png(raw)
        delivery=AssetDelivery(self.task.digest,(Asset("assets/red.png",ref),))
        self.assertTrue(validate_delivery(self.task,delivery,allowed_paths=("assets/red.png",),
                                          read_blob=lambda _:raw))
        with self.assertRaises(ValueError):
            preflight_asset_delivery(self.task,delivery,expected_delivery_digest=delivery.digest,
                                     allowed_paths=("assets/red.png",),read_blob=lambda _:raw)

    def test_asset_directory_alias_and_invalid_allowed_path_are_refused(self):
        ref=inspect_png(png())
        task=replace(self.task,output_count=2)
        with self.assertRaises(ValueError):
            AssetDelivery(task.digest,(Asset("Assets/a.png",ref),Asset("assets/b.png",ref)))
        delivery=AssetDelivery(self.task.digest,(Asset("assets/red.png",ref),))
        self.assertFalse(validate_delivery(self.task,delivery,allowed_paths=("../red.png",),
                                           read_blob=lambda _:png()))

    def test_worker_preflight_cancel_never_returns_partial_assets(self):
        from unittest.mock import Mock
        raw=png()
        ref=inspect_png(raw)
        delivery=AssetDelivery(self.task.digest,(Asset("assets/red.png",ref),))
        stop=Mock(side_effect=[False,True])
        self.assertIsNone(preflight_asset_delivery(self.task,delivery,
                          expected_delivery_digest=delivery.digest,
                          allowed_paths=("assets/red.png",),read_blob=lambda _:raw,stop=stop))

    def test_media_consent_and_persistent_revocation(self):
        raw=png()
        task=replace(self.task,modality="vision",references=(inspect_png(raw),),
                     output_width=0,output_height=0,output_count=0,steps=0)
        cap=replace(self.cap,modality="vision",input_images=1,input_pixels=1024,
                    input_bytes=4096,output_images=0,output_pixels=0,max_steps=0)
        req=MediaRequest(task,"attempt",cap,70,200)
        with self.assertRaises(PermissionError):
            prepare_media_grant(req,prompt=PROMPT,prompt_class="synthetic",
                                images=((raw,"private"),),expires=180,confirmed=True)
        grant=prepare_media_grant(req,prompt=PROMPT,prompt_class="synthetic",
                                 images=((raw,"synthetic"),),expires=180,confirmed=True)
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)/"revocations.sqlite"
            def policy():
                return MediaDisclosure(req,grant,RevocationStore(path,manifest=D),clock=lambda:100)
            p=policy()
            args=dict(recipient=P,digest=sha256(raw).hexdigest(),offset=0,body=raw)
            self.assertTrue(p.authorize_chunk(**args))
            with self.assertRaises(PermissionError):
                p.authorize_chunk(**dict(args,body=raw+b"x"))
            p.revoke()
            with self.assertRaises(PermissionError):
                policy().authorize_chunk(**args)

    def test_image_evidence_and_human_approval(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        reviewer=Ed25519PrivateKey.generate()
        buyer=Ed25519PrivateKey.generate()
        key,buyer_key=public_key_hex(reviewer),public_key_hex(buyer)
        e=MediaEvidence(self.request.digest,D,self.task.rubric_digest,key,D,190,
                        tuple(sorted((g,"PASS") for g in IMAGE_GATES)))
        e=replace(e,signature=reviewer.sign(e.message()).hex())
        def preview(signature="",reviewers=None,result=D):
            return acceptance_preview(self.request,e,result_digest=result,
                reviewers=reviewers if reviewers is not None else {key:("independent",D)},
                buyer=buyer_key,now=100,approval_signature=signature)
        self.assertFalse(preview()["evidence_accepted"])
        sig=buyer.sign(approval_message(self.request,e,buyer_key)).hex()
        accepted=preview(sig)
        self.assertTrue(accepted["evidence_accepted"])
        self.assertFalse(accepted["spend_authorized"])
        self.assertEqual(accepted["estimated_accepted_micro"],70)
        self.assertEqual(preview(sig,reviewers={key:("operator",D)})["estimated_accepted_micro"],0)
        self.assertEqual(preview(sig,result=P)["estimated_accepted_micro"],0)


    def test_paid_media_requires_buyer_receipt_even_for_objective_rubric(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from blackchpok_ide.codemesh_media_quality import paid_delivery_preview
        reviewer, buyer = Ed25519PrivateKey.generate(), Ed25519PrivateKey.generate()
        key, buyer_key = public_key_hex(reviewer), public_key_hex(buyer)
        task = replace(self.task, subjective_approval=False)
        request = replace(self.request, task=task)
        evidence = MediaEvidence(request.digest, D, task.rubric_digest, key, D, 190,
                                 tuple(sorted((g, "PASS") for g in IMAGE_GATES)))
        evidence = replace(evidence, signature=reviewer.sign(evidence.message()).hex())
        args = dict(result_digest=D, reviewers={key: ("independent", D)}, buyer=buyer_key, now=100)
        self.assertEqual(paid_delivery_preview(request, evidence, **args)["estimated_accepted_micro"], 0)
        receipt = buyer.sign(approval_message(request, evidence, buyer_key)).hex()
        accepted = paid_delivery_preview(request, evidence, **args, receipt_signature=receipt)
        self.assertTrue(accepted["delivery_accepted"])
        self.assertEqual(accepted["estimated_accepted_micro"], 70)
        self.assertFalse(accepted["settlement_authorized"])
        self.assertEqual(paid_delivery_preview(request, evidence, **dict(args, result_digest=P),
                                               receipt_signature=receipt)["estimated_accepted_micro"], 0)

    def test_reviewer_enrollment_must_identify_independent_operator(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        reviewer=Ed25519PrivateKey.generate()
        buyer=Ed25519PrivateKey.generate()
        key,buyer_key=public_key_hex(reviewer),public_key_hex(buyer)
        evidence=MediaEvidence(self.request.digest,D,self.task.rubric_digest,key,D,190,
                               tuple(sorted((g,"PASS") for g in IMAGE_GATES)))
        evidence=replace(evidence,signature=reviewer.sign(evidence.message()).hex())
        approval=buyer.sign(approval_message(self.request,evidence,buyer_key)).hex()

        def preview(entry):
            return acceptance_preview(self.request,evidence,result_digest=D,
                reviewers={key:entry},buyer=buyer_key,now=100,approval_signature=approval)

        for entry in ((None,D),("",D),(" ",D),(False,D),(1,D),("operator ",D),
                      ("x"*129,D),("operator",D),("independent",P),
                      ["independent",D],None):
            with self.subTest(entry=entry):
                result=preview(entry)
                self.assertFalse(result["evidence_accepted"])
                self.assertEqual(result["estimated_accepted_micro"],0)
                self.assertFalse(result["spend_authorized"])
                self.assertFalse(result["activation_authorized"])
        self.assertTrue(preview(("independent",D))["evidence_accepted"])

    def test_visual_evidence_and_approval_cannot_be_replayed(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        reviewer=Ed25519PrivateKey.generate()
        buyer=Ed25519PrivateKey.generate()
        key,buyer_key=public_key_hex(reviewer),public_key_hex(buyer)
        evidence=MediaEvidence(self.request.digest,D,self.task.rubric_digest,key,D,190,
                               tuple(sorted((g,"PASS") for g in IMAGE_GATES)))
        def sign(value):
            return replace(value,signature=reviewer.sign(value.message()).hex())
        evidence=sign(evidence)
        approval=buyer.sign(approval_message(self.request,evidence,buyer_key)).hex()
        def preview(request,value,signature,now=100):
            return acceptance_preview(request,value,result_digest=D,
                reviewers={key:("independent",D)},buyer=buyer_key,now=now,
                approval_signature=signature)
        self.assertTrue(preview(self.request,evidence,approval)["evidence_accepted"])
        self.assertFalse(preview(self.request,evidence,approval,now=190)["evidence_accepted"])
        retry=replace(self.request,attempt="retry")
        self.assertFalse(preview(retry,evidence,approval)["evidence_accepted"])
        fresh=sign(replace(evidence,request=retry.digest))
        self.assertFalse(preview(retry,fresh,approval)["evidence_accepted"])
        for outcome in ("FAIL","UNKNOWN"):
            failed=sign(replace(evidence,outcomes=tuple(
                (gate,outcome if gate=="visual_rubric" else verdict)
                for gate,verdict in evidence.outcomes)))
            signed=buyer.sign(approval_message(self.request,failed,buyer_key)).hex()
            result=preview(self.request,failed,signed)
            self.assertFalse(result["evidence_accepted"])
            self.assertEqual(result["estimated_accepted_micro"],0)


class PNGWorkerRegressions(unittest.TestCase):
    @staticmethod
    def image(parts, *, color=2, height=1):
        return (SIGNATURE+chunk(b"IHDR",struct.pack(">IIBBBBB",1,height,8,color,0,0,0))
                +b"".join(chunk(b"IDAT",part) for part in parts)+chunk(b"IEND",b""))

    def test_valid_rgb_rgba_split_stream(self):
        for color, channels in ((2,3),(6,4)):
            data=zlib.compress((b"\x00"+b"\xff"*channels)*2)
            for split in range(1,len(data)):
                with self.subTest(color=color,split=split):
                    raw=self.image((data[:split],data[split:]),color=color,height=2)
                    ref=inspect_png(raw)
                    self.assertEqual(decode_png_worker(raw,ref),ref)

    def test_bad_compressed_streams_with_valid_crc(self):
        valid=zlib.compress(b"\x00\xff\x00\x00")
        cases=((valid[:-1],),(valid+b"x",),(valid+valid,),
               (zlib.compress(b"\x00\xff\x00"),),
               (zlib.compress(b"\x00"*100000),),
               (zlib.compress(b"\x05\xff\x00\x00"),),
               (b"invalid",),(valid,b"x"))
        for parts in cases:
            with self.subTest(parts=parts):
                raw=self.image(parts)
                ref=inspect_png(raw)
                with self.assertRaises(ValueError):
                    decode_png_worker(raw,ref)

    def test_invalid_filter_across_chunk_boundaries(self):
        data=zlib.compress(b"\x00\xff\x00\x00\x05\x00\x00\x00")
        for split in range(1,len(data)):
            raw=self.image((data[:split],data[split:]),height=2)
            with self.assertRaises(ValueError):
                decode_png_worker(raw,inspect_png(raw))

    def test_permissive_pillow_setting_does_not_allow_truncation(self):
        from PIL import ImageFile
        from unittest.mock import patch
        data=zlib.compress(b"\x00\xff\x00\x00")
        raw=self.image((data[:-1],))
        with patch.object(ImageFile,"LOAD_TRUNCATED_IMAGES",True):
            with self.assertRaises(ValueError):
                decode_png_worker(raw,inspect_png(raw))


if __name__=="__main__":
    unittest.main()
