"""Explicit cross-platform Rust menu candidate; host owns all callbacks."""
from __future__ import annotations

import hashlib
from contextlib import suppress
import logging
import os
from pathlib import Path
import queue
import re
import struct
import subprocess
import threading
import time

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


# Persistent BCUI1 session. Only the Tk event loop accesses host widgets.
def _packet(tag, data):
    if len(data) > MAX_WIRE:
        raise ValueError("Oversized UI frame")
    return tag + struct.pack("<I", len(data)) + data


def _read_request(stream):
    head = stream.read(5)
    if len(head) != 5:
        raise EOFError
    size = struct.unpack("<I", head[1:])[0]
    if size > MAX_WIRE or head[:1] not in (b"A", b"S", b"C", b"X", b"R", b"P", b"D", b"U", b"I"):
        raise ValueError("Invalid UI request")
    raw = stream.read(size)
    if len(raw) != size or b"\0" in raw:
        raise ValueError("Invalid UI payload")
    return head[:1], raw.decode("utf8")


def _commit_buffer(app, base, content):
    editor = app.tabs.current()
    if (editor is None or editor is not base[0] or editor.path != base[1]
            or editor.text.cget("state") != "normal" or editor.get_text() != base[2]):
        return False
    if editor.path is not None:
        from . import workspace
        path = app.file_tree._checked(Path(editor.path))
        if workspace.read_text_file(path)[0] != base[2]:
            return False
    else:
        app.deiconify()
    editor.text.edit_separator()
    editor.text.replace("1.0", "end-1c", content)
    editor.text.edit_separator()
    editor.modified = True
    app.save_file()
    return editor.get_text() == content and not editor.modified


def _chat_snapshot(chunks, preview, uk):
    """Keep whole recent messages and the same fenced blocks as MarkdownView."""
    from .markdown_view import parse_markdown
    frames = []
    remaining = MAX_WIRE
    for chunk in reversed(chunks + (("\nАГЕНТ\n" + preview,) if preview else ())):
        role = 0
        for marker, code in (("\nВИ\n", 1), ("\nАГЕНТ\n", 2)):
            if chunk.startswith(marker):
                role, chunk = code, chunk[len(marker):]
                break
        if not chunk.strip():
            continue
        if len(chunk) > 60000:
            chunk = "Довге повідомлення доступне в Tk" if uk else "Long message available in Tk"
        segments = parse_markdown(chunk)
        # Pass through original prose, including Markdown list markers.
        if len(segments) > 256 or not any(seg.kind == "code" for seg in segments):
            blocks = [(False, "", chunk)]
        else:
            blocks = [(seg.kind == "code", seg.language[:48], seg.text) for seg in segments]
        frame = bytearray(struct.pack("<BH", role, len(blocks)))
        for is_code, language, body in blocks:
            lang, data = language.encode(), body.encode()
            frame.extend(struct.pack("<BBI", is_code, len(lang), len(data)))
            frame.extend(lang)
            frame.extend(data)
        if len(frame) > remaining:
            break
        frames.append(frame)
        remaining -= len(frame)
    return b"".join(reversed(frames))


def _connection_states(app):
    """Three public state codes only. Never forward account data or probe a peer."""
    from .chain_supervisor import status_presentation
    supervisor = getattr(app, "_chain_supervisor", None)
    model = getattr(getattr(app, "header_bar", None), "_model_online", None)
    agent = "1" if model is True else "0" if model is False else "?"
    if supervisor is None:
        return "??" + agent
    report = supervisor.snapshot()
    state, _ = status_presentation(report)
    if state == "connected":
        # chain_server opens the supervised global history with read_only=True.
        return ("LR" if report.get("owned") is True else "L0") + agent
    if report.get("status") in ("STARTING", "STARTING_OR_UNAVAILABLE"):
        return "SS" + agent
    if (report.get("status") == "RUNNING" and report.get("authenticated") is True
            and report.get("mode") == "HISTORICAL_REVIEW_ONLY"):
        return "R0" + agent
    if report.get("status") == "HEALTH_STALE" or state == "listening":
        return "??" + agent
    return "00" + agent


