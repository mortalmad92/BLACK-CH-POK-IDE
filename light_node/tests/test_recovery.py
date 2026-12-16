import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from blackchpok_light import mesh_directory as md, service, transport
from blackchpok_light.recovery import ContactRecovery

class RecoveryTests(unittest.TestCase):
    def test_idle_and_unchanged_do_not_write_and_corrupt_newest_recovers(self):
        with tempfile.TemporaryDirectory() as path:
            scope = "a"*64
            clock = [0]
            directory = md.Directory(scope, clock=lambda:100)
            cache = ContactRecovery(directory, path, clock=lambda:clock[0])
            self.assertFalse(cache.save(final=True))
            for tick in range(10):
                self.assertFalse(cache.save())
            first = md.sign_contact(Ed25519PrivateKey.generate(), scope=scope,
                                    host="127.0.0.1", port=39931, roles=["directory"], now=100)
            directory.publish(first)
            self.assertFalse(cache.save())
            clock[0] = 120
            self.assertTrue(cache.save())
            clock[0] = 240
            self.assertFalse(cache.save())
            second = md.sign_contact(Ed25519PrivateKey.generate(), scope=scope,
                                     host="127.0.0.1", port=39932, roles=["directory"], now=100)
            directory.publish(second)
            self.assertTrue(cache.save(final=True))
            self.assertEqual(cache.writes, 2)
            cache._path(0).write_bytes(b"interrupted")
            reopened = ContactRecovery(md.Directory(scope, clock=lambda:101), path)
            self.assertEqual(reopened.restore(), 1)
            self.assertEqual(reopened.rejected, 1)
            self.assertEqual(reopened.directory.nearest(first["public"]), [first])
            expired = ContactRecovery(md.Directory(scope, clock=lambda:500), path)
            self.assertEqual(expired.restore(), 0)

    def test_failed_replace_preserves_previous_slot(self):
        with tempfile.TemporaryDirectory() as path:
            scope = "b"*64
            directory = md.Directory(scope, clock=lambda:100)
            cache = ContactRecovery(directory, path)
            for port in (39931,39932):
                directory.publish(md.sign_contact(Ed25519PrivateKey.generate(), scope=scope,
                                  host="127.0.0.1",port=port,roles=["directory"],now=100))
                if port == 39931:
                    self.assertTrue(cache.save(final=True))
                else:
                    with patch("blackchpok_light.recovery._replace",side_effect=OSError("disk")):
                        with self.assertRaises(OSError):
                            cache.save(final=True)
            self.assertEqual(ContactRecovery(md.Directory(scope,clock=lambda:101),path).restore(),1)

    def test_stoppable_service_preserves_identity(self):
        with tempfile.TemporaryDirectory() as path:
            profile = Path(path)/"profile"
            identities = []
            for _ in range(2):
                event = threading.Event()
                def emit(report):
                    identities.append(report["service_public"])
                    event.set()
                self.assertEqual(service.run_service(host="127.0.0.1",port=0,
                                 data_dir=profile,emit=emit,stop_event=event),0)
            self.assertEqual(identities[0], identities[1])
