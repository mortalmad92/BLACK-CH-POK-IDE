"""Volatile, scoped relay admission policy for isolated synthetic rehearsal.

No socket forwarding, public listener, encryption implementation or payout.
Authenticated peer identity must be supplied by a verified transport adapter;
this module is not that adapter. No endpoint, URL or payload is retained.
"""
from dataclasses import dataclass
from functools import wraps
import threading
import secrets
import time
from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
from . import reward_binding as rb

DOMAIN="BLACKCHPOK:LIGHT:RELAY-TICKET:REVIEW:v1"
CLASSES=frozenset({"DISCOVERY_CONTROL","CHAIN_PUBLIC","CHAT_ENVELOPE","SESSION_SIGNAL","SERVICE_EVIDENCE"})
FIELDS={"domain","scope","instance","relay","issuer","peer","circuit","kind","issued","expires","quota"}
MAX_FRAME=64*1024
MAX_TICKET=4*1024*1024
MAX_LIFETIME=120
MAX_CIRCUITS=64

def _number(x,low,high):
    if type(x) is not int or not low<=x<=high:
        raise ValueError("Invalid numeric field")
    return x

def _body(body):
    if type(body) is not dict or set(body)!=FIELDS or body["domain"]!=DOMAIN:
        raise ValueError("Invalid ticket fields")
    if not all(rb._hex(body[k],64) for k in ("scope","instance","relay","issuer","peer","circuit")):
        raise ValueError("Invalid ticket identifiers")
    if type(body["kind"]) is not str or body["kind"] not in CLASSES:
        raise ValueError("Unsupported relay class")
    if len({body["issuer"],body["relay"],body["peer"]})!=3:
        raise ValueError("Overlapping roles")
    start=_number(body["issued"],0,2**63-1-MAX_LIFETIME)
    _number(body["expires"],start+1,start+MAX_LIFETIME)
    _number(body["quota"],1,MAX_TICKET)
    return dict(body)

def issue(key,*,scope,instance,relay,peer,circuit,kind,issued,expires,quota):
    body=_body(dict(domain=DOMAIN,scope=scope,instance=instance,relay=relay,
                    issuer=rb.public_hex(key),peer=peer,circuit=circuit,kind=kind,
                    issued=issued,expires=expires,quota=quota))
    return dict(body=body,signature=key.sign(rb.canonical(body)).hex())

@dataclass
class _Route:
    body: dict
    sequence: int=0
    used: int=0
    revoked: bool=False

def _serialized(method):
    @wraps(method)
    def guarded(self,*args,**kwargs):
        with self._lock:
            return method(self,*args,**kwargs)
    return guarded

class RelayPolicy:
    """Thread-safe, RAM-only admission; quota and replay updates are atomic.
    Fresh instance ID invalidates old tickets after restart.
    """
    def __init__(self,*,scope,relay,issuer,allowed,clock=lambda:int(time.time()),global_quota=16*1024*1024):
        if not all(rb._hex(v,64) for v in (scope,relay,issuer)) or issuer==relay:
            raise ValueError("Pinned review identities required")
        if type(allowed) is not frozenset or not allowed<=CLASSES or not callable(clock):
            raise ValueError("Explicit class consent required")
        self.scope,self.relay,self.issuer,self.allowed=scope,relay,issuer,allowed
        self.instance=secrets.token_hex(32)
        self.clock=clock
        self.max_bytes=_number(global_quota,1,64*1024*1024)
        self.used=0
        self._routes={}
        self._last=-1
        self._stopped=False
        self._lock=threading.RLock()

    def _now(self):
        now=_number(self.clock(),0,2**63-1-MAX_LIFETIME)
        if now<self._last:
            self._stopped=True
        self._last=max(now,self._last)
        if self._stopped:
            raise PermissionError("Relay disabled")
        # Revoked tickets stay reserved until their expiry, preventing reuse.
        self._routes={k:r for k,r in self._routes.items() if r.body["expires"]>now}
        return now

    @_serialized
    def admit(self,ticket,*,authenticated_peer):
        now=self._now()
        if type(ticket) is not dict or set(ticket)!={"body","signature"}:
            raise ValueError("Invalid ticket")
        body=_body(ticket["body"])
        if (body["scope"]!=self.scope or body["instance"]!=self.instance
                or body["relay"]!=self.relay or body["issuer"]!=self.issuer
                or body["peer"]!=authenticated_peer or body["kind"] not in self.allowed
                or not body["issued"]<=now<body["expires"]
                or not rb._hex(ticket["signature"],128)):
            raise PermissionError("Ticket not admitted")
        try:
            Ed25519PublicKey.from_public_bytes(bytes.fromhex(self.issuer)).verify(
                bytes.fromhex(ticket["signature"]),rb.canonical(body))
        except InvalidSignature as exc:
            raise PermissionError("Invalid ticket signature") from exc
        circuit=body["circuit"]
        if circuit in self._routes or len(self._routes)>=MAX_CIRCUITS:
            raise PermissionError("Duplicate or excessive circuit")
        self._routes[circuit]=_Route(body)
        return circuit

    @_serialized
    def accept_frame(self,*,authenticated_peer,circuit,kind,sequence,payload):
        self._now()
        if not rb._hex(circuit,64) or type(payload) is not bytes or not 1<=len(payload)<=MAX_FRAME:
            raise ValueError("Invalid bounded frame")
        route=self._routes.get(circuit)
        if (route is None or route.revoked or authenticated_peer!=route.body["peer"]
                or kind!=route.body["kind"] or type(sequence) is not int
                or sequence!=route.sequence or route.used+len(payload)>route.body["quota"]
                or self.used+len(payload)>self.max_bytes):
            raise PermissionError("Frame refused")
        route.sequence+=1
        route.used+=len(payload)
        self.used+=len(payload)
        return {"status":"FRAME_ADMITTED_REVIEW_ONLY","bytes":len(payload),
                "activation_authorized":False,"reward_eligible":False}

    @_serialized
    def revoke(self,circuit):
        self._now()
        if not rb._hex(circuit,64) or circuit not in self._routes:
            raise ValueError("Unknown circuit")
        self._routes[circuit].revoked=True

    @_serialized
    def stop(self):
        self._stopped=True
        self._routes.clear()
