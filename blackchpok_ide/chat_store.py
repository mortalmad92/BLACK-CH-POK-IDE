"""Історія чатів BlackChpok IDE: розмови, повідомлення й файлове сховище.

Модуль описує три речі:

* :class:`ChatMessage` — одне повідомлення (роль, текст, час, метадані);
* :class:`Chat` — розмова з назвою, робочою текою, архівом і закріпленням;
* :class:`ChatStore` — сховище розмов у ``app_data_dir()/chats.json``.

Стиль той самий, що й у решти IDE: лише стандартна бібліотека, жодного
імпорту tkinter, без побічних ефектів під час імпорту. Запис у файл
атомарний: спершу ``chats.tmp``, далі :func:`os.replace`, тому швидкі
подвійні виклики :meth:`ChatStore.save` не залишають обрізаного JSON.

Сховище розраховане на потік інтерфейсу. Якщо один і той самий шлях
відкривають два екземпляри :class:`ChatStore`, вони перезапишуть файл
один одного — тримайте один екземпляр на шлях.
"""

from __future__ import annotations

import base64
from bisect import bisect_right
from collections.abc import Sequence
import copy
import hashlib
import json
import logging
import math
import os
import re
import struct
import sqlite3
import stat
import threading
import tempfile
import time
import uuid
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Iterable

from . import project_results, task_lifecycle, durable_io
from .config import app_data_dir
from .wallet_process_lock import wallet_process_lock


def same_folder(left: str, right: str) -> bool:
    """Чи два записи вказують на одну й ту саму теку.

    Порівняння йде через ``resolve``: ``C:/a`` і ``C:\\a\\`` — одна папка.
    Якщо шлях не вдається розкрити, лишається порівняння тексту.
    """
    a = str(left or "").strip()
    b = str(right or "").strip()
    if not a or not b:
        return False
    try:
        return Path(a).resolve() == Path(b).resolve()
    except OSError:
        return a.casefold() == b.casefold()

LOG = logging.getLogger("blackchpok.chats")

#: Дозволені ролі повідомлень.
ROLES = ("user", "assistant", "tool", "system")

#: Підписи ролей для експорту в markdown.
ROLE_TITLES = {
    "user": "ВИ",
    "assistant": "АГЕНТ",
    "tool": "ІНСТРУМЕНТ",
    "system": "СИСТЕМА",
}

#: Скільки чатів зберігати за замовчуванням під час прибирання.
DEFAULT_KEEP = 200

# ── Статуси сесій агентів (для списку в Cursor-стилі) ──────────────────────
STATUS_IDLE = "idle"          # сесія відкрита, агент не задіяний
STATUS_WORKING = "working"    # агент зараз працює над запитом
STATUS_DONE = "done"          # агент завершив (успіх або зупинка)
STATUS_QUEUED = "queued"      # задачі чекають у черзі

STATUS_VALUES = (STATUS_IDLE, STATUS_WORKING, STATUS_DONE, STATUS_QUEUED)


def normalise_status(value: Any) -> str:
    """Привести статус до одного з відомих значень (сміття → idle)."""
    clean = str(value or "").strip().lower()
    return clean if clean in STATUS_VALUES else STATUS_IDLE


# ─────────────────────────────────────────────────────────────────────────────
# Дрібні помічники (усі — «ніколи не кидають»)
# ─────────────────────────────────────────────────────────────────────────────

def _as_text(value: Any, default: str = "") -> str:
    """Перетворити значення на рядок, не кидаючи винятків."""
    if isinstance(value, str):
        return value
    if isinstance(value, bool):
        return default
    if isinstance(value, (int, float)):
        return str(value)
    return default


def _as_float(value: Any, default: float) -> float:
    """Перетворити значення на додатне скінченне число."""
    try:
        number = float(value)
    except (TypeError, ValueError):
        return default
    if not math.isfinite(number) or number <= 0:
        return default
    return number


def _as_bool(value: Any, default: bool = False) -> bool:
    """Перетворити значення на bool (розуміє 1/0, "true"/"false", "так"/"ні")."""
    if isinstance(value, bool):
        return value
    if isinstance(value, (int, float)):
        return bool(value)
    if isinstance(value, str):
        flat = value.strip().lower()
        if flat in {"1", "true", "yes", "on", "так"}:
            return True
        if flat in {"0", "false", "no", "off", "", "ні"}:
            return False
    return default


def _collapse(text: Any) -> str:
    """Згорнути всі пробіли (зокрема переноси рядків) в один."""
    return " ".join(_as_text(text).split())


#: Ролі, з якими повідомлення контексту агента справді валідні для сервера.
_CONTEXT_ROLES = ("system", "user", "assistant", "tool")

#: Скільки повідомлень контексту зберігати для одного чату.
CONTEXT_KEEP = 120


def _clean_context(raw: Any) -> list[dict[str, Any]]:
    """Привести контекст агента до безпечного списку повідомлень.

    Контекст — це той самий формат, що йде моделі (``role``/``content``, а
    для tool-викликів іще ``tool_calls``/``tool_call_id``). З диска може
    прийти будь-що, тож фільтруємо: лишаємо лише словники з відомою роллю
    й текстовим ``content``, обрізаємо надто довгий список. Ніколи не кидає.
    """
    if not isinstance(raw, list):
        return []
    cleaned: list[dict[str, Any]] = []
    for item in raw:
        if not isinstance(item, dict):
            continue
        role = _as_text(item.get("role")).strip().lower()
        if role not in _CONTEXT_ROLES:
            continue
        content = item.get("content")
        entry: dict[str, Any] = {
            "role": role,
            "content": content if isinstance(content, str) else _as_text(content),
        }
        # Виклики інструментів мусять пережити перезапуск: без них
        # наступний запит містить tool-результат без виклику й сервер
        # відповідає помилкою 400.
        calls = item.get("tool_calls")
        if isinstance(calls, list) and calls:
            kept_calls = [call for call in calls if isinstance(call, dict)]
            if kept_calls:
                entry["tool_calls"] = kept_calls
        for key in ("tool_call_id", "name"):
            value = item.get(key)
            if isinstance(value, str) and value:
                entry[key] = value
        cleaned.append(entry)
    # The stored model window is not the transcript. Keep a bounded suffix
    # of older exchanges, but never silently cut the current user turn or
    # start it with orphaned tool results. A long current turn may exceed the
    # soft count limit; the separate durable history byte limit still applies.
    cut = max(0, len(cleaned) - CONTEXT_KEEP)
    latest_user = next((i for i in range(len(cleaned) - 1, -1, -1)
                        if cleaned[i]["role"] == "user"), None)
    if latest_user is not None:
        cut = min(cut, latest_user)
    while cut > 0 and cleaned[cut]["role"] == "tool":
        cut -= 1
    return cleaned[cut:]


#: Скільки вузлів хроніки максимум зберігаємо в записі чату.
DIGEST_KEEP = 80


def _clean_digest(raw: Any) -> dict[str, Any]:
    """Привести хроніку до безпечного словника для диска.

    Хроніка приходить із зовнішнього модуля (:mod:`longchat`), тож тут
    перевіряємо структуру, а не довіряємо їй: зіпсований файл чатів не має
    ламати завантаження історії. Ніколи не кидає.
    """
    if not isinstance(raw, dict):
        return {}
    entries: list[dict[str, Any]] = []
    raw_entries = raw.get("entries")
    if isinstance(raw_entries, list):
        for item in raw_entries:
            if not isinstance(item, dict):
                continue
            role = _as_text(item.get("role")).strip().lower()
            text = _collapse(item.get("text"))
            if role not in ("user", "assistant", "tool") or not text:
                continue
            entries.append({"role": role, "text": text[:400],
                            "at": _as_float(item.get("at"), 0.0)})
    if not entries:
        return {}
    try:
        trimmed = max(0, int(raw.get("trimmed") or 0))
    except (TypeError, ValueError):
        trimmed = 0
    try:
        absorbed = max(0, int(raw.get("absorbed_blocks") or 0))
    except (TypeError, ValueError):
        absorbed = 0
    return {
        "entries": entries[-DIGEST_KEEP:],
        "trimmed": trimmed,
        "absorbed_blocks": absorbed,
    }


_HEAD_MARKS = re.compile(r"^[#>\s]+")
_LIST_MARK = re.compile(r"^([-+*•]|\d+[.)])\s+")
_EMPHASIS = re.compile(r"\*\*|__|~~|\*|`")


def plain_text(text: Any) -> str:
    """Прибрати markdown-маркери й зайві пробіли — для назв і прев'ю."""
    flat = _collapse(text)
    if not flat:
        return ""
    flat = _HEAD_MARKS.sub("", flat)      # "## Заголовок" → "Заголовок"
    flat = _LIST_MARK.sub("", flat)       # "- пункт", "1. крок" → "пункт", "крок"
    flat = _EMPHASIS.sub("", flat)        # **жирний**, `код`, ~~закреслений~~
    return _collapse(flat)


