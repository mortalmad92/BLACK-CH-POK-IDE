"""Test only disposable encrypted payloads; never access a live wallet."""
import base64
from contextlib import closing
import hashlib
import hmac
import json
import unittest
from types import SimpleNamespace
from unittest.mock import Mock, patch
from pathlib import Path
from tempfile import TemporaryDirectory

from blackchpok_ide import swarm_mesh as mesh
from blackchpok_ide.wallet_dialog import WalletCabinetDialog


class VaultCryptoTests(unittest.TestCase):
    def setUp(self):
        self.payload = {"fixture": "synthetic", "value": 42}
        self.password = "test-only high entropy fixture password"

    def _profile_session(self, secret, root):
        from blackchpok_ide.encrypted_wallet_storage import EncryptedWalletStorage
        from blackchpok_ide import device_key_store as device
        address = mesh.address_from_pubkey(mesh.generate_ed25519_keypair(secret)[1])
        wallet = {"address": address, "secret": secret}
        with patch.object(device, "load_checkpoint", return_value=("revision", "checkpoint")), \
                patch.object(device, "open_pinned_wallet_data", return_value=wallet):
            store = EncryptedWalletStorage(address, root, root, consent=True)
        # Fixture replaces only the wallet reader. Encryption stays real.
        store.read = Mock(side_effect=lambda: (store._require_open(), wallet)[1])
        return store

    def test_desktop_history_uses_native_wallet_and_explicit_legacy_migration(self):
        from blackchpok_ide import chat_store as chats, device_key_store as device
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            secret = "a" * 64
            address = mesh.address_from_pubkey(mesh.generate_ed25519_keypair(secret)[1])
            wallet = {"address": address, "secret": secret}
            legacy = chats.ChatStore(path)
            legacy.create("legacy fixture")
            legacy.append("user", "private fixture")
            self.assertTrue(legacy.flush())
            before = path.read_bytes()
            with patch.object(mesh, "default_chain_dir", return_value=root), \
                    patch.object(mesh, "find_desktop_gdrive_vault", return_value=root), \
                    patch.object(device, "load_startup_policy", return_value=(address, None)), \
                    patch.object(device, "load_checkpoint", return_value=("revision", "checkpoint")), \
                    patch.object(device, "open_pinned_wallet_data", return_value=wallet):
                declined = chats.ChatStore.open_desktop_history(path, confirm_legacy=lambda _: False)
                self.assertEqual(declined.protection_status, "legacy")
                self.assertEqual(path.read_bytes(), before)
                confirm = Mock(return_value=True)
                store = chats.ChatStore.open_desktop_history(path, confirm_legacy=confirm)
                confirm.assert_called_once_with(address)
                self.assertEqual(store.protection_status, "encrypted")
                self.assertTrue(path.read_bytes().startswith(chats._INCREMENTAL_MAGIC))
                self.assertNotIn(b"private fixture", path.read_bytes())
                self.assertTrue(store._active_cold_history)
                store.append("assistant", "new reply")
                self.assertTrue(store.flush())
                protected = path.read_bytes()
                self.assertFalse(legacy._save_sync())
                self.assertEqual(path.read_bytes(), protected)
                confirm.reset_mock()
                reopened = chats.ChatStore.open_desktop_history(path, confirm_legacy=confirm)
                confirm.assert_not_called()
                self.assertEqual(reopened.active().messages[-1].text, "new reply")
                reopened.close_wallet_session()
                with self.assertRaises(PermissionError):
                    reopened.read_committed_page(reopened.active_id, 0)
                with patch.object(mesh, "find_desktop_gdrive_vault", return_value=None):
                    unavailable = chats.ChatStore.open_desktop_history(path)
                    self.assertTrue(unavailable.storage_fault)
                    self.assertFalse(unavailable.flush())
                    self.assertEqual(path.read_bytes(), protected)

    def test_desktop_history_reopens_same_wallet_after_checkpoint_change(self):
        from blackchpok_ide import chat_store as chats, device_key_store as device
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            secret = "a" * 64
            address = mesh.address_from_pubkey(mesh.generate_ed25519_keypair(secret)[1])
            wallet = {"address": address, "secret": secret}
            checkpoint = [("revision1", "checkpoint1")]
            selected = [(address, None)]

            def open_wallet(*args, expected_checkpoint, **kwargs):
                if expected_checkpoint != checkpoint[0]:
                    raise PermissionError("stale checkpoint")
                return wallet

            with (patch.object(mesh, "default_chain_dir", return_value=root),
                  patch.object(mesh, "find_desktop_gdrive_vault", return_value=root),
                  patch.object(device, "load_startup_policy", side_effect=lambda _: selected[0]),
                  patch.object(device, "load_checkpoint", side_effect=lambda _: checkpoint[0]),
                  patch.object(device, "open_pinned_wallet_data", side_effect=open_wallet)):
                store = chats.ChatStore.open_desktop_history(path)
                owner = store.create("fixture")
                store.append("user", "original")
                self.assertTrue(store.flush())
                old = store._wallet_storage
                checkpoint[0] = ("revision2", "checkpoint2")
                store.append("assistant", "after rotation")
                self.assertTrue(store.flush())
                self.assertTrue(old.closed)
                self.assertIsNot(store._wallet_storage, old)
                self.assertEqual(store.read_committed_page(owner.id, 0)[-1].text, "after rotation")
                before = path.read_bytes()
                selected[0] = ("different wallet", None)
                store.append("user", "pending")
                self.assertFalse(store.flush())
                self.assertTrue(store.wallet_access_fault)
                self.assertEqual(path.read_bytes(), before)
                self.assertEqual(owner.messages[-1].text, "pending")
                selected[0] = (address, None)
                self.assertTrue(store.retry_wallet_history())
                self.assertTrue(store.flush())
                self.assertFalse(store.wallet_access_fault)
                self.assertEqual(chats.ChatStore.open_desktop_history(path).active().messages[-1].text,
                                 "pending")
                store.close_wallet_session()
                self.assertFalse(store.retry_wallet_history())
                self.assertFalse(store.flush())

    def test_history_process_lock_fences_migration_and_reserved_export(self):
        from blackchpok_ide import chat_store as chats
        from blackchpok_ide.wallet_process_lock import wallet_process_lock
        with TemporaryDirectory() as folder:
            path = Path(folder) / "chats.json"
            wallet = self._profile_session("a" * 64, Path(folder))
            store = chats.ChatStore(path, wallet_storage=wallet)
            owner = store.create("fixture")
            self.assertTrue(store.flush())
            original = path.read_bytes()
            pending = chats.ChatStore(path, wallet_storage=wallet, incremental_history=True)
            lock = store._history_lock_path(path)
            with wallet_process_lock(lock):
                self.assertFalse(pending._save_sync())
                self.assertEqual(path.read_bytes(), original)
            self.assertTrue(pending._save_sync())
            for target in (lock, path.with_name(path.name + "-journal"),
                           path.with_name(path.name + "-wal"), path.with_name(path.name + "-shm")):
                with self.assertRaises(OSError):
                    pending.write_markdown(owner.id, target)
            self.assertTrue(path.read_bytes().startswith(chats._INCREMENTAL_MAGIC))

    def test_incremental_history_recovers_interrupted_sqlite_writer(self):
        import subprocess
        import sys
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            path = Path(folder) / "chats.json"
            wallet = self._profile_session("a" * 64, Path(folder))
            store = chats.ChatStore(path, wallet_storage=wallet, incremental_history=True)
            owner = store.create("fixture")
            body = "synthetic " * 4000
            store.append("user", body)
            self.assertTrue(store.flush())
            # Simulate a terminated process with an uncommitted transaction.
            # The process writes only disposable ciphertext rows; no live data.
            code = ("import sqlite3,sys,os\n"
                    "db=sqlite3.connect(sys.argv[1], isolation_level=None)\n"
                    "db.execute('PRAGMA journal_mode=DELETE')\n"
                    "db.execute('PRAGMA synchronous=FULL')\n"
                    "db.execute('PRAGMA cache_size=1')\n"
                    "db.execute('BEGIN IMMEDIATE')\n"
                    "db.execute('UPDATE records SET blob=zeroblob(length(blob))')\n"
                    "os._exit(0)\n")
            subprocess.run([sys.executable, "-c", code, str(path)], check=True, timeout=20)
            self.assertTrue(path.with_name(path.name + "-journal").exists())
            denied = chats.ChatStore(path)
            self.assertTrue(denied.storage_fault)
            restored = chats.ChatStore(path, wallet_storage=wallet)
            self.assertFalse(restored.storage_fault)
            self.assertEqual(restored.get(owner.id).messages[0].text, body)
            restored.append("assistant", "recovered")
            self.assertTrue(restored.flush())
            self.assertEqual(chats.ChatStore(path, wallet_storage=wallet).active().messages[-1].text,
                             "recovered")

    def test_desktop_history_unverified_policy_does_not_open_legacy(self):
        from blackchpok_ide import chat_store as chats, device_key_store as device
        with TemporaryDirectory() as folder:
            path = Path(folder) / "chats.json"
            legacy = chats.ChatStore(path)
            legacy.create("legacy fixture")
            self.assertTrue(legacy.flush())
            before = path.read_bytes()
            with patch.object(device, "load_startup_policy", side_effect=PermissionError("fixture")):
                blocked = chats.ChatStore.open_desktop_history(path)
                self.assertTrue(blocked.storage_fault)
                self.assertEqual(blocked.chats, [])
                self.assertFalse(blocked.flush())
            self.assertEqual(path.read_bytes(), before)

    def test_profile_data_one_wallet_recovery_and_domain_separation(self):
        with TemporaryDirectory() as folder:
            root = Path(folder)
            first = self._profile_session("a" * 64, root)
            recovered = self._profile_session("a" * 64, root)
            other = self._profile_session("b" * 64, root)
            data = b"private synthetic fixture"
            blob = first.seal_profile_data("chat-history", "profile-history", data)
            self.assertNotEqual(blob, first.seal_profile_data("chat-history", "profile-history", data))
            self.assertEqual(recovered.open_profile_data("chat-history", "profile-history", blob), data)
            for session, domain, record in ((other, "chat-history", "profile-history"),
                    (first, "memory", "profile-history"), (first, "chat-history", "other")):
                with self.assertRaises(ValueError):
                    session.open_profile_data(domain, record, blob)
            with self.assertRaises(ValueError):
                first.open_profile_data("chat-history", "profile-history",
                                        blob[:-1] + bytes([blob[-1] ^ 1]))
            first.close()
            with self.assertRaises(PermissionError):
                first.seal_profile_data("chat-history", "profile-history", data)

    def test_profile_data_refuses_legacy_identity_and_unapproved_domain(self):
        with TemporaryDirectory() as folder:
            root = Path(folder)
            store = self._profile_session("a" * 64, root)
            with self.assertRaises(ValueError):
                store.seal_profile_data("transaction-signing", "fixture", b"x")
            store.read.return_value = {}
            store.read.side_effect = None
            with self.assertRaises(ValueError):
                store.seal_profile_data("chat-history", "fixture", b"x")

    def test_wallet_protected_chat_roundtrip_and_no_downgrade(self):
        from blackchpok_ide.chat_store import ChatStore
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            wallet = self._profile_session("a" * 64, root)
            store = ChatStore(path, wallet_storage=wallet)
            store.create("private fixture title")
            store.append("user", "private fixture prompt")
            self.assertTrue(store.flush())
            self.assertEqual(store.protection_status, "encrypted")
            original = path.read_bytes()
            self.assertNotIn(b"private fixture", original)
            restored = ChatStore(path, wallet_storage=self._profile_session("a" * 64, root))
            self.assertEqual(restored.active().messages[0].text, "private fixture prompt")
            for denied in (ChatStore(path),
                           ChatStore(path, wallet_storage=self._profile_session("b" * 64, root))):
                self.assertTrue(denied.storage_fault)
                self.assertFalse(denied._save_sync())
                self.assertEqual(path.read_bytes(), original)

    def test_wallet_history_migration_requires_explicit_approval(self):
        from blackchpok_ide.chat_store import ChatStore
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            legacy = ChatStore(path)
            legacy.create("legacy fixture")
            self.assertTrue(legacy.flush())
            original = path.read_bytes()
            wallet = self._profile_session("a" * 64, root)
            unapproved = ChatStore(path, wallet_storage=wallet)
            self.assertFalse(unapproved._save_sync())
            self.assertEqual(path.read_bytes(), original)
            approved = ChatStore(path, wallet_storage=wallet, allow_legacy_migration=True)
            self.assertTrue(approved._save_sync())
            self.assertNotIn(b"legacy fixture", path.read_bytes())
            self.assertEqual(ChatStore(path, wallet_storage=wallet).active().title, "legacy fixture")

    def test_incremental_wallet_history_reuses_unchanged_pages_and_reopens(self):
        import sqlite3
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            wallet = self._profile_session("a" * 64, root)
            store = chats.ChatStore(path, wallet_storage=wallet, incremental_history=True)
            with patch.object(chats, "_INCREMENTAL_ROWS", 4):
                first = store.create("private fixture")
                store.append_many(first.id, [("user", f"private fixture {i}") for i in range(10)])
                self.assertTrue(store.flush())
                previous = dict(store._incremental_slots)
                store.append("assistant", "new message")
                self.assertTrue(store.flush())
                self.assertEqual(store._incremental_slots[first.id + ":0"], previous[first.id + ":0"])
                self.assertEqual(store._incremental_slots[first.id + ":1"], previous[first.id + ":1"])
                self.assertNotEqual(store._incremental_slots[first.id + ":2"], previous[first.id + ":2"])
                original = path.read_bytes()
                self.assertNotIn(b"private fixture", original)
                restored = chats.ChatStore(path, wallet_storage=wallet)
                self.assertEqual(restored.active().messages[-1].text, "new message")
                self.assertEqual(len(restored.active().messages), 11)
                self.assertEqual([m.text for m in restored.read_committed_page(first.id, 1)],
                                 [f"private fixture {i}" for i in range(4, 8)])
                self.assertEqual(restored.read_committed_page(first.id, 3), [])
                self.assertTrue(chats.ChatStore(path).storage_fault)
                self.assertTrue(chats.ChatStore(path, wallet_storage=self._profile_session("b" * 64, root)).storage_fault)
                self.assertTrue(restored.clear_messages(first.id))
                self.assertTrue(restored.flush())
                self.assertEqual(chats.ChatStore(path, wallet_storage=wallet).active().messages, [])
                with closing(sqlite3.connect(path)) as db, db:
                    self.assertEqual(db.execute("SELECT count(*) FROM records").fetchone()[0], 2)

    def test_incremental_migration_and_transaction_rollback(self):
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            wallet = self._profile_session("a" * 64, root)
            old = chats.ChatStore(path, wallet_storage=wallet)
            old.create("fixture")
            old.append("user", "old message")
            self.assertTrue(old.flush())
            original = path.read_bytes()
            migrated = chats.ChatStore(path, wallet_storage=wallet, incremental_history=True)
            with patch.object(chats.durable_io, "publish_staged", side_effect=OSError("fixture")):
                self.assertFalse(migrated._save_sync())
            self.assertEqual(path.read_bytes(), original)
            self.assertTrue(migrated._save_sync())
            self.assertTrue(path.read_bytes().startswith(chats._INCREMENTAL_MAGIC))
            committed = path.read_bytes()
            self.assertFalse(old._save_sync())
            self.assertEqual(path.read_bytes(), committed)
            restored = chats.ChatStore(path, wallet_storage=wallet)
            restored.append("assistant", "new message")
            restored._save_timer.cancel()
            seal = wallet.seal_profile_data

            def fail_manifest(domain, record, raw):
                if record == chats._INCREMENTAL_MANIFEST:
                    raise OSError("fixture")
                return seal(domain, record, raw)

            with patch.object(wallet, "seal_profile_data", side_effect=fail_manifest):
                self.assertFalse(restored.flush())
            self.assertEqual([m.text for m in chats.ChatStore(path, wallet_storage=wallet).active().messages],
                             ["old message"])
            self.assertTrue(restored.flush())
            self.assertEqual(chats.ChatStore(path, wallet_storage=wallet).active().messages[-1].text,
                             "new message")

    def test_incremental_history_rejects_tampering_and_stale_writers(self):
        import sqlite3
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            wallet = self._profile_session("a" * 64, root)
            first = chats.ChatStore(path, wallet_storage=wallet, incremental_history=True)
            first.create("fixture")
            first.append("user", "original")
            self.assertTrue(first.flush())
            stale = chats.ChatStore(path, wallet_storage=wallet)
            first.append("assistant", "latest")
            self.assertTrue(first.flush())
            stale.append("assistant", "stale")
            self.assertFalse(stale.flush())
            self.assertEqual(chats.ChatStore(path, wallet_storage=wallet).active().messages[-1].text,
                             "latest")
            record = next(iter(first._incremental_slots.values()))[0]
            with closing(sqlite3.connect(path)) as db, db:
                blob = db.execute("SELECT blob FROM records WHERE id=?", (record,)).fetchone()[0]
                db.execute("UPDATE records SET blob=? WHERE id=?", (blob[:-1] + bytes([blob[-1] ^ 1]), record))
            damaged = path.read_bytes()
            # Even if the damaged record would be replaced or removed, do
            # not silently discard evidence of corruption.
            first.clear_messages(first.active_id)
            first._save_timer.cancel()
            self.assertFalse(first.flush())
            self.assertEqual(path.read_bytes(), damaged)
            denied = chats.ChatStore(path, wallet_storage=wallet)
            self.assertTrue(denied.storage_fault)
            self.assertFalse(denied._save_sync())
            self.assertEqual(path.read_bytes(), damaged)

    def test_cold_inactive_history_releases_ram_and_reuses_pages(self):
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            wallet = self._profile_session("a" * 64, root)
            with patch.object(chats, "_INCREMENTAL_ROWS", 4):
                store = chats.ChatStore(path, wallet_storage=wallet,
                                        incremental_history=True, cold_history=True)
                old = store.create("old")
                store.append_many(old.id, [("user", f"old {i}") for i in range(10)])
                active = store.create("active")
                store.append("user", "active")
                self.assertTrue(store.flush())
                original = dict(store._incremental_slots)
                self.assertEqual(store.release_inactive_messages(), 10)
                self.assertIsInstance(old.messages, chats._ColdTranscript)
                self.assertIsNone(store._cold_page_cache)
                self.assertEqual(old.message_count, 10)
                self.assertEqual([m.text for m in store.history_page(old.id, limit=3)[0]],
                                 ["old 7", "old 8", "old 9"])
                self.assertEqual(len(store._cold_page_cache[1]), 2)
                self.assertIn("old 0", store.export_markdown(old.id))
                self.assertIn(old, store.search("old 5"))
                with patch.object(store, "read_committed_page", side_effect=AssertionError("cold hydration during save")):
                    store.append("assistant", "next")
                    self.assertTrue(store.flush())
                self.assertEqual(store._incremental_slots[old.id + ":0"], original[old.id + ":0"])
                restored = chats.ChatStore(path, wallet_storage=wallet, cold_history=True)
                self.assertIsInstance(restored.get(old.id).messages, chats._ColdTranscript)
                self.assertIsInstance(restored.active().messages, list)
                self.assertTrue(restored.set_active(old.id))
                self.assertIsInstance(restored.active().messages, list)
                self.assertEqual(restored.active().messages[0].text, "old 0")
                self.assertEqual(restored.release_inactive_messages(), 2)
                self.assertTrue(restored.flush())
                self.assertTrue(restored.clear_messages(active.id))
                self.assertTrue(restored.flush())
                self.assertEqual(chats.ChatStore(path, wallet_storage=wallet).get(active.id).messages, [])

    def test_cold_contiguous_slice_authenticates_one_snapshot_per_batch(self):
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            wallet = self._profile_session("a" * 64, root)
            with patch.object(chats, "_INCREMENTAL_ROWS", 4):
                store = chats.ChatStore(root / "chats.json", wallet_storage=wallet,
                                        incremental_history=True, cold_history=True,
                                        active_cold_history=True)
                chat = store.create("fixture")
                store.append_many(chat.id, [("user", str(i)) for i in range(43)])
                self.assertTrue(store.flush())
                store.create("other")
                self.assertTrue(store.flush())
                self.assertEqual(store.release_inactive_messages(), 43)
                with patch.object(store, "_incremental_connection",
                                  wraps=store._incremental_connection) as connect:
                    rows, cursor = store.history_page(chat.id, before=19, limit=14)
                    self.assertEqual([m.text for m in rows], [str(i) for i in range(5, 19)])
                    self.assertEqual(cursor, 5)
                    self.assertEqual(connect.call_count, 1)
                    connect.reset_mock()
                    self.assertEqual([m.text for m in chat.messages[:]],
                                     [str(i) for i in range(43)])
                    self.assertEqual(connect.call_count, 2)
                rows[-1].text = "modified"
                self.assertEqual(chat.messages[18].text, "18")
                self.assertEqual([m.text for m in chat.messages[7:1:-2]], ["7", "5", "3"])
                self.assertTrue(store.set_active(chat.id))
                self.assertEqual([m.text for m in chat.messages[35:]], [str(i) for i in range(35, 43)])
                self.assertTrue(store.flush())

    def test_cold_scan_batches_and_stops_after_wallet_close(self):
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            wallet = self._profile_session("a" * 64, root)
            with patch.object(chats, "_INCREMENTAL_ROWS", 4):
                store = chats.ChatStore(root / "chats.json", wallet_storage=wallet,
                                        incremental_history=True, cold_history=True,
                                        active_cold_history=True)
                chat = store.create("fixture")
                store.append_many(chat.id, [("user", f"record {i}") for i in range(43)])
                self.assertTrue(store.flush())
                store.create("other")
                self.assertTrue(store.flush())
                self.assertEqual(store.release_inactive_messages(), 43)
                with patch.object(store, "_incremental_connection",
                                  wraps=store._incremental_connection) as connect:
                    self.assertEqual([m.text for _, m in chats.iter_transcript_rows(chat.messages, 1, 19)],
                                     [f"record {i}" for i in range(1, 19)])
                    self.assertEqual(connect.call_count, 3)
                    connect.reset_mock()
                    self.assertEqual([m.id for m in store.search("record 42")], [chat.id])
                    self.assertEqual(connect.call_count, 6)
                stream = chats.iter_transcript_rows(chat.messages)
                self.assertEqual(next(stream)[1].text, "record 0")
                store.close_wallet_session()
                with self.assertRaises(OSError):
                    next(stream)

    def test_cold_cache_is_global_and_read_only(self):
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            wallet = self._profile_session("a" * 64, root)
            store = chats.ChatStore(root / "chats.json", wallet_storage=wallet,
                                    incremental_history=True, cold_history=True)
            first = store.create("first")
            store.append("user", "first text")
            second = store.create("second")
            store.append("user", "second text")
            store.create("active")
            self.assertTrue(store.flush())
            self.assertEqual(store.release_inactive_messages(), 2)
            message = first.messages[0]
            message.text = "modified returned copy"
            self.assertEqual(first.messages[0].text, "first text")
            self.assertEqual(store._cold_page_cache[0][0], first.id + ":0")
            self.assertEqual(second.messages[0].text, "second text")
            self.assertEqual(store._cold_page_cache[0][0], second.id + ":0")
            self.assertFalse(hasattr(first.messages, "_cache"))
            self.assertTrue(store.set_active(second.id))
            self.assertIsNone(store._cold_page_cache)
            self.assertEqual(store.active().messages[0].text, "second text")
            self.assertTrue(store.flush())

    def test_cold_release_refuses_uncommitted_transcript(self):
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            wallet = self._profile_session("a" * 64, root)
            store = chats.ChatStore(path, wallet_storage=wallet,
                                    incremental_history=True, cold_history=True)
            old = store.create("old")
            store.append("user", "original")
            store.create("active")
            self.assertTrue(store.flush())
            old.add("assistant", "not committed")
            self.assertEqual(store.release_inactive_messages(), 0)
            self.assertIsInstance(old.messages, list)
            self.assertEqual(old.messages[-1].text, "not committed")
            store.save()
            self.assertTrue(store.flush())
            self.assertEqual(store.release_inactive_messages(), 2)

    def test_active_history_compacts_committed_prefix_and_appends_without_hydration(self):
        from blackchpok_ide import chat_store as chats
        from blackchpok_ide.transcript_recall import TranscriptRecall
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            wallet = self._profile_session("a" * 64, root)
            with patch.object(chats, "_INCREMENTAL_ROWS", 4):
                store = chats.ChatStore(path, wallet_storage=wallet, incremental_history=True,
                                        cold_history=True, active_cold_history=True)
                owner = store.create("fixture", workspace=str(root))
                store.append_many(owner.id, [("user", f"historical item {i}") for i in range(16)])
                self.assertTrue(store.flush())
                store.append("user", "uncommitted tail")
                self.assertEqual(store.release_active_messages(keep=4), 12)
                self.assertEqual(owner.messages.prefix_count, 12)
                self.assertEqual(len(owner.messages.tail), 5)
                self.assertEqual(owner.messages[0].text, "historical item 0")
                identity = chats.transcript_identity(owner.messages, 0)
                owner.messages.discard_cache()
                self.assertEqual(chats.transcript_identity(owner.messages, 0), identity)
                refs = dict(store._incremental_slots)
                with patch.object(store, "read_committed_page", side_effect=AssertionError("hydrated cold prefix")):
                    store.append("assistant", "new reply")
                    self.assertTrue(store.flush())
                self.assertEqual(store._incremental_slots[owner.id + ":0"], refs[owner.id + ":0"])
                restored = chats.ChatStore(path, wallet_storage=wallet, cold_history=True, active_cold_history=True)
                self.assertIsInstance(restored.active().messages, chats._PagedTranscript)
                self.assertEqual(len(restored.active().messages), 18)
                self.assertEqual(restored.active().messages[-1].text, "new reply")
                self.assertEqual(restored.active().messages[0].text, "historical item 0")
                recall = TranscriptRecall(restored)
                recalled = recall.find(owner.id, str(root), "first message", budget=1000,
                                       count=lambda text: len(text) // 3)
                self.assertIn("historical item 0", recalled)
                self.assertIn("historical item 0", restored.export_markdown(owner.id))
                self.assertTrue(restored.clear_messages(owner.id))
                self.assertTrue(restored.flush())
                self.assertEqual(chats.ChatStore(path, wallet_storage=wallet).active().messages, [])

    def test_paged_chat_releases_inactive_tail_after_commit_without_hydration(self):
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            wallet = self._profile_session("a" * 64, root)
            with patch.object(chats, "_INCREMENTAL_ROWS", 4):
                store = chats.ChatStore(root / "chats.json", wallet_storage=wallet,
                                        incremental_history=True, cold_history=True,
                                        active_cold_history=True)
                old = store.create("old")
                store.append_many(old.id, [("user", f"old {i}") for i in range(20)])
                self.assertTrue(store.flush())
                self.assertEqual(store.release_active_messages(keep=4, max_pages=2), 8)
                self.assertEqual(store.release_active_messages(keep=4, max_pages=2), 8)
                self.assertEqual(len(old.messages.tail), 4)
                store.append("assistant", "uncommitted")
                store.create("active")
                with store._save_lock:
                    self.assertEqual(store.release_inactive_messages(), 0)
                    self.assertEqual(store.release_active_messages(), 0)
                self.assertEqual(store.release_inactive_messages(), 0)
                self.assertIsInstance(old.messages, chats._PagedTranscript)
                self.assertTrue(store.flush())
                with patch.object(store, "read_committed_page",
                                  side_effect=AssertionError("hydrated cold prefix")):
                    self.assertEqual(store.release_inactive_messages(), 5)
                    self.assertTrue(store._save_sync())
                self.assertNotIsInstance(old.messages, chats._PagedTranscript)
                self.assertIsInstance(old.messages, chats._ColdTranscript)
                self.assertEqual(len(old.messages), 21)
                self.assertTrue(store.set_active(old.id))
                self.assertIsInstance(old.messages, chats._PagedTranscript)
                self.assertEqual(old.messages[-1].text, "uncommitted")
                self.assertEqual(old.messages[0].text, "old 0")
                self.assertTrue(store.flush())

    def test_snapshot_revision_uses_content_not_path_stat_identity(self):
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            wallet = self._profile_session("a" * 64, root)
            store = chats.ChatStore(path, wallet_storage=wallet)
            store.create("fixture")
            store.append("user", "first")
            self.assertTrue(store.flush())
            self.assertEqual(store._snapshot_revision, hashlib.sha256(path.read_bytes()).hexdigest())
            for i in range(3):
                store.append("assistant", str(i))
                self.assertTrue(store.flush())
                self.assertEqual(store._snapshot_revision, hashlib.sha256(path.read_bytes()).hexdigest())
            restored = chats.ChatStore(path, wallet_storage=wallet)
            self.assertEqual(restored._snapshot_revision, store._snapshot_revision)
            restored.append("assistant", "latest")
            self.assertTrue(restored.flush())
            self.assertFalse(store._save_sync())
            self.assertEqual(chats.ChatStore(path, wallet_storage=wallet).active().messages[-1].text, "latest")

    def test_snapshot_writer_detects_newer_generation_before_migration(self):
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            wallet = self._profile_session("a" * 64, root)
            first = chats.ChatStore(path, wallet_storage=wallet)
            first.create("fixture")
            first.append("user", "original")
            self.assertTrue(first.flush())
            stale = chats.ChatStore(path, wallet_storage=wallet, incremental_history=True)
            first.append("assistant", "latest")
            self.assertTrue(first.flush())
            original = path.read_bytes()
            self.assertFalse(stale._save_sync())
            self.assertEqual(path.read_bytes(), original)
            self.assertEqual(chats.ChatStore(path, wallet_storage=wallet).active().messages[-1].text,
                             "latest")

    def test_segmented_chat_exceeds_previous_aggregate_budget(self):
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            wallet = self._profile_session("a" * 64, root)
            with patch.object(chats, "_MAX_HISTORY_BYTES", 1024), \
                    patch.object(chats, "_SEGMENT_TARGET_BYTES", 512):
                store = chats.ChatStore(path, wallet_storage=wallet)
                first = store.create("first chat")
                rows = [("user", f"unique-message-{i} " + "я" * 100) for i in range(30)]
                store.append_many(first.id, rows)
                second = store.create("second chat")
                store.append("assistant", "other history")
                self.assertTrue(store.flush())
                original = path.read_bytes()
                self.assertTrue(original.startswith(chats._SEGMENT_MAGIC))
                self.assertGreater(len(original), 1024)
                self.assertNotIn(b"unique-message", original)
                restored = chats.ChatStore(path, wallet_storage=wallet)
                self.assertFalse(restored.storage_fault)
                self.assertEqual(restored.active_id, second.id)
                self.assertEqual([m.text for m in restored.get(first.id).messages],
                                 [text for _, text in rows])
                self.assertEqual(restored.get(second.id).messages[0].text, "other history")
                self.assertTrue(restored.clear_messages(first.id))
                self.assertTrue(restored.flush())
                self.assertEqual(chats.ChatStore(path, wallet_storage=wallet).get(first.id).messages, [])

    def test_segmented_history_detects_truncation_tampering_and_trailing_data(self):
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            wallet = self._profile_session("a" * 64, root)
            store = chats.ChatStore(path, wallet_storage=wallet)
            store.create("fixture")
            store.append("user", "original message")
            self.assertTrue(store.flush())
            original = path.read_bytes()
            offset = len(chats._SEGMENT_MAGIC) + 16 + 4 + 20
            altered = original[:offset] + bytes([original[offset] ^ 1]) + original[offset+1:]
            for damaged in (original[:-1], altered, original + b"x"):
                path.write_bytes(damaged)
                restored = chats.ChatStore(path, wallet_storage=wallet)
                self.assertTrue(restored.storage_fault)
                self.assertEqual(restored.chats, [])
                self.assertFalse(restored._save_sync())
                self.assertEqual(path.read_bytes(), damaged)

    def test_segmented_history_rejects_swapped_or_replayed_frames(self):
        import struct
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            wallet = self._profile_session("a" * 64, root)
            with patch.object(chats, "_SEGMENT_TARGET_BYTES", 128):
                store = chats.ChatStore(path, wallet_storage=wallet)
                store.create("fixture")
                store.append("user", "original")
                store.append("assistant", "reply")
                self.assertTrue(store.flush())
            original = path.read_bytes()
            pos = len(chats._SEGMENT_MAGIC) + 16
            header = original[:pos]
            frames = []
            while pos < len(original):
                size = struct.unpack(">I", original[pos:pos + 4])[0]
                frames.append(original[pos:pos + 4 + size])
                pos += 4 + size
            self.assertGreaterEqual(len(frames), 3)
            for invalid in ([frames[1], frames[0], *frames[2:]],
                            [frames[0], *frames],
                            frames[:-2] + frames[-1:]):
                damaged = header + b"".join(invalid)
                path.write_bytes(damaged)
                restored = chats.ChatStore(path, wallet_storage=wallet)
                self.assertTrue(restored.storage_fault)
                self.assertFalse(restored.flush())
                self.assertEqual(path.read_bytes(), damaged)

    def test_segmented_history_atomic_failure_keeps_previous_snapshot(self):
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            wallet = self._profile_session("a" * 64, root)
            store = chats.ChatStore(path, wallet_storage=wallet)
            store.create("fixture")
            store.append("user", "original")
            self.assertTrue(store.flush())
            original = path.read_bytes()
            store.append("assistant", "uncommitted")
            with patch.object(chats.durable_io, "publish_staged", side_effect=OSError("fixture")):
                self.assertFalse(store.flush())
            self.assertEqual(path.read_bytes(), original)
            self.assertEqual(list(root.glob(".chpok-chat-*")), [])
            self.assertTrue(store.flush())
            self.assertEqual(chats.ChatStore(path, wallet_storage=wallet).active().messages[-1].text,
                             "uncommitted")

    def test_existing_wallet_v1_history_migrates_to_segmented_format(self):
        from blackchpok_ide import chat_store as chats
        with TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "chats.json"
            wallet = self._profile_session("a" * 64, root)
            chat = chats.Chat(title="existing encrypted history")
            chat.add("user", "previous message")
            raw = json.dumps({"version": 1, "active": chat.id, "chats": [chat.to_dict()]}).encode()
            cipher = wallet.seal_profile_data("chat-history", chats._HISTORY_RECORD, raw)
            path.write_text(json.dumps({"protection": chats._HISTORY_PROTECTION,
                                        "ciphertext": base64.b64encode(cipher).decode("ascii")}))
            restored = chats.ChatStore(path, wallet_storage=wallet)
            self.assertEqual(restored.active().messages[0].text, "previous message")
            self.assertTrue(restored._save_sync())
            self.assertTrue(path.read_bytes().startswith(chats._SEGMENT_MAGIC))
            self.assertEqual(chats.ChatStore(path, wallet_storage=wallet).active().id, chat.id)

    def test_v2_round_trip_and_randomized_ciphertext(self):
        a = mesh.encrypt_cloud_vault(self.payload, self.password)
        b = mesh.encrypt_cloud_vault(self.payload, self.password)
        self.assertNotEqual(a, b)
        env = json.loads(base64.b64decode(a))
        self.assertEqual(env["v"], 2)
        self.assertEqual(len(base64.b64decode(env["nonce"])), 12)
        self.assertEqual(mesh.decrypt_cloud_vault(a, self.password), self.payload)
        self.assertEqual(mesh.decrypt_cloud_vault(b, self.password), self.payload)

    def test_wrong_password_and_modified_ciphertext_rejected(self):
        blob = mesh.encrypt_cloud_vault(self.payload, self.password)
        with self.assertRaises(ValueError):
            mesh.decrypt_cloud_vault(blob, "wrong")
        env = json.loads(base64.b64decode(blob))
        raw = bytearray(base64.b64decode(env["cipher"]))
        raw[0] ^= 1
        env["cipher"] = base64.b64encode(raw).decode()
        modified = base64.b64encode(json.dumps(env).encode()).decode()
        with self.assertRaises(ValueError):
            mesh.decrypt_cloud_vault(modified, self.password)

    def test_legacy_v1_remains_readable(self):
        salt = b"s" * 16
        dk = hashlib.pbkdf2_hmac("sha256", self.password.encode(), salt, 200_000, dklen=32)
        raw = json.dumps(self.payload).encode()
        stream = b"".join(hashlib.sha256(dk + i.to_bytes(4, "big")).digest()
                          for i in range((len(raw) // 32) + 1))
        cipher = bytes(a ^ b for a, b in zip(raw, stream))
        env = {"v": 1, "salt": base64.b64encode(salt).decode(),
               "cipher": base64.b64encode(cipher).decode(),
               "mac": hmac.new(dk, salt + cipher, hashlib.sha256).hexdigest()}
        blob = base64.b64encode(json.dumps(env).encode()).decode()
        self.assertEqual(mesh.decrypt_cloud_vault(blob, self.password), self.payload)
        with self.assertRaises(ValueError):
            mesh.decrypt_cloud_vault(blob, "wrong")

    def test_unknown_version_and_downgrade_rejected(self):
        blob = mesh.encrypt_cloud_vault(self.payload, self.password)
        env = json.loads(base64.b64decode(blob))
        for v in (1, 99):
            env["v"] = v
            with self.assertRaises(ValueError):
                mesh.decrypt_cloud_vault(base64.b64encode(json.dumps(env).encode()).decode(), self.password)

    def test_member_does_not_display_owner_diagnostics(self):
        diagnostic = Mock()
        chain = Mock()
        ui = SimpleNamespace(_owner_access_allowed=lambda: False, _owner_page=None,
                             _owner_diagnostic=diagnostic, _role_badge=Mock(),
                             node=SimpleNamespace(chain=chain))
        self.assertFalse(WalletCabinetDialog._sync_owner_access(ui))
        diagnostic.configure.assert_called_once_with(text="")
        diagnostic.pack_forget.assert_called_once_with()
        chain.owner_access_status.assert_not_called()


class CredentialSafetyTests(unittest.TestCase):
    def test_windows_hello_accepts_only_successful_verified_result(self):
        with patch.object(mesh.platform, "system", return_value="Windows"):
            for status, code, expected in (
                ("Verified", 0, True), ("Verified", 1, False),
                ("NotVerified", 0, False), ("DeviceNotPresent", 0, False),
                ("NotConfiguredForUser", 0, False), ("DisabledByPolicy", 0, False),
                ("Canceled", 0, False), ("", 0, False),
            ):
                with self.subTest(status=status, code=code):
                    result = SimpleNamespace(stdout=status, returncode=code)
                    with patch.object(mesh.subprocess, "run", return_value=result):
                        self.assertIs(mesh.verify_windows_hello_passkey()[0], expected)

    def test_windows_hello_fails_closed_when_unavailable(self):
        with patch.object(mesh.platform, "system", return_value="Windows"), \
                patch.object(mesh.subprocess, "run", side_effect=OSError):
            self.assertFalse(mesh.verify_windows_hello_passkey()[0])
        with patch.object(mesh.platform, "system", return_value="Linux"):
            self.assertFalse(mesh.verify_windows_hello_passkey()[0])

    def _chain_fixture(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        chain = mesh.BlackChpokChain.__new__(mesh.BlackChpokChain)
        chain.wallet_path = Path(temp.name) / "chpok_wallet.key"
        chain.chain_path = Path(temp.name) / "chpok_ledger.json"
        chain._save_wallet_fields = Mock()
        return chain

    def test_corrupt_wallet_is_not_replaced(self):
        chain = self._chain_fixture()
        raw = b"invalid wallet fixture"
        chain.wallet_path.write_bytes(raw)
        with self.assertRaises(PermissionError):
            chain._load_wallet()
        self.assertEqual(chain.wallet_path.read_bytes(), raw)
        chain._save_wallet_fields.assert_not_called()

    def test_missing_wallet_with_existing_ledger_is_not_recreated(self):
        chain = self._chain_fixture()
        chain.chain_path.write_text("[]", encoding="utf-8")
        with self.assertRaises(PermissionError):
            chain._load_wallet()
        self.assertFalse(chain.wallet_path.exists())
        chain._save_wallet_fields.assert_not_called()

    def test_existing_wallet_and_first_launch_keep_distinct_paths(self):
        chain = self._chain_fixture()
        secret = "a" * 64
        _, pub = mesh.generate_ed25519_keypair(secret)
        data = {"secret": secret, "address": mesh.address_from_pubkey(pub),
                "totp_secret": "fixture"}
        chain.wallet_path.write_text(json.dumps(data), encoding="utf-8")
        self.assertEqual(chain._load_wallet()[:2], (data["address"], secret))
        chain._save_wallet_fields.assert_not_called()
        chain.wallet_path.unlink()
        fresh = chain._load_wallet()
        self.assertNotEqual(fresh[1], secret)
        chain._save_wallet_fields.assert_called_once()


class WalletStorageBoundaryTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.chain = mesh.BlackChpokChain.__new__(mesh.BlackChpokChain)
        self.chain.wallet_path = Path(tmp.name) / "chpok_wallet.key"
        self.chain._uses_desktop_vault = False
        secret = "a" * 64
        _, pub = mesh.generate_ed25519_keypair(secret)
        self.data = {"secret": secret, "address": mesh.address_from_pubkey(pub),
                     "totp_secret_enc": "synthetic-encrypted", "totp_confirmed": True,
                     "auth_salt": "fixture-salt", "auth_verifier": "fixture-verifier",
                     "key_id": "fixture-id", "secret_hex": "fixture-key",
                     "gpu_allocation_pct": 75, "unknown_future_field": {"value": 42}}
        self.chain.address = self.data["address"]
        self.chain._secret = secret
        self.chain.totp_secret = ""
        self.chain.wallet_path.write_text(json.dumps(self.data), encoding="utf-8")

    def test_security_update_preserves_all_other_wallet_metadata(self):
        self.chain.update_security(google_email="fixture@example.invalid")
        updated = self.chain._read_wallet_data()
        self.assertEqual(updated, dict(self.data, google_email="fixture@example.invalid"))

    def test_gpu_and_2fa_preferences_preserve_unrelated_fields(self):
        self.assertEqual(self.chain.set_gpu_allocation_pct(55), 55)
        self.chain.save_2fa_settings(auto_lock_minutes=2, chat_require_2fa=True)
        self.assertEqual(self.chain._read_wallet_data(),
                         dict(self.data, gpu_allocation_pct=55, auto_lock_minutes=2,
                              chat_require_2fa=True))

    def test_identity_replacement_and_protection_removal_are_refused(self):
        before = self.chain.wallet_path.read_bytes()
        for changes in ({"secret": "b" * 64}, {"address": "different"},
                        {"totp_confirmed": False}, {"auth_verifier": ""}):
            with self.assertRaises(PermissionError):
                self.chain._update_wallet_data(changes)
        self.assertEqual(self.chain.wallet_path.read_bytes(), before)

    def test_missing_or_invalid_wallet_is_not_overwritten_by_preferences(self):
        self.chain.wallet_path.unlink()
        with self.assertRaises(PermissionError):
            self.chain.set_gpu_allocation_pct(60)
        self.assertFalse(self.chain.wallet_path.exists())
        self.chain.wallet_path.write_bytes(b"invalid")
        with self.assertRaises(ValueError):
            self.chain.set_gpu_allocation_pct(60)
        self.assertEqual(self.chain.wallet_path.read_bytes(), b"invalid")

    def test_existing_wallet_cannot_be_recreated(self):
        before = self.chain.wallet_path.read_bytes()
        with self.assertRaises(PermissionError):
            self.chain._update_wallet_data(self.data, create=True)
        self.assertEqual(self.chain.wallet_path.read_bytes(), before)

    def test_incomplete_password_verifier_does_not_authorize(self):
        data = dict(self.data)
        del data["auth_verifier"]
        self.chain.wallet_path.write_text(json.dumps(data), encoding="utf-8")
        with self.assertRaises(PermissionError):
            self.chain.verify_pin_password("fixture", "1234")


class LegacyRecoverySafetyTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name)
        self.wallet = self.base / "chpok_wallet.key"
        self.legacy = self.base / "chpok_wallet.json"
        self.identity = self.base / "user_identity.key"
        secret = "a" * 64
        _, pub = mesh.generate_ed25519_keypair(secret)
        self.data = {"secret": secret, "address": mesh.address_from_pubkey(pub)}
        self.raw = json.dumps(self.data).encode()
        self.password = "synthetic recovery passphrase"

    def test_legacy_migration_preserves_original_files(self):
        self.legacy.write_bytes(self.raw)
        split = {"wallet": self.data["address"], "key_id": "fixture-id", "secret_hex": "fixture-key"}
        original = json.dumps(split).encode()
        self.identity.write_bytes(original)
        mesh.migrate_legacy_wallet_files(self.base)
        self.assertEqual(json.loads(self.wallet.read_bytes()), dict(self.data, **split))
        self.assertEqual(self.legacy.read_bytes(), self.raw)
        self.assertEqual(self.identity.read_bytes(), original)

    def test_invalid_legacy_and_conflicting_split_do_not_create_wallet(self):
        self.legacy.write_bytes(b"invalid")
        with self.assertRaises(PermissionError):
            mesh.migrate_legacy_wallet_files(self.base)
        self.assertFalse(self.wallet.exists())
        self.assertEqual(self.legacy.read_bytes(), b"invalid")
        self.legacy.write_bytes(self.raw)
        self.identity.write_text(json.dumps({"wallet": "another", "key_id": "id",
                                            "secret_hex": "secret"}))
        with self.assertRaises(PermissionError):
            mesh.migrate_legacy_wallet_files(self.base)
        self.assertFalse(self.wallet.exists())
        self.assertEqual(self.legacy.read_bytes(), self.raw)

    def test_discovery_refuses_invalid_or_conflicting_wallets(self):
        for name in ("Desktop", "Downloads"):
            (self.base / name).mkdir()
        dest = self.base / "chain"
        dest.mkdir()
        a = self.base / "Desktop" / "chpok_wallet.key"
        b = self.base / "Downloads" / "chpok_wallet.key"
        a.write_bytes(b"invalid")
        with patch.object(mesh.Path, "home", return_value=self.base):
            with self.assertRaises(PermissionError):
                mesh.discover_existing_key_files(dest)
            self.assertFalse((dest / self.wallet.name).exists())
            a.write_bytes(self.raw)
            b.write_text(json.dumps(dict(self.data, gpu_allocation_pct=50)))
            with self.assertRaises(PermissionError):
                mesh.discover_existing_key_files(dest)
            b.unlink()
            mesh.discover_existing_key_files(dest)
        self.assertEqual((dest / self.wallet.name).read_bytes(), self.raw)

    def test_legacy_restore_cannot_replace_wallet_or_skip_2fa(self):
        chain = mesh.BlackChpokChain.__new__(mesh.BlackChpokChain)
        chain.wallet_path = self.wallet
        chain.owner_key_path = self.base / "owner_master.key"
        chain.address, chain._secret = self.data["address"], self.data["secret"]
        chain.totp_secret = mesh.generate_totp_secret()
        chain.get_onchain_2fa_commitment = Mock(return_value="")
        current = dict(self.data, totp_confirmed=True, totp_secret_enc="fixture", gpu_allocation_pct=55)
        raw = json.dumps(current).encode()
        self.wallet.write_bytes(raw)
        backup = mesh.encrypt_cloud_vault(dict(self.data, totp_secret=chain.totp_secret), self.password)
        with self.assertRaises(PermissionError):
            chain.restore_encrypted_vault(backup, self.password)
        code = mesh.compute_totp_code(chain.totp_secret)
        self.assertEqual(chain.restore_encrypted_vault(backup, self.password, code), chain.address)
        self.assertEqual(self.wallet.read_bytes(), raw)
        wrong = mesh.encrypt_cloud_vault(dict(self.data, secret="b"*64), self.password)
        with self.assertRaises(PermissionError):
            chain.restore_encrypted_vault(wrong, self.password, code)
        self.assertEqual(chain._secret, self.data["secret"])
        self.assertEqual(self.wallet.read_bytes(), raw)

    def test_legacy_restore_rejects_unverified_owner(self):
        chain = mesh.BlackChpokChain.__new__(mesh.BlackChpokChain)
        chain.wallet_path = self.wallet
        chain.owner_key_path = self.base / "owner_master.key"
        chain.address, chain._secret = self.data["address"], self.data["secret"]
        chain.totp_secret = ""
        chain.get_onchain_2fa_commitment = Mock(return_value="")
        self.wallet.write_bytes(self.raw)
        backup = mesh.encrypt_cloud_vault(dict(self.data, owner_master={"private_key": "fake"}), self.password)
        with self.assertRaises(PermissionError):
            chain.restore_encrypted_vault(backup, self.password)
        self.assertFalse(chain.owner_key_path.exists())
        self.assertEqual(self.wallet.read_bytes(), self.raw)


class GeneratedRecoveryPhraseTests(unittest.TestCase):
    def test_bip39_256_bit_zero_entropy_vector(self):
        from blackchpok_ide import recovery_phrase as phrase
        self.assertEqual(len(phrase.WORDS), 2048)
        self.assertEqual(len(set(phrase.WORDS)), 2048)
        expected = " ".join(["abandon"] * 23 + ["art"])
        self.assertEqual(phrase.encode_entropy(bytes(32)), expected)
        with self.assertRaises(ValueError):
            phrase.encode_entropy(bytes(16))

    def test_generator_uses_fresh_256_bit_entropy_and_confirmation(self):
        from blackchpok_ide import recovery_phrase as phrase
        with patch.object(phrase.secrets, "token_bytes", side_effect=[bytes(32), bytes([255])*32]) as rng:
            first, second = phrase.generate(), phrase.generate()
        self.assertEqual([call.args for call in rng.call_args_list], [(32,), (32,)])
        self.assertEqual(len(first.split()), 24)
        self.assertEqual(len(second.split()), 24)
        self.assertNotEqual(first, second)
        self.assertTrue(phrase.matches(first, "  " + first.replace(" ", "\n") + "  "))
        self.assertFalse(phrase.matches(first, second))
        self.assertFalse(phrase.matches(first, None))

    def test_plaintext_export_is_explicit_and_never_overwrites(self):
        from blackchpok_ide import recovery_phrase as phrase
        with TemporaryDirectory() as folder:
            target = Path(folder) / "member.txt"
            generated = phrase.encode_entropy(bytes(32))
            phrase.save_text(target, generated, role="MEMBER")
            original = target.read_bytes()
            lines = original.decode("utf-8").splitlines()
            self.assertIn("Role: MEMBER", lines)
            self.assertEqual(lines[-24:], [f"{i:02d}. {word}" for i, word in enumerate(generated.split(), 1)])
            with self.assertRaises(FileExistsError):
                phrase.save_text(target, phrase.encode_entropy(bytes([255])*32))
            self.assertEqual(target.read_bytes(), original)
            with self.assertRaises(ValueError):
                phrase.save_text(Path(folder) / "member.json", generated)

    def test_generated_phrase_is_compatible_with_existing_encryption(self):
        from blackchpok_ide import recovery_phrase as phrase
        generated = phrase.encode_entropy(bytes(32))
        encrypted = mesh.encrypt_cloud_vault({"fixture": "synthetic"}, generated)
        self.assertEqual(mesh.decrypt_cloud_vault(encrypted, generated), {"fixture": "synthetic"})


    def test_numbered_recovery_export_preserves_all_words_and_role(self):
        from blackchpok_ide import recovery_phrase as phrase
        generated = phrase.encode_entropy(bytes([255])*32)
        lines = phrase.numbered_text(generated, "OWNER").splitlines()
        self.assertIn("Role: OWNER", lines)
        self.assertEqual(" ".join(line.split(". ", 1)[1] for line in lines[-24:]), generated)
        with self.assertRaises(ValueError):
            phrase.numbered_text(generated, "unknown")
        with self.assertRaises(ValueError):
            phrase.numbered_text("invalid")

    def test_word_confirmation_rejects_wrong_order_and_reused_button(self):
        from blackchpok_ide import recovery_phrase as phrase
        generated = phrase.encode_entropy(bytes(32))
        state = phrase.WordOrderConfirmation(generated)
        self.assertNotEqual(state.choices, tuple(generated.split()))
        self.assertCountEqual(state.choices, generated.split())
        wrong = state.choices.index("art")
        self.assertFalse(state.choose(wrong))
        self.assertEqual(state.selected, ())
        first = state.choices.index("abandon")
        self.assertTrue(state.choose(first))
        self.assertFalse(state.choose(first))
        self.assertFalse(state.choose(-1))
        self.assertFalse(state.choose(True))
        self.assertFalse(state.complete)

    def test_word_confirmation_duplicate_words_undo_clear_and_complete(self):
        from blackchpok_ide import recovery_phrase as phrase
        generated = phrase.encode_entropy(bytes(32))
        state = phrase.WordOrderConfirmation(generated)
        first = state.choices.index("abandon")
        self.assertTrue(state.choose(first))
        state.undo()
        self.assertEqual(state.selected, ())
        self.assertTrue(state.choose(first))
        state.clear()
        self.assertEqual(state.selected, ())
        for position, word in enumerate(generated.split(), 1):
            index = next(i for i, value in enumerate(state.choices)
                         if value == word and i not in state.selected)
            self.assertTrue(state.choose(index))
            self.assertEqual(state.complete, position == 24)
        self.assertEqual(len(set(state.selected)), 24)
        self.assertFalse(state.choose(first))
        state.undo()
        self.assertFalse(state.complete)
        self.assertTrue(state.choose(state.choices.index("art")))
        self.assertTrue(state.complete)
        state.clear()
        self.assertFalse(state.complete)


class OwnerCheckpointCardTests(unittest.TestCase):
    def test_card_roundtrip_is_nonsecret_and_never_overwrites(self):
        from blackchpok_ide import owner_checkpoint_card as card
        with TemporaryDirectory() as folder:
            path = Path(folder) / "checkpoint.txt"
            pair = ("a"*32, "b"*64)
            card.save_card(path, *pair)
            self.assertEqual(card.load_card(path), pair)
            self.assertEqual(path.read_text(), card.format_card(*pair))
            with self.assertRaises(FileExistsError):
                card.save_card(path, "c"*32, "d"*64)
            self.assertEqual(card.load_card(path), pair)

    def test_malformed_and_oversized_checkpoint_files_fail_closed(self):
        from blackchpok_ide import owner_checkpoint_card as card
        with TemporaryDirectory() as folder:
            path = Path(folder) / "checkpoint.txt"
            for data in ("invalid", card.format_card("a"*32, "b"*64) + "SHA256: extra",
                         "x"*8193, card.format_card("a"*32, "b"*64).replace("b"*64, "bad")):
                path.write_text(data, encoding="utf-8")
                with self.assertRaises(ValueError):
                    card.load_card(path)

    def test_numbered_owner_import_checks_role_order_and_checksum(self):
        from blackchpok_ide import owner_checkpoint_card as card, recovery_phrase as phrase
        generated = phrase.encode_entropy(bytes(32))
        with TemporaryDirectory() as folder:
            path = Path(folder) / "owner.txt"
            phrase.save_text(path, generated, role="OWNER")
            self.assertEqual(card.load_owner_phrase(path), generated)
            original = path.read_text()
            for bad in (original.replace("Role: OWNER", "Role: MEMBER"),
                        original.replace("02. abandon", "01. abandon"),
                        original.replace("24. art", "24. abandon")):
                path.write_text(bad, encoding="utf-8")
                with self.assertRaises(ValueError):
                    card.load_owner_phrase(path)


    def test_history_recovery_file_is_independent_of_member_and_owner_roles(self):
        from blackchpok_ide import owner_checkpoint_card as card, recovery_phrase as phrase
        generated = phrase.encode_entropy(bytes([255])*32)
        with TemporaryDirectory() as folder:
            path = Path(folder) / "history.txt"
            phrase.save_text(path, generated, role="HISTORY")
            self.assertEqual(card.load_recovery_phrase(path, "HISTORY"), generated)
            for role in ("MEMBER", "OWNER"):
                with self.assertRaises(ValueError):
                    card.load_recovery_phrase(path, role)

    def test_explicit_recovery_import_keeps_role_checksum_and_full_format(self):
        from blackchpok_ide import owner_checkpoint_card as card, recovery_phrase as phrase
        generated = phrase.encode_entropy(bytes(32))
        with TemporaryDirectory() as folder:
            path = Path(folder) / "history.txt"
            original = phrase.numbered_text(generated, "HISTORY")
            path.write_bytes(b"\xef\xbb\xbf" + original.replace("\n", "\r\n").encode())
            self.assertEqual(card.load_recovery_phrase(path, "HISTORY", user_selected=True), generated)
            for bad in (original.replace("Role: HISTORY", "Role: OWNER"),
                        original.replace("Words: 24", "Words: 24\nRole: OWNER"),
                        original.replace("24. art", "24. abandon"),
                        original + "extra", "x" * 8193):
                path.write_text(bad, encoding="utf-8")
                with self.assertRaises(ValueError):
                    card.load_recovery_phrase(path, "HISTORY", user_selected=True)

    def test_explicit_virtual_recovery_import_requires_two_identical_reads(self):
        import os
        from blackchpok_ide import skill_security as sec
        with TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            path = root / "history.txt"
            path.write_bytes(b"fixture")
            other = root / "other.txt"
            other.write_bytes(b"changed")
            identity = (1, 0, 0, 7, 0, 1, 0, 0)
            # Mock only the native virtual-disk metadata/read boundary.
            # Never touch a real cloud account or private recovery file.
            for changed in (False, True):
                files = iter((path, other if changed else path))
                def open_virtual(candidate, *, selected_recovery_import=False):
                    self.assertTrue(selected_recovery_import)
                    self.assertEqual(candidate, path)
                    return os.open(next(files), os.O_RDONLY | getattr(os, "O_BINARY", 0)), identity
                with patch.object(sec, "read_bounded_bytes", side_effect=PermissionError("skill-not-regular")), \
                        patch.object(sec.os, "name", "nt"), \
                        patch.object(sec, "Path", side_effect=lambda value: value), \
                        patch.object(sec, "checked_skill_path", return_value=path), \
                        patch.object(sec, "_windows_read_handle", side_effect=open_virtual) as native:
                    if changed:
                        with self.assertRaisesRegex(PermissionError, "recovery-import-changed"):
                            sec._read_selected_recovery_bytes(path)
                    else:
                        self.assertEqual(sec._read_selected_recovery_bytes(path), b"fixture")
                    self.assertEqual(native.call_count, 2)

    def test_virtual_recovery_import_never_falls_back_on_other_security_denials(self):
        from blackchpok_ide import skill_security as sec
        with TemporaryDirectory() as folder:
            path = Path(folder) / "history.txt"
            for reason in ("skill-link", "file-size-limit", "skill-file-changed"):
                with patch.object(sec, "read_bounded_bytes", side_effect=PermissionError(reason)), \
                        patch.object(sec.os, "name", "nt"), \
                        patch.object(sec, "Path", side_effect=lambda value: value), \
                        patch.object(sec, "_windows_read_handle") as native:
                    with self.assertRaises(PermissionError):
                        sec._read_selected_recovery_bytes(path)
                    native.assert_not_called()

    def test_new_member_recovery_file_has_separate_role(self):
        from blackchpok_ide import owner_checkpoint_card as card, recovery_phrase as phrase
        generated = phrase.encode_entropy(bytes(32))
        with TemporaryDirectory() as folder:
            path = Path(folder) / "new-member.txt"
            phrase.save_text(path, generated, role="NEW_MEMBER")
            self.assertEqual(card.load_recovery_phrase(path, "NEW_MEMBER"), generated)
            for role in ("MEMBER", "OWNER", "HISTORY"):
                with self.assertRaises(ValueError):
                    card.load_recovery_phrase(path, role)

    def test_selected_recovery_import_all_roles_remain_isolated(self):
        from blackchpok_ide import owner_checkpoint_card as card, recovery_phrase as phrase
        roles = ("MEMBER", "OWNER", "HISTORY", "NEW_MEMBER")
        generated = phrase.encode_entropy(bytes(32))
        with TemporaryDirectory() as folder:
            path = Path(folder) / "recovery.txt"
            for source_role in roles:
                path.write_text(phrase.numbered_text(generated, source_role), encoding="utf-8")
                for requested_role in roles:
                    with self.subTest(source_role=source_role, requested_role=requested_role):
                        if source_role == requested_role:
                            self.assertEqual(card.load_recovery_phrase(
                                path, requested_role, user_selected=True), generated)
                        else:
                            with self.assertRaises(ValueError):
                                card.load_recovery_phrase(
                                    path, requested_role, user_selected=True)

    def test_checkpoint_card_never_uses_virtual_credential_import(self):
        from blackchpok_ide import owner_checkpoint_card as card, skill_security as sec
        with TemporaryDirectory() as folder:
            path = Path(folder) / "checkpoint.txt"
            path.write_text(card.format_card("a"*32, "b"*64), encoding="utf-8")
            with patch.object(sec, "read_bounded_bytes",
                              side_effect=PermissionError("skill-not-regular")), \
                    patch.object(sec, "_read_selected_recovery_bytes") as relaxed:
                with self.assertRaises(ValueError):
                    card.load_card(path)
                with self.assertRaises(ValueError):
                    card.load_recovery_phrase(path, "OWNER")
                relaxed.assert_not_called()

    def test_selected_virtual_import_rejects_changed_metadata_even_for_identical_bytes(self):
        import os
        from blackchpok_ide import skill_security as sec
        with TemporaryDirectory() as folder:
            path = Path(folder).resolve() / "history.txt"
            path.write_bytes(b"fixture")
            identity = (1, 0, 0, 7, 0, 1, 0, 0)
            for changed_identity in ((2, 0, 0, 7, 0, 1, 0, 0),
                                     (1, 0, 0, 7, 0, 2, 0, 0)):
                identities = iter((identity, changed_identity))

                def open_virtual(candidate, *, selected_recovery_import=False):
                    self.assertTrue(selected_recovery_import)
                    self.assertEqual(candidate, path)
                    metadata = next(identities)
                    return os.open(path, os.O_RDONLY | getattr(os, "O_BINARY", 0)), metadata

                with self.subTest(metadata=changed_identity), \
                        patch.object(sec, "read_bounded_bytes",
                                     side_effect=PermissionError("skill-not-regular")), \
                        patch.object(sec.os, "name", "nt"), \
                        patch.object(sec, "Path", side_effect=lambda value: value), \
                        patch.object(sec, "checked_skill_path", return_value=path), \
                        patch.object(sec, "_windows_read_handle", side_effect=open_virtual) as native:
                    with self.assertRaisesRegex(PermissionError, "recovery-import-changed"):
                        sec._read_selected_recovery_bytes(path)
                    self.assertEqual(native.call_count, 2)

