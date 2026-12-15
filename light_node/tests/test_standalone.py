"""Standalone acceptance tests; run with only this distribution on sys.path."""
from pathlib import Path
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch

from blackchpok_light import __version__, service, transport
from blackchpok_light.__main__ import main


class StandaloneTests(unittest.TestCase):
    def test_version_and_no_ide_import(self):
        self.assertTrue(__version__)
        self.assertFalse(any(name=="blackchpok_ide" or name.startswith("blackchpok_ide.")
                             for name in sys.modules))

    def test_profile_reuses_identity_and_refuses_missing_key(self):
        with tempfile.TemporaryDirectory() as folder:
            profile=Path(folder)/"profile"
            key=service.profile_key(profile)
            public=transport.public_hex(transport.load_key(key))
            self.assertEqual(service.profile_key(profile),key)
            self.assertEqual(transport.public_hex(transport.load_key(key)),public)
            key.unlink()
            with self.assertRaises(OSError):
                transport.load_key(service.profile_key(profile))
            self.assertFalse(key.exists())

    def test_invalid_public_bind_does_not_create_profile(self):
        with tempfile.TemporaryDirectory() as folder:
            profile=Path(folder)/"profile"
            self.assertEqual(main(["start","--data-dir",str(profile),"--host","0.0.0.0"]),2)
            self.assertFalse(profile.exists())

    def test_start_emits_live_identity_and_signed_loopback_response(self):
        with tempfile.TemporaryDirectory() as folder:
            profile=Path(folder)/"profile"
            reports=[]
            original=transport.make_server
            servers=[]
            def build(host,port,key):
                server=original(host,port,key)
                servers.append(server)
                return server
            def emit(report):
                reports.append(report)
                # Run one real accept/response in the server loop; the mock
                # controls shutdown only, never signs or fabricates a reply.
                server=servers[0]
                def once(**kwargs):
                    worker=threading.Thread(target=server.handle_request,daemon=True)
                    server.timeout=3
                    worker.start()
                    try:
                        probe=transport.probe("127.0.0.1",report["port"],report["service_public"])
                        self.assertEqual(probe["status"],"REACHABILITY_VERIFIED")
                    finally:
                        worker.join(4)
                    self.assertFalse(worker.is_alive())
                server.serve_forever=once
            with patch.object(transport,"make_server",side_effect=build):
                self.assertEqual(service.run_service(host="127.0.0.1",port=0,data_dir=profile,emit=emit),0)
            self.assertFalse(reports[0]["reward_eligible"])
            self.assertFalse(reports[0]["activation_authorized"])
            self.assertTrue((profile/"service.key").exists())

    def test_distribution_contains_only_explicit_public_files(self):
        import importlib.util
        import zipfile
        source=Path(__file__).resolve().parents[1]
        spec=importlib.util.spec_from_file_location("standalone_pack",source/"package_standalone.py")
        pack=importlib.util.module_from_spec(spec)
        spec.loader.exec_module(pack)
        with tempfile.TemporaryDirectory() as folder:
            first=Path(folder)/"first.zip"
            second=Path(folder)/"second.zip"
            self.assertEqual(pack.build(source,first),pack.build(source,second))
            with zipfile.ZipFile(first) as z:
                self.assertEqual(set(z.namelist()),{"light_node/"+p for p in pack.FILES})
                self.assertIsNone(z.testzip())
            with self.assertRaises(FileExistsError):
                pack.build(source,first)

    def test_reward_binding_rejects_wrong_wallet_expiry_and_changed_challenge(self):
        from copy import deepcopy
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from blackchpok_light import reward_binding as rb,wallet
        service=Ed25519PrivateKey.generate()
        spending=Ed25519PrivateKey.generate()
        expected=rb.challenge(rb.public_hex(service),wallet.address(spending),minute=10)
        proof=rb.sign_binding(expected,service,spending)
        self.assertTrue(rb.verify_binding(proof,expected_challenge=expected,finalized_minute=10))
        self.assertFalse(rb.verify_binding(proof,expected_challenge=expected,finalized_minute=25))
        altered=deepcopy(proof)
        altered["challenge"]["nonce"]="0"*64
        self.assertFalse(rb.verify_binding(altered,expected_challenge=expected,finalized_minute=10))
        with self.assertRaises(PermissionError):
            rb.sign_binding(expected,service,Ed25519PrivateKey.generate())

    def test_reward_binding_requires_both_keys_and_strict_review_domain(self):
        from copy import deepcopy
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from blackchpok_light import reward_binding as rb
        service=Ed25519PrivateKey.generate()
        spending=Ed25519PrivateKey.generate()
        expected=rb.challenge(rb.public_hex(service),rb.address(rb.public_hex(spending)),minute=2)
        proof=rb.sign_binding(expected,service,spending)
        for field in ("service_signature","wallet_signature"):
            changed=dict(proof)
            changed[field]="0"*128
            self.assertFalse(rb.verify_binding(changed,expected_challenge=expected,finalized_minute=2))
        with self.assertRaises(ValueError):
            rb.challenge(rb.public_hex(service),rb.address(rb.public_hex(service)),minute=2)
        with self.assertRaises(ValueError):
            rb.decode(b'{"nonce":"a","nonce":"b"}')
        with self.assertRaises(ValueError):
            rb.validate_challenge(dict(expected,activation_authorized=True))
        self.assertFalse(rb.verify_binding(proof,expected_challenge=expected,finalized_minute=True))

    def test_default_wallet_profile_separate_from_node_identity(self):
        with tempfile.TemporaryDirectory() as folder:
            profile=Path(folder)/"node"
            with patch.object(service,"default_profile",return_value=profile):
                path=service.default_wallet_key()
                self.assertNotEqual(path.parent,profile)
                self.assertFalse(path.exists())
                self.assertFalse(profile.exists())
                self.assertEqual(service.default_wallet_key(),path)

    def test_reward_review_modal_wallet_change_blocks_before_unlock(self):
        from blackchpok_light import cabinet,reward_binding as rb,wallet
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        with tempfile.TemporaryDirectory() as folder:
            profile=Path(folder)/"node"
            service_path=service.profile_key(profile)
            identity=transport.load_key(service_path)
            wallet_key=Ed25519PrivateKey.generate()
            address=wallet.address(wallet_key)
            challenge=rb.challenge(rb.public_hex(identity),address,minute=1)
            selected=[address]
            def confirm(_):
                selected[0]="chpok1"+"0"*38
                return True
            with patch.object(wallet,"unlock") as unlock:
                with self.assertRaises(PermissionError):
                    cabinet.sign_reviewed_reward(Path(folder)/"wallet.pem",service_path,
                        challenge,snapshot=lambda:selected[0],confirm=confirm,
                        prompt_password=lambda:"synthetic password")
                unlock.assert_not_called()

    def test_reward_review_signs_with_actual_separate_local_keys(self):
        from blackchpok_light import cabinet,reward_binding as rb,wallet
        with tempfile.TemporaryDirectory() as folder:
            profile=Path(folder)/"node"
            service_path=service.profile_key(profile)
            identity=transport.load_key(service_path)
            wallet_path=Path(folder)/"wallet.pem"
            password="synthetic wallet password"
            address=wallet.create(wallet_path,password)
            challenge=rb.challenge(rb.public_hex(identity),address,minute=1)
            args=dict(snapshot=lambda:address,confirm=lambda _:True,
                      prompt_password=lambda:password)
            proof=cabinet.sign_reviewed_reward(wallet_path,service_path,challenge,**args)
            self.assertTrue(rb.verify_binding(proof,expected_challenge=challenge,finalized_minute=1))
            args["confirm"]=lambda _:False
            self.assertIsNone(cabinet.sign_reviewed_reward(wallet_path,service_path,challenge,**args))

    def test_witness_observes_real_signed_loopback_transcript(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from blackchpok_light import minute_review as mr,reward_binding as rb
        node=Ed25519PrivateKey.generate()
        witness=Ed25519PrivateKey.generate()
        other=Ed25519PrivateKey.generate()
        roster=frozenset((rb.public_hex(witness),rb.public_hex(other)))
        with transport.make_server("127.0.0.1",0,node) as server:
            server.timeout=3
            worker=threading.Thread(target=server.handle_request,daemon=True)
            worker.start()
            try:
                receipt=mr.observe("127.0.0.1",server.server_address[1],rb.public_hex(node),
                                   scope="a"*64,minute=11,witness_key=witness)
                self.assertTrue(mr.verify_observation(receipt,scope="a"*64,minute=11,witnesses=roster))
                self.assertFalse(mr.verify_observation(receipt,scope="a"*64,minute=12,witnesses=roster))
                self.assertFalse(mr.verify_observation(dict(receipt,response="0"*200),
                                 scope="a"*64,minute=11,witnesses=roster))
            finally:
                worker.join(4)
            self.assertFalse(worker.is_alive())

    def test_missing_profile_key_is_not_replaced_on_start(self):
        with tempfile.TemporaryDirectory() as folder:
            profile=Path(folder)/"profile"
            profile.mkdir(mode=0o700)
            self.assertEqual(main(["start","--data-dir",str(profile)]),2)
            self.assertFalse((profile/"service.key").exists())


if __name__=="__main__":
    unittest.main()
