"""Бічна панель сесій: чати й агенти в одному списку.

    ┌──────────────────────────────┐
    │  ⌕ Пошук…                    │
    │  СЕСІЇ ТА АГЕНТИ         12  │
    │  ┌────────────────────────┐  │
    │  │ ● Назва сесії      5 хв│  │   ← статус агента + час
    │  │ │   останнє повідомлен…  ⊟ × │   ← архівувати / закрити
    │  └────────────────────────┘  │
    │  ○ Інша сесія     щойно      │
    │  …                           │
    │  [Активні]  [Архів]          │
    └──────────────────────────────┘

«Чати» й «Агенти» — це одна сутність: кожна розмова і є сесія агента, тож
список один. Кожна сесія — м'яка картка: світле тло, статус (Working /
Completed / Queued), час і прев'ю останнього повідомлення. Поки агент
працює — крапка пульсує. Біля кожного рядка живуть дві іконки: «архівувати»
й «закрити» (вони з'являються під курсором, щоб не захаращувати список).
Усі інші дії (закріпити, експорт, дублювати) — у контекстному меню.
"""

from __future__ import annotations

import logging
from datetime import datetime, timedelta
import tkinter as tk
from tkinter import font as tkfont
from pathlib import Path
from typing import Callable, Optional

from . import i18n, pulse, theme, widgets
from .chat_store import (
    STATUS_DONE,
    STATUS_IDLE,
    STATUS_QUEUED,
    STATUS_WORKING,
)

LOG = logging.getLogger("blackchpok.chats")

#: Людські підписи статусів.
STATUS_LABELS = {
    STATUS_WORKING: "Працює",
    STATUS_DONE: "Завершено",
    STATUS_QUEUED: "У черзі",
    STATUS_IDLE: "",
}

#: Панель, вужча за це, не показує правий блок «час · статус» окремою
#: колонкою — інакше назва чату обрізається до кількох символів.
NARROW_PANEL_WIDTH = 320


def chat_group(chat, today=None) -> str:
    """Group by actual activity date, with pinned chats first."""
    if chat.pinned:
        return "Закріплені"
    today = today or datetime.now().date()
    try:
        day = datetime.fromtimestamp(float(chat.updated_at)).date()
    except (ValueError, OSError, OverflowError, TypeError, AttributeError):
        return "Раніше"
    if day == today:
        return "Сьогодні"
    if day == today - timedelta(days=1):
        return "Вчора"
    return "Раніше"


