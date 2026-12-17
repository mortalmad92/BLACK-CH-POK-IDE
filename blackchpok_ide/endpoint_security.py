"""Guardian Native: deterministic cross-platform content admission.

No OS antivirus, external process, network, cloud signature service or execution
of inspected input. A clean scan is a policy result, not a malware verdict.
Opaque executable/binary content is refused until a dedicated verifier exists.
"""
from __future__ import annotations

import hashlib
import logging
import re

LOG = logging.getLogger(__name__)
RULESET_VERSION = 1
MAX_TEXT = 128 * 1024
MAX_BYTES = 64 * 1024 * 1024

# EICAR is an inert industry-standard test marker, not executable malware.
# Store only its digest, so distributing the scanner does not create a test file.
_TEST_SIGNATURE_SHA256 = "275a021bbfb6489e54d471899f7dbd1663fc695ec2fe2a2c4538aabf651fd0f6c"
# Detect the characteristic harmless marker embedded in text as well.
_TEST_MARKER = b"EICAR-STANDARD-ANTIVIRUS-" + b"TEST-FILE"
_BINARY_MAGIC = (b"MZ", b"\x7fELF", b"\xfe\xed\xfa\xce", b"\xce\xfa\xed\xfe",
                 b"\xfe\xed\xfa\xcf", b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe",
                 b"\xbe\xba\xfe\xca", b"\xca\xfe\xba\xbf", b"\xbf\xba\xfe\xca",
                 b"\x00asm")
_ARCHIVE_MAGIC = {"zip": (b"PK\x03\x04", b"PK\x05\x06"),
                  "gzip": (b"\x1f\x8b\x08",)}


def _signature_findings(raw: bytes) -> tuple[str, ...]:
    if _TEST_MARKER in raw or (len(raw) == 68 and
                              hashlib.sha256(raw).hexdigest() == _TEST_SIGNATURE_SHA256):
        return ("native-test-signature",)
    return ()


def _text_findings(text: str) -> tuple[str, ...]:
    from . import skill_security
    if not text:
        return ()
    # Do not let whitespace-only control bytes bypass the text policy.
    if any(ord(ch) < 32 and ch not in "\t\r\n" or 127 <= ord(ch) <= 159 for ch in text):
        return ("native-hidden-control",)
    # One central policy for scripts, skills, remote references and commands.
    # For long source, process bounded overlapping windows, without truncating
    # or splitting the short bounded-distance patterns at chunk boundaries.
    if len(text) <= MAX_TEXT and len(text.encode("utf-8")) <= MAX_TEXT:
        return skill_security.external_reference_findings(text) if text.strip() else ()
    if any(len(line) > 16384 for line in text.splitlines()):
        return ("native-scan-budget",)
    for start in range(0, len(text), 16000):
        part = text[max(0, start - 2048):start + 16000 + 2048]
        if part.strip():
            findings = skill_security.external_reference_findings(part)
            if findings:
                return findings
    return ()


def scan_findings(text: str | bytes, *, container: str | None = None) -> tuple[str, ...]:
    """Screen exact bytes. Empty tuple means no matching policy rule only.

    A ZIP/gzip header may be admitted ONLY by the reviewed wheel/npm container
    callers; they must parse, bound, and scan every expanded member separately.
    An unrecognized binary is never treated as clean simply for being opaque.
    """
    if type(text) not in (str, bytes) or not text:
        return ("native-invalid-input",)
    try:
        if type(text) is str:
            if container is not None or len(text) > MAX_TEXT:
                return ("native-invalid-input",)
            raw = text.encode("utf-8", errors="strict")
            if len(raw) > MAX_TEXT:
                return ("native-invalid-input",)
            return _signature_findings(raw) or _text_findings(text)
        raw = text
        if len(raw) > MAX_BYTES:
            return ("native-invalid-input",)
        findings = _signature_findings(raw)
        if findings:
            return findings
        if container is not None:
            if container not in _ARCHIVE_MAGIC or not raw.startswith(_ARCHIVE_MAGIC[container]):
                return ("native-invalid-container",)
            return ()
        if raw.startswith(_BINARY_MAGIC) or raw.startswith(tuple(
                magic for group in _ARCHIVE_MAGIC.values() for magic in group)):
            return ("native-opaque-artifact",)
        # Explicit BOM only for UTF-16; arbitrary binary must not be decoded
        # through a permissive fallback. No replacement or ignored characters.
        if raw.startswith((b"\xff\xfe", b"\xfe\xff")):
            decoded = raw.decode("utf-16", errors="strict")
        else:
            decoded = raw.decode("utf-8-sig", errors="strict")
        if "\x00" in decoded:
            return ("native-opaque-artifact",)
        return _text_findings(decoded)
    except UnicodeError:
        return ("native-opaque-artifact",)
    except (ValueError, TypeError, RecursionError, OverflowError, MemoryError):
        return ("native-scan-unavailable",)
    except Exception:
        LOG.warning("Guardian Native scan failed without exposing input")
        return ("native-scan-unavailable",)
