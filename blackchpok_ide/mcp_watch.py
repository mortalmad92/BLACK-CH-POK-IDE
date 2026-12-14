# CHPOK-STABLE-REVIEW: 2026-12-14 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-03 QA-01 cancellable watchdog and exact manager-owned recovery.
# Pass 138: serialized inspection, exact client reports, refresh validated routes, bounded recovery.
# Remaining: real external MCP acceptance and descendant process containment.
"""Наглядач за MCP-серверами: здоров'я, зависання, відновлення.

Навіщо. ``McpManager.start_all`` вважає сервер робочим, якщо ``initialize``
не кинув виняток. Це слабка перевірка:

* сервер може стартувати з мертвими змінними середовища (як у цьому проєкті,
  де ``.cursor/mcp.json`` посилався на LM Studio на порту 1235) — статус
  «працює», а виклики не працюють;
* дочірній процес може померти через годину — ніхто цього не помітить;
* завислий сервер (не відповідає на запит) виглядає як живий.

Наглядач періодично перевіряє КОЖЕН сервер і:

1. виявляє смерть процесу;
2. виявляє зависання (перевірка відповіді з таймаутом);
3. перезапускає з обмеженою кількістю спроб;
4. повторно реєструє інструменти;
5. веде діагностику (остання помилка, кількість спроб, час перевірки).

ГОЛОВНЕ ПРАВИЛО: **успішно працюючий сервер не чіпаємо**. Перезапуск лише
тоді, коли є доведена проблема.

Модуль не залежить від tkinter.
"""

from __future__ import annotations

import copy
import logging
import threading
import time
from dataclasses import dataclass, field
from typing import Any, Callable, Optional

LOG = logging.getLogger("blackchpok.mcpwatch")

#: Скільки разів перезапускати сервер (з наростаючою паузою).
MAX_RESTARTS = 3
#: Паузи між спробами перезапуску (секунди).
BACKOFF = (2.0, 5.0, 15.0)
#: Через скільки секунд після перезапуску вважати сервер «під підозрою».
SUSPECT_SECONDS = 30.0

HEALTHY = "працює"
DEAD = "процес завершився"
HUNG = "не відповідає"
DISABLED = "вимкнено"
RECOVERED = "відновлено"
FAILED = "не вдалось відновити"


@dataclass
class Health:
    """Стан одного MCP-сервера."""

    name: str
    status: str = HEALTHY
    ok: bool = True
    restarts: int = 0
    checked_at: float = 0.0
    last_error: str = ""
    tools: int = 0
    detail: str = ""

    def summary(self) -> str:
        parts = [f"{self.name}: {self.status}"]
        if self.tools:
            parts.append(f"інструментів {self.tools}")
        if self.restarts:
            parts.append(f"перезапусків {self.restarts}")
        if self.last_error:
            parts.append(self.last_error[:90])
        return " · ".join(parts)


@dataclass
class WatchReport:
    """Підсумок одного циклу перевірки."""

    checked: int = 0
    healthy: int = 0
    restarted: list[str] = field(default_factory=list)
    failed: list[str] = field(default_factory=list)
    skipped: list[str] = field(default_factory=list)

    def text(self) -> str:
        if not self.checked:
            return "MCP: серверів немає"
        parts = [f"MCP: {self.healthy} з {self.checked} працює"]
        if self.restarted:
            parts.append(f"перезапущено: {', '.join(self.restarted)}")
        if self.failed:
            parts.append(f"не вдалось: {', '.join(self.failed)}")
        return " · ".join(parts)


