"""Панель «Автономний режим»: статус, план, черга задач і журнал дій.

    ┌──────────────────────────────────────────────────────────┐
    │ АВТОНОМНИЙ РЕЖИМ                        ● працює         │
    │ ┌──────────────────────────────────────────────────────┐ │
    │ │ 🗂 blackchpock_ai        [■ Зупинити]  [▶ Старт]     │ │
    │ │ Зараз: рефакторю обробку помилок у auth.py · 12 с    │ │
    │ └──────────────────────────────────────────────────────┘ │
    │ ПЛАН                                                     │
    │   ◆ зараз  Розібрати позначку TODO у main.py:41          │
    │   · далі   Додати тести для chat_store.py                │
    │ ЧЕРГА ЗАВДАЧ                    4 (моїх 1 · агента 3)    │
    │   ● ● моя задача — виправити баг у login       [×]      │
    │   ○ агент — прогнати тести                              │
    │ [поле: своя задача…]                              [＋]   │
    │ ЖУРНАЛ ДІЙ                                               │
    │   12:04:01  Автономний режим увімкнено   …               │
    └──────────────────────────────────────────────────────────┘

Панель нічого не вирішує сама: усі рішення живе в
:class:`blackchpok_ide.autonomous.AutonomousEngine`, а панель показує його
стан і передає дії назад у вікно IDE. Це дозволяє перевіряти логіку
тестами без ``mainloop``.
"""

from __future__ import annotations

import tkinter as tk
import time
import datetime
from typing import Callable, Optional

from . import theme, widgets, i18n
from . import autonomous as auto
from .autonomous import (
    KIND_ANALYSIS,
    KIND_CODE,
    KIND_RESEARCH,
    KIND_VERIFY,
    STATE_OFF,
    STATE_RUNNING,
    STATE_STOPPING,
)
from .queue_engine import ORIGIN_USER

#: Іконка й підпис для кожного виду робіт.
KIND_VIEWS = {
    KIND_ANALYSIS: ("◔", "аналіз"),
    KIND_CODE: ("✎", "код"),
    KIND_RESEARCH: ("⌕", "пошук"),
    KIND_VERIFY: ("✓", "перевірка"),
}

#: Кольори станів режиму.
STATE_COLOURS = {
    STATE_RUNNING: theme.SUCCESS,
    STATE_STOPPING: theme.WARN,
    STATE_OFF: theme.FG_FAINT,
}


def migration_duration(seconds):
    seconds = max(0, int(seconds))
    hours, seconds = divmod(seconds, 3600)
    minutes, seconds = divmod(seconds, 60)
    return f"{hours:02d}:{minutes:02d}:{seconds:02d}"


