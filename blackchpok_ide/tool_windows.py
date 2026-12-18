# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Discard destroyed window handles and avoid crashing on early maximize shortcuts.
"""Independent, non-modal tool windows sharing the IDE's existing panel state."""
from __future__ import annotations

import tkinter as tk

from . import theme, widgets


SPECS = {
    "hub": ("Хаб моделей", 1240, 780, 740, 490),
    "terminal": ("Термінал", 1040, 650, 620, 380),
    "tasks": ("Центр завдань", 1100, 720, 680, 460),
    "search": ("Пошук у проєкті", 1000, 650, 620, 420),
}


class ToolWindows:
    """One persistent Toplevel per tool. Closing hides, never destroys."""

    def __init__(self, owner, *, editor_provider=None, remember=True):
        self.owner = owner
        self.editor_provider = editor_provider
        self.remember = remember
        self.windows = {}
        self.panels = {}
        self.initialized = set()
        self.last = "tasks"

    def create(self, key):
        existing = self.windows.get(key)
        if existing is not None:
            try:
                if existing.winfo_exists():
                    return existing
            except tk.TclError:
                pass
            self.windows.pop(key, None)
            self.panels.pop(key, None)
            self.initialized.discard(key)
        title, _, _, min_w, min_h = SPECS[key]
        win = tk.Toplevel(self.owner)
        win.withdraw()
        win.title("BlackChpok IDE — " + title)
        win.configure(bg=theme.BG_ALT)
        win.minsize(min_w, min_h)
        win.resizable(True, True)
        # Deliberately no transient/topmost/grab: each window can be
        # moved, minimized, and used independently of the main IDE.
        win.protocol("WM_DELETE_WINDOW", lambda: self.hide(key))
        win.bind("<FocusIn>", lambda e: self._focused(key, e), add="+")
        self.windows[key] = win
        return win

    def attach(self, key, panel):
        win = self.windows[key]
        if panel.master is not win:
            raise ValueError("Tool panel must have its own window as parent")
        self.panels[key] = panel
        panel.pack(fill="both", expand=True)

    def _focused(self, key, event):
        if self.visible(key):
            self.last = key

    def _position(self, key):
        win = self.windows[key]
        _, width, height, min_w, min_h = SPECS[key]
        self.owner.update_idletasks()
        sw, sh = win.winfo_screenwidth(), win.winfo_screenheight()
        width = min(width, max(min_w, sw - 60))
        height = min(height, max(min_h, sh - 100))
        editor = self.editor_provider() if self.editor_provider else None
        if (editor is not None and editor.winfo_viewable()
                and editor.winfo_width() >= min_w + 32
                and editor.winfo_height() >= min_h + 64):
            # Default to the right-hand editor rectangle, not the chat.
            width = min(width, editor.winfo_width() - 32)
            height = min(height, editor.winfo_height() - 64)
            x = editor.winfo_rootx() + (editor.winfo_width() - width) // 2
            y = editor.winfo_rooty() + (editor.winfo_height() - height) // 2
            x, y = widgets.clamp_to_screen(win, x, y, width, height)
            win.geometry(f"{width}x{height}+{x}+{y}")
        else:
            widgets.place_window(win, width=width, height=height, center_on=self.owner)
        if self.remember:
            widgets.remember_window(win, "tool_window." + key)
        self.initialized.add(key)

    def visible(self, key):
        win = self.windows.get(key)
        try:
            return bool(win is not None and win.winfo_exists()
                        and win.state() != "withdrawn")
        except tk.TclError:
            return False

    def visible_keys(self):
        return [key for key in self.windows if self.visible(key)]

    def show(self, key):
        win = self.windows[key]
        if key not in self.initialized:
            self._position(key)
        self.last = key
        if win.state() in ("withdrawn", "iconic"):
            win.deiconify()
        win.lift()
        return win

    def hide(self, key):
        if self.visible(key):
            self.windows[key].withdraw()

    def hide_all(self):
        for key in self.visible_keys():
            self.hide(key)

    def toggle_maximized(self):
        # A shortcut can arrive before any tool panel has been constructed.
        key = self.last if self.last in self.windows else next(iter(self.windows), None)
        if key is None:
            return
        win = self.windows[key]
        try:
            if not win.winfo_exists():
                return
            win = self.show(key)
        except tk.TclError:
            return
        try:
            win.state("normal" if win.state() == "zoomed" else "zoomed")
        except tk.TclError:
            try:
                win.attributes("-zoomed", not bool(win.attributes("-zoomed")))
            except tk.TclError:
                pass
