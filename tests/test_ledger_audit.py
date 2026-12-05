"""Historical ledger audit tests: no production credentials or ledger."""
from dataclasses import asdict, replace
import contextlib
import io
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import time
import unittest
from unittest.mock import patch

from blackchpok_ide import ledger_audit as audit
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


if __name__ == "__main__":
    unittest.main()
