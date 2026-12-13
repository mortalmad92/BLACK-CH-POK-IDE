"""Synthetic placement regressions; no model weights or GPU required."""
import unittest
from types import SimpleNamespace

from blackchpok_ide.native.inspect import ModelReport, predict


def profile(vram=12, ram=64):
    return SimpleNamespace(vram_gb=vram, ram_total_gb=ram, cpu_threads=12)


def qwen_report():
    return ModelReport(file_size_gb=45.2, architecture="qwen3next",
                       layer_count=48, context_train=262144,
                       embedding_length=2048, head_count=16, head_count_kv=2)


class NativeMemoryPredictionTests(unittest.TestCase):
    def test_small_positive_offload_is_hybrid(self):
        report = predict(qwen_report(), profile(), ctx=4096)
        self.assertEqual(report.suggested_gpu_layers, 10)
        self.assertEqual(report.fits, "hybrid")
        self.assertGreater(report.vram_needed_gb, 0)
        self.assertLess(report.ram_needed_gb, report.weights_gb)

    def test_split_accounts_for_all_kv(self):
        report = predict(qwen_report(), profile(), ctx=4096)
        self.assertAlmostEqual(
            report.ram_needed_gb + report.vram_needed_gb,
            report.weights_gb + report.kv_gb + 2 * report.overhead_gb)

    def test_single_gpu_layer_is_not_cpu_only(self):
        report = predict(qwen_report(), profile(vram=3), ctx=4096)
        self.assertEqual(report.suggested_gpu_layers, 1)
        self.assertEqual(report.fits, "hybrid")

    def test_reprediction_clears_stale_vram(self):
        report = predict(qwen_report(), profile(), ctx=4096)
        self.assertGreater(report.vram_needed_gb, 0)
        predict(report, profile(vram=0), ctx=4096)
        self.assertEqual(report.fits, "cpu")
        self.assertEqual(report.suggested_gpu_layers, 0)
        self.assertEqual(report.vram_needed_gb, 0)

    def test_zero_offload_remains_cpu_only(self):
        report = predict(qwen_report(), profile(vram=1.5), ctx=4096)
        self.assertEqual(report.suggested_gpu_layers, 0)
        self.assertEqual(report.fits, "cpu")
        self.assertEqual(report.vram_needed_gb, 0)

    def test_full_offload_remains_gpu(self):
        report = predict(ModelReport(file_size_gb=2, layer_count=12,
                                     context_train=4096), profile(), ctx=4096)
        self.assertEqual(report.fits, "gpu")
        self.assertEqual(report.suggested_gpu_layers, -1)


if __name__ == "__main__":
    unittest.main()
