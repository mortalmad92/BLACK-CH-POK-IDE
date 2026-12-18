# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-18 SEC-01 reject ambiguous or duplicated storage protection markers.
"""Application-level authenticated encryption of CodeMesh stored payloads.

Keys are supplied by a trusted local key provider, never saved in SQLite.
This is not full database encryption or protection against a privileged
operator inspecting an executing process. Public/synthetic testnet only.
Existing plaintext databases are not silently migrated or relabeled.
"""
from __future__ import annotations

import os
from hashlib import sha256

from .codemesh_protocol import canonical, digest_value, identifier

OVERHEAD = 28  # 96-bit nonce + 128-bit GCM tag
MAX_VALUE = 8 * 1024 * 1024


class PayloadCipher:
    def __init__(self, key, *, manifest, store_kind):
        if type(key) is not bytes or len(key)!=32:
            raise ValueError("Expected externally managed 256-bit key")
        self.manifest = digest_value(manifest)
        self.store_kind = identifier(store_kind)
        # Domain-separated subkeys allow one job key to serve different
        # database roles without sharing the AEAD nonce domain.
        from cryptography.hazmat.primitives import hashes
        from cryptography.hazmat.primitives.kdf.hkdf import HKDF
        from cryptography.hazmat.primitives.ciphers.aead import AESGCM
        subkey = HKDF(algorithm=hashes.SHA256(),length=32,
                      salt=bytes.fromhex(self.manifest),
                      info=b"blackchpok/codemesh/storage/v1/"+store_kind.encode("ascii")).derive(key)
        self._cipher = AESGCM(subkey)

    def _aad(self, label, row):
        identifier(label)
        if type(row) is not str or not 1<=len(row)<=512:
            raise ValueError("Invalid row identity")
        return canonical(["blackchpok-storage-v1",self.manifest,self.store_kind,label,row])

    def seal(self, label, row, body):
        if type(body) is not bytes or len(body)>MAX_VALUE:
            raise ValueError("Invalid bounded payload")
        nonce = os.urandom(12)
        return nonce+self._cipher.encrypt(nonce,body,self._aad(label,row))

    def open(self, label, row, stored):
        if type(stored) is not bytes or not OVERHEAD<=len(stored)<=MAX_VALUE+OVERHEAD:
            raise ValueError("Invalid encrypted payload")
        from cryptography.exceptions import InvalidTag
        try:
            return self._cipher.decrypt(stored[:12],stored[12:],self._aad(label,row))
        except InvalidTag as exc:
            raise ValueError("Stored payload authentication failed") from exc


class StorageCodec:
    """Bind a database to its encryption mode before creating data tables.

    In plaintext mode only public/synthetic fixtures are permitted. Caller
    supplies the manifest and store role plus a key, not a network message.
    The marker prevents accidental downgrade or opening with a wrong key.
    It is not an anti-rollback or malicious-host integrity guarantee.
    """
    def __init__(self, *, manifest, store_kind, key=None):
        self.manifest = digest_value(manifest)
        self.kind = identifier(store_kind)
        self.cipher = None if key is None else PayloadCipher(
            key,manifest=self.manifest,store_kind=self.kind)

    @property
    def encrypted(self):
        return self.cipher is not None

    def bind(self, db):
        tables = {row[0] for row in db.execute(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")}
        if "payload_protection" not in tables:
            if tables and self.encrypted:
                raise ValueError("Legacy database requires explicit offline migration or fresh store")
            db.execute("""CREATE TABLE payload_protection (
                id INTEGER PRIMARY KEY CHECK(id=1), mode TEXT NOT NULL,
                scope TEXT NOT NULL, check_value BLOB NOT NULL)""")
            check = self.encode("key-check","1",b"blackchpok-storage-v1")
            db.execute("INSERT INTO payload_protection VALUES (1,?,?,?)",
                       ("aes256gcm-v1" if self.encrypted else "fixture-plaintext",
                        self.manifest+":"+self.kind,check))
        rows = db.execute(
            "SELECT id,mode,scope,check_value FROM payload_protection LIMIT 2").fetchall()
        if len(rows) != 1:
            raise ValueError("Invalid storage protection marker")
        row = rows[0]
        if (row[0] != 1 or row[1]!=("aes256gcm-v1" if self.encrypted else "fixture-plaintext")
                or row[2]!=self.manifest+":"+self.kind
                or self.decode("key-check","1",row[3])!=b"blackchpok-storage-v1"):
            raise ValueError("Storage protection or key mismatch")

    def encode(self, label, row, body):
        if type(body) is not bytes or len(body)>MAX_VALUE:
            raise ValueError("Invalid bounded payload")
        return self.cipher.seal(label,row,body) if self.encrypted else body

    def decode(self, label, row, body):
        if self.encrypted:
            return self.cipher.open(label,row,body)
        if type(body) is not bytes or len(body)>MAX_VALUE:
            raise ValueError("Invalid fixture payload")
        return body
