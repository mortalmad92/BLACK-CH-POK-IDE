"""Bounded canonical frame codec for an already connected review stream.

No dialing, listening, routing, file forwarding or endpoint persistence.
An explicit caller deadline and authenticated hybrid handshake are required
before sending confidential encrypted application envelopes.
"""
import json
import struct
import time
from . import reward_binding as rb, transport
from .relay_envelope import MAX_FRAME

MAX_HANDSHAKE=16*1024

def _limit(handshake):
    if type(handshake) is not bool:
        raise ValueError("Explicit frame type required")
    return MAX_HANDSHAKE if handshake else MAX_FRAME

def _deadline(deadline):
    now=time.monotonic()
    if type(deadline) not in (int,float) or not now<deadline<=now+30:
        raise ValueError("Explicit bounded stream deadline required")
    return deadline

def write_frame(sock,payload,*,handshake,deadline):
    if type(payload) is not bytes or not 1<=len(payload)<=_limit(handshake):
        raise ValueError("Invalid review frame size")
    sock.settimeout(transport._remaining(_deadline(deadline)))
    sock.sendall(struct.pack("!I",len(payload))+payload)

def read_frame(sock,*,handshake,deadline):
    deadline=_deadline(deadline)
    size=struct.unpack("!I",transport._read_exact(sock,4,deadline=deadline))[0]
    if not 1<=size<=_limit(handshake):
        raise ValueError("Invalid review frame size")
    return transport._read_exact(sock,size,deadline=deadline)

def encode(message):
    if type(message) is not dict:
        raise ValueError("Expected handshake object")
    raw=rb.canonical(message)
    if not 1<=len(raw)<=MAX_HANDSHAKE:
        raise ValueError("Invalid handshake size")
    return raw

def decode(raw):
    if type(raw) is not bytes or not 1<=len(raw)<=MAX_HANDSHAKE:
        raise ValueError("Invalid handshake size")
    def unique(pairs):
        result={}
        for k,v in pairs:
            if k in result:
                raise ValueError("Duplicate handshake field")
            result[k]=v
        return result
    def invalid(_):
        raise ValueError("Invalid handshake constant")
    try:
        value=json.loads(raw.decode("ascii"),object_pairs_hook=unique,parse_constant=invalid)
        if type(value) is not dict or encode(value)!=raw:
            raise ValueError("Noncanonical handshake")
        return value
    except (UnicodeError,RecursionError) as exc:
        raise ValueError("Invalid handshake encoding") from exc
