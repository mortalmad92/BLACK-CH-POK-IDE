# CHPOK-STABLE-REVIEW: 2026-12-14 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-03 SEC-01 QA-01 exact advertised MCP tool routing and collision rejection.
# Pass 122: bounded stdio frames, strict response parsing and process identity fencing.
# Pass 123: authoritative manager restart/removal fencing and retained failed-stop handles.
# Pass 124: validate negotiated handshake and fence complete paginated catalog publication.
# Pass 133: bounded stdin admission and communication; stalled writer quarantines child.
# Pass 134: bind dispatch admission to exact child and catalog revision; latch alias reuse.
# Pass 135: strict workspace config reader and revocable exact launch admission.
# Pass 136: atomic grant epoch, final process admission check and stale health fencing.
# Pass 139: exact model-turn route snapshot with manager/child/catalog admission fences.
# Pass 140: retain transport ownership until all old readers and writers retire.
# Pass 147: preserve exact workspace parser source evidence through review and grant.
# Remaining: OS-level descendant process containment, executable/dependency integrity and physical MCP acceptance.
"""Клієнт MCP (Model Context Protocol) для BlackChpok IDE — лише stdlib.

Транспорт — stdio: кожен рядок stdin/stdout є одним JSON-RPC 2.0 об'єктом.
Модуль не імпортує tkinter і безпечний для імпорту з тестів та консольних
перевірок (`python main.py --selftest`).

Можливості:

* запуск сервера як дочірнього процесу та ініціалізація (handshake);
* ``tools/list`` з пагінацією через ``cursor``;
* ``tools/call`` з перетворенням MCP-контенту на звичайний текст;
* перетворення MCP-інструментів на OpenAI-схеми з простором імен
  ``mcp__<сервер>__<інструмент>``;
* менеджер кількох серверів для UI.

Приклад::

    from blackchpok_ide.mcp_client import McpClient, McpServerConfig

    client = McpClient(McpServerConfig(name="fs", command="node", args=["fs.js"]))
    client.start()
    client.initialize()
    ok, text = client.call_tool("read_file", {"path": "a.txt"})
    client.stop()
"""

from __future__ import annotations

import copy
import hashlib
import json
import logging
import math
import os
import re
import subprocess
import threading
import time
from collections import deque
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable, Iterable

LOG = logging.getLogger("blackchpok.mcp")

PROTOCOL_VERSION = "2025-06-18"
SUPPORTED_PROTOCOL_VERSIONS = frozenset(("2024-11-05", "2025-03-26", PROTOCOL_VERSION))
CLIENT_INFO: dict[str, str] = {"name": "BlackChpokIDE", "version": "1.0"}

STDERR_TAIL_LINES = 60
MAX_STDOUT_CHARS = 2 * 1024 * 1024
MAX_STDERR_CHARS = 4096
MAX_PENDING = 64
MAX_PAGES = 5
MAX_TOOLS = 1024
MAX_ALIAS_HISTORY = 4096
MAX_WORKSPACE_CONFIG_BYTES = 128 * 1024
MAX_WORKSPACE_SERVERS = 16
MAX_CURSOR_CHARS = 4096
NAME_LIMIT = 64
NAMESPACE_PREFIX = "mcp__"

__all__ = [
    "CLIENT_INFO",
    "MAX_PAGES",
    "McpClient",
    "McpError",
    "McpManager",
    "McpServerConfig",
    "PROTOCOL_VERSION",
    "content_to_text",
    "namespaced_tool_name",
    "sanitize_server_name",
]


# ─────────────────────────────────────────────────────────────────────────────
# Допоміжні перетворення (усі терпимі до «сміття» у конфігурації)
# ─────────────────────────────────────────────────────────────────────────────


def _as_text(value: Any) -> str:
    """Перетворити будь-що на рядок без винятків."""
    if value is None:
        return ""
    if isinstance(value, str):
        return value.strip()
    if isinstance(value, bool):
        return "1" if value else "0"
    if isinstance(value, (int, float)):
        return str(value)
    return ""


def _as_args(value: Any) -> list[str]:
    """Аргументи команди: список, рядок або щось інше."""
    if isinstance(value, (list, tuple)):
        result: list[str] = []
        for item in value:
            if item is None:
                continue
            text = item if isinstance(item, str) else str(item)
            if text:
                result.append(text)
        return result
    if isinstance(value, str):
        return [part for part in value.split() if part]
    return []


def _as_env(value: Any) -> dict[str, str]:
    """Змінні середовища: лише dict, ключі та значення — рядки."""
    if not isinstance(value, dict):
        return {}
    result: dict[str, str] = {}
    for key, item in value.items():
        if key is None or item is None:
            continue
        result[str(key)] = item if isinstance(item, str) else str(item)
    return result


def _as_bool(value: Any, default: bool = True) -> bool:
    """Логічне значення з рядків/чисел; невідоме — ``default``."""
    if isinstance(value, bool):
        return value
    if isinstance(value, (int, float)):
        return bool(value)
    if isinstance(value, str):
        text = value.strip().lower()
        if text in {"1", "true", "yes", "on", "так", "увімк", "вкл"}:
            return True
        if text in {"0", "false", "no", "off", "ні", "вимк", "викл"}:
            return False
    return default


def _sanitize(part: str) -> str:
    """Лишити в назві тільки ``[A-Za-z0-9_]``, стиснувши повтори ``_``."""
    text = re.sub(r"[^A-Za-z0-9_]+", "_", str(part))
    text = re.sub(r"_{2,}", "_", text)
    return text.strip("_")


def sanitize_server_name(name: str) -> str:
    """Безпечна частина назви сервера для простору імен інструментів."""
    return _sanitize(name) or "server"


def namespaced_tool_name(server: str, tool: str) -> str:
    """Побудувати ``mcp__<сервер>__<інструмент>`` (не довше 64 символів).

    За можливості зберігаються і префікс ``mcp__``, і назва інструмента;
    якщо місця бракує — спершу коротшає назва інструмента, потім сервера.
    """
    server_part = sanitize_server_name(server)
    tool_part = _sanitize(tool) or "tool"
    prefix = f"{NAMESPACE_PREFIX}{server_part}__"
    if len(prefix) + len(tool_part) <= NAME_LIMIT:
        return prefix + tool_part
    room = NAME_LIMIT - len(prefix)
    if room >= 1:
        return prefix + tool_part[:room]
    room = NAME_LIMIT - len(NAMESPACE_PREFIX) - 2 - 1
    server_part = server_part[: max(1, room)]
    prefix = f"{NAMESPACE_PREFIX}{server_part}__"
    room = NAME_LIMIT - len(prefix)
    if room <= 0:
        return prefix[:NAME_LIMIT]
    return prefix + tool_part[:room]


def content_to_text(content: Any) -> str:
    """Перетворити MCP ``content`` на простий текст для моделі/UI.

    Текстові елементи з'єднуються через новий рядок, інші типи описуються
    коротко: ``[image image/png]``, ``[resource file:///a.txt]`` тощо.
    """
    if content is None:
        return ""
    items = content if isinstance(content, list) else [content]
    parts: list[str] = []
    for item in items:
        if isinstance(item, str):
            if item:
                parts.append(item)
            continue
        if not isinstance(item, dict):
            text = str(item)
            if text:
                parts.append(text)
            continue
        kind = str(item.get("type") or "")
        if kind == "text":
            text = item.get("text")
            if text is None:
                continue
            text = text if isinstance(text, str) else str(text)
            if text:
                parts.append(text)
        elif kind == "image":
            parts.append(f"[image {item.get('mimeType') or 'unknown'}]")
        elif kind == "audio":
            parts.append(f"[audio {item.get('mimeType') or 'unknown'}]")
        elif kind == "resource":
            resource = item.get("resource")
            resource = resource if isinstance(resource, dict) else {}
            uri = resource.get("uri") or item.get("uri") or ""
            body = resource.get("text")
            if isinstance(body, str) and body:
                parts.append(f"[resource {uri}]\n{body}")
            else:
                parts.append(f"[resource {uri}]".strip())
        elif kind == "resource_link":
            parts.append(f"[resource_link {item.get('uri') or ''}]".strip())
        else:
            parts.append(f"[{kind or 'content'}]")
    return "\n".join(part for part in parts if part)


# ─────────────────────────────────────────────────────────────────────────────
# Конфігурація сервера
# ─────────────────────────────────────────────────────────────────────────────


