# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Fail closed on invalid scanner input and malformed Unicode.
"""Windows AMSI integration. A clean response is not proof of safety."""
from __future__ import annotations

import logging
import sys

LOG = logging.getLogger(__name__)


class _AmsiApiError(RuntimeError):
    """Only fixed API stage and HRESULT are permitted in diagnostic text."""


def _amsi_result(text: str | bytes) -> int:
    import ctypes as c
    # Resolve the Windows system DLL, never a workspace-supplied DLL.
    dll = c.WinDLL("amsi.dll", winmode=0x800)
    initialize = dll.AmsiInitialize
    initialize.argtypes = [c.c_wchar_p, c.POINTER(c.c_void_p)]
    initialize.restype = c.c_long
    binary = isinstance(text, bytes)
    if binary:
        scan = dll.AmsiScanBuffer
        scan.argtypes = [c.c_void_p, c.c_void_p, c.c_uint32, c.c_wchar_p,
                         c.c_void_p, c.POINTER(c.c_uint32)]
    else:
        scan = dll.AmsiScanString
        scan.argtypes = [c.c_void_p, c.c_wchar_p, c.c_wchar_p, c.c_void_p,
                         c.POINTER(c.c_uint32)]
    scan.restype = c.c_long
    close = dll.AmsiUninitialize
    close.argtypes = [c.c_void_p]
    close.restype = None
    context = c.c_void_p()
    hr = initialize("BlackChpok Guardian", c.byref(context))
    if hr != 0 or not context.value:
        raise _AmsiApiError(f"AMSI initialization failed (HRESULT 0x{hr & 0xffffffff:08x})")
    try:
        result = c.c_uint32(0xFFFFFFFF)
        if binary:
            buffer = c.create_string_buffer(text)
            hr = scan(context, buffer, len(text), "Guardian artifact", None, c.byref(result))
        else:
            hr = scan(context, text, "Guardian input", None, c.byref(result))
        if hr != 0:
            raise _AmsiApiError(f"AMSI scan failed (HRESULT 0x{hr & 0xffffffff:08x})")
        return result.value
    finally:
        close(context)


def scan_findings(text: str | bytes) -> tuple[str, ...]:
    """Fail closed for Windows approval boundaries if AMSI cannot scan.

    On other OSes, no platform scanner is implemented here. Static rules and
    explicit review still apply; this result does not certify content.
    """
    if not isinstance(text, (str, bytes)):
        return ("amsi-invalid-input",)
    if sys.platform != "win32":
        return ()
    if isinstance(text, bytes):
        if not text or len(text) > 64 * 1024 * 1024:
            return ("amsi-invalid-input",)
    else:
        # Windows scans UTF-16 text. Reject malformed Unicode rather than
        # handing a truncated or invalid string to the platform API.
        if "\x00" in text or len(text) > 128 * 1024:
            return ("amsi-invalid-input",)
        try:
            text.encode("utf-16-le", errors="strict")
        except UnicodeError:
            return ("amsi-invalid-input",)
    try:
        result = _amsi_result(text)
    except _AmsiApiError as exc:
        LOG.warning("Guardian Windows AMSI scan unavailable: %s", exc)
        return ("amsi-unavailable",)
    except OSError as exc:
        LOG.warning("Guardian Windows AMSI DLL unavailable (winerror=%s, errno=%s)",
                    getattr(exc, "winerror", None), exc.errno)
        return ("amsi-unavailable",)
    except Exception as exc:
        LOG.warning("Guardian Windows AMSI scan unavailable (%s)", type(exc).__name__)
        return ("amsi-unavailable",)
    if result >= 32768:
        return ("amsi-malware",)
    if 0x4000 <= result <= 0x4fff:
        return ("amsi-admin-block",)
    if result not in (0, 1):
        return ("amsi-suspicious",)
    return ()
