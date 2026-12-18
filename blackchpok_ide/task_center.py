# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-06/08 scoped queue actions, recovery details and redraw signatures.
# Pass 43: scope idle selection, cancel pending callbacks on destruction, preserve scroll position and report durable pause results.
# Remaining: physical Tk acceptance and large-list performance.
"""Центр завдань: нижня панель керування чергою локального агента.

Це не «список задач», а робочий інструмент керування роботою:

    ┌───────────────────────────────────────────────────────────────────────┐
    │ ЧЕРГА ЗАВДАНЬ ЛОКАЛЬНОГО АГЕНТА          4/9 · 44%  ● 2 у роботі      │
    │ ████████████░░░░░░░░░░░░░░  аналізую структуру проєкту                │
    ├──────────────────────────────┬────────────────────────────────────────┤
    │ 01 ✓ Аналіз структури проєкту│  ЩО ПОТРІБНО ЗРОБИТИ                   │
    │ 02 ◐ Створити backend API    │  Створити backend API                  │
    │ 03 ○ Створення frontend      │  Створити серверні маршрути…           │
    │ 04 ○ Інтеграція компонентів  │                                        │
    │                              │  ЩО ЗРОБИЛА МОДЕЛЬ                     │
    │                              │  12:01 write_file(app.py)              │
    │                              │  12:01 ✓ файл створено                 │
    ├──────────────────────────────┴────────────────────────────────────────┤
    │ ⏸ Пауза  ▶ Продовжити  ■ Зупинити  ↻ Повторити  ⌫ Очистити  ☰ Журнал │
    └───────────────────────────────────────────────────────────────────────┘

Кожне число й кожен статус беруться зі справжнього стану
:class:`queue_engine.TaskQueue`; кнопки викликають справжні дії виконавця.
"""

from __future__ import annotations

import tkinter as tk
from tkinter import ttk
from typing import Callable, Optional

from . import i18n, pulse, queue_engine, task_executor, theme, widgets
from .live_studio_state import operation_snapshot
from .project_results import parse_artifacts

#: Кольори статусів: читаються одним поглядом.
STATUS_COLOURS = {
    queue_engine.PENDING: theme.FG_DIM,
    queue_engine.ANALYZING: theme.ACCENT,
    queue_engine.RUNNING: theme.ACCENT,
    queue_engine.VERIFYING: theme.PURPLE,
    queue_engine.DONE: theme.SUCCESS,
    queue_engine.FAILED: theme.ERROR,
    queue_engine.PAUSED: theme.WARN,
    queue_engine.CANCELLED: theme.FG_FAINT,
}

#: Людські підписи статусу у верхньому регістрі (як у макеті).
STATUS_BADGES = {
    queue_engine.PENDING: "ОЧІКУЄ",
    queue_engine.ANALYZING: "АНАЛІЗ",
    queue_engine.RUNNING: "ВИКОНУЄТЬСЯ",
    queue_engine.VERIFYING: "ПЕРЕВІРКА",
    queue_engine.DONE: "ЗАВЕРШЕНО",
    queue_engine.FAILED: "ПОМИЛКА",
    queue_engine.PAUSED: "ПРИЗУПИНЕНО",
    queue_engine.CANCELLED: "СКАСОВАНО",
}