class _SessionRow(tk.Frame):
    """Картка однієї сесії агента з іконками архівування й закриття."""

    def __init__(
        self,
        master: tk.Misc,
        chat,
        *,
        active: bool,
        fonts: theme.Theme,
        on_open: Callable[[], None],
        on_menu: Callable[[object, object], None],
        on_archive: Optional[Callable[[], None]] = None,
        on_close: Optional[Callable[[], None]] = None,
        compact: bool = False,
        narrow: bool = False,
    ) -> None:
        bg = theme.ACCENT_SOFT if active else theme.BG_CARD
        super().__init__(master, bg=master.cget("bg"), bd=0, highlightthickness=0,
                         cursor="hand2", takefocus=True)
        self.surface = widgets.RoundedSurface(self, fill=bg,
            border=theme.ACCENT if active else theme.BORDER, radius=12)
        self.chat = chat
        self._bg = bg
        self._active = active
        self._narrow = narrow
        self._on_archive = on_archive
        self._on_close = on_close
        self.columnconfigure(1, weight=1)

        # ── колонка 0: статус-індикатор агента
        self.dot = pulse.PulseDot(self, size=11, bg=bg, state=self._dot_state(chat.status))
        self.dot.grid(row=0, column=0, sticky="n", padx=(9, 7), pady=(10, 0))

        # ── колонка 1: назва + прев'ю
        _ws_raw = str(getattr(chat, "workspace", "") or "").strip()
        _ws_name = Path(_ws_raw).name if _ws_raw else ""
        _first_q = ""
        try:
            for _m in getattr(chat, "messages", None) or ():
                if isinstance(_m, dict) and _m.get("role") == "user":
                    _cand_q = " ".join(str(_m.get("content") or "").split()).strip()
                    if _cand_q:
                        _first_q = _cand_q
                        break
        except Exception:
            pass
        _raw_title = str(getattr(chat, "title", "") or "").strip()
        if _first_q and (not _raw_title or _raw_title in ("\u041d\u043e\u0432\u0438\u0439 \u0430\u0433\u0435\u043d\u0442", "\u041d\u043e\u0432\u0438\u0439 \u0447\u0430\u0442", _ws_name)):
            title = _first_q
        else:
            title = _raw_title or _first_q or "\u041d\u043e\u0432\u0438\u0439 \u0430\u0433\u0435\u043d\u0442"
        if chat.pinned:
            title = "\u2605 " + title
        self.title_label = tk.Label(
            self, bg=bg,
            fg=theme.FG_BRIGHT if active else theme.FG,
            font=theme.font(9 if compact else 10, "bold"),
            width=1, anchor="w", justify="left",
        )
        self.title_label.grid(row=0, column=1, columnspan=2 if narrow else 1,
                              sticky="ew", padx=(0, 4), pady=(6, 0))
        self._fit_label(self.title_label, title)

        preview = chat.preview(46 if narrow else 72) or _ws_name or "Порожня сесія"
        self.preview_label = tk.Label(
            self, bg=bg, fg=theme.FG_DIM,
            font=theme.font(9), width=1, anchor="w", justify="left",
        )
        self.preview_label.grid(row=1, column=1, columnspan=3,
                                sticky="ew", padx=(0, 8), pady=(1, 4))
        self._fit_label(self.preview_label, preview)

        self.meta_label = tk.Label(self, text=chat.age_text, bg=bg, fg=theme.FG_DIM,
                                   font=theme.font(8), anchor="e")
        self.status_label = tk.Label(self, text="", bg=bg, fg=theme.FG_DIM,
                                     font=theme.font(8), anchor="w")
        if not narrow:
            self.meta_label.grid(row=0, column=2, sticky="e", padx=(2, 8), pady=(6, 0))
        self.status_label.grid(row=2, column=1, columnspan=2, sticky="w", pady=(0, 5))

        # ── колонка 3: іконки дій (архівувати · закрити)
        self.actions_host = tk.Frame(self, bg=bg, bd=0, highlightthickness=0)
        self.actions_host.grid(row=0, column=3, sticky="e", padx=(0, 6), pady=(4, 0))
        self.archive_btn = self._make_icon(
            "⊟", "Архівувати сесію" if not chat.archived else "Повернути з архіву",
            self._archive)
        self.archive_btn.pack(side="left", padx=(0, 1))
        # В архіві «×» видаляє остаточно — підказка має це казати, інакше
        # кнопка виглядає як «закрити», а насправді стирає розмову.
        self.close_btn = self._make_icon(
            "×", "Видалити назавжди" if chat.archived else "Закрити чат",
            self._close)
        self.close_btn.pack(side="left")

        for widget in (self, self.surface, self.title_label, self.preview_label, self.meta_label):
            widget.bind("<ButtonRelease-1>", lambda _e: self.after_idle(on_open))
            widget.bind("<Button-3>", lambda e: on_menu(chat, e))
            widget.bind("<Enter>", self._hover_on)
            widget.bind("<Leave>", self._hover_off)
        self.dot.bind("<ButtonRelease-1>", lambda _e: self.after_idle(on_open))
        self.dot.bind("<Button-3>", lambda e: on_menu(chat, e))
        self.status_label.bind("<ButtonRelease-1>", lambda _e: self.after_idle(on_open))
        self.status_label.bind("<Button-3>", lambda e: on_menu(chat, e))
        self.bind("<Return>", lambda _e: self.after_idle(on_open))
        self.bind("<space>", lambda _e: self.after_idle(on_open))
        self.bind("<FocusIn>", lambda _e: self.surface.set_surface(self._bg, theme.ACCENT))
        self.bind("<FocusOut>", lambda _e: self.surface.set_surface(
            self._bg, theme.ACCENT if self._active else theme.BORDER))
        self.refresh_status()

    @staticmethod
    def _fit_label(label: tk.Label, text: str) -> None:
        """Keep the natural text length out of geometry negotiation."""
        font = tkfont.Font(root=label, font=label.cget("font"))
        label._ui_preserve_text = True
        label.configure(text=text)
        tip = widgets.Tip(label, "", translate=False)

        def fit(event):
            available = event.width - 2 * label.winfo_pixels(str(label.cget("padx")))
            if font.measure(text) <= available:
                visible = text
            elif font.measure("…") > available:
                visible = ""
            else:
                left, right = 0, len(text)
                while left < right:
                    middle = (left + right + 1) // 2
                    if font.measure(text[:middle] + "…") <= available:
                        left = middle
                    else:
                        right = middle - 1
                visible = text[:left].rstrip() + "…"
            label.configure(text=visible)
            tip.text = tip._raw_tip_text = text if visible != text else ""

        label.bind("<Configure>", fit, add="+")

    def _make_icon(self, text: str, tip: str, command) -> tk.Label:
        """Іконка дії в рядку сесії (досить велика, щоб у неї влучити)."""
        label = tk.Label(self.actions_host, text=text, bg=self._bg, fg=theme.FG_FAINT,
                         font=theme.font(12), padx=4, pady=1, cursor="hand2",
                         bd=0, highlightthickness=0)
        label.configure(takefocus=True)
        label.bind("<ButtonRelease-1>", lambda _e: self.after_idle(self._run, command))
        label.bind("<Return>", lambda _e: self.after_idle(self._run, command))
        label.bind("<space>", lambda _e: self.after_idle(self._run, command))
        label.bind("<Enter>", lambda _e: self._icon_hover(label, True))
        label.bind("<Leave>", lambda _e: self._icon_hover(label, False))
        label.bind("<Button-3>", lambda _e: "break")
        try:
            widgets.Tip(label, tip)
        except Exception:  # noqa: BLE001 - підказка не обов'язкова
            pass
        return label

    @staticmethod
    def _run(command) -> None:
        if command is None:
            return
        try:
            command()
        except Exception:  # noqa: BLE001 - дія рядка не має валити список
            LOG.debug("Дія рядка сесії впала", exc_info=True)

    def _icon_hover(self, label: tk.Label, entering: bool) -> None:
        try:
            label.configure(fg=theme.FG_BRIGHT if entering else theme.FG_FAINT)
        except tk.TclError:
            pass

    def _archive(self) -> None:
        self._run(self._on_archive)

    def _close(self) -> None:
        self._run(self._on_close)

    # ── вигляд ─────────────────────────────────────────────────────────────
    @staticmethod
    def _dot_state(status: str) -> str:
        if status == STATUS_WORKING:
            return pulse.PulseDot.RUNNING
        if status == STATUS_DONE:
            return pulse.PulseDot.DONE
        return pulse.PulseDot.IDLE

    def _hover_on(self, _event=None) -> None:
        if self._active:
            return
        self._recolor(theme.BG_HOVER)

    def _hover_off(self, _event=None) -> None:
        if self._active:
            return
        try:
            x, y = self.winfo_pointerxy()
            if (self.winfo_rootx() <= x < self.winfo_rootx() + self.winfo_width()
                    and self.winfo_rooty() <= y < self.winfo_rooty() + self.winfo_height()):
                return
        except tk.TclError:
            pass
        self._recolor(theme.BG_CARD)

    def _recolor(self, bg: str) -> None:
        """Перефарбувати рядок і всі його підписи (колір береться з теми)."""
        self._bg = bg
        try:
            self.surface.set_surface(bg, theme.ACCENT if self._active else theme.BORDER)
            for widget in (self.title_label, self.preview_label,
                           self.meta_label, self.status_label, self.dot,
                           self.actions_host, self.archive_btn, self.close_btn):
                widget.configure(bg=bg)
        except tk.TclError:
            pass

    def set_active(self, active: bool) -> None:
        self._active = bool(active)
        self.title_label.configure(fg=theme.FG_BRIGHT if active else theme.FG)
        self._recolor(theme.ACCENT_SOFT if active else theme.BG_CARD)

    def refresh_status(self) -> None:
        """Оновити статус-крапку й підпис (без перестворення рядка).

        Підпис теж перемальовується: раніше оновлювалась лише крапка, і
        завершена сесія назавжди лишалась із текстом «Working» у списку.
        """
        state = self._dot_state(self.chat.status)
        try:
            self.dot.set_state(state)
            if self.chat.status == STATUS_QUEUED:
                self.dot.set_colour(theme.STATUS_QUEUED)
            elif self.chat.status == STATUS_IDLE:
                self.dot.set_colour(theme.FG_FAINT)
        except tk.TclError:
            pass
        status_text = STATUS_LABELS.get(self.chat.status, "")
        colour = {STATUS_WORKING: theme.ACCENT, STATUS_DONE: theme.SUCCESS,
                  STATUS_QUEUED: theme.STATUS_QUEUED}.get(self.chat.status, theme.FG_DIM)
        try:
            time_text = self.chat.age_text
            self.meta_label.configure(text=time_text)
            caption = " · ".join(part for part in (
                time_text if self._narrow else "", status_text) if part)
            self.status_label.configure(text=caption, fg=colour)
            if caption:
                self.status_label.grid()
            else:
                self.status_label.grid_remove()
        except tk.TclError:
            pass


