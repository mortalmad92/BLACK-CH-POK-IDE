"""Synthetic CodeMesh adapter and actual loopback TLS regressions."""
import io
import tempfile
import unittest
from dataclasses import replace
from hashlib import sha256
from pathlib import Path

from blackchpok_ide.codemesh_wire import seal, open_frame, public_key_hex
from blackchpok_ide.codemesh_transfer import TransferStore, MAX_CHUNK
from blackchpok_ide.codemesh_impact import DependencyIndex, IndexedFile, verification_plan
from blackchpok_ide.codemesh_protocol import Manifest, PieceSpec, verify_evidence
from blackchpok_ide.codemesh_verification import GateSpec, VerificationPlan, verify_piece

D = "a"*64
GATES = ("integrity","scope","functional","security")
GROUP = ("integration","regression","delivery")


class MeshNetworkTests(unittest.TestCase):
    def setUp(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        self.sender = Ed25519PrivateKey.generate()
        self.receiver = Ed25519PrivateKey.generate()
        self.a = public_key_hex(self.sender)
        self.b = public_key_hex(self.receiver)
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path = Path(self.tmp.name)/"transfer.db"
        self.store = TransferStore(self.path,manifest=D,recipient=self.b)

    def test_signed_frame_scope_expiry_and_durable_replay(self):
        header, raw = seal(self.sender,network="testnet",manifest=D,
                           recipient=self.b,kind="status",body=b"hello",now=100)
        def parse(data, now=100, manifest=D):
            return open_frame(data,network="testnet",manifest=manifest,
                              recipient=self.b,trusted_keys={self.a},now=now)
        self.assertEqual(parse(raw),(header,b"hello"))
        self.assertTrue(self.store.consume_nonce(header,100))
        again = TransferStore(self.path,manifest=D,recipient=self.b)
        self.assertFalse(again.consume_nonce(header,100))
        for data, now, manifest in ((raw,130,D),(raw,100,"b"*64),
                                     (raw.replace(b"aGVsbG8=",b"aGVsbG9="),100,D)):
            with self.assertRaises(ValueError):
                parse(data,now,manifest)

    def test_replay_expiry_pruning_cannot_reopen_on_clock_rollback(self):
        old, _ = seal(self.sender, network="testnet", manifest=D, recipient=self.b,
                      kind="status", body=b"old", now=100)
        new, _ = seal(self.sender, network="testnet", manifest=D, recipient=self.b,
                      kind="status", body=b"new", now=200)
        self.assertTrue(self.store.consume_nonce(old, 100))
        self.assertTrue(self.store.consume_nonce(new, 200))
        reopened = TransferStore(self.path, manifest=D, recipient=self.b)
        self.assertFalse(reopened.consume_nonce(old, 101))
        self.assertFalse(reopened.consume_nonce(new, 200))

    def test_job_claim_cannot_reopen_after_pruning_and_rollback(self):
        self.assertTrue(self.store.claim_job(D, 120, now=100))
        self.assertTrue(self.store.claim_job("b"*64, 250, now=200))
        reopened = TransferStore(self.path, manifest=D, recipient=self.b)
        self.assertFalse(reopened.claim_job(D, 120, now=101))

    def test_wire_rejects_scalar_and_mapping_trust(self):
        _, raw = seal(self.sender, network="testnet", manifest=D, recipient=self.b,
                      kind="status", body=b"hello", now=100)
        for trust in (self.a, {self.a: True}, [self.a, "invalid"], []):
            with self.subTest(trust=type(trust).__name__):
                with self.assertRaises(ValueError):
                    open_frame(raw, network="testnet", manifest=D, recipient=self.b,
                               trusted_keys=trust, now=100)

    def test_tiny_completed_artifacts_cannot_bypass_count_quota(self):
        from unittest.mock import patch
        from blackchpok_ide import codemesh_transfer
        first, second = sha256(b"a").hexdigest(), sha256(b"b").hexdigest()
        with patch.object(codemesh_transfer, "MAX_ARTIFACTS", 1):
            self.store.begin(first, 1, authorized={first})
            self.assertEqual(self.store.put(first, 0, b"a", first, authorized={first}), (1, True))
            with self.assertRaises(ValueError):
                self.store.begin(second, 1, authorized={second})
            self.assertEqual(self.store.begin(first, 1, authorized={first}), 1)

    def test_resumable_transfer_exact_hash_and_scope(self):
        first,second = b"x"*MAX_CHUNK,b"tail"
        digest = sha256(first+second).hexdigest()
        allowed = {digest}
        self.assertEqual(self.store.begin(digest,len(first+second),authorized=allowed),0)
        self.assertEqual(self.store.put(digest,0,first,sha256(first).hexdigest(),
                                         authorized=allowed),(MAX_CHUNK,False))
        self.store = TransferStore(self.path,manifest=D,recipient=self.b)
        self.assertEqual(self.store.begin(digest,len(first+second),authorized=allowed),MAX_CHUNK)
        with self.assertRaises(ValueError):
            self.store.put(digest,MAX_CHUNK,b"fail",sha256(b"fail").hexdigest(),
                           authorized=allowed)
        self.assertEqual(self.store.put(digest,MAX_CHUNK,second,sha256(second).hexdigest(),
                                         authorized=allowed),(len(first+second),True))
        self.assertEqual(self.store.complete_size((digest,),authorized=allowed),len(first+second))
        self.assertEqual(self.store.read_chunk(digest,MAX_CHUNK,authorized=allowed)[0],second)
        with self.assertRaises(PermissionError):
            self.store.read_chunk(digest,0,authorized=set())

    def test_durable_job_claim(self):
        self.assertTrue(self.store.claim_job(D,200,now=100))
        self.store = TransferStore(self.path,manifest=D,recipient=self.b)
        self.assertFalse(self.store.claim_job(D,200,now=101))
        self.assertFalse(self.store.claim_job(D,200,now=200))

    def test_worker_clock_rollback_blocks_further_admission(self):
        from blackchpok_ide.codemesh_worker import WorkerRoleAdapter
        from blackchpok_ide.codemesh_execution import RemoteRequest
        manifest = Manifest("testnet","job",D,D,D,
            (PieceSpec("piece",D,(),GATES),),GROUP,100,1000)
        store = TransferStore(Path(self.tmp.name)/"worker.db",
                              manifest=manifest.digest,recipient=self.b)
        body = b"synthetic input"
        digest = sha256(body).hexdigest()
        store.begin(digest,len(body),authorized={digest})
        store.put(digest,0,body,digest,authorized={digest})
        request = RemoteRequest(manifest.digest,"piece","attempt",D,"coder",self.b,D,
                                (digest,),len(body),0,900)
        now = [100.0]
        adapter = WorkerRoleAdapter(manifest=manifest,store=store,identity=self.receiver,
            granted_requests=(request.digest,),plans={},registry={},
            coder=lambda req,blobs,stop: b"candidate",clock=lambda:now[0])
        self.assertTrue(adapter.admit(request))
        now[0] = 99.5
        self.assertFalse(adapter.admit(request))
        now[0] = 101
        self.assertFalse(adapter.admit(request))

    def test_worker_cancelled_before_admission_never_reads_inputs(self):
        from unittest.mock import Mock
        from blackchpok_ide.codemesh_worker import WorkerRoleAdapter
        adapter = WorkerRoleAdapter.__new__(WorkerRoleAdapter)
        adapter.admit = Mock(return_value=True)
        adapter._read = Mock()
        self.assertEqual(adapter.execute(None, lambda: True), b"")
        adapter.admit.assert_not_called()
        adapter._read.assert_not_called()

    def test_background_publication_rechecks_withdrawn_consent(self):
        from threading import Event
        from unittest.mock import Mock
        from blackchpok_ide.codemesh_background import BackgroundExecutor, Outcome
        from blackchpok_ide.provider_admission import OwnerFirstAdmission
        from blackchpok_ide.codemesh_execution import RemoteRequest
        gate = OwnerFirstAdmission(idle_grace_s=0)
        gate.configure(enabled=True,cancellation_verified=True)
        gate.set_spare_capacity(True)
        executor = BackgroundExecutor(gate,admit=lambda req:True,
                                      execute=Mock(),clock=lambda:100)
        request = RemoteRequest(D,"piece","attempt",D,"coder",self.b,D,(D,),1,0,200)
        lease = gate.try_remote(1)
        self.assertIsNotNone(lease)
        try:
            executor._cancel[request.digest] = Event()
            executor._publish_candidate(request,request.digest,lease,b"candidate",lambda:False)
            self.assertEqual(executor.state(request.digest),Outcome(request.digest,"canceled"))
        finally:
            gate.finish_remote(lease)

    def test_completed_outcome_requires_nonempty_candidate(self):
        from blackchpok_ide.codemesh_background import Outcome
        with self.assertRaises(ValueError):
            Outcome(D,"completed",b"")

    def test_expired_disclosure_cannot_reopen_after_clock_rollback(self):
        from blackchpok_ide.codemesh_execution import RemoteRequest
        from blackchpok_ide.codemesh_privacy import BlobDisclosure, DisclosureGrant, DisclosurePolicy, RevocationStore
        blob = BlobDisclosure.from_approved_bytes(b"synthetic",classification="synthetic")
        request = RemoteRequest(D,"piece","attempt",D,"coder",self.b,D,
                                (blob.digest,),blob.size,0,200)
        grant = DisclosureGrant(request.digest,self.b,150,(blob,))
        path = Path(self.tmp.name)/"consent.sqlite"
        now = [100]
        def policy():
            return DisclosurePolicy(D,(grant,),clock=lambda:now[0],
                                    revocations=RevocationStore(path,manifest=D))
        first = policy()
        self.assertEqual(first.authorize(request,recipient=self.b),grant)
        now[0] = 160
        with self.assertRaises(PermissionError):
            first.authorize(request,recipient=self.b)
        now[0] = 101
        with self.assertRaises(PermissionError):
            policy().authorize(request,recipient=self.b)

    def test_consent_clock_rejects_boolean_and_nonfinite_values(self):
        from blackchpok_ide.codemesh_privacy import _consent_clock
        for value in (True, float("nan"), float("inf"), -1, "100"):
            with self.assertRaises(ValueError):
                _consent_clock(lambda:value)

    def test_dependency_impact_and_unknown_escalation(self):
        idx = DependencyIndex(D,D,True,(
            IndexedFile("a.py",D,(),("test_a",)),
            IndexedFile("b.py",D,("a.py",),("test_b",)),
            IndexedFile("c.py",D,(),("test_c",)),
        ))
        plan = verification_plan(idx,["a.py"],expected_snapshot=D)
        self.assertEqual(plan["files"],("a.py","b.py"))
        self.assertEqual(plan["tests"],("test_a","test_b"))
        self.assertEqual(plan["execution"],"remote")
        self.assertEqual(verification_plan(idx,["new.py"],expected_snapshot=D)["scope"],"full")
        self.assertEqual(verification_plan(replace(idx,complete=False),["a.py"],
                                           expected_snapshot=D)["scope"],"full")

    def test_missing_gate_blocks_and_signed_evidence_binds_exact_bytes(self):
        gates = tuple(GateSpec(name,sha256(name.encode()).hexdigest()) for name in GATES)
        plan = VerificationPlan("piece",D,gates)
        manifest = Manifest("testnet","job",D,D,D,
            (PieceSpec("piece",plan.digest,(),GATES),),GROUP,100,1000)
        body = b"candidate"
        registry = {gate.implementation:lambda subject,stop:"PASS" for gate in gates}
        def issue(reg):
            return verify_piece(manifest,plan,attempt="attempt",inputs=D,body=body,
                worker_key=self.a,signer=self.receiver,registry=reg,clock=lambda:100)
        def verify(ev):
            return verify_evidence(ev,manifest=manifest,subject="piece",attempt="attempt",
                artifact=sha256(body).hexdigest(),inputs=D,required_gates=GATES,
                trusted_keys={self.b},excluded_keys={self.a},now=100)
        # Synthetic callbacks test the adapter, NOT functional quality of code.
        self.assertTrue(verify(issue(registry)))
        registry.pop(gates[2].implementation)
        self.assertFalse(verify(issue(registry)))
        with self.assertRaises(PermissionError):
            verify_piece(manifest,plan,attempt="attempt",inputs=D,body=body,
                worker_key=self.b,signer=self.receiver,registry=registry,clock=lambda:100)


class LoopbackTLSRegression(unittest.TestCase):
    """Real HTTPS sockets and temporary synthetic certificates; no WAN or GPU."""

    def setUp(self):
        import ipaddress
        import ssl
        from datetime import datetime, timedelta, timezone
        from cryptography import x509
        from cryptography.hazmat.primitives import hashes, serialization
        from cryptography.hazmat.primitives.asymmetric import ed25519, rsa
        from cryptography.x509.oid import NameOID

        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.buyer = ed25519.Ed25519PrivateKey.generate()
        self.provider = ed25519.Ed25519PrivateKey.generate()
        self.a, self.b = public_key_hex(self.buyer), public_key_hex(self.provider)
        private = rsa.generate_private_key(public_exponent=65537,key_size=2048)
        name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME,"CodeMesh fixture")])
        now = datetime.now(timezone.utc)
        cert = (x509.CertificateBuilder().subject_name(name).issuer_name(name)
                .public_key(private.public_key()).serial_number(x509.random_serial_number())
                .not_valid_before(now-timedelta(minutes=5))
                .not_valid_after(now+timedelta(hours=1))
                .add_extension(x509.BasicConstraints(ca=True,path_length=0),critical=True)
                .add_extension(x509.SubjectAlternativeName([
                    x509.IPAddress(ipaddress.ip_address("127.0.0.1"))]),critical=False)
                .sign(private,hashes.SHA256()))
        certfile = self.root/"fixture.pem"
        keyfile = self.root/"fixture-key.pem"
        certfile.write_bytes(cert.public_bytes(serialization.Encoding.PEM))
        keyfile.write_bytes(private.private_bytes(serialization.Encoding.PEM,
                            serialization.PrivateFormat.PKCS8,serialization.NoEncryption()))
        self.pin = sha256(cert.public_bytes(serialization.Encoding.DER)).hexdigest()
        self.server_tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        self.server_tls.load_cert_chain(str(certfile),str(keyfile))
        self.client_tls = ssl.create_default_context(cafile=str(certfile))
        self.path = self.root/"transfer.sqlite"

    def listening(self, store, authorize, dispatch, **options):
        from contextlib import contextmanager
        from threading import Thread
        from blackchpok_ide.codemesh_transport import loopback_server, testnet_handler

        @contextmanager
        def server_scope():
            handler = testnet_handler(identity=self.provider,manifest=D,
                trusted_keys={self.a},replay_store=store,authorize=authorize,
                dispatch=dispatch)
            server = loopback_server(0,self.server_tls,handler,**options)
            thread = Thread(target=server.serve_forever,kwargs={"poll_interval":0.02},daemon=True)
            thread.start()
            try:
                yield server.server_address[1]
            finally:
                server.shutdown()
                server.server_close()
                thread.join(5)
                self.assertFalse(thread.is_alive())
        return server_scope()

    def transport(self, port, **options):
        from blackchpok_ide.codemesh_transport import TestnetClient
        args = dict(host="127.0.0.1",port=port,tls=self.client_tls,
                    certificate_digest=self.pin,identity=self.buyer,peer_key=self.b,
                    manifest=D,timeout=3)
        args.update(options)
        return TestnetClient(**args)

    def raw_post(self, port, raw):
        from http.client import HTTPSConnection
        from blackchpok_ide.codemesh_transport import PATH, MEDIA
        conn = HTTPSConnection("127.0.0.1",port,context=self.client_tls,timeout=3)
        try:
            conn.request("POST",PATH,body=raw,headers={"Content-Type":MEDIA})
            response = conn.getresponse()
            return response.status,response.read()
        finally:
            conn.close()

    def test_tls_pin_hostname_trust_and_signed_identity(self):
        import ssl
        from blackchpok_ide.codemesh_protocol import canonical
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

        store = TransferStore(self.path,manifest=D,recipient=self.b)
        body = canonical({"job":D})
        calls = []
        def dispatch(header, payload):
            calls.append(payload)
            return b"synthetic reply"
        with self.listening(store,lambda h,b: b==body,dispatch) as port:
            self.assertEqual(self.transport(port).exchange("status",body),b"synthetic reply")
            with self.assertRaises(PermissionError):
                self.transport(port,certificate_digest="0"*64).exchange("status",body)
            with self.assertRaises(ssl.SSLCertVerificationError):
                self.transport(port,host="localhost").exchange("status",body)
            untrusted = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
            with self.assertRaises(ssl.SSLCertVerificationError):
                self.transport(port,tls=untrusted).exchange("status",body)
            with self.assertRaises(ConnectionError):
                self.transport(port,identity=Ed25519PrivateKey.generate()).exchange("status",body)
            self.assertEqual(calls,[body])

    def test_strict_hybrid_route_never_sends_body_after_downgrade(self):
        from unittest.mock import patch
        from blackchpok_ide.codemesh_protocol import canonical
        body = canonical({"job": D})
        store = TransferStore(self.path,manifest=D,recipient=self.b)
        calls = []
        # Synthetic policy fault injection over actual loopback TLS. This
        # checks the placement of the guard, not a real PQ handshake.
        with self.listening(store,lambda h,b: True,lambda h,b: calls.append(b) or b"ok") as port:
            with patch("blackchpok_ide.codemesh_transport.require_hybrid_tls_context"), patch(
                    "blackchpok_ide.codemesh_transport.require_hybrid_tls_socket",
                    side_effect=PermissionError("synthetic downgrade")) as guard:
                with self.assertRaises(PermissionError):
                    self.transport(port,require_hybrid_tls=True).exchange("status",body)
                guard.assert_called_once()
        self.assertEqual(calls, [])

    def test_client_refuses_mutated_tls_policy_before_connect(self):
        import ssl
        from unittest.mock import patch
        from blackchpok_ide.codemesh_protocol import canonical
        client = self.transport(443)
        self.client_tls.check_hostname = False
        self.client_tls.verify_mode = ssl.CERT_NONE
        with patch("blackchpok_ide.codemesh_transport.HTTPSConnection") as connect:
            with self.assertRaises(ValueError):
                client.exchange("status", canonical({"job": D}))
            connect.assert_not_called()

    def test_client_exchange_deadline_rejects_late_reply(self):
        from time import sleep, monotonic
        from blackchpok_ide.codemesh_protocol import canonical
        body = canonical({"job": D})
        store = TransferStore(self.path, manifest=D, recipient=self.b)
        calls = []
        def dispatch(header, payload):
            calls.append(payload)
            sleep(0.8)
            return b"late reply"
        with self.listening(store, lambda h,b: b==body, dispatch) as port:
            started = monotonic()
            with self.assertRaises((OSError, TimeoutError)):
                self.transport(port, timeout=0.25).exchange("status", body)
            self.assertLess(monotonic() - started, 0.75)
        # A client timeout does not authorize retry or imply remote rollback.
        self.assertEqual(calls, [body])

    def test_invalid_endpoint_control_characters_refused(self):
        for host in ("127.0.0.1\n", "user@localhost", "localhost/path"):
            with self.subTest(host=repr(host)):
                with self.assertRaises(ValueError):
                    self.transport(443, host=host)

    def test_slow_handshake_releases_listener(self):
        import socket
        from time import monotonic
        from blackchpok_ide.codemesh_protocol import canonical

        store = TransferStore(self.path, manifest=D, recipient=self.b)
        calls = []
        body = canonical({"job": D})
        with self.listening(store, lambda h, b: b == body,
                            lambda h, b: calls.append(b) or b"ok",
                            request_timeout=0.6) as port:
            with socket.create_connection(("127.0.0.1", port), timeout=3) as stalled:
                stalled.sendall(b"\x16")  # Incomplete TLS record.
                started = monotonic()
                self.assertEqual(self.transport(port).exchange("status", body), b"ok")
                self.assertLess(monotonic()-started, 3)
        self.assertEqual(calls, [body])

    def test_trickled_http_line_headers_and_body_release_listener(self):
        import socket
        from threading import Event, Thread
        from time import monotonic, time
        from blackchpok_ide.codemesh_protocol import canonical
        from blackchpok_ide.codemesh_transport import PATH, MEDIA

        body = canonical({"job": D})
        store = TransferStore(self.path, manifest=D, recipient=self.b)
        calls = []
        _, raw = seal(self.buyer, network="testnet", manifest=D,
                      recipient=self.b, kind="status", body=body, now=int(time()))
        start = ("POST " + PATH + " HTTP/1.0\r\n").encode("ascii")
        headers = ("Content-Type: " + MEDIA + "\r\nContent-Length: "
                   + str(len(raw)) + "\r\n\r\n").encode("ascii")
        for prefix in (b"P", start+b"X-Slow: ", start+headers+raw[:1]):
            with self.subTest(prefix=prefix[:12]):
                with self.listening(store, lambda h,b: b==body,
                                    lambda h,b: calls.append(b) or b"ok",
                                    request_timeout=0.8) as port:
                    with socket.create_connection(("127.0.0.1",port),timeout=3) as tcp:
                        with self.client_tls.wrap_socket(tcp,server_hostname="127.0.0.1") as slow:
                            slow.sendall(prefix)
                            stop = Event()
                            def trickle():
                                try:
                                    while not stop.wait(0.05):
                                        slow.sendall(b"x")
                                except OSError:
                                    pass
                            thread = Thread(target=trickle, daemon=True)
                            thread.start()
                            try:
                                begun = monotonic()
                                self.assertEqual(self.transport(port).exchange("status",body),b"ok")
                                self.assertLess(monotonic()-begun,3)
                            finally:
                                stop.set()
                                thread.join(3)
                                self.assertFalse(thread.is_alive())
        self.assertEqual(calls,[body]*3)

    def test_actual_tls_replay_rejected_after_listener_restart(self):
        from time import time
        from blackchpok_ide.codemesh_protocol import canonical

        body = canonical({"job":D})
        _, raw = seal(self.buyer,network="testnet",manifest=D,recipient=self.b,
                      kind="status",body=body,now=int(time()),ttl=120)
        calls = []
        def dispatch(header,payload):
            calls.append(payload)
            return b"fixture"
        for expected in (200,403):
            store = TransferStore(self.path,manifest=D,recipient=self.b)
            with self.listening(store,lambda h,b: b==body,dispatch) as port:
                self.assertEqual(self.raw_post(port,raw)[0],expected)
        self.assertEqual(calls,[body])

    def test_real_transfer_resume_candidate_and_durable_revocation(self):
        from time import time, monotonic, sleep
        from threading import Event
        from blackchpok_ide.codemesh_protocol import canonical
        from blackchpok_ide.codemesh_privacy import BlobDisclosure, DisclosureGrant, DisclosurePolicy, RevocationStore
        from blackchpok_ide.codemesh_execution import RemoteRequest
        from blackchpok_ide.codemesh_service import GrantedService
        from blackchpok_ide.codemesh_background import BackgroundExecutor, Outcome
        from blackchpok_ide.codemesh_client import ThinClient
        from blackchpok_ide.provider_admission import OwnerFirstAdmission

        content = b"x"*MAX_CHUNK+b"synthetic tail"
        blob = BlobDisclosure.from_approved_bytes(content,classification="synthetic")
        deadline = int(time())+120
        requests = tuple(RemoteRequest(D,"piece",attempt,D,"coder",self.b,D,
            (blob.digest,),blob.size,0,deadline) for attempt in ("first","second"))
        first,second = requests
        grants = tuple(DisclosureGrant(req.digest,self.b,deadline,(blob,)) for req in requests)
        consumer = DisclosurePolicy(D,grants)
        revpath = self.root/"revocations.sqlite"
        def provider_policy():
            return DisclosurePolicy(D,grants,revocations=RevocationStore(revpath,manifest=D))
        provider = provider_policy()
        gate = OwnerFirstAdmission(idle_grace_s=0)
        gate.configure(enabled=True,cancellation_verified=True)
        gate.set_spare_capacity(True)
        entered,stopped = Event(),Event()
        def execute(req,stop):
            if req==first:
                return b"synthetic candidate"
            entered.set()
            until = monotonic()+8
            while monotonic()<until:
                if stop():
                    stopped.set()
                    return b"must not publish"
                sleep(0.01)
            raise RuntimeError("fixture cancellation timeout")
        executor = BackgroundExecutor(gate,admit=lambda req: True,execute=execute)
        executor.start()
        def cleanup():
            executor.stop()
            until=monotonic()+10
            while not executor.stopped() and monotonic()<until:
                sleep(0.01)
            self.assertTrue(executor.stopped())
        self.addCleanup(cleanup)
        def setup(policy):
            store = TransferStore(self.path,manifest=D,recipient=self.b)
            service = GrantedService(executor=executor,store=store,
                job_grants={req:self.a for req in requests},policy=policy)
            return store,service
        def client(port):
            return ThinClient(self.transport(port),authorized_jobs=tuple(req.digest for req in requests),
                              authorized_blobs=(blob.digest,),privacy=consumer)
        store,service = setup(provider)
        # Stop upload after the first chunk, close the actual HTTPS listener.
        with self.listening(store,service.authorize,service.dispatch) as port:
            checks = iter((False,False,True))
            self.assertFalse(client(port).upload(blob.digest,blob.size,io.BytesIO(content),
                             request=first,should_stop=lambda:next(checks)))
            self.assertIsNone(store.complete_size((blob.digest,),authorized=(blob.digest,)))
        # Reopen durable state and resume with a new TCP/TLS connection.
        store,service = setup(provider)
        with self.listening(store,service.authorize,service.dispatch) as port:
            thin = client(port)
            self.assertTrue(thin.upload(blob.digest,blob.size,io.BytesIO(content),request=first))
            self.assertEqual(store.complete_size((blob.digest,),authorized=(blob.digest,)),blob.size)
            thin.submit(first)
            until=monotonic()+5
            while not isinstance(executor.state(first.digest),Outcome) and monotonic()<until:
                sleep(0.01)
            self.assertEqual(thin.result(first.digest),b"synthetic candidate")
            self.assertFalse(thin.status(first.digest)["payment_authorized"])
            thin.submit(second)
            self.assertTrue(entered.wait(5))
            self.assertEqual(thin.cancel(second.digest)["state"],"acknowledged")
            self.assertTrue(stopped.wait(5))
            until=monotonic()+5
            while not isinstance(executor.state(second.digest),Outcome) and monotonic()<until:
                sleep(0.01)
            outcome=executor.state(second.digest)
            self.assertIsInstance(outcome,Outcome)
            self.assertEqual((outcome.status,outcome.output),("canceled",b""))
            ticket=gate.request_local()
            until=monotonic()+5
            while not gate.local_ready(ticket) and monotonic()<until:
                sleep(0.01)
            self.assertTrue(gate.local_ready(ticket))
            self.assertTrue(gate.finish_local(ticket))
        # A fresh policy instance must preserve denial via durable revocation.
        store,service=setup(provider_policy())
        with self.listening(store,service.authorize,service.dispatch) as port:
            thin=client(port)
            for action in (lambda:thin.submit(second),lambda:thin.status(second.digest),
                           lambda:thin.transport.exchange("result",canonical({"job":second.digest,"offset":0}))):
                with self.assertRaises(ConnectionError):
                    action()
            self.assertEqual(thin.result(first.digest),b"synthetic candidate")


if __name__=="__main__":
    unittest.main()
