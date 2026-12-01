"""Red-Team Security & Tokenomics Audit Tests for BlackChpok Chain ($CHPOK)."""

from __future__ import annotations

import copy
import tempfile
import unittest
from pathlib import Path

from blackchpok_ide import swarm_mesh


class BlackChpokSecurityAuditTests(unittest.TestCase):
    def test_hard_cap_and_halving_math(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            chain._force_non_owner = True
            chain.address = swarm_mesh.address_from_pubkey(chain.public_key_hex)
            self.assertEqual(swarm_mesh.MAX_SUPPLY_CHPOK, 21_000_000.0)
            self.assertEqual(chain.effective_reward_rate(), 0.5)

            b1 = copy.deepcopy(chain.blocks[0])
            b1.index = 1
            b1.prev_hash = chain.blocks[-1].block_hash
            b1.amount_chpok = 2_100_000.0
            b1.fee_treasury = 0.0
            b1.burned_chpok = 0.0
            b1.signature = "sig_halving_1"
            chain.blocks.append(b1)
            self.assertEqual(chain.effective_reward_rate(), 0.25)

    def test_hard_cap_overflow_blocked(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            b_over = copy.deepcopy(chain.blocks[0])
            b_over.index = 1
            b_over.timestamp = chain.blocks[-1].timestamp + 1
            b_over.prev_hash = chain.blocks[-1].block_hash
            b_over.amount_chpok = 20_000_005.0
            b_over.fee_treasury = 0.0
            b_over.burned_chpok = 0.0
            b_over.signature = "sig_over_cap"
            b_over.block_hash = chain._compute_hash(
                b_over.index, b_over.timestamp, b_over.prev_hash, b_over.sender,
                b_over.recipient, b_over.amount_chpok, b_over.fee_treasury, b_over.burned_chpok,
                b_over.gpu_fingerprint, b_over.tokens_computed, b_over.signature,
            )
            ok, reason = chain.validate_ledger_security(chain.blocks + [b_over])
            self.assertFalse(ok)

    def test_double_spend_and_negative_exploit_blocked(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            chain.mint_inference_block("fp_gpu", 2000)
            with self.assertRaises(Exception):
                chain.transfer(recipient="chpok1attacker0000000000000000000000000000", amount=500.0)
            with self.assertRaises(Exception):
                chain.transfer(recipient="chpok1attacker0000000000000000000000000000", amount=-50.0)

    def test_replay_attack_and_pubkey_address_derivation(self) -> None:
        priv, pub = swarm_mesh.generate_ed25519_keypair("security_audit_wallet")
        derived = swarm_mesh.address_from_pubkey(pub)
        self.assertTrue(derived.startswith("chpok1"))
        self.assertEqual(len(derived), 44)

        with tempfile.TemporaryDirectory() as tmp:
            chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            blk = chain.mint_inference_block("fp_gpu", 1000)
            replay_blk = copy.deepcopy(blk)
            replay_blk.index = 2
            replay_blk.prev_hash = blk.block_hash
            replay_blk.block_hash = chain._compute_hash(
                replay_blk.index, replay_blk.timestamp, replay_blk.prev_hash, replay_blk.sender,
                replay_blk.recipient, replay_blk.amount_chpok, replay_blk.fee_treasury,
                replay_blk.burned_chpok, replay_blk.gpu_fingerprint, replay_blk.tokens_computed, replay_blk.signature,
            )
            ok_rep, _ = chain.validate_ledger_security(chain.blocks + [replay_blk])
            self.assertFalse(ok_rep)



    def test_governance_spoofing_blocked(self) -> None:
        attacker_priv, _ = swarm_mesh.generate_ed25519_keypair("attacker_fake_owner")
        forged_sig = swarm_mesh.sign_ed25519_message(attacker_priv, "SET_REWARD:99.0")
        self.assertFalse(swarm_mesh.verify_governance_command("SET_REWARD:99.0", forged_sig))

    def test_forged_inference_requester_rejected(self) -> None:
        import json, urllib.error, urllib.request
        from blackchpok_ide import swarm_p2p

        with tempfile.TemporaryDirectory() as tmp:
            hw = swarm_mesh.SwarmGpuVerification(
                eligible=True, vendor="NVIDIA", gpu_name="NVIDIA GeForce RTX 3060",
                vram_gb=12.0, backend="cuda", hw_fingerprint="fp_rtx3060", reason="OK",
            )
            node = swarm_mesh.GlobalNeuroMeshNode()
            node.chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            node.verification = hw
            node._running = True
            node._paused_for_user = False

            eng = swarm_p2p.SwarmP2PEngine(node, infer_callback=lambda p, _m: "OK")
            eng.disable_background_discovery = True
            self.assertTrue(eng.start())
            try:
                _, legit_pub = swarm_mesh.generate_ed25519_keypair("legit_user")
                attacker_priv, _ = swarm_mesh.generate_ed25519_keypair("attacker_user")
                legit_addr = swarm_mesh.address_from_pubkey(legit_pub)
                bad_sig = swarm_mesh.sign_ed25519_message(attacker_priv, f"INFER:{legit_addr}:hack")
                payload = json.dumps({
                    "prompt": "hack",
                    "requester": legit_addr,
                    "requester_pub_key": legit_pub,
                    "requester_sig": bad_sig,
                }).encode("utf-8")
                req = urllib.request.Request(
                    f"http://127.0.0.1:{eng.port}/swarm/infer",
                    data=payload,
                    method="POST",
                    headers={"Content-Type": "application/json"},
                )
                with self.assertRaises(urllib.error.HTTPError) as ctx:
                    urllib.request.urlopen(req, timeout=3.0)
                self.assertEqual(ctx.exception.code, 403)
            finally:
                eng.stop()



    def test_mainline_dht_bencode_and_compact_peers(self) -> None:
        import socket, struct
        from blackchpok_ide import dht_discovery

        raw = dht_discovery.bencode({"t": b"aa", "y": b"q", "q": b"ping", "v": 1, "arr": [1, "ok"]})
        dec, _ = dht_discovery.bdecode(raw)
        self.assertEqual(dec[b"q"], b"ping")
        self.assertEqual(dec[b"arr"], [1, b"ok"])

        compact = socket.inet_aton("8.8.8.8") + struct.pack("!H", 38901)
        self.assertEqual(dht_discovery.parse_compact_peers([compact]), ["http://" + ".".join(["8","8","8","8"]) + ":38901"])



    def test_stub_worker_and_wash_mining_blocked(self) -> None:
        # 1. ???????? ??????-???????? (200 ??????? ?? 1 ?? = 200 000 tok/s)
        ok_fast, r_fast = swarm_mesh.verify_proof_of_inference_work(
            prompt="Write code",
            response_text=" ".join(f"word{i}" for i in range(150)),
            tokens_computed=200,
            elapsed_sec=0.001,
        )
        self.assertFalse(ok_fast)
        self.assertIn("Implausible physical speed", r_fast)

        # 2. ????????????????? ???? ("spam spam spam...")
        ok_spam, r_spam = swarm_mesh.verify_proof_of_inference_work(
            prompt="Analyze architecture",
            response_text="spam " * 40,
            tokens_computed=40,
            elapsed_sec=1.5,
        )
        self.assertFalse(ok_spam)
        self.assertIn("Low-entropy", r_spam)

        # 3. ?????????????? (Wash Mining: ??? ????? ????????)
        ok_wash, r_wash = swarm_mesh.verify_proof_of_inference_work(
            prompt="Explain consensus",
            response_text="This is a valid distinct technical explanation of consensus.",
            tokens_computed=12,
            elapsed_sec=0.5,
            requester_addr="chpok1samewallet0000000000000000000000000000",
            worker_addr="chpok1samewallet0000000000000000000000000000",
        )
        self.assertFalse(ok_wash)
        self.assertIn("Wash mining blocked", r_wash)

        # 4. ????? ?????? GPU (15 ??????? ?? 0.4 ??? = 37.5 tok/s, ????? ??????)
        ok_legit, r_legit = swarm_mesh.verify_proof_of_inference_work(
            prompt="Explain consensus",
            response_text="Ed25519 deterministic signatures ensure verifiable block integrity.",
            tokens_computed=15,
            elapsed_sec=0.4,
            requester_addr="chpok1requester0000000000000000000000000000",
            worker_addr="chpok1worker0000000000000000000000000000000",
        )
        self.assertTrue(ok_legit, r_legit)



    def test_adaptive_telemetry_rtx3060_and_anti_poisoning(self) -> None:
        tel = swarm_mesh.GLOBAL_TPS_TELEMETRY
        tel._samples.clear()
        self.assertIsNone(tel.median_tps(12.0))
        self.assertEqual(tel.dynamic_max_tps(12.0), swarm_mesh.MAX_PHYSICAL_TPS)

        # ????????? 10 ???????? ??????? RTX 3060 12GB (~23 tok/s) ?? ??????????? ??????? ???????? ?? 300 tok/s
        for s in [22.4, 23.1, 23.5, 22.8, 23.2, 23.0, 22.9, 23.4, 23.1, 22.7]:
            tel.record_sample(12.0, s)
        for _ in range(10):
            tel.record_sample(12.0, 300.0)
        self.assertLess(tel.dynamic_max_tps(12.0), 55.0)

        # ????????? ???????? 120 tok/s ?? RTX 3060 12GB ??? ???? ???????????!
        ok_stub, r_stub = swarm_mesh.verify_proof_of_inference_work(
            prompt="Generate unit tests",
            response_text=" ".join(f"token_{i}" for i in range(120)),
            tokens_computed=120,
            elapsed_sec=1.0,
            vram_gb=12.0,
        )
        self.assertFalse(ok_stub)
        self.assertIn("tier_12gb", r_stub)

        # ????? ????????? 23.5 tok/s ?? RTX 3060 12GB ?????????
        ok_real, r_real = swarm_mesh.verify_proof_of_inference_work(
            prompt="Generate unit tests",
            response_text=" ".join(f"token_{i}" for i in range(47)),
            tokens_computed=47,
            elapsed_sec=2.0,
            vram_gb=12.0,
        )
        self.assertTrue(ok_real, r_real)



    def test_external_block_inflation_and_self_transfer_blocked(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            # 1. ?????? ????????? ????????? ???? ?? ???????????? Hard Cap 21M ????? accept_external_block
            prev = chain.blocks[-1]
            ts = prev.timestamp + 1.0
            sig = "forged_sig_inflation"
            bh = chain._compute_hash(prev.index + 1, ts, prev.block_hash, "COINBASE_POI", chain.address, 25_000_000.0, 0.0, 0.0, "FAKE_GPU", 1000, sig)
            fake_blk = {
                "index": prev.index + 1,
                "timestamp": ts,
                "prev_hash": prev.block_hash,
                "sender": "COINBASE_POI",
                "recipient": chain.address,
                "amount_chpok": 25_000_000.0,
                "fee_treasury": 0.0,
                "burned_chpok": 0.0,
                "gpu_fingerprint": "FAKE_GPU",
                "tokens_computed": 1000,
                "signature": sig,
                "block_hash": bh,
            }
            self.assertFalse(chain.accept_external_block(fake_blk))
            # 2. ?????? ???????????? ?? ?????? ??????
            with self.assertRaises(ValueError):
                chain.transfer(recipient=chain.address, amount=1.0)



    def test_onchain_global_chat_antispam_and_owner_treasury_routing(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            chain._force_non_owner = True
            chain.address = swarm_mesh.address_from_pubkey(chain.public_key_hex)
            # ??? ??????? ????????? ??????????
            with self.assertRaises(ValueError):
                chain.post_chat_message("Hello without balance")
            # ????????? ????? GPU PoI
            chain.mint_inference_block("RTX3060_CHAT_TEST", 1000)
            tr_before = chain.balance(swarm_mesh.OWNER_TREASURY_ADDRESS)
            # ????? 3 ???????????? ?? ??????? ??????? 0.0000034 $CHPOK (x1)
            for i in range(3):
                f, mult, _ = chain.get_chat_fee_quote()
                self.assertEqual(mult, 1)
                self.assertAlmostEqual(f, 0.0000034, places=8)
                chain.post_chat_message(f"Msg {i}")
            # 4-?? ?? 5-?? ???????????? ??????? ????????? x2 ?? x4 ?????, ? 100% ??? ????????
            f4, mult4, _ = chain.get_chat_fee_quote()
            self.assertEqual(mult4, 2)
            chain.post_chat_message("Burst 4")
            f5, mult5, _ = chain.get_chat_fee_quote()
            self.assertEqual(mult5, 4)
            chain.post_chat_message("Burst 5")
            tr_after = chain.balance(swarm_mesh.OWNER_TREASURY_ADDRESS)
            expected_gain = round(0.0000034 * (1 + 1 + 1 + 2 + 4), 8)
            self.assertAlmostEqual(tr_after - tr_before, expected_gain, places=8)
            ok_sec, msg = chain.validate_ledger_security(chain.blocks)
            self.assertTrue(ok_sec, msg)



    def test_onchain_2fa_blocks_stolen_key_withdrawal(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            chain._force_non_owner = True
            chain.address = swarm_mesh.address_from_pubkey(chain.public_key_hex)
            chain.mint_inference_block("RTX3060_2FA_TEST", 2000)
            valid_code = swarm_mesh.compute_totp_code(chain.totp_secret)
            self.assertTrue(chain.confirm_2fa_binding(valid_code))
            self.assertTrue(bool(chain.get_onchain_2fa_commitment(chain.address)))
            # ????? ????? ????? ? ??????????? ??????? ??? ???? ??? ? ???????????? ????? -> ???????????!
            with self.assertRaises(PermissionError):
                chain.transfer(recipient="chpok1recipient0000000000000000000000000001", amount=10.0)
            with self.assertRaises(PermissionError):
                chain.transfer(recipient="chpok1recipient0000000000000000000000000001", amount=10.0, totp_code="000000")
            # ? ?????????? 6-??????? ????? ? Google Authenticator ??????? ?????????!
            blk = chain.transfer(recipient="chpok1recipient0000000000000000000000000001", amount=0.5, totp_code=valid_code)
            self.assertEqual(blk.amount_chpok, 0.5)
            ok_sec, msg_sec = chain.validate_ledger_security(chain.blocks)
            self.assertTrue(ok_sec, msg_sec)


if __name__ == "__main__":
    unittest.main()
