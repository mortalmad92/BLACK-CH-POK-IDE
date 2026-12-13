"""Synthetic placement regressions; no model weights or GPU required."""
import unittest
from blackchpok_ide.hardware import HardwareProfile, GpuInfo
from blackchpok_ide.native.inspect import ModelReport, predict, kv_cache_gb


def profile(vram=12, ram=64):
    return HardwareProfile(ram_total_gb=ram, ram_available_gb=ram,
                           ram_available_known=True, cpu_threads=12,
                           gpus=[GpuInfo("fixture", vram, backend="cuda")] if vram else [])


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

    def test_full_offload_with_ram_kv_has_independent_accounting(self):
        report = ModelReport(file_size_gb=8, layer_count=48, context_train=32768,
                             head_count=32, head_count_kv=8, embedding_length=4096)
        predict(report, profile(), ctx=32768)
        self.assertEqual(report.fits, "gpu")
        self.assertTrue(report.kv_in_ram)
        self.assertAlmostEqual(report.vram_needed_gb, report.weights_gb + report.overhead_gb)
        self.assertAlmostEqual(report.ram_needed_gb, report.kv_gb + report.overhead_gb)

    def test_low_free_ram_refuses_cpu_and_hybrid(self):
        busy = profile(vram=3, ram=64)
        busy.ram_available_gb = 1
        report = predict(qwen_report(), busy, ctx=4096)
        self.assertEqual(report.fits, "impossible")

    def test_context_never_exceeds_training_or_request(self):
        report = ModelReport(file_size_gb=2, layer_count=12, context_train=1000)
        predict(report, profile(), ctx=777)
        self.assertLessEqual(report.suggested_ctx, 777)
        self.assertLessEqual(report.suggested_batch, report.suggested_ctx)

    def test_asymmetric_key_value_lengths_and_q8_scale(self):
        report = ModelReport(layer_count=4, head_count=8, head_count_kv=2,
                             embedding_length=1024, key_length=64, value_length=128)
        self.assertAlmostEqual(kv_cache_gb(report, 1024, "q8_0"),
                               4 * 2 * (64 + 128) * 1024 * (34 / 32) / 1024**3)

    def test_full_offload_remains_gpu(self):
        report = predict(ModelReport(file_size_gb=2, layer_count=12,
                                     context_train=4096), profile(), ctx=4096)
        self.assertEqual(report.fits, "gpu")
        self.assertEqual(report.suggested_gpu_layers, -1)


if __name__ == "__main__":
    unittest.main()
