# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-05/06 attachment composer admission, bypass text-only planning, restore pending chips on done.
# Remaining: full UI lifecycle, hot-queue ownership, physical Tk acceptance and large chat rendering.
"""Права панель агента: стрічка повідомлень, виклики інструментів, композер.

Повідомлення малюються картками в прокручуваному полотні — так само, як у
сучасних агентних інтерфейсах: окремий блок для запиту користувача, окремий
для відповіді, окремі рядки для викликів інструментів.
"""

from __future__ import annotations

from collections import deque
from collections.abc import Sequence
import difflib
import logging
import queue
import re
import threading
import time
import tkinter as tk
from pathlib import Path
from types import SimpleNamespace
from tkinter import filedialog
from typing import Callable, Optional

from . import (autonomy, command_menu, deep_mode, deep_view, effort, markdown_view,
               message_parts, model_menu, permissions, planner, safe,
               slash_commands, stage_strip, stats_bar, task_plan, theme, thumbs,
               voice, voice_panel, widgets, work_log)
from .agent import AgentEvent, AgentRunner, TURN_DISPLAY_EVENTS
from .agent_tools import ToolRegistry
from .config import Settings
from . import i18n, icons, file_evidence, response_engine
from .chat_activity_view import (activity_from_meta, activity_to_meta,
                                 project_activity, result_group)
from .chat_activity_ribbon import ActivityRibbon
from . import project_results
from .project_results_view import ProjectResultsView

LOG = logging.getLogger("blackchpok.chat")

ROLE_USER = "ВИ"
ROLE_AGENT = "АГЕНТ"
ROLE_TOOL = "ІНСТРУМЕНТ"

#: Скільки повідомлень показувати при відкритті збереженого чату.
#: Довгі розмови малюються помітно довше, тож у стрічку йде останній
#: «хвіст» — решта лишається у сховищі й доступна через експорт.
HISTORY_RENDER_LIMIT = 200

#: Скільки рядків однієї відповіді показувати, якщо розмір ще не задано.
#: Вікно IDE перераховує це адаптивно до екрана (див. :meth:`set_max_lines`).
_DEFAULT_BODY_LINES = 60

#: Інструменти, чий результат — ЦЕ вміст файлу.
#:
#: Їхній результат НЕ виводимо в стрічку чату: людина просила «прочитай
#: файл», а не «покажи код». Раніше кожен ``read_file`` вивалював у чат
#: сотні рядків коду (з номерами рядків), стрічка розросталась, прокрутка
#: смикалась, а власне відповідь агента губилась під простирадлом коду.
#: Отриманий результат доступний за кліком у вбудованому перегляді
#: чату (``_show_full``).
QUIET_RESULT_TOOLS = frozenset({"read_file", "read_files"})

#: Абсолютний запобіжник: довший текст показуємо з власною прокруткою.
#: Полотно Tk перестає малювати вміст під ~24 000 px, тож відповідь на
#: тисячі рядків усе одно треба обмежити — інакше вона просто зникне.
_HARD_TEXT_LINES = 400

#: Скільки разів опитувати планувальник, перш ніж здатись і почати без плану.
#:
#: 150 мс × 120 = 18 с. Цього досить, щоб локальна модель склала план, і
#: мало, щоб користувач не чекав вічно: раніше ліміту не було взагалі й
#: спінер «міркую…» міг висіти безкінечно (див. ``_poll_planner``).
PLANNER_DEADLINE_TICKS = 120

#: Пауза між повторними прокрутками вниз після завершення ходу агента (мс).
SETTLE_SCROLL_MS = 70
#: Скільки разів повторювати прокрутку (див. :meth:`ChatPanel._settle_scroll`).
SETTLE_SCROLL_TRIES = 3

#: Скільки запитів можна додати «на льоту», поки агент працює.
#:
#: Без межі випадкові натискання Enter накопичували б десятки задач, і
#: агент працював би годинами, витрачаючи токени на те, що вже неактуальне.
HOT_QUEUE_LIMIT = 8


class _FollowUps(list[str]):
    """Each chat and workspace owns its own pause state."""
    paused = False


class Transcript:
    """Плоский текстовий журнал чату (для експорту, копіювання й тестів)."""

    def __init__(self) -> None:
        self._chunks: list[str] = []

    def add(self, text: str) -> None:
        if text:
            self._chunks.append(text)

    def clear(self) -> None:
        self._chunks.clear()

    def get(self, _start: str = "1.0", _end: str = "end") -> str:
        return "".join(self._chunks)

    def dump(self) -> str:
        return self.get()

    def __len__(self) -> int:
        return len(self._chunks)


class _MessageCard(tk.Frame):
    """Message surface with a fixed avatar column and selectable content."""

    GAP = 8

    #: Розмір іконок дій (pt). Було 8 — на 4K-екрані цілитись мишею важко.
    ACTION_FONT_SIZE = 12

    def _dedupe_header_icons(self, header_frame) -> None:
        try:
            seen = set()
            for child in list(header_frame.winfo_children()):
                txt = ""
                try:
                    txt = str(child.cget("text") or "").strip()
                except Exception:
                    pass
                if txt in ("\u21bb", "\U0001f4cb", "\u270e", "\u2715", "\u2713", "\u2192"):
                    if txt in seen:
                        child.destroy()
                    else:
                        seen.add(txt)
        except Exception:
            pass

    def __init__(self, master: tk.Misc, fonts: theme.Theme, role: str, *, accent: str = theme.FG_DIM,
                 bg: str = theme.BG_CARD) -> None:
        self.is_user = role == ROLE_USER
        # User requests are distinct cards; agent replies read as a clean
        # document on the conversation surface, rather than nested boxes.
        _card_bg = theme.BG_ELEVATED if self.is_user else theme.BG_CARD
        _stripe_col = theme.CHAT_USER if self.is_user else accent
        super().__init__(master, bg=master.cget("bg") if role else _card_bg, bd=0,
                         highlightthickness=0, highlightbackground=theme.BORDER)
        self.fonts = fonts
        self.role = role
        self._bg = _card_bg
        self._accent = _stripe_col
        bg = _card_bg

        self.surface = widgets.RoundedSurface(self, fill=_card_bg, border=theme.BORDER,
                                               radius=12) if role else None
        display_role = "Ви" if self.is_user else "Агент" if role == ROLE_AGENT else role
        if role in (ROLE_USER, ROLE_AGENT):
            avatar = tk.Canvas(self, width=34, height=34, bd=0,
                               highlightthickness=0, bg=bg, takefocus=0)
            avatar.pack(side="left", anchor="n", padx=(9, 0), pady=8)
            fill = theme.ACCENT_SOFT if role == ROLE_AGENT else theme.BG_ACTIVE
            avatar.create_oval(1, 1, 33, 33, fill=fill, outline="")
            if role == ROLE_AGENT:
                avatar._image = icons.get_icon("agent", color=theme.ACCENT,
                                               size=21, master=avatar)
                avatar.create_image(17, 17, image=avatar._image)
            else:
                avatar.create_oval(13, 8, 21, 16, outline=theme.FG_BRIGHT, width=2)
                avatar.create_arc(9, 17, 25, 29, start=0, extent=180,
                                  style="arc", outline=theme.FG_BRIGHT, width=2)
            self.avatar = avatar

        body = tk.Frame(self, bg=_card_bg, bd=0, highlightthickness=0)
        body.pack(side="left", fill="both", expand=True, padx=(9, 10), pady=(6, 9))
        head = tk.Frame(body, bg=bg)
        head.pack(fill="x", pady=(0, 1))
        self._head = head
        self.role_label = tk.Label(head, text=display_role, bg=bg,
                                   fg=theme.ACCENT if role == ROLE_AGENT else theme.FG_BRIGHT,
                                   font=theme.font(10, "bold"))
        self.role_label.pack(side="left")

        #: Рядок дій — постійна частина підпису, праворуч. Він ЗАВЖДИ на
        #: місці: жодного ``place``/``grid_remove`` на наведення, тому
        #: іконки не дьоргаються й не перекривають текст.
        self.extra = tk.Frame(head, bg=bg)
        self.extra.pack(side="right")
        self._actions_visible = True

        self.time_label = tk.Label(head, text=time.strftime("%H:%M"), bg=bg,
                                   fg=theme.FG_DIM, font=theme.font(9))
        self.time_label.pack(side="right", padx=(0, theme.SPACE_SM))
        if not role:
            # Службові картки (журнал, diff) мають власний заголовок.
            head.pack_forget()

        #: Чи можна взагалі показувати кнопки дій (службові картки — ні).
        self.head_allowed = bool(role)

        self.content = tk.Frame(body, bg=bg)
        self.content.pack(fill="both", expand=True)

    def _show_actions(self, visible: bool) -> None:
        """Сумісність: кнопки дій тепер видимі постійно.

        Метод лишається, бо його кличуть старі місця й тести; ховати рядок
        більше не треба — саме приховування й було причиною «дьоргання».
        """
        return

    def add_action(self, text: str, command: Callable[[], None], tooltip: str = "") -> tk.Label:
        _raw_t = str(text or "").strip()
        _tip = str(tooltip or "").strip()
        _low_tip = _tip.lower()
        if "\u043a\u043e\u043f\u0456" in _low_tip or _raw_t in ("\U0001f4cb", "\u2398"):
            _clean_label = i18n.tr("copy")
            _act_key = "copy"
        elif "\u043f\u043e\u0432\u0442\u043e\u0440" in _low_tip or _raw_t in ("\u21bb", "\u21ba", "\u21b6", "\u27f3"):
            _clean_label = i18n.tr("retry")
            _act_key = "retry"
        elif "\u0440\u0435\u0434\u0430\u0433" in _low_tip or _raw_t in ("\u270e", "\u270f", "\u270d"):
            _clean_label = i18n.tr("edit")
            _act_key = "edit"
        elif "\u043f\u0440\u043e\u0434\u043e\u0432\u0436" in _low_tip or _raw_t in ("\u2192", "\u21e5", "\u25b6"):
            _clean_label = i18n.tr("continue")
            _act_key = "continue"
        else:
            _clean_label = _raw_t
            _act_key = _tip or _raw_t
        icon = {"copy": "copy", "retry": "refresh", "edit": "edit", "continue": "play"}.get(_act_key)

        for _existing in list(self.extra.winfo_children()):
            try:
                if getattr(_existing, "_act_key", None) == _act_key:
                    _existing.set_command(command)
                    return _existing
            except Exception:
                pass

        label = widgets.HoverLabel(self.extra, text=_clean_label, command=command, bg=self._bg,
                                   fg=theme.FG_DIM, hover_fg=theme.FG_BRIGHT,
                                   font=theme.font(9),
                                   padx=8, pady=4, anchor="center")
        label._act_key = _act_key
        if icon:
            label._vec_img_ref = icons.get_icon(icon, color=theme.FG_DIM, size=20, palette=False, master=label)
            label._vec_locked = True
            label.configure(text="", image=label._vec_img_ref, compound="center")
        label.pack(side="left", padx=(2, 0))
        if tooltip or icon:
            widgets.Tip(label, tooltip or _clean_label)
        return label


def make_diff_lines(old_text: str, new_text: str) -> list[tuple[str, str]]:
    """Рядки unified diff для картки змін: [('add'|'del'|'ctx', text)]."""
    diff = difflib.unified_diff(
        (old_text or "").splitlines(), (new_text or "").splitlines(),
        lineterm="", n=2,
    )
    rows: list[tuple[str, str]] = []
    for line in list(diff)[2:]:
        if line.startswith("+") and not line.startswith("+++"):
            rows.append(("add", line[1:]))
        elif line.startswith("-") and not line.startswith("---"):
            rows.append(("del", line[1:]))
        else:
            rows.append(("ctx", line))
    return rows


class _QueueStrip(tk.Frame):
    """Компактний список черги завдань над полем вводу.

    Показує лише те, що потрібно бачити в розмові: що виконується зараз і
    що буде далі. Кожен рядок — один рядок тексту з маркером стану; повний
    список із керуванням лишається в панелі «Черга завдань».

    Чому тут, а не в сайдбарі: черга — це частина поточної роботи, і
    ховати її за перемикачем панелей означало постійно втрачати контекст.
    """

    #: Скільки задач показуємо (решта — «і ще N»).
    VISIBLE = 3

    def __init__(self, master: tk.Misc, fonts: theme.Theme) -> None:
        super().__init__(master, bg=theme.BG_ALT, bd=0, highlightthickness=0)
        self.fonts = fonts
        self.columnconfigure(0, weight=1)
        self._rows: list[tk.Widget] = []
        self._signature: tuple = ()
        self._build()

    def _build(self) -> None:
        self.header = tk.Frame(self, bg=theme.BG_ALT)
        self.header.grid(row=0, column=0, sticky="ew")
        self.header.columnconfigure(1, weight=1)

        self.title = tk.Label(self.header, text="", bg=theme.BG_ALT, fg=theme.FG_FAINT,
                              font=theme.font(9, "bold"), anchor="w")
        self.title.grid(row=0, column=0, sticky="w")

        self.more = tk.Label(self.header, text="", bg=theme.BG_ALT, fg=theme.FG_FAINT,
                             font=theme.font(8), anchor="e")
        self.more.grid(row=0, column=1, sticky="e")

        self.list_host = tk.Frame(self, bg=theme.BG_ALT)
        self.list_host.grid(row=1, column=0, sticky="ew", pady=(2, 0))
        self.grid_remove()

    def update_from(self, tasks, *, on_open=None) -> None:
        """Оновити список за задачами черги.

        ``tasks`` — послідовність об'єктів із полями ``text``, ``status``,
        ``from_user``. Перемальовуємо лише коли вміст справді змінився:
        метод кличеться часто, а перебудова віджетів на кожен тік помітна.
        """
        active = [task for task in (tasks or ())
                  if getattr(task, "status", "") in ("виконується", "очікує")]
        signature = tuple((getattr(t, "text", ""), getattr(t, "status", ""),
                           bool(getattr(t, "from_user", False))) for t in active)
        if signature == self._signature:
            return
        self._signature = signature

        for row in self._rows:
            try:
                row.destroy()
            except tk.TclError:
                pass
        self._rows.clear()

        if not active:
            try:
                self.grid_remove()
            except tk.TclError:
                pass
            return
        try:
            self.grid()
        except tk.TclError:
            return

        self.title.configure(
            text=f"Черга · {len(active)}" if len(active) != 1 else "Черга · 1 задача")
        hidden = max(0, len(active) - self.VISIBLE)
        self.more.configure(text=f"і ще {hidden}" if hidden else "")

        for task in active[: self.VISIBLE]:
            running = getattr(task, "status", "") == "виконується"
            mark = "◐" if running else "○"
            colour = theme.ACCENT if running else theme.FG_FAINT
            mine = bool(getattr(task, "from_user", False))
            row = tk.Frame(self.list_host, bg=theme.BG_ALT, cursor="hand2")
            row.pack(fill="x", pady=0)
            row.columnconfigure(1, weight=1)
            tk.Label(row, text=mark, bg=theme.BG_ALT, fg=colour,
                     font=theme.font(10)).grid(row=0, column=0, padx=(0, 4), sticky="w")
            text = " ".join(str(getattr(task, "text", "") or "").split())
            shown = text if len(text) <= 92 else text[:91] + "…"
            tk.Label(row, text=shown, bg=theme.BG_ALT,
                     fg=theme.FG if running else theme.FG_DIM,
                     font=theme.font(9), anchor="w", justify="left").grid(
                row=0, column=1, sticky="ew")
            if mine:
                tk.Label(row, text="від тебе", bg=theme.BG_ALT, fg=theme.ACCENT,
                         font=theme.font(8)).grid(row=0, column=2, padx=(6, 0), sticky="e")
            if on_open is not None:
                for widget in row.winfo_children():
                    widget.bind("<Button-1>", lambda _e: on_open())
                row.bind("<Button-1>", lambda _e: on_open())

            def _del_strip_task(t_obj=task, r_w=row):
                try:
                    top = self.winfo_toplevel()
                    q_eng = getattr(top, "queue", None) or getattr(getattr(top, "autonomous_engine", None), "queue", None)
                    tid = getattr(t_obj, "id", None)
                    if q_eng is not None and tid is not None and hasattr(q_eng, "cancel"):
                        q_eng.cancel(tid)
                    for attr in ("_tasks", "tasks", "_items", "items"):
                        lst = getattr(q_eng, attr, None)
                        if isinstance(lst, list):
                            lst[:] = [x for x in lst if getattr(x, "id", None) != tid and x is not t_obj]
                            if hasattr(q_eng, "_save"):
                                q_eng._save()
                except Exception:
                    pass
                try:
                    r_w.destroy()
                except Exception:
                    pass
                self._signature = ()

            del_lbl = tk.Label(row, text="\u2715", bg=theme.BG_ALT, fg=theme.ERROR,
                               font=theme.font(9, "bold"), cursor="hand2", padx=6)
            del_lbl.grid(row=0, column=3, padx=(6, 0), sticky="e")
            del_lbl.bind("<Button-1>", lambda _e, fn=_del_strip_task: (fn(), "break")[1])
            self._rows.append(row)


# Only preference flags; never put permission/security controls in this strip.
QUICK_AGENT_FLAGS = (
    ("memory_participates", "chat.quick_memory", "settings.memory_participation"),
    ("memory_dream", "chat.quick_dream", "settings.memory_dream"),
    ("memory_dream_web", "chat.quick_online", "settings.memory_dream_web"),
    ("self_learning", "chat.quick_learning", "chat.quick_learning_tip"),
    ("long_chat", "chat.quick_history", "settings.long_chat"),
)


class _QuickToggle(tk.Frame):
    """Compact keyboard-operable switch with explicit ON/OFF state."""

    def __init__(self, master, label_key, tip_key, command):
        super().__init__(master, bg=theme.BG_ALT, cursor="hand2", takefocus=True,
                         bd=0, highlightthickness=1, highlightbackground=theme.BG_ALT,
                         highlightcolor=theme.ACCENT)
        self.label_key = label_key
        self.command = command
        self.track = tk.Canvas(self, width=30, height=16, bd=0,
                               highlightthickness=0, bg=theme.BG_ALT, cursor="hand2")
        self.track.pack(side="left", padx=(2, 4))
        self.label = tk.Label(self, bg=theme.BG_ALT, font=theme.font(9),
                              cursor="hand2", padx=0, pady=2)
        self.label.pack(side="left", padx=(0, 3))
        for child in (self, self.track, self.label):
            child.bind("<Button-1>", self._invoke)
        self.bind("<space>", self._invoke)
        self.bind("<Return>", self._invoke)
        widgets.Tip(self.label, i18n.tr(tip_key))

    def _invoke(self, _event=None):
        self.focus_set()
        self.command()
        return "break"

    def paint(self, enabled, *, paused=False):
        self.configure(bg=theme.BG_ALT, highlightbackground=theme.BG_ALT,
                       highlightcolor=theme.ACCENT)
        self.track.configure(bg=theme.BG_ALT)
        self.track.delete("all")
        colour = theme.ACCENT if enabled and not paused else theme.BORDER
        self.track.create_oval(1, 2, 14, 15, fill=colour, outline=colour)
        self.track.create_rectangle(7, 2, 23, 15, fill=colour, outline=colour)
        self.track.create_oval(16, 2, 29, 15, fill=colour, outline=colour)
        x = 17 if enabled else 3
        self.track.create_oval(x, 4, x+9, 13, fill=theme.ON_ACCENT if enabled and not paused
                               else theme.FG_BRIGHT, outline="")
        state = "chat.quick_paused" if paused else ("chat.quick_on" if enabled else "chat.quick_off")
        self.label.configure(bg=theme.BG_ALT, fg=theme.FG if enabled and not paused else theme.FG_DIM,
                             text=f"{i18n.tr(self.label_key)} {i18n.tr(state)}")


class _ComposerPill(tk.Frame):
    """Пігулка вибору над полем вводу: «🗂 проєкт ▾» або «◈ режим ▾».

    Чому окремий віджет, а не ``Chip``: пігулка мусить показувати **стан**
    (теку проєкту, режим роботи) і міняти його випадаючим меню, а не просто
    виконувати дію. Тому тут дві частини — іконка з підписом і «▾», — і
    клік по будь-якій відкриває меню.

    Підпис ніколи не «бреше»: текст задає оболонка через
    :meth:`set_text` рівно тим значенням, яке справді застосоване.
    """

    def __init__(
        self,
        master: tk.Misc,
        fonts: theme.Theme,
        *,
        icon: str = "",
        text: str = "",
        command: Optional[Callable[[], None]] = None,
        tip: str = "",
        bg: str = "",
    ) -> None:
        # ``bg=""`` → беремо ``BG_INPUT`` ПІД ЧАС СТВОРЕННЯ, а не на імпорті.
        #
        # Раніше тут стояло ``bg: str = theme.BG_ACTIVE``, і значення
        # фіксувалось при завантаженні модуля: якщо тема в той момент була
        # темною, пігулка лишалась темною й у світлій темі — саме ті чорні
        # плашки над полем вводу.
        bg = bg or theme.BG_INPUT
        super().__init__(master, bg=bg, bd=0, highlightthickness=0, cursor="hand2")
        self._bg = bg
        self._command = command
        self._icon_text = icon
        self._arrow_text = "▾"
        self._fg = theme.FG
        self.icon = tk.Label(self, text=icon, bg=bg, fg=theme.FG_DIM,
                             font=theme.font(9), cursor="hand2")
        self.icon.pack(side="left", padx=(theme.SPACE_MD, theme.SPACE_XS), pady=4)
        self.label = tk.Label(self, text=text, bg=bg, fg=theme.FG,
                              font=theme.font(9), cursor="hand2", anchor="w")
        self.label.pack(side="left", pady=4)
        self.arrow = tk.Label(self, text=self._arrow_text, bg=bg, fg=theme.FG_FAINT,
                              font=theme.font(8), cursor="hand2")
        self.arrow.pack(side="left", padx=(theme.SPACE_XS, theme.SPACE_MD), pady=4)
        for widget in (self, self.icon, self.label, self.arrow):
            widget.bind("<Enter>", self._on_enter, add="+")
            widget.bind("<Leave>", self._on_leave, add="+")
            widget.bind("<Button-1>", self._on_click, add="+")
        if tip:
            widgets.Tip(self.icon, tip)

    def set_text(self, text: str, *, accent: bool = False) -> None:
        """Показати реальне значення (не припущення)."""
        self._fg = theme.FG_BRIGHT if accent else theme.FG
        try:
            self.label.configure(text=text or "", fg=self._fg)
        except tk.TclError:
            pass

    def set_icon(self, icon: str) -> None:
        try:
            self.icon.configure(text=icon or "")
        except tk.TclError:
            pass

    def set_command(self, command: Optional[Callable[[], None]]) -> None:
        self._command = command

    def _paint(self, colour: str) -> None:
        for widget in (self, self.icon, self.label, self.arrow):
            try:
                widget.configure(bg=colour)
            except tk.TclError:
                pass

    def _on_enter(self, _event=None) -> None:
        self._paint(theme.BG_HOVER)
        try:
            self.label.configure(fg=theme.FG_BRIGHT)
        except tk.TclError:
            pass

    def _on_leave(self, _event=None) -> None:
        self._paint(self._bg)
        try:
            self.label.configure(fg=self._fg)
        except tk.TclError:
            pass

    def _on_click(self, _event=None) -> None:
        if self._command is not None:
            self._command()


