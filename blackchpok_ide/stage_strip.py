"""Смуга етапів над полем вводу: що агент робитиме й на чому він зараз.

Велике завдання агент розбиває на етапи, і людині треба бачити цей поділ
**у тому ж місці, де вона пише**, а не в окремій панелі:

    ┌──────────────────────────────────────────────────────────┐
    │ Етап 2 з 4 · blackchpok_ide/chat_mode_menu.py            │
    │ ◐ Об'єднати вкладки в один список                        │
    │   читання файлу · правка фрагмента                        │
    │ ✓ Додати іконки закриття й архівування                   │
    │ ○ Адаптивний розмір чату                                 │
    │ ○ Оновити документацію                                   │
    └──────────────────────────────────────────────────────────┘

Свідомі рішення:

* **кружечок, що крутиться**, а не статична крапка: поки етап виконується,
  видно рух — людина розуміє, що робота йде, а не зависла;
* **зелений ✓** після завершення: стан читається одним поглядом;
* **інструменти підписано людською мовою** («правка фрагмента»), а не
  назвами функцій — це підказка, що саме зараз відбувається;
* перемальовуємо лише коли вміст справді змінився: смуга живе над полем
  вводу, і зайва перебудова віджетів смикала б курсор.

Модуль має tkinter, тож логіка станів лежить у :mod:`task_plan`.
"""

from __future__ import annotations

import tkinter as tk
from tkinter import ttk
from typing import Callable, Optional, Sequence

from . import task_plan, theme, widgets, i18n

#: Період кадру спінера (мс).
SPIN_MS = 110
#: Кадри спінера: той самий «кружечок», що й у панелі справ.
SPIN_FRAMES = ("◜", "◝", "◞", "◟")


