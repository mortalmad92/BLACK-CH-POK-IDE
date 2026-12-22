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

    def test_status_projection_distinguishes_local_review_and_offline(self):
        for health, expected in (
                (dict(status="STARTING"), "listening"),
                (dict(status="RUNNING", authenticated=False), "listening"),
                (dict(status="RUNNING", authenticated=True, mode="HISTORICAL_REVIEW_ONLY"), "listening"),
                (dict(status="RUNNING", authenticated=True, mode="LOCAL_RELAY",
                      audit=dict(status="PASS", block_count=2)), "connected"),
                (dict(status="HEALTH_STALE"), "offline")):
            self.assertEqual(cs.status_presentation(health)[0], expected)

    def test_startup_diagnostics_only_retain_redacted_code(self):
        import io
        supervisor = cs.ChainSupervisor()
        child = Mock()
        child.stdout = io.BytesIO(b'private text\n{"status":"START_BLOCKED","code":"VAULT_REFUSED","secret":"hidden"}\n')
        supervisor._child = child
        supervisor._read_startup_codes(child)
        self.assertEqual(supervisor.snapshot()["startup_code"], "VAULT_REFUSED")
        self.assertNotIn("hidden", repr(supervisor.snapshot()))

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



    def test_chain_owner_dispatches_read_only_windows_without_second_ledger(self):
        import queue
        from types import SimpleNamespace
        from blackchpok_ide import chain_server
        requests = queue.Queue()
        requests.put_nowait("wallet")
        requests.put_nowait("chat")
        root = Mock()
        root._wallet_cabinet_win = None
        root._global_chain_chat_win = None
        node = SimpleNamespace(chain=SimpleNamespace(_ledger_recovery_required=False))
        engine = Mock()
        engine.is_running.return_value = True
        stop = Mock()
        stop.wait.side_effect = [False, False, True]
        with patch("tkinter.Tk", return_value=root), \
             patch("blackchpok_ide.wallet_dialog.WalletCabinetDialog") as wallet, \
             patch("blackchpok_ide.wallet_dialog.GlobalOnChainChatDialog") as chat:
            import tkinter as tk
            from blackchpok_ide import wallet_dialog
            self.assertIsNone(chain_server._serve_account_windows(engine, node, stop, requests,
                                                                 load_account_ui=lambda: (tk, wallet_dialog)))
        wallet.assert_called_once_with(root, node, read_only=True)
        chat.assert_called_once_with(root, node, read_only=True)
        root.destroy.assert_called_once()

    def test_standalone_account_window_requests_fail_closed_without_ui_adapter(self):
        import queue
        from types import SimpleNamespace
        from blackchpok_ide import chain_server
        requests = queue.Queue()
        requests.put_nowait("wallet")
        engine = Mock()
        engine.is_running.return_value = True
        stop = Mock()
        stop.wait.side_effect = [False, True]
        node = SimpleNamespace(chain=SimpleNamespace(_ledger_recovery_required=False))
        with patch("builtins.print") as output:
            self.assertIsNone(chain_server._serve_account_windows(engine, node, stop, requests))
        self.assertIn("LOCAL_WINDOW_UNAVAILABLE", output.call_args.args[0])
        self.assertTrue(requests.empty())

    def test_service_cabinet_login_never_bypasses_2fa_or_builds_mutation_controls(self):
        from types import SimpleNamespace
        from blackchpok_ide import wallet_dialog as wd
        chain = Mock()
        chain.address = "wallet"
        ui = Mock()
        ui.master = SimpleNamespace()
        ui.node = SimpleNamespace(chain=chain)
        ui._login_identity = chain.address
        ui._alive = True
        ui._service_read_only = True
        ui._cabinet_lock_disabled = True
        with patch.object(wd, "authorize_wallet_window", return_value=True) as authorize:
            wd.WalletCabinetDialog._finish_login(ui, True,
                {"connected": True, "wallet": "SYNCED", "owner": "ABSENT"})
        authorize.assert_called_once_with(ui, chain, "BlackChpok On-Chain 2FA",
                                         skip_cabinet_lock=False)
        ui._build_service_read_only.assert_called_once()
        ui._build.assert_not_called()
        self.assertTrue(ui._wallet_authorized)

    def test_account_window_request_is_authenticated_and_never_authorizes_wallet(self):
        from blackchpok_ide import chain_control as cc
        key = b"q" * 32
        callback = Mock(return_value=True)
        session = cc.ControlSession(key, account_ui=callback)
        for view in ("wallet", "chat"):
            request = cc.make_request(key, account_view=view)
            response = session.respond(request, Mock())
            verified = cc.verify_response(key, request, response)
            self.assertEqual(verified["status"], "ACCOUNT_UI_QUEUED")
            self.assertEqual(verified["view"], view)
            self.assertFalse(verified["wallet_operations_authorized"])
            callback.assert_called_with(view)
            with self.assertRaises(PermissionError):
                session.respond(request, Mock())
            with self.assertRaises(PermissionError):
                cc.ControlSession(key).respond(request, Mock())
            response["body"]["wallet_operations_authorized"] = True
            with self.assertRaises(PermissionError):
                cc.verify_response(key, request, response)
        with self.assertRaises(ValueError):
            cc.make_request(key, account_view="owner")
        callback.return_value = False
        with self.assertRaises(PermissionError):
            session.respond(cc.make_request(key, account_view="wallet"), Mock())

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


    def test_member_quote_control_rejects_replay_and_unbound_amount(self):
        from blackchpok_ide import chain_control as cc
        key=b"k"*32
        req=dict(wallet="chpok1"+"a"*38,recipient="chpok1"+"b"*38,
                 amount_micro=1000000,tip="c"*64)
        quote=dict(req,fee_micro=70000,burn_micro=30000,total_micro=1100000,
                   local_balance_atomic=200000000,sufficient_local_balance=True,
                   finality_verified=False,spend_authorized=False)
        session=cc.ControlSession(key)
        request=cc.make_request(key,transfer=req)
        provider=Mock(return_value=quote)
        health=Mock()
        response=session.respond(request,health,transfer_provider=provider)
        health.assert_not_called()
        provider.assert_called_once_with(req)
        result=cc.verify_response(key,request,response)
        self.assertEqual(result["quote"],quote)
        self.assertFalse(result["wallet_operations_authorized"])
        with self.assertRaises(PermissionError):
            session.respond(request,health,transfer_provider=provider)
        with self.assertRaises(PermissionError):
            session.respond(cc.make_request(key,transfer=req),health)
        for changes in (dict(amount_micro=2),dict(spend_authorized=True),
                        dict(total_micro=1),dict(sufficient_local_balance=False)):
            with self.assertRaises(ValueError):
                cc.validate_transfer_quote(dict(quote,**changes),req)
        response["body"]["quote"]["amount_micro"]=2
        with self.assertRaises(PermissionError):
            cc.verify_response(key,request,response)

    def test_member_quote_uses_signer_fee_and_refuses_wrong_tip(self):
        import threading
        from types import SimpleNamespace
        from blackchpok_ide.swarm_mesh import BlackChpokChain
        req=dict(wallet="chpok1"+"a"*38,recipient="chpok1"+"b"*38,
                 amount_micro=1000000,tip="c"*64)
        chain=SimpleNamespace(_lock=threading.Lock(),blocks=[SimpleNamespace(block_hash=req["tip"])],
            _member_signing_address=Mock(return_value=req["wallet"]),params={},
            validate_ledger_security=Mock(return_value=(True,"OK")),
            balance=Mock(return_value=2.0),_save_chain=Mock(),transfer=Mock())
        chain._transfer_cost=lambda amount:BlackChpokChain._transfer_cost(chain,amount)
        with patch("blackchpok_ide.ledger_audit.audit_blocks",return_value={"status":"PASS"}) as audit:
            result=BlackChpokChain.member_transfer_quote(chain,req)
            self.assertEqual(result["total_micro"],1100000)
            self.assertTrue(result["sufficient_local_balance"])
            chain._save_chain.assert_not_called()
            chain.transfer.assert_not_called()
            for changes in (dict(tip="d"*64),dict(wallet="chpok1"+"d"*38)):
                with self.assertRaises(PermissionError):
                    BlackChpokChain.member_transfer_quote(chain,dict(req,**changes))
            chain.validate_ledger_security.return_value=(False,"invalid")
            with self.assertRaises(PermissionError):
                BlackChpokChain.member_transfer_quote(chain,req)
            chain.validate_ledger_security.return_value=(True,"OK")
            audit.return_value={"status":"BLOCKED"}
            with self.assertRaises(PermissionError):
                BlackChpokChain.member_transfer_quote(chain,req)


    def test_member_receipt_control_is_read_only_and_nonce_bound(self):
        from blackchpok_ide import chain_control as cc
        key=b"k"*32
        quote=dict(wallet="chpok1"+"a"*38,recipient="chpok1"+"b"*38,
            amount_micro=1000000,tip="c"*64,fee_micro=70000,burn_micro=30000,
            total_micro=1100000,local_balance_atomic=200000000,
            sufficient_local_balance=True,finality_verified=False,spend_authorized=False)
        receipt=dict(status="MATCHING_LOCAL_TRANSFER",transaction_hash="d"*64,
            tip=quote["tip"],finality_verified=False,spend_authorized=False)
        request=cc.make_request(key,receipt_quote=quote)
        provider=Mock(return_value=receipt)
        health=Mock()
        session=cc.ControlSession(key)
        response=session.respond(request,health,receipt_provider=provider)
        provider.assert_called_once_with(quote)
        health.assert_not_called()
        result=cc.verify_response(key,request,response)
        self.assertEqual(result["receipt"],receipt)
        self.assertFalse(result["wallet_operations_authorized"])
        with self.assertRaises(PermissionError):
            session.respond(request,health,receipt_provider=provider)
        with self.assertRaises(PermissionError):
            session.respond(cc.make_request(key,receipt_quote=quote),health)
        for changes in (dict(transaction_hash=None),dict(tip="e"*64),
                        dict(finality_verified=True),dict(status="NOT_RECORDED_AT_TIP")):
            with self.assertRaises(ValueError):
                cc.validate_transfer_receipt(dict(receipt,**changes),quote)
        response["body"]["receipt"]["transaction_hash"]="f"*64
        with self.assertRaises(PermissionError):
            cc.verify_response(key,request,response)


    def test_sealed_fixture_confirmation_refuses_tampering_expiry_and_live_session(self):
        from blackchpok_ide import chain_control as cc
        from blackchpok_ide.swarm_mesh import BlackChpokChain
        from types import SimpleNamespace
        import copy
        key=b"r"*32
        quote=dict(wallet="chpok1"+"a"*38,recipient="chpok1"+"b"*38,
            amount_micro=1000000,tip="c"*64,fee_micro=70000,burn_micro=30000,
            total_micro=1100000,local_balance_atomic=200000000,
            sufficient_local_balance=True,finality_verified=False,spend_authorized=False)
        chain=BlackChpokChain.__new__(BlackChpokChain)
        chain._isolated=False
        with self.assertRaises(PermissionError):
            cc.ControlSession(key,isolated_review_chain=chain)
        chain._isolated=True
        chain.member_transfer_quote=Mock(return_value=quote)
        chain.execute_member_transfer_review=Mock(return_value=SimpleNamespace(block_hash="d"*64))
        prepare=cc.make_review_prepare(key,quote)
        with self.assertRaises(PermissionError):
            cc.ControlSession(key).respond(prepare,Mock())
        session=cc.ControlSession(key,isolated_review_chain=chain)
        def new_challenge():
            request=cc.make_review_prepare(key,quote)
            return cc.verify_response(key,request,session.respond(request,Mock()))["challenge"]
        def confirm(challenge):
            return cc.make_review_confirmation(key,challenge,quote,totp_code="012345",consent=True)
        challenge=new_challenge()
        with self.assertRaises(PermissionError):
            cc.make_review_confirmation(key,challenge,quote,totp_code="012345")
        with self.assertRaises(ValueError):
            cc.make_review_confirmation(key,challenge,dict(quote,recipient="chpok1"+"e"*38),
                                        totp_code="012345",consent=True)
        request=confirm(challenge)
        self.assertNotIn("totp_code",request["body"])
        self.assertEqual(cc._open_review_confirmation(key,request["body"]),"012345")
        forged=copy.deepcopy(request)
        # Even an authenticated outer envelope must not allow changing AAD.
        forged["body"]["nonce"]="e"*64
        forged["mac"]=cc._mac(key,"REQUEST",forged["body"])
        with self.assertRaises(PermissionError):
            session.respond(forged,Mock())
        with self.assertRaises(PermissionError):
            session.respond(request,Mock())
        chain.execute_member_transfer_review.assert_not_called()
        expired=new_challenge()
        session._review_challenges[expired["challenge"]]=(0,quote)
        with self.assertRaises(PermissionError):
            session.respond(confirm(expired),Mock())
        chain.execute_member_transfer_review.assert_not_called()
        valid=new_challenge()
        result_request=confirm(valid)
        result=session.respond(result_request,Mock())
        self.assertEqual(cc.verify_response(key,result_request,result)["fixture_receipt"]["transaction_hash"],"d"*64)
        chain.execute_member_transfer_review.assert_called_once_with(quote,totp_code="012345",consent=True)
        with self.assertRaises(PermissionError):
            session.respond(confirm(valid),Mock())
        with self.assertRaises(PermissionError):
            cc.ControlSession(key,isolated_review_chain=chain).respond(confirm(valid),Mock())
        chain._isolated=False
        with self.assertRaises(PermissionError):
            session.respond(cc.make_review_prepare(key,quote),Mock())

    def test_sealed_fixture_confirmation_failed_signer_cannot_reuse_challenge(self):
        from blackchpok_ide import chain_control as cc
        from blackchpok_ide.swarm_mesh import BlackChpokChain
        key=b"s"*32
        quote=dict(wallet="chpok1"+"a"*38,recipient="chpok1"+"b"*38,
            amount_micro=1000000,tip="c"*64,fee_micro=0,burn_micro=0,
            total_micro=1000000,local_balance_atomic=100000000,
            sufficient_local_balance=True,finality_verified=False,spend_authorized=False)
        chain=BlackChpokChain.__new__(BlackChpokChain)
        chain._isolated=True
        chain.member_transfer_quote=Mock(return_value=quote)
        chain.execute_member_transfer_review=Mock(side_effect=PermissionError("Fixture code refused"))
        session=cc.ControlSession(key,isolated_review_chain=chain)
        prepare=cc.make_review_prepare(key,quote)
        challenge=cc.verify_response(key,prepare,session.respond(prepare,Mock()))["challenge"]
        for _ in range(2):
            request=cc.make_review_confirmation(key,challenge,quote,totp_code="123456",consent=True)
            with self.assertRaises(PermissionError):
                session.respond(request,Mock())
        self.assertEqual(chain.execute_member_transfer_review.call_count,1)


    def test_interrupted_fixture_journal_never_reclaims_after_restart(self):
        from blackchpok_ide import chain_control as cc
        from blackchpok_ide.operation_journal import OperationJournal
        from blackchpok_ide.swarm_mesh import BlackChpokChain
        from tempfile import TemporaryDirectory
        from pathlib import Path
        from types import SimpleNamespace
        quote=dict(wallet="chpok1"+"a"*38,recipient="chpok1"+"b"*38,
            amount_micro=1000000,tip="c"*64,fee_micro=0,burn_micro=0,
            total_micro=1000000,local_balance_atomic=100000000,
            sufficient_local_balance=True,finality_verified=False,spend_authorized=False)
        chain=BlackChpokChain.__new__(BlackChpokChain)
        chain._isolated=True
        chain.address=quote["wallet"]
        genesis="f"*64
        chain.blocks=[SimpleNamespace(block_hash=genesis)]
        chain.member_transfer_quote=Mock(return_value=quote)
        chain.member_transfer_receipt=Mock(return_value=dict(status="NOT_RECORDED_AT_TIP",
            transaction_hash=None,tip=quote["tip"],finality_verified=False,spend_authorized=False))
        chain.execute_member_transfer_review=Mock()
        with TemporaryDirectory() as folder:
            path=Path(folder)/"operations.sqlite"
            scope=cc.review_journal_scope(genesis,chain.address)
            journal=OperationJournal(path,scope,create=True)
            op=cc.review_operation_id(genesis,quote)
            self.assertNotEqual(op,cc.review_operation_id("e"*64,quote))
            self.assertNotEqual(op,cc.review_operation_id(genesis,dict(quote,recipient="chpok1"+"d"*38)))
            claim=journal.begin(op[:32],op[32:])
            self.assertTrue(claim.acquired)
            reopened=OperationJournal(path,scope)
            result=cc.review_operation_state(chain,reopened,quote)
            self.assertEqual(result["journal_state"],"pending")
            self.assertFalse(result["retry_authorized"])
            session=cc.ControlSession(b"j"*32,isolated_review_chain=chain,review_journal=reopened)
            with self.assertRaises(PermissionError):
                session.respond(cc.make_review_prepare(b"j"*32,quote),Mock())
            chain.execute_member_transfer_review.assert_not_called()
            self.assertTrue(journal.finish(op[:32],claim.token))
            self.assertEqual(cc.review_operation_state(chain,reopened,quote)["journal_state"],"uncertain")
