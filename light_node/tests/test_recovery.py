import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from blackchpok_light import mesh_directory as md, service, transport
from blackchpok_light.recovery import ContactRecovery

class RecoveryTests(unittest.TestCase):
    def test_idle_and_unchanged_do_not_write_and_corrupt_newest_recovers(self):
        with tempfile.TemporaryDirectory() as path:
            scope = "a"*64
            clock = [0]
            directory = md.Directory(scope, clock=lambda:100)
            cache = ContactRecovery(directory, path, clock=lambda:clock[0])
            self.assertFalse(cache.save(final=True))
            for tick in range(10):
                self.assertFalse(cache.save())
            first = md.sign_contact(Ed25519PrivateKey.generate(), scope=scope,
                                    host="127.0.0.1", port=39931, roles=["directory"], now=100)
            directory.publish(first)
            self.assertFalse(cache.save())
            clock[0] = 120
            self.assertTrue(cache.save())
            clock[0] = 240
            self.assertFalse(cache.save())
            second = md.sign_contact(Ed25519PrivateKey.generate(), scope=scope,
                                     host="127.0.0.1", port=39932, roles=["directory"], now=100)
            directory.publish(second)
            self.assertTrue(cache.save(final=True))
            self.assertEqual(cache.writes, 2)
            cache._path(0).write_bytes(b"interrupted")
            reopened = ContactRecovery(md.Directory(scope, clock=lambda:101), path)
            self.assertEqual(reopened.restore(), 1)
            self.assertEqual(reopened.rejected, 1)
            self.assertEqual(reopened.directory.nearest(first["public"]), [first])
            expired = ContactRecovery(md.Directory(scope, clock=lambda:500), path)
            self.assertEqual(expired.restore(), 0)

    def test_failed_replace_preserves_previous_slot(self):
        with tempfile.TemporaryDirectory() as path:
            scope = "b"*64
            directory = md.Directory(scope, clock=lambda:100)
            cache = ContactRecovery(directory, path)
            for port in (39931,39932):
                directory.publish(md.sign_contact(Ed25519PrivateKey.generate(), scope=scope,
                                  host="127.0.0.1",port=port,roles=["directory"],now=100))
                if port == 39931:
                    self.assertTrue(cache.save(final=True))
                else:
                    with patch("blackchpok_light.recovery._replace",side_effect=OSError("disk")):
                        with self.assertRaises(OSError):
                            cache.save(final=True)
            self.assertEqual(ContactRecovery(md.Directory(scope,clock=lambda:101),path).restore(),1)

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
