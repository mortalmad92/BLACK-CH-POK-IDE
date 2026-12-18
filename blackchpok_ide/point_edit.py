"""Revision-bound, byte-preserving point edits shared by coding routes.

No filesystem access or model inference. Unchanged bytes are copied verbatim.
Offsets are computed by the host, never guessed by the language model.
"""
from __future__ import annotations

from hashlib import sha256
import re

MAX_FILE = 8 * 1024 * 1024
MAX_IMAGE = 32 * 1024 * 1024
local_formulas = None
local_retention = None
MAX_REPLACEMENT = 256 * 1024
MAX_FRAGMENT = 32 * 1024
BOM = b"\xef\xbb\xbf"
_EOL = re.compile(rb"\r\n|\r|\n")


def digest(data: bytes) -> str:
    return sha256(data).hexdigest()


def text_bytes(data: bytes, *, limit=MAX_FILE) -> bytes:
    if type(data) is not bytes or len(data) > limit or b"\0" in data:
        raise ValueError("Invalid bounded text bytes")
    # ASCII is already valid UTF-8. Avoid allocating a full Unicode copy
    # for the common source-file case; non-ASCII still uses strict decoding.
    if not data.isascii():
        data.decode("utf-8", errors="strict")
    return data


def _lines(base: bytes):
    text_bytes(base)
    start = len(BOM) if base.startswith(BOM) else 0
    for match in _EOL.finditer(base, start):
        yield start, match.start(), match.end()
        start = match.end()
    if start < len(base):
        yield start, len(base), len(base)


def _range(base, start, end):
    if (type(start) is not int or type(end) is not int
            or not 1 <= start <= end):
        raise ValueError("Invalid line range")
    left = None
    for number, (a, b, c) in enumerate(_lines(base), 1):
        if number == start:
            left = a
        if number == end:
            return left, b, c
    raise ValueError("Line range outside current revision")


def line_span(base: bytes, start: int, end: int):
    """Absolute byte range, including the selected lines' own terminators."""
    left, _, right = _range(base, start, end)
    return left, right


def _replacement(value: str) -> bytes:
    if type(value) is not str:
        raise ValueError("Expected replacement text")
    return text_bytes(value.encode("utf-8"), limit=MAX_REPLACEMENT)


def _line_style(base: bytes, left: int, right: int) -> bytes:
    """Use the affected line's terminator, or the last preceding terminator."""
    match = _EOL.search(base, left, right) or _EOL.search(base, right)
    if match:
        return match.group()
    pos = max(base.rfind(b"\r", 0, left), base.rfind(b"\n", 0, left))
    if pos < 0:
        return b"\n"
    if base[pos:pos+1] == b"\n" and pos > 0 and base[pos-1:pos] == b"\r":
        return b"\r\n"
    return base[pos:pos+1]


def line_change(base: bytes, start: int, end: int, new_string: str):
    """Compute one edit, preserving BOM and untouched mixed line endings."""
    left, last_body, right = _range(base, start, end)
    raw = _replacement(new_string)
    old_tail = base[last_body:right]
    style = _line_style(base, left, right)
    if raw:
        lines = _EOL.split(raw)
        if _EOL.search(raw) and lines[-1] == b"":
            lines.pop()
        raw = style.join(lines) + old_tail
    # Newline conversion and preservation of the old tail may expand a
    # valid input beyond the actual patch limit. Reject before publication.
    text_bytes(raw, limit=MAX_REPLACEMENT)
    if len(base) - (right - left) + len(raw) > MAX_FILE:
        raise ValueError("Edited file exceeds size limit")
    return left, right, raw


def exact_changes(base: bytes, old_string: str, new_string: str, *, replace_all=False):
    """Exact text matching, allowing only equivalent newline encodings."""
    text_bytes(base)
    old = _replacement(old_string)
    new = _replacement(new_string)
    if not old or type(replace_all) is not bool:
        raise ValueError("A nonempty exact preimage is required")
    pattern = rb"(?:\r\n|\r(?!\n)|(?<!\r)\n)".join(re.escape(part) for part in _EOL.split(old))
    offset = len(BOM) if base.startswith(BOM) else 0
    matches = []
    for match in re.compile(pattern).finditer(base, offset):
        matches.append(match)
        if len(matches) > 256 or (len(matches) > 1 and not replace_all):
            raise ValueError("Ambiguous or excessive matches; narrow the fragment")
    if not matches:
        raise ValueError("Exact preimage not found; read the current fragment")
    changes = []
    projected_size = len(base)
    for match in matches:
        replacement = new
        if _EOL.search(new):
            style = _line_style(base, match.start(), match.end())
            replacement = _EOL.sub(lambda _: style, new)
        text_bytes(replacement, limit=MAX_REPLACEMENT)
        projected_size += len(replacement) - (match.end() - match.start())
        if projected_size > MAX_FILE:
            raise ValueError("Edited file exceeds size limit")
        changes.append((match.start(), match.end(), replacement))
    return tuple(changes)


