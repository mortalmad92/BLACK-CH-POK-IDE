"""Professional bilingual engine (UA <-> EN) + crisp flag icons for BlackChpok IDE."""
from __future__ import annotations

from pathlib import Path
import time as _time_i18n
import tkinter as tk
from tkinter import ttk

_LANG_FILE = Path.home() / ".blackchpok_lang"
_CURRENT_LANG = "uk"
_LAST_LANG_READ = float("-inf")
_FLAG_CACHE: dict[str, tk.PhotoImage] = {}


def get_lang() -> str:
    global _CURRENT_LANG, _LAST_LANG_READ
    now = _time_i18n.monotonic()
    if now - _LAST_LANG_READ < 1.0:
        return _CURRENT_LANG
    _LAST_LANG_READ = now
    for path in (_APPDATA_LANG_FILE, _LANG_FILE):
        try:
            value = path.read_text(encoding="utf-8").strip().lower()
        except (OSError, UnicodeError):
            continue
        if value in ("uk", "en"):
            _CURRENT_LANG = value
            break
    return _CURRENT_LANG


def set_lang(lang: str) -> str:
    global _CURRENT_LANG, _LAST_LANG_READ
    val = "en" if str(lang or "").strip().lower().startswith("en") else "uk"
    _CURRENT_LANG = val
    _LAST_LANG_READ = _time_i18n.monotonic()
    try:
        _persist_lang_everywhere(val)
        notify_all_windows(val)
    except Exception:
        pass
    return val


_LAST_TOGGLE_TS = 0.0

def toggle_lang() -> str:
    global _LAST_TOGGLE_TS
    now = _time_i18n.monotonic()
    if now - _LAST_TOGGLE_TS < 0.25:
        return get_lang()
    _LAST_TOGGLE_TS = now
    return set_lang("en" if get_lang() == "uk" else "uk")


