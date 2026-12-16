"""Process ownership and startup tests, no wallet or actual network writes."""
import unittest
from unittest.mock import patch,Mock
from blackchpok_ide import chain_supervisor as cs

class SupervisorTests(unittest.TestCase):
    def test_source_and_frozen_entrypoints(self):
        with patch.object(cs.sys,"frozen",False,create=True):
            args=cs.command("serve",39930)
            self.assertEqual(args[1],"-I")
            self.assertTrue(args[2].endswith("main.py"))
        with patch.object(cs.sys,"frozen",True,create=True):
            self.assertEqual(cs.command("review",39930)[1:3],["--chain-service","review"])
        with self.assertRaises(ValueError):
            cs.command("arbitrary",39930)

    def test_shutdown_only_owned_child_and_never_force_kill(self):
        supervisor=cs.ChainSupervisor()
        child=Mock()
        child.wait.side_effect=cs.subprocess.TimeoutExpired("chain",8)
        supervisor._child=child
        supervisor._shutdown_owned()
        child.stdin.close.assert_called_once()
        child.kill.assert_not_called()
        child.terminate.assert_not_called()
        self.assertEqual(supervisor.snapshot()["status"],"DRAINING")

    def test_actual_source_child_stops_on_parent_eof(self):
        import os
        import socket
        import subprocess
        import sys
        import tempfile
        import time
        from pathlib import Path
        from blackchpok_ide.chain_client import read_chain_health
        with tempfile.TemporaryDirectory() as folder:
            with socket.socket() as reserve:
                reserve.bind(("127.0.0.1",0))
                port=reserve.getsockname()[1]
            entry=Path(__file__).resolve().parents[1]/"main.py"
            env=dict(os.environ,HOME=folder,USERPROFILE=folder,LOCALAPPDATA=folder,
                     BLACKCHPOK_HOME=folder,BLACKCHPOK_NO_SAVE="1")
            # Read-only child fixture: no existing user wallet, keys or
            # native credential store. Production launch stays authenticated.
            with subprocess.Popen([sys.executable,"-I",str(entry),"--chain-service","review",
                                  "--port",str(port)],env=env,stdin=subprocess.PIPE,
                                  stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL) as child:
                try:
                    deadline=time.monotonic()+15
                    while time.monotonic()<deadline and child.poll() is None:
                        health=read_chain_health(port,timeout=0.25)
                        if health.get("status")=="RUNNING":
                            break
                        time.sleep(0.1)
                    else:
                        self.fail("Independent read-only child did not become ready")
                    self.assertEqual(health["mode"],"HISTORICAL_REVIEW_ONLY")
                    child.stdin.close()
                    self.assertEqual(child.wait(timeout=8),0)
                finally:
                    if child.poll() is None:
                        child.kill()
                        child.wait(timeout=5)

    def test_existing_listener_does_not_spawn(self):
        supervisor=cs.ChainSupervisor()
        health=dict(status="RUNNING",authenticated=False)
        def stop_after(_):
            supervisor._stop.set()
            return True
        with patch.object(cs,"read_chain_health",return_value=health), \
             patch("blackchpok_ide.chain_control.secure_status",return_value=health), \
             patch.object(supervisor,"_spawn") as spawn, \
             patch.object(supervisor._stop,"wait",side_effect=stop_after):
            supervisor._run()
        spawn.assert_not_called()
        self.assertFalse(supervisor.snapshot()["owned"])
