# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-06 invalidate stale automatic glyphs and bound interpreter-specific image cache.
"""BlackChpok IDE 3.0.0."""
from __future__ import annotations
from PIL import ImageTk

_CACHE: dict[tuple, ImageTk.PhotoImage] = {}

GLYPH_MAP: dict[str, str] = {
    "\uff0b": "plus", "+": "plus",
    "\u2398": "folder_open", "\U0001f4c2": "folder_open",
    "\u2913": "save", "\U0001f4be": "save",
    "\u25a4": "files", "\U0001f5c2": "files",
    "\u2315": "search", "\U0001f50d": "search",
    "\u00b1": "git", "\u2442": "git",
    "\u25eb": "database",
    "\u2726": "sparkles",
    "\u2692": "wrench",
    "\u2261": "list",
    "\u221e": "infinity",
    "\u2318": "command",
    "\u2699": "settings",
    "\u25b6": "play",
    "\u23f9": "stop", "\u25a0": "stop",
    "\u2328": "terminal",
    "\U0001f310": "globe",
    "\U0001f4f1": "phone",
    "\U0001f4df": "tablet",
    "\U0001f5a5": "desktop",
    "\u27f3": "refresh", "\u21bb": "refresh",
    "\u2197": "external",
    "\u25ce": "chat", "\u25c9": "inspect",
    "\u26a0": "alert",
    "\u22a0": "camera",
    "\u26f6": "maximize",
    "\u2715": "close", "\u00d7": "close",
    "\u25c8": "brand",
    "\u21b6": "undo",
    "\u21b7": "redo",
}

def resolve_glyph(text: str) -> tuple[str | None, str]:
    s = str(text or "").strip()
    if not s:
        return None, ""
    if s in GLYPH_MAP:
        return GLYPH_MAP[s], ""
    first = s[0]
    if first in GLYPH_MAP:
        rest = s[1:].strip()
        if len(rest) <= 10:
            return GLYPH_MAP[first], rest
    return None, s

def _rgba(hex_col: str) -> tuple[int, int, int, int]:
    c = str(hex_col or "#CBD5E1").strip().lstrip("#")
    if len(c) == 6:
        return int(c[0:2], 16), int(c[2:4], 16), int(c[4:6], 16), 255
    return 203, 213, 225, 255

# Only semantic status accents are intrinsic. Ordinary icons follow foreground.
COLOR_PALETTE = {"play": "#6DD5A2", "stop": "#F08A96", "alert": "#F2BD75",
                 "check": "#6DD5A2"}


