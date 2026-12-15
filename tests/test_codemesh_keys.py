"""Deferred regressions for local provisioning and secret screening."""
import os
import tempfile
import unittest
from pathlib import Path
from hashlib import sha256

from blackchpok_ide.codemesh_keys import JobKeys, KeyUnavailable
from blackchpok_ide.codemesh_provisioning import EncryptedJobStores, EncryptedDeliveryStores
from blackchpok_ide.codemesh_protocol import Manifest, PieceSpec, commitment
from blackchpok_ide.codemesh_screening import approved_text_disclosure, path_allowed, screen_text

D="a"*64
P="b"*64


class FakeCredentials:
    def __init__(self):
        self.values={}

    def read(self, account):
        return self.values.get(account)

    def write(self, account, value):
        self.values[account]=value

    def delete(self, account):
        del self.values[account]


class KeyLifecycleTests(unittest.TestCase):
    def setUp(self):
        self.backend=FakeCredentials()
        self.keys=JobKeys(self.backend)
        self.tmp=tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root=Path(self.tmp.name)
        policy=commitment("journal-policy",[[P],[D]])
        self.manifest=Manifest("testnet","job",D,D,policy,(
            PieceSpec("piece",D,(),("integrity","scope","functional","security")),
        ),("integration","regression","delivery"),100,1000)

    def test_create_open_and_explicit_retire(self):
        with self.assertRaises(KeyUnavailable):
            self.keys.open(D,P)
        key=self.keys.create(D,P)
        self.assertEqual(len(key),32)
        self.assertEqual(self.keys.open(D,P),key)
        with self.assertRaises(KeyUnavailable):
            self.keys.create(D,P)
        with self.assertRaises(PermissionError):
            self.keys.retire(D,P)
        self.assertTrue(self.keys.retire(D,P,confirmed=True))
        with self.assertRaises(KeyUnavailable):
            self.keys.open(D,P)

    def test_invalid_stored_key_is_not_replaced(self):
        account=self.keys.account(D,P)
        self.backend.values[account]="invalid"
        with self.assertRaises(KeyUnavailable):
            self.keys.open(D,P)
        with self.assertRaises(KeyUnavailable):
            self.keys.create(D,P)
        self.assertEqual(self.backend.values[account],"invalid")

    def test_encrypted_factory_restart_and_missing_key(self):
        factory=EncryptedJobStores(self.root,self.manifest,P,self.keys,create=True)
        store=factory.transfer()
        body=b"synthetic artifact"
        digest=sha256(body).hexdigest()
        store.begin(digest,len(body),authorized={digest})
        store.put(digest,0,body,digest,authorized={digest})
        factory.journal(trusted_keys=(P,),allowed_environments=(D,))
        factory.revocations()
        factory.close()
        with self.assertRaises(FileExistsError):
            EncryptedJobStores(self.root,self.manifest,P,self.keys,create=True)
        reopened=EncryptedJobStores(self.root,self.manifest,P,self.keys)
        self.assertEqual(reopened.transfer().read_chunk(digest,0,authorized={digest})[0],body)
        reopened.close()
        del store
        self.keys.retire(self.manifest.digest,P,confirmed=True)
        with self.assertRaises(KeyUnavailable):
            EncryptedJobStores(self.root,self.manifest,P,self.keys)

    def test_missing_existing_database_is_not_created(self):
        factory=EncryptedJobStores(self.root,self.manifest,P,self.keys,create=True)
        factory.close()
        reopened=EncryptedJobStores(self.root,self.manifest,P,self.keys)
        with self.assertRaises(FileNotFoundError):
            reopened.transfer()
        self.assertFalse((reopened.path/"transfer.sqlite").exists())

    def delivery_fixture(self):
        from blackchpok_ide.codemesh_delivery import ChangedFile, DeliveryManifest
        before=sha256(b"original").hexdigest()
        after=sha256(b"updated").hexdigest()
        return DeliveryManifest(self.manifest.digest,D,P,
                                (ChangedFile("src/main.py",before,after,7),))

    def test_delivery_provisioning_is_separate_and_reopens_same_pair(self):
        delivery=self.delivery_fixture()
        factory=EncryptedDeliveryStores(self.root,workspace=P,delivery=delivery,
                                        keys=self.keys,create=True)
        self.assertEqual(len(self.backend.values),1)
        reopened=EncryptedDeliveryStores(self.root,workspace=P,delivery=delivery,
                                         keys=self.keys)
        self.assertEqual(reopened.path,factory.path)
        self.assertEqual(reopened.operations.scope,factory.operations.scope)
        job=EncryptedJobStores(self.root,self.manifest,P,self.keys,create=True)
        self.assertNotEqual(job.path,factory.path)
        self.assertEqual(len(self.backend.values),2)
        job.close()
        with self.assertRaises(FileExistsError):
            EncryptedDeliveryStores(self.root,workspace=P,delivery=delivery,
                                    keys=self.keys,create=True)
        self.assertEqual(len(self.backend.values),2)

    def test_delivery_missing_key_never_regenerates(self):
        delivery=self.delivery_fixture()
        EncryptedDeliveryStores(self.root,workspace=P,delivery=delivery,
                                keys=self.keys,create=True)
        self.backend.values.clear()
        with self.assertRaises(KeyUnavailable):
            EncryptedDeliveryStores(self.root,workspace=P,delivery=delivery,keys=self.keys)
        self.assertEqual(self.backend.values,{})

    def test_delivery_missing_journal_never_recreates(self):
        delivery=self.delivery_fixture()
        factory=EncryptedDeliveryStores(self.root,workspace=P,delivery=delivery,
                                        keys=self.keys,create=True)
        journal=factory.path/"operations.sqlite"
        journal.unlink()
        with self.assertRaises(FileNotFoundError):
            EncryptedDeliveryStores(self.root,workspace=P,delivery=delivery,keys=self.keys)
        self.assertFalse(journal.exists())
        self.assertEqual(len(self.backend.values),1)

    def test_screening_blocks_paths_and_credential_patterns(self):
        for path in (".env.production","config/id_ed25519","src/secret.pem",
                     ".ssh/config","../outside","wallet/keys.json"):
            self.assertFalse(path_allowed(path))
        self.assertTrue(path_allowed("src/main.py"))
        body=b'api_key = "'+b'x'*30+b'"'
        self.assertIn("credential_assignment",screen_text(body))
        self.assertEqual(screen_text(b"\x00"),("unsupported_binary",))
        with self.assertRaises(PermissionError):
            approved_text_disclosure(body,classification="synthetic")
        with self.assertRaises(PermissionError):
            approved_text_disclosure(b"hello",classification="public",
                                     parent_classes=("private",))
        with self.assertRaises(PermissionError):
            approved_text_disclosure(b"hello",classification="unknown")
        item=approved_text_disclosure(b"print(1)",classification="synthetic",
                                      path="src/main.py")
        self.assertTrue(item.verify_chunk(0,b"print(1)"))


if __name__=="__main__":
    unittest.main()
