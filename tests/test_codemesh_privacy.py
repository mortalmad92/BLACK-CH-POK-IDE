# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: GPU-18 exercise the real guarded executor clock in inbound consent tests.
"""Deferred tests for the local disclosure boundary, no real data or network."""
import io
import unittest
from dataclasses import replace
from hashlib import sha256

from blackchpok_ide.codemesh_execution import RemoteRequest
from blackchpok_ide.codemesh_privacy import BlobDisclosure, DisclosureGrant, DisclosurePolicy
from blackchpok_ide.codemesh_client import ThinClient
from blackchpok_ide.codemesh_transport import TestnetClient
from blackchpok_ide.codemesh_protocol import canonical

D="a"*64
PEER="b"*64
OTHER="c"*64


class FakeTransport(TestnetClient):
    def __init__(self):
        self.manifest=D
        self.peer_key=PEER
        self.calls=[]

    def _exchange(self,kind,body,request,privacy):
        self.calls.append((kind,body))
        return canonical({"received":0})


class DisclosureTests(unittest.TestCase):
    def setUp(self):
        self.now=100
        self.body=b"synthetic fixture"
        self.blob=BlobDisclosure.from_approved_bytes(self.body,classification="synthetic")
        self.request=RemoteRequest(D,"piece","attempt",D,"coder",PEER,D,
            (self.blob.digest,),len(self.body),0,200)

    def policy(self,blob=None):
        return DisclosurePolicy(D,(DisclosureGrant(self.request.digest,PEER,180,
            (blob or self.blob,)),),clock=lambda:self.now)

    def client(self,policy):
        self.transport=FakeTransport()
        return ThinClient(self.transport,authorized_jobs=(self.request.digest,),
                          authorized_blobs=(self.blob.digest,),privacy=policy)

    def test_expiry_and_wrong_recipient(self):
        policy=self.policy()
        self.assertEqual(policy.authorize(self.request,recipient=PEER).blobs,(self.blob,))
        with self.assertRaises(PermissionError):
            policy.authorize(self.request,recipient=OTHER)
        with self.assertRaises(PermissionError):
            policy.authorize(replace(self.request,role="verifier"),recipient=PEER)
        self.now=180
        with self.assertRaises(PermissionError):
            policy.authorize(self.request,recipient=PEER)

    def test_private_secret_unknown_blocked_before_network(self):
        for classification in ("private","confidential","secret","unknown"):
            client=self.client(self.policy(replace(self.blob,classification=classification)))
            with self.assertRaises(PermissionError):
                client.upload(self.blob.digest,len(self.body),io.BytesIO(self.body),
                              request=self.request)
            self.assertEqual(self.transport.calls,[])

    def test_absent_grant_blocks_before_network(self):
        client=self.client(None)
        with self.assertRaises(PermissionError):
            client.upload(self.blob.digest,len(self.body),io.BytesIO(self.body),
                          request=self.request)
        with self.assertRaises(PermissionError):
            client.submit(self.request)
        self.assertEqual(self.transport.calls,[])

    def test_modified_stream_never_sends_unapproved_chunk(self):
        client=self.client(self.policy())
        changed=b"x"*len(self.body)
        with self.assertRaises(PermissionError):
            client.upload(self.blob.digest,len(changed),io.BytesIO(changed),
                          request=self.request)
        # Only approved digest/size begin metadata was sent, never changed bytes.
        self.assertEqual(len(self.transport.calls),1)
        self.assertNotIn(changed,self.transport.calls[0][1])

    def test_transport_rejects_raw_payloads_before_network(self):
        transport=FakeTransport()
        for kind,body in (("job",canonical({"prompt":"synthetic"})),
                          ("blob",canonical({"op":"begin","digest":self.blob.digest,"size":self.blob.size})),
                          ("status",canonical({"job":D,"prompt":"synthetic"})),
                          ("offer",canonical({"job":D}))):
            with self.assertRaises(PermissionError):
                transport.exchange(kind,body)
        self.assertEqual(transport.calls,[])

    def test_transport_checks_exact_chunk_and_live_consent(self):
        import base64
        from dataclasses import asdict
        transport=FakeTransport()
        policy=self.policy()
        def put(body):
            return canonical({"job":self.request.digest,"op":"put","digest":self.blob.digest,"offset":0,
                "data":base64.b64encode(body).decode("ascii"),
                "chunk_digest":sha256(body).hexdigest()})
        with self.assertRaises(PermissionError):
            transport.exchange("blob",put(b"x"*len(self.body)),request=self.request,privacy=policy)
        self.assertEqual(transport.calls,[])
        transport.exchange("blob",put(self.body),request=self.request,privacy=policy)
        transport.exchange("job",canonical(asdict(self.request)),request=self.request,privacy=policy)
        self.assertEqual(len(transport.calls),2)
        policy.revoke(self.request.digest)
        with self.assertRaises(PermissionError):
            transport.exchange("blob",put(self.body),request=self.request,privacy=policy)
        self.assertEqual(len(transport.calls),2)

    def test_inbound_exact_job_scope_expiry_and_no_blob_reads(self):
        from dataclasses import asdict
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from blackchpok_ide.codemesh_wire import seal, public_key_hex
        from blackchpok_ide.codemesh_service import GrantedService
        from blackchpok_ide.codemesh_transfer import TransferStore
        from blackchpok_ide.codemesh_background import BackgroundExecutor
        from blackchpok_ide.provider_admission import OwnerFirstAdmission
        from unittest.mock import Mock
        import base64

        buyer=Ed25519PrivateKey.generate()
        key=public_key_hex(buyer)
        other_blob=BlobDisclosure.from_approved_bytes(b"other",classification="synthetic")
        other=replace(self.request,attempt_id="other",blob_digests=(other_blob.digest,),
                      input_bytes=other_blob.size)
        policy=DisclosurePolicy(D,(
            DisclosureGrant(self.request.digest,PEER,180,(self.blob,)),
            DisclosureGrant(other.digest,PEER,170,(other_blob,))),clock=lambda:self.now)
        # Keep the real clock/rollback policy; mock only execution-side I/O.
        # The older whole-object mock returned a Mock from _now(), causing
        # legitimate inbound grants to fail closed before their scope checks.
        executor=BackgroundExecutor(OwnerFirstAdmission(),admit=lambda request:True,
            execute=lambda request,stop:b"fixture",clock=lambda:self.now)
        executor.state=Mock(return_value=None)
        executor.submit=Mock(return_value=True)
        executor.cancel=Mock(return_value=True)
        with TemporaryDirectory() as directory:
            store=TransferStore(Path(directory)/"transfer.db",manifest=D,recipient=PEER)
            service=GrantedService(executor=executor,store=store,
                job_grants={self.request:key,other:key},policy=policy)
            def call(kind, data, *, allowed=True):
                body=canonical(data)
                header,_=seal(buyer,network="testnet",manifest=D,recipient=PEER,
                              kind=kind,body=body,now=self.now)
                self.assertIs(service.authorize(header,body),allowed)
                if allowed:
                    return service.dispatch(header,body)
                with self.assertRaises(PermissionError):
                    service.dispatch(header,body)
            begin={"job":self.request.digest,"op":"begin","digest":self.blob.digest,
                   "size":self.blob.size}
            call("blob",{**begin,"job":other.digest},allowed=False)
            call("blob",{**begin,"size":self.blob.size+1},allowed=False)
            call("blob",{k:v for k,v in begin.items() if k!="job"},allowed=False)
            call("blob",begin)
            chunk={"job":self.request.digest,"op":"put","digest":self.blob.digest,
                   "offset":0,"data":base64.b64encode(self.body).decode("ascii"),
                   "chunk_digest":sha256(self.body).hexdigest()}
            call("blob",{**chunk,"data":base64.b64encode(b"x"*len(self.body)).decode("ascii"),
                         "chunk_digest":sha256(b"x"*len(self.body)).hexdigest()},allowed=False)
            call("blob",chunk)
            call("blob",{"job":self.request.digest,"op":"read","digest":self.blob.digest,
                         "offset":0},allowed=False)
            call("job",asdict(self.request))
            executor.submit.assert_called_once()
            guard=executor.submit.call_args.kwargs["authorized"]
            self.assertTrue(guard(self.request))
            self.now=170
            call("status",{"job":other.digest},allowed=False)
            self.assertTrue(guard(self.request))
            call("cancel",{"job":self.request.digest})
            self.assertFalse(guard(self.request))
            executor.cancel.assert_called_once_with(self.request.digest)
            call("blob",begin,allowed=False)
            call("job",asdict(self.request),allowed=False)
            call("status",{"job":self.request.digest},allowed=False)
            call("result",{"job":self.request.digest,"offset":0},allowed=False)
            # Other grant has not been revoked, but its expiry must not be
            # reopened by rolling back the executor clock.
            self.now=169
            call("blob",{"job":other.digest,"op":"begin","digest":other_blob.digest,
                         "size":other_blob.size},allowed=False)
            self.assertFalse(guard(other))
            call("cancel",{"job":other.digest})
            executor.cancel.assert_called_with(other.digest)
            executor.submit.assert_called_once()

    def test_transport_rejects_wrong_job_and_legacy_blob_shape(self):
        transport=FakeTransport()
        policy=self.policy()
        payload={"job":OTHER,"op":"begin","digest":self.blob.digest,"size":self.blob.size}
        for data in (payload,{k:v for k,v in payload.items() if k!="job"}):
            with self.assertRaises(PermissionError):
                transport.exchange("blob",canonical(data),request=self.request,privacy=policy)
        self.assertEqual(transport.calls,[])

    def test_scope_and_chunk_commitments(self):
        self.assertTrue(self.blob.verify_chunk(0,self.body))
        self.assertFalse(self.blob.verify_chunk(0,b"x"*len(self.body)))
        with self.assertRaises(PermissionError):
            self.policy().authorize_blob(self.request,recipient=PEER,digest=OTHER,
                                         size=len(self.body))


if __name__=="__main__":
    unittest.main()
