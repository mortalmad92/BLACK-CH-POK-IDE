import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from blackchpok_light import mesh_directory as md, service, transport
from blackchpok_light.recovery import purge_legacy_contact_cache

class RecoveryTests(unittest.TestCase):
    def test_purge_old_ip_snapshots_preserves_identity(self):
        with tempfile.TemporaryDirectory() as path:
            profile=Path(path)/"profile"
            key=service.profile_key(profile)
            original=key.read_bytes()
            legacy=profile/("contacts-"+"a"*64+"-1.json")
            legacy.write_bytes(b'{"host":"192.168.1.100"}')
            legacy.chmod(0o600)
            self.assertEqual(purge_legacy_contact_cache(profile),1)
            self.assertFalse(legacy.exists())
            self.assertEqual(key.read_bytes(),original)
            self.assertEqual(purge_legacy_contact_cache(profile),0)

    def test_service_does_not_persist_signed_contact(self):
        with tempfile.TemporaryDirectory() as path:
            profile=Path(path)/"profile"
            original=transport.make_server
            stop=threading.Event()
            def make(host,port,key,*,directory):
                directory.publish(md.sign_contact(Ed25519PrivateKey.generate(),
                    scope="a"*64,host="127.0.0.1",port=39931,roles=["directory"],
                    now=int(directory.clock())))
                return original(host,port,key,directory=directory)
            def emit(report):
                self.assertEqual(report["peer_endpoint_storage"],"RAM_ONLY")
                stop.set()
            with patch.object(transport,"make_server",side_effect=make):
                self.assertEqual(service.run_service(host="127.0.0.1",port=0,data_dir=profile,
                    mesh_scope="a"*64,emit=emit,stop_event=stop),0)
            self.assertEqual({p.name for p in profile.iterdir()},{"service.key"})

    def test_wallet_setup_no_replacement_or_noninteractive_password(self):
        from blackchpok_light.__main__ import main
        from blackchpok_light import wallet
        with tempfile.TemporaryDirectory() as path:
            profile=Path(path)/"node"
            with patch.object(service,"default_profile",return_value=profile):
                with patch("sys.stdin.isatty",return_value=False):
                    self.assertEqual(main(["wallet-setup"]),2)
                self.assertFalse(service.default_wallet_path().parent.exists())
                with patch("sys.stdin.isatty",return_value=True), patch("getpass.getpass",
                         side_effect=["test-password-12345","test-password-12345"]):
                    self.assertEqual(main(["wallet-setup"]),0)
                key=service.default_wallet_path()
                original=key.read_bytes()
                wallet.unlock(key,"test-password-12345")
                with patch("sys.stdin.isatty",return_value=True), patch("getpass.getpass") as prompt:
                    self.assertEqual(main(["wallet-setup"]),2)
                    prompt.assert_not_called()
                self.assertEqual(key.read_bytes(),original)

    def test_stoppable_service_preserves_identity(self):
        with tempfile.TemporaryDirectory() as path:
            profile = Path(path)/"profile"
            identities = []
            for _ in range(2):
                event = threading.Event()
                def emit(report):
                    identities.append(report["service_public"])
                    event.set()
                self.assertEqual(service.run_service(host="127.0.0.1",port=0,
                                 data_dir=profile,emit=emit,stop_event=event),0)
            self.assertEqual(identities[0], identities[1])

    def test_real_process_kill_and_restart_preserves_key(self):
        import json
        import os
        import queue
        import socket
        import subprocess
        import sys
        launcher = Path(__file__).resolve().parents[1]/"launch_light_node.py"
        with tempfile.TemporaryDirectory() as path:
            profile = Path(path)/"profile"
            identities = []
            executable = os.environ.get("CHPOK_LIGHT_TEST_EXE")
            command = [executable] if executable else [sys.executable,"-I",str(launcher)]
            for _ in range(2):
                with socket.socket() as candidate:
                    candidate.bind(("127.0.0.1",0))
                    port = candidate.getsockname()[1]
                proc = subprocess.Popen(command+["start","--data-dir",str(profile),
                                         "--host","127.0.0.1","--port",str(port)],
                                        stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,
                                        text=True)
                output = queue.Queue()
                reader = threading.Thread(target=lambda:output.put(proc.stdout.readline()),daemon=True)
                reader.start()
                try:
                    report = json.loads(output.get(timeout=15))
                    self.assertEqual(report["status"],"REACHABILITY_SERVICE_RUNNING")
                    identities.append(report["service_public"])
                    self.assertEqual(transport.probe("127.0.0.1",report["port"],identities[-1])
                                     ["status"],"REACHABILITY_VERIFIED")
                finally:
                    proc.kill()
                    proc.wait(timeout=10)
                    reader.join(5)
                    proc.stdout.close()
            self.assertEqual(identities[0],identities[1])

    def test_shared_config_does_not_accept_public_bind_or_extra_fields(self):
        import importlib.util
        import json
        launcher = Path(__file__).resolve().parents[1]/"launch_light_node.py"
        spec = importlib.util.spec_from_file_location("light_launcher",launcher)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        with tempfile.TemporaryDirectory() as path:
            root=Path(path)
            config=root/"node_config.json"
            config.write_text(json.dumps(dict(host="127.0.0.1",port=39931,mesh_scope="a"*64)))
            for mode in ("start","gui"):
                args=module.configured_args(root,[mode])
                self.assertEqual(args,[mode,"--host","127.0.0.1","--port","39931","--mesh-scope","a"*64])
            config.write_text(json.dumps(dict(host="0.0.0.0",port=39931,mesh_scope=None)))
            with self.assertRaises(ValueError):
                module.configured_args(root,["start"])

    def test_batch_routes_have_unique_labels(self):
        root=Path(__file__).resolve().parents[1]
        script=(root/"start_light_node.bat").read_text()
        labels=[line for line in script.splitlines() if line.startswith(":")]
        self.assertEqual(len(labels),len(set(labels)))
        self.assertIn('if /i "%MODE%"=="--gui" goto :gui',script)
        self.assertIn('if /i "%MODE%"=="--wallet" goto :wallet',script)
