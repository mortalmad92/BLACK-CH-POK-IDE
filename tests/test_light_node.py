"""Independent light node prototype and proposed emission budget tests."""
from pathlib import Path
from tempfile import TemporaryDirectory
import threading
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


if __name__ == "__main__":
    unittest.main()