@dataclass
class McpServerConfig:
    """Опис одного MCP-сервера (запис із mcp.json / налаштувань IDE)."""

    name: str = ""
    command: str = ""
    args: list[str] = field(default_factory=list)
    cwd: str = ""
    env: dict[str, str] = field(default_factory=dict)
    enabled: bool = True
    source: str = ""
    # Host parser evidence, intentionally excluded from persisted settings.
    source_sha256: str = field(default="", repr=False)

    @classmethod
    def from_dict(cls, data: Any, name: str = "") -> "McpServerConfig":
        """Створити конфігурацію з dict, не падаючи на кривих даних."""
        source: dict[str, Any] = data if isinstance(data, dict) else {}
        config = cls()
        given_name = name.strip() if isinstance(name, str) else ""
        config.name = given_name or _as_text(source.get("name"))
        config.command = _as_text(source.get("command"))
        config.args = _as_args(source.get("args"))
        config.cwd = _as_text(source.get("cwd"))
        config.env = _as_env(source.get("env"))
        config.enabled = _as_bool(source.get("enabled"), default=True)
        config.source = _as_text(source.get("source"))
        return config

    def to_dict(self) -> dict[str, Any]:
        """Серіалізувати назад у dict (для збереження налаштувань)."""
        return {
            "name": self.name,
            "command": self.command,
            "args": list(self.args),
            "cwd": self.cwd,
            "env": dict(self.env),
            "enabled": bool(self.enabled),
            "source": self.source,
        }

    @property
    def display(self) -> str:
        """Короткий людський підпис: ``назва · команда перший_аргумент``."""
        label = self.name.strip() or "(без назви)"
        command = self.command.strip()
        if command and self.args:
            command = f"{command} {self.args[0]}"
        elif not command:
            command = "(без команди)"
        return f"{label} · {command}"


class McpError(RuntimeError):
    """Помилка транспорту MCP: процес, таймаут, некоректна відповідь."""


class _Pending:
    """Очікувана відповідь на конкретний запит."""

    __slots__ = ("event", "result", "error")

    def __init__(self) -> None:
        self.event = threading.Event()
        self.result: Any = None
        self.error: McpError | None = None


def _message_id(value: Any) -> int | None:
    """Нормалізувати ``id`` відповіді до int (наші id — int)."""
    if isinstance(value, bool):
        return None
    if isinstance(value, int):
        return value
    return None


# ─────────────────────────────────────────────────────────────────────────────
# Клієнт одного сервера
# ─────────────────────────────────────────────────────────────────────────────


