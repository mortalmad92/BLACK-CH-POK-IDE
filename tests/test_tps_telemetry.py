"""Synthetic telemetry isolation and authenticated local-storage regressions."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from blackchpok_ide import swarm_mesh


class TelemetryTests(unittest.TestCase):
    def test_memory_only_never_uses_chain_directory(self):
        with patch.object(swarm_mesh, "default_chain_dir", side_effect=AssertionError):
            tracker = swarm_mesh.AdaptiveTpsTelemetry()
            tracker.record_gpu_model_sample("Fixture GPU", 12, "fixture", 25)
            self.assertEqual(tracker.median_tps(12), 25)
            tracker.record_sample(12, float("nan"))
            self.assertEqual(tracker.sample_count(), 1)

    def test_authenticated_roundtrip_and_legacy_preservation(self):
        with TemporaryDirectory() as folder:
            directory = Path(folder)
            legacy = directory / "tps_telemetry.json"
            legacy.write_bytes(b"synthetic legacy fixture")
            key = bytes(range(32))
            with patch.object(swarm_mesh, "default_chain_dir", side_effect=AssertionError):
                tracker = swarm_mesh.AdaptiveTpsTelemetry()
                tracker.enable_persistence(directory, key)
                tracker.record_gpu_model_sample("Fixture GPU", 12, "fixture", 25)
                reopened = swarm_mesh.AdaptiveTpsTelemetry()
                reopened.enable_persistence(directory, key)
                self.assertEqual(reopened.median_tps(12), 25)
                self.assertEqual(reopened.export_detailed_stats(), tracker.export_detailed_stats())
                self.assertEqual(legacy.read_bytes(), b"synthetic legacy fixture")

    def test_tampered_details_and_wrong_key_refused_without_overwrite(self):
        with TemporaryDirectory() as folder:
            directory = Path(folder)
            key = bytes(range(32))
            tracker = swarm_mesh.AdaptiveTpsTelemetry()
            tracker.enable_persistence(directory, key)
            tracker.record_gpu_model_sample("Fixture GPU", 12, "fixture", 25)
            path = directory / "tps_telemetry_v2.json"
            original = path.read_bytes()
            with self.assertRaises(ValueError):
                swarm_mesh.AdaptiveTpsTelemetry().enable_persistence(directory, b"x" * 32)
            self.assertEqual(path.read_bytes(), original)
            envelope = json.loads(original)
            envelope["payload"]["gpu_models"]["Fixture GPU :: fixture"] = [100]
            path.write_text(json.dumps(envelope), encoding="utf-8")
            tampered = path.read_bytes()
            rejected = swarm_mesh.AdaptiveTpsTelemetry()
            with self.assertRaises(ValueError):
                rejected.enable_persistence(directory, key)
            self.assertEqual(rejected.sample_count(), 0)
            rejected.record_sample(12, 20)
            self.assertEqual(path.read_bytes(), tampered)


if __name__ == "__main__":
    unittest.main()
