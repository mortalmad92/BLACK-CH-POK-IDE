"""Opaque capability-addressed rendezvous records; no network or IP storage.

An independently shared high-entropy invitation secret is required. The
directory sees only scope, epoch, opaque handle and ciphertext, plus the
authenticated publisher at admission. It cannot hide access timing from
the directory itself. This is a review primitive, not a WAN DHT.
"""
import hashlib
import hmac
import os
import threading
import time
from cryptography.exceptions import InvalidSignature, InvalidTag
from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
from cryptography.hazmat.primitives.ciphers.aead import ChaCha20Poly1305
from cryptography.hazmat.primitives.kdf.hkdf import HKDF
from . import reward_binding as rb

DOMAIN=b"BLACKCHPOK:LIGHT:OPAQUE-RENDEZVOUS:REVIEW:v1"
EPOCH_SECONDS=120
MAX_RECORDS=256
MAX_PER_PUBLISHER=16
# Fixed-size binary descriptor: relay public, circuit, sender signature.
WIRE_BYTES=12+32+32+64+16
FIELDS={"scope","epoch","handle","ciphertext"}

def _epoch(now):
    if type(now) is not int or not 0<=now<2**63-EPOCH_SECONDS:
        raise ValueError("Invalid rendezvous time")
    return now//EPOCH_SECONDS

def _hex(value,size):
    if not rb._hex(value,size*2):
        raise ValueError("Invalid fixed-size rendezvous field")
    return bytes.fromhex(value)

def _keys(secret,scope,publisher,epoch):
    if type(secret) is not bytes or len(secret)!=32 or secret==bytes(32):
        raise ValueError("Fresh high-entropy invitation secret required")
    context=DOMAIN+b":"+_hex(scope,32)+_hex(publisher,32)+epoch.to_bytes(8,"big")
    derived=HKDF(algorithm=hashes.SHA256(),length=64,salt=_hex(scope,32),info=context).derive(secret)
    handle=hmac.new(derived[:32],context,hashlib.sha256).hexdigest()
    return handle,derived[32:]

def handle(secret,*,scope,publisher,now):
    return _keys(secret,scope,publisher,_epoch(now))[0]

def _aad(scope,epoch,handle):
    return DOMAIN+b":RECORD:"+_hex(scope,32)+epoch.to_bytes(8,"big")+_hex(handle,32)

def publish_record(key,*,secret,scope,relay,circuit,now):
    epoch=_epoch(now)
    publisher=rb.public_hex(key)
    token,aead_key=_keys(secret,scope,publisher,epoch)
    if relay==publisher:
        raise ValueError("Independent relay required")
    descriptor=_hex(relay,32)+_hex(circuit,32)
    aad=_aad(scope,epoch,token)
    signed=descriptor+key.sign(aad+descriptor)
    nonce=os.urandom(12)
    wire=nonce+ChaCha20Poly1305(aead_key).encrypt(nonce,signed,aad)
    return dict(scope=scope,epoch=epoch,handle=token,ciphertext=wire.hex())

def _record(record,*,scope,now):
    if type(record) is not dict or set(record)!=FIELDS:
        raise ValueError("Unexpected rendezvous fields")
    if record["scope"]!=scope or type(record["epoch"]) is not int or record["epoch"]!=_epoch(now):
        raise PermissionError("Wrong scope or expired rendezvous")
    _hex(record["handle"],32)
    _hex(record["ciphertext"],WIRE_BYTES)
    return dict(record)

def open_record(record,*,secret,scope,publisher,now):
    value=_record(record,scope=scope,now=now)
    epoch=value["epoch"]
    expected,key=_keys(secret,scope,publisher,epoch)
    if not hmac.compare_digest(expected,value["handle"]):
        raise PermissionError("Invitation handle mismatch")
    aad=_aad(scope,epoch,expected)
    raw=bytes.fromhex(value["ciphertext"])
    try:
        plain=ChaCha20Poly1305(key).decrypt(raw[:12],raw[12:],aad)
        Ed25519PublicKey.from_public_bytes(_hex(publisher,32)).verify(plain[64:],aad+plain[:64])
    except (InvalidSignature,InvalidTag) as exc:
        raise PermissionError("Rendezvous authentication failed") from exc
    relay,circuit=plain[:32].hex(),plain[32:64].hex()
    if relay==publisher:
        raise PermissionError("Invalid independent relay")
    return dict(relay=relay,circuit=circuit,epoch=epoch,activation_authorized=False)

class OpaqueDirectory:
    """Bounded volatile current-epoch directory. No socket or lookup endpoint.

    Transport must authenticate the publisher independently. A pinned roster
    constrains writes; an opaque invitation handle is the lookup capability.
    """
    def __init__(self,scope,*,approved_publishers,clock=lambda:int(time.time())):
        _hex(scope,32)
        if (type(approved_publishers) is not frozenset or not 1<=len(approved_publishers)<=MAX_RECORDS
                or any(not rb._hex(p,64) for p in approved_publishers)):
            raise ValueError("Explicit bounded publisher roster required")
        self.scope,self.roster,self.clock=scope,approved_publishers,clock
        self._records={}
        self._last=-1
        self._stopped=False
        self._lock=threading.Lock()

    def _now(self):
        now=self.clock()
        epoch=_epoch(now)
        if now<self._last:
            self._stopped=True
            self._records.clear()
        if self._stopped:
            raise PermissionError("Opaque directory stopped")
        if self._last<0 or epoch!=_epoch(self._last):
            self._records.clear()
        self._last=now
        return now

    def publish(self,record,*,authenticated_publisher):
        with self._lock:
            now=self._now()
            if type(authenticated_publisher) is not str or authenticated_publisher not in self.roster:
                raise PermissionError("Publisher not admitted")
            value=_record(record,scope=self.scope,now=now)
            token=value["handle"]
            previous=self._records.get(token)
            if previous is not None:
                if previous==(authenticated_publisher,value):
                    return False
                raise PermissionError("Immutable current-epoch handle")
            if (len(self._records)>=MAX_RECORDS or
                    sum(p==authenticated_publisher for p,_ in self._records.values())>=MAX_PER_PUBLISHER):
                raise PermissionError("Directory capacity exhausted")
            self._records[token]=(authenticated_publisher,value)
            return True

    def lookup(self,token):
        _hex(token,32)
        with self._lock:
            self._now()
            found=self._records.get(token)
            return dict(found[1]) if found is not None else None

    def stop(self):
        with self._lock:
            self._stopped=True
            self._records.clear()
