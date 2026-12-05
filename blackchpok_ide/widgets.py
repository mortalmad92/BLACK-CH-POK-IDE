"""Дрібні віджети сучасного інтерфейсу: пігулки, картки, прокрутка, меню.

Усе зібрано в одному місці, щоб панелі не дублювали однакові конструкції
й поводились з наведенням, фокусом і прокруткою однаково.
"""

from __future__ import annotations

import sys
import tkinter as tk
from tkinter import ttk
from typing import Callable, Iterable, Optional

from . import icons, theme


# ─────────────────────────────────────────────────────────────────────────────
# Кнопки
# ─────────────────────────────────────────────────────────────────────────────

class HoverLabel(tk.Label):
    """Підпис, який підсвічується під курсором і вміє «натискатись».

    tk.Label обрано навмисно: ttk-кнопки на Windows малюють зайвий бордюр і
    не дозволяють вільно керувати фоном, а пігулки в дизайні — плоскі.
    """

    def __init__(
        self,
        master: tk.Misc,
        text: str = "",
        command: Optional[Callable[[], None]] = None,
        *,
        bg: str = theme.BG_ALT,
        fg: str = theme.FG,
        hover_bg: str = theme.BG_HOVER,
        hover_fg: str = theme.FG_BRIGHT,
        active_bg: str = "",
        active_fg: str = "",
        font=None,
        padx: int = 8,
        pady: int = 3,
        anchor: str = "w",
        icon: str = "",
        icon_size: int | None = None,
        **kwargs,
    ) -> None:
        if font is None:
            font = theme.font(9)
        self._semantic_icon = bool(icon)
        self._icon_size = icon_size
        kwargs.setdefault("takefocus", bool(callable(command)))
        super().__init__(master, text=text, bg=bg, fg=fg, font=font, padx=padx, pady=pady,
                         anchor=anchor, bd=0, highlightthickness=0, cursor="hand2", **kwargs)
        # Кольори кешуються як РОЛІ палітри (ключі теми), а не лише значення:
        # після перемикання light/dark наведення бере актуальний колір теми,
        # і світла плашка в темному режимі не спливає.
        self._bg = bg
        self._fg = fg
        self._hover_bg = hover_bg
        self._hover_fg = hover_fg
        self._active_bg = active_bg
        self._active_fg = active_fg
        self._role_bg = theme.role_of(bg)
        self._role_fg = theme.role_of(fg)
        self._role_hover_bg = theme.role_of(hover_bg)
        self._role_hover_fg = theme.role_of(hover_fg)
        self._role_active_bg = theme.role_of(active_bg)
        self._role_active_fg = theme.role_of(active_fg)
        self._command = command
        self._active = False
        self.bind("<Enter>", self._on_enter)
        self.bind("<Leave>", self._on_leave)
        self.bind("<Button-1>", self._on_press)
        self.bind("<ButtonRelease-1>", self._on_release)
        self.bind("<Return>", self._on_key)
        self.bind("<space>", self._on_key)
        self._vec_name, self._vec_rest = (icon, text) if icon else icons.resolve_glyph(text)
        if self._vec_name:
            self._apply_vec_icon(fg, initial=True)

    def _apply_vec_icon(self, color: str, *, initial: bool = False) -> None:
        if not getattr(self, "_vec_name", None):
            return
        try:
            in_hdr = "headerbar" in str(self).lower()
            sz = self._icon_size or (16 if self._vec_rest else 22 if in_hdr else 18)
            img = icons.get_icon(self._vec_name, color=color, size=sz, palette=False, master=self)
            self._vec_img_ref = img
            self._vec_locked = True
            if initial:
                super().configure(image=img, text=(" " + self._vec_rest if self._vec_rest else ""),
                                  compound="left" if self._vec_rest else "center", width=0, height=0)
            else:
                # Hover must not restore an obsolete model/project label.
                super().configure(image=img)
        except Exception:
            pass

    # ── актуальні кольори ──────────────────────────────────────────────────
    def _colours(self) -> tuple[str, str, str, str, str, str]:
        """(bg, fg, hover_bg, hover_fg, active_bg, active_fg) з поточної теми.

        Колір, переданий конструктору, запам'ятовується роллю (ключем
        палітри, напр. ``BG_INPUT``) і розв'язується в актуальне значення
        щоразу під час наведення. Невідомі кольори лишаються як є.
        """
        bg = theme.value_of(self._role_bg, self._bg)
        fg = theme.value_of(self._role_fg, self._fg)
        hover_bg = theme.value_of(self._role_hover_bg, self._hover_bg)
        hover_fg = theme.value_of(self._role_hover_fg, self._hover_fg)
        active_bg = theme.value_of(self._role_active_bg, self._active_bg)
        active_fg = theme.value_of(self._role_active_fg, self._active_fg)
        return bg, fg, hover_bg, hover_fg, active_bg, active_fg

    def refresh_icon(self) -> None:
        """Re-tint the existing icon without modifying its current label."""
        self._apply_vec_icon(str(self.cget("foreground")))

    def set_command(self, command: Optional[Callable[[], None]]) -> None:
        self._command = command

    def set_active(self, active: bool) -> None:
        self._active = active
        bg, fg, _hover_bg, _hover_fg, active_bg, active_fg = self._colours()
        c_fg = (active_fg or fg) if active else fg
        super().configure(bg=(active_bg or bg) if active else bg, fg=c_fg)
        self._apply_vec_icon(c_fg)

    def _on_enter(self, _event=None) -> None:
        if not self._active:
            _bg, _fg, hover_bg, hover_fg, _a_bg, _a_fg = self._colours()
            super().configure(bg=hover_bg, fg=hover_fg)
            self._apply_vec_icon(hover_fg)

    def _on_leave(self, _event=None) -> None:
        if not self._active:
            bg, fg, _hover_bg, _hover_fg, _a_bg, _a_fg = self._colours()
            super().configure(bg=bg, fg=fg)
            self._apply_vec_icon(fg)

    def _on_press(self, _event=None) -> None:
        if not self._active:
            _bg, _fg, hover_bg, _hover_fg, _a_bg, _a_fg = self._colours()
            super().configure(bg=hover_bg)

    def invoke(self):
        if str(self.cget("state")) != "disabled" and callable(self._command):
            return self._command()
        return None

    def _on_key(self, _event=None):
        self.invoke()
        return "break"

    def _on_release(self, _event=None) -> None:
        self._on_leave()
        self.invoke()


FG_ACTIVE_FG = theme.FG_BRIGHT


class Chip(HoverLabel):
    """Компактна пігулка дії (як «Send follow-up» у композері)."""

    def __init__(self, master: tk.Misc, text: str, command=None, *, font=None, **kwargs) -> None:
        super().__init__(
            master, text=text, command=command,
            bg=theme.BG_INPUT, fg=theme.FG, hover_bg=theme.BG_HOVER, hover_fg=theme.FG_BRIGHT,
            font=font, padx=14, pady=5, anchor="center", **kwargs,
        )
        self.configure(relief="flat")


class IconButton(tk.Label):
    """BlackChpok IDE 3.0.0."""

    def __init__(self, master, glyph: str, command: Optional[Callable[[], None]] = None,
                 bg: str = theme.BG_ALT, fg: str = theme.FG,
                 hover_bg: str = theme.BG_HOVER, hover_fg: str = theme.FG_BRIGHT,
                 font=None, tooltip: str = "", size: int = 18, icon: str = "", **kwargs):
        self._cmd = command
        self._base_bg = bg
        self._hover_bg = hover_bg
        self._glyph = glyph
        self._icon_size = size
        gname, rest = icons.resolve_glyph(str(glyph or "").lstrip())
        if icon:
            gname, rest = icon, ""
        if not gname and str(glyph or "").strip():
            ch = str(glyph).strip()
            if ch in icons.GLYPH_MAP:
                gname, rest = icons.GLYPH_MAP[ch], str(glyph).strip()[1:].strip()
        if gname:
            self._vec_img = icons.get_icon(gname, color=fg, size=size, palette=False, master=master)
            self._vec_img_ref = self._vec_img
            self._vec_locked = True
            super().__init__(
                master, image=self._vec_img, text=(" " + rest if rest else ""),
                compound=("left" if rest else "center"), bg=bg, fg=fg,
                padx=6, pady=4, cursor="hand2"
            )
        else:
            super().__init__(
                master, text=glyph, bg=bg, fg=fg,
                font=font or theme.font(11), padx=6, pady=4, cursor="hand2"
            )
        if tooltip:
            Tip(self, tooltip)
        self.bind("<Enter>", self._on_enter)
        self.bind("<Leave>", self._on_leave)
        self.configure(takefocus=kwargs.get("takefocus", bool(callable(command))),
                       state=kwargs.get("state", "normal"))
        self.bind("<ButtonRelease-1>", self._on_click)
        self.bind("<Return>", self._on_key)
        self.bind("<space>", self._on_key)

    def _on_enter(self, _e=None):
        try:
            self.configure(bg=self._hover_bg)
        except Exception:
            pass

    def _on_leave(self, _e=None):
        try:
            self.configure(bg=self._base_bg)
        except Exception:
            pass

    def invoke(self):
        if str(self.cget("state")) != "disabled" and callable(self._cmd):
            return self._cmd()
        return None

    def _on_click(self, _e=None):
        self.invoke()

    def _on_key(self, _e=None):
        self.invoke()
        return "break"


