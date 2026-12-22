import unittest
from pathlib import Path
from tools.rust_migration_engine import generate


class MigrationEngineTests(unittest.TestCase):
    def test_retention_preserves_malformed_metadata_and_mode_precedence(self):
        from unittest.mock import Mock, patch
        from blackchpok_ide import context_policy as policy, point_edit
        native = Mock(return_value=2)
        with patch.object(point_edit, "local_retention", native):
            self.assertIs(policy.retention(steps_used=True), policy.Retention.DEEP)
            self.assertIs(policy.retention(mode="fresh", steps_used=None), policy.Retention.SHALLOW)
            self.assertIs(policy.retention(steps_used=2**63), policy.Retention.DEEP)
            native.assert_not_called()
            self.assertIs(policy.retention(intent="edit", semantic_known=True), policy.Retention.MEDIUM)
            native.assert_called_once_with(0, 2, 0, 8)
            native.return_value = 0
            with self.assertRaises(RuntimeError):
                policy.retention()

    def test_adaptive_layout_shares_validated_clamp_and_rollback(self):
        from unittest.mock import Mock, patch
        from blackchpok_ide import adaptive, layout, point_edit
        self.assertIs(adaptive._clamp, layout.clamp)
        with patch.object(point_edit, "local_formulas", None):
            expected = [adaptive.chat_width_for(n) for n in (240, 640, 1920)]
        native = Mock(side_effect=layout._python_clamp)
        with patch.object(point_edit, "local_formulas", (native, None)):
            self.assertEqual([adaptive.chat_width_for(n) for n in (240, 640, 1920)], expected)
            self.assertTrue(native.called)

    def test_self_migration_rejects_wrong_or_untrusted_formulas(self):
        import json
        from tools.rust_migration_engine import formula_source, formula_prompt
        prompt = formula_prompt(Path(__file__).resolve().parents[1])
        self.assertIn("def snap_up", prompt)
        plan = {"clamp": "max(low, min(value, high))",
                "snap_up": "max(step, ((max(0, target) + step - 1) // step) * step)"}
        self.assertIn("chpok_snap_up_v1", formula_source(json.dumps(plan)))
        for wrong in ("target", "((target + step - 1) // step) * step",
                      "__import__('os')", "target + 1; panic!()"):
            with self.assertRaises(ValueError):
                formula_source(json.dumps(dict(plan, snap_up=wrong)))

    def test_self_migration_preserves_python_integer_semantics(self):
        from unittest.mock import Mock, patch
        from blackchpok_ide import context_budget, layout, point_edit
        clamp, snap = Mock(return_value=5), Mock(return_value=0)
        with patch.object(point_edit, "local_formulas", (clamp, snap)):
            self.assertEqual(layout.clamp(7, 1, 5), 5)
            self.assertEqual(layout.clamp(2**100, 1, 8), 8)
            clamp.assert_called_once_with(7, 1, 5)
            self.assertEqual(context_budget._snap_up(2**63-1), 2**63)
            self.assertEqual(context_budget._snap_up("1"), 2048)
            snap.assert_called_once_with(2**63-1, 2048)

    def test_png_frame_adapter_and_legacy_fallback(self):
        from unittest.mock import Mock, patch
        from blackchpok_ide import point_edit as pe
        raw = bytes([0, 1, 2, 3, 255])
        with patch.object(pe, "_rust_candidate", (object(), None)):
            self.assertIsNone(pe.native_png_frame(raw, 1, 1, 4))
        # Model a legacy DLL with only the PNG frame capability. An open
        # Mock invents every missing export and does not represent a DLL.
        lib = Mock(spec=["chpok_png_frame_abi"])
        lib.chpok_png_frame_abi.return_value = 1
        with patch.object(pe, "_rust_candidate", (lib, None)), patch.object(pe, "_native_call") as call:
            self.assertIsNone(pe.native_png_frame(raw[:-1], 1, 1, 4))
            self.assertIsNone(pe.native_png_frame(b"\x05" + raw[1:], 1, 1, 4))
            call.assert_not_called()
            call.return_value = raw[1:4]
            result = pe.native_png_frame(raw, 1, 1, 4)
            self.assertIsInstance(result, bytearray)
            self.assertEqual(result, raw[1:4])
            call.return_value = b""
            with self.assertRaises(RuntimeError):
                pe.native_png_frame(raw, 1, 1, 4)

    def test_layout_clamp_is_staged_with_reversed_bounds_handled(self):
        from tools.rust_migration_nightly import integer_candidates
        root = Path(__file__).resolve().parents[1]
        tasks = integer_candidates(lambda path: (root / path).read_bytes(), ["blackchpok_ide/layout.py"])
        raw, = [data for path, data, name, _ in tasks
                if path == "blackchpok_ide/layout.py" and name == "_python_clamp"]
        rust, manifest = generate(raw, ["_python_clamp"])
        self.assertIn("let py_high = if py_high < py_low { py_low } else { py_high };", rust)
        self.assertIn("i64::max(py_low, i64::min(py_value, py_high))", rust)
        self.assertFalse(manifest["accepted"])

    def test_real_generated_paeth_matches_checked_in_candidate(self):
        root = Path(__file__).resolve().parents[1]
        rust, manifest = generate((root / "blackchpok_ide/multiscale.py").read_bytes(), ["_paeth"])
        self.assertEqual(rust, (root / "rust/blackchpok_generated_paeth.rs").read_text(encoding="utf-8"))
        self.assertFalse(manifest["accepted"])

    def test_refuses_unsupported_operation(self):
        with self.assertRaises(ValueError):
            generate(b"def f(a: int) -> int:\n    return a / 2\n", ["f"])

    def test_no_native_candidate_keeps_python(self):
        from unittest.mock import patch
        from blackchpok_ide import point_edit
        with patch.object(point_edit, "_rust_candidate", None):
            self.assertIsNone(point_edit.native_png_row(b"abc", b"abc", 3, 4))


    def test_rgb_python_route_without_candidate(self):
        from unittest.mock import patch
        from blackchpok_ide import point_edit, multiscale
        pixels = bytes([10,20,30,30,40,50,50,60,70,70,80,90])
        with patch.object(point_edit, "_rust_candidate", None):
            self.assertEqual(multiscale.crop_rgb(pixels, 2, 2, (1,0,2,2)),
                             (1,2,bytes([30,40,50,70,80,90])))
            self.assertEqual(multiscale.resize_rgb(pixels, 2, 2, 1, 1),
                             (1,1,bytes([40,50,60])))

    def test_generated_output_names_are_automatic_idempotent_and_non_overwriting(self):
        import tempfile
        from tools.rust_migration_engine import main, prefixed_rust_output
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "fixture.py"
            source.write_text("def f(a: int) -> int:\n    return a + 1\n", encoding="utf-8")
            old = root / "candidate.rs"
            new = root / "blackchpok_candidate.rs"
            old.write_text("legacy evidence", encoding="utf-8")
            self.assertEqual(prefixed_rust_output(old), new)
            self.assertEqual(prefixed_rust_output(new), new)
            self.assertEqual(main([str(source), "--function", "f", "--output", str(old)]), 0)
            self.assertIn("pub fn blackchpok_py_f(", new.read_text(encoding="utf-8"))
            self.assertEqual(old.read_text(encoding="utf-8"), "legacy evidence")
            self.assertEqual(main([str(source), "--function", "f", "--output", str(old), "--verify"]), 0)
            with self.assertRaises(SystemExit):
                main([str(source), "--function", "f", "--output", str(old)])
            with self.assertRaises(ValueError):
                prefixed_rust_output(root / "candidate.txt")
