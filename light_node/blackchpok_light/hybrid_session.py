"""Offline hybrid handshake rehearsal; no listener or production identity.

Strict X25519 + ML-KEM-768 key establishment, Ed25519 AND ML-DSA-65
authentication against independently pinned keys, transcript binding and
mutual key confirmation. No downgrade or classical fallback. The caller
must rate-limit authenticated transports and provision trusted keys.
This is an application protocol candidate, not standardized hybrid TLS.
"""
from dataclasses import dataclass
import hashlib
import hmac
import secrets
import time

from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import x25519, ed25519
from cryptography.hazmat.primitives.kdf.hkdf import HKDF
from . import reward_binding as rb
from .relay_envelope import EnvelopeSession

DOMAIN="BLACKCHPOK:LIGHT:HYBRID-SESSION:REVIEW:v1"
SUITE="X25519+ML-KEM-768/Ed25519+ML-DSA-65"
TTL=60

def _pq():
    try:
        from cryptography.hazmat.primitives.asymmetric.mlkem import MLKEM768PrivateKey, MLKEM768PublicKey
        from cryptography.hazmat.primitives.asymmetric.mldsa import MLDSA65PrivateKey, MLDSA65PublicKey
        return MLKEM768PrivateKey, MLKEM768PublicKey, MLDSA65PrivateKey, MLDSA65PublicKey
    except ImportError as exc:
        raise PermissionError("Strict hybrid backend unavailable; no fallback") from exc

def _raw(key):
    return key.public_bytes(serialization.Encoding.Raw,serialization.PublicFormat.Raw)

def _fixed(value,n):
    if not rb._hex(value,n*2):
        raise ValueError("Invalid fixed-size hybrid field")
    return bytes.fromhex(value)

def _digest(value):
    return hashlib.sha256(rb.canonical(value)).hexdigest()

def _time(clock):
    value=clock()
    if type(value) is not int or not 0<=value<2**63-TTL:
        raise ValueError("Invalid review clock")
    return value

@dataclass(frozen=True)
class Peer:
    classical: str
    pq: str
    def __post_init__(self):
        _fixed(self.classical,32)
        _fixed(self.pq,1952)
    @property
    def identity(self):
        return _digest(dict(classical=self.classical,pq=self.pq))

class Identity:
    def __init__(self,classical,pq):
        _,_,pq_type,_=_pq()
        if not isinstance(classical,ed25519.Ed25519PrivateKey) or not isinstance(pq,pq_type):
            raise ValueError("Both independent private keys required")
        self.classical,self.pq=classical,pq
        self.peer=Peer(_raw(classical.public_key()).hex(),pq.public_key().public_bytes_raw().hex())

    @classmethod
    def generate(cls):
        _,_,pq_type,_=_pq()
        return cls(ed25519.Ed25519PrivateKey.generate(),pq_type.generate())

    def sign(self,body):
        raw=rb.canonical(body)
        return dict(body=body,ed=self.classical.sign(raw).hex(),pq=self.pq.sign(raw).hex())

def _verify(message,peer,fields):
    if type(message) is not dict or set(message)!={"body","ed","pq"}:
        raise ValueError("Invalid hybrid message")
    body=message["body"]
    if type(body) is not dict or set(body)!=fields:
        raise ValueError("Invalid hybrid transcript fields")
    # Reject nested, oversized or unexpected types before canonicalization.
    for field,value in body.items():
        if field=="issued":
            if type(value) is not int or not 0<=value<2**63:
                raise ValueError("Invalid timestamp")
        elif type(value) is not str or len(value)>2368:
            raise ValueError("Invalid bounded transcript field")
    ed,pq=_fixed(message["ed"],64),_fixed(message["pq"],3309)
    _,_,_,pq_type=_pq()
    try:
        raw=rb.canonical(body)
        ed25519.Ed25519PublicKey.from_public_bytes(bytes.fromhex(peer.classical)).verify(ed,raw)
        pq_type.from_public_bytes(bytes.fromhex(peer.pq)).verify(pq,raw)
    except Exception as exc:
        raise PermissionError("Hybrid peer authentication failed") from exc
    return dict(body)

COMMON={"domain","suite","scope","initiator","responder","type","issued","nonce","x"}
OFFER=COMMON|{"kem"}
REPLY=COMMON|{"offer","cipher"}

def _base(scope,initiator,responder,kind,now,key):
    return dict(domain=DOMAIN,suite=SUITE,scope=scope,initiator=initiator.identity,
                responder=responder.identity,type=kind,issued=now,
                nonce=secrets.token_hex(32),x=_raw(key.public_key()).hex())

def _check(body,scope,initiator,responder,kind,now):
    if (body["domain"]!=DOMAIN or body["suite"]!=SUITE or body["scope"]!=scope
            or body["initiator"]!=initiator.identity or body["responder"]!=responder.identity
            or body["type"]!=kind or type(body["issued"]) is not int
            or not 0<=body["issued"]<=now<body["issued"]+TTL):
        raise PermissionError("Scope, identity, suite or freshness rejected")
    _fixed(body["nonce"],32)
    return x25519.X25519PublicKey.from_public_bytes(_fixed(body["x"],32))

