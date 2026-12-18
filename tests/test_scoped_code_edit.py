"""Shared local/remote coding delta and native adapter synthetic contracts."""
import base64
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from blackchpok_ide import point_edit as pe
from blackchpok_ide import scoped_code_edit as sc
from blackchpok_ide.codemesh_assembly import assemble_file
from blackchpok_ide.codemesh_delivery import EditScope, ScopeContract
from blackchpok_ide.codemesh_protocol import canonical


class ScopedCodeEditTests(unittest.TestCase):
    def setUp(self):
        self.base = pe.BOM + "secret outside\r\nold = 'ї'\r\nother\nhidden tail".encode()
        a, b = pe.line_span(self.base, 2, 3)
        self.scope = EditScope("p1", "src/code.py", pe.digest(self.base), a, b)
        self.contract = ScopeContract("a" * 64, "b" * 64, (self.scope,))
        self.grant = sc.create_grant(self.contract, self.scope, self.base,
                                    start_line=2, end_line=3, objective="Fix the value")
        self.kw = {"contract_digest": self.contract.digest, "piece": "p1"}
        self.grants = (self.grant,)

    def result(self, **updates):
        args = {"fragment": 1, "start_line": 1, "end_line": 1, "new_string": "new = 'я'"}
        args.update(updates)
        return {"finish_reason": "tool_calls", "tool_calls": [
            {"function": {"name": sc.TOOL_NAME, "arguments": json.dumps(args, ensure_ascii=False)}}]}

    def patch(self):
        return sc.patch_from_model_result(self.result(), self.grants, **self.kw)

    def test_only_fragment_disclosed_and_roundtrips_to_existing_assembler(self):
        raw = self.grant.to_bytes()
        self.assertNotIn(b"secret outside", raw)
        self.assertNotIn(b"hidden tail", raw)
        self.assertEqual(sc.grants_from_blobs((raw,), **self.kw), self.grants)
        messages, tools = sc.model_request(self.grants, **self.kw)
        self.assertEqual(len(tools), 1)
        self.assertNotIn("secret outside", json.dumps(messages))
        self.assertNotIn("hidden tail", json.dumps(messages))
        edits = sc.validate_patch(self.patch(), self.grants, **self.kw)
        actual = assemble_file(self.scope.path, self.base, edits, allowed_pieces=("p1",))
        self.assertEqual(actual, self.base.replace("old = 'ї'".encode(), "new = 'я'".encode()))

    def test_reject_stale_base_outside_scope_and_wrong_contract(self):
        for base, start, end in ((self.base + b"changed", 2, 3), (self.base, 1, 2)):
            with self.assertRaises((ValueError, PermissionError)):
                sc.create_grant(self.contract, self.scope, base, start_line=start,
                                end_line=end, objective="Edit")
        with self.assertRaises(PermissionError):
            sc.grants_from_blobs((self.grant.to_bytes(),), contract_digest="c" * 64, piece="p1")

    def test_reject_tampered_patch_and_whole_file_proposals(self):
        row = json.loads(self.patch())[0]
        for update in ({"path": "other.py"}, {"start": 0}, {"preimage_digest": "0" * 64},
                       {"base_digest": "0" * 64}, {"replacement": base64.b64encode(b"\0").decode()}):
            with self.subTest(update=update), self.assertRaises((ValueError, PermissionError)):
                sc.validate_patch(canonical([dict(row, **update)]), self.grants, **self.kw)
        with self.assertRaises(ValueError):
            sc.validate_patch(b"complete file", self.grants, **self.kw)

    def test_reject_wrong_tool_out_of_range_overlap_and_incomplete_generation(self):
        for result in (self.result(fragment=2), self.result(start_line=3, end_line=3),
                       {"finish_reason": "length", "tool_calls": self.result()["tool_calls"]},
                       {"finish_reason": "tool_calls", "tool_calls": self.result()["tool_calls"] * 2},
                       {"finish_reason": "tool_calls", "tool_calls": [
                           {"function": {"name": "write_file", "arguments": "{}"}}]}):
            with self.subTest(result=result), self.assertRaises((ValueError, PermissionError)):
                sc.patch_from_model_result(result, self.grants, **self.kw)

    def test_native_api_uses_one_tool_exact_model_and_reserves_output(self):
        from blackchpok_ide.native.api import NativeRuntime
        runtime = NativeRuntime.__new__(NativeRuntime)
        runtime.generate = Mock(return_value=dict(self.result(), stats={"prompt_tokens": 123},
                                                  model="fixture.gguf"))
        result = runtime.propose_scoped_edits(self.grants, **self.kw, expected_model="fixture.gguf",
                                              max_output_tokens=256)
        args = runtime.generate.call_args.kwargs
        self.assertEqual(args["expected_model"], "fixture.gguf")
        self.assertEqual(args["params"].max_tokens, 256)
        self.assertTrue(args["params"].strict_output_reserve)
        self.assertTrue(args["params"].isolated_context)
        self.assertEqual(len(args["tools"]), 1)
        self.assertEqual(result["stats"]["prompt_tokens"], 123)
        self.assertEqual(result["patch"], self.patch())
        self.assertFalse(result["applied"])

    def test_native_scoped_kv_clears_before_after_even_on_exception(self):
        from blackchpok_ide.native.engine import NativeEngine, NativeInputError
        context = SimpleNamespace(cache=object(), clear_cache=Mock())
        with self.assertRaises(RuntimeError):
            with NativeEngine._vision_cache_scope(context, False, isolated=True):
                context.clear_cache.assert_called_once()
                raise RuntimeError("fixture")
        self.assertEqual(context.clear_cache.call_count, 2)
        context.cache = None
        with self.assertRaises(NativeInputError):
            with NativeEngine._vision_cache_scope(context, False, isolated=True):
                self.fail("Unverifiable cache isolation admitted")

    def test_native_worker_only_gets_approved_fragments_and_rejects_invalid_result(self):
        runtime = Mock()
        runtime.propose_scoped_edits.return_value = {"patch": self.patch(), "applied": False}
        coder = sc.NativeScopedCoder(runtime, contract_digest=self.contract.digest,
                                    expected_model="fixture.gguf", max_output_tokens=256)
        request = SimpleNamespace(piece_id="p1")
        raw = self.grant.to_bytes()
        blobs = {pe.digest(raw): raw}
        self.assertEqual(coder(request, blobs, lambda: False), self.patch())
        with self.assertRaises(PermissionError):
            coder(request, dict(blobs, extra=self.base), lambda: False)
        runtime.propose_scoped_edits.return_value = {"patch": b"invalid", "applied": False}
        with self.assertRaises(ValueError):
            coder(request, blobs, lambda: False)
        self.assertEqual(coder(request, blobs, lambda: True), b"")

    def test_coordinator_strict_mode_refuses_legacy_and_revalidates_candidate(self):
        from blackchpok_ide.codemesh_coordinator import MeshCoordinator
        coordinator = MeshCoordinator.__new__(MeshCoordinator)
        coordinator.manifest = SimpleNamespace(contract_digest=self.contract.digest)
        coordinator.require_scoped_edits = True
        raw = self.grant.to_bytes()
        blobs = {pe.digest(raw): raw}
        coordinator._validate_scoped_candidate("p1", self.patch(), blobs)
        with self.assertRaises(PermissionError):
            coordinator._validate_scoped_candidate("p1", b"legacy", {"x": self.base})
        with self.assertRaises(ValueError):
            coordinator._validate_scoped_candidate("p1", b"legacy", blobs)


