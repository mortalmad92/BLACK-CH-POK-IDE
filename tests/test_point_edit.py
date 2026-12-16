"""Offline byte-level regression fixtures."""
import unittest
from blackchpok_ide import point_edit as pe


class PointEditTests(unittest.TestCase):
    def test_preserves_1999_other_lines_and_bom(self):
        base = pe.BOM + b"".join(
            f"line {i}\r\n".encode() if i % 2 else f"line {i}\n".encode()
            for i in range(1, 2001))
        left, right, replacement = pe.line_change(base, 1000, 1000, "changed")
        result = pe.apply_changes(base, [(left, right, replacement)])
        self.assertEqual(result, base[:left] + b"changed\n" + base[right:])
        self.assertEqual(result.count(b"\n"), 2000)

    def test_preserves_last_line_without_terminator_and_mixed_outside(self):
        base = b"a\r\nb\nc"
        change = pe.line_change(base, 3, 3, "new\nsecond\n")
        self.assertEqual(pe.apply_changes(base, [change]), b"a\r\nb\nnew\nsecond")
        change = pe.line_change(base, 2, 2, "")
        self.assertEqual(pe.apply_changes(base, [change]), b"a\r\nc")

    def test_last_unterminated_line_uses_preceding_style(self):
        for eol in (b"\r\n", b"\r", b"\n"):
            with self.subTest(eol=eol):
                base = b"first" + eol + b"last"
                change = pe.line_change(base, 2, 2, "new\nsecond\n")
                self.assertEqual(pe.apply_changes(base, [change]),
                                 b"first" + eol + b"new" + eol + b"second")

    def test_exact_multiline_replacement_uses_each_local_line_style(self):
        base = b"x\r\nx\rx\nx"
        changes = pe.exact_changes(base, "x", "a\nb", replace_all=True)
        self.assertEqual(pe.apply_changes(base, changes),
                         b"a\r\nb\r\na\rb\ra\nb\na\nb")

    def test_exact_match_with_crlf_and_unicode(self):
        base = "a\r\nстарий\r\nтекст\r\nz".encode()
        changes = pe.exact_changes(base, "старий\nтекст", "новий\nкод")
        self.assertEqual(pe.apply_changes(base, changes), "a\r\nновий\r\nкод\r\nz".encode())

    def test_refuses_ambiguous_stale_binary_and_invalid_boundaries(self):
        for fn in (
                lambda: pe.exact_changes(b"x\nx", "x", "y"),
                lambda: pe.exact_changes(b"x", "not present", "y"),
                lambda: pe.line_change(b"x", 1, 2, "y"),
                lambda: pe.line_change(b"x\0", 1, 1, "y"),
                lambda: pe.apply_changes("ї".encode(), [(1, 2, b"x")]),
                lambda: pe.apply_changes(pe.BOM + b"x", [(0, 3, b"")])):
            with self.subTest(fn=fn), self.assertRaises(ValueError):
                fn()

    def test_multiple_exact_matches_require_explicit_permission(self):
        base = b"x\r\nx\nz"
        changes = pe.exact_changes(base, "x", "y", replace_all=True)
        self.assertEqual(pe.apply_changes(base, changes), b"y\r\ny\nz")


    def test_exact_match_cannot_split_one_crlf_into_two_lines(self):
        with self.assertRaises(ValueError):
            pe.exact_changes(b"a\r\nb", "\n\n", "x")
        with self.assertRaises(ValueError):
            pe.apply_changes(b"a\r\nb", [(2, 3, b"")])

    def test_append_keeps_original_bytes_and_uses_last_line_style(self):
        base = pe.BOM + b"a\nb\r\nc"
        self.assertEqual(pe.append_text(base, "d\ne"), base + b"\r\nd\r\ne\r\n")
        self.assertEqual(pe.append_text(pe.BOM, "x"), pe.BOM + b"x\n")


if __name__ == "__main__":
    unittest.main()
