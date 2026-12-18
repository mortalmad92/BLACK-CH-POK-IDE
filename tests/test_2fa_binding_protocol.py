"""Versioned binding protocol tests; synthetic wallets and ledgers only."""
from dataclasses import asdict, replace
import hashlib
from pathlib import Path
from tempfile import TemporaryDirectory
import time
import unittest
from unittest.mock import patch

from blackchpok_ide import swarm_mesh as mesh


class BindingProtocolTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.chain = mesh.BlackChpokChain(data_dir=Path(tmp.name), isolated=True)
        self.commitment = hashlib.sha256(
            f"CHPOK_2FA_COMMIT:{self.chain.totp_secret}".encode()).hexdigest()

    def block(self, previous, commitment=None, version=2):
        commitment = self.commitment if commitment is None else commitment
        fp = ("2FA_COMMIT_V2:" if version == 2 else "2FA_COMMIT:") + commitment
        idx, ts = previous.index + 1, time.time()
        sender, recipient = self.chain.address, "CHPOK_2FA_BIND"
        msg = mesh._2fa_binding_signature_message(idx, previous.block_hash, sender, fp)
        sig = f"ed25519:{self.chain.public_key_hex}:{mesh.sign_ed25519_message(self.chain.private_key_hex, msg)}"
        bh = self.chain._compute_hash(idx, ts, previous.block_hash, sender, recipient,
                                      0.0, 0.0, 0.0, fp, 0, sig)
        return mesh.ChpokBlock(idx, ts, previous.block_hash, sender, recipient,
                               0.0, 0.0, 0.0, fp, 0, sig, bh)

    def rehash(self, block, **changes):
        b = replace(block, **changes)
        return replace(b, block_hash=self.chain._compute_hash(
            b.index, b.timestamp, b.prev_hash, b.sender, b.recipient,
            b.amount_chpok, b.fee_treasury, b.burned_chpok,
            b.gpu_fingerprint, b.tokens_computed, b.signature))

    def reward(self, previous, amount=0.001):
        # Every test has a fresh disposable signer, not a reserved simulation
        # identity whose existing exclusion would hide the admission gap.
        index, timestamp = previous.index + 1, time.time()
        recipient = self.chain.address
        message = f"POI:{index}:{previous.block_hash}:{recipient}:{amount}:0.0:0.0:100"
        signature = (f"ed25519:{self.chain.public_key_hex}:"
                     f"{mesh.sign_ed25519_message(self.chain.private_key_hex, message)}")
        fingerprint = "synthetic-gpu|ALLOC:100%"
        block_hash = self.chain._compute_hash(index, timestamp, previous.block_hash,
            "COINBASE_POI", recipient, amount, 0.0, 0.0, fingerprint, 100, signature)
        block = mesh.ChpokBlock(index, timestamp, previous.block_hash,
            "COINBASE_POI", recipient, amount, 0.0, 0.0, fingerprint, 100,
            signature, block_hash)
        self.assertFalse(mesh.is_simulation_client_block(block))
        return block

    def test_new_binding_signature_covers_commitment(self):
        code = mesh.compute_totp_code(self.chain.totp_secret)
        self.assertTrue(self.chain.confirm_2fa_binding(code))
        b = self.chain.blocks[-1]
        self.assertEqual(b.gpu_fingerprint, "2FA_COMMIT_V2:" + self.commitment)
        self.assertEqual(self.chain.get_onchain_2fa_commitment(), self.commitment)
        self.assertEqual(self.chain.validate_ledger_security(self.chain.blocks), (True, "OK"))
        tampered = self.rehash(b, gpu_fingerprint="2FA_COMMIT_V2:" + "f"*64)
        candidate = self.chain.blocks[:-1] + [tampered]
        self.assertTrue(self.chain.verify_chain(candidate))
        self.assertFalse(self.chain.validate_ledger_security(candidate)[0])

    def test_historical_legacy_binding_and_same_commitment_upgrade(self):
        old = self.block(self.chain.blocks[-1], version=1)
        candidate = self.chain.blocks + [old]
        self.assertEqual(self.chain.validate_ledger_security(candidate), (True, "OK"))
        self.chain._save_chain(candidate)
        self.chain.blocks = candidate
        self.assertTrue(self.chain.confirm_2fa_binding(mesh.compute_totp_code(self.chain.totp_secret)))
        self.assertEqual(len(self.chain.blocks), 3)
        self.assertEqual(self.chain.get_onchain_2fa_commitment(), self.commitment)
        self.assertEqual(self.chain.validate_ledger_security(self.chain.blocks), (True, "OK"))
        self.assertTrue(self.chain.confirm_2fa_binding(mesh.compute_totp_code(self.chain.totp_secret)))
        self.assertEqual(len(self.chain.blocks), 3)

    def test_v2_downgrade_and_replacement_refused_even_with_valid_signatures(self):
        first = self.block(self.chain.blocks[-1])
        for bad in (self.block(first, version=1), self.block(first, commitment="a"*64)):
            self.assertFalse(self.chain.validate_ledger_security(self.chain.blocks + [first, bad])[0])

    def test_malformed_binding_and_nonzero_fields_refused(self):
        first = self.block(self.chain.blocks[-1])
        for bad in (self.rehash(first, gpu_fingerprint="2FA_COMMIT_V2:bad"),
                    self.rehash(first, amount_chpok=1.0),
                    self.rehash(first, tokens_computed=1),
                    self.rehash(first, signature=first.signature + "|2FA:abc")):
            self.assertFalse(self.chain.validate_ledger_security(self.chain.blocks + [bad])[0])

    def test_local_rebinding_rejected_before_any_ledger_write(self):
        first = self.block(self.chain.blocks[-1])
        self.chain.blocks.append(first)
        self.chain.totp_secret = mesh.generate_totp_secret()
        with patch.object(self.chain, "_save_chain") as save:
            with self.assertRaises(PermissionError):
                self.chain.confirm_2fa_binding(mesh.compute_totp_code(self.chain.totp_secret))
            save.assert_not_called()

    def test_external_append_refuses_tampered_commitment(self):
        first = self.block(self.chain.blocks[-1])
        tampered = self.rehash(first, gpu_fingerprint="2FA_COMMIT_V2:" + "b"*64)
        self.assertFalse(self.chain.accept_external_block(asdict(tampered)))
        self.assertTrue(self.chain.accept_external_block(asdict(first)))

    def test_live_external_reward_refused_before_append_or_chain_publication(self):
        reward = self.reward(self.chain.blocks[-1])
        self.chain._isolated = False
        candidate = self.chain.blocks + [reward]
        self.assertEqual(self.chain.validate_ledger_security(candidate), (True, "OK"))
        before, raw = list(self.chain.blocks), self.chain.chain_path.read_bytes()
        with patch.object(self.chain, "_save_chain") as save:
            self.assertFalse(self.chain.accept_external_block(asdict(reward)))
            self.assertFalse(self.chain.accept_external_chain(candidate))
            save.assert_not_called()
        self.assertEqual(self.chain.blocks, before)
        self.assertEqual(self.chain.chain_path.read_bytes(), raw)

    def test_live_chain_cannot_replace_existing_reward_with_valid_new_reward(self):
        genesis = self.chain.blocks[0]
        observed = self.reward(genesis)
        self.assertTrue(self.chain.accept_external_block(asdict(observed)))
        replacement = self.reward(genesis, amount=0.002)
        candidate = [genesis, replacement, self.block(replacement)]
        self.chain._isolated = False
        self.assertEqual(self.chain.validate_ledger_security(candidate), (True, "OK"))
        before, raw = list(self.chain.blocks), self.chain.chain_path.read_bytes()
        with patch.object(self.chain, "_save_chain") as save:
            self.assertFalse(self.chain.accept_external_chain(candidate))
            save.assert_not_called()
        self.assertEqual(self.chain.blocks, before)
        self.assertEqual(self.chain.chain_path.read_bytes(), raw)

    def test_live_existing_reward_repeat_and_binding_extensions_preserved(self):
        reward = self.reward(self.chain.blocks[-1])
        self.assertTrue(self.chain.accept_external_block(asdict(reward)))
        self.chain._isolated = False
        self.assertEqual(self.chain.validate_ledger_security(self.chain.blocks), (True, "OK"))
        raw = self.chain.chain_path.read_bytes()
        with patch.object(self.chain, "_save_chain") as save:
            self.assertTrue(self.chain.accept_external_block(asdict(reward)))
            save.assert_not_called()
        self.assertEqual(self.chain.chain_path.read_bytes(), raw)
        first = self.block(reward)
        self.assertTrue(self.chain.accept_external_block(asdict(first)))
        later = self.block(first)
        candidate = self.chain.blocks + [later]
        self.assertTrue(self.chain.accept_external_chain(candidate))
        self.assertEqual(self.chain.blocks, candidate)
        reopened = mesh.BlackChpokChain(data_dir=self.chain.chain_path.parent, isolated=True)
        reopened._isolated = False
        self.assertEqual(reopened.blocks, candidate)
        self.assertEqual(reopened.validate_ledger_security(reopened.blocks), (True, "OK"))

    def test_isolated_external_rewards_remain_accepted_and_durable(self):
        first = self.reward(self.chain.blocks[-1])
        self.assertTrue(self.chain.accept_external_block(asdict(first)))
        second = self.reward(first)
        candidate = self.chain.blocks + [second]
        self.assertTrue(self.chain.accept_external_chain(candidate))
        reopened = mesh.BlackChpokChain(data_dir=self.chain.chain_path.parent, isolated=True)
        self.assertEqual(reopened.blocks, candidate)
        self.assertEqual(reopened.validate_ledger_security(reopened.blocks), (True, "OK"))

    def test_live_loopback_relay_refuses_new_reward_but_acknowledges_repeat(self):
        import http.client
        import json
        from types import SimpleNamespace
        from blackchpok_ide import swarm_p2p
        observed = self.reward(self.chain.blocks[-1])
        self.assertTrue(self.chain.accept_external_block(asdict(observed)))
        new_reward = self.reward(observed)
        self.chain._isolated = False
        self.assertEqual(self.chain.validate_ledger_security(
            self.chain.blocks + [new_reward]), (True, "OK"))
        before, raw = list(self.chain.blocks), self.chain.chain_path.read_bytes()
        node = SimpleNamespace(chain=self.chain, verification=SimpleNamespace(eligible=False))
        engine = swarm_p2p.SwarmP2PEngine(node, port=0, relay_only=True)
        self.assertTrue(engine.start())
        try:
            with patch.object(self.chain, "_save_chain") as save:
                for block, expected in ((new_reward, 400), (observed, 200)):
                    with self.subTest(expected=expected):
                        connection = http.client.HTTPConnection("127.0.0.1", engine.port, timeout=5)
                        try:
                            connection.request("POST", "/swarm/tx",
                                body=json.dumps({"block": asdict(block)}),
                                headers={"Content-Type": "application/json"})
                            response = connection.getresponse()
                            self.assertEqual(response.status, expected)
                            payload = json.loads(response.read(4096))
                            self.assertEqual(payload.get("ok", False), expected == 200)
                        finally:
                            connection.close()
                save.assert_not_called()
        finally:
            engine.stop()
        self.assertEqual(self.chain.blocks, before)
        self.assertEqual(self.chain.chain_path.read_bytes(), raw)

    def test_legacy_to_v2_cannot_silently_replace_commitment(self):
        old = self.block(self.chain.blocks[-1], version=1)
        new = self.block(old, commitment="a"*64)
        self.assertFalse(self.chain.validate_ledger_security(self.chain.blocks + [old, new])[0])


    def test_longer_fork_cannot_remove_observed_v2_binding(self):
        genesis = self.chain.blocks[0]
        first = self.block(genesis)
        self.assertTrue(self.chain.accept_external_block(asdict(first)))
        alternative = self.block(genesis, version=1)
        later = self.block(alternative, version=1)
        candidate = [genesis, alternative, later]
        self.assertEqual(self.chain.validate_ledger_security(candidate), (True, "OK"))
        before = self.chain.chain_path.read_bytes()
        self.assertFalse(self.chain.accept_external_chain(candidate))
        self.assertEqual(self.chain.blocks, [genesis, first])
        self.assertEqual(self.chain.chain_path.read_bytes(), before)

    def test_longer_fork_cannot_substitute_different_valid_v2_binding(self):
        genesis = self.chain.blocks[0]
        first = self.block(genesis)
        self.assertTrue(self.chain.accept_external_block(asdict(first)))
        alternative = self.block(genesis, commitment="a"*64)
        later = self.block(alternative, commitment="a"*64)
        candidate = [genesis, alternative, later]
        self.assertEqual(self.chain.validate_ledger_security(candidate), (True, "OK"))
        self.assertFalse(self.chain.accept_external_chain(candidate))
        self.assertEqual(self.chain.blocks[-1], first)

    def test_longer_chain_preserving_binding_anchor_is_accepted(self):
        first = self.block(self.chain.blocks[0])
        self.assertTrue(self.chain.accept_external_block(asdict(first)))
        later = self.block(first)
        candidate = self.chain.blocks + [later]
        self.assertTrue(self.chain.accept_external_chain(candidate))
        self.assertEqual(self.chain.blocks, candidate)
        reopened = mesh.BlackChpokChain(data_dir=self.chain.chain_path.parent, isolated=True)
        self.assertEqual(reopened.blocks, candidate)
        self.assertEqual(reopened.get_onchain_2fa_commitment(), self.commitment)

    def test_external_chain_does_not_bypass_existing_finality(self):
        genesis = self.chain.blocks[0]
        old = self.block(genesis, version=1)
        self.assertTrue(self.chain.accept_external_block(asdict(old)))
        self.chain.fork_consensus.finalized_hash = old.block_hash
        alternative = self.block(genesis, commitment="b"*64, version=1)
        later = self.block(alternative, commitment="b"*64, version=1)
        self.assertFalse(self.chain.accept_external_chain([genesis, alternative, later]))
        self.assertEqual(self.chain.blocks[-1], old)

    def test_external_chain_validation_occurs_under_ledger_lock(self):
        first = self.block(self.chain.blocks[0])
        original = self.chain.validate_ledger_security
        def audited(candidate):
            self.assertTrue(self.chain._lock.locked())
            return original(candidate)
        with patch.object(self.chain, "validate_ledger_security", side_effect=audited):
            self.assertTrue(self.chain.accept_external_chain(self.chain.blocks + [first]))


    def test_simulation_identity_is_a_matching_ed25519_pair(self):
        signature = mesh.sign_ed25519_message(mesh.TEST_SIMULATION_CLIENT_PRIVKEY,
                                             "synthetic simulation identity")
        self.assertTrue(mesh.verify_ed25519_signature(mesh.TEST_SIMULATION_CLIENT_PUBKEY,
                        "synthetic simulation identity", signature))
        self.assertEqual(mesh.TEST_SIMULATION_CLIENT_ADDRESS,
                         mesh.address_from_pubkey(mesh.TEST_SIMULATION_CLIENT_PUBKEY))
        self.assertEqual(len(mesh.TEST_SIMULATION_CLIENT_ADDRESSES), 3)
        self.assertEqual(len(mesh.TEST_SIMULATION_ADDRESSES), 6)
        worker_sig = mesh.sign_ed25519_message(mesh.TEST_SIMULATION_WORKER_PRIVKEY, "worker fixture")
        self.assertTrue(mesh.verify_ed25519_signature(mesh.TEST_SIMULATION_WORKER_PUBKEY, "worker fixture", worker_sig))

    def test_isolated_simulation_poi_is_valid_but_live_import_is_denied(self):
        self.chain.address = mesh.TEST_SIMULATION_CLIENT_ADDRESS
        self.chain.private_key_hex = mesh.TEST_SIMULATION_CLIENT_PRIVKEY
        self.chain.public_key_hex = mesh.TEST_SIMULATION_CLIENT_PUBKEY
        self.chain.mint_inference_block("synthetic-gpu", 100)
        self.assertEqual(self.chain.validate_ledger_security(self.chain.blocks), (True, "OK"))
        self.chain._isolated = False
        self.assertFalse(self.chain.validate_ledger_security(self.chain.blocks)[0])
        self.assertTrue(mesh.is_simulation_client_block(self.chain.blocks[-1]))

    def test_all_reserved_simulation_aliases_are_denied_on_live_ledger(self):
        private, public = mesh.generate_ed25519_keypair("synthetic owner for reserved-address test")
        genesis = self.chain.blocks[0]
        with patch.object(mesh, "OWNER_PUBLIC_KEY_HEX", public):
            for address in mesh.TEST_SIMULATION_ADDRESSES:
                with self.subTest(address=address):
                    message = f"TX:1:{genesis.block_hash}:OWNER_MINT:{address}:1.0:0.0:0.0"
                    signature = f"owner_ed25519:{public}:{mesh.sign_ed25519_message(private, message)}"
                    block = self.rehash(self.block(genesis), sender="OWNER_MINT",
                        recipient=address, amount_chpok=1.0, gpu_fingerprint="fixture",
                        signature=signature)
                    self.chain._isolated = True
                    self.assertEqual(self.chain.validate_ledger_security([genesis, block]), (True, "OK"))
                    self.chain._isolated = False
                    self.assertFalse(self.chain.validate_ledger_security([genesis, block])[0])
                    self.assertFalse(self.chain.accept_external_block(asdict(block)))
        self.assertEqual(self.chain.blocks, [genesis])

    def test_local_poi_failed_audit_never_writes_or_appends(self):
        before = list(self.chain.blocks)
        raw = self.chain.chain_path.read_bytes()
        with patch.object(self.chain, "validate_ledger_security",
                          return_value=(False, "synthetic refusal")), patch.object(
                              self.chain, "_save_chain") as save:
            with self.assertRaises(PermissionError):
                self.chain.mint_inference_block("synthetic-gpu", 100)
            save.assert_not_called()
        self.assertEqual(self.chain.blocks, before)
        self.assertEqual(self.chain.chain_path.read_bytes(), raw)

    def test_local_poi_failed_publication_does_not_append_in_memory(self):
        before = list(self.chain.blocks)
        raw = self.chain.chain_path.read_bytes()
        with patch.object(self.chain, "_save_chain", side_effect=OSError("synthetic write failure")):
            with self.assertRaises(OSError):
                self.chain.mint_inference_block("synthetic-gpu", 100)
        self.assertEqual(self.chain.blocks, before)
        self.assertEqual(self.chain.chain_path.read_bytes(), raw)


    def test_malformed_recipient_cannot_be_signed_or_saved(self):
        self.chain.mint_inference_block("synthetic-gpu", 1000)
        code = mesh.compute_totp_code(self.chain.totp_secret)
        self.assertTrue(self.chain.confirm_2fa_binding(code))
        before = list(self.chain.blocks)
        with patch.object(self.chain, "_save_chain") as save:
            for address in ("chpok1", "chpok1not-a-wallet", "chpok1" + "g"*38):
                with self.subTest(address=address), self.assertRaisesRegex(ValueError, "Canonical"):
                    self.chain.transfer(recipient=address, amount=0.001, totp_code=code)
            save.assert_not_called()
        self.assertEqual(self.chain.blocks, before)

    def test_peer_sync_timeout_and_equal_height_conflict_are_not_success(self):
        import io
        import json
        from types import SimpleNamespace
        from blackchpok_ide import swarm_p2p
        peer = "http://127.0.0.1:39999"
        engine = SimpleNamespace(node=SimpleNamespace(chain=self.chain),
            peers={peer: {"url": peer}}, legacy_fixture_inference_available=lambda: True,
            _allow_peer_subnet=lambda _: True)
        with patch.object(swarm_p2p.urllib.request, "urlopen", side_effect=OSError("offline")):
            self.assertFalse(swarm_p2p.SwarmP2PEngine.sync_with_peer(engine, peer))
        valid = [asdict(block) for block in self.chain.blocks]
        conflict = [dict(block) for block in valid]
        conflict[-1]["block_hash"] = "a"*64
        for blocks, expected in ((conflict, False), (valid, True)):
            with self.subTest(expected=expected), patch.object(swarm_p2p.urllib.request, "urlopen",
                side_effect=[io.BytesIO(b"{}"), io.BytesIO(json.dumps({"blocks": blocks}).encode())]), patch.object(
                    self.chain, "accept_external_chain") as accept:
                self.assertIs(swarm_p2p.SwarmP2PEngine.sync_with_peer(engine, peer), expected)
                accept.assert_not_called()

    def test_unbound_member_transfer_refused_even_with_valid_code(self):
        self.chain.mint_inference_block("synthetic-gpu", 1000)
        before = list(self.chain.blocks)
        raw = self.chain.chain_path.read_bytes()
        with patch.object(self.chain, "_save_chain") as save:
            with self.assertRaisesRegex(PermissionError, "Bind Google Authenticator"):
                self.chain.transfer(recipient="chpok1"+"a"*38, amount=0.001,
                                    totp_code=mesh.compute_totp_code(self.chain.totp_secret))
            save.assert_not_called()
        self.assertEqual(self.chain.blocks, before)
        self.assertEqual(self.chain.chain_path.read_bytes(), raw)

    def test_bound_member_transfer_requires_fresh_code_even_without_cabinet_lock(self):
        self.chain.mint_inference_block("synthetic-gpu", 1000)
        code = mesh.compute_totp_code(self.chain.totp_secret)
        self.assertTrue(self.chain.confirm_2fa_binding(code))
        self.chain.save_2fa_settings(auto_lock_minutes=0, chat_require_2fa=False)
        before = list(self.chain.blocks)
        with patch.object(self.chain, "_save_chain") as save:
            with self.assertRaises(PermissionError):
                self.chain.transfer(recipient="chpok1"+"a"*38, amount=0.001)
            wrong = "000000" if code != "000000" else "111111"
            with patch.object(mesh, "verify_totp_code", return_value=False):
                with self.assertRaises((PermissionError, ValueError)):
                    self.chain.transfer(recipient="chpok1"+"a"*38, amount=0.001, totp_code=wrong)
            save.assert_not_called()
        self.assertEqual(self.chain.blocks, before)

    def test_member_transfer_is_audited_before_writing(self):
        self.chain.mint_inference_block("synthetic-gpu", 1000)
        self.assertTrue(self.chain.confirm_2fa_binding(mesh.compute_totp_code(self.chain.totp_secret)))
        before = list(self.chain.blocks)
        raw = self.chain.chain_path.read_bytes()
        recipient = "chpok1" + "a"*38
        with patch.object(self.chain, "validate_ledger_security",
                          return_value=(False, "synthetic refusal")), patch.object(
                              self.chain, "_save_chain") as save:
            with self.assertRaisesRegex(ValueError, "synthetic refusal"):
                self.chain.transfer(recipient=recipient, amount=0.001, totp_code=mesh.compute_totp_code(self.chain.totp_secret))
            save.assert_not_called()
        self.assertEqual(self.chain.blocks, before)
        self.assertEqual(self.chain.chain_path.read_bytes(), raw)
        self.chain.transfer(recipient=recipient, amount=0.001, totp_code=mesh.compute_totp_code(self.chain.totp_secret))
        self.assertEqual(self.chain.validate_ledger_security(self.chain.blocks), (True, "OK"))

    def test_member_transfer_never_selects_owner_treasury(self):
        self.chain.mint_inference_block("synthetic-gpu", 1000)
        self.assertTrue(self.chain.confirm_2fa_binding(mesh.compute_totp_code(self.chain.totp_secret)))
        with patch.object(self.chain, "is_owner", return_value=True), patch.object(
                self.chain, "_sign_owner_block", side_effect=AssertionError("implicit owner signing")):
            block = self.chain.transfer(recipient="chpok1"+"c"*38, amount=0.001, totp_code=mesh.compute_totp_code(self.chain.totp_secret))
            self.assertEqual(block.sender, self.chain.address)
            chat = self.chain.post_chat_message("Synthetic member message")
            self.assertEqual(chat.sender, self.chain.address)

    def test_explicit_treasury_route_denies_member(self):
        before = list(self.chain.blocks)
        with self.assertRaises(PermissionError):
            self.chain.transfer(recipient="chpok1"+"c"*38, amount=0.001, owner_treasury=True)
        self.assertEqual(self.chain.blocks, before)

    def test_member_transfer_write_failure_preserves_previous_state(self):
        self.chain.mint_inference_block("synthetic-gpu", 1000)
        self.assertTrue(self.chain.confirm_2fa_binding(mesh.compute_totp_code(self.chain.totp_secret)))
        before = list(self.chain.blocks)
        raw = self.chain.chain_path.read_bytes()
        with patch.object(self.chain, "_save_chain", side_effect=OSError("fixture failure")):
            with self.assertRaises(OSError):
                self.chain.transfer(recipient="chpok1"+"b"*38, amount=0.001, totp_code=mesh.compute_totp_code(self.chain.totp_secret))
        self.assertEqual(self.chain.blocks, before)
        self.assertEqual(self.chain.chain_path.read_bytes(), raw)

    def test_chat_candidate_is_audited_and_failure_does_not_append(self):
        self.chain.mint_inference_block("synthetic-gpu", 1000)
        before = list(self.chain.blocks)
        raw = self.chain.chain_path.read_bytes()
        with patch.object(self.chain, "validate_ledger_security",
                          return_value=(False, "synthetic refusal")), patch.object(
                              self.chain, "_save_chain") as save:
            with self.assertRaisesRegex(PermissionError, "synthetic refusal"):
                self.chain.post_chat_message("Synthetic message")
            save.assert_not_called()
        with patch.object(self.chain, "_save_chain", side_effect=OSError("fixture failure")):
            with self.assertRaises(OSError):
                self.chain.post_chat_message("Synthetic message")
        self.assertEqual(self.chain.blocks, before)
        self.assertEqual(self.chain.chain_path.read_bytes(), raw)
        self.chain.post_chat_message("Synthetic message")
        self.assertEqual(self.chain.validate_ledger_security(self.chain.blocks), (True, "OK"))

    def test_live_unaudited_history_cannot_be_replaced_by_longer_valid_fork(self):
        genesis = self.chain.blocks[0]
        invalid = self.rehash(self.block(genesis), signature="a"*64)
        self.chain._save_chain([genesis, invalid])
        self.chain._isolated = False
        first = self.block(genesis)
        later = self.block(first)
        candidate = [genesis, first, later]
        self.assertEqual(self.chain.validate_ledger_security(candidate), (True, "OK"))
        raw = self.chain.chain_path.read_bytes()
        self.assertFalse(self.chain.accept_external_chain(candidate))
        self.assertEqual(self.chain.blocks, [genesis, invalid])
        self.assertEqual(self.chain.chain_path.read_bytes(), raw)

    def test_live_longer_valid_fork_cannot_replace_legacy_observed_history(self):
        genesis = self.chain.blocks[0]
        first = self.block(genesis, version=1)
        self.assertTrue(self.chain.accept_external_block(asdict(first)))
        alternative = self.block(genesis, version=1, commitment="b"*64)
        later = self.block(alternative, version=1, commitment="b"*64)
        candidate = [genesis, alternative, later]
        self.assertEqual(self.chain.validate_ledger_security(candidate), (True, "OK"))
        self.chain._isolated = False
        raw = self.chain.chain_path.read_bytes()
        with patch.object(self.chain, "_save_chain") as save:
            self.assertFalse(self.chain.accept_external_chain(candidate))
            save.assert_not_called()
        self.assertEqual(self.chain.blocks, [genesis, first])
        self.assertEqual(self.chain.chain_path.read_bytes(), raw)

    def test_successful_live_extension_is_not_blocked_by_history_guard(self):
        self.chain._isolated = False
        first = self.block(self.chain.blocks[0])
        self.assertTrue(self.chain.accept_external_chain(self.chain.blocks + [first]))
        self.assertEqual(self.chain.blocks[-1], first)

    def test_post_commit_cache_failure_retains_committed_memory_and_blocks_writes(self):
        import json
        with patch.object(self.chain.replay_guard, "register_blockhash",
                          side_effect=RuntimeError("synthetic cache failure")):
            with self.assertRaisesRegex(RuntimeError, "Ledger saved"):
                self.chain.mint_inference_block("synthetic-gpu", 100)
        raw = self.chain.chain_path.read_bytes()
        self.assertEqual(json.loads(raw), [asdict(b) for b in self.chain.blocks])
        self.assertEqual(len(self.chain.blocks), 2)
        self.assertTrue(self.chain._ledger_recovery_required)
        with self.assertRaisesRegex(PermissionError, "restart and reconciliation"):
            self.chain.mint_inference_block("synthetic-gpu", 100)
        self.assertEqual(self.chain.chain_path.read_bytes(), raw)
        reopened = mesh.BlackChpokChain(data_dir=self.chain.chain_path.parent, isolated=True)
        self.assertEqual(reopened.blocks, self.chain.blocks)
        self.assertEqual(reopened.validate_ledger_security(reopened.blocks), (True, "OK"))


    def test_standalone_relay_is_loopback_only_without_gpu_or_discovery(self):
        import json
        import urllib.request
        import urllib.error
        from types import SimpleNamespace
        from blackchpok_ide import swarm_p2p
        node = SimpleNamespace(chain=self.chain, verification=SimpleNamespace(eligible=False),
            status_dict=lambda: {"eligible": False, "gpu": "", "vram_gb": 0,
                                 "totp_secret": "synthetic secret", "totp_uri": "synthetic URI",
                                 "google_email": "synthetic email"})
        engine = swarm_p2p.SwarmP2PEngine(node, port=0, relay_only=True,
                                         infer_callback=lambda *_: "must not run")
        self.assertTrue(engine.disable_background_discovery)
        self.assertIsNone(engine.infer_callback)
        self.assertFalse(engine.add_peer("http://127.0.0.1:1"))
        with patch.object(mesh, "verify_node_runtime_requirements", return_value=(True, [])):
            self.assertTrue(engine.start())
            try:
                self.assertEqual(engine._server.server_address[0], "127.0.0.1")
                from blackchpok_ide.chain_client import read_chain_health
                health = read_chain_health(engine.port)
                self.assertEqual(health["status"], "RUNNING")
                self.assertEqual(health["mode"], "LOCAL_RELAY")
                self.assertEqual(health["audit"]["status"], "PASS")
                self.assertFalse(health["authenticated"])
                self.chain._ledger_recovery_required = True
                health = read_chain_health(engine.port)
                self.assertEqual(health["audit"]["code"], "RECOVERY_REQUIRED")
                self.chain._ledger_recovery_required = False
                root = f"http://127.0.0.1:{engine.port}"
                with urllib.request.urlopen(root + "/swarm/status", timeout=5) as response:
                    status = json.load(response)
                self.assertTrue(status["relay_only"])
                for key in ("totp_secret", "totp_uri", "google_email"):
                    self.assertNotIn(key, status)
                with urllib.request.urlopen(root + "/swarm/chain", timeout=5) as response:
                    self.assertEqual(json.load(response)["blocks"], [asdict(b) for b in self.chain.blocks])
                for path, code in (("/swarm/infer", 503), ("/swarm/announce", 403)):
                    request = urllib.request.Request(root + path, data=b"{}", method="POST",
                                                    headers={"Content-Type": "application/json"})
                    with self.assertRaises(urllib.error.HTTPError) as error:
                        urllib.request.urlopen(request, timeout=5)
                    self.assertEqual(error.exception.code, code)
                first = self.block(self.chain.blocks[-1])
                request = urllib.request.Request(root + "/swarm/tx",
                    data=json.dumps({"block": asdict(first)}).encode(), method="POST",
                    headers={"Content-Type": "application/json"})
                with urllib.request.urlopen(request, timeout=5) as response:
                    self.assertTrue(json.load(response)["ok"])
                self.assertEqual(self.chain.blocks[-1], first)
            finally:
                engine.stop()


    def test_authenticated_relay_session_is_bound_and_retired(self):
        from contextlib import contextmanager
        from types import SimpleNamespace
        from blackchpok_ide import swarm_p2p, chain_control as control
        key = b"k"*32
        retired = []
        @contextmanager
        def native(port):
            self.assertGreater(port, 0)
            try:
                yield key
            finally:
                retired.append(port)
        node = SimpleNamespace(chain=self.chain, verification=SimpleNamespace(eligible=False))
        engine = swarm_p2p.SwarmP2PEngine(node, port=0, relay_only=True,
                                         authenticated_control=True)
        with patch.object(control, "native_session", side_effect=native):
            self.assertTrue(engine.start())
            try:
                self.assertTrue(engine.is_running())
                with patch.object(control, "load_session", return_value=key):
                    report = control.secure_status(engine.port)
                self.assertTrue(report["authenticated"])
                self.assertEqual(report["mode"], "LOCAL_RELAY")
                self.assertFalse(report["wallet_operations_authorized"])
                with patch.object(control, "load_session", return_value=b"x"*32):
                    self.assertEqual(control.secure_status(engine.port)["status"], "UNAVAILABLE")
            finally:
                engine.stop()
        self.assertEqual(retired, [engine.port])
        self.assertFalse(engine.is_running())
        self.assertIsNone(engine._control_session)

    def test_authenticated_relay_native_failure_releases_listener(self):
        from contextlib import contextmanager
        from types import SimpleNamespace
        from blackchpok_ide import swarm_p2p, chain_control as control
        @contextmanager
        def native(port):
            raise RuntimeError("synthetic credential store failure")
            yield
        node = SimpleNamespace(chain=self.chain, verification=SimpleNamespace(eligible=False))
        engine = swarm_p2p.SwarmP2PEngine(node, port=0, relay_only=True,
                                         authenticated_control=True)
        with patch.object(control, "native_session", side_effect=native):
            self.assertFalse(engine.start())
        self.assertIsNone(engine._server)
        self.assertFalse(engine.is_running())
        replacement = swarm_p2p.SwarmP2PEngine(node, port=engine.port, relay_only=True)
        self.assertTrue(replacement.start())
        replacement.stop()

    def test_relay_bind_conflict_does_not_rotate_native_credentials(self):
        from types import SimpleNamespace
        from blackchpok_ide import swarm_p2p, chain_control as control
        node = SimpleNamespace(chain=self.chain, verification=SimpleNamespace(eligible=False))
        with patch.object(swarm_p2p.random, "randint", side_effect=AssertionError("random port")):
            first = swarm_p2p.SwarmP2PEngine(node, port=0, relay_only=True)
            self.assertEqual(first.port, 0)
            self.assertTrue(first.start())
        try:
            self.assertGreater(first.port, 0)
            self.assertEqual(first.port, first._server.socket.getsockname()[1])
            second = swarm_p2p.SwarmP2PEngine(node, port=first.port, relay_only=True,
                                             authenticated_control=True)
            with patch.object(control, "native_session") as native:
                self.assertFalse(second.start())
                native.assert_not_called()
        finally:
            first.stop()


    def test_unexpected_disk_edit_blocks_publication_without_overwriting(self):
        before = list(self.chain.blocks)
        edited = self.chain.chain_path.read_bytes() + b"\n"
        self.chain.chain_path.write_bytes(edited)
        with self.assertRaisesRegex(PermissionError, "changed on disk"):
            self.chain.mint_inference_block("synthetic-gpu", 100)
        self.assertEqual(self.chain.chain_path.read_bytes(), edited)
        self.assertEqual(self.chain.blocks, before)
        with self.assertRaises((ValueError, PermissionError)):
            self.chain._load_or_init_chain()
        self.assertEqual(self.chain.chain_path.read_bytes(), edited)

    def test_missing_ledger_never_recreates_genesis_with_existing_wallet(self):
        wallet = self.chain.wallet_path.read_bytes()
        self.chain.chain_path.unlink()
        with self.assertRaises(OSError):
            self.chain.mint_inference_block("synthetic-gpu", 100)
        with self.assertRaises(PermissionError):
            self.chain._load_or_init_chain()
        with self.assertRaisesRegex(PermissionError, "original ledger"):
            mesh.BlackChpokChain(data_dir=self.chain.chain_path.parent, isolated=True)
        self.assertFalse(self.chain.chain_path.exists())
        self.assertEqual(self.chain.wallet_path.read_bytes(), wallet)

    def test_ledger_publication_rechecks_disk_after_temporary_flush(self):
        from blackchpok_ide import ledger_disk
        raw = self.chain.chain_path.read_bytes()
        before = list(self.chain.blocks)
        edited = raw + b"\n"
        real_fsync = ledger_disk.os.fsync
        def fsync_and_edit(fd):
            real_fsync(fd)
            self.chain.chain_path.write_bytes(edited)
        with patch.object(ledger_disk.os, "fsync", side_effect=fsync_and_edit):
            with self.assertRaisesRegex(PermissionError, "changed on disk"):
                self.chain.mint_inference_block("synthetic-gpu", 100)
        self.assertEqual(self.chain.blocks, before)
        self.assertEqual(self.chain.chain_path.read_bytes(), edited)
        self.assertEqual(list(self.chain.chain_path.parent.glob(".chpok-ledger-*")), [])

    def test_ledger_first_publication_does_not_replace_existing_file(self):
        from blackchpok_ide import ledger_disk
        raw = self.chain.chain_path.read_bytes()
        with self.assertRaises(PermissionError):
            ledger_disk.publish(self.chain.chain_path, raw, None)
        self.assertEqual(self.chain.chain_path.read_bytes(), raw)


if __name__ == "__main__":
    unittest.main()
