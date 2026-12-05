"""Deferred multimodal runtime regression fixtures; no live models or TLS."""
import io
import tempfile
import unittest
from hashlib import sha256
from pathlib import Path
from unittest.mock import patch

from blackchpok_ide.codemesh_media_protocol import MediaTask, MediaCapability, MediaRequest
from blackchpok_ide.codemesh_media_artifacts import inspect_png
from blackchpok_ide.codemesh_media_backends import PipelineAdapter, native_vision_adapter
from blackchpok_ide.codemesh_media_privacy import prepare_media_grant, MediaDisclosure
from blackchpok_ide.codemesh_media_service import MediaService
from blackchpok_ide.codemesh_media_client import MediaClient
from blackchpok_ide.codemesh_privacy import RevocationStore
from blackchpok_ide.codemesh_transport import TestnetClient
from blackchpok_ide.codemesh_transfer import TransferStore
from blackchpok_ide.codemesh_wire import seal, open_frame, public_key_hex
from blackchpok_ide.provider_admission import OwnerFirstAdmission

D="a"*64
PROMPT=b"Create a red square."


class LoopbackFixture(TestnetClient):
    """In-process protocol fixture, NOT a TLS or real network test."""
    def __init__(self,service,sender,recipient):
        self.service,self.sender=service,sender
        self.peer_key=public_key_hex(recipient)
        self.manifest=service.store.manifest

    def _exchange(self,kind,body,request,privacy):
        _,raw=seal(self.sender,network="testnet",manifest=self.manifest,
                   recipient=self.peer_key,kind=kind,body=body,now=100)
        header,body=open_frame(raw,network="testnet",manifest=self.manifest,
            recipient=self.peer_key,trusted_keys={public_key_hex(self.sender)},now=100)
        if not self.service.authorize(header,body) or not self.service.store.consume_nonce(header,100):
            raise PermissionError("Fixture request denied")
        return self.service.dispatch(header,body)


class MediaRuntimeTests(unittest.TestCase):
    def setUp(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        self.buyer=Ed25519PrivateKey.generate()
        self.peer=Ed25519PrivateKey.generate()
        self.key=public_key_hex(self.peer)
        self.tmp=tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root=Path(self.tmp.name)
        self.task=MediaTask(D,"asset","image_generate",sha256(PROMPT).hexdigest(),D,
            (),300,100,output_width=8,output_height=8,output_count=1,
            max_output_bytes=4096,steps=4)
        self.cap=MediaCapability(self.key,"operator",D,D,D,"image_generate",
            0,0,1024,1,0,4096,30)
        self.request=MediaRequest(self.task,"attempt",self.cap,70,200)

    def service(self):
        from PIL import Image
        from types import SimpleNamespace
        grant=prepare_media_grant(self.request,prompt=PROMPT,prompt_class="synthetic",
            images=(),expires=180,confirmed=True)
        policy=MediaDisclosure(self.request,grant,RevocationStore(
            self.root/"revoke.sqlite",manifest=D),clock=lambda:100)
        store=TransferStore(self.root/"transfer.sqlite",manifest=D,recipient=self.key,
                            storage_key=b"k"*32)
        gate=OwnerFirstAdmission(idle_grace_s=0)
        gate.configure(enabled=True,cancellation_verified=True)
        gate.set_spare_capacity(True)
        def pipeline(**kwargs):
            kwargs["callback_on_step_end"](None,0,0,{})
            return SimpleNamespace(images=[Image.new("RGB",(8,8),"red")])
        backend=PipelineAdapter(self.cap,pipeline,lambda:None)
        service=MediaService(policy=policy,store=store,buyer=public_key_hex(self.buyer),
            gate=gate,backend=backend,clock=lambda:100)
        client=MediaClient(LoopbackFixture(service,self.buyer,self.peer),policy)
        return service,client,gate

    def test_image_protocol_candidate_and_duplicate_submission(self):
        service,client,_=self.service()
        self.assertEqual(client.submit()["state"],"waiting")
        self.assertTrue(client.upload(io.BytesIO(PROMPT),sha256(PROMPT).hexdigest()))
        client.submit()
        service._thread.join(timeout=3)
        self.assertFalse(service._thread.is_alive())
        self.assertEqual(client.status()["state"],"completed")
        candidate=client.result()
        self.assertEqual(inspect_png(candidate.images[0]).width,8)
        self.assertEqual(client.submit()["state"],"completed")
        self.assertFalse(client.status()["spend_authorized"])
        self.assertEqual(client.cancel()["state"],"canceled")

    def test_owner_demand_blocks_model_execution(self):
        service,client,gate=self.service()
        ticket=gate.request_local()
        client.upload(io.BytesIO(PROMPT),sha256(PROMPT).hexdigest())
        client.submit()
        service._thread.join(timeout=3)
        self.assertEqual(client.status()["state"],"deferred")
        self.assertTrue(gate.local_ready(ticket))
        gate.finish_local(ticket)

    def test_native_vision_requires_loaded_model(self):
        from dataclasses import replace
        from PIL import Image
        with io.BytesIO() as buffer:
            Image.new("RGB",(8,8),"red").save(buffer,format="PNG")
            body=buffer.getvalue()
        cap=replace(self.cap,modality="vision",input_images=1,input_pixels=1024,
                    input_bytes=4096,output_images=0,output_pixels=0,max_steps=0)
        task=replace(self.task,modality="vision",references=(inspect_png(body),),
                     output_width=0,output_height=0,output_count=0,steps=0)
        request=MediaRequest(task,"vision-attempt",cap,70,200)
        adapter=native_vision_adapter(cap,"approved.gguf")
        response={"choices":[{"finish_reason":"stop","message":{"content":"Red square."}}]}
        with patch("blackchpok_ide.native.bridge.chat",return_value=response) as chat:
            result=adapter.run(request,PROMPT,(body,),lambda:False)
        self.assertEqual(result.text,b"Red square.")
        self.assertIs(chat.call_args.kwargs["require_loaded"],True)
        self.assertIsNone(chat.call_args.kwargs["tools"])


if __name__=="__main__":
    unittest.main()
