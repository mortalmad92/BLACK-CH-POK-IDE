# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: LIGHT-01/03 add independent bounded file publication and refusal regression.
# Remaining: review rest of Light Node tests and verify native Windows execution.
"""Independent light node prototype and proposed emission budget tests."""
from pathlib import Path
from tempfile import TemporaryDirectory
import threading
import socket
import struct
from unittest.mock import patch
import unittest

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from light_node.blackchpok_light import economics as eco, transport


class LightEconomicsTests(unittest.TestCase):
    minted = 1_000_001_000_560

    def test_exact_remaining_pool_partition(self):
        pools = eco.pools(self.minted)
        self.assertEqual(pools, {"compute": 13_999_999_299_608,
                                 "light": 3_999_999_799_888,
                                 "reserve": 1_999_999_899_944})
        self.assertEqual(sum(pools.values()) + self.minted, eco.CAP)
        self.assertEqual(eco.pools(eco.CAP), dict(compute=0, light=0, reserve=0))

    def test_minute_budget_telescopes_without_rounding_inflation(self):
        p = eco.pools(self.minted)
        for start in (0, eco.MINUTES_PER_YEAR - 10, eco.TERM_MINUTES - 1000):
            for role in ("compute", "light"):
                actual = sum(eco.minute_budget(self.minted, i)[role]
                             for i in range(start, start + 1000))
                expected = p[role] * (start + 1000) // eco.TERM_MINUTES - p[role] * start // eco.TERM_MINUTES
                self.assertEqual(actual, expected)
        self.assertNotIn("reserve", eco.minute_budget(self.minted, 0))

    def test_more_nodes_never_increase_light_emission(self):
        limit = eco.minute_budget(self.minted, 0)["light"]
        for count in (1, 10, 100, 1000, 10000, 100000):
            share = eco.equal_light_reward(self.minted, 0, count)
            self.assertLessEqual(share * count, limit)
            self.assertLessEqual(share, eco.MAX_LIGHT_PER_NODE_MINUTE)
        self.assertEqual(eco.equal_light_reward(self.minted, 0, 0), 0)
        self.assertEqual(eco.equal_light_reward(self.minted, 0, 1), 1000)
        self.assertEqual(eco.forecast(self.minted, 1)["approx_daily_per_light_node_micro"], 1_440_000)
        self.assertFalse(eco.forecast(self.minted, 100)["activation_authorized"])

    def test_invalid_supply_minute_and_node_count_fail_closed(self):
        for minted in (-1, eco.CAP + 1, True, 1.5):
            with self.assertRaises(ValueError):
                eco.pools(minted)
        for minute in (-1, eco.TERM_MINUTES, True):
            with self.assertRaises(ValueError):
                eco.minute_budget(self.minted, minute)
        for count in (-1, True, 1.5):
            with self.assertRaises(ValueError):
                eco.equal_light_reward(self.minted, 0, count)


