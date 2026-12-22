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
    def test_synthetic_transfer_cli_requires_confirmation_and_never_overwrites(self):
        from blackchpok_light import wallet, reward_binding as rb, transfer_review as tr
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        with tempfile.TemporaryDirectory() as folder:
            key=Path(folder)/"wallet.pem"
            output=Path(folder)/"synthetic.json"
            password="synthetic wallet password"
            sender=wallet.create(key,password)
            recipient=rb.address(rb.public_hex(Ed25519PrivateKey.generate()))
            args=["transfer-review-sign","--scope","a"*64,"--sender",sender,"--recipient",recipient,
                  "--amount","0.1","--fee","0.001","--nonce","0","--issued","1","--expires","9",
                  "--wallet-key",str(key),"--output",str(output)]
            with patch("sys.stdin.isatty",return_value=False),patch("getpass.getpass") as ask:
                self.assertEqual(main(args),2)
                ask.assert_not_called()
            with patch("sys.stdin.isatty",return_value=True),patch("builtins.input",return_value="NO"),patch("getpass.getpass") as ask:
                self.assertEqual(main(args),2)
                ask.assert_not_called()
            self.assertFalse(output.exists())
            with patch("sys.stdin.isatty",return_value=True),patch("builtins.input",return_value="REVIEW TRANSFER"),patch("getpass.getpass",return_value=password):
                self.assertEqual(main(args),0)
                before=output.read_bytes()
                self.assertEqual(tr.verify(rb.decode(before),scope="a"*64)[0]["amount"],100000)
                self.assertEqual(main(args),2)
                self.assertEqual(output.read_bytes(),before)

    def test_slow_client_does_not_block_independent_signed_probe(self):
        import socket
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        key=Ed25519PrivateKey.generate()
        with transport.make_server("127.0.0.1",0,key,max_workers=2) as server:
            port=server.server_address[1]
            worker=threading.Thread(target=server.serve_forever,kwargs={"poll_interval":0.05})
            worker.start()
            try:
                with socket.create_connection(("127.0.0.1",port),timeout=2) as slow:
                    slow.sendall(transport.REQUEST)
                    result=transport.probe("127.0.0.1",port,transport.public_hex(key))
                    self.assertEqual(result["status"],"REACHABILITY_VERIFIED")
            finally:
                server.shutdown()
                worker.join(5)
            self.assertFalse(worker.is_alive())

    def test_service_worker_limit_is_bounded(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        key=Ed25519PrivateKey.generate()
        for invalid in (0,True,transport.MAX_SERVICE_WORKERS+1):
            with self.assertRaises(ValueError):
                transport.make_server("127.0.0.1",0,key,max_workers=invalid)

    def test_public_checkpoint_failover_between_actual_pinned_servers(self):
        import hashlib
        from blackchpok_light import mesh_directory as md
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        scope="a"*64
        body=b"synthetic approved public chain bytes"
        digest=hashlib.sha256(body).hexdigest()
        wrong,correct=[Ed25519PrivateKey.generate() for _ in range(2)]
        directory=md.Directory(scope)
        directory.load_public_checkpoint(body,expected_sha256=digest)
        with transport.make_server("127.0.0.1",0,wrong) as first, \
             transport.make_server("127.0.0.1",0,correct,directory=directory) as second:
            workers=[threading.Thread(target=s.serve_forever,kwargs={"poll_interval":0.05}) for s in (first,second)]
            for worker in workers:
                worker.start()
            try:
                roster={"peers":[dict(public=transport.public_hex(k),host="127.0.0.1",port=s.server_address[1])
                                 for k,s in ((wrong,first),(correct,second))]}
                recovered,report=md.recover_checkpoint(roster,scope=scope,expected_sha256=digest)
                self.assertEqual(recovered,body)
                self.assertEqual(report["attempted"],2)
                self.assertEqual(report["failed"],1)
                self.assertFalse(report["finality_verified"])
                with self.assertRaises(PermissionError):
                    md.recover_checkpoint(roster,scope=scope,expected_sha256="b"*64)
                with self.assertRaises(PermissionError):
                    md.validate_recovery_roster({"peers":[roster["peers"][0]]*2})
            finally:
                for server in (first,second):
                    server.shutdown()
                for worker in workers:
                    worker.join(5)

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
                self.assertEqual(set(z.namelist()),{"light_node/"+p for p in (*pack.FILES,*pack.LEGAL_FILES)})
                for name,body in pack.license_payload(source):
                    self.assertEqual(z.read("light_node/"+name),body)
                self.assertIn(b"BCCL-1.0",z.read("light_node/LICENSE"))
                self.assertIsNone(z.testzip())
            with self.assertRaises(FileExistsError):
                pack.build(source,first)
            partial=Path(folder)/"partial"
            partial.mkdir()
            (partial/"LICENSE").write_text("incomplete",encoding="utf-8")
            with self.assertRaises(FileNotFoundError):
                pack.license_payload(partial)
            # Repack an extracted source archive without relying on the checkout.
            with zipfile.ZipFile(first) as z:
                z.extractall(folder)
            extracted=Path(folder)/"light_node"
            self.assertEqual(pack.build(extracted,Path(folder)/"third.zip"),pack.build(source,Path(folder)/"fourth.zip"))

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

    def test_private_directory_real_publish_and_find(self):
        from blackchpok_light import mesh_directory as md,reward_binding as rb
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        directory_key=Ed25519PrivateKey.generate()
        node=Ed25519PrivateKey.generate()
        scope="a"*64
        directory=md.Directory(scope,clock=lambda:100)
        contact=md.sign_contact(node,scope=scope,host="127.0.0.1",
            port=39931,roles=["directory"],now=100)
        with transport.make_server("127.0.0.1",0,directory_key,directory=directory) as server:
            worker=threading.Thread(target=server.serve_forever,daemon=True)
            worker.start()
            try:
                args=("127.0.0.1",server.server_address[1],rb.public_hex(directory_key))
                result=md.publish(*args,scope=scope,contact=contact,now=100)
                self.assertTrue(result["inserted"])
                self.assertFalse(md.publish(*args,scope=scope,contact=contact,now=100)["inserted"])
                self.assertEqual(md.find(*args,scope=scope,target=rb.public_hex(node),now=100),[contact])
            finally:
                server.shutdown()
                worker.join(4)
            self.assertFalse(worker.is_alive())

    def test_private_directory_scope_expiry_and_replacement(self):
        from blackchpok_light import mesh_directory as md,reward_binding as rb
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from cryptography.exceptions import InvalidSignature
        key=Ed25519PrivateKey.generate()
        scope="a"*64
        now=[100]
        directory=md.Directory(scope,clock=lambda:now[0])
        def sign(**kwargs):
            args=dict(scope=scope,host="127.0.0.1",port=39931,roles=["directory"],now=now[0])
            return md.sign_contact(key,**dict(args,**kwargs))
        record=sign(ttl=10)
        directory.publish(record)
        with self.assertRaises(InvalidSignature):
            directory.publish(dict(record,port=39932))
        with self.assertRaises(PermissionError):
            directory.publish(sign(port=39932))
        with self.assertRaises(ValueError):
            directory.publish(sign(scope="b"*64))
        now[0]=110
        self.assertEqual(directory.nearest(rb.public_hex(key)),[])
        with self.assertRaises(ValueError):
            directory.publish(record)

    def test_private_directory_xor_order_and_capacity(self):
        from blackchpok_light import mesh_directory as md,reward_binding as rb
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        directory=md.Directory("a"*64,clock=lambda:100)
        keys=[Ed25519PrivateKey.generate() for _ in range(3)]
        records=[md.sign_contact(key,scope=directory.scope,host="127.0.0.1",
                  port=39931,roles=["directory"],now=100) for key in keys]
        with patch.object(md,"MAX_RECORDS",2):
            directory.publish(records[0])
            directory.publish(records[1])
            with self.assertRaises(PermissionError):
                directory.publish(records[2])
        self.assertEqual(directory.nearest(records[1]["public"])[0],records[1])
        with self.assertRaises(ValueError):
            md.sign_contact(keys[0],scope=directory.scope,host="8.8.8.8",
                port=39931,roles=["directory"],now=100)

    def test_public_checkpoint_cache_real_transfer_and_pinned_digest(self):
        import hashlib
        from blackchpok_light import mesh_directory as md,reward_binding as rb
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from cryptography.exceptions import InvalidSignature
        key=Ed25519PrivateKey.generate()
        scope="a"*64
        body=b"synthetic public checkpoint"
        digest=hashlib.sha256(body).hexdigest()
        directory=md.Directory(scope)
        directory.load_public_checkpoint(body,expected_sha256=digest)
        with transport.make_server("127.0.0.1",0,key,directory=directory) as server:
            worker=threading.Thread(target=server.serve_forever,daemon=True)
            worker.start()
            try:
                args=("127.0.0.1",server.server_address[1],rb.public_hex(key))
                self.assertEqual(md.fetch_checkpoint(*args,scope=scope,expected_sha256=digest),body)
                with self.assertRaises(OSError):
                    md.fetch_checkpoint(*args,scope="b"*64,expected_sha256=digest)
                with self.assertRaises(OSError):
                    md.fetch_checkpoint(*args,scope=scope,expected_sha256="0"*64)
                with self.assertRaises(InvalidSignature):
                    md.fetch_checkpoint(args[0],args[1],rb.public_hex(Ed25519PrivateKey.generate()),
                                        scope=scope,expected_sha256=digest)
            finally:
                server.shutdown()
                worker.join(4)
            self.assertFalse(worker.is_alive())

    def test_public_checkpoint_rejects_wrong_digest_or_oversize(self):
        import hashlib
        from blackchpok_light import mesh_directory as md
        directory=md.Directory("a"*64)
        for body,digest in ((b"fixture","0"*64),
                            (b"x"*(md.MAX_CHECKPOINT_BYTES+1),"0"*64)):
            with self.assertRaises(ValueError):
                directory.load_public_checkpoint(body,expected_sha256=digest)
        body=b"fixture"
        digest=hashlib.sha256(body).hexdigest()
        directory.load_public_checkpoint(body,expected_sha256=digest)
        self.assertEqual(directory.checkpoint(digest),body)

    def test_checkpoint_configuration_refuses_without_creating_profile(self):
        with tempfile.TemporaryDirectory() as folder:
            profile=Path(folder)/"node"
            with self.assertRaises(ValueError):
                service.run_service(host="127.0.0.1",port=39931,data_dir=profile,
                    public_checkpoint=Path(folder)/"fixture",emit=lambda _:None)
            self.assertFalse(profile.exists())

    def test_iterative_directory_follows_admitted_second_hop_only(self):
        import time
        from contextlib import ExitStack
        from blackchpok_light import mesh_directory as md,reward_binding as rb
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        keys=[Ed25519PrivateKey.generate() for _ in range(3)]
        scope="a"*64
        with ExitStack() as stack:
            directories=[md.Directory(scope) for _ in range(2)]
            servers=[stack.enter_context(transport.make_server("127.0.0.1",0,key,directory=directory))
                     for key,directory in zip(keys,directories)]
            roster=[dict(public=rb.public_hex(key),host="127.0.0.1",port=server.server_address[1])
                    for key,server in zip(keys,servers)]
            contact=md.sign_contact(keys[1],scope=scope,host="127.0.0.1",
                port=roster[1]["port"],roles=["directory"],now=int(time.time()))
            target=md.sign_contact(keys[2],scope=scope,host="127.0.0.1",
                port=39931,roles=["directory"],now=int(time.time()))
            directories[0].publish(contact)
            directories[1].publish(target)
            workers=[threading.Thread(target=server.serve_forever,daemon=True) for server in servers]
            for worker in workers:
                worker.start()
            try:
                result=md.iterative_find(scope=scope,target=target["public"],
                    seeds=[roster[0]["public"]],admitted=roster)
                self.assertEqual(result["attempted"],2)
                self.assertEqual(result["failed"],0)
                self.assertEqual(result["records"][0],target)
                self.assertFalse(result["reward_eligible"])
                restricted=md.iterative_find(scope=scope,target=target["public"],
                    seeds=[roster[0]["public"]],admitted=roster[:1])
                self.assertEqual(restricted["attempted"],1)
                self.assertEqual(restricted["records"],[contact])
            finally:
                for server in servers:
                    server.shutdown()
                for worker in workers:
                    worker.join(4)
                    self.assertFalse(worker.is_alive())

    def test_iterative_lookup_rejects_public_and_duplicate_endpoint_roster(self):
        from blackchpok_light import mesh_directory as md
        first=dict(public="a"*64,host="127.0.0.1",port=39931)
        args=dict(scope="b"*64,target="c"*64,seeds=[first["public"]])
        with patch.object(md,"find") as find:
            for roster in ([dict(first,host="8.8.8.8")],
                           [first,dict(first,public="d"*64)]):
                with self.assertRaises(ValueError):
                    md.iterative_find(**args,admitted=roster)
            find.assert_not_called()
            result=md.iterative_find(**args,admitted=[first],stop=lambda:True)
            self.assertEqual(result["attempted"],0)
            self.assertTrue(result["canceled"])
            find.assert_not_called()

    def test_iterative_lookup_passes_one_deadline_and_enforces_query_budget(self):
        import time
        from blackchpok_light import mesh_directory as md,reward_binding as rb
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        keys=[Ed25519PrivateKey.generate() for _ in range(2)]
        roster=[dict(public=rb.public_hex(key),host="127.0.0.1",port=39931+i)
                for i,key in enumerate(keys)]
        record=md.sign_contact(keys[1],scope="a"*64,host="127.0.0.1",
            port=39932,roles=["directory"],now=int(time.time()))
        with patch.object(md,"find",return_value=[record]) as find:
            result=md.iterative_find(scope="a"*64,target=record["public"],
                    seeds=[roster[0]["public"]],admitted=roster,query_limit=1)
            self.assertEqual(result["attempted"],1)
            self.assertTrue(result["budget_exhausted"])
            self.assertEqual(find.call_count,1)
            self.assertIn("deadline",find.call_args.kwargs)

    def test_public_delivery_receipt_real_tcp_and_independent_recipient_ack(self):
        import hashlib
        from blackchpok_light import mesh_directory as md,reward_binding as rb,service_review as sr
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        provider,recipient=[Ed25519PrivateKey.generate() for _ in range(2)]
        body=b"approved public fixture"
        digest=hashlib.sha256(body).hexdigest()
        scope="a"*64
        expected=sr.challenge(scope=scope,minute=10,provider=rb.public_hex(provider),
            recipient=rb.public_hex(recipient),expected_sha256=digest,size=len(body))
        directory=md.Directory(scope)
        directory.load_public_checkpoint(body,expected_sha256=digest)
        with transport.make_server("127.0.0.1",0,provider,directory=directory) as server:
            worker=threading.Thread(target=server.serve_forever,daemon=True)
            worker.start()
            try:
                received,proof=sr.receive("127.0.0.1",server.server_address[1],expected,recipient)
                self.assertEqual(received,body)
            finally:
                server.shutdown()
                worker.join(4)
            self.assertFalse(worker.is_alive())
        args=dict(expected_challenge=expected,public_bytes=body,review_minute=10,
                  approved_recipients=frozenset((rb.public_hex(recipient),)))
        self.assertTrue(sr.verify(proof,**args))
        for field in ("provider_signature","recipient_signature"):
            self.assertFalse(sr.verify(dict(proof,**{field:"0"*128}),**args))
        self.assertFalse(sr.verify(proof,**dict(args,review_minute=11)))
        self.assertFalse(sr.verify(proof,**dict(args,public_bytes=b"changed")))
        report=sr.review_batch([(expected,body,proof)],scope=scope,review_minute=10,
                               approved_recipients=args["approved_recipients"])
        self.assertEqual(report["bytes_by_provider"],{rb.public_hex(provider):len(body)})
        self.assertFalse(report["reward_eligible"])
        self.assertFalse(report["finality_verified"])
        with self.assertRaises(PermissionError):
            sr.review_batch([(expected,body,proof)]*2,scope=scope,review_minute=10,
                             approved_recipients=args["approved_recipients"])

    def test_delivery_review_rejects_self_receipt_and_unapproved_recipient(self):
        from blackchpok_light import service_review as sr,reward_binding as rb
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        key=Ed25519PrivateKey.generate()
        public=rb.public_hex(key)
        args=dict(scope="a"*64,minute=1,provider=public,recipient=public,
                  expected_sha256="b"*64,size=1)
        with self.assertRaises(ValueError):
            sr.challenge(**args)
        args["recipient"]=rb.public_hex(Ed25519PrivateKey.generate())
        expected=sr.challenge(**args)
        with patch.object(sr.md,"checkpoint_transcript") as fetch:
            with self.assertRaises(PermissionError):
                sr.receive("127.0.0.1",39931,expected,key)
            fetch.assert_not_called()

    def test_missing_profile_key_is_not_replaced_on_start(self):
        with tempfile.TemporaryDirectory() as folder:
            profile=Path(folder)/"profile"
            profile.mkdir(mode=0o700)
            self.assertEqual(main(["start","--data-dir",str(profile)]),2)
            self.assertFalse((profile/"service.key").exists())


if __name__=="__main__":
    unittest.main()