def shorten(text: str, limit: int) -> str:
    """Обрізати текст по межі слова, додавши «…» (жорстко, якщо слово довге)."""
    limit = max(8, int(limit))
    text = _as_text(text)
    if len(text) <= limit:
        return text
    cut = text[:limit].rstrip()
    head = cut.rsplit(" ", 1)[0].rstrip(" ,.;:—–-")
    if len(head) >= max(8, limit // 3):
        cut = head
    return cut + "…"


def _format_time(value: float) -> str:
    """Час у форматі ``05.11.2026 23:14`` (порожній рядок, якщо число дивне)."""
    try:
        return time.strftime("%d.%m.%Y %H:%M", time.localtime(float(value)))
    except (OSError, ValueError, OverflowError):
        return ""


def chats_path() -> Path:
    """Шлях до файлу історії чатів за замовчуванням."""
    return app_data_dir() / "chats.json"


# ─────────────────────────────────────────────────────────────────────────────
# Повідомлення
# ─────────────────────────────────────────────────────────────────────────────

@dataclass
class ChatMessage:
    """Одне повідомлення розмови.

    ``role`` — одна з :data:`ROLES`; ``meta`` — довільні дані (назва моделі,
    тривалість, шлях файлу тощо). ``meta`` має бути словником, інакше
    :meth:`from_dict` його відкидає.
    """

    role: str
    text: str = ""
    timestamp: float = field(default_factory=time.time)
    meta: dict[str, Any] = field(default_factory=dict)

    def to_dict(self) -> dict[str, Any]:
        """Представлення для JSON."""
        meta = self.meta if isinstance(self.meta, dict) else {}
        return {
            "role": self.role,
            "text": self.text,
            "timestamp": self.timestamp,
            "meta": dict(meta),
        }

    @classmethod
    def from_dict(cls, data: Any) -> "ChatMessage":
        """Створити повідомлення зі словника, не кидаючи на смітті.

        Відсутні ключі, зайві ключі, ``None`` замість словника чи числа
        замість тексту не спричиняють винятку — беруться безпечні значення
        за замовчуванням.
        """
        if not isinstance(data, dict):
            return cls(role="user")
        role = _as_text(data.get("role")).strip() or "user"
        text = _as_text(data.get("text"))
        timestamp = _as_float(data.get("timestamp"), time.time())
        raw_meta = data.get("meta")
        meta: dict[str, Any] = {}
        if isinstance(raw_meta, dict):
            meta = {str(key): value for key, value in raw_meta.items()}
        return cls(role=role, text=text, timestamp=timestamp, meta=meta)


# ─────────────────────────────────────────────────────────────────────────────
# Розмова
# ─────────────────────────────────────────────────────────────────────────────

@dataclass(frozen=True)
class ChatProjectResult:
    """Last ordinary file-bearing turn. Never replay operations from this record."""

    chat_id: str
    workspace: str
    turn_id: str
    outcome: str
    truncated: bool
    artifacts: tuple[project_results.FileArtifact, ...]

    def to_dict(self) -> dict[str, Any]:
        return {
            "version": 1, "chat_id": self.chat_id, "workspace": self.workspace,
            "turn_id": self.turn_id, "outcome": self.outcome, "truncated": self.truncated,
            "artifacts": project_results.serialize_artifacts(self.artifacts),
        }

    @classmethod
    def parse(cls, raw: Any, chat_id: str, workspace: str) -> "ChatProjectResult | None":
        fields = {"version", "chat_id", "workspace", "turn_id", "outcome", "truncated", "artifacts"}
        if (not isinstance(raw, dict) or raw.keys() != fields
                or type(raw["version"]) is not int or raw["version"] != 1
                or not chat_id or raw["chat_id"] != chat_id
                or not isinstance(raw["workspace"], str) or not workspace
                or not os.path.isabs(raw["workspace"]) or len(raw["workspace"]) > 32768
                or not isinstance(raw["turn_id"], str) or not re.fullmatch(r"[0-9a-f]{32}", raw["turn_id"])
                or type(raw["truncated"]) is not bool or not isinstance(raw["outcome"], str)
                or raw["outcome"] not in {"interrupted", *(s.value for s in task_lifecycle.Status)}):
            return None
        try:
            # Old chats can have a relative binding. Match the host's cached
            # path comparison without resolving links or changing that binding.
            root = os.path.abspath(raw["workspace"])
            if os.path.normcase(root) != os.path.normcase(os.path.abspath(workspace)):
                return None
            rows = project_results.historical_snapshot(project_results.parse_artifacts(raw["artifacts"]))
        except (OSError, TypeError, ValueError):
            return None
        if not rows:
            return None
        return cls(chat_id, root, raw["turn_id"], raw["outcome"], raw["truncated"], rows)


@dataclass
class Chat:
    """Одна розмова з агентом."""

    id: str = field(default_factory=lambda: uuid.uuid4().hex[:12])
    title: str = ""
    workspace: str = ""
    created_at: float = field(default_factory=time.time)
    updated_at: float = field(default_factory=time.time)
    messages: list[ChatMessage] = field(default_factory=list)
    archived: bool = False
    pinned: bool = False
    model: str = ""
    effort: str = ""
    #: Стан сесії агента для списку: "idle" | "working" | "done" | "queued".
    status: str = STATUS_IDLE
    #: Контекст агента ЦЬОГО чату (повідомлення у форматі OpenAI).
    #:
    #: Навіщо окреме поле: раніше ``AgentRunner`` мав одну сесію на всю
    #: програму. Після перемикання чату вона очищалась — і продовжити
    #: розмову було неможливо (агент не бачив жодного попереднього кроку),
    #: а якщо не очищалась, то контекст СУСІДНЬОГО чату просочувався в
    #: новий. Тепер контекст належить запису чату й відновлюється разом із
    #: ним — так само, як повідомлення.
    context: list[dict[str, Any]] = field(default_factory=list)
    #: Стан розуміння завдання в цьому чаті (мета, обмеження, згадки).
    #:
    #: Окремо від ``context``: ``context`` — це те, що бачить МОДЕЛЬ, а тут —
    #: те, що знає IDE: «над чим ми працюємо», «що не можна ламати»,
    #: «на що посилалось „воно“». Без цього після перезапуску агент знову
    #: питав би те, що людина вже пояснила.
    state: dict[str, Any] = field(default_factory=dict)
    #: Хроніка довгого чату: стислий слід того, що вже не вміщається у
    #: вікно моделі (див. :mod:`longchat`).
    #:
    #: Навіщо в записі чату. Без цього поля довгий чат після перезапуску
    #: IDE втрачав би початок розмови НАЗАВЖДИ: ``context`` містить лише
    #: те, що влізло у вікно, а витіснене осідало тільки в пам'яті, звідки
    #: його ще треба знайти пошуком. Хроніка повертає зв'язність одразу.
    digest: dict[str, Any] = field(default_factory=dict)
    #: Git-публікація, прив'язана до ЦЬОГО чату й ЦЬОГО проєкту.
    #:
    #: Навіщо в чаті, а не в налаштуваннях. Користувач працює в кількох
    #: проєктах одночасно, і «на GitHub» у кожного своя адреса. Спільне
    #: поле в налаштуваннях означало б, що чат проєкту А відправив зміни
    #: в репозиторій проєкту Б.
    #:
    #: ``git_remote`` — адреса, яку агент показав у питанні (для журналу);
    #: ``git_last_push`` — час останньої успішної відправки (epoch);
    #: ``git_auto_ask`` — чи питати «оновити файли на GitHub?» після роботи.
    git_remote: str = ""
    git_last_push: float = 0.0
    git_auto_ask: bool = True
    thought_stages: list[dict[str, Any]] = field(default_factory=list)
    project_result: ChatProjectResult | None = None

    # ── серіалізація ───────────────────────────────────────────────────────
    def to_dict(self, *, include_messages: bool = True) -> dict[str, Any]:
        """JSON metadata, optionally without the separately stored transcript."""
        return {
            "id": self.id,
            "title": self.title,
            "workspace": self.workspace,
            "created_at": self.created_at,
            "updated_at": self.updated_at,
            "archived": self.archived,
            "pinned": self.pinned,
            "model": self.model,
            "effort": self.effort,
            "status": self.status,
            "context": _clean_context(self.context),
            "state": dict(self.state) if isinstance(self.state, dict) else {},
            "digest": _clean_digest(self.digest),
            "git_remote": _as_text(self.git_remote),
            "git_last_push": _as_float(self.git_last_push, 0.0),
            "git_auto_ask": bool(self.git_auto_ask),
            "messages": [message.to_dict() for message in self.messages] if include_messages else [],
            "project_result": self.project_result.to_dict() if self.project_result else None,
            "thought_stages": [dict(s) for s in self.thought_stages if isinstance(s, dict)],
        }

    @classmethod
    def from_dict(cls, data: Any) -> "Chat":
        """Створити розмову зі словника, терпимо до сміття.

        Не кидає навіть на ``None``, рядку, списку, кривих типах чи зайвих
        ключах: відсутні поля отримують безпечні значення, пошкоджені
        повідомлення (не-словники) просто пропускаються.
        """
        now = time.time()
        if not isinstance(data, dict):
            return cls(created_at=now, updated_at=now)
        chat_id = _as_text(data.get("id")).strip()
        if not re.fullmatch(r"[0-9A-Za-z_-]{1,64}", chat_id):
            chat_id = uuid.uuid4().hex[:12]
        created_at = _as_float(data.get("created_at"), now)
        updated_at = _as_float(data.get("updated_at"), created_at)
        messages: list[ChatMessage] = []
        raw_messages = data.get("messages")
        if isinstance(raw_messages, list):
            for item in raw_messages:
                if not isinstance(item, dict):
                    continue          # не-словник — тихо пропускаємо
                try:
                    messages.append(ChatMessage.from_dict(item))
                except Exception:     # noqa: BLE001 - дані з диска не мають валити старт
                    LOG.debug("Пропущено пошкоджене повідомлення", exc_info=True)
        raw_ts = data.get("thought_stages")
        ts_list = [dict(s) for s in raw_ts if isinstance(s, dict)] if isinstance(raw_ts, list) else []
        return cls(
            thought_stages=ts_list,
            project_result=ChatProjectResult.parse(data.get("project_result"), chat_id, _as_text(data.get("workspace"))),
            id=chat_id,
            title=_as_text(data.get("title")),
            workspace=_as_text(data.get("workspace")),
            created_at=created_at,
            updated_at=updated_at,
            messages=messages,
            archived=_as_bool(data.get("archived")),
            pinned=_as_bool(data.get("pinned")),
            model=_as_text(data.get("model")),
            effort=_as_text(data.get("effort")),
            status=normalise_status(data.get("status")),
            context=_clean_context(data.get("context")),
            state=data.get("state") if isinstance(data.get("state"), dict) else {},
            digest=_clean_digest(data.get("digest")),
            git_remote=_as_text(data.get("git_remote")),
            git_last_push=_as_float(data.get("git_last_push"), 0.0),
            git_auto_ask=_as_bool(data.get("git_auto_ask", True), True),
        )

    # ── вміст ──────────────────────────────────────────────────────────────
    def add(self, role_or_message: ChatMessage | str, text: str = "") -> ChatMessage:
        """Додати повідомлення й оновити ``updated_at``.

        Приймає або готовий :class:`ChatMessage`, або роль і текст::

            chat.add("user", "привіт")
            chat.add(ChatMessage(role="assistant", text="вітаю"))

        Повертає додане повідомлення.
        """
        if isinstance(role_or_message, ChatMessage):
            message = role_or_message
        else:
            role = _as_text(role_or_message).strip() or "user"
            message = ChatMessage(role=role, text=_as_text(text))
        if not isinstance(message.text, str):
            message.text = _as_text(message.text)
        if isinstance(self.messages, _ColdTranscript) and not isinstance(self.messages, _PagedTranscript):
            # Mutation of an inactive, read-only transcript is explicit.
            cold = self.messages
            self.messages = list(cold)
            cold.discard_cache()
        self.messages.append(message)
        self.updated_at = time.time()
        return message

    def auto_title(self, text: str = "", limit: int = 48) -> str:
        """Назва розмови з першого повідомлення користувача.

        Markdown-маркери й обрамлення на кшталт ``**…**`` та ``` `…` ```
        прибираються, пробіли згортаються, довгий текст обрізається по межі
        слова з «…». Якщо ``text`` порожній, береться перше повідомлення
        користувача з розмови.
        """
        source = _as_text(text)
        if not source.strip():
            source = next(
                (message.text for message in self.messages
                 if message.role == "user" and message.text.strip()),
                "",
            )
        plain = plain_text(source)
        return shorten(plain, limit) if plain else ""

    def preview(self, limit: int = 90) -> str:
        """Останнє повідомлення, згорнуте в один рядок (для списку чатів).

        Використовує :func:`plain_text`, а не ``_collapse``: інакше в
        списку видно сиру розмітку («**Крок 1.** …»), а не текст.
        """
        if not self.messages:
            return ""
        return shorten(plain_text(self.messages[-1].text), limit)

    # ── властивості ────────────────────────────────────────────────────────
    @property
    def message_count(self) -> int:
        """Скільки повідомлень у розмові."""
        return len(self.messages)

    @property
    def age_text(self) -> str:
        """Відносний час останньої активності українською."""
        if not self.updated_at:
            return ""
        stamp = _as_float(self.updated_at, 0.0)
        if not stamp:
            return ""
        delta = time.time() - stamp
        if delta < 0:
            delta = 0.0
        if delta < 60:
            return "щойно"
        if delta < 3600:
            return f"{int(delta // 60)} хв тому"
        if delta < 86_400:
            return f"{int(delta // 3600)} год тому"
        if delta < 6 * 86_400:
            return f"{int(delta // 86_400)} дн тому"
        return time.strftime("%d.%m", time.localtime(stamp))


# ─────────────────────────────────────────────────────────────────────────────
# Сховище
# ─────────────────────────────────────────────────────────────────────────────

# Wallet-bound envelope; no extra credential, password or stored data key.
_MAX_HISTORY_BYTES = 64 * 1024 * 1024
_MAX_HISTORY_FILE = 90 * 1024 * 1024
_HISTORY_PROTECTION = "wallet-profile-v1"
_HISTORY_RECORD = "profile-history"
# V2 is one atomically published file containing independently authenticated
# bounded segments. The generation and ordinal are part of the wallet AEAD
# record identity; an authenticated empty final segment proves completeness.
_SEGMENT_MAGIC = b"CHPOK-CHAT-2\x00"
_SEGMENT_TARGET_BYTES = 4 * 1024 * 1024
_SEGMENT_MAX_CIPHER = 64 * 1024 * 1024 + 128
_INCREMENTAL_MAGIC = b"SQLite format 3\x00"
_INCREMENTAL_MANIFEST = "profile-history-v3-manifest"
_INCREMENTAL_ROWS = 128
_INCREMENTAL_SCHEMA = "CREATE TABLE records (id TEXT PRIMARY KEY NOT NULL, blob BLOB NOT NULL) WITHOUT ROWID"


def _segment_record(generation: bytes, ordinal: int) -> str:
    return f"profile-history-v2:{generation.hex()}:{ordinal}"


def _segment_json(value: Any) -> bytes:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"),
                      default=str).encode("utf-8") + b"\n"


