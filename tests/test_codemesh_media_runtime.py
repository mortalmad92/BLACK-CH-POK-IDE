"""Deferred multimodal runtime regression fixtures; no live models or TLS."""
from contextlib import closing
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


class LocalVideoPipelineTests(unittest.TestCase):
    def task(self, **overrides):
        from blackchpok_ide.codemesh_media_protocol import VideoTask
        params = dict(modality="text_to_video", model=D, adapter=D,
                      prompt_digest=sha256(PROMPT).hexdigest(), width=8,
                      height=8, frames=3, fps=8, steps=4, max_output_bytes=4096)
        params.update(overrides)
        return VideoTask(**params)

    def test_local_video_frames_are_ordered_and_bound(self):
        from PIL import Image
        from types import SimpleNamespace
        from blackchpok_ide.codemesh_media_backends import VideoPipelineAdapter
        frames = [Image.new("RGB", (8, 8), color) for color in ("red", "green", "blue")]
        self.addCleanup(lambda: [frame.close() for frame in frames])
        def pipeline(**kwargs):
            self.assertEqual(kwargs["num_frames"], 3)
            kwargs["callback_on_step_end"](None, 0, 0, {})
            return SimpleNamespace(frames=[frames])
        task = self.task()
        backend = VideoPipelineAdapter(D, D, pipeline, lambda: None)
        candidate = backend.run(task, PROMPT, None, lambda: False)
        self.assertEqual((candidate.task, candidate.fps, len(candidate.frames)),
                         (task.digest, 8, 3))
        self.assertEqual(len({inspect_png(frame).digest for frame in candidate.frames}), 3)
        self.assertNotEqual(candidate.digest, type(candidate)(
            candidate.task, candidate.fps, tuple(reversed(candidate.frames))).digest)

    def test_video_refuses_wrong_shape_budget_and_identity(self):
        from PIL import Image
        from types import SimpleNamespace
        from blackchpok_ide.codemesh_media_backends import VideoPipelineAdapter
        with self.assertRaises(ValueError):
            self.task(frames=33)
        with self.assertRaises(ValueError):
            self.task(modality="image_to_video")
        with Image.new("RGB", (9, 8)) as frame:
            backend = VideoPipelineAdapter(D, D,
                lambda **kw: SimpleNamespace(frames=[[frame]*3]), lambda: None)
            with self.assertRaises(ValueError):
                backend.run(self.task(), PROMPT, None, lambda: False)
            with self.assertRaises(ValueError):
                backend.run(self.task(model="b"*64), PROMPT, None, lambda: False)

    def test_video_cancellation_and_output_budget(self):
        from PIL import Image
        from types import SimpleNamespace
        from blackchpok_ide.codemesh_media_backends import VideoPipelineAdapter, MediaCanceled
        with Image.new("RGB", (8, 8)) as frame:
            backend = VideoPipelineAdapter(D, D,
                lambda **kw: SimpleNamespace(frames=[[frame]*3]), lambda: None)
            with self.assertRaises(MediaCanceled):
                backend.run(self.task(), PROMPT, None, lambda: True)
            with self.assertRaises(ValueError):
                backend.run(self.task(max_output_bytes=1), PROMPT, None, lambda: False)

    def test_image_to_video_checks_exact_reference(self):
        from PIL import Image
        from types import SimpleNamespace
        from blackchpok_ide.codemesh_media_backends import VideoPipelineAdapter
        with Image.new("RGB", (8, 8), "red") as frame:
            buffer = io.BytesIO()
            frame.save(buffer, format="PNG")
            body = buffer.getvalue()
            task = self.task(modality="image_to_video", reference=inspect_png(body))
            def pipeline(**kwargs):
                self.assertEqual(kwargs["image"].size, (8, 8))
                return SimpleNamespace(frames=[[frame]*3])
            backend = VideoPipelineAdapter(D, D, pipeline, lambda: None)
            self.assertEqual(len(backend.run(task, PROMPT, body, lambda: False).frames), 3)
            with self.assertRaises(ValueError):
                backend.run(task, PROMPT, body[:-1], lambda: False)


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

    def test_revocation_during_storage_read_blocks_backend(self):
        service,_,_=self.service()
        digest=sha256(PROMPT).hexdigest()
        service.store.begin(digest,len(PROMPT),authorized=service._blobs)
        service.store.put(digest,0,PROMPT,digest,authorized=service._blobs)
        read=service._read

        def read_revoke(blob,stop):
            body=read(blob,stop)
            service.policy.revoke()
            return body

        with patch.object(service,"_read",side_effect=read_revoke), \
                patch.object(service.backend,"run") as run, \
                patch("blackchpok_ide.codemesh_media_service.monotonic",return_value=100.0):
            service._run()
        run.assert_not_called()
        self.assertEqual(service._state,"failed")
        self.assertIsNone(service._output)
        self.assertIsNone(service._uncertain)

    def test_restart_after_admission_before_backend_launch(self):
        service,client,_=self.service()
        self.assertTrue(client.upload(io.BytesIO(PROMPT),sha256(PROMPT).hexdigest()))
        # Simulate the durable admission/launch gap without starting a model.
        self.assertTrue(service.store.claim_job(self.request.digest,
                                               self.request.expires,now=100))
        restarted,client,_=self.service()
        with patch.object(restarted.backend,"run") as run:
            report=client.submit()
            self.assertEqual(report["state"],"deferred")
            self.assertIs(report["spend_authorized"],False)
            self.assertIsNone(restarted._thread)
            self.assertIsNone(client.result())
            run.assert_not_called()

    def test_completed_attempt_is_not_rerun_after_restart(self):
        service,client,_=self.service()
        self.assertTrue(client.upload(io.BytesIO(PROMPT),sha256(PROMPT).hexdigest()))
        client.submit()
        service._thread.join(timeout=3)
        self.assertFalse(service._thread.is_alive())
        self.assertEqual(client.status()["state"],"completed")
        restarted,client,_=self.service()
        with patch.object(restarted.backend,"run") as run:
            report=client.submit()
            self.assertEqual(report["state"],"deferred")
            self.assertNotIn("result",report)
            self.assertIs(report["spend_authorized"],False)
            self.assertIsNone(client.result())
            self.assertIsNone(restarted._thread)
            run.assert_not_called()

    def test_revoked_grant_blocks_reopened_client_and_provider(self):
        from blackchpok_ide.codemesh_protocol import canonical

        service,client,_=self.service()
        self.assertTrue(client.upload(io.BytesIO(PROMPT),sha256(PROMPT).hexdigest()))
        service.policy.revoke()
        restarted,client,_=self.service()
        with patch.object(restarted.backend,"run") as run:
            with self.assertRaises(PermissionError):
                client.submit()
            with self.assertRaises(PermissionError):
                client.result()
            # Test provider enforcement independently of the local client gate
            # using the synthetic signed in-process fixture only.
            with self.assertRaises(PermissionError):
                client.transport._exchange("job",canonical({"request":self.request.digest}),
                                           self.request,client.policy)
            self.assertIsNone(restarted._thread)
            run.assert_not_called()
            self.assertEqual(client.cancel()["state"],"canceled")

    def test_fresh_attempt_with_separate_grant_after_interruption(self):
        from dataclasses import replace

        service,client,_=self.service()
        self.assertTrue(client.upload(io.BytesIO(PROMPT),sha256(PROMPT).hexdigest()))
        self.assertTrue(service.store.claim_job(self.request.digest,
                                               self.request.expires,now=100))
        old_digest=self.request.digest
        # service() provisions explicit synthetic consent for this new attempt.
        self.request=replace(self.request,attempt="retry-attempt")
        self.assertNotEqual(self.request.digest,old_digest)
        restarted,client,_=self.service()
        client.submit()
        restarted._thread.join(timeout=3)
        self.assertFalse(restarted._thread.is_alive())
        self.assertEqual(client.status()["state"],"completed")
        self.assertIsNotNone(client.result())
        self.assertFalse(restarted.store.claim_job(old_digest,200,now=100))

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


