"""Clean, colorized, deduplicated terminal output formatter for BlackChpok IDE 3.0.0."""

from __future__ import annotations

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

        msg = record.getMessage().replace("......:", "").strip()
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
    for logger_name in ("", "blackchpok"):
        lg = logging.getLogger(logger_name)
        lg.setLevel(level)
        for h in list(lg.handlers):
            lg.removeHandler(h)
        if logger_name == "blackchpok":
            lg.propagate = False
            lg.addHandler(handler)
        elif not lg.handlers:
            lg.addHandler(handler)


def print_startup_banner(chain_address: str = "", measured_tps: float | None = None, samples: int = 0) -> None:
    use_color = _enable_win_vt()
    c1 = "\033[96m" if use_color else ""
    c2 = "\033[92m" if use_color else ""
    dim = "\033[90m" if use_color else ""
    rst = "\033[0m" if use_color else ""
    addr_short = f"{chain_address[:14]}...{chain_address[-6:]}" if len(chain_address) > 22 else chain_address
    tps_str = f"{measured_tps:.1f} tok/s ({samples} \u0437\u0430\u043c\u0456\u0440\u0456\u0432)" if measured_tps is not None else "\u043e\u0447\u0456\u043a\u0443\u0432\u0430\u043d\u043d\u044f \u0440\u0435\u0430\u043b\u044c\u043d\u0438\u0445 \u0437\u0430\u043c\u0456\u0440\u0456\u0432"
    print(f"{c1}===================================================================={rst}")
    print(f"{c1}  BlackChpok IDE 3.0.0{rst}  |  {c2}BlackChpok Chain ($CHPOK){rst}")
    print(f"{dim}  P2P: Mainline DHT (Zero-IP) | Hard Cap: 21M | GPU: {tps_str}{rst}")
    if addr_short:
        print(f"{dim}  Wallet: {addr_short}{rst}")
    print(f"{c1}===================================================================={rst}")
