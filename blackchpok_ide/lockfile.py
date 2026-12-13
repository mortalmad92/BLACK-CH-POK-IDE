# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Bound PID conversions and tolerate damaged timestamps without losing legacy PID protection.
"""OS-managed single-instance guard for the IDE profile.

The stable .guard inode is never removed; OS releases its lock on process
exit. ide.lock is informational legacy-compatible PID metadata only.
"""

from __future__ import annotations

import json
import logging
import math
import os
import sys
import stat
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Callable, Optional

from .wallet_process_lock import WalletProcessLockError, wallet_process_lock

LOG = logging.getLogger("blackchpok.lockfile")

#: Ім'я файлу замка в ``app_data_dir()``.
LOCK_NAME = "ide.lock"


def lock_path() -> Path:
    """Шлях до файлу замка (у теці даних застосунку, не в робочій теці)."""
    from .config import app_data_dir

    return app_data_dir() / LOCK_NAME


def _pid_alive(pid: int) -> bool:
    """Чи існує процес із таким PID.

    На Windows ``os.kill(pid, 0)`` не працює як перевірка — він справді
    надсилає сигнал. Тому використовуємо ``OpenProcess`` через ctypes,
    а поза Windows — звичайний ``os.kill`` із сигналом 0.
    """
    # PID conversion must not wrap on Windows or overflow os.kill on POSIX.
    if pid <= 0 or pid > (0xFFFFFFFF if os.name == "nt" else 0x7FFFFFFF):
        return False
    if os.name == "nt":
        import ctypes
        from ctypes import wintypes

        PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
        STILL_ACTIVE = 259
        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel32.OpenProcess.argtypes = (wintypes.DWORD, wintypes.BOOL, wintypes.DWORD)
        kernel32.OpenProcess.restype = wintypes.HANDLE
        kernel32.GetExitCodeProcess.argtypes = (wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD))
        kernel32.GetExitCodeProcess.restype = wintypes.BOOL
        kernel32.CloseHandle.argtypes = (wintypes.HANDLE,)
        kernel32.CloseHandle.restype = wintypes.BOOL
        handle = kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, int(pid))
        if not handle:
            # Доступу немає — найчастіше це чужий процес, який ЖИВИЙ.
            # Помилку 87 (неприпустимий параметр) трактуємо як «немає такого».
            return ctypes.get_last_error() != 87
        try:
            code = wintypes.DWORD()
            if kernel32.GetExitCodeProcess(handle, ctypes.byref(code)):
                return code.value == STILL_ACTIVE
            return True
        finally:
            kernel32.CloseHandle(handle)
    try:
        os.kill(int(pid), 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    except OSError:
        return False
    return True


@dataclass
class LockInfo:
    """Що записано у файлі замка."""

    pid: int = 0
    started: float = 0.0
    workspace: str = ""
    exe: str = ""

    def describe(self) -> str:
        when = ""
        if self.started and math.isfinite(self.started):
            try:
                when = time.strftime("%H:%M:%S", time.localtime(self.started))
            except (OSError, OverflowError, ValueError):
                pass  # Malformed informational metadata must not crash startup.
        parts = [f"PID {self.pid}"]
        if when:
            parts.append(f"з {when}")
        if self.workspace:
            parts.append(self.workspace)
        return " · ".join(parts)


def read() -> Optional[LockInfo]:
    """Прочитати замок (``None``, якщо файлу немає або він зіпсований)."""
    return _read_path(lock_path())


def _read_path(path: Path) -> Optional[LockInfo]:
    try:
        if not stat.S_ISREG(path.lstat().st_mode):
            return None
        with path.open("rb") as stream:
            raw = stream.read(65537)
        if len(raw) > 65536:
            return None
        raw = raw.decode("utf-8")
    except (OSError, UnicodeError):
        return None
    try:
        data = json.loads(raw)
    except (ValueError, TypeError):
        return None
    if not isinstance(data, dict):
        return None
    try:
        started = float(data.get("started") or 0.0)
        if not math.isfinite(started):
            started = 0.0
    except (TypeError, ValueError, OverflowError):
        # Preserve a valid legacy PID even if its timestamp is corrupted.
        started = 0.0
    try:
        return LockInfo(
            pid=int(data.get("pid") or 0),
            started=started,
            workspace=str(data.get("workspace") or ""),
            exe=str(data.get("exe") or ""),
        )
    except (TypeError, ValueError, OverflowError):
        return None


def is_held_by_other() -> Optional[LockInfo]:
    """Замок тримає ІНШИЙ живий процес? Повертає інформацію про нього."""
    info = read()
    if info is None or info.pid <= 0:
        return None
    if info.pid == os.getpid():
        return None
    return info if _pid_alive(info.pid) else None


class Lock:
    """Контекстний менеджер замка.

    ::

        with Lock() as held:
            if not held:
                ...   # інша копія вже працює
    """

    def __init__(self, workspace: str = "") -> None:
        self.workspace = workspace
        self.info: Optional[LockInfo] = None
        self.other: Optional[LockInfo] = None
        self.error = ""
        self._guard = None
        self._path: Optional[Path] = None

    def acquire(self) -> bool:
        """Acquire the stable native guard before reading or writing metadata."""
        if self._guard is not None:
            return True
        self.other = None
        self.error = ""
        try:
            path = lock_path()
            path.parent.mkdir(parents=True, exist_ok=True)
            guard = wallet_process_lock(path.with_name(path.name + ".guard"))
            guard.__enter__()
        except (OSError, WalletProcessLockError):
            self.error = "IDE instance lock busy or unavailable."
            LOG.warning("%s", self.error)
            return False
        try:
            # Older IDE releases only use PID metadata. Refuse a known live
            # legacy process, but do not claim mixed-version race safety.
            if path.is_symlink():
                raise OSError("Invalid IDE lock metadata path.")
            other = _read_path(path)
            if other and other.pid != os.getpid() and _pid_alive(other.pid):
                self.other = other
                self.error = "IDE instance already running."
                return False
            info = LockInfo(pid=os.getpid(), started=time.time(),
                            workspace=str(self.workspace or ""),
                            exe=str(sys.executable or ""))
            from .config import write_json_atomic
            write_json_atomic(path, {"pid": info.pid, "started": info.started,
                                     "workspace": info.workspace, "exe": info.exe})
            self.info = info
            self._path = path
            self._guard = guard
            LOG.info("IDE lock acquired: %s", path)
            return True
        except (OSError, ValueError):
            self.error = "IDE instance lock metadata unavailable."
            LOG.warning("%s", self.error)
            return False
        finally:
            if self._guard is None:
                guard.__exit__(None, None, None)

    def release(self) -> None:
        """Remove only this instance's metadata while still holding the guard."""
        guard = self._guard
        if guard is None:
            return
        try:
            if self._path is not None and _read_path(self._path) == self.info:
                self._path.unlink(missing_ok=True)
        except OSError:
            LOG.debug("IDE lock metadata cleanup failed", exc_info=True)
        finally:
            self.info = None
            self._path = None
            self._guard = None
            guard.__exit__(None, None, None)

    @property
    def profile_directory(self) -> Path:
        if self._guard is None or self._path is None:
            raise RuntimeError("IDE profile not acquired")
        return self._path.parent

    def __bool__(self) -> bool:
        return self._guard is not None

    def __enter__(self) -> "Lock":
        self.acquire()
        return self

    def __exit__(self, exc_type, exc, tb) -> None:  # noqa: ANN001
        self.release()


def clear_stale(on_status: Optional[Callable[[str], None]] = None) -> bool:
    """Clean stale legacy metadata only while holding the native guard."""
    try:
        path = lock_path()
        with wallet_process_lock(path.with_name(path.name + ".guard")):
            info = _read_path(path)
            if info is None or _pid_alive(info.pid):
                return False
            path.unlink()
    except (OSError, WalletProcessLockError):
        return False
    text = f"Прибрано залишок замка від PID {info.pid}"
    LOG.info("%s", text)
    if on_status:
        try:
            on_status(text)
        except Exception:  # noqa: BLE001
            LOG.debug("on_status впав", exc_info=True)
    return True


__all__ = [
    "LOCK_NAME",
    "Lock",
    "LockInfo",
    "clear_stale",
    "is_held_by_other",
    "lock_path",
    "read",
]
