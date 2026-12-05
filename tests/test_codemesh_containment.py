"""Synthetic checks for legacy route containment. No network or wallets."""
from types import SimpleNamespace
import unittest
from unittest.mock import Mock

from blackchpok_ide.swarm_p2p import SwarmP2PEngine
from blackchpok_ide.swarm_mesh import BlackChpokChain, GlobalNeuroMeshNode


class LegacyContainmentTests(unittest.TestCase):
    def fixture(self,isolated):
        engine=object.__new__(SwarmP2PEngine)
        engine._isolated_node=isolated
        engine.relay_only=False
        engine.node=SimpleNamespace(chain=SimpleNamespace(_isolated=isolated))
        engine.rank_best_peers=Mock(return_value=[])
        engine.infer_callback=Mock(return_value="synthetic")
        return engine

    def test_live_legacy_dispatch_never_sends_or_falls_back(self):
        engine=self.fixture(False)
        rows=engine.run_parallel_subagents([{"prompt":"fixture","context":"fixture"}])
        self.assertEqual(rows[0]["state"],"blocked")
        self.assertEqual(rows[0]["text"],"")
        self.assertIsNone(engine.dispatch_remote_inference("fixture"))
        engine.rank_best_peers.assert_not_called()
        engine.infer_callback.assert_not_called()

    def test_remote_only_fixture_does_not_use_local_fallback(self):
        engine=self.fixture(True)
        self.assertIsNone(engine.dispatch_remote_inference("fixture"))
        engine.infer_callback.assert_not_called()
        rows=engine.run_parallel_subagents([{"prompt":"fixture"}],allow_local=True)
        self.assertEqual(rows[0]["node"],"local-gpu")

    def test_direct_live_mint_refused_before_ledger_access(self):
        chain=object.__new__(BlackChpokChain)
        chain._isolated=False
        chain.check_mining_rate_limit=Mock()
        with self.assertRaises(PermissionError):
            chain.mint_inference_block("synthetic",1000)
        chain.check_mining_rate_limit.assert_not_called()

    def test_direct_reward_gate_preserves_isolated_adapter(self):
        node=object.__new__(GlobalNeuroMeshNode)
        node.chain=SimpleNamespace(_isolated=False,mint_inference_block=Mock())
        node.verification=SimpleNamespace(eligible=True,hw_fingerprint="fixture")
        self.assertIsNone(node.reward_local_gpu_work(1000))
        node.chain.mint_inference_block.assert_not_called()
        node.chain._isolated=True
        self.assertIs(node.reward_local_gpu_work(1000),node.chain.mint_inference_block.return_value)
        node.chain.mint_inference_block.assert_called_once_with(gpu_fingerprint="fixture",tokens_computed=1000)

    def test_isolation_must_remain_true(self):
        engine=self.fixture(True)
        self.assertTrue(engine.legacy_fixture_inference_available())
        engine.node.chain._isolated=False
        self.assertFalse(engine.legacy_fixture_inference_available())
        engine.node.chain._isolated=True
        engine.relay_only=True
        self.assertFalse(engine.legacy_fixture_inference_available())


if __name__=="__main__":
    unittest.main()
