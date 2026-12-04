"""Панель «MCP-сервери»: перелік підключених серверів, їхні інструменти.

MCP (Model Context Protocol) дає агенту додаткові інструменти із зовнішніх
процесів. Панель показує, що саме підключено, і дозволяє перезапустити
сервер або додати новий із конфігурації робочої теки.
"""

from __future__ import annotations

import queue
import tkinter as tk
from pathlib import Path
from typing import Callable, Optional

from . import mcp_client, theme, widgets

CONFIG_CANDIDATES = (
    ".mcp.json",
    ".cursor/mcp.json",
    "mcp.json",
    ".vscode/mcp.json",
)


def workspace_config_paths(root: Path) -> list[Path]:
    """Усі файли конфігурації MCP у робочій теці."""
    root = Path(root)
    return [root / name for name in CONFIG_CANDIDATES if (root / name).is_file()]


class McpPanel(tk.Frame):
    """Список MCP-серверів і їхніх інструментів."""

    def __init__(
        self,
        master: tk.Misc,
        fonts: theme.Theme,
        manager: mcp_client.McpManager,
        root_provider: Callable[[], Optional[Path]],
        *,
        on_status: Optional[Callable[[str], None]] = None,
        on_restart: Optional[Callable[[], None]] = None,
        watcher: Optional[object] = None,
    ) -> None:
        super().__init__(master, bg=theme.BG, bd=0, highlightthickness=0)
        self.fonts = fonts
        self.manager = manager
        self.root_provider = root_provider
        self.on_status = on_status
        self.on_restart = on_restart
        #: Наглядач MCP. Потрібен для двох речей, яких раніше не було:
        #: кнопки «Діагностика» (стан серверів із наглядача) і того, щоб
        #: сервери, підняті З ЦІЄЇ панелі, теж ним контролювались.
        self.watcher = watcher
        #: Результати з фонових потоків → головний потік (безпечно для Tk).
        self._ui_queue: "queue.Queue[dict[str, str]]" = queue.Queue()
        self._drain_job: Optional[str] = None
        self._expanded_servers: set[str] = set()
        self._loading = False
        self._build()
        # Таймер опитування має зніматись разом із панеллю: інакше
        # запланований ``after`` лишається в Tcl і Tk скаржиться
        # «invalid command name ..._drain_results» після знищення.
        self.bind("<Destroy>", self._on_destroy, add="+")

    def _on_destroy(self, event=None) -> None:
        if event is not None and getattr(event, "widget", self) is not self:
            return
        job = self._drain_job
        self._drain_job = None
        if job is not None:
            try:
                self.after_cancel(job)
            except (tk.TclError, ValueError):
                pass

    # ── побудова ───────────────────────────────────────────────────────────
    def _build(self) -> None:
        self.columnconfigure(0, weight=1)
        self.rowconfigure(3, weight=1)
        head = tk.Frame(self, bg=theme.BG)
        head.grid(row=0, column=0, sticky="ew", padx=12, pady=(12, 8))
        head.columnconfigure(0, weight=1)
        tk.Label(head, text="MCP-сервери", bg=theme.BG, fg=theme.FG_BRIGHT,
                 font=theme.font(12, "bold"), anchor="w").grid(row=0, column=0, sticky="ew")
        tk.Label(head, text="Зовнішні інструменти агента", bg=theme.BG, fg=theme.FG_DIM,
                 font=theme.font(9), anchor="w").grid(row=1, column=0, sticky="ew")

        overview = tk.Frame(self, bg=theme.BG_CARD, highlightthickness=1,
                            highlightbackground=theme.BORDER_SOFT)
        overview.grid(row=1, column=0, sticky="ew", padx=12, pady=(0, 8))
        overview.columnconfigure(0, weight=1)
        self.summary = tk.Label(overview, text="Стан ще не перевірено", bg=theme.BG_CARD,
                                fg=theme.FG_DIM, font=theme.font(10), anchor="w", justify="left")
        self.summary.grid(row=0, column=0, sticky="ew", padx=10, pady=10)
        overview.bind("<Configure>", lambda e: self.summary.configure(
            wraplength=max(60, e.width - 22)), add="+")

        actions = tk.Frame(self, bg=theme.BG)
        actions.grid(row=2, column=0, sticky="ew", padx=12, pady=(0, 8))
        actions.columnconfigure(0, weight=1)
        actions.columnconfigure(1, weight=1)
        self.restart_btn = widgets.HoverLabel(actions, "Перезапустити", self.restart,
            bg=theme.BG_CARD, font=theme.font(9), padx=6, pady=6)
        self.restart_btn.grid(row=0, column=0, sticky="ew", padx=(0, 4), pady=(0, 4))
        self.diagnostics_btn = widgets.HoverLabel(actions, "Діагностика", self.show_diagnostics,
            bg=theme.BG_CARD, font=theme.font(9), padx=6, pady=6)
        self.diagnostics_btn.grid(row=0, column=1, sticky="ew", pady=(0, 4))
        self.load_btn = widgets.HoverLabel(actions, "Додати з конфігурації", self.load_from_workspace,
            bg=theme.BG_ACTIVE, fg=theme.ACCENT, font=theme.font(9), padx=8, pady=7)
        self.load_btn.grid(row=1, column=0, columnspan=2, sticky="ew")

        self.scroll = widgets.ScrollFrame(self, bg=theme.BG)
        self.scroll.grid(row=3, column=0, sticky="nsew", padx=12, pady=(0, 8))
        self.host = self.scroll.inner

    def _set_loading(self, loading: bool) -> None:
        self._loading = loading
        state = "disabled" if loading else "normal"
        self.load_btn.configure(state=state, text="Підключення…" if loading else "Додати з конфігурації")
        self.restart_btn.configure(state=state)

    # ── дії ────────────────────────────────────────────────────────────────
    def _notify(self, text: str) -> None:
        if self.on_status:
            self.on_status(text)

    def restart(self) -> None:
        if getattr(self, "_loading", False):
            return
        if not self.on_restart:
            self._notify("Перезапуск MCP недоступний.")
            return
        # The controller reports the actual result asynchronously.
        self.on_restart()

    def load_from_workspace(self) -> None:
        if self._loading:
            return
        root = self.root_provider() if self.root_provider else None
        if not root:
            self._notify("Спочатку відкрий теку проєкту.")
            return
        paths = workspace_config_paths(Path(root))
        if not paths:
            self._notify("У теці немає .mcp.json або .cursor/mcp.json.")
            return
        configs = mcp_client.McpManager.load_configs(paths)
        if not configs:
            self._notify("Конфігурація MCP порожня.")
            return
        import threading

        # Сервери, підняті звідси, мусять бути ПІД НАГЛЯДОМ: раніше цей
        # шлях запускав їх напряму, без ``watchdog.remember`` і без старту
        # наглядача — і померлий сервер лишався зі статусом «працює».
        if self.watcher is not None:
            try:
                self.watcher.remember(configs)
            except Exception:  # noqa: BLE001 - наглядач необов'язковий
                pass

        # Результат із фонового потоку повертаємо через чергу: викликати
        # ``after()`` поза головним циклом Tk небезпечно (а в Release-збірці
        # це падає з «main thread is not in main loop»).
        def work() -> None:
            try:
                statuses = self.manager.start_all(configs)
            except Exception as exc:
                self._ui_queue.put(exc)
            else:
                self._ui_queue.put(statuses)

        self._set_loading(True)
        self._notify(f"Запускаю MCP-сервери: {len(configs)}…")
        try:
            threading.Thread(target=work, daemon=True).start()
        except Exception as exc:
            self._set_loading(False)
            self._notify(f"Помилка запуску MCP: {exc}")
            return
        self._schedule_drain()

    def show_diagnostics(self) -> None:
        """Показати стан серверів із наглядача (він знає більше за статус)."""
        watcher = self.watcher
        if watcher is None:
            self._notify("Наглядач MCP не підключений до панелі.")
            return
        try:
            text = watcher.diagnostics()
        except Exception as exc:  # noqa: BLE001 - діагностика не має падати
            self._notify(f"Діагностика недоступна: {exc}")
            return
        # Показуємо в самій панелі, а не в модальному вікні: користувач
        # має бачити список серверів і результат одночасно.
        for child in self.host.winfo_children():
            child.destroy()
        tk.Label(self.host, text="ДІАГНОСТИКА НАГЛЯДАЧА", bg=theme.BG,
                 fg=theme.FG_BRIGHT, font=theme.font(9, "bold"),
                 anchor="w").pack(fill="x", padx=6, pady=(8, 4))
        tk.Label(self.host, text=text, bg=theme.BG, fg=theme.FG_DIM,
                 font=self.fonts.mono_small, anchor="w", justify="left",
                 wraplength=430).pack(fill="x", padx=6, pady=(0, 10))
        widgets.Chip(self.host, "← Назад до серверів", self.refresh,
                     font=theme.font(8)).pack(anchor="w", padx=6, pady=(0, 10))

    def _schedule_drain(self) -> None:
        """Головний потік: перевірити чергу результатів."""
        if self._drain_job is not None:
            return
        try:
            if not self.winfo_exists():
                return
            self._drain_job = self.after(80, self._drain_results)
        except tk.TclError:
            self._drain_job = None

    def _drain_results(self) -> None:
        self._drain_job = None
        got = None
        try:
            got = self._ui_queue.get_nowait()
        except queue.Empty:
            got = None
        if got is not None:
            self._set_loading(False)
            if isinstance(got, Exception):
                self._notify(f"Помилка запуску MCP: {got}")
                self.refresh()
            else:
                self._after_start(got)
            return
        self._schedule_drain()

    def _after_start(self, statuses: dict[str, str]) -> None:
        self.refresh()
        # Сервери піднято — вмикаємо наглядач, якщо він ще не працює.
        if statuses and self.watcher is not None:
            try:
                if not getattr(self.watcher, "running", False):
                    self.watcher.start()
            except Exception:  # noqa: BLE001 - наглядач необов'язковий
                pass
        if statuses:
            parts = [f"{name}: {status}" for name, status in statuses.items()]
            self._notify("MCP · " + "; ".join(parts)[:220])
        else:
            self._notify("MCP-серверів у конфігурації немає.")

    # ── малювання ──────────────────────────────────────────────────────────
    def refresh(self) -> None:
        for child in self.host.winfo_children():
            child.destroy()
        status = self.manager.status
        catalog = self.manager.tool_catalog()
        running = sum(1 for value in status.values() if value == "працює")
        self.summary.configure(
            text=f"Активні сервери: {running} / {len(status)}\nІнструменти: {len(catalog)}"
            if status else "Сервери не підключені"
        )

        if not status:
            tk.Label(self.host, text="MCP-сервери не підключені.\n"
                                     "Додай .mcp.json у теку проєкту або натисни "
                                     "«З конфігурації».",
                     bg=theme.BG, fg=theme.FG_FAINT, font=theme.font(9), justify="left",
                     anchor="w").pack(fill="x", padx=6, pady=10)
            return

        self._expanded_servers.intersection_update(status)
        for name, state in status.items():
            self._server_card(name, state)

    def _server_card(self, name: str, state: str) -> None:
        ok = state == "працює"
        card = tk.Frame(self.host, bg=theme.BG_CARD, bd=0, highlightthickness=1,
                        highlightbackground=theme.BORDER_SOFT)
        card.pack(fill="x", padx=1, pady=(0, 6))
        card.columnconfigure(0, weight=1)
        title = tk.Label(card, text=name, bg=theme.BG_CARD, fg=theme.FG_BRIGHT,
                         font=theme.font(11, "bold"), anchor="w", justify="left")
        title.grid(row=0, column=0, sticky="ew", padx=10, pady=(9, 3))
        color = theme.SUCCESS if ok else theme.FG_DIM if state == "вимкнено" else theme.ERROR
        status_label = tk.Label(card, text=state, bg=theme.BG_CARD, fg=color,
                               font=theme.font(9), anchor="w", justify="left")
        status_label.grid(row=1, column=0, sticky="ew", padx=10, pady=(0, 6))
        labels = [title, status_label]
        card.bind("<Configure>", lambda e: [label.configure(
            wraplength=max(60, e.width - 22)) for label in labels], add="+")

        client = self.manager.get(name)
        if client is None or not ok:
            return
        tools = list(client.tools)
        details = tk.Frame(card, bg=theme.BG_CARD)
        details.grid(row=3, column=0, sticky="ew", padx=10, pady=(0, 8))
        details.columnconfigure(0, weight=1)
        for index, tool in enumerate(tools):
            label = tk.Label(details, text=str(tool.get("name") or "?"),
                             bg=theme.BG_CARD, fg=theme.FG, font=self.fonts.mono_small,
                             anchor="w", justify="left")
            label.grid(row=index, column=0, sticky="ew", pady=2)
            labels.append(label)
            description = str(tool.get("description") or "")
            if description:
                widgets.Tip(label, description)

        def paint():
            opened = name in self._expanded_servers
            toggle.configure(text=f"{'▾' if opened else '▸'} Інструменти ({len(tools)})")
            if opened:
                details.grid()
            else:
                details.grid_remove()
        def toggle_tools():
            if name in self._expanded_servers:
                self._expanded_servers.remove(name)
            else:
                self._expanded_servers.add(name)
            paint()
        toggle = widgets.HoverLabel(card, "", toggle_tools, bg=theme.BG_CARD,
                                   fg=theme.ACCENT, font=theme.font(9), padx=0, pady=5)
        toggle.grid(row=2, column=0, sticky="ew", padx=10, pady=(0, 3))
        if not tools:
            toggle.configure(state="disabled")
        paint()
