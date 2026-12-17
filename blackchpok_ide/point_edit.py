"""Revision-bound, byte-preserving point edits shared by coding routes.

No filesystem access or model inference. Unchanged bytes are copied verbatim.
Offsets are computed by the host, never guessed by the language model.
"""
from __future__ import annotations

from hashlib import sha256
import re

MAX_FILE = 8 * 1024 * 1024
MAX_REPLACEMENT = 256 * 1024
MAX_FRAGMENT = 32 * 1024
BOM = b"\xef\xbb\xbf"
_EOL = re.compile(rb"\r\n|\r|\n")


def digest(data: bytes) -> str:
    return sha256(data).hexdigest()


def text_bytes(data: bytes, *, limit=MAX_FILE) -> bytes:
    if type(data) is not bytes or len(data) > limit or b"\0" in data:
        raise ValueError("Invalid bounded text bytes")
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
