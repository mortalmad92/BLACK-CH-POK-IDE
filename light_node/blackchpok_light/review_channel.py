"""Authenticated hybrid channels on caller-owned connected local test streams.

No dialer, listener, public proxy, discovery, execution or persistence.
Both ends must provision independent pinned keys out of band. A channel
owns its connected stream and closes on any failed handshake or frame.
"""
import threading
import time
from . import hybrid_session as hs, review_wire as wire

READY=b"BLACKCHPOK:LIGHT:HYBRID:REVIEW:READY:v1"
MAX_AGE=120

def _write(sock,message,deadline):
    wire.write_frame(sock,wire.encode(message),handshake=True,deadline=deadline)

def _read(sock,deadline):
    return wire.decode(wire.read_frame(sock,handshake=True,deadline=deadline))

class _Channel:
    def __init__(self,sock,session,*,scope,local,peer):
        self._sock,self._session=sock,session
        self._scope,self._local,self._peer=scope,local,peer
        self._expires=time.monotonic()+MAX_AGE
        self._lock=threading.RLock()
        self._closed=False

    @property
    def scope(self): return self._scope
    @property
    def local(self): return self._local
    @property
    def peer(self): return self._peer

    def _deadline(self,deadline):
        if self._closed or time.monotonic()>=self._expires:
            raise PermissionError("Review channel closed or expired")
        return min(wire._deadline(deadline),self._expires)

    def send(self,kind,payload,*,deadline):
        with self._lock:
            try:
                end=self._deadline(deadline)
                frame=self._session.seal(kind,payload)
                wire.write_frame(self._sock,frame,handshake=False,deadline=end)
            except BaseException:
                self.close()
                raise

    def receive(self,kind,*,deadline):
        with self._lock:
            try:
                end=self._deadline(deadline)
                frame=wire.read_frame(self._sock,handshake=False,deadline=end)
                return self._session.open(kind,frame)
            except BaseException:
                self.close()
                raise

    def close(self):
        with self._lock:
            if not self._closed:
                self._closed=True
                try:
                    self._session.close()
                finally:
                    self._sock.close()

def connect_review(sock,identity,peer,*,scope,deadline):
    """Initiator; returns only after authenticated responder readiness."""
    session=None
    try:
        deadline=wire._deadline(deadline)
        exchange=hs.Initiator(identity,peer,scope=scope)
        _write(sock,exchange.offer(),deadline)
        session,confirmation=exchange.finish(_read(sock,deadline))
        _write(sock,confirmation,deadline)
        ready=session.open("SESSION_SIGNAL",wire.read_frame(sock,handshake=False,deadline=deadline))
        if ready!=READY:
            raise PermissionError("Responder readiness not confirmed")
        return _Channel(sock,session,scope=scope,local=identity.peer.identity,peer=peer.identity)
    except BaseException:
        if session is not None:
            session.close()
        sock.close()
        raise

def accept_review(sock,identity,peer,*,scope,deadline):
    """Responder; refuses any application data before mutual confirmation."""
    session=None
    try:
        deadline=wire._deadline(deadline)
        exchange=hs.Responder(identity,peer,_read(sock,deadline),scope=scope)
        _write(sock,exchange.response(),deadline)
        session=exchange.finish(_read(sock,deadline))
        wire.write_frame(sock,session.seal("SESSION_SIGNAL",READY),handshake=False,deadline=deadline)
        return _Channel(sock,session,scope=scope,local=identity.peer.identity,peer=peer.identity)
    except BaseException:
        if session is not None:
            session.close()
        sock.close()
        raise
