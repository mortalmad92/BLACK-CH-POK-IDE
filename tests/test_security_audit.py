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

            b1 = copy.deepcopy(chain.blocks)
            b1.index = 1
            b1.prev_hash = chain.blocks[-1].block_hash
            b1.amount = 2_100_000.0
            b1.fee = 0.0
            b1.burn = 0.0
            b1.signature = "sig_halving_1"
            chain.blocks.append(b1)
            self.assertEqual(chain.effective_reward_rate(), 0.25)

    def test_hard_cap_overflow_blocked(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            b_over = copy.deepcopy(chain.blocks)
            b_over.index = 1
            b_over.timestamp = chain.blocks[-1].timestamp + 1
            b_over.prev_hash = chain.blocks[-1].block_hash
            b_over.amount = 20_000_005.0
            b_over.fee = 0.0
            b_over.burn = 0.0
            b_over.signature = "sig_over_cap"
            b_over.block_hash = chain._compute_hash(
                b_over.index, b_over.timestamp, b_over.prev_hash, getattr(b_over, "kind", b_over.sender),
                b_over.sender, b_over.recipient, b_over.amount, b_over.fee, b_over.burn,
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
                replay_blk.index, replay_blk.timestamp, replay_blk.prev_hash, getattr(replay_blk, "kind", replay_blk.sender),
                replay_blk.sender, replay_blk.recipient, replay_blk.amount, replay_blk.fee,
                replay_blk.burn, replay_blk.gpu_fingerprint, replay_blk.tokens_computed, replay_blk.signature,
            )
            ok_rep, _ = chain.validate_ledger_security(chain.blocks + [replay_blk])
            self.assertFalse(ok_rep)


if __name__ == "__main__":
    unittest.main()