class LightTransportTests(unittest.TestCase):
    def test_local_file_publication_refuses_overwrite_and_oversize(self):
        from light_node.blackchpok_light.file_io import publish_new,read_bytes
        with TemporaryDirectory() as folder:
            target=Path(folder)/"record.json"
            publish_new(target,b"fixture")
            self.assertEqual(read_bytes(target,limit=7,private=True),b"fixture")
            with self.assertRaises(FileExistsError):
                publish_new(target,b"replacement")
            with self.assertRaises(ValueError):
                read_bytes(target,limit=6)
            self.assertEqual(read_bytes(target,limit=7),b"fixture")

    def test_identity_is_persistent_and_never_overwritten(self):
        with TemporaryDirectory() as folder:
            key_path = Path(folder) / "light.key"
            public = transport.init_key(key_path)
            original = key_path.read_bytes()
            self.assertEqual(transport.public_hex(transport.load_key(key_path)), public)
            with self.assertRaises(FileExistsError):
                transport.init_key(key_path)
            self.assertEqual(key_path.read_bytes(), original)

    def test_wrong_nonce_or_pinned_key_cannot_verify(self):
        key = Ed25519PrivateKey.generate()
        public = transport.public_hex(key)
        nonce = b"a" * 32
        response = transport.RESPONSE + bytes.fromhex(public) + key.sign(transport.DOMAIN + nonce)
        transport.verify_response(nonce, response, public)
        with self.assertRaises(InvalidSignature):
            transport.verify_response(b"b"*32, response, public)
        with self.assertRaises(PermissionError):
            transport.verify_response(nonce, response, transport.public_hex(Ed25519PrivateKey.generate()))
        with self.assertRaises(ValueError):
            transport.verify_response(nonce, response[:-1], public)

    def test_real_loopback_challenge_and_pinned_identity(self):
        key = Ed25519PrivateKey.generate()
        with transport.make_server("127.0.0.1", 0, key) as server:
            thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.05}, daemon=True)
            thread.start()
            try:
                report = transport.probe("127.0.0.1", server.server_address[1], transport.public_hex(key))
                self.assertEqual(report["status"], "REACHABILITY_VERIFIED")
                self.assertFalse(report["reward_eligible"])
                self.assertFalse(report["activation_authorized"])
                with self.assertRaises(PermissionError):
                    transport.probe("127.0.0.1", server.server_address[1],
                                    transport.public_hex(Ed25519PrivateKey.generate()))
            finally:
                server.shutdown()
                thread.join(timeout=3)
            self.assertFalse(thread.is_alive())


