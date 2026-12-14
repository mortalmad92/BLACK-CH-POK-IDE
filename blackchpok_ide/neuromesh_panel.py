# CHPOK-STABLE-REVIEW: 2026-12-14 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-04 QA-01 explicit user restoration and serialized panel maintenance.
# Remaining: physical UI/bilingual acceptance, cross-process ownership and hostile filesystem races.
"""Панель NEUROMESH MEMORY: стан пам'яті, пошук, прогноз, обслуговування.

Кожен елемент керування підключений до реального backend'а
(:class:`blackchpok_ide.pcmm.service.Neuromesh`): жодних кнопок, які
«нічого не роблять». Числа беруться з SQLite, точність прогнозу — з
таблиці ``predictions``, токени — з реального tokenizer моделі (або
чесно позначаються як оцінка).

Панель не блокує інтерфейс: важкі операції (консолідація, бекап,
перенесення зі старого RAG, перерахунок векторів) виконуються у
фоновому потоці, а результат повертається через ``queue`` + ``after``.
"""

from __future__ import annotations

import queue
import threading
import time
import tkinter as tk
from tkinter import filedialog, messagebox
from typing import Any, Callable, Optional

from . import theme, widgets

#: Скільки останніх спогадів показуємо у списку.
RECENT_LIMIT = 12
#: Скільки рядків історії подій.
EVENT_LIMIT = 6


