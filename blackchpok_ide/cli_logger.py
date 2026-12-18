# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Honor console VT failures and avoid ANSI escapes in redirected startup logs.
"""Clean, colorized, deduplicated terminal output formatter for BlackChpok IDE 3.1.0."""

from __future__ import annotations
import hashlib
from collections import OrderedDict

import os as _os, sys as _sys
if _os.name == "nt":
    try:
        import ctypes as _ct
        from ctypes import wintypes as _wt
        _ct.windll.kernel32.SetConsoleOutputCP(65001)
        _ct.windll.kernel32.SetConsoleCP(65001)
        class _CONSOLE_FONT_INFOEX(_ct.Structure):
            _fields_ = [
                ("cbSize", _wt.ULONG),
                ("nFont", _wt.DWORD),
                ("dwFontSize", _wt._COORD),
                ("FontFamily", _wt.UINT),
                ("FontWeight", _wt.UINT),
                ("FaceName", _wt.WCHAR * 32),
            ]
        _cfi = _CONSOLE_FONT_INFOEX()
        _cfi.cbSize = _ct.sizeof(_CONSOLE_FONT_INFOEX)
        _cfi.dwFontSize.Y = 16
        _cfi.FontFamily = 54
        _cfi.FontWeight = 400
        _cfi.FaceName = "Consolas"
        _h_out = _ct.windll.kernel32.GetStdHandle(-11)
        _ct.windll.kernel32.SetCurrentConsoleFontEx(_h_out, False, _ct.byref(_cfi))

        for _st in (getattr(_sys, "stdout", None), getattr(_sys, "stderr", None)):
            if _st is not None and hasattr(_st, "reconfigure"):
                try:
                    _st.reconfigure(encoding="utf-8", errors="replace")
                except Exception:
                    pass
    except Exception:
        pass

import logging
import os
import sys
import time
from typing import Dict, Tuple


def _enable_win_vt() -> bool:
    if os.name != "nt":
        return True
    try:
        import ctypes
        k32 = ctypes.windll.kernel32
        h = k32.GetStdHandle(-11)  # STD_OUTPUT_HANDLE
        mode = ctypes.c_ulong()
        if k32.GetConsoleMode(h, ctypes.byref(mode)):
            return bool(k32.SetConsoleMode(h, mode.value | 0x0004))
    except Exception:
        pass
    return False


class CleanCliFormatter(logging.Formatter):
    """Formats log lines as: HH:MM:SS | TAG | Clean message (without noisy stack prefixes)."""

    TAG_MAP: Dict[str, Tuple[str, str]] = {
        "blackchpok.lockfile": ("LOCK", "\033[36m"),
        "blackchpok.tools": ("TOOLS", "\033[35m"),
        "blackchpok.hardware": ("GPU/HW", "\033[32m"),
        "blackchpok.native.bindings": ("ENGINE", "\033[34m"),
        "blackchpok.ui": ("UI", "\033[96m"),
        "blackchpok.server_state": ("SERVER", "\033[33m"),
        "blackchpok.agent": ("AGENT", "\033[94m"),
        "blackchpok.chain": ("CHAIN", "\033[92m"),
        "blackchpok.tests": ("TEST", "\033[36m"),
    }

    def __init__(self, use_color: bool = True) -> None:
        super().__init__()
        self.use_color = use_color

    def format(self, record: logging.LogRecord) -> str:
        ts = time.strftime("%H:%M:%S", time.localtime(record.created))
        tag, color = self.TAG_MAP.get(record.name, (record.name.split(".")[-1].upper()[:8], "\033[37m"))
        if record.levelno >= logging.ERROR:
            tag, color = "ERROR", "\033[91m"
        elif record.levelno == logging.WARNING:
            tag, color = "WARN", "\033[93m"

        # Keep actual diagnostic text and Unicode. Strip terminal control
        # characters, including escape sequences, instead of fabricating status.
        msg = record.getMessage().strip()
        msg = "".join(ch if ch.isprintable() else " " for ch in msg)
        if self.use_color:
            dim = "\033[90m"
            rst = "\033[0m"
            bold = "\033[1m"
            return f"{dim}{ts}{rst} {dim}|{rst} {bold}{color}{tag:<7}{rst} {dim}|{rst} {msg}"
        return f"{ts} | {tag:<7} | {msg}"


class DeduplicatingStreamHandler(logging.StreamHandler):
    """Suppresses identical consecutive startup log lines within a short cooldown window."""

    def __init__(self, stream=None, cooldown_sec: float = 5.0) -> None:
        super().__init__(stream or sys.stdout)
        self.cooldown_sec = cooldown_sec
        self._recent = OrderedDict()
        self._recent_limit = 1024

    def emit(self, record: logging.LogRecord) -> None:
        # Do not retain unbounded raw messages or suppress errors.
        if record.levelno >= logging.ERROR:
            super().emit(record)
            return
        digest = hashlib.sha256(record.getMessage().encode("utf-8", errors="replace")).digest()
        key = (record.name, record.levelno, digest)
        now = time.monotonic()
        last = self._recent.get(key)
        if last is not None and (now - last) < self.cooldown_sec:
            return
        self._recent[key] = now
        self._recent.move_to_end(key)
        while len(self._recent) > self._recent_limit:
            self._recent.popitem(last=False)
        super().emit(record)


