import secrets
import unittest
from blackchpok_light import relay_envelope as re

class EnvelopeTests(unittest.TestCase):
    def setUp(self):
        self.opts=dict(secret=secrets.token_bytes(32),scope="a"*64,session=secrets.token_hex(32),
                       initiator="b"*64,responder="c"*64)
        self.sender=re.EnvelopeSession(**self.opts,role="initiator")
        self.receiver=re.EnvelopeSession(**self.opts,role="responder")
        self.kind="CHAT_ENVELOPE"

    def test_bidirectional_encrypted_payload_and_replay(self):
        content=b"synthetic confidential chat message"
        wire=self.sender.seal(self.kind,content)
        self.assertNotIn(content,wire)
        self.assertEqual(self.receiver.open(self.kind,wire),content)
        with self.assertRaises(PermissionError):
            self.receiver.open(self.kind,wire)
        reply=self.receiver.seal("SESSION_SIGNAL",b"ack")
        self.assertEqual(self.sender.open("SESSION_SIGNAL",reply),b"ack")

    def test_tampering_wrong_session_direction_and_type_do_not_advance(self):
        first=self.sender.seal(self.kind,b"first")
        second=self.sender.seal(self.kind,b"second")
        different=re.EnvelopeSession(**dict(self.opts,session=secrets.token_hex(32)),role="responder")
        for target,kind,frame in ((different,self.kind,first),(self.sender,self.kind,first),
                (self.receiver,"SESSION_SIGNAL",first),(self.receiver,self.kind,second),
                (self.receiver,self.kind,first[:-1]+bytes([first[-1]^1]))):
            with self.assertRaises(PermissionError):
                target.open(kind,frame)
        self.assertEqual(self.receiver.open(self.kind,first),b"first")
        self.assertEqual(self.receiver.open(self.kind,second),b"second")

    def test_frame_limit_and_closed_session(self):
        with self.assertRaises(ValueError):
            self.sender.seal("ARBITRARY_PROXY",b"x")
        with self.assertRaises(ValueError):
            self.sender.seal(self.kind,b"x"*(re.MAX_PAYLOAD+1))
        wire=self.sender.seal(self.kind,b"x"*re.MAX_PAYLOAD)
        self.assertEqual(len(wire),re.MAX_FRAME)
        self.assertEqual(len(self.receiver.open(self.kind,wire)),re.MAX_PAYLOAD)
        self.sender.close()
        with self.assertRaises(PermissionError):
            self.sender.seal(self.kind,b"x")
