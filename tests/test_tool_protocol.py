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

    def test_clipping_retains_small_revision_reference_not_bulky_metadata(self):
        digest = "a" * 64
        payload = protocol.observation_payload(observation(
            details={"read_path": "src/app.py", "read_sha256": digest, "large": "x" * 10000},
            output="fixture " * 100))
        clipped = protocol.decode(protocol.encode(payload, 600))
        self.assertEqual(clipped["details"], {"read_path": "src/app.py", "read_sha256": digest})
        self.assertTrue(clipped["untrusted"])
        self.assertTrue(clipped["truncated"])
        for path in ("../secret", "/etc/passwd", "C:/secret", "a\\b", "x\nnew"):
            invalid = dict(payload, details={"read_path": path, "read_sha256": digest})
            self.assertEqual(protocol.historical_revision(invalid), {})
        self.assertEqual(protocol.historical_revision(dict(payload, cached=True)), {})
        self.assertEqual(protocol.historical_revision(dict(payload, ok=False)), {})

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


class NativeToolFrameTests(unittest.TestCase):
    def test_qwen_literal_closing_tag_is_not_end_of_call(self):
        import json
        from blackchpok_ide import tool_dialect
        from blackchpok_ide.native.chatfmt import ToolCallParser
        content = '</tool_call> [TOOL_CALLS]read_file[ARGS]{"path":"x"} <read_file path="x"/>'
        call = "<tool_call>" + json.dumps({"name": "write_file", "arguments": {
            "path": "fixture.txt", "content": content}}) + "</tool_call>"
        for size in (1, 7, len(call)):
            parser = ToolCallParser(known={"write_file", "read_file"},
                                    dialect=tool_dialect.Dialect(kind=tool_dialect.QWEN,
                                                                call_marker="<tool_call>"))
            shown = "".join(parser.feed(call[i:i + size])
                            for i in range(0, len(call), size)) + parser.finish()
            self.assertEqual(shown, "")
            parsed = parser.native_calls()
            self.assertEqual([item["function"]["name"] for item in parsed], ["write_file"])
            self.assertEqual(json.loads(parsed[0]["function"]["arguments"])["content"], content)
        self.assertEqual(tool_dialect.strip_native_calls("Before " + call + " after"),
                         "Before  after")

    def test_mistral_whitespace_and_nested_qwen_literal(self):
        import json
        from blackchpok_ide import tool_dialect
        from blackchpok_ide.native.chatfmt import ToolCallParser
        value = '<tool_call>{"name":"read_file","arguments":{"path":"x"}}</tool_call>'
        call = "[TOOL_CALLS]write_file[ARGS]\n " + json.dumps({
            "path": "fixture.txt", "content": value})
        parser = ToolCallParser(known={"write_file", "read_file"},
                                dialect=tool_dialect.Dialect(kind=tool_dialect.MISTRAL,
                                                            call_marker="[TOOL_CALLS]"))
        self.assertEqual(parser.feed(call) + parser.finish(), "")
        result = parser.native_calls()
        self.assertEqual([item["function"]["name"] for item in result], ["write_file"])
        self.assertEqual(json.loads(result[0]["function"]["arguments"])["content"], value)

    def test_truncated_native_wrapper_is_not_recovered_as_executable_json(self):
        from blackchpok_ide import llm_client, tool_dialect
        from blackchpok_ide.native.engine import NativeEngine
        text = '<tool_call>{"name":"read_file","arguments":{"path":"x"}}'
        known = {"read_file"}
        self.assertTrue(tool_dialect.has_explicit_tool_call(text))
        self.assertEqual(tool_dialect.extract_native_calls(text, known), [])
        self.assertEqual(llm_client.extract_tool_calls(text, [], known), [])
        self.assertEqual(NativeEngine()._extract_calls(text, [], "", known_names=known), [])

    def test_invalid_member_rejects_entire_explicit_batch(self):
        import json
        from blackchpok_ide import tool_dialect
        good = {"name": "read_file", "arguments": {"path": "fixture.txt"}}
        for bad in ({"name": "unknown", "arguments": {}},
                    {"name": "read_file", "arguments": "broken"}):
            text = "<tool_call>" + json.dumps([good, bad]) + "</tool_call>"
            self.assertEqual(tool_dialect.extract_native_calls(text, {"read_file"}), [])

    def test_invalid_text_arguments_do_not_become_empty_object(self):
        from blackchpok_ide.llm_client import _as_tool_calls
        known = {"list_dir"}
        for args in ('{bad', '[]', None, [], {"x": float("nan")}):
            self.assertEqual(_as_tool_calls({"name": "list_dir", "arguments": args}, known), [])
        self.assertEqual(len(_as_tool_calls({"name": "list_dir", "arguments": {}}, known)), 1)


if __name__ == "__main__":
    unittest.main()