class LightNodeExtendedTests(unittest.TestCase):
    def test_host_lease_blocks_duplicate_and_releases(self):
        from light_node.blackchpok_light import singleton
        with singleton.host_lease():
            with self.assertRaises(PermissionError):
                with singleton.host_lease():
                    self.fail("duplicate lease acquired")
        with singleton.host_lease():
            pass

    def test_encrypted_wallet_and_draft_are_independent_of_service_identity(self):
        from light_node.blackchpok_light import wallet
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
        import json
        with TemporaryDirectory() as folder:
            path = Path(folder) / "wallet.pem"
            password = "synthetic private wallet fixture"
            address = wallet.create(path, password)
            original = path.read_bytes()
            self.assertIn(b"ENCRYPTED PRIVATE KEY", original)
            with self.assertRaises(ValueError):
                wallet.unlock(path, "incorrect password fixture")
            with self.assertRaises(FileExistsError):
                wallet.create(path, password)
            key = wallet.unlock(path, password)
            self.assertEqual(wallet.address(key), address)
            service = transport.init_key(Path(folder) / "node.key")
            self.assertNotEqual(wallet.public_hex(key), service)
            draft = wallet.draft(key, "chpok1" + "e"*38, 123)
            self.assertFalse(draft["activation_authorized"])
            self.assertFalse(draft["broadcast_allowed"])
            signature = bytes.fromhex(draft.pop("signature"))
            draft.pop("broadcast_allowed")
            Ed25519PublicKey.from_public_bytes(bytes.fromhex(draft["public_key"])).verify(
                signature, json.dumps(draft, sort_keys=True, separators=(",", ":")).encode("ascii"))
            self.assertEqual(path.read_bytes(), original)
            for amount in (True, 0, -1, 1.5, wallet.CAP_MICRO+1):
                with self.assertRaises(ValueError):
                    wallet.draft(key, "chpok1"+"e"*38, amount)

    def test_cabinet_confirmation_pins_sender_recipient_and_integer_amount(self):
        from light_node.blackchpok_light import cabinet,wallet
        with TemporaryDirectory() as folder:
            path=Path(folder)/"wallet.pem"
            password="synthetic review wallet password"
            sender=wallet.create(path,password)
            recipient="chpok1"+"e"*38
            seen=[]
            result=cabinet.sign_reviewed_draft(path,
                snapshot=lambda:(sender,recipient,"0,000123"),
                confirm=lambda reviewed:seen.append(reviewed) or True,
                prompt_password=lambda:password)
            self.assertEqual(seen[0].amount_text,"0.000123")
            self.assertEqual((seen[0].sender,seen[0].recipient,seen[0].units),
                             (sender,recipient,123))
            self.assertTrue(wallet.verify_draft(result))
            self.assertEqual((result["sender"],result["recipient"],result["amount_micro_chpok"]),
                             (sender,recipient,123))
            self.assertFalse(result["broadcast_allowed"])

    def test_cabinet_rejects_changes_during_modal_callbacks_before_unlock(self):
        from light_node.blackchpok_light import cabinet
        from unittest.mock import Mock
        initial=("chpok1"+"a"*38,"chpok1"+"b"*38,"1")
        for index,replacement in ((0,"chpok1"+"c"*38),(1,"chpok1"+"d"*38),(2,"2")):
            for phase in ("confirmation","password"):
                with self.subTest(index=index,phase=phase):
                    fields=list(initial)
                    def confirm(_):
                        if phase=="confirmation":
                            fields[index]=replacement
                        return True
                    def prompt():
                        if phase=="password":
                            fields[index]=replacement
                        return "synthetic password"
                    with patch("light_node.blackchpok_light.wallet.unlock") as unlock:
                        with self.assertRaises(PermissionError):
                            cabinet.sign_reviewed_draft(Path("fixture.pem"),
                                snapshot=lambda:tuple(fields),confirm=confirm,prompt_password=prompt)
                        unlock.assert_not_called()

    def test_cabinet_cancel_or_invalid_recipient_never_unlocks(self):
        from light_node.blackchpok_light import cabinet
        from unittest.mock import Mock
        sender="chpok1"+"a"*38
        recipient="chpok1"+"b"*38
        confirm=Mock(return_value=False)
        prompt=Mock()
        with patch("light_node.blackchpok_light.wallet.unlock") as unlock:
            self.assertIsNone(cabinet.sign_reviewed_draft(Path("fixture.pem"),
                snapshot=lambda:(sender,recipient,"1"),confirm=confirm,prompt_password=prompt))
            prompt.assert_not_called()
            confirm.reset_mock()
            with self.assertRaises(ValueError):
                cabinet.sign_reviewed_draft(Path("fixture.pem"),
                    snapshot=lambda:(sender,sender,"1"),confirm=confirm,prompt_password=prompt)
            confirm.assert_not_called()
            unlock.assert_not_called()

    def test_cabinet_rejects_different_wallet_at_signing_boundary(self):
        from light_node.blackchpok_light import cabinet,wallet
        with TemporaryDirectory() as folder:
            path=Path(folder)/"different.pem"
            password="synthetic review wallet password"
            wallet.create(path,password)
            expected=wallet.address(Ed25519PrivateKey.generate())
            with patch("light_node.blackchpok_light.wallet.draft") as draft:
                with self.assertRaises(PermissionError):
                    cabinet.sign_reviewed_draft(path,
                        snapshot=lambda:(expected,"chpok1"+"e"*38,"1"),
                        confirm=lambda _:True,prompt_password=lambda:password)
                draft.assert_not_called()

    def test_bounded_link_benchmark(self):
        key = Ed25519PrivateKey.generate()
        with transport.make_server("127.0.0.1", 0, key) as server:
            thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.05}, daemon=True)
            thread.start()
            try:
                report = transport.benchmark("127.0.0.1", server.server_address[1], transport.public_hex(key), 2)
                self.assertEqual(report["status"], "LINK_MEASURED")
                self.assertEqual(report["samples"], 2)
                self.assertEqual(report["success_percent"], 100)
                self.assertGreater(report["sample_download_mbps"], 0)
                self.assertFalse(report["reward_eligible"])
            finally:
                server.shutdown()
                thread.join(timeout=3)


