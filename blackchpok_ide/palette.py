"""Палітра команд (Ctrl+Shift+P), швидке відкриття файлів (Ctrl+P), пошук (Ctrl+F)."""

from __future__ import annotations

import re
import tkinter as tk
from pathlib import Path
from tkinter import ttk
from typing import Callable, Optional

from . import icons, theme, widgets, workspace as ws


class Palette(tk.Toplevel):
    """Універсальне вікно з полем фільтра і списком результатів."""

    def __init__(
        self,
        master: tk.Misc,
        fonts: theme.Theme,
        title: str,
        items: list[tuple[str, str, Callable[[], None]]],
        *,
        placeholder: str = "Фільтр…",
        action_label: str = "Виконати",
        window_key: str = "",
        compact: bool = False,
    ) -> None:
        super().__init__(master)
        self.fonts = fonts
        self.items = items
        self.filtered = items[:]
        self._placeholder = placeholder
        self._action_label = action_label
        # Search and commands are ordinary nonmodal windows. Never grab
        # the entire IDE for a palette, especially while handling a click.
        existing = widgets.active_modal()
        if existing is not None:
            self.destroy()
            widgets.lift_modal(existing)
            return
        previous = getattr(master, "_active_palette", None)
        if previous is not None and previous.winfo_exists():
            previous.destroy()
        master._active_palette = self
        self.title(title)
        self.transient(master)
        self.minsize(420, 280)
        self._build(placeholder)
        width, height = (460, 340) if compact else (640, 460)
        widgets.place_window(self, width=width, height=height, center_on=master)
        if window_key:
            widgets.remember_window(self, window_key)
        self.protocol("WM_DELETE_WINDOW", self.destroy)
        self.bind("<Escape>", lambda _e: self.destroy())
        self.bind("<Destroy>", self._forget, add="+")
        self.lift()
        self._focus_job = self.after_idle(self._focus_entry)

    def _focus_entry(self) -> None:
        self._focus_job = None
        if self.winfo_viewable():
            self.entry.focus_set()

    def _forget(self, event) -> None:
        if event.widget is self and getattr(self.master, "_active_palette", None) is self:
            self.master._active_palette = None

    def destroy(self) -> None:
        job = getattr(self, "_focus_job", None)
        self._focus_job = None
        if job is not None:
            try:
                self.after_cancel(job)
            except tk.TclError:
                pass
        super().destroy()

    def _build(self, placeholder: str) -> None:
        self.configure(bg=theme.BG_INPUT)
        wrapper = tk.Frame(self, bg=theme.BORDER_SOFT, padx=1, pady=1)
        wrapper.pack(fill="both", expand=True)
        body = tk.Frame(wrapper, bg=theme.BG_INPUT)
        body.pack(fill="both", expand=True)

        tk.Label(body, text=placeholder, bg=theme.BG_INPUT, fg=theme.FG_DIM,
                 font=theme.font(10), anchor="w").pack(fill="x", padx=20, pady=(14, 0))

        field = widgets.Card(body, bg=theme.BG_EDITOR, border=theme.BORDER_SOFT, radius=10)
        field.pack(fill="x", padx=20, pady=(6, 14))
        search_icon = tk.Label(field.inner, bg=theme.BG_EDITOR, bd=0)
        search_icon._image = icons.get_icon("search", color=theme.FG_DIM, size=20, master=search_icon)
        search_icon.configure(image=search_icon._image)
        search_icon.pack(side="left", padx=(8, 6))
        self.query_var = tk.StringVar(master=self)
        self.entry = tk.Entry(field.inner, textvariable=self.query_var,
                              bg=theme.BG_EDITOR, fg=theme.FG_BRIGHT,
                              insertbackground=theme.FG_BRIGHT, relief="flat",
                              font=self.fonts.ui, width=40, bd=0,
                              highlightthickness=0)
        self.entry.pack(side="left", fill="x", expand=True, padx=(0, 8), ipady=7)
        self.entry.bind("<FocusIn>", lambda _e: field.surface.set_surface(theme.BG_EDITOR, theme.ACCENT), add="+")
        self.entry.bind("<FocusOut>", lambda _e: field.surface.set_surface(theme.BG_EDITOR, theme.BORDER_SOFT), add="+")
        self.entry.bind("<Return>", self._choose)
        self.entry.bind("<Down>", lambda _e: self._move(1))
        self.entry.bind("<Up>", lambda _e: self._move(-1))
        widgets.attach_edit_actions(self.entry)

        footer = tk.Frame(body, bg=theme.BG_INPUT)
        footer.pack(side="bottom", fill="x", padx=16, pady=(6, 12))
        self.result_count = tk.Label(footer, text="", bg=theme.BG_INPUT,
                                     fg=theme.FG_DIM, font=theme.font(9))
        self.result_count.pack(side="left")
        ttk.Button(footer, text="Скасувати", command=self.destroy).pack(side="right")
        self.choose_btn = ttk.Button(footer, text=self._action_label,
                                     command=self._choose, style="Accent.TButton")
        self.choose_btn.pack(side="right", padx=6)

        result_card = widgets.Card(body, bg=theme.BG_CARD, border=theme.BORDER_SOFT,
                                   radius=12)
        result_card.pack(fill="both", expand=True, padx=20, pady=(0, 4))
        results = result_card.inner
        scrollbar = ttk.Scrollbar(results, orient="vertical")
        scrollbar.pack(side="right", fill="y")
        self.listbox = tk.Listbox(
            results, bg=theme.BG_CARD, fg=theme.FG, selectbackground=theme.ACCENT_SOFT,
            selectforeground=theme.FG_BRIGHT, relief="flat", highlightthickness=0,
            font=theme.font(12), height=10, activestyle="none", exportselection=False,
            yscrollcommand=scrollbar.set,
        )
        self.listbox.pack(side="left", fill="both", expand=True, padx=4, pady=4)
        scrollbar.configure(command=self.listbox.yview)
        self.listbox.bind("<Double-1>", self._choose)
        self.listbox.bind("<Return>", self._choose)
        self.empty_label = tk.Label(results, text="Нічого не знайдено",
                                    bg=theme.BG_CARD, fg=theme.FG_DIM,
                                    font=self.fonts.ui)
        self.query_var.trace_add("write", self._on_query_changed)
        self._render()

    def _render(self, query: str = "") -> None:
        query = query.strip().lower()
        if query:
            tokens = query.split()
            self.filtered = [
                item for item in self.items
                if all(token in (item[0] + " " + item[1]).lower() for token in tokens)
            ]
        else:
            self.filtered = self.items[:]
        self.listbox.delete(0, "end")
        for label, hint, _action in self.filtered[:200]:
            text = f"{label}" + (f"    {hint}" if hint else "")
            self.listbox.insert("end", text)
        count = len(self.filtered)
        self.result_count.configure(text=(f"Показано 200 із {count}" if count > 200
                                          else f"Знайдено: {count}"))
        self.choose_btn.state(["!disabled"] if self.filtered else ["disabled"])
        if self.filtered:
            self.empty_label.place_forget()
            self.listbox.selection_set(0)
            self.listbox.activate(0)
        else:
            self.empty_label.place(relx=0.5, rely=0.5, anchor="center")

    def _on_query_changed(self, *_args) -> None:
        self._render(self.query_var.get())

    def _move(self, step: int) -> str:
        if not self.filtered:
            return "break"
        current = self.listbox.curselection()
        index = (current[0] if current else 0) + step
        index = max(0, min(self.listbox.size() - 1, index))
        self.listbox.selection_clear(0, "end")
        self.listbox.selection_set(index)
        self.listbox.activate(index)
        self.listbox.see(index)
        return "break"

    def _choose(self, _event=None) -> str:
        if not self.filtered:
            return "break"
        selection = self.listbox.curselection()
        index = selection[0] if selection else 0
        _label, _hint, action = self.filtered[index]
        owner = self.master
        self.destroy()
        owner.after_idle(action)
        return "break"