class MigrationProgress(tk.Frame):
    def __init__(self, master):
        super().__init__(master, bg=theme.BG_CARD)
        self.columnconfigure(0, weight=1)
        def label(row, col, colour, size):
            widget = tk.Label(self, bg=theme.BG_CARD, fg=colour, font=theme.font(size),
                              anchor="w", justify="left")
            widget.grid(row=row, column=col, columnspan=2 if row else 1, sticky="ew")
            return widget
        self.title = label(0, 0, theme.FG_BRIGHT, 9)
        self.percent = label(0, 1, theme.SUCCESS, 10)
        track = tk.Frame(self, height=7, bg=theme.BORDER)
        track.grid(row=1, column=0, columnspan=2, sticky="ew", pady=6)
        self.fill = tk.Frame(track, bg=theme.SUCCESS)
        self.current = label(2, 0, theme.FG, 9)
        self.title.configure(font=theme.font(10, "bold"))
        self.percent.configure(font=theme.font(12, "bold"))
        self.current.configure(fg=theme.ACCENT)
        self.band = tk.Frame(self, bg=theme.BG_CARD)
        self.band.grid(row=3, column=0, columnspan=2, sticky="ew", pady=5)
        self.metrics = {}
        for key, colour in (("drafts", theme.ACCENT), ("ai_compiled", theme.SUCCESS),
                            ("ai_compile_failed", theme.ERROR), ("ai_compile_blocked", theme.WARN),
                            ("quality_functional_passed", theme.PURPLE), ("integrated_modules", theme.SUCCESS)):
            tile = tk.Frame(self.band, bg=theme.BG_ALT, pady=3)
            value = tk.Label(tile, bg=theme.BG_ALT, fg=colour, font=theme.font(12, "bold"))
            value.pack()
            tk.Label(tile, text=i18n.tr("rust.metric." + key), bg=theme.BG_ALT,
                     fg=theme.FG_DIM, font=theme.font(8)).pack()
            self.metrics[key] = value
        self.columns = 0
        self.more = tk.Button(self, command=self._toggle, bg=theme.BG_CARD, fg=theme.ACCENT,
                              text="▸ " + i18n.tr("rust.more"), relief="flat", font=theme.font(8))
        self.integration = label(4, 0, theme.FG_DIM, 9)
        self.clock = label(5, 0, theme.ACCENT, 9)
        self.more.grid(row=6, column=0, sticky="w")
        self.stats = label(7, 0, theme.FG_DIM, 8)
        self.stats.grid_remove()
        self.staging_path = ""
        self.copy_staging = tk.Button(self, text=i18n.tr("rust.copy_staging"),
                                      command=self._copy_staging, bg=theme.BG_CARD,
                                      fg=theme.FG, relief="flat", font=theme.font(8))
        self.copy_staging.grid(row=8, column=0, columnspan=2, sticky="ew")
        self.copy_staging.grid_remove()
        self.bind("<Configure>", self._resize)
        self.display(None)

    def _toggle(self):
        opened = not self.stats.winfo_manager()
        for widget in (self.stats, self.copy_staging):
            widget.grid() if opened else widget.grid_remove()
        self.more.configure(text=("▾ " if opened else "▸ ") + i18n.tr("rust.more"))

    def _copy_staging(self):
        if self.staging_path:
            self.clipboard_clear()
            self.clipboard_append(self.staging_path)

    def _resize(self, event):
        minimum = max(v.master.winfo_reqwidth() for v in self.metrics.values()) + 6
        columns = next(n for n in (6, 3, 2, 1) if n == 1 or event.width >= n * minimum)
        if columns != self.columns:
            self.columns = columns
            for i, value in enumerate(self.metrics.values()):
                self.band.columnconfigure(i, weight=int(i < columns), uniform="metrics" if i < columns else "")
                value.master.grid(row=i//columns, column=i%columns, sticky="ew", padx=2, pady=2)
        for widget in (self.current, self.stats, self.integration, self.clock):
            widget.configure(wraplength=max(100, event.width - 6))

    def display(self, data):
        known = bool(data and data["total"])
        timing = data or {}
        clock = ""
        if "session_seconds" in timing:
            clock = i18n.tr("rust.session_clock", elapsed=migration_duration(timing["session_seconds"]))
            if "work_seconds" in timing:
                clock += " · " + i18n.tr("rust.work_clock", elapsed=migration_duration(timing["work_seconds"]))
        self.clock.configure(text=clock)
        for key, value in self.metrics.items():
            value.configure(text=str((data or {}).get(key, "—")))
        self.title.configure(text=i18n.tr("rust.queue", **data) if known else "Rust")
        fraction = data["done"] / data["total"] if known else 0
        self.percent.configure(text=f"{fraction:.1%}" if known else "—")
        self.fill.place(x=0, y=0, relheight=1, relwidth=fraction)
        integrated = (data or {}).get("integrated_modules")
        if known and type(integrated) is int:
            line = i18n.tr("rust.integrated_modules", count=integrated, total=data["total"])
            self.integration.configure(text=line + f" ({integrated / data['total']:.1%})")
        else:
            self.integration.configure(text="")
        waiting = known and data["done"] == data["total"]
        pending = known and data.get("metadata_remaining", 0) > 0
        idle_key = ("rust.repair_wait" if waiting and (data.get("failed") or pending)
                    else ("rust.stage_wait" if waiting and "sweep_round" in data
                          else ("rust.wait" if waiting else "rust.prepare")))
        self.current.configure(text=(data or {}).get("current") or i18n.tr(idle_key))
        summary = i18n.tr("rust.stats", **data) if known else ""
        if known and "ai_compiled" in data:
            if "sweep_round" in data:
                summary += "\n" + i18n.tr("rust.sweep_stats", **data)
            count = data.get("work_completed", 0)
            if type(count) is int and count > 0:
                summary += "\n" + i18n.tr("rust.work_stats", count=count,
                    last=migration_duration(data.get("work_last_seconds", 0)),
                    average=migration_duration(data.get("work_total_seconds", 0) / count))
            summary += "\n" + i18n.tr("rust.compile_stats", **data)
            if "cargo_profile_available" in data:
                summary += "\n" + i18n.tr("rust.cargo_ready" if data["cargo_profile_available"] else "rust.cargo_missing")
            if "verified_cargo_checked" in data:
                summary += "\n" + i18n.tr("rust.dependency_stats",
                    cargo=data["verified_cargo_checked"], transpiled=data.get("verified_transpiled", 0))
            if "verified_cargo_eligible" in data:
                summary += "\n" + i18n.tr("rust.cargo_outcomes",
                    eligible=data["verified_cargo_eligible"],
                    failed=data.get("verified_cargo_failed", 0),
                    blocked=data.get("verified_cargo_blocked", 0),
                    cancelled=data.get("verified_cargo_cancelled", 0))
            if "integrated_modules" in data:
                summary += "\n" + i18n.tr("rust.integrated_modules", count=data["integrated_modules"], total=data["total"])
            if "quality_locked" in data:
                summary += "\n" + i18n.tr("rust.quality_stats", **data)
            if "context_rag_hits" in data:
                summary += "\n" + i18n.tr("rust.migration_context",
                    rag=data.get("context_rag_hits", 0), deps=data.get("context_dependency_hits", 0),
                    recall=data.get("context_memory_hits", 0), stored=data.get("memory_records", 0),
                    remembered=data.get("memory_recalled", 0))
                summary += "\n" + i18n.tr("rust.web_reference_stats", count=data.get("context_web_hits", 0))
            summary += "\n" + i18n.tr("rust.point_stats", count=data.get("point_repairs", 0),
                                         blocked=data.get("isolation_blocked", 0))
            if "machine_repairs" in data:
                summary += "\n" + i18n.tr("rust.repair_outcomes",
                    machine=data["machine_repairs"], partial=data.get("partial_repairs", 0),
                    stalled=data.get("stalled_repairs", 0))
        self.staging_path = (data or {}).get("staging_path", "")
        self.copy_staging.configure(state="normal" if self.staging_path else "disabled")
        if known and self.staging_path:
            checked = time.strftime("%H:%M:%S", time.localtime(data["artifact_checked_at"]))
            summary += "\n" + i18n.tr("rust.artifact_stats", checked=checked, **data)
            summary += "\n" + self.staging_path
        self.stats.configure(text=summary)


class MigrationModels(tk.Frame):
    """Fixed set of live rows, plus a bounded event history; no UI-thread file reads."""
    def __init__(self, master):
        super().__init__(master, bg=theme.BG_ALT)
        self.columnconfigure(0, weight=1)
        tk.Label(self, text=i18n.tr("rust.models"), bg=theme.BG_ALT, fg=theme.FG_FAINT,
                 font=theme.font(8, "bold"), anchor="w").grid(row=0, column=0, sticky="ew", pady=(4, 3))
        self.rows = {}
        self.briefs = {}
        self.pulses = {}
        self.speed_labels = {}
        self.timer = None
        self.bind("<Unmap>", self._pause)
        self.bind("<Map>", self._animate)
        self.group_headers = [tk.Label(self, bg=theme.BG_ALT, fg=theme.FG_FAINT,
                                     font=theme.font(8, "bold"), anchor="w")
                              for _ in range(4)]
        self.history = tk.Label(self, bg=theme.BG_ALT, fg=theme.FG_DIM, font=theme.font(8),
                                anchor="w", justify="left", wraplength=240)
        self.log_path = ""
        self.api_window = None
        self.api_signature = None
        self.log_window = None
        self.open_log_button = tk.Button(self, text=i18n.tr("rust.model.open_log"), command=self._open_log,
                                  bg=theme.BG_CARD, fg=theme.FG, relief="flat", font=theme.font(8))
        self.activity_window = None
        self.activity_snapshot = {}
        self.activity_signature = None
        self.activity_button = tk.Button(self, text=i18n.tr("rust.activity.open"),
                                        command=self._open_activity, bg=theme.BG_CARD,
                                        fg=theme.FG, relief="flat", font=theme.font(9))
        self.group_signature = None
        self.bind("<Configure>", self._resize)
        self._arrange({})

    def _pause(self, event=None):
        if self.timer is not None:
            self.after_cancel(self.timer)
            self.timer = None

    def _animate(self, event=None):
        self._pause()
        if not self.pulses or not self.winfo_ismapped():
            return
        radius = (2, 3, 4, 5, 4, 3)[int(time.monotonic()*6) % 6]
        for dot in self.pulses.values():
            dot.coords("pulse", 7-radius, 7-radius, 7+radius, 7+radius)
        for label, row in self.speed_labels.values():
            if row:
                self._speed(label, row)
        self.timer = self.after(165, self._animate)

    @staticmethod
    def _speed(label, row):
        from .migration_monitor import live_speeds
        rates = live_speeds(row, time.time())
        if not rates:
            label.grid_remove()
            return False
        text = "\n".join((model + "  " if model and len(rates) > 1 else "") +
                         i18n.tr("rust.live_speed", speed=f"{rate:.1f}") for model, rate in rates)
        if label.cget("text") != text:
            label.configure(text=text)
        if not label.winfo_manager():
            label.grid()
        return True

    def _arrange(self, snapshot):
        from .migration_monitor import model_groups
        groups = model_groups(snapshot)
        if groups == self.group_signature:
            return
        self.group_signature = groups
        wanted = {route for group in groups for route in group}
        for route in list(self.rows):
            if route not in wanted:
                self.briefs.pop(route, None)
                self.pulses.pop(route, None)
                self.speed_labels.pop(route, None)
                self.rows.pop(route)[0].master.destroy()
        index = 1
        for group_no, group in enumerate(groups):
            header = self.group_headers[group_no]
            header.configure(text=i18n.tr(("rust.group.discovery", "rust.group.local",
                                          "rust.group.cloud", "rust.group.review")[group_no]))
            if not group:
                header.grid_remove()
                continue
            header.grid(row=index, column=0, sticky="ew", pady=(7, 3))
            index += 1
            for route in group:
                if route not in self.rows:
                    box = tk.Frame(self, bg=theme.BG_CARD)
                    box.columnconfigure(1, weight=1)
                    dot = tk.Canvas(box, width=14, height=14, bg=theme.BG_CARD, highlightthickness=0)
                    dot.create_oval(4, 4, 10, 10, tags="pulse", outline="")
                    dot.grid(row=0, column=0, padx=(5, 1))
                    name = tk.Label(box, text=route, bg=theme.BG_CARD, fg=theme.FG_BRIGHT,
                                    font=theme.font(9, "bold"), anchor="w", justify="left",
                                    wraplength=max(100, self.winfo_width()-66), cursor="hand2")
                    name.grid(row=0, column=1, sticky="ew", pady=(3, 0))
                    name.bind("<Button-1>", lambda event, route=route: self._open_activity(route))
                    detail = tk.Label(box, bg=theme.BG_CARD, fg=theme.FG_DIM, font=theme.font(8),
                                      anchor="w", justify="left", wraplength=max(100, self.winfo_width()-16))
                    brief = tk.Label(box, bg=theme.BG_CARD, fg=theme.FG, font=theme.font(8),
                                     anchor="w", justify="left", wraplength=max(100, self.winfo_width()-44))
                    brief.grid(row=1, column=1, columnspan=2, sticky="ew", pady=(0, 4))
                    speed = tk.Label(box, bg=theme.BG_CARD, fg=theme.SUCCESS, anchor="w",
                                     justify="left", font=theme.font(9, "bold"))
                    speed.grid(row=0, column=2, sticky="e", pady=(3, 0), padx=4)
                    speed.grid_remove()
                    self.speed_labels[route] = (speed, None)
                    detail.grid(row=2, column=0, columnspan=4, sticky="ew", padx=6, pady=(0, 5))
                    detail.grid_remove()
                    toggle = tk.Button(box, text="▸", bg=theme.BG_CARD, fg=theme.ACCENT,
                                       relief="flat", cursor="hand2", font=theme.font(10))
                    toggle.configure(command=lambda d=detail, b=toggle: self._expand(d, b))
                    toggle.grid(row=0, column=3, rowspan=2, padx=3)
                    if route == "discovery":
                        self.api_list_button = tk.Button(box, text=i18n.tr("rust.api_controls"),
                            bg=theme.BG_CARD, fg=theme.ACCENT, relief="flat", cursor="hand2",
                            font=theme.font(8), command=self._toggle_api_list)
                        self.api_list_button.grid(row=4, column=0, columnspan=4, sticky="ew")
                    if route != "local":
                        copy_address = tk.Button(box, text=i18n.tr("rust.copy_api_addresses" if route == "discovery" else "rust.copy_api_address"),
                            bg=theme.BG_CARD, fg=theme.ACCENT, relief="flat", cursor="hand2", font=theme.font(8),
                            command=lambda value=route: self._copy_api(value, addresses_only=True))
                        copy_address.grid(row=3, column=0, columnspan=2, sticky="ew", padx=3)
                        copy_data = tk.Button(box, text=i18n.tr("rust.copy_api_data"),
                            bg=theme.BG_CARD, fg=theme.ACCENT, relief="flat", cursor="hand2", font=theme.font(8),
                            command=lambda value=route: self._copy_api(value))
                        copy_data.grid(row=3, column=2, columnspan=2, sticky="ew", padx=3)
                    brief.bind("<Button-1>", lambda event, b=toggle: b.invoke())
                    self.briefs[route] = (brief, dot)
                    self.rows[route] = (name, detail)
                self.rows[route][0].master.grid(row=index, column=0, sticky="ew", pady=(0, 3))
                index += 1
        self.activity_button.grid(row=index, column=0, sticky="ew", pady=(3, 4))
        self.history.grid(row=index+1, column=0, sticky="ew", pady=(4, 2))
        self.open_log_button.grid(row=index+2, column=0, sticky="ew", pady=(3, 2))
        if self.activity_window is not None and self.activity_window.winfo_exists():
            menu = self.activity_menu["menu"]
            menu.delete(0, "end")
            for route in self.rows:
                menu.add_command(label=route, command=lambda value=route: (self.activity_route.set(value),
                                                                          self._refresh_activity()))
            if self.activity_route.get() not in self.rows:
                self.activity_route.set("discovery")

    @staticmethod
    def _expand(detail, button):
        opened = not detail.winfo_manager()
        detail.grid() if opened else detail.grid_remove()
        button.configure(text="▾" if opened else "▸")

    def _open_activity(self, route=None):
        routes = tuple(self.rows)
        if self.activity_window is not None and self.activity_window.winfo_exists():
            if route in routes:
                self.activity_route.set(route)
            self.activity_window.deiconify()
            self.activity_window.lift()
            self._refresh_activity()
            return
        window = tk.Toplevel(self)
        self.activity_window = window
        window.title("AI Live Activity")
        window.geometry("850x550")
        window.configure(bg=theme.BG_ALT)
        window.columnconfigure(0, weight=1)
        window.rowconfigure(2, weight=1)
        header = tk.Frame(window, bg=theme.BG_ALT)
        header.grid(row=0, column=0, columnspan=2, sticky="ew", padx=8, pady=8)
        self.activity_route = tk.StringVar(master=window, value=route if route in routes else "discovery")
        self.activity_menu = tk.OptionMenu(header, self.activity_route, *routes,
                                          command=lambda _: self._refresh_activity())
        self.activity_menu.pack(side="left")
        self.activity_follow = tk.BooleanVar(master=window, value=True)
        tk.Checkbutton(header, text=i18n.tr("rust.activity.follow"), variable=self.activity_follow,
                       bg=theme.BG_ALT, fg=theme.FG, selectcolor=theme.BG_CARD,
                       command=self._refresh_activity).pack(side="left", padx=12)
        tk.Label(window, text=i18n.tr("rust.activity.notice"), anchor="w", justify="left",
                 wraplength=680, bg=theme.BG_ALT, fg=theme.FG_DIM).grid(row=1, column=0, columnspan=2, sticky="ew", padx=8)
        self.activity_textbox = tk.Text(window, wrap="word", bg=theme.BG_CARD, fg=theme.FG,
                                       font=theme.font(10), state="disabled")
        scrollbar = tk.Scrollbar(window, command=self.activity_textbox.yview)
        self.activity_textbox.configure(yscrollcommand=scrollbar.set)
        self.activity_textbox.grid(row=2, column=0, sticky="nsew", padx=(8, 0), pady=8)
        scrollbar.grid(row=2, column=1, sticky="ns", padx=(0, 8), pady=8)
        self.activity_signature = None
        window.protocol("WM_DELETE_WINDOW", self._close_activity)
        self._refresh_activity()

    def _close_activity(self):
        if self.activity_window is not None:
            self.activity_window.destroy()
            self.activity_window = None
        self.activity_signature = None

    def _refresh_activity(self):
        if self.activity_window is None or not self.activity_window.winfo_exists():
            return
        from .migration_monitor import activity_text
        route = self.activity_route.get()
        events = self.activity_snapshot.get(route, [])
        follow = self.activity_follow.get()
        signature = (route, events, follow)
        if signature == self.activity_signature:
            return
        self.activity_signature = signature
        box = self.activity_textbox
        position = box.yview()[0]
        box.configure(state="normal")
        box.delete("1.0", "end")
        box.insert("1.0", activity_text(events, i18n.tr("rust.activity.empty")))
        box.configure(state="disabled")
        if follow:
            box.see("end")
        else:
            box.yview_moveto(position)

    def _resize(self, event):
        width = max(100, event.width - 16)
        for name, detail in self.rows.values():
            name.configure(wraplength=max(100, width-50))
            detail.configure(wraplength=width)
        for brief, _ in self.briefs.values():
            brief.configure(wraplength=max(100, width-50))
        self.history.configure(wraplength=width)

    def _open_log(self):
        if not self.log_path:
            return
        if self.log_window is not None and self.log_window.winfo_exists():
            self.log_window.lift()
            return
        from pathlib import Path
        from .migration_monitor import read_log_tail, build_debug_report
        window = self.log_window = tk.Toplevel(self)
        window.title(i18n.tr("rust.model.open_log"))
        window.geometry("960x620")
        toolbar = tk.Frame(window, bg=theme.BG_ALT)
        toolbar.pack(fill="x")
        status = tk.Label(toolbar, bg=theme.BG_ALT, fg=theme.FG_DIM, anchor="w")
        status.pack(side="left", fill="x", expand=True)
        follow = tk.BooleanVar(master=window, value=True)
        tk.Checkbutton(toolbar, text=i18n.tr("rust.model.follow_log"), variable=follow,
                       bg=theme.BG_ALT, fg=theme.FG, selectcolor=theme.BG_CARD).pack(side="right")
        actions = tk.Frame(window, bg=theme.BG_ALT)
        actions.pack(fill="x")
        feedback = tk.Label(actions, bg=theme.BG_ALT, fg=theme.FG_DIM, anchor="w")
        feedback.pack(side="right", fill="x", expand=True)

        def copy_debug():
            try:
                if not self.log_path:
                    raise FileNotFoundError()
                report = build_debug_report(Path(self.log_path), getattr(self, "_api_snapshot", {}))
                window.clipboard_clear()
                window.clipboard_append(report)
                feedback.configure(text=i18n.tr("rust.model.debug_copied"))
            except (OSError, ValueError, tk.TclError):
                feedback.configure(text=i18n.tr("rust.model.debug_copy_failed"))

        tk.Button(actions, text=i18n.tr("rust.model.copy_debug"), command=copy_debug,
                  bg=theme.BG_CARD, fg=theme.FG, relief="flat").pack(side="left", padx=4, pady=3)
        body = tk.Frame(window)
        body.pack(fill="both", expand=True)
        scroll = tk.Scrollbar(body)
        scroll.pack(side="right", fill="y")
        view = tk.Text(body, bg=theme.BG_CARD, fg=theme.FG, wrap="none",
                       font=("Consolas", 10), yscrollcommand=scroll.set, state="disabled")
        view.pack(fill="both", expand=True)
        scroll.configure(command=view.yview)
        horizontal = tk.Scrollbar(window, orient="horizontal", command=view.xview)
        horizontal.pack(fill="x")
        view.configure(xscrollcommand=horizontal.set)
        signature = None
        timer = None

        def close():
            if timer is not None:
                window.after_cancel(timer)
            self.log_window = None
            window.destroy()

        def refresh():
            nonlocal signature, timer
            try:
                if not self.log_path:
                    raise FileNotFoundError()
                path = Path(self.log_path)
                stat = path.stat()
                current = (str(path), stat.st_size, stat.st_mtime_ns)
                if current != signature:
                    data = read_log_tail(path)
                    position = view.yview()[0]
                    view.configure(state="normal")
                    view.delete("1.0", "end")
                    view.insert("end", data)
                    view.configure(state="disabled")
                    if follow.get():
                        view.see("end")
                    else:
                        view.yview_moveto(position)
                    status.configure(text=str(path))
                    signature = current
                elif follow.get():
                    view.see("end")
            except (OSError, ValueError):
                status.configure(text=i18n.tr("rust.model.log_unavailable"))
            timer = window.after(1000, refresh)

        window.protocol("WM_DELETE_WINDOW", close)
        refresh()

    def _toggle_api_list(self):
        """A searchable table, not hundreds of widgets inside the narrow sidebar."""
        if self.api_window is not None and self.api_window.winfo_exists():
            self.api_window.lift()
            return
        from tkinter import ttk
        window = self.api_window = tk.Toplevel(self)
        window.title(i18n.tr("rust.api_controls"))
        window.geometry("1120x620")
        window.minsize(600, 320)
        toolbar = ttk.Frame(window)
        toolbar.pack(fill="x", padx=8, pady=8)
        ttk.Label(toolbar, text=i18n.tr("rust.api_search")).pack(side="left")
        self.api_filter = tk.StringVar(master=window)
        ttk.Entry(toolbar, textvariable=self.api_filter).pack(side="left", fill="x", expand=True, padx=8)
        self.api_count = ttk.Label(toolbar)
        self.api_count.pack(side="right")
        self.api_show_all = tk.BooleanVar(master=window, value=False)
        ttk.Checkbutton(toolbar, text=i18n.tr("rust.api_show_all"), variable=self.api_show_all,
                        command=self._refresh_api_switches).pack(side="right", padx=8)
        area = ttk.Frame(window)
        area.pack(fill="both", expand=True, padx=8)
        area.columnconfigure(0, weight=1)
        area.rowconfigure(0, weight=1)
        columns = ("endpoint", "provider", "permission", "status", "models", "reason")
        self.api_table = ttk.Treeview(area, columns=columns, show="headings", selectmode="browse")
        for column, width in zip(columns, (350, 150, 80, 150, 80, 240)):
            self.api_table.heading(column, text=i18n.tr("rust.api_col_" + column))
            self.api_table.column(column, width=width, minwidth=70, stretch=column in ("endpoint", "reason"))
        vertical = ttk.Scrollbar(area, orient="vertical", command=self.api_table.yview)
        horizontal = ttk.Scrollbar(area, orient="horizontal", command=self.api_table.xview)
        self.api_table.configure(yscrollcommand=vertical.set, xscrollcommand=horizontal.set)
        self.api_table.grid(row=0, column=0, sticky="nsew")
        vertical.grid(row=0, column=1, sticky="ns")
        horizontal.grid(row=1, column=0, sticky="ew")
        actions = ttk.Frame(window)
        actions.pack(fill="x", padx=8, pady=8)
        self.api_permission = tk.BooleanVar(master=window)
        self.api_toggle = ttk.Checkbutton(actions, text=i18n.tr("rust.api_permission"),
            variable=self.api_permission, command=self._set_api_switch)
        self.api_toggle.pack(side="left")
        ttk.Button(actions, text=i18n.tr("rust.copy_api_address"), command=self._copy_selected_api).pack(side="left", padx=8)
        self.api_hint = ttk.Label(actions, wraplength=580)
        self.api_hint.pack(side="left", fill="x", expand=True)
        self.api_filter.trace_add("write", lambda *_: self._refresh_api_switches())
        self.api_table.bind("<<TreeviewSelect>>", lambda _: self._sync_api_selection())
        self.api_table.bind("<Double-1>", self._double_click_api)
        self.api_signature = None

        def close():
            self.api_window = None
            self.api_signature = None
            window.destroy()
        window.protocol("WM_DELETE_WINDOW", close)
        self._refresh_api_switches()

    def _api_base(self):
        from pathlib import Path
        return Path(self.log_path).parent.parent if self.log_path else None

    def _selected_api(self):
        selection = self.api_table.selection()
        entries = getattr(self, "_api_snapshot", {}).get("providers", {})
        return entries.get(selection[0]) if selection else None

    def _sync_api_selection(self):
        from .migration_mesh import api_allowed
        entry = self._selected_api()
        base = self._api_base()
        self.api_toggle.configure(state="normal" if entry and base is not None else "disabled")
        self.api_permission.set(bool(entry and base is not None and api_allowed(base, entry["endpoint"])))

    def _double_click_api(self, event):
        name = self.api_table.identify_row(event.y)
        if name and self.api_table.identify_column(event.x) == "#3":
            self.api_table.selection_set(name)
            self._sync_api_selection()
            self.api_permission.set(not self.api_permission.get())
            self._set_api_switch()

    def _set_api_switch(self):
        from .migration_mesh import set_api_allowed
        entry = self._selected_api()
        base = self._api_base()
        if entry is None or base is None:
            return
        try:
            # Permission is persistent owner intent, NOT admission. Pending
            # endpoints remain unable to receive source until a real test passes.
            set_api_allowed(base, entry["endpoint"], bool(self.api_permission.get()))
            self.api_hint.configure(text=i18n.tr("rust.api_permission_hint"))
        except (OSError, ValueError):
            self.api_hint.configure(text=i18n.tr("rust.api_permission_error"))
        self.api_signature = None
        self._refresh_api_switches()

    def _copy_selected_api(self):
        entry = self._selected_api()
        if entry:
            self.clipboard_clear()
            self.clipboard_append(entry["endpoint"])

    def _refresh_api_switches(self):
        if self.api_window is None or not self.api_window.winfo_exists():
            return
        from .migration_mesh import api_allowed
        from .migration_monitor import api_permission_status
        snapshot = getattr(self, "_api_snapshot", {})
        entries = snapshot.get("providers", {})
        base = self._api_base()
        query = self.api_filter.get().strip().casefold()
        values = {}
        for name, entry in sorted(entries.items(), key=lambda item: item[1]["endpoint"]):
            if not self.api_show_all.get() and entry["access"] == "pending":
                continue  # Avoid filesystem permission reads for hidden rows.
            endpoint = entry["endpoint"]
            allowed = base is not None and api_allowed(base, endpoint)
            status, reason = api_permission_status(snapshot, name, getattr(self, "_api_online", False), allowed)
            if not self.api_show_all.get() and status != "ready":
                continue
            if reason and reason != "unknown":
                from .web_ai import connection_recovery
                action, _, _ = connection_recovery(reason, catalog=entry["access"] == "pending")
                reason += " · " + i18n.tr("rust.api_recovery_" + action)
            count = entry.get("model_count")
            if count is None:
                count = snapshot.get("rows", {}).get(name, {}).get("eligible_models", "—")
            row = (endpoint, name, i18n.tr("rust.api_on" if allowed else "rust.api_off"),
                   i18n.tr("rust.api_status_" + status), str(count), reason)
            if not query or query in " ".join(row).casefold():
                values[name] = row
        signature = tuple(values.items())
        if signature != self.api_signature:
            tree = self.api_table
            existing = set(tree.get_children())
            for key in existing - values.keys():
                tree.delete(key)
            for index, (key, row) in enumerate(values.items()):
                if key in existing:
                    if tuple(tree.item(key, "values")) != row:
                        tree.item(key, values=row)
                    if tree.index(key) != index:
                        tree.move(key, "", index)
                else:
                    tree.insert("", index, iid=key, values=row)
            self.api_signature = signature
        self.api_count.configure(text=f"{len(values)} / {len(entries)}")
        self._sync_api_selection()

    def _copy_api(self, route, *, addresses_only=False):
        from .migration_monitor import copy_api_inventory
        value = copy_api_inventory(getattr(self, "_api_snapshot", {}), route, addresses_only=addresses_only)
        if value:
            self.clipboard_clear()
            self.clipboard_append(value)

    def display(self, snapshot, online=True, log_path=""):
        self.log_path = str(log_path) if log_path else ""
        self.open_log_button.configure(state="normal" if self.log_path else "disabled")
        from .migration_monitor import display_state
        snapshot = snapshot or {}
        self._api_snapshot = snapshot
        self._api_online = online
        self.activity_snapshot = snapshot.get("activity", {})
        self._arrange(snapshot)
        self._refresh_api_switches()
        self._refresh_activity()
        rows = snapshot.get("rows", {})
        now = time.time()
        colors = {"ok": theme.SUCCESS, "accent": theme.ACCENT, "warn": theme.WARN,
                  "error": theme.ERROR, "dim": theme.FG_FAINT}
        self.pulses.clear()
        for route, (name, detail) in self.rows.items():
            provider = snapshot.get("providers", {}).get(route.removesuffix(" review"), {})
            row = rows.get(route, {})
            if provider.get("access") in ("protected", "review") and not route.endswith(" review"):
                row = rows.get(route + " review", {})
            state, color = display_state(row, now, online, route)
            brief, dot = self.briefs[route]
            dot.itemconfigure("pulse", fill=colors[color])
            dot.coords("pulse", 4, 4, 10, 10)
            speed = self.speed_labels[route][0]
            speed.configure(wraplength=max(100, self.winfo_width()//2))
            live = self._speed(speed, row if online or route == "local" else {})
            self.speed_labels[route] = (speed, row if live else None)
            name.configure(wraplength=max(90, self.winfo_width()-66-(speed.winfo_reqwidth()+8 if live else 0)))
            if live or (state in ("generating", "working") and now-row.get("last_event", 0) < 25):
                self.pulses[route] = dot
            name.configure(text=f"{route}   ·   {i18n.tr('rust.model.' + state)}", fg=colors[color])
            if route == "discovery":
                short = [i18n.tr("rust.brief.discovery", hits=row.get("candidates", "—"),
                                 urls=len({entry["endpoint"] for entry in snapshot.get("providers", {}).values()}) if snapshot.get("inventory_received") else row.get("endpoint_candidates", "—"), apis=len({entry["endpoint"] for entry in snapshot.get("providers", {}).values() if entry["access"] != "pending"}) if snapshot.get("inventory_received") else row.get("eligible_models", "—"))]
            else:
                model = row.get("model")
                if live and route != "local":
                    from .migration_monitor import live_speeds
                    active = live_speeds(row, now)
                    model = active[0][0] if len(active) == 1 else None
                short = [model] if model else []
                if row:
                    short.append(i18n.tr("rust.brief.review" if route.endswith(" review") else "rust.brief.work",
                                         count=row.get("responses", 0), used=row.get("selected", 0)))
                if "chars" in row and state == "generating":
                    short.append(i18n.tr("rust.characters", count=row["chars"]))
            brief.configure(text="    ·    ".join(short) or i18n.tr("rust.model.no_data"))
            bits = []
            if provider and route != "discovery":
                bits.append(provider["endpoint"])
                bits.append(i18n.tr("rust.access." + provider["access"]))
            if row.get("model") and route != "discovery":
                bits.append(row["model"])
            if row and route != "discovery":
                bits.append(i18n.tr("rust.model.counts", responses=row.get("responses", 0),
                                    failed=row.get("failures", 0), selected=row.get("selected", 0)))
            if row.get("probe") in ("probe_pass", "probe_failed", "probe_unexpected"):
                bits.append(i18n.tr("rust.model." + row["probe"]))
            if "translation_responses" in row:
                bits.append(i18n.tr("rust.model.translation_count", count=row["translation_responses"]))
            if "health_known" in row:
                bits.append(i18n.tr("rust.model.health_counts",
                    known=row.get("health_known", 0), unreliable=row.get("health_unreliable", 0),
                    quarantined=row.get("health_quarantined", 0),
                    recoverable=row.get("health_recoverable", 0), recovered=row.get("health_recovered", 0)))
                bits.append(i18n.tr("rust.model.health_failures",
                    failed=row.get("health_failures", 0), empty=row.get("health_empty", 0),
                    incomplete=row.get("health_incomplete", 0), unavailable=row.get("health_unavailable", 0)))
                if row.get("health_model"):
                    bits.append(i18n.tr("rust.model.health_model",
                        model=row["health_model"], failed=row.get("health_model_failures", 0),
                        successes=row.get("health_model_successes", 0), streak=row.get("health_streak", 0)))
                retry = max(0, int(row.get("health_retry_seconds", 0) - max(0, now-row.get("health_time", now))))
                if retry:
                    bits.append(i18n.tr("rust.model.health_retry", model=row.get("health_model", ""), seconds=retry))
            if "quality_score" in row:
                bits.append(i18n.tr("rust.model.quality_score", model=row.get("quality_model", ""),
                    score=row["quality_score"], samples=row.get("quality_samples", 0)))
            if row.get("models") and not route.endswith(" review"):
                bits.append(i18n.tr("rust.model.catalog_names", count=len(row["models"])))
                bits.extend(row["models"])
            if route == "discovery":
                from .migration_monitor import discovery_summary
                summary = discovery_summary(snapshot)
                bits.append(i18n.tr("rust.model.discovery_registry", total=summary["total"],
                                    admitted=summary["admitted"], pending=summary["pending"]))
                # A large inventory must not turn the sidebar into a
                # multiline log. Detailed rows remain searchable separately.
                reasons = sorted(summary["reasons"].items(), key=lambda pair: (-pair[1], pair[0]))
                if reasons:
                    bits.append(" · ".join(f"{reason}: {count}" for reason, count in reasons[:5]))
                    if len(reasons) > 5:
                        bits.append(i18n.tr("rust.model.discovery_more_reasons", count=len(reasons)-5))
                bits.append(i18n.tr("rust.model.discovery_counts", scans=row.get("catalog_scans", 0),
                                    apis=row.get("eligible_models", 0), candidates=row.get("candidates", 0)))
                if "search_queries" in row:
                    bits.append(i18n.tr("rust.model.discovery_requests", total=row["search_queries"],
                                        ok=row.get("search_successes", 0)))
                if "endpoint_candidates" in row:
                    bits.append(i18n.tr("rust.model.discovery_evidence", endpoints=row["endpoint_candidates"],
                        verified=row.get("verified_admissions", 0)))
                if "directory_sources" in row:
                    bits.append(i18n.tr("rust.model.discovery_directories",
                        sources=row["directory_sources"], endpoints=row.get("directory_endpoints", 0),
                        reviews=row.get("review_endpoints", 0), admitted=row.get("review_admissions", 0)))
                if "admission_pending" in row:
                    bits.append(i18n.tr("rust.model.discovery_admission",
                        pending=row["admission_pending"], backoff=row.get("admission_backoff", 0)))
                if "protected_admitted" in row:
                    bits.append(i18n.tr("rust.model.discovery_protected",
                        admitted=row["protected_admitted"], backoff=row.get("protected_backoff", 0)))
                if "last_catalog" in row:
                    bits.append(i18n.tr("rust.model.discovery_last", seconds=int(max(0, now-row["last_catalog"]))))
            if route == "local" and "point_reason" in row:
                bits.append(i18n.tr("rust.point_diagnostics", requested=row.get("point_requests", 0),
                                    applied=row.get("point_repairs", 0), skipped=row.get("point_skips", 0),
                                    rejected=row.get("point_rejections", 0)))
                bits.append(row["point_reason"])
            if "context" in row:
                layers = row.get("gpu_layers")
                setting = "all (-1)" if layers == -1 else layers if layers is not None else "—"
                bits.append(f"ctx {row['context']} · GPU n_gpu_layers={setting}")
            if "chars" in row:
                bits.append(i18n.tr("rust.characters", count=row["chars"]))
            if "completion_tokens" in row:
                bits.append(f"{row['completion_tokens']} tok")
            if "seconds" in row:
                bits.append(f"{row['seconds']:.1f} s")
            if row.get("reason") and state == "error":
                bits.append(row["reason"])
            if "last_response" in row:
                bits.append(i18n.tr("rust.model.last", seconds=int(max(0, now-row["last_response"]))))
            detail.configure(text="\n".join(bits) if bits else i18n.tr("rust.model.no_data"))
        if not self.pulses:
            self._pause()
        elif self.timer is None:
            self._animate()
        lines = [i18n.tr("rust.model.events")]
        for event in reversed(snapshot.get("recent", [])[-6:]):
            clock = datetime.datetime.fromtimestamp(event["time"]).strftime("%H:%M:%S")
            line = f"{clock} · {event['route']} · {event['phase']}"
            if event.get("reason"):
                line += " · " + event["reason"]
            if event.get("findings"):
                line += " · " + ", ".join(event["findings"])
            lines.append(line)
        self.history.configure(text="\n".join(lines))


class AutonomousPanel(tk.Frame):
    """Панель автономного режиму для бічної колонки."""

    def __init__(
        self,
        master: tk.Misc,
        fonts: theme.Theme,
        engine: auto.AutonomousEngine,
        *,
        on_start: Optional[Callable[[], None]] = None,
        on_stop: Optional[Callable[[], None]] = None,
        on_add_task: Optional[Callable[[str], None]] = None,
        on_pick_project: Optional[Callable[[], None]] = None,
        on_status: Optional[Callable[[str], None]] = None,
        on_open_file: Optional[Callable[[str], None]] = None,
    ) -> None:
        super().__init__(master, bg=theme.BG_ALT, bd=0, highlightthickness=0)
        self.fonts = fonts
        self.engine = engine
        self.on_start = on_start
        self.on_stop = on_stop
        self.on_add_task = on_add_task
        self.on_pick_project = on_pick_project
        self.on_status = on_status
        self.on_open_file = on_open_file
        self._task_widgets: list[tk.Widget] = []
        self._plan_widgets: list[tk.Widget] = []
        self._log_widgets: list[tk.Widget] = []
        #: Підписи вмісту, щоб не перемальовувати секції без змін.
        #: ``None`` означає «ще не малювали»: порожній план теж дає
        #: підпис ``()``, і без відмінності між «нічого» та «порожньо»
        #: перша ж перемальовка пропускалась би й панель лишалась пустою.
        self._plan_signature: Optional[tuple] = None
        self._queue_signature: Optional[tuple] = None
        self._log_signature: Optional[tuple] = None
        self._build()
        self.refresh()

    # ── побудова ───────────────────────────────────────────────────────────
    def _build(self) -> None:
        self.columnconfigure(0, weight=1)
        # Заголовок і картка стану — фіксовані; усе інше (план, черга,
        # журнал) живе в ОДНІЙ прокручуваній колонці. Раніше кожна секція
        # мала власне полотно, і в невисокій бічній панелі всі три
        # стискались до одного рядка — панель виглядала порожньою.
        self.rowconfigure(2, weight=1)

        # ── заголовок: назва + стан
        head = tk.Frame(self, bg=theme.BG_ALT)
        head.grid(row=0, column=0, sticky="ew", padx=(12, 10), pady=(10, 2))
        head.columnconfigure(0, weight=1)
        tk.Label(head, text="АВТОНОМНИЙ РЕЖИМ", bg=theme.BG_ALT, fg=theme.FG_FAINT,
                 font=theme.font(8, "bold"), anchor="w").grid(row=0, column=0, sticky="w")
        self.state_label = tk.Label(head, text=STATE_OFF, bg=theme.BG_ALT,
                                    fg=theme.FG_FAINT, font=theme.font(8), anchor="e")
        self.state_label.grid(row=0, column=1, sticky="e")

        # ── картка стану: проєкт, «зараз», кнопки
        card = widgets.Card(self, bg=theme.BG_CARD, border=theme.BORDER)
        card.grid(row=1, column=0, sticky="ew", padx=(10, 8), pady=(2, 6))
        body = card.inner
        body.columnconfigure(0, weight=1)

        project_row = tk.Frame(body, bg=theme.BG_CARD)
        project_row.grid(row=0, column=0, sticky="ew", padx=8, pady=(8, 2))
        project_row.columnconfigure(0, weight=1)
        self.project_label = tk.Label(project_row, text="проєкт не обрано",
                                      bg=theme.BG_CARD, fg=theme.FG_DIM,
                                      font=theme.font(9), anchor="w")
        self.project_label.grid(row=0, column=0, sticky="w")
        self.pick_btn = widgets.IconButton(project_row, "🗂", self._pick_project,
                                           bg=theme.BG_CARD, fg=theme.FG_FAINT,
                                           font=theme.font(9),
                                           tooltip="Обрати теку проєкту для автономного режиму")
        self.pick_btn.grid(row=0, column=1, sticky="e")

        self.focus_label = tk.Label(body, text="Режим вимкнено", bg=theme.BG_CARD,
                                    fg=theme.FG_FAINT, font=theme.font(8),
                                    anchor="w", justify="left", wraplength=self._wrap())
        self.focus_label.grid(row=1, column=0, sticky="ew", padx=8, pady=(0, 4))

        buttons = tk.Frame(body, bg=theme.BG_CARD)
        self.migration = MigrationProgress(body)
        buttons.grid(row=3, column=0, sticky="ew", padx=8, pady=(0, 8))
        self.start_btn = widgets.Chip(buttons, "▶ Старт", self._start, font=theme.font(9))
        self.start_btn.pack(side="left", padx=(0, 4))
        self.stop_btn = widgets.Chip(buttons, "■ Зупинити", self._stop, font=theme.font(9))
        self.stop_btn.pack(side="left")

        # ── прокручувана стрічка секцій
        self.body_scroll = widgets.ScrollFrame(self, bg=theme.BG_ALT)
        self.body_scroll.grid(row=2, column=0, sticky="nsew", padx=(0, 0), pady=(0, 0))
        host = self.body_scroll.inner
        host.columnconfigure(0, weight=1)

        self.migration_models = MigrationModels(host)
        self.migration_models.grid(row=6, column=0, columnspan=2, sticky="ew", padx=8, pady=4)
        self.migration_models.grid_remove()

        # План
        self.plan_head = self._section_head(host, 0, "ПЛАН")
        self.plan_count = tk.Label(host, text="", bg=theme.BG_ALT, fg=theme.FG_FAINT,
                                   font=theme.font(7), anchor="e")
        self.plan_count.grid(row=0, column=1, sticky="e", padx=(0, 8))
        self.plan_host = tk.Frame(host, bg=theme.BG_ALT)
        self.plan_host.grid(row=1, column=0, columnspan=2, sticky="ew", padx=(4, 4), pady=(0, 6))

        # Черга задач
        self.queue_head = self._section_head(host, 2, "ЧЕРГА ЗАВДАЧ")
        self.queue_count = tk.Label(host, text="", bg=theme.BG_ALT, fg=theme.FG_FAINT,
                                    font=theme.font(7), anchor="e")
        self.queue_count.grid(row=2, column=1, sticky="e", padx=(0, 8))
        self.queue_host = tk.Frame(host, bg=theme.BG_ALT)
        self.queue_host.grid(row=3, column=0, columnspan=2, sticky="ew", padx=(2, 2), pady=(0, 6))

        # Журнал дій
        log_head = self._section_head(host, 4, "ЖУРНАЛ ДІЙ")
        widgets.IconButton(log_head, "✕", self._clear_log, bg=theme.BG_ALT,
                           fg=theme.FG_FAINT, font=theme.font(8),
                           tooltip="Очистити журнал").grid(row=0, column=2, sticky="e",
                                                          padx=(0, 6))
        self.log_host = tk.Frame(host, bg=theme.BG_ALT)
        self.log_host.grid(row=5, column=0, columnspan=2, sticky="ew", padx=(4, 4), pady=(0, 8))

        # ── поле додавання задачі: завжди внизу, не прокручується
        add_row = tk.Frame(self, bg=theme.BG_ALT)
        self.add_row = add_row
        add_row.grid(row=3, column=0, sticky="ew", padx=(8, 6), pady=(6, 6))
        add_row.columnconfigure(0, weight=1)
        self.task_entry = tk.Entry(
            add_row, bg=theme.BG_INPUT, fg=theme.FG, insertbackground=theme.FG_BRIGHT,
            relief="flat", font=theme.font(9), bd=0, highlightthickness=1,
            highlightbackground=theme.BORDER, highlightcolor=theme.ACCENT_SOFT,
        )
        self.task_entry.grid(row=0, column=0, sticky="ew", ipady=5)
        self.task_entry.bind("<Return>", lambda _e: self._add_task())
        widgets.Tip(self.task_entry,
                    "Своя задача в автономну чергу. Пріоритет вищий за задачі агента.")
        widgets.IconButton(add_row, "＋", self._add_task, bg=theme.BG_INPUT,
                           fg=theme.FG_DIM, font=theme.font(10),
                           tooltip="Додати задачу (Enter)").grid(row=0, column=1, padx=(4, 0))

    def _wrap(self) -> int:
        """Довжина рядка переносу за фактичною шириною (а не за константою)."""
        try:
            width = self.winfo_width()
        except tk.TclError:
            width = 0
        if width < 80:
            width = theme.SIDEBAR_WIDTH
        return max(120, width - 56)

    def _section_head(self, master: tk.Misc, row: int, text: str) -> tk.Frame:
        head = tk.Frame(master, bg=theme.BG_ALT)
        head.grid(row=row, column=0, columnspan=2, sticky="ew", padx=(12, 4), pady=(4, 2))
        head.columnconfigure(0, weight=1)
        tk.Label(head, text=text, bg=theme.BG_ALT, fg=theme.FG_FAINT,
                 font=theme.font(7, "bold"), anchor="w").grid(row=0, column=0, sticky="w")
        return head

    # ── дії ────────────────────────────────────────────────────────────────
    def _notify(self, text: str) -> None:
        if self.on_status:
            try:
                self.on_status(text)
            except Exception:  # noqa: BLE001 - статус не має ламати панель
                pass

    def _pick_project(self) -> None:
        if self.on_pick_project:
            self.on_pick_project()

    def _start(self) -> None:
        if self.on_start:
            self.on_start()

    def _stop(self) -> None:
        if self.on_stop:
            self.on_stop()

    def _add_task(self) -> None:
        text = self.task_entry.get().strip()
        if not text:
            self.task_entry.focus_set()
            return
        self.task_entry.delete(0, "end")
        if self.on_add_task:
            self.on_add_task(text)
        else:
            ok, message = self.engine.add_user_task(text)
            self._notify(message)
            self.refresh()

    def _clear_log(self) -> None:
        self.engine.log_entries.clear()
        self.refresh()
        self._notify("Журнал автономного режиму очищено.")

    def _open_touched(self, path: str) -> None:
        if path and self.on_open_file:
            self.on_open_file(path)

    # ── малювання ──────────────────────────────────────────────────────────
    def refresh(self) -> None:
        """Перемалювати панель зі стану рушія.

        Секції перемальовуються лише тоді, коли їхній вміст справді
        змінився: ``refresh`` кличеться на кожну подію рушія (кілька разів
        на секунду), а знищення й створення десятків віджетів щоразу
        помітно гальмувало б вікно.
        """
        if not self.winfo_exists():
            return
        snap = self.engine.snapshot()
        state = str(snap.get("state") or STATE_OFF)
        colour = STATE_COLOURS.get(state, theme.FG_FAINT)
        try:
            seconds = int(snap.get("session_seconds", 0))
            clock = f"{seconds//3600:02}:{seconds//60%60:02}:{seconds%60:02}"
            suffix = (" · " + i18n.tr("autonomy.queue_short") if snap.get("queue_only") else "")
            self.state_label.configure(text=f"● {state}{suffix}" + (
                f" · {clock}" if state != STATE_OFF else ""), fg=colour)
            project = str(snap.get("project") or "")
            self.project_label.configure(
                text=project or "проєкт не обрано",
                fg=theme.FG_BRIGHT if project else theme.FG_DIM)
            running = state != STATE_OFF
            rust_mode = running and self.engine.profile == "rust"
            ordinary = (self.plan_head, self.plan_count, self.plan_host, self.queue_head, self.queue_count, self.queue_host, self.add_row)
            for widget in ordinary:
                if rust_mode:
                    widget.grid_remove()
                else:
                    widget.grid()
            if rust_mode:
                self.migration_models.grid()
                self.migration.grid(row=2, column=0, sticky="ew", padx=8, pady=(0, 8))
            else:
                self.migration.grid_remove()
                self.migration.display(None)
                self.migration_models.grid_remove()
                self.migration_models.display(None)
            self.start_btn.configure(fg=theme.FG_FAINT if running else theme.FG)
            self.stop_btn.configure(fg=theme.FG if state == STATE_RUNNING else theme.FG_FAINT)
            focus = str(snap.get("focus") or "")
            if state == STATE_STOPPING:
                focus = "Зупиняю після поточного кроку: " + (focus or "чекаю агента")
            elif not focus:
                focus = ("Режим вимкнено — натисни «Старт»."
                         if state == STATE_OFF else i18n.tr("autonomy.queue_idle")
                         if snap.get("queue_only") else "Шукаю, що покращити…")
            elapsed = self.engine.focus.elapsed_text if state == STATE_RUNNING and not rust_mode else ""
            self.focus_label.configure(
                text=f"Зараз: {focus}" + (f" · {elapsed}" if elapsed else ""),
                fg=theme.FG if state != STATE_OFF else theme.FG_FAINT)
        except tk.TclError:
            return

        if not rust_mode:
            self._draw_plan(self._signature(self.engine.plan_rows()))
            self._draw_queue(snap, self._signature(self._queue_rows()))
        self._draw_log(self._signature([(e.clock, e.text, e.kind) for e in
                                        self.engine.recent_log(limit=80)]))

    @staticmethod
    def _signature(rows) -> tuple:
        return tuple(tuple(str(part) for part in row) for row in rows)

    def _queue_rows(self):
        """Рядки черги для показу (спершу задачі користувача)."""
        return [(task.id, task.status, task.text, task.origin, task.file_hint)
                for task in self.engine.pending_tasks(limit=30)]

    def _clear_rows(self, widgets_list: list[tk.Widget]) -> None:
        for widget in widgets_list:
            try:
                widget.destroy()
            except tk.TclError:
                pass
        widgets_list.clear()

    def _draw_plan(self, signature: Optional[tuple] = None) -> None:
        if signature is not None and signature == self._plan_signature:
            return
        self._plan_signature = signature
        self._clear_rows(self._plan_widgets)
        rows = self.engine.plan_rows()
        left = len([row for row in rows if row[2] != "готово"])
        try:
            self.plan_count.configure(text=f"у роботі {left}" if rows else "")
        except tk.TclError:
            pass
        if not rows:
            label = tk.Label(self.plan_host, text="Плану ще немає — він з'явиться після старту.",
                             bg=theme.BG_ALT, fg=theme.FG_FAINT, font=theme.font(8),
                             justify="left", anchor="w", wraplength=self._wrap())
            label.pack(anchor="w", fill="x", padx=6, pady=4)
            self._plan_widgets.append(label)
            return
        for text, kind, state in rows:
            icon, _label = KIND_VIEWS.get(kind, ("·", kind))
            if state == "зараз":
                colour, mark = theme.ACCENT, "◆"
            elif state == "готово":
                colour, mark = theme.FG_FAINT, "✓"
            else:
                colour, mark = theme.FG_DIM, "·"
            row = tk.Frame(self.plan_host, bg=theme.BG_ALT)
            row.pack(fill="x", padx=2, pady=(0, 2))
            tk.Label(row, text=mark, bg=theme.BG_ALT, fg=colour,
                     font=theme.font(8)).pack(side="left", padx=(2, 4), anchor="n")
            tk.Label(row, text=f"{icon} {text}", bg=theme.BG_ALT, fg=colour,
                     font=theme.font(8), justify="left", anchor="w",
                     wraplength=max(110, self._wrap() - 24)).pack(side="left", fill="x",
                                                                 expand=True)
            self._plan_widgets.append(row)

    def _draw_queue(self, snap: dict, signature: Optional[tuple] = None) -> None:
        mine = int(snap.get("pending_user") or 0)
        theirs = int(snap.get("pending_agent") or 0)
        try:
            self.queue_count.configure(
                text=f"{mine + theirs} (моїх {mine} · агента {theirs})" if (mine or theirs) else "")
        except tk.TclError:
            pass
        if signature is not None and signature == self._queue_signature:
            return
        self._queue_signature = signature
        self._clear_rows(self._task_widgets)
        tasks = self.engine.pending_tasks(limit=30)
        if not tasks:
            label = tk.Label(self.queue_host,
                             text="Черга порожня. Агент сам додасть задачі, коли знайде покращення.",
                             bg=theme.BG_ALT, fg=theme.FG_FAINT, font=theme.font(8),
                             justify="left", anchor="w", wraplength=self._wrap())
            label.pack(anchor="w", fill="x", padx=6, pady=4)
            self._task_widgets.append(label)
            return
        for task in tasks:
            row = tk.Frame(self.queue_host, bg=theme.BG_CARD, highlightthickness=1,
                           highlightbackground=theme.BORDER)
            row.pack(fill="x", padx=2, pady=(0, 3))
            row.columnconfigure(1, weight=1)
            user = task.origin == ORIGIN_USER
            mark = "●" if user else "○"
            colour = theme.ACCENT if user else theme.FG_DIM
            tk.Label(row, text=mark, bg=theme.BG_CARD, fg=colour,
                     font=theme.font(9)).grid(row=0, column=0, padx=(6, 4),
                                                pady=(4, 0), sticky="n")
            text = task.text if len(task.text) <= 110 else task.text[:107] + "…"
            tk.Label(row, text=text, bg=theme.BG_CARD, fg=theme.FG, font=theme.font(8),
                     justify="left", anchor="w",
                     wraplength=max(110, self._wrap() - 40)).grid(
                row=0, column=1, sticky="ew", pady=(4, 0), padx=(0, 4))
            badge = "від тебе" if user else "від агента"
            if task.file_hint:
                badge += f" · {task.file_hint}"
            tk.Label(row, text=badge, bg=theme.BG_CARD,
                     fg=theme.ACCENT if user else theme.FG_FAINT,
                     font=theme.font(7), anchor="w",
                     wraplength=max(110, self._wrap() - 40), justify="left").grid(
                row=1, column=1, sticky="w", pady=(0, 4), padx=(0, 4))
            # Зняти задачу з черги (не для активної — її можна лише зупинити).
            widgets.IconButton(row, "\u2715", lambda t=task: self._drop_task(t),
                               bg=theme.BG_CARD, fg=theme.ERROR,
                               font=theme.font(9), size=16,
                               tooltip="\u0412\u0438\u0434\u0430\u043b\u0438\u0442\u0438 \u0437\u0430\u0434\u0430\u0447\u0443 \u0437 \u0447\u0435\u0440\u0433\u0438").grid(
                row=0, column=2, rowspan=2, padx=(2, 4), sticky="e")
            self._task_widgets.append(row)

    def _drop_task(self, task) -> None:
        dropped = False
        try:
            dropped = bool(self.engine.queue.cancel(task.id))
        except Exception:
            pass
        if not dropped:
            try:
                q_obj = getattr(self.engine, "queue", None)
                for attr in ("_tasks", "tasks", "_items", "items"):
                    lst = getattr(q_obj, attr, None)
                    if isinstance(lst, list):
                        before = len(lst)
                        lst[:] = [x for x in lst if getattr(x, "id", None) != getattr(task, "id", None)]
                        if len(lst) < before:
                            dropped = True
                            if hasattr(q_obj, "_save"):
                                q_obj._save()
            except Exception:
                pass
        self._queue_signature = None
        self._notify("\u0417\u0430\u0434\u0430\u0447\u0443 \u0432\u0438\u0434\u0430\u043b\u0435\u043d\u043e \u0437 \u0447\u0435\u0440\u0433\u0438.")
        self.refresh()

    def _draw_log(self, signature: Optional[tuple] = None) -> None:
        if signature is not None and signature == self._log_signature:
            return
        self._log_signature = signature
        self._clear_rows(self._log_widgets)
        entries = self.engine.recent_log(limit=80)
        if not entries:
            label = tk.Label(self.log_host, text="Журнал порожній.", bg=theme.BG_ALT,
                             fg=theme.FG_FAINT, font=theme.font(8), anchor="w")
            label.pack(anchor="w", fill="x", padx=6, pady=4)
            self._log_widgets.append(label)
            return
        for entry in entries:
            colour = {
                "ok": theme.SUCCESS,
                "error": theme.ERROR,
                "user": theme.ACCENT,
                "stop": theme.WARN,
            }.get(entry.kind, theme.FG_DIM)
            row = tk.Frame(self.log_host, bg=theme.BG_ALT)
            row.pack(fill="x", padx=2, pady=(0, 1))
            tk.Label(row, text=entry.clock, bg=theme.BG_ALT, fg=theme.FG_FAINT,
                     font=("Consolas", 7)).pack(side="left", padx=(2, 6), anchor="n")
            tk.Label(row, text=entry.text, bg=theme.BG_ALT, fg=colour, font=theme.font(8),
                     justify="left", anchor="w",
                     wraplength=max(100, self._wrap() - 34)).pack(side="left", fill="x",
                                                                 expand=True)
            self._log_widgets.append(row)
        # Навмисно НЕ прокручуємо автоматично: план, черга й журнал живуть в
        # одній стрічці, і стрибок до кінця вибивав би користувача з читання
        # плану після кожного оновлення (а оновлення йдуть кілька разів на
        # секунду). Записи журналу й так ідуть останніми знизу.


__all__ = ["AutonomousPanel", "KIND_VIEWS", "STATE_COLOURS"]