class TaskCenter(tk.Frame):
    """Панель керування чергою: шапка, список кроків, деталі, дії."""

    #: Скільки рядків журналу показуємо в деталях.
    MAX_LOG_ROWS = 40

    def __init__(
        self,
        master: tk.Misc,
        fonts: theme.Theme,
        queue: queue_engine.TaskQueue,
        *,
        executor: Optional[task_executor.QueueExecutor] = None,
        on_pause: Optional[Callable[[], None]] = None,
        on_resume: Optional[Callable[[], None]] = None,
        on_stop: Optional[Callable[[], None]] = None,
        on_retry: Optional[Callable[[str], None]] = None,
        on_clear: Optional[Callable[[], None]] = None,
        on_run_next: Optional[Callable[[], None]] = None,
        on_add_task: Optional[Callable[[str], None]] = None,
        on_open_file: Optional[Callable[[str], None]] = None,
        on_show_results: Optional[Callable[[queue_engine.QueueTask, str], None]] = None,
        on_status: Optional[Callable[[str], None]] = None,
        chat_id_provider: Optional[Callable[[], str]] = None,
    ) -> None:
        super().__init__(master, bg=theme.BG, bd=0, highlightthickness=0)
        self.fonts = fonts
        self.queue = queue
        self.executor = executor
        self.on_pause = on_pause
        self.on_resume = on_resume
        self.on_stop = on_stop
        self.on_retry = on_retry
        self.on_clear = on_clear
        self.on_run_next = on_run_next
        self.on_add_task = on_add_task
        self.on_open_file = on_open_file
        self.on_show_results = on_show_results
        self.on_status = on_status
        self.chat_id_provider = chat_id_provider
        #: Обраний крок (для панелі деталей).
        self.selected_id: str = ""
        self._rows: dict[str, tk.Frame] = {}
        self._dots: dict[str, pulse.PulseDot] = {}
        self._signature: tuple = ()
        self._last_selected: str = ""
        self._detail_signature: tuple = ()
        self._selection_job = None
        self._scroll_job = None
        self._build()
        self._language_root = self.winfo_toplevel()
        self._language_binding = self._language_root.bind(
            i18n.LANGUAGE_CHANGED, self._language_changed, add="+")
        self.bind("<Destroy>", self._destroyed, add="+")
        self.refresh()

    def _language_changed(self, event=None) -> None:
        self._signature = ()
        self._detail_signature = ()
        self.refresh()

    def _destroyed(self, event) -> None:
        if event.widget is not self:
            return
        for field in ("_selection_job","_scroll_job"):
            job=getattr(self,field,None)
            if job is not None:
                try:
                    self.after_cancel(job)
                except tk.TclError:
                    pass
                setattr(self,field,None)
        if self._language_binding:
            try:
                self._language_root.unbind(i18n.LANGUAGE_CHANGED, self._language_binding)
            except tk.TclError:
                pass
            self._language_binding = None

    # ── побудова ───────────────────────────────────────────────────────────
    def _build(self) -> None:
        self.columnconfigure(0, weight=1)
        self.rowconfigure(1, weight=1)

        # ── шапка: назва, лічильники, смуга прогресу
        summary = widgets.Card(self, bg=theme.BG_CARD, border=theme.BORDER, radius=12)
        summary.grid(row=0, column=0, sticky="ew", padx=12, pady=(8, 6))
        head = summary.inner
        head.columnconfigure(1, weight=1)

        title_row = tk.Frame(head, bg=theme.BG_CARD)
        title_row.grid(row=0, column=0, columnspan=2, sticky="ew",
                       padx=(theme.SPACE_LG, theme.SPACE_MD),
                       pady=(theme.SPACE_MD, 2))
        title_row.columnconfigure(1, weight=1)
        widgets.HoverLabel(title_row, text="", icon="tasks", icon_size=20,
                           bg=theme.BG_CARD, fg=theme.ACCENT).grid(row=0, column=0, padx=(0, 6))

        self.title_label = tk.Label(
            title_row, text="Завдання агента",
            bg=theme.BG_CARD, fg=theme.FG_BRIGHT, font=theme.font(13, "bold"),
            anchor="w")
        self.title_label.grid(row=0, column=1, sticky="w")

        self.stage_label = tk.Label(title_row, text="", bg=theme.BG_CARD,
                                    fg=theme.FG_DIM, font=theme.font(10),
                                    anchor="e")
        self.stage_label.grid(row=0, column=2, sticky="e", padx=(theme.SPACE_MD, 0))

        counters = tk.Frame(head, bg=theme.BG_CARD)
        counters.grid(row=1, column=0, columnspan=2, sticky="ew",
                      padx=(theme.SPACE_LG, theme.SPACE_MD), pady=(0, theme.SPACE_SM))

        self.count_labels: dict[str, tk.Label] = {}
        for key, caption in (("total", "усього"), ("done", "завершено"),
                             ("pending", "у черзі"), ("errors", "помилки")):
            cell = tk.Frame(counters, bg=theme.BG_CARD)
            cell.pack(side="left", padx=(0, theme.SPACE_XL))
            value = tk.Label(cell, text="0", bg=theme.BG_CARD, fg=theme.FG_BRIGHT,
                             font=theme.font(14, "bold"), anchor="w")
            value.pack(side="left")
            tk.Label(cell, text=caption, bg=theme.BG_CARD, fg=theme.FG_FAINT,
                     font=theme.font(8), anchor="w").pack(
                side="left", padx=(theme.SPACE_XS, 0), pady=(4, 0))
            self.count_labels[key] = value

        # Кнопка «додати крок» у шапці: чергу наповнює й людина.
        self.add_btn = widgets.HoverLabel(
            title_row, text="＋ Додати крок", command=self._add_dialog, bg=theme.BG_CARD,
            fg=theme.ACCENT, hover_bg=theme.BG_HOVER, hover_fg=theme.FG_BRIGHT,
            font=theme.font(10, "bold"), padx=theme.SPACE_MD, pady=5, anchor="center")
        self.add_btn.grid(row=0, column=3, padx=(8, 0))
        widgets.Tip(self.add_btn, "Додати власний крок у чергу")

        # Смуга прогресу малюється вручну: ttk.Progressbar на темному тлі
        # дає світлу рамку, яка вибивається з дизайну.
        self.progress = tk.Canvas(head, height=6, bg=theme.BG_INPUT, bd=0,
                                  highlightthickness=0, takefocus=0)
        self.progress.grid(row=2, column=0, columnspan=2, sticky="ew",
                           padx=(theme.SPACE_LG, theme.SPACE_MD),
                           pady=(0, theme.SPACE_SM))
        self._progress_bar = self.progress.create_rectangle(
            0, 0, 0, 6, outline="", fill=theme.ACCENT)
        self.progress.bind("<Configure>", lambda _e: self._paint_progress())

        # ── тіло: список кроків │ межа │ деталі
        # Вага — ЛИШЕ в списку й деталях. Роздільник стоїть у власній
        # колонці без ваги: раніше вагу 2 отримувала саме колонка межі, і
        # панель деталей з'їжджала в куток шириною в кілька символів.
        body = tk.Frame(self, bg=theme.BG)
        body.grid(row=1, column=0, sticky="nsew", padx=12, pady=(0, 6))
        body.columnconfigure(0, weight=3, minsize=240)
        body.columnconfigure(1, weight=0)
        body.columnconfigure(2, weight=2, minsize=220)
        body.rowconfigure(0, weight=1)

        self.list_view = widgets.ScrollFrame(body, bg=theme.BG)
        self.list_view.grid(row=0, column=0, sticky="nsew")
        self.list_host = self.list_view.inner

        self.empty_label = tk.Label(
            self.list_host,
            text=("Черга порожня.\n\n"
                  "Напиши велике завдання в чаті — локальна модель сама\n"
                  "розкладе його на кроки й почне виконувати."),
            bg=theme.BG, fg=theme.FG_DIM, font=theme.font(11),
            justify="left", anchor="w", wraplength=420)
        self.empty_label.pack(anchor="w", padx=theme.SPACE_LG, pady=theme.SPACE_MD)
        self.list_host.bind("<Configure>", lambda e: self.empty_label.configure(
            wraplength=max(80, e.width - 32)), add="+")

        # Вертикальна межа між списком і деталями — окремою колонкою,
        # щоб вона не залежала від висоти вмісту.
        widgets.Divider(body, colour=theme.BORDER, orient="vertical",
                        autopack=False).grid(row=0, column=1, sticky="ns")

        detail_card = widgets.Card(body, bg=theme.BG_ALT, border=theme.BORDER, radius=12)
        detail_card.grid(row=0, column=2, sticky="nsew", padx=(8, 0))
        self.detail_host = detail_card.inner
        self.detail_host.columnconfigure(0, weight=1)
        self.detail_host.rowconfigure(1, weight=1)
        self._build_details()

        widgets.Divider(self, colour=theme.BORDER, autopack=False).grid(
            row=2, column=0, sticky="ew")

        # ── кнопки керування
        foot = tk.Frame(self, bg=theme.BG_ALT)
        foot.grid(row=3, column=0, sticky="ew", padx=12, pady=(4, 8))
        self.footer = foot

        self.pause_btn = widgets.Chip(foot, "⏸ Пауза", self._pause_or_resume, font=theme.font(9))
        self.pause_btn.pack(side="left", padx=(theme.SPACE_LG, theme.SPACE_SM),
                            pady=theme.SPACE_SM)
        self.resume_btn = widgets.Chip(foot, "▶ Продовжити", self._resume,
                                       font=theme.font(9))
        # One stateful control replaces the two competing resume buttons.
        self.stop_btn = widgets.Chip(foot, "■ Зупинити", self._stop, font=theme.font(9))
        self.stop_btn.pack(side="left", padx=(0, theme.SPACE_SM), pady=theme.SPACE_SM)
        self.retry_btn = widgets.Chip(foot, "↻ Повторити", self._retry_selected,
                                      font=theme.font(9))
        self.retry_btn.pack(side="left", padx=(0, theme.SPACE_SM), pady=theme.SPACE_SM)
        self.clear_btn = widgets.Chip(foot, "⌫ Очистити", self._clear, font=theme.font(9))
        self.clear_btn.pack(side="left", padx=(0, theme.SPACE_SM), pady=theme.SPACE_SM)
        self.log_btn = widgets.Chip(foot, "☰ Журнал", self._open_log, font=theme.font(9))
        self.log_btn.pack(side="left", padx=(0, theme.SPACE_SM), pady=theme.SPACE_SM)

        self.hint_label = tk.Label(
            self, text="", bg=theme.BG, fg=theme.FG_FAINT,
            font=theme.font(8), anchor="e")
        self.hint_label.grid(row=4, column=0, sticky="w", padx=12, pady=(0, 6))

    def _build_details(self) -> None:
        """Права колонка: що мало бути зроблено й що зробила модель."""
        head = tk.Frame(self.detail_host, bg=theme.BG_ALT)
        head.grid(row=0, column=0, sticky="ew", padx=theme.SPACE_MD,
                  pady=(theme.SPACE_MD, theme.SPACE_SM))
        head.columnconfigure(0, weight=1)

        self.detail_title = tk.Label(head, text="ВИБЕРИ КРОК", bg=theme.BG_ALT,
                                     fg=theme.FG_FAINT, font=theme.font(8, "bold"),
                                     anchor="w")
        self.detail_title.grid(row=0, column=0, sticky="w")

        self.detail_view = widgets.ScrollFrame(self.detail_host, bg=theme.BG_ALT)
        self.detail_view.grid(row=1, column=0, sticky="nsew", padx=(theme.SPACE_SM, 0))
        self.detail_body = self.detail_view.inner

    # ── дрібні дії ─────────────────────────────────────────────────────────
    def _notify(self, text: str) -> None:
        if self.on_status:
            self.on_status(text)

    def _chat_id(self) -> str:
        if self.chat_id_provider is None:
            return ""
        try:
            return str(self.chat_id_provider() or "")
        except Exception:  # noqa: BLE001
            return ""

    def _selected(self) -> Optional[queue_engine.QueueTask]:
        if not self.selected_id:
            return None
        return next((task for task in self._visible_tasks()
                     if task.id == self.selected_id), None)

    def select(self, task_id: str) -> None:
        if not any(task.id == task_id for task in self._visible_tasks()):
            return
        self.selected_id = task_id
        task = self.queue.get(task_id)
        if task is not None:
            task.add_history("view", "крок відкрито в панелі")
        self._detail_signature = ()
        self.refresh()

    # ── кнопки ─────────────────────────────────────────────────────────────
    def _pause_or_resume(self) -> None:
        if self.queue.paused or self.queue.progress(chat_id=self._chat_id())["paused"] > 0:
            self._resume()
        else:
            self._pause()

    def _pause(self) -> None:
        if self.on_pause is not None:
            self.on_pause()
            return
        saved=self.queue.set_paused(True)
        self._notify("Чергу поставлено на паузу." if saved else
                     "Queue pause persistence unconfirmed / Збереження паузи не підтверджено")

    def _resume(self) -> None:
        if self.queue.storage_fault:
            self._notify("Потрібне відновлення черги / Queue recovery required")
            return
        if self.on_resume is not None:
            self.on_resume()
            return
        saved=self.queue.set_paused(False)
        self._notify("Чергу продовжено." if saved else
                     "Queue resume persistence unconfirmed / Збереження продовження не підтверджено")

    def _stop(self) -> None:
        if self.on_stop is not None:
            self.on_stop()
            return
        active = next((task for task in self._visible_tasks() if task.active), None)
        saved=active is None or self.queue.mark_paused(active.id, "зупинено користувачем")
        paused=self.queue.set_paused(True)
        self._notify("Чергу поставлено на паузу." if saved and paused else
                     "Queue stop persistence unconfirmed / Збереження зупинки не підтверджено")

    def _retry_selected(self) -> None:
        task = self._selected()
        if task is None:
            self._notify("Спершу вибери крок у списку.")
            return
        if self.on_retry is not None:
            self.on_retry(task.id)
        elif self.queue.retry(task.id):
            self._notify(f"Крок {self._number(task)} повернуто в чергу.")
            self.refresh()

    def _clear(self) -> None:
        if self.on_clear is not None:
            self.on_clear()
            return
        chat=self._chat_id()
        if self.chat_id_provider is not None and not chat:
            return
        removed=self.queue.clear_finished(chat)
        self._notify(f"Прибрано завершених кроків: {removed}")
        self.refresh()

    def _open_log(self) -> None:
        """Показати журнал виконання обраного кроку (або останнього)."""
        task = self._selected() or self._latest()
        if task is None:
            self._notify("Журнал порожній — черга не має кроків.")
            return
        self.select(task.id)
        self._notify(f"Журнал кроку {self._number(task)} — у правій колонці.")

    def _add_dialog(self) -> None:
        """Додати крок у чергу вручну (простий рядок вводу)."""
        window = tk.Toplevel(self)
        window.title("Новий крок черги")
        window.configure(bg=theme.BG)
        window.transient(self.winfo_toplevel())
        window.columnconfigure(0, weight=1)

        tk.Label(window, text="Що зробити?", bg=theme.BG, fg=theme.FG_DIM,
                 font=theme.font(9), anchor="w").grid(
            row=0, column=0, sticky="ew", padx=theme.SPACE_MD,
            pady=(theme.SPACE_MD, 2))
        entry = tk.Entry(window, bg=theme.BG_INPUT, fg=theme.FG,
                         insertbackground=theme.FG_BRIGHT, relief="flat",
                         font=self.fonts.ui_small, width=46,
                         highlightthickness=1, highlightbackground=theme.BORDER,
                         highlightcolor=theme.ACCENT_SOFT)
        entry.grid(row=1, column=0, sticky="ew", padx=theme.SPACE_MD, ipady=5)
        entry.focus_set()

        dialog_chat=self._chat_id()
        def submit(_event=None) -> None:
            if self.queue.storage_fault or self._chat_id()!=dialog_chat or (self.chat_id_provider is not None and not dialog_chat):
                self._notify("Черга або чат недоступні / Queue or chat unavailable")
                return
            text = entry.get().strip()
            if not text:
                return
            if self.on_add_task is not None:
                self.on_add_task(text)
            else:
                self.queue.add(text, chat_id=self._chat_id())
            window.destroy()
            self.refresh()

        entry.bind("<Return>", submit)
        window.bind("<Escape>", lambda _e: window.destroy())

        row = tk.Frame(window, bg=theme.BG)
        row.grid(row=2, column=0, sticky="ew", padx=theme.SPACE_MD,
                 pady=theme.SPACE_MD)
        widgets.Chip(row, "Додати", submit).pack(side="right")
        widgets.Chip(row, "Скасувати", window.destroy).pack(
            side="right", padx=(0, theme.SPACE_SM))
        try:
            widgets.place_window(window, anchor=self, width=380, height=0)
        except Exception:  # noqa: BLE001 - позиція не критична
            pass

    @staticmethod
    def _number(task: queue_engine.QueueTask) -> str:
        return f"{task.number:02d}" if task.number else "—"

    def _latest(self) -> Optional[queue_engine.QueueTask]:
        tasks = self._visible_tasks()
        return tasks[-1] if tasks else None

    def _visible_tasks(self) -> list[queue_engine.QueueTask]:
        """Кроки лише відкритого чату. Без чату — нічого з чужих розмов."""
        chat_id = self._chat_id()
        if not chat_id:
            return [task for task in self.queue.tasks
                    if not str(getattr(task, "chat_id", "") or "").strip()]
        return [task for task in self.queue.tasks
                if str(getattr(task, "chat_id", "") or "") == chat_id]

    def _visible_progress(self) -> dict[str, int]:
        tasks = self._visible_tasks()
        return {
            "total": len(tasks),
            "done": sum(t.status == queue_engine.DONE for t in tasks),
            "pending": sum(t.status == queue_engine.PENDING for t in tasks),
            "errors": sum(t.status == queue_engine.FAILED for t in tasks),
            "active": sum(t.active for t in tasks),
            "paused": sum(t.status == queue_engine.PAUSED for t in tasks),
        }

    # ── малювання ──────────────────────────────────────────────────────────
    def refresh(self) -> None:
        """Оновити панель зі справжнього стану черги цього чату."""
        progress = self._visible_progress()
        if self.selected_id and self._selected() is None:
            self.selected_id = ""
        for key in ("total", "done", "pending", "errors"):
            label = self.count_labels.get(key)
            if label is not None:
                try:
                    value = int(progress.get(key, 0))
                    label.configure(text=str(value),
                                    fg=(theme.ERROR if key == "errors" and value
                                        else theme.SUCCESS if key == "done" and value
                                        else theme.FG_BRIGHT))
                except tk.TclError:
                    return
        self._paint_stage(progress)
        self._paint_progress()
        self._paint_buttons(progress)
        self._paint_rows()
        self._paint_details()

    def _paint_stage(self, progress: dict[str, int]) -> None:
        """Короткий підпис того, що зараз відбувається."""
        active = next((t for t in self._visible_tasks() if t.active), None)
        if self.queue.storage_fault:
            head,colour="Потрібне відновлення черги / Queue recovery required",theme.WARN
        elif active is not None:
            text = task_executor.describe_status(active)
            head = f"{self._number(active)} · {text}"
            colour = theme.ACCENT
        elif progress["paused"]:
            head, colour = "виконання призупинено", theme.WARN
        elif progress["errors"]:
            head = f"є помилки: {progress['errors']}"
            colour = theme.ERROR
        elif progress["total"] and progress["done"] == progress["total"]:
            head, colour = "усі кроки завершено", theme.SUCCESS
        elif self.queue.paused:
            head, colour = "черга на паузі", theme.WARN
        elif progress["pending"]:
            visible_ids = {task.id for task in self._visible_tasks()}
            waiting = [task for task in self.queue.waiting_on_dependencies(chat_id=self._chat_id())
                       if task.id in visible_ids]
            head = (f"чекають на попередні кроки: {len(waiting)}"
                    if waiting and len(waiting) == progress["pending"]
                    else "готово до запуску")
            colour = theme.FG_FAINT
        else:
            head, colour = "очікую завдання", theme.FG_FAINT
        try:
            total = progress["total"]
            done = progress["done"]
            percent = int(round(100 * done / total)) if total else 0
            self.stage_label.configure(
                text=f"{head}  ·  {done}/{total} ({percent}%)", fg=colour)
        except tk.TclError:
            pass

    def _paint_progress(self) -> None:
        try:
            width = max(1, self.progress.winfo_width() - 2)
            counts = self._visible_progress()
            total = counts["total"]
            done = counts["done"]
            fraction = (done / total) if total else 0.0
            errors = counts["errors"]
            colour = theme.ERROR if errors else theme.ACCENT
            self.progress.coords(self._progress_bar, 0, 0,
                                 int(width * fraction), self.progress.winfo_height())
            self.progress.itemconfigure(self._progress_bar, fill=colour)
        except tk.TclError:
            return

    def _paint_buttons(self, progress: dict[str, int]) -> None:
        active=any(t.active for t in self._visible_tasks())
        try:
            resumable = self.queue.paused or progress["paused"] > 0
            self.pause_btn.configure(text="▶ Продовжити" if resumable else "⏸ Пауза",
                                     fg=theme.FG)
            self.stop_btn.configure(fg=theme.FG if active else theme.FG_FAINT)
            has_failed = progress["errors"] > 0
            self.retry_btn.configure(fg=theme.FG if has_failed else theme.FG_FAINT)
            self.clear_btn.configure(
                fg=theme.FG if progress["done"] or progress["errors"] else theme.FG_FAINT)
        except tk.TclError:
            return
        hint = ""
        if self.queue.storage_fault:
            hint="Файл черги збережено. Відновіть його та перезапустіть IDE / Repair queue file and restart IDE."
        elif self.executor is not None and self.executor.stopped:
            hint = "виконання зупинено"
        elif self.queue.paused:
            hint = "черга на паузі"
        elif not progress["total"]:
            hint = "кроків немає"
        try:
            self.hint_label.configure(text=hint)
        except tk.TclError:
            pass

    def _paint_rows(self) -> None:
        """Перемалювати список кроків (лише коли вміст справді змінився)."""
        tasks = self._visible_tasks()
        signature = (self._chat_id(), i18n.get_lang(), tuple(
            (task.id, task.status, task.number, task.current_step,
             task.title, task.attempts, task.error, tuple(task.depends_on),
             len(task.history), task.recovery_required is True)
            for task in tasks
        ))
        selected = self.selected_id
        if signature == self._signature and selected == self._last_selected:
            return
        if self._scroll_job is not None:
            self.after_cancel(self._scroll_job)
            self._scroll_job=None
        try:
            previous_view=self.list_view.canvas.yview()[0] if self._signature and self._signature[0]==signature[0] else 0.0
        except (tk.TclError,IndexError):
            previous_view=0.0
        for row in self._rows.values():
            try:
                row.destroy()
            except tk.TclError:
                pass
        self._rows.clear()
        self._dots.clear()

        try:
            if tasks:
                if self.empty_label.winfo_manager():
                    self.empty_label.pack_forget()
            elif not self.empty_label.winfo_manager():
                self.empty_label.pack(anchor="w", padx=theme.SPACE_LG,
                                      pady=theme.SPACE_XL)
        except tk.TclError:
            pass

        for task in tasks:
            self._rows[task.id]=self._row(task)
        self._signature=signature
        self._last_selected=selected
        def restore_scroll():
            self._scroll_job=None
            if self._signature!=signature or self._chat_id()!=signature[0]:
                return
            try:
                self.list_view.sync_scrollregion()
                if self._signature==signature and self._chat_id()==signature[0]:
                    self.list_view.canvas.yview_moveto(previous_view)
            except tk.TclError:
                pass
        self._scroll_job=self.after_idle(restore_scroll)

    def _row(self, task: queue_engine.QueueTask) -> tk.Frame:
        status = task.status
        colour = STATUS_COLOURS.get(status, theme.FG)
        selected = task.id == self.selected_id
        bg = theme.BG_ACTIVE if selected else theme.BG_CARD

        row = tk.Frame(self.list_host, bg=self.list_host.cget("bg"),
                       cursor="hand2", takefocus=True, highlightthickness=0)
        row.surface = widgets.RoundedSurface(row, fill=bg,
            border=theme.ACCENT if selected else theme.BORDER, radius=10)
        row.pack(fill="x", padx=(theme.SPACE_MD, theme.SPACE_SM),
                 pady=(0, 6))
        row.columnconfigure(2, weight=1)

        # Номер кроку — обов'язковий, як у макеті («01», «02»).
        number = tk.Label(row, text=self._number(task), bg=bg, fg=theme.FG_FAINT,
                          font=("Consolas", 9), width=3, anchor="e")
        number.grid(row=0, column=0, sticky="n", padx=(theme.SPACE_SM, theme.SPACE_SM),
                    pady=(theme.SPACE_SM, 0))

        if status in (queue_engine.RUNNING, queue_engine.ANALYZING,
                      queue_engine.VERIFYING):
            dot = pulse.PulseDot(row, bg=bg, size=14, state=pulse.PulseDot.RUNNING)
            dot.set_colour(colour)
        else:
            dot = pulse.PulseDot(
                row, bg=bg, size=14,
                state=(pulse.PulseDot.DONE if status == queue_engine.DONE
                       else pulse.PulseDot.FAILED if status == queue_engine.FAILED
                       else pulse.PulseDot.IDLE))
        dot.grid(row=0, column=1, sticky="n", padx=(0, theme.SPACE_SM),
                 pady=(theme.SPACE_SM + 1, 0))
        self._dots[task.id] = dot

        title_colour = (theme.FG_BRIGHT if status in (queue_engine.RUNNING,
                                                      queue_engine.ANALYZING,
                                                      queue_engine.VERIFYING)
                        else theme.FG_FAINT if status in (queue_engine.DONE,
                                                          queue_engine.CANCELLED)
                        else theme.FG)
        wrap = max(160, min(520, self.list_host.winfo_width() - 120 or 320))
        title = tk.Label(row, text=task.title or task.text[:80], bg=bg,
                         fg=title_colour, font=theme.font(11),
                         justify="left", anchor="w", wraplength=wrap)
        title.grid(row=0, column=2, sticky="ew", pady=(theme.SPACE_SM, 0),
                   padx=(0, theme.SPACE_SM))

        # Статус — коротким бейджем праворуч.
        badge = tk.Label(row, text=STATUS_BADGES.get(status, status.upper()),
                         bg=bg, fg=colour, font=theme.font(9, "bold"), anchor="e")
        badge.grid(row=0, column=3, sticky="ne",
                   padx=(0, theme.SPACE_SM), pady=(theme.SPACE_SM + 2, 0))

        # Другий рядок: поточна операція або причина помилки.
        subtitle = task_executor.describe_status(task)
        if task.recovery_required is True:
            subtitle = "\n".join(filter(None, (subtitle, i18n.tr("operations.recovery_required"))))
        if subtitle and subtitle != task.status_label:
            sub = tk.Label(row, text=subtitle, bg=bg,
                           fg=(theme.WARN if task.recovery_required is True
                               else theme.ERROR if status == queue_engine.FAILED
                               else theme.FG_FAINT),
                           font=theme.font(8), justify="left", anchor="w",
                           wraplength=wrap)
            sub.grid(row=1, column=2, columnspan=2, sticky="ew",
                     padx=(0, theme.SPACE_SM), pady=(1, theme.SPACE_SM))
        else:
            spacer = tk.Frame(row, bg=bg, height=4)
            spacer.grid(row=1, column=2, sticky="ew")

        def select_row(_event=None):
            scope=self._chat_id()
            if self._selection_job is not None:
                self.after_cancel(self._selection_job)
            def apply_selection():
                self._selection_job=None
                if self._chat_id()==scope and any(item is task for item in self._visible_tasks()):
                    self.select(task.id)
            self._selection_job=self.after_idle(apply_selection)
            return "break"
        for widget in (row, *row.winfo_children()):
            widget.bind("<ButtonRelease-1>", select_row)
            widget.bind("<Button-3>", lambda e, t=task: self._task_menu(t, e))
        row.bind("<Return>", select_row)
        row.bind("<space>", select_row)
        row.bind("<FocusIn>", lambda _e: row.surface.set_surface(bg, theme.ACCENT))
        row.bind("<FocusOut>", lambda _e: row.surface.set_surface(
            bg, theme.ACCENT if selected else theme.BORDER))
        title.bind("<Double-1>", lambda _e, t=task: self._open_files(t))
        def fit(e):
            title.configure(wraplength=max(60, e.width - number.winfo_reqwidth()
                - dot.winfo_reqwidth() - badge.winfo_reqwidth() - 48))
            if subtitle and subtitle != task.status_label:
                sub.configure(wraplength=max(60, e.width - 94))
        row.bind("<Configure>", fit, add="+")
        return row

    def _task_menu(self, task: queue_engine.QueueTask, event) -> None:
        if not any(t is task for t in self._visible_tasks()):
            return
        def guarded(action):
            def invoke():
                if self.queue.storage_fault or not any(t is task for t in self._visible_tasks()):
                    self._notify(i18n.tr("result.scope_changed"))
                    return
                action()
            return invoke
        items: list[tuple[str,Optional[Callable[[],None]]]]=[]
        items.append(("Повторити крок",guarded(lambda:self._retry_id(task.id))))
        if task.status == queue_engine.PENDING:
            items.append(("Скасувати",guarded(lambda:(self.queue.cancel(task.id),self.refresh()))))
            items.append(("Вище",guarded(lambda:(self.queue.move(task.id,-1),self.queue.renumber(chat_id=self._chat_id()),self.refresh()))))
            items.append(("Нижче",guarded(lambda:(self.queue.move(task.id,1),self.queue.renumber(chat_id=self._chat_id()),self.refresh()))))
        items.append(("", None))
        items.append(("Показати змінені файли", lambda: self._open_files(task)))
        items.append(("Прибрати крок",guarded(lambda:(self.queue.remove(task.id),self.refresh()))))
        widgets.context_menu(self, items, event)

    def _retry_id(self, task_id: str) -> None:
        if not any(task.id==task_id for task in self._visible_tasks()):
            return
        if self.on_retry is not None:
            self.on_retry(task_id)
            return
        if self.queue.retry(task_id):
            self.refresh()

    def _open_files(self, task: queue_engine.QueueTask) -> None:
        """Відкрити файл, який змінив крок (перший зі списку)."""
        if not any(item is task for item in self._visible_tasks()):
            self._notify(i18n.tr("result.scope_changed"))
            return
        if self.on_show_results is not None:
            if any(item is task for item in self._visible_tasks()):
                self.on_show_results(task, "")
            else:
                self._notify(i18n.tr("result.scope_changed"))
            return
        if not task.files_changed:
            self._notify("Цей крок не змінював файлів.")
            return
        name = task.files_changed[0]
        if self.on_open_file is not None:
            self.on_open_file(name)
        else:
            self._notify(f"Змінений файл: {name}")

    # ── деталі ─────────────────────────────────────────────────────────────
    def _paint_details(self) -> None:
        task = self._selected()
        operations = operation_snapshot(getattr(task, "operation_summary", {}))
        recovery_required = getattr(task, "recovery_required", False) is True
        try:
            result_files = parse_artifacts(getattr(task, "result_files", []))
            results_invalid = False
        except (TypeError, ValueError):
            result_files = ()
            results_invalid = True
        results_truncated = getattr(task, "result_files_truncated", False) is True
        signature = (
            task.id if task is not None else "",
            task.status if task is not None else "",
            tuple((task.number,task.title,task.detail,task.goal,task.current_step,
                   task.attempts,task.error,task.result,tuple(task.files_changed),
                   len(task.history))) if task is not None else (),
            operations, recovery_required, result_files, results_invalid,
            results_truncated, i18n.get_lang(),
        )
        if signature == self._detail_signature:
            return
        self._detail_signature = signature

        for child in self.detail_body.winfo_children():
            try:
                child.destroy()
            except tk.TclError:
                pass
        if task is None:
            try:
                self.detail_title.configure(text="ВИБЕРИ КРОК")
            except tk.TclError:
                pass
            tk.Label(self.detail_body,
                     text="Клікни крок ліворуч, щоб побачити, що саме\n"
                          "мало бути зроблено і що зробила модель.",
                     bg=theme.BG_ALT, fg=theme.FG_FAINT, font=theme.font(8),
                     justify="left", anchor="w").pack(
                anchor="w", padx=theme.SPACE_SM, pady=theme.SPACE_SM)
            return

        try:
            self.detail_title.configure(text=f"КРОК {self._number(task)}")
        except tk.TclError:
            return
        wrap = max(160, self.detail_body.winfo_width() - 24 or 240)

        def section(text: str) -> None:
            tk.Label(self.detail_body, text=text, bg=theme.BG_ALT,
                     fg=theme.FG_FAINT, font=theme.font(7, "bold"),
                     anchor="w").pack(fill="x", padx=theme.SPACE_SM,
                                      pady=(theme.SPACE_SM, 1))

        def paragraph(text: str, *, colour: str = theme.FG_DIM) -> None:
            if not text:
                return
            tk.Label(self.detail_body, text=text, bg=theme.BG_ALT, fg=colour,
                     font=theme.font(8), justify="left", anchor="w",
                     wraplength=wrap).pack(fill="x", padx=theme.SPACE_SM, pady=(0, 2))

        section("ЩО ПОТРІБНО БУЛО ЗРОБИТИ")
        paragraph(task.title or task.text, colour=theme.FG)
        if task.detail:
            paragraph(task.detail)
        if task.goal:
            section("ЗАГАЛЬНА МЕТА")
            paragraph(task.goal[:400])

        section("СТАТУС")
        colour = STATUS_COLOURS.get(task.status, theme.FG)
        paragraph(f"{STATUS_BADGES.get(task.status, task.status.upper())}"
                  + (f" · {task.elapsed_text}" if task.elapsed_text else "")
                  + (f" · спроб: {task.attempts}" if task.attempts else ""),
                  colour=colour)
        if task.current_step:
            paragraph(task.current_step, colour=theme.ACCENT)

        section(i18n.tr("operations.title"))
        if recovery_required:
            paragraph(i18n.tr("operations.recovery_detail"), colour=theme.WARN)
        message = "operations.summary" if operations.status == "available" else "operations." + operations.status
        paragraph(i18n.tr(message, pending=operations.pending,
                          confirmed=operations.confirmed, uncertain=operations.uncertain),
                  colour=(theme.WARN if operations.status == "unavailable"
                          or operations.pending or operations.uncertain else theme.FG_DIM))
        if operations.status == "available":
            paragraph(i18n.tr("operations.recorded_note"))

        if task.depends_on:
            section("ЗАЛЕЖНОСТІ")
            blockers = self.queue.blocked_by(task)
            names = []
            for dep in task.depends_on:
                other = self.queue.get(dep)
                if other is None or other.chat_id!=task.chat_id or other.id==task.id:
                    names.append("Недоступна залежність / Unavailable prerequisite")
                    continue
                label = f"{self._number(other)} {other.title[:40]}"
                if other in blockers:
                    label += " (ще не завершено)"
                names.append(label)
            paragraph("\n".join(names) or "—")

        if task.tools:
            section("ІНСТРУМЕНТИ")
            paragraph(", ".join(task.tools))

        # ── журнал виконання: лише реальні події
        section("ЩО ЗРОБИЛА МОДЕЛЬ")
        entries = task.history[-self.MAX_LOG_ROWS:]
        if not entries:
            paragraph("Ще немає дій: крок не виконувався.", colour=theme.FG_FAINT)
        else:
            for entry in entries:
                kind = str(entry.get("kind") or "")
                text = str(entry.get("text") or "")
                stamp = _clock(entry.get("at"))
                entry_colour = {
                    "failed": theme.ERROR,
                    "error": theme.ERROR,
                    "done": theme.SUCCESS,
                    "verify": theme.PURPLE,
                    "tool": theme.FG,
                    "start": theme.ACCENT,
                    "paused": theme.WARN,
                    "retry": theme.WARN,
                }.get(kind, theme.FG_DIM)
                line = tk.Label(self.detail_body, text=f"{stamp}  {text[:300]}",
                                bg=theme.BG_ALT, fg=entry_colour,
                                font=("Consolas", 7), justify="left", anchor="w",
                                wraplength=wrap)
                line.pack(fill="x", padx=theme.SPACE_SM)

        if self.on_show_results is not None:
            section(i18n.tr("result.title"))
            paragraph(i18n.tr("result.cached_note"))
            review = ttk.Button(self.detail_body, text=i18n.tr("result.review"),
                                command=lambda item=task: self._open_files(item))
            review.pack(anchor="w", padx=theme.SPACE_SM, pady=(0, 4))
            review.bind("<Return>", lambda event, item=task: (self._open_files(item), "break")[1])
            if results_invalid:
                paragraph(i18n.tr("project_result.validation_unavailable"), colour=theme.WARN)
            elif not result_files:
                paragraph(i18n.tr("result.empty"))
            if results_truncated:
                paragraph(i18n.tr("result.latest_retained"), colour=theme.WARN)
            for artifact in result_files[:12]:
                label = tk.Label(self.detail_body,
                    text=artifact.path + " · " + i18n.tr("result.state." + artifact.status),
                    bg=theme.BG_ALT, fg=theme.ACCENT, font=theme.font(8),
                    anchor="w", justify="left", wraplength=wrap, cursor="hand2")
                label.pack(fill="x", padx=theme.SPACE_SM)
                label.bind("<Button-1>", lambda event, name=artifact.path, item=task:
                           self._open_named(name, item))
        elif task.files_changed:
            section("ЗМІНЕНІ ФАЙЛИ")
            for name in task.files_changed[:12]:
                row = tk.Frame(self.detail_body, bg=theme.BG_ALT, cursor="hand2")
                row.pack(fill="x", padx=theme.SPACE_SM)
                label = tk.Label(row, text=f"› {name}", bg=theme.BG_ALT,
                                 fg=theme.ACCENT, font=theme.font(8), anchor="w")
                label.pack(side="left")
                for widget in (row, label):
                    widget.bind("<Button-1>",
                                lambda _e, n=name: self._open_files(task)
                                if n is None else self._open_named(n))
                widgets.Tip(label, "Відкрити файл у редакторі")

        if task.error and task.status != queue_engine.FAILED:
            section("ПРИМІТКА")
            paragraph(task.error, colour=theme.WARN)
        if task.result:
            section("РЕЗУЛЬТАТ")
            paragraph(" ".join(task.result.split())[:800])

    def _open_named(self, name: str, task: Optional[queue_engine.QueueTask] = None) -> None:
        task=task if task is not None else self._selected()
        if task is None or not any(item is task for item in self._visible_tasks()):
            self._notify(i18n.tr("result.scope_changed"))
            return
        if self.on_show_results is not None:
            task = task if task is not None else self._selected()
            if task is not None and any(item is task for item in self._visible_tasks()):
                self.on_show_results(task, name)
            else:
                self._notify(i18n.tr("result.scope_changed"))
            return
        if self.on_open_file is not None:
            self.on_open_file(name)
        else:
            self._notify(f"Файл: {name}")


def _clock(stamp) -> str:
    """Час події у форматі ГГ:ХХ (або порожньо, якщо його немає)."""
    try:
        import time as _time

        return _time.strftime("%H:%M", _time.localtime(float(stamp)))
    except (TypeError,ValueError,OSError,OverflowError):
        return "--:--"


__all__ = ["STATUS_BADGES", "STATUS_COLOURS", "TaskCenter"]
