"""Панель «Інструменти»: повний каталог можливостей агента з реальним викликом.

Тут видно все, що агент справді вміє: вбудовані інструменти (з ``TOOL_SCHEMAS``),
MCP-інструменти з живих серверів і дії MCP-роутера. Для кожного показано
назву, опис, параметри й статус доступності. Параметри можна заповнити й
виконати виклик — той самий, який робить агент, через той самий реєстр.

Панель навмисно не вигадує кнопок: якщо інструмента немає в реєстрі або
сервер не працює, кнопка виклику неактивна з поясненням.
"""

from __future__ import annotations

import json
import math
import queue
import threading
import tkinter as tk
from tkinter import ttk
from typing import Any, Callable, Optional

from . import theme, widgets
from .agent_tools import TOOL_SCHEMAS

#: Людські назви категорій за префіксом інструмента.
CATEGORY_ORDER = ("Файли", "Пошук", "Команди", "Git", "Аналіз", "Живий тест", "MCP", "Інше")

CATEGORY_OF = {
    "read_file": "Файли",
    "write_file": "Файли",
    "edit_file": "Файли",
    "append_file": "Файли",
    "list_dir": "Файли",
    "project_tree": "Файли",
    "search_text": "Пошук",
    "find_files": "Пошук",
    "run_command": "Команди",
    "git_status": "Git",
    "git_diff": "Git",
    "python_check": "Аналіз",
    "app_start": "Живий тест",
    "app_stop": "Живий тест",
    "app_restart": "Живий тест",
    "app_status": "Живий тест",
    "app_screenshot": "Живий тест",
    "app_click": "Живий тест",
    "app_type": "Живий тест",
    "app_key": "Живий тест",
}


def builtin_tools(schemas=None) -> list[dict[str, Any]]:
    """Вбудовані інструменти у єдиному вигляді для панелі."""
    items: list[dict[str, Any]] = []
    for schema in TOOL_SCHEMAS if schemas is None else schemas:
        function = schema.get("function") or {}
        name = str(function.get("name") or "")
        if not name:
            continue
        parameters = function.get("parameters") or {}
        properties = parameters.get("properties") or {}
        items.append({
            "name": name,
            "description": str(function.get("description") or ""),
            "source": "вбудований",
            "category": CATEGORY_OF.get(name, "Інше"),
            "params": list(_param_rows(properties, parameters.get("required") or [])),
            "properties": properties,
            "available": True,
        })
    return items


def _param_rows(properties: dict[str, Any], required: list[str]) -> list[tuple[str, str, bool]]:
    """(назва, опис, обов'язковий) для кожного параметра схеми."""
    rows: list[tuple[str, str, bool]] = []
    for key, spec in (properties or {}).items():
        if not isinstance(spec, dict):
            spec = {}
        kind = str(spec.get("type") or "string")
        description = str(spec.get("description") or "")
        label = f"{key} · {kind}" if kind else key
        rows.append((key, description or label, key in required))
    return rows


