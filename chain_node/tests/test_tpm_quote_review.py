"""Synthetic RSA-signed TPM wire fixtures, NOT hardware-generated quotes."""
import sys
from pathlib import Path
import struct
import tempfile
import unittest
from dataclasses import replace
ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ed25519, rsa, padding
from blackchpok_light import reward_binding as rb
from device_admission_review import DeviceAdmissionReview
import tpm_quote_review as tq

class QuoteTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.ak=rsa.generate_private_key(public_exponent=65537,key_size=2048)
        cls.enrolled=tq.EnrolledDevice("b"*64,cls.ak.public_key().public_bytes(
            serialization.Encoding.PEM,serialization.PublicFormat.SubjectPublicKeyInfo),
            b"\x00\x0b"+b"n"*32,b"\x81\x00\x00",b"p"*32)

    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.issuer=ed25519.Ed25519PrivateKey.generate()
        self.registry=DeviceAdmissionReview(tmp.name,scope="a"*64,issuer=rb.public_hex(self.issuer),create=True)
        self.service=rb.public_hex(ed25519.Ed25519PrivateKey.generate())
        self.wallet=rb.address(rb.public_hex(ed25519.Ed25519PrivateKey.generate()))
        self.challenge=self.registry.issue_challenge(self.service,self.wallet,minute=10)

    def quote(self,*,nonce=None,selection=None,digest=None,safe=1):
        e=self.enrolled
        sized=lambda data:struct.pack("!H",len(data))+data
        body=(struct.pack("!IH",tq.MAGIC,tq.ATTEST_QUOTE)+sized(e.qualified_signer)
              +sized(nonce if nonce is not None else tq.qualification(self.challenge))
              +struct.pack("!QIIBQ",100,0,0,safe,1)+struct.pack("!IHB",1,tq.SHA256,3)
              +(selection if selection is not None else e.pcr_selection)
              +sized(digest if digest is not None else e.pcr_digest))
        return body,self.ak.sign(body,padding.PKCS1v15(),hashes.SHA256())

    def test_pinned_quote_gates_verifier_response_and_durable_admission(self):
        quote,sig=self.quote()
        report=tq.verify_quote(self.challenge,self.enrolled,quote,sig,minute=10)
        self.assertFalse(report["hardware_provenance_verified"])
        self.assertFalse(report["reward_eligible"])
        cert,response=tq.issue_after_quote(self.issuer,self.challenge,self.enrolled,quote,sig,minute=10,last=20)
        self.registry.admit(self.challenge,cert,response,minute=10)
        self.assertEqual(self.registry.require(cert,minute=10)["device"],self.enrolled.device)

    def test_valid_signatures_on_wrong_nonce_or_measurements_refused(self):
        for changes in (dict(nonce=b"q"*32),dict(selection=b"\x01\x00\x00"),
                        dict(digest=b"q"*32),dict(safe=0)):
            with self.subTest(changes=changes),self.assertRaises(PermissionError):
                tq.issue_after_quote(self.issuer,self.challenge,self.enrolled,*self.quote(**changes),minute=10,last=20)
        quote,sig=self.quote()
        other=self.registry.issue_challenge(self.service,self.wallet,minute=10)
        with self.assertRaises(PermissionError):
            tq.verify_quote(other,self.enrolled,quote,sig,minute=10)
        with self.assertRaises(PermissionError):
            tq.verify_quote(self.challenge,self.enrolled,quote,sig,minute=15)

    def test_tampered_signature_revocation_wrong_ak_and_malformed_quote(self):
        quote,sig=self.quote()
        bad_key=rsa.generate_private_key(public_exponent=65537,key_size=2048).public_key().public_bytes(
            serialization.Encoding.PEM,serialization.PublicFormat.SubjectPublicKeyInfo)
        for enrollment,signature in ((self.enrolled,bytes(len(sig))),
            (replace(self.enrolled,revoked=True),sig),(replace(self.enrolled,ak_pem=bad_key),sig)):
            with self.assertRaises(PermissionError):
                tq.verify_quote(self.challenge,enrollment,quote,signature,minute=10)
        for malformed in (quote[:-1],quote+b"x",b"x"*1025,bytes(len(quote))):
            with self.assertRaises((ValueError,PermissionError)):
                tq.verify_quote(self.challenge,self.enrolled,malformed,sig,minute=10)