def append_text(base: bytes, value: str) -> bytes:
    """Append without changing any original byte, including mixed line endings."""
    text_bytes(base)
    raw = _replacement(value)
    if not raw.strip():
        raise ValueError("Empty append")
    # Only the final existing terminator determines append style. Avoid
    # allocating a match object for every line of a large file.
    style = _line_style(base, len(base), len(base))
    raw = _EOL.sub(lambda _: style, raw)
    # Bound the normalized payload; implicit separators are included in the
    # final file limit, not the caller's payload limit.
    text_bytes(raw, limit=MAX_REPLACEMENT)
    separator = style if base not in (b"", BOM) and not base.endswith((b"\r", b"\n")) else b""
    tail = b"" if raw.endswith(style) else style
    if len(base) + len(separator) + len(raw) + len(tail) > MAX_FILE:
        raise ValueError("Edited file exceeds size limit")
    return text_bytes(b"".join((base, separator, raw, tail)))


def apply_changes(base: bytes, changes) -> bytes:
    text_bytes(base)
    if not changes or len(changes) > 256:
        raise ValueError("Invalid edit count")
    cursor = 0
    projected_size = len(base)
    verified = []
    for start, end, replacement in changes:
        if (type(start) is not int or type(end) is not int
                or not cursor <= start < end <= len(base)):
            raise ValueError("Invalid or overlapping edit")
        if base.startswith(BOM) and start < len(BOM):
            raise ValueError("Cannot change the file BOM")
        for offset in (start, end):
            if offset < len(base) and base[offset] & 0xc0 == 0x80:
                raise ValueError("Edit splits UTF-8 character")
            if 0 < offset < len(base) and base[offset-1:offset+1] == b"\r\n":
                raise ValueError("Edit splits CRLF terminator")
        text_bytes(replacement, limit=MAX_REPLACEMENT)
        projected_size += len(replacement) - (end - start)
        verified.append((start, end, replacement))
        cursor = end
    # Check the final bound before allocating any unchanged byte slices.
    if projected_size > MAX_FILE:
        raise ValueError("Edited file exceeds size limit")
    cursor = 0
    chunks = []
    for start, end, replacement in verified:
        chunks.extend((base[cursor:start], replacement))
        cursor = end
    chunks.append(base[cursor:])
    return text_bytes(b"".join(chunks))


# Explicit development-only candidate. The default production implementation
# remains Python. Do not infer trust from a DLL's existence or a local hash.
# The caller must already trust the exact locally built artifact.
_python_line_span = line_span
_python_line_change = line_change
_python_exact_changes = exact_changes
_python_append_text = append_text
_python_apply_changes = apply_changes
_rust_candidate = None
_pyo3_module = None
_hybrid_pyo3 = False
_local_development_digest = None


def local_development_digest():
    """Only explicit trusted checkout activation may propagate to a worker."""
    return _local_development_digest if _rust_candidate is not None else None


def runtime_backend():
    return "rust" if _rust_candidate is not None else "python"


def enable_rust_candidate(path, expected_sha256):
    """Select a trusted local development artifact before starting any tasks.

    No auto-discovery or loading from user data/PATH. The digest checks file
    identity, not publisher trust. This is not a production artifact installer.
    Do not call concurrently with edits; selection is process-lifetime.
    """
    import ctypes
    import hashlib
    from pathlib import Path

    global _rust_candidate
    if _rust_candidate is not None:
        raise RuntimeError("Point Edit backend already selected")
    path = Path(path)
    if not path.is_absolute() or path.is_symlink():
        raise ValueError("Expected absolute trusted native artifact")
    path = path.resolve(strict=True)
    if not path.is_file() or not isinstance(expected_sha256, str):
        raise ValueError("Invalid native artifact")
    with path.open("rb") as source:
        actual = hashlib.file_digest(source, "sha256").hexdigest()
    if actual != expected_sha256:
        raise ValueError("Point Edit artifact digest mismatch")
    library = ctypes.CDLL(str(path))
    version = library.chpok_point_edit_abi
    version.argtypes = []
    version.restype = ctypes.c_uint32
    if version() != 1:
        raise RuntimeError("Incompatible Point Edit ABI")
    call = library.chpok_point_edit_v1
    call.argtypes = [ctypes.c_uint32, ctypes.c_char_p, ctypes.c_size_t,
                     ctypes.c_char_p, ctypes.c_size_t, ctypes.c_void_p, ctypes.c_size_t]
    call.restype = ctypes.c_ssize_t
    # Retain the library for the process lifetime. Validate a real call before
    # reporting selected Rust; failure leaves the original backend selected.
    candidate = (library, call)
    _smoke_native_candidate(candidate)
    _smoke_native_images(candidate)
    _smoke_native_rag(candidate)
    _smoke_native_autonomy(candidate)
    _smoke_native_graph(candidate)
    global local_formulas, local_retention
    retention = getattr(library, "chpok_retention_v1", None)
    if retention is not None:
        retention.argtypes = [ctypes.c_uint32, ctypes.c_uint32, ctypes.c_int32, ctypes.c_uint32]
        retention.restype = ctypes.c_uint32
        if (retention(1, 2, -1, 15), retention(0, 2, 0, 8),
                retention(0, 0, 6, 8), retention(0, 0, 0, 16)) != (1, 2, 3, 0):
            raise RuntimeError("Context policy ABI mismatch")
    clamp = getattr(library, "chpok_clamp_v1", None)
    snap = getattr(library, "chpok_snap_up_v1", None)
    if clamp is not None or snap is not None:
        if clamp is None or snap is None:
            raise RuntimeError("Incomplete formula ABI")
        clamp.argtypes = [ctypes.c_int64] * 3
        snap.argtypes = [ctypes.c_int64] * 2
        clamp.restype = snap.restype = ctypes.c_int64
        if (clamp(9, 4, 2), clamp(-3, 1, 5), snap(0, 2048), snap(2049, 2048),
                snap(2**63-1, 2048)) != (4, 1, 2048, 4096, 0):
            raise RuntimeError("Local formula ABI mismatch")
        local_formulas = (clamp, snap)
    local_retention = retention
    _rust_candidate = candidate


