import socket
import time
import unittest
from concurrent.futures import ThreadPoolExecutor
from unittest.mock import patch
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.exceptions import UnsupportedAlgorithm
from blackchpok_light import hybrid_session as hs, review_channel as rc, relay_bridge_review as bridge
from blackchpok_light import relay_policy as rp, reward_binding as rb

class ChannelTests(unittest.TestCase):
    def identities(self,count):
        try:
            return [hs.Identity.generate() for _ in range(count)]
        except (PermissionError,ImportError,UnsupportedAlgorithm,NotImplementedError):
            self.skipTest("Actual hybrid backend unavailable")

    def pair(self,a,b,scope):
        left,right=socket.socketpair()
        self.addCleanup(left.close)
        self.addCleanup(right.close)
        deadline=time.monotonic()+10
        with ThreadPoolExecutor(max_workers=1) as pool:
            future=pool.submit(rc.accept_review,right,b,a.peer,scope=scope,deadline=deadline)
            source=rc.connect_review(left,a,b.peer,scope=scope,deadline=deadline)
            self.addCleanup(source.close)
            target=future.result(timeout=12)
            self.addCleanup(target.close)
        return source,target

    def test_channel_pins_mutually_authenticated_peer_and_closes_on_wrong_kind(self):
        a,b=self.identities(2)
        scope="a"*64
        left,right=self.pair(a,b,scope)
        self.assertEqual(left.peer,b.peer.identity)
        self.assertEqual(right.peer,a.peer.identity)
        end=time.monotonic()+5
        left.send("CHAT_ENVELOPE",b"synthetic",deadline=end)
        self.assertEqual(right.receive("CHAT_ENVELOPE",deadline=end),b"synthetic")
        left.send("CHAT_ENVELOPE",b"next",deadline=end)
        with self.assertRaises(PermissionError):
            right.receive("SESSION_SIGNAL",deadline=end)
        with self.assertRaises(PermissionError):
            right.send("CHAT_ENVELOPE",b"refused",deadline=end)

    def test_two_dedicated_relays_deliver_same_opaque_endpoint_ciphertext(self):
        a,r1,r2,b=self.identities(4)
        scope="a"*64
        left,in1=self.pair(a,r1,scope)
        out1,in2=self.pair(r1,r2,scope)
        out2,right=self.pair(r2,b,scope)
        # End-to-end keys are established independently of the three hop keys.
        i=hs.Initiator(a,b.peer,scope=scope)
        r=hs.Responder(b,a.peer,i.offer(),scope=scope)
        source,confirmation=i.finish(r.response())
        target=r.finish(confirmation)
        self.addCleanup(source.close)
        self.addCleanup(target.close)
        issuer=Ed25519PrivateKey.generate()
        def route(inbound,outbound,circuit):
            policy=rp.RelayPolicy(scope=scope,relay=inbound.local,issuer=rb.public_hex(issuer),
                                  allowed=frozenset({"CHAT_ENVELOPE"}),clock=lambda:100)
            ticket=rp.issue(issuer,scope=scope,instance=policy.instance,relay=inbound.local,
                            peer=inbound.peer,circuit=circuit,kind="CHAT_ENVELOPE",
                            issued=100,expires=110,quota=1024)
            result=bridge.DedicatedBridge(policy,inbound,outbound,ticket,
                                         expected_next=outbound.peer,kind="CHAT_ENVELOPE")
            self.addCleanup(result.close)
            return result
        first=route(in1,out1,"1"*64)
        second=route(in2,out2,"2"*64)
        content=b"synthetic end-to-end message"
        inner=source.seal("CHAT_ENVELOPE",content)
        self.assertNotIn(content,inner)
        end=time.monotonic()+10
        left.send("CHAT_ENVELOPE",inner,deadline=end)
        self.assertEqual(first.forward_once(deadline=end)["bytes"],len(inner))
        self.assertEqual(second.forward_once(deadline=end)["bytes"],len(inner))
        received=right.receive("CHAT_ENVELOPE",deadline=end)
        self.assertEqual(received,inner)
        self.assertEqual(target.open("CHAT_ENVELOPE",received),content)
        with self.assertRaises(PermissionError):
            target.open("CHAT_ENVELOPE",received)

    def test_wrong_peer_pin_never_releases_channel(self):
        a,b,wrong=self.identities(3)
        left,right=socket.socketpair()
        self.addCleanup(left.close)
        self.addCleanup(right.close)
        deadline=time.monotonic()+5
        with ThreadPoolExecutor(max_workers=1) as pool:
            future=pool.submit(rc.accept_review,right,b,wrong.peer,scope="a"*64,deadline=deadline)
            with self.assertRaises((PermissionError,OSError,ValueError)):
                rc.connect_review(left,a,b.peer,scope="a"*64,deadline=deadline)
            with self.assertRaises(PermissionError):
                future.result(timeout=6)
        self.assertEqual(left.fileno(),-1)
        self.assertEqual(right.fileno(),-1)
