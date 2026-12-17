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

    def test_auto_context_accounts_for_weights_geometry_and_cache_placement(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from blackchpok_ide.native import engine
        report = ModelReport(file_size_gb=8, layer_count=48, context_train=131072,
                             head_count=32, head_count_kv=8, embedding_length=4096)
        with TemporaryDirectory() as folder:
            path = Path(folder) / "fixture.gguf"
            path.touch()
            # Simulate the model size without allocating a real model file.
            with (patch.object(engine.inspect_mod, "inspect", return_value=report),
                  patch.object(engine, "_free_ram_bytes", return_value=16 * 1024**3),
                  patch.object(engine, "_free_vram_bytes", return_value=12 * 1024**3),
                  patch.object(Path, "stat", return_value=type("Stat", (), {"st_size": 8 * 1024**3})())):
                cpu = engine._best_context(path)
                gpu = engine._best_context(path, gpu_layers=-1)
                f16 = engine._best_context(path, gpu_layers=-1,
                                           cache_type_k="f16", cache_type_v="f16")
                gpu_kv = engine._best_context(path, gpu_layers=-1, offload_kqv=True)
            self.assertLess(cpu, gpu)
            self.assertLess(f16, gpu)
            self.assertLess(gpu_kv, gpu)
            self.assertGreaterEqual(cpu, engine.MIN_CTX)

    def test_auto_context_unknown_ram_and_small_training_window(self):
        from pathlib import Path
        from unittest.mock import patch
        from blackchpok_ide.native import engine
        report = ModelReport(context_train=777)
        with (patch.object(engine.inspect_mod, "inspect", return_value=report),
              patch.object(engine, "_free_ram_bytes", return_value=0),
              patch.object(engine, "_free_vram_bytes", return_value=64 * 1024**3)):
            self.assertEqual(engine._best_context(Path("fixture"), gpu_layers=-1), 777)

    def test_auto_ram_probe_uses_cross_platform_available_memory(self):
        from unittest.mock import patch
        from blackchpok_ide.native import engine
        with patch("blackchpok_ide.hardware._memory_gb", return_value=(64.0, 9.0)):
            self.assertEqual(engine._free_ram_bytes(), 9 * 1024**3)

    def test_mixed_key_value_cache_formats(self):
        report = ModelReport(layer_count=4, head_count=8, head_count_kv=2,
                             embedding_length=1024, key_length=64, value_length=128)
        self.assertAlmostEqual(kv_cache_gb(report, 1024, "q8_0", value_cache_type="f16"),
                               4 * 2 * (64 * (34 / 32) + 128 * 2) * 1024 / 1024**3)

    def test_native_prediction_never_double_counts_unified_memory(self):
        busy = HardwareProfile(ram_total_gb=128, ram_available_gb=32,
            ram_available_known=True, gpus=[GpuInfo("GB10", 128, backend="cuda",
            vram_available_gb=32, shared_system_memory=True)])
        report = predict(ModelReport(file_size_gb=busy.ram_budget_gb + 2,
                                      layer_count=48, context_train=4096), busy, ctx=1024)
        self.assertEqual(report.fits, "impossible")
        report = predict(ModelReport(file_size_gb=8, layer_count=48, context_train=4096),
                         busy, ctx=1024)
        self.assertNotEqual(report.fits, "impossible")
        self.assertLessEqual(report.ram_needed_gb + report.vram_needed_gb,
                             busy.shared_memory_budget_gb)

    def test_explicit_placement_and_cache_format_are_used_in_prediction(self):
        report = ModelReport(file_size_gb=8, layer_count=48, context_train=65536,
                             head_count=32, head_count_kv=8, embedding_length=4096)
        predict(report, profile(), ctx=65536, gpu_layers=0, cache_type="f16")
        self.assertEqual(report.suggested_gpu_layers, 0)
        self.assertEqual(report.kv_cache_type, "f16")
        self.assertEqual(report.vram_needed_gb, 0)
        self.assertAlmostEqual(report.kv_gb, kv_cache_gb(report, report.suggested_ctx, "f16"))
        predict(report, profile(vram=3), ctx=4096, gpu_layers=-1, cache_type="q8_0")
        self.assertEqual(report.fits, "impossible")
        self.assertEqual(report.suggested_gpu_layers, -1)
        self.assertGreater(report.vram_needed_gb, 3)

    def test_full_offload_remains_gpu(self):
        report = predict(ModelReport(file_size_gb=2, layer_count=12,
                                     context_train=4096), profile(), ctx=4096)
        self.assertEqual(report.fits, "gpu")
        self.assertEqual(report.suggested_gpu_layers, -1)


if __name__ == "__main__":
    unittest.main()