class ChatPanel(tk.Frame):
    """Чат: історія повідомлень, виклики інструментів, поле вводу."""

    def __init__(
        self,
        master: tk.Misc,
        fonts: theme.Theme,
        settings: Settings,
        registry: ToolRegistry,
        *,
        on_status: Optional[Callable[[str], None]] = None,
        on_open_file: Optional[Callable[[str, int], None]] = None,
        on_apply_code: Optional[Callable[[str, str], None]] = None,
        composer_parent: Optional[tk.Misc] = None,
    ) -> None:
        super().__init__(master, bg=theme.BG_ALT, bd=0, highlightthickness=0)
        self.fonts = fonts
        self.settings = settings
        self.registry = registry
        self.runner: Optional[AgentRunner] = None
        self.on_open_file = on_open_file
        self.on_status = on_status
        self.on_apply_code = on_apply_code
        self.chat_id_provider: Optional[Callable[[], str]] = None
        self.on_project_action = None
        self.on_project_refresh = None
        self._project_result_scope: dict = {}
        self._project_result_rows = ()
        self._project_result_status = ""
        self._project_result_revision = 0
        self.on_new_chat: Optional[Callable[[], None]] = None
        self.on_queue_task: Optional[Callable[[str], None]] = None
        #: Розбити велике завдання на кроки черги (див. :mod:`planner`).
        self.on_split_task: Optional[Callable[[str], None]] = None
        #: Автоматично розбивати великі завдання на кроки черги.
        self.auto_split: bool = True
        self.on_open_queue: Optional[Callable[[], None]] = None
        self.on_open_skills: Optional[Callable[[], None]] = None
        self.on_busy_change: Optional[Callable[[bool], None]] = None
        self.on_message: Optional[Callable[[str, str], None]] = None
        #: Поточний відкритий файл (для підказок над полем введення).
        self.current_path_provider: Optional[Callable[[], object]] = None
        #: Кожна подія агента (status / tool_call / tool_result / done) —
        #: для панелі «Справи», яка показує роботу крок за кроком.
        self.on_event: Optional[Callable[["AgentEvent"], None]] = None
        #: Агент питає «оновити файли на GitHub?». Оболонка показує кнопки
        #: «Так / Ні» й виконує відправку ЛИШЕ після згоди.
        self.on_git_offer: Optional[Callable[[dict], None]] = None
        #: Новий запит користувача — привід відкрити справу в панелі «Справи».
        self.on_case_start: Optional[Callable[[str], None]] = None
        self.on_permission_change: Optional[Callable[[str], None]] = None
        self.on_quick_flag: Optional[Callable[[str, bool], bool]] = None
        #: Зміна рівня свободи дій (кроки + уточнення). Це НЕ дозволи:
        #: права на файли й команди лишаються в ``on_permission_change``.
        self.on_set_autonomy: Optional[Callable[[str], None]] = None
        self.on_set_goal: Optional[Callable[[str], None]] = None
        self.on_feedback: Optional[Callable[[str], None]] = None
        self.on_pick_model: Optional[Callable[[], None]] = None
        self.on_export: Optional[Callable[[], None]] = None
        self.on_history: Optional[Callable[[], None]] = None
        self.on_use_skill: Optional[Callable[[str], None]] = None
        self.on_model_pick: Optional[Callable[[str], None]] = None
        self.on_voice_query: Optional[Callable[[str], None]] = None
        self.on_voice_action: Optional[Callable[[str], None]] = None
        #: Чи є робоча тека проєкту. Поки ``False``, чат не надсилає запитів:
        #: без теки агент правив би файли в домашній теці користувача.
        #: Оболонка підключає сюди ``self.has_project``.
        self.project_ready: Optional[Callable[[], bool]] = None
        #: Екран вибору теки треба показати замість чату (оболонка малює його).
        self.on_need_project: Optional[Callable[[], None]] = None
        #: Крок ПЕРЕД відправкою запиту — оболонка піднімає модель, якщо її
        #: вивантажив простій. Без цього кожен запит після 5 хв паузи падав
        #: із «модель недоступна» (реальний лог: старт 19:03, вивантаження
        #: 19:08, помилка 19:10 — модель «не стартувала», хоч стартувала).
        self.before_send: Optional[Callable[[], None]] = None
        # Повертає False, якщо запит не можна слати (тека чату недоступна).
        self.folder_guard: Optional[Callable[[], bool]] = None
        #: Назва чату змінилась — оболонка оновлює заголовок сесії.
        self.on_title_change: Optional[Callable[[str], None]] = None
        self.speak_last: bool = False
        self.on_effort_pick: Optional[Callable[[str], None]] = None
        #: Пігулка «робочий простір» над полем вводу: оболонка показує меню
        #: тек і застосовує вибір через ``set_workspace``.
        self.on_workspace_menu: Optional[Callable[["_ComposerPill"], None]] = None
        #: Пігулка «режим» над полем вводу: оболонка показує меню режимів.
        #: Визначити режим роботи з тексту запиту (кличемо ПЕРЕД стартом).
        self.on_auto_mode: Optional[Callable[[str], None]] = None
        self.on_mode_menu: Optional[Callable[["_ComposerPill"], None]] = None
        self.chat_model: str = ""
        self.chat_effort: str = effort.DEFAULT_EFFORT
        self._model_menu = None
        self.permission_mode: str = permissions.WORKSPACE
        self.plan_mode: bool = False
        self._menu = None
        self._menu_mode = ""
        self._events_after: Optional[str] = None
        #: Відкладена повторна прокрутка вниз (див. _settle_scroll).
        self._settle_scroll_after: Optional[str] = None
        self._composer_parent = composer_parent
        self._title_text: str = ""

        self.transcript = Transcript()
        self._pending_code: dict[str, str] = {}
        self._cards: list[tk.Frame] = []
        self._busy = False
        self._spinner_index = 0
        self._spin_after: Optional[str] = None
        self._tool_rows: dict[str, tk.Frame] = {}
        #: Журнал роботи поточної відповіді (згорнутий блок «Аналіз запиту»).
        self._log: Optional[work_log.WorkLog] = None
        self._log_card: Optional[tk.Frame] = None
        #: Живий вивід моделі (стрімінг): шматки тексту й тимчасова картка.
        self._stream_parts: list[str] = []
        self._stream_reasoning: list[str] = []
        self._stream_dirty = False
        self._stream_widget: Optional[tk.Text] = None
        self._stream_card: Optional[tk.Frame] = None
        #: Рендерер тимчасової картки стріму: текст форматується одразу,
        #: а не «сирим» до кінця генерації (див. _flush_stream).
        self._stream_renderer: Optional[markdown_view.MarkdownRenderer] = None
        #: Етапи, які агент побудував із кадру наміру (подія ``plan_step``).
        self._agent_plan_stages: list[task_plan.Stage] = []
        #: Останній власний запит користувача — для «редагувати» й «повторити».
        self._last_user_text: str = ""
        self._pending_role: Optional[tuple[str, str]] = None
        #: True, поки малюється збережена історія — тоді нічого не пишемо назад.
        self._replaying = False
        #: True, поки висоти карток вимірюються пакетом, а не по одній.
        self._batch_fits = False
        #: Тексти, чию висоту треба дорахувати пакетом (див. _fit_text).
        self._pending_fits: list[tuple[tk.Text, int]] = []
        #: Помилки озвучення з фонового потоку → головний потік.
        self._speech_errors: "queue.Queue[str]" = queue.Queue()
        self._body_lines = _DEFAULT_BODY_LINES
        #: Чи показувати ВМІСТ прочитаних файлів у стрічці чату.
        #:
        #: Типово ні: ``read_file`` — це робочий крок агента, а не відповідь
        #: людині. Коли користувач прямо просить «покажи код файлу», це
        #: вмикається (див. :meth:`set_show_file_content`).
        self._show_file_content = bool(
            getattr(getattr(settings, "ui", None), "show_file_content", False))
        #: Запобіжник для справді великих текстів (див. _HARD_TEXT_LINES).
        self._hard_line_limit = _HARD_TEXT_LINES
        #: Режим глибокого аналізу: картка сеансу й прапорець «не вмикати».
        self.deep_card: Optional[deep_view.DeepCard] = None
        self._deep_card_holder: Optional[tk.Frame] = None
        self.deep_enabled: bool = True
        #: Ціль поточної сесії (блок «Поточна ціль» у картці аналізу).
        self.current_goal: str = ""
        self._build()
        self._poll_events()
        # Ширина колонки змінюється — підписи мають переноситись заново.
        self.feed.bind("<Configure>", self._on_feed_resize, add="+")

    def _on_feed_resize(self, _event=None) -> None:
        """Оновити перенос у підписах, що мають фіксований wraplength.

        Тексти карток теж переносяться заново: на вужчому вікні рядків стає
        більше, і без перерахунку низ відповіді обрізався б (висота
        лишалась від широкої розкладки).
        """
        width = self._wrap_width()
        if width == getattr(self, "_last_wrap", 0):
            return
        self._last_wrap = width
        for card in self._cards:
            label = getattr(card, "wrap_label", None)
            if label is not None:
                try:
                    label.configure(wraplength=width)
                except tk.TclError:
                    pass
            widget = getattr(card, "text_widget", None)
            if widget is not None:
                try:
                    if widget.winfo_exists():
                        self._apply_fit(widget, getattr(card, "max_lines",
                                                        self._body_lines))
                except tk.TclError:
                    continue
            # Картка глибокого аналізу має свої підписи з переносом.
            deep = getattr(card, "deep", None)
            if deep is not None:
                try:
                    if deep.winfo_exists():
                        deep.apply_wrap(width - 24)
                except tk.TclError:
                    continue

    # ── сумісність зі старим API ───────────────────────────────────────────
    @property
    def history(self) -> Transcript:
        return self.transcript

    @property
    def input(self) -> tk.Text:
        return self.input_box

    # ── побудова ───────────────────────────────────────────────────────────
    def _build(self) -> None:
        self.columnconfigure(0, weight=1)
        # Match the reference: progress and collapsible work log above the
        # conversation; the transcript alone takes the flexible space.
        self.rowconfigure(0, weight=0)
        self.rowconfigure(1, weight=0)
        self.rowconfigure(2, weight=1)
        self.rowconfigure(3, weight=0)

        self.thoughts_dock = tk.Frame(
            self, bg=theme.BG_CARD, bd=0,
            highlightthickness=1, highlightbackground=theme.BORDER,
        )
        self.thoughts_dock.grid(row=1, column=0, sticky="ew", padx=theme.SPACE_LG, pady=(4, 10))
        self.thoughts_dock.columnconfigure(0, weight=1)
        self.thoughts_dock.grid_remove()

        _td_head = tk.Frame(self.thoughts_dock, bg=theme.BG_CARD)
        _td_head.grid(row=0, column=0, columnspan=2, sticky="ew", padx=10, pady=(4, 2))
        self._thoughts_title_lbl = widgets.HoverLabel(
            _td_head, text="Міркування агента", icon="agent", icon_size=20,
            command=lambda: self._show_timeline(
                "details" if self._timeline_mode == "collapsed" else "collapsed"),
            bg=theme.BG_CARD, fg=theme.FG_BRIGHT,
            font=theme.font(10, "bold"), padx=4, pady=4)
        self._thoughts_title_lbl.pack(side="left")

        self._thoughts_grip = tk.Frame(self.thoughts_dock, bg=theme.BORDER, height=5, cursor="sb_v_double_arrow")
        self._thoughts_grip.grid(row=3, column=0, columnspan=2, sticky="ew")
        def _start_thought_resize(e):
            self._thought_resize_y = e.y_root
            self._thought_resize_height = int(self._thoughts_text.cget("height"))
            self._thought_resize_pixels = int(self._thoughts_canvas.cget("height"))

        def _drag_thoughts(e):
            if self._timeline_mode == "collapsed":
                return
            delta = e.y_root - self._thought_resize_y
            self._set_timeline_size(self._thought_resize_height + delta // 20,
                                    self._thought_resize_pixels + delta)

        self._thoughts_grip.bind("<ButtonPress-1>", _start_thought_resize)
        self._thoughts_grip.bind("<B1-Motion>", _drag_thoughts)
        self._thoughts_grip.bind("<ButtonRelease-1>", lambda _e: self._save_timeline_size())
        self._thoughts_grip.bind("<Double-Button-1>", lambda _e: self._reset_timeline_size())
        widgets.Tip(self._thoughts_grip, "\u041f\u043e\u0442\u044f\u0433\u043d\u0456\u0442\u044c \u0432\u0433\u043e\u0440\u0443/\u0432\u043d\u0438\u0437, \u0449\u043e\u0431 \u0437\u043c\u0456\u043d\u0438\u0442\u0438 \u0432\u0438\u0441\u043e\u0442\u0443 \u0432\u0456\u043a\u043d\u0430 \u0434\u0443\u043c\u043e\u043a")

        self._thoughts_canvas = tk.Canvas(
            self.thoughts_dock, bg=theme.BG_CARD, height=96,
            bd=0, highlightthickness=0,
        )
        from tkinter import ttk as _ttk
        _st_sb = _ttk.Style()
        try:
            _st_sb.configure(
                "Thoughts.Vertical.TScrollbar",
                background=theme.BG_ELEVATED,
                troughcolor=theme.BG_CARD,
                bordercolor=theme.BG_CARD,
                arrowcolor=theme.FG_DIM,
                darkcolor=theme.BG_ELEVATED,
                lightcolor=theme.BG_ELEVATED,
            )
        except Exception:
            pass
        self._thoughts_scroll = _ttk.Scrollbar(
            self.thoughts_dock, orient="vertical",
            command=self._thoughts_canvas.yview,
            style="Thoughts.Vertical.TScrollbar",
        )
        self._thoughts_canvas.configure(yscrollcommand=self._thoughts_scroll.set, height=130)
        self._thoughts_canvas.grid(row=2, column=0, sticky="ew", padx=(6, 0), pady=(0, 4))
        self._thoughts_scroll.grid(row=2, column=1, sticky="ns", pady=(0, 4), padx=(0, 4))

        self._thoughts_text = tk.Text(
            self.thoughts_dock,
            height=5,
            bg=theme.BG_CARD,
            fg=theme.FG_DIM,
            font=theme.font(8),
            bd=0,
            highlightthickness=0,
            wrap="word",
            padx=8,
            pady=4,
            state="disabled",
            cursor="arrow",
        )
        self._thoughts_text.grid(row=2, column=0, sticky="nsew", padx=(4, 0), pady=(0, 4))
        self._thoughts_scroll.configure(command=self._thoughts_text.yview)
        self._thoughts_text.configure(yscrollcommand=self._thoughts_scroll.set)
        self._thoughts_text.configure(font=theme.font(10), spacing1=3, spacing3=3, padx=12, pady=8)
        self._restore_timeline_size()
        self._thoughts_text.tag_configure("stage", foreground=theme.FG_BRIGHT,
                                          font=theme.font(10, "bold"), spacing1=9, spacing3=4)
        self._thoughts_text.tag_configure("step_num", foreground=theme.FG_FAINT)
        self._thoughts_text.tag_configure("step", foreground=theme.FG, lmargin2=24)
        self._thoughts_text.tag_configure("copy_btn", foreground=theme.ACCENT, font=theme.font(8, "bold"))
        self._thoughts_text.tag_configure("thought_url", foreground=theme.ACCENT, underline=True)
        self._thoughts_text.bind("<Button-3>", self._thought_menu)
        self._thoughts_text.bind("<Shift-F10>", self._thought_menu)
        self._thoughts_text.bind("<Control-a>", lambda _event: (self._select_widget(self._thoughts_text), "break")[1])
        self._thoughts_text.bind("<Control-c>", lambda _event: (widgets.clipboard_copy(self._thoughts_text), "break")[1])
        self.after(350, self._load_thought_stages)
        self._thoughts_canvas.grid_remove()
        self._thoughts_body = tk.Frame(self._thoughts_canvas, bg=theme.BG_CARD)
        self._thoughts_body.columnconfigure(0, weight=1)
        _tb_win = self._thoughts_canvas.create_window((0, 0), window=self._thoughts_body, anchor="nw")
        self._thoughts_body.bind(
            "<Configure>",
            lambda _e: (self._thoughts_canvas.configure(scrollregion=self._thoughts_canvas.bbox("all")), self._thoughts_canvas.yview_moveto(1.0)),
        )
        self._thoughts_canvas.bind(
            "<Configure>",
            lambda e: self._thoughts_canvas.itemconfigure(_tb_win, width=e.width),
        )

        # The new tabs are projections of received events, not model claims.
        self._activity = work_log.ActivityLedger()
        # Each active turn owns its inline message; history cards are immutable.
        self._inline_activity_card = None
        self._activity_visual_dirty = False
        self._activity_visual_last = 0.0
        self._activity_visual_lang = i18n.get_lang()
        self._activity_text = tk.Text(self.thoughts_dock, height=int(self._thoughts_text.cget("height")),
            bg=theme.BG_CARD, fg=theme.FG, font=theme.font(10), wrap="word",
            bd=0, highlightthickness=0, padx=12, pady=8, state="disabled",
            cursor="arrow", yscrollcommand=self._thoughts_scroll.set)
        self._activity_text.grid(row=2, column=0, sticky="nsew", padx=(4, 0), pady=(0, 4))
        self._activity_text.grid_remove()
        self._activity_text.tag_configure("title", foreground=theme.FG_BRIGHT,
                                          font=theme.font(10, "bold"), spacing1=5)
        self._activity_text.tag_configure("action", foreground=theme.ACCENT, underline=True)
        self._activity_text.tag_configure("error", foreground=theme.ERROR)
        widgets.attach_edit_actions(self._activity_text, readonly=True)
        self._inline_result = None
        self.project_results_view = ProjectResultsView(
            self.thoughts_dock,
            on_action=lambda artifact, action: self.on_project_action(artifact, action)
            if callable(self.on_project_action) else None,
            on_refresh=lambda: self.on_project_refresh()
            if callable(self.on_project_refresh) else None)
        self.project_results_view.grid(row=2, column=0, columnspan=2, sticky="nsew",
                                       padx=4, pady=(0, 4))
        self.project_results_view.grid_remove()
        self._activity_back = _ttk.Button(_td_head, text=i18n.tr("activity.back"),
            command=lambda: self._show_timeline("results"))
        self._activity_copy = _ttk.Button(_td_head, text=i18n.tr("activity.copy_result"),
            command=self._copy_inline_result)

        # Collapsing the log changes only its presentation.
        self._timeline_mode = "collapsed"
        self._thoughts_text.grid_remove()
        self._thoughts_scroll.grid_remove()

        def _show_timeline(mode):
            self._timeline_mode = mode
            if mode != "result_detail":
                self._inline_result = None
                self._activity_back.pack_forget()
                self._activity_copy.pack_forget()
            if mode != "collapsed":
                self.thoughts_dock.grid()
            elif not getattr(self, "_thought_stages", ()) and not self._activity.rows:
                self.thoughts_dock.grid_remove()
            self._thoughts_text.grid_remove()
            self._thoughts_canvas.grid_remove()
            self._activity_text.grid_remove()
            self.project_results_view.grid_remove()
            self._thoughts_scroll.grid_remove()
            self._thoughts_grip.grid_remove()
            if mode == "text":
                self._thoughts_text.grid()
                self._thoughts_scroll.configure(command=self._thoughts_text.yview)
                self._thoughts_scroll.grid()
            elif mode == "details":
                self._thoughts_canvas.grid()
                self._thoughts_scroll.configure(command=self._thoughts_canvas.yview)
                self._thoughts_scroll.grid()
            elif mode == "files":
                self.project_results_view.grid()
            elif mode in ("commands", "results"):
                self._render_activity()
                self._activity_text.grid()
                self._thoughts_scroll.configure(command=self._activity_text.yview)
                self._thoughts_scroll.grid()
            elif mode == "result_detail":
                self._activity_back.configure(text=i18n.tr("activity.back"))
                self._activity_copy.configure(text=i18n.tr("activity.copy_result"))
                self._activity_back.pack(side="right")
                self._activity_copy.pack(side="right")
                self._activity_text.grid()
                self._thoughts_scroll.configure(command=self._activity_text.yview)
                self._thoughts_scroll.grid()
            if mode != "collapsed":
                self._thoughts_grip.grid()
            _td_btn.configure(text="▸" if mode == "collapsed" else "▾")
            for key, button in self._timeline_tabs.items():
                button.set_active(mode == key or (mode == "result_detail" and key == "results"))

        self._show_timeline = _show_timeline
        _td_btn = widgets.HoverLabel(
            _td_head, text="▸", command=lambda: _show_timeline(
                "details" if self._timeline_mode == "collapsed" else "collapsed"),
            bg=theme.BG_CARD, fg=theme.FG_DIM, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=theme.font(9, "bold"), padx=6, pady=0)
        _td_btn.pack(side="right")
        timeline_tabs = tk.Frame(self, bg=theme.BG)
        timeline_tabs.grid(row=3, column=0, sticky="ew",
                           padx=theme.SPACE_LG, pady=(2, 5))
        self._timeline_tabs = {}
        for key, label, icon in (("details", "Хід роботи", "tasks"),
                                 ("files", i18n.tr("result.files_tab"), "files"),
                                 ("commands", "Команди", "terminal"),
                                 ("results", "Результати", "models"),
                                 ("text", "Журнал", "list")):
            self._timeline_tabs[key] = widgets.HoverLabel(
                timeline_tabs, text=label, icon=icon, icon_size=14,
                command=lambda mode=key: _show_timeline(
                    "collapsed" if self._timeline_mode == mode else mode),
                bg=theme.BG_CARD, fg=theme.FG_DIM, active_bg=theme.ACCENT_SOFT,
                active_fg=theme.ACCENT, font=theme.font(9), padx=6, pady=5)

        def fit_tabs(event):
            columns = 5 if event.width >= 490 else 3 if event.width >= 290 else 2
            if columns == getattr(self, "_timeline_columns", None):
                return
            self._timeline_columns = columns
            for col in range(5):
                timeline_tabs.columnconfigure(col, weight=1 if col < columns else 0,
                                              uniform="timeline" if col < columns else "")
            for index, button in enumerate(self._timeline_tabs.values()):
                button.grid(row=index // columns, column=index % columns, sticky="ew",
                            padx=2, pady=2)

        timeline_tabs.bind("<Configure>", fit_tabs, add="+")
        fit_tabs(SimpleNamespace(width=500))
        _show_timeline("collapsed")

        # Заголовок сесії будує оболонка (він на всю ширину робочої області),
        # але стан («●», назва чату, спінер) живе тут. Ці два підписи —
        # носії стану: оболонка підключає до них свої видимі віджети через
        # :meth:`bind_header`, тож підпис моделі й статус не дублюються.
        self.title_label = tk.Label(self, text="")
        self.status_dot = tk.Label(self, text="●", fg=theme.FG_FAINT)
        self._model_label_text = ""

        # 1. Стрічка повідомлень — на всю ширину колонки діалогу.
        # Раніше вміст стискався до 920 px і центрувався: на широкому
        # моніторі розмова виглядала вузькою смужкою. Тепер ширина не
        # обмежена (0 = зайняти все), а відступи лишились невеликі.
        self.scroll = widgets.ScrollFrame(
            self, bg=theme.BG,
            max_content_width=int(getattr(self.settings.ui, "chat_max_width", 0)
                                  or theme.CHAT_MAX_WIDTH),
            gutter=theme.SPACE_MD,
        )
        self.scroll.grid(row=2, column=0, sticky="nsew")
        self.feed = self.scroll.inner
        self._feed_host_container = self.scroll


        # коли є що прокручувати.
        self.scroll_to_bottom_btn = tk.Label(
            self.scroll, text="⌄", bg=theme.BG_ELEVATED, fg=theme.FG_BRIGHT,
            font=theme.font(13, "bold"), padx=10, pady=0, cursor="hand2",
            bd=0, highlightthickness=1, highlightbackground=theme.BORDER,
        )
        self.scroll_to_bottom_btn.bind("<Button-1>",
                                       lambda _e: self._jump_to_bottom())
        widgets.Tip(self.scroll_to_bottom_btn, "Прокрутити вниз до останнього повідомлення")
        self._bottom_btn_visible = False
        # ── Кнопка має з'являтись і при РУЧНІЙ прокрутці ──────────────────
        # ``ScrollFrame`` кличе ``_on_scroll`` на кожну зміну положення
        # (колесо, смуга, ``yview_moveto``). Обгортаємо його, щоб кнопка
        # показувалась саме тоді, коли користувач пішов угору — інакше вона
        # з'являлась би лише після нової відповіді.
        original_on_scroll = self.scroll._on_scroll

        def _on_scroll(first: str, last: str) -> None:
            original_on_scroll(first, last)
            self._update_bottom_button()

        self.scroll._on_scroll = _on_scroll  # noqa: SLF001 - точка розширення

        # 2. Композер знизу — та сама ширина, що й стрічка.
        parent = getattr(self, "_composer_parent", None)
        self._own_composer = parent is None
        if self._own_composer:
            self.composer_column = widgets.CenteredColumn(
                self, bg=theme.BG_ALT,
                max_width=int(getattr(self.settings.ui, "chat_max_width", 0)
                              or theme.COMPOSER_MAX_WIDTH),
                gutter=theme.SPACE_MD,
            )
            self.composer_column.grid(row=4, column=0, sticky="ew")
            host = self.composer_column.inner
        else:
            host = parent

        self.bottom_box = tk.Frame(host, bg=theme.BG_ALT)
        self.bottom_box.columnconfigure(0, weight=1)
        self.bottom_box.rowconfigure(5, weight=1)

        # 2a2. Черга завдань — компактний список над полем вводу.
        # Раніше черга жила окремою панеллю в сайдбарі: щоб побачити, що
        # агент виконуватиме далі, треба було піти з чату. Тепер вона тут,
        # під рукою, і показує лише найважливіше.
        self.queue_strip = _QueueStrip(self.bottom_box, self.fonts)
        self.queue_strip.grid(row=1, column=0, sticky="ew", padx=theme.SPACE_SM,
                              pady=(0, theme.SPACE_SM))
        self.queue_strip.grid_remove()

        # 2a3. Етапи поточної задачі — там само, над композером: людина
        # бачить поділ великого завдання й те, на чому агент зараз стоїть,
        # не йдучи з поля вводу.
        self.stage_strip = stage_strip.StageStrip(self, self.fonts, compact=True)
        self.stage_strip.grid(row=0, column=0, sticky="ew", padx=theme.SPACE_LG,
                              pady=(4, 4))
        self.stage_strip.on_open = self._open_stage_details
        self.stage_strip.grid_remove()

        self.quick_flags_row = tk.Frame(self.bottom_box, bg=theme.BG_ALT)
        self.quick_flags_row.grid(row=2, column=0, sticky="ew", padx=theme.SPACE_SM, pady=(0, 2))
        self._quick_flags = {}
        for key, label, tip in QUICK_AGENT_FLAGS:
            self._quick_flags[key] = _QuickToggle(
                self.quick_flags_row, label, tip, lambda k=key: self._flip_quick_flag(k))
        self.refresh_quick_flags()

        # 2a4. Глибоке мислення — ОКРЕМА зона над формою, не в стрічці чату.
        # Раніше картка аналізу росла в чаті й витісняла форму вводу за
        # екран; користувач просив: «глибоке мислення має бути над формою
        # для вводу тексту ... а чат окремо зробити».
        self.thought_box = tk.Frame(self.bottom_box, bg=theme.BG_CARD, bd=0,
                                    highlightthickness=1,
                                    highlightbackground=theme.BORDER_SOFT)
        self.thought_box.grid(row=3, column=0, sticky="ew", padx=theme.SPACE_SM,
                              pady=(0, theme.SPACE_XS))
        self.thought_box.grid_remove()
        # Заголовок — клікабельний: ▾ розгортає повний текст думок, ▸ згортає.
        thought_head = tk.Frame(self.thought_box, bg=theme.BG_CARD, cursor="hand2")
        thought_head.pack(fill="x", padx=(6, 6), pady=(4, 0))
        self._thought_arrow = tk.Label(
            thought_head, text="▸", bg=theme.BG_CARD, fg=theme.FG_FAINT,
            font=theme.font(8), cursor="hand2")
        self._thought_arrow.pack(side="left")
        thought_title = tk.Label(thought_head, text="Міркування агента", bg=theme.BG_CARD,
                                 fg=theme.ACCENT, font=theme.font(10, "bold"),
                                 anchor="w", cursor="hand2")
        thought_title.pack(side="left", padx=(4, 0), pady=(3, 3))
        # Рядок поточного стану («працює…», «аналізую запит»).
        self._thought_label = tk.Label(
            self.thought_box, text="", bg=theme.BG_CARD, fg=theme.FG_DIM,
            font=theme.font(10), anchor="w", justify="left", wraplength=900)
        self._thought_label.pack(fill="x", padx=12, pady=(3, 8))
        self.thought_box.bind("<Configure>", lambda e: self._thought_label.configure(
            wraplength=max(100, e.width - 28)), add="+")
        # Тіло: повний текст думок у власній прокрутці, згорнуте типово.
        self._thought_body = tk.Frame(self.thought_box, bg=theme.BG_EDITOR)
        self._thought_text = tk.Text(
            self._thought_body, wrap="word", height=7, bd=0,
            highlightthickness=0, background=theme.BG_EDITOR,
            foreground=theme.FG, insertbackground=theme.FG_BRIGHT,
            font=self.fonts.mono_small if hasattr(self.fonts, "mono_small")
            else self.fonts.chat, padx=8, pady=6, spacing1=1, spacing3=2,
            cursor="arrow", selectbackground=theme.SELECTION,
            state="disabled")
        self._thought_scroll = tk.Scrollbar(self._thought_body, orient="vertical",
                                            command=self._thought_text.yview)
        self._thought_text.configure(yscrollcommand=self._thought_scroll.set)
        self._thought_scroll.pack(side="right", fill="y")
        self._thought_text.pack(side="left", fill="both", expand=True)
        self._thought_open = False
        for widget in (thought_head, self._thought_arrow, thought_title, self._thought_label):
            widget.bind("<ButtonRelease-1>", lambda _e: self._thought_toggle())
        self._thought_arrow.configure(takefocus=True)
        self._thought_arrow.bind("<Return>", lambda _e: self._thought_toggle())
        self._thought_arrow.bind("<space>", lambda _e: self._thought_toggle())

        # 2b. Сам композер: одна компактна картка, без «стіни» на весь екран.
        self._composer_grip = tk.Frame(self.bottom_box, bg=theme.BORDER_SOFT, height=4, cursor="sb_v_double_arrow")
        self._composer_grip.grid(row=4, column=0, sticky="ew", padx=theme.SPACE_MD, pady=2)
        self._grip_start_y = 0
        self._grip_start_sash = 0

        def _on_grip_press(ev) -> None:
            self._grip_start_y = ev.y_root
            top = self.winfo_toplevel()
            vs = getattr(top, "v_split", None)
            if vs is not None:
                try:
                    idx = max(0, len(vs.panes()) - 2)
                    self._grip_sash_idx = idx
                    self._grip_start_sash = int(vs.sashpos(idx))
                except Exception:
                    self._grip_start_sash = 0

        def _on_grip_drag(ev) -> None:
            top = self.winfo_toplevel()
            vs = getattr(top, "v_split", None)
            if vs is None or self._grip_start_sash <= 0:
                return
            try:
                idx = getattr(self, "_grip_sash_idx", max(0, len(vs.panes()) - 2))
                total_h = int(vs.winfo_height())
                dy = ev.y_root - self._grip_start_y
                new_sash = min(max(0, total_h - self.minimum_composer_height()),
                               max(160, self._grip_start_sash + dy))
                vs.sashpos(idx, new_sash)
                if hasattr(top, "layout"):
                    top.layout.set("composer_height", total_h - new_sash)
            except Exception:
                pass

        self._composer_grip.bind("<ButtonPress-1>", _on_grip_press)
        self._composer_grip.bind("<B1-Motion>", _on_grip_drag)

        def _reset_composer_height(_event) -> str:
            top = self.winfo_toplevel()
            split = getattr(top, "v_split", None)
            if split is not None and len(split.panes()) >= 2:
                self._grip_start_sash = 0
                split.sashpos(len(split.panes()) - 2,
                              max(0, split.winfo_height() - self.minimum_composer_height()))
                if hasattr(top, "layout"):
                    top.layout.set("composer_height", self.minimum_composer_height())
            return "break"

        self._composer_grip.bind("<Double-Button-1>", _reset_composer_height)
        self._composer_grip.bind("<Enter>", lambda _e: self._composer_grip.configure(bg=theme.ACCENT))
        self._composer_grip.bind("<Leave>", lambda _e: self._composer_grip.configure(bg=theme.BORDER_SOFT))
        widgets.Tip(self._composer_grip, "\u041f\u043e\u0442\u044f\u0433\u043d\u0456\u0442\u044c \u0432\u0433\u043e\u0440\u0443 \u0430\u0431\u043e \u0432\u043d\u0438\u0437, \u0449\u043e\u0431 \u0437\u043c\u0456\u043d\u0438\u0442\u0438 \u0432\u0438\u0441\u043e\u0442\u0443 \u043f\u043e\u043b\u044f \u0432\u0432\u043e\u0434\u0443")

        composer = widgets.Card(self.bottom_box, bg=theme.BG_INPUT,
                                border=theme.BORDER_SOFT, radius=14)
        composer.grid(row=5, column=0, sticky="nsew", padx=theme.SPACE_SM, pady=(0, 0))
        self.composer_card = composer
        box = composer.inner
        box.columnconfigure(0, weight=1)
        #: Поле вводу росте разом із композером.
        #:
        #: Раніше всі ряди картки мали ``weight=0``, поле вводу було рівно
        #: два рядки, а вся висота, яку користувач витягнув сашем, лишалась
        #: ПОРОЖНЬОЮ смугою під формою (вимога 21.11.2026: «внизу під цим
        #: вікном є пустий не задіяний корисний простір»). Тепер зайвий
        #: простір забирає саме поле вводу — тягнеш межу, і пишеш у більшому
        #: полі, а не дивишся на пусте тло.
        box.rowconfigure(1, weight=1)

        # 2b0. Дві пігулки над полем — робочий простір і режим роботи агента.
        #
        # Раніше теку й режим можна було змінити лише з шапки або з меню
        # проєкту. У роботі ж потрібно бачити й перемикати їх ТАМ, ДЕ ПИШЕШ
        # задачу: людина дивиться на поле вводу, а не на шапку. Пігулки
        # показують реальний стан (теку проєкту й режим), а натискання
        # віддають колбекам оболонки — самі вони нічого не міняють.
        # Ряди картки композера (саме в цьому порядку):
        #   0 — пігулки «робочий простір ▾» і «режим ▾»
        #   1 — поле вводу
        #   2 — рядок дій (＋, /, дозволи, модель, черга, голос, надіслати)
        #   3 — підказка під полем
        self.space_row = tk.Frame(box, bg=theme.BG_INPUT)
        self.space_row.columnconfigure(2, weight=1)
        self._input_live_bar = tk.Frame(box, bg=theme.BG_INPUT)
        self._input_live_bar.columnconfigure(1, weight=1)
        self._input_wave_canvas = tk.Canvas(self._input_live_bar, height=3, bg=theme.BG_INPUT, bd=0, highlightthickness=0)
        self._input_wave_canvas.grid(row=0, column=0, columnspan=3, sticky="ew", pady=(0, 3))
        self._input_live_dot = tk.Label(self._input_live_bar, text="\u25cf", bg=theme.BG_INPUT, fg=theme.ACCENT, font=theme.font(9, "bold"))
        self._input_live_dot.grid(row=1, column=0, padx=(theme.SPACE_LG, 5), pady=(0, 2))
        self._input_live_lbl = tk.Label(self._input_live_bar, text="Модель працює...", bg=theme.BG_INPUT, fg=theme.FG_BRIGHT, font=theme.font(8, "bold"), anchor="w")
        self._input_live_lbl.grid(row=1, column=1, sticky="ew", pady=(0, 2))
        self._input_live_timer = tk.Label(self._input_live_bar, text="0.0с", bg=theme.BG_INPUT, fg=theme.FG_DIM, font=theme.font(8), anchor="e")
        self._input_live_timer.grid(row=1, column=2, padx=(6, theme.SPACE_LG), pady=(0, 2))
        self._input_live_after = None
        self._input_live_t0 = 0.0
        self._input_live_phase = 0

        # ── ПІГУЛКИ ТЕКИ БІЛЬШЕ НЕМАЄ (21.11.2026) ────────────────────────
        # Вимога користувача: «Заборони змінювати привязку до однієї теки.
        # Як вже вибрав одну папку — один чат, то так і працюємо тут, прибери
        # кнопку з чату!».
        #
        # Навіщо прибрано. Пігулка дозволяла перемкнути теку ПРОСТО ПОСЕРЕД
        # розмови — і агент починав писати в інший проєкт, хоч людина цього
        # не просила. Тепер тека фіксується на чат: обрали один раз — і всі
        # кроки цього чату працюють лише там.
        #
        # Сам ``set_workspace`` лишається: він показує теку в підписі чату,
        # і його кличе вікно. Змінити теку можна лише в налаштуваннях або
        # створивши новий чат.
        self.workspace_btn = None

        # ── Пігулки режиму БІЛЬШЕ НЕМАЄ (20.11.2026) ──────────────────────
        # Вимога користувача: «прибери цей пункт, модель має працювати в
        # режимі агента та чату і використання будь-яких інструментів на
        # розсуд самої моделі». Індикатор «◈ Чат · агент відповідає текстом
        # і не чіпає файли» лишався єдиним місцем, де користувач бачив
        # обмеження, — і саме воно заважало: агент відмовлявся працювати з
        # файлами, бо попередня фраза розпізналась як «розмова».
        #
        # Тепер режим усередині лишається (він задає дозволи), але НЕ
        # показується й не обмежує набір інструментів: модель сама вирішує,
        # чи потрібен їй інструмент.
        self.mode_btn = None
        self.mode_caption = None

        self._prompt_templates = (
            ("\u2728 \u0421\u0442\u0432\u043e\u0440\u0438\u0442\u0438 \u0432\u0435\u0431\u0441\u0430\u0439\u0442", "\u0421\u0442\u0432\u043e\u0440\u0438 \u0441\u0443\u0447\u0430\u0441\u043d\u0438\u0439 \u0430\u0434\u0430\u043f\u0442\u0438\u0432\u043d\u0438\u0439 \u0432\u0435\u0431\u0441\u0430\u0439\u0442 \u0456 \u0437\u0430\u043f\u0443\u0441\u0442\u0438 \u0439\u043e\u0433\u043e \u0432 Live Preview"),
            ("\U0001f50d \u041f\u0435\u0440\u0435\u0432\u0456\u0440\u0438\u0442\u0438 \u043f\u0440\u043e\u0454\u043a\u0442", "\u041f\u0440\u043e\u0430\u043d\u0430\u043b\u0456\u0437\u0443\u0439 \u0441\u0442\u0440\u0443\u043a\u0442\u0443\u0440\u0443 \u043f\u0440\u043e\u0454\u043a\u0442\u0443 \u0442\u0430 \u0437\u043d\u0430\u0439\u0434\u0438 \u043c\u043e\u0436\u043b\u0438\u0432\u0456 \u043f\u043e\u043c\u0438\u043b\u043a\u0438"),
            ("\u26a1 \u041e\u043f\u0442\u0438\u043c\u0456\u0437\u0443\u0432\u0430\u0442\u0438 \u043a\u043e\u0434", "\u041f\u043e\u043a\u0440\u0430\u0449 \u0448\u0432\u0438\u0434\u043a\u043e\u0434\u0456\u044e \u0442\u0430 \u0447\u0438\u0441\u0442\u043e\u0442\u0443 \u043a\u043e\u0434\u0443 \u0432 \u043f\u043e\u0442\u043e\u0447\u043d\u043e\u043c\u0443 \u0444\u0430\u0439\u043b\u0456"),
        )
        self.input_box = tk.Text(
            box, height=2, width=30, wrap="word", bd=0, highlightthickness=0,
            background=theme.BG_INPUT, foreground=theme.FG, insertbackground=theme.FG_BRIGHT,
            font=self.fonts.chat, padx=theme.SPACE_LG, pady=theme.SPACE_MD,
            spacing1=1, spacing3=2, undo=True,
        )
        # ``sticky="nsew"``, а не лише ``ew``: поле вводу мусить забирати
        # залишок висоти композера. З ``ew`` воно лишалось рівно два рядки,
        # а вся витягнута сашем висота ставала порожньою смугою під формою.
        self.input_box.grid(row=1, column=0, sticky="nsew", padx=1, pady=(2, 0))
        self.input_box.bind("<Return>", self._on_return)
        self.input_box.bind("<Shift-Return>", lambda _e: None)
        self.input_box.bind("<Control-Return>", lambda _e: (self._send_from_box(), "break")[1])
        # Стандартні комбінації редагування. Без них Ctrl+A не виділяв текст,
        # і нове завдання дописувалося в кінець попереднього (перевірено:
        # п'ять окремих реплік склеїлись в одне повідомлення на 3324 символи).
        self.input_box.bind("<Control-a>", self._select_all)
        self.input_box.bind("<Control-A>", self._select_all)
        self.input_box.bind("<Control-c>", lambda _e: self._clip_copy())
        self.input_box.bind("<Control-v>", self._clip_paste)
        self.input_box.bind("<Control-x>", lambda _e: self._clip_cut())
        # ── Права кнопка в полі вводу (вимога 21.11.2026) ──────────────────
        # Гарячі клавіші були, а правий клік нічого не робив: людина, яка
        # звикла до контекстного меню, не могла ні вставити, ні скопіювати.
        self.input_box.bind("<Button-3>", self._input_menu)
        self.input_box.bind("<Shift-F10>", self._input_menu)
        self.input_box.bind("<<Modified>>", self._on_input_modified)
        self.input_prompt = tk.Label(self.input_box, text="Напишіть повідомлення агенту…",
                                     bg=theme.BG_INPUT, fg=theme.FG_DIM, font=self.fonts.chat,
                                     bd=0, highlightthickness=0, padx=0, pady=0,
                                     takefocus=False)
        self.input_prompt.bind("<Button-1>", lambda _event: self.input_box.focus_set())

        #: Смуга прикріплених зображень — над полем вводу.
        #:
        #: Показує, ЩО саме агент отримає разом із запитом. Раніше
        #: зображення тихо лягало в чергу моделі, і єдиним слідом був
        #: рядок у нотатках, який зникав зі стрічки.
        self.attachments_row = tk.Frame(box, bg=theme.BG_INPUT)
        self.attachments_row.grid(row=4, column=0, sticky="ew",
                                  padx=(theme.SPACE_MD, theme.SPACE_MD))
        self._attachment_chips: list[tk.Widget] = []
        self._refresh_attachments()

        #: Підказка в полі введення БІЛЬШЕ не вставляється як текст.
        #:
        #: Раніше ``_show_placeholder`` писав рядок усередину ``Text``, і
        #: користувач бачив «Напиши задачу агенту…» як звичайний вміст:
        #: курсор стояв усередині цього тексту, Backspace не працював,
        #: редагування йшло «крізь» підказку. Тепер підказку показує
        #: окремий ``hint_label`` під формою (``_refresh_hint``), а поле
        #: введення завжди містить рівно те, що набрав користувач.
        self._placeholder = ""
        self._placeholder_on = False
        #: Рядок-підказка під композером. Він НЕ перехоплює події мишею
        #: (``takefocus=0``, без cursor="hand2"), тому не заважає ставити
        #: курсор у поле введення.
        composer_footer = tk.Frame(box, bg=theme.BG_INPUT)
        composer_footer.grid(row=3, column=0, sticky="ew", padx=10, pady=(0, 4))
        self._prompt_templates_btn = widgets.HoverLabel(
            composer_footer, "Шаблони ▾", self._show_prompt_templates,
            bg=theme.BG_INPUT, fg=theme.FG_DIM, font=theme.font(8), padx=4, pady=1)
        self._prompt_templates_btn.pack(side="right")
        self.hint_label = tk.Label(
            composer_footer, text="", bg=theme.BG_INPUT, fg=theme.FG_FAINT,
            font=theme.font(8), anchor="w", justify="left",
        )
        self.hint_label.pack(side="left", fill="x", expand=True)
        self._refresh_hint()

        tools_row = tk.Frame(box, bg=theme.BG_INPUT)
        tools_row.grid(row=2, column=0, sticky="ew", padx=(theme.SPACE_MD, theme.SPACE_MD),
                       pady=(0, 4))
        self._composer_tools = tools_row
        tools_row.columnconfigure(2, weight=1)

        # Кнопка прикріплення: картинка й файл — РІЗНІ дії, тому й кнопки
        # різні. «＋» відкриває будь-який файл, «🖼» — одразу діалог
        # зображень. Раніше картинку можна було додати лише через «＋» і
        # вгадування типу за розширенням: користувач не бачив, що агент
        # узагалі вміє дивитись зображення.
        self.attach_btn = widgets.IconButton(tools_row, "＋", self._attach_file, bg=theme.BG_CARD,
                            fg=theme.FG, icon="paperclip", size=18, tooltip="Додати файл")
        self.attach_btn.grid(row=0, column=0, padx=(0, 4))
        self.commands_btn = widgets.IconButton(tools_row, "/", self.toggle_command_menu,
                                                bg=theme.BG_CARD, fg=theme.FG, icon="command", size=22)
        self.commands_btn.grid(row=0, column=1, padx=(0, 6))
        widgets.Tip(self.commands_btn, "\u041a\u043e\u043c\u0430\u043d\u0434\u0438 (/)")
        self.permission_label = None
        self.model_button = widgets.HoverLabel(
            tools_row, "Модель ▾", self.toggle_model_menu, bg=theme.BG_CARD,
            fg=theme.FG, font=theme.font(9), padx=8, pady=5)
        self.model_button.grid(row=0, column=3, sticky="e", padx=(0, 8))
        widgets.Tip(self.model_button, "\u041c\u043e\u0434\u0435\u043b\u044c \u0456 \u0437\u0443\u0441\u0438\u043b\u043b\u044f")
        self.mode_label = widgets.HoverLabel(
            tools_row, i18n.tr("followup.badge", count=0), self._show_hot_queue_popup,
            bg=theme.BG_INPUT, fg=theme.FG_FAINT, font=theme.font(8), padx=5)
        self.mode_label.grid(row=0, column=4, sticky="e", padx=(0, 8))
        self._queue_badge_job = self.after(500, self._tick_queue_badge)
        self.bind("<Destroy>", self._cancel_queue_badge, add="+")
        self.queue_btn = widgets.IconButton(tools_row, "\u2630", self._queue_current, bg=theme.BG_CARD, fg=theme.FG, icon="list", size=22, tooltip="\u0414\u043e\u0434\u0430\u0442\u0438 \u0432 \u0447\u0435\u0440\u0433\u0443 \u0437\u0430\u0432\u0434\u0430\u043d\u044c")
        self.queue_btn.grid(row=0, column=5, padx=(0, 4))
        self.stop_btn = widgets.IconButton(tools_row, "\u23f9", self.stop, bg=theme.BG_CARD, fg=theme.ERROR, icon="stop", size=22, tooltip="\u0417\u0443\u043f\u0438\u043d\u0438\u0442\u0438 \u0430\u0433\u0435\u043d\u0442\u0430")
        self.stop_btn.grid(row=0, column=6, padx=(0, 4))
        self.voice_settings = voice.VoiceSettings()
        self.voice_btn = voice_panel.VoiceButton(tools_row, self.fonts, settings=self.voice_settings, on_text=self._on_voice_text, on_status=self._note, bg=theme.BG_CARD)
        self.voice_btn.grid(row=0, column=7, padx=(0, 4))
        self.image_btn = widgets.IconButton(tools_row, "\U0001f5bc", self._attach_image_dialog, bg=theme.BG_CARD, fg=theme.FG, icon="image", size=22, tooltip="\u0414\u043e\u0434\u0430\u0442\u0438 \u0437\u043e\u0431\u0440\u0430\u0436\u0435\u043d\u043d\u044f")
        self.image_btn.grid(row=0, column=8, padx=(0, 6))
        self.send_btn = widgets.IconButton(tools_row, "\u27a4", self._send_from_box, bg=theme.ACCENT, fg=theme.ON_ACCENT, hover_bg=theme.ACCENT_HOVER, icon="send", size=26, tooltip="\u041d\u0430\u0434\u0456\u0441\u043b\u0430\u0442\u0438 (Enter)")
        self.send_btn.grid(row=0, column=9)

        # 2c. Смуга статистики контексту — тонкий рядок під композером.
        self.stats_bar = stats_bar.StatsBar(self.bottom_box, self.fonts, bg=theme.BG_ALT)
        self.stats_bar.grid(row=6, column=0, sticky="ew", padx=theme.SPACE_SM,
                           pady=(2, theme.SPACE_SM))

        self.free_ai_label = tk.Label(self.bottom_box, text=i18n.tr("chat.free_ai_idle"),
                                      bg=theme.BG_ALT, fg=theme.FG_DIM,
                                      font=theme.font(9), anchor="w", justify="left")
        self.free_ai_label.grid(row=7, column=0, sticky="ew", padx=theme.SPACE_SM, pady=(0, 2))

        # Композер у зовнішньому контейнері (для тестів і вбудовування).
        #
        # ``expand=True`` + ``pack_propagate(False)``: контейнер композера має
        # власну висоту (її задає вертикальний саш вікна), і картка
        # композера мусить зайняти ЇЇ ВСЮ. Раніше стояло ``expand=False``, а
        # потім ``pack_propagate(True)`` — контейнер стискався до висоти
        # вмісту, тож під формою лишалась мертва смуга: простір був, а поле
        # вводу не росло (скарга користувача 21.11.2026 про пустий простір
        # під полем вводу).
        if not self._own_composer:
            self.bottom_box.pack(fill="both", expand=True)
            try:
                self.bottom_box.pack_propagate(False)
            except tk.TclError:
                pass
        self.after(180, self._sync_input_height)

        # Показати поточний режим дозволів і модель одразу після побудови.
        self._paint_permission_label()
        self._paint_model_button()

        self._welcome()
        # Вузька колонка — приховуємо другорядні підписи, щоб не тіснити поле.
        self.bottom_box.bind("<Configure>", self._on_composer_resize, add="+")

    def _flip_quick_flag(self, key: str) -> None:
        if key not in self._quick_flags or self.on_quick_flag is None:
            return
        self.on_quick_flag(key, not bool(getattr(self.settings.agent, key, True)))
        self.refresh_quick_flags()

    def refresh_quick_flags(self) -> None:
        for key, control in self._quick_flags.items():
            enabled = bool(getattr(self.settings.agent, key, True))
            paused = enabled and key in ("memory_dream", "memory_dream_web") and (
                not self.settings.agent.memory_participates or
                (key == "memory_dream_web" and not self.settings.agent.memory_dream))
            control.paint(enabled, paused=paused)
        self._layout_quick_flags(self.bottom_box.winfo_width())

    def _layout_quick_flags(self, width: int) -> None:
        # Geometry is not yet known during construction. Start in the
        # reference layout and reflow on the first real Configure event.
        available = max(1, (width if width > 1 else 720) - 2 * theme.SPACE_SM)
        row = column = used = 0
        for control in self._quick_flags.values():
            size = control.winfo_reqwidth() + 6
            if column and used + size > available:
                row += 1
                column = used = 0
            position = (row, column)
            if getattr(control, "_quick_position", None) != position:
                control.grid(row=row, column=column, sticky="w", padx=(0, 6), pady=1)
                control._quick_position = position
            used += size
            column += 1
        self._quick_flag_rows = row + 1

    def minimum_composer_height(self) -> int:
        extra_row = 34 if getattr(self, "_composer_compact", False) else 0
        switches = 26 * getattr(self, "_quick_flag_rows", 1)
        return round((theme.COMPOSER_HEIGHT + extra_row + switches + 34) * max(1.0, theme.font_scale()))

    def _on_composer_resize(self, event=None) -> None:
        """Reflow the existing actions; no feature disappears in a narrow pane."""
        width = getattr(event, "width", 0) or self.bottom_box.winfo_width()
        if width <= 1:
            return
        self._layout_quick_flags(width)
        if getattr(self, "free_ai_label", None) is not None:
            self.free_ai_label.configure(wraplength=max(80, width - 2 * theme.SPACE_SM))
        # One row fits the reference-sized pane; high UI scales wrap earlier.
        compact = width < round(520 * theme.font_scale())
        if compact == getattr(self, "_composer_compact", None):
            return
        self._composer_compact = compact
        controls = (self.attach_btn, self.commands_btn, self.queue_btn,
                    self.stop_btn, self.voice_btn, self.image_btn, self.send_btn)
        for widget in (*controls, self.model_button, self.mode_label):
            widget.grid_forget()
        for column in range(10):
            self._composer_tools.columnconfigure(column, weight=0)
        if compact:
            self._composer_tools.columnconfigure(2, weight=1)
            self.model_button.grid(row=0, column=0, columnspan=5, sticky="w", pady=(0, 5))
            self.mode_label.grid(row=0, column=5, columnspan=2, sticky="e", pady=(0, 5))
            for column, widget in enumerate(controls):
                widget.grid(row=1, column=column, sticky="e" if column >= 2 else "w",
                            padx=(0, 2))
        else:
            self._composer_tools.columnconfigure(2, weight=1)
            self.model_button.grid(row=0, column=3, sticky="e", padx=(0, 8))
            self.mode_label.grid(row=0, column=4, sticky="e", padx=(0, 8))
            for column, widget in zip((0, 1, 5, 6, 7, 8, 9), controls):
                widget.grid(row=0, column=column, padx=(0, 4))
        self._paint_model_button()

    def _set_timeline_size(self, lines: int, pixels: int) -> None:
        self._thoughts_text.configure(height=max(3, min(24, int(lines))))
        self._thoughts_canvas.configure(height=max(70, min(420, int(pixels))))
        if hasattr(self, "_activity_text"):
            self._activity_text.configure(height=max(3, min(24, int(lines))))
        if hasattr(self, "project_results_view"):
            self.project_results_view.content.configure(height=max(3, min(24, int(lines))))

    def _restore_timeline_size(self) -> None:
        state = getattr(self.winfo_toplevel(), "layout", None)
        if state is not None:
            self._set_timeline_size(state.get("thoughts_lines", 5),
                                    state.get("thoughts_height", 130))

    def _save_timeline_size(self) -> None:
        state = getattr(self.winfo_toplevel(), "layout", None)
        if state is None:
            return
        from . import layout
        state.set("thoughts_lines", self._thoughts_text.cget("height"))
        state.set("thoughts_height", self._thoughts_canvas.cget("height"))
        layout.save(state)

    def _reset_timeline_size(self) -> str:
        self._set_timeline_size(5, 130)
        self._save_timeline_size()
        return "break"

    # ── стрічка ────────────────────────────────────────────────────────────
    def _welcome(self) -> None:
        card = _MessageCard(self.feed, self.fonts, "ПОРАДА", accent=theme.ACCENT)
        card.pack(fill="x", padx=2, pady=(2, 4))
        label = tk.Label(
            card.content,
            text=("Готовий до роботи. Опиши задачу — я прочитаю файли, внесу зміни "
                  "й перевірю результат.\nБез запущеної моделі працює вбудований "
                  "роутер команд («покажи файли», «дерево проєкту»)."),
            bg=theme.BG, fg=theme.FG_DIM, font=self.fonts.ui_small, justify="left",
            wraplength=self._wrap_width(),
        )
        label.pack(anchor="w")
        card.wrap_label = label  # type: ignore[attr-defined]
        self._cards.append(card)

    def _wrap_width(self) -> int:
        """Ширина тексту за фактичною шириною стрічки з урахуванням полів."""
        width = 0
        for candidate in (getattr(self, "feed", None),
                          getattr(getattr(self, "scroll", None), "canvas", None), self):
            try:
                if candidate is not None and candidate.winfo_exists():
                    width = candidate.winfo_width()
            except tk.TclError:
                width = 0
            if width > 40:
                break
        if width <= 40:
            width = self.settings.ui.chat_width
        return max(40, width - 2 * (theme.SPACE_LG + theme.SPACE_SM + 4))

    def _new_card(self, role: str, accent: str = theme.FG_DIM,
                  bg: str = theme.BG_CARD) -> _MessageCard:
        card = _MessageCard(self.feed, self.fonts, role, accent=accent, bg=bg)
        card.pack(fill="x", padx=theme.SPACE_MD, pady=(2, _MessageCard.GAP))
        self._cards.append(card)
        self._trim_cards()
        card.role_name = role
        return card

    def _trim_cards(self, limit: int = 120) -> None:
        # Під час відтворення історії ліміт має вмістити весь показаний
        # «хвіст», інакше щойно створені картки одразу знищуються.
        if self._replaying:
            limit = max(limit, HISTORY_RENDER_LIMIT)
        while len(self._cards) > limit:
            card = self._cards.pop(0)
            try:
                card.destroy()
            except tk.TclError:
                pass

    def _trim_to_height(self, budget: int) -> None:
        """Прибрати найстаріші картки, щоб стрічка вмістилась у ``budget``.

        Canvas у Tk має межу координат: нижче ~24 000 px вміст просто не
        малюється, хоч ``bbox`` й ``scrollregion`` рапортують його повним.
        Довга розмова (десятки тисяч пікселів) через це показувала порожній
        низ — саме там, де відповідь агента. Тому тримаємо сумарну висоту
        карток у межах ліміту, відрізаючи найстаріші.

        Висоти карток беруться з layout, який щойно завершився; якщо його
        ще немає (віджети створені, але не виміряні), висоту оцінюємо за
        вмістом тексту, щоб обрізання не «проскочило» повз мету.
        """
        if budget <= 0 or not self._cards:
            return

        def card_height(card) -> int:
            actual = card.winfo_height()
            estimated = card.winfo_reqheight()
            best = max(actual, estimated)
            if best > 4:
                return best
            # Ще не виміряно — рахуємо за текстом.
            widget = getattr(card, "text_widget", None)
            if widget is None:
                return 60
            try:
                content = widget.get("1.0", "end-1c")
                lines = int(widget.cget("height") or 1)
            except tk.TclError:
                return 60
            line_px = 20
            return max(40, lines * line_px + 45)

        heights = [card_height(card) for card in self._cards]
        total = sum(heights)
        removed = 0
        while total > budget and len(self._cards) > 1:
            self._cards.pop(0)
            total -= heights.pop(0)
            card = None
            removed += 1
        # Видаляємо з екрана стільки ж найстаріших карток.
        children = [child for child in self.feed.winfo_children()
                    if child.winfo_class() == "Frame"]
        for card in children[:removed]:
            try:
                card.destroy()
            except tk.TclError:
                pass
        if removed:
            self._note("Показано останні повідомлення — старіші лишились у сховищі.")

    def _body_text(self, card: _MessageCard, text: str, *, tag_colour: str = theme.FG,
                   font=None) -> tk.Text:
        widget = tk.Text(
            card.content, wrap="word", height=1, width=1, bd=0, highlightthickness=0,
            background=card._bg, foreground=tag_colour, insertbackground=theme.FG_BRIGHT,
            font=font or getattr(self.fonts, "chat_body", self.fonts.chat),
            padx=0, pady=0, spacing1=1, spacing3=2,
            state="disabled", cursor="arrow", selectbackground=theme.SELECTION,
        )
        widget.pack(fill="x")
        widget.configure(state="normal")
        widget.insert("1.0", text)
        widget.configure(state="disabled")
        self._track_text(card, widget, max_lines=self._body_lines, text=text)
        self._fit_text(widget)
        return widget

    def _track_text(self, card: _MessageCard, widget: tk.Text, *, max_lines: int,
                    text: str = "") -> None:
        """Запам'ятати текст картки, щоб перерахувати висоту при зміні ширини.

        ``text`` — САМЕ цей текст (питання або відповідь). Потрібен, щоб
        «копіювати цю відповідь» копіювало її, а не весь чат: раніше пункт
        меню брав ``transcript.get()`` і повертав усю розмову.
        """
        try:
            card.text_widget = widget  # type: ignore[attr-defined]
            card.max_lines = max_lines  # type: ignore[attr-defined]
            if text:
                card.text = text  # type: ignore[attr-defined]
        except tk.TclError:
            return
        self._bind_text_wheel(widget)
        widget.bind("<Button-3>", lambda event: self._text_menu(event, card))
        widget.bind("<Shift-F10>", lambda event: self._text_menu(event, card))

    def _bind_text_wheel(self, widget: tk.Text) -> None:
        """Колесо миші над текстом картки прокручує СТРІЧКУ, а не текст.

        ── ЩО БУЛО НЕ ТАК (скарга користувача 21.11.2026) ──────────────────
        «Коли наводжу на відповідь агента і прокручую колесом, відповідь
        зсувається». Причина: у кожному ``tk.Text`` картки є власне
        ``yview``, і класова прив'язка Tk ``<MouseWheel>`` крутить саме
        його. Висота віджета підганяється під вміст, але поки вона менша за
        текст (стрімінг, перерахунок переносу, великі відповіді), колесо
        зсувало рядки ВСЕРЕДИНІ картки — текст «їхав» і обрізався.

        Тепер ``<MouseWheel>`` на тексті картки перехоплюється й повертає
        ``"break"``: подія не доходить до класової прив'язки ``Text``, а
        прокручується спільна стрічка. Колесо працює однаково будь-де над
        розмовою.
        """
        def _wheel(event) -> str:
            try:
                self.scroll._on_wheel(event)      # noqa: SLF001 - спільна логіка
            except (tk.TclError, AttributeError):
                return "break"
            return "break"

        for sequence in ("<MouseWheel>", "<Button-4>", "<Button-5>"):
            try:
                widget.bind(sequence, _wheel, add="+")
            except tk.TclError:
                continue

    def _measure_width(self, widget: tk.Text | None = None) -> int:
        """Ширина в пікселях, за якою рахувати перенос рядків.

        Віджет, який ще не брав участі в layout, має ширину 1 px. Якщо
        покладатись на неї, кожен символ вважається окремим рядком і
        коротка відповідь «розтягується» до ліміту в 60–80 рядків — стрічка
        показує порожнечу замість тексту. Тому беремо реальну ширину, коли
        вона вже є, інакше — ширину стрічки.
        """
        try:
            pixels = widget.winfo_width() if widget is not None else 0
        except tk.TclError:
            pixels = 0
        if pixels <= 4:
            pixels = self._wrap_width()
        return max(80, int(pixels))

    def _estimate_lines(self, text: str, pixel_width: int) -> int:
        """Скільки екранних рядків займе текст за заданої ширини.

        Рахуємо перенос по словах метриками шрифту, не чекаючи layout:
        ``count("displaylines")`` залежить від фактичної ширини віджета, а
        під час відтворення історії її ще немає. Слово, довше за рядок,
        Tk переносить по символах — це теж враховано, інакше довгі шляхи й
        base64-рядки обрізались би знизу.
        """
        try:
            font = self.fonts.chat
            measure = font.measure
        except (AttributeError, tk.TclError):
            measure = lambda value: len(value) * 8  # noqa: E731 - запасний шлях
        width = max(1, int(pixel_width))
        try:
            space = max(0, int(measure(" ")))
            char_px = max(1, int(measure("0")))
        except (tk.TclError, TypeError):
            space, char_px = 8, 8
        total = 0
        for paragraph in (text or "").split("\n"):
            if not paragraph:
                total += 1
                continue
            line_width = 0
            lines = 1
            for word in paragraph.split(" "):
                try:
                    word_width = int(measure(word))
                except (tk.TclError, TypeError):
                    word_width = len(word) * char_px
                # Слово довше за рядок переноситься по символах.
                if word_width > width:
                    if line_width:
                        lines += 1
                        line_width = 0
                    lines += (word_width - 1) // width
                    line_width = word_width % width or width
                    continue
                if line_width and line_width + space + word_width > width:
                    lines += 1
                    line_width = word_width
                else:
                    line_width += (space if line_width else 0) + word_width
            total += lines
        return max(1, total)

    def _fit_text(self, widget: tk.Text, max_lines: int = 0) -> None:
        """Підігнати висоту тексту під вміст.

        ``update_idletasks()`` на кожній картці дорогий: tkinter щоразу
        перераховує layout усієї стрічки, тож N карток коштують O(N²) і
        довга розмова «зависає» при відкритті. Тому під час пакетного
        малювання (``_batch_fits``) вимір відкладається й робиться один раз
        у :meth:`_flush_pending_fits`.
        """
        limit = int(max_lines or 0) or self._body_lines
        if self._batch_fits:
            self._pending_fits.append((widget, limit))
            return
        self._apply_fit(widget, limit)

    def _apply_fit(self, widget: tk.Text, max_lines: int = 0) -> None:
        """Виставити висоту віджета за фактичною кількістю рядків.

        Раніше висота обрізалась на ``max_lines`` (12–70 залежно від екрана),
        і все, що не вміщалось, ховалось у **власній прокрутці** віджета —
        саме та смуга й з'являлась між відповідями агента.

        ``max_lines`` лишається параметром сумісності: якщо передано
        додатне число, воно діє як запобіжник від справді величезних
        текстів (сотні рядків), але типово не задається.

        ── ЧОМУ ПОРАХУНКУ БУЛО ЗАМАЛО (20.11.2026) ─────────────────────────
        ``_estimate_lines`` рахує перенос **наперед**, метриками шрифту. Це
        необхідно, коли layout ще не відбувся (відтворення історії), але
        оцінка періодично ЗАНИЖУЄ: відповідь «Привіт! Я в режимі «Чат» —
        тому лише підказую…» отримувала ``height=4``, тоді як Tk справді
        потребував 5 рядків. Власну прокрутку вимкнено (вона має бути в
        усієї стрічки), тож п'ятий рядок просто ЗНИКАВ: користувач бачив
        обірване речення («показати зелений результат. Далі ба…»).

        Тепер після першого лічильника перевіряємо СПРАВЖНЮ кількість
        ``displaylines`` — але лише коли віджет уже має ширину (інакше
        ``count`` дає сміття по 1 px). Розбіжність — це завжди недобір:
        краще на рядок більше, ніж втрачене слово.
        """
        try:
            text = widget.get("1.0", "end-1c")
        except tk.TclError:
            return
        # Хвіст із порожніх рядків не рахуємо: рендерер лишає під кодом
        # порожній рядок і роздільник, і ``count + 1`` перетворював їх на
        # дві-три порожні смуги під кожною відповіддю — саме та «дірка»,
        # яка розтягувала картку агента до половини екрана.
        text = (text or "").rstrip("\n")
        # ── Ширина для оцінки — ЦІЛЬОВА, а не поточна ─────────────────────
        # Під час розкладки картка буває тимчасово вузькою (1 px, потім
        # 413, 305, 217…). Оцінка на такій ширині давала 11–23 рядки, і
        # саме ця висота лишалась на екрані: наступний перерахунок чекав
        # зміни ``_wrap_width()``, а вона вже не змінювалась. Тому рахуємо
        # за тією шириною, яку текст СПРАВДІ отримає (``_wrap_width``).
        wrap = self._wrap_width()
        count = self._estimate_lines(text, wrap)
        limit = int(max_lines or 0) or self._hard_line_limit
        # ── Перевірка фактом, але лише на УСТАЛЕНІЙ ширині ────────────────
        # Коли віджет уже має цільову ширину, ``displaylines`` — джерело
        # істини: оцінка метриками періодично занижує (текст обрізався).
        measured = self._display_lines(widget) if self._width_settled(widget, wrap) else 0
        rows = max(count, measured)
        try:
            widget.configure(height=max(1, min(rows, limit)))
            # Власна прокрутка віджета не потрібна: вся стрічка і так
            # прокручується цілком.
            if self._text_has_yscroll(widget):
                widget.configure(yscrollcommand="")
        except tk.TclError:
            pass

    @staticmethod
    def _width_settled(widget: tk.Text, wrap: int) -> bool:
        """Чи віджет уже має цільову ширину (розкладка встигла).

        Текст у картці займає майже всю смугу; 12 px — запас на відступ і
        смугу прокрутки, а не на «ще не виміряно».
        """
        try:
            width = widget.winfo_width()
        except tk.TclError:
            return False
        return width > 4 and width >= max(1, int(wrap)) - 12

    @staticmethod
    def _display_lines(widget: tk.Text) -> int:
        """Скільки рядків віджет реально показує (0 — ширину ще не виміряно).

        Чому НЕ ``count(..., "displaylines")``. ``Text`` завжди містить
        неявний останній перевід рядка, тож ``count`` на ``"end"`` дає на
        одиницю більше, ніж видно (перевірено: «Привіт!» → 2, а рядок
        один). ``"end-1c"`` навпаки ЗАНИЖУЄ, коли рендерер лишив
        наприкінці ``\\n``: останній перенесений рядок не потрапляв у лік,
        і відповідь на 5 рядків давала 4 — саме той обрізаний текст, який
        бачив користувач.

        ``dlineinfo`` повертає геометрію рядка для конкретного індексу:
        беремо ОСТАННІЙ НЕПОРОЖНІЙ символ (хвіст із ``\\n`` не рахуємо, як
        і в оцінці метриками), і зсув цього символу дає точну кількість.
        """
        try:
            if widget.winfo_width() <= 4:
                return 0
            content = widget.get("1.0", "end-1c").rstrip("\n")
            if not content:
                return 1
            if widget.dlineinfo("1.0") is None:
                return 0
            # Індекс останнього видимого символу — без здогадів про ``end``.
            last_index = widget.index(f"1.0 + {len(content) - 1} chars")
            first = widget.dlineinfo("1.0")
            last = widget.dlineinfo(last_index)
        except (tk.TclError, ValueError):
            return 0
        if not first or not last:
            return 0
        line_height = int(first[3] or 0)
        if line_height <= 0:
            return 0
        return max(1, int(last[1]) // line_height + 1)

    @staticmethod
    def _text_has_yscroll(widget: tk.Text) -> bool:
        """Чи ввімкнено у віджета власну вертикальну прокрутку."""
        try:
            return bool(str(widget.cget("yscrollcommand") or "").strip())
        except tk.TclError:
            return False

    def _flush_pending_fits(self) -> None:
        """Порахувати висоти всіх відкладених текстів (без зайвого layout)."""
        pending, self._pending_fits = self._pending_fits, []
        for widget, max_lines in pending:
            try:
                if not widget.winfo_exists():
                    continue
            except tk.TclError:
                continue
            self._apply_fit(widget, max_lines)

    def _jump_to_bottom(self) -> None:
        """Прокрутити стрічку в самий низ (кнопка «⌄» по центру)."""
        try:
            self.scroll.sync_scrollregion()
            self.scroll.canvas.update_idletasks()
            self.scroll.canvas.yview_moveto(1.0)
        except tk.TclError:
            return
        self._update_bottom_button()

    def _update_bottom_button(self) -> None:
        """Показати кнопку «вниз» лише тоді, коли є що прокручувати.

        ``yview()`` повертає ``(верх, низ)`` як частки: ``(0.0, 1.0)`` —
        усе видно. Кнопка не потрібна, коли прокручувати нічого, інакше
        вона висіла б посеред короткої розмови без причини.
        """
        button = getattr(self, "scroll_to_bottom_btn", None)
        if button is None:
            return
        try:
            first, last = self.scroll.canvas.yview()
        except (tk.TclError, TypeError, ValueError):
            return
        # 0.995 — запас: частки округлюються, і низ майже завжди < 1.0.
        needed = float(last) < 0.995
        if needed == getattr(self, "_bottom_btn_visible", False):
            return
        self._bottom_btn_visible = needed
        try:
            if needed:
                # По центру по горизонталі, над нижнім краєм стрічки.
                button.place(relx=0.5, rely=1.0, y=-16, anchor="s")
                button.lift()
            else:
                button.place_forget()
        except tk.TclError:
            pass

    def _scroll_to_end(self) -> None:
        # Прокрутка — це повний перерахунок layout полотна; під час
        # відтворення історії достатньо одного разу в кінці.
        if self._replaying:
            return
        try:
            self.scroll.sync_scrollregion()
            self.scroll.canvas.update_idletasks()
            self.scroll.canvas.yview_moveto(1.0)
        except tk.TclError:
            pass
        # Ми щойно прокрутили вниз — кнопка «вниз» більше не потрібна.
        self._update_bottom_button()

    def _settle_scroll(self) -> None:
        """Прокрутити вниз ЩЕ РАЗ, коли layout справді дорахувався.

        Навіщо окремий відкладений крок. Наприкінці ходу агента картка
        відповіді тільки-но створена: її висота ще не врахована в області
        прокрутки (текст підганяється під вміст, блоки коду додають рядки).
        ``_scroll_to_end`` викликається одразу, рахує СТАРУ висоту й
        прокручує до старого низу — тому після завершення роботи
        користувач лишався всередині останньої відповіді й мусив
        прокручувати вручну.

        Тут прокрутка повторюється кілька разів із паузами: Tk встигає
        перерахувати розкладку, і низ справді видно.
        """
        self._scroll_to_end()
        self._settle_scroll_cancel()
        self._settle_scroll_step(0)

    def _settle_scroll_cancel(self) -> None:
        job = getattr(self, "_settle_scroll_after", None)
        if job is None:
            return
        try:
            self.after_cancel(job)
        except (tk.TclError, ValueError):
            pass
        self._settle_scroll_after = None

    def _settle_scroll_step(self, attempt: int) -> None:
        """Запланована повторна прокрутка (див. :meth:`_settle_scroll`)."""
        try:
            if not self._timer_alive():
                self._settle_scroll_after = None
                return
            self._settle_scroll_after = self.after(
                SETTLE_SCROLL_MS, lambda: self._settle_scroll_now(attempt))
        except tk.TclError:
            self._settle_scroll_after = None

    def _settle_scroll_now(self, attempt: int = 0) -> None:
        """Прокрутити до низу після перерахунку розкладки."""
        self._settle_scroll_after = None
        if self._replaying:
            return
        try:
            self.scroll.sync_scrollregion()
            self.scroll.canvas.update_idletasks()
            self.scroll.canvas.yview_moveto(1.0)
        except tk.TclError:
            return
        if attempt + 1 < SETTLE_SCROLL_TRIES:
            self._settle_scroll_step(attempt + 1)

    # ── сервіс ─────────────────────────────────────────────────────────────
    def attach_runner(self, runner: AgentRunner) -> None:
        self.runner = runner

    def set_model_label(self, text: str) -> None:
        """Показати активну модель у рядку композера (запасний шлях)."""
        limit = 28
        shown = text if len(text) <= limit else text[: limit - 1] + "…"
        self._model_label_text = shown
        if not self.chat_model:
            try:
                self.model_button.configure(text=f"⊟ {shown}" if text else "модель не вибрана",
                                            fg=theme.FG_DIM if text else theme.FG_FAINT)
            except (tk.TclError, AttributeError):
                pass

    def set_vision_detail(self, detail: str) -> None:
        """Запам'ятати, ЧОМУ модель бачить (або не бачить) зображення.

        Потрібно для чесної підказки при спробі прикріпити картинку:
        «немає mmproj» і «модель не мультимодальна» — різні причини й різні
        дії користувача.
        """
        self._vision_detail = str(detail or "")

    def set_online(self, online: bool, detail: str = "") -> None:
        try:
            self.status_dot.configure(fg=theme.SUCCESS if online else theme.ERROR)
        except (tk.TclError, AttributeError):
            pass
        if detail and self.on_status:
            self.on_status(detail)

    def set_context_limit(self, limit: int) -> None:
        """Розмір вікна контексту моделі — для відсотка заповнення."""
        try:
            self.stats_bar.set_limit(limit)
        except (tk.TclError, AttributeError):
            pass

    def set_max_lines(self, lines: int) -> None:
        """Скільки рядків показувати в одній відповіді (адаптивно до екрана).

        Картки вже намальовані — перераховуємо їхню висоту, інакше на
        меншому екрані відповідь обрізалась би там, де лишала місце на
        більшому.
        """
        limit = max(6, int(lines or 0) or _DEFAULT_BODY_LINES)
        if limit == self._body_lines:
            return
        self._body_lines = limit
        for card in list(self._cards):
            widget = getattr(card, "text_widget", None)
            if widget is None:
                continue
            try:
                if widget.winfo_exists():
                    self._apply_fit(widget, limit)
                    card.max_lines = limit
            except tk.TclError:
                continue

    def set_queue_count(self, count: int, tasks=None) -> None:
        """Оновити підпис і компактний список черги над полем вводу."""
        text = "Черга: 0" if count <= 0 else f"Черга: {count}"
        try:
            self.mode_label.configure(text=text,
                                      fg=theme.FG_FAINT if count <= 0 else theme.ACCENT)
        except (tk.TclError, AttributeError):
            pass
        strip = getattr(self, "queue_strip", None)
        if strip is not None:
            try:
                strip.update_from(
                    tasks if tasks is not None else (),
                    on_open=lambda: self.on_open_queue and self.on_open_queue())
            except (tk.TclError, AttributeError):
                pass

    # ── пігулки композера: робочий простір ─────────────────────────────────
    def set_workspace(self, name: str, *, path: str = "") -> None:
        """Показати реальну теку проєкту — БЕЗ можливості перемкнути.

        Вимога користувача (21.11.2026): «Заборони змінювати привязку до
        однієї теки. Як вже вибрав одну папку — один чат, то так і працюємо
        тут, прибери кнопку з чату!».

        Тому пігулки-кнопки в композері більше немає (``workspace_btn`` —
        ``None``). Метод лишається, щоб вікно могло ЗБЕРЕГТИ стан (назву й
        шлях) для підпису чату й для журналу: саме звідти видно, у якій теці
        працює цей чат. Нічого не перемикає й не відкриває меню.
        """
        if str(path or "").strip() != getattr(self, "_workspace_path", ""):
            self.clear_project_results()
        self._workspace_name = str(name or "").strip()
        self._workspace_path = str(path or "").strip()
        button = getattr(self, "workspace_btn", None)
        if button is None:
            # Пігулки немає — лишається тільки стан (для тестів і журналу).
            return
        shown = self._workspace_name
        text = shown if shown else "теку не обрано"
        if len(text) > 34:
            text = text[:33] + "…"
        button.set_text(text, accent=bool(shown))
        button._body_tip = self._workspace_path

    def set_mode(self, label: str, *, icon: str = "◈", accent: bool = True,
                 hint: str = "") -> None:
        """Режим більше НЕ показується в композері.

        Метод лишається (його кличе ``main_window.set_agent_mode``), але
        нічого не малює: пігулку й підпис прибрано на прохання користувача
        — «модель має працювати в режимі агента та чату і використання
        будь-яких інструментів на розсуд самої моделі». Підпис «агент
        відповідає текстом і не чіпає файли» читався як ЗАБОРОНА працювати
        з файлами.

        Параметри збережено для сумісності викликів і тестів: сам стан
        режиму (дозволи, ліміт кроків) і далі застосовує ``modes.apply``.
        """
        self._mode_label = str(label or "")
        self._mode_hint = str(hint or "")

    def _open_workspace_menu(self) -> None:
        callback = self.on_workspace_menu
        if callback is None:
            if self.on_status:
                self.on_status("Меню робочого простору недоступне.")
            return
        safe.call_quiet(callback, self.workspace_btn, where="меню робочого простору")

    def _open_mode_menu(self) -> None:
        """Меню режимів: пігулки в композері більше немає, тож і меню нікуди
        прив'язати. Колбек вікна лишається робочим — його кличе меню програм
        і слэш-команда ``/режим``."""
        callback = self.on_mode_menu
        if callback is None:
            if self.on_status:
                self.on_status("Меню режимів недоступне.")
            return
        safe.call_quiet(callback, getattr(self, "mode_btn", None) or self,
                        where="меню режимів")

    def stop(self) -> None:
        runner = self.runner
        if runner is None:
            return
        # done may already be in Tk's queue, or a worker-exit retry may be due.
        pending = self._hot_queue
        if pending:
            pending.paused = True
        if runner.busy:
            runner.cancel()
            self._note(i18n.tr("followup.stopping"))
        elif pending:
            self._note(i18n.tr("followup.paused"))

    def _chat_neon_tick(self) -> None:
        """BlackChpok IDE 3.0.0."""
        if not getattr(self, "_busy", False):
            try:
                if hasattr(self, "thoughts_dock"):
                    self.thoughts_dock.configure(highlightbackground=theme.BORDER)
                if hasattr(self, "bottom_box"):
                    self.bottom_box.configure(highlightbackground=theme.BORDER, highlightthickness=1)
            except Exception:
                pass
            return
        try:
            if not self.winfo_exists():
                return
            colors = (theme.ACCENT, theme.SUCCESS, theme.BORDER_SOFT)
            dots = ["\u25cf\u25cb\u25cb", "\u25cb\u25cf\u25cb", "\u25cb\u25cb\u25cf", "\u25cb\u25cf\u25cb"]
            idx = getattr(self, "_neon_step", 0)
            self._neon_step = idx + 1
            col = colors[idx % len(colors)]
            col2 = colors[(idx + 2) % len(colors)]
            d_str = dots[idx % len(dots)]
            if hasattr(self, "thoughts_dock") and self.thoughts_dock.winfo_viewable():
                self.thoughts_dock.configure(highlightbackground=col)
            if hasattr(self, "bottom_box"):
                self.bottom_box.configure(highlightthickness=1, highlightbackground=col2)
            if hasattr(self, "_thoughts_grip"):
                self._thoughts_grip.configure(bg=col)
            # BlackChpok IDE 3.0.0
            if getattr(self, "_cards", None):
                last_c = self._cards[-1]
                bar = getattr(last_c, "accent_bar", None) or getattr(last_c, "_accent", None)
                if bar is not None and bar.winfo_exists():
                    bar.configure(bg=col)
            btn_s = getattr(self, "send_btn", None) or getattr(self, "stop_btn", None)
            if btn_s is not None and btn_s.winfo_exists():
                try:
                    pass  # no harsh button flash
                except Exception:
                    pass
            if hasattr(self, "_neon_badge_lbl"):
                self._neon_badge_lbl.configure(text=f" {d_str} ", fg=col)
            self.after(450, self._chat_neon_tick)
        except Exception:
            pass

    def set_busy(self, busy: bool) -> None:
        try:
            _top = self.winfo_toplevel()
            _hb = getattr(_top, "header_bar", None)
            if busy:
                self.after(60, self._chat_neon_tick)
                if _hb and hasattr(_hb, "start_busy_animation"):
                    _hb.start_busy_animation()
            else:
                if hasattr(self, "_thoughts_grip"):
                    self._thoughts_grip.configure(bg=theme.BORDER)
                if hasattr(self, "_neon_badge_lbl"):
                    self._neon_badge_lbl.configure(text=" \u2713 ", fg=theme.SUCCESS)
                if _hb and hasattr(_hb, "stop_busy_animation"):
                    _hb.stop_busy_animation()
        except Exception:
            pass
        self._busy = busy
        self.send_btn.configure(fg=theme.FG_FAINT if busy else theme.ON_ACCENT)
        if busy:
            self._start_spinner()
        else:
            self._stop_spinner()
            self.send_btn.configure(bg=theme.ACCENT, fg=theme.ON_ACCENT)
        if self.on_busy_change:
            safe.call_quiet(self.on_busy_change, busy, where="оновлення стану агента")

    def _set_input_live_status(self, text: str) -> None:
        clean = (text or "").strip()
        if clean and hasattr(self, "_input_live_lbl"):
            try: self._input_live_lbl.configure(text=clean)
            except tk.TclError: pass

    def _start_input_live_indicator(self) -> None:
        if not hasattr(self, "_input_live_bar"): return
        import time as _t
        self._input_live_t0, self._input_live_phase = _t.monotonic(), 0
        try:
            self._input_live_lbl.configure(text="Модель виконує запит...")
            self._input_live_timer.configure(text="0.0с")
            self._input_live_dot.grid_remove()
            self._input_live_lbl.grid_remove()
            self._input_live_timer.grid_remove()
            self._input_live_bar.grid(row=0, column=0, sticky="ew", padx=1, pady=0)
            self.composer_card.surface.set_surface(theme.BG_INPUT, theme.ACCENT)
        except Exception: pass
        if getattr(self, "_input_live_after", None) is not None: return
        dots = ("\u25cf", "\u25c9", "\u25cb", "\u25c9")
        cols = (theme.ACCENT, theme.SUCCESS, theme.ACCENT_SOFT, theme.ACCENT_HOVER)
        def _tick() -> None:
            if not getattr(self, "_busy", False):
                self._input_live_after = None
                return
            try:
                self._input_live_phase += 1
                col = cols[self._input_live_phase % 4]
                self._input_live_dot.configure(text=dots[self._input_live_phase % 4], fg=col)
                _el = max(0.0, _t.monotonic() - self._input_live_t0)
                self._input_live_timer.configure(text=f"{_el:.1f}с")
                _st = getattr(self, "_input_live_status", "Модель виконує запит...")
                if hasattr(self, "hint_label"):
                    self.hint_label.configure(text=f" {_st}  {_el:.1f}с", fg=col)
                c = self._input_wave_canvas
                c.delete("wave")
                w = max(60, c.winfo_width())
                sw = max(48, int(w * 0.28))
                pos = (self._input_live_phase * 14) % (w + sw) - sw
                c.create_rectangle(0, 0, w, 3, fill=theme.BORDER_SOFT, outline="", tags="wave")
                c.create_rectangle(pos, 0, pos + sw, 3, fill=col, outline="", tags="wave")
                self._input_live_after = self.after(65, _tick)
            except tk.TclError:
                self._input_live_after = None
        self._input_live_after = self.after(40, _tick)

    def _ensure_input_live_running(self, status_text: str = "") -> None:
        if not getattr(self, "_busy", False):
            return
        if getattr(self, "_input_live_hide_after", None) is not None:
            try: self.after_cancel(self._input_live_hide_after)
            except Exception: pass
            self._input_live_hide_after = None
        if getattr(self, "_input_live_after", None) is None:
            self._start_input_live_indicator()
        if status_text:
            self._set_input_live_status(status_text)

    def _stop_input_live_indicator(self) -> None:
        if getattr(self, "_input_live_hide_after", None) is not None:
            try: self.after_cancel(self._input_live_hide_after)
            except Exception: pass
        def _do_hide() -> None:
            self._input_live_hide_after = None
            if getattr(self, "_busy", False):
                return
            if getattr(self, "_input_live_after", None) is not None:
                try: self.after_cancel(self._input_live_after)
                except Exception: pass
                self._input_live_after = None
            try:
                self._input_live_bar.grid_remove()
                self.composer_card.surface.set_surface(theme.BG_INPUT, theme.BORDER_SOFT)
                if hasattr(self, "hint_label"):
                    self.hint_label.configure(fg=theme.FG_FAINT)
                if hasattr(self, "_refresh_hint"):
                    self._refresh_hint()
            except Exception: pass
        self._input_live_hide_after = self.after(650, _do_hide)

    def _start_spinner(self) -> None:
        self._start_input_live_indicator()
        if self._spin_after is not None:
            return
        frames = "◐◓◑◒"

        def tick() -> None:
            self._spinner_index = (self._spinner_index + 1) % len(frames)
            try:
                self.status_dot.configure(text=frames[self._spinner_index], fg=theme.ACCENT)
                self._spin_after = self.after(220, tick)
            except tk.TclError:
                self._spin_after = None

        self.status_dot.configure(text="◐", fg=theme.ACCENT)
        self._spin_after = self.after(220, tick)

    def _stop_spinner(self) -> None:
        self._stop_input_live_indicator()
        if self._spin_after is not None:
            try:
                self.after_cancel(self._spin_after)
            except (tk.TclError, ValueError):
                pass
            self._spin_after = None
        try:
            self.status_dot.configure(text="●")
        except tk.TclError:
            pass

    def new_chat(self) -> None:
        self._busy = False
        try:
            if getattr(self, "_input_live_after", None) is not None:
                self.after_cancel(self._input_live_after)
                self._input_live_after = None
            if hasattr(self, "_input_live_bar"):
                self._input_live_bar.grid_remove()
            if hasattr(self, "composer_card"):
                self.composer_card.surface.set_surface(theme.BG_INPUT, theme.BORDER_SOFT)
        except Exception:
            pass
        if self.runner:
            self.runner.reset()
        self._clear_work_log()
        self._pending_code.clear()
        self._tool_rows.clear()
        self._pending_fits.clear()
        for card in self._cards:
            try:
                card.destroy()
            except tk.TclError:
                pass
        self._cards.clear()
        self.transcript.clear()
        self.set_busy(False)
        self.stats_bar.reset()
        try:
            self.scroll.sync_scrollregion()
            self.scroll.canvas.yview_moveto(0.0)
        except tk.TclError:
            pass
        self._welcome()
        self._note("Новий чат. Історія попереднього діалогу очищена.")
        if self.on_new_chat:
            self.on_new_chat()

    def _clear_work_log(self) -> None:
        """Відчепити журнал роботи (перед очищенням стрічки)."""
        self.clear_project_results()
        if self._log is not None:
            try:
                self._log.stop_timers()
            except tk.TclError:
                pass
        self._log = None
        self._log_card = None
        # Картка глибокого аналізу теж належить стрічці: її таймер має
        # зупинитись, інакше після очищення він смикає знищені віджети.
        card = self.deep_card
        self.deep_card = None
        self._deep_card_holder = None
        self._planner_queue = None
        if card is not None:
            try:
                card.stop_timers()
            except tk.TclError:
                pass
        # Стан стріму теж належить стрічці — інакше новий чат починався б
        # із залишками попередньої відповіді.
        self._stream_parts.clear()
        self._desktop_preview = ""
        self._stream_reasoning.clear()
        self._stream_dirty = False
        self._stream_widget = None
        self._stream_card = None
        self._stream_renderer = None
        # План належить стрічці: новий чат не має починатись із етапів
        # попереднього завдання.
        self._agent_plan_stages = []
        if hasattr(self, "stage_strip"):
            self.stage_strip.clear()
        if hasattr(self, "_activity"):
            self._activity.clear()
            self._inline_activity_card = None
            self._activity_visual_dirty = False
            self._show_timeline("collapsed")
            self.thoughts_dock.grid_remove()
            self._render_activity()

    def reset(self) -> None:
        """Очистити стрічку без повідомлень (для перемикання чатів)."""
        if self.runner:
            self.runner.reset()
        # Черга зображень теж належить розмові: ``runner.reset()`` її вже
        # очистив, але смуга прев'ю малювалась зі старого стану й лишалась
        # на екрані — новий чат відкривався з «прикріпленими» картинками
        # попереднього.
        self._refresh_attachments()
        self._clear_work_log()
        self._pending_code.clear()
        self._tool_rows.clear()
        self._pending_fits.clear()
        self._thought_clear()
        #: Останній показаний статус — скидаємо разом із чатом, інакше
        #: у новій розмові перший статус міг збігтись зі старим і зникнути.
        self._last_status = ""
        for card in self._cards:
            try:
                card.destroy()
            except tk.TclError:
                pass
        self._cards.clear()
        self.transcript.clear()
        self.set_busy(False)
        if getattr(self, "stats_bar", None) is not None:
            self.stats_bar.reset()
        # Порожня стрічка має «схлопнутись» одразу: інакше полотно лишається
        # висотою попередньої довгої розмови й новий чат відкривається в її
        # низу — екран виглядає порожнім.
        try:
            self.scroll.sync_scrollregion()
            self.scroll.canvas.yview_moveto(0.0)
        except tk.TclError:
            pass

    def show_history(self, messages) -> None:
        """Показати збережений чат у стрічці.

        Малювання історії не має права писати в сховище: інакше кожне
        відкриття чату додає його ж повідомлення назад, файл росте, а
        наступне відкриття стає довшим. Тому тут ``_replaying = True``.
        """
        self.reset()
        if not messages:
            self._welcome()
            return
        # Avoid copying the entire transcript just to render its last page.
        if isinstance(messages, Sequence):
            skipped = max(0, len(messages) - HISTORY_RENDER_LIMIT)
            items = messages[-HISTORY_RENDER_LIMIT:]
        else:
            items = deque(maxlen=HISTORY_RENDER_LIMIT)
            count = 0
            for message in messages:
                items.append(message)
                count += 1
            skipped = count - len(items)
        self._replaying = True
        self._batch_fits = True
        try:
            if skipped:
                self._note(f"Показано останні {len(items)} повідомлень із "
                           f"{len(items) + skipped}. Старіші: /історія або /history.")
            for message in items:
                role = getattr(message, "role", "")
                text = getattr(message, "text", "") or ""
                if not text.strip():
                    continue
                if role == "user":
                    card = self._new_card(ROLE_USER, accent=theme.CHAT_USER, bg=theme.BG_CARD)
                    self._body_text(card, text, tag_colour=theme.FG_BRIGHT)
                    card.add_action("\u21ba", lambda t=text: self.rerun(t), "\u041f\u043e\u0432\u0442\u043e\u0440\u0438\u0442\u0438 \u0437\u0430\u043f\u0438\u0442")
                    card.add_action("\u270e", lambda t=text: self.set_text(t), "\u0420\u0435\u0434\u0430\u0433\u0443\u0432\u0430\u0442\u0438 \u0437\u0430\u043f\u0438\u0442")
                    card.add_action("\U0001f4cb", lambda t=text: self._copy(t), "\u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438 \u0437\u0430\u043f\u0438\u0442")
                    self.transcript.add(f"\n{ROLE_USER}\n{text}\n")
                elif role == "assistant":
                    meta = getattr(message, "meta", None)
                    view = activity_from_meta(meta.get("inline_activity")) if isinstance(meta, dict) else None
                    self._add_assistant(text, activity_view=view)
                elif role == "tool":
                    self._note(text)
        finally:
            self._replaying = False
            self._batch_fits = False
        self._flush_pending_fits()
        # Canvas у Tk не малює вміст, що лежить нижче ~24 000 px: без
        # обрізання низ довгої розмови виглядав порожнім. Лишаємо стільки
        # останніх карток, щоб стрічка вмістилась у межу полотна.
        self._trim_to_height(self.scroll.MAX_CANVAS_HEIGHT)
        self._scroll_to_end()

    def set_title(self, title: str) -> None:
        """Підпис поточного чату в заголовку панелі."""
        text = (title or "Новий чат")
        self._title_text = text
        try:
            self.title_label.configure(text=text.upper()[:40])
        except (tk.TclError, AttributeError):
            pass
        # Оболонка малює власний заголовок — повідомляємо її про зміну.
        callback = getattr(self, "on_title_change", None)
        safe.call_quiet(callback, text, where="оновлення заголовка сесії")

    def bind_header(self, title_label: tk.Label, status_dot: tk.Label) -> None:
        """Підключити видимі віджети заголовка з оболонки.

        Так стан чату (назва, спінер, доступність моделі) показується в
        заголовку сесії, не створюючи другої копії цих підписів.
        """
        self.title_label = title_label
        self.status_dot = status_dot
        try:
            self.title_label.configure(text=(getattr(self, "_title_text", "") or "").upper()[:40])
        except (tk.TclError, AttributeError):
            pass

    # ── винесення частин у зовнішні контейнери ────────────────────────────
    def detach(self, feed_host: tk.Misc, composer_host: tk.Misc) -> None:
        """Розмістити розмову й композер у зовнішніх контейнерах.

        Віджети не можна переносити між батьками в tkinter, тому композер
        створюється одразу в наданому контейнері, а стрічка розмови лишається
        на місці — вікно кладе саму панель чату в центр.
        """
        self._detached = True
        self._feed_host = feed_host
        self._composer_host = composer_host

    def mount_composer(self) -> None:
        """Перекласти композер у зовнішній контейнер (якщо він заданий)."""
        host = getattr(self, "_composer_host", None)
        if host is None:
            return
        self.bottom_box.grid(in_=host, row=0, column=0, sticky="ew")
        try:
            host.columnconfigure(0, weight=1)
        except tk.TclError:
            pass

    @property
    def composer_host(self) -> tk.Frame:
        """Контейнер композера (для вікна)."""
        return self.bottom_box

    @property
    def feed_host(self) -> "widgets.ScrollFrame":
        """Стрічка розмови (для вікна)."""
        return self.scroll

    # ── голос ──────────────────────────────────────────────────────────────
    def _on_voice_text(self, result) -> None:
        """Обробити розпізнане мовлення: команда або запит агенту."""
        if not getattr(result, "ok", False):
            return
        text = (getattr(result, "text", "") or "").strip()
        if not text:
            return
        text = voice.strip_wake_word(text)

        action, label = voice.parse_command(text)
        if action:
            self._handle_voice_action(action)
            self._note(f"Голосова команда: {label}")
            return

        if self.on_voice_query is not None:
            # Колбек нічого не повертає: успіх означає «оброблено, далі не йдемо».
            marker = object()
            done = safe.call(self.on_voice_query, text, where="голосовий запит",
                             default=marker)
            if done is not marker:
                return
        self.set_text(text)
        if self.voice_settings.auto_send:
            self._send_from_box()

    def _handle_voice_action(self, action: str) -> None:
        """Виконати голосову команду."""
        if action == "stop":
            self.stop()
        elif action == "new_chat":
            self.new_chat()
        elif action in ("files", "terminal") and self.on_voice_action:
            self.on_voice_action(action)
        elif action == "queue" and self.on_open_queue:
            self.on_open_queue()
        elif action == "skills" and self.on_open_skills:
            self.on_open_skills()
        elif action == "speak":
            self.speak_last = True
            self._note("Наступну відповідь буде озвучено.")
        elif action == "mute":
            self.speak_last = False
            self.voice_settings.speak_replies = False
            self._note("Озвучення вимкнено.")
        elif action == "help":
            self._note(voice.voice_commands_text())

    def speak_text(self, text: str) -> None:
        """Озвучити текст у фоні.

        Помилку озвучення повертаємо через чергу: викликати ``after()`` з
        фонового потоку не можна — Tk реєструє команду в інтерпретаторі й
        падає з «main thread is not in main loop».
        """
        body = (text or "").strip()
        if not body:
            return
        import threading

        def work() -> None:
            ok, detail = voice.speak(voice.clean_for_speech(body))
            if not ok:
                self._speech_errors.put(detail)

        threading.Thread(target=work, daemon=True).start()
        self._drain_speech_errors()

    def _drain_speech_errors(self) -> None:
        """Головний потік: показати помилки озвучення з черги."""
        shown = False
        while True:
            try:
                detail = self._speech_errors.get_nowait()
            except queue.Empty:
                break
            self._note(f"Озвучення не вдалось: {detail}")
            shown = True
        if not shown:
            return

    # ── меню моделі для поточного чату ─────────────────────────────────────
    def _ensure_model_menu(self) -> "model_menu.ModelMenu":
        if getattr(self, "_model_menu", None) is None:
            self._model_menu = model_menu.ModelMenu(
                self, self.fonts,
                on_pick_model=self._on_model_picked,
                on_pick_effort=self._on_effort_picked,
            )
            self._model_menu.bind("<Escape>", lambda _e: self._model_menu.back())
        return self._model_menu

    def set_available_models(self, models: list[str]) -> None:
        """Оновити список моделей, доступних для вибору."""
        self._available_models = list(models or [])
        self._paint_model_button()

    def set_chat_model(self, model: str, effort_key: str = "") -> None:
        """Показати модель і зусилля, збережені для цього чату."""
        self.chat_model = (model or "").strip() or self.chat_model
        if effort_key:
            self.chat_effort = effort.normalise(effort_key)
        self._paint_model_button()

    def _paint_model_button(self) -> None:
        """Напис кнопки: «модель · зусилля» (компактно, як у заголовку)."""
        model = self.chat_model or "модель"
        compact = getattr(self, "_composer_compact", False)
        limit = 16 if compact else 22
        short = model if len(model) <= limit else model[: limit - 1] + "…"
        level = effort.get(self.chat_effort)
        text = short
        if not level.is_default and not compact:
            text += f" · {level.label.lower()}"
        text += " ▾"
        try:
            self.model_button.configure(text=text)
        except (tk.TclError, AttributeError):
            pass

    def toggle_model_menu(self) -> None:
        menu = self._ensure_model_menu()
        if menu.visible:
            menu.close()
            return
        models = list(getattr(self, "_available_models", []) or [])
        if self.chat_model and self.chat_model not in models:
            models.insert(0, self.chat_model)
        menu.show_root(self.chat_model, self.chat_effort, models)
        menu.place_above(self.input_box)
        self.input_box.focus_set()

    def _on_model_picked(self, name: str) -> None:
        self.chat_model = name
        self._paint_model_button()
        safe.call_quiet(self.on_model_pick, name, where="вибір моделі")
        self._note(f"Модель для цього чату: {name}")

    def _on_effort_picked(self, key: str) -> None:
        self.chat_effort = effort.normalise(key)
        self._paint_model_button()
        safe.call_quiet(self.on_effort_pick, self.chat_effort,
                        where="вибір зусилля моделі")
        self._note(f"Зусилля: {effort.label_for(self.chat_effort)} — "
                   f"{effort.get(self.chat_effort).hint}")

    # ── меню команд і режим дозволів ───────────────────────────────────────
    def _ensure_menu(self) -> "command_menu.CommandMenu":
        if getattr(self, "_menu", None) is None:
            self._menu = command_menu.CommandMenu(self, self.fonts, on_choose=self._on_menu_choice)
            command_menu.attach_keys(self._menu, self.input_box)
        return self._menu

    def toggle_command_menu(self) -> None:
        menu = self._ensure_menu()
        if menu.visible and self._menu_mode == "commands":
            menu.close()
            return
        self._menu_mode = "commands"
        menu.show_commands("")
        menu.place_above(self.input_box)
        self.input_box.focus_set()

    def toggle_permission_menu(self) -> None:
        """Меню дозволів прибрано: агент завжди має повний доступ.

        Вимога користувача (21.11.2026): «лиш тільки повний доступ для
        агента! Прибери перемикач!». Метод лишається (його кличе
        слэш-команда ``/дозвіл`` і тести), але меню не відкриває — інакше
        користувач знову міг би випадково вимкнути агенту запис.
        """
        if self.on_status:
            self.on_status("Дозволи: повний доступ (перемикач прибрано).")
        return

    def _on_menu_choice(self, payload) -> None:
        if isinstance(payload, str) and payload in permissions.MODES:
            self.set_permission_mode(payload)
            return
        command = payload
        if isinstance(command, slash_commands.SlashCommand):
            self._run_slash_command(command, "")

    def _paint_permission_label(self) -> None:
        """Нічого не малює — перемикача дозволів у композері більше немає.

        Метод лишається, бо його кличе ``set_permission_mode`` (а той —
        оболонка вікна й тести). Сам стан режиму працює як раніше, просто
        користувач його більше не перемикає: діє повний доступ.
        """
        return

    def set_permission_mode(self, mode: str, *,
                            notify: bool | str = True) -> None:
        """Змінити режим дозволів і показати це в композері.

        ``notify`` — коли писати рядок у транскрипт:

        * ``True`` (типово) — лише на СПРАВЖНЮ зміну дозволів;
        * ``False`` — ніколи (відновлення при старті);
        * ``"always"`` — завжди, навіть якщо дозволи ті самі. Так робить
          зміна РЕЖИМУ (Чат → Код): дозволи в них часто однакові, але
          користувач мусить бачити підтвердження.

        ``notify=False`` — НЕ додавати рядок у транскрипт.

        Навіщо це окремий параметр. Застосунок виставляє режим у кількох
        місцях, і не кожне є дією користувача:
          • ``_startup`` — відновлення збереженого режиму при старті;
          • ``main_window`` — синхронізація після зміни профілю/налаштувань.

        Раніше КОЖЕН такий виклик додавав у чат рядок «Режим дозволів: …».
        Заміряно на скріншоті користувача: ОДИН і той самий рядок стояв
        ДВІЧІ поспіль — бо при старті спрацювали два шляхи (профіль і
        налаштування). У транскрипті це виглядало як помилка інтерфейсу.
        """
        active = permissions.normalise_mode(mode)
        changed = active != self.permission_mode
        self.permission_mode = active
        self._paint_permission_label()
        safe.call_quiet(self.on_permission_change, active,
                        where="зміна режиму дозволів")
        # Один рядок на СПРАВЖНЮ зміну, а не на кожен виклик початкового
        # значення: інакше при старті транскрипт забивається дублями.
        #
        # ``notify="always"`` — коли користувач змінив РЕЖИМ (Чат → Код), а
        # дозволи в обох режимах однакові. Без цього перемикання режиму не
        # давало жодного підтвердження: ``changed`` дорівнював False, бо
        # permission не змінився, і користувач не бачив, що режим інший
        # (заміряно: «після зміни режиму: 0» рядків).
        if notify is True and changed:
            self._note(f"Режим дозволів: {permissions.label_for(active)}. "
                       f"{permissions.hint_for(active)}")
        elif notify == "always":
            self._note(f"Режим дозволів: {permissions.label_for(active)}. "
                       f"{permissions.hint_for(active)}")

    def _set_autonomy(self, argument: str) -> None:
        """Виконати «/свобода <рівень>» або показати поточний рівень.

        Свобода дій і дозволи — РІЗНІ речі, і плутати їх небезпечно:

        * ``/дозвіл full`` дає агенту право писати будь-де;
        * ``/свобода дослідник`` лише додає кроків і знімає дрібні
          уточнення, НЕ розширюючи прав.

        Тому цей метод не чіпає ``permissions`` і каже про це прямо.
        """
        clean = (argument or "").strip()
        if not clean:
            current = getattr(self.runner, "autonomy", autonomy.DEFAULT_LEVEL) \
                if self.runner is not None else autonomy.DEFAULT_LEVEL
            policy = autonomy.get(current)
            self._note("Свобода дій: "
                       f"{policy.label} (+{policy.extra_steps} кроків). "
                       "Змінити: /свобода обережно | збалансовано | "
                       "автономно | дослідник")
            return
        # Розпізнаємо рівень САМІ, а не через normalise: той для невідомого
        # слова тихо повертає типовий, і «/свобода абищо» мовчки змінило б
        # рівень на «збалансовано».
        wanted = clean.lower().replace("-", "_").replace(" ", "_")
        key = wanted if wanted in autonomy.LEVELS else ""
        if not key:
            key = autonomy._ALIASES.get(wanted, "")   # noqa: SLF001 - реєстр синонімів
        if not key:
            self._note("Невідомий рівень свободи. Доступні: обережно, "
                       "збалансовано, автономно, дослідник.")
            return
        if self.on_set_autonomy:
            self.on_set_autonomy(key)
        elif self.runner is not None:
            # Без колбека вікна все одно застосовуємо до агента: команда
            # має працювати й у тестах, і в чаті без підключеного вікна.
            try:
                self.runner.set_autonomy(key)
            except Exception:                        # noqa: BLE001
                self._note("Не вдалось змінити рівень свободи дій.")
                return
        policy = autonomy.get(key)
        self._note(f"Свобода дій: {policy.label} "
                   f"(+{policy.extra_steps} кроків). {policy.hint} "
                   "Дозволи на файли й команди не змінились.")

    # ── виконання слэш-команд ──────────────────────────────────────────────
    def _run_slash_command(self, command: "slash_commands.SlashCommand", argument: str) -> bool:
        """Виконати команду. Повертає True, якщо текст був командою."""
        name = command.name
        if name == "файл":
            self._attach_file()
        elif name == "ціль":
            if not argument:
                self.set_text("/ціль ")
                self._note("Опиши ціль після команди: /ціль переписати парсер")
                return True
            if self.on_set_goal:
                self.on_set_goal(argument)
            self._note(f"Ціль встановлено: {argument}")
        elif name == "план":
            self.start_plan_mode()
        elif name == "відгук":
            if not argument:
                self.set_text("/відгук ")
                self._note("Напиши відгук після команди.")
                return True
            if self.on_feedback:
                self.on_feedback(argument)
            self._note("Дякую! Відгук збережено.")
        elif name == "стиснути":
            self.compact_history()
        elif name == "дозвіл":
            if argument:
                mode = permissions.normalise_mode(argument)
                # normalise_mode тихо повертає «workspace» для сміття, тому
                # перевіряємо, чи аргумент справді схожий на режим.
                if _looks_like_mode(argument):
                    self.set_permission_mode(mode)
                    return True
                self._note("Невідомий режим. Доступні: read-only, workspace, full "
                           "(або лише читання, робоча, повний).")
                return True
            self.toggle_permission_menu()
        elif name == "свобода":
            # Свобода дій — ЦЕ НЕ дозволи: рівень додає кроки й дозволяє
            # агенту самому вирішувати дрібні неоднозначності, але права на
            # файли й команди лишаються тими, що задані режимом «/дозвіл».
            self._set_autonomy(argument)
        elif name == "модель":
            if self.on_pick_model:
                self.on_pick_model()
            self._note("Вибір моделі — у рядку над чатом.")
        elif name == "експорт":
            if self.on_export:
                self.on_export()
        elif name == "історія":
            if self.on_history:
                self.on_history()
        elif name == "скіли":
            if self.on_open_skills:
                self.on_open_skills()
            self._note("Скіли агента — у бічній панелі.")
        elif name == "скіл":
            if not argument:
                self.set_text("/скіл ")
                self._note("Назви скіл: /скіл tests")
                return True
            if self.on_use_skill:
                self.on_use_skill(argument)
            self._note(f"Скіл «{argument}» надіслано агенту.")
        elif name == "стоп":
            self.stop()
        elif name == "очистити":
            self.new_chat()
        elif name == "допомога":
            self._note(slash_commands.help_text())
        return True

    def start_plan_mode(self) -> None:
        """Режим планування: агент спершу складає план, без правок файлів."""
        self.plan_mode = True
        self.set_permission_mode(permissions.READ_ONLY)
        prompt = ("Склади детальний план реалізації цієї задачі кроками. "
                  "Файли поки не змінюй — спершу узгодь план зі мною.")
        self._note("Режим плану: агент складе план, файли не змінюються.")
        self._send(prompt)

    def compact_history(self) -> None:
        """Стиснути історію: лишаємо суть, звільняємо контекст.

        Витіснені повідомлення не зникають: ``AgentSession.trim`` віддає
        їх у ``on_evict``, а той кладе їх у хроніку, NEUROMESH і RAG
        (див. :mod:`longchat`). Тому людині показуємо ЧЕСНИЙ підсумок —
        скільки розмови тепер живе поза вікном.
        """
        removed = 0
        if self.runner is not None:
            removed = self.runner.compact()
        self.stats_bar.reset()
        state = ""
        try:
            state = self.runner.digest_state() if self.runner is not None else ""
        except Exception:                            # noqa: BLE001
            state = ""
        parts = [f"Історію стиснуто: прибрано {removed} повідомлень."]
        if state:
            parts.append(state)
        parts.append("Витіснене збережено в хроніці, пам'яті й RAG-індексі.")
        self._note(" ".join(parts))

    def _maybe_slash(self) -> bool:
        """Якщо в полі команда — виконати її замість надсилання агенту."""
        text = self._composer_text()
        if not slash_commands.is_slash(text):
            return False
        command, argument = slash_commands.parse(text)
        if command is None:
            self._note(f"Невідома команда. {slash_commands.help_text()}")
            return True
        self._clear_box()
        return self._run_slash_command(command, argument)

    # ── ввід ───────────────────────────────────────────────────────────────
    def _show_placeholder(self) -> None:
        """Показати підказку (тепер — у ``hint_label``, не в полі введення).

        Метод лишено для сумісності: старі виклики не мають нічого ламати.
        """
        self._placeholder_on = False
        self._refresh_hint()

    def _clear_placeholder(self) -> None:
        """Сумісність: раніше прибирав текст-підказку з поля введення.

        Тепер підказка живе окремо, тому очищати в полі нічого — лишається
        відновити нормальний колір тексту (він міг лишитись приглушеним).
        """
        self._placeholder_on = False
        try:
            self.input_box.configure(fg=theme.FG)
        except tk.TclError:
            pass

    def _sync_input_height(self) -> None:
        try:
            raw = self.input_box.get("1.0", "end-1c")
            disp = int(self.input_box.count("1.0", "end-1c", "displaylines")[0] or 1) if raw else 1
        except Exception:
            raw = self.input_box.get("1.0", "end-1c")
            disp = max(1, raw.count("\n") + 1)
        target = max(2, min(12, disp))
        if int(self.input_box.cget("height") or 2) != target:
            self.input_box.configure(height=target)
        try:
            host = self.bottom_box.master
            if isinstance(host, tk.PanedWindow) and len(host.panes()) >= 2:
                total_h = host.winfo_height()
                if total_h > 260:
                    want_composer = 116 + (target - 2) * 22
                    host.sash_place(0, 0, max(180, total_h - want_composer))
        except Exception:
            pass

    def _on_input_modified(self, _event=None) -> None:
        if not self.input_box.edit_modified():
            return
        self.input_box.edit_modified(False)
        self._refresh_hint()
        self._sync_input_height()

    def _select_all(self, _event=None) -> str:
        """Ctrl+A — виділити весь текст у полі введення."""
        try:
            self.input_box.tag_add("sel", "1.0", "end-1c")
            self.input_box.mark_set("insert", "1.0")
            self.input_box.see("insert")
        except tk.TclError:
            pass
        return "break"

    # ── контекстне меню правої кнопки (вимога 21.11.2026) ──────────────────
    def _chat_menu(self, event, items, *, shortcuts=None) -> None:
        if getattr(event, "keysym", "") == "F10":
            event = SimpleNamespace(x_root=event.widget.winfo_rootx() + 12,
                                    y_root=event.widget.winfo_rooty() + 18)
        if event is None:
            event = SimpleNamespace(x_root=self.input_box.winfo_rootx() + 12,
                                    y_root=self.input_box.winfo_rooty() + 18)
        widgets.context_menu(self, items, event, shortcuts=shortcuts)

    def _show_prompt_templates(self) -> None:
        anchor = self._prompt_templates_btn
        point = SimpleNamespace(x_root=anchor.winfo_rootx(),
                                y_root=anchor.winfo_rooty() + anchor.winfo_height())
        self._chat_menu(point, [(label, lambda p=prompt: self._insert_prompt_template(p))
                                for label, prompt in self._prompt_templates])

    def _insert_prompt_template(self, prompt: str) -> None:
        draft = self.input_box.get("1.0", "end-1c")
        self.input_box.insert("end-1c", ("\n\n" if draft.strip() else "") + prompt)
        self.input_box.focus_set()
        self.input_box.see("end")

    def _input_menu(self, event=None) -> str:
        """Права кнопка в полі вводу: вставити, скопіювати, вирізати, очистити.

        Вимога користувача: «додай вже нарешті контекстне меню в чаті для
        вставки тексту і копіювання на праву кнопку миші».

        Чому саме тут. Гарячі клавіші (Ctrl+V/C/X) уже працювали, але людина,
        яка звикла до правої кнопки, їх не шукає. У полі вводу меню не було
        зовсім — правий клік нічого не робив.

        Що в меню:

        * **Вставити** — завжди доступне;
        * **Копіювати** / **Вирізати** — лише коли є виділення (інакше пункт
          мовчки нічого не робить, і це виглядає як зламана кнопка);
        * **Виділити все**;
        * **Очистити поле** — те, що найчастіше потрібно після довгого тексту.
        """
        self.input_box.focus_set()
        has_selection = self._has_selection()
        if not has_selection and getattr(event, "num", None) == 3:
            self.input_box.mark_set("insert", f"@{event.x},{event.y}")
        shortcuts = {"Вирізати": "Ctrl+X", "Копіювати": "Ctrl+C",
                     "Вставити": "Ctrl+V", "Виділити все": "Ctrl+A"}
        self._chat_menu(event, [
            ("Вирізати", self._clip_cut if has_selection else None),
            ("Копіювати", self._clip_copy if has_selection else None),
            ("Вставити", self._clip_paste), ("", None),
            ("Виділити все", self._select_all), ("Очистити поле", self._clear_input),
        ], shortcuts=shortcuts)
        return "break"

    def _has_selection(self) -> bool:
        """Чи є виділення в полі вводу (без винятку, якщо немає)."""
        try:
            return bool(self.input_box.get("sel.first", "sel.last"))
        except tk.TclError:
            return False

    def _clear_input(self) -> None:
        """Очистити поле вводу (і повернути підказку)."""
        try:
            self.input_box.delete("1.0", "end")
        except tk.TclError:
            return
        self._clear_placeholder()

    def _text_menu(self, event, card: "_MessageCard") -> str:
        """Права кнопка на ТЕКСТІ повідомлення: копіювати, виділити, вставити.

        Окремо від меню коду (``_code_menu``): там пункти про блоки коду,
        тут — про сам текст повідомлення. Обидва доступні з тієї самої
        картки, і це найзручніше для людини: правий клік на коді дає дії з
        кодом, правий клік на тексті — дії з текстом.
        """
        widget = event.widget if event is not None else None
        selected = ""
        try:
            selected = widget.get("sel.first", "sel.last") if widget is not None else ""
        except (AttributeError, tk.TclError):
            selected = ""
        own = str(getattr(card, "text", "") or "")
        items: list[tuple[str, Optional[Callable[[], None]]]] = []
        if selected:
            items.append(("Копіювати виділене",
                          lambda t=selected: self._copy(t)))
        label = "Копіювати запит" if card.is_user else "Копіювати цю відповідь"
        items.append((label, lambda: self._copy(own)))
        items.append(("Виділити все", lambda w=widget: self._select_widget(w)))
        items.extend([
            ("", None),
            ("Вставити в поле вводу", self._paste_into_input),
        ])
        self._chat_menu(event, items)
        return "break"

    def _select_widget(self, widget) -> None:
        """Виділити весь текст у текстовому віджеті картки."""
        if widget is None:
            return
        try:
            widget.tag_add("sel", "1.0", "end-1c")
        except tk.TclError:
            pass

    def _paste_into_input(self) -> None:
        """Вставити буфер обміну в поле вводу (з будь-якої картки)."""
        if widgets.clipboard_paste(self.input_box):
            self.input_box.focus_set()
            self._refresh_hint()

    def _clip_copy(self) -> str:
        """Ctrl+C — скопіювати виділене з поля."""
        widgets.clipboard_copy(self.input_box)
        return "break"

    def _clip_cut(self) -> str:
        """Ctrl+X — вирізати виділене з поля."""
        widgets.clipboard_cut(self.input_box)
        return "break"

    def _clip_paste(self, _event=None) -> str:
        """Ctrl+V — вставити з буфера обміну."""
        self._paste_into_input()
        return "break"

    def _on_return(self, event) -> str:
        if event.state & 0x0001:  # Shift — новий рядок
            return ""
        # Відкрите меню перехоплює Enter (вибір команди/режиму).
        menu = getattr(self, "_menu", None)
        if menu is not None and menu.visible:
            return menu.choose()
        if self._maybe_slash():
            return "break"
        self._send_from_box()
        return "break"

    def _composer_text(self) -> str:
        if self._placeholder_on:
            return ""
        return self.input_box.get("1.0", "end-1c").strip()

    def _desktop_reserved(self) -> bool:
        runner = getattr(self, "runner", None)
        session = getattr(runner, "desktop_session", None)
        return bool(getattr(runner, "_desktop_turn", False) is True or
                    (session is not None and session.status()["state"] != "stopped"))

    def _send_from_box(self) -> None:
        if self._desktop_reserved():
            self._note(i18n.tr("computer.use_panel"), kind="error")
            return
        if self._maybe_slash():
            return
        text = self._composer_text()
        if not text:
            if self._pending_image_paths():
                text = "Що зображено на цьому знімку?"
            else:
                self.input_box.focus_set()
                return
        if self._pending_image_paths() and self.runner and self.runner.busy:
            self._note("Зачекай завершення поточного ходу перед надсиланням вкладень.",kind="error")
            return
        self._clear_box()
        self._send(text)

    def set_text(self, text: str) -> None:
        """Покласти текст у поле введення (для команд із аргументом)."""
        self._placeholder_on = False
        self.input_box.configure(fg=theme.FG)
        self.input_box.delete("1.0", "end")
        self.input_box.insert("1.0", text)
        try:
            self.input_box.mark_set("insert", "end-1c")
            self.input_box.focus_set()
        except tk.TclError:
            pass
        self._refresh_hint()

    def rerun(self, text: str = "") -> None:
        """Повторити запит: надіслати той самий текст ще раз."""
        clean = (text or "").strip()
        if not clean:
            self._note("Немає що повторювати.", kind="error")
            return
        if self.runner and self.runner.busy:
            self._note("Зачекай: агент ще виконує попередній запит.", kind="error")
            return
        if getattr(self, "_cards", None):
            last_c = self._cards[-1]
            if getattr(last_c, "is_user", False) and str(getattr(last_c, "text", "") or "").strip() == clean:
                try:
                    last_c.destroy()
                    self._cards.pop()
                except Exception:
                    pass
        self._send(clean)

    def edit_last_message(self) -> None:
        """Взяти останній свій запит назад у поле вводу для правки."""
        text = self._last_user_text or ""
        if not text:
            self._note("Немає попереднього запиту для редагування.")
            return
        self.set_text(text)
        self._note("Запит повернуто в поле — відредагуй і надішли.")

    def insert_context(self, text: str) -> None:
        clean = (text or "").strip()
        if not clean:
            return
        self._clear_placeholder()
        current = self.input_box.get("1.0", "end-1c").strip()
        block = f"```\n{clean}\n```"
        combined = f"{current}\n\n{block}" if current else block
        self.input_box.delete("1.0", "end")
        self.input_box.insert("1.0", combined)
        try:
            self.input_box.mark_set("insert", "end-1c")
            self.input_box.focus_set()
        except tk.TclError:
            pass
        self._refresh_hint()

    def _refresh_hint(self) -> None:
        """Оновити підказку залежно від того, чи поле заповнене."""
        try:
            filled = bool(self.input_box.get("1.0", "end-1c"))
            self.hint_label.configure(text="Enter — надіслати · Shift+Enter — новий рядок")
            if filled:
                self.input_prompt.place_forget()
            else:
                self.input_prompt.place(x=theme.SPACE_LG + 2, y=theme.SPACE_MD, anchor="nw")
        except (tk.TclError, AttributeError):
            pass

    def _clear_box(self) -> None:
        self._placeholder_on = False
        self.input_box.delete("1.0", "end")
        self.input_box.configure(fg=theme.FG)
        self._show_placeholder()

    def _queue_current(self) -> None:
        if self._desktop_reserved():
            self._note(i18n.tr("computer.use_panel"), kind="error")
            return
        text = self._composer_text()
        if not text:
            self._note("Напиши задачу, щоб додати її в чергу.")
            return
        if self.on_queue_task:
            self.on_queue_task(text)
            self._clear_box()
            self._note("Задачу додано в чергу.")

    def _send_quick(self, template: str) -> None:
        """Підказка над полем: підставити реальний файл замість «відкритого».

        Якщо файл не відкрито, чесно про це повідомляємо й пропонуємо
        вибрати файл — замість того, щоб надіслати агенту запит без мети.
        """
        path = ""
        provider = getattr(self, "current_path_provider", None)
        if provider is not None:
            try:
                found = provider()
                path = str(found) if found else ""
            except Exception:  # noqa: BLE001 - підказка не має падати
                path = ""
        if not path:
            self._note("Спершу відкрий файл (Ctrl+P або провідник) — тоді підказка "
                       "працюватиме з конкретним файлом.")
            return
        self._send(template.replace("{file}", path))

    def _project_ok(self, text: str = "") -> bool:
        """Чи можна зараз запускати агента: спершу має бути тека проєкту.

        Перевірка стоїть саме тут, у ``_send``, а не лише в кнопках «Новий
        чат»: до агента ведуть ще кілька входів (стартовий екран, голос,
        скіл, черга задач, підказки над полем, ``send_to_agent`` з меню), і
        кожен обходив перевірку. Результат був той самий, що й до появи
        екрана: чат створювався з ``workspace = C:\\Users\\<ім'я>``, і
        перший же ``read_file``/``write_file`` працював у домашній теці.

        Без підключеного ``project_ready`` поводимось як раніше: сама панель
        не знає про налаштування й не має права блокувати роботу в тестах.
        """
        if self.project_ready is None:
            return True
        try:
            ok = bool(self.project_ready())
        except Exception as exc:  # noqa: BLE001 - перевірка не має ламати чат
            safe.record_failure("перевірка теки проєкту", exc)
            return False
        if ok:
            return True
        # Запит не втрачаємо: повертаємо текст у поле, щоб після вибору теки
        # користувач натиснув Enter, а не набирав усе заново.
        if text.strip():
            self.set_text(text)
        safe.call_quiet(self.on_need_project, where="показ екрана вибору теки")
        self._note("Спершу вибери теку проєкту — без неї агенту ніде працювати.",
                   kind="error")
        return False

    def _hot_scope(self):
        provider = self.chat_id_provider
        chat = str(provider() or "") if callable(provider) else ""
        workspace = self.settings.workspace
        return chat, Path(workspace) if workspace else None

    @property
    def _hot_queue(self) -> _FollowUps:
        # Reading the badge must not create empty queues for every visited chat.
        return getattr(self, "_hot_queues", {}).get(self._hot_scope(), _FollowUps())

    def _queue_hot(self, text: str) -> None:
        """Поставити запит у чергу «на льоту» — він стартує після ходу.

        Навіщо окремо від ``on_queue_task`` (черга задач у сайдбарі): це
        ЛЕГКА черга самої стрічки. Вона не створює «справу», не планує
        кроків і не потребує підтверджень — користувач просто дописав
        уточнення під час роботи, і воно має піти наступним ходом.

        Показуємо картку з цим текстом ОДРАЗУ, щоб було видно, що запит
        прийнято: інакше натиснутий Enter ніби «нічого не робив».
        """
        clean = (text or "").strip()
        if not clean:
            return
        # Обмеження на довжину черги: інакше випадкові натискання Enter
        # накопичували б десятки задач, і агент працював би годинами.
        if not hasattr(self, "_hot_queues"):
            self._hot_queues = {}
        pending = self._hot_queues.setdefault(self._hot_scope(), _FollowUps())
        if len(pending) >= HOT_QUEUE_LIMIT:
            self._note(
                f"Черга вже має {len(pending)} запитів — дочекайся, поки "
                f"агент їх виконає.", kind="error")
            return
        if not pending:
            pending.paused = False
        pending.append(clean)
        self._record_user_request(clean)
        self._last_user_text = clean
        self._scroll_to_end()
        message = (i18n.tr("followup.paused") if pending.paused else
                   i18n.tr("followup.enqueued", count=len(pending)))
        self._note(message, kind="info")
        if self.on_status:
            self.on_status(message)

    def _cancel_queue_badge(self, event=None) -> None:
        if event is not None and event.widget is not self:
            return
        job = getattr(self, "_queue_badge_job", None)
        self._queue_badge_job = None
        if job is not None:
            try:
                self.after_cancel(job)
            except tk.TclError:
                pass

    def _tick_queue_badge(self) -> None:
        self._queue_badge_job = None
        self._refresh_queue_badge()
        if self.winfo_exists():
            self._queue_badge_job = self.after(600, self._tick_queue_badge)

    def _refresh_free_ai_status(self) -> None:
        label = getattr(self, "free_ai_label", None)
        if label is None:
            return
        runner = getattr(self, "runner", None)
        state = getattr(self.registry, "free_ai_status", {})
        provider = getattr(self, "chat_id_provider", None)
        chat_id = str(provider() if callable(provider) else getattr(runner, "_project_chat_id", ""))
        owner = (id(runner), getattr(runner, "_project_turn_id", None), chat_id)
        phase = state.get("phase") if runner is not None and state.get("owner") == owner else ""
        online = getattr(self.settings.agent, "memory_dream_web", False)
        if not online:
            text = i18n.tr("chat.free_ai_off")
            phase = ""
        elif phase == "active":
            text = i18n.tr("chat.free_ai_active", endpoint=state["endpoint"])
        elif phase == "done":
            text = i18n.tr("chat.free_ai_done", endpoint=state["endpoint"],
                           seconds=f'{state["seconds"]:.1f}')
            rate = state.get("tokens_per_second")
            if rate is not None:
                text += " · " + i18n.tr("chat.free_ai_rate", rate=f"{rate:.1f}")
        elif phase in ("unavailable", "cancelled"):
            text = i18n.tr("chat.free_ai_local")
        else:
            text = i18n.tr("chat.free_ai_idle")
        if label.cget("text") != text:
            label.configure(text=text)
        label.configure(bg=theme.BG_ALT, fg=theme.ACCENT if phase == "active" else theme.FG_DIM)

    def _refresh_queue_badge(self) -> None:
        try:
            if getattr(self, "free_ai_label", None) is not None:
                self._refresh_free_ai_status()
            hot_cnt = len(getattr(self, "_hot_queue", []) or [])
            q_cnt = 0
            top = self.winfo_toplevel()
            _ex = getattr(top, "executor", None)
            q_obj = getattr(top, "queue", None) or getattr(_ex, "queue", None)
            if q_obj is not None and hasattr(q_obj, "counts"):
                _cts = q_obj.counts() or {}
                q_cnt = int(_cts.get("pending", 0) or 0) + int(_cts.get("running", 0) or 0)
            total = hot_cnt + q_cnt
            if getattr(self, "mode_label", None) is not None and self.mode_label.winfo_exists():
                self.mode_label.configure(
                    text=i18n.tr("followup.badge", count=total),
                    fg=(theme.ACCENT if total > 0 else theme.FG_FAINT),
                )
        except Exception:
            pass

    def _show_hot_queue_popup(self) -> None:
        source = self._hot_queue
        hot_list = list(source)
        items = []
        if hot_list:
            items.append((i18n.tr("followup.title", count=len(hot_list)), None))
            runner = self.runner
            turn = getattr(runner, "_project_turn_id", None)

            def ready():
                return (runner is not None and self.runner is runner
                        and getattr(runner, "_project_turn_id", None) == turn
                        and not self._busy and not runner.busy
                        and not getattr(self, "_dispatching_followup", False))

            def resume():
                # The menu may outlive a chat switch or an automatic dispatch.
                if ready() and self._hot_queue is source and source == hot_list:
                    self._run_hot_next(manual=True)
                    self._refresh_queue_badge()

            if ready():
                items.append((i18n.tr("followup.run_next"), resume))
            for idx, item in enumerate(hot_list):
                short = str(item).replace("\n", " ").strip()
                if len(short) > 54:
                    short = short[:51] + "…"
                def remove(i=idx, expected=item):
                    reqs = getattr(self, "_hot_queue", None)
                    if reqs is source and reqs == hot_list and reqs[i] == expected:
                        reqs.pop(i)
                    self._refresh_queue_badge()
                items.append((f"{idx + 1}. {short}  [✕]", remove))
            def clear():
                reqs = getattr(self, "_hot_queue", None)
                if reqs is source and reqs == hot_list:
                    reqs.clear()
                self._refresh_queue_badge()
            items.extend([("", None), (i18n.tr("followup.clear"), clear)])
        else:
            items.append((i18n.tr("followup.empty"), None))
        if self.on_open_queue:
            items.extend([("", None), (i18n.tr("followup.tasks"), self.on_open_queue)])
        point = SimpleNamespace(x_root=self.mode_label.winfo_rootx(),
                                y_root=self.mode_label.winfo_rooty() + self.mode_label.winfo_height())
        self._chat_menu(point, items)

    def take_hot_request(self) -> str:
        """Узяти наступний «гарячий» запит (порожній рядок — черга пуста)."""
        pending = getattr(self, "_hot_queue", None)
        if not pending:
            return ""
        text = pending.pop(0)
        if not pending:
            self._hot_queues.pop(self._hot_scope(), None)
        return text

    @property
    def hot_pending(self) -> int:
        """Скільки запитів чекає в «гарячій» черзі."""
        return len(getattr(self, "_hot_queue", None) or ())

    def _run_hot_next(self, *, manual: bool = False) -> bool:
        """Запустити наступний гарячий запит (кличе обробник ``done``).

        Повертає ``True``, якщо робота справді почалась — тоді стрічка не
        показує «готово» передчасно.
        """
        pending = self._hot_queue
        if not pending or self.runner is None or getattr(self, "_dispatching_followup", False):
            return False
        # A text-only follow-up must never consume a newer image draft.
        if self._pending_image_paths() or (pending.paused and not manual):
            return False
        if self.runner.busy:
            # done precedes the operation callback and worker thread exit.
            # Keep the head in place until start can accept it.
            runner = self.runner
            turn = getattr(runner, "_project_turn_id", None)

            def retry():
                if (self.runner is runner and self._hot_queue is pending
                        and getattr(runner, "_project_turn_id", None) == turn):
                    self._run_hot_next()

            self.after(50, retry)
            return False
        scope = self._hot_scope()
        text = pending[0]
        self._dispatching_followup = True
        try:
            if not self._send(text, hot=True):
                return False
        finally:
            self._dispatching_followup = False
        # A manual launch runs one item only. Keep any paused tail paused.
        if pending and pending[0] == text:
            pending.pop(0)
        if not pending and self._hot_queues.get(scope) is pending:
            self._hot_queues.pop(scope)
        return True

    def _record_user_request(self, text: str) -> None:
        """Queued requests are already displayed and saved when enqueued."""
        card = self._new_card(ROLE_USER, accent=theme.CHAT_USER, bg=theme.BG_CARD)
        self._body_text(card, text, tag_colour=theme.FG_BRIGHT)
        card.add_action("\u21ba", lambda t=text: self.rerun(t), "\u041f\u043e\u0432\u0442\u043e\u0440\u0438\u0442\u0438 \u0437\u0430\u043f\u0438\u0442")
        card.add_action("\u270e", lambda t=text: self.set_text(t), "\u0420\u0435\u0434\u0430\u0433\u0443\u0432\u0430\u0442\u0438 \u0437\u0430\u043f\u0438\u0442")
        card.add_action("\U0001f4cb", lambda t=text: self._copy(t), "\u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438 \u0437\u0430\u043f\u0438\u0442")
        self._show_card_thumbs(card, self._pending_image_paths())
        self.transcript.add(f"\n{ROLE_USER}\n{text}\n")
        self._remember("user", text)

    def _send(self, text: str, *, deep: Optional[bool] = None,
              plan_step: bool = False, hot: bool = False, operation_context=None) -> bool:
        """Надіслати запит агенту. Повертає ``True``, якщо робота СПРАВДІ почалась.

        ``deep`` керує режимом глибокого аналізу: ``None`` — вирішити
        самостійно за текстом, ``False`` — не вмикати (так робить черга
        задач: там задачі вже дрібні й розписані, а план лише гальмував би
        виконання), ``True`` — увімкнути примусово.

        ``plan_step=True`` означає «це вже готовий крок плану»: розбивати
        його НЕ можна. Раніше крок із черги містив загальну мету, текст
        перевищував поріг ``is_big_task``, і замість виконання запускалось
        НОВЕ планування — рекурсія, у якій агент не робив жодної файлової
        дії, а інтерфейс показував «аналіз» назавжди.

        Значення, що повертається, принципове для черги: якщо запит НЕ
        стартував (агент ще зайнятий, теки немає), виконавець має одразу
        повернути крок у чергу. Інакше крок «висів» би в стані «аналіз»
        назавжди — саме це й виглядало як зависання моделі.
        """
        # The task executor owns refused queue attempts. Never duplicate one
        # in the ordinary hot queue, where its recovery context would be lost.
        runner = getattr(self, "runner", None)
        if ChatPanel._desktop_reserved(self):
            self._note(i18n.tr("computer.use_panel"), kind="error")
            return False
        if (plan_step or operation_context is not None) and runner is not None and runner.busy:
            return False
        # Queuing a follow-up must never edit the active runner's history.
        self._post_answer_quiet = False
        text = (text or "").strip()
        if not text:
            return False
        if not self.runner:
            self._note("Агент ще не ініціалізований.", kind="error")
            return False
        if self.runner.busy:
            # ── ГАРЯЧЕ ДОДАВАННЯ (21.11.2026) ─────────────────────────────
            # Раніше тут стояло «Зачекай: агент ще виконує попередній
            # запит» — і текст ГУБИВСЯ: користувач мусив чекати, а потім
            # набирати все заново. Це особливо боляче на довгих задачах,
            # де модель працює хвилинами.
            #
            # Вимога користувача: «гаряче додавання завдань в чат на льоту
            # як для хмарних, так і локальних моделей». Тепер запит стає в
            # чергу й стартує САМ, щойно поточний хід завершиться. Модель
            # бачить його наступним кроком — тобто можна додавати
            # уточнення, не зупиняючи роботу.
            if not hot and not plan_step and operation_context is None:
                self._queue_hot(text)
            return False
        if hot and self._pending_image_paths():
            return False
        # A queued message is already retained. Never replace a newer draft
        # with its text if the project picker must be shown.
        source = self._hot_queue if hot else None
        turn = getattr(runner, "_project_turn_id", None) if hot else None
        if not self._project_ok("" if hot else text):
            return False
        # ── Модель могла бути вивантажена простоєм ─────────────────────────
        # Перевіряємо ПЕРЕД стартом роботи: якщо модель пішла з пам'яті,
        # оболонка підніме її, і запит не впаде з «модель недоступна».
        safe.call_quiet(self.before_send, where="підйом моделі перед запитом")
        guard = getattr(self, "folder_guard", None)
        if guard is not None:
            try:
                allowed = guard()
            except Exception:  # noqa: BLE001 - сторож теки не має валити відправку
                LOG.exception("Перевірка теки чату не вдалась")
                allowed = False
            if allowed is False:
                self._note("Запит лишається в теці цього чату. Інша папка не відкрита.",
                           kind="error")
                return False
        # Folder selection can enter a nested Tk event loop.
        if hot and (self.runner is not runner or self._hot_queue is not source
                    or getattr(runner, "_project_turn_id", None) != turn
                    or not source or source[0] != text or runner.busy
                    or self._pending_image_paths()):
            return False
        # Етапи показуємо ОДРАЗУ, до будь-якого розгалуження: людина має
        # бачити поділ задачі навіть тоді, коли далі йде глибокий аналіз
        # або черга. Розбиття локальне (без моделі), тож затримки не додає.
        self._activity.clear()
        self._inline_activity_card = None
        self._activity_visual_dirty = False
        self._show_local_stages(text)
        # Велике завдання розбиваємо на кроки автоматично — без жодних
        # команд. Користувач просто пише, чого хоче, як замовник.
        # Готовий крок плану НЕ розбиваємо: його вже виділила модель, і
        # повторне планування перетворювалось би на нескінченну рекурсію.
        if (not plan_step and operation_context is None) and not self._pending_image_paths() and self.auto_split and planner.is_big_task(text):
            if self.on_split_task:
                if not hot:
                    self._record_user_request(text)
                self._last_user_text = text
                self._scroll_to_end()
                self.on_split_task(text)
                # Планування почалося — це теж «робота запущена».
                return True
        if not hot:
            self._record_user_request(text)
        try:
            if hasattr(self, 'attachments_row'):
                for _w in self.attachments_row.winfo_children(): _w.destroy()
                self.attachments_row.grid_remove()
        except Exception: pass
        self._last_user_text = text
        safe.call_quiet(self.on_case_start, text, where="відкриття справи")
        # ── Режим обираємо З ТЕКСТУ, а не з перемикача ────────────────────
        # Користувач пише завдання, а не «режим роботи». Раніше він мусив
        # вручну вибрати «Чат / Агент / Код / План», і найчастіше лишався в
        # «Чат» — тоді агент відповідав текстом замість того, щоб працювати
        # з файлами. Тепер намір визначає наявний рушій
        # (:func:`modes.auto_mode`), однаково для локальних і хмарних
        # моделей: вибір не залежить від того, хто виконує запит.
        safe.call_quiet(self.on_auto_mode, text, where="визначення режиму")
        self.set_busy(True)
        # Складна задача: спершу показати в чаті аналіз і план, і лише потім
        # почати роботу. План складає :meth:`_plan_deep` у фоні.
        #
        # Для готового кроку плану глибокий аналіз ВИМКНЕНО завжди: крок
        # уже виділений моделлю, і повторне планування всередині кроку
        # давало рекурсію замість роботи.
        want_deep = False if plan_step or operation_context is not None or self._pending_image_paths() else (
            self._deep_wanted(text) if deep is None else bool(deep))
        if want_deep:
            self.begin_deep(text)
        self._scroll_to_end()
        if want_deep:
            self._plan_deep(text)
            return True
        started = (self._start_with_stages(text, fresh=plan_step,
                                          operation_context=operation_context)
                   if operation_context is not None else
                   self._start_with_stages(text, fresh=plan_step))
        # ``set_busy(True)`` уже стоїть вище. Якщо агент запит не прийняв і
        # потоку немає, індикатор «працює» лишався назавжди: події ``done``
        # не буде, бо хід не починався.
        if not started and not (self.runner and self.runner.busy):
            self.set_busy(False)
        return started

    # ── етапи задачі ───────────────────────────────────────────────────────
    def _arrow_thought(self, text: str, *, show: bool = True) -> None:
        self._set_input_live_status(text)
        """Показати/сховати зону «думки агента» над формою вводу.

        Думки живуть ОКРЕМИМ вікном над полем вводу, а не в стрічці чату:
        інакше вони розтягують стрічку й витісняють поле за екран. У зоні
        два рівні:

        * короткий рядок стану (завжди видно, коли агент працює);
        * повний текст думок — за кліком на заголовок (типово згорнутий).

        Раніше тут був ОДИН обрізаний до 200 символів рядок: довші
        міркування моделі зникали безслідно, і користувач не міг прочитати,
        чому агент обрав саме цей крок.
        """
        clean = (text or "").strip()
        try:
            if show and clean:
                flat = " ".join(clean.split())
                shown = flat if len(flat) <= 200 else flat[:199] + "…"
                self._thought_label.configure(text="◔ " + shown)
                self.thought_box.grid()
                # Повний текст — в історію вікна думок. Статуси агента теж
                # сюди потрапляють: вони пояснюють крок не гірше за модель.
                self._thought_append(flat)
            elif not show:
                self.thought_box.grid_remove()
        except (tk.TclError, AttributeError):
            pass

    def _thought_append(self, text: str) -> None:
        self._ensure_input_live_running()
        """Дописати рядок у вікно думок (без дублів поспіль)."""
        widget = getattr(self, "_thought_text", None)
        if widget is None or not text:
            return
        # Стеля: довгий хід із десятками статусів не має роздувати віджет.
        if getattr(self, "_thought_lines", 0) > 400:
            try:
                widget.configure(state="normal")
                widget.delete("1.0", "2.0")
                widget.configure(state="disabled")
            except tk.TclError:
                return
        else:
            self._thought_lines = getattr(self, "_thought_lines", 0) + 1
        try:
            last = widget.get("end-2l", "end-1c").strip() if widget.index("end-1c") != "1.0" else ""
        except tk.TclError:
            last = ""
        if last == text:
            return
        try:
            widget.configure(state="normal")
            widget.insert("end", text + "\n")
            widget.configure(state="disabled")
            # Автопрокрутка лише коли вікно розгорнуте: інакше немає сенсу.
            if getattr(self, "_thought_open", False):
                widget.see("end")
        except tk.TclError:
            pass

    def _thought_clear(self) -> None:
        """Очистити зону думок: новий чат не має показувати старі міркування.

        Викликається з :meth:`reset`, тобто на кожному перемиканні чату.
        Раніше такого методу не було (``reset`` кликав неіснуючий), і
        ``/новий`` падав з ``AttributeError`` — новий чат не відкривався.
        """
        self._thought_lines = 0
        widget = getattr(self, "_thought_text", None)
        if widget is not None:
            try:
                widget.configure(state="normal")
                widget.delete("1.0", "end")
                widget.configure(state="disabled")
            except tk.TclError:
                pass
        label = getattr(self, "_thought_label", None)
        if label is not None:
            try:
                label.configure(text="")
            except tk.TclError:
                pass
        box = getattr(self, "thought_box", None)
        if box is not None:
            try:
                box.grid_remove()
            except tk.TclError:
                pass

    def _thought_toggle(self) -> None:
        """Розгорнути/згорнути повний текст думок агента."""
        body = getattr(self, "_thought_body", None)
        arrow = getattr(self, "_thought_arrow", None)
        if body is None:
            return
        self._thought_open = not getattr(self, "_thought_open", False)
        try:
            if self._thought_open:
                body.pack(fill="both", expand=False, padx=(6, 6), pady=(2, 6),
                          after=self._thought_label)
                if arrow is not None:
                    arrow.configure(text="▾")
                self._thought_text.see("end")
            else:
                body.pack_forget()
                if arrow is not None:
                    arrow.configure(text="▸")
        except tk.TclError:
            pass

    def _show_agent_plan(self, event: AgentEvent) -> None:
        """Показати план агента в смузі етапів над композером.

        Подія приходить по одному кроку, тож етапи накопичуються: перша
        подія починає нову смугу, наступні додаються. Так модель і людина
        бачать ТУ САМУ структуру, а не два різні плани.
        """
        index = int(event.data.get("index") or 0)
        total = int(event.data.get("total") or 0)
        if index <= 1:
            self._agent_plan_stages = []
        stages = self._agent_plan_stages
        tools = tuple(str(item) for item in
                      (event.data.get("tools") or []) if str(item))
        stages.append(task_plan.Stage(
            text=str(event.text or f"Крок {index}"),
            index=max(1, index),
            state=task_plan.STAGE_PENDING,
            tools=tools,
        ))
        if len(stages) != total and total > 0:
            return
        # Усі кроки зібрано — показуємо смугу й позначаємо перший як активний.
        try:
            self.stage_strip.set_stages(stages, goal=self._last_user_text)
            self.stage_strip.update_stage(stages[0].index,
                                          task_plan.STAGE_RUNNING)
        except tk.TclError:
            pass

    def _show_local_stages(self, text: str) -> list[task_plan.Stage]:
        """Показати етапи задачі над композером (розбиття без моделі).

        Смуга починається з нової задачі, а не з попередньої. Один етап не
        показуємо: смуга з єдиним рядком «те саме, що я написав» лише
        забирала б місце над полем вводу.
        """
        self.stage_strip.clear()
        stages = task_plan.split_into_stages(text)
        if len(stages) > 1:
            self.stage_strip.set_stages(stages, goal=text)
        return stages

    def _start_with_stages(self, text: str, *, fresh: bool = False,
                           operation_context=None) -> bool:
        """Почати роботу з підказкою про доречні інструменти.

        Навіщо: агент бере не той інструмент, коли бачить усі 19 одразу.
        Тут до запиту додається перелік доречних — модель обирає серед них.

        ``fresh=True`` — почати з чистої історії (крок черги: він має бути
        незалежним запитом, а не продовженням попереднього кроку).

        Повертає ``True``, якщо агент справді прийняв запит.
        """
        stages = self.stage_strip.stages or task_plan.split_into_stages(text)
        self._stage_tools = task_plan.tools_for_intents(
            task_plan.understand(text).intents)
        hint = task_plan.tools_hint(self._stage_tools)
        prompt = f"{text}\n\n{hint}" if hint else text
        if stages:
            self.stage_strip.update_stage(stages[0].index,
                                          task_plan.STAGE_RUNNING)
        kwargs = {"fresh": fresh}
        if operation_context is not None:
            kwargs["operation_context"] = operation_context
        provider = getattr(self, "chat_id_provider", None)
        if callable(provider):
            kwargs["chat_id"] = str(provider() or "")
        accepted = bool(self.runner.start(prompt, **kwargs))
        if accepted:
            # An interrupted answer need not have emitted a final assistant event.
            if getattr(self, "_stream_parts", None) or getattr(self, "_stream_reasoning", None):
                self._end_stream()
            self.clear_project_results()
        return accepted

    def advance_stage(self, *, ok: bool = True) -> None:
        """Позначити поточний етап виконаним і перевести наступний у роботу."""
        stages = self.stage_strip.stages
        if not stages:
            return
        current = self.stage_strip.running_index()
        if current < 0:
            current = next((s.index for s in stages if not s.settled), -1)
        if current < 0:
            return
        self.stage_strip.update_stage(
            current, task_plan.STAGE_DONE if ok else task_plan.STAGE_FAILED)
        following = next((s.index for s in stages
                          if s.index > current and not s.settled), -1)
        if following >= 0:
            self.stage_strip.update_stage(following, task_plan.STAGE_RUNNING)

    def finish_stages(self, *, ok: bool = True) -> None:
        """Завершити всі етапи (хід агента закінчився)."""
        for stage in self.stage_strip.stages:
            if stage.running:
                self.stage_strip.update_stage(
                    stage.index,
                    task_plan.STAGE_DONE if ok else task_plan.STAGE_FAILED)

    def _open_stage_details(self) -> None:
        """Клік по смузі етапів — показати повний список у «Справах»."""
        safe.call_quiet(self.on_case_start, self._last_user_text or "Етапи задачі",
                        where="відкриття справи зі смуги етапів")

    def _deep_narration(self, text: str) -> None:
        clean = (text or "").strip()
        if not clean:
            return
        try:
            dc = getattr(self, "_deep_card", None)
            if dc is not None and hasattr(dc, "add_narration"):
                dc.add_narration(clean)
                return
        except Exception:
            pass
        try:
            self._note(clean)
        except Exception:
            pass

    def set_deep_plan(self, steps) -> None:
        items = [str(s).strip() for s in (steps or []) if str(s).strip()]
        if not items:
            return
        try:
            if hasattr(self, "stage_strip") and self.stage_strip is not None:
                if hasattr(self.stage_strip, "set_stages"):
                    self.stage_strip.set_stages(items)
                elif hasattr(self.stage_strip, "load_plan"):
                    self.stage_strip.load_plan(items)
            top = self.winfo_toplevel()
            vs = getattr(top, "v_split", None)
            if vs is not None and len(vs.panes()) >= 2:
                idx_s = len(vs.panes()) - 2
                cur_s = int(vs.sashpos(idx_s))
                max_s = max(160, int(vs.winfo_height()) - (theme.COMPOSER_HEIGHT + 58))
                if cur_s > max_s:
                    vs.sashpos(idx_s, max_s)
        except Exception:
            pass
        try:
            dc = getattr(self, "_deep_card", None)
            if dc is not None and hasattr(dc, "set_plan"):
                dc.set_plan(items)
            elif hasattr(self, "_deep_narration"):
                self._deep_narration("План дій:\n" + "\n".join(f"{i+1}. {st}" for i, st in enumerate(items)))
        except Exception:
            pass

    def _plan_deep(self, text: str) -> None:
        """Скласти план у фоні, показати його й аж тоді почати роботу.

        План — окремий короткий запит до моделі. Якщо модель недоступна або
        не дала кроків, агент усе одно стартує: краще працювати без плану,
        ніж не працювати зовсім. Причину показуємо наративом у картці.
        """
        settings = getattr(self, "settings", None)
        llm = getattr(settings, "llm", None)
        if llm is None or not str(getattr(llm, "model", "") or "").strip():
            self._deep_narration("Модель не вибрана — працюю без плану, одразу дією.")
            started = self._start_with_stages(text)
            if not started and not (self.runner and self.runner.busy):
                self.set_busy(False)
            return
        self._planner_queue: "queue.Queue[tuple[list[str], str]]" = queue.Queue()
        # Тека проєкту: без неї модель планує «взагалі» й вигадує чужий
        # стек (перевірено наживо: на Tkinter-проєкт пропонувала HTML/CSS/JS).
        root = getattr(self, "_workspace_root", None)

        def work() -> None:
            steps, error = deep_mode.plan_tasks(text, llm, root=root)
            q = getattr(self, "_planner_queue", None)
            if q is not None:
                q.put((steps, error))

        threading.Thread(target=work, daemon=True).start()
        self._poll_planner(text)

    def _poll_planner(self, text: str, *, attempt: int = 0) -> None:
        """Дочекатись плану в головному потоці й запустити агента.

        Опікун дедлайну. Раніше ``after(150)`` планувався без ліміту:
        якщо ``deep_mode.plan_tasks`` не повертав нічого (модель повисла,
        рушій зайнятий іншим запитом), опитування й спінер «міркую…»
        лишались назавжди — зовні це виглядало як зависання програми, хоч
        інтерфейс жив. Після ``PLANNER_DEADLINE_TICKS`` чесно йдемо далі
        без плану: агент і без нього виконує завдання.
        """
        pending = getattr(self, "_planner_queue", None)
        if pending is None:
            return
        try:
            steps, error = pending.get_nowait()
        except queue.Empty:
            if attempt >= PLANNER_DEADLINE_TICKS:
                # План не прийшов — не тримаємо користувача в очікуванні.
                self._planner_queue = None
                self._deep_narration(
                    "План не надійшов вчасно — починаю одразу з роботи.")
                self._start_with_stages(text)
                return
            try:
                if self._timer_alive():
                    self.after(150, lambda: self._poll_planner(text,
                                                               attempt=attempt + 1))
            except tk.TclError:
                pass
            return
        self._planner_queue = None
        if steps:
            self.set_deep_plan(steps)
        else:
            reason = f" ({error[:80]})" if error else ""
            self._deep_narration(f"План не склався{reason} — починаю одразу з роботи.")
        # Агент стартує, щойно план на екрані: спершу перша задача плану.
        stages = self.stage_strip.stages
        if stages:
            self.stage_strip.update_stage(stages[0].index,
                                          task_plan.STAGE_RUNNING)
        started = self._start_with_stages(text)
        if not started and not (self.runner and self.runner.busy):
            self.set_busy(False)

    def _remember(self, role: str, text: str, *, meta=None) -> None:
        """Зберегти повідомлення в історію чатів (якщо підключено).

        Під час відтворення збереженої історії запис заборонений: інакше
        кожне відкриття чату дублює його ж повідомлення у ``chats.json``.
        """
        if self._replaying:
            return
        if self.on_message is None or not (text or "").strip():
            return
        # Збій збереження історії має бути ВИДНО: інакше повідомлення
        # зникає з пам'яті без жодного сліду.
        kwargs = {"meta": meta} if meta else {}
        safe.call(self.on_message, role, text, where="збереження історії чату",
                  on_error=self._note, **kwargs)

    # ── події агента ───────────────────────────────────────────────────────

    def _timer_alive(self) -> bool:
        """Чи можна ще планувати ``after`` (віджет існує й вікно живе)."""
        try:
            return bool(self.winfo_exists())
        except Exception:  # noqa: BLE001 - віджет уже знищено
            return False

    def _poll_events(self) -> None:
        next_poll_ms = 90
        if self.runner:
            deadline = time.monotonic() + 0.012
            try:
                # Стрімінг сипле багато дрібних подій — обробляємо з запасом,
                # інакше черга росте швидше, ніж ми її читаємо.
                for _ in range(400):
                    event = self.runner.events.get_nowait()
                    self._handle_event(event)
                    if time.monotonic() >= deadline:
                        next_poll_ms = 1
                        break
            except queue.Empty:
                pass
        self._flush_stream()
        self._flush_activity_visual()
        try:
            if self._timer_alive():
                self._events_after = self.after(next_poll_ms, self._poll_events)
        except tk.TclError:
            self._events_after = None

    def cancel_events(self) -> None:
        """Скасувати відкладене опитування подій агента."""
        job = getattr(self, "_events_after", None)
        if job is not None:
            try:
                self.after_cancel(job)
            except (tk.TclError, ValueError):
                pass
            self._events_after = None

    def _handle_event(self, event: AgentEvent) -> None:
        # Панель «Справи» має бачити кожну подію — навіть ту, яку стрічка
        # чату лише побіжно згадує. Збій підписника не має ламати чат,
        # але й не повинен зникати безслідно.
        turn_id = event.data.get("turn_id")
        if turn_id:
            if turn_id != getattr(self.runner, "_project_turn_id", ""):
                return
            provider = getattr(self, "chat_id_provider", None)
            if callable(provider) and str(provider() or "") != event.data.get("chat_id", ""):
                return
            # A project switch may keep the same chat and turn. Compare the
            # captured absolute path without filesystem I/O on the Tk thread.
            if event.kind == "done" or event.kind in TURN_DISPLAY_EVENTS:
                current = getattr(getattr(self, "settings", None), "workspace", None)
                source = event.data.get("workspace")
                if not current or not source or Path(source) != Path(current):
                    return
        safe.call_quiet(self.on_event, event, where="панель справ")
        if event.kind == "assistant":
            self._add_assistant(event.text, offline=bool(event.data.get("offline")),
                                final=bool(event.data.get("final", True)))
        elif event.kind == "reasoning":
            # Думки моделі: у журнал роботи (він згорнутий) І коротким
            # рядком у зону над формою. Друга гілка `reasoning` нижче була
            # недосяжною — Python зупиняється на першому збігу, тож
            # `_arrow_thought` для думок не викликався взагалі.
            thought = response_engine.clean_for_chat(event.text)
            if thought:
                self._add_reasoning(thought)
            pass  # SINGLE_UNIFIED_THOUGHTS_DOCK
        elif event.kind == "token":
            self._on_token(event.text)
        elif event.kind == "reasoning_token":
            self._on_reasoning_token(event.text)
        elif event.kind == "tool_call":
            # Keep arguments in the tool inspector, never the thought feed.
            name = str(event.data.get("name") or "tool")
            self._add_reasoning(f"🛠 Інструмент: {name}")
            self._add_tool_call(event)
        elif event.kind == "tool_result":
            name = str(event.data.get("name") or "tool")
            marker = "✓" if event.data.get("ok") is True else "✗"
            self._add_reasoning(f"{marker} Результат: {name}")
            self._add_tool_result(event)
        elif event.kind == "status":
            self._add_status(event.text)
            if self.on_status:
                self.on_status(event.text)
            # ── «ДУМКИ АГЕНТА» — ЛИШЕ ДУМКИ ────────────────────────────────
            # Раніше сюди писались і статуси агента, і вони ж лягали рядком
            # у журнал «Аналіз запиту». Через це той самий рядок («Інструменти
            # цього кроку: 14 із 83…») було видно ДВІЧІ — у журналі й над
            # формою вводу (скарга користувача 21.11.2026). Статус — це крок
            # роботи, його місце в журналі; у зоні думок лишаються думки
            # моделі (гілка ``reasoning`` вище).
            pass
        elif event.kind == "llm_retry":
            # Повторна спроба запиту до моделі: окремий рядок журналу, щоб
            # людина бачила, що робота йде, а не «зависло».
            try:
                self._work_log().add_retry(
                    int(event.data.get("attempt") or 1),
                    int(event.data.get("total") or 1),
                    float(event.data.get("wait") or 0.0),
                    str(event.data.get("reason") or ""),
                )
            except (tk.TclError, AttributeError, ValueError):
                pass
            if self.on_status:
                self.on_status(event.text)
            self._scroll_to_end()
        elif event.kind == "plan_step":
            # Агент побудував план із кадру наміру (без моделі). Показуємо
            # його тією самою смугою етапів, що й розбиття задачі: людина
            # має бачити, з чого складається робота, ще до першого виклику.
            self._show_agent_plan(event)
        elif event.kind == "stats":
            stats = event.data.get("step_stats")
            if stats is not None:
                self.stats_bar.set_stats(stats)
        elif event.kind == "git_offer":
            self._add_git_offer(event)
        elif event.kind == "error":
            self._note(event.text, kind="error")
            self.end_deep(ok=False)
            if self.runner is None or not self.runner.busy:
                self.set_busy(False)
        elif event.kind == "done":
            if getattr(self, "_stream_parts", None) or getattr(self, "_stream_card", None) is not None:
                self._end_stream()
            self._refresh_attachments()
            ok = event.data.get("ok") is True
            self._finish_work_log(ok=ok)
            try:
                if getattr(self, "_thought_stages", None):
                    self._thought_stages[-1]["expanded"] = False
                    self._build_thought_stages_accordion()
                    self._save_thought_stages()
            except Exception:
                pass
            self.end_deep(ok=ok)
            # Хід завершився — етап, що був у роботі, отримує підсумок.
            # Без цього спінер крутився б вічно після останньої відповіді.
            self.finish_stages(ok=ok)
            # Freeze the current card before any queued turn starts.
            self._flush_activity_visual(force=True)
            self._inline_activity_card = None
            # Зона мислення більше не потрібна — приховуємо, щоб не
            # забирала місце над полем вводу.
            # disabled_arrow: self._arrow_thought("", show=False)
            self.set_busy(False)
            # Прокрутка вниз ПІСЛЯ дорахунку layout: картка відповіді щойно
            # створена, і звичайний _scroll_to_end прокручував до ще старої
            # висоти — користувач лишався всередині останньої відповіді.
            self._settle_scroll()
            # A cancelled turn must not silently start more work. Only the
            # explicit menu action can start the next paused request.
            pending = self._hot_queue
            outcome = event.data.get("outcome") or {}
            if pending and (pending.paused or outcome.get("status") == "cancelled"):
                pending.paused = True
                self._note(i18n.tr("followup.paused"))
                return
            try:
                if not self._pending_image_paths():
                    self._run_hot_next()
            except Exception:  # noqa: BLE001 - черга не має ламати хід
                LOG.debug("Гарячий запит не запущено", exc_info=True)

    # ── стрімінг ───────────────────────────────────────────────────────────
    def _on_token(self, piece: str) -> None:
        """Шматок тексту від моделі — накопичуємо для живого показу."""
        if not piece:
            return
        self._stream_parts.append(piece)
        self._stream_dirty = True

    def _on_reasoning_token(self, piece: str) -> None:
        """Шматок роздумів — у журнал роботи, у міру надходження."""
        if not piece:
            return
        self._stream_reasoning.append(piece)
        self._stream_dirty = True

    def _flush_stream(self) -> None:
        self._ensure_input_live_running()
        """Показати накопичений стрім (виклик із циклу подій, не з потоку).

        Текст під час генерації малюється ТИМ САМИМ рендерером, що й
        фінальна відповідь. Раніше тут був простий ``insert`` — і поки
        модель писала, користувач бачив сирий markdown (``**…**``, ```),
        а після завершення все різко переформатовувалось. Тепер
        форматування стабільне від першого токена.

        Незакритий блок коду — звичайний стан стріму: ``parse_markdown``
        уже вважає його кодом до кінця тексту, тож блок не «стрибає».
        """
        if not self._stream_dirty:
            return
        self._stream_dirty = False
        text = response_engine.stream_preview("".join(self._stream_parts))
        self._desktop_preview = text[-8192:]
        thought = response_engine.stream_preview("".join(self._stream_reasoning))
        if thought:
            log = self._work_log()
            if log is not None:
                try:
                    log.set_live_reasoning(thought)
                except (tk.TclError, AttributeError):
                    pass
        if not text:
            return
        widget = self._stream_widget
        if widget is None:
            # Перший шматок: створюємо картку відповіді й пишемо в неї.
            #
            # ── ЖУРНАЛ ТУТ НЕ ЗАКРИВАЄМО ──────────────────────────────────
            # Раніше стояв ``_finish_work_log(ok=True)``: журнал закривався
            # на ПЕРШОМУ ж токені відповіді. Через це наступний виклик
            # інструмента створював НОВИЙ журнал (``_work_log`` бачив
            # ``self._log is None``), і одна задача розсипалась на кілька
            # карток: журнал зі статусами → відповідь → журнал з кроком
            # інструмента → відповідь…
            #
            # Заміряно живим прогоном: за один хід «покажи файли» з'явилось
            # 6 карток журналу, і крок ``list_dir`` опинявся в ІНШІЙ картці,
            # ніж статуси. Користувач бачив «Готово · 0 кроків», хоч
            # інструмент справді відпрацював.
            #
            # Тепер журнал живе до кінця ходу (закривається в ``done``), і
            # всі кроки — статуси, інструменти, нотатки — в одній картці.
            card = self._new_card(ROLE_AGENT, accent=theme.CHAT_OK, bg=theme.BG_CARD)
            widget = tk.Text(
                card.content, wrap="word", height=1, width=1, bd=0,
                highlightthickness=0, background=card._bg, foreground=theme.FG,
                insertbackground=theme.FG_BRIGHT, font=self.fonts.chat,
                padx=0, pady=0, spacing1=2, spacing3=3, cursor="arrow",
                selectbackground=theme.SELECTION,
            )
            widget.pack(fill="x")
            widget.configure(state="normal")
            self._bind_text_wheel(widget)
            self._stream_widget = widget
            self._stream_card = card
            self._stream_renderer = markdown_view.MarkdownRenderer(
                widget, self.fonts, self._palette(getattr(card, "_bg", "")))
            try:
                self._stream_renderer.configure_tags()
            except tk.TclError:
                self._stream_renderer = None
        renderer = getattr(self, "_stream_renderer", None)
        try:
            if renderer is not None:
                # ``clear=False`` неможливий: перемальовуємо з нуля, інакше
                # теги накладаються на старий текст і код «пливе».
                renderer.render(text, clear=True)
            else:
                widget.delete("1.0", "end")
                widget.insert("1.0", text)
            # Під час стрімінгу теж без обмеження: текст має рости, а не
            # обрізатись у власну прокрутку.
            self._fit_text(widget)
        except tk.TclError:
            self._stream_widget = None
            self._stream_renderer = None
            return
        self._scroll_to_end()

    def _end_stream(self, final_text: str | None = None) -> str:
        """Discard provisional stream; only the final event may supply an answer."""
        text = response_engine.clean_for_chat(final_text) if final_text is not None else ""
        self._stream_parts.clear()
        self._desktop_preview = ""
        self._stream_reasoning.clear()
        self._stream_dirty = False
        card = self._stream_card
        self._stream_card = None
        self._stream_widget = None
        self._stream_renderer = None
        if card is not None:
            # Тимчасова картка теж лежить у self._cards — інакше після
            # знищення лишається «мертвий» віджет у списку, і ліміт карток
            # рахує фантоми.
            try:
                self._cards.remove(card)
            except ValueError:
                pass
            try:
                card.destroy()
            except tk.TclError:
                pass
        return text

    @property
    def streaming(self) -> bool:
        """Чи зараз іде живий вивід."""
        return bool(self._stream_parts) or self._stream_card is not None

    def _add_assistant(self, text: str, *, offline: bool = False,
                       final: bool = True, activity_view=None) -> None:
        """Відповідь агента.

        Проміжний текст (модель каже, що робитиме далі) — це рядок журналу
        роботи. Фінальна відповідь — окрема картка, як і раніше.

        У режимі глибокого аналізу проміжний текст стає **окремим абзацом у
        картці аналізу**: саме так на скріншоті видно думки агента між
        згортаними блоками.
        """
        text = response_engine.clean_for_chat(text)
        # An empty sanitized final is authoritative; never resurrect raw
        # stream chunks or persist them into chat history.
        if not text:
            self._end_stream("")
            return
        if not final and self.deep_active():
            self._deep_narration(text)
            self.transcript.add(f"\n{ROLE_AGENT}\n{text}\n")
            return
        if not final and self._log is not None:
            try:
                if self._log.winfo_exists():
                    self._log.add_narration(text)
                    self.transcript.add(f"\n{ROLE_AGENT}\n{text}\n")
                    self._scroll_to_end()
                    return
            except tk.TclError:
                pass
        # Відповідь показуємо після журналу, тож журнал завершуємо першим.
        # Якщо йшов живий вивід — прибираємо тимчасову картку й беремо
        # повний текст звідти (він уже на екрані, дублювати не треба).
        streamed = self._end_stream(text)
        if streamed and not final:
            final = True
        text = streamed or text
        self._finish_work_log(ok=True)
        role = "АГЕНТ · локальний роутер" if offline else ROLE_AGENT
        if not self._replaying and final:
            activity_view = project_activity(self._activity.rows)
        card = None if self._replaying else self._inline_activity_card
        if card is None or not card.winfo_exists():
            card = self._new_card(role, accent=theme.CHAT_OK, bg=theme.BG_CARD)
        if activity_view is not None and activity_view.retained:
            self._show_inline_activity(card, activity_view)
        self._inline_activity_card = None
        self._render_markdown(card, text, key_prefix=f"a{len(self._cards)}")
        self.transcript.add(f"\n{role}\n{text}\n")
        meta = {"inline_activity": activity_to_meta(activity_view)} if activity_view is not None and activity_view.retained else None
        self._remember("assistant", text, meta=meta)
        if not self._replaying and final:
            self._activity_visual_dirty = False
        card.add_action("\U0001f4cb", lambda t=text: self._copy(t), "Копіювати відповідь")
        card.add_action("⇥", lambda: self._insert_last_code(card), "Вставити код у редактор")
        self._scroll_to_end()

    def _render_markdown(self, card: _MessageCard, text: str, *, key_prefix: str = "") -> None:
        widget = tk.Text(
            card.content, wrap="word", height=1, width=1, bd=0, highlightthickness=0,
            background=card._bg, foreground=theme.FG, insertbackground=theme.FG_BRIGHT,
            font=getattr(self.fonts, "chat_body", self.fonts.chat),
            padx=0, pady=0, spacing1=1, spacing3=2,
            state="normal", cursor="arrow", selectbackground=theme.SELECTION,
        )
        widget.pack(fill="x")
        renderer = markdown_view.MarkdownRenderer(
            widget, self.fonts, self._palette(getattr(card, "_bg", "")))
        renderer.configure_tags()
        blocks = renderer.render(text, clear=True)
        # Ті самі блоки коду, але вже як ЧАСТИНИ повідомлення: звідти їх
        # бере «вставити в редактор», і саме вони зберігаються в історії.
        # Раніше індекси рахував рендерер, і будь-яка зміна розбору ламала
        # відповідність «кнопка → код».
        try:
            parts = message_parts.build_parts(text)
            codes = [part.content for part in message_parts.code_parts(parts)]
        except Exception:  # noqa: BLE001 - рендер не має падати через це
            codes = blocks
        for index, code in enumerate(codes or blocks):
            key = f"{key_prefix}:{index}"
            self._pending_code[key] = code
        widget.configure(state="disabled")
        # ``key_prefix`` — щоб «скопіювати весь код» знав, які блоки належать
        # САМЕ цій відповіді (див. ``_all_code``).
        try:
            card.key_prefix = key_prefix  # type: ignore[attr-defined]
        except tk.TclError:
            pass
        self._track_text(card, widget, max_lines=0, text=text)
        # Рендерер запам'ятовуємо: при зміні теми ним же перемальовуємо текст.
        try:
            card.renderer = renderer  # type: ignore[attr-defined]
        except tk.TclError:
            pass
        # Відповідь показуємо ПОВНІСТЮ: жодних власних прокруток усередині
        # картки — інакше між повідомленнями з'являлась смуга прокрутки.
        self._fit_text(widget)
        # Права кнопка: на коді — дії з кодом, поза кодом — дії з текстом.
        # Обидва меню потрібні (вимога 21.11.2026): раніше правий клік поза
        # блоком коду не давав нічого, і скопіювати відповідь можна було
        # лише виділенням мишею.
        widget.bind("<Button-3>", lambda e, r=renderer, c=card:
                    self._code_menu(e, r, c)
                    if self._code_index_at(e, c) is not None
                    else self._text_menu(e, c))

    def _palette(self, bg: str = "") -> markdown_view.ChatPalette:
        """Кольори markdown для картки з фоном ``bg``.

        ``bg`` важливий: горизонтальна лінія та цитата малюються ПОВЕРХ
        картки, і якщо взяти тут сталий ``BG_CARD``, на полотні зливається
        з тлом смуга іншого відтінку.
        """
        surface = bg or theme.BG_CARD
        return markdown_view.ChatPalette(
            fg=theme.FG, fg_dim=theme.FG_DIM, fg_bright=theme.FG_BRIGHT, accent=theme.ACCENT,
            success=theme.SUCCESS, warn=theme.WARN, error=theme.ERROR,
            code_bg=theme.BG_EDITOR, code_fg=theme.ACCENT, border=theme.BORDER,
            bg=surface, bg_input=theme.BG_INPUT, selection=theme.SELECTION,
        )

    # ── diff-перегляд змін ─────────────────────────────────────────────────
    def _show_diff(self, path: str, old_text: str, new_text: str) -> None:
        """Картка diff у стилі Cursor: заголовок файла + рядки +/−.

        Рядки на зеленому/червоному тлі, службові — приглушені. Блок
        колапсувався, як tool-call: клік по заголовку ховає тіло.
        """
        card = self._new_card("", accent=theme.SUCCESS, bg=theme.BG_CARD)
        try:
            card.role_label.master.pack_forget()
        except (tk.TclError, AttributeError):
            pass
        lines = make_diff_lines(old_text, new_text)
        added = sum(1 for kind, _t in lines if kind == "add")
        removed = sum(1 for kind, _t in lines if kind == "del")
        name = Path(path).name if path else "зміни"

        header = tk.Frame(card.content, bg=theme.BG, cursor="hand2")
        header.pack(fill="x")
        header.columnconfigure(1, weight=1)
        arrow = tk.Label(header, text="▾", bg=theme.BG, fg=theme.FG_FAINT,
                         font=theme.font(8))
        arrow.grid(row=0, column=0, padx=(0, 6))
        tk.Label(header, text=f"diff · {name}", bg=theme.BG, fg=theme.FG,
                 font=theme.font(9, "bold"), anchor="w").grid(row=0, column=1, sticky="w")
        stats = tk.Label(header, text=f"+{added} −{removed}", bg=theme.BG,
                         fg=theme.SUCCESS, font=theme.font(8))
        stats.grid(row=0, column=2, sticky="e")

        body = tk.Frame(card.content, bg=theme.BG_EDITOR, bd=0, highlightthickness=0)
        body.pack(fill="x", pady=(6, 0))
        inner = tk.Frame(body, bg=theme.BG_EDITOR)
        inner.pack(fill="x", padx=1, pady=1)
        mono = self.fonts.mono_small
        for kind, text in lines[:400]:
            if kind == "add":
                bg, fg, sign = theme.DIFF_ADD_BG, theme.DIFF_ADD_FG, "+"
            elif kind == "del":
                bg, fg, sign = theme.DIFF_DEL_BG, theme.DIFF_DEL_FG, "−"
            else:
                bg, fg, sign = theme.BG_EDITOR, theme.FG_FAINT, " "
            row = tk.Frame(inner, bg=bg)
            row.pack(fill="x")
            tk.Label(row, text=sign, bg=bg, fg=fg, font=mono,
                     width=1, anchor="nw").pack(side="left")
            shown = (text or "")[:240]
            tk.Label(row, text=shown, bg=bg, fg=fg, font=mono, anchor="w",
                     justify="left").pack(side="left", fill="x", expand=True)
        if len(lines) > 400:
            tk.Label(inner, text=f"… і ще {len(lines) - 400} рядків", bg=theme.BG_EDITOR,
                     fg=theme.FG_FAINT, font=theme.font(8)).pack(anchor="w", padx=8, pady=4)

        def toggle(_event=None) -> None:
            try:
                if body.winfo_ismapped():
                    body.pack_forget()
                    arrow.configure(text="▸")
                else:
                    body.pack(fill="x", pady=(6, 0), after=header)
                    arrow.configure(text="▾")
            except tk.TclError:
                pass

        for widget in (header, arrow):
            widget.bind("<Button-1>", toggle)
        self._scroll_to_end()

    def _show_screenshot(self, path: str, caption: str = "") -> None:
        """Вбудований скріншот у стрічці (результат роботи агента).

        Раніше тут вимагався Pillow (``ImageTk``), а його в проєкті не було —
        тож навіть коли знімок існував, користувач бачив лише рядок тексту.
        Тепер:

        * **Tk 8.6+/9** уміє PNG сам (``tk.PhotoImage``) — малюємо напряму;
        * якщо PNG завеликий для Tk, зменшуємо його нашим модулем
          :mod:`screenshot` (без залежностей) і показуємо зменшене;
        * якщо картинку показати не вдалось — чесно кажемо шлях, а не
          мовчимо.
        """
        clean = (path or "").strip().strip("'\"")
        if not clean or not Path(clean).exists():
            return
        try:
            max_width = max(240, self._wrap_width() - 24)
        except (tk.TclError, AttributeError):
            max_width = 480

        photo = self._load_photo(Path(clean), max_width)
        card = self._new_card("", accent=theme.SUCCESS, bg=theme.BG_CARD)
        try:
            card.role_label.master.pack_forget()
        except (tk.TclError, AttributeError):
            pass
        tk.Label(card.content, text=f"⊠ {caption or Path(clean).name}",
                 bg=theme.BG, fg=theme.FG_DIM,
                 font=theme.font(8)).pack(anchor="w", pady=(0, 4))
        if photo is None:
            # Не вдалось показати — даємо шлях і кнопку «відкрити».
            row = tk.Frame(card.content, bg=theme.BG)
            row.pack(anchor="w", pady=(0, 4))
            tk.Label(row, text="Знімок збережено, але показати не вдалось:",
                     bg=theme.BG, fg=theme.WARN,
                     font=theme.font(8)).pack(anchor="w")
            tk.Label(row, text=str(clean), bg=theme.BG, fg=theme.FG_FAINT,
                     font=self.fonts.mono_small, wraplength=max_width,
                     justify="left").pack(anchor="w")
            return
        holder = tk.Label(card.content, image=photo, bg=theme.BG_EDITOR,
                          bd=1, relief="solid", cursor="hand2")
        holder.image = photo  # type: ignore[attr-defined] - тримаємо посилання
        holder.pack(anchor="w", padx=1, pady=(0, 4))
        holder.bind("<Button-1>", lambda _e, p=clean: self._open_screenshot(p))
        widgets.Tip(holder, f"{clean} — натисни, щоб відкрити на весь екран")
        self._scroll_to_end()

    def _load_photo(self, path: Path, max_width: int):
        """Завантажити зображення для показу (Tk PhotoImage, без Pillow)."""
        try:
            photo = tk.PhotoImage(file=str(path))
        except tk.TclError as exc:
            LOG.debug("Tk не прочитав зображення: %s", exc, exc_info=True)
            return None
        if photo.width() <= max_width:
            return photo
        # Завелике: зменшуємо через ``subsample`` (цілочисельне зменшення
        # без втрати якості й без бібліотек). Крок 2..8 — достатньо для
        # знімка екрана 4K у колонку чату.
        step = 2
        while step <= 8 and photo.width() // step > max_width:
            step += 1
        if step > 8:
            step = 8
        try:
            return tk.PhotoImage(file=str(path)).subsample(step, step)
        except tk.TclError:
            return photo

    def _open_screenshot(self, path: str) -> None:
        """Показати знімок окремим вікном (на весь екран)."""
        target = Path(str(path))
        if not target.exists():
            self._note(f"Файл знімка вже видалено: {target}")
            return
        try:
            window = tk.Toplevel(self)
            window.title(f"Скріншот · {target.name}")
            window.configure(bg=theme.BG)
            photo = tk.PhotoImage(file=str(target))
            # Обмежуємо розмір вікна екраном.
            scale = 1
            while (photo.width() // scale > window.winfo_screenwidth() - 60
                   or photo.height() // scale > window.winfo_screenheight() - 120):
                scale += 1
                if scale > 8:
                    break
            if scale > 1:
                photo = photo.subsample(scale, scale)
            label = tk.Label(window, image=photo, bg=theme.BG)
            label.image = photo  # type: ignore[attr-defined]
            label.pack(fill="both", expand=True)
            window.bind("<Escape>", lambda _e: window.destroy())
            window.lift()
        except tk.TclError as exc:
            self._note(f"Не вдалось відкрити знімок: {exc}")

    def _code_menu(self, event, renderer, card: _MessageCard) -> None:
        """Меню правої кнопки: окремо код, окремо ЦЯ відповідь, окремо все.

        Вимога користувача (21.11.2026): «потрібне окреме копіювання для
        запиту користувача і окреме для повної відповіді агента і окремо для
        коду».

        Що було не так. Пункт «Копіювати всю відповідь» брав
        ``self.transcript.get()`` — а це ВЕСЬ чат: людина натискала
        «скопіювати відповідь» і отримувала всю розмову разом із власними
        запитами. Тепер кожен пункт копіює РІВНО те, що названо.
        """
        index = self._code_index_at(event, card)
        items: list[tuple[str, Optional[Callable[[], None]]]] = []
        if index is not None:
            code = renderer.get_code(index)
            items.append(("Копіювати код", lambda: self._copy(code or "")))
            items.append(("Вставити в редактор", lambda: self._apply_code(code or "")))
            items.append(("Додати в чат як контекст", lambda: self._quote(code or "")))
            items.append(("", None))
        # Ця відповідь — не весь чат. ``card.text`` ставить ``_track_text``.
        own = str(getattr(card, "text", "") or "")
        items.append(("Копіювати цю відповідь", lambda: self._copy(own)))
        if index is None:
            # Весь код із відповіді одним блоком — коли блоків кілька.
            items.append(("Копіювати весь код відповіді",
                          lambda: self._copy(self._all_code(card))))
        items.append(("", None))
        items.append(("Копіювати всю розмову",
                      lambda: self._copy(self.transcript.get())))
        self._chat_menu(event, items)

    def _all_code(self, card: _MessageCard) -> str:
        """Увесь код із ЦІЄЇ відповіді, розділений порожнім рядком."""
        prefix = ""
        try:
            renderer = getattr(card, "renderer", None)
            key_prefix = str(card.key_prefix or "")  # type: ignore[attr-defined]
            prefix = key_prefix
            del renderer
        except (AttributeError, tk.TclError):
            prefix = ""
        if not prefix:
            return ""
        codes = [value for key, value in self._pending_code.items()
                 if key.startswith(f"{prefix}:")]
        return "\n\n".join(codes)

    def _code_index_at(self, event, card: _MessageCard) -> Optional[int]:
        """Номер блоку коду під курсором (за рядком заголовка блоку)."""
        widget = event.widget
        try:
            line = int(widget.index(f"@{event.x},{event.y}").split(".")[0])
        except (tk.TclError, ValueError):
            return None
        # ``tag_ranges`` повертає пари «початок-кінець», і Tk іноді віддає
        # індекси без крапки. Раніше ``int(index.split(".")[0])`` на такому
        # значенні кидав ``ValueError`` просто в обробнику кліку — блок
        # коду не копіювався, і жодної підказки користувач не бачив.
        headers: list[int] = []
        for index in widget.tag_ranges("md_code_header"):
            try:
                headers.append(int(str(index).split(".")[0]))
            except (TypeError, ValueError):
                continue
        current: Optional[int] = None
        for order, start in enumerate(headers):
            if start <= line:
                current = order
            else:
                break
        return current

    # ── режим глибокого аналізу ────────────────────────────────────────────
    def _deep_wanted(self, text: str) -> bool:
        """Чи вмикати для цього запиту режим глибокого планування."""
        if not self.deep_enabled:
            return False
        if self.permission_mode == permissions.READ_ONLY and self.plan_mode:
            # Режим «План» і так просить спершу план — не дублюємо картку.
            return False
        return deep_mode.wants_deep_plan(text)

    def begin_deep(self, goal: str) -> Optional[deep_view.DeepCard]:
        """Почати сеанс глибокого аналізу й показати картку в чаті.

        Картка створюється одразу після запиту користувача: далі агент
        дописує в неї свої думки, групи кроків і план — усе на очах.
        """
        self.end_deep()      # попередній сеанс (якщо лишився) — закрити
        self.current_goal = goal
        session = deep_mode.DeepSession(goal=deep_mode.goal_from(goal))
        _ts = __import__("datetime").datetime.now().strftime("%H:%M:%S")
        _q_preview = (getattr(self, "_last_user_text", "") or "...??").strip()[:60]
        _stage_box = tk.Frame(self._thoughts_body, bg=theme.BG_CARD)
        _stage_box.pack(fill="x", pady=(4, 1))
        _stage_log_lines = [f"[{_ts}] {_q_preview}"]
        self._current_stage_lines = _stage_log_lines
        _sep = tk.Label(
            _stage_box,
            text=f"\u2500\u2500 [{_ts}] {_q_preview} \u2500\u2500",
            bg=theme.BG_CARD, fg=theme.ACCENT, font=theme.font(8, "bold"), anchor="w",
        )
        _sep.pack(side="left", fill="x", expand=True)
        _cp_stage_btn = widgets.HoverLabel(
            _stage_box, text="\U0001f4cb \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438",
            command=lambda lines=_stage_log_lines: self._copy("\n".join(lines)),
            bg=theme.BG_CARD, fg=theme.FG_DIM, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=theme.font(8), padx=6, pady=0,
        )
        _cp_stage_btn.pack(side="right")
        widgets.Tip(_cp_stage_btn, "\u0421\u043a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438 \u0432\u0435\u0441\u044c \u0435\u0442\u0430\u043f \u0434\u0443\u043c\u043e\u043a \u0442\u0430 \u0434\u0456\u0439 \u0446\u044c\u043e\u0433\u043e \u0437\u0430\u043f\u0438\u0442\u0443")
        self.thoughts_dock.grid()
        log = work_log.WorkLog(
            self._thoughts_body, self.fonts, wrap_width=max(320, self._wrap_width() - 32),
            on_open_result=self._show_full,
        )
        log.pack(fill="x")
        self._log = log
        self._log_card = None
        log.begin("Аналіз запиту")
        return log

    def _work_log(self) -> Optional[work_log.WorkLog]:
        """BlackChpok IDE 3.0.0."""
        if getattr(self, "_post_answer_quiet", False) and self._log is None:
            return getattr(self, "_last_completed_log", None)
        if self._log is not None:
            try:
                if self._log.winfo_exists():
                    return self._log
            except tk.TclError:
                pass
        for child in self._thoughts_body.winfo_children():
            try:
                child.destroy()
            except tk.TclError:
                pass
        self.thoughts_dock.grid()
        log = work_log.WorkLog(
            self._thoughts_body, self.fonts, wrap_width=max(320, self._wrap_width() - 32),
            on_open_result=self._show_full,
        )
        log.pack(fill="x")
        self._log = log
        self._log_card = None
        _ts = __import__("datetime").datetime.now().strftime("%H:%M:%S")
        _q_preview = (getattr(self, "_last_user_text", "") or "\u0417\u0430\u043f\u0438\u0442").strip()[:60]
        self._append_thought_text(f"\n\u2500\u2500 [{_ts}] {_q_preview} \u2500\u2500", "stage")
        self.after(50, lambda: self._thoughts_canvas.yview_moveto(1.0))
        return log

    def end_deep(self, *, ok: bool = True) -> None:
        """BlackChpok IDE 3.0.0."""
        card = getattr(self, "deep_card", None)
        if card is not None:
            try:
                if card.winfo_exists() and hasattr(card, "finish"):
                    card.finish(ok=ok)
            except tk.TclError:
                pass
        self.deep_card = None

    def _finish_work_log(self, *, ok: bool = True) -> None:
        """Завершити журнал: таймер застигає, крапка стає спокійною."""
        log = self._log
        self._log = None
        if log is None:
            return
        try:
            if log.winfo_exists():
                log.finish(ok=ok)
        except tk.TclError:
            pass







    def _open_thought_url(self, url: str) -> None:
        try:
            top = self.winfo_toplevel()
            if hasattr(top, "open_url_in_browser"):
                top.open_url_in_browser(url)
        except Exception:
            pass

    def _active_store_chat(self):
        try:
            top = self.winfo_toplevel()
            st = getattr(top, "chat_store", None)
            if st is not None:
                cid = str(getattr(st, "active_id", "") or getattr(self, "chat_id", "") or "").strip()
                if cid:
                    ch = st.get(cid)
                    if ch is not None:
                        return st, ch
        except Exception:
            pass
        return None, None

    def load_thoughts_for_chat(self, chat_id: str) -> None:
        if str(chat_id or "").strip() != getattr(self, "chat_id", ""):
            self.clear_project_results()
        self.chat_id = str(chat_id or "").strip()
        self._thought_stages = []
        self._load_thought_stages()

    def wipe_all_thoughts(self) -> None:
        self._thought_stages = []
        self.chat_id = ""
        self._build_thought_stages_accordion()

    def reset_thoughts_for_chat(self, chat_id: str = "") -> None:
        self.chat_id = str(chat_id or "").strip()
        self._thought_stages = []
        st, ch = self._active_store_chat()
        if ch is not None:
            ch.thought_stages = []
            try:
                st.save()
            except Exception:
                pass
        self._build_thought_stages_accordion()

    def _save_thought_stages(self) -> None:
        try:
            st, ch = self._active_store_chat()
            if ch is not None:
                stages = getattr(self, "_thought_stages", [])
                ch.thought_stages = [{"title": s.get("title", ""), "lines": list(s.get("lines", [])), "expanded": False} for s in stages[-60:]]
                st.save()
        except Exception:
            pass

    def _load_thought_stages(self) -> None:
        try:
            _st, ch = self._active_store_chat()
            if ch is not None and isinstance(getattr(ch, "thought_stages", None), list):
                self._thought_stages = [dict(s) for s in ch.thought_stages if isinstance(s, dict)]
            else:
                self._thought_stages = []
            self._build_thought_stages_accordion()
        except Exception:
            pass

    def _insert_thought_line_rich(self, tw, clean_ln: str) -> None:
        import re as _re
        clean_ln = _re.sub(r"\[([^\]\n]+)\]\s*\((https?://[^)\s]+)\)", r"\1 (\2)", clean_ln)
        parts = _re.split(r"(https?://[^\s\)\]>\"']+)", clean_ln)
        for p in parts:
            if not p:
                continue
            if p.startswith(("http://", "https://")):
                u_tag = f"url_{abs(hash(p))}_{tw.index('end')}"
                tw.insert("end", p, ("thought_url", u_tag))
                tw.tag_bind(u_tag, "<Button-1>", lambda _e, u=p: self._open_thought_url(u))
                tw.tag_bind(u_tag, "<Enter>", lambda _e: tw.configure(cursor="hand2"))
                tw.tag_bind(u_tag, "<Leave>", lambda _e: tw.configure(cursor="arrow"))
            else:
                tw.insert("end", p, "step")
        tw.insert("end", "\n")

    def _build_thought_stages_accordion(self) -> None:
        if not hasattr(self, "_thoughts_text"):
            return
        try:
            tw = self._thoughts_text
            if not tw.winfo_exists():
                return
            stages = getattr(self, "_thought_stages", [])
            if (self._timeline_mode != "collapsed" or stages
                    or getattr(self, "_activity", None) and self._activity.rows):
                self.thoughts_dock.grid()
            else:
                self.thoughts_dock.grid_remove()
            position, end = tw.yview()
            tw.configure(state="normal")
            tw.delete("1.0", "end")
            w_copy = i18n.tr("copy")
            w_query = i18n.tr("Запит")
            for idx, stg in enumerate(stages):
                expanded = bool(stg.get("expanded", False))
                arrow = "\u25be" if expanded else "\u25b8"
                title = str(stg.get("title") or w_query).replace("\u2500", "").strip()
                lines = stg.get("lines", [])
                tag_hdr, tag_cp = f"hdr_{idx}", f"cp_{idx}"
                tw.insert("end", f"{arrow} {title}   ", ("stage", tag_hdr))
                tw.insert("end", "\U0001f4cb Копіювати\n", ("copy_btn", tag_cp))
                tw.tag_bind(tag_hdr, "<Button-1>", lambda _e, i=idx: self._toggle_thought_stage(i))
                tw.tag_bind(tag_cp, "<Button-1>", lambda _e, i=idx: self._copy_thought_stage(i))
                if expanded:
                    for si, ln in enumerate(lines, 1):
                        cln = str(ln or "").lstrip(" ").strip()
                        tw.insert("end", f"    {si:02d}. ", "step_num")
                        self._insert_thought_line_rich(tw, cln)
                    tw.insert("end", "\n")
            tw.configure(state="disabled")
            if end >= 0.999 and stages and stages[-1].get("expanded", False):
                tw.see("end")
            else:
                tw.yview_moveto(position)
        except Exception:
            pass

    def _toggle_thought_stage(self, idx: int) -> None:
        stages = getattr(self, "_thought_stages", [])
        if 0 <= idx < len(stages):
            stages[idx]["expanded"] = not bool(stages[idx].get("expanded", False))
            self._build_thought_stages_accordion()

    def _copy_thought_stage(self, idx: int) -> None:
        stages = getattr(self, "_thought_stages", [])
        if 0 <= idx < len(stages):
            stg = stages[idx]
            self._copy((stg.get("title", "") + "\n" + "\n".join(stg.get("lines", []))).strip())

    def _thought_menu(self, event) -> str:
        def copy_log():
            self._copy("\n\n".join(
                "\n".join([stage.get("title", ""), *stage.get("lines", [])])
                for stage in self._thought_stages
            ))

        self._chat_menu(event, [
            ("Копіювати виділене", lambda: widgets.clipboard_copy(self._thoughts_text)),
            ("Копіювати журнал", copy_log if getattr(self, "_thought_stages", []) else None),
            ("Виділити все", lambda: self._select_widget(self._thoughts_text)),
        ])
        return "break"

    def _append_thought_text(self, line: str, tag: str = "thought") -> None:
        if not hasattr(self, "_thoughts_text"):
            return
        try:
            tw = self._thoughts_text
            if not tw.winfo_exists():
                return
            self.thoughts_dock.grid()
            if not hasattr(self, "_thought_stages"):
                self._thought_stages = []
            if tag == "stage":
                clean_title = str(line or "").replace("\u2500", "").strip()
                if self._thought_stages:
                    last_t = self._thought_stages[-1].get("title", "")
                    if getattr(self, "_post_answer_quiet", False) or (clean_title.split("]", 1)[-1].strip() == last_t.split("]", 1)[-1].strip()):
                        return
                for prev in self._thought_stages:
                    prev["expanded"] = False
                self._thought_stages.append({"title": clean_title, "lines": [], "expanded": True})
                self._build_thought_stages_accordion()
                return
            if not self._thought_stages:
                _ts0 = __import__("datetime").datetime.now().strftime("%H:%M:%S")
                _q0 = (getattr(self, "_last_user_text", "") or "\u0417\u0430\u043f\u0438\u0442").strip()[:60]
                self._thought_stages.append({"title": f"[{_ts0}] {_q0}", "lines": [], "expanded": True})
                self._build_thought_stages_accordion()
            cur_stg = self._thought_stages[-1]
            cur_stg["lines"].append(line)
            if cur_stg.get("expanded", True):
                follow = tw.yview()[1] >= 0.999
                snum = len(cur_stg["lines"])
                cln = str(line or "").lstrip(" ").strip()
                tw.configure(state="normal")
                tw.insert("end", f"    {snum:02d}. ", "step_num")
                self._insert_thought_line_rich(tw, cln)
                tw.configure(state="disabled")
                if follow:
                    tw.see("end")
        except Exception:
            pass

    def _pin_thought_line(self, text: str, *, color: str = "") -> None:
        clean = " ".join(str(text or "").split()).strip()
        if clean:
            self._append_thought_text("   " + clean, "step" if color == theme.ACCENT else "thought")

    def _add_reasoning(self, text: str) -> None:
        self._pin_thought_line(text, color=theme.ACCENT)
        if hasattr(self, "_current_stage_lines") and text:
            self._current_stage_lines.append(str(text).strip())
        """Роздуми моделі — у журнал, а не окремою карткою."""
        log = self._work_log()
        if log is None:
            return
        try:
            log.add_reasoning(text)
        except tk.TclError:
            return
        self.transcript.add(f"\n✦ {text}\n")
        self._scroll_to_end()

    def _add_git_offer(self, event: AgentEvent) -> None:
        return
        """Показати питання «оновити файли на GitHub?» із кнопками.

        Чому кнопки, а не лише текст: ``push`` незворотний, і «так» мусить
        бути усвідомленою дією. Водночас написати «так» у поле вводу теж
        працює — агент розпізнає відповідь (див. ``_answers_git_offer``),
        бо людина не зобов'язана цілитись мишкою.
        """
        remote = str(event.data.get("remote") or "")
        branch = str(event.data.get("branch") or "")
        changed = list(event.data.get("changed") or [])
        message = str(event.data.get("message") or "")
        head = event.text or "Оновити файли на GitHub?"
        lines = [f"\n**{head}**\n"]
        if remote:
            lines.append(f"- репозиторій: `{remote}`")
        if branch:
            lines.append(f"- гілка: `{branch}`")
        if changed:
            shown = ", ".join(f"`{name}`" for name in changed[:6])
            more = f" та ще {len(changed) - 6}" if len(changed) > 6 else ""
            lines.append(f"- файли: {shown}{more}")
        if message:
            lines.append(f"- коміт: _{message}_")
        lines.append("")
        self.transcript.add("\n".join(lines) + "\n")
        self._scroll_to_end()
        if self.on_git_offer is None:
            # Без обробника лишається текст: людина відповість словами.
            return
        try:
            self.on_git_offer(
                {"remote": remote, "branch": branch,
                 "message": message, "changed": changed})
        except tk.TclError:
            return

    def _add_status(self, text: str) -> None:
        self._set_input_live_status(text)
        if text and "...... ........." not in str(text):
            self._pin_thought_line(text, color=theme.FG_FAINT)
        """Службовий статус агента — у журнал, без окремих ноток.

        «Запит до <модель>…» не показуємо: це дублює заголовок журналу,
        який і так пульсує «міркую…». Решта статусів (офлайн-режим,
        скасування) лишаються корисними.

        ── ПОВТОРИ ПОСПІЛЬ ПРИБРАНО (21.11.2026) ─────────────────────────
        Агент вибирає набір інструментів на КОЖНОМУ кроці, і кожен крок
        повідомляв одне й те саме: «Інструменти цього кроку: 14 із 83
        (профіль «розмова»)». У журналі це давало два однакові рядки поспіль
        (користувач бачив «навіщо це дублювання»), а разом із копією в зоні
        думок — ще й третій. Тепер той самий статус, що вже стоїть останнім,
        не додається вдруге.
        """
        clean = (text or "").strip()
        if not clean:
            return
        if clean.startswith("Запит до ") and clean.endswith("…"):
            self.transcript.add(f"· {clean}\n")
            return
        if clean == getattr(self, "_last_status", ""):
            return
        self._last_status = clean
        log = self._work_log()
        if log is None:
            self._note(clean)
            return
        try:
            log.add_row(work_log.KIND_STATUS, "·", clean, colour=theme.FG_FAINT)
        except tk.TclError:
            return
        self.transcript.add(f"· {clean}\n")

    def deep_active(self) -> bool:
        """BlackChpok IDE 3.0.0."""
        card = getattr(self, "deep_card", None)
        if card is None:
            return False
        try:
            return bool(card.winfo_exists())
        except tk.TclError:
            return False

    def _deep_tool(self, event: AgentEvent) -> None:
        """BlackChpok IDE 3.0.0."""
        card = getattr(self, "deep_card", None)
        if card is not None:
            try:
                if card.winfo_exists() and hasattr(card, "add_tool"):
                    card.add_tool(str(event.data.get("name") or "tool"), "")
            except Exception:
                pass

    def _show_inline_activity(self, card, view) -> None:
        ribbon = getattr(card, "_inline_activity_ribbon", None)
        if ribbon is None:
            host = tk.Frame(card.content, bg=theme.BG_CARD)
            host.pack(fill="x", pady=(0, 6))
            host.columnconfigure(0, weight=1)
            ribbon = ActivityRibbon(host)
            ribbon.grid(row=0, column=0, sticky="ew")
            card._inline_activity_ribbon = ribbon
        ribbon.show_view(view)

    def _flush_activity_visual(self, *, force=False) -> None:
        if not hasattr(self, "_activity"):
            return
        lang=i18n.get_lang()
        language_changed=lang!=self._activity_visual_lang
        if not getattr(self, "_activity_visual_dirty", False) and not language_changed:
            return
        now=time.monotonic()
        if not force and now-self._activity_visual_last<0.125:
            return
        self._activity_visual_last=now
        self._activity_visual_lang=lang
        activity_dirty = self._activity_visual_dirty
        self._activity_visual_dirty=False
        try:
            view = project_activity(self._activity.rows)
            if view.retained and activity_dirty:
                card = self._inline_activity_card
                if card is None or not card.winfo_exists():
                    card = self._new_card(ROLE_AGENT, accent=theme.CHAT_OK, bg=theme.BG_CARD)
                    self._inline_activity_card = card
                self._show_inline_activity(card, view)
            if language_changed:
                self._timeline_tabs["files"].configure(text=i18n.tr("result.files_tab"))
            if self._timeline_mode in ("commands", "results"):
                self._render_activity()
            elif language_changed and self._timeline_mode=="result_detail":
                self._activity_back.configure(text=i18n.tr("activity.back"))
                self._activity_copy.configure(text=i18n.tr("activity.copy_result"))
                self._paint_inline_result()
        except (ValueError,tk.TclError):
            # A presentation error cannot break the agent event loop.
            LOG.debug("Activity visual projection unavailable",exc_info=True)

    def _record_activity(self, event: AgentEvent) -> None:
        self._activity.record(event)
        self._activity_visual_dirty=True
        self.thoughts_dock.grid()

    def clear_project_results(self) -> None:
        """Invalidate pending result actions when the turn or chat changes."""
        self._project_result_scope = {}
        self._project_result_rows = ()
        self._project_result_status = ""
        self._project_result_revision = getattr(self, "_project_result_revision", 0) + 1
        view = getattr(self, "project_results_view", None)
        if view is not None:
            view.clear()

    def show_project_results(self, artifacts, *, scope: dict,
                             task_status: str = "", activate: bool = False) -> None:
        """Display only host-validated metadata; no filesystem work on Tk."""
        rows = project_results.parse_artifacts(tuple(artifacts))
        self._project_result_scope = dict(scope)
        self._project_result_rows = rows
        self._project_result_status = str(task_status or "")
        self._project_result_revision += 1
        self.project_results_view.set_busy(False)
        self.project_results_view.set_results(rows, task_status=task_status,
                                              truncated=scope.get("truncated") is True)
        if activate:
            self._show_timeline("files")

    def show_project_draft(self, path: str, content: str) -> None:
        """Keep streamed proposals inside the existing, read-only inspector."""
        self.project_results_view.show_draft(path, content)
        self._show_timeline("files")

    def _open_activity_file(self, path: str) -> None:
        try:
            root = Path(self.registry.root).resolve()
            target = (root / path).resolve()
            if not target.is_relative_to(root) or not target.is_file():
                raise ValueError(i18n.tr("activity.unavailable_file"))
            if self.on_open_file:
                self.on_open_file(str(target), 0)
            else:
                self.winfo_toplevel().open_path(target)
        except (OSError, ValueError, RuntimeError, AttributeError) as exc:
            if self.on_status:
                self.on_status(str(exc))

    def _render_activity(self) -> None:
        view = self._activity_text
        mode = self._timeline_mode
        rows = self._activity.view(mode)
        position = view.yview()[0]
        view.configure(state="normal")
        view.delete("1.0", "end")
        for tag in view.tag_names():
            if tag.startswith("activity_"):
                view.tag_delete(tag)
        if not rows and mode in ("files","commands","results"):
            view.insert("end", i18n.tr("activity.no."+mode))
        if mode == "results":
            groups=("files","captures","checks","commands","other")
            order={group:i for i,group in enumerate(groups)}
            rows=sorted(rows,key=lambda row:order[result_group(row)])
        previous=None
        for index, row in enumerate(rows):
            tag = f"activity_{index}"
            if mode == "results":
                group=result_group(row)
                if group!=previous:
                    view.insert("end",i18n.tr("activity.group."+group)+"\n","title")
                    previous=group
            status = i18n.tr("activity.state."+("pending" if row["ok"] is None else
                "success" if row["ok"] is True else "failed"))
            if mode == "files":
                path = row["path"]
                view.insert("end", path + "\n", ("action", tag))
                view.tag_bind(tag, "<ButtonRelease-1>",
                              lambda _e, p=path: self._open_activity_file(p))
            else:
                title = row["command"] or row["name"] if mode == "commands" else row["name"]
                view.insert("end", title + "\n", "title")
                view.insert("end", status + "\n", "error" if row["ok"] is False else ())
                if row["result"]:
                    view.insert("end", i18n.tr("activity.open_result")+"\n", ("action", tag))
                    view.tag_bind(tag, "<ButtonRelease-1>",
                                  lambda _e, value=row["result"]: self._show_full(value))
            view.insert("end", "\n")
        view.configure(state="disabled")
        view.yview_moveto(position)

    def _add_tool_call(self, event: AgentEvent) -> None:
        self._record_activity(event)
        # У режимі глибокого аналізу кроки йдуть у згортані групи картки —
        # окремий журнал там зайвий, інакше те саме видно двічі.
        self._deep_tool(event)
        log = None if self.deep_active() else self._work_log()
        call_id = str(event.data.get("call_id") or "")
        if log is None:
            self.transcript.add(f"\n⚙ {event.text}\n")
            return
        try:
            log.add_tool(str(event.data.get("name") or event.text),
                         str(event.data.get("arguments") or ""), call_id=call_id)
        except tk.TclError:
            return
        self.transcript.add(f"\n⚙ {event.text}\n")
        self._scroll_to_end()

    def _deep_tool_done(self, event: AgentEvent) -> None:
        """BlackChpok IDE 3.0.0."""
        card = getattr(self, "deep_card", None)
        if card is not None:
            try:
                if card.winfo_exists() and hasattr(card, "finish_tool"):
                    card.finish_tool(str(event.data.get("name") or "tool"),
                                     response_engine.tool_display_preview(event.text))
            except Exception:
                pass

    def _add_tool_result(self, event: AgentEvent) -> None:
        self._record_activity(event)
        ok = event.data.get("ok") is True
        call_id = str(event.data.get("call_id") or "")
        name = str(event.data.get("name") or "")
        self._deep_tool_done(event)
        log = self._log
        if log is not None:
            try:
                log.finish_tool(call_id, ok=ok)
            except tk.TclError:
                pass
        body = (event.text or "").strip()
        if not body:
            return
        # ── скріншот: вбудовуємо картинку прямо в стрічку ─────────────────
        # Працює і для знімка вікна (``app_screenshot``), і для знімка
        # СТОРІНКИ через CDP (``web_screenshot``) — обидва повертають шлях
        # до PNG, тож шукаємо будь-який шлях із розширенням .png.
        if name in ("app_screenshot", "web_screenshot", "project_screenshot") and ok:
            match = re.search(r"([A-Za-z]:\\[^\"\n]+?\.png)", body)
            if match:
                captions = {
                    "web_screenshot": "Сторінка проєкту",
                    "project_screenshot": "Вікно проєкту",
                    "app_screenshot": "Вікно застосунку",
                }
                self._show_screenshot(match.group(1), captions.get(name, "Знімок"))
        # Exact file comparisons are requested from the embedded result tab;
        # hashing and diff construction run in its worker, outside Tk.
        quiet = name in QUIET_RESULT_TOOLS and not self._show_file_content
        if quiet:
            # ── Вміст прочитаного файлу в чат НЕ виводимо ─────────────────
            # Прохання було «прочитай і зроби», а не «покажи код». Раніше
            # кожен ``read_file`` клав у стрічку та в журнал кількасот
            # рядків із номерами рядків: відповідь агента губилась під
            # простирадлом коду, а експорт чату роздувався в рази.
            # Лишаємо один короткий рядок «прочитано <файл>»; повний
            # результат, як і раніше, відкривається кліком (``clickable``).
            label = ""
            first = body.splitlines()[0] if body.splitlines() else ""
            if first.startswith("# "):
                label = first[2:].split("(")[0].strip()
            short = " ".join(body.split())[:80]
            if log is not None:
                try:
                    log.add_row(work_log.KIND_NOTE, "▤",
                                f"прочитано: {short}",
                                colour=theme.FG_FAINT, clickable=body)
                except tk.TclError:
                    pass
            self.transcript.add(f"▤ прочитано {label or name}\n")
            self._scroll_to_end()
            return
        # Повний результат не захаращує стрічку: він за рядком у журналі
        # й відкривається кліком у вікні «Результат інструмента».
        preview = response_engine.tool_display_preview(body, limit=90)
        if log is not None:
            try:
                log.add_row(
                    work_log.KIND_NOTE, "✓" if ok else "✗", preview,
                    colour=theme.FG_FAINT if ok else theme.ERROR,
                    clickable=body,
                )
            except tk.TclError:
                pass
        self.transcript.add(("✓ " if ok else "✗ ") + name + ": " + preview + "\n")
        self._scroll_to_end()

    def _maybe_show_diff(self, data: dict) -> None:
        """Show only a bounded diff tied to observed local file revisions."""
        root = getattr(self, "_workspace_root", None)
        relative = data.get("changed_path")
        evidence = data.get("diff_evidence")
        if root is None or not isinstance(relative, str) or not isinstance(evidence, dict):
            return
        before = evidence.get("before_state")
        if before not in ("present", "missing"):
            return
        diff = file_evidence.verified_diff(
            Path(root), relative, evidence.get("before_sha256", ""),
            evidence.get("after_sha256", ""), created=before == "missing")
        if diff is not None:
            self._show_diff(relative, *diff)

    def _copy_inline_result(self) -> None:
        if self._inline_result is not None:
            self._copy(self._inline_result)

    def _show_full(self, text: str) -> None:
        """Inspect the received tool result inside the existing chat dock."""
        if not isinstance(text, str):
            return
        self._inline_result = text
        self._show_timeline("result_detail")
        self._paint_inline_result()

    def _paint_inline_result(self) -> None:
        if self._inline_result is None:
            return
        text=self._inline_result
        box=self._activity_text
        box.configure(state="normal")
        box.delete("1.0","end")
        for tag in box.tag_names():
            if tag.startswith("activity_"):
                box.tag_delete(tag)
        box.insert("end",i18n.tr("activity.result_detail")+"\n\n","title")
        limit=128_000
        box.insert("end",text[:limit])
        if len(text)>limit:
            box.insert("end","\n\n"+i18n.tr("activity.result_truncated",count=limit))
        box.configure(state="disabled")
        box.yview_moveto(0)

    def _note(self, text: str, *, kind: str = "info") -> None:
        colour = {"error": theme.ERROR, "info": theme.FG_FAINT}.get(kind, theme.FG_FAINT)
        row = tk.Label(self.feed, text=("✗ " if kind == "error" else "· ") + text,
                       bg=theme.BG, fg=colour, font=theme.font(8), anchor="w",
                       justify="left", wraplength=self._wrap_width() - 10)
        row.pack(fill="x", padx=(8, 4), pady=(0, 3))
        self._cards.append(row)
        self.transcript.add(f"· {text}\n")

    # ── сумісність зі старим API ───────────────────────────────────────────
    def _write(self, text: str, tag: str = "") -> None:
        """Старий метод: пише текст як нотатку або повідомлення.

        Виклики йшли парами ``_write("ВИ", "user_role")`` +
        ``_write("текст", "user_text")``. Щоб не плодити порожні картки,
        роль запам'ятовуємо й дочіплюємо до наступного рядка тексту.
        """
        clean = (text or "").strip()
        if tag in {"user_role", "assistant_role"}:
            self._pending_role = ("ВИ" if tag == "user_role" else "АГЕНТ", tag)
            return
        if tag == "user_text":
            card = self._new_card(ROLE_USER, accent=theme.CHAT_USER, bg=theme.BG_CARD)
            self._body_text(card, clean, tag_colour=theme.FG_BRIGHT)
            card.add_action("\u21ba", lambda t=clean: self.rerun(t), "\u041f\u043e\u0432\u0442\u043e\u0440\u0438\u0442\u0438 \u0437\u0430\u043f\u0438\u0442")
            card.add_action("\u270e", lambda t=clean: self.set_text(t), "\u0420\u0435\u0434\u0430\u0433\u0443\u0432\u0430\u0442\u0438 \u0437\u0430\u043f\u0438\u0442")
            card.add_action("\U0001f4cb", lambda t=clean: self._copy(t), "\u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438 \u0437\u0430\u043f\u0438\u0442")
            self._pending_role = None
            self.transcript.add(f"\n{ROLE_USER}\n{clean}\n")
            return
        if not clean:
            return
        self._note(clean)
        self.transcript.add(text)

    def _write_markdown(self, text: str) -> None:
        self._add_assistant(text)

    # ── дії з текстом ──────────────────────────────────────────────────────
    def _copy(self, text: str) -> None:
        if not text:
            return
        try:
            self.clipboard_clear()
            self.clipboard_append(text)
            self._note("Скопійовано в буфер обміну.")
        except tk.TclError:
            pass

    def _apply_code(self, code: str) -> None:
        if code and self.on_apply_code:
            self.on_apply_code(code, "chat")

    def _insert_last_code(self, card: _MessageCard) -> None:
        keys = sorted(self._pending_code, key=lambda k: (len(k), k))
        if not keys:
            self._note("У цій відповіді немає блоків коду.")
            return
        self._apply_code(self._pending_code[keys[-1]])

    def _quote(self, code: str) -> None:
        self._clear_placeholder()
        current = self.input_box.get("1.0", "end-1c")
        prefix = (current + "\n\n") if current.strip() else ""
        self.input_box.delete("1.0", "end")
        self.input_box.insert("1.0", f"{prefix}```\n{code}\n```\n")
        self.input_box.focus_set()

    #: Розширення, які вважаємо зображеннями для передачі в модель.
    IMAGE_SUFFIXES = (".png", ".jpg", ".jpeg", ".webp", ".bmp", ".gif")

    def _attach_file(self) -> None:
        """Прикріпити файл до запиту.

        Зображення й текст обробляються ПО-РІЗНОМУ, і це принципово:

        * зображення стає в чергу ``pending_images`` агента — модель отримає
          його як ``image_url`` і справді побачить;
        * текст вставляється в поле як блок коду.

        Раніше тут БУЛО лише читання тексту:

        ``Path(path).read_text(encoding="utf-8", errors="replace")``

        Якщо користувач вибирав PNG, у поле введення потрапляв «текст»
        із бінарного сміття, а модель не бачила нічого. Тобто прикріпити
        скриншот через інтерфейс було неможливо взагалі.
        """
        path = filedialog.askopenfilename(
            parent=self,
            title="Додати файл або зображення до запиту",
            filetypes=[
                ("Зображення", "*.png *.jpg *.jpeg *.webp *.bmp"),
                ("Текст і код", "*.py *.js *.ts *.html *.css *.json *.md *.txt"),
                ("Усі файли", "*.*"),
            ],
        )
        if not path:
            return
        self._insert_file(Path(path))

    def _attach_image_dialog(self) -> None:
        """Окрема кнопка «🖼»: діалог відкривається одразу на зображеннях."""
        path = filedialog.askopenfilename(
            parent=self,
            title="Додати зображення — агент із зором його побачить",
            filetypes=[("Зображення", "*.png *.jpg *.jpeg *.webp *.bmp")],
        )
        if not path:
            return
        self._attach_image(Path(path))

    def _refresh_attachments(self) -> None:
        """Перемалювати смугу прикріплених зображень — МАЛИМИ ІКОНКАМИ.

        Навіщо іконки. Раніше чип показував лише «🖼 shot.png»: не було
        видно, ЩО саме прикріплено, і прикріпити не той скріншот було
        легко — помічалось це лише за відповіддю моделі. Тепер кожен
        прикріплений файл має прев'ю (див. :mod:`thumbs`): PNG і GIF
        малює сам Tk, JPEG/WebP/BMP — через Pillow, якщо він є.

        Клік по іконці відкриває зображення на весь екран: так само, як
        картки знімків у стрічці чату (``_open_screenshot``).
        """
        row = getattr(self, "attachments_row", None)
        if row is None:
            return
        for chip in self._attachment_chips:
            try:
                chip.destroy()
            except tk.TclError:
                pass
        self._attachment_chips.clear()

        images = self._pending_image_paths()
        if not images:
            try:
                row.grid_remove()
            except tk.TclError:
                pass
            return
        try:
            row.grid()
        except tk.TclError:
            return

        cache = getattr(self, "_thumb_cache", None)
        if cache is None:
            #: Кеш прев'ю належить панелі: ``PhotoImage`` прив'язаний до
            #: інтерпретатора Tk, і після ``destroy()`` спільний кеш
            #: віддавав би «мертві» картинки.
            cache = {}
            self._thumb_cache = cache

        for raw in images:
            name = Path(raw).name
            shown = name if len(name) <= 24 else name[:21] + "…"
            chip = tk.Frame(row, bg=theme.BG_CARD, bd=0, highlightthickness=1,
                            highlightbackground=theme.BORDER)
            chip.pack(side="left", padx=(0, theme.SPACE_SM), pady=(0, theme.SPACE_XS))
            photo = None
            try:
                photo = thumbs.load(chip, raw, cache=cache)
            except Exception:  # noqa: BLE001 - прев'ю не має ламати смугу
                LOG.debug("Прев'ю не завантажено: %s", raw, exc_info=True)
            if photo is not None:
                icon = tk.Label(chip, image=photo, bg=theme.BG_EDITOR, bd=0,
                                cursor="hand2")
                icon.image = photo  # type: ignore[attr-defined] - тримаємо посилання
                icon.pack(side="left", padx=(2, 2), pady=2)
                icon.bind("<Button-1>",
                          lambda _e, p=raw: self._open_screenshot(p))
            else:
                # Формат, який нічим не декодувати (немає Pillow) — чесно
                # показуємо значок, а не порожній квадрат.
                tk.Label(chip, text="🖼", bg=theme.BG_CARD, fg=theme.ACCENT,
                         font=theme.font(9)).pack(side="left", padx=(6, 2), pady=2)
            tk.Label(chip, text=shown, bg=theme.BG_CARD, fg=theme.FG,
                     font=theme.font(8)).pack(side="left", pady=2)
            remove = tk.Label(chip, text="×", bg=theme.BG_CARD, fg=theme.FG_FAINT,
                              font=theme.font(9), padx=5, cursor="hand2")
            remove.pack(side="left", pady=2)
            remove.bind("<Button-1>",
                        lambda _e, p=raw: self._remove_attachment(p))
            tip = f"{raw} — натисни ×, щоб прибрати"
            if photo is not None:
                tip = f"{raw}\nКлік по іконці — відкрити на весь екран"
            widgets.Tip(chip, tip)
            self._attachment_chips.append(chip)

    def _show_card_thumbs(self, card: tk.Widget, paths: list[str]) -> None:
        """Показати іконки зображень усередині картки повідомлення.

        Потрібно, щоб у СТРІЧЦІ лишалось видно, які картинки отримала
        модель разом із запитом. Смуга композера цього не дає: черга
        ``pending_images`` очищається на першому кроці агента
        (``AgentSession.build``), і смуга одразу порожніє.
        """
        if not paths:
            return
        cache = getattr(self, "_thumb_cache", None)
        if cache is None:
            cache = {}
            self._thumb_cache = cache
        row = tk.Frame(card.content, bg=getattr(card, "_bg", theme.BG_CARD))
        row.pack(anchor="w", pady=(4, 0))
        for raw in paths:
            photo = None
            try:
                photo = thumbs.load(row, raw, cache=cache)
            except Exception:  # noqa: BLE001 - прев'ю не має ламати стрічку
                LOG.debug("Прев'ю не завантажено: %s", raw, exc_info=True)
            if photo is not None:
                icon = tk.Label(row, image=photo, bg=theme.BG_EDITOR, bd=1,
                                relief="solid", cursor="hand2")
                icon.image = photo  # type: ignore[attr-defined]
                icon.pack(side="left", padx=(0, 4))
                icon.bind("<Button-1>", lambda _e, p=raw: self._open_screenshot(p))
                widgets.Tip(icon, f"{raw} — натисни, щоб відкрити на весь екран")
            else:
                # Формат без декодувальника: підпис, а не порожній квадрат.
                tk.Label(row, text=f"🖼 {Path(raw).name}", bg=theme.BG_CARD,
                         fg=theme.FG_DIM, font=theme.font(8)).pack(side="left",
                                                                  padx=(0, 4))

    def _pending_image_paths(self) -> list[str]:
        """Шляхи зображень, які агент отримає з наступним запитом."""
        runner = getattr(self, "runner", None)
        session = getattr(runner, "session", None)
        queue = getattr(session, "pending_images", None)
        try:
            return [str(item) for item in (queue or [])]
        except TypeError:
            return []

    def _remove_attachment(self, raw: str) -> None:
        """Прибрати зображення з черги (користувач передумав)."""
        runner = getattr(self, "runner", None)
        session = getattr(runner, "session", None)
        queue = getattr(session, "pending_images", None)
        try:
            if queue is not None and raw in queue:
                queue.remove(raw)
                if self.on_status:
                    self.on_status(f"Зображення прибрано: {Path(raw).name}")
        except (ValueError, AttributeError):
            pass
        self._refresh_attachments()

    def _insert_file(self, path: Path) -> None:
        """Додати файл за шляхом: зображення — у чергу, текст — у поле.

        Виділено з :meth:`_attach_file`, щоб цю саму дію можна було
        викликати без модального діалогу: перетягуванням файлу у вікно
        або з коду (тести, майбутній drag&drop).
        """
        path = Path(path)
        suffix = path.suffix.lower()
        if suffix in self.IMAGE_SUFFIXES:
            self._attach_image(path)
            return
        try:
            content = path.read_text(encoding="utf-8", errors="replace")
        except OSError as exc:
            self._note(f"Не вдалось прочитати файл: {exc}", kind="error")
            return
        snippet = content[:6000]
        self._clear_placeholder()
        self.input_box.insert("end", f"\n\n```{path.name}\n{snippet}\n```\n")
        self.input_box.focus_set()
        if self.on_status:
            self.on_status(f"Додано файл: {path.name}")

    def _attach_image(self, path: Path) -> None:
        """Поставити зображення в чергу моделі як СПРАВЖНІЙ image input."""
        runner = self.runner
        if runner is None:
            self._note("Агент ще не готовий — зображення не додано.", kind="error")
            return
        if runner.busy:
            self._note("Вкладення можна додати після завершення поточного ходу.",kind="error")
            return
        if not getattr(runner, "vision_enabled", True):
            # Модель без зору: запит із картинкою сервер відхилив би, тому
            # чесно кажемо про це замість тихого ігнорування.
            #
            # Підказка різна для локальної й хмарної моделі: «немає mmproj»
            # для хмари звучало безглуздо — там проєктор не потрібен узагалі.
            detail = str(getattr(self, "_vision_detail", "") or "")
            if "mmproj" in detail or not detail:
                hint = ("Поточна модель не має зору (немає mmproj). "
                        "Увімкни мультимодальну модель у «Хабі моделей».")
            else:
                hint = (f"Поточна модель не читає зображення: {detail}. "
                        "Вибери мультимодальну модель (напр. GPT-4o, Claude, "
                        "Gemini) у списку моделей.")
            self._note(hint, kind="error")
            return
        try:
            queue = runner.session.pending_images
        except AttributeError:
            self._note("Не вдалось додати зображення до контексту.", kind="error")
            return
        text = str(path)
        if text not in queue:
            from .provider_adapters import MAX_INLINE_IMAGES
            if len(queue)>=MAX_INLINE_IMAGES:
                self._note("Досягнуто ліміт вкладень / Attachment limit reached",kind="error")
                return
            queue.append(text)
        self._refresh_attachments()
        self._note(f"Зображення додано до запиту: {path.name}")
        if self.on_status:
            self.on_status(f"Зображення: {path.name} — модель побачить його в наступному запиті")

    def retheme(self) -> None:
        """Перемалювати вже намальовані картки під активну тему.

        Картки повідомлень тримають кольори в тегах ``tk.Text`` (markdown) і
        у власних атрибутах (фон картки). Загальний обхід ``retheme`` їх не
        покриває, тому текст перемальовуємо зі свіжою палітрою, а висоту
        перераховуємо — у темній темі метрики ті самі, але ширина рядка
        може відрізнятись через інший шрифт.
        """
        self.refresh_quick_flags()
        if not self._cards:
            return
        self._last_wrap = 0
        for card in list(self._cards):
            try:
                body_bg = theme.BG_ELEVATED if card.is_user else theme.BG_CARD
            except tk.TclError:
                continue
            text = getattr(card, "text_widget", None)
            if text is None:
                continue
            try:
                content = text.get("1.0", "end-1c")
            except tk.TclError:
                continue
            renderer = getattr(card, "renderer", None)
            card._bg = body_bg
            if card.surface is not None:
                card.configure(bg=card.master.cget("bg"))
                card.surface.set_surface(body_bg, theme.BORDER)
            else:
                card.configure(bg=body_bg)
            try:
                if renderer is not None:
                    renderer.palette = self._palette(body_bg)
                    renderer.configure_tags()
                    renderer.render(content, clear=True)
                    text.configure(background=body_bg)
                else:
                    text.configure(background=body_bg, foreground=theme.FG)
            except tk.TclError:
                continue
            self._apply_fit(text, getattr(card, "max_lines", self._body_lines))
        # Після перемальовування тексти можуть мати іншу кількість рядків —
        # полотно має стиснутись/розтягнутись за новим вмістом.
        try:
            self.scroll.sync_scrollregion()
        except tk.TclError:
            pass

    def apply_font(self) -> None:
        """Оновити шрифти після зміни масштабу."""
        mono = str(self.fonts.mono_small)
        for card in list(self._cards):
            try:
                for widget in self._walk(card):
                    if isinstance(widget, tk.Text):
                        current = str(widget.cget("font"))
                        widget.configure(font=mono if current == mono or "Consolas" in current
                                         else str(self.fonts.chat))
                    elif isinstance(widget, tk.Label):
                        widget.configure(font=self.fonts.ui_small)
                wrap_label = getattr(card, "wrap_label", None)
                if wrap_label is not None:
                    wrap_label.configure(wraplength=self._wrap_width())
                deep = getattr(card, "deep", None)
                if deep is not None:
                    deep.apply_wrap(self._wrap_width() - 24)
            except tk.TclError:
                continue

    def _walk(self, widget) -> list[tk.Misc]:
        found: list[tk.Misc] = []
        stack = list(widget.winfo_children())
        while stack:
            item = stack.pop()
            found.append(item)
            stack.extend(item.winfo_children())
        return found


def _looks_like_mode(argument: str) -> bool:
    """Чи схожий аргумент на назву режиму дозволів."""
    clean = (argument or "").strip().lower().replace("-", "_").replace(" ", "_")
    known = {
        "read", "readonly", "read_only", "лише_читання", "читання",
        "workspace", "work", "project", "запис", "робоча", "робочій",
        "full", "all", "unrestricted", "повний", "повний_доступ",
    }
    return clean in known or clean in permissions.MODES


class ModelBar(tk.Frame):
    """Рядок стану моделі над чатом: статус, вибір моделі, оновлення."""

    def __init__(self, master: tk.Misc, fonts: theme.Theme, settings: Settings) -> None:
        super().__init__(master, bg=theme.BG_ALT, bd=0, highlightthickness=0)
        self.fonts = fonts
        self.settings = settings
        self.on_change: Optional[Callable[[], None]] = None
        self._probe_after: Optional[str] = None
        self._probe_queue: "queue.Queue[tuple[bool, str, list[str]]]" = queue.Queue()
        self.columnconfigure(1, weight=1)

        self.status = tk.Label(self, text="●", bg=theme.BG_ALT, fg=theme.FG_FAINT,
                               font=theme.font(8))
        self.status.grid(row=0, column=0, padx=(12, 6))

        self._model_var = tk.StringVar(value=self._initial_text())
        self.combo = tk.OptionMenu(self, self._model_var, "—")
        self.combo.configure(bg=theme.BG_INPUT, fg=theme.FG, activebackground=theme.BG_HOVER,
                             activeforeground=theme.FG_BRIGHT, bd=0, highlightthickness=0,
                             relief="flat", font=theme.font(8), anchor="w", padx=8)
        self.combo["menu"].configure(bg=theme.BG_INPUT, fg=theme.FG, activebackground=theme.BG_ACTIVE,
                                     activeforeground=theme.FG_BRIGHT, font=theme.font(9), bd=0)
        self.combo.grid(row=0, column=1, sticky="ew", pady=6)

        widgets.IconButton(self, "⟳", self.refresh, bg=theme.BG_ALT, fg=theme.FG_DIM,
                           font=theme.font(10), tooltip="Оновити список моделей").grid(
            row=0, column=2, padx=(4, 10))

    def _initial_text(self) -> str:
        return self.settings.llm.model or "модель не вибрана"

    # ── оновлення ──────────────────────────────────────────────────────────
    def set_models(self, models: list[str], online: bool) -> None:
        menu = self.combo["menu"]
        menu.delete(0, "end")
        if not models:
            models = [self.settings.llm.model or "модель не вибрана"]
        for name in models:
            menu.add_command(label=name, command=lambda m=name: self._pick(m))
        current = self.settings.llm.model or models[0]
        self.set_current(current)
        self.set_online(online)

    def set_current(self, name: str) -> None:
        """Показати назву моделі (OptionMenu не має методу set)."""
        try:
            self._model_var.set(name)
        except (tk.TclError, AttributeError):
            pass

    def _pick(self, name: str) -> None:
        self.settings.llm.model = name
        self.set_current(name)
        self.settings.save()
        self.set_online(True)
        if self.on_change:
            self.on_change()

    def refresh(self) -> None:
        from .agent import ModelProbe

        self.status.configure(fg=theme.WARN)
        ModelProbe(
            self.settings.llm.base_url,
            self.settings.llm.api_key,
            lambda ok, detail, models: self._probe_queue.put((ok, detail, models)),
        ).start()
        self._drain_probe()


    def _timer_alive(self) -> bool:
        """Чи можна ще планувати ``after`` (віджет існує й вікно живе)."""
        try:
            return bool(self.winfo_exists())
        except Exception:  # noqa: BLE001 - віджет уже знищено
            return False

    def _drain_probe(self) -> None:
        try:
            while True:
                ok, _detail, models = self._probe_queue.get_nowait()
                self.set_models(models, ok)
                if self.on_change:
                    self.on_change()
        except queue.Empty:
            pass
        # Плануємо лише поки віджет живий — інакше після закриття вікна
        # в черзі лишаються «мертві» виклики.
        try:
            if self.winfo_exists():
                self._probe_after = self.after(150, self._drain_probe)
        except tk.TclError:
            self._probe_after = None

    def cancel_probe(self) -> None:
        """Скасувати відкладене опитування (при закритті вікна)."""
        job = getattr(self, "_probe_after", None)
        if job is not None:
            try:
                self.after_cancel(job)
            except (tk.TclError, ValueError):
                pass
            self._probe_after = None

    def set_online(self, online: bool) -> None:
        self.status.configure(fg=theme.SUCCESS if online else theme.ERROR)
