"""Historical ledger audit tests: no production credentials or ledger."""
from dataclasses import asdict, replace
import contextlib
import io
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import time
import threading
import unittest
from unittest.mock import Mock, patch

from blackchpok_ide import ledger_audit as audit
from blackchpok_ide import ledger_migration as migration
from blackchpok_ide import swarm_mesh as mesh


class LedgerAuditTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name) / "chpok_ledger.json"
        self.verifier = mesh.BlackChpokChain.__new__(mesh.BlackChpokChain)
        self.private, self.public = mesh.generate_ed25519_keypair("synthetic audit fixture")
        self.address = mesh.address_from_pubkey(self.public)
        self.genesis = self.block(0, "0"*64, "GENESIS", mesh.OWNER_TREASURY_ADDRESS,
                                  "GENESIS", "fixture-genesis", amount=1_000_000.)

    def block(self, index, prev, sender, recipient, fingerprint, signature, amount=0.0):
        ts = time.time() - 10
        digest = self.verifier._compute_hash(index, ts, prev, sender, recipient,
                                            amount, 0., 0., fingerprint, 0, signature)
        return mesh.ChpokBlock(index, ts, prev, sender, recipient,
                               amount, 0., 0., fingerprint, 0, signature, digest)

    def binding(self, version=1):
        payload = ("2FA_COMMIT:" if version == 1 else "2FA_COMMIT_V2:") + "a"*64
        message = mesh._2fa_binding_signature_message(1, self.genesis.block_hash, self.address, payload)
        sig = f"ed25519:{self.public}:{mesh.sign_ed25519_message(self.private, message)}"
        return self.block(1, self.genesis.block_hash, self.address, "CHPOK_2FA_BIND", payload, sig)

    def write(self, blocks):
        self.path.write_text(json.dumps([asdict(b) for b in blocks]), encoding="utf-8")

    def test_ledger_durable_publication_and_uncertain_sync(self):
        from blackchpok_ide import ledger_disk
        self.write([self.genesis])
        old=self.path.read_bytes()
        raw=json.dumps([asdict(self.genesis),asdict(self.binding(2))]).encode("utf-8")
        with patch.object(ledger_disk.durable_io,"sync_directory",side_effect=OSError("synthetic flush failure")):
            with self.assertRaises(ledger_disk.PublicationUncertain):
                ledger_disk.publish(self.path,raw,ledger_disk.digest(old))
        self.assertEqual(self.path.read_bytes(),raw)
        with self.assertRaises(PermissionError):
            ledger_disk.publish(self.path,raw,ledger_disk.digest(old))

    def test_ledger_failed_rename_retains_original_bytes(self):
        from blackchpok_ide import ledger_disk
        self.write([self.genesis])
        old=self.path.read_bytes()
        raw=json.dumps([asdict(self.genesis),asdict(self.binding(2))]).encode("utf-8")
        with patch.object(ledger_disk.durable_io,"publish_staged",side_effect=OSError("synthetic rename failure")):
            with self.assertRaises(OSError):
                ledger_disk.publish(self.path,raw,ledger_disk.digest(old))
        self.assertEqual(self.path.read_bytes(),old)
        self.assertEqual(list(self.path.parent.iterdir()),[self.path])

    def test_bound_member_transfer_signs_once_and_reconciles_after_restart(self):
        from blackchpok_ide import ledger_disk
        import hashlib
        chain=self.verifier
        chain._isolated=True
        chain._lock=threading.Lock()
        chain.chain_path=self.path
        chain.address=self.address
        chain.public_key_hex=self.public
        chain.private_key_hex=self.private
        chain._secret="fixture secret"
        chain.totp_secret=mesh.generate_totp_secret()
        chain._read_wallet_data=Mock(return_value=dict(address=self.address,
            secret=chain._secret,totp_secret=chain.totp_secret))
        chain._check_lockout=Mock()
        chain._record_failed_attempt=Mock()
        chain._reset_failed_attempts=Mock()
        chain.is_2fa_confirmed=Mock(return_value=True)
        chain.params={}
        chain.replay_guard=Mock()
        chain.fork_consensus=Mock()
        chain.sync_params_from_chain=Mock()
        recipient="chpok1"+"e"*38
        msg=f"TX:1:{self.genesis.block_hash}:OWNER_MINT:{self.address}:2.0:0.0:0.0"
        signature=f"owner_ed25519:{self.public}:{mesh.sign_ed25519_message(self.private,msg)}"
        mint=self.block(1,self.genesis.block_hash,"OWNER_MINT",self.address,"fixture",signature,amount=2.0)
        payload="2FA_COMMIT_V2:"+hashlib.sha256(f"CHPOK_2FA_COMMIT:{chain.totp_secret}".encode()).hexdigest()
        msg=mesh._2fa_binding_signature_message(2,mint.block_hash,self.address,payload)
        signature=f"ed25519:{self.public}:{mesh.sign_ed25519_message(self.private,msg)}"
        binding=self.block(2,mint.block_hash,self.address,"CHPOK_2FA_BIND",payload,signature)
        chain.blocks=[self.genesis,mint,binding]
        self.write(chain.blocks)
        chain._ledger_disk_digest=ledger_disk.digest(self.path.read_bytes())
        request=dict(wallet=self.address,recipient=recipient,amount_micro=1000000,tip=binding.block_hash)
        with patch.object(mesh,"OWNER_PUBLIC_KEY_HEX",self.public):
            quote=chain.member_transfer_quote(request)
            self.assertEqual(chain.member_transfer_receipt(quote)["status"],"NOT_RECORDED_AT_TIP")
            before=self.path.read_bytes()
            code=mesh.compute_totp_code(chain.totp_secret)
            with self.assertRaises(PermissionError):
                chain.execute_member_transfer_review(quote,totp_code=code)
            chain._isolated=False
            with self.assertRaises(PermissionError):
                chain.execute_member_transfer_review(quote,totp_code=code,consent=True)
            chain._isolated=True
            with self.assertRaises(PermissionError):
                chain.transfer(recipient=recipient,amount=0.5,totp_code=code,expected_quote=quote)
            with self.assertRaises((PermissionError,ValueError)):
                chain.execute_member_transfer_review(quote,totp_code="",consent=True)
            self.assertEqual(self.path.read_bytes(),before)
            from blackchpok_ide import chain_control as cc
            from concurrent.futures import ThreadPoolExecutor
            key=b"f"*32
            from blackchpok_ide.operation_journal import OperationJournal
            journal_path=self.path.with_name("fixture-operations.sqlite")
            scope=cc.review_journal_scope(self.genesis.block_hash,self.address)
            journal=OperationJournal(journal_path,scope,create=True)
            operation=cc.review_operation_id(self.genesis.block_hash,quote)
            self.assertEqual(cc.review_operation_state(chain,journal,quote)["journal_state"],"absent")
            session=cc.ControlSession(key,isolated_review_chain=chain,review_journal=journal)
            prepare=cc.make_review_prepare(key,quote)
            challenge=cc.verify_response(key,prepare,session.respond(prepare,Mock()))["challenge"]
            requests=[cc.make_review_confirmation(key,challenge,quote,totp_code=code,consent=True)
                      for _ in range(2)]
            def submit(request):
                try:
                    return cc.verify_response(key,request,session.respond(request,Mock()))["fixture_receipt"]
                except PermissionError:
                    return None
            with ThreadPoolExecutor(max_workers=2) as pool:
                outcomes=list(pool.map(submit,requests))
            accepted=[item for item in outcomes if item is not None]
            self.assertEqual(len(accepted),1)
            block=chain.blocks[-1]
            self.assertEqual(accepted[0]["transaction_hash"],block.block_hash)
            self.assertTrue(accepted[0]["fixture_only"])
            self.assertEqual(chain.balance(self.address),0.9)
            self.assertEqual(chain.balance(recipient),1.0)
            committed=self.path.read_bytes()
            with self.assertRaises(PermissionError):
                chain.execute_member_transfer_review(quote,totp_code=code,consent=True)
            self.assertEqual(self.path.read_bytes(),committed)
            reopened=mesh.BlackChpokChain.__new__(mesh.BlackChpokChain)
            reopened._lock=threading.Lock()
            reopened._isolated=True
            reopened.chain_path=self.path
            reopened.address=self.address
            reopened.public_key_hex=self.public
            reopened.blocks=reopened._load_or_init_chain()
            receipt=reopened.member_transfer_receipt(quote)
            self.assertEqual(receipt["status"],"MATCHING_LOCAL_TRANSFER")
            self.assertEqual(receipt["transaction_hash"],block.block_hash)
            self.assertFalse(receipt["finality_verified"])
            reopened_journal=OperationJournal(journal_path,scope)
            recovered=cc.review_operation_state(reopened,reopened_journal,quote)
            self.assertEqual(recovered["operation_id"],operation)
            self.assertEqual(recovered["journal_state"],"confirmed")
            self.assertFalse(recovered["retry_authorized"])
            self.assertEqual(reopened_journal.summary().confirmed,1)
            other=dict(quote,recipient="chpok1"+"d"*38)
            self.assertEqual(reopened.member_transfer_receipt(other)["status"],"TIP_CONSUMED_BY_OTHER_APPEND")
            self.assertEqual(reopened.member_transfer_receipt(dict(quote,tip="0"*64))["status"],"PREDECESSOR_UNKNOWN")
            self.path.write_bytes(committed+b" ")
            with self.assertRaises(PermissionError):
                reopened.member_transfer_receipt(quote)

    def test_pending_transaction_corruption_and_capacity_refuse_overwrite(self):
        chain=self.verifier
        chain.chain_path=self.path
        chain._lock=threading.Lock()
        pending=chain._mempool_path()
        pending.write_bytes(b'{"partial":')
        with self.assertRaises(PermissionError):
            chain.enqueue_mempool_tx(self.address,1.0)
        self.assertEqual(pending.read_bytes(),b'{"partial":')
        pending.write_text(json.dumps([{"tx_id":str(i)} for i in range(200)]),encoding="utf-8")
        original=pending.read_bytes()
        with self.assertRaises(PermissionError):
            chain.enqueue_mempool_tx(self.address,1.0)
        self.assertEqual(pending.read_bytes(),original)

    def test_exact_ledger_signature_cache_never_reuses_mutated_input_or_failure(self):
        mesh._valid_ledger_signature.cache_clear()
        self.addCleanup(mesh._valid_ledger_signature.cache_clear)
        message="TX:synthetic immutable public ledger commitment"
        signature=mesh.sign_ed25519_message(self.private,message)
        self.assertTrue(mesh._verify_ledger_signature(self.public,message,signature))
        self.assertTrue(mesh._verify_ledger_signature(self.public,message,signature))
        info=mesh._valid_ledger_signature.cache_info()
        self.assertEqual(info.hits,1)
        self.assertEqual(info.currsize,1)
        self.assertEqual(info.maxsize,4096)
        for public,msg,sig in ((self.public,message+"!",signature),
                               (self.public,message,"0"*128),
                               ("0"*64,message,signature)):
            self.assertFalse(mesh._verify_ledger_signature(public,msg,sig))
        self.assertEqual(mesh._valid_ledger_signature.cache_info().currsize,1)

    def test_reward_window_matches_original_order_and_boundary(self):
        import math
        import random
        rng=random.Random(194)
        for times in (sorted(rng.uniform(0,1e6) for _ in range(500)),
                      [rng.uniform(0,1e6) for _ in range(500)],
                      [0.0,math.nextafter(86400.0,0.0),86400.0,
                       math.nextafter(86400.0,math.inf),172800.0,10.0]):
            rows=[]
            window=mesh._RewardWindow()
            for stamp in times:
                amount=rng.random()
                self.assertEqual(window.previous_sum(stamp),
                    sum(v for t,v in rows if 0.0<=stamp-t<=86400.0))
                rows.append((stamp,amount))
                window.append(stamp,amount)

    def test_reward_window_does_not_scan_unrelated_or_expired_history(self):
        window=mesh._RewardWindow()
        for i in range(20000):
            window.append(float(i)*86401.0,1.0)
        class Counted(list):
            reads=0
            def __getitem__(self,index):
                self.reads+=1
                return super().__getitem__(index)
        window.rows=Counted(window.rows)
        self.assertEqual(window.previous_sum(20000*86401.0),0)
        self.assertLess(window.rows.reads,32)

    def test_valid_history_uses_no_wallet_constructor_or_native_store(self):
        self.write([self.genesis, self.binding(2)])
        raw = self.path.read_bytes()
        with patch.object(mesh.BlackChpokChain, "__init__", side_effect=AssertionError("wallet access")), patch.object(
                mesh, "find_desktop_gdrive_vault", side_effect=AssertionError("vault access")):
            report = audit.audit_file(self.path)
        self.assertEqual(report["status"], "PASS")
        self.assertEqual(report["v2_2fa_bindings"], 1)
        self.assertEqual(self.path.read_bytes(), raw)
        self.assertEqual(list(self.path.parent.iterdir()), [self.path])

    def test_startup_diagnostics_audits_without_live_wallet_construction(self):
        from blackchpok_ide.self_diagnostics import run_startup_diagnostics
        self.write([self.genesis])
        original = self.path.read_bytes()
        log = self.path.parent / "diagnostic.log"
        with patch.object(mesh, "default_chain_dir", return_value=self.path.parent), \
             patch.object(mesh.BlackChpokChain, "__init__",
                          side_effect=AssertionError("wallet constructor")) as constructor, \
             patch.object(mesh, "find_desktop_gdrive_vault",
                          side_effect=AssertionError("vault access")) as vault:
            self.assertEqual(run_startup_diagnostics(log), [])
            self.assertIn("ledger audit: OK", log.read_text(encoding="utf-8"))
            self.assertEqual(self.path.read_bytes(), original)
            self.path.unlink()
            self.assertEqual(run_startup_diagnostics(log), [])
            self.assertIn("NOT_CHECKED_NO_LEDGER", log.read_text(encoding="utf-8"))
        constructor.assert_not_called()
        vault.assert_not_called()
        self.assertFalse(self.path.exists())
        self.assertEqual(list(self.path.parent.iterdir()), [log])

    def test_diagnostic_absent_chain_directory_is_not_created(self):
        from blackchpok_ide.self_diagnostics import run_startup_diagnostics
        from tempfile import TemporaryDirectory
        with TemporaryDirectory() as folder:
            home = Path(folder)
            log = home / "diagnostic.log"
            with patch.object(Path, "home", return_value=home):
                chain = mesh.default_chain_dir(create=False)
                self.assertFalse(chain.exists())
                self.assertEqual(run_startup_diagnostics(log), [])
                self.assertFalse(chain.exists())
            self.assertIn("NOT_CHECKED_NO_LEDGER", log.read_text(encoding="utf-8"))

    def test_legacy_binding_is_counted_without_claiming_signed_commitment(self):
        self.write([self.genesis, self.binding()])
        report = audit.audit_file(self.path)
        self.assertEqual(report["status"], "PASS")
        self.assertEqual(report["legacy_2fa_bindings"], 1)

    def test_old_owner_signature_blocks_activation_and_report_is_redacted(self):
        marker = "fixture-private-looking-string"
        old = self.block(1, self.genesis.block_hash, "OWNER_MINT", self.address,
                         "OWNER_GOVERNANCE", marker, amount=1.)
        self.write([self.genesis, old])
        report = audit.audit_file(self.path)
        self.assertEqual(report["code"], "LEGACY_OR_MISSING_SIGNATURE")
        self.assertEqual(report["first_block"], 1)
        self.assertNotIn(marker, json.dumps(report))
        self.assertNotIn(self.address, json.dumps(report))

    def test_malformed_owner_signature_is_reported_not_raised(self):
        old = self.block(1, self.genesis.block_hash, "OWNER_MINT", self.address,
                         "OWNER_GOVERNANCE", "owner_ed25519:bad", amount=1.)
        self.write([self.genesis, old])
        report = audit.audit_file(self.path)
        self.assertEqual(report["code"], "SIGNATURE_FORMAT_INVALID")
        self.assertEqual(report["first_block"], 1)

    def test_hash_link_failure_reports_position(self):
        self.write([self.genesis, replace(self.binding(), block_hash="0"*64)])
        report = audit.audit_file(self.path)
        self.assertEqual(report["code"], "HASH_LINK_INVALID")
        self.assertEqual(report["first_block"], 1)

    def test_unknown_or_secret_filename_not_opened(self):
        forbidden = self.path.parent / "owner_master.key"
        with patch.object(Path, "open", side_effect=AssertionError("Unexpected read")):
            self.assertEqual(audit.audit_file(forbidden)["code"], "LEDGER_FILE_UNAVAILABLE")

    def test_malformed_ledger_does_not_echo_contents(self):
        self.path.write_text('[{"index":"private-looking-fixture"}]', encoding="utf-8")
        report = audit.audit_file(self.path)
        self.assertEqual(report["code"], "BLOCK_FORMAT_INVALID")
        self.assertNotIn("private-looking-fixture", json.dumps(report))

    def test_cli_status_and_output(self):
        self.write([self.genesis])
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(audit.main(["--ledger", str(self.path)]), 0)
        self.assertEqual(json.loads(out.getvalue())["status"], "PASS")
        self.path.unlink()
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(audit.main(["--ledger", str(self.path)]), 2)


    def test_details_distinguish_missing_legacy_and_noncanonical_owner(self):
        legacy = self.block(1, self.genesis.block_hash, "OWNER_MINT", self.address,
                            "fixture", "a"*64, amount=1.)
        message = (f"TX:2:{legacy.block_hash}:OWNER_MINT:"
                   f"{self.address}:1.0:0.0:0.0")
        signature = f"owner_ed25519:{self.public}:{mesh.sign_ed25519_message(self.private, message)}"
        old_owner = self.block(2, legacy.block_hash, "OWNER_MINT", self.address,
                               "fixture", signature, amount=1.)
        self.write([self.genesis, legacy, old_owner])
        before = self.path.read_bytes()
        original = audit.audit_file(self.path)
        detailed = audit.audit_file(self.path, details=True)
        rows = detailed.pop("details")
        self.assertFalse(detailed.pop("details_truncated"))
        self.assertEqual(detailed, original)
        self.assertEqual(original["status"], "BLOCKED")
        self.assertEqual(rows[1]["signature_format"], "LEGACY_HEX_64")
        self.assertEqual(rows[2]["owner_key"], "NONCANONICAL")
        self.assertEqual(rows[2]["embedded_key_verification"], "VALID_WITH_EMBEDDED_KEY")
        serialized = json.dumps(rows)
        for value in (self.public, self.private, self.address, signature, legacy.block_hash):
            self.assertNotIn(value, serialized)
        self.assertEqual(before, self.path.read_bytes())

    def test_details_malformed_owner_and_binding_are_redacted(self):
        invalid = self.block(1, self.genesis.block_hash, self.address,
                             "CHPOK_2FA_BIND", "private-looking-fixture",
                             "owner_ed25519:private-looking-fixture")
        self.write([self.genesis, invalid])
        result = audit.audit_file(self.path, details=True)
        row = result["details"][1]
        self.assertEqual(row["binding"], "INVALID")
        self.assertEqual(row["embedded_key_verification"], "MALFORMED")
        self.assertNotIn("private-looking-fixture", json.dumps(result))

    def test_details_cli_keeps_exit_status_and_bounded_output(self):
        invalid = self.block(1, self.genesis.block_hash, "OWNER_MINT",
                             self.address, "fixture", "", amount=1.)
        self.write([self.genesis, invalid])
        out = io.StringIO()
        with patch.object(audit, "MAX_DETAIL_BLOCKS", 1), contextlib.redirect_stdout(out):
            self.assertEqual(audit.main(["--ledger", str(self.path), "--details"]), 2)
        result = json.loads(out.getvalue())
        self.assertEqual(result["status"], "BLOCKED")
        self.assertTrue(result["details_truncated"])
        self.assertEqual(len(result["details"]), 1)
        self.assertEqual(result["first_block"], 1)


    def test_details_check_member_after_earlier_legacy_failure(self):
        legacy = self.block(1, self.genesis.block_hash, "OWNER_MINT", self.address,
                            "fixture", "a"*64, amount=1.)
        payload = "2FA_COMMIT:" + "b"*64
        message = mesh._2fa_binding_signature_message(2, legacy.block_hash, self.address, payload)
        sig = f"ed25519:{self.public}:{mesh.sign_ed25519_message(self.private, message)}"
        binding = self.block(2, legacy.block_hash, self.address, "CHPOK_2FA_BIND", payload, sig)
        self.write([self.genesis, legacy, binding])
        report = audit.audit_file(self.path, details=True)
        self.assertEqual(report["status"], "BLOCKED")
        self.assertEqual(report["first_block"], 1)
        row = report["details"][2]
        self.assertEqual(row["embedded_key_verification"], "VALID_WITH_EMBEDDED_KEY")
        self.assertEqual(row["member_address"], "MATCH")
        self.assertNotIn(self.public, json.dumps(report))

    def test_details_distinguish_malformed_owner_key_and_signature(self):
        bad = self.block(1, self.genesis.block_hash, self.address,
                         "CHPOK_GOVERNANCE", "GOV:fixture", "owner_ed25519:bad:" + "a"*64)
        self.write([self.genesis, bad])
        report = audit.audit_file(self.path, details=True)
        row = report["details"][1]
        self.assertEqual(row["owner_key"], "MALFORMED")
        self.assertEqual(row["public_key_shape"], "OTHER")
        self.assertEqual(row["signature_shape"], "HEX_64")
        self.assertEqual(row["embedded_key_verification"], "MALFORMED")
        self.assertEqual(report["status"], "BLOCKED")

    def test_legacy_governance_message_does_not_grant_authority(self):
        message = (f"TX:1:{self.genesis.block_hash}:{self.address}:"
                   "CHPOK_GOVERNANCE:0.0:0.0:0.0")
        sig = f"owner_ed25519:{self.public}:{mesh.sign_ed25519_message(self.private, message)}"
        block = self.block(1, self.genesis.block_hash, self.address,
                           "CHPOK_GOVERNANCE", "GOV:fixture", sig)
        self.write([self.genesis, block])
        report = audit.audit_file(self.path, details=True)
        row = report["details"][1]
        self.assertEqual(row["embedded_key_verification"], "INVALID_CURRENT_MESSAGE")
        self.assertEqual(row["historical_governance_message"], "VALID_WITH_EMBEDDED_KEY")
        self.assertEqual(row["owner_key"], "NONCANONICAL")
        self.assertEqual(report["status"], "BLOCKED")


    def test_archive_review_preserves_blocked_history_without_authorizing(self):
        legacy = self.block(1, self.genesis.block_hash, "OWNER_MINT",
                            self.address, "fixture", "a"*64, amount=1.)
        self.write([self.genesis, legacy])
        raw = self.path.read_bytes()
        with patch.object(mesh.BlackChpokChain, "__init__", side_effect=AssertionError("wallet access")):
            manifest, strict = migration.prepare_archive(raw)
            review = migration.review_file(self.path)
        self.assertEqual(strict["code"], "LEGACY_OR_MISSING_SIGNATURE")
        self.assertEqual(manifest["purpose"], migration.PURPOSE)
        self.assertEqual(review["status"], "REVIEW_REQUIRED")
        self.assertFalse(review["activation_authorized"])
        self.assertFalse(review["attestation_created"])
        self.assertNotIn(manifest["archive_sha256"], json.dumps(review))
        self.assertEqual(self.path.read_bytes(), raw)
        self.assertEqual(list(self.path.parent.iterdir()), [self.path])

    def test_archive_review_uses_verified_reader_and_refuses_changed_input(self):
        from blackchpok_ide import ledger_disk
        chain = self._review_chain([self.genesis])
        raw = self.path.read_bytes()
        with patch.object(ledger_disk, "read_bytes", wraps=ledger_disk.read_bytes) as reader:
            self.assertEqual(migration.review_file(self.path)["status"], "REVIEW_REQUIRED")
            self.assertEqual(migration._live_archive(chain), raw)
            self.assertEqual(reader.call_count, 2)
        with patch.object(ledger_disk, "read_bytes",
                          side_effect=PermissionError("synthetic changed archive")):
            report = migration.review_file(self.path)
            self.assertEqual(report["code"], "ARCHIVE_UNAVAILABLE")
            self.assertFalse(report["activation_authorized"])
            self.assertNotIn("synthetic changed archive", json.dumps(report))
            with self.assertRaises(PermissionError):
                migration.prepare_live_review(chain)
        chain._sign_authorized_owner_operation.assert_not_called()
        chain._save_chain.assert_not_called()
        self.assertEqual(self.path.read_bytes(), raw)

    def test_archive_attestation_is_exact_and_canonical(self):
        self.write([self.genesis])
        raw = self.path.read_bytes()
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            manifest, _ = migration.prepare_archive(raw)
            sig = mesh.sign_ed25519_message(self.private, migration.archive_message(manifest))
            self.assertTrue(migration.verify_archive_attestation(raw, manifest, sig))
            self.assertFalse(migration.verify_archive_attestation(raw + b" ", manifest, sig))
            self.assertFalse(migration.verify_archive_attestation(
                raw, dict(manifest, purpose="AUTHORIZE_STATE"), sig))
            self.assertFalse(migration.verify_archive_attestation(
                raw, dict(manifest, block_count=True), sig))
            self.assertFalse(migration.verify_archive_attestation(raw, manifest, "a"*64))
            other_priv, _ = mesh.generate_ed25519_keypair("untrusted archive signer")
            other_sig = mesh.sign_ed25519_message(other_priv, migration.archive_message(manifest))
            self.assertFalse(migration.verify_archive_attestation(raw, manifest, other_sig))
        self.assertFalse(migration.verify_archive_attestation(raw, manifest, sig))

    def test_archive_rejects_duplicate_json_and_hash_tampering(self):
        self.write([self.genesis])
        raw = self.path.read_bytes()
        with self.assertRaisesRegex(ValueError, "ARCHIVE_STRUCTURE_INVALID"):
            migration.prepare_archive(raw.replace(b'"index": 0', b'"index": 0, "index": 0'))
        self.write([replace(self.genesis, block_hash="0"*64)])
        self.assertEqual(migration.review_file(self.path)["status"], "BLOCKED")

    def test_archive_rejects_invalid_position_and_negative_amount(self):
        wrong = self.block(2, self.genesis.block_hash, "OWNER_MINT",
                           self.address, "fixture", "a"*64, amount=1.)
        self.write([self.genesis, wrong])
        self.assertEqual(migration.review_file(self.path)["code"], "ARCHIVE_STRUCTURE_INVALID")
        negative = self.block(1, self.genesis.block_hash, "OWNER_MINT",
                              self.address, "fixture", "a"*64, amount=-1.)
        self.write([self.genesis, negative])
        self.assertEqual(migration.review_file(self.path)["code"], "ARCHIVE_STRUCTURE_INVALID")

    def test_archive_cli_is_redacted_and_refuses_other_paths(self):
        self.write([self.genesis])
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(migration.main(["--ledger", str(self.path)]), 0)
        report = json.loads(out.getvalue())
        self.assertFalse(report["activation_authorized"])
        self.assertNotIn(self.genesis.block_hash, out.getvalue())
        with patch.object(Path, "open", side_effect=AssertionError("Unexpected read")):
            self.assertEqual(migration.review_file(self.path.with_name("owner_master.key"))["code"],
                             "ARCHIVE_UNAVAILABLE")


    def test_state_review_reconstructs_untrusted_issuance(self):
        legacy = self.block(1, self.genesis.block_hash, "OWNER_MINT",
                            self.address, "fixture", "a"*64, amount=1.)
        self.write([self.genesis, legacy])
        raw = self.path.read_bytes()
        report = migration.review_file(self.path, state_review=True)
        state = report["state_review"]
        self.assertEqual(state["accounting_status"], "RECONSTRUCTED_UNTRUSTED")
        self.assertEqual(state["minted_micro_chpok"], 1_000_001_000_000)
        self.assertEqual(state["treasury_micro_chpok"], 1_000_000_000_000)
        self.assertTrue(state["balance_conserved"])
        self.assertFalse(state["state_authorized"])
        self.assertFalse(report["activation_authorized"])
        self.assertNotIn(self.address, json.dumps(report))
        self.assertEqual(self.path.read_bytes(), raw)

    def test_state_review_refuses_insufficient_balance(self):
        transfer = self.block(1, self.genesis.block_hash, self.address,
                              mesh.OWNER_TREASURY_ADDRESS, "fixture", "b"*64, amount=1.)
        self.write([self.genesis, transfer])
        state = migration.review_historical_state(self.path.read_bytes())
        self.assertEqual(state["accounting_status"], "BLOCKED")
        self.assertEqual(state["issues"][0]["code"], "SELF_TRANSFER_OR_INSUFFICIENT_BALANCE")
        self.assertNotIn("minted_micro_chpok", state)

    def test_state_review_flags_untrusted_governance_and_legacy_binding(self):
        binding = self.binding(1)
        governance = self.block(2, binding.block_hash, self.address,
                                "CHPOK_GOVERNANCE", "GOV:w=90:t=7:b=3:r=0.5",
                                "owner_ed25519:" + self.public + ":" + "a"*64)
        self.write([self.genesis, binding, governance])
        state = migration.review_historical_state(self.path.read_bytes())
        codes = {item["code"] for item in state["issues"]}
        self.assertIn("BINDING_V1_COMMITMENT_NOT_SIGNED", codes)
        self.assertIn("GOVERNANCE_NOT_AUTHENTICATED", codes)
        self.assertNotIn("GOVERNANCE_PAYLOAD_INVALID", codes)
        self.assertFalse(state["state_authorized"])
        self.assertEqual(state["binding_count"], 1)
        self.assertEqual(state["governance_event_count"], 1)

    def test_state_review_rejects_submicro_precision(self):
        legacy = self.block(1, self.genesis.block_hash, "OWNER_MINT",
                            self.address, "fixture", "a"*64, amount=0.0000001)
        self.write([self.genesis, legacy])
        state = migration.review_historical_state(self.path.read_bytes())
        self.assertEqual(state["accounting_status"], "BLOCKED")
        self.assertEqual(state["issues"][0]["code"], "STATE_AMOUNT_OR_PRECISION_INVALID")

    def test_state_review_checks_supply_cap_and_cli_exit(self):
        legacy = self.block(1, self.genesis.block_hash, "OWNER_MINT",
                            self.address, "fixture", "a"*64, amount=21_000_000.)
        self.write([self.genesis, legacy])
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(migration.main(["--ledger", str(self.path), "--state-review"]), 2)
        report = json.loads(out.getvalue())
        self.assertEqual(report["state_review"]["issues"][0]["code"], "SUPPLY_CAP_EXCEEDED")
        self.assertFalse(report["activation_authorized"])


    def test_proposal_preserves_exact_accounts_and_blocks_activation(self):
        legacy = self.block(1, self.genesis.block_hash, "OWNER_MINT",
                            self.address, "fixture", "a"*64, amount=1.)
        self.write([self.genesis, legacy])
        raw = self.path.read_bytes()
        proposal = migration.prepare_state_proposal(raw)
        self.assertEqual(proposal["accounts_micro_chpok"], {
            mesh.OWNER_TREASURY_ADDRESS: 1_000_000_000_000, self.address: 1_000_000})
        self.assertEqual(proposal["address_policy"], "PRESERVE_NO_AUTOMATIC_REMAP")
        self.assertFalse(proposal["strict_audit_passed"])
        self.assertFalse(proposal["activation_authorized"])
        report = migration.review_file(self.path, proposal_review=True)
        self.assertEqual(report["proposal_review"]["status"], "PROPOSAL_PREPARED_UNSIGNED")
        self.assertNotIn(self.address, json.dumps(report))
        self.assertNotIn("accounts_micro_chpok", json.dumps(report))
        self.assertEqual(self.path.read_bytes(), raw)

    def test_state_proposal_attestation_is_separate_and_exact(self):
        self.write([self.genesis])
        raw = self.path.read_bytes()
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            proposal = migration.prepare_state_proposal(raw)
            sig = mesh.sign_ed25519_message(self.private, migration.state_proposal_message(proposal))
            self.assertTrue(migration.verify_state_proposal_attestation(raw, proposal, sig))
            self.assertFalse(migration.verify_state_proposal_attestation(raw+b" ", proposal, sig))
            changed = dict(proposal, accounts_micro_chpok={self.address: 1_000_000_000_000})
            self.assertFalse(migration.verify_state_proposal_attestation(raw, changed, sig))
            self.assertFalse(migration.verify_state_proposal_attestation(
                raw, dict(proposal, activation_authorized=True), sig))
            archive, _ = migration.prepare_archive(raw)
            self.assertFalse(migration.verify_archive_attestation(raw, archive, sig))
            archive_sig = mesh.sign_ed25519_message(self.private, migration.archive_message(archive))
            self.assertFalse(migration.verify_state_proposal_attestation(raw, proposal, archive_sig))

    def test_proposal_refuses_unreconciled_and_truncated_state(self):
        transfer = self.block(1, self.genesis.block_hash, self.address,
                              mesh.OWNER_TREASURY_ADDRESS, "fixture", "b"*64, amount=1.)
        self.write([self.genesis, transfer])
        with self.assertRaisesRegex(ValueError, "STATE_PROPOSAL_UNAVAILABLE"):
            migration.prepare_state_proposal(self.path.read_bytes())
        self.write([self.genesis])
        raw = self.path.read_bytes()
        state = migration._reconstruct_historical_state(raw, include_accounts=True)
        with patch.object(migration, "_reconstruct_historical_state",
                          return_value=dict(state, issues_truncated=True)):
            with self.assertRaisesRegex(ValueError, "STATE_PROPOSAL_UNAVAILABLE"):
                migration.prepare_state_proposal(raw)

    def test_proposal_cli_remains_read_only_and_redacted(self):
        self.write([self.genesis, self.binding(1)])
        raw = self.path.read_bytes()
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(migration.main(["--ledger", str(self.path), "--proposal-review"]), 0)
        report = json.loads(out.getvalue())
        self.assertFalse(report["activation_authorized"])
        self.assertFalse(report["proposal_review"]["activation_authorized"])
        self.assertNotIn(self.public, out.getvalue())
        self.assertNotIn("a"*64, out.getvalue())
        self.assertEqual(self.path.read_bytes(), raw)


    def _review_chain(self, blocks):
        self.write(blocks)
        chain = self.verifier
        chain.chain_path = self.path
        chain.blocks = blocks
        chain.address = self.address
        chain._secret = "synthetic wallet secret"
        chain._lock = threading.RLock()
        chain.totp_secret = "synthetic authenticator fixture"
        chain._read_wallet_data = Mock(return_value={"address": chain.address, "secret": chain._secret})
        chain._check_lockout = Mock()
        chain._record_failed_attempt = Mock()
        chain.verify_authenticator_login = Mock(return_value=True)
        chain._save_chain = Mock()
        def sign(message, code, auth):
            self.assertEqual(auth, ("revision", "checkpoint", "phrase"))
            return f"owner_ed25519:{self.public}:{mesh.sign_ed25519_message(self.private, message)}"
        chain._sign_authorized_owner_operation = Mock(side_effect=sign)
        return chain

    def test_live_review_receipt_checks_consent_and_exact_disk(self):
        chain = self._review_chain([self.genesis])
        auth = ("revision", "checkpoint", "phrase")
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            digest, summary = migration.prepare_live_review(chain)
            self.assertFalse(summary["activation_authorized"])
            with self.assertRaises(PermissionError):
                migration.sign_live_review(chain, digest, encrypted_owner=auth)
            raw = self.path.read_bytes()
            receipt = migration.sign_live_review(chain, digest, consent=True, encrypted_owner=auth)
            self.assertTrue(migration.verify_review_receipt(raw, receipt))
            self.assertFalse(migration.verify_review_receipt(raw+b" ", receipt))
            self.assertFalse(migration.verify_review_receipt(raw, dict(receipt, activation_authorized=True)))
            self.assertNotIn("phrase", json.dumps(receipt))
            self.assertEqual(self.path.read_bytes(), raw)
            chain._save_chain.assert_not_called()

    def test_live_review_refuses_stale_digest_and_disk_chain(self):
        chain = self._review_chain([self.genesis])
        auth = ("revision", "checkpoint", "phrase")
        digest, _ = migration.prepare_live_review(chain)
        self.path.write_bytes(self.path.read_bytes()+b" ")
        with self.assertRaises(PermissionError):
            migration.sign_live_review(chain, digest, consent=True, encrypted_owner=auth)
        self.write([self.genesis, self.binding(2)])
        with self.assertRaises(PermissionError):
            migration.prepare_live_review(chain)
        chain._sign_authorized_owner_operation.assert_not_called()

    def test_live_review_refuses_wrong_wallet_password(self):
        chain = self._review_chain([self.genesis])
        digest, _ = migration.prepare_live_review(chain)
        with patch.object(mesh, "_wallet_password_matches", return_value=False):
            with self.assertRaises(PermissionError):
                migration.sign_live_review(chain, digest, consent=True,
                    encrypted_owner=("revision", "checkpoint", "phrase"))
        chain._record_failed_attempt.assert_called_once()
        chain._sign_authorized_owner_operation.assert_not_called()

    def test_live_review_checks_historical_binding_even_at_different_address(self):
        chain = self._review_chain([self.genesis])
        commitment = mesh.hashlib.sha256(
            f"CHPOK_2FA_COMMIT:{chain.totp_secret}".encode()).hexdigest()
        old_address = "chpok1historical_fixture"
        binding = self.block(1, self.genesis.block_hash, old_address,
                             "CHPOK_2FA_BIND", "2FA_COMMIT:" + commitment, "legacy")
        chain.blocks.append(binding)
        self.write(chain.blocks)
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            digest, _ = migration.prepare_live_review(chain)
            chain.verify_authenticator_login.return_value = False
            with self.assertRaises(PermissionError):
                migration.sign_live_review(chain, digest, consent=True,
                    encrypted_owner=("revision", "checkpoint", "phrase"))
            chain._sign_authorized_owner_operation.assert_not_called()
            chain.verify_authenticator_login.return_value = True
            receipt = migration.sign_live_review(chain, digest, consent=True,
                encrypted_owner=("revision", "checkpoint", "phrase"), totp_code="123456")
            self.assertTrue(migration.verify_review_receipt(self.path.read_bytes(), receipt))
            chain.totp_secret = "wrong secret"
            with self.assertRaises(PermissionError):
                migration.sign_live_review(chain, digest, consent=True,
                    encrypted_owner=("revision", "checkpoint", "phrase"), totp_code="123456")

    def test_live_review_refuses_isolated_or_forged_signature(self):
        chain = self._review_chain([self.genesis])
        digest, _ = migration.prepare_live_review(chain)
        chain._isolated = True
        with self.assertRaises(PermissionError):
            migration.sign_live_review(chain, digest, consent=True,
                encrypted_owner=("revision", "checkpoint", "phrase"))
        chain._isolated = False
        chain._sign_authorized_owner_operation.side_effect = None
        chain._sign_authorized_owner_operation.return_value = (
            "owner_ed25519:" + mesh.OWNER_PUBLIC_KEY_HEX + ":" + "a"*128)
        with self.assertRaises(PermissionError):
            migration.sign_live_review(chain, digest, consent=True,
                encrypted_owner=("revision", "checkpoint", "phrase"))
        chain._save_chain.assert_not_called()


    def test_live_review_persistence_and_readiness_keep_activation_disabled(self):
        from blackchpok_ide import device_key_store as device
        chain = self._review_chain([self.genesis])
        chain.public_key_hex = self.public
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            digest, _ = migration.prepare_live_review(chain)
            receipt = migration.sign_live_review(chain, digest, consent=True,
                encrypted_owner=("revision", "checkpoint", "phrase"))
            raw = self.path.read_bytes()
            with patch.object(device, "pin_review_receipt", return_value=receipt) as pin:
                with self.assertRaises(PermissionError):
                    migration.persist_live_review(chain, receipt)
                pin.assert_not_called()
                self.assertEqual(migration.persist_live_review(chain, receipt, consent=True), receipt)
                pin.assert_called_once_with(chain.address, raw, receipt, consent=True)
            with patch.object(device, "load_review_receipt", return_value=receipt):
                result = migration.live_migration_readiness(chain)
                self.assertEqual(result["receipt_status"], "MATCH")
                self.assertFalse(result["activation_authorized"])
                self.assertTrue(result["wallet_address_is_canonical"])
                self.assertEqual(result["accounts_outside_current_wallet_and_treasury"], 0)
                self.assertNotIn(self.address, json.dumps(result))
                self.path.write_bytes(raw+b" ")
                self.assertEqual(migration.live_migration_readiness(chain)["receipt_status"], "MISMATCH")
        chain._save_chain.assert_not_called()

    def test_readiness_flags_other_accounts_and_historical_binding(self):
        from blackchpok_ide import device_key_store as device
        other = "chpok1" + "b"*38
        mint = self.block(1, self.genesis.block_hash, "OWNER_MINT", other,
                          "fixture", "a"*64, amount=1.)
        binding = self.block(2, mint.block_hash, other, "CHPOK_2FA_BIND",
                             "2FA_COMMIT:"+"b"*64, "legacy")
        chain = self._review_chain([self.genesis, mint, binding])
        chain.public_key_hex = self.public
        with patch.object(device, "load_review_receipt", side_effect=device.DeviceStoreUnavailable()):
            result = migration.live_migration_readiness(chain)
        self.assertEqual(result["receipt_status"], "STORE_UNAVAILABLE_OR_INVALID")
        self.assertEqual(result["accounts_outside_current_wallet_and_treasury"], 1)
        self.assertEqual(result["bindings_outside_canonical_member_address"], 1)
        self.assertFalse(result["consensus_transition_implemented"])
        self.assertNotIn(other, json.dumps(result))

    def test_persist_review_refuses_stale_in_memory_ledger(self):
        from blackchpok_ide import device_key_store as device
        chain = self._review_chain([self.genesis])
        self.write([self.genesis, self.binding(2)])
        with patch.object(device, "pin_review_receipt") as pin:
            with self.assertRaises(PermissionError):
                migration.persist_live_review(chain, {}, consent=True)
            pin.assert_not_called()


    def test_bundle_preserves_exact_bytes_and_rejects_tampering(self):
        from blackchpok_ide import ledger_review_bundle as bundle
        chain = self._review_chain([self.genesis])
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            digest, _ = migration.prepare_live_review(chain)
            receipt = migration.sign_live_review(chain, digest, consent=True,
                encrypted_owner=("revision", "checkpoint", "phrase"))
            raw = self.path.read_bytes()
            data = bundle.encode_bundle(raw, receipt)
            self.assertEqual(bundle.decode_bundle(data), (raw, receipt))
            doc = json.loads(data)
            for altered in (dict(doc, activation_authorized=True),
                            dict(doc, receipt=dict(receipt, signature="a"*128)),
                            dict(doc, ledger_base64="!!!!"),
                            dict(doc, format="unknown")):
                with self.assertRaises(ValueError):
                    bundle.decode_bundle(json.dumps(altered).encode())
            with self.assertRaises(ValueError):
                bundle.decode_bundle(data.replace(b'"activation_authorized":false',
                    b'"activation_authorized":false,"activation_authorized":false', 1))
            with self.assertRaises(PermissionError):
                bundle.encode_bundle(raw+b" ", receipt)

    def test_export_pinned_bundle_is_no_overwrite_and_offline_verifiable(self):
        from blackchpok_ide import ledger_review_bundle as bundle, device_key_store as device
        chain = self._review_chain([self.genesis])
        raw = self.path.read_bytes()
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            digest, _ = migration.prepare_live_review(chain)
            receipt = migration.sign_live_review(chain, digest, consent=True,
                encrypted_owner=("revision", "checkpoint", "phrase"))
            with patch.object(device, "require_review_receipt", return_value=receipt) as pinned:
                with self.assertRaises(PermissionError):
                    bundle.export_pinned_review(chain, self.path.parent)
                pinned.assert_not_called()
                target = bundle.export_pinned_review(chain, self.path.parent, consent=True)
                original = target.read_bytes()
                with self.assertRaises(FileExistsError):
                    bundle.export_pinned_review(chain, self.path.parent, consent=True)
                self.assertEqual(target.read_bytes(), original)
                self.assertEqual(bundle.decode_bundle(original), (raw, receipt))
                result = bundle.inspect_bundle(target)
                self.assertEqual(result["status"], "VERIFIED_REVIEW_ONLY")
                self.assertFalse(result["activation_authorized"])
                self.assertNotIn(self.public, json.dumps(result))
                self.assertEqual(self.path.read_bytes(), raw)
                self.assertFalse(list(self.path.parent.glob(".chpok-review-*")))
        chain._save_chain.assert_not_called()

    def test_export_failure_leaves_no_published_bundle(self):
        from blackchpok_ide import ledger_review_bundle as bundle
        with patch.object(bundle.os, "link", side_effect=OSError("synthetic failure")):
            with self.assertRaises(OSError):
                bundle._publish_new_bundle(self.path.parent, b"fixture")
        self.assertFalse((self.path.parent / bundle.FILENAME).exists())
        self.assertFalse(list(self.path.parent.glob(".chpok-review-*")))

    def test_bundle_inspection_rejects_wrong_file_and_oversized_input(self):
        from blackchpok_ide import ledger_review_bundle as bundle
        self.write([self.genesis])
        self.assertEqual(bundle.inspect_bundle(self.path)["status"], "BLOCKED")
        with patch.object(bundle, "MAX_BUNDLE_BYTES", 3):
            with self.assertRaisesRegex(ValueError, "BUNDLE_SIZE_INVALID"):
                bundle.decode_bundle(b"1234")

    def test_identity_evidence_recognizes_old_address_derivation(self):
        from blackchpok_ide import device_key_store as device
        import hashlib
        secret = "synthetic legacy wallet"
        private, public = mesh.generate_ed25519_keypair(secret)
        legacy = "chpok1" + hashlib.sha256(secret.encode()).hexdigest()[:38]
        canonical = mesh.address_from_pubkey(public)
        mint = self.block(1, self.genesis.block_hash, "OWNER_MINT", legacy,
                          "fixture", "a"*64, amount=1.)
        payload = "2FA_COMMIT:" + "b"*64
        message = mesh._2fa_binding_signature_message(2, mint.block_hash, legacy, payload)
        sig = f"ed25519:{public}:{mesh.sign_ed25519_message(private, message)}"
        binding = self.block(2, mint.block_hash, legacy, "CHPOK_2FA_BIND", payload, sig)
        chain = self._review_chain([self.genesis, mint, binding])
        chain.address = canonical
        chain._secret = secret
        chain.public_key_hex = public
        chain._read_wallet_data.return_value = {"address": canonical, "secret": secret}
        with patch.object(device, "load_review_receipt", return_value=None):
            result = migration.live_migration_readiness(chain)
        evidence = result["local_identity_evidence"]
        self.assertTrue(evidence["loaded_member_public_key_matches"])
        self.assertTrue(evidence["wallet_matches_canonical_derivation"])
        self.assertEqual(evidence["funded_addresses_outside_documented_derivations"], 0)
        self.assertEqual(evidence["legacy_bindings_matching_current_member_key"], 1)
        self.assertFalse(evidence["address_remap_authorized"])
        for value in (legacy, canonical, secret, public):
            self.assertNotIn(value, json.dumps(result))
        chain.public_key_hex = self.public
        with patch.object(device, "load_review_receipt", return_value=None):
            evidence = migration.live_migration_readiness(chain)["local_identity_evidence"]
        self.assertFalse(evidence["loaded_member_public_key_matches"])
        self.assertIsNone(evidence["funded_addresses_outside_documented_derivations"])


    def test_identity_evidence_commitment_is_not_fresh_authenticator_proof(self):
        from blackchpok_ide import device_key_store as device
        chain = self._review_chain([self.genesis])
        chain.public_key_hex = self.public
        commitment = mesh.hashlib.sha256(
            f"CHPOK_2FA_COMMIT:{chain.totp_secret}".encode()).hexdigest()
        binding = self.block(1, self.genesis.block_hash, self.address,
                             "CHPOK_2FA_BIND", "2FA_COMMIT:" + commitment, "legacy")
        chain.blocks.append(binding)
        self.write(chain.blocks)
        with patch.object(device, "load_review_receipt", return_value=None):
            evidence = migration.live_migration_readiness(chain)["local_identity_evidence"]
            self.assertEqual(evidence["historical_authenticator_commitments"], "MATCH")
            self.assertFalse(evidence["fresh_authenticator_verified"])
            chain.totp_secret = "different secret"
            evidence = migration.live_migration_readiness(chain)["local_identity_evidence"]
            self.assertEqual(evidence["historical_authenticator_commitments"], "MISMATCH")
            chain.totp_secret = ""
            evidence = migration.live_migration_readiness(chain)["local_identity_evidence"]
            self.assertEqual(evidence["historical_authenticator_commitments"], "LOCKED_OR_UNAVAILABLE")
            self.assertNotIn(commitment, json.dumps(evidence))


    def _transition_fixture(self, *, include_other=False, wrong_binding=False):
        import hashlib
        secret = "synthetic transition wallet seed"
        member_private, member_public = mesh.generate_ed25519_keypair(secret)
        legacy = "chpok1" + hashlib.sha256(secret.encode()).hexdigest()[:38]
        canonical = mesh.address_from_pubkey(member_public)
        mint = self.block(1, self.genesis.block_hash, "OWNER_MINT", legacy,
                          "fixture", "a"*64, amount=1.)
        reward = self.block(2, mint.block_hash, "OWNER_MINT", canonical,
                            "fixture", "b"*64, amount=0.000392)
        totp = "synthetic transition authenticator"
        commitment = hashlib.sha256(f"CHPOK_2FA_COMMIT:{totp}".encode()).hexdigest()
        payload = "2FA_COMMIT:" + commitment
        message = mesh._2fa_binding_signature_message(3, reward.block_hash, legacy, payload)
        pub, priv = (self.public, self.private) if wrong_binding else (member_public, member_private)
        sig = f"ed25519:{pub}:{mesh.sign_ed25519_message(priv, message)}"
        binding = self.block(3, reward.block_hash, legacy, "CHPOK_2FA_BIND", payload, sig)
        blocks = [self.genesis, mint, reward, binding]
        if include_other:
            blocks.append(self.block(4, binding.block_hash, "OWNER_MINT", "chpok1"+"e"*38,
                                     "fixture", "c"*64, amount=1.))
        chain = self._review_chain(blocks)
        chain._secret = secret
        chain.address = canonical
        chain.public_key_hex = member_public
        chain.totp_secret = totp
        chain._read_wallet_data.return_value = {"address": canonical, "secret": secret}
        digest, _ = migration.prepare_live_review(chain)
        receipt = migration.sign_live_review(chain, digest, consent=True,
            encrypted_owner=("revision", "checkpoint", "phrase"), totp_code="123456")
        return chain, receipt, legacy, canonical, member_public

    def test_transition_certificate_conserves_supply_and_requires_both_roles(self):
        from blackchpok_ide import ledger_transition as transition, device_key_store as device
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            chain, receipt, legacy, canonical, member = self._transition_fixture()
            raw = self.path.read_bytes()
            plan = transition.prepare_transition(raw, receipt, member_public=member, legacy_address=legacy)
            self.assertEqual(plan["opening_accounts_micro_chpok"], {
                mesh.OWNER_TREASURY_ADDRESS: 1_000_000_000_000, canonical: 1_000_392})
            self.assertEqual(plan["minted_micro_chpok"], 1_000_001_000_392)
            self.assertFalse(plan["activation_authorized"])
            self.assertFalse(plan["historical_signatures_reauthenticated"])
            self.assertEqual(plan["governance_policy"], "FRESH_AUTHORIZATION_REQUIRED")
            with patch.object(device, "require_review_receipt", return_value=receipt):
                digest, summary = transition.prepare_live_transition_review(chain)
                self.assertTrue(summary["authenticator_commitment_retained"])
                self.assertNotIn(legacy, json.dumps(summary))
                cert = transition.sign_live_transition_review(chain, digest, consent=True,
                    encrypted_owner=("revision", "checkpoint", "phrase"), totp_code="123456")
            self.assertTrue(transition.verify_transition_certificate(raw, receipt, cert))
            self.assertFalse(transition.verify_transition_certificate(raw, receipt,
                dict(cert, member_signature=cert["owner_signature"])))
            self.assertFalse(transition.verify_transition_certificate(raw, receipt,
                dict(cert, owner_signature=cert["member_signature"])))
            self.assertFalse(transition.verify_transition_certificate(raw, receipt,
                dict(cert, plan=dict(plan, activation_authorized=True))))
            self.assertFalse(transition.verify_transition_certificate(raw+b" ", receipt, cert))
            self.assertEqual(self.path.read_bytes(), raw)
            chain._save_chain.assert_not_called()

    def test_transition_refuses_other_funded_addresses(self):
        from blackchpok_ide import ledger_transition as transition
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            _, receipt, legacy, _, member = self._transition_fixture(include_other=True)
            with self.assertRaisesRegex(PermissionError, "Unattributed funded addresses"):
                transition.prepare_transition(self.path.read_bytes(), receipt,
                    member_public=member, legacy_address=legacy)

    def test_transition_refuses_binding_signed_by_other_member(self):
        from blackchpok_ide import ledger_transition as transition
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            _, receipt, legacy, _, member = self._transition_fixture(wrong_binding=True)
            with self.assertRaisesRegex(PermissionError, "Historical binding member signature"):
                transition.prepare_transition(self.path.read_bytes(), receipt,
                    member_public=member, legacy_address=legacy)

    def test_transition_signing_refuses_unconfirmed_stale_or_wrong_authenticator(self):
        from blackchpok_ide import ledger_transition as transition, device_key_store as device
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            chain, receipt, _, _, _ = self._transition_fixture()
            chain._sign_authorized_owner_operation.reset_mock()
            auth = ("revision", "checkpoint", "phrase")
            with patch.object(device, "require_review_receipt", return_value=receipt):
                digest, _ = transition.prepare_live_transition_review(chain)
                with self.assertRaises(PermissionError):
                    transition.sign_live_transition_review(chain, digest, encrypted_owner=auth)
                with self.assertRaises(PermissionError):
                    transition.sign_live_transition_review(chain, "0"*64,
                        consent=True, encrypted_owner=auth)
                chain.verify_authenticator_login.return_value = False
                with self.assertRaises(PermissionError):
                    transition.sign_live_transition_review(chain, digest,
                        consent=True, encrypted_owner=auth, totp_code="123456")
                chain.verify_authenticator_login.return_value = True
                chain.totp_secret = "wrong"
                with self.assertRaises(PermissionError):
                    transition.sign_live_transition_review(chain, digest,
                        consent=True, encrypted_owner=auth, totp_code="123456")
            chain._sign_authorized_owner_operation.assert_not_called()
            chain._save_chain.assert_not_called()

    def test_transition_review_refuses_unrelated_local_wallet_and_missing_receipt(self):
        from blackchpok_ide import ledger_transition as transition, device_key_store as device
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            chain, receipt, _, _, _ = self._transition_fixture()
            with patch.object(device, "require_review_receipt", side_effect=PermissionError("missing")):
                with self.assertRaises(PermissionError):
                    transition.prepare_live_transition_review(chain)
            chain.public_key_hex = self.public
            with patch.object(device, "require_review_receipt", return_value=receipt):
                with self.assertRaisesRegex(PermissionError, "Current wallet derivation mismatch"):
                    transition.prepare_live_transition_review(chain)


    def test_unattributed_balance_provenance_reports_other_verified_poi_key(self):
        from blackchpok_ide import device_key_store as device
        secret = "synthetic local member"
        _, public = mesh.generate_ed25519_keypair(secret)
        other_private, other_public = mesh.generate_ed25519_keypair("synthetic other member")
        other = mesh.address_from_pubkey(other_public)
        message = f"POI:1:{self.genesis.block_hash}:{other}:0.000392:0.0:0.0:100"
        sig = f"ed25519:{other_public}:{mesh.sign_ed25519_message(other_private, message)}"
        ts = time.time() - 1
        fp = "fixture|ALLOC:100%"
        bh = self.verifier._compute_hash(1, ts, self.genesis.block_hash, "COINBASE_POI",
                                        other, 0.000392, 0., 0., fp, 100, sig)
        reward = mesh.ChpokBlock(1, ts, self.genesis.block_hash, "COINBASE_POI",
                                 other, 0.000392, 0., 0., fp, 100, sig, bh)
        chain = self._review_chain([self.genesis, reward])
        chain._secret = secret
        chain.public_key_hex = public
        chain.address = mesh.address_from_pubkey(public)
        chain._read_wallet_data.return_value = {"address": chain.address, "secret": secret}
        with patch.object(device, "load_review_receipt", return_value=None):
            report = migration.live_migration_readiness(chain)
        evidence = report["unattributed_balance_evidence"]
        self.assertEqual(evidence["account_count"], 1)
        account = evidence["accounts"][0]
        self.assertEqual(account["balance_micro_chpok"], 392)
        self.assertFalse(account["ownership_confirmed"])
        event = account["events"][0]
        self.assertEqual(event["kind"], "PROOF_OF_INFERENCE")
        self.assertEqual(event["signer_relation"], "OTHER_VERIFIED_KEY")
        self.assertEqual(event["member_address"], "MATCH")
        self.assertFalse(evidence["remap_authorized"])
        for value in (other, other_public, other_private, sig, secret, public):
            self.assertNotIn(value, json.dumps(report))

    def test_legacy_seed_derivation_risk_is_reported_without_exposing_seed(self):
        from blackchpok_ide import device_key_store as device
        secret = "synthetic legacy member seed"
        private, public = mesh.generate_ed25519_keypair(secret)
        legacy = "chpok1" + mesh.hashlib.sha256(secret.encode()).hexdigest()[:38]
        chain = self._review_chain([self.genesis])
        chain.address = legacy
        chain._secret = secret
        chain.public_key_hex = public
        chain._read_wallet_data.return_value = {"address": legacy, "secret": secret}
        with patch.object(device, "load_review_receipt", return_value=None):
            report = migration.live_migration_readiness(chain)
        self.assertTrue(report["member_key_security"]["legacy_address_derivation_exposes_seed_prefix"])
        self.assertFalse(report["member_key_security"]["key_rotation_authorized"])
        self.assertEqual(report["unattributed_balance_evidence"]["status"], "NO_UNATTRIBUTED_FUNDS")
        for value in (legacy, private, secret):
            self.assertNotIn(value, json.dumps(report))


    def test_transition_rejects_reserved_identity_even_without_funded_balance(self):
        from blackchpok_ide import ledger_transition as transition
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            chain, _, legacy, canonical, member = self._transition_fixture()
            previous = chain.blocks[-1]
            idx = previous.index + 1
            sender = mesh.TEST_SIMULATION_WORKER_ADDRESS
            message = f"TX:{idx}:{previous.block_hash}:{sender}:{canonical}:0.0:0.0:0.0"
            sig = f"ed25519:{mesh.TEST_SIMULATION_WORKER_PUBKEY}:" + mesh.sign_ed25519_message(
                mesh.TEST_SIMULATION_WORKER_PRIVKEY, message)
            chain.blocks.append(self.block(idx, previous.block_hash, sender, canonical, "fixture", sig))
            self.write(chain.blocks)
            digest, _ = migration.prepare_live_review(chain)
            receipt = migration.sign_live_review(chain, digest, consent=True,
                encrypted_owner=("revision", "checkpoint", "phrase"), totp_code="123456")
            with self.assertRaisesRegex(PermissionError, "Reserved simulation identity"):
                transition.prepare_transition(self.path.read_bytes(), receipt,
                    member_public=member, legacy_address=legacy)

    def test_unattributed_balance_provenance_identifies_reserved_worker(self):
        from blackchpok_ide import device_key_store as device
        secret = "synthetic independent wallet"
        _, public = mesh.generate_ed25519_keypair(secret)
        other = mesh.TEST_SIMULATION_WORKER_ADDRESS
        mint = self.block(1, self.genesis.block_hash, "OWNER_MINT", other,
                          "fixture", "a"*64, amount=1.0)
        chain = self._review_chain([self.genesis, mint])
        chain._secret = secret
        chain.public_key_hex = public
        chain.address = mesh.address_from_pubkey(public)
        chain._read_wallet_data.return_value = {"address": chain.address, "secret": secret}
        with patch.object(device, "load_review_receipt", return_value=None):
            evidence = migration.live_migration_readiness(chain)["unattributed_balance_evidence"]
        self.assertEqual(evidence["account_count"], 1)
        self.assertTrue(evidence["accounts"][0]["events"][0]["known_test_address"])
        self.assertFalse(evidence["remap_authorized"])
        self.assertNotIn(other, json.dumps(evidence))


    def test_rotation_preserves_unattributed_balances_and_requires_three_signatures(self):
        from blackchpok_ide import member_rotation as rotation
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            chain, receipt, legacy, canonical, member = self._transition_fixture(include_other=True)
            raw = self.path.read_bytes()
            new_secret = "synthetic independent replacement member"
            new_public = rotation._public(new_secret)
            plan = rotation.prepare_rotation(raw, receipt, old_public=member,
                                             legacy_address=legacy, new_public=new_public)
            other = "chpok1" + "e"*38
            self.assertEqual(plan["unresolved_accounts_micro_chpok"], {other: 1_000_000})
            self.assertEqual(plan["opening_accounts_micro_chpok"][other], 1_000_000)
            self.assertEqual(plan["opening_accounts_micro_chpok"][plan["new_canonical_address"]], 1_000_392)
            self.assertNotIn(legacy, plan["opening_accounts_micro_chpok"])
            self.assertNotIn(canonical, plan["opening_accounts_micro_chpok"])
            self.assertFalse(plan["activation_authorized"])
            certificate = {"plan": plan, "signatures": {
                "OLD_MEMBER": rotation._sign(chain._secret, rotation.message(plan, "OLD_MEMBER")),
                "NEW_MEMBER": rotation._sign(new_secret, rotation.message(plan, "NEW_MEMBER")),
                "OWNER": mesh.sign_ed25519_message(self.private, rotation.message(plan, "OWNER"))}}
            self.assertTrue(rotation.verify_rotation(raw, receipt, certificate))
            for role in rotation.ROLES:
                changed = dict(certificate, signatures=dict(certificate["signatures"], **{role: "a"*128}))
                self.assertFalse(rotation.verify_rotation(raw, receipt, changed))
            self.assertFalse(rotation.verify_rotation(raw+b" ", receipt, certificate))
            self.assertFalse(rotation.verify_rotation(raw, receipt,
                dict(certificate, plan=dict(plan, activation_authorized=True))))

    def test_rotation_encrypted_staging_and_missing_copy_recovery(self):
        from blackchpok_ide import member_rotation as rotation, device_key_store as device
        from blackchpok_ide import portable_key_vault as vault
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            chain, receipt, _, _, _ = self._transition_fixture(include_other=True)
            local, cloud = self.path.parent / "local", self.path.parent / "cloud"
            local.mkdir()
            cloud.mkdir()
            chain.wallet_path = local / "chpok_wallet.key"
            wallet = dict(chain._read_wallet_data(), totp_confirmed=True,
                          totp_secret=chain.totp_secret, key_id="fixture")
            chain._read_wallet_data.return_value = wallet
            chain.wallet_path.write_text(json.dumps(wallet), encoding="utf-8")
            original = chain.wallet_path.read_bytes()
            raw = self.path.read_bytes()
            phrase = "synthetic recovery phrase 123"
            with patch.object(mesh, "find_desktop_gdrive_vault", return_value=cloud), patch.object(
                    device, "require_review_receipt", return_value=receipt):
                staged = rotation.stage_rotation(chain, encrypted_owner=("revision", "checkpoint", "phrase"),
                    recovery_passphrase=phrase, totp_code="123456", consent=True)
            self.assertTrue(rotation.verify_recovery_metadata(raw, receipt, staged))
            self.assertFalse(rotation.verify_recovery_metadata(raw, receipt,
                dict(staged, checkpoint="f"*64)))
            local_stage, cloud_stage = rotation._staging_dirs(local, cloud)
            left, right = vault._revision_dirs(local_stage, cloud_stage, staged["revision"])
            self.assertEqual((left / rotation.REVIEW_FILE).read_bytes(), (right / rotation.REVIEW_FILE).read_bytes())
            (right / rotation.REVIEW_FILE).unlink()
            (right / "chpok_wallet.key.enc").unlink()
            recovered = rotation.recover_staged_review(raw, receipt, staged["revision"],
                recovery_passphrase=phrase, local_dir=local, cloud_dir=cloud, repair=True)
            self.assertEqual(recovered, staged)
            self.assertTrue((right / rotation.REVIEW_FILE).is_file())
            self.assertTrue((right / "chpok_wallet.key.enc").is_file())
            result = rotation.verify_staged_rotation(raw, receipt, staged,
                recovery_passphrase=phrase, local_dir=local, cloud_dir=cloud)
            self.assertEqual(result["status"], "STAGED_ROTATION_VERIFIED")
            self.assertEqual(result["unresolved_account_count"], 1)
            self.assertFalse(result["activation_authorized"])
            self.assertEqual(chain.wallet_path.read_bytes(), original)
            self.assertEqual(self.path.read_bytes(), raw)
            chain._save_chain.assert_not_called()

    def test_rotation_refuses_wrong_authenticator_before_creating_staging(self):
        from blackchpok_ide import member_rotation as rotation, device_key_store as device
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            chain, receipt, _, _, _ = self._transition_fixture()
            local, cloud = self.path.parent / "local", self.path.parent / "cloud"
            local.mkdir()
            cloud.mkdir()
            chain.wallet_path = local / "chpok_wallet.key"
            chain.verify_authenticator_login.return_value = False
            auth = ("revision", "checkpoint", "phrase")
            with patch.object(mesh, "find_desktop_gdrive_vault", return_value=cloud), patch.object(
                    device, "require_review_receipt", return_value=receipt):
                with self.assertRaises(PermissionError):
                    rotation.stage_rotation(chain, encrypted_owner=auth,
                        recovery_passphrase="synthetic recovery phrase", consent=True, totp_code="123456")
            self.assertFalse((local / rotation.STAGING).exists())
            self.assertFalse((cloud / rotation.STAGING).exists())

    def test_standalone_server_refuses_unaudited_history_before_wallet_open(self):
        from blackchpok_ide import chain_server as server
        self.write([self.genesis, self.block(1, self.genesis.block_hash, "OWNER_MINT",
                                          self.address, "fixture", "a"*64, amount=1.)])
        raw = self.path.read_bytes()
        with patch.object(mesh, "default_chain_dir", return_value=self.path.parent), patch.object(
                server.chain_process, "claim_chain_directory") as claim, patch.object(
                mesh.BlackChpokChain, "__init__", side_effect=AssertionError("Wallet initialization forbidden")) as open_chain:
            # Audit uses BlackChpokChain.__new__ directly, not wallet initialization.
            with contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(server.main(["serve"]), 2)
            self.assertEqual(json.loads(out.getvalue())["code"], "LEGACY_OR_MISSING_SIGNATURE")
            claim.assert_called_once_with(self.path.parent)
            open_chain.assert_not_called()
        self.assertEqual(self.path.read_bytes(), raw)


    def test_standalone_server_refuses_second_process_before_audit(self):
        from blackchpok_ide import chain_server as server
        with patch.object(mesh, "default_chain_dir", return_value=self.path.parent), patch.object(
                server.chain_process, "claim_chain_directory", side_effect=PermissionError("busy")), patch.object(
                server.ledger_audit, "audit_file") as inspect:
            with contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(server.main(["serve"]), 2)
            self.assertEqual(json.loads(out.getvalue())["code"], "CHAIN_SESSION_UNAVAILABLE")
            inspect.assert_not_called()

    def test_standalone_server_starts_audited_relay_and_stops_cleanly(self):
        from blackchpok_ide import chain_server as server, swarm_p2p
        self.write([self.genesis])
        chain = Mock()
        chain.blocks = [self.genesis]
        chain.validate_ledger_security.return_value = (True, "OK")
        node, engine = Mock(), Mock()
        engine.start.return_value = True
        engine.port = 39930
        stop = Mock()
        stop.wait.return_value = True
        with patch.object(mesh, "default_chain_dir", return_value=self.path.parent), patch.object(
                server.chain_process, "claim_chain_directory"), patch.object(
                server.ledger_audit, "audit_file", return_value={"status": "PASS"}), patch.object(
                mesh, "BlackChpokChain", return_value=chain), patch.object(
                mesh, "GlobalNeuroMeshNode", return_value=node), patch.object(
                swarm_p2p, "SwarmP2PEngine", return_value=engine) as build, patch.object(
                server.threading, "Event", return_value=stop), patch.object(server.signal, "signal"):
            with contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(server.main(["serve"]), 0)
            self.assertEqual(json.loads(out.getvalue())["mode"], "LOCAL_RELAY")
        build.assert_called_once_with(node, port=39930, relay_only=True)
        engine.start.assert_called_once()
        engine.stop.assert_called_once()
        node.start_background_sync.assert_not_called()
        node.stop_background_sync.assert_not_called()

    def test_standalone_encrypted_wallet_sync_is_independent_of_gpu_and_stops(self):
        from blackchpok_ide import chain_server as server, swarm_p2p
        chain = Mock(_encrypted_wallet_mode=True, blocks=[self.genesis])
        chain.validate_ledger_security.return_value = (True, "OK")
        node, engine = Mock(), Mock()
        engine.port = 39930
        stop = threading.Event()
        stop.set()
        with patch.object(mesh, "default_chain_dir", return_value=self.path.parent), patch.object(
                server.chain_process, "claim_chain_directory"), patch.object(
                server.ledger_audit, "audit_file", return_value={"status": "PASS"}), patch.object(
                mesh, "BlackChpokChain", return_value=chain), patch.object(
                mesh, "GlobalNeuroMeshNode", return_value=node), patch.object(
                swarm_p2p, "SwarmP2PEngine", return_value=engine), patch.object(
                server.signal, "signal"), contextlib.redirect_stdout(io.StringIO()):
            engine.start.return_value = False
            self.assertEqual(server.main(["serve"], parent_stop=stop), 2)
            node.start_background_sync.assert_not_called()
            engine.start.return_value = True
            self.assertEqual(server.main(["serve"], parent_stop=stop), 0)
            node.start_background_sync.assert_called_once_with()
            node.stop_background_sync.assert_called_once_with()
            node.start.assert_not_called()
            node.reward_local_gpu_work.assert_not_called()
            self.assertEqual(engine.stop.call_count, 2)


    def test_historical_review_http_exposes_only_redacted_audit(self):
        import urllib.request
        import urllib.error
        from blackchpok_ide import chain_server as server
        self.write([self.genesis, self.block(1, self.genesis.block_hash, "OWNER_MINT",
                                          self.address, "fixture", "a"*64, amount=1.)])
        raw = self.path.read_bytes()
        with server.ReviewHTTPServer(("127.0.0.1", 0), server.review_handler(self.path.parent)) as http:
            thread = threading.Thread(target=http.serve_forever, daemon=True)
            thread.start()
            try:
                root = f"http://127.0.0.1:{http.server_port}"
                with urllib.request.urlopen(root+"/health", timeout=5) as response:
                    payload = json.load(response)
                self.assertEqual(payload["mode"], "HISTORICAL_REVIEW_ONLY")
                from blackchpok_ide.chain_client import read_chain_health
                health = read_chain_health(http.server_port)
                self.assertEqual(health["status"], "RUNNING")
                self.assertEqual(health["audit"]["code"], "LEGACY_OR_MISSING_SIGNATURE")
                self.assertFalse(health["authenticated"])
                self.assertFalse(payload["activation_authorized"])
                self.assertEqual(payload["audit"]["code"], "LEGACY_OR_MISSING_SIGNATURE")
                self.assertNotIn(self.address, json.dumps(payload))
                for path, method, code in (("/swarm/chain", "GET", 404),
                                           ("/swarm/tx", "POST", 403)):
                    request = urllib.request.Request(root+path, method=method,
                        data=b"{}" if method == "POST" else None)
                    with self.assertRaises(urllib.error.HTTPError) as err:
                        urllib.request.urlopen(request, timeout=5)
                    self.assertEqual(err.exception.code, code)
            finally:
                http.shutdown()
                thread.join(5)
        self.assertEqual(self.path.read_bytes(), raw)


    def test_chain_health_client_redacts_and_validates_protocol(self):
        from blackchpok_ide import chain_client as client
        payload = {"protocol": client.HEALTH_PROTOCOL, "mode": "HISTORICAL_REVIEW_ONLY",
                   "activation_authorized": False, "secret": "fixture sensitive",
                   "audit": {"status": "BLOCKED", "code": "LEGACY_OR_MISSING_SIGNATURE",
                             "block_count": 2, "first_block": 1, "private_key": "fixture sensitive"}}
        report = client.validate_health(payload)
        self.assertEqual(report["status"], "RUNNING")
        self.assertFalse(report["authenticated"])
        self.assertNotIn("fixture sensitive", json.dumps(report))
        for invalid in (dict(payload, protocol="unknown"), dict(payload, activation_authorized=True),
                        dict(payload, mode="UNKNOWN"), dict(payload, audit=dict(payload["audit"], first_block=2)),
                        dict(payload, audit=dict(payload["audit"], code="unknown data")),
                        dict(payload, audit=dict(payload["audit"], status="PASS"))):
            with self.assertRaises(ValueError):
                client.validate_health(invalid)

    def test_chain_health_client_refuses_redirect_and_oversized_response(self):
        from blackchpok_ide import chain_client as client
        for status, size in ((302, "12"), (200, str(client.MAX_RESPONSE+1)), (200, None)):
            with self.subTest(status=status, size=size):
                response = Mock()
                response.status = status
                response.getheader.side_effect = lambda k, default=None: (
                    "application/json" if k == "Content-Type" else size)
                with patch.object(client.http.client, "HTTPConnection") as connect:
                    connection = connect.return_value
                    connection.getresponse.return_value = response
                    report = client.read_chain_health(39930)
                    self.assertEqual(report["status"], "UNAVAILABLE")
                    connect.assert_called_once_with("127.0.0.1", 39930, timeout=1.0)
                    connection.request.assert_called_once()
                    response.read.assert_not_called()
                    connection.close.assert_called_once()

    def test_chain_status_command_does_not_open_live_wallet(self):
        from blackchpok_ide import chain_server as server
        with patch.object(server, "read_chain_health", return_value={"status": "RUNNING"}) as read, patch.object(
                mesh, "default_chain_dir") as directory:
            with contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(server.main(["status", "--port", "39931"]), 0)
            read.assert_called_once_with(39931)
            directory.assert_not_called()
            self.assertEqual(json.loads(out.getvalue())["status"], "RUNNING")


    def test_control_authentication_rejects_replay_and_tampering(self):
        from blackchpok_ide import chain_control as control, chain_client
        key = b"k"*32
        session = control.ControlSession(key)
        provider = Mock(return_value={"protocol": chain_client.HEALTH_PROTOCOL,
            "mode": "HISTORICAL_REVIEW_ONLY", "activation_authorized": False,
            "audit": {"status": "PASS", "code": "OK", "block_count": 1,
                      "first_block": None}})
        request = control.make_request(key)
        with self.assertRaises(PermissionError):
            session.respond(control.make_request(b"x"*32), provider)
        provider.assert_not_called()
        response = session.respond(request, provider)
        result = control.verify_response(key, request, response)
        self.assertTrue(result["authenticated"])
        self.assertFalse(result["wallet_operations_authorized"])
        with self.assertRaises(PermissionError):
            session.respond(request, provider)
        provider.assert_called_once()
        with self.assertRaises(PermissionError):
            control.verify_response(key, control.make_request(key), response)
        with self.assertRaises(PermissionError):
            control.verify_response(key, request, dict(response, mac="0"*64))
        with self.assertRaises(PermissionError):
            control.verify_response(key, request, dict(response,
                body=dict(response["body"], wallet_operations_authorized=True)))

    def test_control_rejects_expired_requests_and_clock_discontinuities(self):
        from blackchpok_ide import chain_control as control
        key = b"k"*32
        with patch.object(control.time, "time", return_value=1000), patch.object(
                control.time, "monotonic", return_value=100):
            session = control.ControlSession(key)
            old = control.make_request(key)
        provider = Mock()
        with patch.object(control.time, "time", return_value=1031), patch.object(
                control.time, "monotonic", return_value=131):
            with self.assertRaisesRegex(PermissionError, "Expired"):
                session.respond(old, provider)
        with patch.object(control.time, "time", return_value=1000), patch.object(
                control.time, "monotonic", return_value=150):
            with self.assertRaisesRegex(PermissionError, "clock changed"):
                session.respond(control.make_request(key), provider)
        provider.assert_not_called()

    def test_control_replay_capacity_never_evicts_unexpired_nonce(self):
        from blackchpok_ide import chain_control as control, chain_client
        key = b"k"*32
        provider = Mock(return_value={"protocol": chain_client.HEALTH_PROTOCOL,
            "mode": "HISTORICAL_REVIEW_ONLY", "activation_authorized": False,
            "audit": {"status": "PASS", "code": "OK", "block_count": 1,
                      "first_block": None}})
        with patch.object(control, "MAX_NONCES", 1):
            session = control.ControlSession(key)
            first = control.make_request(key)
            session.respond(first, provider)
            with self.assertRaises(PermissionError):
                session.respond(control.make_request(key), provider)
            with self.assertRaises(PermissionError):
                session.respond(first, provider)
        provider.assert_called_once()

    def test_local_input_deadline_covers_line_headers_and_body(self):
        import socket
        from blackchpok_ide import chain_server as server, chain_control as control
        session = Mock()
        with server.ReviewHTTPServer(("127.0.0.1", 0),
                server.review_handler(self.path.parent, session)) as listener:
            listener.input_timeout = 0.25
            listener.timeout = 1
            for prefix in (b"GE", b"GET /health HTTP/1.0\r\nX-Partial: ",
                    f"POST {control.PATH} HTTP/1.0\r\nContent-Type: application/json\r\n"
                    "Content-Length: 256\r\n\r\n".encode()):
                with self.subTest(prefix=prefix), socket.create_connection(
                        listener.server_address, timeout=1.5) as client:
                    client.sendall(prefix)
                    listener.handle_request()
                    for _ in range(12):
                        time.sleep(0.04)
                        try:
                            client.sendall(b"x")
                        except OSError:
                            break
                    try:
                        self.assertEqual(client.recv(1), b"")
                    except ConnectionError:
                        pass
            session.respond.assert_not_called()

    def test_local_close_interrupts_readers_but_drains_admitted_work(self):
        import socket
        from blackchpok_ide import chain_server as server
        started, release, closed = threading.Event(), threading.Event(), threading.Event()

        def audit_file(_):
            started.set()
            release.wait(5)
            return {"status": "PASS"}

        with server.ReviewHTTPServer(("127.0.0.1", 0),
                server.review_handler(self.path.parent)) as listener, patch.object(
                    audit, "audit_file", side_effect=audit_file), contextlib.ExitStack() as stack:
            listener.timeout = 1
            listener.input_timeout = 10
            def connect(prefix):
                client = stack.enter_context(socket.create_connection(listener.server_address, timeout=2))
                client.sendall(prefix)
                listener.handle_request()
                return client

            active = connect(b"GET /health HTTP/1.0\r\n\r\n")
            self.assertTrue(started.wait(2))
            readers = [connect(b"GE") for _ in range(7)]
            overflow = connect(b"GE")

            def check_closed(client):
                try:
                    self.assertEqual(client.recv(1), b"")
                except ConnectionError:
                    pass

            def close():
                listener.server_close()
                closed.set()

            closer = threading.Thread(target=close)
            closer.start()
            try:
                check_closed(overflow)
                for reader in readers:
                    check_closed(reader)
                self.assertFalse(closed.is_set())
            finally:
                release.set()
                closer.join(3)
            self.assertTrue(closed.is_set())
            self.assertIn(b"200 OK", active.recv(1024))

    def test_control_http_authenticates_status_without_opening_wallet(self):
        from blackchpok_ide import chain_server as server, chain_control as control
        import http.client
        key = b"k"*32
        self.write([self.genesis])
        raw = self.path.read_bytes()
        with server.ReviewHTTPServer(("127.0.0.1", 0),
                server.review_handler(self.path.parent, control.ControlSession(key))) as http_server:
            thread = threading.Thread(target=http_server.serve_forever, daemon=True)
            thread.start()
            try:
                with patch.object(control, "load_session", return_value=key):
                    health = control.secure_status(http_server.server_port)
                self.assertTrue(health["authenticated"])
                self.assertEqual(health["audit"]["status"], "PASS")
                self.assertFalse(health["wallet_operations_authorized"])
                with patch.object(control, "load_session", return_value=b"x"*32):
                    self.assertEqual(control.secure_status(http_server.server_port)["status"], "UNAVAILABLE")
                quote=dict(wallet="chpok1"+"a"*38,recipient="chpok1"+"b"*38,
                    amount_micro=1000000,tip=self.genesis.block_hash,fee_micro=0,burn_micro=0,
                    total_micro=1000000,local_balance_atomic=100000000,sufficient_local_balance=True,
                    finality_verified=False,spend_authorized=False)
                fixture_request=control.make_review_prepare(key,quote)
                conn=http.client.HTTPConnection("127.0.0.1",http_server.server_port,timeout=5)
                try:
                    conn.request("POST",control.PATH,body=json.dumps(fixture_request),
                                 headers={"Content-Type":"application/json"})
                    response=conn.getresponse()
                    self.assertEqual(response.status,403)
                    response.read()
                finally:
                    conn.close()
                request = control.make_request(key)
                for expected in (200, 403):
                    conn = http.client.HTTPConnection("127.0.0.1", http_server.server_port, timeout=5)
                    try:
                        conn.request("POST", control.PATH, body=json.dumps(request),
                                     headers={"Content-Type": "application/json"})
                        response = conn.getresponse()
                        self.assertEqual(response.status, expected)
                        response.read()
                    finally:
                        conn.close()
            finally:
                http_server.shutdown()
                thread.join(5)
        self.assertEqual(self.path.read_bytes(), raw)

    def test_control_client_never_falls_back_when_native_store_is_missing(self):
        from blackchpok_ide import chain_control as control
        with patch.object(control, "load_session", side_effect=RuntimeError("native store unavailable")), patch.object(
                control.http.client, "HTTPConnection") as connect:
            report = control.secure_status()
            self.assertEqual(report["status"], "UNAVAILABLE")
            self.assertFalse(report["authenticated"])
            connect.assert_not_called()
        with self.assertRaises(ValueError):
            control.decode(b'{"body": {}, "body": {}}')


    def test_local_control_rejects_ambiguous_http_framing_before_authentication(self):
        from email.message import Message
        from io import BytesIO
        from types import SimpleNamespace
        from blackchpok_ide import chain_http
        control, provider = Mock(), Mock()
        for fields in (
            [("Content-Type", "application/json"), ("Content-Length", "2"), ("Content-Length", "2")],
            [("Content-Type", "application/json"), ("Content-Length", "2"), ("Transfer-Encoding", "chunked")],
            [("Content-Type", "application/json"), ("Content-Type", "application/json"), ("Content-Length", "2")],
            [("Content-Type", "application/json"), ("Content-Length", "999999")],
            [("Content-Type", "application/json"), ("Content-Length", "3")],
        ):
            headers = Message()
            for name, value in fields:
                headers[name] = value
            handler = SimpleNamespace(headers=headers, rfile=BytesIO(b"{}"))
            with self.assertRaises(ValueError):
                chain_http.control_response(handler, control, provider)
        control.respond.assert_not_called()
        provider.assert_not_called()

    def test_refused_post_drains_only_bounded_unambiguous_body(self):
        from email.message import Message
        from io import BytesIO
        from types import SimpleNamespace
        from blackchpok_ide import chain_http
        for fields, expected in (
            ([("Content-Length", "2")], 2),
            ([("Content-Length", "999999")], 0),
            ([("Content-Length", "2"), ("Content-Length", "2")], 0),
            ([("Content-Length", "2"), ("Transfer-Encoding", "chunked")], 0),
        ):
            headers = Message()
            for key, value in fields:
                headers[key] = value
            stream = BytesIO(b"{}")
            handler = SimpleNamespace(headers=headers, rfile=stream, server=None)
            chain_http.discard_refused_body(handler)
            self.assertTrue(handler.close_connection)
            self.assertEqual(stream.tell(), expected)

    def test_refused_post_incomplete_body_never_dispatches(self):
        from email.message import Message
        from io import BytesIO
        from types import SimpleNamespace
        from blackchpok_ide import chain_http
        headers = Message()
        headers["Content-Length"] = "3"
        handler = SimpleNamespace(headers=headers, rfile=BytesIO(b"{}"), server=None)
        with self.assertRaises(ValueError):
            chain_http.discard_refused_body(handler)
        self.assertTrue(handler.close_connection)

    def test_read_only_refusal_waits_for_fragmented_body(self):
        import socket
        from http.client import HTTPResponse
        from blackchpok_ide import chain_server as server
        with server.ReviewHTTPServer(("127.0.0.1", 0), server.review_handler(self.path.parent)) as http:
            thread = threading.Thread(target=http.serve_forever, daemon=True)
            thread.start()
            try:
                with socket.create_connection(("127.0.0.1", http.server_port), timeout=5) as sock:
                    sock.sendall(b"POST /swarm/tx HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\n\r\n")
                    sock.settimeout(0.15)
                    with self.assertRaises(TimeoutError):
                        sock.recv(1)
                    sock.settimeout(5)
                    sock.sendall(b"{}")
                    response = HTTPResponse(sock)
                    response.begin()
                    self.assertEqual(response.status, 403)
                    self.assertEqual(json.loads(response.read())["error"], "Historical review is read-only")
                    response.close()
            finally:
                http.shutdown()
                thread.join(5)

    def test_standalone_transport_rejects_non_loopback_binding(self):
        from blackchpok_ide import chain_http, chain_server
        with self.assertRaises(ValueError):
            chain_http.LocalChainHTTPServer(("0.0.0.0", 0),
                                            chain_server.review_handler(self.path.parent))


    def test_duplicate_json_fields_are_refused_by_disk_and_offline_audit(self):
        from blackchpok_ide import ledger_disk
        self.write([self.genesis])
        raw = self.path.read_bytes()
        duplicate = raw.replace(b'"index":', b'"index": 0, "index":', 1)
        self.assertNotEqual(raw, duplicate)
        self.path.write_bytes(duplicate)
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            ledger_disk.decode_rows(duplicate)
        self.assertEqual(audit.audit_file(self.path)["code"], "LEDGER_FORMAT_INVALID")
        self.assertEqual(self.path.read_bytes(), duplicate)


    def test_encrypted_history_backup_authenticates_exact_signed_archive(self):
        from blackchpok_ide import history_backup as backup
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            _, receipt, _, _, _ = self._transition_fixture()
            raw = self.path.read_bytes()
            phrase = "synthetic history recovery phrase"
            encrypted = backup.seal(raw, receipt, phrase)
            self.assertEqual(backup.open_backup(encrypted, phrase), (raw, receipt))
            self.assertNotIn(raw, encrypted)
            self.assertNotEqual(backup.seal(raw, receipt, phrase), encrypted)
            for blob, password in ((encrypted, "wrong synthetic phrase"),
                                   (encrypted[:-1] + bytes([encrypted[-1] ^ 1]), phrase),
                                   (b"wrong" + encrypted, phrase)):
                with self.assertRaises(ValueError):
                    backup.open_backup(blob, password)
            with self.assertRaises(PermissionError):
                backup.seal(raw+b" ", receipt, phrase)

    def test_history_backup_repairs_only_missing_copy_and_never_live_history(self):
        from blackchpok_ide import history_backup as backup
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            _, receipt, _, _, _ = self._transition_fixture()
            raw = self.path.read_bytes()
            local, cloud, out = (self.path.parent / p for p in ("local", "cloud", "review"))
            for p in (local, cloud, out):
                p.mkdir()
            phrase = "synthetic history recovery phrase"
            with self.assertRaises(PermissionError):
                backup.create_backup(raw, receipt, phrase, local, cloud)
            backup_id = backup.create_backup(raw, receipt, phrase, local, cloud, consent=True)
            left, right = backup._paths(local, cloud, backup_id)
            original = left.read_bytes()
            self.assertEqual(original, right.read_bytes())
            self.assertEqual(backup.verified_copy_count(local, cloud, backup_id), 2)
            right.unlink()
            self.assertEqual(backup.verified_copy_count(local, cloud, backup_id), 1)
            self.assertEqual(backup.recover_backup(backup_id, phrase, local, cloud,
                expected_receipt=receipt), (raw, receipt))
            self.assertFalse(right.exists())
            with self.assertRaises(PermissionError):
                backup.recover_backup(backup_id, phrase, local, cloud,
                    expected_receipt=dict(receipt, signature="0"*128), repair=True)
            self.assertFalse(right.exists())
            backup.recover_backup(backup_id, phrase, local, cloud, expected_receipt=receipt, repair=True)
            self.assertEqual(right.read_bytes(), original)
            right.write_bytes(b"conflicting ciphertext")
            with self.assertRaises(PermissionError):
                backup.verified_copy_count(local, cloud, backup_id)
            with self.assertRaises(PermissionError):
                backup.recover_backup(backup_id, phrase, local, cloud, expected_receipt=receipt, repair=True)
            self.assertEqual(right.read_bytes(), b"conflicting ciphertext")
            self.assertEqual(left.read_bytes(), original)
            right.unlink()
            target = backup.extract_for_review(backup_id, phrase, local, cloud, out,
                expected_receipt=receipt, consent=True)
            self.assertEqual(target.name, "historical-review-only.json")
            self.assertEqual(target.read_bytes(), raw)
            with self.assertRaises(FileExistsError):
                backup.extract_for_review(backup_id, phrase, local, cloud, out,
                    expected_receipt=receipt, consent=True)
            self.assertEqual(self.path.read_bytes(), raw)

    def test_local_only_history_rejects_missing_conflicting_or_linked_replica(self):
        from blackchpok_ide import history_backup as backup
        local = self.path.parent / "local-only"
        local.mkdir()
        backup_id = "a"*64
        path = backup._paths(local, None, backup_id, local_only=True)[0]
        self.assertEqual(backup.verified_copy_count(local, None, backup_id), 0)
        with self.assertRaises(FileNotFoundError):
            backup.recover_backup(backup_id, "synthetic history phrase", local, None,
                                  expected_receipt={})
        path.parent.mkdir()
        path.write_bytes(b"conflicting ciphertext")
        with self.assertRaises(PermissionError):
            backup.recover_backup(backup_id, "synthetic history phrase", local, None,
                                  expected_receipt={})
        with self.assertRaises(PermissionError):
            backup.verified_copy_count(local, None, backup_id)
        self.assertEqual(path.read_bytes(), b"conflicting ciphertext")
        with self.assertRaises(PermissionError):
            backup._paths(local, None, backup_id, create=True, local_only=True)
        # Symlink creation may be unavailable on Windows without privileges.
        alias = local / "alias"
        try:
            alias.symlink_to(path)
        except (OSError, NotImplementedError):
            return
        path.unlink()
        path.symlink_to(alias)
        with self.assertRaises(ValueError):
            backup.verified_copy_count(local, None, backup_id)

    def test_live_backup_export_requires_pinned_receipt_and_keeps_wallet_unchanged(self):
        from blackchpok_ide import history_backup as backup, device_key_store as device
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            chain, receipt, _, _, _ = self._transition_fixture()
            raw = self.path.read_bytes()
            local, cloud = (self.path.parent / p for p in ("local", "cloud"))
            local.mkdir()
            cloud.mkdir()
            phrase = "synthetic history recovery phrase"
            with patch.object(device, "require_review_receipt", return_value=receipt) as require:
                result = backup.export_live_backup(chain, phrase, local, cloud, consent=True)
            self.assertEqual(require.call_count, 2)
            self.assertEqual(backup.recover_backup(result, phrase, local, cloud,
                expected_receipt=receipt), (raw, receipt))
            self.assertEqual(self.path.read_bytes(), raw)
            chain._save_chain.assert_not_called()

    def test_native_migration_checkpoint_pins_exact_backup_and_rotation(self):
        from blackchpok_ide import history_backup as backup, migration_checkpoint as checkpoint
        from blackchpok_ide import member_rotation as rotation, device_key_store as device
        from blackchpok_ide import portable_key_vault as vault
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            chain, receipt, _, _, _ = self._transition_fixture(include_other=True)
            local, cloud = (self.path.parent / p for p in ("local", "cloud"))
            local.mkdir()
            cloud.mkdir()
            chain.wallet_path = local / "chpok_wallet.key"
            raw = self.path.read_bytes()
            hp, rp = "synthetic history recovery phrase", "synthetic member recovery phrase"
            entries = {(device._SERVICE, device._review_receipt_account(chain.address)): json.dumps(receipt)}
            backend = Mock()
            backend.get_password.side_effect = lambda service, account: entries.get((service, account))
            backend.set_password.side_effect = lambda service, account, value: entries.__setitem__((service, account), value)
            with patch.object(device, "_native_backend", return_value=backend), patch.object(
                    device, "_checkpoint_lock_path", return_value=self.path.parent/"native.lock"), patch.object(
                    mesh, "find_desktop_gdrive_vault", return_value=cloud):
                backup_id = backup.export_live_backup(chain, hp, local, cloud, consent=True)
                left, right = backup._paths(local, cloud, backup_id)
                ciphertext = right.read_bytes()
                right.unlink()
                with self.assertRaises(OSError):
                    checkpoint.pin_backup(chain.address, backup_id, hp, local, cloud, consent=True)
                right.write_bytes(ciphertext)
                pin = checkpoint.pin_backup(chain.address, backup_id, hp, local, cloud, consent=True)
                self.assertIsNone(pin["rotation"])
                self.assertFalse(pin["activation_authorized"])
                # Offline authentication retains the exact independent native pin.
                with patch.object(mesh, "find_desktop_gdrive_vault", return_value=None):
                    self.assertEqual(checkpoint.recover_pinned(chain.address, hp, local, None),
                                     (raw, receipt, pin))
                    self.assertEqual(backup.verified_copy_count(local, None, backup_id), 1)
                    with self.assertRaises(PermissionError):
                        checkpoint.recover_pinned(chain.address, hp, local, None, repair=True)
                    with self.assertRaises(ValueError):
                        checkpoint.recover_pinned(chain.address, "wrong synthetic phrase", local, None)
                self.assertEqual(checkpoint.load(chain.address), pin)
                self.assertEqual(right.read_bytes(), ciphertext)
                staged = rotation.stage_rotation(chain, encrypted_owner=("revision", "checkpoint", "phrase"),
                    recovery_passphrase=rp, totp_code="123456", consent=True)
                roots = rotation._staging_dirs(local, cloud)
                _, cloud_revision = vault._revision_dirs(*roots, staged["revision"])
                metadata = cloud_revision / rotation.REVIEW_FILE
                original = metadata.read_bytes()
                metadata.unlink()
                with self.assertRaises(PermissionError):
                    checkpoint.pin_rotation(chain.address, history_passphrase=hp, rotation_passphrase=rp,
                        revision=staged["revision"], local=local, cloud=cloud, consent=True)
                self.assertIsNone(checkpoint.load(chain.address)["rotation"])
                metadata.write_bytes(original)
                pin = checkpoint.pin_rotation(chain.address, history_passphrase=hp, rotation_passphrase=rp,
                    revision=staged["revision"], local=local, cloud=cloud, consent=True)
                self.assertEqual(pin["rotation"]["revision"], staged["revision"])
                self.assertFalse(pin["activation_authorized"])
                from blackchpok_ide import opening_state
                opening = opening_state.review_pinned(chain, hp, rp, local, cloud)
                self.assertTrue(opening["native_checkpoint_verified"])
                self.assertEqual(opening["history_copies_verified"], 2)
                self.assertEqual(opening["rotation_copies_verified"], 2)
                self.assertTrue(opening["balance_conserved"])
                self.assertFalse(opening["activation_authorized"])
                metadata.unlink()
                with self.assertRaises(PermissionError):
                    opening_state.review_pinned(chain, hp, rp, local, cloud)
                self.assertFalse(metadata.exists())
                report = checkpoint.verify_pinned_rotation(chain.address, history_passphrase=hp,
                    rotation_passphrase=rp, local=local, cloud=cloud)
                self.assertTrue(report["native_checkpoint_verified"])
                self.assertEqual(report["unresolved_account_count"], 1)
                self.assertFalse(metadata.exists())
                checkpoint.verify_pinned_rotation(chain.address, history_passphrase=hp,
                    rotation_passphrase=rp, local=local, cloud=cloud, repair=True)
                self.assertEqual(metadata.read_bytes(), original)
                import shutil
                shutil.rmtree(cloud / rotation.STAGING)
                report = checkpoint.verify_pinned_rotation(chain.address, history_passphrase=hp,
                    rotation_passphrase=rp, local=local, cloud=cloud)
                self.assertTrue(report["native_checkpoint_verified"])
                self.assertFalse((cloud / rotation.STAGING).exists())
                checkpoint.verify_pinned_rotation(chain.address, history_passphrase=hp,
                    rotation_passphrase=rp, local=local, cloud=cloud, repair=True)
                self.assertEqual(metadata.read_bytes(), original)
                right.unlink()
                restored, _, actual = checkpoint.recover_pinned(chain.address, hp, local, cloud, repair=True)
                self.assertEqual(restored, raw)
                self.assertEqual(actual, pin)
                self.assertEqual(right.read_bytes(), ciphertext)
                other = backup.create_backup(raw, receipt, hp, local, cloud, consent=True)
                with self.assertRaises(PermissionError):
                    checkpoint.pin_backup(chain.address, other, hp, local, cloud, consent=True)
                self.assertEqual(checkpoint.load(chain.address), pin)
            self.assertEqual(self.path.read_bytes(), raw)
            chain._save_chain.assert_not_called()


    def test_migration_recovery_status_does_not_start_wallet_or_prompt(self):
        from blackchpok_ide import migration_recovery as cli, device_key_store as device
        from blackchpok_ide import migration_checkpoint as checkpoint
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            chain, receipt, _, _, _ = self._transition_fixture()
            raw = self.path.read_bytes()
            with patch.object(mesh, "default_chain_dir", return_value=self.path.parent), patch.object(
                    device, "load_review_receipt", return_value=receipt), patch.object(
                    checkpoint, "load", return_value=None), patch.object(
                    cli.getpass, "getpass") as prompt, patch.object(
                    mesh.BlackChpokChain, "__init__", side_effect=AssertionError("Wallet init forbidden")) as open_wallet:
                with contextlib.redirect_stdout(io.StringIO()) as output:
                    self.assertEqual(cli.main(["status", "--wallet", chain.address]), 0)
                result = json.loads(output.getvalue())
                self.assertEqual(result["receipt_status"], "MATCH")
                self.assertFalse(result["backup_selected"])
                self.assertFalse(result["activation_authorized"])
                self.assertNotIn(chain.address, output.getvalue())
                prompt.assert_not_called()
                open_wallet.assert_not_called()
            self.assertEqual(self.path.read_bytes(), raw)

    def test_offline_status_does_not_label_unsigned_or_mismatched_history_reviewed(self):
        from blackchpok_ide import migration_recovery as cli, device_key_store as device
        from blackchpok_ide import migration_checkpoint as checkpoint
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            chain, receipt, _, _, _ = self._transition_fixture()
            raw = self.path.read_bytes()
            invalid_receipt = dict(receipt, proposal_sha256="0"*64)
            for candidate, expected_receipt, expected_status in (
                    (receipt, "MATCH", "PRESENT_REVIEWED"),
                    (None, "MISSING", "PRESENT_UNREVIEWED"),
                    (invalid_receipt, "MISMATCH", "PRESENT_REVIEW_MISMATCH"),
                    ({}, "MISMATCH", "PRESENT_REVIEW_MISMATCH")):
                with self.subTest(receipt_status=expected_receipt), patch.object(
                        device, "load_review_receipt", return_value=candidate), patch.object(
                        checkpoint, "load", return_value=None), patch.object(
                        mesh.BlackChpokChain, "__init__",
                        side_effect=AssertionError("Live wallet init forbidden")) as init:
                    report = cli.status(self.path.parent, chain.address)
                    self.assertEqual(report["receipt_status"], expected_receipt)
                    self.assertEqual(report["ledger_status"], expected_status)
                    self.assertFalse(report["activation_authorized"])
                    self.assertNotIn(chain.address, json.dumps(report))
                    init.assert_not_called()
                self.assertEqual(self.path.read_bytes(), raw)

    def test_offline_status_rejects_changes_to_archive_receipt_or_checkpoint(self):
        from blackchpok_ide import migration_recovery as cli, device_key_store as device
        from blackchpok_ide import migration_checkpoint as checkpoint, ledger_disk
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            chain, receipt, _, _, _ = self._transition_fixture()
            raw = self.path.read_bytes()
            pin = {"archive_sha256": hashlib.sha256(raw).hexdigest(), "rotation": None}
            changed_pin = dict(pin, archive_sha256="0"*64)
            for scenario, archive_reads, receipts, pins in (
                    ("archive", [raw, raw + b" "], [receipt, receipt], [pin, pin]),
                    ("receipt", [raw, raw], [receipt, None], [pin, pin]),
                    ("checkpoint", [raw, raw], [receipt, receipt], [pin, changed_pin]),
                    ("disappeared", [raw, FileNotFoundError()], [receipt, receipt], [pin, pin])):
                with self.subTest(scenario=scenario), patch.object(
                        mesh, "default_chain_dir", return_value=self.path.parent), patch.object(
                        ledger_disk, "read_bytes", side_effect=archive_reads), patch.object(
                        device, "load_review_receipt", side_effect=receipts), patch.object(
                        checkpoint, "load", side_effect=pins), patch.object(
                        mesh.BlackChpokChain, "__init__",
                        side_effect=AssertionError("Live wallet init forbidden")) as init, patch.object(
                        cli.getpass, "getpass") as prompt:
                    with contextlib.redirect_stdout(io.StringIO()) as output:
                        self.assertEqual(cli.main(["status", "--wallet", chain.address]), 2)
                    report = json.loads(output.getvalue())
                    self.assertEqual(report["status"], "BLOCKED")
                    self.assertFalse(report["activation_authorized"])
                    self.assertNotIn(chain.address, output.getvalue())
                    self.assertNotIn(receipt["signature"], output.getvalue())
                    init.assert_not_called()
                    prompt.assert_not_called()
                self.assertEqual(self.path.read_bytes(), raw)

    def test_offline_verify_reports_degraded_replicas_without_live_ledger(self):
        from blackchpok_ide import migration_recovery as cli, device_key_store as device
        from blackchpok_ide import migration_checkpoint as checkpoint, history_backup as history
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            _, receipt, _, _, _ = self._transition_fixture()
            raw = self.path.read_bytes()
            local, cloud = (self.path.parent / p for p in ("offline-local", "offline-cloud"))
            local.mkdir()
            cloud.mkdir()
            phrase = "synthetic history recovery phrase"
            backup_id = history.create_backup(raw, receipt, phrase, local, cloud, consent=True)
            left, right = history._paths(local, cloud, backup_id)
            pin = {"backup_id": backup_id}
            with patch.object(mesh, "default_chain_dir", return_value=local), patch.object(
                    mesh, "find_desktop_gdrive_vault", return_value=cloud), patch.object(
                    cli, "_prompt", return_value=phrase), patch.object(
                    checkpoint, "load", return_value=pin) as load, patch.object(
                    device, "load_review_receipt", return_value=receipt), patch.object(
                    checkpoint, "recover_pinned", return_value=(raw, receipt, pin)), patch.object(
                    mesh.BlackChpokChain, "__init__", side_effect=AssertionError("No live wallet")) as init:
                def invoke(mode, expected_code):
                    with contextlib.redirect_stdout(io.StringIO()) as output:
                        args = [mode, "--wallet", self.address]
                        if mode == "repair":
                            args.append("--consent")
                        self.assertEqual(cli.main(args), expected_code)
                    result = json.loads(output.getvalue())
                    self.assertFalse(result["activation_authorized"])
                    self.assertNotIn(phrase, output.getvalue())
                    return result
                self.assertEqual(invoke("verify", 0)["verified_copies"], 2)
                with patch.object(mesh, "find_desktop_gdrive_vault", return_value=None), patch.object(
                        history, "_publish") as publish:
                    offline = invoke("verify", 0)
                    self.assertEqual(offline["status"], "BACKUP_LOCAL_VERIFIED_CLOUD_UNAVAILABLE")
                    self.assertEqual(offline["verified_copies"], 1)
                    self.assertFalse(offline["cloud_copy_checked"])
                    self.assertEqual(invoke("repair", 2)["status"], "BLOCKED")
                    publish.assert_not_called()
                right.unlink()
                degraded = invoke("verify", 0)
                self.assertEqual(degraded["status"], "BACKUP_COPY_MISSING")
                self.assertEqual(degraded["verified_copies"], 1)
                self.assertEqual(invoke("repair", 2)["status"], "BLOCKED")
                right.write_bytes(b"conflict")
                self.assertEqual(invoke("verify", 2)["status"], "BLOCKED")
                self.assertEqual(right.read_bytes(), b"conflict")
                right.write_bytes(left.read_bytes())
                load.return_value = dict(pin, backup_id="f"*64)
                self.assertEqual(invoke("verify", 2)["status"], "BLOCKED")
                init.assert_not_called()
                self.assertFalse((local / "chpok_ledger.json").exists())
            self.assertEqual(self.path.read_bytes(), raw)

    def test_offline_status_distinguishes_missing_ledger_from_unreadable_ledger(self):
        from blackchpok_ide import migration_recovery as cli, device_key_store as device
        from blackchpok_ide import migration_checkpoint as checkpoint, ledger_disk
        pin = {"archive_sha256": "a"*64, "rotation": None}
        with patch.object(device, "load_review_receipt", return_value=None), patch.object(
                checkpoint, "load", return_value=pin), patch.object(
                ledger_disk, "read_bytes", side_effect=FileNotFoundError):
            result = cli.status(self.path.parent, self.address)
            self.assertEqual(result["ledger_status"], "MISSING_RECOVERY_REQUIRED")
            self.assertTrue(result["backup_selected"])
            self.assertFalse(result["selected_archive_matches_live"])
            self.assertFalse(result["activation_authorized"])
        with patch.object(device, "load_review_receipt", return_value=None), patch.object(
                checkpoint, "load", return_value=pin), patch.object(
                ledger_disk, "read_bytes", side_effect=PermissionError("synthetic denied")):
            result = cli.status(self.path.parent, self.address)
            self.assertEqual(result["ledger_status"], "UNAVAILABLE_OR_INVALID")
            self.assertFalse(result["activation_authorized"])
            self.assertNotIn("synthetic denied", json.dumps(result))
        self.assertFalse(self.path.exists())

    def test_migration_recovery_requires_explicit_consent_before_access(self):
        from blackchpok_ide import migration_recovery as cli
        with patch.object(mesh, "default_chain_dir") as directory, patch.object(
                cli.getpass, "getpass") as prompt, contextlib.redirect_stderr(io.StringIO()):
            for mode in sorted(cli.MUTATING):
                with self.subTest(mode=mode), self.assertRaises(SystemExit) as error:
                    cli.main([mode])
                self.assertEqual(error.exception.code, 2)
            directory.assert_not_called()
            prompt.assert_not_called()

    def test_native_checkpoint_rejects_ambiguous_or_activation_metadata(self):
        from blackchpok_ide import migration_checkpoint as checkpoint, device_key_store as device
        doc = {"format": checkpoint.FORMAT, "archive_sha256": "a"*64,
               "receipt_sha256": "b"*64, "backup_id": "c"*64,
               "rotation": None, "activation_authorized": False}
        self.assertEqual(checkpoint._parse(json.dumps(doc)), doc)
        for invalid in (json.dumps(dict(doc, activation_authorized=True)),
                        json.dumps(dict(doc, rotation={"revision": "d"*32})),
                        json.dumps(doc).replace('"rotation":', '"rotation": null, "rotation":')):
            with self.assertRaises(device.DeviceStoreUnavailable):
                checkpoint._parse(invalid)


    def test_offline_readiness_reports_unknown_funds_without_initializing_node(self):
        from blackchpok_ide import migration_recovery as cli, device_key_store as device
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            chain, receipt, _, _, _ = self._transition_fixture(include_other=True)
            raw = self.path.read_bytes()
            wallet = dict(chain._read_wallet_data(), totp_secret=chain.totp_secret)
            wallet_path = self.path.parent / "chpok_wallet.key"
            wallet_path.write_text(json.dumps(wallet), encoding="utf-8")
            original = wallet_path.read_bytes()
            with patch.object(device, "load_startup_policy", return_value=None), patch.object(
                    device, "load_review_receipt", return_value=receipt), patch.object(
                    mesh.BlackChpokChain, "__init__", side_effect=AssertionError("Live node forbidden")) as init:
                report = cli.readiness(self.path.parent)
                init.assert_not_called()
            self.assertEqual(report["receipt_status"], "MATCH")
            self.assertEqual(report["identity_source"], "DISK_WALLET_DERIVATION_NOT_RUNNING_NODE")
            self.assertEqual(report["unattributed_balance_evidence"]["account_count"], 1)
            self.assertFalse(report["activation_authorized"])
            self.assertFalse(report["local_identity_evidence"]["fresh_authenticator_verified"])
            encoded = json.dumps(report)
            for secret in (chain._secret, chain.address, chain.totp_secret, "chpok1"+"e"*38):
                self.assertNotIn(secret, encoded)
            self.assertEqual(wallet_path.read_bytes(), original)
            self.assertEqual(self.path.read_bytes(), raw)

    def test_recovery_prompt_refuses_visible_input_fallback(self):
        import warnings
        from blackchpok_ide import migration_recovery as cli
        def unsafe_prompt(_):
            warnings.warn("Synthetic no-echo failure", cli.getpass.GetPassWarning)
            self.fail("Visible recovery input must not be read")
        with patch.object(cli.getpass, "getpass", side_effect=unsafe_prompt):
            with self.assertRaises(cli.getpass.GetPassWarning):
                cli._prompt("Synthetic prompt: ")


    def test_history_backup_refuses_aliased_copies(self):
        import os
        from blackchpok_ide import history_backup as backup
        local, cloud = (self.path.parent / p for p in ("local", "cloud"))
        local.mkdir()
        cloud.mkdir()
        left, right = backup._paths(local, cloud, "a"*64, create=True)
        left.write_bytes(b"synthetic")
        os.link(left, right)
        with self.assertRaisesRegex(ValueError, "same file"):
            backup._paths(local, cloud, "a"*64)

    def test_repair_unselected_refuses_to_change_existing_native_selection(self):
        from blackchpok_ide import migration_recovery as cli, device_key_store as device
        from blackchpok_ide import migration_checkpoint as checkpoint, history_backup as history
        with patch.object(mesh, "default_chain_dir", return_value=self.path.parent), patch.object(
                mesh, "find_desktop_gdrive_vault", return_value=self.path.parent/"cloud"), patch.object(
                cli, "_prompt", return_value="synthetic recovery phrase"), patch.object(
                device, "load_review_receipt", return_value={"fixture": True}), patch.object(
                checkpoint, "load", return_value={"backup_id": "a"*64}), patch.object(
                history, "recover_backup") as repair, contextlib.redirect_stdout(io.StringIO()) as out:
            self.assertEqual(cli.main(["repair-unselected", "--wallet", self.address,
                "--backup-id", "b"*64, "--consent"]), 2)
            repair.assert_not_called()
            self.assertFalse(json.loads(out.getvalue())["activation_authorized"])


    def _opening_fixture(self, *, include_other=True):
        from blackchpok_ide import member_rotation as rotation
        chain, receipt, legacy, _, member = self._transition_fixture(include_other=include_other)
        raw = self.path.read_bytes()
        new_secret = "synthetic opening state independent member"
        plan = rotation.prepare_rotation(raw, receipt, old_public=member, legacy_address=legacy,
                                         new_public=rotation._public(new_secret))
        certificate = {"plan": plan, "signatures": {
            "OLD_MEMBER": rotation._sign(chain._secret, rotation.message(plan, "OLD_MEMBER")),
            "NEW_MEMBER": rotation._sign(new_secret, rotation.message(plan, "NEW_MEMBER")),
            "OWNER": mesh.sign_ed25519_message(self.private, rotation.message(plan, "OWNER"))}}
        staged = {"certificate": certificate, "revision": "a"*32, "checkpoint": "b"*64,
                  "activation_authorized": False}
        staged["recovery_signature"] = rotation._sign(new_secret, rotation.recovery_message(staged))
        return raw, receipt, staged

    def test_opening_rehearsal_conserves_supply_and_separates_unknown_funds(self):
        from blackchpok_ide import opening_state
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            raw, receipt, staged = self._opening_fixture()
            candidate = opening_state.prepare(raw, receipt, staged)
            plan = staged["certificate"]["plan"]
            self.assertEqual(candidate["quarantined_accounts_micro_chpok"], {"chpok1" + "e"*38: 1_000_000})
            self.assertEqual(candidate["attributed_accounts_micro_chpok"][plan["new_canonical_address"]], 1_000_392)
            self.assertNotIn("chpok1" + "e"*38, candidate["attributed_accounts_micro_chpok"])
            self.assertEqual(set(candidate["retired_member_addresses"]),
                             {plan["legacy_address"], plan["old_canonical_address"]})
            report = opening_state.summarize(candidate)
            self.assertTrue(report["balance_conserved"])
            self.assertEqual(report["quarantined_micro_chpok"], 1_000_000)
            self.assertTrue(report["authenticator_commitment_retained"])
            self.assertFalse(report["activation_authorized"])
            self.assertFalse(report["consensus_transition_implemented"])
            self.assertTrue(opening_state.verify(raw, receipt, staged, candidate))
            self.assertEqual(candidate, opening_state.prepare(raw, receipt, staged))
            self.assertEqual(self.path.read_bytes(), raw)

    def test_opening_rehearsal_rejects_modified_candidate_and_signatures(self):
        from blackchpok_ide import opening_state
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            raw, receipt, staged = self._opening_fixture()
            candidate = opening_state.prepare(raw, receipt, staged)
            for changed in (dict(candidate, activation_authorized=True),
                            dict(candidate, quarantined_accounts_micro_chpok={}),
                            dict(candidate, minted_micro_chpok=candidate["minted_micro_chpok"]+1),
                            dict(candidate, governance_policy="IMPORT_LEGACY"),
                            dict(candidate, authenticator_commitment=None)):
                self.assertFalse(opening_state.verify(raw, receipt, staged, changed))
            self.assertFalse(opening_state.verify(raw+b" ", receipt, staged, candidate))
            with self.assertRaises(PermissionError):
                opening_state.prepare(raw, receipt, dict(staged, checkpoint="c"*64))

    def test_opening_rehearsal_without_unresolved_funds_still_never_authorizes_activation(self):
        from blackchpok_ide import opening_state
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            raw, receipt, staged = self._opening_fixture(include_other=False)
            candidate = opening_state.prepare(raw, receipt, staged)
            report = opening_state.summarize(candidate)
            self.assertEqual(report["unresolved_account_count"], 0)
            self.assertEqual(report["quarantined_micro_chpok"], 0)
            self.assertFalse(report["activation_authorized"])
            self.assertTrue(report["balance_conserved"])


    def _rehearsal_transfer(self, raw, receipt, staged, *, sender=None, recipient=None,
                            secret="synthetic opening state independent member",
                            amount=392, sequence=1, previous=None, treasury=False):
        from blackchpok_ide import consensus_rehearsal as consensus, opening_state
        from blackchpok_ide import member_rotation as rotation, ledger_transition as transition
        candidate = opening_state.prepare(raw, receipt, staged)
        root = transition._hash(candidate)
        public = self.public if treasury else rotation._public(secret)
        event = {"domain": consensus.DOMAIN, "opening_sha256": root,
                 "sequence": sequence, "previous_sha256": previous or root,
                 "sender": sender or (mesh.OWNER_TREASURY_ADDRESS if treasury else mesh.address_from_pubkey(public)),
                 "recipient": recipient or mesh.address_from_pubkey(rotation._public("synthetic destination member")),
                 "public_key": public, "amount_micro_chpok": amount, "signature": ""}
        message = consensus.signing_message(event)
        event["signature"] = (mesh.sign_ed25519_message(self.private, message) if treasury
                              else rotation._sign(secret, message))
        return event

    def test_consensus_rehearsal_replays_signed_member_and_treasury_transfers(self):
        from blackchpok_ide import consensus_rehearsal as consensus
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            raw, receipt, staged = self._opening_fixture()
            event = self._rehearsal_transfer(raw, receipt, staged)
            second = self._rehearsal_transfer(raw, receipt, staged, treasury=True, sequence=2,
                previous=consensus.transfer_digest(event), recipient=event["sender"], amount=100)
            result = consensus.replay(raw, receipt, staged, [event, second])
            self.assertEqual(result, consensus.replay(raw, receipt, staged, [event, second]))
            self.assertEqual(result["sequence"], 2)
            self.assertEqual(result["available_accounts_micro_chpok"][event["sender"]], 1_000_100)
            self.assertEqual(result["available_accounts_micro_chpok"][event["recipient"]], 392)
            self.assertEqual(result["quarantined_accounts_micro_chpok"], {"chpok1"+"e"*38: 1_000_000})
            self.assertEqual(sum(result["available_accounts_micro_chpok"].values())
                             + sum(result["quarantined_accounts_micro_chpok"].values()),
                             result["minted_micro_chpok"] - result["burned_micro_chpok"])
            self.assertFalse(result["activation_authorized"])
            self.assertEqual(self.path.read_bytes(), raw)

    def test_consensus_rehearsal_rejects_tampering_replay_and_cross_opening(self):
        from blackchpok_ide import consensus_rehearsal as consensus
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            raw, receipt, staged = self._opening_fixture()
            event = self._rehearsal_transfer(raw, receipt, staged)
            for invalid in (dict(event, signature="f"*128), dict(event, amount_micro_chpok=393),
                            dict(event, opening_sha256="f"*64), dict(event, previous_sha256="f"*64),
                            dict(event, sequence=True), dict(event, domain="LEGACY")):
                with self.assertRaises(PermissionError):
                    consensus.replay(raw, receipt, staged, [invalid])
            with self.assertRaises(PermissionError):
                consensus.replay(raw, receipt, staged, [event, event])
            with self.assertRaises(PermissionError):
                consensus.replay(raw+b" ", receipt, staged, [event])

    def test_consensus_rehearsal_rejects_blocked_accounts_and_unverified_treasury(self):
        from blackchpok_ide import consensus_rehearsal as consensus
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            raw, receipt, staged = self._opening_fixture()
            plan = staged["certificate"]["plan"]
            for kwargs in ({"recipient": "chpok1"+"e"*38}, {"sender": "chpok1"+"e"*38},
                           {"recipient": plan["legacy_address"]}, {"sender": plan["old_canonical_address"]},
                           {"sender": mesh.OWNER_TREASURY_ADDRESS},
                           {"recipient": plan["new_canonical_address"]}):
                event = self._rehearsal_transfer(raw, receipt, staged, **kwargs)
                with self.assertRaises(PermissionError):
                    consensus.replay(raw, receipt, staged, [event])

    def test_consensus_rehearsal_rejects_noninteger_and_excessive_amounts(self):
        from blackchpok_ide import consensus_rehearsal as consensus
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", self.public):
            raw, receipt, staged = self._opening_fixture()
            for amount in (True, 0, -1, 1.5, 1_000_393):
                event = self._rehearsal_transfer(raw, receipt, staged, amount=amount)
                with self.assertRaises((ValueError, PermissionError)):
                    consensus.replay(raw, receipt, staged, [event])
            with self.assertRaises(ValueError):
                consensus.replay(raw, receipt, staged, [None]*(consensus.MAX_TRANSFERS+1))
            result = consensus.replay(raw, receipt, staged, [])
            self.assertEqual(result["sequence"], 0)
            self.assertEqual(result["opening_sha256"], result["last_transfer_sha256"])
            self.assertFalse(result["consensus_transition_implemented"])


if __name__ == "__main__":
    unittest.main()
