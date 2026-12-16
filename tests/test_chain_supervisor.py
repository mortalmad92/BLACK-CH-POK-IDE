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


    def test_authenticated_finance_is_read_only_and_rejects_forged_values(self):
        from blackchpok_ide import chain_control as cc
        from blackchpok_ide.chain_client import HEALTH_PROTOCOL,validate_health
        key=b"k"*32
        financial=dict(wallet="chpok1"+"a"*38,height=2,tip="b"*64,
            local_balance_atomic=123456789,finality_verified=False,
            available_atomic=None,reserved_atomic=None,spent_ai_atomic=None,
            earned_ai_atomic=None,refunded_atomic=None,pending_atomic=None)
        health=dict(protocol=HEALTH_PROTOCOL,mode="LOCAL_RELAY",activation_authorized=False,
                    audit=dict(status="PASS",code="OK",block_count=2,first_block=None),
                    financial=financial)
        request=cc.make_request(key)
        response=cc.ControlSession(key).respond(request,lambda:health)
        verified=cc.verify_response(key,request,response)
        self.assertEqual(verified["financial"],financial)
        self.assertFalse(verified["wallet_operations_authorized"])
        self.assertNotIn("financial",validate_health(health))
        title,detail=cc.financial_view_text(dict(verified,owned=True))
        self.assertIn("1.23456789 CHPOK",detail)
        self.assertIn("Reserved / Зарезервовано: —",detail)
        for changes in (dict(authenticated=False),dict(owned=False),dict(mode="HISTORICAL_REVIEW_ONLY")):
            self.assertNotIn("1.23456789",cc.financial_view_text(dict(verified,owned=True)|changes)[1])
        for changes in (dict(available_atomic=0),dict(finality_verified=True),
                        dict(local_balance_atomic=True),dict(height=3)):
            bad=dict(health,financial=dict(financial,**changes))
            with self.assertRaises((ValueError,PermissionError)):
                cc.ControlSession(key).respond(cc.make_request(key),lambda:bad)
        response["body"]["financial"]["local_balance_atomic"]=0
        with self.assertRaises(PermissionError):
            cc.verify_response(key,request,response)

    def test_finance_snapshot_expires_and_does_not_survive_process_exit(self):
        supervisor=cs.ChainSupervisor()
        child=Mock()
        child.poll.return_value=None
        supervisor._child=child
        with patch.object(cs.time,"monotonic",return_value=100):
            supervisor._set(dict(status="RUNNING",owned=True,authenticated=True,
                                 financial={"local_balance_atomic":1}))
            view=supervisor.snapshot()
            view["financial"]["local_balance_atomic"]=999
            self.assertEqual(supervisor.snapshot()["financial"]["local_balance_atomic"],1)
        with patch.object(cs.time,"monotonic",return_value=121):
            self.assertNotIn("financial",supervisor.snapshot())
        with patch.object(cs.time,"monotonic",return_value=105):
            child.poll.return_value=2
            self.assertNotIn("financial",supervisor.snapshot())
            child.poll.return_value=None
            supervisor._stop.set()
            self.assertNotIn("financial",supervisor.snapshot())


    def test_relay_finance_is_personal_and_absent_from_public_health(self):
        from blackchpok_ide.swarm_p2p import SwarmP2PEngine
        from types import SimpleNamespace
        import threading
        wallet="chpok1"+"a"*38
        block=SimpleNamespace(block_hash="b"*64)
        chain=SimpleNamespace(_lock=threading.Lock(),blocks=[block],address=wallet,
                              balance=Mock(return_value=1.25))
        engine=SimpleNamespace(node=SimpleNamespace(chain=chain))
        audit=dict(status="PASS",code="OK",block_count=1,first_block=None)
        with patch("blackchpok_ide.ledger_audit.audit_blocks",return_value=audit):
            public=SwarmP2PEngine._relay_health(engine)
            self.assertNotIn("financial",public)
            chain.balance.assert_not_called()
            private=SwarmP2PEngine._relay_health(engine,include_financial=True)
            chain.balance.assert_called_once_with(wallet)
            self.assertEqual(private["financial"]["local_balance_atomic"],125000000)
            chain._ledger_recovery_required=True
            self.assertNotIn("financial",SwarmP2PEngine._relay_health(engine,include_financial=True))
