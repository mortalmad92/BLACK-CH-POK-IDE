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

    def test_line_span_contract_exhaustive_mixed_newlines_and_unicode(self):
        from itertools import product
        for bom in (b"", pe.BOM):
            for count in range(1, 5):
                for ends in product((b"\n", b"\r\n", b"\r"), repeat=count):
                    for unterminated in (False, True):
                        # Nonempty bodies prevent adjacent CR and LF from
                        # merging into a single terminator in this oracle.
                        bodies = ["ї", "z", "🧩", "last"][:count]
                        lines = [body.encode("utf-8") + end
                                 for body, end in zip(bodies, ends)]
                        if unterminated:
                            lines[-1] = bodies[-1].encode("utf-8")
                        base = bom + b"".join(lines)
                        for start in range(1, count + 1):
                            for end in range(start, count + 1):
                                left, right = pe.line_span(base, start, end)
                                self.assertEqual(left, len(bom) + sum(map(len, lines[:start - 1])))
                                self.assertEqual(base[left:right], b"".join(lines[start - 1:end]))
        for base, start, end in ((b"", 1, 1), (pe.BOM, 1, 1), (b"x\n", 2, 2),
                                 (b"x", True, 1), (b"x", 1, False),
                                 (b"x\0", 1, 1), (b"\xff", 1, 1),
                                 (b"x", 0, 1), (b"x", 2, 1)):
            with self.subTest(base=base, start=start, end=end), self.assertRaises(ValueError):
                pe.line_span(base, start, end)

    def test_normalized_replacement_must_fit_actual_patch_bound(self):
        value = "x\n" * (pe.MAX_REPLACEMENT // 2)
        with self.assertRaisesRegex(ValueError, "Invalid bounded text bytes"):
            pe.line_change(b"old\r\n", 1, 1, value)
        with self.assertRaisesRegex(ValueError, "Invalid bounded text bytes"):
            pe.exact_changes(b"old\r\n", "old", value)
        exact = "x" * (pe.MAX_REPLACEMENT - 2)
        change = pe.line_change(b"old\r\n", 1, 1, exact)
        self.assertEqual(len(change[2]), pe.MAX_REPLACEMENT)
        self.assertEqual(pe.apply_changes(b"old\r\n", [change]), exact.encode() + b"\r\n")

    def test_final_file_size_checked_before_publication(self):
        base = b"x" * (pe.MAX_FILE - 2) + b"\ny"
        self.assertEqual(len(base), pe.MAX_FILE)
        with self.assertRaisesRegex(ValueError, "Edited file exceeds size limit"):
            pe.line_change(base, 2, 2, "yy")
        with self.assertRaisesRegex(ValueError, "Edited file exceeds size limit"):
            pe.apply_changes(base, [(len(base) - 1, len(base), b"yy")])
        # The final size, not a transient intermediate increase, is decisive.
        self.assertEqual(pe.apply_changes(base, [(0, 1, b"xx"),
                                               (len(base) - 1, len(base), b"")]),
                         b"x" + base[:-1])

    def test_append_keeps_original_bytes_and_uses_last_line_style(self):
        base = pe.BOM + b"a\nb\r\nc"
        self.assertEqual(pe.append_text(base, "d\ne"), base + b"\r\nd\r\ne\r\n")
        self.assertEqual(pe.append_text(pe.BOM, "x"), pe.BOM + b"x\n")


    def test_append_normalized_payload_bound(self):
        base = b"old\r\n"
        with self.assertRaisesRegex(ValueError, "Invalid bounded text bytes"):
            pe.append_text(base, "x\n" * (pe.MAX_REPLACEMENT // 2))
        exact = "x" * (pe.MAX_REPLACEMENT - 2) + "\n"
        self.assertEqual(pe.append_text(base, exact),
                         base + b"x" * (pe.MAX_REPLACEMENT - 2) + b"\r\n")
        # Implicit final newline does not reduce the caller's payload limit.
        self.assertEqual(pe.append_text(b"", "x" * pe.MAX_REPLACEMENT),
                         b"x" * pe.MAX_REPLACEMENT + b"\n")

    def test_append_last_terminator_matches_reference(self):
        import re
        from itertools import product

        eol = re.compile(rb"\r\n|\r|\n")
        for size in range(6):
            for symbols in product((b"x", b"\r", b"\n", "ї".encode()), repeat=size):
                for bom in (b"", pe.BOM):
                    base = bom + b"".join(symbols)
                    matches = eol.findall(base)
                    style = matches[-1] if matches else b"\n"
                    separator = (style if base not in (b"", pe.BOM)
                                 and not base.endswith((b"\r", b"\n")) else b"")
                    expected = base + separator + b"a" + style + b"b" + style
                    self.assertEqual(pe.append_text(base, "a\nb"), expected)

    def test_append_projected_file_bound(self):
        base = b"x" * (pe.MAX_FILE - 3)
        self.assertEqual(pe.append_text(base, "y"), base + b"\ny\n")
        with self.assertRaisesRegex(ValueError, "Edited file exceeds size limit"):
            pe.append_text(base, "yy")
        full = b"x" * (pe.MAX_FILE - 2) + b"\r\n"
        with self.assertRaisesRegex(ValueError, "Edited file exceeds size limit"):
            pe.append_text(full, "y")

if __name__ == "__main__":
    unittest.main()
