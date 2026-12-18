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

    def test_development_loader_requires_explicit_digest(self):
        from unittest.mock import patch
        import sys
        from pathlib import Path
        with patch.object(pe, "enable_rust_candidate") as load:
            for invalid in ("", "a" * 63, "!" * 64, None):
                with self.assertRaises(ValueError):
                    pe.enable_local_rust_candidate(invalid)
            load.assert_not_called()
            with patch.object(sys, "frozen", True, create=True):
                with self.assertRaises(RuntimeError):
                    pe.enable_local_rust_candidate("a" * 64)
            load.assert_not_called()

    def test_native_response_capacity_and_public_types(self):
        # The native path is exercised by the adapter test runner. The same
        # assertions also protect the Python oracle in ordinary CI.
        base = pe.BOM + b"x\r\nx\n"
        self.assertIs(type(pe.line_span(base, 1, 1)), tuple)
        self.assertIs(type(pe.line_change(base, 1, 1, "x")), tuple)
        changes = pe.exact_changes(base, "x", "", replace_all=True)
        self.assertIs(type(changes), tuple)
        self.assertEqual(pe.apply_changes(base, changes), pe.BOM + b"\r\n\n")
        self.assertEqual(pe.apply_changes(b"x", [(0, 1, b"")]), b"")
        self.assertEqual(pe.append_text(b"x", "y"), b"x\ny\n")
        for fn in (
            lambda: pe.line_span(b"x", 2**80, 2**80),
            lambda: pe.line_span(b"x", True, 1),
            lambda: pe.line_change(b"x", 1, 1, b"y"),
            lambda: pe.exact_changes(b"x", "x", "y", replace_all=1),
            lambda: pe.append_text(b"x", "\ud800"),
            lambda: pe.apply_changes(b"x", [(False, 1, b"y")]),
        ):
            with self.subTest(fn=fn), self.assertRaises(ValueError):
                fn()

    def test_append_projected_file_bound(self):
        base = b"x" * (pe.MAX_FILE - 3)
        self.assertEqual(pe.append_text(base, "y"), base + b"\ny\n")
        with self.assertRaisesRegex(ValueError, "Edited file exceeds size limit"):
            pe.append_text(base, "yy")
        full = b"x" * (pe.MAX_FILE - 2) + b"\r\n"
        with self.assertRaisesRegex(ValueError, "Edited file exceeds size limit"):
            pe.append_text(full, "y")

def benchmark_point_edit():
    """CLI compatibility wrapper around the shared runtime benchmark."""
    import json
    from blackchpok_ide.bench import point_edit_benchmark
    print(json.dumps(point_edit_benchmark(), sort_keys=True))


def write_rust_oracle(path):
    """Synthetic Python reference fixtures for the isolated Rust candidate."""
    from itertools import product
    from pathlib import Path

    rows = []
    def changes_text(changes):
        return ",".join(f"{a}:{b}:{raw.hex()}" for a, b, raw in changes)

    def emit(op, base, args, call, encode):
        try:
            expected = encode(call())
        except (ValueError, UnicodeError):
            expected = "!"
        rows.append("\t".join([op, base.hex(), *args, expected]))

    def span_text(pair):
        return f"{pair[0]}:{pair[1]}"

    def hex_text(value):
        return value.encode("utf-8").hex()

    for size in range(4):
        for symbols in product((b"a", b"\r", b"\n", "ї".encode()), repeat=size):
            for bom in (b"", pe.BOM):
                base = bom + b"".join(symbols)
                for start, end in ((0, 1), (1, 1), (1, 2), (2, 2), (3, 1)):
                    emit("span", base, [str(start), str(end)],
                         lambda: pe.line_span(base, start, end), span_text)
                    for value in ("", "new\nlast\n", "ї\r"):
                        emit("line", base, [str(start), str(end), hex_text(value)],
                             lambda: pe.line_change(base, start, end, value),
                             lambda change: changes_text([change]))
                for value in ("", " \t", "x", "x\r\ny", "ї\n"):
                    emit("append", base, [hex_text(value)],
                         lambda: pe.append_text(base, value), bytes.hex)
                for old in ("", "a", "aa", "\n", "\n\n", "a\n", "ї"):
                    for all_matches in (False, True):
                        value = "x\ny"
                        emit("exact", base, [hex_text(old), hex_text(value), str(int(all_matches))],
                             lambda: pe.exact_changes(base, old, value, replace_all=all_matches),
                             changes_text)
                for changes in ([], [(0, 1, b"x")], [(1, 2, b"")],
                                [(0, len(base), b"y")], [(0, 1, b"x"), (0, 1, b"y")]):
                    emit("apply", base, [changes_text(changes)],
                         lambda: pe.apply_changes(base, changes), bytes.hex)

    for base in (b"\xff", b"x\0", b"a\r\nb"):
        emit("span", base, ["1", "1"], lambda: pe.line_span(base, 1, 1), span_text)
        emit("append", base, ["78"], lambda: pe.append_text(base, "x"), bytes.hex)
        emit("apply", base, ["2:3:"], lambda: pe.apply_changes(base, [(2, 3, b"")]), bytes.hex)
    Path(path).write_text("\n".join(rows) + "\n", encoding="ascii")
    print(f"Python oracle cases: {len(rows)}")