def _smoke_native_candidate(candidate):
    one = b"\x01\0\0\0"
    base = b"x\r\n"
    edit = b"\0\0\0\0\x03\0\0\0\x03\0\0\0y\r\n"
    probes = (
        (1, base, one * 2, b"\0\0\0\0\x03\0\0\0"),
        (2, base, one * 2 + _native_blob(b"y"), edit),
        (3, base, b"\0" + _native_blob(b"x") + _native_blob(b"y"),
         one + b"\0\0\0\0\x01\0\0\0\x01\0\0\0y"),
        (4, base, _native_blob(b"y"), b"x\r\ny\r\n"),
        (5, base, one + edit, b"y\r\n"),
    )
    for op, source, request, expected in probes:
        if _native_call(candidate, op, source, request, 128) != expected:
            raise RuntimeError(f"Point Edit ABI smoke mismatch (operation {op})")
    # An invalid offset must be rejected rather than silently accepted.
    try:
        _native_call(candidate, 5, base, one + _native_number(2)
                     + _native_number(3) + _native_blob(b""), 128)
    except ValueError:
        pass
    else:
        raise RuntimeError("Point Edit ABI invalid-boundary smoke mismatch")


def enable_pyo3_candidate(path, expected_sha256):
    """Explicit trusted local extension only; reuse the existing wire checks."""
    import hashlib
    import importlib.machinery
    import importlib.util
    import sys
    from pathlib import Path

    global _pyo3_module, _rust_candidate
    if _rust_candidate is not None or getattr(sys, "frozen", False):
        raise RuntimeError("Native developer backend unavailable or already selected")
    path = Path(path)
    if (not path.is_absolute() or path.resolve(strict=True) != path or not path.is_file()
            or path.name not in {"_blackchpok_native" + suffix for suffix in importlib.machinery.EXTENSION_SUFFIXES}
            or not isinstance(expected_sha256, str) or not re.fullmatch(r"[a-f0-9]{64}", expected_sha256)):
        raise ValueError("Expected absolute trusted PyO3 extension and SHA-256")
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != expected_sha256:
            raise ValueError("Point Edit artifact digest mismatch")
    name = "_blackchpok_native"
    if name in sys.modules:
        raise RuntimeError("Unexpected preloaded PyO3 module")
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or not isinstance(spec.loader, importlib.machinery.ExtensionFileLoader):
        raise RuntimeError("Expected native extension loader")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    if module.abi_version() != 1 or not callable(module.dispatch):
        raise RuntimeError("Incompatible PyO3 Point Edit ABI")
    _pyo3_module = module
    candidate = (module, module.dispatch)
    try:
        _smoke_native_candidate(candidate)
        _smoke_native_images(candidate)
        _smoke_native_rag(candidate)
        _smoke_native_autonomy(candidate)
        _smoke_native_graph(candidate)
        direct = getattr(module, "apply_exact", None)
        if direct is not None:
            request = _native_number(1) + _native_number(0) + _native_number(1) + _native_blob(b"yz")
            if not callable(direct) or direct(b"x", request, 2) != b"yz":
                raise RuntimeError("PyO3 exact output smoke mismatch")
            for size in (1, 3):
                try:
                    direct(b"x", request, size)
                except ValueError:
                    pass
                else:
                    raise RuntimeError("PyO3 exact output accepted wrong size")
        append = getattr(module, "append_direct", None)
        if append is not None:
            if not callable(append) or append(b"x\r\n", b"y") != b"x\r\ny\r\n":
                raise RuntimeError("PyO3 direct append smoke mismatch")
            try:
                append(b"x", b" \t")
            except ValueError:
                pass
            else:
                raise RuntimeError("PyO3 direct append accepted empty text")
    except BaseException:
        _pyo3_module = None
        raise
    _rust_candidate = candidate


