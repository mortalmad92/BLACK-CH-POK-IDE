"""Owner-encrypted, bounded volatile recovery fragments.

A fragment contains caller-owned checkpoint data, never a spending key.
The owner retains an independently durable commitment and encryption key.
A relay holds only opaque authenticated ciphertext, never opens it.
Not durable backup, consensus, automatic replay or authorization to execute.
"""
import hashlib
import os
import struct
import threading
import time
from cryptography.exceptions import InvalidTag
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from . import reward_binding as rb

DOMAIN=b"BLACKCHPOK:RECOVERY-CAPSULE:v1"
MAX_PLAINTEXT=48*1024
HEADER=struct.Struct("!32sQQ")
OVERHEAD=HEADER.size+12+16
MAX_RECORD=MAX_PLAINTEXT+OVERHEAD
MAX_TTL=600
MAX_GENERATION=2**63-1
MAX_RECORDS=64
MAX_PER_OWNER=8
MAX_BYTES=4*1024*1024

def _hex(value):
    if not rb._hex(value,64):
        raise ValueError("Expected opaque 32-byte identifier")
    return bytes.fromhex(value)

def _number(value,minimum,maximum):
    if type(value) is not int or not minimum<=value<=maximum:
        raise ValueError("Invalid recovery counter")
    return value

def _clock(now):
    return _number(now,0,MAX_GENERATION-MAX_TTL)

def _key(key):
    if type(key) is not bytes or len(key)!=32 or key==bytes(32):
        raise ValueError("Independent owner recovery key required")
    return AESGCM(key)

def digest(record):
    return hashlib.sha256(record).hexdigest()

def inspect(record,*,now):
    _clock(now)
    if type(record) is not bytes or not OVERHEAD<len(record)<=MAX_RECORD:
        raise ValueError("Invalid bounded recovery capsule")
    handle,generation,expires=HEADER.unpack(record[:HEADER.size])
    _number(generation,1,MAX_GENERATION)
    if not now<expires<=now+MAX_TTL:
        raise PermissionError("Expired or excessive capsule lifetime")
    return handle.hex(),generation,expires

def _aad(scope,owner,header):
    return DOMAIN+b":"+_hex(scope)+_hex(owner)+header

def seal(payload,*,key,scope,owner,handle,generation,expires,now):
    if type(payload) is not bytes or not 1<=len(payload)<=MAX_PLAINTEXT:
        raise ValueError("Invalid recovery fragment length")
    _clock(now)
    header=HEADER.pack(_hex(handle),_number(generation,1,MAX_GENERATION),
                       _number(expires,now+1,now+MAX_TTL))
    nonce=os.urandom(12)
    return header+nonce+_key(key).encrypt(nonce,payload,_aad(scope,owner,header))

def restore(record,*,key,scope,owner,handle,generation,expected_digest,now):
    actual,version,_=inspect(record,now=now)
    if (actual!=handle or version!=generation or not rb._hex(expected_digest,64)
            or digest(record)!=expected_digest):
        raise PermissionError("Recovery revision does not match owner's durable commitment")
    start=HEADER.size
    try:
        return _key(key).decrypt(record[start:start+12],record[start+12:],
                                _aad(scope,owner,record[:start]))
    except InvalidTag as exc:
        raise PermissionError("Recovery capsule authentication failed") from exc

class VolatileVault:
    """Explicit opt-in, RAM only, no IP addresses or plaintext payloads.

    Authenticated channel identity must come from the transport, not a
    user-supplied request field. One latest capsule per owner/handle.
    No unbounded queues, persistent files, or automatic reward.
    """
    def __init__(self,*,scope,approved_owners,clock=lambda:int(time.time())):
        _hex(scope)
        if (type(approved_owners) is not frozenset or not 1<=len(approved_owners)<=MAX_RECORDS
                or any(not rb._hex(x,64) for x in approved_owners)):
            raise ValueError("Explicit bounded recovery consent required")
        self.scope,self._owners,self.clock=scope,approved_owners,clock
        self._rows={}
        self._last=-1
        self._closed=False
        self._lock=threading.RLock()
        self._stop=threading.Event()
        self._sweeper=threading.Thread(target=self._sweep_loop,name="recovery-expiry",daemon=True)
        self._sweeper.start()

    def _sweep_loop(self):
        # Idle capsules must expire even if no further requests arrive.
        while not self._stop.wait(1):
            try:
                self.sweep()
            except (PermissionError,ValueError):
                self.close()
                return

    def _now(self):
        now=_clock(self.clock())
        if now<self._last:
            self._closed=True
            self._rows.clear()
        if self._closed:
            raise PermissionError("Recovery vault stopped")
        self._last=now
        self._rows={k:v for k,v in self._rows.items() if v[1]>now}
        return now

    def _owner(self,owner):
        if type(owner) is not str or owner not in self._owners:
            raise PermissionError("Recovery owner not admitted")

    def put(self,owner,record):
        with self._lock:
            now=self._now()
            self._owner(owner)
            handle,generation,expires=inspect(record,now=now)
            slot=(owner,handle)
            old=self._rows.get(slot)
            if old is not None and generation<=old[0]:
                if generation==old[0] and record==old[2]:
                    return digest(record)
                raise PermissionError("Stale or conflicting recovery generation")
            if old is None and (len(self._rows)>=MAX_RECORDS or
                    sum(k[0]==owner for k in self._rows)>=MAX_PER_OWNER):
                raise PermissionError("Recovery capacity exhausted")
            used=sum(len(v[2]) for v in self._rows.values())-(len(old[2]) if old else 0)
            if used+len(record)>MAX_BYTES:
                raise PermissionError("Recovery RAM quota exhausted")
            self._rows[slot]=(generation,expires,record)
            return digest(record)

    def get(self,owner,handle,expected_digest):
        _hex(handle)
        _hex(expected_digest)
        with self._lock:
            self._now()
            self._owner(owner)
            row=self._rows.get((owner,handle))
            if row is None or digest(row[2])!=expected_digest:
                raise PermissionError("Requested exact recovery revision unavailable")
            return row[2]

    def remove(self,owner,handle,expected_digest):
        # Compare and delete: a late request cannot erase a newer generation.
        with self._lock:
            self.get(owner,handle,expected_digest)
            del self._rows[(owner,handle)]

    def sweep(self):
        with self._lock:
            self._now()
            return len(self._rows)

    def close(self):
        self._stop.set()
        with self._lock:
            self._closed=True
            self._rows.clear()
