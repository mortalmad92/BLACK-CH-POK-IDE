import os
import socket
import time
import unittest
from concurrent.futures import ThreadPoolExecutor
from cryptography.exceptions import UnsupportedAlgorithm
from blackchpok_light import recovery_capsule as cap,recovery_link as link
from blackchpok_light import hybrid_session as hs,review_channel as rc

class CapsuleTests(unittest.TestCase):
    def setUp(self):
        self.now=100
        self.key=os.urandom(32)
        self.scope="a"*64
        self.owner="b"*64
        self.handle="c"*64
        self.data=b"synthetic task checkpoint"
        self.opts=dict(key=self.key,scope=self.scope,owner=self.owner,handle=self.handle,now=self.now)
    def capsule(self,generation=1):
        return cap.seal(self.data,**self.opts,generation=generation,expires=160)
    def vault(self):
        vault=cap.VolatileVault(scope=self.scope,approved_owners=frozenset({self.owner}),clock=lambda:self.now)
        self.addCleanup(vault.close)
        return vault

    def test_exact_revision_recovery_and_expiry(self):
        vault=self.vault()
        first=self.capsule()
        self.assertNotIn(self.data,first)
        digest=vault.put(self.owner,first)
        self.assertEqual(cap.restore(vault.get(self.owner,self.handle,digest),**self.opts,
                           generation=1,expected_digest=digest),self.data)
        self.assertEqual(vault.put(self.owner,first),digest)
        second=self.capsule(2)
        vault.put(self.owner,second)
        with self.assertRaises(PermissionError):
            vault.put(self.owner,first)
        with self.assertRaises(PermissionError):
            vault.remove(self.owner,self.handle,digest)
        with self.assertRaises(PermissionError):
            vault.get("d"*64,self.handle,cap.digest(second))
        self.now=160
        self.assertEqual(vault.sweep(),0)
        with self.assertRaises(PermissionError):
            vault.get(self.owner,self.handle,cap.digest(second))

    def test_idle_capsules_are_pruned_without_new_requests(self):
        vault=self.vault()
        vault.put(self.owner,self.capsule())
        self.now=160
        end=time.monotonic()+3
        while time.monotonic()<end:
            with vault._lock:
                if not vault._rows:
                    break
            time.sleep(0.05)
        else:
            self.fail("Idle expiry worker retained capsule")

    def test_wrong_key_scope_commitment_and_tamper(self):
        record=self.capsule()
        for change in (dict(key=os.urandom(32)),dict(scope="d"*64),dict(owner="e"*64),
                       dict(generation=2),dict(expected_digest="f"*64)):
            options=dict(self.opts,generation=1,expected_digest=cap.digest(record))
            with self.assertRaises(PermissionError):
                cap.restore(record,**dict(options,**change))
        modified=record[:-1]+bytes([record[-1]^1])
        with self.assertRaises(PermissionError):
            cap.restore(modified,**self.opts,generation=1,expected_digest=cap.digest(modified))

    def test_quota_and_rollback(self):
        vault=self.vault()
        for i in range(cap.MAX_PER_OWNER):
            record=cap.seal(self.data,**dict(self.opts,handle=f"{i:064x}"),generation=1,expires=160)
            vault.put(self.owner,record)
        with self.assertRaises(PermissionError):
            vault.put(self.owner,self.capsule())
        self.now=99
        with self.assertRaises(PermissionError):
            vault.sweep()
        self.now=101
        with self.assertRaises(PermissionError):
            vault.put(self.owner,self.capsule())

    def test_short_recovery_deadline_reserves_time_for_alternate_peer(self):
        from unittest.mock import Mock, patch
        first, second = [Mock(spec=rc._Channel) for _ in range(2)]
        for ch, peer in ((first, "d"*64), (second, "e"*64)):
            ch.scope, ch.local, ch.peer = self.scope, self.owner, peer
        clock = [100.0]
        def fail_send(kind, payload, *, deadline):
            self.assertEqual(deadline, 101.0)
            clock[0] = deadline
            raise TimeoutError("first peer unavailable")
        first.send.side_effect = fail_send
        record = self.capsule()
        second.receive.return_value = link.DATA + record
        with patch.object(link.time, "monotonic", side_effect=lambda: clock[0]):
            plain, recovered, peer = link.recover(
                (first, second), **self.opts, generation=1,
                expected_digest=cap.digest(record), deadline=102.0)
        self.assertEqual((plain, recovered, peer), (self.data, record, second.peer))
        first.close.assert_called_once()
        second.send.assert_called_once_with(link.KIND,
            link.GET + bytes.fromhex(self.handle) + bytes.fromhex(cap.digest(record)),
            deadline=102.0)

    def test_invalid_recovery_deadline_does_not_dispatch(self):
        from unittest.mock import Mock, patch
        ch = Mock(spec=rc._Channel)
        ch.scope, ch.local, ch.peer = self.scope, self.owner, "d"*64
        record = self.capsule()
        for deadline in (99.0, 100.0, 131.0, float("nan"), float("inf"), True):
            with self.subTest(deadline=deadline), patch.object(link.time, "monotonic", return_value=100.0):
                with self.assertRaises(ValueError):
                    link.replicate([ch], record, scope=self.scope, owner=self.owner,
                        expected_digest=cap.digest(record), now=self.now, deadline=deadline)
        ch.send.assert_not_called()

    def test_actual_private_tcp_recovery_endpoint_is_opt_in_and_pinned(self):
        import threading
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from blackchpok_light import transport
        try:
            owner,node,wrong=[hs.Identity.generate() for _ in range(3)]
        except (PermissionError,ImportError,UnsupportedAlgorithm,NotImplementedError):
            self.skipTest("Actual hybrid backend unavailable")
        self.owner=owner.peer.identity
        self.opts["owner"]=self.owner
        record=self.capsule()
        digest=cap.digest(record)
        vault=self.vault()
        token=os.urandom(32).hex()
        endpoint=link.RecoveryEndpoint(scope=self.scope,identity=node,routes={token:owner.peer},vault=vault)
        with transport.make_server("127.0.0.1",0,Ed25519PrivateKey.generate(),recovery_endpoint=endpoint) as server:
            worker=threading.Thread(target=server.serve_forever,kwargs={"poll_interval":0.05})
            worker.start()
            try:
                def connect(identity=owner,route=token):
                    return link.connect_recovery("127.0.0.1",server.server_address[1],scope=self.scope,
                        identity=identity,peer=node.peer,route=route,deadline=time.monotonic()+5)
                for identity,route in ((wrong,token),(owner,"f"*64)):
                    with self.assertRaises((PermissionError,OSError,ValueError)):
                        connect(identity,route)
                ch=connect()
                try:
                    status=link.replicate([ch],record,scope=self.scope,owner=self.owner,
                        expected_digest=digest,now=100,deadline=time.monotonic()+5)
                    self.assertEqual(status["acknowledged"],(node.peer.identity,))
                finally:
                    ch.close()
                ch=connect()
                try:
                    plain,_,_=link.recover([ch],**self.opts,generation=1,
                        expected_digest=digest,deadline=time.monotonic()+5)
                    self.assertEqual(plain,self.data)
                finally:
                    ch.close()
            finally:
                server.shutdown()
                worker.join(5)
        with self.assertRaises(PermissionError):
            vault.get(self.owner,self.handle,digest)

    def test_two_hybrid_replicas_and_recover_after_one_node_lost(self):
        try:
            owner,node1,node2=[hs.Identity.generate() for _ in range(3)]
        except (PermissionError,ImportError,UnsupportedAlgorithm,NotImplementedError):
            self.skipTest("Actual hybrid backend unavailable")
        self.owner=owner.peer.identity
        self.opts["owner"]=self.owner
        record=self.capsule()
        digest=cap.digest(record)
        left=[]
        right=[]
        vaults=[self.vault(),self.vault()]
        for node in (node1,node2):
            a,b=socket.socketpair()
            self.addCleanup(a.close)
            self.addCleanup(b.close)
            deadline=time.monotonic()+10
            with ThreadPoolExecutor(max_workers=1) as pool:
                pending=pool.submit(rc.accept_review,b,node,owner.peer,scope=self.scope,deadline=deadline)
                left.append(rc.connect_review(a,owner,node.peer,scope=self.scope,deadline=deadline))
                right.append(pending.result(timeout=12))
        for ch in left+right:
            self.addCleanup(ch.close)
        end=time.monotonic()+12
        with ThreadPoolExecutor(max_workers=2) as pool:
            futures=[pool.submit(link.serve_once,ch,v,deadline=end) for ch,v in zip(right,vaults)]
            result=link.replicate(left,record,scope=self.scope,owner=self.owner,expected_digest=digest,now=100,deadline=end)
            for future in futures:
                future.result(timeout=12)
        self.assertEqual(result["status"],"TWO_REPLICAS_ACKNOWLEDGED")
        self.assertFalse(result["durable"])
        right[0].close()
        vaults[0].close()
        end=time.monotonic()+12
        with ThreadPoolExecutor(max_workers=1) as pool:
            pending=pool.submit(link.serve_once,right[1],vaults[1],deadline=end)
            plain,recovered,peer=link.recover(left,**self.opts,generation=1,
                                           expected_digest=digest,deadline=end)
            pending.result(timeout=12)
        self.assertEqual((plain,recovered,peer),(self.data,record,node2.peer.identity))