class LightDhtTests(unittest.TestCase):
    """BEP-5 / BEP-32 compact encoding and dual-stack client behaviour."""

    def test_mixed_node_hints_preserve_family_budget_and_count_only_sent_queries(self):
        from light_node.blackchpok_light import dht

        endpoints = {
            socket.AF_INET: (("8.8.8.8", 6881), ("8.8.4.4", 6881), ("1.1.1.1", 6881)),
            socket.AF_INET6: (("2001:4860:4860::8888", 6881),
                              ("2001:4860:4860::8844", 6881),
                              ("2606:4700:4700::1111", 6881)),
        }

        def compact(family, nodes):
            return b"".join(b"n" * 20 + socket.inet_pton(family, ip)
                            + struct.pack("!H", port) for ip, port in nodes)

        for family in (socket.AF_INET, socket.AF_INET6):
            with self.subTest(family=family):
                seed, unreachable, target = endpoints[family]
                other_family = socket.AF_INET6 if family == socket.AF_INET else socket.AF_INET
                other_ip = endpoints[other_family][0][0]
                other_nodes = [(other_ip, 7000 + i) for i in range(16)]
                same_nodes = [target, unreachable]
                nodes = {
                    b"nodes": compact(socket.AF_INET,
                                      same_nodes if family == socket.AF_INET else other_nodes),
                    b"nodes6": compact(socket.AF_INET6,
                                       same_nodes if family == socket.AF_INET6 else other_nodes),
                }
                peer_value = socket.inet_pton(family, target[0]) + struct.pack("!H", 39931)

                class FakeSocket:
                    def __init__(self):
                        self.attempts = []
                        self.responses = []
                        self.closed = False

                    def setsockopt(self, *args):
                        pass

                    def settimeout(self, _):
                        pass

                    def close(self):
                        self.closed = True

                    def sendto(self, payload, endpoint):
                        self.attempts.append(endpoint)
                        if (":" in endpoint[0]) != (family == socket.AF_INET6):
                            raise OSError("Wrong address family")
                        if endpoint == unreachable:
                            raise OSError("Synthetic route unavailable")
                        query, _ = dht.bdecode(payload)
                        if query.get(b"q") != b"get_peers":
                            raise AssertionError("Unexpected announcement")
                        result = {b"id": b"r" * 20}
                        if endpoint == seed:
                            result.update(nodes)
                        elif endpoint == target:
                            result[b"values"] = [peer_value]
                        else:
                            raise AssertionError("Unexpected candidate")
                        reply = dht.bencode({b"y": b"r", b"t": query[b"t"], b"r": result})
                        source = (*endpoint, 0, 0) if family == socket.AF_INET6 else endpoint
                        self.responses.append((reply, source))
                        return len(payload)

                    def recvfrom(self, _):
                        if self.responses:
                            return self.responses.pop(0)
                        raise socket.timeout()

                fake = FakeSocket()
                with patch.object(dht, "_resolve_bootstrap",
                                  return_value=([seed, unreachable], "resolved")), \
                     patch.object(dht.socket, "socket", return_value=fake), \
                     patch.object(dht.socket, "getaddrinfo",
                                  side_effect=AssertionError("Unexpected DNS lookup")):
                    result = dht.MainlineDhtClient()._scan_family(family, 0.1, 2, False)
                self.assertEqual(fake.attempts, [seed, unreachable, target])
                self.assertTrue(fake.closed)
                self.assertEqual(result["nodes_queried"], 2)
                self.assertEqual(result["dht_nodes_responded"], 2)
                expected_peer = (f"[{target[0]}]:39931" if family == socket.AF_INET6
                                 else f"{target[0]}:39931")
                self.assertEqual(result["peers"], [expected_peer])

    def test_bencode_roundtrip_and_reject_malformed(self):
        from light_node.blackchpok_light import dht
        # Note: str is encoded as utf-8 bytes; decode returns bytes keys/values for strings.
        samples = [
            0,
            -7,
            b"id20",
            [1, b"x", {b"a": 2}],
            {b"t": b"aa", b"y": b"q", b"q": b"ping", b"a": {b"id": b"n" * 20}},
        ]
        for sample in samples:
            encoded = dht.bencode(sample)
            decoded, end = dht.bdecode(encoded)
            self.assertEqual(end, len(encoded))
            self.assertEqual(decoded, sample)
        encoded = dht.bencode("text")
        decoded, end = dht.bdecode(encoded)
        self.assertEqual(decoded, b"text")
        with self.assertRaises(ValueError):
            dht.bdecode(b"d1:ai1e1:ai2ee")
        with self.assertRaises(ValueError):
            dht.bdecode(b"l" * 30 + b"e" * 30)

    def test_parse_compact_ipv4_and_reject_private(self):
        from light_node.blackchpok_light import dht
        nid = b"\x11" * 20
        public = nid + socket.inet_aton("8.8.8.8") + struct.pack("!H", 6881)
        private = nid + socket.inet_aton("10.0.0.1") + struct.pack("!H", 6881)
        nodes = dht.parse_compact_nodes_v4(public + private)
        self.assertEqual(nodes, [("8.8.8.8", 6881)])

        peer_pub = socket.inet_aton("1.1.1.1") + struct.pack("!H", 39931)
        peer_priv = socket.inet_aton("192.168.1.1") + struct.pack("!H", 39931)
        peers = dht.parse_compact_peers([peer_pub, peer_priv, 123, b"bad"])
        self.assertEqual(peers, ["1.1.1.1:39931"])

    def test_parse_compact_ipv6_nodes_and_peers(self):
        from light_node.blackchpok_light import dht
        nid = b"\x22" * 20
        ip6 = socket.inet_pton(socket.AF_INET6, "2001:4860:4860::8888")
        compact = nid + ip6 + struct.pack("!H", 6881)
        nodes = dht.parse_compact_nodes_v6(compact)
        self.assertEqual(nodes, [("2001:4860:4860::8888", 6881)])

        ula = socket.inet_pton(socket.AF_INET6, "fd00::1")
        self.assertEqual(dht.parse_compact_nodes_v6(nid + ula + struct.pack("!H", 1)), [])

        peer6 = ip6 + struct.pack("!H", 39931)
        peer4 = socket.inet_aton("8.8.4.4") + struct.pack("!H", 39931)
        peers = dht.parse_compact_peers([peer4, peer6])
        self.assertEqual(peers, ["8.8.4.4:39931", "[2001:4860:4860::8888]:39931"])

    def test_dht_only_counts_matching_source_and_transaction(self):
        from light_node.blackchpok_light import dht

        class FakeSocket:
            def __init__(self):
                self.responses = []
                self.sent = []

            def __enter__(self):
                return self

            def __exit__(self, *args):
                pass

            def setsockopt(self, *args):
                pass

            def settimeout(self, _):
                pass

            def close(self):
                pass

            def sendto(self, payload, addr):
                self.sent.append((payload, addr))
                query, _ = dht.bdecode(payload)
                if query.get(b"q") != b"get_peers":
                    return
                args = query.get(b"a") or {}
                assert b"info_hash" in args
                ipv6 = ":" in addr[0]
                family = socket.AF_INET6 if ipv6 else socket.AF_INET
                peer = "2001:4860:4860::8844" if ipv6 else "8.8.4.4"
                source = (*addr, 0, 0) if ipv6 else addr
                packet = {
                    "y": b"r",
                    "t": query[b"t"],
                    "r": {
                        "id": b"a" * 20,
                        "token": b"token",
                        "values": [
                            socket.inet_pton(family, peer) + struct.pack("!H", 39931)
                        ],
                    },
                }
                self.responses.extend(
                    [
                        (dht.bencode(packet), ("1.1.1.1", 6881)),
                        (dht.bencode(dict(packet, t=b"incorrect")), source),
                        (dht.bencode(packet), source),
                    ]
                )

            def recvfrom(self, _):
                if self.responses:
                    return self.responses.pop(0)
                raise socket.timeout()

        def fake_getaddrinfo(host, port, family, proto):
            if family == socket.AF_INET:
                return [(socket.AF_INET, socket.SOCK_DGRAM, 0, "", ("8.8.8.8", port))]
            if dual_stack:
                return [(family, socket.SOCK_DGRAM, 0, "", ("2001:4860:4860::8888", port, 0, 0))]
            raise socket.gaierror("no AAAA in fixture")

        for dual_stack, options, publish in (
            (False, {"announce": False}, False),
            (True, {}, False),
            (True, {"announce": False}, False),
            (True, {"announce": 1}, False),
            (True, {"announce": "false"}, False),
            (True, {"announce": True}, True),
        ):
            with self.subTest(dual_stack=dual_stack, options=options):
                fake = FakeSocket()
                with patch.object(dht, "DHT_BOOTSTRAP_ROUTERS", (("fixture", 6881),)), patch.object(
                    dht, "DHT_STATIC_BOOTSTRAP_V6", ()
                ), patch.object(dht.socket, "getaddrinfo", side_effect=fake_getaddrinfo), patch.object(
                    dht.socket, "socket", return_value=fake
                ):
                    result = dht.MainlineDhtClient(service_port=39931).discover_and_announce(
                        max_hops=1, **options
                    )

                self.assertFalse(result["reachability_verified"])
                self.assertEqual(result["bootstrap_status_ipv6"], "resolved" if dual_stack else "empty_dns")
                expected_peers = ["8.8.4.4:39931"]
                routers = {"ipv4": ("8.8.8.8", 6881)}
                if dual_stack:
                    expected_peers.append("[2001:4860:4860::8844]:39931")
                    routers["ipv6"] = ("2001:4860:4860::8888", 6881)
                self.assertEqual(result["peers"], expected_peers)
                expected = [b"get_peers", b"announce_peer"] if publish else [b"get_peers"]
                self.assertEqual(len(fake.sent), len(routers) * len(expected))
                for family, router in routers.items():
                    self.assertEqual(result[f"nodes_queried_{family}"], 1)
                    self.assertEqual(result[f"nodes_responded_{family}"], 1)
                    self.assertEqual(result[f"bootstrap_status_{family}"], "resolved")
                    messages = [dht.bdecode(packet)[0] for packet, addr in fake.sent if addr == router]
                    self.assertEqual([msg[b"q"] for msg in messages], expected)
                    self.assertEqual(messages[0][b"a"][b"want"], [b"n4", b"n6"])
                    if publish:
                        self.assertEqual(messages[1][b"a"][b"token"], b"token")
                        self.assertEqual(messages[1][b"a"][b"port"], 39931)