def enable_configured_pyo3():
    """Developer opt-in in IDE and inherited migration worker environments."""
    import os
    path = os.environ.get("BLACKCHPOK_PYO3_POINT_EDIT", "")
    pin = os.environ.get("BLACKCHPOK_PYO3_SHA256", "")
    if not path and not pin:
        return False
    policy = os.environ.get("BLACKCHPOK_PYO3_POLICY", "native")
    if policy not in ("native", "hybrid"):
        raise ValueError("Invalid PyO3 execution policy")
    enable_pyo3_candidate(path, pin.lower())
    global _hybrid_pyo3
    _hybrid_pyo3 = policy == "hybrid"
    return True


def native_binding():
    return "pyo3" if _pyo3_module is not None and _rust_candidate is not None else (
        "ctypes" if _rust_candidate is not None else "python")


def operation_backend(operation):
    """Explicit conservative hybrid profile, based on measured workloads."""
    binding = native_binding()
    if binding == "pyo3" and _hybrid_pyo3 and operation in (
            "append_text", "exact_changes", "apply_changes"):
        return "python"
    return binding


def native_policy():
    return "hybrid" if native_binding() == "pyo3" and _hybrid_pyo3 else native_binding()


def enable_local_rust_candidate(expected_sha256):
    """Explicit source-development launch; never used by normal/frozen startup.

    Accept only the fixed release build of this checkout and an explicit
    SHA-256 supplied by its trusted developer. A hash is not authentication.
    No Cargo invocation, download or DLL discovery happens in the IDE.
    """
    import sys
    from pathlib import Path

    if getattr(sys, "frozen", False):
        raise RuntimeError("Local Rust development is unavailable in a packaged IDE")
    if not isinstance(expected_sha256, str) or not re.fullmatch(r"[0-9a-fA-F]{64}", expected_sha256):
        raise ValueError("Expected explicit SHA-256 of the trusted local build")
    name = ("blackchpok_point_edit.dll" if sys.platform == "win32" else
            "libblackchpok_point_edit.dylib" if sys.platform == "darwin" else
            "libblackchpok_point_edit.so")
    root = Path(__file__).resolve().parents[1]
    build = root / "target" / "release"
    if build.resolve() != build:
        raise ValueError("Native development build directory must not redirect outside its checkout")
    enable_rust_candidate(build / name, expected_sha256.lower())
    global _local_development_digest
    _local_development_digest = expected_sha256.lower()


def _native_call(candidate, op, base, payload, capacity):
    if _pyo3_module is not None and candidate[0] is _pyo3_module:
        raw = candidate[1](op, base, payload, capacity)
        if type(raw) is not bytes or not 1 <= len(raw) <= capacity:
            raise RuntimeError("Point Edit native ABI failure")
        if raw[:1] == b"\x01":
            raise ValueError(raw[1:].decode("utf8", "strict"))
        if raw[:1] != b"\0":
            raise RuntimeError("Point Edit native response tag mismatch")
        return raw[1:]
    import ctypes
    output = ctypes.create_string_buffer(capacity)
    size = candidate[1](op, base, len(base), payload, len(payload), output, capacity)
    if not 1 <= size <= capacity:
        raise RuntimeError("Point Edit native ABI failure")
    tag = output[0]
    if tag not in (b"\0", b"\x01"):
        raise RuntimeError("Point Edit native response tag mismatch")
    response = ctypes.string_at(ctypes.addressof(output) + 1, size - 1)
    if tag == b"\x01":
        raise ValueError(response.decode("utf-8", "strict"))
    return response


def _native_number(value):
    return value.to_bytes(4, "little")


def _native_blob(raw):
    return _native_number(len(raw)) + raw


def _native_range(start, end):
    if type(start) is not int or type(end) is not int or not 1 <= start <= end:
        raise ValueError("Invalid line range")
    if end > MAX_FILE:
        raise ValueError("Line range outside current revision")
    return _native_number(start) + _native_number(end)


def _native_read_change(raw, offset=0):
    import struct
    if len(raw) - offset < 12:
        raise RuntimeError("Truncated native edit")
    start, end, size = struct.unpack_from("<III", raw, offset)
    offset += 12
    if size > MAX_REPLACEMENT or size > len(raw) - offset:
        raise RuntimeError("Invalid native edit length")
    return (start, end, raw[offset:offset + size]), offset + size


def line_span(base, start, end):
    candidate = _rust_candidate
    if candidate is None:
        return _python_line_span(base, start, end)
    import struct
    request = _native_range(start, end)
    text_bytes(base)
    response = _native_call(candidate, 1, base, request, 128)
    if len(response) != 8:
        raise RuntimeError("Invalid native span")
    left, right = struct.unpack("<II", response)
    if not 0 <= left < right <= len(base):
        raise RuntimeError("Invalid native span bounds")
    return left, right