def _console_color_enabled() -> bool:
    stream = sys.stdout
    if stream is None or not hasattr(stream, "isatty"):
        return False
    try:
        return bool(stream.isatty()) and _enable_win_vt()
    except (OSError, ValueError):
        return False


def setup_clean_terminal_logging(level: int = logging.INFO) -> None:
    use_color = _console_color_enabled()
    handler = DeduplicatingStreamHandler(sys.stdout, cooldown_sec=5.0)
    handler.setFormatter(CleanCliFormatter(use_color=use_color))
    from .config import _RedactSecrets
    handler.addFilter(_RedactSecrets())
    for logger_name in ("", "blackchpok"):
        lg = logging.getLogger(logger_name)
        lg.setLevel(level)
        for h in list(lg.handlers):
            # FileHandler also derives from StreamHandler. Never remove the
            # rotating diagnostic log while replacing console formatting.
            if isinstance(h, logging.StreamHandler) and not isinstance(h, logging.FileHandler):
                lg.removeHandler(h)
        if logger_name == "blackchpok":
            lg.propagate = False
        lg.addHandler(handler)


def _point_edit_runtime_status() -> str:
    """Report the selected implementation, not a build artifact on disk.

    The existing Python-only module has no runtime_backend hook. Once the
    native adapter is introduced, its hook must report the backend selected
    by that adapter (after its own load/ABI validation), without changing it.
    Unknown or failed status must never be advertised as Rust.
    """
    try:
        from . import point_edit
        report = getattr(point_edit, "runtime_backend", None)
        if report is None:
            return "Point Edit: Python | Rust: inactive"
        backend = report()
    except Exception:
        return "Point Edit: unknown | Rust: unconfirmed"
    if backend == "rust":
        if point_edit.native_policy() == "hybrid":
            return "Point Edit: Hybrid (PyO3 + Python) | Rust line edits active"
        return "Point Edit: Rust (active)"
    if backend == "python":
        return "Point Edit: Python | Rust: inactive"
    return "Point Edit: unknown | Rust: unconfirmed"


def print_startup_banner(chain_address: str = "", measured_tps: float | None = None,
                         samples: int = 0, *, chain_height: int | None = None) -> None:
    """Render caller-supplied chain state, never instantiate a live wallet."""
    use_color = _console_color_enabled()
    c1 = "\033[96m" if use_color else ""
    c2 = "\033[92m" if use_color else ""
    dim = "\033[90m" if use_color else ""
    rst = "\033[0m" if use_color else ""
    from .config import APP_NAME, APP_VERSION
    addr_short = f"{chain_address[:14]}...{chain_address[-6:]}" if len(chain_address) > 22 else chain_address
    live_parts: list[str] = []
    try:
        from . import swarm_mesh
        st = swarm_mesh.verify_swarm_eligibility()
        g_name = str(getattr(st, "gpu_name", None) or getattr(st, "gpu", None) or "").strip()
        v_gb = float(getattr(st, "vram_gb", 0.0) or 0.0)
        if g_name:
            live_parts.append(f"GPU: {g_name} ({v_gb:.0f} GB)" if v_gb > 0 else f"GPU: {g_name}")
        med_live = measured_tps if measured_tps is not None else swarm_mesh.GLOBAL_TPS_TELEMETRY.median_tps(v_gb or 12.0)
        cnt_live = samples if samples > 0 else swarm_mesh.GLOBAL_TPS_TELEMETRY.sample_count(v_gb or 12.0)
        if med_live is not None and cnt_live > 0:
            live_parts.append(f"Speed: {med_live:.1f} tok/s ({cnt_live} runs)")
    except Exception:
        if measured_tps is not None:
            live_parts.append(f"Speed: {measured_tps:.1f} tok/s ({samples} runs)")
    if type(chain_height) is int and chain_height >= 0:
        live_parts.append(f"Chain Height: #{chain_height}")
    print(f"{c1}===================================================================={rst}")
    print(f"{c1}  {APP_NAME} {APP_VERSION}{rst}  |  {c2}BlackChpok Chain ($CHPOK){rst}")
    if live_parts:
        print(f"{dim}  {' | '.join(live_parts)}{rst}")
    print(f"{dim}  {_point_edit_runtime_status()}{rst}")
    from . import point_edit
    formulas = "Rust (i64)" if point_edit.local_formulas else "Python"
    print(f"{dim}  Layout clamp / context snap: {formulas}{rst}")
    policy = "Rust" if point_edit.local_retention is not None else "Python"
    print(f"{dim}  Context retention: {policy}{rst}")
    if addr_short:
        print(f"{dim}  Wallet: {addr_short}{rst}")
    print(f"{c1}===================================================================={rst}")
