"""Deferred regressions for synthetic escrow only; no real wallet or chain."""
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path
from hashlib import sha256

from blackchpok_ide.codemesh_protocol import Manifest,PieceSpec,Evidence,commitment
from blackchpok_ide.codemesh_wire import public_key_hex
from blackchpok_ide.codemesh_journal import PieceJournal
from blackchpok_ide.codemesh_delivery import ChangedFile,DeliveryManifest,group_delivery_digest
from blackchpok_ide.codemesh_payment_contract import Share,SuccessTerms,AcceptanceClaims,control_message
from blackchpok_ide.codemesh_escrow_sim import SyntheticEscrow

D="a"*64
GATES=("integrity","scope","functional","security")
GROUP=("integration","regression","delivery")


class EscrowSimulationTests(unittest.TestCase):
    def setUp(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        self.keys={r:Ed25519PrivateKey.generate() for r in ("buyer","coder","verifier","assembler","auditor")}
        self.ids={r:public_key_hex(k) for r,k in self.keys.items()}
        self.now=100
        self.tmp=tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root=Path(self.tmp.name)
        policy=commitment("journal-policy",[[self.ids["verifier"]],[D]])
        self.manifest=Manifest("testnet","job",D,D,policy,(
            PieceSpec("a",D,(),GATES),),GROUP,100,1000)
        shares=tuple(sorted((Share(self.ids["coder"],"coder",40),
                             Share(self.ids["verifier"],"verifier",20),
                             Share(self.ids["assembler"],"assembler",10)),key=lambda s:s.key))
        self.terms=SuccessTerms(D,self.manifest.digest,self.ids["buyer"],self.ids["auditor"],100,900,shares)
        self.initial={v:200 if r=="buyer" else 0 for r,v in self.ids.items()}
        self.ledger=self.open()
        self.journal=PieceJournal(self.root/"pieces.sqlite",self.manifest,
            trusted_keys=(self.ids["verifier"],),allowed_environments=(D,),clock=lambda:self.now)

    def open(self):
        return SyntheticEscrow(self.root/"simulation.sqlite",scope=D,
            initial_balances=self.initial,auditors=(self.ids["auditor"],),clock=lambda:self.now)

    def consents(self,terms):
        return {self.ids[r]:self.keys[r].sign(terms.message).hex()
                for r in ("buyer","coder","verifier","assembler")}

    def reserve(self):
        return self.ledger.reserve(self.terms,self.manifest,self.consents(self.terms))

    def evidence(self,subject,attempt,artifact,inputs,gates):
        e=Evidence(self.manifest.digest,subject,attempt,artifact,inputs,D,
            self.ids["verifier"],tuple((g,"PASS") for g in gates),800,"")
        return replace(e,signature=self.keys["verifier"].sign(e.message()).hex())

    def accepted(self):
        lease=self.journal.lease("a",self.ids["coder"])
        body=b"synthetic"
        e=self.evidence("a",lease["attempt_id"],sha256(body).hexdigest(),lease["input_digest"],GATES)
        self.assertTrue(self.journal.accept("a",lease["attempt_id"],body,e))
        assembly=self.journal.assembly_request(self.ids["assembler"])
        delivery=DeliveryManifest(self.manifest.digest,D,assembly["piece_root"],
            (ChangedFile("a.py",D,"b"*64,10),))
        tree="c"*64
        group=self.evidence("group",assembly["attempt_id"],
            group_delivery_digest(delivery,tree),assembly["piece_root"],GROUP)
        binding=self.journal.synthetic_group_binding(delivery,tree,group)
        self.assertIsNotNone(binding)
        c=AcceptanceClaims(self.terms.digest,binding.digest,"","")
        c=replace(c,service_signature=self.keys["auditor"].sign(c.message("service")).hex(),
                    delivery_signature=self.keys["buyer"].sign(c.message("delivery")).hex())
        return delivery,tree,group,c

    def test_reservation_and_exactly_once_settlement_after_restart(self):
        self.assertEqual(self.reserve()["synthetic_held_micro"],100)
        self.assertEqual(self.ledger.balances()[self.ids["buyer"]],100)
        self.assertEqual(self.reserve()["synthetic_held_micro"],100)
        args=self.accepted()
        result=self.ledger.settle(self.terms,self.journal,*args)
        self.assertEqual(result["synthetic_paid_micro"],70)
        self.assertEqual(result["synthetic_released_micro"],30)
        self.assertFalse(result["spend_authorized"])
        self.assertFalse(result["chain_finality"])
        balances=self.ledger.balances()
        self.assertEqual(balances[self.ids["buyer"]],130)
        self.assertEqual(balances[self.ids["coder"]],40)
        self.assertEqual(sum(balances.values()),200)
        self.ledger=self.open()
        self.assertEqual(self.ledger.settle(self.terms,self.journal,*args),result)
        self.assertEqual(self.ledger.balances(),balances)

    def test_invalid_quality_service_and_delivery_never_pay(self):
        self.reserve()
        delivery,tree,group,claims=self.accepted()
        for args in ((delivery,"d"*64,group,claims),
                     (delivery,tree,group,replace(claims,service_signature="0"*128)),
                     (delivery,tree,group,replace(claims,delivery_signature="0"*128))):
            with self.assertRaises(PermissionError):
                self.ledger.settle(self.terms,self.journal,*args)
        self.assertEqual(self.ledger.balances()[self.ids["coder"]],0)
        self.assertEqual(self.ledger.status(self.terms)["synthetic_held_micro"],100)

    def test_cancel_and_dispute_expiry_release_without_payment(self):
        self.reserve()
        self.ledger.dispute(self.terms,self.ids["coder"],
            self.keys["coder"].sign(control_message(self.terms,"dispute")).hex())
        self.assertEqual(self.ledger.status(self.terms)["state"],"disputed")
        with self.assertRaises(ValueError):
            self.ledger.cancel(self.terms,self.keys["buyer"].sign(control_message(self.terms,"cancel")).hex())
        self.now=900
        self.assertEqual(self.ledger.expire(self.terms)["synthetic_paid_micro"],0)
        self.assertEqual(self.ledger.balances(),self.initial)
        self.assertEqual(self.ledger.expire(self.terms)["synthetic_released_micro"],100)

    def test_expired_evidence_and_signed_cancel(self):
        self.reserve()
        args=self.accepted()
        self.now=800
        with self.assertRaises(PermissionError):
            self.ledger.settle(self.terms,self.journal,*args)
        cancel=self.keys["buyer"].sign(control_message(self.terms,"cancel")).hex()
        result=self.ledger.cancel(self.terms,cancel)
        self.assertEqual(result["synthetic_paid_micro"],0)
        self.assertEqual(self.ledger.cancel(self.terms,cancel),result)
        self.assertEqual(self.ledger.balances(),self.initial)

    def test_missing_consent_and_second_reservation_blocked(self):
        signatures=self.consents(self.terms)
        del signatures[self.ids["coder"]]
        with self.assertRaises(PermissionError):
            self.ledger.reserve(self.terms,self.manifest,signatures)
        self.reserve()
        changed=replace(self.terms,cap_micro=90)
        with self.assertRaises(ValueError):
            self.ledger.reserve(changed,self.manifest,self.consents(changed))

    def test_insufficient_balance_no_partial_debit(self):
        self.reserve()
        m=replace(self.manifest,job_id="job2",cap_micro=150)
        t=replace(self.terms,manifest=m.digest,cap_micro=150)
        with self.assertRaises(ValueError):
            self.ledger.reserve(t,m,self.consents(t))
        self.assertEqual(self.ledger.balances()[self.ids["buyer"]],100)


if __name__=="__main__":
    unittest.main()