class LocalRegistryPointEditTests(unittest.TestCase):
    def setUp(self):
        from blackchpok_ide.agent_tools import ToolRegistry
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.registry = ToolRegistry(self.root)
        self.target = self.root / "code.txt"
        self.base = pe.BOM + b"".join(f"line {i}\r\n".encode() for i in range(1, 2001))
        self.target.write_bytes(self.base)

    def test_read_bound_revision_and_stale_edit(self):
        listing = self.registry.call("read_file", {"path": "code.txt"})
        self.assertTrue(listing.ok, listing.output)
        self.assertIn("sha256=" + pe.digest(self.base), listing.output)
        self.assertNotIn("line 1000", listing.output)
        args = {"path": "code.txt", "start_line": 1000, "end_line": 1000,
                "new_string": "changed", "expected_sha256": pe.digest(self.base)}
        missing = dict(args)
        missing.pop("expected_sha256")
        self.assertFalse(self.registry.call("edit_file", missing).ok)
        edited = self.registry.call("edit_file", args)
        self.assertTrue(edited.ok, edited.output)
        self.assertEqual(self.target.read_bytes(), self.base.replace(b"line 1000\r\n", b"changed\r\n"))
        self.assertFalse(self.registry.call("edit_file", args).ok)
        self.assertEqual((self.root / "code.txt.bak").read_bytes(), self.base)

    def test_model_full_rewrite_requires_opt_in_and_exact_revision(self):
        args = {"path": "code.txt", "content": "replacement"}
        self.assertFalse(self.registry.call("write_file", args).ok)
        self.assertFalse(self.registry.call("write_file", dict(args, allow_full_rewrite=True,
                                                             expected_sha256="0" * 64)).ok)
        self.assertEqual(self.target.read_bytes(), self.base)
        self.assertTrue(self.registry.call("write_file", dict(args, allow_full_rewrite=True,
                                                            expected_sha256=pe.digest(self.base))).ok)
        self.assertEqual(self.target.read_bytes(), b"replacement")

    def test_append_preserves_original_and_new_file_is_create_only(self):
        result = self.registry.call("append_file", {"path": "code.txt", "content": "tail"})
        self.assertTrue(result.ok, result.output)
        self.assertEqual(self.target.read_bytes(), self.base + b"tail\r\n")
        self.assertTrue(self.registry.call("write_file", {"path": "new.txt", "content": "new"}).ok)
        self.assertFalse(self.registry.call("write_file", {"path": "new.txt", "content": "other"}).ok)


if __name__ == "__main__":
    unittest.main()
