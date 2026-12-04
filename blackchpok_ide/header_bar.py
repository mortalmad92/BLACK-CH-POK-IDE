"""Верхня шапка IDE: логотип, проєкт, агент, модель, запуск, Git, Live Browser.

Задум. Класичне меню (Файл / Правка / Вигляд / Агент / Git / Довідка) нікуди
не зникає — воно лишається доступним із шапки через випадаючі групи, — але
часті дії переїжджають нагору й стають видимими без відкриття меню:

    ┌──────────────────────────────────────────────────────────────────────────┐
    │ ◈ BLACKCHPOK │ my-project ▾ │ ⊕ ▤ ⤓ ↶ ↷ │ ⊟ модель ▾ │ ● сервер │ ▶ ⏹ ⌨ │
    │                                                      │ ⑂ main ▾ │ ⚙ ⋯    │
    └──────────────────────────────────────────────────────────────────────────┘

Шапка нічого не вирішує сама: усі дії приходить ззовні колбеками, а стан
показує те, що їй передали. Це дозволяє тестувати її без справжнього вікна
й тримати логіку в одному місці (``commands.py``).
"""

from __future__ import annotations

import threading
import time

import tkinter as tk
from tkinter import ttk
from typing import Callable, Optional

from . import icons, theme, widgets
from . import i18n, model_caps

#: Висота шапки: один рядок із великими іконками.
#:
#: Текстового рядка меню тут НЕМАЄ: у вікна вже є справжнє нативне меню
#: (``tk.Menu`` у ``main_window._build_menu``) — Файл / Правка / Вигляд /
#: Агент / Git / Довідка. Другий такий самий рядок у шапці лише дублював
#: його й з'їдав 22 px висоти.
HEADER_HEIGHT = 52

#: Ширина, вужче за яку шапка переходить у компактний режим (лишаються
#: логотип, проєкт, агент, запуск і «⋯»).
COMPACT_WIDTH = 1180

#: Ще вужче — ховаються підписи й частина групи (лишаються іконки).
NARROW_WIDTH = 860

# ── Розміри шрифтів шапки ──────────────────────────────────────────────────
#
# Один набір констант замість «9» і «10» розкиданих по коду: саме через це
# збільшити іконки було неможливо без пошуку кожного місця.
UI_FONT = "Segoe UI"
#: Значки дій (＋ ▤ ⤓ ↶ ↷ ▶ ■ ⟳) — великі, бо це основна взаємодія.
ICON_SIZE = 22
#: Підписи меню (Агент, модель, проєкт) — читабельні, не дрібні.
TEXT_SIZE = 12
#: Службові підписи (стан сервера) — трохи менші, але не 8 pt.
SMALL_SIZE = 11


