"""Deferred storage and consent regressions. Synthetic data only."""
from contextlib import closing
import sqlite3
import tempfile
import unittest
from hashlib import sha256
from pathlib import Path

from blackchpok_ide.codemesh_storage import PayloadCipher
from blackchpok_ide.codemesh_transfer import TransferStore, MAX_CHUNK
from blackchpok_ide.codemesh_execution import RemoteRequest
from blackchpok_ide.codemesh_privacy import (
    BlobDisclosure, DisclosureGrant, DisclosurePolicy, RevocationStore,
    inherited_classification,
)

D="a"*64
P="b"*64
KEY=b"k"*32


class StorageSecurityTests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path=Path(self.tmp.name)/"store.sqlite"

    def store(self,key=KEY):
        return TransferStore(self.path,manifest=D,recipient=P,storage_key=key)

    def test_cipher_authentication_scope_and_random_nonce(self):
        cipher=PayloadCipher(KEY,manifest=D,store_kind="test")
        body=b"synthetic payload"
        sealed=cipher.seal("chunk","row1",body)
        self.assertNotEqual(sealed,cipher.seal("chunk","row1",body))
        self.assertEqual(cipher.open("chunk","row1",sealed),body)
        for wrong in (sealed[:-1]+bytes([sealed[-1]^1]),):
            with self.assertRaises(ValueError):
                cipher.open("chunk","row1",wrong)
        with self.assertRaises(ValueError):
            cipher.open("chunk","row2",sealed)
        with self.assertRaises(ValueError):
            PayloadCipher(KEY,manifest=P,store_kind="test").open("chunk","row1",sealed)

    def test_encrypted_transfer_resume_wrong_key_and_no_downgrade(self):
        first=b"x"*MAX_CHUNK
        tail=b"synthetic tail"
        body=first+tail
        digest=sha256(body).hexdigest()
        allow={digest}
        store=self.store()
        self.assertEqual(store.begin(digest,len(body),authorized=allow),0)
        store.put(digest,0,first,sha256(first).hexdigest(),authorized=allow)
        with closing(sqlite3.connect(self.path)) as db, db:
            stored=db.execute("SELECT data FROM chunks").fetchone()[0]
        self.assertNotEqual(stored,first)
        self.assertEqual(len(stored),len(first)+28)
        store=self.store()
        self.assertEqual(store.begin(digest,len(body),authorized=allow),MAX_CHUNK)
        self.assertEqual(store.put(digest,MAX_CHUNK,tail,sha256(tail).hexdigest(),
                                   authorized=allow),(len(body),True))
        self.assertEqual(store.read_chunk(digest,0,authorized=allow)[0],first)
        with self.assertRaises(ValueError):
            self.store(b"z"*32)
        with self.assertRaises(ValueError):
            self.store(None)

    def test_plain_store_never_silently_relabelled(self):
        self.store(None)
        with self.assertRaises(ValueError):
            self.store(KEY)

    def test_encrypted_chunk_corruption_detected(self):
        body=b"synthetic"
        digest=sha256(body).hexdigest()
        store=self.store()
        store.begin(digest,len(body),authorized={digest})
        store.put(digest,0,body,digest,authorized={digest})
        with closing(sqlite3.connect(self.path)) as db, db:
            stored=db.execute("SELECT data FROM chunks").fetchone()[0]
            db.execute("UPDATE chunks SET data=?",(stored[:-1]+bytes([stored[-1]^1]),))
        with self.assertRaises(ValueError):
            store.read_chunk(digest,0,authorized={digest})

    def test_revocation_persists_and_inheritance_blocks_unknown(self):
        body=b"fixture"
        blob=BlobDisclosure.from_approved_bytes(body,classification="synthetic")
        request=RemoteRequest(D,"piece","attempt",D,"coder",P,D,
                              (blob.digest,),len(body),0,200)
        grant=DisclosureGrant(request.digest,P,180,(blob,))
        def policy():
            return DisclosurePolicy(D,(grant,),clock=lambda:100,
                                    revocations=RevocationStore(self.path,manifest=D))
        first=policy()
        first.authorize(request,recipient=P)
        self.assertTrue(first.revoke(request.digest))
        with self.assertRaises(PermissionError):
            policy().authorize(request,recipient=P)
        self.assertEqual(inherited_classification(("public","private")),"private")
        self.assertEqual(inherited_classification(("public","secret")),"secret")
        self.assertEqual(inherited_classification(()),"unknown")
        self.assertEqual(inherited_classification(("public","unrecognized")),"unknown")


if __name__=="__main__":
    unittest.main()
