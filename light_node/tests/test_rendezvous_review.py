import secrets
import unittest
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from blackchpok_light import rendezvous_review as rr, reward_binding as rb

class OpaqueRendezvousTests(unittest.TestCase):
    def setUp(self):
        self.key,self.other=[Ed25519PrivateKey.generate() for _ in range(2)]
        self.publisher,self.other_pub=[rb.public_hex(k) for k in (self.key,self.other)]
        self.secret=secrets.token_bytes(32)
        self.scope="a"*64
        self.clock=[120]
        self.args=dict(secret=self.secret,scope=self.scope,relay="b"*64,circuit="c"*64,now=120)
        self.open_args=dict(secret=self.secret,scope=self.scope,publisher=self.publisher,now=120)
        self.directory=rr.OpaqueDirectory(self.scope,approved_publishers=frozenset({self.publisher,self.other_pub}),clock=lambda:self.clock[0])

    def test_opaque_lookup_rotation_and_expiry(self):
        value=rr.publish_record(self.key,**self.args)
        self.assertEqual(set(value),rr.FIELDS)
        self.assertNotIn(self.publisher,str(value))
        self.assertNotIn(self.args["relay"],str(value))
        self.assertTrue(self.directory.publish(value,authenticated_publisher=self.publisher))
        self.assertFalse(self.directory.publish(value,authenticated_publisher=self.publisher))
        token=rr.handle(self.secret,scope=self.scope,publisher=self.publisher,now=120)
        found=self.directory.lookup(token)
        self.assertEqual(rr.open_record(found,**self.open_args)["circuit"],"c"*64)
        self.clock[0]=240
        self.assertIsNone(self.directory.lookup(token))
        self.assertNotEqual(token,rr.handle(self.secret,scope=self.scope,publisher=self.publisher,now=240))
        with self.assertRaises(PermissionError):
            self.directory.publish(value,authenticated_publisher=self.publisher)

    def test_wrong_invite_tampering_and_immutable_handle(self):
        record=rr.publish_record(self.key,**self.args)
        for opts in (dict(secret=secrets.token_bytes(32)),dict(publisher=self.other_pub),dict(scope="d"*64)):
            with self.assertRaises(PermissionError):
                rr.open_record(record,**dict(self.open_args,**opts))
        raw=bytes.fromhex(record["ciphertext"])
        changed=dict(record,ciphertext=(raw[:-1]+bytes([raw[-1]^1])).hex())
        with self.assertRaises(PermissionError):
            rr.open_record(changed,**self.open_args)
        self.directory.publish(record,authenticated_publisher=self.publisher)
        with self.assertRaises(PermissionError):
            self.directory.publish(changed,authenticated_publisher=self.publisher)
        with self.assertRaises(PermissionError):
            self.directory.publish(record,authenticated_publisher=self.other_pub)
        with self.assertRaises(PermissionError):
            self.directory.publish(record,authenticated_publisher="f"*64)

    def test_clock_rollback_disables_directory_and_quota(self):
        for i in range(rr.MAX_PER_PUBLISHER):
            value=rr.publish_record(self.key,**dict(self.args,secret=secrets.token_bytes(32)))
            self.directory.publish(value,authenticated_publisher=self.publisher)
        with self.assertRaises(PermissionError):
            self.directory.publish(rr.publish_record(self.key,**self.args),authenticated_publisher=self.publisher)
        self.clock[0]=119
        with self.assertRaises(PermissionError):
            self.directory.lookup("a"*64)
        self.clock[0]=240
        with self.assertRaises(PermissionError):
            self.directory.lookup("a"*64)