class _Desktop:
    def __init__(self, app, path):
        self.app = app
        self.inbox = queue.Queue(16)
        self.out = queue.Queue(32)
        self.rows = {}
        self.revision = 0
        self.base = None
        self.last = {}
        self.refresh_at = 0
        self.layout = getattr(app.settings.ui, "native_panel_sizes", "")
        self.proc = subprocess.Popen(
            [str(path), "--desktop"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL, env={k: v for k, v in os.environ.items() if k.upper() in _ENV},
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        app.bind("<Destroy>", lambda e: self.detach() if e.widget is app else None, add="+")
        for job in (self.read, self.write):
            threading.Thread(target=job, daemon=True).start()
        self.tick()

    def detach(self):
        # EOF lets Rust preserve a dirty draft for copying if the host exits.
        try:
            self.out.put_nowait(None)
        except queue.Full:
            self.proc.stdin.close()

    def close(self):
        if self.proc.poll() is None:
            self.proc.terminate()
        try:
            self.out.put_nowait(None)
        except queue.Full:
            pass

    def read(self):
        try:
            while True:
                self.inbox.put_nowait(_read_request(self.proc.stdout))
        except (EOFError, OSError, ValueError, queue.Full):
            self.close()

    def write(self):
        try:
            while (frame := self.out.get()) is not None:
                self.proc.stdin.write(frame)
                self.proc.stdin.flush()
        except OSError:
            self.close()
        finally:
            with suppress(OSError):
                self.proc.stdin.close()

    def emit(self, tag, text):
        if self.last.get(tag) != text:
            self.out.put_nowait(_packet(tag, text.encode("utf8")))
            self.last[tag] = text

    def menu(self, tag, title, rows, keys):
        from . import i18n, theme
        identity = (keys, title, i18n.get_lang(), theme.current_mode())
        if tag in self.rows and self.rows[tag][0] == identity:
            return
        self.revision += 1
        data = encode_menu(title, rows, theme.current_mode() != "light", i18n.get_lang())
        self.out.put_nowait(_packet(tag, struct.pack("<I", self.revision) + data))
        self.rows[tag] = identity, self.revision, rows

    def snapshot(self):
        from . import commands, i18n
        a = self.app
        uk = i18n.get_lang() == "uk"
        if b"M" not in self.rows:
            preference = a.settings.ui.native_theme
            if preference in ("dark", "light", "black"):
                self.emit(b"U", preference)
            self.emit(b"P", self.layout if isinstance(self.layout, str) and len(self.layout) < 48 else "")
        if b"M" not in self.rows or self.rows[b"M"][0][2] != i18n.get_lang():
            rows = [("Tk", a.deiconify),
                    ("Файл   /   Новий файл" if uk else "File   /   New file", a.new_file),
                    ("Файл   /   Відкрити папку…" if uk else "File   /   Open folder…", a.open_folder_dialog),
                    ("Агент   /   Rust Migration" if uk else "Agent   /   Rust Migration", a.show_autonomous),
                    ("Агент   /   NEUROMESH" if uk else "Agent   /   NEUROMESH", lambda: a.show_side("neuromesh")),
                    ("Агент   /   MCP" if uk else "Agent   /   MCP", lambda: a.show_side("mcp")),
                    ("Агент   /   Локальний рушій" if uk else "Agent   /   Local runtime", lambda: a.show_side("runtime"))]
            self.native_actions = {1}
            for c in commands.all_commands():
                if c.key in ("file.new", "file.open_folder"):
                    continue
                if c.key in ("git.status", "git.diff", "git.log", "agent.stop"):
                    self.native_actions.add(len(rows))
                label = i18n.translate_text(c.category) + "   /   " + i18n.translate_text(c.label)
                rows.append((label, lambda c=c: c.is_enabled() and a.run_command(c.key)))
            self.menu(b"M", "BLACK CH·POK", rows, ())
            self.menu(b"N", "", [
                ("Chats", lambda: a.show_side("chats")),
                ("Files", lambda: a.show_side("explorer")),
                ("Tasks", lambda: a.show_bottom("tasks")),
                ("Git", lambda: a.show_side("changes")),
                ("NEUROMESH", lambda: a.show_side("neuromesh")),
                ("Tools", lambda: a.show_side("tools")),
                ("MCP", lambda: a.show_side("mcp")),
                ("Runtime", lambda: a.show_side("runtime")),
                ("Settings", a.open_settings),
                ("CHPOK", a._show_chain_finance),
                ("Chat", lambda: a._open_chain_account("chat")),
            ], ())
        ft = a.file_tree
        files, keys = [], []
        def walk(parent="", level=0):
            for item in ft.tree.get_children(parent):
                if len(files) >= 256 or level > 32:
                    break
                if item not in ft._nodes:
                    continue
                path = ft._nodes[item]
                expanded = bool(ft.tree.item(item, "open"))
                folder = ft.tree.tag_has("dir", item)
                prefix = ("▾  " if expanded else "▸  ") if folder else "    "
                def choose(i=item, p=path):
                    if ft._nodes.get(i) == p:
                        ft._checked(p)
                        ft.tree.focus(i)
                        ft._on_double_click()
                files.append(("  " * level + prefix + path.name, choose))
                keys.append((path, item, expanded))
                if expanded:
                    walk(item, level + 1)
        walk()
        self.menu(b"F", Path(a.settings.workspace).name or "/", files or [("—", None)], keys)
        tabs = list(a.tabs.editors.items())[:128]
        ed = a.tabs.current()
        labels = [(("●  " if e is ed else "") + str(e.filename), lambda k=k: a.tabs.select(k))
                  for k, e in tabs]
        self.menu(b"T", "", labels or [("—", None)], [(k, e is ed, e.filename) for k, e in tabs])
        if ed is not None and int(ed.text.index("end-1c").split(".")[0]) <= 10000 and not ed.text.compare("1.0 + 60001 chars", "<", "end-1c"):
            base = (ed, ed.path, ed.get_text())
        else:
            base = None
        if base != self.base or b"E" not in self.last:
            self.base = base
            self.revision += 1
            self.buffer_id = self.revision
            self.emit(b"E", f"{self.buffer_id}\n" + ("+" + base[2] if base else "-"))
        chat = a.chat
        chunks = tuple(chat.transcript._chunks[-16:])
        preview = getattr(chat, "_desktop_preview", "") if chat._stream_parts else ""
        if self.last.get(b"C") != (chunks, preview, uk):
            self.out.put_nowait(_packet(b"C", _chat_snapshot(chunks, preview, uk)))
            self.last[b"C"] = (chunks, preview, uk)
        models = tuple((getattr(chat, "_available_models", None) or [])[:128])
        self.menu(b"H", getattr(chat, "chat_model", "") or a.settings.llm.model or ("Модель" if uk else "Model"),
                  [(name, lambda n=name: self.pick_model(n)) for name in models] or [("—", None)], models)
        self.emit(b"L", a.terminal.output.get("end-12000c", "end-1c"))
        self.emit(b"G", "1" if chat.streaming else "0")
        self.emit(b"V", _connection_states(a))
        branch, count = a._git_badge_state()
        self.emit(b"B", f"Git   {branch or '—'}   ·   {count}    |    " + str(a.status_label.cget("text"))[:180])
        tasks = a.task_queue.tasks
        summary = [("Черга" if uk else "Queue") + f"   ·   {len(tasks)}"]
        session = getattr(a, "_rust_migration", None)
        if session and session.active:
            p = session.display_progress()
            summary.append(f"Rust Migration   {p.get('done', 0)} / {p.get('total', 0)}   ·   {p.get('session_seconds', 0)} s")
        summary.extend(f"{task.mark}  {task.status_label if uk else task.status}    {task.title[:160]}" for task in tasks[:60])
        self.emit(b"Q", "\n".join(summary))

    def pick_model(self, name):
        chat = self.app.chat
        if chat._busy or name not in chat._available_models:
            return False
        chat._on_model_picked(name)

    def dispatch(self, tag, value):
        from . import widgets
        a = self.app
        if tag == b"R":
            if widgets.active_modal() is None:
                a.withdraw()
            return
        if widgets.active_modal() is not None or getattr(a, "_closing", False):
            self.out.put_nowait(_packet(b"!", b""))
            return
        if tag == b"I" and value in ("uk", "en"):
            from . import i18n
            if i18n.get_lang() != value:
                i18n.set_lang(value)
        elif tag == b"U" and value in ("dark", "light", "black"):
            a.settings.ui.native_theme = value
            a.settings.save()
        elif tag == b"P":
            if (re.fullmatch(r"[0-5]{6}:[01]{6}:[0-9]{2,4}(,[0-9]{2,4}){5}", value)
                    and len(set(value[:6])) == 6 and "1" in value[7:13]
                    and all(44 <= int(n) <= 4096 for n in value[14:].split(","))):
                a.settings.ui.native_panel_sizes = value
                a.settings.save()
        elif tag == b"D":
            # Only stage a single line. Execution requires explicit Return in the host terminal.
            if value.isprintable() and len(value) <= 2048 and not a.terminal.entry.get():
                a.deiconify()
                a.show_bottom("terminal")
                a.terminal.entry.insert(0, value)
                a.terminal.entry.focus_set()
            else:
                self.out.put_nowait(_packet(b"!", b""))
        elif tag == b"A":
            group, rev, index = value.split(":")
            _, current, rows = self.rows[group.encode()]
            if int(rev) != current:
                self.out.put_nowait(_packet(b"!", b""))
                return
            i = selected_index(b"SELECT " + index.encode() + b"\n", rows)
            if group == "N" or (group == "M" and i not in self.native_actions):
                a.deiconify()
                a.lift()
            if rows[i][1]() is False:
                self.out.put_nowait(_packet(b"!", b""))
        elif tag == b"S":
            rev, content = value.split("\n", 1)
            ok = self.base and str(self.buffer_id) == rev and _commit_buffer(a, self.base, content)
            self.out.put_nowait(_packet(b"K" if ok else b"!", b""))
        elif tag == b"C" and value.strip() and len(value) <= 16000:
            a.send_to_agent(value)
        elif tag == b"X":
            a.stop_agent()

    def tick(self):
        if self.proc.poll() is not None:
            self.app.deiconify()
            return
        try:
            if self.inbox.empty() and time.monotonic() < self.refresh_at:
                self.app.after(50, self.tick)
                return
            for _ in range(self.inbox.qsize()):
                try:
                    self.dispatch(*self.inbox.get_nowait())
                except Exception:
                    LOG.exception("Desktop action failed")
                    self.out.put_nowait(_packet(b"!", b""))
            self.snapshot()
            self.refresh_at = time.monotonic() + (0.12 if self.app.chat.streaming or self.app.chat._busy else 1)
            self.app.after(50, self.tick)
        except Exception as exc:
            LOG.exception("Desktop session stopped (%s)", type(exc).__name__)
            self.close()
            self.app.deiconify()


def launch_desktop(app):
    try:
        path = configured_binary()
        if path is not None:
            app._native_desktop = _Desktop(app, path)
    except (OSError, ValueError, RuntimeError):
        LOG.exception("Native desktop unavailable")
