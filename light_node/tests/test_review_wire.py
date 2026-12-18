import socket
import struct
import time
import unittest
from blackchpok_light import review_wire as wire

class ReviewWireTests(unittest.TestCase):
    def test_canonical_parser_rejects_duplicates_whitespace_and_oversize(self):
        self.assertEqual(wire.decode(wire.encode({"a":1})),{"a":1})
        for raw in (b'{"a":1,"a":2}',b'{ "a":1}',b'{"a":NaN}',b'[]',b'x'*(wire.MAX_HANDSHAKE+1)):
            with self.assertRaises(ValueError):
                wire.decode(raw)

    def test_stream_rejects_oversize_before_reading_body(self):
        left,right=socket.socketpair()
        with left,right:
            left.sendall(struct.pack("!I",wire.MAX_HANDSHAKE+1))
            with self.assertRaises(ValueError):
                wire.read_frame(right,handshake=True,deadline=time.monotonic()+5)
            with self.assertRaises(ValueError):
                wire.write_frame(left,b'x',handshake=True,deadline=time.monotonic()-1)
