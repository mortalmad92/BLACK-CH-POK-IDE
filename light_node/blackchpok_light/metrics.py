# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: LIGHT-01: normalized RAM observations including Windows and portable CPU time.
"""Bounded, optional host resource observations for Light Node diagnostics.

Uses only the standard library. Values are advisory process/host samples,
not proof of useful work, uniqueness or reward eligibility. Never log
secrets or full process environments.
"""
from __future__ import annotations

import os
import platform
import time
from typing import Any


def sample_process() -> dict[str, Any]:
    """Return a small, redacted snapshot of the current process."""
    out: dict[str, Any] = {
        "pid": os.getpid(),
        "python_implementation": platform.python_implementation(),
        "process_cpu_time_s": round(time.process_time(), 3),
    }
    try:
        import resource
        usage = resource.getrusage(resource.RUSAGE_SELF)
        # ru_maxrss is kilobytes on Linux, bytes on macOS; report both raw and approx.
        out["max_rss_raw"] = int(usage.ru_maxrss)
        if platform.system() == "Darwin":
            out["max_rss_bytes"] = int(usage.ru_maxrss)
        elif platform.system() == "Linux":
            out["max_rss_bytes"] = int(usage.ru_maxrss) * 1024
        out["user_time_s"] = round(usage.ru_utime, 3)
        out["system_time_s"] = round(usage.ru_stime, 3)
    except Exception:
        pass
    try:
        # Linux /proc fallback for approximate current RSS (kB).
        with open(f"/proc/{os.getpid()}/status", "r", encoding="utf-8") as fh:
            for line in fh:
                if line.startswith("VmRSS:"):
                    parts = line.split()
                    if len(parts) >= 2 and parts[1].isdigit():
                        out["rss_kb_approx"] = int(parts[1])
                    break
    except Exception:
        pass
    if os.name == "nt":
        try:
            import ctypes
            from ctypes import wintypes

            class Counters(ctypes.Structure):
                _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD),
                            *[(name, ctypes.c_size_t) for name in (
                                "PeakWorkingSetSize", "WorkingSetSize",
                                "QuotaPeakPagedPoolUsage", "QuotaPagedPoolUsage",
                                "QuotaPeakNonPagedPoolUsage", "QuotaNonPagedPoolUsage",
                                "PagefileUsage", "PeakPagefileUsage")]]

            kernel = ctypes.WinDLL("kernel32", winmode=0x800)
            kernel.GetCurrentProcess.restype = wintypes.HANDLE
            psapi = ctypes.WinDLL("psapi", winmode=0x800)
            query = psapi.GetProcessMemoryInfo
            query.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
            query.restype = wintypes.BOOL
            counters = Counters()
            counters.cb = ctypes.sizeof(counters)
            if query(kernel.GetCurrentProcess(), ctypes.byref(counters), counters.cb):
                out["rss_bytes"] = int(counters.WorkingSetSize)
                out["max_rss_bytes"] = int(counters.PeakWorkingSetSize)
        except (OSError, AttributeError, ValueError):
            pass
    if "rss_kb_approx" in out:
        out["rss_bytes"] = out["rss_kb_approx"] * 1024
    out["monotonic_s"] = round(time.monotonic(), 3)
    return out


def sample_host_load() -> dict[str, Any]:
    """Best-effort host load; may be unavailable or coarse."""
    out: dict[str, Any] = {}
    try:
        load = os.getloadavg()
        out["load_avg_1m"] = round(load[0], 3)
        out["load_avg_5m"] = round(load[1], 3)
        out["load_avg_15m"] = round(load[2], 3)
    except (AttributeError, OSError):
        pass
    try:
        out["cpu_count"] = os.cpu_count()
    except Exception:
        pass
    return out