class SearchDialog(tk.Toplevel):
    """Діалог пошуку/заміни в поточному файлі."""

    def __init__(self, master: tk.Misc, fonts: theme.Theme, editor) -> None:
        super().__init__(master)
        self.fonts = fonts
        self.editor = editor
        self.title("Пошук у файлі")
        self.configure(bg=theme.BG_INPUT)
        self.resizable(True, False)
        self.transient(master)
        existing = widgets.active_modal()
        if existing is not None:
            self.destroy()
            widgets.lift_modal(existing)
            return
        previous = getattr(master, "_active_search_dialog", None)
        if previous is not None and previous.winfo_exists():
            previous.destroy()
        master._active_search_dialog = self
        self.bind("<Destroy>", self._forget, add="+")
        self._build()
        self.bind("<Escape>", lambda _e: self.destroy())
        self.protocol("WM_DELETE_WINDOW", self.destroy)
        self.find_entry.bind("<Return>", lambda _e: (self.find_next(), "break")[1])
        self.find_entry.bind("<Shift-Return>", lambda _e: (self.find_prev(), "break")[1])
        self.replace_entry.bind("<Return>", lambda _e: (self.replace_one(), "break")[1])
        widgets.place_window(self, width=max(480, self.winfo_reqwidth()), center_on=master)
        self.minsize(460, self.winfo_reqheight())
        self.lift()

    def _forget(self, event) -> None:
        if event.widget is self and getattr(self.master, "_active_search_dialog", None) is self:
            self.master._active_search_dialog = None

    def _build(self) -> None:
        frame = tk.Frame(self, bg=theme.BG_INPUT, padx=16, pady=14)
        frame.pack(fill="both", expand=True)
        frame.columnconfigure(0, weight=1)
        tk.Label(frame, text="Пошук і заміна", bg=theme.BG_INPUT,
                 fg=theme.FG_BRIGHT, font=theme.font(12, "bold"),
                 anchor="w").grid(row=0, column=0, sticky="ew", pady=(0, 8))

        self.find_var = tk.StringVar(master=self)
        self.case_var = tk.BooleanVar(master=self, value=False)
        self.regex_var = tk.BooleanVar(master=self, value=False)

        def field(label, row, variable=None):
            tk.Label(frame, text=label, bg=theme.BG_INPUT, fg=theme.FG_DIM,
                     font=self.fonts.ui_small, anchor="w").grid(row=row, column=0, sticky="ew")
            entry = tk.Entry(frame, bg=theme.BG_EDITOR, fg=theme.FG,
                             insertbackground=theme.FG_BRIGHT, relief="flat",
                             font=self.fonts.ui, width=30, highlightthickness=1,
                             highlightbackground=theme.BORDER, highlightcolor=theme.ACCENT)
            if variable is not None:
                entry.configure(textvariable=variable)
            entry.grid(row=row + 1, column=0, sticky="ew", pady=(4, 10), ipady=6)
            widgets.attach_edit_actions(entry)
            return entry

        self.find_entry = field("Знайти", 1, self.find_var)
        self.replace_entry = field("Замінити на", 3)
        options = tk.Frame(frame, bg=theme.BG_INPUT)
        options.grid(row=5, column=0, sticky="ew")
        ttk.Checkbutton(options, text="Врахувати регістр", variable=self.case_var
                        ).pack(side="left", padx=(0, 12))
        ttk.Checkbutton(options, text="Regex", variable=self.regex_var
                        ).pack(side="left")

        actions = tk.Frame(frame, bg=theme.BG_INPUT)
        actions.grid(row=6, column=0, sticky="ew", pady=(12, 4))
        self.prev_btn = ttk.Button(actions, text="← Назад", command=self.find_prev)
        self.next_btn = ttk.Button(actions, text="Далі →", command=self.find_next)
        self.replace_btn = ttk.Button(actions, text="Замінити", command=self.replace_one)
        self.replace_all_btn = ttk.Button(actions, text="Замінити все", style="Accent.TButton",
                                          command=self.replace_all)
        for button in (self.prev_btn, self.next_btn, self.replace_btn, self.replace_all_btn):
            button.pack(side="left", padx=(0, 5), fill="x", expand=True)
        footer = tk.Frame(frame, bg=theme.BG_INPUT)
        footer.grid(row=7, column=0, sticky="ew", pady=(6, 0))
        self.info = tk.Label(footer, text="", bg=theme.BG_INPUT,
                             fg=theme.FG_DIM, font=self.fonts.ui_small, anchor="w")
        self.info.pack(side="left", fill="x", expand=True)
        ttk.Button(footer, text="Закрити", command=self.destroy).pack(side="right")
        for variable in (self.find_var, self.case_var, self.regex_var):
            variable.trace_add("write", lambda *_args: self._live_highlight())
        self._live_highlight()
        self.find_entry.focus_set()

    def _search_options(self) -> tuple[str, bool, bool]:
        # Ім'я НЕ ``_options``: це внутрішній метод tkinter (``Misc._options``),
        # і перекриття його з іншою сигнатурою валить створення діалогу з
        # ``TypeError: SearchDialog._options() takes 1 positional argument``.
        # Tcl write traces run before the Entry synchronizes its display.
        # Read the authoritative variable, not the possibly stale widget text.
        return self.find_var.get(), self.regex_var.get(), self.case_var.get()

    def _live_highlight(self) -> None:
        needle, regex, case = self._search_options()
        for button in (self.prev_btn, self.next_btn, self.replace_btn, self.replace_all_btn):
            button.state(["!disabled"] if needle and self.editor else ["disabled"])
        if not self.editor:
            return
        try:
            count = self.editor.highlight_all_matches(needle, regex=regex, case=case)
            self.info.configure(text=f"Збігів: {count}" if needle else "Введіть текст для пошуку")
        except (tk.TclError, ValueError, re.error) as exc:
            for button in (self.prev_btn, self.next_btn, self.replace_btn, self.replace_all_btn):
                button.state(["disabled"])
            self.info.configure(text=f"Помилка пошуку: {exc}")

    def find_next(self) -> None:
        needle, regex, case = self._search_options()
        if not needle or not self.editor:
            return
        try:
            found = self.editor.search(needle, regex=regex, case=case)
        except (tk.TclError, re.error) as exc:
            self.info.configure(text=f"Помилка пошуку: {exc}")
            return
        self._live_highlight()
        if not found:
            self.info.configure(text="Збігів немає")

    def find_prev(self) -> None:
        needle, regex, case = self._search_options()
        if not needle or not self.editor:
            return
        try:
            found = self.editor.search(needle, backwards=True, regex=regex, case=case)
        except (tk.TclError, re.error) as exc:
            self.info.configure(text=f"Помилка пошуку: {exc}")
            return
        self._live_highlight()
        if not found:
            self.info.configure(text="Збігів немає")

    def replace_one(self) -> None:
        if not self.editor:
            return
        selected = self.editor.selected_text()
        needle, regex, case = self._search_options()
        if not needle:
            return
        replacement = self.replace_entry.get()
        if selected:
            try:
                if regex:
                    match = re.fullmatch(needle, selected, 0 if case else re.IGNORECASE)
                    matches = match is not None
                    if match is not None:
                        replacement = match.expand(replacement)
                else:
                    matches = selected == needle if case else selected.casefold() == needle.casefold()
                if matches:
                    self.editor.text.delete("sel.first", "sel.last")
                    self.editor.text.insert("insert", replacement)
            except (re.error, tk.TclError, IndexError) as exc:
                self.info.configure(text=f"Помилка заміни: {exc}")
                return
        self.find_next()

    def replace_all(self) -> None:
        if not self.editor:
            return
        needle, regex, case = self._search_options()
        replacement = self.replace_entry.get()
        if not needle:
            return
        content = self.editor.get_text()
        if regex:
            flags = 0 if case else re.IGNORECASE
            try:
                updated, count = re.subn(needle, replacement, content, flags=flags)
            except (re.error, IndexError) as exc:
                self.info.configure(text=f"Regex: {exc}")
                return
        else:
            if case:
                count = content.count(needle)
                updated = content.replace(needle, replacement)
            else:
                count = len(re.findall(re.escape(needle), content, re.IGNORECASE))
                updated = re.sub(re.escape(needle), replacement.replace("\\", "\\\\"), content, flags=re.IGNORECASE)
        self.editor.set_text(updated)
        self.info.configure(text=f"Замінено: {count}")


