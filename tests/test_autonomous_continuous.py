import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import Mock

from blackchpok_ide.autonomous import AutonomousEngine, STATE_OFF, STATE_RUNNING
from blackchpok_ide.queue_engine import TaskQueue
from blackchpok_ide.native.api import NativeRuntime, RuntimeBusy


class AutonomousContinuousTests(unittest.TestCase):
    def test_rust_profile_preserves_ordinary_queue(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            queue = TaskQueue(root / "queue.json")
            engine = AutonomousEngine(queue=queue)
            queue.set_paused(True)
            self.assertTrue(engine.start_migration(root)[0])
            self.assertEqual(engine.profile, "rust")
            self.assertEqual(engine.state, STATE_RUNNING)
            self.assertTrue(queue.paused)
            self.assertFalse(engine.matches_scope("other-chat", root))
            engine.request_stop()
            self.assertTrue(engine.confirm_stop())
            self.assertEqual(engine.state, STATE_OFF)
            self.assertEqual(engine.profile, "project")
            self.assertTrue(queue.paused)

    def test_external_model_reservation_denies_new_native_generation(self):
        class Engine:
            loaded = True
            _lock = threading.RLock()
            def unload(self):
                self.loaded = False

        runtime = NativeRuntime(manager=Mock(), engine=Engine())
        runtime.reserve_external_model()
        self.assertFalse(runtime.loaded)
        with self.assertRaises(RuntimeBusy):
            runtime._enter("generate")
        with self.assertRaises(RuntimeBusy):
            runtime.reserve_external_model()
        runtime.release_external_model()
        runtime._enter("generate")
        runtime._leave()