class HeaderBar(tk.Frame):
    """Верхня панель швидкого доступу."""

    def __init__(
        self,
        master: tk.Misc,
        fonts: theme.Theme,
        *,
        on_command: Callable[[str], None],
        on_menu: Callable[[str, tk.Misc], None],
        on_palette: Callable[[], None],
        on_project_menu: Callable[[tk.Misc], None],
        on_model_menu: Callable[[tk.Misc], None],
        on_agent_menu: Callable[[tk.Misc], None],
        on_git_menu: Callable[[tk.Misc], None],
        on_more_menu: Callable[[tk.Misc], None],
        on_status_click: Optional[Callable[[], None]] = None,
    ) -> None:
        super().__init__(master, bg=theme.BG_ALT, height=HEADER_HEIGHT,
                         bd=0, highlightthickness=0)
        self.fonts = fonts
        self._on_command = on_command
        self._on_menu = on_menu
        self._on_palette = on_palette
        self._on_project_menu = on_project_menu
        self._on_model_menu = on_model_menu
        self._on_agent_menu = on_agent_menu
        self._on_git_menu = on_git_menu
        self._on_more_menu = on_more_menu
        #: Клік по великому статусу моделі → самодіагностика.
        self._on_status_click = on_status_click
        self.pack_propagate(False)
        # Один рядок із minsize: без цього grid стискає шапку до вмісту й
        # збільшені іконки обрізаються зверху та знизу.
        self.rowconfigure(0, minsize=HEADER_HEIGHT)
        self.grid_propagate(False)
        self._mode = "wide"
        self._two_rows = False
        self._project = ""
        self._branch = ""
        self._changes = 0
        self._agent = "Агент"
        self._model = "модель не вибрана"
        self._server = ("", "")
        self._buttons: dict[str, widgets.HoverLabel] = {}
        self._labels: dict[str, tk.Label] = {}
        self._hidden: set[str] = set()
        self._build()
        self._neon_bar_canvas = tk.Canvas(self, height=2, bg=theme.BORDER, bd=0, highlightthickness=0)
        self._neon_bar_canvas.place(relx=0, rely=1, relwidth=1, anchor="sw")
        self._neon_bar_pos = 0
        self.bind("<Configure>", self._on_resize, add="+")
        self.after(800, self._refresh_internet_async)

    # ── побудова ───────────────────────────────────────────────────────────
    def _build(self) -> None:
        self.columnconfigure(0, weight=0)   # бренд + проєкт
        self.columnconfigure(1, weight=0)   # файли
        self.columnconfigure(2, weight=0)   # агент / модель / сервер
        self.columnconfigure(3, weight=0)   # запуск
        self.columnconfigure(4, weight=0)   # git
        self.columnconfigure(5, weight=1)   # розтяжка
        self.columnconfigure(6, weight=0)   # праворуч: палітра, налаштування

        # ── бренд + проєкт
        brand = tk.Frame(self, bg=theme.BG_ALT)
        brand.grid(row=0, column=0, sticky="w", padx=(theme.SPACE_SM, theme.SPACE_MD))

        #: Кнопка «☰» — РОЗГОРНУТИ згорнуту бічну панель.
        #:
        #: Показується лише тоді, коли панель прихована (керує вікно через
        #: ``set_reveal_visible``). Раніше згорнуту панель можна було
        #: повернути тільки через меню або ``Ctrl+B``, і користувач бачив
        #: порожній лівий край без жодної підказки.
        self.reveal_btn = widgets.HoverLabel(
            brand, text="☰", command=lambda: self._command("view.sidebar"),
            bg=theme.BG_ALT, fg=theme.FG_DIM, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, ICON_SIZE), padx=8, pady=3)
        widgets.Tip(self.reveal_btn, "Показати бічну панель (Ctrl+B)")
        self._reveal_shown = False

        logo = tk.Label(brand, text="\u25c8", bg=theme.BG_ALT, fg=theme.ACCENT, font=(UI_FONT, ICON_SIZE + 1, "bold"))
        self.logo = logo; self._brand_vec_img = icons.get_icon("brand", color=theme.ACCENT, size=42); logo.configure(image=self._brand_vec_img, text=""); logo.pack(side="left")
        brand_title = tk.Frame(brand, bg=theme.BG_ALT)
        brand_title.pack(side="left", padx=(6, 10))
        tk.Label(brand_title, text="BLACKCHPOK", bg=theme.BG_ALT, fg=theme.FG_BRIGHT, font=(UI_FONT, 12, "bold")).pack(side="left")
        tk.Label(brand_title, text=" IDE", bg=theme.BG_ALT, fg=theme.ACCENT, font=(UI_FONT, 10, "bold")).pack(side="left")
        for ck, ct in (("cat_file", i18n.tr("cat_file")), ("cat_edit", i18n.tr("cat_edit")), ("cat_view", i18n.tr("cat_view")), ("cat_mode", i18n.tr("cat_mode"))):
            cb = widgets.HoverLabel(brand, text=ct, command=lambda k=ck: self._menu(k), bg=theme.BG_ALT, fg=theme.FG, hover_bg=theme.BG_HOVER, hover_fg=theme.FG_BRIGHT, font=(UI_FONT, 9), width=8, padx=4, pady=4)
            cb.pack(side="left", padx=1); self._buttons[ck] = cb

        self.agent_btn = widgets.HoverLabel(
            brand, text="\u25c8 \u0410\u0433\u0435\u043d\u0442 \u25be", command=lambda: self._menu("agent"),
            bg=theme.BG_ALT, fg=theme.FG, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, 9), width=9, padx=4, pady=4)
        self.agent_btn.pack(side="left", padx=(2, 1))
        widgets.Tip(self.agent_btn, "\u0406\u043d\u0441\u0442\u0440\u0443\u043c\u0435\u043d\u0442\u0438 \u0430\u0433\u0435\u043d\u0442\u0430")
        self._buttons["agent"] = self.agent_btn

        self.model_btn = widgets.HoverLabel(
            brand, text="\u229f \u043c\u043e\u0434\u0435\u043b\u044c \u25be", command=lambda: self._menu("model"),
            bg=theme.BG_ALT, fg=theme.FG, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, 9), width=9, padx=4, pady=4)
        self.model_btn.pack(side="left", padx=(1, 4))
        widgets.Tip(self.model_btn, "\u0412\u0438\u0431\u0456\u0440 \u043b\u043e\u043a\u0430\u043b\u044c\u043d\u043e\u0457 \u0447\u0438 \u0445\u043c\u0430\u0440\u043d\u043e\u0457 \u043c\u043e\u0434\u0435\u043b\u0456")
        self._buttons["model"] = self.model_btn

        divider = tk.Frame(self, bg=theme.BORDER, width=1, height=HEADER_HEIGHT - 18)
        divider.grid(row=0, column=0, sticky="e", padx=(0, 0))

        self.project_btn = widgets.HoverLabel(
            brand, text="проєкт не вибрано ▾", command=lambda: self._menu("project"),
            bg=theme.BG_ALT, fg=theme.FG, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, TEXT_SIZE),
            padx=theme.SPACE_SM, pady=3)
        self.project_btn.pack(side="left", padx=(theme.SPACE_MD, 0))
        widgets.Tip(self.project_btn, "Проєкт: відкрити теку, створити нову, останні")
        self._buttons["project"] = self.project_btn

        # ── файли: створити / відкрити / зберегти / скасувати / повторити
        files = tk.Frame(self, bg=theme.BG_ALT)
        # clean-2026: files.grid(row=0, column=1, sticky="w", padx=(6, 6))
        groups = [
            [("file.new", "\uff0b", "New (Ctrl+N)"), ("file.open_dialog", "\u2398", "Open (Ctrl+O)"), ("file.save_all", "\u2913", "Save All (Ctrl+S)"),
             ("side.explorer", "\u25a4", "Files"), ("edit.search_project", "\u2315", "Search (Ctrl+Shift+F)"), ("side.changes", "\u00b1", "Changes (Git)")],
            [("side.rag", "\u25eb", "Knowledge (RAG)"), ("side.skills", "\u2726", "Skills"), ("side.tools", "\u2692", "Tools"),
             ("view.queue", "\u2261", "Queue"), ("view.autonomous", "\u221e", "Autonomous")],
            [("edit.palette", "\u2318", "Command Palette (Ctrl+Shift+P)"), ("view.settings", "\u2699", "Settings (Ctrl+,)")],
        ]
        for gi, grp in enumerate(groups):
            if gi > 0:
                tk.Frame(files, bg=theme.BORDER_SOFT, width=1, height=24).pack(side="left", padx=6, pady=4)
            for key, icon, tip in grp:
                b = widgets.HoverLabel(files, text=icon, command=lambda k=key: self._command(k), bg=theme.BG_ALT, fg=theme.FG, hover_bg=theme.BG_HOVER, hover_fg=theme.FG_BRIGHT, font=(UI_FONT, ICON_SIZE), padx=4, pady=4)
                b.pack(side="left", padx=1); widgets.Tip(b, tip); self._buttons[key] = b

        agent = tk.Frame(self, bg=theme.BG_ALT)
        agent.grid(row=0, column=2, sticky="w", padx=(0, theme.SPACE_MD))

        #: Індикатор режиму, який агент обрав САМ із запиту.
        #:
        #: Стрілки «▾» тут більше немає: пункт не відкриває меню вибору
        #: режиму. Клік веде до панелі можливостей агента (скіли, черга,
        #: автономний режим), а сам режим перемикається автоматично.
        self.server_dot = tk.Label(agent, text="●", bg=theme.BG_ALT,
                                    fg=theme.FG_FAINT, font=(UI_FONT, SMALL_SIZE))
        # clean 2026 header: self.server_dot.pack(side="left", padx=(theme.SPACE_SM, 0))
        self.server_label = tk.Label(agent, text="сервер", bg=theme.BG_ALT,
                                     fg=theme.FG_FAINT, font=(UI_FONT, SMALL_SIZE))
        # compact header
        widgets.Tip(self.server_dot, "Стан локального сервера моделі")
        self._labels["server"] = self.server_label

        # ── ВЕЛИКИЙ статус моделі: «● МОДЕЛЬ ОНЛАЙН / ОФЛАЙН» ─────────────
        #
        # Навіщо окремий великий індикатор. У лозі користувача модель
        # працювала на 8081, а клієнт стукав у 8080 — і в інтерфейсі це
        # виглядало як «модель не працює», без єдиного помітного сигналу,
        # де саме проблема. Тепер стан видно одним поглядом, великими
        # літерами, зеленим або червоним кружечком.
        #
        # ── ЧОМУ СПОЧАТКУ «…», А НЕ «ОФЛАЙН» ─────────────────────────────
        # Початковим значенням стояло «● МОДЕЛЬ ОФЛАЙН» ЧЕРВОНИМ. Це
        # суперечило ``_model_online = None`` нижче («стан ще невідомий») і
        # показувало користувачу червону тривогу в перші секунди запуску —
        # рівно тоді, коли автозапуск ще тільки вантажить модель (3–4 с).
        # На скріншоті це виглядало як «модель не працює» на живій моделі.
        # Тепер початковий стан — сіре «…» (невідомо), а справжній статус
        # ставить перевірка (``_confirm_model_online``).
        self.model_status = tk.Label(
            agent, text="●", bg=theme.BG_ALT, fg=theme.FG_FAINT,
            font=(UI_FONT, 14, "bold"), padx=4, pady=2,
        )
        # hidden_dup: self.model_status.pack(side="left", padx=(theme.SPACE_MD, 0))
        widgets.Tip(self.model_status,
                    "Стан моделі: зелений — сервер відповідає, червоний — ні")
        # Клік по статусу відкриває самодіагностику: користувач бачить не
        # лише «офлайн», а й ПРИЧИНУ (порт, ключ, модель, лог рушія).
        self.model_status.bind("<Button-1>", self._on_model_status_click)
        try:
            self.model_status.configure(cursor="hand2")
        except tk.TclError:
            pass
        self._model_online: Optional[bool] = None

        # ── запуск / термінал / live browser / стоп
        run = tk.Frame(self, bg=theme.BG_ALT)
        run.grid(row=0, column=3, sticky="w", padx=(0, theme.SPACE_MD))
        for key, icon, tip in (
            ("run.start", "▶", "Запустити проєкт"),
            ("run.stop", "⏹", "Зупинити проєкт"),
            ("run.terminal", "⌨", "Термінал (Ctrl+`)"),
            ("run.browser", "🌐", "Live Browser: сайт поруч із кодом"),
        ):
            button = widgets.HoverLabel(
                run, text=icon, command=lambda k=key: self._command(k),
                bg=theme.BG_ALT, fg={"run.start": theme.SUCCESS, "run.stop": theme.ERROR}.get(key, theme.FG_DIM),
                hover_bg=theme.BG_HOVER, hover_fg=theme.FG_BRIGHT,
                font=(UI_FONT, ICON_SIZE), padx=8, pady=3)
            if key != "run.browser":
                button.pack(side="left", padx=1)
            widgets.Tip(button, tip)
            self._buttons[key] = button

        # ── git
        git = tk.Frame(self, bg=theme.BG_ALT)
        self.net_status = widgets.HoverLabel(
            git, text="\u25cf Internet: \u2026", command=self._refresh_internet_async,
            bg=theme.BG_CARD, fg=theme.FG_DIM, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, SMALL_SIZE, "bold"), padx=8, pady=3)
        self.net_status.configure(bg="#161B22", padx=6, pady=2)
        # hidden_dup: self.net_status.pack(side="left", padx=(0, 5))
        widgets.Tip(self.net_status, "Internet ON/OFF (click to check)")
        self.quick_gemini_btn = widgets.HoverLabel(
            git, text="\u2601 Gemini", command=lambda: self._menu("model"),
            bg=theme.BG_CARD, fg=theme.ACCENT, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, SMALL_SIZE, "bold"), padx=8, pady=3)
        self.quick_gemini_btn.configure(bg="#161B22", padx=6, pady=2)
        self.quick_gemini_btn.pack(side="left", padx=(0, 4))
        widgets.Tip(self.quick_gemini_btn, "Gemini cloud tandem: permanently active")
        self.quick_web_btn = widgets.HoverLabel(
            git, text="\U0001f50e Web: ON", command=lambda: self._command("agent.toggle_web"),
            bg=theme.BG_CARD, fg=theme.FG, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, SMALL_SIZE, "bold"), padx=8, pady=3)
        self.quick_web_btn.configure(bg="#161B22", padx=6, pady=2)
        self.quick_web_btn.pack(side="left", padx=(0, 4))
        widgets.Tip(self.quick_web_btn, "Multi-engine web search: permanently active")
        self.quick_hub_btn = widgets.HoverLabel(
            git, text="\U0001f4e6 Hub", command=lambda: self._command("view.model_hub"),
            bg=theme.BG_ALT, fg=theme.FG_DIM, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, SMALL_SIZE), padx=4, pady=4)
        # clean-3.0: hub_btn hidden
        self.pipeline_scheme_lbl = tk.Label(
            git, text="", bg=git.cget("bg"), fg=theme.FG_DIM, font=theme.font(8, "bold"),
        )
        # clean-3.0: pipeline_lbl hidden
        widgets.Tip(self.pipeline_scheme_lbl, "\u041f\u043e\u0442\u043e\u0447\u043d\u0430 \u0441\u0445\u0435\u043c\u0430 \u0440\u043e\u0431\u043e\u0442\u0438 \u0430\u0433\u0435\u043d\u0442\u0430")
        widgets.Tip(self.quick_hub_btn, "Open Model Hub")
        self.git_btn = widgets.HoverLabel(
            git, text="⑂ — ▾", command=lambda: self._menu("git"),
            bg=theme.BG_ALT, fg=theme.FG, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, TEXT_SIZE), padx=theme.SPACE_SM,
            pady=3)
        self.git_btn.pack(side="left")
        widgets.Tip(self.git_btn, "Git: гілка, зміни, commit, синхронізація")
        self._buttons["git"] = self.git_btn

        # ── праворуч: палітра команд, налаштування, «⋯»
        right = tk.Frame(self, bg=theme.BG_ALT)
        git.grid(row=0, column=4, sticky="w", padx=4)
        _spacer = tk.Frame(self, bg=theme.BG_ALT)
        _spacer.grid(row=0, column=5, sticky="ew")
        right.grid(row=0, column=6, sticky="e", padx=(6, 10))
        self._header_groups = brand, run, git, right
        self._header_divider = divider

        def _open_live_network_monitor():
            import threading as _thr
            from . import crypto_ui
            top = self.winfo_toplevel()
            existing = getattr(top, "_chpok_net_mon", None)
            if existing is not None and existing.winfo_exists():
                existing.lift()
                return
            win = tk.Toplevel(top)
            top._chpok_net_mon = win
            win.title("BlackChpok Chain ($CHPOK)  Live Network & Ledger Monitor")
            win.configure(bg=theme.BG)
            win.geometry("980x690")
            win.minsize(800, 580)
            win.transient(top)

            _, header_right = crypto_ui.window_header(
                win, "BlackChpok Chain", "Live network / Ledger telemetry", "network")
            live_status = crypto_ui.status_pill(header_right, "LIVE", kind="neutral")
            live_status.pack(anchor="e")

            grid_f = tk.Frame(win, bg=theme.BG, padx=14, pady=10)
            grid_f.pack(fill="x")
            grid_f.columnconfigure(0, weight=1, uniform="col")
            grid_f.columnconfigure(1, weight=1, uniform="col")

            cards = {}
            for key, title, accent, r, c in [
                ("net", "\U0001f310  P2P \u041c\u0435\u0440\u0435\u0436\u0430 \u0442\u0430 DHT", theme.ACCENT, 0, 0),
                ("chain", "\U0001f9f1  \u0421\u0442\u0430\u043d \u0431\u043b\u043e\u043a\u0447\u0435\u0439\u043d\u0443", theme.SUCCESS, 0, 1),
                ("econ", "\U0001f48e  \u0415\u043c\u0456\u0441\u0456\u044f \u0442\u0430 \u0415\u043a\u043e\u043d\u043e\u043c\u0456\u043a\u0430", theme.PURPLE, 1, 0),
                ("gpu", "\u26a1  \u041b\u043e\u043a\u0430\u043b\u044c\u043d\u0438\u0439 GPU PoI \u0412\u043e\u0440\u043a\u0435\u0440", theme.WARN, 1, 1),
            ]:
                outer, lbl = crypto_ui.metric_card(
                    grid_f, title=title.split("  ", 1)[-1], value="…",
                    accent=accent, icon={"net": "network", "chain": "database",
                                         "econ": "wallet", "gpu": "cpu"}[key],
                    multiline=True)
                outer.grid(row=r, column=c, sticky="nsew", padx=5, pady=5)
                cards[key] = lbl

            peers_outer = tk.Frame(win, bg=theme.BG_CARD, highlightbackground=theme.BG_INPUT, highlightthickness=1)
            peers_outer.pack(fill="both", expand=True, padx=19, pady=(2, 10))
            tk.Frame(peers_outer, bg=theme.ACCENT, height=2).pack(fill="x")
            peers_box = tk.Frame(peers_outer, bg=theme.BG_CARD, padx=12, pady=8)
            peers_box.pack(fill="both", expand=True)

            p_top = tk.Frame(peers_box, bg=theme.BG_CARD)
            p_top.pack(fill="x", pady=(0, 6))
            tk.Label(p_top, text="\U0001f6e1  \u0410\u043a\u0442\u0438\u0432\u043d\u0456 P2P \u0432\u0443\u0437\u043b\u0438 (Zero-IP)", bg=theme.BG_CARD, fg=theme.FG_DIM, font=("Segoe UI", 9, "bold")).pack(side="left")

            p_autoscroll_v = tk.BooleanVar(value=True)
            tk.Checkbutton(p_top, text="\u0410\u0432\u0442\u043e\u043f\u0440\u043e\u043a\u0440\u0443\u0442\u043a\u0430", variable=p_autoscroll_v, bg=theme.BG_CARD, fg=theme.ACCENT, selectcolor=theme.BG_ALT, activebackground=theme.BG_CARD, activeforeground=theme.ACCENT, font=("Segoe UI", 8, "bold")).pack(side="right", padx=(8, 0))

            p_search_v = tk.StringVar()
            p_ent = tk.Entry(p_top, textvariable=p_search_v, width=26, bg=theme.BG, fg=theme.FG_BRIGHT, insertbackground=theme.ACCENT, font=("Segoe UI", 9), relief="flat", highlightbackground=theme.BORDER_SOFT, highlightthickness=1)
            p_ent.pack(side="right", ipady=2)
            tk.Label(p_top, text="\U0001f50d \u041f\u043e\u0448\u0443\u043a:", bg=theme.BG_CARD, fg=theme.FG_DIM, font=("Segoe UI", 8, "bold")).pack(side="right", padx=(0, 5))

            tree_wrap = tk.Frame(peers_box, bg=theme.BG_CARD)
            tree_wrap.pack(fill="both", expand=True)
            p_ysb = ttk.Scrollbar(tree_wrap, orient="vertical")

            p_cols = ("wallet", "bal", "gpu", "seen", "act")
            peers_tree = ttk.Treeview(tree_wrap, columns=p_cols, show="headings", height=6, yscrollcommand=p_ysb.set)
            crypto_ui.configure_table(peers_tree)
            p_ysb.configure(command=peers_tree.yview)
            p_ysb.pack(side="right", fill="y")
            peers_tree.pack(side="left", fill="both", expand=True)

            sort_state = {"col": "bal", "desc": True}
            col_titles = {
                "wallet": "\u0413\u0430\u043c\u0430\u043d\u0435\u0446\u044c \u0432\u0443\u0437\u043b\u0430 (Zero-IP)",
                "bal": "\u0411\u0430\u043b\u0430\u043d\u0441 $CHPOK",
                "gpu": "GPU / \u0412\u043e\u0440\u043a\u0435\u0440",
                "seen": "\u041f\u0456\u043d\u0433",
                "act": "\u0414\u0456\u044f",
            }

            def _sort_by(c_name: str):
                if sort_state["col"] == c_name:
                    sort_state["desc"] = not sort_state["desc"]
                else:
                    sort_state["col"] = c_name
                    sort_state["desc"] = (c_name in ("bal",))
                for k, base_t in col_titles.items():
                    arrow = (" \u25bc" if sort_state["desc"] else " \u25b2") if k == sort_state["col"] else ""
                    peers_tree.heading(k, text=base_t + arrow, command=lambda col_k=k: _sort_by(col_k))

            for k, base_t in col_titles.items():
                peers_tree.heading(k, text=base_t, command=lambda col_k=k: _sort_by(col_k))

            peers_tree.column("wallet", width=270, anchor="w")
            peers_tree.column("bal", width=130, anchor="e")
            peers_tree.column("gpu", width=165, anchor="w")
            peers_tree.column("seen", width=75, anchor="center")
            peers_tree.column("act", width=105, anchor="center")

            def _on_tree_click(ev):
                region = peers_tree.identify("region", ev.x, ev.y)
                if region != "cell":
                    return
                col_id = peers_tree.identify_column(ev.x)
                row_id = peers_tree.identify_row(ev.y)
                if not row_id:
                    return
                vals = peers_tree.item(row_id, "values")
                w_addr = str(vals[0] if vals else "").strip()
                if col_id == "#5" and w_addr.startswith("chpok1"):
                    win.clipboard_clear()
                    win.clipboard_append(w_addr)
                    win.update()
                    sync_lbl.configure(text=f"\u2713 \u0421\u043a\u043e\u043f\u0456\u0439\u043e\u0432\u0430\u043d\u043e: {w_addr}", fg=theme.SUCCESS)

            def _open_peer_in_explorer(_ev=None):
                sel = peers_tree.selection()
                if not sel:
                    return
                vals = peers_tree.item(sel, "values")
                w_addr = str(vals[0] if vals else "").strip()
                if w_addr.startswith("chpok1"):
                    win.destroy()
                    getattr(top, "open_wallet_cabinet", lambda: None)()
                    dlg = getattr(top, "_wallet_cabinet_win", None)
                    if dlg is not None and hasattr(dlg, "focus_explorer_address"):
                        dlg.focus_explorer_address(w_addr)

            peers_tree.bind("<ButtonRelease-1>", _on_tree_click)
            peers_tree.bind("<Double-1>", _open_peer_in_explorer)

            foot = tk.Frame(win, bg=theme.BG_ALT, padx=19, pady=10)
            foot.pack(fill="x")
            sync_lbl = tk.Label(foot, text="\u2713 \u0422\u0435\u043b\u0435\u043c\u0435\u0442\u0440\u0456\u044f \u043f\u0456\u0434\u043a\u043b\u044e\u0447\u0435\u043d\u0430", bg=theme.BG_ALT, fg=theme.FG_DIM, font=("Segoe UI", 9))
            sync_lbl.pack(side="left")

            def _copy_wallet():
                node = getattr(top, "swarm_node", None)
                addr = getattr(getattr(node, "chain", None), "address", "")
                if addr:
                    win.clipboard_clear()
                    win.clipboard_append(addr)
                    sync_lbl.configure(text=f"\U0001f4cb \u0410\u0434\u0440е\u0441\u0443 \u0441\u043a\u043e\u043f\u0456\u0439\u043e\u0432\u0430\u043d\u043e: {addr[:18]}...", fg=theme.ACCENT)

            def _sync_now():
                p2p = getattr(top, "swarm_p2p", None)
                if p2p is None:
                    sync_lbl.configure(text="\u26a0 P2P \u0440\u0443\u0448\u0456\u0439 \u043d\u0435 \u0430\u043a\u0442\u0438\u0432\u043d\u0438\u0439", fg=theme.WARN)
                    return
                sync_lbl.configure(text="\u23f3 \u041f\u043e\u0448\u0443\u043a \u0432\u0443\u0437\u043b\u0456\u0432 \u0443 Mainline DHT...", fg=theme.ACCENT)
                def _bg():
                    try:
                        from . import dht_discovery
                        dht = dht_discovery.MainlineDhtClient(service_port=int(getattr(p2p, "port", 38901) or 38901))
                        res = dht.discover_and_announce(timeout=2.0)
                        for purl in (res.get("peers") or []):
                            p2p.add_peer(purl)
                        for u in list(getattr(p2p, "peers", {}).keys()):
                            p2p.sync_with_peer(u)
                        cnt_now = len(getattr(p2p, "peers", {}))
                        if win.winfo_exists():
                            win.after(0, lambda c=cnt_now: sync_lbl.configure(text=f"\u2713 \u0421\u0438\u043d\u0445\u0440\u043e\u043d\u0456\u0437\u043e\u0432\u0430\u043d\u043e (\u0430\u043a\u0442\u0438\u0432\u043d\u0438\u0445 \u043f\u0456\u0440\u0456\u0432: {c})", fg=theme.SUCCESS))
                    except Exception as exc:
                        if win.winfo_exists():
                            win.after(0, lambda e=exc: sync_lbl.configure(text=f"\u2715 \u041f\u043e\u043c\u0438\u043b\u043a\u0430: {e}", fg=theme.ERROR))
                _thr.Thread(target=_bg, daemon=True).start()

            tk.Button(foot, text="\U0001f504 Sync Now", command=_sync_now, bg=theme.BG_INPUT, fg=theme.ACCENT, activebackground=theme.BORDER_SOFT, activeforeground=theme.ACCENT_HOVER, relief="flat", font=("Segoe UI", 9, "bold"), padx=11, pady=5, cursor="hand2").pack(side="right", padx=(6, 0))
            tk.Button(foot, text="\U0001f48e Open Wallet", command=lambda: (win.destroy(), getattr(top, "open_wallet_cabinet", lambda: None)()), bg=theme.BTN_BG, fg=theme.BTN_FG, activebackground=theme.BTN_HOVER, activeforeground=theme.BTN_FG, relief="flat", font=("Segoe UI", 9, "bold"), padx=11, pady=5, cursor="hand2").pack(side="right", padx=(6, 0))
            tk.Button(foot, text="\U0001f4cb \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438 \u0430\u0434\u0440\u0435\u0441\u0443", command=_copy_wallet, bg=theme.BG_INPUT, fg=theme.FG, activebackground=theme.BORDER_SOFT, activeforeground=theme.FG_BRIGHT, relief="flat", font=("Segoe UI", 9), padx=10, pady=5, cursor="hand2").pack(side="right")

            def _tick_mon():
                if not win.winfo_exists():
                    return
                try:
                    import hashlib as _hl
                    p2p = getattr(top, "swarm_p2p", None)
                    node = getattr(top, "swarm_node", None)
                    p_run = bool(p2p is not None and getattr(p2p, "_running", False))
                    peers = dict(getattr(p2p, "peers", {})) if p2p is not None else {}
                    upnp_s = "UPnP OK" if getattr(p2p, "upnp_mapped", False) else "NAT Traversal"
                    dht_st = getattr(p2p, "dht_stats", {}) or {}
                    dht_n = int(dht_st.get("nodes_queried", 0))
                    st_word = "ONLINE" if p_run else "OFFLINE"
                    live_status.configure(text=st_word, fg=theme.SUCCESS if p_run else theme.FG_DIM,
                                          bg=theme.DIFF_ADD_BG if p_run else theme.BG_INPUT)
                    cards["net"].configure(text=f"Status: {st_word} ({upnp_s})\nPrivacy: Zero-IP Shield (AES-GCM)\nActive Nodes: {len(peers)} (DHT Nodes: {dht_n})")
                    if node is not None:
                        ch = node.chain
                        st = node.status_dict()
                        last_b = ch.blocks[-1]
                        ok_sec, _ = ch.validate_ledger_security(ch.blocks)
                        aud_w = "PASS (Ed25519)" if ok_sec else "ALERT"
                        fin_h = getattr(getattr(ch, "fork_consensus", None), "finalized_hash", "") or last_b.block_hash
                        cards["chain"].configure(text=f"Height: #{last_b.index} ({len(ch.blocks)} blocks)\nSecurity Audit: {aud_w}\nHead Hash: {last_b.block_hash[:18]}..\nFinalized: {fin_h[:18]}..")
                        sup = ch.total_supply()
                        pct_cap = (sup / 21_000_000.0) * 100.0
                        cards["econ"].configure(text=f"Circulating: {sup:,.2f} $CHPOK ({pct_cap:.2f}%)\nHard Cap: 21,000,000 $CHPOK\nPoI Rate: {ch.effective_reward_rate():.4f} / 1k tok\nMy Balance: {ch.balance():,.4f} $CHPOK")
                        elig_w = "YES (Active)" if st.get("eligible") else "NO"
                        cards["gpu"].configure(text=f"GPU: {str(st.get('gpu', 'N/A'))[:28]}\nVRAM: {st.get('vram_gb', 0)} GB ({st.get('backend', 'cpu')})\nPoI Eligible: {elig_w}\nWallet: {ch.address[:18]}..")
                    q_str = p_search_v.get().strip().lower()
                    rows_data = []
                    for purl, info in peers.items():
                        if not info.get("verified"):
                            continue
                        w_addr = str(info.get("wallet") or "").strip()
                        if not w_addr.startswith("chpok1"):
                            w_addr = "chpok1" + _hl.sha256(purl.encode("utf-8")).hexdigest()[:38]
                        bal_num = float(info.get("balance_chpok", 0.0))
                        gpu_v = str(info.get("gpu") or "Syncing node...")[:24]
                        age_sec = max(0, int(time.time() - float(info.get("last_seen", time.time()))))
                        if q_str and q_str not in f"{w_addr} {gpu_v} {bal_num:.4f}".lower():
                            continue
                        rows_data.append((w_addr, bal_num, gpu_v, age_sec))

                    s_col = sort_state["col"]
                    s_rev = bool(sort_state["desc"])
                    columns = {"wallet": 0, "bal": 1, "gpu": 2, "seen": 3}
                    sort_index = columns.get(s_col, 0)
                    if s_col in ("bal", "seen"):
                        rows_data.sort(key=lambda row: row[sort_index], reverse=s_rev)
                    else:
                        rows_data.sort(key=lambda row: row[sort_index].casefold(), reverse=s_rev)

                    selected_rows = (peers_tree.item(i, "values") for i in peers_tree.selection())
                    sel_wallets = {str(values[0]) for values in selected_rows if values}
                    for item in peers_tree.get_children():
                        peers_tree.delete(item)
                    last_iid = None
                    for w_addr, bal_num, gpu_v, age_sec in rows_data:
                        iid = peers_tree.insert("", "end", values=(w_addr, f"{bal_num:,.4f} $CHPOK", gpu_v, f"{age_sec}s ago", "\U0001f4cb \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438"))
                        last_iid = iid
                        if w_addr in sel_wallets:
                            peers_tree.selection_add(iid)
                    crypto_ui.stripe_rows(peers_tree)
                    if p_autoscroll_v.get() and last_iid is not None and not sel_wallets:
                        peers_tree.see(last_iid)
                except Exception:
                    pass
                win.after(1000, _tick_mon)

            _tick_mon()

        self.swarm_pill = tk.Frame(
            right,
            bg="#0d1526",
            highlightbackground="#1e3a5f",
            highlightthickness=1,
            cursor="hand2",
        )
        self.swarm_pill.pack(side="left", padx=(0, 8), pady=2)

        self.swarm_dot_lbl = tk.Label(
            self.swarm_pill,
            text="●",
            bg="#0d1526",
            fg="#38bdf8",
            font=(UI_FONT, max(8, TEXT_SIZE - 1), "bold"),
            padx=0,
            pady=3,
            cursor="hand2",
        )
        self.swarm_dot_lbl.pack(side="left", padx=(9, 4))

        self.swarm_brand_lbl = tk.Label(
            self.swarm_pill,
            text="BlackChpok Chain",
            bg="#0d1526",
            fg="#f8fafc",
            font=(UI_FONT, max(8, TEXT_SIZE - 1), "bold"),
            pady=3,
            cursor="hand2",
        )
        self.swarm_brand_lbl.pack(side="left")

        self.swarm_status_lbl = tk.Label(
            self.swarm_pill,
            text="· Syncing...",
            bg="#0d1526",
            fg="#7dd3fc",
            font=(UI_FONT, max(8, TEXT_SIZE - 1), "bold"),
            padx=0,
            pady=3,
            cursor="hand2",
        )
        self.swarm_status_lbl.pack(side="left", padx=(5, 10))

        def _swarm_hover_on(_e=None):
            for w_part in (self.swarm_pill, self.swarm_dot_lbl, self.swarm_brand_lbl, self.swarm_status_lbl):
                w_part.configure(bg="#152238")

        def _swarm_hover_off(_e=None):
            base_bg = getattr(self, "_swarm_pill_bg", "#0d1526")
            for w_part in (self.swarm_pill, self.swarm_dot_lbl, self.swarm_brand_lbl, self.swarm_status_lbl):
                w_part.configure(bg=base_bg)

        for w_part in (self.swarm_pill, self.swarm_dot_lbl, self.swarm_brand_lbl, self.swarm_status_lbl):
            w_part.bind("<Button-1>", lambda _e: _open_live_network_monitor())
            w_part.bind("<Enter>", _swarm_hover_on)
            w_part.bind("<Leave>", _swarm_hover_off)
            widgets.Tip(w_part, "BlackChpok Chain ($CHPOK) - Live P2P Network, GPU Telemetry & Ledger Monitor")

        def _poll_swarm_header():
            try:
                if not self.winfo_exists():
                    return
                from . import swarm_mesh
                top = self.winfo_toplevel()
                p2p = getattr(top, "swarm_p2p", None)
                node = getattr(top, "swarm_node", None)
                h_num = len(node.chain.blocks) - 1 if (node is not None and getattr(node, "chain", None)) else 0
                v_gb = float(getattr(getattr(node, "verification", None), "vram_gb", 12.0) or 12.0)
                from . import swarm_mesh
                med_tps = swarm_mesh.GLOBAL_TPS_TELEMETRY.median_tps(v_gb)
                tps_seg = f" · {med_tps:.1f} tok/s" if med_tps is not None else ""
                if p2p is not None and getattr(p2p, "_running", False):
                    cnt = len(getattr(p2p, "peers", {}))
                    if cnt > 0:
                        self._swarm_pill_bg = "#0b1f1a"
                        self.swarm_pill.configure(bg="#0b1f1a", highlightbackground="#10b981")
                        self.swarm_dot_lbl.configure(bg="#0b1f1a", fg="#10b981")
                        self.swarm_brand_lbl.configure(bg="#0b1f1a", fg="#ecfdf5")
                        self.swarm_status_lbl.configure(
                            bg="#0b1f1a",
                            text=f"· {cnt} peers · #{h_num}{tps_seg}",
                            fg="#34d399",
                        )
                    else:
                        self._swarm_pill_bg = "#0d172a"
                        self.swarm_pill.configure(bg="#0d172a", highlightbackground="#0284c7")
                        self.swarm_dot_lbl.configure(bg="#0d172a", fg="#38bdf8")
                        self.swarm_brand_lbl.configure(bg="#0d172a", fg="#f0f9ff")
                        self.swarm_status_lbl.configure(
                            bg="#0d172a",
                            text=f"· 0 peers · #{h_num}{tps_seg}",
                            fg="#38bdf8",
                        )
                else:
                    self._swarm_pill_bg = "#111827"
                    self.swarm_pill.configure(bg="#111827", highlightbackground="#334155")
                    self.swarm_dot_lbl.configure(bg="#111827", fg="#64748b")
                    self.swarm_brand_lbl.configure(bg="#111827", fg="#cbd5e1")
                    self.swarm_status_lbl.configure(
                        bg="#111827",
                        text=f"· Offline · #{h_num}",
                        fg="#94a3b8",
                    )
            except Exception:
                pass
            self.after(2000, _poll_swarm_header)

        self.after(150, _poll_swarm_header)

        def _open_global_chat():
            from tkinter import messagebox
            from . import wallet_dialog, swarm_mesh
            top = self.winfo_toplevel()
            node = getattr(top, "swarm_node", None)
            ch = getattr(node, "chain", None)
            gdrive_ok = False
            has_identity = False
            if ch is not None:
                chain_dir = ch.wallet_path.parent
                synced_p = swarm_mesh.sync_keys_with_desktop_gdrive(chain_dir)
                gdrive_ok = bool(synced_p)
                has_identity = bool(ch.wallet_path.is_file() and ch.user_key_path().is_file())
            reqs_ok, miss_list = swarm_mesh.verify_node_runtime_requirements(ch.wallet_path.parent) if ch is not None else (False, ["Wallet not initialized"])
            if not reqs_ok:
                if ch is not None and not swarm_mesh.is_gdrive_installed():
                    swarm_mesh.install_or_sync_google_drive(ch.wallet_path.parent)
                messagebox.showwarning(
                    "BlackChpok Network Requirements",
                    "\u26a0 \u0414\u043b\u044f \u0443\u0447\u0430\u0441\u0442\u0456 \u0443 \u043c\u0435\u0440\u0435\u0436\u0456 \u0442\u0430 \u0447\u0430\u0442\u0456 \u043e\u0431\u043e\u0432'\u044f\u0437\u043a\u043e\u0432\u043e \u043f\u043e\u0442\u0440\u0456\u0431\u043d\u0456:\n\u2022 " + "\n\u2022 ".join(miss_list),
                    parent=top,
                )
                getattr(top, "open_wallet_cabinet", lambda: None)()
                return
            logged_in = bool(getattr(top, "_wallet_logged_in", False) or (gdrive_ok and has_identity))
            if not logged_in:
                messagebox.showinfo(
                    "BlackChpok Chat ($CHPOK)",
                    "🔒 Автоматична перевірка: ключі гаманця не синхронізовані з Google Drive.\nУвійдіть у кабінет гаманця для авторизації.",
                    parent=top,
                )
                getattr(top, "open_wallet_cabinet", lambda: None)()
                return
            top._wallet_logged_in = True
            existing = getattr(top, "_chpok_global_chat_win", None)
            if existing is not None and existing.winfo_exists():
                existing.lift()
                return
            top._chpok_global_chat_win = wallet_dialog.GlobalOnChainChatDialog(top, node=node)

        self.chat_btn = widgets.HoverLabel(
            right, text="Chat", icon="chat", icon_size=18,
            command=_open_global_chat,
            bg=theme.BG_ELEVATED, fg=theme.FG, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, TEXT_SIZE, "bold"),
            padx=theme.SPACE_MD, pady=4)
        self.chat_btn.pack(side="left", padx=(0, 6))
        widgets.Tip(self.chat_btn, "Open Standalone Global On-Chain Chat ($CHPOK)  requires Wallet login")

        self.wallet_btn = widgets.HoverLabel(
            right, text="Wallet", icon="wallet", icon_size=18,
            command=lambda: getattr(self.winfo_toplevel(), "open_wallet_cabinet", lambda: None)(),
            bg=theme.ACCENT_SOFT, fg=theme.ACCENT, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, TEXT_SIZE, "bold"),
            padx=theme.SPACE_MD, pady=4)
        self.wallet_btn.pack(side="left", padx=(0, theme.SPACE_SM))

        self.palette_btn = widgets.HoverLabel(
            right, text="Команди", icon="command", icon_size=18, command=self._on_palette,
            bg=theme.BG_CARD, fg=theme.FG, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, TEXT_SIZE),
            padx=theme.SPACE_MD, pady=4)
        self.palette_btn.pack(side="left", padx=(0, theme.SPACE_SM))
        widgets.Tip(self.palette_btn, "Палітра команд (Ctrl+Shift+P)")

        self.settings_btn = widgets.HoverLabel(
            right, text="⚙", command=lambda: self._command("view.settings"),
            bg=theme.BG_ALT, fg=theme.FG, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, ICON_SIZE), padx=8, pady=2)
        # Settings is on the persistent activity rail.

        def _switch_ui_lang():
            _nl = i18n.toggle_lang()
            _flg = i18n.get_flag_icon(_nl)
            self.lang_btn.configure(text=f" {_nl.upper()}", image=_flg)
            self.lang_btn._flag_img = _flg
            for _k in ("cat_file", "cat_edit", "cat_view", "cat_mode", "agent", "model"):
                if _k in self._buttons:
                    try:
                        self._buttons[_k].configure(text=i18n.tr(_k))
                    except Exception:
                        pass
            try:
                i18n.apply_to_widget_tree(self.winfo_toplevel(), _nl)
            except Exception:
                pass

        _init_lang = i18n.get_lang()
        _init_flag = i18n.get_flag_icon(_init_lang)
        self.lang_btn = widgets.HoverLabel(
            right,
            text=f" {_init_lang.upper()}",
            image=_init_flag,
            compound="left",
            command=_switch_ui_lang,
            bg="#161B22",
            fg=theme.FG_BRIGHT,
            hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT,
            font=(UI_FONT, 9, "bold"),
            width=46 if _init_flag else 6,
            padx=8,
            pady=4,
        )
        self.lang_btn._flag_img = _init_flag
        self.lang_btn.pack(side="right", padx=(8, 4))
        widgets.Tip(self.lang_btn, "Language / ...? (UA / EN)")
        self._buttons["lang"] = self.lang_btn
        self.lang_btn.configure(cursor="hand2")

        widgets.Tip(self.settings_btn, "Налаштування (Ctrl+,)")
        # keep visible view.settings

        self.bug_btn = widgets.HoverLabel(
            self, text="\U0001f41e", command=self.run_dropdown_self_test,
            bg=theme.BG_ALT, fg="#EF4444", hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, ICON_SIZE), padx=6, pady=4)
        # UI self-test remains callable from the command registry, not a
        # permanent developer button overlapping the language selector.
        widgets.Tip(self.bug_btn, "\u041f\u043e\u0432\u043d\u0430 \u0441\u0430\u043c\u043e\u0434\u0456\u0430\u0433\u043d\u043e\u0441\u0442\u0438\u043a\u0430 UI + \u0442\u0435\u0441\u0442\u0438 (\u043a\u043e\u043f\u0456\u044e\u0454 \u0432 \u0431\u0443\u0444\u0435\u0440 Ctrl+V)")
        self._buttons["ui.test_dropdowns"] = self.bug_btn

        self.more_btn = widgets.HoverLabel(
            right, text="⋯", command=lambda: self._menu("more"),
            bg=theme.BG_ALT, fg=theme.FG, hover_bg=theme.BG_HOVER,
            hover_fg=theme.FG_BRIGHT, font=(UI_FONT, ICON_SIZE), padx=8, pady=2)
        self.more_btn.pack(side="left")
        widgets.Tip(self.more_btn, "Усі команди: довідка, панелі, діагностика")
        self._buttons["more"] = self.more_btn

        bottom = tk.Frame(self, bg=theme.BORDER, height=1)
        bottom.place(relx=0, rely=1.0, relwidth=1.0, anchor="sw")
        self.bug_btn.lift()
        self.after(250, self._bind_hover_dropdowns)

    # ── дії ────────────────────────────────────────────────────────────────
    def set_reveal_visible(self, visible: bool) -> None:
        """Показати/сховати «☰» (панель згорнута/розгорнута)."""
        if bool(visible) == self._reveal_shown:
            return
        self._reveal_shown = bool(visible)
        try:
            if visible:
                # Першим у рядку бренду: ліворуч від логотипа.
                self.reveal_btn.pack(side="left", padx=(0, 4), before=self.logo)
            else:
                self.reveal_btn.pack_forget()
        except tk.TclError:
            pass

    def _command(self, key: str) -> None:
        self._on_command(key)

    def _bind_hover_dropdowns(self) -> None:
        """BlackChpok IDE 3.0.0."""
        self._active_dd_key = ""
        self._dd_timer = None
        dd_keys = ("cat_file", "cat_edit", "cat_view", "cat_mode", "agent", "model", "project", "git")

        def _close_all_popups():
            try:
                top = self.winfo_toplevel()
                for w in list(top.winfo_children()):
                    if w.winfo_class() == "Toplevel":
                        try:
                            w.grab_release()
                        except Exception:
                            pass
                        w.destroy()
            except Exception:
                pass

        def _switch_to(hit_key: str, immediate: bool = False):
            if not hit_key:
                return
            if hit_key == self._active_dd_key:
                top = self.winfo_toplevel()
                tops = [w for w in top.winfo_children() if w.winfo_class() == "Toplevel" and w.winfo_ismapped()]
                if tops:
                    return
            self._active_dd_key = hit_key
            if self._dd_timer is not None:
                try:
                    self.after_cancel(self._dd_timer)
                except Exception:
                    pass
                self._dd_timer = None
            def _open_new(k=hit_key):
                _close_all_popups()
                try:
                    from . import widgets
                    if getattr(widgets.Tip, "_ACTIVE_TIP", None) is not None:
                        widgets.Tip._ACTIVE_TIP._hide()
                    top = self.winfo_toplevel()
                    for attr in ("_model_popup", "_mode_popup", "_git_popup", "_project_popup"):
                        if hasattr(top, attr):
                            setattr(top, attr, None)
                except Exception:
                    pass
                if k == "agent":
                    b = self._buttons.get("agent")
                    if b is not None:
                        class _Ev:
                            x_root = b.winfo_rootx()
                            y_root = b.winfo_rooty() + b.winfo_height() + 2
                        from . import widgets
                        widgets.context_menu(self, [
                            ("\u2726  \u0421\u043a\u0456\u043b\u0438 \u0430\u0433\u0435\u043d\u0442\u0430", lambda: self._command("side.skills")),
                            ("\u2692  \u0406\u043d\u0441\u0442\u0440\u0443\u043c\u0435\u043d\u0442\u0438 \u0430\u0433\u0435\u043d\u0442\u0430", lambda: self._command("side.tools")),
                            ("\u25eb  \u0411\u0430\u0437\u0430 \u0437\u043d\u0430\u043d\u044c (RAG)", lambda: self._command("side.rag")),
                            ("", None),
                            ("\u2261  \u0427\u0435\u0440\u0433\u0430 \u0437\u0430\u0434\u0430\u0447", lambda: self._command("view.queue")),
                            ("\u221e  \u0410\u0432\u0442\u043e\u043d\u043e\u043c\u043d\u0438\u0439 \u0440\u0435\u0436\u0438\u043c", lambda: self._command("view.autonomous")),
                        ], _Ev())
                        return
                if k == "model":
                    b = self._buttons.get("model")
                    if b is not None:
                        class _EvM:
                            x_root = b.winfo_rootx()
                            y_root = b.winfo_rooty() + b.winfo_height() + 4
                        from . import widgets, providers
                        from pathlib import Path as _P
                        top = self.winfo_toplevel()
                        state_file = _P.home() / "AppData" / "Roaming" / "BlackChpokIDE" / "last_model.txt"
                        saved_m = state_file.read_text(encoding="utf-8").strip() if state_file.exists() else ""
                        cur_m = (
                            getattr(top, "_last_selected_model", "")
                            or saved_m
                            or str(getattr(getattr(getattr(top, "settings", None), "llm", None), "model", "") or "")
                        ).strip().lower()

                        def _apply_direct(entry_obj: providers.ModelEntry, display_name: str):
                            setattr(top, "_last_selected_model", display_name)
                            try:
                                state_file.parent.mkdir(parents=True, exist_ok=True)
                                state_file.write_text(display_name, encoding="utf-8")
                            except Exception:
                                pass
                            try:
                                b.configure(text=f"⊟  {display_name[:26]}  ▾")
                            except Exception:
                                pass
                            if hasattr(top, "_on_model_selected"):
                                top._on_model_selected(entry_obj)

                        items_m = []
                        # 1. ?????? ??????? ?????? / ??????????? ???????? ?????? (.gguf)
                        ggufs = []
                        for d_cand in (
                            _P.cwd() / "models",
                            _P.cwd() / "userdata" / "models",
                            _P.home() / "AppData" / "Roaming" / "BlackChpokIDE" / "models",
                        ):
                            if d_cand.exists():
                                ggufs.extend(sorted(d_cand.rglob("*.gguf")))
                        seen = set()
                        local_items = []
                        for gp in ggufs:
                            stem = gp.stem
                            if "mmproj" in stem.lower() or stem in seen:
                                continue
                            seen.add(stem)
                            is_cur = bool(cur_m) and (stem.lower() == cur_m or stem.lower() in cur_m or cur_m in stem.lower())
                            mark = "✓  " if is_cur else "⊟  "
                            caps = model_caps.detect(stem, filename=gp.name, local_path=gp)
                            _badges_l = caps.icon_text()
                            _suffix_l = f"   {_badges_l}" if _badges_l else ""
                            import inspect as _insp_m
                            _me_params = _insp_m.signature(providers.ModelEntry).parameters
                            _me_kw = {
                                "name": stem,
                                "provider_key": "native",
                "kind": "local",
                                "kind": "local",
                "kind": "local",
                                "kind": "local",
                                "provider_label": "Local GPU",
                                "base_url": "",
                                "api_key": "",
                                "path": str(gp),
                                "is_local": True,
                                "online": True,
                                "vision": bool(getattr(caps, "images", False)),
                            }
                            entry_l = providers.ModelEntry(**{k: v for k, v in _me_kw.items() if k in _me_params})
                            local_items.append((f"{mark}{stem}{_suffix_l}", lambda e=entry_l, n=stem: _apply_direct(e, n)))

                        if local_items:
                            items_m.append(("ЛОКАЛЬНІ МОДЕЛІ (GPU / RAM)", None))
                            items_m.extend(local_items)

                        # 2. ?????? ??????? ??????????? ?????? ?????? (?? ??????? API-????)
                        cloud_items = []
                        try:
                            st_obj = getattr(top, "settings", None)
                            if st_obj is not None:
                                for ce in providers.catalogue(st_obj, probed=getattr(top, "_probe_state", None)):
                                    if not ce.is_local and str(getattr(ce, "api_key", "") or "").strip():
                                        is_c = bool(cur_m) and (ce.name.lower() == cur_m or ce.name.lower() in cur_m)
                                        cm = "✓  " if is_c else "☁  "
                                        _badges_c = model_caps.detect(ce.name).icon_text()
                                        _suffix_c = f"   {_badges_c}" if _badges_c else ""
                                        cloud_items.append((f"{cm}{ce.name}  ({ce.provider_label}){_suffix_c}", lambda e=ce, n=ce.name: _apply_direct(e, n)))
                        except Exception:
                            pass

                        if cloud_items:
                            if items_m:
                                items_m.append(("", None))
                            items_m.append(("ДОДАНІ ХМАРНІ МОДЕЛІ", None))
                            items_m.extend(cloud_items)

                        if not items_m:
                            items_m.append(("Немає доданих моделей (.gguf або API-ключів)", None))

                        items_m.append(("", None))
                        items_m.append(("📦  Керувати моделями (Хаб)", lambda: self._command("view.model_hub")))
                        items_m.append(("⟳  Перезапустити рушій моделі", lambda: top._restart_model_server() if hasattr(top, "_restart_model_server") else None))
                        widgets.context_menu(self, items_m, _EvM())
                        return
                self._menu(k)
            if immediate:
                _open_new()
            else:
                self._dd_timer = self.after(45, _open_new)

        def _on_global_motion(event):
            try:
                px, py = event.x_root, event.y_root
                hy1 = self.winfo_rooty()
                hy2 = hy1 + self.winfo_height()
                if not (hy1 <= py <= hy2):
                    return
                for k in dd_keys:
                    b = self._buttons.get(k)
                    if b is None or not b.winfo_ismapped():
                        continue
                    bx1 = b.winfo_rootx() - 2
                    bx2 = bx1 + b.winfo_width() + 4
                    if bx1 <= px <= bx2:
                        _switch_to(k, immediate=False)
                        return
            except Exception:
                pass

        # BlackChpok IDE 3.0.0
        for k in dd_keys:
            b = self._buttons.get(k)
            if b is not None:
                b.bind("<Enter>", lambda _e, key=k: _switch_to(key, immediate=False), add="+")

        self._on_global_motion_fn = _on_global_motion
        top = self.winfo_toplevel()
        top.bind("<Motion>", _on_global_motion, add="+")

        def _on_outside_click(ev):
            try:
                w = ev.widget
                if w is None or str(w.winfo_toplevel()) != str(top):
                    return
                hy1, hy2 = self.winfo_rooty(), self.winfo_rooty() + self.winfo_height()
                if not (hy1 <= ev.y_root <= hy2):
                    _close_all_popups()
                    self._active_dd_key = ""
            except Exception:
                pass
        top.bind("<ButtonPress-1>", _on_outside_click, add="+")

    def run_dropdown_self_test(self) -> None:
        from . import ui_diagnostics
        ui_diagnostics.run_full_ui_audit(self)

    def _menu(self, which: str) -> None:
        handler = {
            "project": self._on_project_menu,
            "agent": self._on_agent_menu,
            "model": self._on_model_menu,
            "git": self._on_git_menu,
            "more": self._on_more_menu,
        }.get(which)
        if handler is None:
            if self._on_menu is not None:
                try:
                    self._on_menu(which, self._buttons.get(which, self))
                except Exception:
                    pass
            return
        try:
            handler(self._buttons.get(which, self))
        except tk.TclError:
            return

    # ── стан ───────────────────────────────────────────────────────────────
    def set_project(self, name: str, *, workspace: str = "") -> None:
        self._project = name or ""
        text = f"{name} ▾" if name else "проєкт не вибрано ▾"
        try:
            self.project_btn.configure(text=text,
                                       fg=theme.FG_BRIGHT if name else theme.FG_DIM)
        except tk.TclError:
            pass
        if workspace:
            widgets.Tip(self.project_btn, f"Проєкт: {workspace}")

    def set_agent(self, label: str, *, busy: bool = False) -> None:
        self._agent = label
        try:
            self.agent_btn.configure(text=f"◈ {label} ▾",
                                     fg=theme.ACCENT if busy else theme.FG)
        except tk.TclError:
            pass

    def set_model(self, label: str, *, local: bool = True, online: bool = True) -> None:
        self._model = label
        colour = theme.FG_DIM if online else theme.WARN
        try:
            suffix = "локальна" if local else "хмара"
            self.model_btn.configure(text=f"⊟ {label} · {suffix} ▾", fg=colour)
        except tk.TclError:
            pass

    def set_model_status(self, online: Optional[bool], *, detail: str = "") -> None:
        """ВЕЛИКИЙ статус моделі: «● МОДЕЛЬ ОНЛАЙН» / «● МОДЕЛЬ ОФЛАЙН».

        ``None`` — стан ще невідомий (перевірка не завершилась): показуємо
        сірий кружечок, а не вигаданий зелений.

        Чому так помітно: раніше єдиним сигналом була крихітна крапка
        поруч із підписом «сервер», і користувач бачив «модель не працює»
        без жодної підказки, що сталося. Тепер стан видно з першого
        погляду, а клік відкриває причину.
        """
        if online is True:
            text, colour = "●", theme.SUCCESS
        elif online is False:
            text, colour = "●", theme.ERROR
        else:
            text, colour = "●", theme.FG_FAINT
        self._model_online = online
        try:
            self.model_status.configure(text=text, fg=colour)
        except tk.TclError:
            pass
        if detail:
            widgets.Tip(self.model_status,
                        f"Стан моделі: {detail}\nКлік — самодіагностика")




    def start_busy_animation(self) -> None:
        """BlackChpok IDE 3.0.0."""
        if getattr(self, "_busy_anim_on", False):
            return
        self._busy_anim_on = True
        self._busy_anim_idx = 0
        self._tick_busy_animation()

    def stop_busy_animation(self) -> None:
        """BlackChpok IDE 3.0.0."""
        self._busy_anim_on = False
        try:
            if hasattr(self, "_neon_bar_canvas"):
                self._neon_bar_canvas.delete("all")
        except Exception:
            pass
        try:
            self.update_pipeline_scheme()
            self._sync_quick_toggles()
        except Exception:
            pass

    def _tick_busy_animation(self) -> None:
        if not getattr(self, "_busy_anim_on", False):
            return
        try:
            if not self.winfo_exists():
                return
            palette = ["#7C6DA8", "#588B99", "#528B76", "#8E7B5B", "#8B6988", "#5E7CA6"]
            frames = ["\u280b", "\u2819", "\u2839", "\u2838", "\u283c", "\u2834", "\u2826", "\u2827", "\u2807", "\u280f"]
            i = getattr(self, "_busy_anim_idx", 0)
            self._busy_anim_idx = i + 1
            c1 = palette[i % len(palette)]
            c2 = palette[(i + 2) % len(palette)]
            c3 = palette[(i + 4) % len(palette)]
            sp = frames[i % len(frames)]

            if hasattr(self, "pipeline_scheme_lbl"):
                cur_txt = str(self.pipeline_scheme_lbl.cget("text") or "")
                clean_txt = cur_txt.lstrip("\u280b\u2819\u2839\u2838\u283c\u2834\u2826\u2827\u2807\u280f ")
                self.pipeline_scheme_lbl.configure(text=f"{sp} {clean_txt}", fg=c1)
            if hasattr(self, "quick_gemini_btn"):
                self.quick_gemini_btn.configure(fg=c2)
            if hasattr(self, "quick_web_btn"):
                self.quick_web_btn.configure(fg=c3)
            if hasattr(self, "server_dot"):
                self.server_dot.configure(fg=c1)
            if hasattr(self, "_neon_bar_canvas"):
                import math
                cv = self._neon_bar_canvas
                w = max(240, cv.winfo_width())
                cv.delete("all")
                phase = getattr(self, "_neon_bar_pos", 0.0) + 0.18
                self._neon_bar_pos = phase
                steps = 32
                sw = w / steps
                for s in range(steps):
                    t_val = phase + (s / steps) * 3.0 * math.pi
                    r = int(115 + 45 * math.sin(t_val))
                    g = int(130 + 45 * math.sin(t_val + 3.09))
                    b = int(165 + 45 * math.sin(t_val + 4.18))
                    hx = f"#{r:02x}{g:02x}{b:02x}"
                    cv.create_rectangle(int(s * sw), 0, int((s + 1) * sw) + 1, 2, fill=hx, outline="")
            self.after(120, self._tick_busy_animation)
        except Exception:
            self._busy_anim_on = False

    def update_pipeline_scheme(self, net_ok: Optional[bool] = None) -> None:
        """BlackChpok IDE 3.0.0."""
        lbl = getattr(self, "pipeline_scheme_lbl", None)
        if lbl is None:
            return
        try:
            from . import config as _cfg
            st = _cfg.Settings.load()
            llm = getattr(st, "llm", None)
            cloud = getattr(st, "cloud", None)
            b_url = str(getattr(llm, "base_url", "") or "").lower()
            m_raw = str(getattr(llm, "model", "") or "Local").split("/")[-1].replace(".gguf", "")
            if len(m_raw) > 20:
                m_raw = m_raw[:18] + ".."
            is_local = b_url.startswith(("native://", "inproc://", "http://127.0.0.1", "http://localhost"))
            c_name = str(getattr(cloud, "model", "") or "Gemini").split("/")[-1]
            if len(c_name) > 18:
                c_name = c_name[:16] + ".."
            if net_ok is None:
                net_ok = "ON" in str(self.net_status.cget("text") or "")
            if is_local:
                if net_ok:
                    scheme = f"\U0001f9e0 NEUROMESH \u21c4 \U0001f5a5 {m_raw} \u2794 \U0001f310 \u0406\u043d\u0442\u0435\u0440\u043d\u0435\u0442 \u2794 \u2601 \u041f\u043e\u043c\u0456\u0447\u043d\u0438\u043a {c_name}"
                    col = theme.SUCCESS
                else:
                    scheme = f"\U0001f9e0 NEUROMESH \u21c4 \U0001f5a5 {m_raw} \u2794 \U0001f4f4 \u041e\u0444\u043b\u0430\u0439\u043d"
                    col = theme.WARN
            else:
                scheme = f"\U0001f9e0 NEUROMESH \u21c4 \u2601 {m_raw} \u2794 \U0001f310 \u0406\u043d\u0442\u0435\u0440\u043d\u0435\u0442 (\u043d\u0430\u0432\u0447\u0430\u0454 \U0001f5a5 \u043b\u043e\u043a\u0430\u043b\u044c\u043d\u0443)"
                col = theme.ACCENT
            lbl.configure(text=scheme, fg=col)
        except Exception:
            pass

    def _sync_quick_toggles(self) -> None:
        try:
            from . import config as _cfg
            st = _cfg.Settings.load()
            w_on = True
            g_on = True
            self._web_on = w_on
            self._gemini_on = g_on
            if not getattr(self, "_web_busy", False):
                self.quick_web_btn.configure(text=f"\U0001f50e Web: {'ON' if w_on else 'OFF'}", fg=theme.SUCCESS if w_on else theme.FG_FAINT)
            self.update_pipeline_scheme()
            if not getattr(self, "_gemini_busy", False):
                self.quick_gemini_btn.configure(text=f"\u2601 Gemini: {'ON' if g_on else 'OFF'}", fg=theme.ACCENT if g_on else theme.FG_FAINT)
            if not getattr(self, "_activity_poll_started", False):
                self._activity_poll_started = True
                self._pulse_phase = False
                self._poll_live_activity()
        except Exception:
            pass

    def _poll_live_activity(self) -> None:
        try:
            import time as _t
            now = _t.time()
            w_busy = (now - float(globals().get("_WEB_LAST_ACTIVE", 0.0))) < 1.8
            g_busy = (now - float(globals().get("_GEMINI_LAST_ACTIVE", 0.0))) < 1.8
            self._web_busy = w_busy
            self._gemini_busy = g_busy
            self._pulse_phase = not getattr(self, "_pulse_phase", False)
            if w_busy:
                col = theme.WARN if self._pulse_phase else theme.SUCCESS
                dot = "\u25cf" if self._pulse_phase else "\u25cb"
                self.quick_web_btn.configure(text=f"\U0001f50e Web {dot}", fg=col)
            else:
                self.quick_web_btn.configure(text="\U0001f50e Web: ON", fg=theme.SUCCESS)
            if g_busy:
                col = theme.WARN if self._pulse_phase else theme.ACCENT
                dot = "\u25cf" if self._pulse_phase else "\u25cb"
                self.quick_gemini_btn.configure(text=f"\u2601 Gemini {dot}", fg=col)
            else:
                self.quick_gemini_btn.configure(text="\u2601 Gemini: ON", fg=theme.ACCENT)
        except Exception:
            pass
        try:
            self.after(320, self._poll_live_activity)
        except Exception:
            pass
    def _toggle_quick_web(self) -> None:
        try:
            from . import config as _cfg
            st = _cfg.Settings.load()
            st.agent.web_every_turn = not bool(getattr(getattr(st, "agent", None), "web_every_turn", True))
            st.save()
            self._sync_quick_toggles()
        except Exception:
            pass

    def _toggle_quick_gemini(self) -> None:
        try:
            from . import config as _cfg
            st = _cfg.Settings.load()
            if getattr(st, "cloud", None) is not None:
                st.cloud.enabled = not bool(getattr(st.cloud, "enabled", True))
                st.save()
            self._sync_quick_toggles()
        except Exception:
            pass

    def _refresh_internet_async(self) -> None:
        import threading
        def _w():
            try:
                from . import internet
                ok, det = internet.connectivity()
            except Exception as e:
                ok, det = False, str(e)
            def _u():
                try:
                    self.net_status.configure(text=f"\u25cf Internet: {'ON' if ok else 'OFF'}", fg=theme.SUCCESS if ok else theme.ERROR)
                    widgets.Tip(self.net_status, f"Internet: {det}")
                    self.update_pipeline_scheme(net_ok=ok)
                    self._sync_quick_toggles()
                except Exception:
                    pass
            try:
                self.after(0, _u)
            except Exception:
                pass
        threading.Thread(target=_w, daemon=True).start()
        try:
            self.after(25000, self._refresh_internet_async)
        except Exception:
            pass

    def _on_model_status_click(self, _event=None) -> None:
        if self._on_status_click is not None:
            self._on_status_click()

    def set_server(self, text: str, state: str = "idle") -> None:
        """Стан локального сервера: idle | ok | warn | error."""
        self._server = (text, state)
        colours = {
            "ok": theme.SUCCESS,
            "warn": theme.WARN,
            "error": theme.ERROR,
        }
        colour = colours.get(state, theme.FG_FAINT)
        try:
            self.server_dot.configure(fg=colour)
            self.server_label.configure(text=text or "сервер", fg=colour)
        except tk.TclError:
            pass

    def set_git(self, branch: str, changes: int = 0) -> None:
        self._branch = branch or ""
        self._changes = int(changes or 0)
        parts = [f"⑂ {branch or '—'}"]
        if self._changes:
            parts.append(f"{self._changes}△")
        text = " ".join(parts) + " ▾"
        try:
            self.git_btn.configure(text=text,
                                   fg=theme.WARN if self._changes else theme.FG_DIM)
        except tk.TclError:
            pass

    def set_command_enabled(self, key: str, enabled: bool) -> None:
        button = self._buttons.get(key)
        if button is None:
            return
        try:
            button.configure(fg=theme.FG_DIM if enabled else theme.FG_FAINT)
        except tk.TclError:
            pass

    # ── адаптивність ───────────────────────────────────────────────────────
    def _on_resize(self, event=None) -> None:
        width = int(getattr(event, "width", 0) or 0)
        if width <= 1:
            return
        if width < NARROW_WIDTH:
            mode = "narrow"
        elif width < COMPACT_WIDTH:
            mode = "compact"
        else:
            mode = "wide"
        if mode != self._mode:
            self._apply_mode(mode)
        self._layout_header(width)

    def _layout_header(self, width: int) -> None:
        brand, run, git, right = self._header_groups
        two_rows = width < sum(group.winfo_reqwidth() for group in self._header_groups) + 60
        if two_rows == self._two_rows:
            return
        self._two_rows = two_rows
        if two_rows:
            self._header_divider.grid_remove()
            brand.grid_configure(columnspan=7)
            run.grid_configure(column=0, columnspan=7, sticky="e")
            git.grid_configure(row=1, column=0, columnspan=7)
            right.grid_configure(row=1, column=0, columnspan=7)
        else:
            self._header_divider.grid()
            brand.grid_configure(columnspan=1)
            run.grid_configure(column=3, columnspan=1, sticky="w")
            git.grid_configure(row=0, column=4, columnspan=1)
            right.grid_configure(row=0, column=6, columnspan=1)
        self.rowconfigure(1, minsize=HEADER_HEIGHT if two_rows else 0)
        self.configure(height=HEADER_HEIGHT * (2 if two_rows else 1))

    def _apply_mode(self, mode: str) -> None:
        """Компактні режими: ховаємо другорядне, головне лишається.

        Правило: шапка НІКОЛИ не показує обрізаних підписів і не робить
        горизонтальної прокрутки. Тому при звуженні ми не стискаємо
        віджети, а прибираємо цілі групи — і кожна прибрана команда
        лишається в меню «⋯» (там перелічені ВСІ команди програми).

        Live Browser не ховаємо ніколи: це окремий робочий режим, і саме
        на вузькому екрані він найпотрібніший.
        """
        self._mode = mode
        keep_always = {"agent.stop"}
        hide: set[str] = set()
        if mode in ("compact", "narrow"):
            hide = {"run.terminal", "edit.redo"}
        if mode == "narrow":
            hide = {"run.terminal", "edit.redo", "edit.undo", "file.open",
                    "run.stop", "agent.stop"}
        hide -= keep_always
        # These commands have canonical homes in the workspace bar or palette.
        hide.update(("run.browser", "ui.test_dropdowns"))
        self._hidden = set(hide)
        for key, button in self._buttons.items():
            try:
                if key in hide:
                    button.pack_forget()
                else:
                    # ``pack`` без параметрів зберігає сторону, задану раніше.
                    button.pack(side="left", padx=1)
            except tk.TclError:
                pass
        try:
            self.palette_btn.configure(text="" if mode != "wide" else "Команди")
            self.server_label.configure(
                text="" if mode == "narrow" else (self._server[0] or "сервер"))
        except tk.TclError:
            pass
        # Великий статус моделі лишається ВСІДИ, але у вузькому вікні
        # коротшає до «● ОНЛАЙН» / «● ОФЛАЙН»: важливий сам стан, а не слово
        # «МОДЕЛЬ». Ховати його не можна — це головний індикатор справності.
        try:
            online = self._model_online
            short = "● ОНЛАЙН" if online is True else (
                "● ОФЛАЙН" if online is False else "● …")
            full = "●" if online is True else (
                "●" if online is False else "●")
            self.model_status.configure(text=short if mode == "narrow" else full)
        except tk.TclError:
            pass

    @property
    def hidden_commands(self) -> set[str]:
        """Ключі команд, прихованих адаптивним режимом (усі доступні з «⋯»)."""
        return set(getattr(self, "_hidden", set()))


__all__ = ["COMPACT_WIDTH", "HEADER_HEIGHT", "HeaderBar", "NARROW_WIDTH"]




_WEB_LAST_ACTIVE: float = 0.0
_GEMINI_LAST_ACTIVE: float = 0.0


def mark_web_active() -> None:
    global _WEB_LAST_ACTIVE
    import time as _t
    _WEB_LAST_ACTIVE = _t.time()


def mark_gemini_active() -> None:
    global _GEMINI_LAST_ACTIVE
    import time as _t
    _GEMINI_LAST_ACTIVE = _t.time()
