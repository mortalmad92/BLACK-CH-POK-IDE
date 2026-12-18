import unittest
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from blackchpok_light import reward_binding as rb, relay_policy as rp

class RelayPolicyTests(unittest.TestCase):
    def setUp(self):
        self.issuer,self.relay,self.peer=[Ed25519PrivateKey.generate() for _ in range(3)]
        self.clock=[100]
        self.opts=dict(scope="a"*64,relay=rb.public_hex(self.relay),issuer=rb.public_hex(self.issuer),
                       allowed=frozenset({"CHAT_ENVELOPE"}),clock=lambda:self.clock[0],global_quota=5)
        self.policy=rp.RelayPolicy(**self.opts)
        self.peer_id=rb.public_hex(self.peer)
        self.circuit="b"*64
        self.args=dict(scope=self.opts["scope"],instance=self.policy.instance,relay=self.opts["relay"],
                       peer=self.peer_id,circuit=self.circuit,kind="CHAT_ENVELOPE",issued=100,expires=110,quota=4)
        self.frame=dict(authenticated_peer=self.peer_id,circuit=self.circuit,kind="CHAT_ENVELOPE",
                        sequence=0,payload=b"abc")

    def test_bound_class_peer_sequence_and_quota(self):
        ticket=rp.issue(self.issuer,**self.args)
        self.policy.admit(ticket,authenticated_peer=self.peer_id)
        for change in (dict(kind="CHAIN_PUBLIC"),dict(authenticated_peer=self.opts["issuer"]),dict(sequence=1)):
            with self.assertRaises(PermissionError):
                self.policy.accept_frame(**dict(self.frame,**change))
        self.assertEqual(self.policy.accept_frame(**self.frame)["bytes"],3)
        with self.assertRaises(PermissionError):
            self.policy.accept_frame(**self.frame)
        with self.assertRaises(PermissionError):
            self.policy.accept_frame(**dict(self.frame,sequence=1,payload=b"ab"))
        self.policy.revoke(self.circuit)
        with self.assertRaises(PermissionError):
            self.policy.admit(ticket,authenticated_peer=self.peer_id)
        with self.assertRaises(PermissionError):
            self.policy.accept_frame(**dict(self.frame,sequence=1,payload=b"x"))

    def test_concurrent_replay_and_global_budget_cannot_double_consume(self):
        from concurrent.futures import ThreadPoolExecutor
        self.policy.admit(rp.issue(self.issuer,**self.args),authenticated_peer=self.peer_id)
        def attempt(_):
            try:
                self.policy.accept_frame(**self.frame)
                return True
            except PermissionError:
                return False
        with ThreadPoolExecutor(max_workers=8) as pool:
            self.assertEqual(sum(pool.map(attempt,range(32))),1)
        self.assertEqual(self.policy.used,3)
        second=dict(self.args,circuit="c"*64)
        self.policy.admit(rp.issue(self.issuer,**second),authenticated_peer=self.peer_id)
        with self.assertRaises(PermissionError):
            self.policy.accept_frame(**dict(self.frame,circuit="c"*64))
        self.assertEqual(self.policy.used,3)

    def test_restarts_and_tampering_reject_old_tickets(self):
        ticket=rp.issue(self.issuer,**self.args)
        with self.assertRaises(PermissionError):
            rp.RelayPolicy(**self.opts).admit(ticket,authenticated_peer=self.peer_id)
        with self.assertRaises(PermissionError):
            self.policy.admit(dict(ticket,signature="0"*128),authenticated_peer=self.peer_id)
        with self.assertRaises(ValueError):
            rp.issue(self.issuer,**dict(self.args,kind="ARBITRARY_PROXY"))
        self.policy.admit(ticket,authenticated_peer=self.peer_id)
        self.clock[0]=110
        with self.assertRaises(PermissionError):
            self.policy.accept_frame(**self.frame)
        self.clock[0]=101
        with self.assertRaises(PermissionError):
            self.policy.admit(ticket,authenticated_peer=self.peer_id)