class NeuromeshPanel(tk.Frame):
    """Стан і керування пам'яттю NEUROMESH."""

    def __init__(
        self,
        master: tk.Misc,
        fonts: theme.Theme,
        service_provider: Callable[[], Any],
        *,
        on_open_memory: Optional[Callable[[str], None]] = None,
        on_status: Optional[Callable[[str], None]] = None,
        root_provider: Optional[Callable[[], Any]] = None,
    ) -> None:
        super().__init__(master, bg=theme.BG_ALT, bd=0, highlightthickness=0)
        self.fonts = fonts
        self._service_provider = service_provider
        self.on_open_memory = on_open_memory
        self.on_status = on_status
        #: Тека проєкту — потрібна, щоб перевірити факти пакета знань по
        #: СПРАВЖНІХ файлах. Без неї беремо поточну теку процесу.
        self._root_provider = root_provider
        self._queue: "queue.Queue[tuple[str, object]]" = queue.Queue()
        self._after: Optional[str] = None
        self._busy = False
        self._maintenance_busy = False
        self._status: dict[str, Any] = {}
        self._hits: list[dict[str, Any]] = []
        self._results_mode = False
        self._maintenance_open = False
        #: Час останнього повідомлення дії: фонове оновлення не має його
        #: перетирати одразу після натискання кнопки.
        self._last_message_at = 0.0
        self._build()
        self.bind("<Destroy>", self._on_destroy, add="+")
        self.refresh()

    # ── життєвий цикл ──────────────────────────────────────────────────────
    def _on_destroy(self, event=None) -> None:
        if event is not None and getattr(event, "widget", self) is not self:
            return
        if self._after is not None:
            try:
                self.after_cancel(self._after)
            except tk.TclError:
                pass
            self._after = None

    @property
    def service(self):
        return self._service_provider()

    def _say(self, text: str) -> None:
        if self.on_status is not None:
            self.on_status(text)

    def _message(self, text: str) -> None:
        """Показати повідомлення дії, не даючи фоновому оновленню його стерти."""
        self._last_message_at = time.time()
        self.status_line.configure(text=str(text)[:400])
        self._say(text)

    # ── побудова ───────────────────────────────────────────────────────────
    def _build(self) -> None:
        self.columnconfigure(0, weight=1)
        self.rowconfigure(1, weight=1)

        header = tk.Frame(self, bg=theme.BG_ALT)
        header.grid(row=0, column=0, sticky="ew", padx=theme.SPACE_MD, pady=(12, 8))
        header.columnconfigure(0, weight=1)
        tk.Label(header, text="NEUROMESH · Пам'ять", bg=theme.BG_ALT,
                 fg=theme.FG_BRIGHT, font=theme.font(12, "bold"), anchor="w").grid(
            row=0, column=0, sticky="ew")
        widgets.IconButton(header, "⟳", self.refresh, bg=theme.BG_ALT,
                           fg=theme.FG_DIM, tooltip="Оновити стан пам'яті").grid(row=0, column=1)
        tk.Label(header, text="Знання та контекст агента", bg=theme.BG_ALT,
                 fg=theme.FG_DIM, font=theme.font(9), anchor="w").grid(
            row=1, column=0, columnspan=2, sticky="ew")

        # All controls and results share a scrollable body. No fixed-height
        # toolbar can push memories or maintenance actions out of reach.
        self.panel_scroll = widgets.ScrollFrame(self, bg=theme.BG_ALT)
        self.panel_scroll.grid(row=1, column=0, sticky="nsew", padx=theme.SPACE_MD,
                               pady=(0, theme.SPACE_SM))
        body = self.panel_scroll.inner
        overview = tk.Frame(body, bg=theme.BG_CARD, highlightthickness=1,
                            highlightbackground=theme.BORDER_SOFT)
        overview.pack(fill="x", pady=(0, 8))
        self.summary_label = tk.Label(overview, text="Стан ще не перевірено",
                                      bg=theme.BG_CARD, fg=theme.FG_DIM,
                                      font=theme.font(9), anchor="w", justify="left")
        self.summary_label.pack(fill="x", padx=10, pady=10)
        overview.bind("<Configure>", lambda e: self.summary_label.configure(
            wraplength=max(60, e.width - 22)), add="+")

        search_row = tk.Frame(body, bg=theme.BG_ALT)
        search_row.pack(fill="x", pady=(0, 6))
        search_row.columnconfigure(0, weight=1)
        tk.Label(search_row, text="Пошук у пам'яті", bg=theme.BG_ALT, fg=theme.FG_DIM,
                 font=theme.font(9), anchor="w").grid(row=0, column=0, columnspan=2, sticky="ew")
        self.query_var = tk.StringVar(master=self)
        self.query_entry = tk.Entry(search_row, textvariable=self.query_var, bg=theme.BG_INPUT,
                         fg=theme.FG, insertbackground=theme.FG, relief="flat",
                         font=theme.font(10), highlightthickness=1,
                         highlightbackground=theme.BORDER_SOFT, highlightcolor=theme.ACCENT)
        self.query_entry.grid(row=1, column=0, sticky="ew", ipady=5, padx=(0, 4), pady=(4, 0))
        self.query_entry.bind("<Return>", lambda _e: self.run_search())
        widgets.attach_edit_actions(self.query_entry)
        self.search_btn = widgets.HoverLabel(search_row, "Знайти", self.run_search,
            bg=theme.BG_ACTIVE, fg=theme.ACCENT, font=theme.font(9), padx=6, pady=6)
        self.search_btn.grid(row=1, column=1, sticky="ew", pady=(4, 0))
        self.predict_btn = widgets.HoverLabel(body, "Прогноз контексту", self.run_predict,
            bg=theme.BG_CARD, font=theme.font(9), padx=8, pady=6)
        self.predict_btn.pack(fill="x", pady=(0, 6))

        self.maintenance_btn = widgets.HoverLabel(body, "▸ Обслуговування пам'яті",
            self._toggle_maintenance, bg=theme.BG_CARD, fg=theme.FG_DIM,
            font=theme.font(10, "bold"), padx=8, pady=6)
        self.maintenance_btn.pack(fill="x")
        self.maintenance_host = tk.Frame(body, bg=theme.BG_CARD)
        self.maintenance_buttons = []
        for label, command, tip in (
            ("Консолідація", self.run_consolidate, "Злити дублікати й знайти конфлікти"),
            ("Резервна копія", self.run_backup, "Створити резервну копію через SQLite Backup API"),
            ("Відновити копію / Restore", self.run_restore,
             "Вибрати резервну копію та підтвердити відновлення / Select and confirm"),
            ("Імпорт зі старого RAG", self.run_migrate, "Перенести спогади з rag_memory"),
            ("Знання проєкту", self.run_seed_knowledge, "Записати перевірені факти про проєкт"),
            ("Перевірка цілісності", self.run_integrity_check, "Перевірити цілісність SQLite"),
            ("Індексація векторів", self.run_reindex_vectors, "Побудувати відсутні вектори пам'яті"),
        ):
            button = widgets.HoverLabel(self.maintenance_host, label, command,
                bg=theme.BG_CARD, font=theme.font(9), padx=10, pady=6)
            button.pack(fill="x", padx=4, pady=1)
            widgets.Tip(button, tip)
            self.maintenance_buttons.append(button)

        self.status_line = tk.Label(body, text="", bg=theme.BG_ALT, fg=theme.FG_DIM,
                                    font=theme.font(9), anchor="w", justify="left")
        self.status_line.pack(fill="x", pady=(6, 4))
        results_head = tk.Frame(body, bg=theme.BG_ALT)
        results_head.pack(fill="x", pady=(8, 4))
        self.results_title = tk.Label(results_head, text="Останні спогади",
                                       bg=theme.BG_ALT, fg=theme.FG_BRIGHT,
                                       font=theme.font(10, "bold"), anchor="w")
        self.results_title.pack(side="left", fill="x", expand=True)
        self.recent_btn = widgets.HoverLabel(results_head, "До списку", self._show_recent,
            bg=theme.BG_ALT, fg=theme.ACCENT, font=theme.font(8), padx=4)
        self.list_host = tk.Frame(body, bg=theme.BG_ALT)
        self.list_host.pack(fill="both", expand=True)
        body.bind("<Configure>", lambda e: self.status_line.configure(
            wraplength=max(60, e.width - 8)), add="+")

    def _toggle_maintenance(self) -> None:
        self._maintenance_open = not self._maintenance_open
        self.maintenance_btn.configure(text=("▾" if self._maintenance_open else "▸")
                                       + " Обслуговування пам'яті")
        if self._maintenance_open:
            self.maintenance_host.pack(fill="x", after=self.maintenance_btn)
        else:
            self.maintenance_host.pack_forget()

    def _show_recent(self) -> None:
        self._results_mode = False
        self.results_title.configure(text="Останні спогади")
        self.recent_btn.pack_forget()
        self._render_recent(self._status.get("recent") or [])

    # ── оновлення ──────────────────────────────────────────────────────────
    def refresh(self) -> None:
        service = self.service
        if service is None:
            self.summary_label.configure(text="Пам'ять недоступна.")
            return
        if self._busy:
            return
        self._busy = True

        def work() -> None:
            try:
                self._queue.put(("status", service.status()))
            except Exception as exc:             # noqa: BLE001 - панель не має падати
                self._queue.put(("error", str(exc)))
            finally:
                self._busy = False

        threading.Thread(target=work, daemon=True, name="neuromesh-status").start()
        self._schedule_pump()

    def _schedule_pump(self) -> None:
        if self._after is None:
            self._after = self.after(80, self._pump)

    def _pump(self) -> None:
        self._after = None
        try:
            while True:
                kind, payload = self._queue.get_nowait()
                if kind == "status":
                    self._apply_status(payload)          # type: ignore[arg-type]
                elif kind == "hits":
                    self._apply_hits(payload)            # type: ignore[arg-type]
                elif kind == "message":
                    self._message(str(payload))
                elif kind == "error":
                    self._message(f"✗ {payload}")
                elif kind == "reload":
                    self.refresh()
                elif kind == "maintenance_done":
                    self._maintenance_busy = False
                    self.refresh()
        except queue.Empty:
            pass
        if self.winfo_exists() and self._after is None:
            self._after = self.after(120, self._pump)

    def _apply_status(self, status: dict[str, Any]) -> None:
        self._status = status or {}
        counts = self._status.get("counts") or {}
        prediction = self._status.get("prediction") or {}
        tokens = self._status.get("tokens") or {}
        vectors = self._status.get("vectors") or {}
        lines = [
            f"{counts.get('memories', 0)} спогадів · {counts.get('links', 0)} зв'язків",
            f"конфліктів: {counts.get('conflicts', 0)} · з векторами: "
            f"{counts.get('with_vectors', 0)}",
            f"точність прогнозу: {prediction.get('precision', 0)} "
            f"({prediction.get('samples', 0)} вимірів)",
            f"токени: {'точні' if tokens.get('exact') else 'оцінка'} · "
            f"вектори: {'готові' if vectors.get('ready') else 'немає'}",
        ]
        self.summary_label.configure(text="\n".join(lines))
        if not self._results_mode:
            self._render_recent(self._status.get("recent") or [])
        events = self._status.get("events") or []
        # Повідомлення дії (пошук, бекап, консолідація) важливіше за
        # «останню подію» й має жити хоча б кілька секунд.
        if events and (time.time() - self._last_message_at) > 5.0:
            last = events[0]
            self.status_line.configure(
                text=f"остання подія: {last.get('action')} — "
                     f"{str(last.get('detail'))[:120]}")

    def _render_recent(self, memories: list[dict[str, Any]]) -> None:
        for child in self.list_host.winfo_children():
            child.destroy()
        if not memories:
            tk.Label(self.list_host, text="Спогадів ще немає.", bg=theme.BG_ALT,
                     fg=theme.FG_FAINT, font=theme.font(8), anchor="w").pack(
                fill="x", padx=theme.SPACE_SM, pady=theme.SPACE_SM)
            return
        for memory in memories[:RECENT_LIMIT]:
            self._memory_card(memory)

    def _memory_card(self, memory: dict[str, Any]) -> None:
        card = tk.Frame(self.list_host, bg=theme.BG_CARD, bd=0, highlightthickness=1,
                        highlightbackground=theme.BORDER_SOFT)
        card.pack(fill="x", pady=3, padx=1)
        title = (f"{memory.get('kind')} · {memory.get('confidence')} · "
                 f"{str(memory.get('id'))[-6:]}")
        heading = tk.Label(card, text=title, bg=theme.BG_CARD, fg=theme.ACCENT,
                 font=theme.font(9, "bold"), anchor="w", justify="left")
        heading.pack(fill="x", padx=10, pady=(8, 3))
        text = str(memory.get("content") or "")
        body = text if len(text) <= 220 else text[:220] + "…"
        label = tk.Label(card, text=body, bg=theme.BG_CARD, fg=theme.FG,
                         font=theme.font(10), anchor="w", justify="left",
                         wraplength=250)
        label.pack(fill="x", padx=10, pady=(0, 8))
        card.bind("<Configure>", lambda e: [w.configure(wraplength=max(60, e.width - 22))
                   for w in (heading, label)], add="+")
        if self.on_open_memory is not None:
            target_id = str(memory.get("id") or "")
            for widget in (card, heading, label):
                widget.bind("<ButtonRelease-1>", lambda _e, mid=target_id:
                            self.on_open_memory(mid))
                try:
                    widget.configure(cursor="hand2")
                except tk.TclError:
                    pass

    def _apply_hits(self, payload: dict[str, Any]) -> None:
        self._hits = payload.get("hits") or []
        self._results_mode = True
        self.results_title.configure(text=f"Результати ({len(self._hits)})")
        self.recent_btn.pack(side="right")
        policy = payload.get("policy") or ""
        for child in self.list_host.winfo_children():
            child.destroy()
        if not self._hits:
            tk.Label(self.list_host, text="Нічого не знайдено.", bg=theme.BG_ALT,
                     fg=theme.FG_FAINT, font=theme.font(8), anchor="w").pack(
                fill="x", padx=theme.SPACE_SM, pady=theme.SPACE_SM)
            return
        tk.Label(self.list_host, text=f"політика: {policy}", bg=theme.BG_ALT,
                 fg=theme.FG_FAINT, font=theme.font(7), anchor="w").pack(
            fill="x", padx=theme.SPACE_SM)
        for hit in self._hits[:RECENT_LIMIT]:
            memory = dict(hit.get("memory") or {})
            memory["confidence"] = memory.get("confidence", 0)
            self._memory_card(memory)
            reason = tk.Label(self.list_host, text=f"↳ {hit.get('explanation')}",
                              bg=theme.BG_ALT, fg=theme.FG_FAINT,
                              font=theme.font(7), anchor="w", justify="left",
                              wraplength=250)
            reason.pack(fill="x", padx=theme.SPACE_SM)

    # ── дії ────────────────────────────────────────────────────────────────
    def run_search(self) -> None:
        service = self.service
        query = self.query_var.get().strip()
        if service is None or not query:
            self._message("Пам'ять недоступна." if service is None else "Введи пошуковий запит.")
            return
        self._message(f"Пошук у пам'яті: {query}")

        def work() -> None:
            try:
                self._queue.put(("hits", service.search(query, limit=RECENT_LIMIT)))
            except Exception as exc:             # noqa: BLE001
                self._queue.put(("error", str(exc)))

        threading.Thread(target=work, daemon=True, name="neuromesh-search").start()
        self._schedule_pump()

    def run_predict(self) -> None:
        service = self.service
        if service is None:
            self._message("Пам'ять NEUROMESH недоступна.")
            return
        query = self.query_var.get().strip()
        self._message("Прогнозую потрібний контекст…")

        def work() -> None:
            try:
                data = service.predict(query=query, limit=8)
                reason = data.get("reason") or "сигналів мало"
                files = ", ".join(data.get("files") or []) or "—"
                self._queue.put(("hits", {
                    "policy": f"прогноз ({data.get('confidence', 0)}): {reason}",
                    "hits": data.get("memories") or [],
                }))
                self._queue.put(("message", f"Прогноз: {reason}; файли: {files}"))
            except Exception as exc:             # noqa: BLE001
                self._queue.put(("error", str(exc)))

        threading.Thread(target=work, daemon=True, name="neuromesh-predict").start()
        self._schedule_pump()

    def _launch_maintenance(self, work: Callable[[], None], name: str) -> bool:
        # Admission occurs on the UI thread. Release only when the worker
        # actually finishes; queued clicks cannot start a second mutation.
        if self._maintenance_busy:
            self._message("Інша операція пам'яті ще виконується.")
            return False
        self._maintenance_busy = True

        def guarded() -> None:
            try:
                work()
            finally:
                self._queue.put(("maintenance_done", None))

        try:
            threading.Thread(target=guarded, daemon=True,
                             name=f"neuromesh-{name}").start()
        except Exception as exc:
            self._maintenance_busy = False
            self._message(f"✗ {exc}")
            return False
        self._schedule_pump()
        return True

    def run_consolidate(self) -> None:
        service = self.service
        if service is None:
            self._message("Пам'ять NEUROMESH недоступна.")
            return
        self._say("Консолідую пам'ять…")

        def work() -> None:
            try:
                report = service.consolidate()
                self._queue.put(("message",
                                 "Консолідація: злито "
                                 f"{len(report.get('merged') or [])}, застарілих "
                                 f"{len(report.get('superseded') or [])}, конфліктів "
                                 f"{report.get('contradictions', 0)}."))
                self._queue.put(("reload", None))
            except Exception as exc:             # noqa: BLE001
                self._queue.put(("error", str(exc)))

        self._launch_maintenance(work, "consolidate")

    def run_backup(self) -> None:
        service = self.service
        if service is None:
            self._message("Пам'ять NEUROMESH недоступна.")
            return
        self._say("Створюю бекап пам'яті…")

        def work() -> None:
            try:
                data = service.backup()
                self._queue.put(("message", f"Бекап: {data['path']} "
                                            f"({data['size_bytes']} байт)"))
                self._queue.put(("reload", None))
            except Exception as exc:             # noqa: BLE001
                self._queue.put(("error", str(exc)))

        self._launch_maintenance(work, "backup")

    def run_restore(self) -> None:
        """Restore only after a local file choice and explicit human approval."""
        service = self.service
        if service is None or not callable(getattr(service, "restore", None)):
            self._message("Відновлення пам'яті недоступне / Restore unavailable.")
            return
        if self._maintenance_busy:
            self._message("Інша операція пам'яті ще виконується.")
            return
        source = filedialog.askopenfilename(
            parent=self, title="Резервна копія NEUROMESH / Select backup",
            filetypes=[("SQLite backup", "*.db"), ("All files", "*")])
        if not source:
            return
        approved = messagebox.askyesno(
            "Відновити пам'ять / Restore memory",
            "Поточну базу буде замінено після перевірки копії. "
            "Перед цим буде створено страхову копію.\n"
            "Current memory will be replaced after verification and a safety backup.\n\n"
            f"{source}\n\nПродовжити? / Continue?",
            default=messagebox.NO, parent=self)
        if not approved:
            return
        if self.service is not service:
            self._message("Сервіс пам'яті змінився / Memory service changed.")
            return

        def work() -> None:
            try:
                if service.restore(source) is True:
                    self._queue.put(("message", "Пам'ять відновлено / Memory restored."))
                else:
                    self._queue.put(("error", "Відновлення не підтверджено / Restore not confirmed."))
            except Exception as exc:
                self._queue.put(("error", str(exc)))

        self._launch_maintenance(work, "restore")

    def run_migrate(self) -> None:
        service = self.service
        if service is None:
            self._message("Пам'ять NEUROMESH недоступна.")
            return
        self._say("Переношу спогади зі старого RAG…")

        def work() -> None:
            try:
                data = service.migrate_legacy_rag()
                self._queue.put(("message",
                                 f"Перенесено {data['imported']} (дублів "
                                 f"{data['skipped']}) з "
                                 f"{', '.join(data.get('sources') or []) or 'нічого'}"))
                self._queue.put(("reload", None))
            except Exception as exc:             # noqa: BLE001
                self._queue.put(("error", str(exc)))

        self._launch_maintenance(work, "migrate")

    def run_seed_knowledge(self) -> None:
        """Записати в пам'ять перевірені знання про проєкт.

        Ті самі факти, які агент отримує на старті: як запускати тести, де
        що лежить, які правила ламати не можна. Кнопка потрібна, щоб це
        можна було зробити вручну після змін у проєкті — факт із невдалою
        перевіркою не пишеться, а показується як застарілий.
        """
        service = self.service
        if service is None:
            self._message("Пам'ять NEUROMESH недоступна.")
            return
        root = self._project_root()
        if root is None:
            self._message("Спершу відкрий робочу теку проєкту.")
            return
        self._say("Записую знання проєкту в пам'ять…")

        def work() -> None:
            try:
                from . import knowledge_pack

                report = knowledge_pack.seed(service, root)
                text = report.describe()
                if report.stale:
                    text += (" Перевірка не пройшла (файли змінились): "
                             + ", ".join(report.stale[:5]) + ".")
                self._queue.put(("message", text))
                self._queue.put(("reload", None))
            except Exception as exc:             # noqa: BLE001
                self._queue.put(("error", str(exc)))

        self._launch_maintenance(work, "knowledge")

    def _project_root(self):
        """Use only an explicitly bound project, never the process cwd."""
        from pathlib import Path

        if self._root_provider is None:
            return None
        try:
            raw = self._root_provider()
            root = Path(raw) if raw else None
            return root if root is not None and root.is_dir() else None
        except (OSError, ValueError, TypeError):
            return None

    def _run_maintenance(self, method: str, label: str) -> None:
        service = self.service
        if service is None:
            self._message("Пам'ять NEUROMESH недоступна.")
            return
        operation = getattr(service, method, None)
        if not callable(operation):
            self._message(f"{label}: операція недоступна у сервісі пам'яті.")
            return
        self._message(f"{label}…")

        def work() -> None:
            try:
                result = operation()
                prefix = "Помилка" if isinstance(result, dict) and result.get("ok") is False else "Результат"
                self._queue.put(("message", f"{label}: {prefix}: {result}"))
                self._queue.put(("reload", None))
            except Exception as exc:
                self._queue.put(("error", f"{label}: {exc}"))

        self._launch_maintenance(work, method)

    def run_integrity_check(self) -> None:
        self._run_maintenance("integrity", "Цілісність пам'яті")

    def run_reindex_vectors(self) -> None:
        self._run_maintenance("reindex_vectors", "Індексація векторів")

__all__ = ["NeuromeshPanel", "RECENT_LIMIT"]
