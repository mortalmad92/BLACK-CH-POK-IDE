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
