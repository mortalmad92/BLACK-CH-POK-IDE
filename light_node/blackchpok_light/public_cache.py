"""Opt-in encrypted two-slot cache for locally approved PUBLIC chain bytes.

Never accepts relay messages, prompts, code, peer addresses or remote cache
writes. The caller must independently authenticate the expected public
checkpoint digest; a matching hash alone is not chain finality.
One service process holds the host lease. Local filesystem trust required.
"""
import hashlib
import os
from pathlib import Path
import struct
import time
from cryptography.exceptions import InvalidTag
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from . import reward_binding as rb
from .file_io import read_bytes,_regular,sync_directory
from .mesh_directory import MAX_CHECKPOINT_BYTES

INTERVAL=60
DOMAIN=b"BLACKCHPOK:LIGHT:PUBLIC-CHECKPOINT:v1"
SLOTS=("public-checkpoint-0.enc","public-checkpoint-1.enc")
LIMIT=MAX_CHECKPOINT_BYTES+128

class PublicCache:
    def __init__(self,profile,*,scope,key,clock=lambda:int(time.time())):
        if not rb._hex(scope,64) or type(key) is not bytes or len(key)!=32 or key==bytes(32):
            raise ValueError("Explicit cache scope and independent key required")
        self.root=Path(profile)
        self.aead=AESGCM(key)
        self.scope=bytes.fromhex(scope)
        self.clock=clock
        self.pending=None
        self.active=None
        self.records=[]
        present=0
        for index,name in enumerate(SLOTS):
            path=self.root/name
            try:
                _regular(path.lstat(),True)
            except FileNotFoundError:
                continue
            present+=1
            try:
                raw=read_bytes(path,limit=LIMIT,private=True)
                self.records.append(self._decode(index,raw))
            except (ValueError,InvalidTag):
                # Incomplete inactive slot is expected after an interrupted write.
                continue
        if present and not self.records:
            raise PermissionError("No authenticated public cache slot; explicit recovery required")
        if self.records:
            self.records.sort(key=lambda row:row[1],reverse=True)
            if len(self.records)==2 and self.records[0][1]==self.records[1][1]:
                raise PermissionError("Ambiguous public cache generation")
            self.active=self.records[0]

    def _aad(self,index):
        return DOMAIN+self.scope+bytes([index])

    def _decode(self,index,raw):
        if len(raw)<12+16+16+32+1:
            raise ValueError("Truncated public cache")
        plain=self.aead.decrypt(raw[:12],raw[12:],self._aad(index))
        generation,stamp=struct.unpack("!QQ",plain[:16])
        digest=plain[16:48].hex()
        body=plain[48:]
        if not generation or not 1<=len(body)<=MAX_CHECKPOINT_BYTES or hashlib.sha256(body).hexdigest()!=digest:
            raise ValueError("Invalid public cache record")
        return index,generation,stamp,digest,body

    def recover(self,expected_sha256):
        if not rb._hex(expected_sha256,64):
            raise ValueError("Pinned checkpoint digest required")
        for row in self.records:
            if row[3]==expected_sha256:
                return row[4]
        raise PermissionError("No cache slot matches trusted checkpoint")

    def offer(self,body,*,expected_sha256):
        if (type(body) is not bytes or not 1<=len(body)<=MAX_CHECKPOINT_BYTES
                or not rb._hex(expected_sha256,64) or hashlib.sha256(body).hexdigest()!=expected_sha256):
            raise ValueError("Only pinned public checkpoint bytes allowed")
        self.pending=None if self.active and self.active[3]==expected_sha256 else (expected_sha256,body)

    def flush_due(self):
        if self.pending is None:
            return False
        now=self.clock()
        if type(now) is not int or not 0<=now<2**63:
            raise ValueError("Invalid cache clock")
        if self.active:
            if now<self.active[2]:
                raise PermissionError("Cache clock moved backwards")
            if now-self.active[2]<INTERVAL:
                return False
        index=1-self.active[0] if self.active else 0
        generation=self.active[1]+1 if self.active else 1
        digest,body=self.pending
        nonce=os.urandom(12)
        raw=nonce+self.aead.encrypt(nonce,struct.pack("!QQ",generation,now)+bytes.fromhex(digest)+body,self._aad(index))
        path=self.root/SLOTS[index]
        # Only the inactive slot is overwritten, without a third staging file.
        # A torn write invalidates its AEAD tag, leaving the active slot intact.
        flags=os.O_RDWR|getattr(os,"O_BINARY",0)|getattr(os,"O_NOFOLLOW",0)
        try:
            before=path.lstat()
            _regular(before,True)
            fd=os.open(path,flags)
        except FileNotFoundError:
            fd=os.open(path,flags|os.O_CREAT|os.O_EXCL,0o600)
            before=None
        with os.fdopen(fd,"r+b") as stream:
            opened=os.fstat(stream.fileno())
            _regular(opened,True)
            if before is not None and (before.st_dev,before.st_ino)!=(opened.st_dev,opened.st_ino):
                raise PermissionError("Cache slot changed")
            stream.write(raw)
            stream.truncate()
            stream.flush()
            os.fsync(stream.fileno())
        sync_directory(self.root)
        if read_bytes(path,limit=LIMIT,private=True)!=raw:
            raise PermissionError("Cache readback mismatch")
        row=self._decode(index,raw)
        self.records=[row]+[old for old in self.records if old[0]!=index]
        self.active=row
        self.pending=None
        return True
