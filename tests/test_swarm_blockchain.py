"""Real cross-platform unit tests for BlackChpok Chain (CHPOK), Ed25519 signatures, GPU gate & Parallel P2P Subagents."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from blackchpok_ide import swarm_mesh, swarm_p2p


class SwarmBlockchainTests(unittest.TestCase):
    def test_ed25519_sign_and_verify(self) -> None:
        priv, pub = swarm_mesh.generate_ed25519_keypair("test_seed_blackchpok_v3")
        sig = swarm_mesh.sign_ed25519_message(priv, "block_payload_123")
        self.assertTrue(swarm_mesh.verify_ed25519_signature(pub, "block_payload_123", sig))
        self.assertFalse(swarm_mesh.verify_ed25519_signature(pub, "tampered_payload", sig))

    def test_chain_genesis_mint_and_rate_limit(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            self.assertFalse(chain.is_owner())
            self.assertEqual(chain.balance(swarm_mesh.OWNER_TREASURY_ADDRESS), 1_000_000.0)
            blk = chain.mint_inference_block(gpu_fingerprint="gpu_fp_rtx3060", tokens_computed=2000)
            self.assertEqual(blk.index, 1)
            self.assertGreater(chain.balance(), 0.0)
            self.assertTrue(chain.verify_chain(chain.blocks))
            with self.assertRaises(PermissionError):
                chain.mint_inference_block(gpu_fingerprint="gpu_fp_rtx3060", tokens_computed=260_000)

    def test_mempool_and_gpu_gate(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            tx = chain.enqueue_mempool_tx("chpok1recipient00000000000000000000000000", 5.0)
            self.assertEqual(len(chain.get_mempool()), 1)
            self.assertTrue(swarm_mesh.verify_ed25519_signature(
                tx["pub_key"], f"{tx['tx_id']}:{tx['sender']}:{tx['recipient']}:{tx['amount']}:{tx['timestamp']}", tx["signature"]
            ))
        self.assertEqual(swarm_mesh.MIN_DISCRETE_VRAM_GB, 6.0)

    def test_parallel_subagents_fanout(self) -> None:
        with tempfile.TemporaryDirectory() as tmp1, tempfile.TemporaryDirectory() as tmp2:
            hw = swarm_mesh.SwarmGpuVerification(
                eligible=True, vendor="NVIDIA", gpu_name="NVIDIA GeForce RTX 3060",
                vram_gb=12.0, backend="cuda", hw_fingerprint="fp_rtx3060", reason="OK",
            )
            n1 = swarm_mesh.GlobalNeuroMeshNode()
            n1.chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp1), isolated=True)
            n1.verification = hw
            n1._running = True
            n1._paused_for_user = False

            n2 = swarm_mesh.GlobalNeuroMeshNode()
            n2.chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp2), isolated=True)
            n2.verification = hw
            n2._running = True
            n2._paused_for_user = False

            w = swarm_p2p.SwarmP2PEngine(n2, infer_callback=lambda p, _m: f"DONE:{p[:16]}")
            w.disable_background_discovery = True
            c = swarm_p2p.SwarmP2PEngine(n1, infer_callback=lambda p, _m: f"LOCAL:{p[:16]}")
            c.disable_background_discovery = True
            try:
                self.assertTrue(w.start())
                worker_url = f"http://127.0.0.1:{w.port}"
                self.assertTrue(c.add_peer(worker_url))
                res = c.run_parallel_subagents(
                    [{"role": "coder", "prompt": "Task 1"}, {"role": "audit", "prompt": "Task 2"}],
                    max_workers=2,
                )
                self.assertEqual(len(res), 2)
                self.assertTrue(all("DONE:" in r["text"] for r in res), f"Got results: {res}")
                self.assertGreater(n2.chain.balance(), 0.0)
            finally:
                c.stop()
                w.stop()



    def test_execute_plan_parallel(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            hw = swarm_mesh.SwarmGpuVerification(
                eligible=True, vendor="NVIDIA", gpu_name="NVIDIA GeForce RTX 3060",
                vram_gb=12.0, backend="cuda", hw_fingerprint="fp_rtx3060", reason="OK",
            )
            n = swarm_mesh.GlobalNeuroMeshNode()
            n.chain = swarm_mesh.BlackChpokChain(data_dir=Path(tmp), isolated=True)
            n.verification = hw
            eng = swarm_p2p.SwarmP2PEngine(n, infer_callback=lambda p, _m: f"STEP_OK:{p[:24]}")
            eng.disable_background_discovery = True
            steps = [{"title": "Backend API", "detail": "Build endpoint"}, {"title": "Tests", "detail": "Write unit tests"}]
            out = eng.execute_plan_parallel(steps, project_context="BlackChpokIDE")
            self.assertEqual(len(out), 2)
            self.assertTrue(all("STEP_OK:" in x["text"] for x in out))



    def test_chrono_hash_clock_and_verification(self) -> None:
        clock = swarm_mesh.ChronoHashClock("seed_test_clock")
        start = clock.head_hash
        clock.tick("tx_1")
        clock.tick("tx_2")
        clock.tick("tx_3")
        self.assertTrue(swarm_mesh.ChronoHashClock.verify_sequence(start, clock.history))
        tampered = list(clock.history)
        tampered = (tampered, "deadbeef", tampered)
        self.assertFalse(swarm_mesh.ChronoHashClock.verify_sequence(start, tampered))

    def test_blockhash_replay_guard(self) -> None:
        guard = swarm_mesh.BlockhashReplayGuard()
        guard.register_blockhash("bh_100")
        ok1, _ = guard.validate_and_consume("bh_100", "nonce_a")
        self.assertTrue(ok1)
        ok_dup, _ = guard.validate_and_consume("bh_100", "nonce_a")
        self.assertFalse(ok_dup)
        ok_exp, _ = guard.validate_and_consume("bh_unknown", "nonce_b")
        self.assertFalse(ok_exp)

    def test_shred_relay_erasure_recovery(self) -> None:
        raw_block = b"BlackChpokBlockPayload::" * 40
        shreds = swarm_mesh.ShredRelayTree.split_into_shreds(raw_block, data_shards=4)
        partial = [s for s in shreds if s["index"] != 1]
        restored = swarm_mesh.ShredRelayTree.reconstruct_from_shreds(partial)
        self.assertEqual(restored, raw_block)
        layers = swarm_mesh.ShredRelayTree.build_fanout_layers([f"p{i}" for i in range(10)], fanout=4)
        self.assertEqual([len(l) for l in layers], [1, 4, 5])

    def test_parallel_account_scheduler_and_fork_lockout(self) -> None:
        txs = [
            {"sender": "chpok1a", "recipient": "chpok1b", "amount": 5},
            {"sender": "chpok1c", "recipient": "chpok1d", "amount": 3},
            {"sender": "chpok1b", "recipient": "chpok1e", "amount": 2},
        ]
        batches = swarm_mesh.ParallelAccountScheduler.partition_conflict_free_batches(txs)
        self.assertEqual(len(batches), 2)
        self.assertEqual(len(batches[0]), 2)
        cons = swarm_mesh.ForkLockoutConsensus()
        for slot in range(1, 7):
            res = cons.record_vote(slot, "fork_alpha")
        self.assertEqual(res["finalized_hash"], "fork_alpha")


if __name__ == "__main__":
    unittest.main()