class TransportDeadlineTests(unittest.TestCase):
    def test_final_read_after_deadline_is_not_accepted(self):
        from unittest.mock import Mock
        sock=Mock()
        sock.recv.return_value=b"abc"
        with patch.object(transport.time,"monotonic",side_effect=[1.0,3.1]):
            with self.assertRaises(TimeoutError):
                transport._read_exact(sock,3,deadline=3.0)

    def test_expired_deadline_does_not_read_socket(self):
        from unittest.mock import Mock
        sock=Mock()
        with patch.object(transport.time,"monotonic",return_value=3.0):
            with self.assertRaises(TimeoutError):
                transport._read_exact(sock,3,deadline=3.0)
        sock.recv.assert_not_called()


class DhtDatagramAdmissionTests(unittest.TestCase):
    def test_public_decoders_refuse_oversized_and_nonbyte_input(self):
        from blackchpok_ide import dht_discovery
        from light_node.blackchpok_light import dht
        for module in (dht, dht_discovery):
            with self.subTest(module=module.__name__):
                for raw in (b"4096:" + b"x" * 4096, bytearray(b"i1e"), "i1e"):
                    with self.assertRaises(ValueError):
                        module.bdecode(raw)

    def test_compact_public_helpers_are_bounded(self):
        from blackchpok_ide import dht_discovery
        from light_node.blackchpok_light import dht
        entry = socket.inet_aton("8.8.8.8") + struct.pack("!H", 6881)
        for module in (dht, dht_discovery):
            self.assertEqual(module.parse_compact_peers(None), [])
            self.assertEqual(len(module.parse_compact_peers([entry] * 1000)), 128)
        self.assertEqual(dht.parse_compact_nodes_v4(None), [])
        self.assertEqual(dht.parse_compact_nodes_v6("invalid"), [])
        self.assertEqual(dht_discovery.parse_compact_nodes(b"x" * 26 * 200), [])

    def test_ide_failed_send_does_not_count_as_queried(self):
        from blackchpok_ide import dht_discovery as dht
        from unittest.mock import MagicMock
        sock = MagicMock()
        sock.__enter__.return_value = sock
        sock.sendto.side_effect = OSError("fixture")
        with patch.object(dht, "DHT_BOOTSTRAP_ROUTERS", (("fixture", 6881),)), \
             patch.object(dht.socket, "gethostbyname", return_value="8.8.8.8"), \
             patch.object(dht.socket, "socket", return_value=sock):
            result = dht.MainlineDhtClient().discover_and_announce(max_hops=1)
        self.assertEqual(result["nodes_attempted"], 1)
        self.assertEqual(result["nodes_queried"], 0)
        self.assertEqual(result["dht_nodes_responded"], 0)
        sock.recvfrom.assert_not_called()

    def test_light_rejects_oversized_datagram_before_decoding(self):
        from light_node.blackchpok_light import dht
        from unittest.mock import MagicMock
        sock = MagicMock()
        sock.recvfrom.side_effect = [(b"x" * (dht.MAX_DATAGRAM + 1), ("8.8.8.8", 6881)),
                                     socket.timeout()]
        with patch.object(dht, "_resolve_bootstrap", return_value=([("8.8.8.8", 6881)], "resolved")), \
             patch.object(dht.socket, "socket", return_value=sock), \
             patch.object(dht, "bdecode") as decode:
            result = dht.MainlineDhtClient()._scan_family(socket.AF_INET, 0.1, 1, False)
        decode.assert_not_called()
        self.assertEqual(result["dht_nodes_responded"], 0)
        sock.close.assert_called_once()