def line_change(base, start, end, new_string):
    candidate = _rust_candidate
    if candidate is None:
        return _python_line_change(base, start, end, new_string)
    request = _native_range(start, end)
    text_bytes(base)
    raw = _replacement(new_string)
    request += _native_blob(raw)
    capacity = max(128, min(MAX_REPLACEMENT, 2 * len(raw) + 2) + 13)
    response = _native_call(candidate, 2, base, request, capacity)
    edit, offset = _native_read_change(response)
    if offset != len(response) or not 0 <= edit[0] < edit[1] <= len(base):
        raise RuntimeError("Invalid native line edit")
    return edit


def exact_changes(base, old_string, new_string, *, replace_all=False):
    candidate = _rust_candidate
    if candidate is None or operation_backend("exact_changes") == "python":
        return _python_exact_changes(base, old_string, new_string, replace_all=replace_all)
    text_bytes(base)
    old, new = _replacement(old_string), _replacement(new_string)
    if not old or type(replace_all) is not bool:
        raise ValueError("A nonempty exact preimage is required")
    request = bytes([replace_all]) + _native_blob(old) + _native_blob(new)
    # Replacements can expand to at most twice their UTF-8 byte length.
    # Successful output has at most MAX_FILE replacement bytes in total.
    count_bound = 256 if replace_all else 1
    capacity = max(128, min(MAX_FILE, count_bound * min(MAX_REPLACEMENT, 2 * len(new)))
                   + count_bound * 12 + 5)
    response = _native_call(candidate, 3, base, request, capacity)
    if len(response) < 4:
        raise RuntimeError("Truncated native edit list")
    count = int.from_bytes(response[:4], "little")
    if not 1 <= count <= 256 or (count > 1 and not replace_all):
        raise RuntimeError("Invalid native edit count")
    offset, cursor, changes = 4, 0, []
    for _ in range(count):
        edit, offset = _native_read_change(response, offset)
        if not cursor <= edit[0] < edit[1] <= len(base):
            raise RuntimeError("Invalid native edit bounds")
        cursor = edit[1]
        changes.append(edit)
    if offset != len(response):
        raise RuntimeError("Unexpected native edit data")
    return tuple(changes)


def append_text(base, value):
    candidate = _rust_candidate
    if candidate is None or operation_backend("append_text") == "python":
        return _python_append_text(base, value)
    text_bytes(base)
    raw = _replacement(value)
    direct = getattr(_pyo3_module, "append_direct", None) if candidate[0] is _pyo3_module else None
    if direct is not None:
        response = direct(base, raw)
        if type(response) is not bytes:
            raise RuntimeError("Native append response type mismatch")
    else:
        request = _native_blob(raw)
        capacity = max(128, min(MAX_FILE, len(base) + 2 * len(raw) + 4) + 1)
        response = _native_call(candidate, 4, base, request, capacity)
    if not response.startswith(base):
        raise RuntimeError("Native append changed original bytes")
    return text_bytes(response)


def apply_changes(base, changes):
    candidate = _rust_candidate
    if candidate is None or operation_backend("apply_changes") == "python":
        return _python_apply_changes(base, changes)
    text_bytes(base)
    if not changes or len(changes) > 256:
        raise ValueError("Invalid edit count")
    # Bound the wire payload before allocating it. Preserve the Python
    # preflight contract; the native core independently checks offsets.
    cursor, size, validated = 0, len(base), []
    for start, end, replacement in changes:
        if (type(start) is not int or type(end) is not int
                or not cursor <= start < end <= len(base)):
            raise ValueError("Invalid or overlapping edit")
        if base.startswith(BOM) and start < len(BOM):
            raise ValueError("Cannot change the file BOM")
        for offset in (start, end):
            if offset < len(base) and base[offset] & 0xc0 == 0x80:
                raise ValueError("Edit splits UTF-8 character")
            if 0 < offset < len(base) and base[offset-1:offset+1] == b"\r\n":
                raise ValueError("Edit splits CRLF terminator")
        text_bytes(replacement, limit=MAX_REPLACEMENT)
        size += len(replacement) - (end - start)
        cursor = end
        validated.append((start, end, replacement))
    if size > MAX_FILE:
        raise ValueError("Edited file exceeds size limit")
    request = _native_number(len(validated)) + b"".join(
        _native_number(a) + _native_number(b) + _native_blob(raw)
        for a, b, raw in validated)
    direct = getattr(_pyo3_module, "apply_exact", None) if candidate[0] is _pyo3_module else None
    if direct is not None:
        response = direct(base, request, size)
        if type(response) is not bytes:
            raise RuntimeError("Native edit response type mismatch")
    else:
        response = _native_call(candidate, 5, base, request, max(128, size + 1))
    if len(response) != size:
        raise RuntimeError("Native edit size mismatch")
    return text_bytes(response)