class _ColdTranscript(Sequence):
    """Read-only committed pages for an inactive chat; shared one-page cache.

    Callers that mutate a chat must first materialize it. The active chat
    remains a normal list, preserving the model runner's identity contract.
    """

    def __init__(self, store, chat_id, counts, refs):
        self.store = store
        self.chat_id = chat_id
        self.refs = tuple(refs)
        self.ends = []
        total = 0
        for count in counts:
            total += count
            self.ends.append(total)

    def __len__(self):
        return self.ends[-1] if self.ends else 0

    def __getitem__(self, index):
        if isinstance(index, slice):
            start, stop, step = index.indices(len(self))
            if step == 1:
                return self._slice_prefix(start, stop)
            return [self[pos] for pos in range(start, stop, step)]
        if index < 0:
            index += len(self)
        if not 0 <= index < len(self):
            raise IndexError(index)
        page = bisect_right(self.ends, index)
        slot = f"{self.chat_id}:{page}"
        ref = self.refs[page]
        if (self.store.storage_fault or self.store._wallet_session_closed
                or self.store._incremental_slots.get(slot) != ref):
            raise OSError("Cold history page revision unavailable")
        key = (slot, ref)
        cached = self.store._cold_page_cache
        if cached is None or cached[0] != key or self.store.wallet_access_fault:
            rows = self.store.read_committed_page(self.chat_id, page, _expected=ref)
            start = self.ends[page - 1] if page else 0
            if len(rows) != self.ends[page] - start:
                raise OSError("Cold history page length changed")
            cached = (key, rows)
            self.store._cold_page_cache = cached
        start = self.ends[page - 1] if page else 0
        # The cache is read-only. Never allow a caller to change a cached
        # committed record without going through the explicit mutation path.
        return copy.deepcopy(cached[1][index - start])

    def _slice_prefix(self, start, stop):
        """Read contiguous committed rows in bounded SQLite transactions."""
        if start >= stop:
            return []
        first = bisect_right(self.ends, start)
        last = bisect_right(self.ends, stop - 1)
        if first == last:
            return [self[pos] for pos in range(start, stop)]
        result = []
        for page in range(first, last + 1, 8):
            end = min(last, page + 7)
            result.extend(self.store._read_cold_slice(self, page, end, start, stop))
        return result

    def identity_at(self, index):
        page = bisect_right(self.ends, index)
        return (self.refs[page][0], index)

    def discard_cache(self):
        cached = self.store._cold_page_cache
        if cached is not None and cached[0][0].startswith(self.chat_id + ":"):
            self.store._cold_page_cache = None


class _PagedTranscript(_ColdTranscript):
    """Immutable committed prefix plus an appendable in-memory tail."""

    def __init__(self, store, chat_id, counts, refs, tail):
        super().__init__(store, chat_id, counts, refs)
        self.tail = tail

    @property
    def prefix_count(self):
        return super().__len__()

    def __len__(self):
        return self.prefix_count + len(self.tail)

    def __getitem__(self, index):
        if isinstance(index, slice):
            start, stop, step = index.indices(len(self))
            if step != 1:
                return [self[pos] for pos in range(start, stop, step)]
            if start >= stop:
                return []
            prefix = self.prefix_count
            result = self._slice_prefix(start, min(stop, prefix)) if start < prefix else []
            result.extend(self.tail[max(0, start - prefix):max(0, stop - prefix)])
            return result
        if index < 0:
            index += len(self)
        if not 0 <= index < len(self):
            raise IndexError(index)
        if index < self.prefix_count:
            return super().__getitem__(index)
        return self.tail[index - self.prefix_count]

    def identity_at(self, index):
        if index < self.prefix_count:
            return super().identity_at(index)
        return id(self.tail[index - self.prefix_count])

    def append(self, message):
        self.tail.append(message)


def iter_transcript_rows(messages, start=0, stop=None):
    """Yield indexed rows from a bounded snapshot, without hydrating cold history.

    Read at most two committed pages together. Release the database lock before
    yielding and recheck the page revision and wallet authority at each row.
    Plain lists and the hot tail retain their existing identity semantics.
    """
    end = len(messages) if stop is None else min(len(messages), stop)
    pos = max(0, start)
    if isinstance(messages, _ColdTranscript):
        prefix = messages.prefix_count if isinstance(messages, _PagedTranscript) else len(messages)
        cold_end = min(end, prefix)
        while pos < cold_end:
            first = bisect_right(messages.ends, pos)
            last = min(first + 1, bisect_right(messages.ends, cold_end - 1))
            boundary = min(cold_end, messages.ends[last])
            rows = messages.store._read_cold_slice(messages, first, last, pos, boundary)
            if len(rows) != boundary - pos:
                raise OSError("Cold history scan length changed")
            for row in rows:
                page = bisect_right(messages.ends, pos)
                store = messages.store
                if (store.storage_fault or store._wallet_session_closed
                        or store.wallet_access_fault
                        or store._incremental_slots.get(f"{messages.chat_id}:{page}") != messages.refs[page]):
                    raise OSError("Cold history scan revision unavailable")
                yield pos, row
                pos += 1
            del rows
    while pos < end:
        if pos >= len(messages):
            raise OSError("Transcript shortened during scan")
        yield pos, messages[pos]
        pos += 1


def transcript_identity(messages, index):
    """Stable identity for a committed record, even after cache eviction."""
    if isinstance(messages, _ColdTranscript):
        return messages.identity_at(index)
    return id(messages[index])


