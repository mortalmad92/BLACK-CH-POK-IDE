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

    def test_peer_reports_never_pollute_local_or_persisted_samples(self):
        with TemporaryDirectory() as folder:
            directory = Path(folder)
            key = bytes(range(32))
            tracker = swarm_mesh.AdaptiveTpsTelemetry()
            tracker.enable_persistence(directory, key)
            tracker.record_gpu_model_sample("Fixture GPU", 12, "fixture", 25)
            path = directory / "tps_telemetry_v2.json"
            before = path.read_bytes()
            tracker.merge_peer_summary({"tier_12gb": 300})
            tracker.merge_detailed_stats({"fixture": {"gpu": "Remote GPU", "model": "remote", "median_tps": 200}})
            self.assertEqual(tracker.median_tps(12), 25)
            self.assertEqual(tracker.sample_count(), 1)
            self.assertEqual(tracker.peer_reported_median_tps(12), 300)
            self.assertEqual(tracker.export_peer_detailed_hints(), {"Remote GPU :: remote": 200})
            self.assertEqual(path.read_bytes(), before)
            tracker.disable_persistence()
            reopened = swarm_mesh.AdaptiveTpsTelemetry()
            reopened.enable_persistence(directory, key)
            self.assertIsNone(reopened.peer_reported_median_tps(12))
            self.assertEqual(reopened.export_peer_detailed_hints(), {})

    def test_outlier_rounding_and_cardinality_stay_reloadable(self):
        with TemporaryDirectory() as folder:
            tracker = swarm_mesh.AdaptiveTpsTelemetry(max_samples=5)
            directory = Path(folder)
            key = bytes(range(32))
            tracker.enable_persistence(directory, key)
            for _ in range(5):
                tracker.record_gpu_model_sample("GPU", 12, "model", 10)
            tracker.record_gpu_model_sample("GPU", 12, "outlier", 100)
            tracker.record_sample(12, 0.501)
            self.assertEqual(tracker.sample_count(), 5)
            self.assertNotIn("GPU :: outlier", tracker.export_detailed_stats())
            for i in range(100):
                tracker.record_gpu_model_sample("GPU", 12, str(i), 10)
            self.assertEqual(len(tracker.export_detailed_stats()), 64)
            tracker.disable_persistence()
            reopened = swarm_mesh.AdaptiveTpsTelemetry(max_samples=5)
            reopened.enable_persistence(directory, key)
            self.assertEqual(reopened.export_detailed_stats(), tracker.export_detailed_stats())
        for limit in (0, -1, 1001, True):
            with self.assertRaises(ValueError):
                swarm_mesh.AdaptiveTpsTelemetry(limit)

    def test_session_roundtrip_and_writer_exclusion(self):
        from blackchpok_ide import telemetry_store
        with TemporaryDirectory() as folder, patch.object(telemetry_store.secrets, "token_bytes", return_value=bytes(range(32))):
            profile = Path(folder)
            tracker = swarm_mesh.AdaptiveTpsTelemetry()
            with patch.object(swarm_mesh, "default_chain_dir", side_effect=AssertionError):
                with telemetry_store.telemetry_session(profile, tracker, enabled=True) as active:
                    self.assertTrue(active)
                    tracker.record_sample(12, 25)
                    other = swarm_mesh.AdaptiveTpsTelemetry()
                    with telemetry_store.telemetry_session(profile, other, enabled=True) as second:
                        self.assertFalse(second)
                        other.record_sample(12, 100)
                record = profile / telemetry_store._DIRECTORY / telemetry_store._RECORD
                before = record.read_bytes()
                tracker.record_sample(12, 30)
                self.assertEqual(record.read_bytes(), before)
                reopened = swarm_mesh.AdaptiveTpsTelemetry()
                with telemetry_store.telemetry_session(profile, reopened, enabled=True) as active:
                    self.assertTrue(active)
                    self.assertEqual(reopened.median_tps(12), 25)

    def test_session_missing_key_never_replaces_existing_history(self):
        from blackchpok_ide import telemetry_store
        with TemporaryDirectory() as folder:
            profile = Path(folder)
            directory = profile / telemetry_store._DIRECTORY
            directory.mkdir(mode=0o700)
            record = directory / telemetry_store._RECORD
            record.write_bytes(b"synthetic existing record")
            tracker = swarm_mesh.AdaptiveTpsTelemetry()
            with patch.object(telemetry_store.secrets, "token_bytes", side_effect=AssertionError):
                with telemetry_store.telemetry_session(profile, tracker, enabled=True) as active:
                    self.assertFalse(active)
                    tracker.record_sample(12, 25)
            self.assertFalse((directory / telemetry_store._KEY).exists())
            self.assertEqual(record.read_bytes(), b"synthetic existing record")

    def test_disabled_session_does_not_create_files(self):
        from blackchpok_ide import telemetry_store
        for value in ("1", "true", "yes", " TRUE "):
            with self.subTest(value=value), TemporaryDirectory() as folder, \
                 patch.dict("os.environ", {"BLACKCHPOK_NO_SAVE": value}):
                profile = Path(folder)
                with telemetry_store.telemetry_session(profile, swarm_mesh.AdaptiveTpsTelemetry()) as active:
                    self.assertFalse(active)
                self.assertEqual(list(profile.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