def _image_capability(candidate, symbol):
    if candidate is None:
        return None
    version = getattr(candidate[0], symbol, None)
    if version is None:
        return None
    if not callable(version):
        raise RuntimeError("Invalid native image capability")
    if candidate[0] is not _pyo3_module:
        import ctypes
        version.argtypes = []
        version.restype = ctypes.c_uint32
    result = version()
    if type(result) is not int:
        raise RuntimeError("Invalid native image capability result")
    return result


def _smoke_native_images(candidate):
    """Test every advertised image operation before selecting the backend."""
    def wire(*numbers):
        return b"".join(_native_number(n) for n in numbers)

    capabilities = {
        "chpok_png_filter_abi": ((6, b"\x01\x02\x03", b"\x03\x02\x04\x05\x06", b"\x05\x07\x09"),),
        "chpok_png_frame_abi": ((9, b"\x00\x01\x02\x03\xff", wire(1, 1, 4), b"\x01\x02\x03"),),
        "chpok_rgb_transform_abi": (
            (7, b"\x01\x02\x03\x04\x05\x06", wire(2, 1, 1, 0, 2, 1), b"\x04\x05\x06"),
            (8, b"\x02\x04\x06\x04\x06\x08", wire(2, 1, 1, 1), b"\x03\x05\x07")),
        "chpok_png_pack_abi": ((10, b"\x01\x02\x03", wire(1, 1), b"\x00\x01\x02\x03"),),
        "chpok_screenshot_abi": (
            (11, b"\x03\x02\x01\xff", wire(1, 1), b"\x00\x01\x02\x03"),
            (12, b"\x00\x01\x02\x03\x07", wire(1, 1, 4), b"\x03\x02\x01\x07"),
            (13, b"\x01\x02\x03\x04" * 16, wire(4, 4, 2), b"\x01\x02\x03\x04" * 4)),
    }
    for symbol, probes in capabilities.items():
        if _image_capability(candidate, symbol) != 1:
            continue
        for op, base, request, expected in probes:
            if _native_call(candidate, op, base, request, 128) != expected:
                raise RuntimeError(f"Native image ABI smoke mismatch (operation {op})")
    limit = _image_capability(candidate, "chpok_image_capacity_v1")
    if limit == MAX_IMAGE and _image_capability(candidate, "chpok_png_pack_abi") != 1:
        raise RuntimeError("Incomplete native image ABI")


def _native_image_limit():
    # Old hash-approved libraries retain their original limit and fallback.
    return MAX_IMAGE if _image_capability(_rust_candidate, "chpok_image_capacity_v1") == MAX_IMAGE else MAX_FILE


def native_png_pack(rgb, width, height):
    """Prepare filter-none PNG scanlines with the selected bounded image ABI."""
    candidate = _rust_candidate
    if candidate is None or _png_backend("chpok_png_pack_abi") != "rust":
        return None
    limit = _native_image_limit()
    if (type(rgb) not in (bytes, bytearray)
            or any(type(v) is not int or not 0 < v <= limit for v in (width, height))
            or width * height * 3 != len(rgb)
            or (width * 3 + 1) * height > limit):
        return None
    request = _native_number(width) + _native_number(height)
    size = (width * 3 + 1) * height
    response = _native_call(candidate, 10, bytes(rgb), request, max(128, size + 1))
    if len(response) != size:
        raise RuntimeError("Invalid Rust PNG pack length")
    return response


def native_png_row(line, previous, channels, filter_type):
    """Optional scanline accelerator from the explicitly selected local DLL.

    No new discovery/loading. Older ABI builds or oversized/malformed rows
    retain the existing Python route. A real native failure is not hidden.
    """
    candidate = _rust_candidate
    if candidate is None or len(line) > _native_image_limit() or len(line) != len(previous):
        return None
    if channels not in (3, 4) or filter_type not in (1, 2, 3, 4) or len(line) % channels:
        return None
    if native_png_backend() != "rust":
        return None
    result = _native_call(candidate, 6, bytes(line), bytes([channels, filter_type]) + bytes(previous),
                          max(128, len(line) + 1))
    if len(result) != len(line):
        raise RuntimeError("Invalid Rust PNG scanline length")
    return bytearray(result)


def native_png_frame(raw, width, height, channels):
    """Use only the selected frame ABI and preserve legacy handling of unusual rows."""
    candidate = _rust_candidate
    if (candidate is None or channels not in (3, 4) or width <= 0 or height <= 0
            or len(raw) > _native_image_limit() or len(raw) != height * (1 + width * channels)
            or native_png_frame_backend() != "rust"):
        return None
    if max(raw[::1 + width * channels]) > 4:
        return None
    size = width * height * 3
    request = b"".join(_native_number(v) for v in (width, height, channels))
    result = _native_call(candidate, 9, raw, request, max(128, size + 1))
    if len(result) != size:
        raise RuntimeError("Invalid Rust PNG frame length")
    return bytearray(result)