class MediaTransferAcknowledgementTests(unittest.TestCase):
    """Synthetic control replies; no network or actual provider storage."""

    def fixture(self, body=b"synthetic", received=0):
        import base64
        import json
        from types import SimpleNamespace as NS
        from unittest.mock import Mock
        from blackchpok_ide.codemesh_protocol import canonical
        from blackchpok_ide.codemesh_privacy import BlobDisclosure

        blob=BlobDisclosure.from_approved_bytes(body,classification="synthetic")
        state=NS(revoked=False,canceled=False,received=received,
                 after_begin=lambda reply:reply,after_put=lambda reply:reply)
        client=object.__new__(MediaClient)
        client.request=NS(digest=D)
        client.transport=NS(peer_key="b"*64)

        def authorize(*,recipient):
            if state.revoked or recipient!=client.transport.peer_key:
                raise PermissionError("Fixture consent withdrawn")
            return NS(blobs=(blob,))

        def authorize_chunk(*,recipient,digest,offset,body):
            authorize(recipient=recipient)
            if digest!=blob.digest or not blob.verify_chunk(offset,body):
                raise PermissionError("Fixture chunk outside approved bytes")

        def exchange(kind,raw,*,request,privacy):
            if kind=="cancel":
                return canonical({"state":"canceled"})
            data=json.loads(raw)
            if data["op"]=="begin":
                return canonical(state.after_begin({"received":state.received}))
            self.assertEqual(data["offset"],state.received)
            state.received+=len(base64.b64decode(data["data"],validate=True))
            return canonical(state.after_put({"received":state.received,
                                               "complete":state.received==len(body)}))

        client.policy=NS(authorize=authorize,authorize_chunk=authorize_chunk)
        client.transport.exchange=Mock(side_effect=exchange)
        state.client=client
        state.upload=lambda:client.upload(io.BytesIO(body),blob.digest,
                                          stop=lambda:state.canceled)
        def change(key,value):
            def callback(reply):
                setattr(state,key,value)
                return reply
            return callback
        state.change=change
        return state

    def test_complete_resume_revoked(self):
        state=self.fixture(received=len(b"synthetic"))
        state.after_begin=state.change("revoked",True)
        with self.assertRaises(PermissionError):
            state.upload()

    def test_complete_resume_canceled(self):
        state=self.fixture(received=len(b"synthetic"))
        state.after_begin=state.change("canceled",True)
        self.assertFalse(state.upload())

    def test_last_put_revoked(self):
        state=self.fixture()
        state.after_put=state.change("revoked",True)
        with self.assertRaises(PermissionError):
            state.upload()

    def test_last_put_canceled(self):
        state=self.fixture()
        state.after_put=state.change("canceled",True)
        self.assertFalse(state.upload())

    def test_boolean_offset_rejected(self):
        state=self.fixture(body=b"x")
        state.after_put=lambda reply:dict(reply,received=True)
        with self.assertRaises(ValueError):
            state.upload()

    def test_cancel_after_revocation(self):
        state=self.fixture()
        state.revoked=True
        self.assertEqual(state.client._control("cancel",{}),{"state":"canceled"})

    def test_resume_from_partial(self):
        from blackchpok_ide.codemesh_transfer import MAX_CHUNK
        state=self.fixture(body=b"x"*MAX_CHUNK+b"y",received=MAX_CHUNK)
        self.assertTrue(state.upload())
        self.assertEqual(state.received,MAX_CHUNK+1)
        self.assertEqual(state.client.transport.exchange.call_count,2)

    def test_normal_upload(self):
        state=self.fixture()
        self.assertTrue(state.upload())
        self.assertEqual(state.received,len(b"synthetic"))

    def test_completed_resume_no_put(self):
        state=self.fixture(received=len(b"synthetic"))
        self.assertTrue(state.upload())
        self.assertEqual(state.client.transport.exchange.call_count,1)


