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
            return canonical({"op":"put","digest":self.blob.digest,"offset":0,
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

    def test_scope_and_chunk_commitments(self):
        self.assertTrue(self.blob.verify_chunk(0,self.body))
        self.assertFalse(self.blob.verify_chunk(0,b"x"*len(self.body)))
        with self.assertRaises(PermissionError):
            self.policy().authorize_blob(self.request,recipient=PEER,digest=OTHER,
                                         size=len(self.body))


if __name__=="__main__":
    unittest.main()
