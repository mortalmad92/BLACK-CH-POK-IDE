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

    def test_missing_profile_key_is_not_replaced_on_start(self):
        with tempfile.TemporaryDirectory() as folder:
            profile=Path(folder)/"profile"
            profile.mkdir(mode=0o700)
            self.assertEqual(main(["start","--data-dir",str(profile)]),2)
            self.assertFalse((profile/"service.key").exists())


if __name__=="__main__":
    unittest.main()