class MediaStoredInputTests(unittest.TestCase):
    """Actual SQLite/AES-GCM storage with synthetic multi-chunk PNG data."""

    def setUp(self):
        import random
        import struct
        import zlib
        from blackchpok_ide.codemesh_privacy import BlobDisclosure
        from blackchpok_ide.codemesh_transfer import MAX_CHUNK
        from blackchpok_ide.codemesh_media_artifacts import SIGNATURE

        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path=Path(tmp.name)/"media.sqlite"
        self.chunk_size=MAX_CHUNK
        self.key=b"k"*32

        def chunk(kind,body):
            return (struct.pack(">I",len(body))+kind+body
                    +struct.pack(">I",zlib.crc32(kind+body)&0xffffffff))

        rng=random.Random(123)
        pixels=b"".join(b"\x00"+rng.randbytes(256*3) for _ in range(256))
        self.body=(SIGNATURE+chunk(b"IHDR",struct.pack(">IIBBBBB",256,256,8,2,0,0,0))
                   +chunk(b"IDAT",zlib.compress(pixels))+chunk(b"IEND",b""))
        self.assertEqual(inspect_png(self.body).width,256)
        self.assertTrue(MAX_CHUNK<len(self.body)<=2*MAX_CHUNK)
        self.blob=BlobDisclosure.from_approved_bytes(self.body,classification="synthetic")
        self.scope={self.blob.digest:self.blob}
        self.service=object.__new__(MediaService)
        self.service._blobs=self.scope

    def reopen(self):
        self.service.store=TransferStore(self.path,manifest=D,recipient="b"*64,
                                         storage_key=self.key)
        return self.service.store

    def put(self,offset,body):
        return self.service.store.put(self.blob.digest,offset,body,sha256(body).hexdigest(),
                                      authorized=self.scope)

    def begin_partial(self):
        store=self.reopen()
        self.assertEqual(store.begin(self.blob.digest,len(self.body),authorized=self.scope),0)
        self.put(0,self.body[:self.chunk_size])

    def complete(self):
        self.begin_partial()
        self.put(self.chunk_size,self.body[self.chunk_size:])
        self.reopen()

    def test_reopen_and_resume_verified_png(self):
        self.begin_partial()
        store=self.reopen()
        self.assertEqual(store.begin(self.blob.digest,len(self.body),authorized=self.scope),
                         self.chunk_size)
        with self.assertRaises(ValueError):
            self.service._read(self.blob,lambda:False)
        self.assertEqual(self.put(self.chunk_size,self.body[self.chunk_size:]),
                         (len(self.body),True))
        self.reopen()
        self.assertEqual(self.service._read(self.blob,lambda:False),self.body)

    def test_corrupt_encrypted_chunk_after_reopen(self):
        import sqlite3
        self.complete()
        with closing(sqlite3.connect(self.path)) as db, db:
            raw=db.execute("SELECT data FROM chunks WHERE offset=?",
                           (self.chunk_size,)).fetchone()[0]
            db.execute("UPDATE chunks SET data=? WHERE offset=?",
                       (raw[:-1]+bytes([raw[-1]^1]),self.chunk_size))
        self.reopen()
        with self.assertRaises(ValueError):
            self.service._read(self.blob,lambda:False)

    def test_plaintext_fixture_tamper_fails_original_commitment(self):
        import sqlite3
        self.key=None
        self.complete()
        tail=self.body[self.chunk_size:]
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("UPDATE chunks SET data=? WHERE offset=?",
                       (tail[:-1]+bytes([tail[-1]^1]),self.chunk_size))
        self.reopen()
        with self.assertRaisesRegex(ValueError,"Stored media differs from consent"):
            self.service._read(self.blob,lambda:False)

    def test_wrong_final_chunk_rolls_back_and_allows_verified_resume(self):
        self.begin_partial()
        tail=self.body[self.chunk_size:]
        with self.assertRaises(ValueError):
            self.put(self.chunk_size,tail[:-1]+bytes([tail[-1]^1]))
        store=self.reopen()
        self.assertEqual(store.begin(self.blob.digest,len(self.body),authorized=self.scope),
                         self.chunk_size)
        self.assertEqual(self.put(self.chunk_size,tail),(len(self.body),True))
        self.assertEqual(self.service._read(self.blob,lambda:False),self.body)



    def abrupt_transfer(self,phase):
        import subprocess
        import sys

        fixture=self.path.with_suffix(".png")
        fixture.write_bytes(self.body)
        # The child imports the actual repository store. os._exit bypasses
        # Python cleanup, including contextmanager rollback/close handlers.
        child = '''
import os, sys
from contextlib import contextmanager
from hashlib import sha256
from pathlib import Path
from blackchpok_ide.codemesh_transfer import TransferStore, MAX_CHUNK

path, fixture, phase = sys.argv[1:]
body = Path(fixture).read_bytes()
digest = sha256(body).hexdigest()
allowed = {digest}
store = TransferStore(path, manifest="a"*64, recipient="b"*64, storage_key=b"k"*32)
assert store.begin(digest,len(body),authorized=allowed)==0
first = body[:MAX_CHUNK]
assert store.put(digest,0,first,sha256(first).hexdigest(),authorized=allowed)==(MAX_CHUNK,False)
if phase == "first_committed":
    os._exit(73)
if phase == "final_uncommitted":
    original = store._db
    @contextmanager
    def interrupt_commit():
        with original() as db:
            yield db
            os._exit(73)
    store._db = interrupt_commit
elif phase != "final_committed":
    raise ValueError("Unknown fixture phase")
tail = body[MAX_CHUNK:]
assert store.put(digest,MAX_CHUNK,tail,sha256(tail).hexdigest(),authorized=allowed)==(len(body),True)
if phase == "final_uncommitted":
    raise AssertionError("Expected abrupt termination inside transaction")
os._exit(73)
'''
        result=subprocess.run(
            [sys.executable,"-c",child,str(self.path),str(fixture),phase],
            cwd=Path(__file__).resolve().parents[1],
            capture_output=True,timeout=30,
        )
        self.assertEqual(result.returncode,73,result.stderr.decode(errors="replace"))

    def recover_partial_after_exit(self,phase):
        self.abrupt_transfer(phase)
        store=self.reopen()
        self.assertEqual(store.begin(self.blob.digest,len(self.body),authorized=self.scope),
                         self.chunk_size)
        with self.assertRaises(ValueError):
            self.service._read(self.blob,lambda:False)
        self.assertEqual(self.put(self.chunk_size,self.body[self.chunk_size:]),
                         (len(self.body),True))
        self.reopen()
        self.assertEqual(self.service._read(self.blob,lambda:False),self.body)

    def test_abrupt_exit_after_first_commit(self):
        self.recover_partial_after_exit("first_committed")

    def test_abrupt_exit_before_final_commit(self):
        self.recover_partial_after_exit("final_uncommitted")

    def test_abrupt_exit_after_final_commit(self):
        self.abrupt_transfer("final_committed")
        store=self.reopen()
        self.assertEqual(store.begin(self.blob.digest,len(self.body),authorized=self.scope),
                         len(self.body))
        self.assertEqual(self.service._read(self.blob,lambda:False),self.body)
        self.assertEqual(self.put(self.chunk_size,self.body[self.chunk_size:]),
                         (len(self.body),True))


if __name__=="__main__":
    unittest.main()