class Watcher:
    """Періодична перевірка й відновлення MCP-серверів."""

    def __init__(self, manager: Any, *, interval: float = 45.0,
                 on_status: Optional[Callable[[str], None]] = None) -> None:
        self.manager = manager
        self.interval = max(5.0, float(interval))
        self.on_status = on_status
        self._thread: Optional[threading.Thread] = None
        self._stop = threading.Event()
        self._lock = threading.RLock()
        self._health: dict[str, Health] = {}
        self._health_clients: dict[str, Any] = {}
        self._check_lock = threading.Lock()
        self._configs: dict[str, Any] = {}
        #: Коли сервер перезапускали — щоб не смикати його повторно.
        self._restarted_at: dict[str, float] = {}

    # ── реєстрація конфігів ────────────────────────────────────────────────

    def remember(self, configs: list[Any]) -> None:
        """Запам'ятати конфіги, щоб уміти перезапустити сервер."""
        with self._lock:
            self._configs = {
                str(config.name).strip(): config for config in configs or []
                if str(getattr(config, "name", "") or "").strip()
            }

    # ── життєвий цикл ──────────────────────────────────────────────────────

    def start(self) -> None:
        with self._lock:
            if self._thread is not None and self._thread.is_alive():
                return
            self._stop.clear()
            self._thread = threading.Thread(target=self._run, daemon=True,
                                            name="mcp-watchdog")
            self._thread.start()

    def stop(self) -> None:
        with self._lock:
            self._stop.set()
            # Keep the thread reference until it actually exits. Do not
            # clear the cancellation event under an older live worker.

    @property
    def running(self) -> bool:
        return self._thread is not None and self._thread.is_alive()

    def _run(self) -> None:
        # Перша перевірка — не одразу: сервери щойно стартували.
        if self._stop.wait(min(20.0, self.interval)):
            return
        while not self._stop.is_set():
            try:
                self.check_once()
            except Exception:  # noqa: BLE001 - наглядач не має падати
                LOG.exception("Цикл MCP-watchdog впав")
            if self._stop.wait(self.interval):
                break

    # ── перевірка ──────────────────────────────────────────────────────────

    def check_once(self) -> WatchReport:
        """Serialize inspection and publish only reports for current clients."""
        report = WatchReport()
        if not self._check_lock.acquire(blocking=False):
            return report
        try:
            servers = self.manager.watch_snapshot()
            with self._lock:
                for name in list(self._health):
                    if servers.get(name) is not self._health_clients.get(name):
                        self._health.pop(name, None)
                        self._health_clients.pop(name, None)
                        self._restarted_at.pop(name, None)
            for name, client in servers.items():
                if self._stop.is_set():
                    break
                report.checked += 1
                health = self._inspect(name, client)
                if self._stop.is_set() or self.manager.watch_snapshot().get(name) is not client:
                    report.skipped.append(name)
                    continue
                with self._lock:
                    previous = self._health.get(name)
                    if previous is not None and self._health_clients.get(name) is client:
                        health.restarts = previous.restarts
                current = client
                if health.status == DISABLED:
                    report.skipped.append(name)
                elif health.ok:
                    report.healthy += 1
                else:
                    current, recovered = self._recover(name, client, health)
                    if recovered:
                        report.restarted.append(name)
                    else:
                        report.failed.append(name)
                if (current is not None and not self._stop.is_set()
                        and self.manager.watch_snapshot().get(name) is current):
                    with self._lock:
                        self._health[name] = health
                        self._health_clients[name] = current
            if not self._stop.is_set() and (report.restarted or report.failed):
                self._notify(report.text())
            return report
        finally:
            self._check_lock.release()

    def _inspect(self, name: str, client: Any) -> Health:
        """Use the same validated catalog for health and agent dispatch."""
        health = Health(name=name, checked_at=time.time())
        try:
            config = getattr(client, "config", None)
            if config is not None and not getattr(config, "enabled", True):
                health.status = DISABLED
                health.ok = False
                return health
            if not client.running:
                health.status = DEAD
                health.ok = False
                health.last_error = "процес завершився"
                return health
            tools = client.refresh_tools()
            health.tools = len(tools)
            # Only a genuinely callable catalog is healthy, not a raw list.
            if not tools or not client.tool_schemas():
                health.status = "без доступних інструментів"
                health.ok = False
                health.last_error = "сервер не повернув доступних інструментів"
                return health
            health.status = HEALTHY
            health.ok = True
            return health
        except Exception:
            health.ok = False
            health.status = HUNG
            health.last_error = "перевірка каталогу не вдалася"
            return health

    def _recover(self, name: str, client: Any, health: Health) -> tuple[Any, bool]:
        with self._lock:
            restarted_at = self._restarted_at.get(name, 0.0)
        if restarted_at and time.monotonic() - restarted_at < SUSPECT_SECONDS:
            health.status = FAILED
            health.last_error = "цикл падінь, повторю пізніше"
            return client, False
        if health.restarts >= MAX_RESTARTS:
            health.status = FAILED
            health.last_error = f"вичерпано спроби ({MAX_RESTARTS})"
            return client, False
        pause = BACKOFF[min(health.restarts, len(BACKOFF) - 1)]
        if self._stop.wait(pause):
            return None, False
        if self.manager.watch_snapshot().get(name) is not client:
            return None, False
        health.restarts += 1
        try:
            new_client = self.manager.restart_if_current(name, client, self._stop)
        except Exception:
            health.status = FAILED
            health.last_error = "перезапуск відхилено"
            return client, False
        if (new_client is None or self._stop.is_set()
                or self.manager.watch_snapshot().get(name) is not new_client):
            return None, False
        with self._lock:
            self._restarted_at[name] = time.monotonic()
        # Failed replacements count too; otherwise repeated failed starts
        # can reset the retry counter on every new object.
        fresh = self._inspect(name, new_client)
        health.tools = fresh.tools
        health.ok = fresh.ok
        health.status = RECOVERED if fresh.ok else FAILED
        health.last_error = fresh.last_error
        health.checked_at = fresh.checked_at
        return new_client, fresh.ok

    # ── діагностика ────────────────────────────────────────────────────────

    def report(self) -> list[Health]:
        current = self.manager.watch_snapshot()
        with self._lock:
            return [copy.deepcopy(health) for name, health in self._health.items()
                    if current.get(name) is self._health_clients.get(name)
                    and not self._stop.is_set()]

    def diagnostics(self) -> str:
        """Багаторядковий звіт для панелі «Діагностика»."""
        items = self.report()
        if not items:
            return "MCP: серверів не підключено, перевірок ще не було."
        lines = ["Стан MCP-серверів:"]
        for health in items:
            mark = "✓" if health.ok else "✗"
            lines.append(f" {mark} {health.summary()}")
            if health.detail:
                lines.append(f"     {health.detail}")
        return "\n".join(lines)

    def _notify(self, text: str) -> None:
        if not self.on_status:
            return
        try:
            self.on_status(text)
        except Exception:  # noqa: BLE001 - інтерфейс не має ламати наглядач
            LOG.debug("on_status наглядача впав", exc_info=True)


__all__ = [
    "BACKOFF",
    "DEAD",
    "DISABLED",
    "FAILED",
    "HEALTHY",
    "HUNG",
    "Health",
    "MAX_RESTARTS",
    "RECOVERED",
    "SUSPECT_SECONDS",
    "WatchReport",
    "Watcher",
]
