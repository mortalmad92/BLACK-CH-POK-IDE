"""Windows AMSI integration. A clean response is not proof of safety."""
from __future__ import annotations

import logging
import sys

LOG = logging.getLogger(__name__)


def _amsi_result(text: str) -> int:
    import ctypes as c
    # Resolve the Windows system DLL, never a workspace-supplied DLL.
    dll = c.WinDLL("amsi.dll", winmode=0x800)
    initialize = dll.AmsiInitialize
    initialize.argtypes = [c.c_wchar_p, c.POINTER(c.c_void_p)]
    initialize.restype = c.c_long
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
        raise RuntimeError(f"AMSI initialization failed (HRESULT 0x{hr & 0xffffffff:08x})")
    try:
        result = c.c_uint32(0xFFFFFFFF)
        hr = scan(context, text, "Guardian input", None, c.byref(result))
        if hr != 0:
            raise RuntimeError(f"AMSI scan failed (HRESULT 0x{hr & 0xffffffff:08x})")
        return result.value
    finally:
        close(context)


def scan_findings(text: str) -> tuple[str, ...]:
    """Fail closed for Windows approval boundaries if AMSI cannot scan.

    On other OSes, no platform scanner is implemented here. Static rules and
    explicit review still apply; this result does not certify content.
    """
    if sys.platform != "win32":
        return ()
    if "\x00" in text or len(text) > 128 * 1024:
        return ("amsi-invalid-input",)
    try:
        result = _amsi_result(text)
    except (OSError, RuntimeError) as exc:
        # Fixed API diagnostic only: never record the inspected input.
        LOG.warning("Guardian Windows AMSI scan unavailable: %s", exc)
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
