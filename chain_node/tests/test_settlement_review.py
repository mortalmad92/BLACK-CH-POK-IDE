import hashlib
import tempfile
import threading
import unittest
from pathlib import Path
import sys

ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from blackchpok_light import reward_binding as rb, mesh_directory as md, transport, service_review as sr, device_review as dr
from reward_registry import RewardRegistry
from light_settlement_review import SettlementReview
from device_admission_review import DeviceAdmissionReview, sign_response

class SettlementTests(unittest.TestCase):
    def test_delivery_admission_budget_and_restart(self):
        scope="a"*64
        issuer,provider,wallet,recipient=[Ed25519PrivateKey.generate() for _ in range(4)]
        public=rb.public_hex(provider)
        address=rb.address(rb.public_hex(wallet))
        body=b"public test data"
        digest=hashlib.sha256(body).hexdigest()
        directory=md.Directory(scope)
        directory.load_public_checkpoint(body,expected_sha256=digest)
        with tempfile.TemporaryDirectory() as folder:
            registry=RewardRegistry(folder,scope=scope,create=True)
            binding=registry.issue(public,address,minute=10)
            registry.register(rb.sign_binding(binding,provider,wallet),minute=10)
            opts=dict(scope=scope,issuer=rb.public_hex(issuer),historical_minted=1_000_001_000560)
            db=SettlementReview(folder,create=True,**opts)
            challenge=sr.challenge(scope=scope,minute=10,provider=public,
                      recipient=rb.public_hex(recipient),expected_sha256=digest,size=len(body))
            with transport.make_server("127.0.0.1",0,provider,directory=directory) as server:
                worker=threading.Thread(target=server.serve_forever,daemon=True)
                worker.start()
                try:
                    data,proof=sr.receive("127.0.0.1",server.server_address[1],challenge,recipient)
                finally:
                    server.shutdown()
                    worker.join(5)
            cert=dr.issue(issuer,scope=scope,device="b"*64,service=public,wallet=address,first=10,last=20)
            admission=DeviceAdmissionReview(folder,scope=scope,issuer=rb.public_hex(issuer),create=True)
            enrollment=admission.issue_challenge(public,address,minute=10)
            args=dict(minute=10,items=[(challenge,data,proof)],certificates=[cert],registry=registry,admission=admission,
                      approved_recipients=frozenset({rb.public_hex(recipient)}))
            with self.assertRaises(PermissionError):
                db.settle(**dict(args,certificates=[]))
            with self.assertRaises(PermissionError):
                db.settle(**dict(args,certificates=[cert,cert]))
            with self.assertRaises(PermissionError):
                db.settle(**args)
            admission.admit(enrollment,cert,sign_response(issuer,enrollment,cert),minute=10)
            result=db.settle(**args)
            self.assertFalse(result["activation_authorized"])
            self.assertLessEqual(result["simulated_micro"],1000)
            self.assertLessEqual(result["simulated_micro"],result["budget_micro"])
            self.assertFalse(result["already_recorded"])
            reopened=SettlementReview(folder,**opts)
            self.assertTrue(reopened.settle(**args)["already_recorded"])
            with self.assertRaises(PermissionError):
                reopened.settle(**dict(args,items=[],certificates=[]))
            with self.assertRaises(PermissionError):
                reopened.settle(**dict(args,minute=9,items=[],certificates=[]))

    def test_certificate_scope_signature_and_expiry(self):
        issuer,service,wallet=[Ed25519PrivateKey.generate() for _ in range(3)]
        scope="a"*64
        cert=dr.issue(issuer,scope=scope,device="b"*64,service=rb.public_hex(service),
                      wallet=rb.address(rb.public_hex(wallet)),first=10,last=20)
        params=dict(scope=scope,minute=10,issuer=rb.public_hex(issuer))
        self.assertEqual(dr.verify(cert,**params)["device"],"b"*64)
        for changed in (dict(cert,signature="0"*128),dict(cert,body=dict(cert["body"],device="c"*64))):
            with self.assertRaises(PermissionError):
                dr.verify(changed,**params)
        with self.assertRaises(PermissionError):
            dr.verify(cert,**dict(params,minute=20))