class LightEndpointAdmissionTests(unittest.TestCase):
    def test_invalid_hosts_are_rejected_without_connecting(self):
        public = transport.public_hex(Ed25519PrivateKey.generate())
        with patch.object(transport, "_connect_deadline") as connect:
            for host in ("", "127.0.0.1\n", "http://localhost", "user@localhost", "[::1]"):
                with self.subTest(host=repr(host)):
                    with self.assertRaises(ValueError):
                        transport.probe(host, 39931, public)
                    with self.assertRaises(ValueError):
                        transport.benchmark(host, 39931, public)
            connect.assert_not_called()

    def test_read_budget_rejects_invalid_sizes_before_socket_use(self):
        from unittest.mock import Mock
        sock = Mock()
        for count in (-1, True, transport.BENCH_BYTES + 101):
            with self.assertRaises(ValueError):
                transport._read_exact(sock, count)
        sock.recv.assert_not_called()

    def test_ipv6_loopback_listener_uses_ipv6_family(self):
        key = Ed25519PrivateKey.generate()
        try:
            server = transport.make_server("::1", 0, key)
        except OSError as exc:
            self.skipTest(f"IPv6 loopback unavailable: {exc}")
        with server:
            self.assertEqual(server.address_family, socket.AF_INET6)
            thread = threading.Thread(target=server.serve_forever,
                                      kwargs={"poll_interval": 0.05}, daemon=True)
            thread.start()
            try:
                result = transport.probe("::1", server.server_address[1], transport.public_hex(key))
                self.assertEqual(result["status"], "REACHABILITY_VERIFIED")
                self.assertFalse(result["activation_authorized"])
            finally:
                server.shutdown()
                thread.join(3)
            self.assertFalse(thread.is_alive())

    def test_bind_rejects_public_wildcard_and_multicast_before_socket_creation(self):
        key = Ed25519PrivateKey.generate()
        with patch.object(transport.socketserver.TCPServer, "__init__") as bind:
            for host in ("0.0.0.0", "::", "203.0.113.1", "2001:db8::1",
                         "224.0.0.1", "ff02::1"):
                with self.subTest(host=host), self.assertRaises(ValueError):
                    transport.make_server(host, 0, key)
            bind.assert_not_called()

    def test_expired_resolution_does_not_start_a_worker(self):
        import time
        with patch.object(transport.threading, "Thread") as worker:
            with self.assertRaises(TimeoutError):
                transport._resolve_candidates("fixture.invalid", 39931, time.monotonic() - 1)
            worker.assert_not_called()

    def test_stalled_resolver_is_bounded_and_cannot_spawn_replacements(self):
        import time
        entered = threading.Event()
        release = threading.Event()
        slot = threading.BoundedSemaphore(1)

        def resolve(*args, **kwargs):
            entered.set()
            release.wait(3)
            return [(socket.AF_INET, socket.SOCK_STREAM, socket.IPPROTO_TCP,
                     "", ("127.0.0.1", 39931))]

        with patch.object(transport, "_DNS_SLOT", slot), \
             patch.object(transport.socket, "getaddrinfo", side_effect=resolve) as lookup:
            try:
                with self.assertRaises(TimeoutError):
                    transport._resolve_candidates("fixture.invalid", 39931,
                                                  time.monotonic() + 0.1)
                self.assertTrue(entered.wait(1))
                with self.assertRaises(TimeoutError):
                    transport._resolve_candidates("fixture.invalid", 39931,
                                                  time.monotonic() + 1)
                lookup.assert_called_once()
            finally:
                release.set()
                self.assertTrue(slot.acquire(timeout=2))
                slot.release()

    def test_numeric_loopback_needs_no_resolver_slot(self):
        import time
        slot = threading.BoundedSemaphore(1)
        slot.acquire()
        with patch.object(transport, "_DNS_SLOT", slot), \
             patch.object(transport.socket, "getaddrinfo") as lookup:
            self.assertEqual(transport._resolve_candidates("127.0.0.1", 39931,
                             time.monotonic() + 1)[0][-1], ("127.0.0.1", 39931))
            lookup.assert_not_called()
        slot.release()

    def test_failed_address_is_closed_before_next_attempt(self):
        import time
        from unittest.mock import Mock
        first, second = Mock(), Mock()
        first.connect.side_effect = OSError("fixture")
        addresses = [
            (socket.AF_INET, socket.SOCK_STREAM, socket.IPPROTO_TCP, ("127.0.0.1", 1)),
            (socket.AF_INET, socket.SOCK_STREAM, socket.IPPROTO_TCP, ("127.0.0.1", 2)),
        ]
        with patch.object(transport, "_resolve_candidates", return_value=addresses), \
             patch.object(transport.socket, "socket", side_effect=[first, second]):
            self.assertIs(transport._connect_deadline("fixture.invalid", 39931,
                                                     time.monotonic() + 1), second)
        first.close.assert_called_once()
        second.close.assert_not_called()

    def test_bind_rejects_dns_name_and_invalid_port(self):
        key = Ed25519PrivateKey.generate()
        with self.assertRaises(ValueError):
            transport.make_server("example.invalid", 0, key)
        with self.assertRaises(ValueError):
            transport.make_server("127.0.0.1", True, key)


if __name__ == "__main__":
    unittest.main()