class McpClient:
    """Клієнт одного MCP-сервера через stdio.

    Потоки: один читає stdout (відповіді + шум), другий збирає stderr.
    Клас потокобезпечний: запити з різних робочих потоків IDE не плутаються.
    """

    def __init__(self, config: McpServerConfig, timeout: float = 30.0) -> None:
        if isinstance(config, McpServerConfig):
            self.config = config
        else:
            self.config = McpServerConfig.from_dict(config)
        try:
            duration = float(timeout)
            if not math.isfinite(duration):
                raise ValueError("non-finite timeout")
            self.timeout = min(threading.TIMEOUT_MAX, max(0.1, duration))
        except (TypeError, ValueError, OverflowError):
            self.timeout = 30.0

        self.server_info: dict[str, Any] = {}
        self.protocol_version: str = ""

        self._process: subprocess.Popen[str] | None = None
        self._threads: list[threading.Thread] = []
        self._lock = threading.RLock()
        self._write_lock = threading.Lock()
        self._lifecycle_lock = threading.RLock()
        self._initialize_lock = threading.Lock()
        self._refresh_lock = threading.Lock()
        self._stderr_lock = threading.Lock()
        self._pending: dict[int, _Pending] = {}
        self._next_id = 0
        self._initialized = False
        self._dead = False
        self._dead_reason = ""
        self._stderr: deque[str] = deque(maxlen=STDERR_TAIL_LINES)
        self._tools: list[dict[str, Any]] = []
        self._tool_names: dict[str, str] = {}
        self._catalog_revision = 0
        self._alias_history: dict[str, str | None] = {}
        self._alias_history_exhausted = False
        self._launch_guard: Callable[[], bool] | None = None
        self._reviewed_executable = None

    # ── властивості ──────────────────────────────────────────────────────────

    @property
    def running(self) -> bool:
        """Процес живий і рукостискання вже виконано."""
        process = self._process
        return bool(
            process is not None
            and process.poll() is None
            and self._initialized
            and not self._dead
        )

    @property
    def started(self) -> bool:
        """Процес запущено (навіть якщо initialize ще не викликали)."""
        process = self._process
        return process is not None and process.poll() is None

    @property
    def transport_retired(self) -> bool:
        """True only after stop has released the entire owned transport.

        A dead direct child does not prove its descendants closed inherited
        pipes. Do not replace a quarantined generation while its I/O lives.
        """
        with self._lock:
            return self._process is None and not self._threads and not self._write_lock.locked()

    @property
    def stderr_tail(self) -> list[str]:
        """Останні рядки stderr сервера (до 60)."""
        with self._stderr_lock:
            return list(self._stderr)

    @property
    def tools(self) -> list[dict[str, Any]]:
        """Кеш інструментів; порожній до ``initialize``."""
        with self._lock:
            return copy.deepcopy(self._tools)

    @property
    def namespace_prefix(self) -> str:
        """Префікс простору імен цього сервера, напр. ``mcp__fake__``."""
        return f"{NAMESPACE_PREFIX}{sanitize_server_name(self.config.name)}__"

    def full_tool_name(self, tool_name: str) -> str:
        """Повна (namespaced) назва інструмента для функцій моделі."""
        return namespaced_tool_name(self.config.name, tool_name)

    # ── запуск і зупинка ─────────────────────────────────────────────────────

    def start(self) -> None:
        """Запустити дочірній процес і два потоки обслуговування.

        Багаторазовий виклик нічого не робить, якщо процес уже живий.
        """
        with self._lifecycle_lock:
            self._start()

    def _start(self) -> None:
        with self._lock:
            process = self._process
            if process is not None and process.poll() is None and not self._dead:
                return
        if process is not None:
            self.stop()
            if not self.transport_retired:
                raise McpError("Previous MCP transport has not retired")
        config = copy.deepcopy(self.config)
        command = (config.command or "").strip()
        if not command:
            raise McpError(f"MCP-сервер «{self.config.display}»: не вказано команду запуску")

        env = os.environ.copy()
        env.update({str(key): str(value) for key, value in (config.env or {}).items()})
        env["PYTHONUNBUFFERED"] = "1"
        env["PYTHONIOENCODING"] = "utf-8"

        popen_kwargs: dict[str, Any] = {
            "stdin": subprocess.PIPE,
            "stdout": subprocess.PIPE,
            "stderr": subprocess.PIPE,
            "text": True,
            "encoding": "utf-8",
            "errors": "replace",
            "bufsize": 1,
            "cwd": str(self._reviewed_executable.cwd) if self._reviewed_executable is not None
                   else config.cwd or None,
            "env": env,
        }
        if os.name == "nt":  # Windows: без вікна консолі
            popen_kwargs["creationflags"] = getattr(subprocess, "CREATE_NO_WINDOW", 0x08000000)

        argv = [str(self._reviewed_executable.path) if self._reviewed_executable is not None else command,
                *[str(item) for item in config.args]]
        # Recheck immediately before the OS admission point. A Popen already
        # admitted cannot be forcibly recalled; manager retires that child.
        if self._launch_guard is not None and not self._launch_guard():
            raise McpError("MCP workspace launch authorization revoked")
        if self._reviewed_executable is not None:
            from .guardian_launch import mcp_executable_current, mcp_review_matches
            reviewed = self._reviewed_executable
            if (not mcp_review_matches(reviewed, reviewed.root, config.command,
                                       tuple(config.args), config.env, config.cwd, config.source,
                                       source_sha256=config.source_sha256)
                    or not mcp_executable_current(reviewed, scan=True)):
                raise McpError("MCP executable changed or Guardian refused binary")
            if self._launch_guard is not None and not self._launch_guard():
                raise McpError("MCP workspace launch authorization revoked")
        try:
            process = subprocess.Popen(argv, shell=False, **popen_kwargs)
        except (OSError, ValueError) as exc:
            raise McpError(
                f"Не вдалося запустити MCP-сервер «{self.config.display}»: {exc}"
            ) from exc

        with self._lock:
            self._process = process
            self._dead = False
            self._dead_reason = ""
            self._initialized = False
            self.server_info = {}
            self.protocol_version = ""
            self._tools = []
            self._tool_names = {}
            self._catalog_revision += 1
            self._pending.clear()
            with self._stderr_lock:
                self._stderr.clear()

        reader = threading.Thread(
            target=self._reader_loop,
            args=(process.stdout, process),
            name=f"mcp-stdout-{self.config.name or 'server'}",
            daemon=True,
        )
        drainer = threading.Thread(
            target=self._stderr_loop,
            args=(process.stderr, process),
            name=f"mcp-stderr-{self.config.name or 'server'}",
            daemon=True,
        )
        self._threads = [reader, drainer]
        reader.start()
        drainer.start()

    def stop(self, grace: float = 3.0) -> None:
        """Зупинити сервер: terminate → kill, закрити канали, зібрати потоки.

        Ідемпотентний і ніколи не кидає винятків.
        """
        with self._lifecycle_lock:
            self._stop(grace)

    def _stop(self, grace: float) -> None:
        try:
            duration = float(grace)
            if not math.isfinite(duration):
                raise ValueError("non-finite grace")
            grace_seconds = min(10.0, max(0.05, duration))
        except (TypeError, ValueError, OverflowError):
            grace_seconds = 3.0
        label = self.config.name or "mcp"
        with self._lock:
            process = self._process
            self._initialized = False
            if not self._dead:
                self._dead = True
                self._dead_reason = "клієнт зупинено"
        self._fail_pending(f"MCP-сервер «{label}» зупинено")

        if process is not None:
            try:
                if process.poll() is None:
                    try:
                        process.terminate()
                    except OSError as exc:
                        LOG.debug("MCP: terminate не вдався: %s", exc)
                    try:
                        process.wait(timeout=grace_seconds)
                    except subprocess.TimeoutExpired:
                        # Не слухається — вбиваємо. Якщо й це не вдалось,
                        # процес лишиться сиротою і триматиме пам'ять, тож
                        # про це треба знати.
                        try:
                            process.kill()
                        except OSError as exc:
                            LOG.warning(
                                "MCP: сервер «%s» не завершився й не вбився: %s",
                                self.config.name or "mcp", exc)
                        try:
                            process.wait(timeout=2.0)
                        except subprocess.TimeoutExpired:
                            LOG.warning(
                                "MCP: сервер «%s» не завершився після kill",
                                self.config.name or "mcp")
            except OSError as exc:
                LOG.debug("MCP: завершення процесу: %s", exc)
            if process.poll() is None:
                # Keep ownership of an unconfirmed live child. Never launch
                # a replacement while this handle still represents it.
                return

        deadline = time.monotonic() + 1.5
        for thread in list(self._threads):
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                break
            try:
                thread.join(remaining)
            except RuntimeError:
                pass
        # A descendant can retain a pipe after the direct child exits.
        # Keep the entire ownership record until all readers and the writer
        # finish. A later explicit stop can retry cleanup without spawning.
        if any(thread.is_alive() for thread in self._threads):
            return
        if not self._write_lock.acquire(blocking=False):
            return
        try:
            if process is not None:
                for stream in (process.stdout, process.stderr, process.stdin):
                    if stream is not None:
                        try:
                            stream.close()
                        except (OSError, ValueError):
                            pass
        finally:
            self._write_lock.release()
        self._threads = []
        with self._lock:
            self._process = None
            self._tools = []
            self._tool_names = {}
            self._catalog_revision += 1

    # ── рукостискання і протокол ─────────────────────────────────────────────

    def initialize(self) -> dict[str, Any]:
        """Negotiate a supported protocol for exactly one child generation."""
        with self._initialize_lock:
            with self._lock:
                self._ensure_alive()
                process = self._process
                if self._initialized:
                    return copy.deepcopy(self.server_info)
            result = self._request(
                "initialize",
                {"protocolVersion": PROTOCOL_VERSION, "capabilities": {},
                 "clientInfo": dict(CLIENT_INFO)},
                expected_process=process,
            )
            if not isinstance(result, dict):
                raise McpError("Invalid MCP initialize result")
            info = result.get("serverInfo")
            version = result.get("protocolVersion")
            if (not isinstance(version, str) or version not in SUPPORTED_PROTOCOL_VERSIONS
                    or not isinstance(result.get("capabilities"), dict)
                    or not isinstance(info, dict)
                    or not isinstance(info.get("name"), str) or not info["name"].strip()
                    or not isinstance(info.get("version"), str) or not info["version"].strip()):
                raise McpError("Unsupported or malformed MCP handshake")
            self._notify("notifications/initialized", expected_process=process)
            with self._lock:
                if process is not self._process or self._dead:
                    raise McpError("MCP process changed during initialization")
                self.server_info = copy.deepcopy(info)
                self.protocol_version = version
                self._initialized = True
            try:
                self.refresh_tools(expected_process=process)
            except McpError as exc:
                LOG.warning("MCP «%s»: tools/list не вдався: %s", self.config.name, exc)
            with self._lock:
                if process is not self._process or self._dead:
                    raise McpError("MCP process changed during initialization")
                return copy.deepcopy(self.server_info)

    def refresh_tools(self, *, expected_process: Any = None) -> list[dict[str, Any]]:
        """Publish only a complete catalog from the still-current child."""
        with self._refresh_lock:
            with self._lock:
                process = self._process
                if expected_process is not None and process is not expected_process:
                    raise McpError("MCP process changed before catalog refresh")
            try:
                tools = self.list_tools(expected_process=process)
                from .mcp_supervisor import schema_is_usable
                if (not isinstance(tools, list)
                        or any(not schema_is_usable(item) or "inputSchema" not in item for item in tools)
                        or len({item["name"] for item in tools}) != len(tools)):
                    raise McpError("Malformed or duplicate MCP tool schema")
            except Exception:
                with self._lock:
                    if process is self._process:
                        self._tools = []
                        self._tool_names = {}
                        self._catalog_revision += 1
                raise
            with self._lock:
                if process is not self._process or self._dead:
                    raise McpError("MCP process changed during catalog refresh")
                # An unchanged health refresh does not invalidate admitted calls.
                if self._tools != tools:
                    self._tools = copy.deepcopy(tools)
                    self._refresh_tool_names()
                return copy.deepcopy(tools)

    def list_tools(self, *, expected_process: Any = None) -> list[dict[str, Any]]:
        """Reject incomplete or cyclic tool lists rather than expose partial routes."""
        with self._lock:
            process = self._process
            if expected_process is not None and process is not expected_process:
                raise McpError("MCP process changed before listing tools")
        collected: list[dict[str, Any]] = []
        seen: set[str] = set()
        cursor: str | None = None
        for _page in range(MAX_PAGES):
            params: dict[str, Any] = {"cursor": cursor} if cursor else {}
            result = self._request("tools/list", params, expected_process=process)
            if not isinstance(result, dict) or not isinstance(result.get("tools"), list):
                raise McpError("Invalid MCP tool list")
            page_tools = result["tools"]
            if len(collected) + len(page_tools) > MAX_TOOLS:
                raise McpError("MCP tool count exceeds limit")
            if any(not isinstance(item, dict) for item in page_tools):
                raise McpError("Invalid MCP tool descriptor")
            collected.extend(page_tools)
            next_cursor = result.get("nextCursor")
            if next_cursor is None or next_cursor == "":
                return collected
            if (not isinstance(next_cursor, str) or len(next_cursor) > MAX_CURSOR_CHARS
                    or next_cursor in seen):
                raise McpError("Invalid or repeated MCP pagination cursor")
            seen.add(next_cursor)
            cursor = next_cursor
        raise McpError("MCP tool list exceeds page limit")

    def call_tool(
        self, name: str, arguments: dict[str, Any] | None = None, *,
        expected_process: Any = None, expected_catalog: int | None = None,
        admission: Callable[[], bool] | None = None
    ) -> tuple[bool, str]:
        """Викликати інструмент сервера.

        Помилки рівня інструмента повертаються як ``(False, текст)``;
        ``McpError`` кидається лише для транспорту та таймаутів.
        """
        tool_name = str(name or "")
        if not tool_name:
            return False, "Порожня назва MCP-інструмента."
        if arguments is not None and not isinstance(arguments, dict):
            return False, "Аргументи MCP-інструмента мають бути об'єктом JSON."
        args = arguments or {}
        result = self._request("tools/call", {"name": tool_name, "arguments": args},
                               expected_process=expected_process,
                               expected_catalog=expected_catalog, admission=admission)
        if not isinstance(result, dict):
            return False, str(result)
        text = content_to_text(result.get("content"))
        if not text:
            structured = result.get("structuredContent")
            if structured is not None:
                try:
                    text = json.dumps(structured, ensure_ascii=False, indent=2)
                except (TypeError, ValueError):
                    text = str(structured)
        error_flag = result.get("isError", False)
        if not isinstance(error_flag, bool):
            return False, "Invalid MCP tool result error flag"
        is_error = error_flag
        if not text:
            text = "Інструмент не повернув тексту." if not is_error else "Інструмент повернув помилку без опису."
        return (not is_error, text)

    def tool_schemas(self) -> list[dict[str, Any]]:
        """OpenAI-схеми функцій для всіх інструментів сервера."""
        schemas: list[dict[str, Any]] = []
        with self._lock:
            tools = copy.deepcopy(self._tools)
            names = dict(self._tool_names)
        for tool in tools:
            tool_name = tool.get("name")
            if not isinstance(tool_name, str) or not tool_name:
                continue
            full_name = self.full_tool_name(tool_name)
            if names.get(full_name) != tool_name:
                continue
            parameters = tool.get("inputSchema")
            if not isinstance(parameters, dict):
                parameters = {"type": "object", "properties": {}}
            description = tool.get("description")
            description = str(description) if description else (
                f"MCP-інструмент {tool_name} із сервера «{self.config.name or 'mcp'}»"
            )
            schemas.append(
                {
                    "type": "function",
                    "function": {
                        "name": full_name,
                        "description": description,
                        "parameters": parameters,
                    },
                }
            )
        return schemas

    def call_namespaced(self, name: str, arguments: dict[str, Any] | None = None) -> tuple[bool, str]:
        """Викликати інструмент за повним ім'ям ``mcp__сервер__інструмент``."""
        if not isinstance(name, str) or not name:
            raise McpError("Порожня назва MCP-інструмента.")
        with self._lock:
            tool_name = self._tool_names.get(name)
            if tool_name is None:
                raise McpError(f"Невідомий або неоднозначний MCP-інструмент «{name}»")
            process = self._process
            revision = self._catalog_revision
        return self.call_tool(tool_name, arguments, expected_process=process,
                              expected_catalog=revision)

    def resolve_tool_name(self, name: str) -> str | None:
        """Resolve only an exact, unique name in the last advertised tool list."""
        if not isinstance(name, str):
            return None
        with self._lock:
            return self._tool_names.get(name)

    # ── внутрішнє: запити ────────────────────────────────────────────────────

    def _request(
        self, method: str, params: dict[str, Any] | None = None, timeout: float | None = None,
        *, expected_process: Any = None, expected_catalog: int | None = None,
        admission: Callable[[], bool] | None = None
    ) -> Any:
        """Надіслати запит і дочекатися відповіді з id (або впасти швидко)."""
        try:
            limit = self.timeout if timeout is None else float(timeout)
            if not math.isfinite(limit):
                raise ValueError("non-finite timeout")
            limit = min(threading.TIMEOUT_MAX, max(0.1, limit))
        except (TypeError, ValueError, OverflowError) as exc:
            raise McpError("Invalid MCP request timeout") from exc
        deadline = time.monotonic() + limit
        if admission is not None and not admission():
            raise McpError("MCP turn route revoked before request")
        with self._lock:
            self._ensure_alive()
            process = self._process
            if expected_process is not None and process is not expected_process:
                raise McpError("MCP process changed before request")
            if expected_catalog is not None and expected_catalog != self._catalog_revision:
                raise McpError("MCP catalog changed before request")
            if len(self._pending) >= MAX_PENDING:
                raise McpError("Too many pending MCP requests")
            self._next_id += 1
            request_id = self._next_id
            slot = _Pending()
            self._pending[request_id] = slot

        payload: dict[str, Any] = {"jsonrpc": "2.0", "id": request_id, "method": method}
        if params is not None:
            payload["params"] = params
        try:
            self._write(payload, expected_process=process, deadline=deadline,
                        expected_catalog=expected_catalog, admission=admission)
        except (McpError, TypeError, ValueError, RecursionError):
            with self._lock:
                self._pending.pop(request_id, None)
            raise

        try:
            if time.monotonic() >= deadline:
                raise McpError(self._timeout_text(method, limit))
            while not slot.event.is_set():
                if self._dead:
                    if slot.error is None:
                        slot.error = McpError(self._dead_text())
                    break
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise McpError(self._timeout_text(method, limit))
                slot.event.wait(min(0.1, remaining))
        finally:
            with self._lock:
                self._pending.pop(request_id, None)
        if slot.error is not None:
            raise slot.error
        if not slot.event.is_set() or time.monotonic() >= deadline:
            raise McpError(self._timeout_text(method, limit))
        if admission is not None and not admission():
            raise McpError("MCP turn route revoked; outcome unconfirmed")
        with self._lock:
            if process is not self._process or self._dead:
                raise McpError("MCP process retired; outcome unconfirmed")
            if expected_catalog is not None and expected_catalog != self._catalog_revision:
                raise McpError("MCP catalog changed; outcome unconfirmed")
        return slot.result

    def _notify(self, method: str, params: dict[str, Any] | None = None,
                *, expected_process: Any = None) -> None:
        """JSON-RPC нотифікація (без ``id``) — відповіді не буде."""
        payload: dict[str, Any] = {"jsonrpc": "2.0", "method": method}
        if params:
            payload["params"] = params
        self._write(payload, expected_process=expected_process)

    def _write(self, payload: dict[str, Any], *, expected_process: Any = None,
               deadline: float | None = None, expected_catalog: int | None = None,
               admission: Callable[[], bool] | None = None) -> None:
        """Bound caller wait even if the child stops reading stdin.

        One writer owns the channel lock until the actual OS call returns.
        A timed-out write may have reached the server; never retry it here.
        Quarantine that generation so further writes cannot be admitted.
        """
        if deadline is None:
            deadline = time.monotonic() + self.timeout
        try:
            data = json.dumps(payload, ensure_ascii=False, allow_nan=False)
            if len(data) > MAX_STDOUT_CHARS:
                raise ValueError("MCP request exceeds frame limit")
        except (ValueError, TypeError, RecursionError) as exc:
            raise McpError("Invalid MCP request payload") from exc
        with self._lock:
            process = self._process
            if (process is None or process.stdin is None or self._dead
                    or (expected_process is not None and process is not expected_process)):
                raise McpError("MCP process unavailable")
            if expected_catalog is not None and expected_catalog != self._catalog_revision:
                raise McpError("MCP catalog changed before write")
        remaining = deadline - time.monotonic()
        if remaining <= 0 or not self._write_lock.acquire(timeout=remaining):
            # No write by this caller occurred. The existing owner may still
            # be blocked, so do not leave this process eligible for dispatch.
            self._set_dead("MCP stdin admission timed out", expected_process=process)
            raise McpError("MCP stdin admission timed out")
        done = threading.Event()
        failed = threading.Event()
        rejected = threading.Event()

        def write_one() -> None:
            try:
                # Never acquire the manager lock while holding a client lock.
                if admission is not None and not admission():
                    rejected.set()
                    return
                with self._lock:
                    if (process is not self._process or self._dead
                            or time.monotonic() >= deadline):
                        rejected.set()
                        return
                    if expected_catalog is not None and expected_catalog != self._catalog_revision:
                        rejected.set()
                        return
                process.stdin.write(data + "\n")
                process.stdin.flush()
            except Exception:
                failed.set()
            finally:
                self._write_lock.release()
                done.set()

        try:
            worker = threading.Thread(target=write_one, name="mcp-stdin", daemon=True)
            worker.start()
        except Exception as exc:
            self._write_lock.release()
            raise McpError("MCP writer could not start") from exc
        remaining = max(0.0, deadline - time.monotonic())
        if not done.wait(remaining):
            self._set_dead("MCP stdin write timed out", expected_process=process)
            raise McpError("MCP stdin write timed out; delivery unconfirmed")
        if rejected.is_set():
            raise McpError("MCP process or catalog changed before write admission")
        if failed.is_set():
            self._set_dead("MCP stdin write failed", expected_process=process)
            raise McpError("MCP stdin write failed; delivery unconfirmed")
        with self._lock:
            if process is not self._process or self._dead:
                raise McpError("MCP process changed during write")

    def _safe_write(self, payload: dict[str, Any], *, expected_process: Any = None) -> None:
        """Відповісти серверу, ігноруючи будь-які помилки каналу.

        Це відповідь на вхідний запит сервера (не наш виклик інструмента):
        якщо канал уже закритий, повідомляти нема кому. Але й мовчати не
        варто — без цього рядка неможливо зрозуміти, чому сервер чекає на
        відповідь, яку ми не надіслали.
        """
        try:
            self._write(payload, expected_process=expected_process)
        except McpError as exc:
            LOG.debug("MCP: відповідь серверу не надіслано: %s", exc)

    # ── внутрішнє: читання потоків ───────────────────────────────────────────

    def _reader_loop(self, stream: Any, process: Any) -> None:
        """Read bounded frames; old readers cannot poison a replacement."""
        reason = "server closed response stream"
        try:
            if stream is not None:
                while True:
                    raw = stream.readline(MAX_STDOUT_CHARS + 1)
                    if not raw:
                        break
                    if len(raw) > MAX_STDOUT_CHARS:
                        reason = "MCP response exceeds frame limit"
                        break
                    if not raw.endswith("\n"):
                        reason = "MCP response has no newline"
                        break
                    self._handle_line(raw, process=process)
        except (OSError, ValueError) as exc:
            LOG.debug("MCP: response stream closed: %s", exc)
        finally:
            self._set_dead(reason, expected_process=process)

    @staticmethod
    def _unique_fields(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
        result: dict[str, Any] = {}
        for key, value in pairs:
            if key in result:
                raise ValueError("duplicate JSON field")
            result[key] = value
        return result

    @staticmethod
    def _reject_constant(value: str) -> Any:
        raise ValueError("non-finite JSON constant")

    @staticmethod
    def _finite_float(value: str) -> float:
        number = float(value)
        if not math.isfinite(number):
            raise ValueError("JSON number exceeds finite float range")
        return number

    def _handle_line(self, raw: Any, *, process: Any = None) -> None:
        if not isinstance(raw, str) or len(raw) > MAX_STDOUT_CHARS:
            return
        try:
            message = json.loads(raw, object_pairs_hook=self._unique_fields,
                                 parse_constant=self._reject_constant,
                                 parse_float=self._finite_float)
        except (ValueError, RecursionError):
            return
        if not isinstance(message, dict) or message.get("jsonrpc") != "2.0":
            return
        message_id = message.get("id")
        has_result = "result" in message
        has_error = "error" in message
        if message_id is not None and (has_result or has_error):
            key = _message_id(message_id)
            if key is None or has_result == has_error or "method" in message:
                return
            if has_error and not isinstance(message["error"], dict):
                return
            with self._lock:
                if self._dead or (process is not None and process is not self._process):
                    return
                slot = self._pending.pop(key, None)
                if slot is None:
                    return
                if has_error:
                    slot.error = McpError(self._server_error_text(message["error"]))
                else:
                    slot.result = message["result"]
                slot.event.set()
            return
        if isinstance(message.get("method"), str) and message_id is not None:
            if isinstance(message_id, bool) or not isinstance(message_id, (int, str)):
                return
            self._safe_write(
                {"jsonrpc": "2.0", "id": message_id,
                 "error": {"code": -32601, "message": "Unsupported client method"}},
                expected_process=process,
            )

    def _stderr_loop(self, stream: Any, process: Any) -> None:
        """Bound retained diagnostic text even if a line has no newline."""
        try:
            if stream is None:
                return
            while True:
                raw = stream.readline(MAX_STDERR_CHARS)
                if not raw:
                    break
                line = raw.rstrip("\r\n")
                if not line.strip():
                    continue
                with self._lock:
                    if process is not self._process:
                        return
                    with self._stderr_lock:
                        self._stderr.append(line)
        except (OSError, ValueError) as exc:
            LOG.debug("MCP: stderr stream closed: %s", exc)

    def _exit_reason(self) -> str:
        process = self._process
        if process is None:
            return "клієнт зупинено"
        code: int | None = None
        try:
            code = process.poll()
        except Exception:  # noqa: BLE001
            code = None
        if code is None:
            return "сервер закрив потік відповідей"
        return f"процес завершився з кодом {code}"

    # ── внутрішнє: стани помилок ─────────────────────────────────────────────

    def _ensure_alive(self) -> None:
        process = self._process
        label = self.config.name or "mcp"
        if process is None:
            raise McpError(f"MCP-сервер «{label}» не запущено.")
        if self._dead:
            raise McpError(self._dead_text())
        if process.poll() is not None:
            # Процес помер, а потік stderr ще може дописувати хвіст — даємо йому
            # коротку мить, щоб повідомлення містило справжню причину.
            self._set_dead(self._exit_reason())
            self._await_stderr(0.2)
            raise McpError(self._dead_text())

    def _await_stderr(self, seconds: float) -> None:
        """Дочекатися, поки потік stderr допише хвіст (не більше ``seconds``)."""
        deadline = time.monotonic() + max(0.0, seconds)
        while time.monotonic() < deadline:
            if any(thread.name.startswith("mcp-stderr") and thread.is_alive() for thread in self._threads):
                time.sleep(0.02)
                continue
            return

    def _set_dead(self, reason: str, *, expected_process: Any = None) -> None:
        with self._lock:
            if self._dead or (expected_process is not None and expected_process is not self._process):
                return
            self._dead = True
            self._dead_reason = str(reason)
            self._initialized = False
            pending = list(self._pending.values())
            self._pending.clear()
        text = self._dead_text()
        for slot in pending:
            if not slot.event.is_set():
                slot.error = McpError(text)
                slot.event.set()

    def _fail_pending(self, message: str) -> None:
        with self._lock:
            pending = list(self._pending.values())
            self._pending.clear()
        for slot in pending:
            if not slot.event.is_set():
                slot.error = McpError(message)
                slot.event.set()

    def _stderr_text(self, lines: int = 15) -> str:
        with self._stderr_lock:
            tail = list(self._stderr)[-lines:]
        return "\n".join(tail).strip()

    def _dead_text(self) -> str:
        label = self.config.name or "mcp"
        reason = self._dead_reason or "невідома причина"
        base = f"MCP-сервер «{label}» недоступний: {reason}"
        tail = self._stderr_text()
        return f"{base}\nОстанні рядки stderr:\n{tail}" if tail else base

    def _timeout_text(self, method: str, limit: float) -> str:
        label = self.config.name or "mcp"
        base = (
            f"Час очікування відповіді MCP-сервера «{label}» на «{method}» "
            f"вичерпано ({limit:g} с)."
        )
        tail = self._stderr_text()
        return f"{base}\nОстанні рядки stderr:\n{tail}" if tail else base

    def _server_error_text(self, error: Any) -> str:
        label = self.config.name or "mcp"
        if isinstance(error, dict):
            code = error.get("code", "?")
            message = error.get("message")
            message = str(message) if message else "без опису"
            return f"MCP-сервер «{label}» повернув помилку {code}: {message}"
        return f"MCP-сервер «{label}» повернув помилку: {error}"

    def _refresh_tool_names(self) -> None:
        with self._lock:
            mapping: dict[str, str] = {}
            ambiguous: set[str] = set()
            for tool in self._tools:
                tool_name = tool.get("name")
                if not isinstance(tool_name, str) or not tool_name.strip():
                    continue
                full_name = self.full_tool_name(tool_name)
                if full_name in mapping:
                    ambiguous.add(full_name)
                mapping[full_name] = tool_name
            self._catalog_revision += 1
            # Never let a previously observed alias acquire a different raw
            # name in this client, including across child restarts. Once an
            # alias is ambiguous or rebound, it remains unavailable.
            if (self._alias_history_exhausted or
                    len(self._alias_history.keys() | mapping.keys()) > MAX_ALIAS_HISTORY):
                self._alias_history_exhausted = True
                self._tool_names = {}
                return
            for alias, raw in mapping.items():
                if alias in ambiguous:
                    self._alias_history[alias] = None
                elif alias not in self._alias_history:
                    self._alias_history[alias] = raw
                elif self._alias_history[alias] != raw:
                    self._alias_history[alias] = None
            self._tool_names = {
                alias: raw for alias, raw in mapping.items()
                if self._alias_history.get(alias) == raw
            }


# ─────────────────────────────────────────────────────────────────────────────
# Менеджер кількох серверів (для UI та агента)
# ─────────────────────────────────────────────────────────────────────────────


def _stop_client_with_timeout(client: Any, timeout: float) -> bool:
    """Викликати ``client.stop()`` і дочекатися, не блокуючи назавжди.

    Навіщо окремий потік: ``stop()`` надсилає запит і чекає на відповідь
    сервера. Якщо сервер уже завис, цей виклик міг тягнутись десятки секунд
    і блокував закриття вікна IDE. Тепер чекаємо рівно ``timeout``.
    """
    import threading as _threading

    done = _threading.Event()
    box: dict[str, Any] = {}

    def _run() -> None:
        try:
            client.stop()
            if isinstance(client, McpClient):
                box["ok"] = client.transport_retired
            else:
                box["ok"] = not bool(getattr(client, "started", False))
        except Exception as exc:  # noqa: BLE001 - причина йде в результат
            box["error"] = exc
            LOG.debug("зупинка MCP-клієнта впала", exc_info=True)
        finally:
            done.set()

    thread = _threading.Thread(target=_run, name="mcp-stop", daemon=True)
    thread.start()
    thread.join(timeout=max(0.1, float(timeout)))
    return bool(done.is_set() and box.get("ok"))


@dataclass(frozen=True)
class McpTurnRoute:
    """Host-only route evidence; never reconstructed from model arguments."""
    manager: Any
    client: McpClient
    process: Any
    revision: int
    epoch: int
    server: str
    alias: str
    raw_name: str
    schema: dict[str, Any] = field(compare=False, repr=False)


class McpManager:
    """Набір запущених MCP-серверів із наскрізним маршрутизацією викликів."""
    def __init__(self, *, require_workspace_grant: bool = False) -> None:
        self.servers: dict[str, McpClient] = {}
        self._status: dict[str, str] = {}
        self._lock = threading.RLock()
        self._mutation_lock = threading.RLock()
        self._blocked: set[str] = set()
        #: Конфіги запущених серверів — потрібні watchdog'у для перезапуску.
        self._configs: dict[str, McpServerConfig] = {}
        #: Активний супервізор (якщо стеження ввімкнено).
        self._watching = None
        self._require_workspace_grant = require_workspace_grant
        self._workspace_epoch = 0
        self._workspace_root: Path | None = None
        self._workspace_configs: dict[str, tuple[dict[str, Any], str]] = {}
        self._workspace_executables: dict[str, Any] = {}

    def _invalidate_workspace_locked(self) -> list[McpClient]:
        self._workspace_epoch += 1
        self._workspace_root = None
        self._workspace_configs.clear()
        self._workspace_executables.clear()
        self._configs.clear()
        clients = list(self.servers.items())
        self._blocked.update(self.servers)
        for name, _client in clients:
            self._status[name] = "дозвіл відкликано"
        return [client for _name, client in clients]

    def revoke_workspace(self) -> None:
        """Revoke routing and future launch/restart before asynchronous cleanup."""
        with self._lock:
            clients = self._invalidate_workspace_locked()
        for client in clients:
            client._set_dead("MCP workspace permission revoked")

    def workspace_review_epoch(self) -> int:
        with self._lock:
            return self._workspace_epoch

    @staticmethod
    def review_workspace_executables(root: Path, configs: list[McpServerConfig]) -> dict:
        from .guardian_launch import review_mcp_executable
        try:
            reviewed = {}
            for config in configs:
                if not config.enabled:
                    continue
                if not config.source or not config.source_sha256:
                    raise ValueError("MCP workspace parse evidence required")
                reviewed[config.name] = review_mcp_executable(
                    config.command, root, config.env, args=tuple(config.args),
                    cwd=config.cwd, source=config.source, source_sha256=config.source_sha256)
            return reviewed
        except (OSError, ValueError, RuntimeError, UnicodeError) as exc:
            raise McpError("MCP executable review unavailable or denied") from exc

    def approve_workspace(self, root: Path, configs: list[McpServerConfig], *,
                          expected_epoch: int | None = None, executables=None) -> int:
        """Host-only session grant for the exact reviewed configuration values."""
        root = Path(root).resolve(strict=True)
        if not root.is_dir():
            raise McpError("MCP workspace unavailable")
        configs = copy.deepcopy(configs)
        snapshots = {}
        for config in configs:
            if config.name in snapshots or not config.name:
                raise McpError("Ambiguous MCP configuration")
            snapshots[config.name] = (copy.deepcopy(config.to_dict()), config.source_sha256)
        from .guardian_launch import McpExecutable, mcp_review_matches
        reviewed = (self.review_workspace_executables(root, configs)
                    if executables is None else dict(executables))
        if (set(reviewed) != {config.name for config in configs if config.enabled}
                or not all(isinstance(value, McpExecutable) for value in reviewed.values())):
            raise McpError("Incomplete MCP executable review")
        if any(not mcp_review_matches(reviewed[config.name], root, config.command,
                                      tuple(config.args), config.env, config.cwd, config.source,
                                      source_sha256=config.source_sha256)
               or not config.source or not config.source_sha256
               for config in configs if config.enabled):
            raise McpError("MCP executable review does not match launch configuration")
        with self._lock:
            if expected_epoch is not None and self._workspace_epoch != expected_epoch:
                raise McpError("MCP workspace review is stale")
            clients = self._invalidate_workspace_locked()
            self._workspace_root = root
            self._workspace_configs = snapshots
            self._workspace_executables = reviewed
            grant = self._workspace_epoch
        for client in clients:
            client._set_dead("MCP workspace permission revoked")
        return grant

    def workspace_grant_current(self, grant: int) -> bool:
        with self._lock:
            return self._workspace_root is not None and self._workspace_epoch == grant

    def _launch_allowed(self, config: McpServerConfig, grant: int | None) -> bool:
        # Called under the registry lock. A grant cannot be reconstructed
        # from model tool arguments or a configuration file.
        return (not self._require_workspace_grant or
                (self._workspace_root is not None and grant == self._workspace_epoch
                 and self._workspace_configs.get(config.name) == (config.to_dict(), config.source_sha256)))

    def stop_revoked(self) -> dict[str, bool]:
        """Retire only blocked handles; never stop a newer admitted server."""
        with self._mutation_lock:
            with self._lock:
                names = [name for name in self.servers if name in self._blocked]
            return {name: self.remove(name) for name in names}

    @staticmethod
    def load_workspace_configs(root: Path, paths: Iterable[Path]) -> list[McpServerConfig]:
        """Read bounded, non-linked project files with strict launch types.

        The old permissive loader remains for explicit legacy callers only.
        Any malformed or ambiguous project file blocks the complete plan.
        """
        from .skill_security import checked_skill_path, read_bounded_bytes
        try:
            root = Path(root).resolve(strict=True)
            if not root.is_dir():
                raise ValueError("missing workspace")
            found = {}
            for index, path in enumerate(paths):
                if index >= 4:
                    raise ValueError("too many configuration files")
                path = Path(path)
                raw = read_bounded_bytes(path, root, limit=MAX_WORKSPACE_CONFIG_BYTES)
                source_sha256 = hashlib.sha256(raw).hexdigest()
                data = json.loads(raw.decode("utf-8-sig"),
                                  object_pairs_hook=McpClient._unique_fields,
                                  parse_constant=McpClient._reject_constant,
                                  parse_float=McpClient._finite_float)
                if not isinstance(data, dict):
                    raise ValueError("invalid config object")
                entries = data.get("mcpServers", data)
                if not isinstance(entries, dict):
                    raise ValueError("invalid server mapping")
                for name, entry in entries.items():
                    if (not isinstance(name, str) or not name or name != name.strip()
                            or len(name) > 128 or name in found
                            or len(found) >= MAX_WORKSPACE_SERVERS
                            or not isinstance(entry, dict)):
                        raise ValueError("invalid or duplicate server")
                    enabled = entry.get("enabled", True)
                    command = entry.get("command", "")
                    args = entry.get("args", [])
                    env = entry.get("env", {})
                    cwd = entry.get("cwd", "")
                    if (type(enabled) is not bool or not isinstance(command, str)
                            or (enabled and (not command or command != command.strip()))
                            or not isinstance(cwd, str)
                            or not isinstance(args, list) or len(args) > 128
                            or not all(isinstance(a, str) for a in args)
                            or not isinstance(env, dict) or len(env) > 128
                            or not all(isinstance(k, str) and k and "=" not in k
                                       and isinstance(v, str) for k, v in env.items())):
                        raise ValueError("invalid launch field")
                    if len({key.upper() for key in env}) != len(env):
                        raise ValueError("ambiguous environment key")
                    values = [name, command, cwd, *args, *env.keys(), *env.values()]
                    if any("\x00" in value or len(value) > 4096 for value in values):
                        raise ValueError("invalid launch text")
                    directory = checked_skill_path(root / cwd if cwd else root, root)
                    if not directory.is_dir():
                        raise ValueError("invalid launch directory")
                    found[name] = McpServerConfig(
                        name=name, command=command, args=list(args), env=dict(env),
                        cwd=str(directory), enabled=enabled, source=str(path),
                        source_sha256=source_sha256)
            return list(found.values())
        except (OSError, ValueError, TypeError, RuntimeError, UnicodeError) as exc:
            raise McpError("Invalid, oversized, linked or ambiguous workspace MCP configuration") from exc

    # ── конфігурація з файлів ────────────────────────────────────────────────

    @staticmethod
    def load_configs(paths: Iterable[Path | str]) -> list[McpServerConfig]:
        """Прочитати конфігурації з JSON-файлів, пропускаючи погані.

        Приймає формат ``{"mcpServers": {name: {...}}}`` і «голий» dict
        ``{name: {...}}``. Пізніші файли перекривають попередні за назвою.
        """
        found: dict[str, McpServerConfig] = {}
        for raw_path in paths or []:
            try:
                path = Path(raw_path)
            except (TypeError, ValueError):
                continue
            try:
                text = path.read_text(encoding="utf-8")
            except (OSError, ValueError, UnicodeError):
                continue
            try:
                data = json.loads(text)
            except ValueError:
                continue
            if not isinstance(data, dict):
                continue
            inner = data.get("mcpServers")
            entries = inner if isinstance(inner, dict) else data
            for name, raw_config in entries.items():
                if not isinstance(name, str) or not isinstance(raw_config, dict):
                    continue
                config = McpServerConfig.from_dict(raw_config, name=name)
                config.source = str(path)
                found[name] = config
        return list(found.values())

    # ── запуск/зупинка ───────────────────────────────────────────────────────

    def start_all(self, configs: list[McpServerConfig], *,
                  grant: int | None = None) -> dict[str, str]:
        """Запустити й ініціалізувати всі увімкнені сервери.

        Помилки окремих серверів не переривають решту; повертає статуси
        (``працює`` / ``не запустився: ...`` / ``вимкнено``).
        """
        statuses: dict[str, str] = {}
        with self._mutation_lock:
            for config in configs or []:
                if not isinstance(config, McpServerConfig):
                    continue
                name = config.name.strip() or "mcp-server"
                if name in statuses:
                    LOG.warning("Duplicate MCP server configuration: %s", name)
                    continue
                try:
                    self.add(config, start=True, grant=grant)
                except McpError:
                    statuses[name] = "запуск заблоковано"
                    with self._lock:
                        if self._launch_allowed(config, grant):
                            self._status[name] = statuses[name]
                else:
                    statuses[name] = self.status.get(name, "не запущено")
        return statuses

    def stop_all(self, timeout: float = 5.0) -> dict[str, bool]:
        """Revoke routing/restart admission before stopping owned children."""
        self.stop_watchdog()
        with self._mutation_lock:
            with self._lock:
                clients = dict(self.servers)
                self._blocked.update(clients)
                self._configs.clear()
                self._status.clear()
            results: dict[str, bool] = {}
            for name, client in clients.items():
                results[name] = _stop_client_with_timeout(client, timeout)
                with self._lock:
                    if results[name]:
                        self.servers.pop(name, None)
                        self._blocked.discard(name)
                    else:
                        self._status[name] = "не підтверджено зупинку"
            return results

    # ── супервізор ───────────────────────────────────────────────────────────
    # ``docs/MCP_SUPERVISOR.md`` §5: health-check, ретрай із бекофом і
    # watchdog раніше були відсутні. Тепер вони живуть у
    # :mod:`blackchpok_ide.mcp_supervisor`, а менеджер лише делегує — щоб не
    # переписувати робочий транспорт і не ризикувати регресією.

    def _supervisor(self):
        """Створити супервізор поверх цього менеджера (ліниво)."""
        from .mcp_supervisor import MpcSupervisor

        return MpcSupervisor(McpClient)

    def health_check(self, name: str):
        """Перевірити один сервер по-справжньому.

        На відміну від :attr:`status`, не вірить рядку «працює», а питає
        ``tools/list`` і перевіряє придатність схем (§3 документа).
        """
        from .mcp_supervisor import HealthReport, schema_is_usable

        with self._lock:
            client = self.servers.get(name)
            blocked = name in self._blocked
        report = HealthReport(name=name)
        if blocked:
            report.reason = "дозвіл відкликано"
            return report
        if client is None:
            report.reason = "сервер не запущено"
            return report
        if not client.running:
            report.reason = "процес не працює"
            return report
        try:
            schemas = client.list_tools()
            if not isinstance(schemas, list):
                raise ValueError("invalid catalog")
        except Exception:
            report.reason = "tools/list не відповів або каталог некоректний"
            return report
        with self._lock:
            if self.servers.get(name) is not client or name in self._blocked:
                report.reason = "перевірка застаріла"
                return report
        usable = [s for s in schemas if schema_is_usable(s)]
        report.tools = len(schemas)
        report.valid_schemas = len(usable)
        if not schemas:
            report.reason = "сервер не віддав жодного інструмента"
        elif len(usable) != len(schemas):
            report.reason = "каталог містить непридатні схеми"
        elif len({item["name"] for item in usable}) != len(usable):
            report.reason = "каталог містить дубльовані імена"
        else:
            report.ok = True
        return report

    def health_check_all(self) -> dict:
        with self._lock:
            names = list(self.servers)
        return {name: self.health_check(name) for name in names}

    def start_watchdog(self, interval: float = 5.0) -> None:
        """Watch the authoritative manager registry, not a detached copy."""
        from .mcp_watch import Watcher
        with self._lock:
            watcher = self._watching
            if watcher is None:
                watcher = Watcher(self, interval=interval)
                self._watching = watcher
            watcher.start()

    def stop_watchdog(self) -> None:
        with self._lock:
            watcher = self._watching
        if watcher is not None:
            watcher.stop()

    def add(self, config: McpServerConfig, start: bool = True, *,
            grant: int | None = None) -> McpClient:
        """Serialize replacement and never abandon an unconfirmed child."""
        config = copy.deepcopy(config)
        name = config.name.strip() or "mcp-server"
        with self._mutation_lock:
            with self._lock:
                if not self._launch_allowed(config, grant):
                    raise McpError("Workspace MCP launch requires a current host grant")
                previous = self.servers.get(name)
                self._blocked.add(name)
                self._configs.pop(name, None)
            if previous is not None:
                if not _stop_client_with_timeout(previous, 5.0):
                    with self._lock:
                        self._status[name] = "не підтверджено зупинку"
                    return previous
                with self._lock:
                    if self.servers.get(name) is previous:
                        self.servers.pop(name, None)
            if self._require_workspace_grant and config.enabled and start:
                from . import guardian_launch
                from .skill_security import checked_skill_path
                with self._lock:
                    root = self._workspace_root
                    executable = self._workspace_executables.get(config.name)
                try:
                    if (root is None or not checked_skill_path(Path(config.cwd), root).is_dir()
                            or not checked_skill_path(Path(config.source), root).is_file()):
                        raise ValueError("scope unavailable")
                    launch = "\n".join([config.command, " ".join([config.command, *config.args]),
                                         config.cwd, *config.env.keys(), *config.env.values()])
                    findings = guardian_launch.text_findings(launch)
                    if not findings and (executable is None or
                            not guardian_launch.mcp_executable_current(executable)):
                        findings = ("mcp-executable-changed",)
                except Exception:
                    findings = ("mcp-launch-inspection-unavailable",)
                if findings:
                    guardian_launch.record_block("mcp-workspace", ("mcp-launch-blocked",))
                    raise McpError("Guardian denied workspace MCP launch")
            client = McpClient(config)
            with self._lock:
                if not self._launch_allowed(config, grant):
                    raise McpError("Workspace MCP grant changed before launch")
                self.servers[name] = client
                if self._require_workspace_grant:
                    client._reviewed_executable = self._workspace_executables.get(config.name)
            if self._require_workspace_grant:
                def guard() -> bool:
                    with self._lock:
                        return (self.servers.get(name) is client
                                and self._launch_allowed(config, grant))
                client._launch_guard = guard
            if not config.enabled:
                text = "вимкнено"
            elif not start:
                text = "не запущено"
            else:
                try:
                    client.start()
                    if client._launch_guard is not None and not client._launch_guard():
                        raise McpError("Workspace MCP grant revoked during startup")
                    client.initialize()
                    text = "працює" if client.running else "не запустився"
                except Exception as exc:  # noqa: BLE001
                    stopped = _stop_client_with_timeout(client, 5.0)
                    text = ("не запустився" if self._require_workspace_grant else
                            f"не запустився: {self._short_error(exc)}")
                    if not stopped:
                        with self._lock:
                            self._status[name] = "не підтверджено зупинку"
                        return client
                with self._lock:
                    allowed = self._launch_allowed(config, grant)
                    if allowed:
                        self._configs[name] = config
                        self._blocked.discard(name)
                if not allowed:
                    self.remove(name)
                    raise McpError("Workspace MCP grant revoked during launch")
            with self._lock:
                if self._launch_allowed(config, grant):
                    self._status[name] = text
                else:
                    self._blocked.add(name)
            return client

    def restart_if_current(self, name: str, expected: McpClient,
                           cancel: threading.Event) -> McpClient | None:
        """Restart only the still-authorized instance observed by the watcher."""
        with self._mutation_lock:
            with self._lock:
                config = self._configs.get(name)
                if (cancel.is_set() or name in self._blocked or config is None
                        or not config.enabled or self.servers.get(name) is not expected):
                    return None
                grant = self._workspace_epoch if self._require_workspace_grant else None
            return self.add(config, start=True, grant=grant)

    def watch_snapshot(self) -> dict[str, McpClient]:
        with self._lock:
            return {name: client for name, client in self.servers.items()
                    if name in self._configs and name not in self._blocked}

    def remove(self, name: str) -> bool:
        """Revoke a server even if its process refuses to stop."""
        with self._mutation_lock:
            with self._lock:
                client = self.servers.get(name)
                self._configs.pop(name, None)
                self._blocked.add(name)
            if client is None:
                return False
            stopped = _stop_client_with_timeout(client, 5.0)
            with self._lock:
                if stopped:
                    self.servers.pop(name, None)
                    self._status.pop(name, None)
                    self._blocked.discard(name)
                else:
                    self._status[name] = "не підтверджено зупинку"
            return stopped

    # ── інформація для UI ────────────────────────────────────────────────────

    @property
    def status(self) -> dict[str, str]:
        """Статуси серверів: ``працює`` / ``не запустився: ...`` / ``вимкнено``."""
        with self._lock:
            return dict(self._status)

    def get(self, name: str) -> McpClient | None:
        with self._lock:
            return self.servers.get(name)

    def running_servers(self) -> list[McpClient]:
        with self._lock:
            clients = [client for name, client in self.servers.items()
                       if name not in self._blocked]
        return [client for client in clients if client.running]

    def tool_schemas(self) -> list[dict[str, Any]]:
        """Усі OpenAI-схеми всіх працюючих серверів."""
        schemas: list[dict[str, Any]] = []
        clients = self.running_servers()
        for client in clients:
            try:
                for schema in client.tool_schemas():
                    name = schema["function"]["name"]
                    if self._match(name, clients=clients) is client:
                        schemas.append(schema)
            except Exception:  # noqa: BLE001 - кеш уже перевірений
                LOG.debug("MCP: не вдалося побудувати схеми", exc_info=True)
        return schemas

    def tool_catalog(self) -> list[dict[str, Any]]:
        """Плоский список інструментів для вікна налаштувань."""
        catalog: list[dict[str, Any]] = []
        clients = self.running_servers()
        for client in clients:
            server_label = client.config.name or "mcp"
            for tool in client.tools:
                tool_name = tool.get("name")
                if not isinstance(tool_name, str) or not tool_name:
                    continue
                full_name = client.full_tool_name(tool_name)
                if (client.resolve_tool_name(full_name) != tool_name
                        or self._match(full_name, clients=clients) is not client):
                    continue
                description = tool.get("description")
                catalog.append(
                    {
                        "server": server_label,
                        "name": tool_name,
                        "full_name": client.full_tool_name(tool_name),
                        "description": str(description) if description else "",
                    }
                )
        return catalog

    # ── маршрутизація викликів ───────────────────────────────────────────────

    def handles(self, name: str) -> bool:
        """Чи відповідає назва ``mcp__сервер__...`` живому серверу."""
        return self._match(name) is not None

    def capture_turn_routes(self) -> dict[str, McpTurnRoute]:
        """Snapshot unique advertised routes, with the exact schema and child."""
        routes = {}
        ambiguous = set()
        with self._lock:
            epoch = self._workspace_epoch
            for server, client in self.servers.items():
                if server in self._blocked:
                    continue
                with client._lock:
                    if not client.running:
                        continue
                    for schema in client.tool_schemas():
                        alias = schema["function"]["name"]
                        raw = client._tool_names.get(alias)
                        if raw is None:
                            continue
                        if alias in routes:
                            ambiguous.add(alias)
                        routes[alias] = McpTurnRoute(
                            self, client, client._process, client._catalog_revision,
                            epoch, server, alias, raw, copy.deepcopy(schema))
            return {alias: route for alias, route in routes.items() if alias not in ambiguous}

    def _turn_route_current(self, route: McpTurnRoute) -> bool:
        with self._lock:
            if (route.manager is not self or route.epoch != self._workspace_epoch
                    or self.servers.get(route.server) is not route.client
                    or route.server in self._blocked):
                return False
            client = route.client
            with client._lock:
                if (not client.running or client._process is not route.process
                        or client._catalog_revision != route.revision
                        or client._tool_names.get(route.alias) != route.raw_name):
                    return False
            # A new cross-server alias collision must not change dispatch.
            return self._match(route.alias) is client

    def call_bound(self, route: McpTurnRoute, arguments: dict[str, Any]) -> tuple[bool, str]:
        if not isinstance(route, McpTurnRoute) or not isinstance(arguments, dict):
            return False, "Invalid MCP turn route"
        def admission():
            return self._turn_route_current(route)
        try:
            if not admission():
                return False, "MCP route changed; start a new turn to review the current catalog"
            return route.client.call_tool(
                route.raw_name, arguments, expected_process=route.process,
                expected_catalog=route.revision, admission=admission)
        except McpError as exc:
            return False, str(exc)

    def call(self, name: str, arguments: dict[str, Any] | None = None) -> tuple[bool, str]:
        """Викликати ``mcp__сервер__інструмент``; невідомі назви — ``(False, текст)``."""
        if not isinstance(name, str) or not name.strip():
            return False, "Порожня назва MCP-інструмента."
        if arguments is not None and not isinstance(arguments, dict):
            return False, "Аргументи MCP-інструмента мають бути об'єктом JSON."
        client = self._match(name)
        if client is None:
            available = sorted(item["full_name"] for item in self.tool_catalog())[:8]
            hint = ", ".join(available) if available else "немає"
            return False, f"Невідомий MCP-інструмент «{name}». Доступні: {hint}."
        args = arguments or {}
        try:
            return client.call_namespaced(name, args)
        except McpError as exc:
            return False, str(exc)

    def _match(self, name: str, *, clients: list[McpClient] | None = None) -> McpClient | None:
        if not isinstance(name, str) or not name.startswith(NAMESPACE_PREFIX):
            return None
        matches = [
            client for client in (self.running_servers() if clients is None else clients)
            if client.resolve_tool_name(name) is not None
        ]
        return matches[0] if len(matches) == 1 else None

    @staticmethod
    def _short_error(exc: BaseException) -> str:
        text = str(exc).strip().splitlines()
        first = text[0] if text else type(exc).__name__
        return first[:160]
