"""Explicit cross-platform Rust menu candidate; host owns all callbacks."""
from __future__ import annotations

import hashlib
import logging
import os
from pathlib import Path
import queue
import re
import struct
import subprocess
import threading

LOG = logging.getLogger("blackchpok.native_menu")
MAGIC = b"BCMENU2\0"
MAX_ROWS = 512
MAX_TEXT = 4096
MAX_WIRE = 256 * 1024
_ENV = frozenset({
    "SYSTEMROOT", "WINDIR", "TEMP", "TMP", "TMPDIR", "USERPROFILE", "HOME",
    "APPDATA", "LOCALAPPDATA", "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY",
    "XDG_RUNTIME_DIR", "XDG_SESSION_TYPE", "XDG_DATA_DIRS", "XDG_CONFIG_HOME",
    "DBUS_SESSION_BUS_ADDRESS", "LANG", "LC_ALL", "LC_CTYPE",
})


def encode_menu(title, rows, dark, language="en"):
    """Length-prefixed UTF-8; the child never receives code or command names."""
    def field(value):
        if type(value) is not str:
            raise ValueError("Invalid menu label")
        data = value.encode("utf8")
        if len(data) > MAX_TEXT:
            raise ValueError("Menu label too long")
        return struct.pack("<H", len(data)) + data

    if not 0 < len(rows) <= MAX_ROWS:
        raise ValueError("Invalid menu size")
    if language not in ("en", "uk"):
        raise ValueError("Unsupported menu language")
    data = bytearray(MAGIC + bytes([bool(dark), language == "uk"]) + field(title) + struct.pack("<H", len(rows)))
    for label, callback in rows:
        kind = 1 if callable(callback) and label else 2 if label else 0
        data.extend(bytes([kind]) + field(label))
    if len(data) > MAX_WIRE:
        raise ValueError("Menu exceeds wire limit")
    return bytes(data)


def selected_index(raw, rows):
    """One response, one enabled row, no dynamic command evaluation."""
    if raw == b"CANCEL\n":
        return None
    match = re.fullmatch(rb"SELECT (0|[1-9][0-9]{0,2})\n", raw)
    if not match:
        raise ValueError("Invalid native menu reply")
    index = int(match[1])
    if index >= len(rows) or not rows[index][0] or not callable(rows[index][1]):
        raise ValueError("Native menu selected unavailable row")
    return index


def configured_binary():
    path = os.environ.get("BLACKCHPOK_RUST_MENU", "")
    digest = os.environ.get("BLACKCHPOK_RUST_MENU_SHA256", "")
    if not path and not digest:
        return None
    p = Path(path)
    if (not p.is_absolute() or p.is_symlink() or p.resolve(strict=True) != p
            or not p.is_file() or p.name not in ("blackchpok-menu", "blackchpok-menu.exe")
            or not re.fullmatch(r"[a-fA-F0-9]{64}", digest)):
        raise ValueError("Expected an explicit absolute Rust menu binary and SHA-256")
    with p.open("rb") as source:
        if hashlib.file_digest(source, "sha256").hexdigest() != digest.lower():
            raise ValueError("Rust menu binary digest mismatch")
    return p


class _Session:
    """One popup per Tk root. No GUI calls from the worker thread."""
    def __init__(self, owner, proc, payload, rows, fallback, allowed):
        self.owner = owner
        self.proc = proc
        self.rows = rows
        self.fallback = fallback
        self.allowed = allowed
        self.done = queue.SimpleQueue()
        self.closed = False
        self.bindings = []
        self.job = None
        try:
            self.focus = owner.focus_get()
        except Exception:
            self.focus = None
        self.bindings.append(("<Destroy>", owner.bind("<Destroy>", self._destroy, add="+")))
        self.bindings.append(("<ButtonPress-1>", owner.bind("<ButtonPress-1>", self._outside, add="+")))
        self.bindings.append(("<ButtonPress-3>", owner.bind("<ButtonPress-3>", self._outside, add="+")))
        threading.Thread(target=self._work, args=(payload,), daemon=True,
                         name="rust-menu-reply").start()
        self.job = owner.after(40, self._poll)

    def _work(self, payload):
        try:
            output, _ = self.proc.communicate(payload, timeout=300)
            if self.proc.returncode or len(output) > 32:
                raise ValueError("Native menu process failed")
            self.done.put((True, selected_index(output, self.rows)))
        except Exception:
            try:
                self.proc.kill()
                self.proc.communicate(timeout=2)
            except (OSError, subprocess.SubprocessError):
                pass
            self.done.put((False, None))

    def _destroy(self, event):
        if event.widget is self.owner:
            self.cancel()

    def _outside(self, _event):
        self.cancel()
        return None

    def _cleanup(self):
        self.closed = True
        if getattr(self.owner, "_rust_menu_session", None) is self:
            self.owner._rust_menu_session = None
        if self.job is not None:
            try:
                self.owner.after_cancel(self.job)
            except Exception:
                pass
            self.job = None
        for sequence, binding in self.bindings:
            if binding:
                try:
                    self.owner.unbind(sequence, binding)
                except Exception:
                    pass
        self.bindings.clear()

    def cancel(self):
        if self.closed:
            return
        self._cleanup()
        try:
            self.proc.kill()
        except OSError:
            pass

    def _poll(self):
        self.job = None
        if self.closed or getattr(self.owner, "_rust_menu_session", None) is not self:
            return
        try:
            ok, index = self.done.get_nowait()
        except queue.Empty:
            self.job = self.owner.after(40, self._poll)
            return
        self._cleanup()
        if not self.allowed():
            return
        if not ok:
            LOG.warning("Rust menu failed; opening existing Tk menu")
            self.fallback()
            return
        if index is None:
            return
        if self.focus is not None:
            try:
                if self.focus.winfo_exists() and self.focus.winfo_viewable():
                    self.focus.focus_force()
            except Exception:
                pass
        # Never replay a command after a callback error.
        self.rows[index][1]()


def open_menu(owner, rows, *, title, dark, translate, fallback, allowed, language="en"):
    """Return False when the existing Tk menu should render normally."""
    previous = getattr(owner, "_rust_menu_session", None)
    if previous is not None:
        previous.cancel()
    proc = None
    try:
        path = configured_binary()
        if path is None or not allowed():
            return False
        display = [(translate(label) if label else "", callback) for label, callback in rows]
        payload = encode_menu(title, display, dark, language)
        env = {k: v for k, v in os.environ.items() if k.upper() in _ENV}
        proc = subprocess.Popen([str(path)], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                stderr=subprocess.DEVNULL, env=env, shell=False,
                                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        owner._rust_menu_session = _Session(owner, proc, payload, display, fallback, allowed)
        return True
    except (OSError, ValueError, UnicodeError, RuntimeError, subprocess.SubprocessError):
        if proc is not None:
            try:
                proc.kill()
                proc.wait(timeout=2)
            except (OSError, subprocess.SubprocessError):
                pass
        LOG.warning("Rust menu unavailable; using existing Tk menu")
        return False