class StageStrip(tk.Frame):
    """Список етапів поточної задачі над композером."""

    #: Скільки етапів показуємо (решта — «і ще N»).
    VISIBLE = 6

    def __init__(self, master: tk.Misc, fonts: theme.Theme, *, compact: bool = False) -> None:
        super().__init__(master, bg=theme.BG_CARD, bd=0, highlightthickness=1,
                         highlightbackground=theme.BORDER_SOFT)
        self.fonts = fonts
        self.columnconfigure(0, weight=1)
        self._expanded = not compact
        self._stages: list[task_plan.Stage] = []
        self._goal = ""
        self._rows: list[tk.Widget] = []
        self._signature: tuple = ()
        self._spin_job: Optional[str] = None
        self._frame = 0
        self._marks: dict[int, tk.Label] = {}
        self.on_open: Optional[Callable[[], None]] = None
        self.on_studio: Optional[Callable[[], None]] = None
        self._build()
        self.bind("<Destroy>", self._on_destroy, add="+")
        self.bind("<Map>", lambda e: self._sync_spinner() if e.widget is self else None, add="+")
        self.bind("<Unmap>", lambda e: self._stop_spinner() if e.widget is self else None, add="+")
        self._language_root=self.winfo_toplevel()
        self._language_binding=self._language_root.bind(i18n.LANGUAGE_CHANGED,self._language_changed,add="+")

    # ── побудова ───────────────────────────────────────────────────────────
    def _build(self) -> None:
        head = tk.Frame(self, bg=theme.BG_CARD)
        head.grid(row=0, column=0, sticky="ew", padx=10, pady=(8, 3))
        head.columnconfigure(1, weight=1)
        widgets.HoverLabel(head, text="", icon="tasks", icon_size=20,
                           bg=theme.BG_CARD, fg=theme.ACCENT).grid(
                               row=0, column=0, rowspan=2, padx=(0, 8))
        self.title = tk.Label(head, text="", bg=theme.BG_CARD, fg=theme.ACCENT,
                              font=theme.font(9, "bold"), anchor="w")
        self.title.grid(row=0, column=1, sticky="w")

        self.goal_label = tk.Label(head, text="", bg=theme.BG_CARD, fg=theme.FG_DIM,
                                   font=theme.font(8), anchor="w")
        self.goal_label.grid(row=0, column=2, sticky="w", padx=(8, 0))

        self.detail_btn = widgets.HoverLabel(head, i18n.tr("chat.flow.collapse"), self._toggle_details,
            bg=theme.BG_CARD, fg=theme.FG_DIM, font=theme.font(9), padx=6, pady=3)
        self.detail_btn.grid(row=0, column=3, rowspan=2, sticky="e", padx=(5, 0))
        self.current_label = tk.Label(head, text="", bg=theme.BG_CARD, fg=theme.FG,
            font=theme.font(9), anchor="w", justify="left")
        self.current_label._ui_preserve_text = True
        self.current_label.grid(row=1, column=1, sticky="ew", pady=(1, 6))
        self.bind("<Configure>", lambda e: self.current_label.configure(
            wraplength=max(55, e.width - 224)), add="+")
        self.progress = ttk.Progressbar(head, mode="determinate", maximum=100, length=108)
        self.progress.grid(row=1, column=2, sticky="ew", padx=(8, 0), pady=(0, 5))
        # Compact ordered stage constellation. Lines show ordering, not
        # inferred dependencies or network transfers.
        flow=tk.Frame(self,bg=theme.BG_CARD)
        flow.grid(row=2,column=0,sticky="ew",padx=12,pady=(0,5))
        flow.columnconfigure(0,weight=1)
        self._flow=tk.Canvas(flow,height=36,bg=theme.BG_CARD,highlightthickness=0)
        self._flow.grid(row=0,column=0,sticky="ew")
        self._flow.bind("<Configure>",lambda e:self._paint_flow(),add="+")
        self._studio_button=ttk.Button(flow,textvariable=self._studio_caption(),command=self._open_studio)
        self._studio_button.grid(row=0,column=1,padx=(8,0))
        self._studio_button.configure(state="disabled")
        self._studio_button.grid_remove()
        self.list_host = tk.Frame(self, bg=theme.BG_CARD)
        self.list_host.grid(row=3, column=0, sticky="ew", padx=12, pady=(2, 8))
        self._show_details(self._expanded)
        self.grid_remove()

    def _show_details(self, expanded: bool) -> None:
        self._expanded = bool(expanded)
        if self._expanded:
            self.list_host.grid()
        else:
            self.list_host.grid_remove()
        self.detail_btn.configure(text=i18n.tr("chat.flow.collapse" if self._expanded else "chat.flow.expand"))

    def _studio_caption(self):
        self._studio_text=tk.StringVar(master=self,value=i18n.tr("chat.flow.open_studio"))
        return self._studio_text

    def set_studio_command(self,command):
        self.on_studio=command
        self._studio_button.configure(state="normal" if callable(command) else "disabled")
        # Legacy callers cannot reintroduce a separate Studio control.
        self._studio_button.grid_remove()

    def _open_studio(self):
        if self.on_studio is not None:
            self.on_studio()

    def _language_changed(self,event=None):
        self._studio_text.set(i18n.tr("chat.flow.open_studio"))
        self._show_details(self._expanded)
        self._paint()
        self._sync_spinner()

    def _toggle_details(self) -> None:
        self._show_details(not self._expanded)

    # ── дані ───────────────────────────────────────────────────────────────
    def _coerce_stages(self, stages):
        from . import task_plan
        out = []
        for idx, item in enumerate(stages or [], 1):
            if isinstance(item, str):
                out.append(task_plan.Stage(index=idx, text=item.strip(), state=task_plan.STAGE_PENDING))
            else:
                out.append(item)
        return out

    def set_stages(self, stages: Sequence[task_plan.Stage], *, goal: str = "") -> None:
        """Показати етапи задачі (перемальовує лише при зміні)."""
        stages = self._coerce_stages(stages)
        self._stages = list(stages or ())
        self._goal = " ".join((goal or "").split())
        signature = self._stage_signature()
        if signature == self._signature:
            self._sync_spinner()
            return
        self._signature = signature
        self._paint()
        self._sync_spinner()

    def _stage_signature(self) -> tuple:
        return (self._goal, tuple((s.index, s.text, s.state, tuple(s.tools))
                                  for s in self._stages))

    def update_stage(self, index: int, state: str) -> None:
        """Оновити стан, видимі рядки та прогрес за фактичними етапами."""
        for stage in self._stages:
            if stage.index == index:
                stage.state = state
                signature = self._stage_signature()
                if signature != self._signature:
                    self._signature = signature
                    self._paint()
                self._sync_spinner()
                return

    def clear(self) -> None:
        """Прибрати смугу (нова задача або очищення чату)."""
        self._stages = []
        self._goal = ""
        self._signature = ()
        self._paint()
        self._sync_spinner()

    @property
    def stages(self) -> list[task_plan.Stage]:
        return list(self._stages)

    def running_index(self) -> int:
        """Індекс етапу, що виконується (-1, якщо такого немає)."""
        for stage in self._stages:
            if stage.running:
                return stage.index
        return -1

    # ── малювання ──────────────────────────────────────────────────────────
    @staticmethod
    def _colour_for(state: str) -> str:
        return {
            task_plan.STAGE_RUNNING: theme.ACCENT,
            task_plan.STAGE_DONE: theme.SUCCESS,
            task_plan.STAGE_FAILED: theme.ERROR,
        }.get(state, theme.FG_FAINT)

    def _paint(self) -> None:
        for row in self._rows:
            try:
                row.destroy()
            except tk.TclError:
                pass
        self._rows.clear()
        self._marks.clear()

        if not self._stages:
            self._paint_flow()
            try:
                self.grid_remove()
            except tk.TclError:
                pass
            return
        try:
            self.grid()
        except tk.TclError:
            return
        self._paint_title()
        self._paint_flow()

        hidden = max(0, len(self._stages) - self.VISIBLE)
        # Keep the running stage visible even when it is beyond row six.
        current = next((i for i, stage in enumerate(self._stages) if stage.running), 0)
        start = min(max(0, current - self.VISIBLE + 2), hidden)
        for stage in self._stages[start:start + self.VISIBLE]:
            self._rows.append(self._row(stage))
        if hidden:
            more = tk.Label(self.list_host, text=i18n.tr("chat.flow.more_open" if self.on_open else "chat.flow.more",count=hidden),
                            bg=theme.BG_CARD, fg=theme.FG_FAINT,
                            font=theme.font(8), anchor="w")
            more.pack(fill="x", padx=(18, 0), pady=(1, 0))
            if self.on_open:
                more.configure(cursor="hand2", takefocus=True)
                more.bind("<ButtonRelease-1>", lambda _e: self.on_open())
                more.bind("<Return>", lambda _e: self.on_open())
            self._rows.append(more)

    def _paint_title(self) -> None:
        total = len(self._stages)
        done = sum(1 for stage in self._stages if stage.state == task_plan.STAGE_DONE)
        running = next((i for i, stage in enumerate(self._stages, 1) if stage.running), 0)
        if running:
            head = i18n.tr("chat.flow.current",current=running,total=total)
        elif total and done == total:
            head = i18n.tr("chat.flow.complete",total=total)
        else:
            head = i18n.tr("chat.flow.count",done=done,total=total)
        try:
            self.title.configure(text=head)
            current = next((stage for stage in self._stages if stage.running), None)
            if current is None:
                current = next((stage for stage in self._stages if not stage.settled), None)
            if current is not None:
                summary = " ".join(str(current.text or "").split())
            else:
                summary = self._goal or (i18n.tr("chat.flow.complete",total=total) if done == total else i18n.tr("chat.flow.review"))
            self.current_label.configure(text=summary)
            percent = round(100 * done / total) if total else 0
            self.goal_label.configure(text=i18n.tr("chat.flow.progress",done=done,total=total,percent=percent))
            self.progress.configure(value=percent)
        except tk.TclError:
            pass

    def _paint_flow(self):
        c=self._flow
        if not c.winfo_exists():
            return
        c.delete("all")
        c.configure(bg=theme.BG_CARD)
        if not self._stages:
            return
        width=max(1,c.winfo_width())
        visible=min(12,max(1,(width-20)//32),len(self._stages))
        active=next((i for i,s in enumerate(self._stages) if s.running),0)
        start=min(max(0,active-visible//2),len(self._stages)-visible)
        stages=self._stages[start:start+visible]
        spacing=min(42,max(1,(width-20)//max(1,visible)))
        xs=[10+spacing//2+i*spacing for i in range(visible)]
        if len(xs)>1:
            c.create_line(xs[0],12,xs[-1],12,fill=theme.BORDER,width=2)
        for x,stage in zip(xs,stages):
            color=self._colour_for(stage.state)
            if stage.running:
                c.create_oval(x-10,2,x+10,22,outline=theme.ACCENT,width=1)
            c.create_oval(x-7,5,x+7,19,fill=theme.BG_CARD,outline=color,width=2)
            c.create_text(x,12,text=stage.mark,fill=color,font=theme.font(8))
            c.create_text(x,28,text=str(stage.index),fill=theme.FG_DIM,font=theme.font(7))
        # Actual stage indices are shown even in a truncated window.
        # The existing full plan remains available via the Plan control.

    def _row(self, stage: task_plan.Stage) -> tk.Widget:
        row = tk.Frame(self.list_host, bg=theme.BG_CARD, cursor="hand2")
        row.pack(fill="x", pady=2)
        row.columnconfigure(1, weight=1)

        colour = self._colour_for(stage.state)
        mark = tk.Label(row, text=stage.mark, bg=theme.BG_CARD, fg=colour,
                        font=theme.font(10), width=2, anchor="w")
        mark.grid(row=0, column=0, sticky="w", padx=(0, 2))
        self._marks[stage.index] = mark

        text = " ".join((stage.text or "").split())
        shown = text if len(text) <= 90 else text[:89] + "…"
        label = tk.Label(row, text=shown, bg=theme.BG_CARD,
                         fg=theme.FG if stage.running else (
                             theme.FG_FAINT if stage.settled else theme.FG_DIM),
                         font=theme.font(10), anchor="w", justify="left")
        label._ui_preserve_text = True
        label.grid(row=0, column=1, sticky="ew")
        row.bind("<Configure>", lambda e: label.configure(wraplength=max(80, e.width - 34)), add="+")

        # Підпис інструментів: лише в поточного етапу — інакше шум.
        tools = stage.tools_text()
        if stage.running and tools:
            hint = tk.Label(row, text=tools, bg=theme.BG_CARD, fg=theme.FG_FAINT,
                            font=theme.font(7), anchor="w", justify="left")
            hint.grid(row=1, column=1, sticky="ew")

        if self.on_open is not None:
            for widget in (row, mark, label):
                widget.bind("<ButtonRelease-1>", lambda _e: self.on_open())
        return row

    # ── спінер ─────────────────────────────────────────────────────────────
    def _sync_spinner(self) -> None:
        """Увімкнути обертання, якщо є етап у роботі; інакше зупинити."""
        index = self.running_index()
        if index < 0 or not self.winfo_viewable():
            self._stop_spinner()
            return
        if self._spin_job is None:
            self._spin_spin()

    def _spin_spin(self) -> None:
        self._spin_job = None
        index = self.running_index()
        if index < 0 or not self.winfo_viewable():
            return
        self._frame = (self._frame + 1) % len(SPIN_FRAMES)
        mark = self._marks.get(index)
        if mark is not None:
            try:
                mark.configure(text=SPIN_FRAMES[self._frame], fg=theme.ACCENT)
            except tk.TclError:
                return
        try:
            if self.winfo_exists():
                self._spin_job = self.after(SPIN_MS, self._spin_spin)
        except tk.TclError:
            self._spin_job = None

    def _stop_spinner(self) -> None:
        if self._spin_job is not None:
            try:
                self.after_cancel(self._spin_job)
            except (tk.TclError, ValueError):
                pass
            self._spin_job = None
        # Повертаємо статичні позначки всім, хто не в роботі.
        for stage in self._stages:
            mark = self._marks.get(stage.index)
            if mark is None or stage.running:
                continue
            try:
                mark.configure(text=stage.mark, fg=self._colour_for(stage.state))
            except tk.TclError:
                continue

    def stop_timers(self) -> None:
        """Зупинити спінер (закриття вікна або очищення стрічки)."""
        self._stop_spinner()

    def _on_destroy(self, event=None) -> None:
        if event is not None and getattr(event, "widget", self) is not self:
            return
        self._stop_spinner()
        if self._language_binding:
            try:
                self._language_root.unbind(i18n.LANGUAGE_CHANGED,self._language_binding)
            except tk.TclError:
                pass


__all__ = ["StageStrip"]