def get_icon(name: str, color: str = "#CBD5E1", size: int = 16, *,
             palette: bool = True, master=None) -> ImageTk.PhotoImage:
    import tkinter as tk
    from .outline_icons import render_icon
    # An explicitly supplied widget always wins over Tk's default root:
    # another live interpreter (or failed teardown) may own that default.
    root = master._root() if master is not None else tk._default_root
    base_hex = COLOR_PALETTE.get(name, color) if palette else color
    if root is not None:
        try:
            rgb = root.winfo_rgb(base_hex)
            base_hex = "#%02x%02x%02x" % tuple(value // 257 for value in rgb)
        except (tk.TclError, TypeError):
            from . import theme
            base_hex = theme.FG_DIM
    # PhotoImages belong to a Tcl interpreter, not to the process.
    if type(size) is not int or not 1<=size<=256:
        raise ValueError("Icon size outside supported range")
    key=(root,name,base_hex,size)
    if root is not None and not getattr(root, "_blackchpok_icon_cache_bound", False):
        def drop_root_cache(event):
            if event.widget is root:
                for cached_key in list(_CACHE):
                    if cached_key[0] is root:
                        del _CACHE[cached_key]
        root.bind("<Destroy>", drop_root_cache, add="+")
        root._blackchpok_icon_cache_bound = True
    if key not in _CACHE:
        with render_icon(name,base_hex,size) as raster:
            _CACHE[key]=ImageTk.PhotoImage(raster,master=root)
        if len(_CACHE)>1024:
            # Widget-owned references remain valid; only evict cached entries.
            _CACHE.pop(next(iter(_CACHE)))
    return _CACHE[key]

GLYPH_MAP.update({
    "◍": "chat", "💬": "chat", "💎": "wallet", "▣": "tasks", "◫": "panel_right",
    "◧": "split", "⇄": "mcp", "↺": "refresh", "⤢": "maximize", "⟳": "refresh",
    "⏸": "pause", "▾": "chevron_down", "▸": "chevron_right", "📁": "folder_open",
    "🖥": "desktop", "📋": "tasks", "🐞": "bug",

    "\U0001f41e": "bug",
    "\u229f": "archive", "\u2442": "git", "\u21bb": "refresh", "\u21ba": "undo",
    "\u270e": "wrench", "\u2605": "sparkles", "\u2606": "sparkles",
    "\u25cd": "inspect", "\U0001f5d1": "trash", "\U0001f4ce": "paperclip", "\U0001f3a4": "mic", "\U0001f399": "mic", "\U0001f5bc": "image", "\u2713": "check", "\u2717": "close", "\u2630": "sidebar", "\u25d0": "spinner", "\u2039": "back", "\u203a": "forward", "\u25d4": "settings", "\u2191": "send", "\u232b": "clear", "\U0001f5c0": "folder_open", "\u25c9": "inspect", "\u2197": "external", "\u2b07": "save", "\u2192": "forward", "\u22ef": "list", "\U0001f5c2": "files",
    "\u25c6": "brand", "\u25c7": "brand", "\u25cb": "inspect",
})

def apply_to_tree(root, size: int = 18) -> None:
    """BlackChpok IDE 3.0.0."""
    try:
        stack = [root]
        while stack:
            w = stack.pop()
            try:
                stack.extend(w.winfo_children())
            except Exception:
                pass
            if w.winfo_class() == "Toplevel":
                continue
            cls = w.winfo_class()
            refresh = getattr(w, "refresh_icon", None)
            if callable(refresh):
                refresh()
            if cls in ("Label", "Button") and not getattr(w, "_vec_locked", False):
                try:
                    txt = str(w.cget("text") or "")
                    if not txt or w.cget("image"):
                        continue
                    gname, rest = resolve_glyph(txt.lstrip())
                    if not gname and len(txt.strip()) > 1:
                        ch = txt.strip()[0]
                        if ch in GLYPH_MAP:
                            gname, rest = GLYPH_MAP[ch], txt.strip()[1:].strip()
                    if gname:
                        is_hdr = "HeaderBar" in str(w)
                        sz = 16 if rest else (22 if is_hdr else size)
                        img = get_icon(gname, color=str(w.cget("foreground")), size=sz, palette=False, master=w)
                        w._vec_img_ref = img
                        w._vec_locked = True
                        if rest:
                            w.configure(image=img, text=" " + rest, compound="left", width=0, height=0)
                        else:
                            w.configure(image=img, text="", compound="center", width=0, height=0)
                except Exception:
                    pass
    except Exception:
        pass

_TK_HOOKED = False

def install_global_tk_hook() -> None:
    """BlackChpok IDE 3.0.0."""
    global _TK_HOOKED
    if _TK_HOOKED:
        return
    _TK_HOOKED = True
    import tkinter as _tk
    _orig_label_init = _tk.Label.__init__
    _orig_btn_init = _tk.Button.__init__
    _orig_label_cfg = _tk.Label.configure
    _orig_btn_cfg = _tk.Button.configure

    def _patch_widget(self, kw, master=None):
        if getattr(self, "_semantic_icon", False) or "text" not in kw or kw.get("image"):
            return
        txt = str(kw.get("text") or "")
        if not txt:
            if getattr(self,"_vec_locked",False):
                kw["image"]=""
                self._vec_locked=False
                self._vec_img_ref=None
            return
        gname, rest = resolve_glyph(txt.lstrip())
        if not gname and len(txt.strip()) >= 1:
            ch = txt.strip()
            if ch in GLYPH_MAP:
                gname, rest = GLYPH_MAP[ch], txt.strip()[1:].strip()
        if not gname and getattr(self,"_vec_locked",False):
            kw["image"]=""
            self._vec_locked=False
            self._vec_img_ref=None
        if gname:
            in_hdr = "headerbar" in str(self).lower()
            sz = 16 if rest else (22 if in_hdr else 18)
            img = get_icon(gname, color=kw.get("fg", kw.get("foreground", "#A5AFBC")), size=sz,
                           palette=False, master=master if master is not None else getattr(self, "master", None))
            self._vec_img_ref = img
            self._vec_locked = True
            kw["image"] = img
            kw["width"] = 0
            kw["height"] = 0
            if rest:
                kw["text"] = " " + rest
                kw["compound"] = "left"
            else:
                kw["text"] = ""
                kw["compound"] = "center"

    def _new_label_init(self, master=None, cnf={}, **kw):
        _patch_widget(self, kw, master)
        _orig_label_init(self, master, cnf, **kw)

    def _new_btn_init(self, master=None, cnf={}, **kw):
        _patch_widget(self, kw, master)
        _orig_btn_init(self, master, cnf, **kw)

    def _new_label_cfg(self, cnf=None, **kw):
        if isinstance(cnf, dict):
            kw.update(cnf)
            cnf = None
        _patch_widget(self, kw)
        return _orig_label_cfg(self, **kw) if cnf is None else _orig_label_cfg(self, cnf, **kw)

    def _new_btn_cfg(self, cnf=None, **kw):
        if isinstance(cnf, dict):
            kw.update(cnf)
            cnf = None
        _patch_widget(self, kw)
        return _orig_btn_cfg(self, **kw) if cnf is None else _orig_btn_cfg(self, cnf, **kw)

    _tk.Label.__init__ = _new_label_init
    _tk.Button.__init__ = _new_btn_init
    _tk.Label.configure = _tk.Label.config = _new_label_cfg
    _tk.Button.configure = _tk.Button.config = _new_btn_cfg
    try:
        from tkinter import ttk as _ttk
        _orig_ttk_btn_init = _ttk.Button.__init__
        def _new_ttk_btn_init(self, master=None, **kw):
            txt = str(kw.get("text") or "")
            if txt and not kw.get("image"):
                gname, rest = resolve_glyph(txt.lstrip())
                if not gname and txt.strip() and txt.strip() in GLYPH_MAP:
                    gname, rest = GLYPH_MAP[txt.strip()], txt.strip()[1:].strip()
                if gname:
                    from . import theme
                    img = get_icon(gname, color=theme.FG_DIM, size=16, palette=False, master=master)
                    self._vec_img_ref = img
                    kw["image"] = img
                    kw.pop("width", None)
                    kw["text"] = (" " + rest) if rest else ""
                    kw["compound"] = "left" if rest else "image"
            _orig_ttk_btn_init(self, master, **kw)
        _ttk.Button.__init__ = _new_ttk_btn_init
    except Exception:
        pass

def clear_cache() -> None:
    """BlackChpok IDE 3.0.0."""
    _CACHE.clear()
