import unittest
from unittest.mock import patch
from blackchpok_light import hybrid_session as hs

class HybridTests(unittest.TestCase):
    def test_missing_backend_never_falls_back(self):
        with patch.object(hs,"_pq",side_effect=PermissionError("unavailable")):
            with self.assertRaises(PermissionError):
                hs.Identity.generate()

    def peers(self):
        try:
            return hs.Identity.generate(),hs.Identity.generate()
        except (PermissionError,ImportError,NotImplementedError) as exc:
            self.skipTest("Actual hybrid backend unavailable: "+type(exc).__name__)
        except Exception as exc:
            from cryptography.exceptions import UnsupportedAlgorithm
            if isinstance(exc,UnsupportedAlgorithm):
                self.skipTest("Actual hybrid backend unavailable")
            raise

    def test_actual_hybrid_roundtrip_and_one_shot(self):
        a,b=self.peers()
        opts=dict(scope="a"*64,clock=lambda:100)
        i=hs.Initiator(a,b.peer,**opts)
        r=hs.Responder(b,a.peer,i.offer(),**opts)
        send,confirm=i.finish(r.response())
        receive=r.finish(confirm)
        wire=send.seal("CHAT_ENVELOPE",b"synthetic encrypted message")
        self.assertEqual(receive.open("CHAT_ENVELOPE",wire),b"synthetic encrypted message")
        with self.assertRaises(PermissionError):
            i.finish(r.response())
        with self.assertRaises(PermissionError):
            r.finish(confirm)

    def test_actual_hybrid_rejects_modified_signature_wrong_pin_and_confirmation(self):
        a,b=self.peers()
        opts=dict(scope="a"*64,clock=lambda:100)
        i=hs.Initiator(a,b.peer,**opts)
        offer=i.offer()
        with self.assertRaises(PermissionError):
            hs.Responder(b,a.peer,dict(offer,pq="0"*6618),**opts)
        with self.assertRaises(PermissionError):
            hs.Responder(b,a.peer,offer,**dict(opts,scope="b"*64))
        r=hs.Responder(b,a.peer,offer,**opts)
        response=r.response()
        with self.assertRaises(PermissionError):
            i.finish(dict(response,confirm="0"*64))
        with self.assertRaises(PermissionError):
            r.finish(dict(transcript="0"*64,confirm="0"*64))

    def test_actual_hybrid_encrypted_frame_over_connected_local_stream(self):
        import socket
        import time
        from blackchpok_light import review_wire as wire, relay_policy as rp, reward_binding as rb
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        a,b=self.peers()
        opts=dict(scope="a"*64,clock=lambda:100)
        left,right=socket.socketpair()
        with left,right:
            deadline=time.monotonic()+10
            def exchange(sender,receiver,message):
                wire.write_frame(sender,wire.encode(message),handshake=True,deadline=deadline)
                return wire.decode(wire.read_frame(receiver,handshake=True,deadline=deadline))
            initiator=hs.Initiator(a,b.peer,**opts)
            offer=exchange(left,right,initiator.offer())
            responder=hs.Responder(b,a.peer,offer,**opts)
            response=exchange(right,left,responder.response())
            source,confirmation=initiator.finish(response)
            target=responder.finish(exchange(left,right,confirmation))
            issuer,relay=Ed25519PrivateKey.generate(),Ed25519PrivateKey.generate()
            relay_id=rb.public_hex(relay)
            policy=rp.RelayPolicy(scope=opts["scope"],relay=relay_id,issuer=rb.public_hex(issuer),
                                  allowed=frozenset({"CHAT_ENVELOPE"}),clock=lambda:100)
            ticket=rp.issue(issuer,scope=opts["scope"],instance=policy.instance,relay=relay_id,
                            peer=a.peer.identity,circuit="b"*64,kind="CHAT_ENVELOPE",
                            issued=100,expires=110,quota=1024)
            circuit=policy.admit(ticket,authenticated_peer=a.peer.identity)
            plaintext=b"synthetic private chat"
            ciphertext=source.seal("CHAT_ENVELOPE",plaintext)
            self.assertNotIn(plaintext,ciphertext)
            admission=policy.accept_frame(authenticated_peer=a.peer.identity,circuit=circuit,
                                          kind="CHAT_ENVELOPE",sequence=0,payload=ciphertext)
            self.assertFalse(admission["activation_authorized"])
            wire.write_frame(left,ciphertext,handshake=False,deadline=deadline)
            received=wire.read_frame(right,handshake=False,deadline=deadline)
            self.assertEqual(target.open("CHAT_ENVELOPE",received),plaintext)
            with self.assertRaises(PermissionError):
                policy.accept_frame(authenticated_peer=a.peer.identity,circuit=circuit,
                                    kind="CHAT_ENVELOPE",sequence=0,payload=ciphertext)

    def test_actual_hybrid_rejects_expired_offer(self):
        a,b=self.peers()
        i=hs.Initiator(a,b.peer,scope="a"*64,clock=lambda:100)
        with self.assertRaises(PermissionError):
            hs.Responder(b,a.peer,i.offer(),scope="a"*64,clock=lambda:160)