def get_flag_icon(lang: str) -> tk.PhotoImage | None:
    code = "en" if str(lang).lower().startswith("en") else "uk"
    if code in _FLAG_CACHE:
        return _FLAG_CACHE[code]
    try:
        w, h = 18, 12
        img = tk.PhotoImage(width=w, height=h)
        if code == "uk":
            img.put("#0057B7", to=(0, 0, w, h // 2))
            img.put("#FFD700", to=(0, h // 2, w, h))
        else:
            img.put("#012169", to=(0, 0, w, h))
            for x in range(w):
                y1 = int(x * (h - 1) / (w - 1))
                y2 = (h - 1) - y1
                img.put("#FFFFFF", to=(x, max(0, y1 - 1), x + 1, min(h, y1 + 2)))
                img.put("#FFFFFF", to=(x, max(0, y2 - 1), x + 1, min(h, y2 + 2)))
            img.put("#FFFFFF", to=(0, 4, w, 8))
            img.put("#FFFFFF", to=(7, 0, 11, h))
            img.put("#C8102E", to=(0, 5, w, 7))
            img.put("#C8102E", to=(8, 0, 10, h))
        _FLAG_CACHE[code] = img
        return img
    except Exception:
        return None


_STRINGS: dict[str, dict[str, str]] = {
    "cat_file": {"uk": "\u0424\u0430\u0439\u043b \u25be", "en": "File \u25be"},
    "cat_edit": {"uk": "\u041f\u0440\u0430\u0432\u043a\u0430 \u25be", "en": "Edit \u25be"},
    "cat_view": {"uk": "\u0412\u0438\u0433\u043b\u044f\u0434 \u25be", "en": "View \u25be"},
    "cat_mode": {"uk": "\u0420\u0435\u0436\u0438\u043c \u25be", "en": "Mode \u25be"},
    "cat_tools": {"uk": "Інструменти ▾", "en": "Tools ▾"},
    "cat_help": {"uk": "Допомога ▾", "en": "Help ▾"},
    "agent": {"uk": "\u0410\u0433\u0435\u043d\u0442 \u25be", "en": "Agent \u25be"},
    "model": {"uk": "\u041c\u043e\u0434\u0435\u043b\u044c \u25be", "en": "Model \u25be"},
    "copy": {"uk": "\u2398 \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438", "en": "\u2398 Copy"},
    "retry": {"uk": "\u21bb \u041f\u043e\u0432\u0442\u043e\u0440\u0438\u0442\u0438", "en": "\u21bb Retry"},
    "edit": {"uk": "\u270e \u0420\u0435\u0434\u0430\u0433\u0443\u0432\u0430\u0442\u0438", "en": "\u270e Edit"},
    "continue": {"uk": "\u25b6 \u041f\u0440\u043e\u0434\u043e\u0432\u0436\u0438\u0442\u0438", "en": "\u25b6 Continue"},
}

_PAIRS: list[tuple[str, str]] = [
    ("\u0424\u0430\u0439\u043b \u25be", "File \u25be"),
    ("\u041f\u0440\u0430\u0432\u043a\u0430 \u25be", "Edit \u25be"),
    ("\u0412\u0438\u0433\u043b\u044f\u0434 \u25be", "View \u25be"),
    ("\u0420\u0435\u0436\u0438\u043c \u25be", "Mode \u25be"),
    ("\u0410\u0433\u0435\u043d\u0442 \u25be", "Agent \u25be"),
    ("\u041c\u043e\u0434\u0435\u043b\u044c \u25be", "Model \u25be"),
    ("+ \u041d\u043e\u0432\u0438\u0439 \u0447\u0430\u0442", "+ New chat"),
    ("\u041d\u043e\u0432\u0438\u0439 \u0447\u0430\u0442", "New chat"),
    ("\u041d\u043e\u0432\u0438\u0439 \u0430\u0433\u0435\u043d\u0442", "New agent"),
    ("\u0427\u0410\u0422\u0418 \u0419 \u0410\u0413\u0415\u041d\u0422\u0418", "CHATS & AGENTS"),
    ("\u041a\u041e\u041d\u0422\u0415\u041a\u0421\u0422", "CONTEXT"),
    ("\u0410\u0413\u0415\u041d\u0422 \u0406 \u041c\u041e\u0414\u0415\u041b\u042c", "AGENT & MODEL"),
    ("\u041f\u0420\u041e\u0404\u041a\u0422", "PROJECT"),
    ("\u0406\u041d\u0421\u0422\u0420\u0423\u041c\u0415\u041d\u0422\u0418", "TOOLS"),
    ("\u0412\u0406\u0414\u041a\u0420\u0418\u0422\u0406 \u0412\u041a\u041b\u0410\u0414\u041a\u0418", "OPEN TABS"),
    ("\u0424\u0410\u0419\u041b\u0418", "FILES"),
    ("\u0417\u041c\u0406\u041d\u0418", "CHANGES"),
    ("\u0427\u0430\u0442\u0438", "Chats"),
    ("\u0410\u0440\u0445\u0456\u0432\u043d\u0456", "Archived"),
    ("\u0410\u043a\u0442\u0438\u0432\u043d\u0456", "Active"),
    ("\u041f\u043e\u0448\u0443\u043a\u2026", "Search\u2026"),
    ("\u041d\u0435\u043c\u0430\u0454 \u0432\u0456\u0434\u043a\u0440\u0438\u0442\u0438\u0445 \u0444\u0430\u0439\u043b\u0456\u0432", "No open files"),
    ("\u041d\u0456\u0447\u043e\u0433\u043e \u043d\u0435 \u0437\u043d\u0430\u0439\u0434\u0435\u043d\u043e", "Nothing found"),
    ("\u041f\u043e\u0440\u043e\u0436\u043d\u044f \u0441\u0435\u0441\u0456\u044f", "Empty session"),
    ("\u0412\u0418", "YOU"),
    ("\u0410\u0413\u0415\u041d\u0422", "AGENT"),
    ("\u2398 \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438", "\u2398 Copy"),
    ("\u21bb \u041f\u043e\u0432\u0442\u043e\u0440\u0438\u0442\u0438", "\u21bb Retry"),
    ("\u270e \u0420\u0435\u0434\u0430\u0433\u0443\u0432\u0430\u0442\u0438", "\u270e Edit"),
    ("\u25b6 \u041f\u0440\u043e\u0434\u043e\u0432\u0436\u0438\u0442\u0438", "\u25b6 Continue"),
    ("\u041d\u0430\u0434\u0456\u0441\u043b\u0430\u0442\u0438", "Send"),
    ("Напишіть повідомлення…", "Write a message…"),
    ("Хід роботи", "Activity"),
    ("Запит", "Request"),
    ("Копіювати журнал", "Copy activity log"),
    ("Копіювати виділене", "Copy selection"),
    ("Копіювати запит", "Copy request"),
    ("Копіювати цю відповідь", "Copy this response"),
    ("Копіювати код", "Copy code"),
    ("Копіювати весь код відповіді", "Copy all code in response"),
    ("Копіювати всю розмову", "Copy conversation"),
    ("Вставити в редактор", "Insert into editor"),
    ("Вставити в поле вводу", "Paste into composer"),
    ("Додати в чат як контекст", "Add to chat as context"),
    ("Вирізати", "Cut"), ("Копіювати", "Copy"), ("Вставити", "Paste"),
    ("Виділити все", "Select all"), ("Очистити поле", "Clear input"),
    ("Enter — надіслати · Shift+Enter — новий рядок", "Enter — send · Shift+Enter — new line"),
    ("\u0417\u0443\u043f\u0438\u043d\u0438\u0442\u0438", "Stop"),
    ("\u041d\u0430\u043b\u0430\u0448\u0442\u0443\u0432\u0430\u043d\u043d\u044f", "Settings"),
    ("\u0422\u0435\u0440\u043c\u0456\u043d\u0430\u043b", "Terminal"),
    ("\u0411\u0440\u0430\u0443\u0437\u0435\u0440", "Browser"),
    ("\u0421\u043a\u0456\u043b\u0438", "Skills"),
    ("\u041f\u0430\u043c'\u044f\u0442\u044c", "Memory"),
    ("\u0413\u043e\u0442\u043e\u0432\u043e", "Ready"),
    ("\u0412\u0438\u043a\u043e\u043d\u0430\u043d\u043e", "Completed"),
    ("\u041f\u0440\u0430\u0446\u044e\u0454\u2026", "Working\u2026"),
    ("\u0423 \u0447\u0435\u0440\u0437\u0456", "Queued"),
]

_UK_TO_EN = {u: e for u, e in _PAIRS}
_EN_TO_UK = {e: u for u, e in reversed(_PAIRS)}


def translate_text(text: str, target_lang: str | None = None) -> str:
    if not text or not isinstance(text, str):
        return text
    lang = target_lang or get_lang()
    mapping = _UK_TO_EN if lang == "en" else _EN_TO_UK
    stripped = text.strip()
    if stripped in mapping:
        return text.replace(stripped, mapping[stripped], 1)
    out = text
    for src, dst in sorted(mapping.items(), key=lambda kv: -len(kv)):
        if len(src) >= 6 and src in out:
            out = out.replace(src, dst)
    return out


def tr(key: str) -> str:
    lang = get_lang()
    entry = _STRINGS.get(key)
    if entry:
        return entry.get(lang) or entry.get("uk") or key
    return translate_text(key, lang)


def apply_to_widget_tree(root: tk.Misc | None, target_lang: str | None = None) -> None:
    if root is None:
        return
    lang = target_lang or get_lang()

    def _walk(w: tk.Misc) -> None:
        try:
            if isinstance(w, tk.Menu):
                end_idx = w.index("end")
                if end_idx is not None:
                    for idx in range(end_idx + 1):
                        try:
                            lbl = w.entrycget(idx, "label")
                            if lbl:
                                nl = translate_text(lbl, lang)
                                if nl != lbl:
                                    w.entryconfigure(idx, label=nl)
                        except Exception:
                            pass
            elif isinstance(w, ttk.Notebook):
                for tab_id in w.tabs():
                    try:
                        tt = w.tab(tab_id, "text")
                        if isinstance(tt, str) and tt.strip():
                            nt = translate_text(tt, lang)
                            if nt != tt:
                                w.tab(tab_id, text=nt)
                    except Exception:
                        pass
            else:
                cur_txt = w.cget("text")
                if isinstance(cur_txt, str) and cur_txt.strip():
                    new_txt = translate_text(cur_txt, lang)
                    if new_txt != cur_txt:
                        w.configure(text=new_txt)
        except Exception:
            pass
        try:
            for ch in w.winfo_children():
                _walk(ch)
        except Exception:
            pass

    _walk(root)

import weakref as _weakref_i18n

_APPDATA_LANG_FILE = Path.home() / "AppData" / "Roaming" / "BlackChpokIDE" / "lang.txt"
_OPEN_WINDOWS: list = []
_LANG_LISTENERS: list = []


def _persist_lang_everywhere(val: str) -> None:
    for fp in (_LANG_FILE, _APPDATA_LANG_FILE):
        try:
            fp.parent.mkdir(parents=True, exist_ok=True)
            fp.write_text(val, encoding="utf-8")
        except Exception:
            pass


def on_lang_change(callback) -> None:
    if callback not in _LANG_LISTENERS:
        _LANG_LISTENERS.append(callback)


def register_window(win: tk.Misc | None) -> None:
    if win is None:
        return
    try:
        _OPEN_WINDOWS.append(_weakref_i18n.ref(win))
        lang = get_lang()
        apply_to_widget_tree(win, lang)
        win.after(120, lambda w=win, l=lang: apply_to_widget_tree(w, l))
    except Exception:
        pass


def notify_all_windows(target_lang: str | None = None) -> None:
    lang = target_lang or get_lang()
    alive = []
    for ref in _OPEN_WINDOWS:
        w = ref()
        if w is not None:
            try:
                if w.winfo_exists():
                    alive.append(ref)
                    apply_to_widget_tree(w, lang)
            except Exception:
                pass
    _OPEN_WINDOWS[:] = alive
    for cb in list(_LANG_LISTENERS):
        try:
            cb(lang)
        except Exception:
            pass


_ORIG_TOPLEVEL_INIT = tk.Toplevel.__init__


def _patched_toplevel_init(self, *args, **kwargs):
    _ORIG_TOPLEVEL_INIT(self, *args, **kwargs)
    try:
        register_window(self)
    except Exception:
        pass


if getattr(tk.Toplevel.__init__, "__name__", "") != "_patched_toplevel_init":
    tk.Toplevel.__init__ = _patched_toplevel_init

import json as _json_i18n

def _load_full_locale_json() -> None:
    try:
        jp = Path(__file__).with_name("locale_uk_en.json")
        if jp.is_file():
            raw = _json_i18n.loads(jp.read_text(encoding="utf-8"))
            if isinstance(raw, dict):
                for uk, en in raw.items():
                    if isinstance(uk, str) and isinstance(en, str) and uk and en and uk != en:
                        _UK_TO_EN.setdefault(uk, en)
                        _EN_TO_UK.setdefault(en, uk)
    except Exception:
        pass

_load_full_locale_json()

_ORIG_WIDGET_INIT = tk.Widget.__init__
_ORIG_WIDGET_CONF = tk.Widget.configure
_ORIG_NB_ADD = ttk.Notebook.add
_ORIG_WM_TITLE = tk.Wm.wm_title

def _tr_kw(kw: dict) -> None:
    try:
        if "text" in kw and isinstance(kw["text"], str) and kw["text"].strip():
            kw["text"] = translate_text(kw["text"])
    except Exception:
        pass

def _patched_widget_init(self, master, widgetName, cnf={}, kw={}, extra=()):
    if isinstance(cnf, dict):
        _tr_kw(cnf)
    if isinstance(kw, dict):
        _tr_kw(kw)
    _ORIG_WIDGET_INIT(self, master, widgetName, cnf, kw, extra)

def _patched_widget_conf(self, cnf=None, **kw):
    if isinstance(cnf, dict):
        _tr_kw(cnf)
    if kw:
        _tr_kw(kw)
    return _ORIG_WIDGET_CONF(self, cnf, **kw)

def _patched_nb_add(self, child, **kw):
    _tr_kw(kw)
    return _ORIG_NB_ADD(self, child, **kw)

def _patched_wm_title(self, string=None):
    if isinstance(string, str) and string.strip():
        string = translate_text(string)
    return _ORIG_WM_TITLE(self, string)

if getattr(tk.Widget.__init__, "__name__", "") != "_patched_widget_init":
    tk.Widget.__init__ = _patched_widget_init
    tk.Widget.configure = _patched_widget_conf
    tk.Widget.config = _patched_widget_conf
    ttk.Notebook.add = _patched_nb_add
    tk.Wm.wm_title = _patched_wm_title
    tk.Wm.title = _patched_wm_title
