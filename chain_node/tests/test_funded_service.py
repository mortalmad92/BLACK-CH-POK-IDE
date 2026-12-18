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

    def ledger(self):
        from transfer_ledger_review import TransferLedgerReview
        return TransferLedgerReview(self.registry.directory,scope=self.scope,
            genesis={rb.address(rb.public_hex(self.buyer)):100})

    def test_reservation_competes_with_transfer_and_survives_restart(self):
        from transfer_ledger_review import TransferLedgerReview
        from blackchpok_light import transfer_review as tr
        ledger=self.ledger()
        grant=fs.authorize(self.buyer,**self.terms)
        buyer_address=rb.address(rb.public_hex(self.buyer))
        self.assertEqual(ledger.reserve_service(grant,minute=10)["held_micro"],25)
        self.assertEqual(ledger.balance(buyer_address)["balance_micro"],75)
        tx=tr.sign(self.buyer,scope=self.scope,recipient=self.address,
            amount=75,fee=1,nonce=0,issued=10,expires=12)
        with self.assertRaises(PermissionError):
            ledger.submit(tx,minute=10)
        duplicate=fs.authorize(self.buyer,**dict(self.terms,escrow="c"*64))
        with self.assertRaises(PermissionError):
            ledger.reserve_service(duplicate,minute=10)
        reopened=TransferLedgerReview(self.registry.directory,scope=self.scope)
        self.assertTrue(reopened.reserve_service(grant,minute=10)["already_recorded"])
        options={k:v for k,v in self.options.items() if k!="scope"}
        with self.assertRaises(PermissionError):
            reopened.settle_service(grant,**dict(options,public_bytes=b"fake"))
        result=reopened.settle_service(grant,**options)
        self.assertEqual(result["paid_micro"],25)
        self.assertFalse(result["payment_authorized"])
        self.assertTrue(reopened.settle_service(grant,**options)["already_recorded"])
        self.assertEqual(reopened.expire_service(grant,minute=11)["released_micro"],0)
        self.assertEqual(reopened.balance(self.address)["balance_micro"],25)
        self.assertEqual(reopened.balance(buyer_address)["balance_micro"],75)

    def test_concurrent_transfer_and_reservation_cannot_double_spend(self):
        from concurrent.futures import ThreadPoolExecutor
        from blackchpok_light import transfer_review as tr
        ledger=self.ledger()
        grant=fs.authorize(self.buyer,**dict(self.terms,amount_micro=80))
        tx=tr.sign(self.buyer,scope=self.scope,recipient=self.address,
            amount=80,fee=1,nonce=0,issued=10,expires=12)
        def run(operation):
            try:
                operation()
                return "accepted"
            except PermissionError:
                return "refused"
        with ThreadPoolExecutor(max_workers=2) as pool:
            results=list(pool.map(run,(lambda: ledger.reserve_service(grant,minute=10),
                                       lambda: ledger.submit(tx,minute=10))))
        self.assertCountEqual(results,["accepted","refused"])
        self.assertIn(ledger.balance(rb.address(rb.public_hex(self.buyer)))["balance_micro"],(19,20))

    def test_expired_service_refunded_once_and_never_settled(self):
        ledger=self.ledger()
        grant=fs.authorize(self.buyer,**self.terms)
        buyer_address=rb.address(rb.public_hex(self.buyer))
        options={k:v for k,v in self.options.items() if k!="scope"}
        with self.assertRaises(PermissionError):
            ledger.settle_service(grant,**options)
        ledger.reserve_service(grant,minute=10)
        with self.assertRaises(PermissionError):
            ledger.expire_service(grant,minute=10)
        self.assertEqual(ledger.expire_service(grant,minute=11)["released_micro"],25)
        self.assertTrue(ledger.expire_service(grant,minute=12)["already_recorded"])
        with self.assertRaises(PermissionError):
            ledger.settle_service(grant,**options)
        self.assertEqual(ledger.balance(buyer_address)["balance_micro"],100)
        self.assertEqual(ledger.balance(self.address)["balance_micro"],0)

    def test_self_funding_and_unbounded_or_zero_payment_refused(self):
        for changes in (dict(service=rb.public_hex(self.buyer)),dict(wallet=rb.address(self.service))):
            with self.assertRaises(PermissionError):
                fs.authorize(self.buyer,**dict(self.terms,**changes))
        for amount in (0,True,10**30):
            with self.assertRaises(ValueError):
                fs.authorize(self.buyer,**dict(self.terms,amount_micro=amount))


    def ai_fixture(self):
        auditor=Ed25519PrivateKey.generate()
        p,q=rb.public_hex(self.provider),rb.public_hex(self.wallet)
        terms=fs.ai_terms(dict(domain=fs.AI_DOMAIN,scope=self.scope,escrow="d"*64,
            buyer=rb.public_hex(self.buyer),auditor=rb.public_hex(auditor),quote="e"*64,
            caps={p:30,q:20},issued=10,expires=12))
        def sign(key,body,role):
            return key.sign(fs.AI_DOMAIN.encode("ascii")+b":"+role.encode("ascii")+b":"+rb.canonical(body)).hex()
        grant=dict(body=terms,signature=sign(self.buyer,terms,"GRANT"))
        body=dict(domain=fs.AI_DOMAIN+":RECEIPT",terms=fs.commitment(terms),quote=terms["quote"],
                  acceptance="f"*64,review="1"*64,payouts={p:10,q:15},minute=11)
        def receipt(**changes):
            changed=dict(body,**changes)
            return dict(body=changed,buyer_signature=sign(self.buyer,changed,"BUYER"),
                        auditor_signature=sign(auditor,changed,"AUDITOR"))
        return grant,receipt,dict(approved_auditor=terms["auditor"]),p,q

    def test_ai_multi_provider_reserve_settle_and_restart(self):
        from transfer_ledger_review import TransferLedgerReview
        grant,receipt,opts,p,q=self.ai_fixture()
        ledger=self.ledger()
        buyer=rb.address(rb.public_hex(self.buyer))
        self.assertEqual(ledger.reserve_ai(grant,minute=10,**opts)["held_micro"],50)
        self.assertEqual(ledger.balance(buyer)["held_micro"],50)
        ledger.reserve_service(fs.authorize(self.buyer,**self.terms),minute=10)
        self.assertEqual(ledger.balance(buyer)["balance_micro"],25)
        with self.assertRaises(PermissionError):
            ledger.settle_ai(grant,receipt(payouts={p:31}),minute=11,**opts)
        with self.assertRaises(PermissionError):
            ledger.settle_ai(grant,dict(receipt(),auditor_signature="0"*128),minute=11,**opts)
        result=ledger.settle_ai(grant,receipt(),minute=11,**opts)
        self.assertEqual((result["paid_micro"],result["released_micro"]),(25,25))
        self.assertFalse(result["finality_verified"])
        ledger=TransferLedgerReview(self.registry.directory,scope=self.scope)
        self.assertTrue(ledger.settle_ai(grant,receipt(),minute=15,**opts)["already_recorded"])
        self.assertEqual(ledger.balance(rb.address(p))["balance_micro"],10)
        self.assertEqual(ledger.balance(rb.address(q))["balance_micro"],15)
        self.assertEqual(ledger.balance(buyer)["balance_micro"],50)
        with self.assertRaises(PermissionError):
            ledger.settle_ai(grant,receipt(payouts={p:1}),minute=15,**opts)

    def test_ai_expiry_or_zero_result_never_pays(self):
        for success in (False,True):
            with self.subTest(success=success):
                import tempfile
                from transfer_ledger_review import TransferLedgerReview
                with tempfile.TemporaryDirectory() as directory:
                    buyer=rb.address(rb.public_hex(self.buyer))
                    ledger=TransferLedgerReview(directory,scope=self.scope,genesis={buyer:100})
                    grant,receipt,opts,p,q=self.ai_fixture()
                    ledger.reserve_ai(grant,minute=10,**opts)
                    if success:
                        result=ledger.settle_ai(grant,receipt(payouts={}),minute=11,**opts)
                    else:
                        result=ledger.expire_ai(grant,minute=12,**opts)
                        with self.assertRaises(PermissionError):
                            ledger.settle_ai(grant,receipt(),minute=12,**opts)
                    self.assertEqual(result["paid_micro"],0)
                    self.assertEqual(result["released_micro"],50)
                    self.assertEqual(ledger.balance(buyer)["balance_micro"],100)