def native_png_frame_backend():
    return _png_backend("chpok_png_frame_abi")


def native_png_backend():
    """Report availability of the selected PNG ABI, not completed image work."""
    return _png_backend("chpok_png_filter_abi")


def _png_backend(symbol):
    return "rust" if _image_capability(_rust_candidate, symbol) == 1 else "python"


def native_rgb_backend():
    return _png_backend("chpok_rgb_transform_abi")


def native_rgb_transform(op, rgb, width, height, params, out_w, out_h):
    """Bounded optional acceleration; retain Python behavior outside the ABI."""
    candidate = _rust_candidate
    if candidate is None or native_rgb_backend() != "rust":
        return None
    dims = (width, height, *params, out_w, out_h)
    limit = _native_image_limit()
    if (type(rgb) not in (bytes, bytearray)
            or any(type(v) is not int or not 0 <= v <= limit for v in dims)
            or not width or not height or not out_w or not out_h
            or width * height * 3 != len(rgb) or len(rgb) > limit
            or out_w * out_h * 3 > limit):
        return None
    request = b"".join(_native_number(v) for v in (width, height, *params))
    size = out_w * out_h * 3
    response = _native_call(candidate, op, bytes(rgb), request, max(128, size + 1))
    if len(response) != size:
        raise RuntimeError("Invalid Rust RGB result length")
    return response

def native_screenshot_backend():
    return _png_backend("chpok_screenshot_abi")


