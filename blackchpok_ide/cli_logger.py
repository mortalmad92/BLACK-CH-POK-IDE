"""Clean, colorized, deduplicated terminal output formatter for BlackChpok IDE 3.1.0."""

from __future__ import annotations
import re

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
            k32.SetConsoleMode(h, mode.value | 0x0004)
            return True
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

        raw_msg = record.getMessage().replace("......:", "").strip()
        msg = raw_msg
        if "mmproj" in msg:
            msg = "Vision support: " + ("enabled (mmproj attached)" if "True" in msg else "disabled (no mmproj file)")
        elif "Embeddings" in msg:
            msg = "Embeddings: native engine mode"
        elif "Q4_K" in msg or "Q5_K" in msg or "Q8_0" in msg or "GGUF" in msg:
            m_sec = re.search(r"(\d+\.\d+)", msg)
            sec_s = f" in {m_sec.group(1)}s" if m_sec else ""
            tail_m = msg.split(":", 1)[1].strip() if ":" in msg else msg
            msg = f"Model loaded{sec_s}: {tail_m}"
        elif "32768" in msg and "65536" in msg and record.levelno == logging.WARNING:
            msg = "Context window expanded: 65536 tokens active (history cap 32768)"
        elif ("65 536" in msg or "65536" in msg) and "|" in msg:
            nums = re.findall(r"\d[\d ]*\d|\d+", msg)
            msg = f"Context budget: window {nums[0].replace(' ', '') if nums else '65536'} tokens"
        elif "Замок IDE взято:" in msg:
            msg = "IDE lock acquired: " + msg.split(":", 1)[1].strip()
        elif "Замок IDE відпущено" in msg:
            msg = "IDE lock released"
        elif "NEUROMESH" in msg:
            n_t = re.search(r"(\d+)", msg)
            msg = f"NEUROMESH memory attached: {n_t.group(1) if n_t else 12} tools"
        elif "RAM" in msg and "GPU" in msg:
            msg = msg.replace("ГБ", "GB").replace("до ", "up to ").replace("під модель", "model budget")
        elif "CUDA" in msg and ":" in msg:
            msg = "Active backends: " + msg.split(":", 1)[1].strip()
        elif "Відновлено контекст чату" in msg:
            msg = "Restored chat context: " + msg.split(":", 1)[1].replace("повідомлень", "messages").strip()
        elif "@ native://" in msg or "@ http" in msg:
            msg = "Endpoint ready: " + msg.split(":", 1)[1].strip()
        elif "ctx " in msg and "GPU-layers" in msg:
            msg = "Inference runtime ready: " + msg.split(":", 1)[1].strip()
        elif msg.startswith("Модель онлайн:"):
            msg = "Local model online: " + msg.split(":", 1)[1].strip()
        elif "інструмент" in msg and ":" in msg:
            msg = "Agent tools bound to: " + msg.split(":", 1)[1].strip()
        elif ":" in msg and not any(ch in msg for ch in "АБВГДЕЄЖЗИІЇЙКЛМНОПРСТУФХЦЧШЩЬЮЯ"):
            pass
        else:
            tail = msg.split(":", 1)[1].strip() if ":" in msg else ""
            tail_asc = tail.encode("ascii", "ignore").decode("ascii").strip()
            msg = f"Active model: {tail_asc}" if len(tail_asc) >= 4 else "Runtime state updated"
        msg = msg.replace("·", "|").encode("ascii", "ignore").decode("ascii").strip()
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
        self._recent: Dict[Tuple[str, str], float] = {}

    def emit(self, record: logging.LogRecord) -> None:
        key = (record.name, record.getMessage())
        now = time.time()
        last = self._recent.get(key, 0.0)
        if record.levelno < logging.ERROR and (now - last) < self.cooldown_sec:
            return
        self._recent[key] = now
        super().emit(record)


def setup_clean_terminal_logging(level: int = logging.INFO) -> None:
    use_color = _enable_win_vt() and hasattr(sys.stdout, "isatty") and sys.stdout.isatty()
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


def print_startup_banner(chain_address: str = "", measured_tps: float | None = None,
                         samples: int = 0, *, chain_height: int | None = None) -> None:
    """Render caller-supplied chain state, never instantiate a live wallet."""
    use_color = _enable_win_vt()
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
    if addr_short:
        print(f"{dim}  Wallet: {addr_short}{rst}")
    print(f"{c1}===================================================================={rst}")