def _derive(x,kem,offer,reply):
    if type(x) is not bytes or len(x)!=32 or type(kem) is not bytes or len(kem)!=32:
        raise ValueError("Invalid shared secret")
    transcript=_digest(dict(offer=offer,reply=reply))
    secret=HKDF(algorithm=hashes.SHA256(),length=64,salt=bytes.fromhex(transcript),
                info=DOMAIN.encode("ascii")+b":KEYS").derive(x+kem)
    return transcript,secret[:32],secret[32:]

def _tag(key,role,transcript):
    return hmac.new(key,DOMAIN.encode("ascii")+b":"+role+bytes.fromhex(transcript),hashlib.sha256).hexdigest()

def _session(secret,scope,transcript,initiator,responder,role):
    return EnvelopeSession(secret=secret,scope=scope,session=transcript,
                           initiator=initiator.identity,responder=responder.identity,role=role)

def _check_peers(identity,peer,scope):
    if not isinstance(identity,Identity) or not isinstance(peer,Peer) or not rb._hex(scope,64):
        raise ValueError("Explicit pinned peers and scope required")
    if identity.peer.classical==peer.classical or identity.peer.pq==peer.pq:
        raise ValueError("Independent peer keys required")

class Initiator:
    """One-shot offer; finish consumes ephemeral secrets even on failure."""
    def __init__(self,identity,peer,*,scope,clock=lambda:int(time.time())):
        _check_peers(identity,peer,scope)
        self.identity,self.peer,self.scope,self.clock=identity,peer,scope,clock
        kem_type,*_=_pq()
        self._x=x25519.X25519PrivateKey.generate()
        self._kem=kem_type.generate()
        now=_time(clock)
        body=_base(scope,identity.peer,peer,"offer",now,self._x)
        body["kem"]=self._kem.public_key().public_bytes_raw().hex()
        self._offer=identity.sign(body)
        self._commitment=_digest(self._offer)

    def offer(self):
        return dict(self._offer,body=dict(self._offer["body"]))

    def finish(self,response):
        x,kem=self._x,self._kem
        self._x=self._kem=None
        if x is None or kem is None:
            raise PermissionError("Offer consumed")
        if type(response) is not dict or set(response)!={"reply","confirm"}:
            raise ValueError("Invalid response")
        now=_time(self.clock)
        _check(self._offer["body"],self.scope,self.identity.peer,self.peer,"offer",now)
        body=_verify(response["reply"],self.peer,REPLY)
        remote=_check(body,self.scope,self.identity.peer,self.peer,"reply",now)
        if body["offer"]!=self._commitment or body["issued"]<self._offer["body"]["issued"]:
            raise PermissionError("Reply does not bind offer")
        transcript,secret,confirmation=_derive(x.exchange(remote),kem.decapsulate(_fixed(body["cipher"],1088)),
                                                 self._offer,response["reply"])
        if not hmac.compare_digest(_fixed(response["confirm"],32),bytes.fromhex(_tag(confirmation,b"R",transcript))):
            raise PermissionError("Responder key confirmation failed")
        return (_session(secret,self.scope,transcript,self.identity.peer,self.peer,"initiator"),
                dict(transcript=transcript,confirm=_tag(confirmation,b"I",transcript)))

class Responder:
    """Fresh reply; no receive session is released before initiator confirms."""
    def __init__(self,identity,peer,offer,*,scope,clock=lambda:int(time.time())):
        _check_peers(identity,peer,scope)
        self.identity,self.peer,self.scope,self.clock=identity,peer,scope,clock
        now=_time(clock)
        body=_verify(offer,peer,OFFER)
        remote=_check(body,scope,peer,identity.peer,"offer",now)
        _,kem_type,_,_=_pq()
        kem,cipher=kem_type.from_public_bytes(_fixed(body["kem"],1184)).encapsulate()
        x=x25519.X25519PrivateKey.generate()
        reply=_base(scope,peer,identity.peer,"reply",now,x)
        reply.update(offer=_digest(offer),cipher=cipher.hex())
        signed=identity.sign(reply)
        self._transcript,self._secret,self._confirmation=_derive(x.exchange(remote),kem,offer,signed)
        self._response=dict(reply=signed,confirm=_tag(self._confirmation,b"R",self._transcript))
        self._deadline=body["issued"]+TTL
        self._started=now

    def response(self):
        signed=self._response["reply"]
        return dict(reply=dict(signed,body=dict(signed["body"])),confirm=self._response["confirm"])

    def finish(self,confirmation):
        secret,key=self._secret,self._confirmation
        self._secret=self._confirmation=None
        if secret is None or key is None:
            raise PermissionError("Reply consumed")
        if (type(confirmation) is not dict or set(confirmation)!={"transcript","confirm"}
                or confirmation["transcript"]!=self._transcript
                or not self._started<=_time(self.clock)<self._deadline
                or not hmac.compare_digest(_fixed(confirmation["confirm"],32),
                                            bytes.fromhex(_tag(key,b"I",self._transcript)))):
            raise PermissionError("Initiator key confirmation failed")
        return _session(secret,self.scope,self._transcript,self.peer,self.identity.peer,"responder")
