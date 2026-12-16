import sys
from pathlib import Path
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from blackchpok_light import device_review as dr, reward_binding as rb
from device_admission_review import DeviceAdmissionReview, sign_response

class AdmissionTests(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder=tmp.name
        self.issuer=Ed25519PrivateKey.generate()
        self.opts=dict(scope="a"*64,issuer=rb.public_hex(self.issuer))
        self.db=DeviceAdmissionReview(self.folder,create=True,**self.opts)
        self.service=rb.public_hex(Ed25519PrivateKey.generate())
        self.wallet=rb.address(rb.public_hex(Ed25519PrivateKey.generate()))

    def proof(self,service=None,device="b"*64,minute=10,last=20):
        service=service or self.service
        challenge=self.db.issue_challenge(service,self.wallet,minute=minute)
        certificate=dr.issue(self.issuer,scope=self.opts["scope"],device=device,
                             service=service,wallet=self.wallet,first=minute,last=last)
        return challenge,certificate,sign_response(self.issuer,challenge,certificate)

    def test_challenge_required_replay_and_revocation_persist(self):
        challenge,cert,signature=self.proof()
        with self.assertRaises(PermissionError):
            self.db.require(cert,minute=10)
        with self.assertRaises(PermissionError):
            self.db.admit(challenge,cert,"0"*128,minute=10)
        digest=self.db.admit(challenge,cert,signature,minute=10)
        again=DeviceAdmissionReview(self.folder,**self.opts)
        self.assertEqual(again.require(cert,minute=10)["device"],"b"*64)
        with self.assertRaises(PermissionError):
            again.admit(challenge,cert,signature,minute=10)
        again.revoke(digest,minute=11)
        with self.assertRaises(PermissionError):
            self.db.require(cert,minute=11)
        with self.assertRaises(PermissionError):
            again.admit(*self.proof(minute=11),minute=11)
        new=self.proof(minute=20,last=30)
        again.admit(*new,minute=20)
        self.assertEqual(again.require(new[1],minute=20)["service"],self.service)

    def test_device_and_service_overlap_even_for_distinct_keys(self):
        first=self.proof()
        self.db.admit(*first,minute=10)
        other=rb.public_hex(Ed25519PrivateKey.generate())
        with self.assertRaises(PermissionError):
            self.db.admit(*self.proof(service=other),minute=10)
        with self.assertRaises(PermissionError):
            self.db.admit(*self.proof(device="c"*64),minute=10)

    def test_concurrent_admissions_only_one_lease(self):
        proofs=[self.proof(service=rb.public_hex(Ed25519PrivateKey.generate())) for _ in range(2)]
        def attempt(proof):
            try:
                self.db.admit(*proof,minute=10)
                return True
            except PermissionError:
                return False
        with ThreadPoolExecutor(max_workers=2) as pool:
            self.assertCountEqual(list(pool.map(attempt,proofs)),[True,False])

    def test_persisted_verifier_proof_rechecked_on_every_use(self):
        import sqlite3
        from contextlib import closing
        proof=self.proof()
        digest=self.db.admit(*proof,minute=10)
        with closing(sqlite3.connect(self.db.path)) as conn, conn:
            conn.execute("UPDATE leases SET response=? WHERE digest=?",("0"*128,digest))
        with self.assertRaises(PermissionError):
            self.db.require(proof[1],minute=10)

    def test_expired_and_unissued_challenges_refused(self):
        challenge,cert,signature=self.proof()
        with self.assertRaises(PermissionError):
            self.db.admit(challenge,cert,signature,minute=15)
        changed=dict(challenge,nonce="e"*64)
        with self.assertRaises(PermissionError):
            self.db.admit(changed,cert,sign_response(self.issuer,changed,cert),minute=10)