def check_png_migration(directory, reference=None):
    """Exercise Paeth and all PNG filter types through RGB/RGBA public decoding."""
    import struct
    import zlib
    from pathlib import Path
    from unittest.mock import patch
    from blackchpok_ide import multiscale as png

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    results = []
    for width, height in ((1, 1), (2, 3), (257, 19)):
        for channels, kind in ((3, 2), (4, 6)):
            stride = width * channels
            raw = b"".join(bytes([4 if height < 5 else y % 5])
                           + bytes((i * 137 + y * 73) % 256 for i in range(stride))
                           for y in range(height))
            header = struct.pack(">IIBBBBB", width, height, 8, kind, 0, 0, 0)
            path = Path(directory) / "paeth.png"
            path.write_bytes(png.PNG_SIGNATURE + chunk(b"IHDR", header)
                             + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))
            with patch.object(pe, "_native_call", wraps=pe._native_call) as calls:
                decoded = png.read_png(path)
                if reference is None:
                    calls.assert_not_called()
                else:
                    assert calls.call_count == 1 and calls.call_args.args[1] == 9
                    assert decoded == reference[len(results)]
            results.append(decoded)
    return results


def check_image_pipeline(directory, reference=None):
    """Compare exact public PNG bytes and RGB transforms; prove dispatch at ultrawide size."""
    import hashlib
    import time
    from pathlib import Path
    from unittest.mock import patch
    from blackchpok_ide import multiscale as png

    results = []
    for width, height in ((1, 1), (257, 19), (3440, 1440)):
        rgb = (bytes(range(256)) * ((width * height * 3 + 255) // 256))[:width * height * 3]
        path = Path(directory) / "image-pipeline.png"
        with patch.object(pe, "_native_call", wraps=pe._native_call) as calls:
            start = time.perf_counter()
            png.write_png(path, width, height, rgb)
            assert png.read_png(path) == (width, height, bytearray(rgb))
            cropped = png.crop_rgb(rgb, width, height, (0, 0, max(1, width-1), height))
            resized = png.resize_rgb(rgb, width, height, max(1, width//4), max(1, height//4))
            elapsed = time.perf_counter() - start
            ops = [call.args[1] for call in calls.call_args_list]
        result = (hashlib.sha256(path.read_bytes()).hexdigest(), cropped[:2],
                  hashlib.sha256(cropped[2]).hexdigest(), resized[:2],
                  hashlib.sha256(resized[2]).hexdigest())
        if reference is None:
            assert not ops, ops
        else:
            assert result == reference[len(results)], (width, height)
            expected = [10, 9, 7] + ([8] if width > 1 or height > 1 else [])
            assert ops == expected, (width, height, ops)
        print(f"Image pipeline {width}x{height}: {elapsed*1000:.1f} ms; native ops={ops}")
        results.append(result)
    return results


def check_screenshot_pipeline(reference=None):
    """Actual screenshot public API, including alpha, odd dimensions and ultrawide."""
    import hashlib
    import struct
    import time
    import zlib
    from unittest.mock import patch
    from blackchpok_ide import screenshot as shot
    results = []
    for w, h in ((5, 7), (3440, 1440)):
        bgra = (bytes(range(256)) * ((w*h*4+255)//256))[:w*h*4]
        with patch.object(pe, "_native_call", wraps=pe._native_call) as calls:
            start = time.perf_counter()
            encoded = shot.to_png(w, h, bgra)
            decoded = shot.decode_png(encoded)
            assert decoded is not None and decoded[:2] == (w, h)
            shrunk = shot.shrink_png(w, h, bgra, step=3)
            elapsed = time.perf_counter() - start
            ops = [c.args[1] for c in calls.call_args_list]
        result = (hashlib.sha256(encoded).hexdigest(), hashlib.sha256(decoded[2]).hexdigest(),
                  shrunk[:2], hashlib.sha256(shrunk[2]).hexdigest())
        assert ops == ([] if reference is None else [11, 12, 13]), ops
        if reference is not None:
            assert result == reference[len(results)]
        results.append(result)
        print(f"Screenshot pipeline {w}x{h}: {elapsed*1000:.1f} ms; native ops={ops}")
    # Independently constructed RGBA frame with each PNG filter, nonopaque alpha.
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag+data))
    header = struct.pack(">IIBBBBB", 2, 5, 8, 6, 0, 0, 0)
    raw = b"".join(bytes([i]) + bytes((j*17+i*19)%256 for j in range(8)) for i in range(5))
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")
    with patch.object(pe, "_native_call", wraps=pe._native_call) as calls:
        rgba = shot.decode_png(png)
        assert rgba is not None and rgba[:2] == (2, 5)
        assert [c.args[1] for c in calls.call_args_list] == ([] if reference is None else [12])
    results.append(rgba)
    if reference is not None:
        assert results == reference
    assert shot.decode_png(png[:-1]) is None
    return results


def check_rag_pipeline(reference=None):
    """Verify real RAG scores, streaming top-k, ties and invalid-row fallback."""
    import json
    import math
    import random
    import sys
    import time
    from unittest.mock import patch
    from rag_engine import LocalRAG
    rng = random.Random(981)
    rag = object.__new__(LocalRAG)
    query = [rng.uniform(-1, 1) for _ in range(768)]
    vectors = [[rng.uniform(-1, 1) for _ in query] for _ in range(129)]
    vectors.extend([query[:], query[:], [-x for x in query], [0.0]*len(query)])
    rows = [{"id": i, "embedding": json.dumps(row)} for i, row in enumerate(vectors)]
    rows.extend([{"id": 200, "embedding": "bad-json"},
                 {"id": 201, "embedding": json.dumps([1]*len(query))},
                 {"id": 202, "embedding": json.dumps([float("nan")]*len(query))},
                 {"id": 203, "embedding": json.dumps([1e200]*len(query))},
                 {"id": 204, "embedding": "[]"}])
    start = time.perf_counter()
    with patch.object(pe, "_native_call", wraps=pe._native_call) as calls:
        ranking = rag._rank_vectors(iter(rows), query, 20)
        threshold = rag._cosine(query, vectors[17])
        limited = rag._rank_vectors(iter(rows), query, 20, threshold=threshold)
        native_ops = [call.args[1] for call in calls.call_args_list]
    elapsed = (time.perf_counter() - start)*1000
    result = (ranking, limited)
    if reference is None:
        assert not native_ops
    else:
        assert result == reference
        if sys.implementation.name == "cpython" and sys.version_info[:2] == (3, 12):
            assert native_ops and set(native_ops) == {14}, native_ops
            prepared = pe.native_rag_query(query)
            for offset in range(0, len(vectors), pe.RAG_VECTOR_BATCH):
                batch = vectors[offset:offset+pe.RAG_VECTOR_BATCH]
                scores = pe.native_rag_scores(prepared, batch)
                assert scores == [rag._cosine(query, row) for row in batch], offset
            assert pe.native_rag_scores(prepared, [[math.nan]*len(query)]) == [None]
            assert pe.native_rag_scores(prepared, [[1]*len(query)]) is None
    print(f"RAG ranking 138 rows x 768 dimensions, two queries: {elapsed:.1f} ms; native batches={len(native_ops)}")
    return result


def check_native_scheduler():
    import itertools
    from blackchpok_ide.autonomous import autonomous_decision
    for phase in range(3):
        for flags in itertools.product((0,1), repeat=5):
            wire = bytes((phase, *flags))
            assert pe.native_autonomous_decision(wire) == autonomous_decision(wire), wire
    for repairs in range(10):
        for pending in range(10):
            expected = bytes(kind for i in range(max(repairs,pending))
                             for kind, count in ((0,repairs),(1,pending)) if i < count)
            assert pe.native_migration_order(repairs,pending) == expected
    assert pe.native_migration_order(65536,1) is None
    print("Native scheduler: 96 state combinations and 100 migration orders matched")
    import random
    rng = random.Random(991)
    cases = [[], [{1}, {0}], [{2}, set(), set()], [{0}]]
    for n in (1, 2, 3, 8, 32, 128, 256):
        for _ in range(12):
            cases.append([{rng.randrange(n) for _ in range(rng.randrange(5))} for i in range(n)])
            cases.append([{rng.randrange(i) for _ in range(rng.randrange(5))} if i else set()
                          for i in range(n)])
    for rows in cases:
        for advisory in (False, True):
            expected = pe.python_dependency_order(rows, advisory=advisory)
            assert pe.native_dependency_order(rows, advisory=advisory) == expected, (rows, advisory)
    # Exercise the actual callers, not only the numeric ABI.
    from unittest.mock import patch
    from tempfile import TemporaryDirectory
    from pathlib import Path
    from blackchpok_ide.queue_engine import TaskQueue
    from tools.rust_migration_nightly import dependency_order
    with TemporaryDirectory() as tmp, patch.object(pe, "_native_call", wraps=pe._native_call) as calls:
        queue = TaskQueue(Path(tmp) / "queue.json")
        assert not queue.add_steps([{"text": "a", "depends_on": [2]}, {"text": "b", "depends_on": [1]}])
        assert len(queue.add_steps(["a", "b"])) == 2
        tasks = [("pkg/a.py", b"from .b import b", "from .b import b"),
                 ("pkg/b.py", b"def b(): pass", "def b(): pass")]
        assert [row[0] for row in dependency_order(tasks)] == ["pkg/b.py", "pkg/a.py"]
        assert [c.args[1] for c in calls.call_args_list] == [17,17,17]
    print(f"Dependency graph: {len(cases)*2} parity cases and real queue/migration dispatch matched")


def run_rust_adapter_checks(*, benchmark=False):
    """Run the same public API tests through the explicitly selected native ABI."""
    import contextlib
    import hashlib
    import io
    import json
    import platform
    import sys
    import tempfile
    from pathlib import Path

    assert pe.runtime_backend() == "python", "fresh process required"
    name = ("blackchpok_point_edit.dll" if sys.platform == "win32" else
            "libblackchpok_point_edit.dylib" if sys.platform == "darwin" else
            "libblackchpok_point_edit.so")
    artifact = (Path(__file__).resolve().parents[1] / "target" / "release" / name).resolve(strict=True)
    with artifact.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    print(f"Trusted local build candidate: {name}; SHA-256: {digest}")
    with tempfile.TemporaryDirectory() as directory:
        before, after = (Path(directory) / n for n in ("python.tsv", "rust.tsv"))
        write_rust_oracle(before)
        png_reference = check_png_migration(directory)
        image_reference = check_image_pipeline(directory)
        screenshot_reference = check_screenshot_pipeline()
        rag_reference = check_rag_pipeline()
        if benchmark:
            python_output = io.StringIO()
            with contextlib.redirect_stdout(python_output):
                benchmark_point_edit()
        # A bad digest must not change the active backend.
        with unittest.TestCase().assertRaisesRegex(ValueError, "digest mismatch"):
            pe.enable_rust_candidate(artifact, "!" * 64)
        assert pe.runtime_backend() == "python"
        pe.enable_local_rust_candidate(digest)
        assert pe.runtime_backend() == "rust"
        check_png_migration(directory, png_reference)
        check_image_pipeline(directory, image_reference)
        check_screenshot_pipeline(screenshot_reference)
        check_rag_pipeline(rag_reference)
        check_native_scheduler()
        print(f"PNG Paeth public decoder differential cases via Rust frame ABI: {len(png_reference)}")
        print("Point Edit public API backend: Rust (explicit test process)")
        suite = unittest.defaultTestLoader.loadTestsFromTestCase(PointEditTests)
        result = unittest.TextTestRunner(verbosity=2).run(suite)
        if not result.wasSuccessful() or result.skipped:
            raise SystemExit(1)
        write_rust_oracle(after)
        if before.read_bytes() != after.read_bytes():
            raise AssertionError("Native public API oracle differs")
        print(f"Public API differential cases: {len(before.read_bytes().splitlines())}")
        if benchmark:
            rust_output = io.StringIO()
            with contextlib.redirect_stdout(rust_output):
                benchmark_point_edit()
            old, new = json.loads(python_output.getvalue()), json.loads(rust_output.getvalue())
            comparisons = []
            for left, right in zip(old["results"], new["results"], strict=True):
                for key in ("case", "input_bytes", "input_sha256", "output_sha256"):
                    assert left[key] == right[key], key
                comparisons.append({"case": left["case"], "input_bytes": left["input_bytes"],
                                    "python_p50_ms": left["wall_p50_ns"] / 1e6,
                                    "rust_p50_ms": right["wall_p50_ns"] / 1e6,
                                    "speedup": left["wall_p50_ns"] / right["wall_p50_ns"],
                                    "python_p95_ms": left["wall_p95_ns"] / 1e6,
                                    "rust_p95_ms": right["wall_p95_ns"] / 1e6})
            print(json.dumps({"platform": platform.platform(), "artifact_sha256": digest,
                              "comparisons": comparisons, "python": old, "rust": new}, sort_keys=True))


class PyO3BindingTests(unittest.TestCase):
    def test_image_capabilities_and_legacy_fallback(self):
        from unittest.mock import patch, Mock
        from types import SimpleNamespace
        module = SimpleNamespace(chpok_png_pack_abi=lambda: 1,
                                 chpok_image_capacity_v1=lambda: pe.MAX_IMAGE)
        call = Mock(return_value=b"\0\0abc")
        with patch.object(pe, "_pyo3_module", module), patch.object(pe, "_rust_candidate", (module, call)):
            self.assertEqual(pe._native_image_limit(), pe.MAX_IMAGE)
            self.assertEqual(pe.native_png_pack(b"abc", 1, 1), b"\0abc")
            call.assert_called_once_with(10, b"abc", pe._native_number(1)*2, 128)
            self.assertIsNone(pe.native_png_pack(b"ab", 1, 1))
            self.assertEqual(pe.native_rgb_backend(), "python")
        legacy = SimpleNamespace()
        with patch.object(pe, "_pyo3_module", legacy), patch.object(pe, "_rust_candidate", (legacy, call)):
            self.assertEqual(pe._native_image_limit(), pe.MAX_FILE)
            self.assertIsNone(pe.native_png_pack(b"abc", 1, 1))

    def test_image_smoke_rejects_invalid_advertised_operation(self):
        from unittest.mock import patch
        from types import SimpleNamespace
        module = SimpleNamespace(chpok_png_pack_abi=lambda: 1)
        with patch.object(pe, "_pyo3_module", module):
            with self.assertRaisesRegex(RuntimeError, "smoke mismatch"):
                pe._smoke_native_images((module, lambda *a: b"\0wrong"))
            pe._smoke_native_images((module, lambda *a: b"\0\0\x01\x02\x03"))
            module.chpok_image_capacity_v1 = lambda: pe.MAX_IMAGE
            del module.chpok_png_pack_abi
            with self.assertRaisesRegex(RuntimeError, "Incomplete"):
                pe._smoke_native_images((module, lambda *a: b""))

    def test_pyo3_wire_adapter_preserves_error_and_size_contract(self):
        from unittest.mock import patch
        from types import SimpleNamespace
        module = SimpleNamespace()
        with patch.object(pe, "_pyo3_module", module):
            self.assertEqual(pe._native_call((module, lambda *args: b"\0ok"), 1, b"x", b"", 16), b"ok")
            with self.assertRaises(ValueError):
                pe._native_call((module, lambda *args: b"\x01bad"), 1, b"x", b"", 16)
            for raw in (b"", b"\x02", b"\0"*17):
                with self.assertRaises(RuntimeError):
                    pe._native_call((module, lambda *args: raw), 1, b"x", b"", 16)

    def test_exact_output_binding_uses_validated_size_and_preserves_older_bridge(self):
        from unittest.mock import patch, Mock
        from types import SimpleNamespace
        direct = Mock(return_value=b"yz")
        module = SimpleNamespace(apply_exact=direct)
        candidate = (module, Mock())
        with patch.object(pe, "_pyo3_module", module), patch.object(pe, "_rust_candidate", candidate):
            self.assertEqual(pe.apply_changes(b"x", [(0, 1, b"yz")]), b"yz")
            self.assertEqual(direct.call_args.args[2], 2)
            candidate[1].assert_not_called()
            with self.assertRaises(ValueError):
                pe.apply_changes(b"x", [(0, 2, b"yz")])
            direct.assert_called_once()
            for invalid in (b"z", bytearray(b"yz")):
                direct.return_value = invalid
                with self.assertRaises(RuntimeError):
                    pe.apply_changes(b"x", [(0, 1, b"yz")])
        legacy = SimpleNamespace()
        with patch.object(pe, "_pyo3_module", legacy), patch.object(pe, "_rust_candidate", (legacy, lambda *a: b"\0yz")):
            self.assertEqual(pe.apply_changes(b"x", [(0, 1, b"yz")]), b"yz")

    def test_direct_append_checks_prefix_type_and_keeps_legacy_route(self):
        from unittest.mock import patch, Mock
        from types import SimpleNamespace
        direct = Mock(return_value=b"x\r\ny\r\n")
        module = SimpleNamespace(append_direct=direct)
        candidate = (module, Mock())
        with patch.object(pe, "_pyo3_module", module), patch.object(pe, "_rust_candidate", candidate):
            self.assertEqual(pe.append_text(b"x\r\n", "y"), b"x\r\ny\r\n")
            direct.assert_called_once_with(b"x\r\n", b"y")
            candidate[1].assert_not_called()
            for invalid in (b"z", bytearray(b"x\r\ny\r\n")):
                direct.return_value = invalid
                with self.assertRaises(RuntimeError):
                    pe.append_text(b"x\r\n", "y")
            with self.assertRaises(ValueError):
                pe.append_text(b"x\0", "y")
        legacy = SimpleNamespace()
        with patch.object(pe, "_pyo3_module", legacy), patch.object(pe, "_rust_candidate", (legacy, lambda *a: b"\0x\ny\n")):
            self.assertEqual(pe.append_text(b"x", "y"), b"x\ny\n")

    def test_ascii_validation_keeps_utf8_and_bound_contract(self):
        for raw in (b"", b"ascii\r\n", "ї".encode(), pe.BOM):
            self.assertIs(pe.text_bytes(raw), raw)
        for raw in (b"\0", b"\xff", b"\xc0\x80", bytearray(b"x")):
            with self.assertRaises(ValueError):
                pe.text_bytes(raw)
        with self.assertRaises(ValueError):
            pe.text_bytes(b"xx", limit=1)

    def test_no_implicit_extension_loading(self):
        from unittest.mock import patch
        with patch.dict("os.environ", {}, clear=True):
            self.assertFalse(pe.enable_configured_pyo3())


def run_pyo3_adapter_checks(*, benchmark_path=None):
    """Use the real candidate extension in a fresh test process."""
    import tempfile
    from pathlib import Path
    assert pe.runtime_backend() == "python", "fresh process required"
    with tempfile.TemporaryDirectory() as directory:
        before, after = (Path(directory) / name for name in ("python.tsv", "pyo3.tsv"))
        write_rust_oracle(before)
        png_reference = check_png_migration(directory)
        image_reference = check_image_pipeline(directory)
        screenshot_reference = check_screenshot_pipeline()
        rag_reference = check_rag_pipeline()
        if benchmark_path is not None:
            from blackchpok_ide.bench import point_edit_benchmark
            baseline = point_edit_benchmark(samples=7, trace_allocations=False)
        assert pe.enable_configured_pyo3(), "explicit extension pin required"
        assert pe.native_binding() == "pyo3"
        assert callable(pe._pyo3_module.apply_exact), "current wheel must expose direct output"
        assert callable(pe._pyo3_module.append_direct), "current wheel must expose direct append"
        assert pe._native_image_limit() == pe.MAX_IMAGE, "current wheel must expose image capacity"
        assert pe.native_png_frame_backend() == pe.native_png_backend() == pe.native_rgb_backend() == "rust"
        check_png_migration(directory, png_reference)
        check_image_pipeline(directory, image_reference)
        check_screenshot_pipeline(screenshot_reference)
        check_rag_pipeline(rag_reference)
        check_native_scheduler()
        # Reject excessive image bounds without allocating the requested buffer.
        with unittest.TestCase().assertRaises(ValueError):
            pe._pyo3_module.dispatch(10, b"abc", b"", pe.MAX_IMAGE + 2)
        with unittest.TestCase().assertRaises(ValueError):
            pe._pyo3_module.dispatch(1, b"abc", b"", pe.MAX_IMAGE)
        result = unittest.TextTestRunner(verbosity=2).run(
            unittest.defaultTestLoader.loadTestsFromTestCase(PointEditTests))
        if not result.wasSuccessful() or result.skipped:
            raise SystemExit(1)
        write_rust_oracle(after)
        if before.read_bytes() != after.read_bytes():
            raise AssertionError("PyO3 public API oracle differs")
        count = len(before.read_bytes().splitlines())
        print("PyO3 Point Edit differential cases:", count)
        if benchmark_path is not None:
            import json
            import os
            from blackchpok_ide.bench import point_edit_benchmark
            native = point_edit_benchmark(samples=7, trace_allocations=False)
            comparisons = compare_pyo3_benchmarks(baseline, native)
            report = {"schema": 1, "binding": pe.native_binding(), "oracle_cases": count,
                      "extension_sha256": os.environ["BLACKCHPOK_PYO3_SHA256"],
                      "comparisons": comparisons, "python": baseline, "pyo3": native,
                      "scope": "synthetic public API; shared CI timing; no release acceptance or speed threshold"}
            with Path(benchmark_path).open("x", encoding="utf8") as stream:
                json.dump(report, stream, indent=2)
                stream.write("\n")
            print(json.dumps({"binding": report["binding"], "comparisons": comparisons}, sort_keys=True))
        # Verify the actual hybrid public entry points with the same native
        # module and independent reference. Production selection is immutable.
        from unittest.mock import patch
        with patch.object(pe, "_hybrid_pyo3", True):
            assert pe.native_policy() == "hybrid"
            assert pe.operation_backend("line_change") == "pyo3"
            assert pe.operation_backend("append_text") == "python"
            assert pe.operation_backend("exact_changes") == "python"
            assert pe.operation_backend("apply_changes") == "python"
            write_rust_oracle(after)
            if before.read_bytes() != after.read_bytes():
                raise AssertionError("Hybrid public API oracle differs")
            print("Hybrid Point Edit differential cases:", count)
            check_image_pipeline(directory, image_reference)
            check_screenshot_pipeline(screenshot_reference)
            check_rag_pipeline(rag_reference)
            check_native_scheduler()


def compare_pyo3_benchmarks(baseline, native):
    """Require matching inputs and outputs before reporting any speedup."""
    rows = []
    for left, right in zip(baseline["results"], native["results"], strict=True):
        for key in ("case", "input_bytes", "input_sha256", "output_sha256", "samples"):
            if left[key] != right[key]:
                raise AssertionError("Benchmark mismatch: " + key)
        p, r = left["wall_p50_ns"], right["wall_p50_ns"]
        if p <= 0 or r <= 0:
            raise ValueError("Insufficient timer resolution")
        rows.append({"case": left["case"], "input_bytes": left["input_bytes"],
                     "python_p50_ms": p / 1e6, "pyo3_p50_ms": r / 1e6,
                     "python_p95_ms": left["wall_p95_ns"] / 1e6,
                     "pyo3_p95_ms": right["wall_p95_ns"] / 1e6,
                     "speedup": p / r})
    if len(rows) != 8:
        raise AssertionError("Unexpected benchmark coverage")
    return rows


class PyO3BenchmarkTests(unittest.TestCase):
    def test_comparison_rejects_mismatched_output_or_partial_cases(self):
        row = {"case": "fixture", "input_bytes": 10, "input_sha256": "a"*64,
               "output_sha256": "b"*64, "samples": 7, "wall_p50_ns": 200,
               "wall_p95_ns": 300}
        baseline = {"results": [dict(row) for _ in range(8)]}
        native = {"results": [dict(row, wall_p50_ns=100) for _ in range(8)]}
        self.assertEqual(compare_pyo3_benchmarks(baseline, native)[0]["speedup"], 2)
        native["results"][0]["output_sha256"] = "c"*64
        with self.assertRaises(AssertionError):
            compare_pyo3_benchmarks(baseline, native)
        with self.assertRaises(ValueError):
            compare_pyo3_benchmarks(baseline, {"results": []})


# This candidate passed the Windows job and image differential tests in Actions run 50352407635.
# The archive digest was read from the corresponding GitHub Actions artifact.
WINDOWS_PYO3_CANDIDATE = {
    "revision": "b0ec7146ab8210ec7fd965632253012e859aae40",
    "artifact": 17251596538,
    "archive_sha256": "c9770f83f6c2d04823dcc03ec1a4a0c2b789a42021f5af61b29fd72da96ac624",
}


def extract_pinned_windows_candidate(archive, expected_sha256, directory):
    """Read only the pinned wheel and extension, never execute archive paths."""
    import hashlib
    import io
    import json
    import re
    import zipfile
    from pathlib import Path

    if len(archive) > 8 * 1024 * 1024 or hashlib.sha256(archive).hexdigest() != expected_sha256:
        raise ValueError("Candidate artifact SHA-256 mismatch")
    directory = Path(directory)
    def read_member(z, name, limit):
        matches = [info for info in z.infolist() if info.filename == name]
        if len(matches) != 1 or matches[0].is_dir() or matches[0].file_size > limit:
            raise ValueError("Invalid candidate archive member")
        return z.read(matches[0])

    with zipfile.ZipFile(io.BytesIO(archive)) as outer:
        if len(outer.infolist()) > 20:
            raise ValueError("Unexpected candidate archive inventory")
        manifest_names = [n for n in outer.namelist() if n == "bridge-wheel-sha256.json"]
        if len(manifest_names) != 1:
            raise ValueError("Missing candidate wheel manifest")
        manifest = json.loads(read_member(outer, manifest_names[0], 4096))
        name = manifest["filename"]
        if not isinstance(name, str) or not re.fullmatch(r"blackchpok_native-[A-Za-z0-9_.+-]+-cp312-abi3-win_amd64\.whl", name):
            raise ValueError("Expected Windows x64 Python 3.12 ABI3 wheel")
        matches = [n for n in outer.namelist() if n in (name, "bridge-wheels/" + name)]
        if len(matches) != 1:
            raise ValueError("Missing or duplicate candidate wheel")
        wheel = read_member(outer, matches[0], 4 * 1024 * 1024)
        if hashlib.sha256(wheel).hexdigest() != manifest["sha256"]:
            raise ValueError("Wheel SHA-256 mismatch")
        evidence = json.loads(read_member(outer, "bridge-benchmark.json", 128 * 1024))
    with zipfile.ZipFile(io.BytesIO(wheel)) as inner:
        names = [n for n in inner.namelist() if n in ("_blackchpok_native.pyd",
                  "_blackchpok_native/_blackchpok_native.pyd")]
        if len(names) != 1:
            raise ValueError("Missing or duplicate native Windows extension")
        extension = read_member(inner, names[0], 8 * 1024 * 1024)
    pin = hashlib.sha256(extension).hexdigest()
    if evidence.get("binding") != "pyo3" or evidence.get("oracle_cases") != 7489 or evidence.get("extension_sha256") != pin:
        raise ValueError("Extension does not match successful CI benchmark")
    target = directory / "_blackchpok_native.pyd"
    with target.open("xb") as stream:
        stream.write(extension)
    return target, pin


def verify_candidate_native_source(root):
    import subprocess
    # The wheel must correspond to exact native code and build inputs.
    # Python adapter revisions are separately tested by the full oracle.
    subprocess.run(["git", "diff", "--quiet", WINDOWS_PYO3_CANDIDATE["revision"], "--",
        "rust", "Cargo.toml", "Cargo.lock", ":(exclude)rust/python_bridge/README.md"],
        cwd=root, check=True)


def launch_windows_pyo3_session(*, overnight=False):
    """Explicit developer launch, no installed wheel or permanent environment.

    Return 3 only for preflight failure, allowing the batch to select its
    existing ctypes path. Never launch a second IDE after a session failure.
    """
    import os
    import platform
    import subprocess
    import sys
    import tempfile
    from pathlib import Path
    root = Path(__file__).resolve().parents[1]
    candidate = WINDOWS_PYO3_CANDIDATE
    with tempfile.TemporaryDirectory(prefix="BlackChpok-PyO3-session-", ignore_cleanup_errors=True) as temp:
        try:
            if sys.platform != "win32" or platform.machine().lower() not in ("amd64", "x86_64") or sys.version_info < (3, 12):
                raise RuntimeError("Requires Windows x64 and Python 3.12+")
            verify_candidate_native_source(root)
            archive = subprocess.check_output(["gh", "api",
                "repos/mortalmad92/BLACK-CH-POK-IDE/actions/artifacts/"
                + str(candidate["artifact"]) + "/zip"], cwd=root, timeout=120)
            extension, pin = extract_pinned_windows_candidate(archive, candidate["archive_sha256"], temp)
            print("[Migration] Verified PyO3 candidate SHA-256:", pin, flush=True)
            env = dict(os.environ, BLACKCHPOK_PYO3_POINT_EDIT=str(extension.resolve()),
                       BLACKCHPOK_PYO3_SHA256=pin, BLACKCHPOK_PYO3_POLICY="native", PYTHONUTF8="1")
            test_env = dict(env, BLACKCHPOK_NO_SAVE="1")
            subprocess.run([sys.executable, "-c",
                "import runpy; runpy.run_path('tests/test_point_edit.py')['run_pyo3_adapter_checks']()"],
                cwd=root, env=test_env, check=True, timeout=120)
        except (OSError, RuntimeError, ValueError, subprocess.SubprocessError, KeyError):
            print("[Migration] PyO3 preflight failed; existing ctypes launch remains available.", flush=True)
            return 3
        env["BLACKCHPOK_PYO3_POLICY"] = "hybrid"
        command = [sys.executable, "-X", "utf8", str(root / "main.py")]
        if overnight:
            command.append("--overnight-migration")
        print("[Migration] Launching verified PyO3 hybrid session.", flush=True)
        return 0 if subprocess.run(command, cwd=root, env=env).returncode == 0 else 1


def run_windows_pyo3_candidate():
    """Download a pinned CI artifact, run in a child, leave IDE unchanged."""
    import os
    import platform
    import subprocess
    import sys
    import tempfile
    from pathlib import Path

    if sys.platform != "win32" or platform.machine().lower() not in ("amd64", "x86_64") or sys.version_info < (3, 12):
        raise RuntimeError("Requires Windows x64 and Python 3.12 or newer")
    root = Path(__file__).resolve().parents[1]
    candidate = WINDOWS_PYO3_CANDIDATE
    verify_candidate_native_source(root)
    report_dir = Path(tempfile.mkdtemp(prefix="BlackChpok-PyO3-report-"))
    report = report_dir / "benchmark.json"
    with tempfile.TemporaryDirectory(prefix="BlackChpok-PyO3-wheel-") as temp:
        print("Downloading verified Windows candidate:", candidate["artifact"], flush=True)
        archive = subprocess.check_output(["gh", "api",
            "repos/mortalmad92/BLACK-CH-POK-IDE/actions/artifacts/"
            + str(candidate["artifact"]) + "/zip"], cwd=root, timeout=120)
        extension, pin = extract_pinned_windows_candidate(archive, candidate["archive_sha256"], temp)
        print("Verified native SHA-256:", pin, flush=True)
        env = dict(os.environ, BLACKCHPOK_PYO3_POINT_EDIT=str(extension.resolve()),
                   BLACKCHPOK_PYO3_SHA256=pin, BLACKCHPOK_PYO3_POLICY="native",
                   BLACKCHPOK_NO_SAVE="1", PYTHONUTF8="1")
        subprocess.run([sys.executable, "-c",
            "import runpy,sys; runpy.run_path('tests/test_point_edit.py')['run_pyo3_adapter_checks'](benchmark_path=sys.argv[1])",
            str(report)], cwd=root, env=env, check=True)
    print("LOCAL PYO3 TEST PASSED. Benchmark:", report, flush=True)
    return report


class WindowsCandidateArtifactTests(unittest.TestCase):
    def test_only_verified_native_bytes_are_written(self):
        import hashlib
        import io
        import json
        import tempfile
        import zipfile
        from pathlib import Path

        def zipped(files):
            stream = io.BytesIO()
            with zipfile.ZipFile(stream, "w") as z:
                for name, data in files.items():
                    z.writestr(name, data)
            return stream.getvalue()

        native = b"inert test fixture"
        pin = hashlib.sha256(native).hexdigest()
        wheel = zipped({"_blackchpok_native/_blackchpok_native.pyd": native})
        name = "blackchpok_native-0.1.0-cp312-abi3-win_amd64.whl"
        manifest = json.dumps({"filename": name, "sha256": hashlib.sha256(wheel).hexdigest()})
        benchmark = json.dumps({"binding": "pyo3", "oracle_cases": 7489, "extension_sha256": pin})
        archive = zipped({"bridge-wheels/" + name: wheel, "bridge-wheel-sha256.json": manifest,
                          "bridge-benchmark.json": benchmark, "../../untrusted": b"ignored"})
        with tempfile.TemporaryDirectory() as temp:
            with self.assertRaises(ValueError):
                extract_pinned_windows_candidate(archive, "0"*64, temp)
            self.assertEqual(list(Path(temp).iterdir()), [])
            path, actual = extract_pinned_windows_candidate(archive, hashlib.sha256(archive).hexdigest(), temp)
            self.assertEqual(path.read_bytes(), native)
            self.assertEqual(actual, pin)
            self.assertEqual(list(Path(temp).iterdir()), [path])


if __name__ == "__main__":
    unittest.main()