class ProjectSearch(ttk.Frame):
    """Результати пошуку по проєкту (нижня панель)."""

    def __init__(self, master: tk.Misc, fonts: theme.Theme, root_provider: Callable[[], Optional[Path]]) -> None:
        super().__init__(master, style="Panel.TFrame")
        self.fonts = fonts
        self.root_provider = root_provider
        self.on_open: Optional[Callable[[Path, int], None]] = None
        self._hits: list[ws.FileHit] = []
        self._build()

    def _build(self) -> None:
        self.columnconfigure(0, weight=1)
        self.rowconfigure(1, weight=1)

        bar = ttk.Frame(self, style="Panel.TFrame")
        bar.grid(row=0, column=0, columnspan=2, sticky="ew", padx=12, pady=(8, 6))
        bar.columnconfigure(1, weight=1)

        ttk.Label(bar, text="Запит", style="Panel.TLabel").grid(row=0, column=0, sticky="w")
        ttk.Label(bar, text="Маска файлів", style="Panel.TLabel").grid(row=0, column=2, sticky="w", padx=6)

        self.query_entry = tk.Entry(bar, bg=theme.BG_INPUT, fg=theme.FG, insertbackground=theme.FG_BRIGHT,
                                    relief="flat", font=self.fonts.mono_small, width=28)
        self.query_entry.grid(row=0, column=1, sticky="ew", padx=6, ipady=3)
        self.query_entry.bind("<Return>", lambda _e: self.run_search())

        self.glob_entry = tk.Entry(bar, bg=theme.BG_INPUT, fg=theme.FG, insertbackground=theme.FG_BRIGHT,
                                   relief="flat", font=self.fonts.mono_small, width=14)
        self.glob_entry.grid(row=0, column=3, padx=4, ipady=3)
        self.glob_entry.bind("<Return>", lambda _e: self.run_search())

        self.regex_var = tk.BooleanVar(value=False)
        regex_check = ttk.Checkbutton(bar, text="Regex", variable=self.regex_var,
                                      style="Panel.TCheckbutton")
        regex_check.grid(row=0, column=4, padx=4)
        widgets.Tip(regex_check,
                    "Шукати за регулярним виразом Python, а не за звичайним текстом")

        find_btn = ttk.Button(bar, text="Знайти", style="Accent.TButton",
                              command=self.run_search)
        find_btn.grid(row=0, column=5, padx=(4, 0))
        widgets.Tip(find_btn,
                    "Знайти збіги в усіх файлах проєкту (Enter у полі запиту). "
                    "Подвійний клік у результаті відкриває файл на цьому рядку")

        self.results = ttk.Treeview(self, columns=("file", "line", "text"), show="headings", height=6)
        self.results.heading("file", text="Файл")
        self.results.heading("line", text="Рядок")
        self.results.heading("text", text="Текст")
        self.results.column("file", width=220, stretch=False)
        self.results.column("line", width=60, stretch=False, anchor="e")
        self.results.column("text", width=800, stretch=True)
        self.results.grid(row=1, column=0, sticky="nsew", padx=(8, 0))
        self.results.bind("<Double-1>", self._open_selected)
        self.results.bind("<Return>", self._open_selected)

        scroll = ttk.Scrollbar(self, orient="vertical", command=self.results.yview)
        scroll.grid(row=1, column=1, sticky="ns")
        horizontal = ttk.Scrollbar(self, orient="horizontal", command=self.results.xview)
        horizontal.grid(row=2, column=0, sticky="ew", padx=(8, 0))
        self.results.configure(yscrollcommand=scroll.set, xscrollcommand=horizontal.set)

        self.summary = ttk.Label(self, text="", style="Panel.TLabel")
        self.summary.grid(row=3, column=0, sticky="w", padx=12, pady=4)
        for entry in (self.query_entry, self.glob_entry):
            widgets.attach_edit_actions(entry)

    def run_search(self) -> None:
        needle = (self.query_entry.get() or "").strip()
        if not needle:
            self.query_entry.focus_set()
            return
        self.search_for(needle)

    def search_for(self, needle: str) -> None:
        root = self.root_provider()
        if not needle:
            return
        self._hits = []
        self.results.delete(*self.results.get_children(""))
        if not root:
            self.summary.configure(text="Спершу вибери теку проєкту — шукати ніде.")
            return
        try:
            hits = ws.search_text(root, needle, glob=self.glob_entry.get().strip(),
                                  regex=self.regex_var.get())
        except ws.WorkspaceError as exc:
            self.summary.configure(text=str(exc))
            return
        self._hits = hits
        for hit in hits:
            self.results.insert("", "end", values=(
                ws.relative_to_root(root, hit.path), hit.line, hit.text,
            ))
        self.summary.configure(text=f"Знайдено {len(hits)} збігів за «{needle}»")

    def _open_selected(self, _event=None) -> None:
        selection = self.results.selection()
        if not selection or not self.on_open:
            return
        index = self.results.index(selection[0])
        hit = self._hits[index]
        self.on_open(hit.path, hit.line)
