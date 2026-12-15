"""Acceptance of an extracted chain distribution, not production consensus."""
import http.client
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import unittest

ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))

from blackchpok_ide import chain_server, chain_client, ledger_audit, swarm_mesh


class IndependentChainTests(unittest.TestCase):
    def test_shared_modules_loaded_only_from_distribution(self):
        for module in (chain_server,chain_client,ledger_audit,swarm_mesh):
            self.assertTrue(Path(module.__file__).resolve().is_relative_to(ROOT))
        for absent in ("main_window.py","agent.py","editor.py","native_engine.py"):
            self.assertFalse((ROOT/"blackchpok_ide"/absent).exists())
        self.assertNotIn("tkinter",sys.modules)

    def test_check_does_not_create_or_modify_ledger(self):
        result=subprocess.run([sys.executable,"-I",str(ROOT/"launch_chain.py"),"--check"],
            cwd=ROOT,capture_output=True,text=True,timeout=30,check=True)
        self.assertFalse(json.loads(result.stdout)["activation_authorized"])

    def test_shared_reward_review_matches_chain_address_and_never_authorizes_payment(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from blackchpok_light import reward_binding as rb
        service=Ed25519PrivateKey.generate()
        wallet=Ed25519PrivateKey.generate()
        address=swarm_mesh.address_from_pubkey(rb.public_hex(wallet))
        self.assertEqual(address,rb.address(rb.public_hex(wallet)))
        with tempfile.TemporaryDirectory() as folder:
            challenge=Path(folder)/"challenge.json"
            proof=Path(folder)/"proof.json"
            def run(*args):
                return subprocess.run([sys.executable,"-I",str(ROOT/"launch_chain.py"),*args],
                    cwd=ROOT,capture_output=True,text=True,timeout=30)
            create=run("reward-challenge","--service-public",rb.public_hex(service),
                       "--wallet-address",address,"--minute","10","--output",str(challenge))
            self.assertEqual(create.returncode,0,create.stderr)
            expected=rb.decode(challenge.read_bytes())
            proof.write_bytes(rb.canonical(rb.sign_binding(expected,service,wallet)))
            checked=run("verify-reward-binding","--challenge",str(challenge),
                "--proof",str(proof),"--minute","10")
            self.assertEqual(checked.returncode,0,checked.stderr)
            report=json.loads(checked.stdout)
            self.assertFalse(report["activation_authorized"])
            self.assertFalse(report["reward_eligible"])
            self.assertFalse(report["wallet_operations_authorized"])

    def registry_fixture(self,folder):
        from reward_registry import RewardRegistry
        from blackchpok_light import reward_binding as rb
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        service=Ed25519PrivateKey.generate()
        wallet=Ed25519PrivateKey.generate()
        scope="a"*64
        registry=RewardRegistry(Path(folder),scope=scope,create=True)
        expected=registry.issue(rb.public_hex(service),rb.address(rb.public_hex(wallet)),minute=10)
        return registry,scope,service,wallet,expected,rb.sign_binding(expected,service,wallet)

    def test_registry_persists_binding_and_refuses_replay(self):
        from reward_registry import RewardRegistry
        with tempfile.TemporaryDirectory() as folder:
            registry,scope,service,wallet,expected,proof=self.registry_fixture(folder)
            report=registry.register(proof,minute=10)
            self.assertFalse(report["reward_eligible"])
            reopened=RewardRegistry(folder,scope=scope)
            self.assertEqual(reopened.lookup(expected["service_public"]),report)
            with self.assertRaises(PermissionError):
                reopened.register(proof,minute=11)
            with self.assertRaises(PermissionError):
                reopened.issue(expected["service_public"],expected["wallet_address"],minute=11)

    def test_registry_rejects_unissued_and_tampered_proofs(self):
        from blackchpok_light import reward_binding as rb
        with tempfile.TemporaryDirectory() as folder:
            registry,scope,service,wallet,expected,proof=self.registry_fixture(folder)
            other=rb.challenge(expected["service_public"],expected["wallet_address"],minute=10)
            with self.assertRaises(PermissionError):
                registry.register(rb.sign_binding(other,service,wallet),minute=10)
            with self.assertRaises(PermissionError):
                registry.register(dict(proof,wallet_signature="0"*128),minute=10)
            self.assertIsNone(registry.lookup(expected["service_public"]))
            self.assertEqual(registry.register(proof,minute=10)["status"],"REVIEW_REGISTERED")

    def test_registry_expiry_scope_and_monotonic_clock(self):
        from reward_registry import RewardRegistry
        from blackchpok_light import reward_binding as rb
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        with tempfile.TemporaryDirectory() as folder:
            registry,scope,service,wallet,expected,proof=self.registry_fixture(folder)
            with self.assertRaises(PermissionError):
                registry.register(proof,minute=25)
            other=Ed25519PrivateKey.generate()
            registry.issue(rb.public_hex(other),expected["wallet_address"],minute=26)
            with self.assertRaises(PermissionError):
                registry.register(proof,minute=10)
            with self.assertRaises(PermissionError):
                RewardRegistry(folder,scope="b"*64)
            with self.assertRaises(FileExistsError):
                RewardRegistry(folder,scope=scope,create=True)

    def test_registry_missing_database_not_created_on_open(self):
        from reward_registry import RewardRegistry,NAME
        with tempfile.TemporaryDirectory() as folder:
            with self.assertRaises(FileNotFoundError):
                RewardRegistry(folder,scope="a"*64)
            self.assertFalse((Path(folder)/NAME).exists())

    def test_real_loopback_health_and_write_refusal(self):
        with tempfile.TemporaryDirectory() as folder:
            directory=Path(folder)/"not-created"
            with chain_server.ReviewHTTPServer(("127.0.0.1",0),
                    chain_server.review_handler(directory)) as server:
                worker=threading.Thread(target=server.serve_forever,daemon=True)
                worker.start()
                try:
                    result=chain_client.read_chain_health(server.server_port)
                    self.assertEqual(result["status"],"RUNNING")
                    self.assertEqual(result["mode"],"HISTORICAL_REVIEW_ONLY")
                    self.assertEqual(result["audit"]["status"],"BLOCKED")
                    self.assertFalse(result["activation_authorized"])
                    connection=http.client.HTTPConnection("127.0.0.1",server.server_port,timeout=3)
                    try:
                        connection.request("POST","/wallet/transfer",body=b"{}",
                            headers={"Content-Type":"application/json","Connection":"close"})
                        response=connection.getresponse()
                        self.assertEqual(response.status,403)
                        response.read()
                    finally:
                        connection.close()
                    self.assertFalse(directory.exists())
                finally:
                    server.shutdown()
                    worker.join(3)
                self.assertFalse(worker.is_alive())


if __name__=="__main__":
    unittest.main()