class ToolsPanel(tk.Frame):
    """Каталог інструментів із формою виклику."""

    def __init__(
        self,
        master: tk.Misc,
        fonts: theme.Theme,
        registry,
        *,
        mcp_manager=None,
        on_status: Optional[Callable[[str], None]] = None,
        on_result: Optional[Callable[[str, bool], None]] = None,
    ) -> None:
        super().__init__(master, bg=theme.BG_ALT, bd=0, highlightthickness=0)
        self.fonts = fonts
        self.registry = registry
        self.mcp_manager = mcp_manager
        self.on_status = on_status
        self.on_result = on_result
        self._query = ""
        self._selected: Optional[str] = None
        self._forms: dict[str, tk.Widget] = {}
        self._forms_owner: Optional[str] = None
        self._drafts: dict[str, dict[str, str]] = {}
        self._category = "Усі"
        self._result_output = ""
        self._result_ok = False
        self._run_btn = None
        self._items: list[dict[str, Any]] = []
        #: Відфільтрований каталог — те, що зараз намальовано.
        self._shown: list[dict[str, Any]] = []
        self._busy = False
        self._queue: "queue.Queue[tuple[bool, str]]" = queue.Queue()
        self._after: Optional[str] = None
        self._build()
        # Насос результатів має зніматись разом із панеллю: інакше
        # запланований ``after`` лишається в Tcl, його команда зникає — і Tk
        # друкує «invalid command name ..._pump», а закриття застосунку
        # падає з «application has been destroyed».
        self.bind("<Destroy>", self._on_destroy, add="+")
        # Відкладено: побудова каталогу читає схеми MCP і створює багато
        # віджетів. У конструкторі це додає час до запуску вікна, хоч
        # панель не видно, поки не перемкнуть розділ.
        self._refresh_job = self.after(0, self.refresh)

    def _on_destroy(self, event=None) -> None:
        if event is not None and getattr(event, "widget", self) is not self:
            return
        self.cancel()
        job = getattr(self, "_refresh_job", None)
        if job is not None:
            try:
                self.after_cancel(job)
            except tk.TclError:
                pass

    # ── побудова ───────────────────────────────────────────────────────────
    def _build(self) -> None:
        self.columnconfigure(0, weight=1)
        self.rowconfigure(3, weight=1)
        head = tk.Frame(self, bg=theme.BG_ALT)
        head.grid(row=0, column=0, sticky="ew", padx=12, pady=(12, 6))
        head.columnconfigure(0, weight=1)
        tk.Label(head, text="Інструменти агента", bg=theme.BG_ALT, fg=theme.FG_BRIGHT,
                 font=theme.font(12, "bold"), anchor="w").grid(row=0, column=0, sticky="ew")
        self.count_label = tk.Label(head, text="", bg=theme.BG_ALT, fg=theme.FG_DIM,
                                    font=theme.font(9), anchor="w", justify="left")
        self.count_label.grid(row=1, column=0, sticky="ew")
        widgets.IconButton(head, "⟳", self.reload, bg=theme.BG_ALT, fg=theme.FG_DIM,
                           tooltip="Оновити каталог").grid(row=0, column=1, rowspan=2)

        search = tk.Frame(self, bg=theme.BG_ALT)
        search.grid(row=1, column=0, sticky="ew", padx=12, pady=(0, 6))
        search.columnconfigure(0, weight=1)
        tk.Label(search, text="Назва або опис інструмента", bg=theme.BG_ALT, fg=theme.FG_DIM,
                 font=theme.font(9), anchor="w").grid(row=0, column=0, sticky="ew")
        self.query_var = tk.StringVar(master=self)
        self.entry = tk.Entry(search, textvariable=self.query_var, bg=theme.BG_INPUT,
            fg=theme.FG, insertbackground=theme.FG_BRIGHT, relief="flat",
            font=theme.font(10), highlightthickness=1, highlightbackground=theme.BORDER,
            highlightcolor=theme.ACCENT)
        self.entry.grid(row=1, column=0, sticky="ew", ipady=5, pady=(4, 0))
        widgets.attach_edit_actions(self.entry)
        self.query_var.trace_add("write", self._on_query)
        self.category_var = tk.StringVar(master=self, value="Усі")
        self.category_combo = ttk.Combobox(search, textvariable=self.category_var,
            values=("Усі", *CATEGORY_ORDER), state="readonly", width=12)
        self.category_combo.grid(row=2, column=0, sticky="ew", pady=(6, 0))
        self.category_var.trace_add("write", self._on_query)

        result = tk.Frame(self, bg=theme.BG_CARD, highlightthickness=1,
                          highlightbackground=theme.BORDER_SOFT)
        result.grid(row=2, column=0, sticky="ew", padx=12, pady=(0, 6))
        self.result_label = tk.Label(result, text="Оберіть інструмент зі списку",
            bg=theme.BG_CARD, fg=theme.FG_DIM, font=theme.font(9),
            justify="left", anchor="w", wraplength=210)
        self.result_label.pack(fill="x", padx=8, pady=6)
        self.result_btn = widgets.HoverLabel(result, "Переглянути результат", self._show_result,
            bg=theme.BG_CARD, fg=theme.ACCENT, font=theme.font(9), padx=8, pady=5)
        self.result_btn.pack(fill="x")
        self.result_btn.configure(state="disabled")
        result.bind("<Configure>", lambda e: self.result_label.configure(
            wraplength=max(60, e.width - 20)), add="+")

        self.scroll = widgets.ScrollFrame(self, bg=theme.BG_ALT)
        self.scroll.grid(row=3, column=0, sticky="nsew", padx=12, pady=(0, 8))
        self.host = self.scroll.inner

    def _show_result(self) -> None:
        if self.on_result is not None:
            self.on_result(self._result_output if self._result_ok else
                           f"ПОМИЛКА: {self._result_output}", self._result_ok)

    # ── дані ───────────────────────────────────────────────────────────────
    def _notify(self, text: str) -> None:
        if self.on_status:
            self.on_status(text)

    def _mcp_items(self) -> list[dict[str, Any]]:
        items: list[dict[str, Any]] = []
        manager = self.mcp_manager
        if manager is None:
            return items
        try:
            catalog = manager.tool_catalog()
        except Exception:  # noqa: BLE001 - MCP не має ламати панель
            return items
        try:
            schemas = {f.get("name"): f.get("parameters") or {}
                       for schema in manager.tool_schemas()
                       for f in [schema.get("function") or {}]}
        except Exception:
            schemas = {}
        for entry in catalog:
            if not isinstance(entry, dict):
                continue
            name = str(entry.get("full_name") or entry.get("name") or "")
            if not name:
                continue
            parameters = schemas.get(name, {})
            properties = parameters.get("properties") or {}
            items.append({
                "name": name,
                "description": str(entry.get("description") or ""),
                "source": f"MCP · {entry.get('server') or 'сервер'}",
                "category": "MCP",
                "params": list(_param_rows(properties, parameters.get("required") or [])),
                "properties": properties,
                "available": True,
            })
        return items

    def collect(self) -> list[dict[str, Any]]:
        """Повний перелік доступних інструментів (вбудовані + MCP)."""
        try:
            schemas = self.registry.tool_schemas()
            items = builtin_tools(schemas if isinstance(schemas, list) else None)
        except Exception:
            items = builtin_tools()
        return items + self._mcp_items()

    def reload(self) -> None:
        self.refresh()

    def refresh(self) -> None:
        self._refresh_job = None
        self._remember_draft()
        self._items = self.collect()
        for child in self.host.winfo_children():
            child.destroy()
        self._forms.clear()
        self._forms_owner = None
        self._run_btn = None

        tokens = self._query.strip().casefold().split()
        shown = [item for item in self._items
                 if (self._category == "Усі" or item["category"] == self._category)
                 and all(token in " ".join(str(item.get(key) or "") for key in
                         ("name", "description", "source", "category")).casefold()
                         for token in tokens)]
        #: Те, що справді намальовано (каталог із застосованим фільтром).
        self._shown = shown
        builtin = sum(1 for item in self._items if item["category"] != "MCP")
        mcp = len(self._items) - builtin
        self.count_label.configure(text=f"Показано {len(shown)} з {len(self._items)} · MCP: {mcp}")

        if not shown:
            tk.Label(self.host, text="Нічого не знайдено.", bg=theme.BG_ALT,
                     fg=theme.FG_FAINT, font=theme.font(9)).pack(
                anchor="w", padx=6, pady=8)
            return

        for category in CATEGORY_ORDER:
            group = [item for item in shown if item["category"] == category]
            if not group:
                continue
            tk.Label(self.host, text=category.upper(), bg=theme.BG_ALT,
                     fg=theme.FG_FAINT, font=theme.font(7, "bold")).pack(
                anchor="w", padx=6, pady=(8, 2))
            for item in group:
                self._tool_card(item)

    def _on_query(self, *_args) -> None:
        self._query = self.query_var.get()
        self._category = self.category_var.get()
        self.refresh()

    @staticmethod
    def _read_field(widget) -> str:
        return widget.get("1.0", "end-1c") if isinstance(widget, tk.Text) else widget.get()

    @staticmethod
    def _write_field(widget, value: str) -> None:
        if isinstance(widget, tk.Text):
            widget.delete("1.0", "end")
            widget.insert("1.0", value)
        else:
            widget.delete(0, "end")
            widget.insert(0, value)

    def _remember_draft(self) -> None:
        if self._forms_owner is not None:
            self._drafts[self._forms_owner] = self.selected_arguments()

    # ── картка інструмента ─────────────────────────────────────────────────
    def _tool_card(self, item: dict[str, Any]) -> None:
        name = item["name"]
        expanded = self._selected == name
        card = tk.Frame(self.host, bg=theme.BG_CARD, bd=0, highlightthickness=1,
                        highlightbackground=theme.ACCENT if expanded else theme.BORDER_SOFT)
        card.pack(fill="x", padx=1, pady=(0, 5))
        card.columnconfigure(0, weight=1)
        title = widgets.HoverLabel(card, ("▾ " if expanded else "▸ ") + name,
            lambda n=name: self._toggle(n), bg=theme.BG_CARD, fg=theme.FG_BRIGHT,
            font=self.fonts.mono_small, padx=8, pady=7, justify="left")
        title.grid(row=0, column=0, sticky="ew")
        description = str(item.get("description") or "")
        source = tk.Label(card, text=str(item.get("source") or ""), bg=theme.BG_CARD,
                          fg=theme.FG_DIM, font=theme.font(9), anchor="w", justify="left")
        source.grid(row=1, column=0, sticky="ew", padx=10)
        summary = tk.Label(card, text=description if expanded else description[:160],
                           bg=theme.BG_CARD, fg=theme.FG_DIM, font=theme.font(9),
                           justify="left", anchor="w", wraplength=240)
        summary.grid(row=2, column=0, sticky="ew", padx=10, pady=(3, 8))
        for widget in (source, summary):
            widget.bind("<ButtonRelease-1>", lambda _e, n=name: self._toggle(n))
            widget.configure(cursor="hand2")
        card.bind("<Configure>", lambda e: [w.configure(wraplength=max(60, e.width - 22))
                   for w in (title, source, summary)], add="+")
        if expanded:
            self._form(card, item)

    def _toggle(self, name: str) -> None:
        self._selected = None if self._selected == name else name
        self.refresh()

    def _form(self, card: tk.Frame, item: dict[str, Any]) -> None:
        body = tk.Frame(card, bg=theme.BG_CARD)
        body.grid(row=3, column=0, sticky="ew", padx=10, pady=(0, 8))
        body.columnconfigure(0, weight=1)
        params = item.get("params") or []
        properties = item.get("properties") or {}
        name = item["name"]
        self._forms_owner = name
        drafts = self._drafts.get(name, {})
        row = 0
        if not params:
            tk.Label(body, text="Без параметрів", bg=theme.BG_CARD, fg=theme.FG_DIM,
                     font=theme.font(9)).grid(row=row, column=0, sticky="w")
            row += 1
        for key, hint, required in params:
            kind = (properties.get(key) or {}).get("type", "string")
            label = f"{key} {'*' if required else ''} · {kind}"
            tk.Label(body, text=label, bg=theme.BG_CARD, fg=theme.FG_DIM,
                     font=theme.font(9), anchor="w", justify="left").grid(
                row=row, column=0, sticky="ew", pady=(4, 2))
            multiline = kind in ("object", "array") or key in (
                "content", "text", "old_string", "new_string", "code", "script")
            options = dict(bg=theme.BG_INPUT, fg=theme.FG, insertbackground=theme.FG_BRIGHT,
                           relief="flat", font=self.fonts.mono_small, bd=0,
                           highlightthickness=1, highlightbackground=theme.BORDER,
                           highlightcolor=theme.ACCENT)
            entry = (tk.Text(body, height=4, width=1, wrap="word", **options)
                     if multiline else tk.Entry(body, width=1, **options))
            entry.grid(row=row + 1, column=0, sticky="ew", ipady=3)
            widgets.attach_edit_actions(entry)
            widgets.Tip(entry, hint)
            self._forms[key] = entry
            self._write_field(entry, drafts.get(key, ""))
            row += 2
        self._run_btn = widgets.HoverLabel(body, "Виконати", lambda n=name: self.run_tool(n),
            bg=theme.BG_ACTIVE, fg=theme.ACCENT, font=theme.font(10, "bold"), pady=7)
        self._run_btn.grid(row=row, column=0, sticky="ew", pady=(8, 3))
        if self._busy or not item.get("available", True):
            self._run_btn.configure(state="disabled")
        widgets.HoverLabel(body, "Заповнити прикладом", lambda n=name: self._fill_example(n),
            bg=theme.BG_CARD, fg=theme.FG_DIM, font=theme.font(9), pady=5).grid(
                row=row + 1, column=0, sticky="ew")

    def _fill_example(self, name: str) -> None:
        """Підставити безпечний приклад значень (щоб було з чого почати)."""
        examples = {
            "read_file": {"path": "main.py"},
            "list_dir": {"path": "."},
            "search_text": {"query": "def "},
            "find_files": {"pattern": "*.py"},
            "project_tree": {"depth": "2"},
            "python_check": {"path": "main.py"},
            "run_command": {"command": "python -m unittest"},
            "write_file": {"path": "нотатка.md", "content": "# Нотатка\n"},
            "edit_file": {"old_string": "TODO", "new_string": "зроблено",
                          "path": "main.py"},
            "append_file": {"path": "нотатка.md", "content": "\nновий рядок\n"},
            "git_diff": {"path": ""},
        }
        preset = examples.get(name, {})
        for key, entry in self._forms.items():
            if key in preset:
                self._write_field(entry, str(preset[key]))

    # ── виклик ─────────────────────────────────────────────────────────────
    def run_tool(self, name: str) -> None:
        """Виконати інструмент у фоні (щоб не підвішувати інтерфейс)."""
        if self._busy:
            self._notify("Інструмент уже виконується.")
            return
        item = next((entry for entry in self._items if entry["name"] == name), None)
        if item is None or not item.get("available", True) or self._forms_owner != name:
            self._notify("Інструмент недоступний. Відкрий його форму.")
            return
        try:
            arguments = self._parse_arguments(item, self.selected_arguments())
        except ValueError as exc:
            self.result_label.configure(text=str(exc), fg=theme.ERROR)
            return
        self._busy = True
        self.result_btn.configure(state="disabled")
        if self._run_btn is not None:
            self._run_btn.configure(state="disabled")
        self._start_pump()
        self.result_label.configure(text=f"Виконую {name}…", fg=theme.ACCENT)
        registry = self.registry
        manager = self.mcp_manager

        def work() -> None:
            try:
                if name.startswith("mcp__") and manager is not None:
                    ok, output = manager.call(name, arguments)
                else:
                    result = registry.call(name, arguments)
                    ok, output = bool(result.ok), str(result.output)
            except Exception as exc:  # noqa: BLE001 - безпечно для потоку
                ok, output = False, f"{type(exc).__name__}: {exc}"
            self._queue.put((ok, output))

        try:
            threading.Thread(target=work, daemon=True).start()
        except Exception as exc:
            self._apply_result(False, str(exc))

    @staticmethod
    def _parse_arguments(item, values: dict[str, str]) -> dict[str, Any]:
        arguments = {}
        properties = item.get("properties") or {}
        for key, _hint, required in item.get("params") or []:
            value = values.get(key, "")
            spec = properties.get(key) or {}
            kind = spec.get("type", "string")
            if not value.strip():
                if required:
                    raise ValueError(f"Заповніть обов'язковий параметр: {key}")
                continue
            try:
                if kind == "integer":
                    converted = int(value)
                elif kind == "number":
                    converted = float(value)
                    if not math.isfinite(converted):
                        raise ValueError()
                elif kind == "boolean":
                    if value.strip().lower() not in ("true", "false"):
                        raise ValueError()
                    converted = value.strip().lower() == "true"
                elif kind in ("array", "object"):
                    converted = json.loads(value)
                    if not isinstance(converted, list if kind == "array" else dict):
                        raise ValueError()
                else:
                    converted = value
                if "enum" in spec and converted not in spec["enum"]:
                    raise ValueError()
            except (ValueError, TypeError) as exc:
                raise ValueError(f"{key}: очікується {kind}") from exc
            arguments[key] = converted
        return arguments

    def _start_pump(self) -> None:
        if self._after is None:
            self._pump()

    def _pump(self) -> None:
        self._after = None
        try:
            while True:
                ok, output = self._queue.get_nowait()
                self._apply_result(ok, output)
        except queue.Empty:
            pass
        finally:
            try:
                if self.winfo_exists() and self._busy:
                    self._after = self.after(120, self._pump)
            except tk.TclError:
                self._after = None

    def _apply_result(self, ok: bool, output: str) -> None:
        self._busy = False
        self._result_output = output
        self._result_ok = ok
        self.result_btn.configure(state="normal" if self.on_result else "disabled")
        if self._run_btn is not None:
            self._run_btn.configure(state="normal")
        head = (output or "").strip().replace("\n", " ")
        if len(head) > 160:
            head = head[:159] + "…"
        try:
            self.result_label.configure(
                text=("✓ " if ok else "✗ ") + (head or "порожній результат"),
                fg=theme.SUCCESS if ok else theme.ERROR,
            )
        except tk.TclError:
            pass
        self._notify(f"Інструмент: {'успішно' if ok else 'помилка'}")
        if self.on_result is not None:
            try:
                self.on_result(output if ok else f"ПОМИЛКА: {output}", ok)
            except Exception as exc:  # noqa: BLE001 - панель не має ламати вікно
                # Результат інструмента губився мовчки — показуємо причину.
                self._notify(f"Не вдалось показати результат: {exc}")

    def cancel(self) -> None:
        if self._after is not None:
            try:
                self.after_cancel(self._after)
            except (tk.TclError, ValueError):
                pass
            self._after = None

    def selected_arguments(self) -> dict[str, Any]:
        """Поточні значення форми (для тестів і налагодження)."""
        return {key: self._read_field(entry) for key, entry in self._forms.items()}


__all__ = ["CATEGORY_OF", "CATEGORY_ORDER", "ToolsPanel", "builtin_tools"]
