"""Tool protocol tests without an IDE, model or network."""
import unittest
from types import SimpleNamespace

from blackchpok_ide import tool_protocol as protocol


def observation(**changes):
    values = dict(name="read_file", ok=True, output="Привіт 世界",
                  error="", call_id="call_1", attempts=1, duplicate=False,
                  rejected=False, code="", retryable=False, details={})
    values.update(changes)
    return SimpleNamespace(**values)


class ToolProtocolTests(unittest.TestCase):
    def test_success_and_untrusted_data(self):
        payload = protocol.observation_payload(observation())
        decoded = protocol.decode(protocol.encode(payload, 4096))
        self.assertTrue(decoded["ok"])
        self.assertEqual(decoded["code"], "ok")
        self.assertEqual(decoded["output"], "Привіт 世界")
        self.assertTrue(decoded["untrusted"])

    def test_failure_metadata(self):
        result = observation(ok=False, code="command_failed", output="",
                             error="process failed", details={"exit_code": 17})
        decoded = protocol.decode(protocol.encode(
            protocol.observation_payload(result), 4096))
        self.assertFalse(decoded["ok"])
        self.assertEqual(decoded["details"]["exit_code"], 17)
        self.assertFalse(decoded["retryable"])

    def test_cached_result(self):
        payload = protocol.observation_payload(observation(
            duplicate=True, attempts=0, call_id="call_2"))
        self.assertTrue(payload["cached"])
        self.assertEqual(payload["attempts"], 0)
        self.assertEqual(payload["call_id"], "call_2")

    def test_clipping_preserves_valid_json(self):
        payload = protocol.observation_payload(observation(
            output=('quote"\\\n世界' * 1000)))
        body = protocol.encode(payload, 1000)
        self.assertLessEqual(len(body), 1000)
        decoded = protocol.decode(body)
        self.assertTrue(decoded["truncated"])
        self.assertTrue(decoded["ok"])
        smaller = protocol.clip(body, 400)
        self.assertLessEqual(len(smaller), 400)
        self.assertTrue(protocol.decode(smaller)["truncated"])

    def test_large_metadata_preserves_untrusted_marker(self):
        payload = protocol.observation_payload(observation(
            output="untrusted content " * 200,
            details={"large": "x" * 10000}))
        body = protocol.encode(payload, 300)
        self.assertLessEqual(len(body), 300)
        decoded = protocol.decode(body)
        self.assertTrue(decoded["untrusted"])
        self.assertTrue(decoded["truncated"])
        self.assertEqual(decoded["tool"], "read_file")
        self.assertEqual(decoded["call_id"], "call_1")
        self.assertNotIn("details", decoded)
        smaller = protocol.clip(body, 130)
        self.assertLessEqual(len(smaller), 130)
        self.assertTrue(protocol.decode(smaller)["untrusted"])

    def test_tiny_limit_preserves_minimum_envelope(self):
        payload = protocol.observation_payload(observation(
            ok=False, code="permission_denied", error="denied",
            details={"large": "x" * 1000}))
        decoded = protocol.decode(protocol.encode(payload, 1))
        self.assertTrue(decoded["untrusted"])
        self.assertTrue(decoded["truncated"])
        self.assertFalse(decoded["ok"])
        self.assertEqual(decoded["code"], "permission_denied")
        self.assertEqual(decoded["output"], "")

    def test_legacy_history(self):
        self.assertIsNone(protocol.decode("ПОМИЛКА: legacy"))
        self.assertEqual(protocol.clip("legacy", 100), "legacy")
        self.assertIsNone(protocol.decode('{"ok":true,"output":"example"}'))

    def test_valid_batch(self):
        calls = [{"id": "a", "function": {"name": "read_file", "arguments": "{}"}},
                 {"id": "b", "function": {"name": "write_file", "arguments": "{}"}}]
        self.assertTrue(protocol.valid_call_batch(calls))
        self.assertFalse(protocol.valid_call_batch([calls[0], calls[0]]))

    def test_malformed_batch(self):
        for batch in ([{}], [{"id": "a"}],
                      [{"id": "", "function": {"name": "read_file"}}],
                      [{"id": "a", "function": {"name": ""}}],
                      "not a list"):
            self.assertFalse(protocol.valid_call_batch(batch))


if __name__ == "__main__":
    unittest.main()