class ChatStore:
    """Файлове сховище розмов.

    Список :attr:`chats` зберігає порядок вставлення (нові — на початку),
    а сортування «закріплені → найновіші» роблять :meth:`visible`
    і :meth:`search`. Так індекси в списку не стрибають, поки інтерфейс
    малює рядки, а порядок на екрані задає сама панель.
    """

    def __init__(self, path: Path | None = None, *, wallet_storage=None,
                 allow_legacy_migration: bool = False,
                 incremental_history: bool = False,
                 cold_history: bool = False,
                 active_cold_history: bool = False, _blocked: bool = False) -> None:
        self.path: Path = Path(path) if path else chats_path()
        # The host must supply a trusted, authorized local wallet storage
        # session. Never obtain root material from a model or an RPC.
        if wallet_storage is not None:
            from .encrypted_wallet_storage import EncryptedWalletStorage
            if type(wallet_storage) is not EncryptedWalletStorage:
                raise TypeError("Expected verified local wallet storage")
        self._wallet_storage = wallet_storage
        self._desktop_wallet_binding = None
        self._wallet_access_fault = False
        self._wallet_session_closed = False
        if incremental_history and wallet_storage is None:
            raise PermissionError("Incremental history requires a verified wallet")
        self._incremental_requested = incremental_history is True
        if cold_history and wallet_storage is None:
            raise PermissionError("Cold history requires a verified wallet")
        self._cold_history = cold_history is True
        if active_cold_history and (wallet_storage is None or not cold_history):
            raise PermissionError("Active paging requires wallet-backed cold history")
        self._active_cold_history = active_cold_history is True
        # Global per-store cache, not one decrypted page per inactive chat.
        self._cold_page_cache = None
        self._incremental_manifest_hash = None
        self._incremental_slots = {}
        self._snapshot_revision = None
        self._allow_legacy_migration = allow_legacy_migration is True
        self._legacy_history = False
        self._protected_history = False
        self._write_fault = False
        self.chats: list[Chat] = []
        self.active_id: str = ""
        self._save_lock = threading.Lock()
        self._checkpoint_lock = threading.Lock()
        self._save_timer: threading.Timer | None = None
        self._saved_timer: threading.Timer | None = None
        self._storage_fault = _blocked is True
        if not self._storage_fault:
            self._load()

    @classmethod
    def open_desktop_history(cls, path: Path | None = None, *, confirm_legacy=None):
        """Use the native wallet selection, without starting a chain writer.

        The wallet session is local and independent of the chain process.
        Existing plaintext belongs to an unidentified local profile: only
        explicit confirmation may associate it with the selected wallet.
        A failed protected open never falls back to plaintext.
        """
        from . import device_key_store as device, swarm_mesh
        from .encrypted_wallet_storage import EncryptedWalletStorage

        path = Path(path) if path is not None else chats_path()
        wallet = None
        try:
            local = swarm_mesh.default_chain_dir(create=False)
            policy = device.load_startup_policy(local)
            if policy is None:
                return cls(path)
            cloud = swarm_mesh.find_desktop_gdrive_vault()
            if cloud is None:
                raise PermissionError("Selected wallet vault unavailable")
            address, _owner_pin = policy
            wallet = EncryptedWalletStorage(address, local, cloud, consent=True)
            store = cls(path, wallet_storage=wallet, incremental_history=True,
                        cold_history=True, active_cold_history=True)
            if store.storage_fault:
                wallet.close()
                return store
            store._desktop_wallet_binding = (address, local.resolve(), cloud.resolve())
            if store._legacy_history:
                if not callable(confirm_legacy) or confirm_legacy(address) is not True:
                    # No implicit migration, no silent downgrade of protected data.
                    # Keep the already verified legacy snapshot unchanged.
                    wallet.close()
                    store._wallet_storage = None
                    store._desktop_wallet_binding = None
                    store._incremental_requested = False
                    store._cold_history = store._active_cold_history = False
                    return store
                if device.load_startup_policy(local) != policy:
                    raise PermissionError("Wallet selection changed")
                store._allow_legacy_migration = True
                if not store._save_sync():
                    wallet.close()
                    return cls(path, _blocked=True)
            return store
        except Exception:
            if wallet is not None:
                wallet.close()
            LOG.warning("Desktop history wallet unavailable; original history retained")
            return cls(path, _blocked=True)

    def _wallet_for_io(self):
        """Reopen only the originally selected wallet and authenticate its history.

        The caller serializes this with the existing save lock. No pending
        messages, references, context or digest are replaced on recovery.
        A different wallet or changed committed manifest requires a restart
        and explicit recovery; never create a replacement profile.
        """
        wallet = self._wallet_storage
        if self._wallet_session_closed:
            raise PermissionError("History session closed")
        binding = self._desktop_wallet_binding
        if binding is None:
            return wallet
        from . import device_key_store as device, swarm_mesh
        from .encrypted_wallet_storage import EncryptedWalletStorage
        candidate = None
        try:
            address, local, cloud = binding
            policy = device.load_startup_policy(local)
            if policy is None or policy[0] != address:
                raise PermissionError("Selected history wallet changed")
            vault = swarm_mesh.find_desktop_gdrive_vault()
            if vault is None or vault.resolve() != cloud:
                raise PermissionError("Selected history vault changed")
            checkpoint = device.load_checkpoint(address)
            if wallet is not None and wallet.matches_checkpoint(checkpoint):
                self._wallet_access_fault = False
                return wallet
            self._cold_page_cache = None
            if self._protected_history and self._incremental_manifest_hash is None:
                raise PermissionError("Legacy encrypted history requires restart")
            candidate = EncryptedWalletStorage(address, local, cloud, consent=True)
            if self._incremental_manifest_hash is not None:
                db = self._incremental_connection(self.path, readonly=True)
                try:
                    db.execute("BEGIN")
                    cipher = self._record_blob(db, "manifest")
                    if hashlib.sha256(cipher).hexdigest() != self._incremental_manifest_hash:
                        raise OSError("Committed history changed; reopen required")
                    candidate.open_profile_data("chat-history", _INCREMENTAL_MANIFEST, cipher)
                finally:
                    db.close()
            else:
                # A fresh profile must still be the same on-disk snapshot.
                self._check_snapshot_revision()
            if (device.load_startup_policy(local) != policy
                    or not candidate.matches_checkpoint(device.load_checkpoint(address))):
                raise PermissionError("Wallet selection changed during reopen")
            self._wallet_storage = candidate
            candidate = None
            if wallet is not None:
                wallet.close()
            self._wallet_access_fault = False
            return self._wallet_storage
        except Exception:
            if candidate is not None:
                candidate.close()
            if wallet is not None:
                wallet.close()
            self._wallet_access_fault = True
            self._cold_page_cache = None
            raise

    @property
    def wallet_access_fault(self) -> bool:
        return self._wallet_access_fault

    def retry_wallet_history(self) -> bool:
        """Schedule one recovery attempt using the ordinary debounced writer."""
        if (self._desktop_wallet_binding is None or self._wallet_session_closed
                or self._storage_fault or not self._wallet_access_fault):
            return False
        if not self._save_lock.acquire(blocking=False):
            return False
        try:
            if (self._save_timer is not None and self._save_timer.is_alive()
                    and not self._save_timer.finished.is_set()):
                return False
            self.save()
            return True
        finally:
            self._save_lock.release()

    def close_wallet_session(self) -> None:
        """Release wallet authority and decrypted cache at final host teardown."""
        with self._save_lock:
            self._wallet_session_closed = True
            if self._save_timer is not None:
                self._save_timer.cancel()
            self._cold_page_cache = None
            if self._wallet_storage is not None:
                self._wallet_storage.close()

    # ── файл ───────────────────────────────────────────────────────────────
    @staticmethod
    def _history_lock_path(path: Path) -> Path:
        return path.with_name(path.name + ".lock")

    @staticmethod
    def _check_sqlite_files(path: Path) -> bool:
        """Reject linked/nonregular database or journal paths and WAL mode.

        V3 uses DELETE journaling only. The return value indicates an
        existing rollback journal which may require SQLite crash recovery.
        """
        journal = path.with_name(path.name + "-journal")
        for item in (path, journal, path.with_name(path.name + "-wal"),
                     path.with_name(path.name + "-shm")):
            try:
                info = item.lstat()
            except FileNotFoundError:
                continue
            if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
                    or getattr(info, "st_file_attributes", 0) & 0x400):
                raise PermissionError("Linked or nonregular history database component")
            if item.name.endswith(("-wal", "-shm")) and item != path:
                raise PermissionError("Unsupported history WAL sidecar")
        return journal.exists()

    @staticmethod
    def _incremental_connection(path: Path, *, create: bool = False,
                                readonly: bool = False):
        ChatStore._check_sqlite_files(path)
        mode = "ro" if readonly else ("rwc" if create else "rw")
        db = sqlite3.connect(path.resolve().as_uri() + "?mode=" + mode,
                             uri=True, timeout=5, isolation_level=None)
        try:
            db.execute("PRAGMA trusted_schema=OFF")
            db.execute("PRAGMA mmap_size=0")
            db.execute("PRAGMA cache_size=-8192")
            if create:
                db.execute(_INCREMENTAL_SCHEMA)
            else:
                schema = db.execute(
                    "SELECT type,name,sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'"
                ).fetchall()
                if schema != [("table", "records", _INCREMENTAL_SCHEMA)]:
                    raise ValueError("Unexpected history database schema")
            if not readonly:
                # Only ciphertext is written to SQLite or its rollback journal.
                if db.execute("PRAGMA journal_mode=DELETE").fetchone()[0] != "delete":
                    raise OSError("Unsupported history journal mode")
                db.execute("PRAGMA synchronous=FULL")
                db.execute("PRAGMA secure_delete=ON")
            return db
        except BaseException:
            db.close()
            raise

    @staticmethod
    def _disk_revision(info):
        return (info.st_dev, info.st_ino, info.st_size,
                info.st_mtime_ns, info.st_ctime_ns)

    def _snapshot_fingerprint(self, stream):
        """Hash the exact snapshot using one open handle, on every OS.

        Windows path stat and handle fstat do not necessarily expose the
        same identity fields. Never compare tuples from different APIs.
        """
        before = self._disk_revision(os.fstat(stream.fileno()))
        stream.seek(0)
        digest = hashlib.sha256()
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
        if self._disk_revision(os.fstat(stream.fileno())) != before:
            raise OSError("History changed during fingerprint")
        stream.seek(0)
        return digest.hexdigest()

    def _check_snapshot_revision(self) -> None:
        """Reject stale snapshot writers, including those predating v3 migration.

        This is a best-effort filesystem fence, not an interprocess lock.
        V3-to-v3 writers are separately serialized by SQLite transactions.
        """
        if self.path.is_symlink():
            raise PermissionError("Linked history destination")
        try:
            with self.path.open("rb") as stream:
                if stream.read(len(_INCREMENTAL_MAGIC)) == _INCREMENTAL_MAGIC:
                    raise OSError("History migrated to incremental storage; reopen required")
                revision = self._snapshot_fingerprint(stream)
        except FileNotFoundError:
            revision = None
        if revision != self._snapshot_revision:
            raise OSError("History changed on disk; reopen required")

    @staticmethod
    def _record_blob(db, record_id: str) -> bytes:
        # Check the size in SQL before allocating a potentially damaged blob.
        row = db.execute("SELECT length(blob) FROM records WHERE id=?", (record_id,)).fetchone()
        if row is None or not 1 <= row[0] <= _SEGMENT_MAX_CIPHER:
            raise ValueError("Missing or oversized encrypted history record")
        raw = db.execute("SELECT blob FROM records WHERE id=?", (record_id,)).fetchone()[0]
        if type(raw) is not bytes or len(raw) != row[0]:
            raise ValueError("Invalid encrypted history record")
        return raw

    def _read_incremental(self) -> tuple[list[Chat], str]:
        wallet = self._wallet_storage
        if wallet is None:
            raise PermissionError("Protected history requires original wallet")
        # SQLite needs write permission to roll back a hot DELETE journal
        # after a killed writer. Only an authorized local wallet may take
        # the cooperating process lock and perform that recovery.
        if self._check_sqlite_files(self.path):
            with wallet_process_lock(self._history_lock_path(self.path)):
                wallet.read()
                recovery = self._incremental_connection(self.path)
                recovery.close()
        db = self._incremental_connection(self.path, readonly=True)
        try:
            db.execute("BEGIN")
            cipher = self._record_blob(db, "manifest")
            raw = wallet.open_profile_data("chat-history", _INCREMENTAL_MANIFEST, cipher)
            manifest = json.loads(raw)
            if (not isinstance(manifest, dict) or set(manifest) != {"version", "active", "slots"}
                    or manifest["version"] != 3 or not isinstance(manifest["active"], str)
                    or not isinstance(manifest["slots"], list)):
                raise ValueError("Invalid history manifest")
            chats = []
            slots = {}
            ids = set()
            seen = set()
            current = None
            page = 0
            cold_counts = {}
            for entry in manifest["slots"]:
                if not isinstance(entry, list) or len(entry) != 4:
                    raise ValueError("Invalid history manifest entry")
                slot, record_id, plain_hash, cipher_hash = entry
                if (not isinstance(slot, str) or slot in slots
                        or not isinstance(record_id, str) or not re.fullmatch(r"[0-9a-f]{32}", record_id)
                        or record_id in ids or any(not isinstance(h, str) or
                        not re.fullmatch(r"[0-9a-f]{64}", h) for h in (plain_hash, cipher_hash))):
                    raise ValueError("Invalid history manifest identity")
                blob = self._record_blob(db, record_id)
                if hashlib.sha256(blob).hexdigest() != cipher_hash:
                    raise ValueError("History ciphertext mismatch")
                body = wallet.open_profile_data("chat-history", "profile-history-v3:" + record_id, blob)
                if hashlib.sha256(body).hexdigest() != plain_hash:
                    raise ValueError("History content mismatch")
                row = json.loads(body)
                if slot.endswith(":meta"):
                    if not isinstance(row, dict) or row.get("messages") != []:
                        raise ValueError("Invalid chat metadata")
                    current = Chat.from_dict(row)
                    if (current.id != row.get("id") or current.id in seen
                            or slot != current.id + ":meta"):
                        raise ValueError("Duplicate or invalid chat")
                    chats.append(current)
                    seen.add(current.id)
                    page = 0
                else:
                    if (current is None or slot != f"{current.id}:{page}"
                            or not isinstance(row, list) or not 1 <= len(row) <= _INCREMENTAL_ROWS
                            or any(not isinstance(item, dict) for item in row)):
                        raise ValueError("Invalid history page")
                    parsed = [ChatMessage.from_dict(item) for item in row]
                    if self._cold_history and (current.id != manifest["active"]
                                               or self._active_cold_history):
                        cold_counts.setdefault(current.id, []).append(len(parsed))
                        if current.id == manifest["active"]:
                            # Retain only the last committed page as the mutable tail.
                            current.messages = parsed
                    else:
                        current.messages.extend(parsed)
                    page += 1
                slots[slot] = (record_id, plain_hash, cipher_hash)
                ids.add(record_id)
            if db.execute("SELECT count(*) FROM records").fetchone()[0] != len(ids) + 1:
                raise ValueError("Unexpected history records")
            self._incremental_slots = slots
            self._incremental_manifest_hash = hashlib.sha256(cipher).hexdigest()
            active = manifest["active"]
            for chat in chats:
                counts = cold_counts.get(chat.id)
                if counts:
                    refs = [slots[f"{chat.id}:{page}"] for page in range(len(counts))]
                    if self._active_cold_history and chat.id == active:
                        chat.messages = _PagedTranscript(self, chat.id, counts[:-1],
                                                        refs[:-1], chat.messages)
                    else:
                        chat.messages = _ColdTranscript(self, chat.id, counts, refs)
            return chats, active if active in seen else ""
        finally:
            db.close()

    @staticmethod
    def _message_pages(messages):
        end = len(messages)
        used, batch = 2, []
        for index in range(end):
            row = _segment_json(messages[index].to_dict()).rstrip(b"\n")
            if len(row) + 2 > _MAX_HISTORY_BYTES:
                raise ValueError("Single history record limit exceeded")
            if batch and (len(batch) >= _INCREMENTAL_ROWS
                          or used + len(row) + 1 > _SEGMENT_TARGET_BYTES):
                yield len(batch), b"[" + b",".join(batch) + b"]"
                used, batch = 2, []
            batch.append(row)
            used += len(row) + 1
        if batch:
            yield len(batch), b"[" + b",".join(batch) + b"]"

    def _incremental_pages(self):
        seen = set()
        for chat in tuple(self.chats):
            if chat.id in seen or not re.fullmatch(r"[0-9A-Za-z_-]{1,64}", chat.id):
                raise ValueError("Invalid chat identifier")
            seen.add(chat.id)
            yield chat.id + ":meta", _segment_json(self._snapshot_metadata(chat))
            messages = chat.messages
            if isinstance(messages, _ColdTranscript):
                if messages.store is not self or messages.chat_id != chat.id:
                    raise ValueError("Cold transcript owner mismatch")
                for page, entry in enumerate(messages.refs):
                    slot = f"{chat.id}:{page}"
                    if self._incremental_slots.get(slot) != entry:
                        raise ValueError("Cold transcript revision mismatch")
                    yield slot, None
                if isinstance(messages, _PagedTranscript):
                    for page, (_, raw) in enumerate(self._message_pages(messages.tail), len(messages.refs)):
                        yield f"{chat.id}:{page}", raw
            else:
                for page, (_, raw) in enumerate(self._message_pages(messages)):
                    yield f"{chat.id}:{page}", raw

    def release_active_messages(self, *, keep: int = 256, max_pages: int = 8) -> int:
        """Compact only committed prefix pages; retain an appendable hot tail.

        Call on the UI thread while the model worker is idle. Never wait
        behind the asynchronous writer, and never discard the newest page.
        """
        if not self._active_cold_history or self._storage_fault:
            return 0
        if not self._save_lock.acquire(blocking=False):
            return 0
        try:
            chat = self.active()
            if chat is None or self._incremental_manifest_hash is None:
                return 0
            original = chat.messages
            if isinstance(original, _PagedTranscript):
                tail = original.tail
                refs = list(original.refs)
                counts = [end - (original.ends[i - 1] if i else 0)
                          for i, end in enumerate(original.ends)]
            elif isinstance(original, list):
                tail, refs, counts = original, [], []
            else:
                return 0
            keep = max(_INCREMENTAL_ROWS, int(keep))
            max_pages = max(1, min(32, int(max_pages)))
            if len(tail) <= keep:
                return 0
            consumed = 0
            first_page = len(refs)
            for page, (count, raw) in enumerate(self._message_pages(tail), first_page):
                if page - first_page >= max_pages or len(tail) - consumed - count < keep:
                    break
                entry = self._incremental_slots.get(f"{chat.id}:{page}")
                if entry is None or hashlib.sha256(raw).hexdigest() != entry[1]:
                    break
                refs.append(entry)
                counts.append(count)
                consumed += count
            if consumed and chat.messages is original and self.active() is chat:
                chat.messages = _PagedTranscript(self, chat.id, counts, refs, tail[consumed:])
                self._cold_page_cache = None
                return consumed
            return 0
        except (ValueError, TypeError, OSError, IndexError, RecursionError):
            LOG.warning("Active chat retained in memory; compaction refused")
            return 0
        finally:
            self._save_lock.release()

    def release_inactive_messages(self) -> int:
        """Release committed inactive lists or paged hot tails without hydration.

        Call on the UI thread while the model worker is idle. Never block
        behind a save; retry on the next idle tick if a writer owns the lock.
        Uncommitted or directly changed messages are retained.
        """
        if not self._cold_history or self._storage_fault:
            return 0
        if not self._save_lock.acquire(blocking=False):
            return 0
        released = 0
        try:
            if self._incremental_manifest_hash is None:
                return 0
            self._cold_page_cache = None
            for chat in tuple(self.chats):
                messages = chat.messages
                if chat.id == self.active_id or not messages:
                    continue
                if isinstance(messages, _PagedTranscript):
                    tail = messages.tail
                    refs = list(messages.refs)
                    counts = [end - (messages.ends[i - 1] if i else 0)
                              for i, end in enumerate(messages.ends)]
                    if any(self._incremental_slots.get(f"{chat.id}:{page}") != ref
                           for page, ref in enumerate(refs)):
                        continue
                elif isinstance(messages, _ColdTranscript):
                    continue
                else:
                    tail, refs, counts = messages, [], []
                try:
                    for page, (count, raw) in enumerate(self._message_pages(tail), len(refs)):
                        entry = self._incremental_slots.get(f"{chat.id}:{page}")
                        if entry is None or hashlib.sha256(raw).hexdigest() != entry[1]:
                            break
                        counts.append(count)
                        refs.append(entry)
                    else:
                        if (sum(counts) == len(messages) and chat.messages is messages
                                and chat.id != self.active_id
                                and f"{chat.id}:{len(counts)}" not in self._incremental_slots):
                            chat.messages = _ColdTranscript(self, chat.id, counts, refs)
                            released += len(tail)
                except (ValueError, TypeError, IndexError, OSError, RecursionError):
                    LOG.warning("Inactive chat retained in memory; compaction refused")
            return released
        finally:
            self._save_lock.release()

    def _write_incremental(self, path: Path, *, create: bool):
        wallet = self._wallet_storage
        if wallet is None:
            raise PermissionError("Protected history requires original wallet")
        db = self._incremental_connection(path, create=create)
        try:
            db.execute("BEGIN IMMEDIATE")
            previous = {} if create else self._incremental_slots
            if not create:
                cipher = self._record_blob(db, "manifest")
                if hashlib.sha256(cipher).hexdigest() != self._incremental_manifest_hash:
                    raise OSError("History changed in another session; reopen required")
                # Revalidate the pinned wallet even if no page changes.
                wallet.open_profile_data("chat-history", _INCREMENTAL_MANIFEST, cipher)
                if db.execute("SELECT count(*) FROM records").fetchone()[0] != len(previous) + 1:
                    raise ValueError("Unexpected history records")
            current = {}
            for slot, raw in self._incremental_pages():
                if raw is None:
                    old = previous.get(slot)
                    if old is None:
                        raise ValueError("Missing committed cold history page")
                    blob = self._record_blob(db, old[0])
                    if hashlib.sha256(blob).hexdigest() != old[2]:
                        raise ValueError("History ciphertext mismatch")
                    current[slot] = old
                    continue
                if len(raw) > _MAX_HISTORY_BYTES:
                    raise ValueError("History record limit exceeded")
                digest = hashlib.sha256(raw).hexdigest()
                old = previous.get(slot)
                if old is not None and old[1] == digest:
                    blob = self._record_blob(db, old[0])
                    if hashlib.sha256(blob).hexdigest() != old[2]:
                        raise ValueError("History ciphertext mismatch")
                    current[slot] = old
                    continue
                record_id = uuid.uuid4().hex
                blob = wallet.seal_profile_data("chat-history", "profile-history-v3:" + record_id, raw)
                db.execute("INSERT INTO records VALUES (?,?)", (record_id, blob))
                current[slot] = (record_id, digest, hashlib.sha256(blob).hexdigest())
            manifest = _segment_json({"version": 3, "active": self.active_id,
                                     "slots": [[slot, *entry] for slot, entry in current.items()]})
            if len(manifest) > _MAX_HISTORY_BYTES:
                raise ValueError("History manifest limit exceeded")
            cipher = wallet.seal_profile_data("chat-history", _INCREMENTAL_MANIFEST, manifest)
            db.execute("INSERT OR REPLACE INTO records VALUES ('manifest',?)", (cipher,))
            for slot, entry in previous.items():
                if current.get(slot) != entry:
                    # Do not silently erase evidence of corruption even when
                    # the affected page is being changed or deleted.
                    blob = self._record_blob(db, entry[0])
                    if hashlib.sha256(blob).hexdigest() != entry[2]:
                        raise ValueError("History ciphertext mismatch")
                    db.execute("DELETE FROM records WHERE id=?", (entry[0],))
            db.execute("COMMIT")
            return current, hashlib.sha256(cipher).hexdigest()
        finally:
            # Closing an uncommitted transaction rolls it back.
            db.close()

    def _authenticate_committed_manifest(self, db, wallet):
        db.execute("BEGIN")
        manifest = self._record_blob(db, "manifest")
        if hashlib.sha256(manifest).hexdigest() != self._incremental_manifest_hash:
            raise OSError("History changed in another session; reopen required")
        wallet.open_profile_data("chat-history", _INCREMENTAL_MANIFEST, manifest)

    def _decode_committed_page(self, db, wallet, entry):
        if entry is None:
            return []
        record_id, plain_hash, cipher_hash = entry
        blob = self._record_blob(db, record_id)
        if hashlib.sha256(blob).hexdigest() != cipher_hash:
            raise ValueError("History ciphertext mismatch")
        raw = wallet.open_profile_data("chat-history", "profile-history-v3:" + record_id, blob)
        if hashlib.sha256(raw).hexdigest() != plain_hash:
            raise ValueError("History content mismatch")
        rows = json.loads(raw)
        if (not isinstance(rows, list) or not 1 <= len(rows) <= _INCREMENTAL_ROWS
                or any(not isinstance(row, dict) for row in rows)):
            raise ValueError("Invalid history page")
        return [ChatMessage.from_dict(row) for row in rows]

    def _committed_wallet(self):
        if (self._wallet_storage is None or self._storage_fault
                or self._incremental_manifest_hash is None or self._wallet_session_closed):
            raise PermissionError("Committed incremental history unavailable")
        wallet = self._wallet_for_io()
        if wallet is None:
            raise PermissionError("Committed incremental history unavailable")
        return wallet

    def _read_cold_slice(self, transcript, first, last, start, stop):
        """Authenticate one snapshot and stream at most eight pages per batch."""
        if (transcript.store is not self or not 0 <= first <= last < len(transcript.refs)
                or last - first >= 8):
            raise ValueError("Invalid cold history batch")
        with self._save_lock:
            wallet = self._committed_wallet()
            db = self._incremental_connection(self.path, readonly=True)
            result = []
            cached = None
            try:
                self._authenticate_committed_manifest(db, wallet)
                for page in range(first, last + 1):
                    slot = f"{transcript.chat_id}:{page}"
                    ref = transcript.refs[page]
                    if self._incremental_slots.get(slot) != ref:
                        raise OSError("Cold history page revision changed")
                    rows = self._decode_committed_page(db, wallet, ref)
                    offset = transcript.ends[page - 1] if page else 0
                    if len(rows) != transcript.ends[page] - offset:
                        raise OSError("Cold history page length changed")
                    # Each returned page is newly decoded; only the final one
                    # shares a backing object with the global read-only cache.
                    selected = rows[max(0, start - offset):max(0, stop - offset)]
                    if page == last:
                        result.extend(copy.deepcopy(selected))
                        cached = ((slot, ref), rows)
                    else:
                        result.extend(selected)
                self._cold_page_cache = cached
                return result
            except Exception:
                self._cold_page_cache = None
                if self._desktop_wallet_binding is not None and wallet.closed:
                    self._wallet_access_fault = True
                raise
            finally:
                db.close()

    def read_committed_page(self, chat_id: str, page: int, *,
                            _expected=None) -> list[ChatMessage]:
        """Read one authenticated v3 page directly from disk."""
        if type(page) is not int or page < 0:
            raise ValueError("Invalid history page")
        with self._save_lock:
            wallet = self._committed_wallet()
            entry = self._incremental_slots.get(f"{chat_id}:{page}")
            if _expected is not None and entry != _expected:
                raise OSError("Cold history page revision changed")
            db = self._incremental_connection(self.path, readonly=True)
            try:
                self._authenticate_committed_manifest(db, wallet)
                return self._decode_committed_page(db, wallet, entry)
            except Exception:
                if self._desktop_wallet_binding is not None and wallet.closed:
                    self._wallet_access_fault = True
                    self._cold_page_cache = None
                raise
            finally:
                db.close()

    def _read_segmented(self, stream) -> tuple[list[Chat], str]:
        """Validate all records before publishing any restored chat in memory."""
        wallet = self._wallet_storage
        if wallet is None:
            raise PermissionError("Protected history requires original wallet")
        generation = stream.read(16)
        if len(generation) != 16:
            raise ValueError("Incomplete history generation")
        chats: list[Chat] = []
        seen: set[str] = set()
        active = None
        ordinal = 0
        while True:
            length = stream.read(4)
            if len(length) != 4:
                raise ValueError("Missing authenticated history terminator")
            size = struct.unpack(">I", length)[0]
            if not 1 <= size <= _SEGMENT_MAX_CIPHER:
                raise ValueError("Invalid history segment size")
            blob = stream.read(size)
            if len(blob) != size:
                raise ValueError("Incomplete history segment")
            raw = wallet.open_profile_data("chat-history",
                                           _segment_record(generation, ordinal), blob)
            ordinal += 1
            if not raw:
                if active is None or stream.read(1):
                    raise ValueError("Invalid history terminator")
                return chats, active if active in seen else ""
            if not raw.endswith(b"\n"):
                raise ValueError("Incomplete history record")
            for line in raw.split(b"\n")[:-1]:
                row = json.loads(line.decode("utf-8"))
                if not isinstance(row, list) or not row:
                    raise ValueError("Invalid history row")
                kind = row[0]
                if kind == "profile" and len(row) == 2 and active is None and isinstance(row[1], str):
                    active = row[1]
                elif kind == "chat" and len(row) == 2 and active is not None and isinstance(row[1], dict):
                    metadata = row[1]
                    chat = Chat.from_dict(metadata)
                    if chat.id != metadata.get("id") or chat.id in seen or metadata.get("messages") != []:
                        raise ValueError("Invalid or duplicate segmented chat")
                    seen.add(chat.id)
                    chats.append(chat)
                elif (kind == "message" and len(row) == 3 and chats
                      and row[1] == chats[-1].id and isinstance(row[2], dict)):
                    chats[-1].messages.append(ChatMessage.from_dict(row[2]))
                else:
                    raise ValueError("Unexpected history record")

    def _snapshot_metadata(self, chat: Chat) -> dict[str, Any]:
        with self._checkpoint_lock:
            return chat.to_dict(include_messages=False)

    def _snapshot_chat(self, chat: Chat) -> dict[str, Any]:
        metadata = self._snapshot_metadata(chat)
        metadata["messages"] = [message.to_dict() for message in tuple(chat.messages)]
        return metadata

    def _write_segmented(self, stream) -> None:
        """Stream bounded plaintext batches directly into encrypted frames."""
        wallet = self._wallet_storage
        if wallet is None:
            raise PermissionError("Protected history requires original wallet")
        generation = os.urandom(16)
        stream.write(_SEGMENT_MAGIC + generation)
        ordinal = 0
        pending = bytearray()

        def write_frame(raw: bytes) -> None:
            nonlocal ordinal
            blob = wallet.seal_profile_data("chat-history",
                                            _segment_record(generation, ordinal), raw)
            if len(blob) > _SEGMENT_MAX_CIPHER:
                raise ValueError("History segment limit exceeded")
            stream.write(struct.pack(">I", len(blob)))
            stream.write(blob)
            ordinal += 1

        def add(row: Any) -> None:
            encoded = _segment_json(row)
            if len(encoded) > _MAX_HISTORY_BYTES:
                raise ValueError("Single history record limit exceeded")
            if pending and len(pending) + len(encoded) > _SEGMENT_TARGET_BYTES:
                write_frame(bytes(pending))
                pending.clear()
            if len(encoded) > _SEGMENT_TARGET_BYTES:
                write_frame(encoded)
            else:
                pending.extend(encoded)

        # Keep the old public list API. Snapshot the list boundaries before
        # serializing; the UI retains ownership of message mutations.
        add(["profile", self.active_id])
        seen = set()
        for chat in tuple(self.chats):
            metadata = self._snapshot_metadata(chat)
            if chat.id in seen or not re.fullmatch(r"[0-9A-Za-z_-]{1,64}", chat.id):
                raise ValueError("Invalid or duplicate chat identifier")
            seen.add(chat.id)
            add(["chat", metadata])
            for message in tuple(chat.messages):
                add(["message", chat.id, message.to_dict()])
        if pending:
            write_frame(bytes(pending))
        write_frame(b"")

    def _load(self) -> None:
        """Load without ever replacing a damaged or unreadable history."""
        disk_opened = False
        try:
            if self.path.is_symlink():
                raise ValueError("Linked chat history")
            with self.path.open("rb") as stream:
                disk_opened = True
                header = stream.read(len(_INCREMENTAL_MAGIC))
                if header == _INCREMENTAL_MAGIC:
                    # Release the probe handle before SQLite opens its own.
                    stream.close()
                    self.chats, self.active_id = self._read_incremental()
                    self._protected_history = True
                    return
                self._snapshot_revision = self._snapshot_fingerprint(stream)
                if stream.read(len(_SEGMENT_MAGIC)) == _SEGMENT_MAGIC:
                    chats, active = self._read_segmented(stream)
                    self.chats, self.active_id = chats, active
                    self._protected_history = True
                    return
                stream.seek(0)
                raw = stream.read(_MAX_HISTORY_FILE + 1)
            if len(raw) > _MAX_HISTORY_FILE:
                raise ValueError("Chat history limit exceeded")
            data = json.loads(raw.decode("utf-8"))
            if isinstance(data, dict) and ("protection" in data or "ciphertext" in data):
                if (set(data) != {"protection", "ciphertext"}
                        or data.get("protection") != _HISTORY_PROTECTION
                        or type(data["ciphertext"]) is not str
                        or self._wallet_storage is None):
                    raise PermissionError("Protected history requires original wallet")
                encrypted = base64.b64decode(data["ciphertext"], validate=True)
                if base64.b64encode(encrypted).decode("ascii") != data["ciphertext"]:
                    raise ValueError("Noncanonical protected history")
                raw = self._wallet_storage.open_profile_data(
                    "chat-history", _HISTORY_RECORD, encrypted)
                data = json.loads(raw.decode("utf-8"))
                self._protected_history = True
            else:
                if len(raw) > _MAX_HISTORY_BYTES:
                    raise ValueError("Legacy history limit exceeded")
                self._legacy_history = True
        except FileNotFoundError:
            # A missing credential or backing wallet after opening the file
            # is a read fault, never a fresh empty profile.
            self._storage_fault = disk_opened or self.path.is_symlink()
            return
        except Exception:
            self._storage_fault=True
            LOG.warning("Chat storage requires recovery; original retained")
            return
        if isinstance(data, list):        # найпростіший формат — лише список
            raw_chats: Any = data
            raw_active: Any = ""
        elif isinstance(data, dict):
            raw_chats = data.get("chats")
            raw_active = data.get("active")
        else:
            self._storage_fault=True
            return
        if not isinstance(raw_chats,list):
            self._storage_fault=True
            return
        restored: list[Chat] = []
        seen: set[str] = set()
        for item in raw_chats:
            if not isinstance(item,dict):
                self._storage_fault=True
                continue
            try:
                chat = Chat.from_dict(item)
            except Exception:             # noqa: BLE001 - дискові дані не мають валити старт
                self._storage_fault=True
                LOG.warning("Damaged chat retained on disk; recovery required")
                continue
            if chat.id in seen:
                chat.id = uuid.uuid4().hex[:12]
                chat.project_result = None
            seen.add(chat.id)
            restored.append(chat)
        self.chats = restored
        active = _as_text(raw_active)
        self.active_id = active if any(chat.id == active for chat in restored) else ""

    @property
    def storage_fault(self) -> bool:
        return self._storage_fault

    @property
    def protection_status(self) -> str:
        if self._storage_fault:
            return "read_fault"
        if self._wallet_access_fault or self._wallet_session_closed:
            return "wallet_unavailable"
        if self._write_fault:
            return "write_blocked"
        if self._protected_history:
            return "encrypted"
        if self._legacy_history or self._wallet_storage is None:
            return "legacy"
        return "pending"

    def _save_sync(self) -> bool:
        """Serialize cooperating processes across snapshots and migration."""
        if self._storage_fault or self._wallet_session_closed:
            LOG.warning("Chat write refused pending recovery")
            return False
        try:
            self.path.parent.mkdir(parents=True, exist_ok=True)
            with wallet_process_lock(self._history_lock_path(self.path)):
                return self._save_sync_locked()
        except Exception:
            self._write_fault = True
            LOG.warning("Chat history write lock unavailable; pending data retained")
            return False

    def _save_sync_locked(self) -> bool:
        """Persist only if the existing history was successfully loaded."""
        tmp = None
        try:
            self._wallet_for_io()
            if self.path.is_symlink():
                raise PermissionError("Linked history destination")
            self._check_sqlite_files(self.path)
            if self._wallet_storage is not None:
                if self._legacy_history and not self._allow_legacy_migration:
                    raise PermissionError("Explicit history migration required")
            elif self._protected_history:
                raise PermissionError("Protected history cannot downgrade")
            self.path.parent.mkdir(parents=True, exist_ok=True)
            if self._incremental_manifest_hash is None:
                self._check_snapshot_revision()
            if self._incremental_manifest_hash is not None or self._incremental_requested:
                create = self._incremental_manifest_hash is None
                if create:
                    # Migrate through a disposable complete database. Never
                    # overwrite the original until SQLite commits and closes.
                    with tempfile.NamedTemporaryFile(dir=self.path.parent,
                            prefix=".chpok-chat-db-", delete=False) as stream:
                        tmp = Path(stream.name)
                    slots, manifest_hash = self._write_incremental(tmp, create=True)
                    with tmp.open("rb+") as stream:
                        os.fsync(stream.fileno())
                    self._check_snapshot_revision()
                    durable_io.publish_staged(tmp, self.path, replace=True)
                    durable_io.sync_directory(self.path.parent)
                else:
                    slots, manifest_hash = self._write_incremental(self.path, create=False)
                self._incremental_slots = slots
                self._incremental_manifest_hash = manifest_hash
                cached = self._cold_page_cache
                if cached is not None and slots.get(cached[0][0]) != cached[0][1]:
                    self._cold_page_cache = None
                self._protected_history = True
                self._legacy_history = self._write_fault = False
                return True
            with tempfile.NamedTemporaryFile(mode="wb",
                    dir=self.path.parent,prefix=".chpok-chat-",delete=False) as stream:
                tmp=Path(stream.name)
                if self._wallet_storage is not None:
                    self._write_segmented(stream)
                else:
                    # Unauthenticated legacy mode remains unchanged. Never
                    # use it as a fallback after wallet authorization fails.
                    payload = {
                        "version": 1,
                        "active": self.active_id,
                        "chats": [self._snapshot_chat(chat) for chat in tuple(self.chats)],
                    }
                    encoded = json.dumps(payload, ensure_ascii=False, indent=2,
                                         default=str).encode("utf-8")
                    if len(encoded) > _MAX_HISTORY_BYTES:
                        raise ValueError("Legacy history limit exceeded")
                    stream.write(encoded)
                stream.flush()
                os.fsync(stream.fileno())
            with tmp.open("rb") as staged:
                revision = self._snapshot_fingerprint(staged)
            self._check_snapshot_revision()
            durable_io.publish_staged(tmp,self.path,replace=True)
            self._snapshot_revision = revision
            durable_io.sync_directory(self.path.parent)
            self._protected_history = self._wallet_storage is not None
            self._legacy_history = not self._protected_history
            self._write_fault = False
            return True
        except Exception:
            self._write_fault = True
            if (self._desktop_wallet_binding is not None
                    and self._wallet_storage is not None and self._wallet_storage.closed):
                self._wallet_access_fault = True
                self._cold_page_cache = None
            LOG.warning("Chat history save refused or failed; recovery may be required")
            return False
        finally:
            if tmp is not None:
                try:
                    tmp.unlink(missing_ok=True)
                except OSError:
                    pass

    def _write_pending(self, timer: threading.Timer) -> bool:
        # A cancelled timer may already be waiting behind a previous write.
        # Only the current generation may write, once, unless a retry is needed.
        with self._save_lock:
            if self._save_timer is not timer or self._saved_timer is timer:
                return True
            try:
                if not self._save_sync():
                    return False
            except Exception:
                LOG.warning("Chat serialization failed", exc_info=True)
                return False
            self._saved_timer = timer
            return True

    def save(self) -> None:
        """Debounce UI updates without blocking Tk on a running disk write."""
        if self._wallet_session_closed:
            return
        if self._save_timer is not None:
            self._save_timer.cancel()
        timer = threading.Timer(0.25, lambda: self._write_pending(timer))
        timer.daemon = True
        self._save_timer = timer
        timer.start()

    def flush(self) -> bool:
        """Finish pending saves; never report damaged history as saved."""
        if self._storage_fault or self._wallet_session_closed:
            LOG.warning("Chat flush refused pending recovery")
            return False
        while True:
            timer = self._save_timer
            if timer is None:
                return not self._write_fault
            timer.cancel()
            if not self._write_pending(timer):
                return False
            # A new generation can arrive while flush waits for the writer.
            # A stale timer's successful no-op is not a durable acknowledgement.
            if self._save_timer is timer and self._saved_timer is timer:
                return not self._write_fault

    # ── доступ ─────────────────────────────────────────────────────────────

    def get(self, chat_id: str) -> Chat | None:
        """Знайти розмову за ідентифікатором."""
        if not chat_id:
            return None
        for chat in self.chats:
            if chat.id == chat_id:
                return chat
        return None

    def history_page(self, chat_id: str, *, before: int | None = None,
                     limit: int = 100) -> tuple[list[ChatMessage], int]:
        """Return a bounded chronological page and the cursor for older rows.

        The cursor is an exclusive absolute message offset; appending new
        messages does not shift it. This is an in-memory view, not disk paging.
        """
        chat = self.get(chat_id)
        if chat is None:
            return [], 0
        count = max(1, min(200, int(limit)))
        end = len(chat.messages) if before is None else max(0, min(len(chat.messages), int(before)))
        start = max(0, end - count)
        return chat.messages[start:end], start

    def active(self) -> Chat | None:
        """Поточна відкрита розмова (або ``None``)."""
        return self.get(self.active_id)

    def set_active(self, chat_id: str) -> bool:
        """Зробити розмову активною; ``""`` очищає вибір."""
        if not chat_id:
            self.active_id = ""
            self.save()
            return True
        chat = self.get(chat_id)
        if chat is None:
            return False
        if isinstance(chat.messages, _ColdTranscript) and not isinstance(chat.messages, _PagedTranscript):
            try:
                cold = chat.messages
                if self._active_cold_history and cold.refs:
                    start = cold.ends[-2] if len(cold.ends) > 1 else 0
                    tail = cold[start:]
                    counts = [end - (cold.ends[i - 1] if i else 0)
                              for i, end in enumerate(cold.ends[:-1])]
                    chat.messages = _PagedTranscript(self, chat.id, counts, cold.refs[:-1], tail)
                else:
                    chat.messages = list(cold)
                cold.discard_cache()
            except (OSError, ValueError, PermissionError, sqlite3.Error):
                LOG.warning("Cold chat could not be restored; selection unchanged")
                return False
        self.active_id = chat_id
        self.save()
        return True

    @staticmethod
    def _sort_key(chat: Chat) -> tuple[int, float]:
        """Ключ сортування: закріплені першими, далі — свіжіші вище."""
        return (0 if chat.pinned else 1, -_as_float(chat.updated_at, 0.0))

    def visible(self, *, archived: bool = False) -> list[Chat]:
        """Розмови для списку: закріплені першими, далі за ``updated_at``."""
        chats = [chat for chat in self.chats if bool(chat.archived) == bool(archived)]
        chats.sort(key=self._sort_key)
        return chats

    def search(self, query: str) -> list[Chat]:
        """Пошук без урахування регістру за назвою й текстами повідомлень.

        Архівні розмови теж потрапляють у результати (інтерфейс може
        позначити їх окремо); порожній запит дає порожній список.
        """
        needle = _as_text(query).strip().casefold()
        if not needle:
            return []
        found: list[Chat] = []
        for chat in self.chats:
            if needle in _as_text(chat.title).casefold():
                found.append(chat)
                continue
            for _, message in iter_transcript_rows(chat.messages):
                if needle in _as_text(message.text).casefold():
                    found.append(chat)
                    break
        found.sort(key=self._sort_key)
        return found

    # ── зміни ──────────────────────────────────────────────────────────────
    def create(self, title: str = "", workspace: str = "", model: str = "") -> Chat:
        """Створити розмову, поставити її першою й зробити активною."""
        now = time.time()
        chat = Chat(
            title=_as_text(title).strip(),
            workspace=_as_text(workspace),
            model=_as_text(model),
            created_at=now,
            updated_at=now,
        )
        self.chats.insert(0, chat)
        self.active_id = chat.id
        self.save()
        return chat

    def bind_workspace(self, chat_id: str, folder: str) -> str:
        """Прив'язати чат до однієї теки.

        Порожня тека чату заповнюється. Якщо тека вже записана, друга
        інша адреса не замінює її: чат не переїжджає в чужий проєкт.
        Повертає ``set``, ``same``, ``refused`` або ``missing``.
        """
        chat = self.get(chat_id)
        clean = str(folder or "").strip()
        if chat is None or not clean:
            return "missing"
        if str(chat.workspace or "").strip():
            return "same" if same_folder(chat.workspace, clean) else "refused"
        try:
            chat.workspace = str(Path(clean).resolve())
        except OSError:
            chat.workspace = clean
        self.save()
        return "set"

    def chat_for_workspace(self, folder: str) -> Chat | None:
        """Найсвіжіший чат, уже прив'язаний до цієї теки."""
        clean = str(folder or "").strip()
        if not clean:
            return None
        found = [chat for chat in self.chats
                 if same_folder(chat.workspace, clean)]
        if not found:
            return None
        found.sort(key=lambda chat: chat.updated_at, reverse=True)
        return found[0]

    # ── git-публікація (прив'язка до чату й проєкту) ────────────────────────
    def git_remote(self, chat_id: str) -> str:
        """Адреса GitHub, запам'ятована для цього чату (``""`` — невідома)."""
        chat = self.get(chat_id)
        return _as_text(getattr(chat, "git_remote", "")) if chat else ""

    def remember_git(self, chat_id: str, *, remote: str = "",
                     pushed_at: float | None = None) -> bool:
        """Запам'ятати адресу й/або час останньої відправки для чату.

        ``pushed_at=None`` — лише адреса (напр. після перевірки стану);
        ``pushed_at`` числом — позначає успішну відправку.
        """
        chat = self.get(chat_id)
        if chat is None:
            return False
        changed = False
        clean = _as_text(remote).strip()
        if clean and chat.git_remote != clean:
            chat.git_remote = clean
            changed = True
        if pushed_at is not None and float(pushed_at) != float(chat.git_last_push):
            chat.git_last_push = float(pushed_at)
            changed = True
        if changed:
            self.save()
        return changed

    def set_git_auto_ask(self, chat_id: str, value: bool) -> bool:
        """Увімкнути/вимкнути питання «оновити файли на GitHub?»."""
        chat = self.get(chat_id)
        if chat is None:
            return False
        wanted = bool(value)
        if chat.git_auto_ask != wanted:
            chat.git_auto_ask = wanted
            self.save()
        return chat.git_auto_ask

    def delete(self, chat_id: str) -> bool:
        """Остаточно видалити розмову.

        Якщо видалено активну, ``active_id`` переходить до першої видимої
        розмови, а якщо чатів не лишилось — стає ``""``.
        """
        for index, chat in enumerate(self.chats):
            if chat.id != chat_id:
                continue
            del self.chats[index]
            if self.active_id == chat_id:
                remaining = self.visible()
                self.active_id = remaining[0].id if remaining else ""
            self.save()
            return True
        return False

    def delete_all(self, *, archived: bool = False) -> int:
        """Видалити ВСІ розмови (або лише архівні) і повернути кількість.

        ``archived=False`` — прибирає все, включно з архівом: це та дія, яку
        робить кнопка «Видалити всі чати». ``archived=True`` — чистить лише
        архів, не чіпаючи активні розмови.
        """
        before = len(self.chats)
        if archived:
            self.chats = [chat for chat in self.chats if not chat.archived]
        else:
            self.chats = []
        removed = before - len(self.chats)
        # Активна розмова могла зникнути — переходимо до першої видимої.
        if self.active_id and self.get(self.active_id) is None:
            remaining = self.visible()
            self.active_id = remaining[0].id if remaining else ""
        if removed:
            self.save()
        return removed

    def archive(self, chat_id: str, archived: bool = True) -> bool:
        """Прибрати розмову в архів (або повернути звідти).

        ── АРХІВОВАНИЙ ЧАТ НЕ МОЖЕ ЛИШАТИСЬ АКТИВНИМ (виправлено 21.11.2026)
        Скарга користувача: «тут чат, а з лівого боку пише «чатів ще немає»!
        це баг!».

        Що сталось. Чат архівувався, але ``active_id`` лишався вказувати на
        нього. Наслідок у живому вікні:

        * розмова відкрита в центрі (бо активна);
        * у списку «Активні» її НЕМАЄ (бо вона в архіві) — і там написано
          «Чатів ще немає».

        Тобто людина бачила чат і повідомлення «чатів немає» одночасно.
        Тепер архівування знімає активність: список і центр завжди
        показують те саме.
        """
        chat = self.get(chat_id)
        if chat is None:
            return False
        value = bool(archived)
        if chat.archived != value:
            chat.archived = value
            self.save()
        if value and self.active_id == chat_id:
            # Переходимо на інший видимий чат, а якщо таких немає — на
            # порожній активний. Порожній ``active_id`` — це чесний стан
            # «розмови не вибрано», його показує екран вибору.
            remaining = self.visible()
            self.active_id = remaining[0].id if remaining else ""
            self.save()
        return True

    def rename(self, chat_id: str, title: str) -> bool:
        """Перейменувати розмову (порожня назва теж дозволена — тоді її
        знову згенерує :meth:`append`)."""
        chat = self.get(chat_id)
        if chat is None:
            return False
        chat.title = _as_text(title).strip()
        self.save()
        return True

    def pin(self, chat_id: str, pinned: bool = True) -> bool:
        """Закріпити розмову — закріплені стоять першими у списку."""
        chat = self.get(chat_id)
        if chat is None:
            return False
        value = bool(pinned)
        if chat.pinned != value:
            chat.pinned = value
            self.save()
        return True

    def set_status(self, chat_id: str, status: str) -> bool:
        """Змінити стан сесії агента (working/done/queued/idle).

        Статус потрібен списку агентів зліва: працює / завершено / у черзі.
        Невідомі значення тихо стають ``idle`` — сховище не падає.
        """
        chat = self.get(chat_id)
        if chat is None:
            return False
        clean = normalise_status(status)
        if chat.status != clean:
            chat.status = clean
            self.save()
        return True

    def duplicate(self, chat_id: str) -> Chat | None:
        """Копія розмови з новим ``id`` і тими самими повідомленнями.

        Копія не закріплена й не архівна, тож одразу видима у списку;
        активною залишається поточна розмова.
        """
        source = self.get(chat_id)
        if source is None:
            return None
        now = time.time()
        title = f"{source.title} (копія)" if source.title.strip() else "Копія розмови"
        copy = Chat(
            title=title,
            workspace=source.workspace,
            model=source.model,
        effort=source.effort,
            created_at=now,
            updated_at=now,
            messages=[ChatMessage.from_dict(message.to_dict()) for message in source.messages],
            archived=False,
            pinned=False,
        )
        self.chats.insert(0, copy)
        self.save()
        return copy

    # ── повідомлення ───────────────────────────────────────────────────────
    def append(
        self,
        role: str,
        text: str,
        *,
        chat_id: str = "",
        meta: dict | None = None,
    ) -> ChatMessage | None:
        """Додати повідомлення у вказану (або активну) розмову.

        Якщо в розмові ще немає назви, а повідомлення — від користувача,
        назва генерується з тексту (:meth:`Chat.auto_title`). Повертає
        повідомлення або ``None``, коли відкритої розмови немає.
        """
        chat = self.get(chat_id) if chat_id else self.active()
        if chat is None:
            return None
        message = chat.add(_as_text(role).strip() or "user", _as_text(text))
        if isinstance(meta, dict) and meta:
            message.meta.update({str(key): value for key, value in meta.items()})
        if message.role == "user" and not chat.title.strip():
            derived = chat.auto_title(message.text)
            if derived:
                chat.title = derived
        self.save()
        return message

    def append_many(self, chat_id: str, items: Iterable[tuple[str, str]]) -> int:
        """Додати кілька пар ``(роль, текст)`` одним записом на диск.

        Записи, що не є парою, тихо пропускаються. Повертає кількість
        доданих повідомлень.
        """
        chat = self.get(chat_id) if chat_id else self.active()
        if chat is None:
            return 0
        added = 0
        for item in items or ():
            if isinstance(item, str) or not isinstance(item, (tuple, list)):
                continue                      # рядок — не пара «роль, текст»
            if len(item) != 2:
                continue
            role, text = item
            message = chat.add(_as_text(role).strip() or "user", _as_text(text))
            if message.role == "user" and not chat.title.strip():
                derived = chat.auto_title(message.text)
                if derived:
                    chat.title = derived
            added += 1
        if added:
            self.save()
        return added

    def clear_messages(self, chat_id: str) -> bool:
        """Очистити історію розмови, лишивши назву й теку."""
        chat = self.get(chat_id)
        if chat is None:
            return False
        if isinstance(chat.messages, _ColdTranscript):
            chat.messages.discard_cache()
            chat.messages = []
        else:
            chat.messages.clear()
        chat.project_result = None
        with self._checkpoint_lock:
            chat.context = []
            # Clearing a chat also clears the model's remembered checkpoint.
            chat.digest = {}
            chat.state = {}
        chat.updated_at = time.time()
        self.save()
        return True

    # ── контекст агента (належить чату) ────────────────────────────────────
    def store_checkpoint(self, chat_id: str, *, messages: list[dict[str, Any]],
                         state: dict[str, Any] | None, digest: dict[str, Any]) -> bool:
        """Stage one coherent context/trust/digest generation; flush confirms durability."""
        chat = self.get(chat_id)
        if (chat is None or self._storage_fault or not isinstance(messages, list)
                or (state is not None and not isinstance(state, dict))
                or not isinstance(digest, dict)):
            return False
        try:
            context = copy.deepcopy(_clean_context(messages))
            new_state = copy.deepcopy(state) if state is not None else None
            new_digest = _clean_digest(digest)
            with self._checkpoint_lock:
                if self.get(chat_id) is not chat:
                    return False
                if new_state is not None:
                    chat.state = new_state
                chat.context = context
                chat.digest = new_digest
            self.save()
        except Exception:
            LOG.warning("Chat checkpoint could not be staged", exc_info=True)
            return False
        return True

    def store_context(self, chat_id: str, messages: Iterable[Any]) -> bool:
        """Зберегти контекст агента для чату.

        Викликається після кожного ходу агента: саме тут контекст
        «прикріплюється» до розмови, а не до програми. Завдяки цьому після
        перезапуску й після перемикання чатів модель бачить СВОЮ історію.

        Приймає будь-що: не-список (число, словник, ``None``) вважається
        «порожнім контекстом», а не помилкою — збереження не має падати на
        дивних даних.
        """
        chat = self.get(chat_id)
        if chat is None:
            return False
        if isinstance(messages, (str, bytes, int, float, bool)) or messages is None:
            raw: Any = []
        elif isinstance(messages, dict):
            raw = [messages]
        else:
            try:
                raw = list(messages)
            except TypeError:
                raw = []
        with self._checkpoint_lock:
            chat.context = _clean_context(raw)
        try:
            self.save()
        except Exception:  # noqa: BLE001 - збереження не має ламати хід агента
            LOG.debug("Не вдалось зберегти контекст чату %s", chat_id, exc_info=True)
            return False
        return True

    def load_context(self, chat_id: str) -> list[dict[str, Any]]:
        """Прочитати контекст агента цього чату (копія, не сам список)."""
        chat = self.get(chat_id)
        if chat is None:
            return []
        return [dict(item) for item in chat.context]

    def store_state(self, chat_id: str, state: dict[str, Any]) -> bool:
        """Зберегти стан розуміння завдання (мета, обмеження, згадки).

        Окремо від :meth:`store_context`: контекст — для моделі, стан — для
        IDE. Після перезапуску агент має продовжити те саме завдання з тими
        самими обмеженнями, а не починати розмову «з чистого аркуша».
        """
        chat = self.get(chat_id)
        if chat is None:
            return False
        with self._checkpoint_lock:
            chat.state = dict(state) if isinstance(state, dict) else {}
        try:
            self.save()
        except Exception:  # noqa: BLE001
            LOG.debug("Не вдалось зберегти стан чату %s", chat_id, exc_info=True)
            return False
        return True

    def load_state(self, chat_id: str) -> dict[str, Any]:
        """Прочитати стан розуміння завдання цього чату."""
        chat = self.get(chat_id)
        if chat is None:
            return {}
        return dict(chat.state) if isinstance(chat.state, dict) else {}

    def store_digest(self, chat_id: str, digest: dict[str, Any]) -> bool:
        """Зберегти хроніку довгого чату (див. :mod:`longchat`).

        Порожня хроніка ЗБЕРІГАЄТЬСЯ як ``{}``: це не «нічого не робити»,
        а чесне очищення, коли людина натиснула «/очистити».
        """
        chat = self.get(chat_id)
        if chat is None:
            return False
        with self._checkpoint_lock:
            chat.digest = _clean_digest(digest)
        try:
            self.save()
        except Exception:  # noqa: BLE001
            LOG.debug("Не вдалось зберегти хроніку чату %s", chat_id,
                      exc_info=True)
            return False
        return True

    def load_digest(self, chat_id: str) -> dict[str, Any]:
        """Прочитати хроніку цього чату (порожній словник, якщо немає)."""
        chat = self.get(chat_id)
        if chat is None:
            return {}
        return _clean_digest(chat.digest)

    # ── запуск ─────────────────────────────────────────────────────────────
    def ensure_active(self, *, workspace: str = "", model: str = "") -> Chat:
        """Гарантувати відкриту розмову (виклик на старті IDE).

        Порядок: активна розмова → найновіша видима → нова.
        """
        current = self.active()
        if current is not None:
            return current
        visible = self.visible()
        if visible:
            if not self.set_active(visible[0].id):
                raise OSError("Saved chat could not be restored")
            return visible[0]
        return self.create(workspace=workspace, model=model)

    # ── експорт і статистика ───────────────────────────────────────────────
    def iter_markdown(self, chat_id: str) -> Iterable[str]:
        """Stream a fixed transcript prefix without assembling a second history."""
        chat = self.get(chat_id)
        if chat is None:
            return
        messages = chat.messages
        count = len(messages)
        cold = isinstance(messages, _ColdTranscript)
        first = messages[0] if count and not cold else None
        last = messages[count - 1] if count and not cold else None

        def verify() -> None:
            if (self.get(chat_id) is not chat or chat.messages is not messages
                    or len(messages) < count or (count and not cold and
                    (messages[0] is not first or messages[count - 1] is not last))):
                raise OSError("Chat history changed during export")

        yield f"# {chat.title.strip() or 'Без назви'}\n\n"
        if chat.workspace:
            yield f"- **Тека:** `{chat.workspace}`\n"
        if chat.model:
            yield f"- **Модель:** {chat.model}\n"
        yield f"- **Створено:** {_format_time(chat.created_at)}\n"
        yield f"- **Повідомлень:** {count}\n\n"
        for pos in range(count):
            verify()
            message = messages[pos]
            label = ROLE_TITLES.get(message.role, (message.role or "повідомлення").upper())
            yield f"**{label}** · {_format_time(message.timestamp)}\n\n"
            yield _as_text(message.text).strip() or "_(порожнє повідомлення)_"
            yield "\n\n---\n" if pos == count - 1 else "\n\n---\n\n"
        if not count:
            yield "_Розмова порожня._\n"
        verify()

    def export_markdown(self, chat_id: str) -> str:
        """Compatibility API; large file exports should use write_markdown."""
        return "".join(self.iter_markdown(chat_id))

    def write_markdown(self, chat_id: str, target: Path) -> None:
        """Publish an explicitly requested plaintext export atomically."""
        target = Path(target)
        if self._storage_fault or self.get(chat_id) is None:
            raise OSError("Chat history unavailable")
        reserved = (self.path, self._history_lock_path(self.path),
                    *(self.path.with_name(self.path.name + suffix)
                      for suffix in ("-journal", "-wal", "-shm")))
        if target.is_symlink() or any(
                target.resolve() == item.resolve()
                or target.exists() and item.exists() and target.samefile(item)
                for item in reserved):
            raise OSError("Refusing to overwrite chat storage or a linked destination")
        tmp = None
        try:
            with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", newline="",
                    dir=target.parent, prefix=".chpok-export-", delete=False) as stream:
                tmp = Path(stream.name)
                for fragment in self.iter_markdown(chat_id):
                    stream.write(fragment)
                stream.flush()
                os.fsync(stream.fileno())
            durable_io.publish_staged(tmp, target, replace=True)
            durable_io.sync_directory(target.parent)
        finally:
            if tmp is not None:
                tmp.unlink(missing_ok=True)

    def counts(self) -> dict[str, int]:
        """Лічильники для підпису панелі: усього, архів, закріплено."""
        return {
            "усього": len(self.chats),
            "архів": sum(1 for chat in self.chats if chat.archived),
            "закріплено": sum(1 for chat in self.chats if chat.pinned),
        }

    def prune(self, keep: int = DEFAULT_KEEP) -> int:
        """Прибрати найстаріші незакріплені розмови понад ``keep``.

        Активна й закріплені розмови не видаляються ніколи. Повертає
        кількість видалених.
        """
        try:
            keep = max(0, int(keep))
        except (TypeError, ValueError):
            keep = DEFAULT_KEEP
        candidates = [
            chat for chat in self.chats
            if not chat.pinned and chat.id != self.active_id
        ]
        candidates.sort(key=lambda chat: _as_float(chat.updated_at, 0.0), reverse=True)
        doomed = {chat.id for chat in candidates[keep:]}
        if not doomed:
            return 0
        self.chats = [chat for chat in self.chats if chat.id not in doomed]
        self.save()
        return len(doomed)


__all__ = [
    "Chat",
    "ChatMessage",
    "ChatStore",
    "DEFAULT_KEEP",
    "ROLE_TITLES",
    "ROLES",
    "STATUS_DONE",
    "STATUS_IDLE",
    "STATUS_QUEUED",
    "STATUS_VALUES",
    "STATUS_WORKING",
    "normalise_status",
]