class ChatListPanel(tk.Frame):
    """Список сесій (чати = агенти) із керуванням."""

    def __init__(
        self,
        master: tk.Misc,
        fonts: theme.Theme,
        *,
        store=None,
        on_open: Optional[Callable[[str], None]] = None,
        on_new: Optional[Callable[[], None]] = None,
        on_status: Optional[Callable[[str], None]] = None,
        on_close_chat: Optional[Callable[[str], bool]] = None,
        on_cleared: Optional[Callable[[int], None]] = None,
    ) -> None:
        super().__init__(master, bg=theme.BG_ALT, bd=0, highlightthickness=0)
        self.fonts = fonts
        self.store = store
        self.on_open = on_open
        self.on_new = on_new
        self.on_status = on_status
        #: Скільки чатів видалено кнопкою «🗑» — оболонка скидає стан.
        self.on_cleared = on_cleared
        #: Закриття чату з рядка. Оболонка сама вирішує, що це означає
        #: (прибрати зі списку / закрити сесію агента), і повертає True,
        #: якщо чат справді закрито.
        self.on_close_chat = on_close_chat
        self.show_archived = False
        self.query = ""
        self._search_job = None
        self.compact = False
        self._active_id = ""
        self._working_labels: list = []
        self._rows: dict[str, _SessionRow] = {}
        #: Ширина, за якої малювався список (перемальовуємо при зміні).
        self._built_width = 0
        self._build()
        self.refresh()
        # Панель можна розтягнути — рядки мають перемалюватись під ширину.
        self.bind("<Configure>", self._on_resize, add="+")
        self.bind("<Destroy>", self._on_destroy, add="+")

    def _on_resize(self, event=None) -> None:
        width = int(getattr(event, "width", 0) or 0)
        if width <= 1:
            return
        # Поріг переходу «вузько / широко» — саме він змінює розкладку рядка.
        before = self._built_width >= NARROW_PANEL_WIDTH
        after = width >= NARROW_PANEL_WIDTH
        self._built_width = width
        if before != after:
            self.refresh()

    # ── побудова ───────────────────────────────────────────────────────────
    def _build(self) -> None:
        self.columnconfigure(0, weight=1)
        self.rowconfigure(3, weight=1)

        # Кнопка «New Agent» живе вгорі сайдбара (будує вікно) — тут лише
        # пошук, заголовок і список, щоб не дублювати головну дію.

        # ── пошук
        search_host = tk.Frame(self, bg=theme.BG_CARD, highlightthickness=1,
                               highlightbackground=theme.BORDER_SOFT)
        search_host.grid(row=1, column=0, sticky="ew", padx=12, pady=(10, 8))
        search_host.columnconfigure(1, weight=1)
        icon = tk.Label(search_host, text="⌕", bg=theme.BG_CARD, fg=theme.FG_FAINT,
                        font=theme.font(10))
        icon.grid(row=0, column=0, padx=(8, 2), pady=2)
        self.search_entry = tk.Entry(
            search_host, bg=theme.BG_CARD, fg=theme.FG, insertbackground=theme.FG_BRIGHT,
            relief="flat", font=theme.font(10), bd=0, highlightthickness=0,
        )
        self.search_entry.grid(row=0, column=1, sticky="ew", ipady=7, padx=(0, 6))
        self.clear_search_btn = widgets.HoverLabel(
            search_host, text="×", command=self._clear_search, bg=theme.BG_CARD,
            fg=theme.FG_DIM, font=theme.font(10), padx=5)
        widgets.Tip(self.clear_search_btn, "Очистити пошук (Esc)")
        self.search_entry.bind("<FocusIn>", lambda _e: self._show_search_placeholder(False))
        self.search_entry.bind("<FocusOut>", lambda _e: self._show_search_placeholder(True) if not self.search_entry.get().strip() else None)
        self.search_entry.bind("<KeyRelease>", self._on_search)
        self.search_entry.bind("<Escape>", lambda _e: self._clear_search())
        self._search_placeholder = "Пошук у чатах…"
        self._has_placeholder = False
        self._show_search_placeholder(True)
        self.winfo_toplevel().bind(i18n.LANGUAGE_CHANGED, self._localize_search, add="+")

        head = tk.Frame(self, bg=theme.BG_ALT)
        head.grid(row=2, column=0, sticky="ew", padx=(16, 12), pady=(2, 4))
        head.columnconfigure(0, weight=1)
        self.section_label = tk.Label(head, text="Історія розмов", bg=theme.BG_ALT,
                                      fg=theme.FG_DIM, font=theme.font(10, "bold"),
                                      anchor="w")
        self.section_label.grid(row=0, column=0, sticky="w")
        widgets.Tip(self.section_label,
                    "Один список: кожна розмова — це сесія агента. "
                    "Іконки праворуч архівують або закривають чат.")
        self.count_label = tk.Label(head, text="", bg=theme.BG_ALT, fg=theme.FG_FAINT,
                                    font=theme.font(9), anchor="e")
        self.count_label.grid(row=0, column=1, sticky="e")

        # ── список
        self.scroll = widgets.ScrollFrame(self, bg=theme.BG_ALT)
        self.scroll.grid(row=3, column=0, sticky="nsew", padx=(4, 4), pady=(0, 6))
        self.host = self.scroll.inner

        # ── перемикач архіву
        tabs_row = tk.Frame(self, bg=theme.BG_ALT)
        tabs_row.grid(row=4, column=0, sticky="ew", padx=(14, 10), pady=(0, 8))
        self.active_tab = widgets.HoverLabel(
            tabs_row, "Активні", lambda: self._set_archived(False),
            bg=theme.BG_ACTIVE, fg=theme.FG_BRIGHT,
            font=theme.font(8), padx=10, pady=3)
        self.active_tab.pack(side="left", padx=(0, 4))
        self.arch_tab = widgets.HoverLabel(
            tabs_row, "Архів", lambda: self._set_archived(True),
            bg=theme.BG_ALT, fg=theme.FG_FAINT,
            font=theme.font(8), padx=10, pady=3)
        self.arch_tab.pack(side="left")

        # ── видалити всі чати
        self.clear_btn = widgets.IconButton(
            tabs_row, "🗑", self._delete_all, bg=theme.BG_ALT, fg=theme.FG_FAINT,
            font=theme.font(9), tooltip="Видалити всі чати")
        self.clear_btn.pack(side="right")

    def _localize_search(self, _event=None) -> None:
        if self.winfo_exists() and self._has_placeholder:
            self.search_entry.delete(0, "end")
            self._show_search_placeholder(True)

    def _show_search_placeholder(self, on: bool) -> None:
        if on:
            if not self.search_entry.get().strip():
                self.search_entry.delete(0, "end")
                self.search_entry.insert(0, i18n.tr(self._search_placeholder))
                self.search_entry.configure(fg=theme.FG_FAINT)
                self._has_placeholder = True
        else:
            if self._has_placeholder:
                self.search_entry.delete(0, "end")
                self.search_entry.configure(fg=theme.FG_BRIGHT)
                self._has_placeholder = False

    def _cancel_search(self) -> None:
        if self._search_job is not None:
            self.after_cancel(self._search_job)
            self._search_job = None

    def _on_destroy(self, event) -> None:
        if event.widget is self:
            self._cancel_search()

    def _clear_search(self) -> None:
        self._cancel_search()
        changed = bool(self.query)
        self.search_entry.delete(0, "end")
        self._has_placeholder = False
        self.query = ""
        self.clear_search_btn.grid_forget()
        if changed:
            self.refresh()
        if self.focus_get() is not self.search_entry:
            self._show_search_placeholder(True)

    def _search_text(self) -> str:
        if getattr(self, "_has_placeholder", False):
            return ""
        return self.search_entry.get().strip()

    def _notify(self, text: str) -> None:
        if self.on_status:
            self.on_status(text)

    def _new(self) -> None:
        if self.on_new:
            self.on_new()

    def _set_archived(self, archived: bool) -> None:
        self.show_archived = archived
        self.refresh()

    def _on_search(self, _event=None) -> None:
        if self._has_placeholder:
            return
        query = self._search_text()
        self._cancel_search()
        if query:
            self.clear_search_btn.grid(row=0, column=2, padx=(0, 6))
        else:
            self.clear_search_btn.grid_forget()
        if query != self.query:
            self._search_job = self.after(140, self._apply_search, query)

    def _apply_search(self, query: str) -> None:
        self._search_job = None
        self.query = query
        self.refresh()

    # ── малювання ──────────────────────────────────────────────────────────
    def set_active(self, chat_id: str) -> None:
        """Update only the previous and next selected rows."""
        previous = getattr(self, "_active_id", "")
        self._active_id = chat_id or ""
        for row_id in {previous, self._active_id}:
            row = self._rows.get(row_id)
            if row is not None and row._active != (row_id == self._active_id):
                row.set_active(row_id == self._active_id)

    def _animate_working_labels(self) -> None:
        """BlackChpok IDE 3.0.0."""
        try:
            if not self.winfo_exists():
                return
            frames = ["\u280b", "\u2819", "\u2839", "\u2838", "\u283c", "\u2834", "\u2826", "\u2827", "\u2807", "\u280f"]
            palette = (theme.ACCENT, theme.SUCCESS, theme.FG_DIM)
            step = getattr(self, "_wk_anim_step", 0)
            self._wk_anim_step = step + 1
            sp = frames[step % len(frames)]
            col = palette[step % len(palette)]
            alive = []
            for lbl in getattr(self, "_working_labels", []):
                try:
                    if lbl.winfo_exists() and "Working" in str(lbl.cget("text") or ""):
                        lbl.configure(text=f"{sp} Working", fg=col)
                        alive.append(lbl)
                except Exception:
                    pass
            self._working_labels = alive
            self.after(220, self._animate_working_labels)
        except Exception:
            pass

    def refresh(self) -> None:
        self._working_labels = []
        # PulseDot owns animation; no permanent empty label timer.
        for child in self.host.winfo_children():
            child.destroy()
        self._rows.clear()
        if self.store is None:
            self.count_label.configure(text="")
            return

        chats = self.store.search(self.query) if self.query else None
        if chats is None:
            chats = self.store.visible(archived=self.show_archived)
        else:
            chats = [c for c in chats if bool(c.archived) == self.show_archived]

        self.count_label.configure(text=str(len(chats)))
        self.active_tab.configure(bg=theme.BG_ALT if self.show_archived else theme.BG_ACTIVE,
                                  fg=theme.FG_FAINT if self.show_archived else theme.FG_BRIGHT)
        self.arch_tab.configure(bg=theme.BG_ACTIVE if self.show_archived else theme.BG_ALT,
                                fg=theme.FG_BRIGHT if self.show_archived else theme.FG_FAINT)

        if not chats:
            text = ("Нічого не знайдено" if self.query else
                    "Архів порожній" if self.show_archived else
                    "Чатів ще немає — створи перший.")
            tk.Label(self.host, text=text, bg=theme.BG_ALT, fg=theme.FG_FAINT,
                     font=theme.font(8), justify="left", anchor="w",
                     wraplength=max(160, self.winfo_width() - 32)).pack(
                anchor="w", fill="x", padx=14, pady=12)
            return

        groups = {}
        for chat in chats:
            groups.setdefault(chat_group(chat), []).append(chat)
        for name in ("Закріплені", "Сьогодні", "Вчора", "Раніше"):
            if name not in groups:
                continue
            tk.Label(self.host, text=name, bg=theme.BG_ALT, fg=theme.FG_DIM,
                     font=theme.font(9, "bold"), anchor="w").pack(
                         fill="x", padx=10, pady=(12, 5))
            for chat in groups[name]:
                self._chat_row(chat)

    def set_compact(self, compact: bool) -> None:
        """Вузька колонка: коротші назви, менше службових підписів."""
        target = bool(compact)
        if target == self.compact:
            return
        self.compact = target
        self.refresh()

    def _chat_row(self, chat) -> None:
        store_active = getattr(self.store, "active_id", "")
        active = chat.id == (self._active_id or store_active)
        row = _SessionRow(
            self.host, chat, active=active, fonts=self.fonts,
            on_open=lambda c=chat: self.on_open and self.on_open(c.id),
            on_menu=lambda c, e: self._menu(c, e),
            on_archive=lambda c=chat: self._archive(c),
            on_close=lambda c=chat: self._close_chat(c),
            compact=self.compact,
            narrow=self._narrow(),
        )
        row.pack(fill="x", padx=8, pady=(0, 5))
        self._rows[chat.id] = row

    def _narrow(self) -> bool:
        """Чи вузька сама панель (а не вікно).

        Список сесій живе в бічній колонці сталої ширини, тож орієнтуватись
        на ширину вікна марно: на 1560 px панель усе одно 244 px, і
        правий блок «час · статус» з'їдав назву чату.
        """
        try:
            width = self.winfo_width()
        except tk.TclError:
            return False
        if width <= 1:
            return self.compact
        return width < NARROW_PANEL_WIDTH

    def _close_chat(self, chat) -> None:
        """Закрити чат з іконки «×» у рядку.

        Поведінка залежить від вкладки, у якій стоїть рядок:

        * **активні** — питаємо оболонку: чат може бути сесією агента, і
          «закрити» означає прибрати його зі списку (архівувати);
        * **архів** — «×» означає СПРАВЖНЄ видалення з підтвердженням.
          Раніше тут виконувався той самий шлях, що й для активних, тобто
          чат просто архівувався ЩЕ РАЗ — і з архіву не зникав ніколи.
          Саме на це скаржився користувач: «з архіву не видаляються чати».
        """
        if chat is None:
            return
        # ── Архів: «×» = видалити остаточно ───────────────────────────────
        if getattr(chat, "archived", False):
            self._delete(chat)
            return
        closed = False
        if self.on_close_chat is not None:
            try:
                closed = bool(self.on_close_chat(chat.id))
            except Exception:  # noqa: BLE001 - іконка не має валити список
                LOG.debug("on_close_chat упав", exc_info=True)
                closed = False
        if closed:
            self._notify(f"Чат закрито: {chat.title or 'Без назви'}")
            self.refresh()
            return
        if self.on_close_chat is not None:
            return  # declining confirmation must never archive the chat
        # Запасний шлях: без оболонки закриття = архівування.
        self.store.archive(chat.id, True)
        self.refresh()
        self._notify(f"Чат прибрано зі списку: {chat.title or 'Без назви'}")

    def update_row_status(self, chat_id: str, status: str) -> None:
        """Живе оновлення статусу рядка (без повного refresh)."""
        row = self._rows.get(chat_id)
        if row is None:
            return
        row.chat.status = status
        row.refresh_status()

    def _menu(self, chat, event) -> None:
        items: list[tuple[str, Optional[Callable[[], None]]]] = [
            ("Відкрити", lambda: self.on_open and self.on_open(chat.id)),
            ("", None),
            ("Закріпити" if not chat.pinned else "Відкріпити",
             lambda: self._pin(chat)),
            ("Архівувати" if not chat.archived else "Повернути з архіву",
             lambda: self._archive(chat)),
            ("Дублювати", lambda: self._duplicate(chat)),
            ("Перейменувати…", lambda: self._rename(chat)),
            ("", None),
            ("Експорт у Markdown", lambda: self._export(chat)),
            ("", None),
            ("Видалити", lambda: self._delete(chat)),
        ]
        widgets.context_menu(self, items, event)

    def _pin(self, chat) -> None:
        self.store.pin(chat.id, not chat.pinned)
        self.refresh()

    def _archive(self, chat) -> None:
        self.store.archive(chat.id, not chat.archived)
        self.refresh()
        self._notify("Чат архівовано." if not chat.archived else "Чат повернуто з архіву.")

    def _duplicate(self, chat) -> None:
        copy = self.store.duplicate(chat.id)
        self.refresh()
        if copy:
            self._notify(f"Створено копію: {copy.title}")

    def _rename(self, chat) -> None:
        from tkinter import simpledialog

        name = simpledialog.askstring("Перейменувати сесію", "Нова назва:",
                                      initialvalue=chat.title, parent=self)
        if name:
            self.store.rename(chat.id, name)
            self.refresh()

    def _export(self, chat) -> None:
        from tkinter import filedialog

        text = self.store.export_markdown(chat.id)
        target = filedialog.asksaveasfilename(
            parent=self, title="Експорт сесії", defaultextension=".md",
            initialfile=f"{chat.title or 'chat'}.md",
            filetypes=[("Markdown", "*.md"), ("Усі файли", "*.*")],
        )
        if not target:
            return
        try:
            from pathlib import Path

            Path(target).write_text(text, encoding="utf-8")
            self._notify(f"Експортовано: {target}")
        except OSError as exc:
            self._notify(f"Не вдалось зберегти: {exc}")

    def _delete(self, chat) -> None:
        from tkinter import messagebox

        if not messagebox.askyesno(
            "Видалити сесію",
            f"Видалити «{chat.title or 'Без назви'}»?\n\nЦе незворотно.",
            parent=self,
        ):
            return
        self.store.delete(chat.id)
        self.refresh()
        self._notify("Сесію видалено.")

    def _delete_all(self) -> None:
        try:
            _th = __import__("pathlib").Path.home() / "AppData/Roaming/BlackChpokIDE/thoughts_history"
            if _th.exists():
                for _f in _th.glob("*.json"): _f.unlink(missing_ok=True)
            _mw = self.winfo_toplevel()
            if hasattr(_mw, "chat") and hasattr(_mw.chat, "wipe_all_thoughts"):
                _mw.chat.wipe_all_thoughts()
        except Exception:
            pass
        """Видалити всі чати (у вкладці архіву — лише архівні).

        Підтвердження обов'язкове: дія незворотна, і випадковий клік по
        іконці не має стирати всю історію роботи.
        """
        from tkinter import messagebox

        if self.store is None:
            return
        archived_only = self.show_archived
        total = len(self.store.chats)
        if archived_only:
            scoped = sum(1 for chat in self.store.chats if chat.archived)
            what = f"усі чати в архіві ({scoped})"
        else:
            scoped = total
            what = f"ВСІ чати ({total}), разом з архівом"
        if not scoped:
            self._notify("Немає чого видаляти.")
            return
        if not messagebox.askyesno(
            "Видалити всі чати",
            f"Видалити {what}?\n\nЦе незворотно: історія розмов зникне.",
            parent=self,
        ):
            return
        removed = self.store.delete_all(archived=archived_only)
        self.refresh()
        self._notify(f"Видалено чатів: {removed}.")
        if self.on_cleared is not None:
            try:
                self.on_cleared(removed)
            except Exception:  # noqa: BLE001 - оболонка не має ламати список
                LOG.debug("on_cleared упав", exc_info=True)


__all__ = ["ChatListPanel", "STATUS_LABELS"]
