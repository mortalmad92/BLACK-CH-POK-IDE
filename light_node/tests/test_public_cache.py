import hashlib
import os
from pathlib import Path
import tempfile
import unittest
from blackchpok_light.public_cache import PublicCache,SLOTS

class PublicCacheTests(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root=Path(tmp.name)
        self.now=100
        self.opts=dict(scope="a"*64,key=os.urandom(32),clock=lambda:self.now)
    def offer(self,cache,body):
        digest=hashlib.sha256(body).hexdigest()
        cache.offer(body,expected_sha256=digest)
        return digest
    def test_dirty_minute_and_two_encrypted_slots(self):
        cache=PublicCache(self.root,**self.opts)
        first=b"synthetic public checkpoint one"
        digest=self.offer(cache,first)
        self.assertTrue(cache.flush_due())
        self.offer(cache,first)
        self.assertFalse(cache.flush_due())
        second=b"synthetic public checkpoint two"
        next_digest=self.offer(cache,second)
        self.now=159
        self.assertFalse(cache.flush_due())
        self.now=160
        self.assertTrue(cache.flush_due())
        self.assertEqual(set(p.name for p in self.root.iterdir()),set(SLOTS))
        self.assertNotIn(first,(self.root/SLOTS[0]).read_bytes())
        self.assertNotIn(second,(self.root/SLOTS[1]).read_bytes())
        reopened=PublicCache(self.root,**self.opts)
        self.assertEqual(reopened.recover(next_digest),second)
        self.assertEqual(reopened.recover(digest),first)
        self.offer(reopened,b"synthetic public checkpoint three")
        self.now=161
        self.assertFalse(reopened.flush_due())
        self.now=220
        self.assertTrue(reopened.flush_due())
        self.assertEqual(len(list(self.root.iterdir())),2)
        with self.assertRaises(PermissionError):
            reopened.recover(digest)
    def test_torn_slot_wrong_key_and_unpinned_checkpoint(self):
        cache=PublicCache(self.root,**self.opts)
        first=self.offer(cache,b"first public checkpoint")
        cache.flush_due()
        self.now=160
        second=self.offer(cache,b"second public checkpoint")
        cache.flush_due()
        (self.root/SLOTS[1]).write_bytes(b"torn ciphertext")
        reopened=PublicCache(self.root,**self.opts)
        self.assertEqual(reopened.recover(first),b"first public checkpoint")
        with self.assertRaises(PermissionError):
            reopened.recover(second)
        with self.assertRaises(PermissionError):
            PublicCache(self.root,**dict(self.opts,key=os.urandom(32)))
        with self.assertRaises(ValueError):
            reopened.offer(b"unverified",expected_sha256="a"*64)