class Pill(tk.Frame):
    """Група кнопок-«сегментів» (наприклад Термінал / Пошук / Хаб)."""

    def __init__(self, master: tk.Misc, items: Iterable[tuple[str, Callable[[], None]]] = (),
                 *, bg: str = theme.BG_ALT) -> None:
        super().__init__(master, bg=bg)
        self._bg = bg
        self._buttons: dict[str, HoverLabel] = {}
        for text, command in items:
            self.add(text, command)

    def add(self, text: str, command: Callable[[], None]) -> HoverLabel:
        button = HoverLabel(self, text=text, command=command, bg=self._bg,
                            fg=theme.FG_FAINT, hover_bg=theme.BG_HOVER,
                            active_bg=theme.BG_ACTIVE, active_fg=theme.FG_BRIGHT,
                            font=theme.font(9), padx=10, pady=4)
        button.pack(side="left", padx=(0, 2))
        self._buttons[text] = button
        return button

    def select(self, text: str) -> None:
        for key, button in self._buttons.items():
            button.set_active(key == text)


class Tip:
    _ACTIVE_TIP = None
    """Підказка до віджета без зовнішніх бібліотек."""

    def __init__(self, widget: tk.Misc, text: str, delay: int = 450, *, translate: bool = True) -> None:
        self.widget = widget
        self._raw_tip_text = text
        self._translate = translate
        from . import i18n as _i18n_tip
        self.text = _i18n_tip.translate_text(text) if translate else text
        self.delay = delay
        self._after: Optional[str] = None
        self._win: Optional[tk.Toplevel] = None
        widget.bind("<Enter>", self._schedule, add="+")
        widget.bind("<Leave>", self._hide, add="+")
        widget.bind("<ButtonPress>", self._hide, add="+")
        widget.bind("<Destroy>", self._on_destroy, add="+")

    def _on_destroy(self, event) -> None:
        if event.widget is self.widget:
            self._hide()

    def _schedule(self, _event=None) -> None:
        self._cancel()
        try:
            self._after = self.widget.after(self.delay, self._show)
        except tk.TclError:
            self._after = None

    def _cancel(self) -> None:
        if self._after is not None:
            try:
                self.widget.after_cancel(self._after)
            except (tk.TclError, ValueError):
                pass
            self._after = None

    def _show(self) -> None:
        self._after = None
        if Tip._ACTIVE_TIP is not None and Tip._ACTIVE_TIP is not self:
            Tip._ACTIVE_TIP._hide()
        if self._win is not None or not self.text:
            return
        try:
            px = self.widget.winfo_pointerx()
            py = self.widget.winfo_pointery()
        except tk.TclError:
            return
        win = tk.Toplevel(self.widget)
        win.wm_overrideredirect(True)
        win.configure(bg=theme.BORDER_SOFT)
        from . import i18n
        label = tk.Label(win, bg=theme.BG_ELEVATED, fg=theme.FG_BRIGHT, font=theme.font(9),
                         padx=10, pady=6, justify="left",
                         wraplength=min(360, max(80, win.winfo_screenwidth() - 42)))
        label._ui_preserve_text = not self._translate
        label.configure(text=i18n.tr(self._raw_tip_text) if self._translate else self._raw_tip_text)
        label.pack(padx=1, pady=1)
        win.update_idletasks()
        tw, th = win.winfo_reqwidth(), win.winfo_reqheight()
        y = py - th - 14 if py - th - 14 >= 8 else py + 18
        x, y = clamp_to_screen(win, px - tw // 2, y, tw, th)
        win.wm_geometry(f"+{x}+{y}")
        self._win = win
        Tip._ACTIVE_TIP = self

    def _hide(self, _event=None) -> None:
        self._cancel()
        if self._win is not None:
            try:
                self._win.destroy()
            except tk.TclError:
                pass
            self._win = None
        if Tip._ACTIVE_TIP is self:
            Tip._ACTIVE_TIP = None


# ─────────────────────────────────────────────────────────────────────────────
# Контейнери
# ─────────────────────────────────────────────────────────────────────────────

class RoundedSurface(tk.Canvas):
    """Draw a rounded backing underneath ordinary, fully interactive widgets.

    The backing does not determine the parent's requested size. Native
    controls keep their original parents, geometry managers and callbacks.
    """

    def __init__(self, master, *, fill, border, radius=12):
        super().__init__(master, bg=master.cget("bg"), bd=0,
                         highlightthickness=0, takefocus=False)
        self._fill = fill
        self._outline = border
        self._radius = radius
        self.place(x=0, y=0, relwidth=1, relheight=1)
        # Canvas.lower() lowers canvas items, not the window itself.
        self.tk.call("lower", self._w)
        self.bind("<Configure>", self.redraw, add="+")

    def set_surface(self, fill, border=None):
        self._fill = fill
        if border is not None:
            self._outline = border
        self.redraw()

    def _paint_(self, _phase=0):
        self.redraw()

    def redraw(self, _event=None):
        w, h = self.winfo_width(), self.winfo_height()
        self.delete("surface")
        if w < 4 or h < 4:
            return
        r = min(self._radius, (w - 2) / 2, (h - 2) / 2)
        x0, y0, x1, y1 = 1, 1, w - 2, h - 2
        # Quadratic corner curves with duplicated tangency points.
        points = (x0+r,y0, x0+r,y0, x1-r,y0, x1-r,y0, x1,y0,
                  x1,y0+r, x1,y0+r, x1,y1-r, x1,y1-r, x1,y1,
                  x1-r,y1, x1-r,y1, x0+r,y1, x0+r,y1, x0,y1,
                  x0,y1-r, x0,y1-r, x0,y0+r, x0,y0+r, x0,y0)
        self.create_polygon(points, smooth=True, splinesteps=16,
                            fill=self._fill, outline=self._outline,
                            width=1, tags="surface")


class Card(tk.Frame):
    """Блок із тонкою рамкою — основа карток повідомлень і панелей."""

    def __init__(self, master: tk.Misc, *, bg: str = theme.BG_CARD, border: str = theme.BORDER,
                 padding: int = 0, radius: int = 0, **kwargs) -> None:
        super().__init__(master, bg=master.cget("bg") if radius else border,
                         bd=0, highlightthickness=0, **kwargs)
        self.surface = RoundedSurface(self, fill=bg, border=border, radius=radius) if radius else None
        self.body = tk.Frame(self, bg=bg, bd=0, highlightthickness=0)
        inset = max(1, radius // 2 + 1)
        self.body.pack(fill="both", expand=True, padx=inset, pady=inset)
        if self.surface is not None:
            # Explicit sibling stacking after both children exist. The canvas
            # is decoration only; the native controls always own input.
            self.body.lift(self.surface)
        if padding:
            self.inner = tk.Frame(self.body, bg=bg)
            self.inner.pack(fill="both", expand=True, padx=padding, pady=padding)
        else:
            self.inner = self.body


class SectionHeader(tk.Frame):
    """Заголовок секції бічної панелі: підпис і дії праворуч."""

    def __init__(self, master: tk.Misc, text: str, *, bg: str = theme.BG_ALT, font=None) -> None:
        super().__init__(master, bg=bg)
        self.label = tk.Label(self, text=text.upper(), bg=bg, fg=theme.FG_FAINT,
                              font=font or theme.font(8, "bold"), anchor="w")
        self.label.pack(side="left", padx=(12, 4), pady=(10, 4))
        self.actions = tk.Frame(self, bg=bg)
        self.actions.pack(side="right", padx=(0, 8), pady=(8, 2))

    def add_action(self, text: str, command: Callable[[], None], tooltip: str = "") -> IconButton:
        button = IconButton(self.actions, text, command, bg=theme.BG_ALT, fg=theme.FG_FAINT,
                            font=theme.font(10), tooltip=tooltip)
        button.pack(side="right")
        return button


class Divider(tk.Frame):
    """Лінія на 1 px (горизонтальна або вертикальна).

    Віджет НЕ розміщує себе сам: батько вирішує, яким менеджером його
    поставити (``pack`` чи ``grid``), інакше всередині grid-контейнера
    ``pack`` падає з «grid is already managing its content windows».
    Виняток — зручний режим ``autopack=True`` для простих випадків.
    """

    def __init__(self, master: tk.Misc, *, colour: str = theme.BORDER, padx: int = 0,
                 orient: str = "horizontal", autopack: bool = True) -> None:
        if orient == "vertical":
            super().__init__(master, bg=colour, width=1, bd=0, highlightthickness=0)
            if autopack:
                self.pack(side="left", fill="y")
        else:
            super().__init__(master, bg=colour, height=1, bd=0, highlightthickness=0)
            if autopack:
                self.pack(fill="x", padx=padx)


class CenteredColumn(tk.Frame):
    """Колонка з максимальною шириною, відцентрована в батькові.

    Це ключовий примітив композиції: стрічка діалогу й композер живуть у
    колонці сталої комфортної ширини (``max_width``), а не розтягуються на
    весь екран. На вузькому вікні колонка просто займає всю ширину.

        host ┌──────────────────────────────┐
             │      ┌────────────────┐      │
             │      │    вміст       │      │  ← max_width
             │      └────────────────┘      │
             └──────────────────────────────┘
    """

    def __init__(self, master: tk.Misc, *, bg: str = theme.BG, max_width: int = 920,
                 gutter: int = 16, anchor: str = "center") -> None:
        super().__init__(master, bg=bg, bd=0, highlightthickness=0)
        self._bg = bg
        self.max_width = int(max_width or 0)
        self.gutter = int(gutter or 0)
        self.anchor = anchor
        self.columnconfigure(0, weight=1)
        # Рядки теж вагові: інакше ``rowspan=3`` у grid розтягує внутрішній
        # контейнер лише на ``reqheight`` вмісту, і високий батько (композер
        # під сашем) віддає порожнечу замість висоти. Саме через це поле
        # вводу лишалось два рядки, а під формою висіла мертва смуга.
        self.rowconfigure(0, weight=1)
        self.rowconfigure(1, weight=1)
        self.rowconfigure(2, weight=1)
        #: Внутрішній контейнер — саме в ньому живе вміст.
        self.inner = tk.Frame(self, bg=bg, bd=0, highlightthickness=0)
        self.inner.grid(row=0, column=0, rowspan=3, sticky="nsew")
        self._layout_after: Optional[str] = None
        self.bind("<Configure>", self._on_configure)

    def set_max_width(self, width: int) -> None:
        self.max_width = int(width or 0)
        self._relayout()

    def _on_configure(self, _event=None) -> None:
        # Перерахунок відкладений: під час ресайзу Tk сипле десятки подій.
        if self._layout_after is not None:
            return
        try:
            self._layout_after = self.after_idle(self._relayout)
        except tk.TclError:
            self._layout_after = None

    def _relayout(self) -> None:
        self._layout_after = None
        try:
            available = self.winfo_width()
        except tk.TclError:
            return
        if available <= 1 or self._layout_after is not None:
            return
        width = max(0, available - 2 * self.gutter)
        if self.max_width > 0:
            width = min(width, self.max_width)
        if self.anchor == "left":
            left = self.gutter
            right = max(self.gutter, available - width - self.gutter)
        else:
            left = right = max(self.gutter, (available - width) // 2)
        try:
            self.columnconfigure(0, weight=0, minsize=left)
            self.columnconfigure(1, weight=1)
            self.columnconfigure(2, weight=0, minsize=right)
            self.inner.grid_configure(row=0, column=1, rowspan=3, sticky="nsew")
        except tk.TclError:
            return


class SectionTitle(tk.Frame):
    """Заголовок групи в списку (селектор моделей, MCP, RAG)."""

    def __init__(self, master: tk.Misc, text: str, *, bg: str = theme.BG_CARD,
                 fg: str = theme.FG_FAINT, font=None) -> None:
        super().__init__(master, bg=bg)
        self.label = tk.Label(self, text=text.upper(), bg=bg, fg=fg,
                              font=font or theme.font(8, "bold"), anchor="w")
        self.label.pack(side="left", padx=(10, 6), pady=(8, 4))
        self.actions = tk.Frame(self, bg=bg)
        self.actions.pack(side="right", padx=(0, 8), pady=(6, 2))


class ScrollFrame(ttk.Frame):
    """Прокручуваний контейнер: усередині звичайний Frame для вмісту.

    ``max_content_width`` обмежує ширину вмісту й центрує його: саме так
    довга розмова не розповзається на весь широкий монітор. Коли межа не
    задана (0), вміст займає всю ширину полотна.
    """

    #: Межа координат Canvas у Tk. Понад неї вміст НЕ малюється — полотно
    #: лишається порожнім, хоч ``scrollregion`` і ``bbox`` рапортують вміст.
    #: Саме це робило довгу історію чату «зникаючою» внизу.
    MAX_CANVAS_HEIGHT = 20000

    def __init__(self, master: tk.Misc, *, bg: str = theme.BG_ALT,
                 max_content_width: int = 0, gutter: int = 0, **kwargs) -> None:
        super().__init__(master, style="Panel.TFrame", **kwargs)
        self._bg = bg
        self.columnconfigure(0, weight=1)
        self.rowconfigure(0, weight=1)
        self.canvas = tk.Canvas(self, bg=bg, bd=0, highlightthickness=0, takefocus=0)
        self.canvas.grid(row=0, column=0, sticky="nsew")
        self.scroll = ttk.Scrollbar(self, orient="vertical", command=self.canvas.yview)
        self.scroll.grid(row=0, column=1, sticky="ns")
        self.canvas.configure(yscrollcommand=self._on_scroll)
        self.inner = tk.Frame(self.canvas, bg=bg)
        self._window = self.canvas.create_window((0, 0), window=self.inner, anchor="nw")
        self.inner.bind("<Configure>", self._on_inner_configure)
        self.canvas.bind("<Configure>", self._on_canvas_configure)
        window = self.winfo_toplevel()
        if not getattr(window, "_scroll_frame_wheel_bound", False):
            for sequence in ("<MouseWheel>", "<Button-4>", "<Button-5>"):
                window.bind(sequence, ScrollFrame._dispatch_wheel, add="+")
            window._scroll_frame_wheel_bound = True
        self.hide_scrollbar_when_needed = True
        #: 0 = без обмеження; інакше максимальна ширина вмісту в пікселях.
        self.max_content_width = int(max_content_width or 0)
        #: Мінімальні поля з боків, коли вміст уже вужчий за полотно.
        self.gutter = int(gutter or 0)

    @staticmethod
    def _dispatch_wheel(event) -> Optional[str]:
        """Спрямувати колесо до найближчого контейнера під курсором."""
        widget = event.widget
        while widget is not None:
            if isinstance(widget, ScrollFrame):
                return widget._on_wheel(event)
            widget = getattr(widget, "master", None)
        return None

    def _owns(self, widget) -> bool:
        """Чи віджет належить цьому полотну (тоді колесо — наше)."""
        current = widget
        while current is not None:
            if current is self:
                return True
            try:
                current = current.master
            except (AttributeError, tk.TclError):
                return False
        return False

    def _bind_wheel(self, active: bool) -> None:
        """Сумісність зі старим API: прив'язка тепер стала постійною.

        Раніше колесо вмикалось на ``<Enter>`` полотна й вимикалось на
        ``<Leave>``. Через це при переході на картку всередині стрічки
        прив'язку знімало, і наступний прокрут губився.
        """
        self._wheel_active = bool(active)

    def _on_wheel(self, event) -> Optional[str]:
        """Прокрутити стрічку на крок колеса.

        ``tk.Text`` у картках може викликати цей метод зі свого обробника.
        """
        if not self._owns(getattr(event, "widget", None)):
            return None
        step = self._wheel_step(event)
        if not step:
            return "break"
        try:
            if self.inner.winfo_height() <= self.canvas.winfo_height():
                return "break"
            self.canvas.yview_scroll(step, "units")
        except tk.TclError:
            return "break"
        return "break"

    @staticmethod
    def _wheel_step(event) -> int:
        """Крок прокрутки з події (Windows ``delta`` / X11 ``Button-4/5``)."""
        delta = int(getattr(event, "delta", 0) or 0)
        if delta:
            return -int(delta / 120) or (-1 if delta > 0 else 1)
        number = getattr(event, "num", None)
        if number == 4:
            return -1
        if number == 5:
            return 1
        return 0

    def _on_inner_configure(self, _event=None) -> None:
        """Вміст змінив розмір — перерахувати область прокрутки.

        ВАЖЛИВО про «зависання». ``sync_scrollregion`` робить
        ``update_idletasks()`` — повний перерахунок розкладки Tk. На старті
        вікна подія ``<Configure>`` приходить десятки разів (кожна картка,
        кожен підпис), і кожна тягнула повний перерахунок: заміряно
        профілером — 47 викликів і 0.5 с застигання інтерфейсу.

        Тепер перерахунок ЗЛИВАЄТЬСЯ: скільки б подій не прийшло, робота
        виконується один раз, коли Tk відпочине.
        """
        if getattr(self, "_scroll_sync_pending", False):
            return
        self._scroll_sync_pending = True
        try:
            self.after_idle(self._do_sync_scrollregion)
        except tk.TclError:
            self._scroll_sync_pending = False

    def _do_sync_scrollregion(self) -> None:
        """Один відкладений перерахунок області прокрутки."""
        self._scroll_sync_pending = False
        self._update_scrollregion()

    def sync_scrollregion(self) -> None:
        """Перерахувати область прокрутки під поточний вміст.

        ── ЧОМУ ВИСОТА ЕЛЕМЕНТА БІЛЬШЕ НЕ ЗАДАЄТЬСЯ ВРУЧНУ ────────────────
        Раніше тут стояло ``itemconfigure(height=winfo_reqheight())``: так
        боролись із завеликою областю прокрутки після довгої розмови. Але
        висота елемента, задана явно, перестає залежати від вмісту — і
        вміст, доданий ПІСЛЯ цього, більше не змінює розмір ``inner``.
        Наслідок виміряний на живому вікні:

            canvas h=771  inner h=69  req=965  scrollregion=1518x69
            card 0: h=63   card 1: h=1   card 2: h=1 … card 7: h=1

        Тобто всі картки стискались до 1 px (повідомлення «злипались» в
        одну смугу), а нижче лишалась величезна порожнеча: область
        прокрутки (69 px) була менша за полотно (771 px).

        Тепер висоту елемента дає сама Tk — за ``reqheight`` вмісту. Вона
        росте разом із картками й зменшується після ``destroy()``, а
        ``bbox("all")`` завжди дорівнює реальному вмісту.
        """
        try:
            self.inner.update_idletasks()
        except tk.TclError:
            return
        self._update_scrollregion()

    def _update_scrollregion(self) -> None:
        try:
            bbox = self.canvas.bbox("all")
            if bbox is None:
                self.canvas.configure(scrollregion=(0, 0, 0, 0))
                return
            self.canvas.configure(scrollregion=bbox)
        except tk.TclError:
            return

    def sync_soon(self) -> None:
        """Перерахувати область прокрутки, щойно Tk відпочине.

        Публічний вхід для тих, хто додає вміст: ``<Configure>`` на
        ``inner`` приходить не завжди (наприклад, коли вміст змінив лише
        ВИМОГУ за висотою, а фактичний розмір віджета ще не змінився).
        """
        self._on_inner_configure()

    def content_width(self, available: int) -> int:
        """Ширина вмісту для заданої ширини полотна (з урахуванням межі)."""
        width = max(0, int(available) - 2 * self.gutter)
        if self.max_content_width > 0:
            width = min(width, self.max_content_width)
        return max(0, width)

    def _on_canvas_configure(self, event) -> None:
        width = self.content_width(event.width)
        if self.max_content_width > 0:
            x = max(0, (event.width - width) // 2)
            self.canvas.coords(self._window, x, 0)
            self.canvas.itemconfigure(self._window, width=width)
        else:
            self.canvas.coords(self._window, 0, 0)
            self.canvas.itemconfigure(self._window, width=event.width)

    def _on_scroll(self, first: str, last: str) -> None:
        if self.hide_scrollbar_when_needed:
            hidden = float(first) <= 0.0 and float(last) >= 1.0
            shown = bool(self.scroll.winfo_manager())
            if hidden and shown:
                self.scroll.grid_remove()
            elif not hidden and not shown:
                self.scroll.grid()
            # Canvas <Configure> handles the resulting width change.
        self.scroll.set(first, last)

    def clear(self) -> None:
        for child in self.inner.winfo_children():
            child.destroy()
        self.sync_scrollregion()

    def scroll_to_end(self) -> None:
        try:
            self.sync_scrollregion()
            self.canvas.update_idletasks()
            self.canvas.yview_moveto(1.0)
        except tk.TclError:
            pass


# ─────────────────────────────────────────────────────────────────────────────
# Меню
# ─────────────────────────────────────────────────────────────────────────────

_ACTIVE_CONTEXT_MENU: Optional[tk.Toplevel] = None


def context_menu_open() -> bool:
    try:
        return bool(_ACTIVE_CONTEXT_MENU is not None
                    and _ACTIVE_CONTEXT_MENU.winfo_exists()
                    and _ACTIVE_CONTEXT_MENU.winfo_ismapped())
    except tk.TclError:
        return False


def close_context_menu() -> None:
    global _ACTIVE_CONTEXT_MENU
    menu, _ACTIVE_CONTEXT_MENU = _ACTIVE_CONTEXT_MENU, None
    if menu is not None:
        try:
            menu.destroy()
        except tk.TclError:
            pass

def context_menu(master: tk.Misc, items: Iterable[tuple[str, Optional[Callable[[], None]]]],
                 event, *, shortcuts=None) -> None:
    """Shared non-grabbing context menu. None means disabled or a separator."""
    items = list(items)
    shortcut_labels = shortcuts or {}
    try:
        from . import i18n as _i18n_cm
        items = [(_i18n_cm.translate_text(lbl) if isinstance(lbl, str) and lbl else lbl,
                  cb, shortcut_labels.get(lbl, "")) for lbl, cb in items]
    except Exception:
        items = [(lbl, cb, shortcut_labels.get(lbl, "")) for lbl, cb in items]
    global _ACTIVE_CONTEXT_MENU
    close_context_menu()

    top = master.winfo_toplevel()
    # Capture focus BEFORE mapping the popup: Windows can activate the
    # overrideredirect window as soon as it is shown.
    try:
        focus = top.focus_get()
        if focus is None or focus.winfo_toplevel() is not top:
            focus = master
    except (tk.TclError, KeyError):
        focus = master
    if isinstance(master, (tk.Text, tk.Entry, ttk.Entry)):
        focus = master
    win = tk.Toplevel(top)
    win.withdraw()
    win.wm_overrideredirect(True)
    win.transient(top)
    register_popover(win)
    win.configure(bg=theme.BORDER_SOFT)
    _ACTIVE_CONTEXT_MENU = win

    viewport = tk.Frame(win, bg=theme.BG_ELEVATED)
    viewport.pack(padx=1, pady=1, fill="both", expand=True)
    canvas = tk.Canvas(viewport, bg=theme.BG_ELEVATED, bd=0,
                       highlightthickness=0, takefocus=0)
    canvas.pack(side="left", fill="both", expand=True)
    scrollbar = ttk.Scrollbar(viewport, orient="vertical", command=canvas.yview)
    canvas.configure(yscrollcommand=scrollbar.set)
    box = tk.Frame(canvas, bg=theme.BG_ELEVATED, padx=4, pady=4)
    content_id = canvas.create_window((0, 0), window=box, anchor="nw")
    max_width = max(100, min(680, win.winfo_screenwidth() - 60))

    rows = []
    selection = [-1]
    bindings = []
    key_bindings = []
    # Tcl interprets tags starting with "." as widget paths, not class
    # binding names. Use a unique non-path tag instead.
    key_tag = f"BlackChpokMenuKeys_{id(win)}"
    key_owner = top._root()
    focus_job = None
    def _forget(event):
        global _ACTIVE_CONTEXT_MENU
        if event.widget is not win:
            return
        if _ACTIVE_CONTEXT_MENU is win:
            _ACTIVE_CONTEXT_MENU = None
        if focus_job is not None:
            try:
                top.after_cancel(focus_job)
            except tk.TclError:
                pass
        for sequence, binding in bindings:
            try:
                top.unbind(sequence, binding)
            except tk.TclError:
                pass
        bindings.clear()
        if focus is not None:
            try:
                focus.bindtags(tuple(tag for tag in focus.bindtags() if tag != key_tag))
            except tk.TclError:
                pass
        for sequence, binding in key_bindings:
            try:
                key_owner.unbind_class(key_tag, sequence)
                key_owner.deletecommand(binding)
            except tk.TclError:
                pass
        key_bindings.clear()
    win.bind("<Destroy>", _forget, add="+")

    def _restore_focus():
        try:
            if focus.winfo_exists() and focus.winfo_viewable():
                focus.focus_force()
        except tk.TclError:
            pass

    def _close_menu(_ev=None, *, restore=True):
        try:
            win.destroy()
        except tk.TclError:
            pass
        if restore:
            _restore_focus()
        return "break"

    def _outside(_event):
        _close_menu(restore=False)
        # The original widget must still receive its click.
        return None

    for label, command, shortcut in items:
        if command is None:
            lbl_s = str(label or "").strip()
            if lbl_s:
                tk.Label(box, text=lbl_s, bg=theme.BG_ELEVATED, fg=theme.FG_FAINT,
                         font=theme.font(8, "bold"), anchor="w", padx=12, pady=3,
                         wraplength=max_width - 40, justify="left").pack(fill="x")
            else:
                tk.Frame(box, bg=theme.BORDER_SOFT, height=1).pack(fill="x", padx=6, pady=4)
            continue
        lbl_txt = str(label).lstrip()
        if shortcut:
            lbl_txt += "     " + shortcut
        gname, rest_txt = icons.resolve_glyph(lbl_txt)
        if not gname and lbl_txt:
            ch0 = lbl_txt[0]
            if ch0 in icons.GLYPH_MAP:
                gname, rest_txt = icons.GLYPH_MAP[ch0], lbl_txt[1:].lstrip()
        if gname:
            is_light_bg = str(theme.BG_ELEVATED).lower().startswith(("#f", "#e", "#d", "#c"))
            icon_col = "#1E293B" if is_light_bg else theme.FG
            vec_img = icons.get_icon(gname, color=icon_col, size=16, master=box)
            row = tk.Label(
                box, text=("  " + rest_txt if rest_txt else ""), image=vec_img, compound="left",
                bg=theme.BG_ELEVATED, fg=theme.FG, font=theme.font(10),
                anchor="w", padx=12, pady=5, cursor="hand2"
            )
            row._vec_img_ref = vec_img
            row._vec_locked = True
        else:
            row = tk.Label(
                box, text=lbl_txt, bg=theme.BG_ELEVATED, fg=theme.FG,
                font=theme.font(10), anchor="w", padx=12, pady=5, cursor="hand2"
            )
        row.configure(wraplength=max_width - 48, justify="left")
        is_active_item = str(label).lstrip().startswith("\u2713")
        base_bg = theme.BG_ACTIVE if is_active_item else theme.BG_ELEVATED
        base_fg = theme.ACCENT if is_active_item else theme.FG
        if is_active_item:
            row.configure(bg=base_bg, fg=base_fg, font=theme.font(10, "bold"))
        row.pack(fill="x", pady=1)
        row.bind("<Enter>", lambda _e, r=row: r.configure(bg=theme.BG_HOVER, fg=theme.FG_BRIGHT))
        row.bind("<Leave>", lambda _e, r=row, bbg=base_bg, bfg=base_fg: r.configure(bg=bbg, fg=bfg))
        def _invoke(_e=None, fn=command):
            _close_menu()
            fn()
            return "break"
        rows.append((row, _invoke, base_bg, base_fg))
        row.configure(takefocus=True)
        row.bind("<ButtonRelease-1>", _invoke)
        row.bind("<Return>", _invoke)
        row.bind("<space>", _invoke)

    win.update_idletasks()
    content_width = min(max_width, max(120, box.winfo_reqwidth()))
    canvas.itemconfigure(content_id, width=content_width)
    win.update_idletasks()
    content_height = box.winfo_reqheight()
    visible_height = min(content_height, max(100, win.winfo_screenheight() - 100))
    canvas.configure(width=content_width, height=visible_height,
                     scrollregion=(0, 0, content_width, content_height),
                     yscrollincrement=20)
    if content_height > visible_height:
        scrollbar.pack(side="right", fill="y")
    win.update_idletasks()
    mw, mh = win.winfo_reqwidth(), win.winfo_reqheight()
    x, y = clamp_to_screen(win, getattr(event, "x_root", 100),
                           getattr(event, "y_root", 60), mw, mh)
    win.wm_geometry(f"+{x}+{y}")

    def scroll_wheel(event):
        step = ScrollFrame._wheel_step(event)
        if step:
            canvas.yview_scroll(step * 3, "units")
        return "break"

    for sequence in ("<MouseWheel>", "<Button-4>", "<Button-5>"):
        win.bind(sequence, scroll_wheel, add="+")
    win._menu_canvas = canvas

    def move(step):
        if not rows:
            return "break"
        old = selection[0]
        if old >= 0:
            row, _, bg, fg = rows[old]
            row.configure(bg=bg, fg=fg)
        selection[0] = (old + step) % len(rows) if old >= 0 else (0 if step > 0 else len(rows)-1)
        row, _, _, _ = rows[selection[0]]
        row.configure(bg=theme.BG_ACTIVE, fg=theme.FG_BRIGHT)
        # Keyboard navigation must reveal even the final item in a long menu.
        top_y = canvas.canvasy(0)
        bottom_y = top_y + canvas.winfo_height()
        row_y = row.winfo_y()
        if row_y < top_y:
            canvas.yview_moveto(row_y / max(1, content_height))
        elif row_y + row.winfo_height() > bottom_y:
            canvas.yview_moveto(max(0, row_y + row.winfo_height()
                                    - canvas.winfo_height() + 20) / max(1, content_height))
        return "break"

    def choose(_event=None):
        if selection[0] >= 0:
            return rows[selection[0]][1]()
        return "break"

    # Install the key route before mapping the popup, not after the
    # window manager has had a chance to change focus.
    focus.bindtags((key_tag, *focus.bindtags()))
    for sequence, callback in (("<Escape>", _close_menu),
                               ("<Up>", lambda e: move(-1)),
                               ("<Down>", lambda e: move(1)),
                               ("<Return>", choose)):
        binding = key_owner.bind_class(key_tag, sequence, callback)
        if binding:
            key_bindings.append((sequence, binding))
        win.bind(sequence, callback)

    def bind_outside():
        nonlocal focus_job
        focus_job = None
        if not win.winfo_exists():
            return
        for sequence in ("<ButtonPress-1>", "<ButtonPress-3>"):
            binding = top.bind(sequence, _outside, add="+")
            if binding:
                bindings.append((sequence, binding))
        # Mapping a popup may activate it on Windows. Return focus to
        # the original field after mapping has completed.
        win.lift()
        _restore_focus()

    win.deiconify()
    win.update_idletasks()
    win.lift()
    _restore_focus()
    focus_job = top.after_idle(bind_outside)
    # Exposed only for deterministic interaction tests.
    win._menu_move = move
    win._menu_choose = choose


def _selection(widget) -> str:
    """Виділений текст віджета (порожній рядок, якщо виділення немає)."""
    try:
        if isinstance(widget, tk.Text):
            return widget.get("sel.first", "sel.last")
        if isinstance(widget, (tk.Entry, ttk.Entry)):
            return widget.get()[widget.index("sel.first"):widget.index("sel.last")]
        return str(widget.selection_get() or "")
    except Exception:                            # noqa: BLE001 - немає виділення
        return ""


def _replace_selection(widget, text: str) -> bool:
    """Вставити текст, замінивши виділення (для Entry і Text)."""
    try:
        if str(widget.cget("state")) in ("disabled", "readonly"):
            return False
        if isinstance(widget, tk.Text):
            widget.edit_separator()
            if widget.tag_ranges("sel"):
                start = widget.index("sel.first")
                widget.mark_set("insert", start)
                widget.replace(start, "sel.last", text)
            else:
                widget.insert("insert", text)
            widget.edit_separator()
            widget.see("insert")
        elif widget.selection_present():
            start = widget.index("sel.first")
            widget.delete(start, "sel.last")
            widget.insert(start, text)
            widget.icursor(start + len(text))
        else:
            widget.insert("insert", text)
        return True
    except (AttributeError, tk.TclError):
        return False


def clipboard_copy(widget) -> str:
    """Скопіювати виділення у буфер. Повертає скопійоване."""
    text = _selection(widget)
    if not text:
        return ""
    try:
        widget.clipboard_clear()
        widget.clipboard_append(text)
    except Exception:                            # noqa: BLE001 - буфер недоступний
        return ""
    return text


def clipboard_cut(widget) -> str:
    """Вирізати виділення у буфер (лише для редагованих віджетів)."""
    text = clipboard_copy(widget)
    if not text:
        return ""
    try:
        widget.delete("sel.first", "sel.last")
    except Exception:                            # noqa: BLE001
        pass
    return text


def clipboard_paste(widget) -> bool:
    """Вставити з буфера у позицію курсора. ``False`` — буфер порожній.

    Для віджетів, прив'язаних як «лише читання» (:func:`attach_edit_actions`
    з ``readonly=True``), вставка НЕ виконується: інакше поле, яке мало
    лишатись незмінним, тихо дописувало текст.
    """
    if getattr(widget, "_bchpok_readonly", False):
        return False
    try:
        text = str(widget.clipboard_get() or "")
    except Exception:                            # noqa: BLE001 - буфер порожній
        return False
    if not text:
        return False
    return _replace_selection(widget, text)


def clipboard_select_all(widget) -> None:
    """Виділити весь вміст поля."""
    try:
        widget.selection_range(0, "end")
        widget.icursor("end")
    except Exception:                            # noqa: BLE001 - Text не має selection_range
        try:
            widget.tag_add("sel", "1.0", "end-1c")
            widget.mark_set("insert", "end-1c")
        except Exception:                        # noqa: BLE001
            pass


#: Фізичні коди клавіш (Windows virtual-key codes) для Ctrl+C/X/V/A.
#:
#: Навіщо коди, а не літери. У Tk прив'язка ``<Control-v>`` звіряє СИМВОЛ,
#: який дає клавіша в поточній розкладці. На українській розкладці клавіша
#: «V» дає «і» (U+0456), символ не збігається з ``v`` — і ``<<Paste>>`` не
#: виникає взагалі. Тобто Ctrl+V мовчки не працював у ВСЬОМУ застосунку
#: (перевірено на живому вікні: подія приходить із keysym ``??`` і code 86).
#: Фізичний код клавіші однаковий у будь-якій розкладці, тому він надійний.
_CLIPBOARD_KEYCODES = {
    65: clipboard_select_all,                   # A
    67: clipboard_copy,                         # C
    86: clipboard_paste,                        # V
    88: clipboard_cut,                          # X
}

#: Латинські символи, які Tk обробляє сам. Якщо keysym збігається — вбудована
#: обробка вже спрацювала, і власна дія дала б подвійну вставку.
CLIPBOARD_KEYSYMS = {
    "a": clipboard_select_all, "A": clipboard_select_all,
    "c": clipboard_copy, "C": clipboard_copy,
    "v": clipboard_paste, "V": clipboard_paste,
    "x": clipboard_cut, "X": clipboard_cut,
}

#: Віджети, у яких дії буфера мають сенс.
TEXT_WIDGETS = (tk.Entry, tk.Text, ttk.Entry, ttk.Combobox, ttk.Spinbox,
                tk.Spinbox)


def is_text_widget(widget) -> bool:
    """Чи це поле введення або текстова область."""
    return isinstance(widget, TEXT_WIDGETS)


def clipboard_action_for(event, *, readonly: bool = False):
    """Дія буфера для натиснутого Ctrl+C/X/V/A (або ``None``).

    Спільна логіка і для поля, і для застосунку: розбирає модифікатори,
    відсіює Ctrl+Alt (це команди IDE), повертає саму функцію дії.
    """
    try:
        state = int(getattr(event, "state", 0) or 0)
    except (TypeError, ValueError):
        return None
    # Control обов'язковий; Ctrl+Alt — це вже команда IDE, не буфер.
    # Біти Tk на Windows: 0x1 Shift, 0x4 Control, 0x8 NumLock (стоїть
    # завжди, до буфера не стосується), 0x20000 Alt.
    if not state & 0x0004:
        return None
    if state & 0x20000:
        return None
    # Спершу символ: якщо Tk його впізнав, вбудований механізм уже працює.
    action = CLIPBOARD_KEYSYMS.get(str(getattr(event, "keysym", "") or ""))
    if action is not None:
        return None
    try:
        keycode = int(getattr(event, "keycode", 0) or 0)
    except (TypeError, ValueError):
        return None
    action = _CLIPBOARD_KEYCODES.get(keycode)
    if action is None:
        return None
    if readonly and action is not clipboard_copy and action is not clipboard_select_all:
        return None
    return action


def _clipboard_event_handler(event, *, readonly: bool = False):
    """Виконати дію буфера для події; ``"break"`` — подію поглинуто."""
    if not is_text_widget(getattr(event, "widget", None)):
        return None
    action = clipboard_action_for(event, readonly=readonly)
    if action is None:
        return None
    try:
        action(event.widget)
    except Exception:                            # noqa: BLE001 - поле може бути закрите
        return None
    return "break"


def install_clipboard_fallback(root: tk.Misc) -> None:
    """Зробити Ctrl+C/X/V/A робочими за будь-якої розкладки клавіатури.

    Ставиться один раз на головне вікно. Спрацьовує ЛИШЕ тоді, коли Tk не
    впізнав символ (тобто на нелатинській розкладці), тому подвійної
    вставки на англійській розкладці немає.

    ``"break"`` НЕ повертаємо: на ``bind_all`` він глушить інші глобальні
    обробники (зокрема скидання таймера простою). Дублювання від цього не
    виникає — вбудовані прив'язки Tk на нелатинській розкладці не
    спрацьовують зовсім.
    """
    def on_control_key(event):
        _clipboard_event_handler(event)
        return None

    try:
        root.bind_all("<Control-KeyPress>", on_control_key, add="+")
    except tk.TclError:
        pass


def attach_edit_actions(widget, *, readonly: bool = False) -> None:
    """Підключити Ctrl+C/X/V/A і праве меню до поля введення.

    ``readonly=True`` для полів, де редагування заборонене: лишаються
    лише «Копіювати» й «Виділити все».
    """
    try:
        widget._bchpok_readonly = bool(readonly)     # type: ignore[attr-defined]
    except Exception:                            # noqa: BLE001 - буває read-only віджет
        pass
    # Прив'язка за фізичним кодом: працює й на українській розкладці, де
    # <Control-v> не спрацьовує (символ «і» замість «v»).
    widget.bind("<Control-KeyPress>",
                lambda event: _clipboard_event_handler(event, readonly=readonly))
    widget.bind("<Control-v>", lambda _e=None: (clipboard_paste(widget), "break")[1])
    widget.bind("<Control-V>", lambda _e=None: (clipboard_paste(widget), "break")[1])
    widget.bind("<Shift-Insert>", lambda _e=None: (clipboard_paste(widget), "break")[1])
    widget.bind("<Control-c>", lambda _e=None: (clipboard_copy(widget), "break")[1])
    widget.bind("<Control-C>", lambda _e=None: (clipboard_copy(widget), "break")[1])
    widget.bind("<Control-a>", lambda _e=None: (clipboard_select_all(widget), "break")[1])
    widget.bind("<Control-A>", lambda _e=None: (clipboard_select_all(widget), "break")[1])
    if not readonly:
        widget.bind("<Control-x>", lambda _e=None: (clipboard_cut(widget), "break")[1])
        widget.bind("<Control-X>", lambda _e=None: (clipboard_cut(widget), "break")[1])

    def show_menu(event):
        items: list[tuple[str, Optional[Callable[[], None]]]] = [
            ("Копіювати", lambda: clipboard_copy(widget)),
        ]
        if not readonly:
            items = [
                ("Вирізати", lambda: clipboard_cut(widget)),
                ("Копіювати", lambda: clipboard_copy(widget)),
                ("Вставити", lambda: clipboard_paste(widget)),
            ]
        items.append(("Виділити все", lambda: clipboard_select_all(widget)))
        context_menu(widget, items, event, shortcuts={
            "Вирізати": "Ctrl+X", "Копіювати": "Ctrl+C",
            "Вставити": "Ctrl+V", "Виділити все": "Ctrl+A"})
        return "break"

    widget.bind("<Button-3>", show_menu)
    widget.bind("<Shift-F10>", lambda e: show_menu(type("MenuPoint", (), {
        "x_root": widget.winfo_rootx() + 12, "y_root": widget.winfo_rooty() + 18})()))


def apply_native_caption(window: tk.Misc) -> bool:
    """Apply the current palette when Windows DWM supports caption colours."""
    if sys.platform != "win32":
        return False
    try:
        import ctypes
        from ctypes import wintypes

        root_handle = ctypes.windll.user32.GetAncestor
        root_handle.argtypes = (wintypes.HWND, wintypes.UINT)
        root_handle.restype = wintypes.HWND
        handle = root_handle(window.winfo_id(), 2)  # GA_ROOT, the native Tk wrapper
        if not handle:
            return False

        set_attribute = ctypes.windll.dwmapi.DwmSetWindowAttribute
        set_attribute.argtypes = (wintypes.HWND, wintypes.DWORD, ctypes.c_void_p, wintypes.DWORD)
        set_attribute.restype = ctypes.c_long
        background = wintypes.DWORD(int.from_bytes(bytes.fromhex(theme.BG_ALT[1:]), "little"))
        foreground = wintypes.DWORD(int.from_bytes(bytes.fromhex(theme.FG_BRIGHT[1:]), "little"))
        dark = wintypes.BOOL(theme.current_mode() == "dark")
        set_attribute(handle, 20, ctypes.byref(dark), ctypes.sizeof(dark))
        caption_ok = set_attribute(handle, 35, ctypes.byref(background), ctypes.sizeof(background)) == 0
        text_ok = set_attribute(handle, 36, ctypes.byref(foreground), ctypes.sizeof(foreground)) == 0
        return caption_ok and text_ok
    except (AttributeError, OSError, tk.TclError):
        return False


def clamp_to_screen(window: tk.Misc, x: float, y: float,
                    width: int, height: int, *, margin: int = 8) -> tuple[int, int]:
    """Вписати позицію вікна в межі екрана.

    Вікна IDE (налаштування, вибір моделі, майстер) раніше ставились за
    координатами батьківського вікна без перевірки меж. Якщо головне вікно
    стоїть біля краю екрана або на другому моніторі, діалог виїжджав за
    екран — кнопки ставали недосяжними, а інтерфейс «зависав» на очікуванні.
    Повертає безпечні ``(x, y)``.
    """
    try:
        screen_w = window.winfo_screenwidth()
        screen_h = window.winfo_screenheight()
    except tk.TclError:
        return int(max(0, x)), int(max(0, y))
    # Тримаємо вікно цілком на екрані, лишаючи невеликий відступ.
    max_x = max(0, screen_w - int(width) - margin)
    max_y = max(0, screen_h - int(height) - margin)
    safe_x = int(max(margin, min(float(x), max_x)))
    safe_y = int(max(margin, min(float(y), max_y)))
    return safe_x, safe_y


def place_window(window: tk.Misc, *, width: int = 0, height: int = 0,
                 anchor: Optional[tk.Misc] = None, above: bool = False,
                 center_on: Optional[tk.Misc] = None) -> None:
    """Розмістити вікно так, щоб воно гарантовано було в межах екрана.

    Три режими (у порядку пріоритету):

    * ``anchor`` — біля віджета-якоря (вище або нижче нього);
    * ``center_on`` — по центру батьківського вікна;
    * без параметрів — по центру екрана.

    Розміри ``width``/``height`` беруться з ``winfo_req*``, якщо не задані.
    """
    try:
        window.update_idletasks()
        width = int(width or window.winfo_reqwidth())
        height = int(height or window.winfo_reqheight())
        if anchor is not None and anchor.winfo_exists():
            ax, ay = anchor.winfo_rootx(), anchor.winfo_rooty()
            aw, ah = anchor.winfo_width(), anchor.winfo_height()
            x = ax
            y = ay - height - 8 if above else ay + ah + 8
            screen_h = window.winfo_screenheight()
            if y < 20 or y + height > screen_h - 8:
                y = ay + ah + 8 if above else ay - height - 8
        elif center_on is not None and center_on.winfo_exists():
            parent = center_on.winfo_toplevel()
            x = parent.winfo_rootx() + max(0, (parent.winfo_width() - width) // 2)
            y = parent.winfo_rooty() + max(0, (parent.winfo_height() - height) // 3)
        else:
            x = (window.winfo_screenwidth() - width) // 2
            y = (window.winfo_screenheight() - height) // 2
        safe_x, safe_y = clamp_to_screen(window, x, y, width, height)
        window.geometry(f"{width}x{height}+{safe_x}+{safe_y}")
    except tk.TclError:
        return


def remember_window(window: tk.Misc, key: str, *, default_zoomed: bool = False) -> None:
    """Persist a real window's position/size without moving popovers.

    Each window has an independent stable key. A normal rectangle survives
    maximize/minimize; configure events are debounced and the last valid
    rectangle is flushed on destruction.
    """
    from . import layout

    if getattr(window, "_window_memory_key", None):
        return
    window._window_memory_key = key
    path = layout.layout_path().with_name("windows.json")
    saved = layout.load(path)
    geometry = saved.get_text(key)
    try:
        min_w, min_h = window.minsize()
        restored = layout.safe_geometry(geometry, window.winfo_screenwidth(),
                                        window.winfo_screenheight(), min_w, min_h)
        if restored:
            window.geometry(restored)
        if saved.is_visible(key + ".zoomed", default_zoomed):
            try:
                window.state("zoomed")
            except tk.TclError:
                pass
    except tk.TclError:
        pass
    cache = {"geometry": restored if 'restored' in locals() else "", "zoomed": False}
    pending = [None]

    def flush():
        pending[0] = None
        if not cache["geometry"] and not cache["zoomed"]:
            return
        state = layout.load(path)
        if cache["geometry"]:
            state.set_text(key, cache["geometry"])
        state.set_visible(key + ".zoomed", cache["zoomed"])
        layout.save(state, path)

    def capture(event=None):
        if event is not None and event.widget is not window:
            return
        try:
            state = window.state()
            if state not in ("normal", "zoomed") or not window.winfo_ismapped():
                return
            cache["zoomed"] = state == "zoomed"
            if state == "normal" and window.winfo_width() > 1 and window.winfo_height() > 1:
                cache["geometry"] = window.geometry()
            if pending[0] is not None:
                window.after_cancel(pending[0])
            pending[0] = window.after(350, flush)
        except tk.TclError:
            return

    def closed(event):
        if event.widget is not window:
            return
        if pending[0] is not None:
            try:
                window.after_cancel(pending[0])
            except tk.TclError:
                pass
        flush()

    window.bind("<Configure>", capture, add="+")
    window.bind("<Map>", capture, add="+")
    window.bind("<Destroy>", closed, add="+")
    window.after_idle(capture)


# ─────────────────────────────────────────────────────────────────────────────
# Модальні вікна
# ─────────────────────────────────────────────────────────────────────────────

#: Вікно, яке зараз тримає введення (``grab``). Лише одне за раз.
_ACTIVE_MODAL: Optional[tk.Misc] = None


def acquire_modal(window: tk.Misc) -> bool:
    """Acquire input only for a visible, explicitly modal dialog."""
    global _ACTIVE_MODAL
    existing = active_modal()
    if existing is not None and existing is not window:
        return False
    try:
        window.update_idletasks()
        if not window.winfo_viewable():
            return False
        current = window.grab_current()
        if current is not None and current is not window:
            return False
        window.grab_set()
    except tk.TclError:
        return False
    _ACTIVE_MODAL = window

    def ended(event):
        # Toplevel bindtags also receive events from child controls.
        if event.widget is window:
            release_modal(window)

    window.bind("<Destroy>", ended, add="+")
    window.bind("<Unmap>", ended, add="+")
    return True


def release_modal(window: tk.Misc) -> None:
    """Release only this window's own grab, not another active dialog."""
    global _ACTIVE_MODAL
    if _ACTIVE_MODAL is window:
        _ACTIVE_MODAL = None
    try:
        if window.grab_current() is window:
            window.grab_release()
    except (tk.TclError, KeyError):
        pass


def active_modal() -> Optional[tk.Misc]:
    """Return an actual visible grab owner, never a stale hidden dialog."""
    global _ACTIVE_MODAL
    window = _ACTIVE_MODAL
    if window is None:
        return None
    try:
        if window.winfo_exists() and window.winfo_viewable() and window.grab_current() is window:
            return window
    except (tk.TclError, KeyError):
        pass
    release_modal(window)
    return None


def recover_hidden_grab(root: tk.Misc) -> bool:
    """Recover input only from an unmapped Toplevel; preserve live dialogs."""
    try:
        owner = root.grab_current()
        if isinstance(owner, tk.Toplevel) and not owner.winfo_viewable():
            release_modal(owner)
            return True
    except (tk.TclError, KeyError):
        pass
    return False


def lift_modal(window: tk.Misc) -> None:
    """Підняти модальне вікно поверх решти (не захоплюючи введення)."""
    try:
        window.deiconify()
        window.lift()
        window.focus_force()
    except tk.TclError:
        pass


# ─────────────────────────────────────────────────────────────────────────────
# Спливні вікна (попапи)
# ─────────────────────────────────────────────────────────────────────────────

#: Зареєстровані спливні вікна: картки моделі, режимів, контексту, меню.
_POPOVERS: list = []


def cancel_after(widget: tk.Misc, *names: str) -> int:
    """Скасувати збережені ``after``-таймери віджета. Повертає кількість.

    Навіщо помічник. Панелі ставлять повторювані ``after(120, self._pump)``
    і зберігають id у власних полях (``_after``, ``_drain_job``,
    ``_poll_job``…). Назви полів різні, і при закритті вікна їх легко
    пропустити: тоді запланований виклик лишається в Tcl, його команда
    зникає разом із віджетом — і Tk друкує «invalid command name
    ..._pump», а закриття застосунку падає з «application has been
    destroyed».

    Виклик::

        cancel_after(panel, "_after")            # одне поле
        cancel_after(panel)                       # усі відомі назви

    Збій одного скасування не заважає решті.
    """
    #: Назви полів, у яких панелі тримають id таймера.
    default = (
        "_after", "_timer_job", "_drain_job", "_drain_after", "_poll_after",
        "_poll_job", "_pump_job", "_spin_job", "_search_after",
        "_watcher_after", "_timer_after", "_resize_job", "_sync_after",
        "_reload_after", "_events_after", "_probe_after",
        # Панелі власного рушія й пам'яті: постійний тік і черга оновлень.
        "_live_after",
    )
    cancelled = 0
    for name in (names or default):
        job = getattr(widget, name, None)
        if not job:
            continue
        try:
            widget.after_cancel(job)
            cancelled += 1
        except (tk.TclError, ValueError):
            pass
        try:
            setattr(widget, name, None)
        except Exception:  # noqa: BLE001 - поле могло бути властивістю
            pass
    return cancelled


def register_popover(window: tk.Misc) -> None:
    """Запам'ятати спливне вікно, щоб його можна було закрити гуртом."""
    try:
        if window not in _POPOVERS:
            _POPOVERS.append(window)

        # Подія <Destroy> приходить і від ДОЧІРНІХ віджетів (кожен Label,
        # Frame усередині картки), тож без перевірки ``event.widget is
        # window`` картка вилучала себе з реєстру одразу після побудови —
        # і модальні діалоги більше її не закривали.
        def on_destroy(event) -> None:
            if getattr(event, "widget", None) is window:
                unregister_popover(window)

        window.bind("<Destroy>", on_destroy, add="+")
    except tk.TclError:
        pass


def unregister_popover(window: tk.Misc) -> None:
    """Прибрати вікно з реєстру спливних."""
    try:
        _POPOVERS.remove(window)
    except ValueError:
        pass


def is_popover_widget(widget) -> bool:
    """Чи належить віджет зареєстрованому спливному вікну.

    Потрібно, щоб відрізнити «фокус пішов у нашу картку» (нормально) від
    «фокус пішов в інше вікно» (тоді картку треба закрити).
    """
    node = widget
    depth = 0
    while node is not None and depth < 12:
        if node in _POPOVERS:
            return True
        node = getattr(node, "master", None)
        depth += 1
    return False


def close_popovers(*, keep: Optional[tk.Misc] = None) -> int:
    """Закрити всі зареєстровані спливні вікна.

    Навіщо: картка «Модель» має прапорець ``-topmost`` і лишалась поверх
    модального діалогу («Налаштування»). Користувач бачив два вікна
    одночасно й не міг зрозуміти, яке з них активне — інтерфейс виглядав
    завішеним. Повертає кількість закритих.
    """
    closed = 0
    for window in list(_POPOVERS):
        if window is keep:
            continue
        try:
            if not window.winfo_exists():
                unregister_popover(window)
                continue
            closer = getattr(window, "close", None)
            if callable(closer):
                closer()
            else:
                window.withdraw()
            closed += 1
        except (tk.TclError, AttributeError):
            unregister_popover(window)
    return closed


def open_only_modal(window: tk.Misc) -> bool:
    """Підготувати модальне вікно: закрити попапи й захопити введення.

    Один виклик замість трьох кроків у кожному діалозі — так жоден новий
    діалог не забуде прибрати картки під собою.
    """
    close_context_menu()
    close_popovers()
    return acquire_modal(window)


class StatusDot(tk.Label):
    """Кружечок стану: зелений / жовтий / червоний / сірий."""

    STATES = {
        "ok": theme.SUCCESS,
        "busy": theme.WARN,
        "error": theme.ERROR,
        "idle": theme.FG_FAINT,
    }

    def __init__(self, master: tk.Misc, *, bg: str = theme.BG, size: int = 8,
                 state: str = "idle") -> None:
        super().__init__(master, text="●", bg=bg, fg=self.STATES.get(state, theme.FG_FAINT),
                         font=("Segoe UI", size), bd=0, highlightthickness=0)
        self._bg = bg
        self.state = state

    def set_state(self, state: str, tooltip: str = "") -> None:
        self.state = state
        try:
            self.configure(fg=self.STATES.get(state, theme.FG_FAINT))
        except tk.TclError:
            pass
        if tooltip:
            self.text = tooltip


class IconRailButton(tk.Frame):
    """Кнопка рейки навігації: іконка зверху, короткий підпис знизу.

    Панель навігації не має бути «частоколом із символів»: користувач має
    розуміти, куди веде кнопка, не наводячи мишу.
    """

    def __init__(self, master: tk.Misc, icon: str, label: str,
                 command: Optional[Callable[[], None]] = None, *,
                 width: int = theme.RAIL_WIDTH, bg: str = theme.RAIL_BG) -> None:
        super().__init__(master, bg=bg, bd=0, highlightthickness=0, cursor="hand2",
                         width=width)
        self._bg = bg
        self._command = command
        self._active = False
        self.icon_label = tk.Label(self, text=icon, bg=bg, fg=theme.FG_DIM,
                                   font=theme.font(12), bd=0, highlightthickness=0)
        self.icon_label.pack(pady=(6, 0))
        self.text_label = tk.Label(self, text=label, bg=bg, fg=theme.FG_FAINT,
                                   font=theme.font(7), bd=0, highlightthickness=0)
        self.text_label.pack(pady=(1, 6))
        for widget in (self, self.icon_label, self.text_label):
            widget.bind("<Enter>", self._on_enter)
            widget.bind("<Leave>", self._on_leave)
            widget.bind("<Button-1>", self._on_press)
            widget.bind("<ButtonRelease-1>", self._on_release)

    def set_active(self, active: bool) -> None:
        self._active = bool(active)
        self._paint()

    def set_label(self, label: str) -> None:
        try:
            self.text_label.configure(text=label)
        except tk.TclError:
            pass

    def set_command(self, command: Optional[Callable[[], None]]) -> None:
        self._command = command

    def _paint(self, hover: bool = False) -> None:
        if self._active:
            bg, icon_fg, text_fg = theme.BG_ACTIVE, theme.FG_BRIGHT, theme.FG
        elif hover:
            bg, icon_fg, text_fg = theme.BG_HOVER, theme.FG_BRIGHT, theme.FG_DIM
        else:
            bg, icon_fg, text_fg = self._bg, theme.FG_DIM, theme.FG_FAINT
        try:
            self.configure(bg=bg)
            self.icon_label.configure(bg=bg, fg=icon_fg)
            self.text_label.configure(bg=bg, fg=text_fg)
        except tk.TclError:
            pass

    def _on_enter(self, _event=None) -> None:
        self._paint(hover=True)

    def _on_leave(self, _event=None) -> None:
        self._paint()

    def _on_press(self, _event=None) -> None:
        self.configure(bg=theme.BG_HOVER)

    def _on_release(self, _event=None) -> None:
        self._paint(hover=True)
        if self._command is not None:
            self._command()


class Segmented(tk.Frame):
    """Сегментований перемикач (режими, вкладки робочої області)."""

    def __init__(self, master: tk.Misc, items: Iterable[tuple[str, str, Callable[[], None]]] = (),
                 *, bg: str = theme.BG_ALT) -> None:
        super().__init__(master, bg=bg, bd=0, highlightthickness=0)
        self._bg = bg
        self._buttons: dict[str, HoverLabel] = {}
        for key, label, command in items:
            self.add(key, label, command)
        self._current = ""

    def add(self, key: str, label: str, command: Callable[[], None]) -> HoverLabel:
        button = HoverLabel(self, text=label, command=command, bg=self._bg,
                            fg=theme.FG_FAINT, hover_bg=theme.BG_HOVER,
                            active_bg=theme.BG_ACTIVE, active_fg=theme.FG_BRIGHT,
                            font=theme.font(9), padx=10, pady=3, anchor="center")
        button.pack(side="left", padx=(0, 2))
        self._buttons[key] = button
        return button

    def set_label(self, key: str, label: str) -> None:
        button = self._buttons.get(key)
        if button is not None:
            try:
                button.configure(text=label)
            except tk.TclError:
                pass

    def select(self, key: str) -> None:
        self._current = key
        for name, button in self._buttons.items():
            button.set_active(name == key)

    @property
    def current(self) -> str:
        return self._current