def native_screenshot_transform(op, raw, width, height, extra=None):
    """Only exact bounded frames cross the already selected native ABI."""
    candidate = _rust_candidate
    if candidate is None or native_screenshot_backend() != "rust":
        return None
    limit = _native_image_limit()
    if (type(raw) not in (bytes, bytearray)
            or any(type(v) is not int or not 0 < v <= limit for v in (width, height))
            or len(raw) > limit):
        return None
    if op == 11 and extra is None:
        expected, size = width * height * 4, (width * 3 + 1) * height
    elif op == 12 and type(extra) is int and extra in (3, 4):
        expected, size = (width * extra + 1) * height, width * height * 4
        if len(raw) == expected and max(raw[::width * extra + 1]) > 4:
            return None
    elif op == 13 and type(extra) is int and 2 <= extra <= min(width, height) and min(width, height) >= 4:
        expected, size = width * height * 4, (width // extra) * (height // extra) * 4
    else:
        return None
    if len(raw) != expected or not 0 < size <= limit:
        return None
    params = (width, height) if extra is None else (width, height, extra)
    result = _native_call(candidate, op, bytes(raw), b"".join(_native_number(v) for v in params),
                          max(128, size + 1))
    if len(result) != size:
        raise RuntimeError("Invalid Rust screenshot result length")
    return result

# Exact float-only CPython 3.12 scoring contract, separate from image limits.
RAG_VECTOR_DIM = 8192
RAG_VECTOR_BATCH = 64


def _smoke_native_rag(candidate):
    if _image_capability(candidate, "chpok_rag_cosine_abi") != 1:
        return
    import struct
    query = struct.pack("<2d", 1.0, 0.0)
    rows = struct.pack("<6d", 1.0, 0.0, -1.0, 0.0, 0.0, 0.0)
    result = _native_call(candidate, 14, query, _native_number(3) + rows, 25)
    if result != struct.pack("<3d", 1.0, -1.0, 0.0):
        raise RuntimeError("Native RAG scoring ABI smoke mismatch")


def native_rag_backend():
    import sys
    if sys.implementation.name != "cpython" or sys.version_info[:2] != (3, 12):
        return "python"
    return "rust" if _image_capability(_rust_candidate, "chpok_rag_cosine_abi") == 1 else "python"


def native_rag_query(query):
    """Prepare a bounded float-only query once; other values stay in Python."""
    if (native_rag_backend() != "rust" or type(query) is not list
            or not 0 < len(query) <= RAG_VECTOR_DIM
            or any(type(value) is not float for value in query)):
        return None
    import struct
    return struct.pack(f"<{len(query)}d", *query)


def native_rag_scores(query, rows):
    """Return per-row scores or None for unsupported values, without reordering."""
    import math
    import struct
    candidate = _rust_candidate
    if (native_rag_backend() != "rust" or type(query) is not bytes
            or not 0 < len(query) <= RAG_VECTOR_DIM * 8 or len(query) % 8
            or not 0 < len(rows) <= RAG_VECTOR_BATCH):
        return None
    dim = len(query) // 8
    if any(type(row) is not list or len(row) != dim
           or any(type(value) is not float for value in row) for row in rows):
        return None
    fmt = f"<{dim}d"
    matrix = b"".join(struct.pack(fmt, *row) for row in rows)
    raw = _native_call(candidate, 14, query, _native_number(len(rows)) + matrix, len(rows)*8+1)
    if len(raw) != len(rows)*8:
        raise RuntimeError("Invalid Rust RAG score length")
    return [score if math.isfinite(score) else None
            for score in struct.unpack(f"<{len(rows)}d", raw)]

_AUTONOMOUS_ACTIONS = ("off", "stop_wait", "stop_finish", "wait", "run", "recovery", "seed")


def _smoke_native_autonomy(candidate):
    if _image_capability(candidate, "chpok_autonomous_abi") != 1:
        return
    if (_native_call(candidate, 15, b"\x01\x00\x01\x00\x01\x00", b"", 2) != b"\x05"
            or _native_call(candidate, 16, b"", _native_number(2)+_native_number(1), 4) != b"\x00\x01\x00"):
        raise RuntimeError("Native autonomous scheduler ABI mismatch")


def native_autonomous_decision(flags):
    candidate = _rust_candidate
    if _image_capability(candidate, "chpok_autonomous_abi") != 1:
        return None
    try:
        result = _native_call(candidate, 15, flags, b"", 2)
        if len(result) == 1 and result[0] < len(_AUTONOMOUS_ACTIONS):
            return _AUTONOMOUS_ACTIONS[result[0]]
    except (ValueError, RuntimeError, OverflowError):
        pass
    return None


def native_migration_order(repairs, pending):
    candidate = _rust_candidate
    if (_image_capability(candidate, "chpok_autonomous_abi") != 1
            or min(repairs, pending) < 0 or repairs + pending > 65536):
        return None
    try:
        order = _native_call(candidate, 16, b"", _native_number(repairs)+_native_number(pending),
                             repairs+pending+1)
        if len(order) == repairs+pending and order.count(0) == repairs and order.count(1) == pending:
            return order
    except (ValueError, RuntimeError, OverflowError):
        pass
    return None


GRAPH_NODES = 8192
GRAPH_EDGES = 262144


def _graph_wire(rows, advisory):
    import struct
    n = len(rows)
    if n > GRAPH_NODES or sum(map(len, rows)) > GRAPH_EDGES:
        return None
    data = bytearray(struct.pack("<II", n, int(advisory)))
    for deps in rows:
        if len(deps) > n or any(type(dep) is not int or not 0 <= dep < n for dep in deps):
            return None
        data.extend(struct.pack(f"<{len(deps)+1}I", len(deps), *deps))
    return bytes(data)


def _smoke_native_graph(candidate):
    if _image_capability(candidate, "chpok_dependency_graph_abi") != 1:
        return
    if (_native_call(candidate, 17, _graph_wire([{2}, set(), set()], False), b"", 13)
            != b"\x01\0\0\0\x02\0\0\0\0\0\0\0"):
        raise RuntimeError("Dependency graph ABI mismatch")
    try:
        _native_call(candidate, 17, _graph_wire([{1}, {0}], False), b"", 128)
    except ValueError:
        pass
    else:
        raise RuntimeError("Native task graph admitted a cycle")


def python_dependency_order(rows, *, advisory=False):
    """Deterministic priority order. Strict task graphs never break cycles."""
    import heapq
    deps = [set(row) for row in rows]
    reverse = [[] for _ in deps]
    for node, parents in enumerate(deps):
        for parent in parents:
            reverse[parent].append(node)
    remaining = set(range(len(deps)))
    ready = [node for node in remaining if not deps[node]]
    heapq.heapify(ready)
    ordered = []
    while remaining:
        if ready:
            node = heapq.heappop(ready)
        elif not advisory:
            return None
        else:
            chain, positions = [], {}
            node = min(remaining)
            while node not in positions:
                positions[node] = len(chain)
                chain.append(node)
                node = min(deps[node])
            node = min(chain[positions[node]:])
        remaining.remove(node)
        ordered.append(node)
        for consumer in reverse[node]:
            if consumer in remaining:
                deps[consumer].discard(node)
                if not deps[consumer]:
                    heapq.heappush(ready, consumer)
    return ordered


def native_dependency_order(rows, *, advisory=False):
    """A native success is a permutation, and a strict success proves all edges."""
    candidate = _rust_candidate
    if _image_capability(candidate, "chpok_dependency_graph_abi") != 1:
        return None
    wire = _graph_wire(rows, advisory)
    if wire is None:
        return None
    import struct
    n = len(rows)
    try:
        result = _native_call(candidate, 17, wire, b"", max(128, n*4+1))
        if len(result) != n*4:
            return None
        order = list(struct.unpack(f"<{n}I", result))
        if set(order) != set(range(n)):
            return None
        if not advisory:
            rank = {node: index for index, node in enumerate(order)}
            if any(rank[dep] >= rank[node] for node, deps in enumerate(rows) for dep in deps):
                return None
        return order
    except (ValueError, RuntimeError, OverflowError):
        return None


def dependency_order_indices(rows, *, advisory=False):
    """Shared graph kernel, with the Python reference as a compatibility fallback."""
    native = native_dependency_order(rows, advisory=advisory)
    return native if native is not None else python_dependency_order(rows, advisory=advisory)
