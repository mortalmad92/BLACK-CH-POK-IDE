"""Cryptographic service authorization tests; no balance store or mint."""
import hashlib
import sys
import tempfile
import unittest
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from blackchpok_light import reward_binding as rb,service_review as sr,mesh_directory as md
from reward_registry import RewardRegistry
import funded_service as fs

class FundedServiceTests(unittest.TestCase):
    def setUp(self):
        temp=tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.scope="a"*64
        self.buyer,self.provider,self.wallet=[Ed25519PrivateKey.generate() for _ in range(3)]
        self.service=rb.public_hex(self.provider)
        self.address=rb.address(rb.public_hex(self.wallet))
        self.registry=RewardRegistry(temp.name,scope=self.scope,create=True)
        binding=self.registry.issue(self.service,self.address,minute=10)
        self.registry.register(rb.sign_binding(binding,self.provider,self.wallet),minute=10)
        self.data=b"public checkpoint fixture"
        self.expected=sr.challenge(scope=self.scope,minute=10,provider=self.service,
            recipient=rb.public_hex(self.buyer),expected_sha256=hashlib.sha256(self.data).hexdigest(),size=len(self.data))
        context=bytes.fromhex(self.scope+self.expected["sha256"])
        sig=self.provider.sign(md._reply_message(md.GET,sr._nonce(self.expected),context+self.data)).hex()
        self.proof=dict(challenge=self.expected,provider_signature=sig,
                        recipient_signature=self.buyer.sign(sr._ack_message(self.expected,sig)).hex())
        self.terms=dict(scope=self.scope,escrow="b"*64,service=self.service,wallet=self.address,
                        request=fs.commitment(self.expected),amount_micro=25,issued=10,expires=11)
        self.options=dict(scope=self.scope,minute=10,registry=self.registry,
            expected_challenge=self.expected,public_bytes=self.data,proof=self.proof,
            approved_recipients=frozenset({rb.public_hex(self.buyer)}))

    def test_software_identity_can_prepare_claim_but_never_mint(self):
        grant=fs.authorize(self.buyer,**self.terms)
        claim=fs.prepare_claim(grant,**self.options)
        self.assertEqual(claim.amount_micro,25)
        self.assertFalse(claim.status()["mint_eligible"])
        self.assertFalse(claim.status()["payment_authorized"])
        self.assertFalse(claim.status()["hardware_attestation_required"])
        self.assertEqual(claim,fs.prepare_claim(grant,**self.options))
        other=fs.prepare_claim(fs.authorize(self.buyer,**dict(self.terms,amount_micro=26)),**self.options)
        self.assertEqual(other.idempotency_key,claim.idempotency_key)
        self.assertNotEqual(other.terms_digest,claim.terms_digest)

    def test_tampered_amount_expiry_and_unauthorized_delivery_refused(self):
        grant=fs.authorize(self.buyer,**self.terms)
        with self.assertRaises(PermissionError):
            fs.prepare_claim(dict(grant,body=dict(grant["body"],amount_micro=26)),**self.options)
        for changes in (dict(minute=11),dict(public_bytes=b"fake"),
                        dict(approved_recipients=frozenset({self.service})),
                        dict(proof=dict(self.proof,recipient_signature="0"*128))):
            with self.assertRaises(PermissionError):
                fs.prepare_claim(grant,**dict(self.options,**changes))
        with self.assertRaises(PermissionError):
            fs.prepare_claim(fs.authorize(self.buyer,**dict(self.terms,wallet="chpok1"+"c"*38)),**self.options)

    def test_self_funding_and_unbounded_or_zero_payment_refused(self):
        for changes in (dict(service=rb.public_hex(self.buyer)),dict(wallet=rb.address(self.service))):
            with self.assertRaises(PermissionError):
                fs.authorize(self.buyer,**dict(self.terms,**changes))
        for amount in (0,True,10**30):
            with self.assertRaises(ValueError):
                fs.authorize(self.buyer,**dict(self.terms,amount_micro=amount))
