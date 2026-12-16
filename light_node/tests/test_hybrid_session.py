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

    def test_actual_hybrid_rejects_expired_offer(self):
        a,b=self.peers()
        i=hs.Initiator(a,b.peer,scope="a"*64,clock=lambda:100)
        with self.assertRaises(PermissionError):
            hs.Responder(b,a.peer,i.offer(),scope="a"*64,clock=lambda:160)
