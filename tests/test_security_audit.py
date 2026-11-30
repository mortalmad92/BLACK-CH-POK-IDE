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
            self.assertEqual(swarm_mesh.MAX_SUPPLY_CHPOK, 21_000_000.0)
            self.assertEqual(chain.effective_reward_rate(), 0.5)

            # ????????? ?????????? 1-?? ???????? (1M genesis + 2.1M mined = 3.1M)
            prev = chain.blocks[-1]
            b1 = swarm_mesh.ChpokBlock(
                index=1, timestamp=prev.timestamp + 1, prev_hash=prev.block_hash,
                tx_type="COINBASE_POI", sender="COINBASE_POI", recipient=chain.address,
                amount=2_100_000.0, fee=0.0, burn=0.0, gpu_fingerprint="fp_test",
                tokens_computed=4_200_000_000, signature="sig_halving_1", block_hash="",
            )
            b1.block_hash = chain._compute_hash(
                b1.index, b1.timestamp, b1.prev_hash, b1.tx_type, b1.sender,
                b1.recipient, b1.amount, b1.fee, b1.burn, b1.gpu_fingerprint,
                b1.tokens_computed, b1.signature,
            )
            chain.blocks.append(b1)
            self.assertEqual(chain.effective_reward_rate(), 0.25)

    def test_hard_cap_overflow_blocked(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            prev = chain.blocks[-1]
            # ??????????? ????????? ????, ?? ????????? MAX_SUPPLY_CHPOK (21M)
            b_over = swarm_mesh.ChpokBlock(
                index=1, timestamp=prev.timestamp + 1, prev_hash=prev.block_hash,
                tx_type="COINBASE_POI", sender="COINBASE_POI", recipient=chain.address,
                amount=20_000_005.0, fee=0.0, burn=0.0, gpu_fingerprint="fp_test",
                tokens_computed=1000, signature="sig_over_cap", block_hash="",
            )
            b_over.block_hash = chain._compute_hash(
                b_over.index, b_over.timestamp, b_over.prev_hash, b_over.tx_type, b_over.sender,
                b_over.recipient, b_over.amount, b_over.fee, b_over.burn, b_over.gpu_fingerprint,
                b_over.tokens_computed, b_over.signature,
            )
            ok, reason = chain.validate_ledger_security(chain.blocks + [b_over])
            self.assertFalse(ok)
            self.assertIn("Hard cap exceeded", reason)

    def test_double_spend_and_negative_exploit_blocked(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            chain.mint_inference_block("fp_gpu", 2000)  # ~0.9 $CHPOK
            prev = chain.blocks[-1]

            # 1. Double-spend: ?????? ?????????? 500 $CHPOK ??? ??????? < 1 $CHPOK
            b_ds = swarm_mesh.ChpokBlock(
                index=2, timestamp=prev.timestamp + 1, prev_hash=prev.block_hash,
                tx_type="TRANSFER", sender=chain.address, recipient="chpok1attacker0000000000000000000000000000",
                amount=500.0, fee=0.0, burn=0.0, gpu_fingerprint="", tokens_computed=0,
                signature="sig_ds_1", block_hash="",
            )
            b_ds.block_hash = chain._compute_hash(
                b_ds.index, b_ds.timestamp, b_ds.prev_hash, b_ds.tx_type, b_ds.sender,
                b_ds.recipient, b_ds.amount, b_ds.fee, b_ds.burn, b_ds.gpu_fingerprint,
                b_ds.tokens_computed, b_ds.signature,
            )
            ok_ds, reason_ds = chain.validate_ledger_security(chain.blocks + [b_ds])
            self.assertFalse(ok_ds)
            self.assertIn("Double-spend", reason_ds)

            # 2. Negative exploit: ?????? ?????????? -50 $CHPOK
            b_neg = copy.deepcopy(b_ds)
            b_neg.amount = -50.0
            b_neg.signature = "sig_neg_1"
            b_neg.block_hash = chain._compute_hash(
                b_neg.index, b_neg.timestamp, b_neg.prev_hash, b_neg.tx_type, b_neg.sender,
                b_neg.recipient, b_neg.amount, b_neg.fee, b_neg.burn, b_neg.gpu_fingerprint,
                b_neg.tokens_computed, b_neg.signature,
            )
            ok_neg, reason_neg = chain.validate_ledger_security(chain.blocks + [b_neg])
            self.assertFalse(ok_neg)
            self.assertIn("Negative value", reason_neg)

    def test_replay_attack_and_pubkey_address_derivation(self) -> None:
        priv, pub = swarm_mesh.generate_ed25519_keypair("security_audit_wallet")
        derived = swarm_mesh.address_from_pubkey(pub)
        self.assertTrue(derived.startswith("chpok1"))
        self.assertEqual(len(derived), 44)

        with tempfile.TemporaryDirectory() as tmp:
            chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            blk = chain.mint_inference_block("fp_gpu", 1000)
            # Replay attack: ?????? ???????? ?????? ??? ????? ?????? ? ????? ????
            replay_blk = copy.deepcopy(blk)
            replay_blk.index = 2
            replay_blk.prev_hash = blk.block_hash
            replay_blk.block_hash = chain._compute_hash(
                replay_blk.index, replay_blk.timestamp, replay_blk.prev_hash, replay_blk.tx_type,
                replay_blk.sender, replay_blk.recipient, replay_blk.amount, replay_blk.fee,
                replay_blk.burn, replay_blk.gpu_fingerprint, replay_blk.tokens_computed, replay_blk.signature,
            )
            ok_rep, reason_rep = chain.validate_ledger_security(chain.blocks + [replay_blk])
            self.assertFalse(ok_rep)
            self.assertIn("Replay/Duplicate", reason_rep)


if __name__ == "__main__":
    unittest.main()
