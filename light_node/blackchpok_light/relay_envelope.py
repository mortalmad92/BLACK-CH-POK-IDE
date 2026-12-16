"""Isolated end-to-end encrypted relay envelope using an established secret.

A trusted endpoint handshake must independently authenticate both identities
and establish a fresh 32-byte shared secret and unique session identifier.
The relay never receives that secret. No live handshake or network is
implemented here. This is classical symmetric cryptography, not evidence
of a completed post-quantum migration.
"""
from __future__ import annotations

import os
import struct
import threading
from cryptography.exceptions import InvalidTag
from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.ciphers.aead import ChaCha20Poly1305
from cryptography.hazmat.primitives.kdf.hkdf import HKDF
from . import reward_binding as rb

DOMAIN=b"BLACKCHPOK:LIGHT:E2E-REVIEW:v1"
KINDS={"CHAT_ENVELOPE":1,"SESSION_SIGNAL":2,"RECOVERY_ENVELOPE":3}
MAX_FRAME=64*1024
# 1 kind byte + 8 sequence bytes + 12 random nonce bytes + 16 tag bytes
OVERHEAD=37
MAX_PAYLOAD=MAX_FRAME-OVERHEAD
MAX_MESSAGES=4096
MAX_SESSION_BYTES=16*1024*1024

class EnvelopeSession:
    """Endpoint-only volatile state; no plaintext, keys or endpoints on disk.

    Fresh handshake secret/session required for every reconnect; do not
    reconstruct an old session or restore counters after restart.
    """
    def __init__(self,*,secret,scope,session,initiator,responder,role):
        if (type(secret) is not bytes or len(secret)!=32 or secret==bytes(32)
                or not all(rb._hex(x,64) for x in (scope,session,initiator,responder))
                or initiator==responder or role not in ("initiator","responder")):
            raise ValueError("Invalid established session")
        context=bytes.fromhex(scope+session+initiator+responder)
        self._aad=DOMAIN+b":"+context
        derived=HKDF(algorithm=hashes.SHA256(),length=64,
                     salt=bytes.fromhex(session),info=self._aad).derive(secret)
        first,second=derived[:32],derived[32:]
        if role=="initiator":
            self._send,self._receive=ChaCha20Poly1305(first),ChaCha20Poly1305(second)
            self._send_direction,self._receive_direction=b"I",b"R"
        else:
            self._send,self._receive=ChaCha20Poly1305(second),ChaCha20Poly1305(first)
            self._send_direction,self._receive_direction=b"R",b"I"
        self._send_seq=self._recv_seq=self._sent=self._received=0
        self._lock=threading.Lock()
        self._closed=False

    def _require_open(self):
        if self._closed:
            raise PermissionError("Encrypted review session closed")

    def seal(self,kind,payload):
        if (type(kind) is not str or kind not in KINDS or type(payload) is not bytes
                or not 1<=len(payload)<=MAX_PAYLOAD):
            raise ValueError("Invalid encrypted envelope payload")
        with self._lock:
            self._require_open()
            if self._send_seq>=MAX_MESSAGES or self._sent+len(payload)>MAX_SESSION_BYTES:
                raise PermissionError("Session quota exhausted")
            header=struct.pack("!BQ",KINDS[kind],self._send_seq)
            nonce=os.urandom(12)
            ciphertext=self._send.encrypt(nonce,payload,self._aad+self._send_direction+header)
            self._send_seq+=1
            self._sent+=len(payload)
            return header+nonce+ciphertext

    def open(self,kind,frame):
        if (type(kind) is not str or kind not in KINDS or type(frame) is not bytes
                or not OVERHEAD<len(frame)<=MAX_FRAME):
            raise ValueError("Invalid encrypted envelope frame")
        with self._lock:
            self._require_open()
            header,nonce=frame[:9],frame[9:21]
            code,seq=struct.unpack("!BQ",header)
            if (code!=KINDS[kind] or seq!=self._recv_seq or seq>=MAX_MESSAGES
                    or self._received+len(frame)-OVERHEAD>MAX_SESSION_BYTES):
                raise PermissionError("Wrong envelope type, sequence or quota")
            try:
                payload=self._receive.decrypt(nonce,frame[21:],self._aad+self._receive_direction+header)
            except InvalidTag as exc:
                raise PermissionError("Envelope authentication failed") from exc
            self._recv_seq+=1
            self._received+=len(payload)
            return payload

    def close(self):
        with self._lock:
            self._closed=True
            self._send=self._receive=None
