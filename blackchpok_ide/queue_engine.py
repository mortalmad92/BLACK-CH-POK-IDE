# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-02 graph admission, recovery and actual dispatch/stage persistence result.
# Pass 42: exact append-only external queue reconciliation and durable pause results.
# Pass 52: reject malformed UTF-8 JSON values and overflowing numbers before queue recovery.
# Pass 87: strict durable dispatch, guarded transitions and truthful mutation results.
# Remaining: cross-process atomicity and complete mutation/caller audit.
"""Черга завдань агента: послідовне виконання запитів без ручного запуску.

Ідея: користувач складає список задач («прогнати тести», «оновити README»),
а IDE виконує їх одну за одною тим самим агентом. Черга переживає перезапуск
(зберігається у ``app_data_dir()/queue.json``), уміє паузу, скасування,
перезапуск задачі й автоматичне продовження після завершення попередньої.
"""

from __future__ import annotations

import hashlib
import json
import math
import logging
import os
import re
import threading
import time
import uuid
from dataclasses import dataclass, field, asdict
from pathlib import Path
from typing import Any, Callable, Iterable, Optional

from .config import app_data_dir
from . import project_results

LOG = logging.getLogger("blackchpok.queue")
MAX_QUEUE_BYTES=64*1024*1024
MAX_QUEUE_TASKS=16384


def sanitize_operation_summary(value: Any) -> dict[str, Any]:
    """Copy bounded worker evidence only; never persist raw operation details."""
    status = "not_started" if not value else "unavailable"
    if isinstance(value, dict):
        candidate = value.get("status", status)
        counts = [value.get(key, 0) for key in ("pending", "confirmed", "uncertain")]
        if (isinstance(candidate, str)
                and candidate in {"available", "unavailable", "not_started"}
                and all(type(count) is int and 0 <= count <= 4096 for count in counts)
                and sum(counts) <= 4096):
            status = candidate
            if status == "available":
                return dict(status=status, pending=counts[0], confirmed=counts[1],
                            uncertain=counts[2])
    return dict(status=status, pending=0, confirmed=0, uncertain=0)

PENDING = "очікує"
ANALYZING = "аналіз"
RUNNING = "виконується"
VERIFYING = "перевірка"
DONE = "готово"
FAILED = "помилка"
PAUSED = "призупинено"
CANCELLED = "скасовано"

STATUS_MARKS = {
    PENDING: "○",
    ANALYZING: "◔",
    RUNNING: "◐",
    VERIFYING: "◑",
    DONE: "✓",
    FAILED: "✗",
    PAUSED: "❚❚",
    CANCELLED: "—",
}

#: Статуси, у яких задача тримає агента (виконання вже почалося).
ACTIVE_STATUSES = (ANALYZING, RUNNING, VERIFYING)

#: Статуси, які означають, що задачу вже не треба виконувати.
SETTLED_STATUSES = (DONE, FAILED, PAUSED, CANCELLED)

#: Порядок статусів у зведенні (для стабільного виводу лічильників).
STATUS_ORDER = (PENDING, ANALYZING, RUNNING, VERIFYING, DONE, FAILED,
                PAUSED, CANCELLED)

#: Людські підписи статусів (для панелі керування чергою).
STATUS_LABELS = {
    PENDING: "Очікує",
    ANALYZING: "Аналіз",
    RUNNING: "Виконується",
    VERIFYING: "Перевірка",
    DONE: "Завершено",
    FAILED: "Помилка",
    PAUSED: "Призупинено",
    CANCELLED: "Скасовано",
}

#: Скільки спроб виконання дозволено задачі, поки її не позначено як невдалу.
#:
#: Тут стояло 3. На реальній роботі цього не вистачало: локальна модель
#: перші 1–2 спроби витрачає на неправильні аргументи (``exec`` замість
#: ``command``, ``path`` без теки), і задача падала «ліміт спроб», хоч
#: наступний крок був би успішним. Вісім спроб лишають запас на такі
#: помилки й водночас не дають крутитись вічно: кожна спроба дає моделі
#: підказку, а однакові повтори ловить ``_RepeatGuard``.
MAX_ATTEMPTS = 8

# ── Походження задачі ──────────────────────────────────────────────────────
#: Задачу придумав сам агент (автономний режим).
ORIGIN_AGENT = "агент"
#: Задачу додав користувач — вона має вищий пріоритет.
ORIGIN_USER = "користувач"

ORIGINS = (ORIGIN_AGENT, ORIGIN_USER)

#: Підписи для панелей («від агента» / «від користувача»).
ORIGIN_LABELS = {
    ORIGIN_AGENT: "від агента",
    ORIGIN_USER: "від користувача",
}


def normalise_origin(value: Any) -> str:
    """Привести походження задачі до відомого значення.

    Невідоме (або порожнє) вважаємо авторством агента: так задачі, збережені
    до появи поля, не отримують хибного «від користувача» й не лізуть наперед.
    """
    clean = str(value or "").strip().lower()
    if clean in ("user", "користувач", "людина"):
        return ORIGIN_USER
    return ORIGIN_AGENT


def queue_path() -> Path:
    return app_data_dir() / "queue.json"


@dataclass
class QueueTask:
    """Одне завдання черги."""

    text: str
    id: str = field(default_factory=lambda: uuid.uuid4().hex[:12])
    status: str = PENDING
    created_at: float = field(default_factory=time.time)
    started_at: float = 0.0
    finished_at: float = 0.0
    result: str = ""
    error: str = ""
    skill: str = ""            # назва скіла, якщо задачу додано зі скіла
    use_skills: bool = True    # додавати зміст активних скілів у запит
    #: Хто придумав задачу: :data:`ORIGIN_AGENT` або :data:`ORIGIN_USER`.
    origin: str = ORIGIN_AGENT
    #: Файл, який задача має змінити (для «дописати до кінця» при зупинці).
    file_hint: str = ""
    #: Чат, до якого належить задача. Порожній — «спільна» задача без чату
    #: (напр. поставлена зі скіла до створення розмови). За цим полем
    #: задачі прибираються разом із чатом.
    chat_id: str = ""
    # ── дані плану, який склала локальна модель ────────────────────────────
    #: Порядковий номер у плані (1..N). 0 — задача поза планом.
    #:
    #: Номер зберігаємо окремо від позиції в списку: користувач може
    #: переставляти задачі, а «01», «02» у панелі мають лишатися тими
    #: номерами, які дав сам план.
    number: int = 0
    #: Стислий опис того, що саме робитиметься (1–2 речення від моделі).
    detail: str = ""
    #: Загальна мета, з якої народився цей крок (для контексту агенту).
    goal: str = ""
    #: Ідентифікатори задач, які мають завершитись раніше (залежності).
    depends_on: list[str] = field(default_factory=list)
    #: Інструменти, які модель назвала доречними для цього кроку.
    tools: list[str] = field(default_factory=list)
    #: Файли, які задача створила або змінила (заповнює виконавець).
    files_changed: list[str] = field(default_factory=list)
    #: Ключ ідеї, з якої народилась задача (заповнює автономний режим).
    #:
    #: Потрібен, щоб не ставити в чергу ту саму роботу двічі й щоб після
    #: виконання перевірити, чи мета справді досягнута. Окреме поле, а не
    #: ``detail``: ``detail`` показується людині в картці задачі, і
    #: технічний рядок там був би сміттям.
    idea_key: str = ""
    #: Скільки разів задача вже запускалась (захист від вічних повторів).
    attempts: int = 0
    #: Журнал фактичних кроків виконання: (час, вид, текст).
    #:
    #: Заповнюється з реальних подій агента (виклик інструмента, його
    #: результат, помилка), а не з припущень — саме це показує картка
    #: «Що зробила модель».
    history: list[dict[str, Any]] = field(default_factory=list)
    #: Поточна операція (короткий підпис для активної задачі).
    current_step: str = ""
    # A previous execution stopped before confirming the outcome. Never auto-replay.
    recovery_required: bool = False
    # Stable recovery identity; retries must not create a fresh receipt history.
    operation_scope: str = ""
    operation_workspace: str = ""
    operation_chat_id: str = ""
    operation_dispatch_id: str = ""
    operation_summary: dict[str, Any] = field(default_factory=dict)
    # Exact local file observations, separate from prose history and receipts.
    # These never establish task acceptance and require fresh checks after load.
    result_files: list[dict[str, Any]] = field(default_factory=list)
    result_files_truncated: bool = False

    @property
    def elapsed(self) -> float:
        if not self.started_at:
            return 0.0
        end = self.finished_at or time.time()
        return max(0.0, end - self.started_at)

    @property
    def from_user(self) -> bool:
        """True, якщо задачу поставив користувач (вищий пріоритет)."""
        return self.origin == ORIGIN_USER

    @property
    def origin_label(self) -> str:
        return ORIGIN_LABELS.get(self.origin, ORIGIN_LABELS[ORIGIN_AGENT])

    @property
    def elapsed_text(self) -> str:
        seconds = int(self.elapsed)
        if seconds <= 0:
            return ""
        if seconds < 60:
            return f"{seconds} с"
        return f"{seconds // 60} хв {seconds % 60} с"

    @property
    def title(self) -> str:
        """Коротка назва кроку для списку (перший рядок тексту)."""
        first = (self.text or "").strip().splitlines()
        head = first[0].strip() if first else ""
        return head

    @property
    def mark(self) -> str:
        return STATUS_MARKS.get(self.status, "•")

    @property
    def status_label(self) -> str:
        return STATUS_LABELS.get(self.status, self.status)

    @property
    def active(self) -> bool:
        """Задача зараз у роботі (модель щось з нею робить)."""
        return self.status in ACTIVE_STATUSES

    @property
    def settled(self) -> bool:
        """Задачу вже закрито (успішно, з помилкою, паузою чи скасуванням)."""
        return self.status in SETTLED_STATUSES

    def add_history(self, kind: str, text: str) -> None:
        """Дописати рядок у журнал виконання (з реальної події)."""
        clean = " ".join(str(text or "").split())
        if not clean:
            return
        self.history.append({"at": time.time(), "kind": kind, "text": clean[:600]})
        # Журнал не має рости безмежно: довгі задачі з десятками викликів
        # інструментів зберігали тисячі рядків у queue.json.
        del self.history[: max(0, len(self.history) - 120)]

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> "QueueTask":
        known = {f for f in cls.__dataclass_fields__}  # type: ignore[attr-defined]
        clean = {key: value for key, value in (data or {}).items() if key in known}
        if not isinstance(clean.get("text"),str) or not clean["text"].strip():
            raise ValueError("порожнє завдання")
        if "id" in clean and (type(clean["id"]) is not str or not 1<=len(clean["id"])<=256):
            raise ValueError("Invalid task identity")
        if "chat_id" in clean and (type(clean["chat_id"]) is not str or len(clean["chat_id"])>256):
            raise ValueError("Invalid chat identity")
        if "status" in clean and clean["status"] not in STATUS_ORDER:
            raise ValueError("Invalid task status")
        for name in ("result", "error", "skill", "file_hint", "detail", "goal", "current_step"):
            if name in clean and not isinstance(clean[name], str):
                raise ValueError("Invalid task text field: " + name)
        for name in ("tools", "files_changed"):
            if name in clean and (not isinstance(clean[name], list)
                    or any(not isinstance(value, str) for value in clean[name])):
                raise ValueError("Invalid task list field: " + name)
        if "history" in clean and (not isinstance(clean["history"], list)
                or any(not isinstance(item, dict) for item in clean["history"])):
            raise ValueError("Invalid task history")
        if "use_skills" in clean and type(clean["use_skills"]) is not bool:
            raise ValueError("Invalid task skill flag")
        if "depends_on" in clean and (type(clean["depends_on"]) is not list or any(type(d) is not str or not d for d in clean["depends_on"])):
            raise ValueError("Invalid task dependencies")
        if type(clean.get("attempts",0)) is not int or not 0<=clean.get("attempts",0)<=100000:
            raise ValueError("Invalid attempt count")
        for name in ("created_at","started_at","finished_at"):
            value=clean.get(name,0)
            if type(value) not in (int,float) or not math.isfinite(value) or value<0:
                raise ValueError("Invalid task timestamp")
        # Дані зі старого queue.json можуть мати інші типи для нових полів.
        for name in ("depends_on", "tools", "files_changed"):
            value = clean.get(name)
            if not isinstance(value, list):
                clean[name] = []
        if not isinstance(clean.get("history"), list):
            clean["history"] = []
        if not isinstance(clean.get("idea_key"), str):
            clean["idea_key"] = ""
        try:
            clean["number"] = int(clean.get("number") or 0)
        except (TypeError, ValueError):
            clean["number"] = 0
        task = cls(**clean)
        task.recovery_required = task.recovery_required is True
        for name in ("operation_scope", "operation_workspace", "operation_chat_id",
                     "operation_dispatch_id"):
            if not isinstance(getattr(task, name), str):
                # Keep a malformed identity blocked instead of silently rekeying.
                setattr(task, name, "invalid")
                task.recovery_required = True
        task.operation_summary = sanitize_operation_summary(task.operation_summary)
        task.result_files_truncated = task.result_files_truncated is True
        try:
            artifacts = project_results.parse_artifacts(task.result_files)
            task.result_files = project_results.serialize_artifacts(
                project_results.historical_snapshot(artifacts))
        except (TypeError, ValueError):
            task.result_files = []
        if task.status in ACTIVE_STATUSES:
            # A crash may have occurred after a side effect and before its receipt.
            # Preserve prior attempts and evidence; require explicit resume.
            task.status = PAUSED
            task.recovery_required = True
            task.current_step = ""
            task.finished_at = time.time()
            task.add_history("interrupted", "Worker interrupted before completion")
        task.origin = normalise_origin(getattr(task, "origin", ""))
        return task


class TaskQueue:
    """Черга задач із ручним керуванням і хуком автозапуску."""

    def __init__(self, path: Path | None = None) -> None:
        self.path = Path(path) if path else queue_path()
        self.tasks: list[QueueTask] = []
        self.running_id: str = ""
        self.paused: bool = False
        self.on_change: Optional[Callable[[], None]] = None
        self._save_lock = threading.RLock()
        self._disk_revision=None
        self._disk_rows=()
        self._disk_paused=False
        self._storage_fault=False
        self._load()

    # ── збереження ─────────────────────────────────────────────────────────
    def _load(self) -> None:
        """Завантажити чергу. Будь-яке пошкодження файлу — не привід падати.

        Навіщо така суворість. ``TaskQueue()`` створюється в конструкторі
        головного вікна (``main_window.py:290``) БЕЗ захисту. Якщо файл
        містить не те, що очікується (список чисел, рядок, ``{"tasks": [1]}``),
        ``QueueTask.from_dict`` кидав ``AttributeError: 'int' object has no
        attribute 'items'`` — виняток летів нагору й **IDE не відкривалась
        узагалі**. Користувач бачив лише зникнення вікна, без підказки, і міг
        полагодити хіба що видаленням файлу навмання.

        Перевірено: 7 з 10 пошкоджених варіантів ламали створення черги.
        Тепер кожен елемент перевіряється на тип, а будь-який виняток під час
        відновлення одного завдання відкидає ЛИШЕ його.
        """
        try:
            data,revision=self._read_disk()
        except FileNotFoundError:
            return
        except (OSError,ValueError,TypeError,RecursionError):
            self._storage_fault=True
            self.paused=True
            LOG.warning("Queue storage unavailable; original file retained")
            return
        self._disk_revision=revision
        # ``{"tasks": [...]}`` — типовий формат; інакше файл міг бути записаний
        # просто списком. Усе, що не словник і не список, ігноруємо.
        if isinstance(data, dict):
            raw = data.get("tasks")
            if not isinstance(raw,list):
                self._storage_fault=True
                self.paused=True
                return
        elif isinstance(data, list):
            raw = data
        else:
            self._storage_fault=True
            self.paused=True
            return
        restored: list[QueueTask] = []
        seen=set()
        if len(raw)>MAX_QUEUE_TASKS:
            self._storage_fault=True
            self.paused=True
            return
        for item in raw:
            if not isinstance(item, dict):
                # Не словник — не завдання. Раніше тут летів AttributeError.
                LOG.warning("Пропущено запис черги неочікуваного типу: %s",
                            type(item).__name__)
                self._storage_fault=True
                continue
            try:
                task=QueueTask.from_dict(item)
                if task.id in seen:
                    raise ValueError("Duplicate task ID")
                seen.add(task.id)
                restored.append(task)
            except (TypeError,ValueError,AttributeError,KeyError,OverflowError,RecursionError):
                self._storage_fault=True
        self.tasks=restored
        paused=data.get("paused",False) if isinstance(data,dict) else False
        if type(paused) is not bool:
            self._storage_fault=True
        if not self._storage_fault:
            try:
                self._disk_rows=self._row_digests(raw)
                self._disk_paused=paused
            except (ValueError,TypeError,OverflowError,RecursionError):
                self._storage_fault=True
                LOG.warning("Queue fingerprint unavailable; original file retained")
        self.paused=self._storage_fault or paused is True

    @staticmethod
    def _row_digests(rows):
        return tuple(hashlib.sha256(json.dumps(row,sort_keys=True,ensure_ascii=False,
                     separators=(",",":"),allow_nan=False,default=str).encode("utf-8")).digest()
                     for row in rows)

    def _revision(self):
        try:
            info=self.path.lstat()
        except FileNotFoundError:
            return None
        return (info.st_dev,info.st_ino,info.st_size,info.st_mtime_ns,info.st_ctime_ns)

    def _read_disk(self):
        from .skill_security import read_bounded_bytes
        before=self._revision()
        if before is None:
            raise FileNotFoundError(self.path)
        raw=read_bounded_bytes(self.path,self.path.parent,limit=MAX_QUEUE_BYTES)
        after=self._revision()
        if before!=after:
            raise OSError("Queue changed during read")
        def unique(pairs):
            result={}
            for key,value in pairs:
                if key in result:
                    raise ValueError("Duplicate queue field")
                result[key]=value
            return result
        def reject(value):
            raise ValueError("Invalid queue constant")
        def finite_float(value):
            result=float(value)
            if not math.isfinite(result):
                raise ValueError("Invalid queue number")
            return result
        data=json.loads(raw.decode("utf-8"),object_pairs_hook=unique,
                        parse_constant=reject,parse_float=finite_float)
        # JSON permits escaped unpaired UTF-16 surrogates in Python, but they
        # cannot be written as UTF-8 or fingerprinted by the canonical writer.
        # Validate every string including unknown fields before admitting rows.
        def validate(value):
            if isinstance(value,str):
                value.encode("utf-8",errors="strict")
            elif isinstance(value,list):
                for item in value:
                    validate(item)
            elif isinstance(value,dict):
                for key,item in value.items():
                    validate(key)
                    validate(item)
        validate(data)
        return data,after

    def save(self, *, strict: bool = False) -> bool:
        with self._save_lock:
            payload = {
                "tasks": [task.to_dict() for task in self.tasks],
                "paused": self.paused,
            }
            try:
                from .config import write_json_atomic

                if self._storage_fault or self._revision()!=self._disk_revision:
                    self._storage_fault=True
                    raise OSError("Queue storage requires reconciliation")
                if len(self.tasks)>MAX_QUEUE_TASKS or len(json.dumps(payload,ensure_ascii=False,indent=2,default=str,allow_nan=False).encode("utf-8"))>MAX_QUEUE_BYTES:
                    raise OSError("Queue storage limit")
                write_json_atomic(self.path, payload)
                self._disk_revision=self._revision()
                # write_json_atomic already flushes the staged file before
                # publication and synchronizes the directory / write-through.
                # Do not repeat the same durability barrier for strict saves.
                self._disk_rows=self._row_digests(payload["tasks"])
                self._disk_paused=payload["paused"]
                self._mark_own_disk_write()
                return True
            except (OSError,ValueError,TypeError,RecursionError) as exc:
                self.paused=True
                self._storage_fault=True
                LOG.warning("Не вдалось зберегти чергу: %s", type(exc).__name__)
                if strict:
                    raise OSError("Queue persistence unavailable") from exc
                return False

    def prepare_operation_context(self, task_id: str, workspace: Path, *, chat_id: str,
                                  unattended: bool = False):
        """Persist an exact task binding before any worker can claim an effect."""
        with self._save_lock:
            from .task_operations import OperationContext

            task = self.get(task_id)
            root = Path(workspace).resolve(strict=True)
            if task is None or not root.is_dir() or not isinstance(chat_id, str):
                raise ValueError("Invalid operation task binding")
            if task.chat_id and task.chat_id != chat_id:
                raise ValueError("Operation task belongs to another chat")
            create = not task.operation_scope
            if create and task.recovery_required:
                raise RuntimeError("Interrupted task has no prior operation journal")
            if not create:
                if (re.fullmatch(r"[0-9a-f]{32}", task.operation_scope) is None
                        or task.operation_workspace != str(root)
                        or task.operation_chat_id != chat_id):
                    raise ValueError("Operation task binding changed")
            elif task.operation_workspace or task.operation_chat_id:
                raise ValueError("Operation task scope is missing")
            previous = (task.operation_scope, task.operation_workspace, task.operation_chat_id,
                        task.operation_dispatch_id, task.operation_summary)
            previous_chat=task.chat_id
            if create:
                task.operation_scope = uuid.uuid4().hex
                task.operation_workspace = str(root)
                task.operation_chat_id = chat_id
                task.operation_summary = sanitize_operation_summary(None)
            task.chat_id = chat_id
            task.operation_dispatch_id = uuid.uuid4().hex
            try:
                self.save(strict=True)
            except Exception:
                # No worker exists yet: restore the last known identity, never
                # abandon an existing task's receipts after a persistence failure.
                (task.operation_scope, task.operation_workspace, task.operation_chat_id,
                 task.operation_dispatch_id, task.operation_summary) = previous
                task.chat_id=previous_chat
                raise
            return OperationContext(task.operation_scope, task.id, chat_id, root,
                                    task.operation_dispatch_id, create=create,
                                    recovering=task.recovery_required,
                                    profile=self.path.parent.resolve(), unattended=unattended)

    def operation_task(self, context) -> Optional[QueueTask]:
        """Reject callbacks from a different task, workspace or older attempt."""
        with self._save_lock:
            task = self.get(getattr(context, "task_id", ""))
            if task is None:
                return None
            try:
                matches = (task.operation_scope == context.scope
                           and task.operation_dispatch_id == context.dispatch_id
                           and task.operation_chat_id == context.chat_id == task.chat_id
                           and task.operation_workspace == str(Path(context.workspace).resolve()))
            except (AttributeError, OSError, ValueError, RuntimeError):
                return None
            return task if matches else None

    def release_unstarted_operation(self, context) -> None:
        """Undo a new scope only after the runner explicitly refused to start."""
        with self._save_lock:
            task = self.operation_task(context)
            if task is None or not context.create:
                return
            if sanitize_operation_summary(task.operation_summary)["status"] != "not_started":
                raise ValueError("Operation worker may already have started")
            previous = (task.operation_scope, task.operation_workspace, task.operation_chat_id,
                        task.operation_dispatch_id, task.operation_summary)
            task.operation_scope = task.operation_workspace = task.operation_chat_id = ""
            task.operation_dispatch_id = ""
            task.operation_summary = sanitize_operation_summary(None)
            try:
                self.save(strict=True)
            except Exception:
                (task.operation_scope, task.operation_workspace, task.operation_chat_id,
                 task.operation_dispatch_id, task.operation_summary) = previous
                raise

    def record_operation_summary(self, context, summary) -> bool:
        with self._save_lock:
            task = self.operation_task(context)
            if task is None:
                return False
            clean = sanitize_operation_summary(summary)
            if clean == task.operation_summary:
                return True
            task.operation_summary = clean
            if clean["status"] == "unavailable" or clean["uncertain"]:
                task.recovery_required = True
            try:
                self.save(strict=True)
            except OSError:
                task.operation_summary = sanitize_operation_summary({"status": "unavailable"})
                task.recovery_required = True
                return False
            return True

    def record_project_result(self, context, artifact: project_results.FileArtifact) -> bool:
        """Durably attach a local file observation to its exact task attempt.

        A path in this local UI record is not an opaque operation receipt and
        does not authorize execution. Reject stale callbacks before mutation;
        a failed save stops further worker effects through its acknowledgement.
        """
        with self._save_lock:
            task = self.operation_task(context)
            if task is None:
                return False
            try:
                project_results.parse_artifacts((artifact,))
                current = project_results.parse_artifacts(task.result_files)
                merged = project_results.merge_artifacts(current, (artifact,))
                records = project_results.serialize_artifacts(merged)
            except (TypeError, ValueError):
                return False
            if records == task.result_files:
                return True
            if len(current) == project_results.MAX_FILES and all(
                    item.path != artifact.path for item in current):
                task.result_files_truncated = True
            task.result_files = records
            try:
                self.save(strict=True)
            except OSError:
                # Retain known partial file evidence in memory. Never promote
                # a failed publication to a successful operation or task.
                task.operation_summary = sanitize_operation_summary({"status": "unavailable"})
                task.recovery_required = True
                return False
            return True

    def _mark_own_disk_write(self) -> None:
        try:
            if self.path and self.path.exists():
                self._last_disk_mtime = self.path.stat().st_mtime
        except Exception:
            pass

    def _changed(self, *, strict: bool = False) -> bool:
        try:
            saved = self.save(strict=True) if strict else self.save()
        except OSError:
            saved = False
        self._notify_changed()
        return saved

    def _notify_changed(self) -> None:
        if self.on_change:
            try:
                self.on_change()
            except Exception:  # noqa: BLE001 - інтерфейс не має ламати чергу
                LOG.debug("on_change впав", exc_info=True)

    # ── додавання ──────────────────────────────────────────────────────────
    def add(self, text: str, *, skill: str = "", use_skills: bool = True,
            origin: str = ORIGIN_AGENT, file_hint: str = "",
            front: bool = False, chat_id: str = "",
            number: int = 0, detail: str = "", goal: str = "",
            depends_on: Iterable[str] = (), tools: Iterable[str] = (),
            idea_key: str = "") -> Optional[QueueTask]:
        """Додати задачу в чергу.

        ``origin`` визначає автора: задачі користувача мають вищий
        пріоритет, тому за замовчуванням ``front=True`` для них не
        потрібен — їх обирає :meth:`next_pending`, навіть якщо попереду
        стоять задачі агента.

        ``front=True`` ставить задачу на самий початок (ручне підняття).
        ``chat_id`` прив'язує задачу до чату — тоді вона зникає разом із ним.

        ``number``, ``detail``, ``goal``, ``depends_on`` і ``tools``
        заповнює планувальник: це дані плану, який склала локальна модель.
        """
        if self._storage_fault or not isinstance(text,str):
            return None
        text=text.strip()
        if not text:
            return None
        task = QueueTask(
            text=text, skill=skill, use_skills=use_skills,
            origin=normalise_origin(origin), file_hint=file_hint,
            chat_id=str(chat_id or ""),
            number=int(number or 0),
            detail=(detail or "").strip(),
            goal=(goal or "").strip(),
            depends_on=[str(dep) for dep in depends_on or () if str(dep).strip()],
            tools=[str(tool) for tool in tools or () if str(tool).strip()],
            idea_key=(idea_key or "").strip(),
        )
        with self._save_lock:
            if self._storage_fault or len(self.tasks) >= MAX_QUEUE_TASKS:
                return None
            if front:
                self.tasks.insert(0, task)
            else:
                self.tasks.append(task)
            if not self._changed():
                # Keep the local row for inspection, but do not advertise
                # successful admission into a durable queue.
                return None
        return task

    def replace_plan(self, steps: Iterable[Any], *, chat_id: str = "",
                     goal: str = "") -> list[QueueTask]:
        """Замінити план цього чату новим (перепланування).

        Кожен крок — словник із ключами ``text``, ``detail``, ``tools``,
        ``depends_on`` (індекси 1..N у межах нового плану) і, за бажанням,
        ``depends_on_previous``. Задачі, які вже почали виконуватись,
        лишаються: їх не можна «переписати» під руками агента.

        Повертає додані задачі.
        """
        clean_chat = str(chat_id or "").strip()
        # Прибираємо лише ті задачі плану, що ще не починалися.
        keep: list[QueueTask] = []
        for task in self.tasks:
            same = (task.chat_id == clean_chat) if clean_chat else not task.chat_id
            if same and task.number and task.status==PENDING and not task.recovery_required and not task.operation_scope:
                continue
            keep.append(task)
        previous=self.tasks
        self.tasks=keep
        try:
            added=self.add_steps(steps,chat_id=clean_chat,goal=goal)
        except BaseException:
            self.tasks=previous
            raise
        if not added:
            self.tasks=previous
            return []
        if added:
            # Новий план починається з 01. Без цього номери продовжувались
            # із попереднього плану (перевірено: замість 1,2 — 2,3), і
            # панель показувала «04, 05» як перші кроки нової роботи.
            for index, task in enumerate(added, start=1):
                task.number = index
            self.renumber(chat_id=clean_chat)
        return added

    def add_steps(self, steps: Iterable[Any], *, chat_id: str = "",
                  goal: str = "", origin: str = ORIGIN_AGENT) -> list[QueueTask]:
        """Додати послідовність кроків плану з коректними залежностями.

        Кроки подаються або рядками, або словниками. Початкові індекси в
        ``depends_on`` — це НОМЕРИ ВСЕРЕДИНІ цього набору (1-based), їх
        перекладаємо в реальні ``id`` задач: модель не знає наших id, вона
        природно мислить номерами кроків.

        Послідовна залежність ставиться за замовчуванням: крок N чекає на
        крок N-1. Модель може скасувати це полем ``depends_on_previous:
        false``, якщо крок справді незалежний.
        """
        if self._storage_fault:
            return []
        from itertools import islice
        rows=list(islice(steps or (),257))
        if not rows or len(rows)>256:
            return []
        # Validate every original row before mutating the live queue. Skipping
        # malformed rows would silently renumber their dependents.
        if any(not isinstance(row,(str,dict)) for row in rows):
            return []
        if any(not isinstance(row if isinstance(row,str) else row.get("text"),str)
               or not (row if isinstance(row,str) else row["text"]).strip()
               for row in rows):
            return []
        created: list[QueueTask] = []
        # Нумерація продовжує НАЯВНИЙ план цього чату (дозапис кроків після
        # перепланування), а новий план починається з 01. Раніше номер
        # рахували від довжини всієї черги, і перший крок плану отримував
        # «04», якщо в черзі вже були сторонні задачі.
        existing = [int(getattr(t, "number", 0) or 0)
                    for t in self.tasks if str(t.chat_id or "") == str(chat_id or "")]
        start_number = max(existing, default=0) + 1
        for position, row in enumerate(rows, start=1):
            if isinstance(row, str):
                data: dict[str, Any] = {"text": row}
            elif isinstance(row, dict):
                data = dict(row)
            else:
                continue
            text = str(data.get("text") or "").strip()
            if not text:
                continue
            task = QueueTask(
                text=text,
                origin=normalise_origin(origin),
                chat_id=str(chat_id or ""),
                number=int(data.get("number") or (start_number + position - 1)),
                detail=str(data.get("detail") or "").strip(),
                goal=str(goal or data.get("goal") or "").strip(),
                tools=[str(t) for t in (data.get("tools") or []) if str(t).strip()],
            )
            created.append(task)
        # Тепер, коли всі id відомі, прив'язуємо залежності за номерами.
        for offset, task in enumerate(created):
            source = rows[offset] if offset < len(rows) else None
            data = source if isinstance(source, dict) else {}
            explicit = data.get("depends_on")
            deps: list[str] = []
            if isinstance(explicit, (list, tuple)):
                for item in explicit:
                    if type(item) is int:
                        index=item
                    elif type(item) is str and re.fullmatch(r"[0-9]{1,3}",item.strip()):
                        index=int(item)
                    else:
                        return []
                    if not 1<=index<=len(created) or index==offset+1:
                        return []
                    deps.append(created[index-1].id)
            else:
                if explicit is not None:
                    return []
                keep_chain=data.get("depends_on_previous",True)
                if type(keep_chain) is not bool:
                    return []
                if keep_chain and offset>0:
                    deps.append(created[offset-1].id)
            task.depends_on=list(dict.fromkeys(deps))
        # Reject cycles rather than dropping prerequisites to make work runnable.
        pending={t.id:set(t.depends_on) for t in created}
        while pending:
            ready={key for key,deps in pending.items() if not deps}
            if not ready:
                LOG.warning("Rejected cyclic task plan")
                return []
            pending={key:deps-ready for key,deps in pending.items() if key not in ready}
        if created:
            self.tasks.extend(created)
            self._changed()
        return created

    def renumber(self, *, chat_id: str = "") -> None:
        """Перенумерувати задачі плану від 1 (після змін черги).

        Номер має відповідати місцю в черзі, інакше панель показує «03»
        перед «01». Нумеруємо лише ті задачі, що мають номер (тобто
        належать плану), а «поодинокі» задачі користувача лишаються без
        номера — вони не частина плану.
        """
        clean_chat = str(chat_id or "").strip()
        number = 0
        for task in self.tasks:
            if clean_chat and task.chat_id and task.chat_id != clean_chat:
                continue
            # Номер мають лише кроки плану. Раніше умова «без номера, але
            # PENDING» теж нумерувала задачу — і поодинока задача
            # користувача («запусти тести») перетворювалась на крок «01»,
            # після чого ``plan_tasks`` показував її як частину плану.
            if not task.number:
                continue
            number += 1
            task.number = number

    def plan_tasks(self, *, chat_id: str = "") -> list[QueueTask]:
        """Задачі, які належать плану (мають номер), у порядку черги."""
        clean_chat = str(chat_id or "").strip()
        return [t for t in self.tasks
                if t.number
                and (not clean_chat or not t.chat_id or t.chat_id == clean_chat)]

    def drop_plan(self, *, chat_id: str = "", keep_active: bool = True) -> int:
        """Прибрати попередній план, щоб новий не змішувався зі старим.

        Прибираємо ВСІ кроки плану цього чату, не лише незавершені:
        інакше завершені кроки старого плану лишались у списку, і новий
        план виглядав як «12 задач замість 6» із дублями (перевірено на
        живому прогоні: 11 старих + 6 нових). Історія виконаного вже
        збережена у звіті й у ``files_changed``, тож втрати немає.

        Активний крок лишаємо (його не можна «переписати» під руками
        агента), якщо ``keep_active`` істинне.
        """
        if self._storage_fault:
            return 0
        clean_chat=str(chat_id or "").strip()
        removed=0
        keep:list[QueueTask]=[]
        for task in self.tasks:
            same = (task.chat_id == clean_chat) if clean_chat else not task.chat_id
            if not same:
                keep.append(task)
                continue
            if not task.number or task.active or task.recovery_required or task.operation_scope:
                keep.append(task)
                continue
            removed += 1
        if removed:
            self.tasks = keep
            if self.running_id and self.get(self.running_id) is None:
                self.running_id = ""
            self._changed()
        return removed

    def extend(self, texts: Iterable[str], *, skill: str = "",
               origin: str = ORIGIN_AGENT, chat_id: str = "") -> int:
        added = 0
        for text in texts:
            if self.add(text, skill=skill, origin=origin, chat_id=chat_id) is not None:
                added += 1
        return added

    def remove(self, task_id: str) -> bool:
        if self._storage_fault:
            return False
        for index, task in enumerate(self.tasks):
            if task.id == task_id:
                if task.active or task.recovery_required:
                    return False
                del self.tasks[index]
                if task.status==DONE and not task.recovery_required:
                    self._forget_completed_dependencies({task.id:task.chat_id})
                self._changed()
                return True
        return False

    def _forget_completed_dependencies(self, completed):
        # Explicit deletion of a confirmed completed prerequisite may detach
        # it from the graph. Failed, unknown and cross-chat IDs remain blocked.
        for task in self.tasks:
            task.depends_on=[dep for dep in task.depends_on
                             if not (isinstance(dep,str) and dep in completed
                                     and completed[dep]==task.chat_id)]

    def clear_finished(self, chat_id: str = "") -> int:
        """Прибрати завершені кроки. З ``chat_id`` — лише цього чату."""
        if self._storage_fault:
            return 0
        keep = {PENDING, ANALYZING, RUNNING, VERIFYING, PAUSED}
        mine = str(chat_id or "").strip()
        before = len(self.tasks)
        kept: list[QueueTask] = []
        for task in self.tasks:
            if task.status in keep or task.recovery_required:
                kept.append(task)
                continue
            if mine and str(getattr(task, "chat_id", "") or "") != mine:
                kept.append(task)
        kept_ids={task.id for task in kept}
        completed={task.id:task.chat_id for task in self.tasks
                   if task.id not in kept_ids and task.status==DONE and not task.recovery_required}
        self.tasks=kept
        self._forget_completed_dependencies(completed)
        removed = before - len(self.tasks)
        if removed:
            self._changed()
        return removed

    def clear(self) -> None:
        if self._storage_fault or not self.tasks:
            return
        retained=[t for t in self.tasks if t.active or t.recovery_required or t.operation_scope]
        if len(retained)==len(self.tasks):
            return
        self.tasks=retained
        if self.running_id and self.get(self.running_id) is None:
            self.running_id=""
        self._changed()

    def remove_for_chat(self, chat_id: str) -> int:
        """Прибрати всі задачі, прив'язані до чату. Повертає кількість.

        Викликається, коли чат видаляють або чистять: без цього черга
        лишалась із задачами «сиротами», і агент продовжував їх виконувати
        вже після того, як розмова зникла.
        """
        clean = str(chat_id or "").strip()
        if not clean or self._storage_fault:
            return 0
        before=len(self.tasks)
        self.tasks=[task for task in self.tasks if task.chat_id!=clean or task.active or task.recovery_required or task.operation_scope]
        removed = before - len(self.tasks)
        if removed:
            # Активна задача могла належати цьому чату.
            if self.running_id and self.get(self.running_id) is None:
                self.running_id = ""
            self._changed()
        return removed

    def adopt_orphans(self, chat_id: str) -> int:
        """Прив'язати задачі без власника до вказаного чату. Повертає кількість.

        Навіщо: до виправлення кроки плану додавались без ``chat_id``, тож
        після видалення чату задачі лишались у черзі «сиротами» — саме
        такі три задачі й висіли в панелі «Автоматизації» на скріншоті
        користувача. Тепер на старті вони дістають власника, і видалення
        чату прибирає їх разом із ним.

        Порожній ``chat_id`` — нічого не робимо: без власника прив'язувати
        нема до чого.
        """
        clean = str(chat_id or "").strip()
        if not clean or self._storage_fault:
            return 0
        adopted=0
        for task in self.tasks:
            if str(getattr(task, "chat_id", "") or "").strip():
                continue
            if task.active or task.recovery_required or task.operation_scope:
                continue
            task.chat_id=clean
            adopted+=1
        if adopted:
            self._changed()
        return adopted

    # ── рух черги ──────────────────────────────────────────────────────────
    def blocked_by(self, task: QueueTask) -> list[QueueTask]:
        """Задачі з черги, які ще не закриті й потрібні цій задачі.

        Залежності — вимога послідовного плану: крок «інтеграція frontend із
        backend» не має стартувати, поки не готові кроки «backend» і
        «frontend». Повертаємо саме ті задачі, які тримають цю.
        """
        blockers: list[QueueTask] = []
        for dep_id in getattr(task, "depends_on", []) or []:
            other = self.get(str(dep_id))
            if other is None or other.id == task.id:
                continue
            if other.status != DONE or other.recovery_required:
                blockers.append(other)
        return blockers

    def is_ready(self, task: QueueTask) -> bool:
        """Чи можна брати задачу: усі її залежності вже завершені."""
        return not self.invalid_dependencies(task) and not self.blocked_by(task)

    def invalid_dependencies(self,task: QueueTask) -> bool:
        """Unknown, self or foreign-chat prerequisites cannot authorize work."""
        for dep in getattr(task,"depends_on",[]) or []:
            if type(dep) is not str or not dep or dep==task.id:
                return True
            other=self.get(dep)
            if other is None or other.chat_id!=task.chat_id:
                return True
        return False

    def dependents_of(self, task_id: str) -> list[QueueTask]:
        """Задачі, які чекають на цю (для каскадного скасування)."""
        return [t for t in self.tasks
                if task_id in (getattr(t, "depends_on", []) or [])]

    def cascade_failure(self, task_id: str) -> list[QueueTask]:
        """Зняти з черги кроки, які вже ніколи не стануть готовими.

        Навіщо: якщо крок 06 упав, кроки 07–10 із залежністю на нього не
        запустяться НІКОЛИ. Без цього черга «зависала» — користувач бачив
        список зі статусом «очікує», який не рухався, і не розумів, що
        програма чекає на неможливе.

        Скасовуємо транзитивно (07 → 08 → …), бо кожен наступний теж
        залежить від попереднього. Повертає зачеплені кроки.
        """
        broken: list[QueueTask] = []
        frontier = [str(task_id)]
        seen: set[str] = {str(task_id)}
        while frontier:
            current = frontier.pop()
            for dependent in self.dependents_of(current):
                if dependent.id in seen:
                    continue
                seen.add(dependent.id)
                if dependent.status != PENDING:
                    continue
                blocker = self.get(current)
                label = f"{blocker.number:02d}" if blocker and blocker.number else current[:6]
                dependent.status = CANCELLED
                dependent.finished_at = time.time()
                dependent.current_step = ""
                dependent.error = f"не запускався: крок {label} завершився з помилкою"
                dependent.add_history("cancelled", dependent.error)
                broken.append(dependent)
                frontier.append(dependent.id)
        if broken:
            self._changed()
        return broken

    def unresolved(self, *, chat_id: str = "") -> list[QueueTask]:
        """Кроки, які лишились «очікує», але вже не мають шансу стартувати."""
        mine = str(chat_id or "").strip()
        result: list[QueueTask] = []
        for task in self.tasks:
            if task.status != PENDING:
                continue
            if mine and task.chat_id and task.chat_id != mine:
                continue
            if self.invalid_dependencies(task) or any(blocker.status in (FAILED, CANCELLED)
                   for blocker in self.blocked_by(task)):
                result.append(task)
        return result

    def _hot_sync_disk(self) -> int:
        """Hot-reload newly appended external tasks from queue.json without losing RAM state."""
        with self._save_lock:
            if self._storage_fault:
                return 0
            try:
                if self._revision()==self._disk_revision:
                    return 0
                raw,revision=self._read_disk()
                items=raw if isinstance(raw,list) else raw.get("tasks") if isinstance(raw,dict) else None
                if type(items) is not list or len(items)>MAX_QUEUE_TASKS:
                    raise ValueError("Invalid external queue")
                paused=raw.get("paused",False) if isinstance(raw,dict) else False
                if type(paused) is not bool or paused!=self._disk_paused:
                    raise ValueError("External queue pause changed")
                digests=self._row_digests(items)
                if digests[:len(self._disk_rows)]!=self._disk_rows:
                    raise ValueError("External queue modified existing rows")
                known={t.id for t in self.tasks}
                seen=set()
                added=[]
                for item in items:
                    if type(item) is not dict or type(item.get("id")) is not str or item["id"] in seen:
                        raise ValueError("Invalid external task identity")
                    tid=item["id"]
                    seen.add(tid)
                    if tid not in known:
                        task=QueueTask.from_dict(item)
                        # External append cannot import prior acceptance or
                        # a worker's receipts into the running IDE.
                        if (task.status!=PENDING or task.recovery_required
                                or task.operation_scope or task.operation_workspace
                                or task.operation_chat_id or task.operation_dispatch_id
                                or task.attempts or task.result_files or task.files_changed
                                or task.history or task.result or task.error or task.current_step
                                or task.started_at or task.finished_at
                                or task.operation_summary.get("status")!="not_started"):
                            raise ValueError("External task is not a fresh request")
                        added.append(task)
                if not known.issubset(seen) or len(self.tasks)+len(added)>MAX_QUEUE_TASKS:
                    raise ValueError("External queue is not append-only")
                if self._revision()!=revision:
                    raise OSError("External queue changed")
                self._disk_revision=revision
                self._disk_rows=digests
                self._disk_paused=paused
                if added:
                    self.tasks.extend(added)
                    if not self._changed():
                        return 0
                return len(added)
            except (OSError,ValueError,TypeError,AttributeError,KeyError,OverflowError,RecursionError):
                self.paused=True
                self._storage_fault=True
                LOG.warning("External queue requires reconciliation; no automatic dispatch")
                return 0

    def admit_empty_journal_recovery(self, *, chat_id: str, workspace: Path,
                                     max_attempts: int = 3) -> bool:
        """Resume an interrupted worker automatically only if its actual journal is empty."""
        from .task_operations import OperationContext, TaskOperationSession
        with self._save_lock:
            self._hot_sync_disk()
            if not chat_id or self.paused or self.running_id or self._storage_fault:
                return False
            try:
                root = Path(workspace).resolve(strict=True)
            except (OSError, RuntimeError, ValueError, TypeError):
                return False
            for task in self.tasks:
                if (task.chat_id != chat_id or task.status != PAUSED
                        or not task.recovery_required or not task.operation_scope
                        or task.operation_chat_id != chat_id
                        or task.operation_workspace != str(root)
                        or not 1 <= task.attempts < max_attempts
                        or not task.history or not isinstance(task.history[-1], dict)
                        or task.history[-1].get("kind") != "interrupted"
                        or not self.is_ready(task)):
                    continue
                try:
                    context = OperationContext(task.operation_scope, task.id, chat_id,
                        root, task.operation_dispatch_id, recovering=True,
                        profile=self.path.parent.resolve(), unattended=True)
                    with TaskOperationSession(context) as journal:
                        summary = journal.summary()
                    if summary != {"status": "available", "pending": 0,
                                   "confirmed": 0, "uncertain": 0}:
                        continue
                except Exception:
                    continue
                task.status = PENDING
                task.started_at = task.finished_at = 0.0
                task.current_step = ""
                task.add_history("auto_recovery", "Verified empty operation journal")
                if not self._changed(strict=True):
                    task.status = PAUSED
                    return False
                return True
            return False

    def next_recovery(self, *, chat_id: str) -> Optional[QueueTask]:
        """Only explicitly retried or verified empty-journal recovery may cross the fence."""
        with self._save_lock:
            self._hot_sync_disk()
            if not chat_id or self.paused or self.running_id or self._storage_fault:
                return None
            for task in self.tasks:
                if (task.chat_id == chat_id and task.status == PENDING
                        and task.recovery_required and task.operation_scope
                        and task.operation_chat_id == chat_id
                        and task.history and isinstance(task.history[-1], dict)
                        and task.history[-1].get("kind") in {"retry", "auto_recovery"}
                        and self.is_ready(task)):
                    return task
            return None

    def next_pending(self, *, chat_id: str = "") -> Optional[QueueTask]:
        self._hot_sync_disk()
        """Наступна задача: спершу задачі користувача, далі задачі агента.

        Пріоритет користувача — вимога автономного режиму: агент сам
        наповнює чергу, але щойно людина додала свою задачу, вона має
        виконатись раніше за будь-яку агентську. Серед задач одного автора
        порядок лишається той, у якому їх додали.

        Задача з невиконаними залежностями не видається: інакше крок
        «перевірити весь сайт» стартував би раніше, ніж створено сторінки.

        ``chat_id`` обмежує пошук задачами цього чату: інакше після зміни
        проєкту агент брав би задачу попереднього чату й виконував її вже
        в іншій теці. Порожній ``chat_id`` — без обмеження (усі задачі),
        як було раніше.
        """
        if self.paused or self.running_id or self._storage_fault:
            return None
        mine = str(chat_id or "").strip()

        def fits(task: QueueTask) -> bool:
            # Задача без власника («сирота») належить лише режиму «без
            # обмежень» (порожній ``chat_id``). Раніше ``not task.chat_id``
            # означало «належить УСІМ», і чат Б виконував задачу чату А.
            #
            # Сироти не «виконує перший-ліпший чат». Підхоплення чужих
            # кроків у щойно відкритий чат переносило б роботу в його теку.
            # Новий план отримує ``chat_id`` до створення кроків.
            if not mine:
                return True
            return str(getattr(task, "chat_id", "") or "") == mine

        for task in self.tasks:
            if task.status == PENDING and task.from_user and fits(task) and self.is_ready(task):
                return task
        for task in self.tasks:
            if task.status == PENDING and fits(task) and self.is_ready(task):
                return task
        return None

    def waiting_on_dependencies(self, *, chat_id: str = "") -> list[QueueTask]:
        """Задачі, які готові до запуску, але чекають на інші.

        Потрібно панелі: користувач бачить, що черга не «зависла», а
        справді чекає на попередній крок.
        """
        mine = str(chat_id or "").strip()
        return [t for t in self.tasks
                if t.status == PENDING
                and (not mine or not t.chat_id or t.chat_id == mine)
                and not self.is_ready(t)]

    def pending_of(self, origin: str) -> list[QueueTask]:
        """Усі задачі в черзі від заданого автора (у порядку виконання)."""
        want = normalise_origin(origin)
        return [t for t in self.tasks if t.status == PENDING and t.origin == want]

    def counts_by_origin(self) -> dict[str, int]:
        """Скільки задач у черзі від кожного автора (лише ``PENDING``)."""
        result = {ORIGIN_AGENT: 0, ORIGIN_USER: 0}
        for task in self.tasks:
            if task.status == PENDING and task.origin in result:
                result[task.origin] += 1
        return result

    def mark_running(self, task_id: str) -> Optional[QueueTask]:
        """Serialize admission and persist it before a worker can start."""
        with self._save_lock:
            return self._mark_running_locked(task_id)

    def _mark_running_locked(self, task_id: str) -> Optional[QueueTask]:
        task = self.get(task_id)
        if (task is None or task.status!=PENDING or self.paused or self._storage_fault
                or self.running_id or not self.is_ready(task)):
            return None
        task.status = RUNNING
        task.started_at = time.time()
        task.finished_at = 0.0
        task.error = ""
        task.result = ""
        task.attempts = int(getattr(task, "attempts", 0) or 0) + 1
        task.add_history("start", f"спроба {task.attempts}")
        self.running_id=task_id
        try:
            saved = self.save(strict=True)
        except OSError:
            saved = False
        if not saved:
            task.status = PAUSED
            task.recovery_required = True
            self.running_id = ""
            self.paused = True
            self._storage_fault = True
            self._notify_changed()
            return None
        self._notify_changed()
        return task

    def set_stage(self, task_id: str, status: str, *, step: str = "") -> bool:
        with self._save_lock:
            return self._set_stage_locked(task_id, status, step=step)

    def _set_stage_locked(self, task_id: str, status: str, *, step: str = "") -> bool:
        """Перевести активну задачу в проміжний стан (аналіз / перевірка).

        Статуси ``аналіз`` і ``перевірка`` показують, ЩО робить модель
        просто зараз. Задачу вони не закривають: ``running_id`` лишається,
        тож насос черги не візьме наступну задачу паралельно.
        """
        task = self.get(task_id)
        if task is None:
            return False
        if self.running_id!=task_id or not task.active or status not in (ANALYZING, RUNNING, VERIFYING):
            return False
        task.status = status
        if step:
            task.current_step = " ".join(step.split())[:200]
            task.add_history(status, step)
        return self._changed()

    def mark_done(self, task_id: str, result: str = "") -> bool:
        with self._save_lock:
            return self._mark_done(task_id,result)

    def _mark_done(self,task_id,result):
        task=self.get(task_id)
        if (task is None or self._storage_fault or self.running_id != task_id
                or not task.active):
            return False
        if task.operation_scope:
            summary=sanitize_operation_summary(task.operation_summary)
            if (self.running_id!=task_id or not task.active
                    or summary["status"]!="available" or summary["pending"] or summary["uncertain"]):
                return False
        task.status = DONE
        task.recovery_required = False
        task.finished_at = time.time()
        task.result = (result or "")[:4000]
        task.current_step = ""
        task.add_history("done", "завершено")
        if self.running_id==task_id:
            self.running_id=""
        try:
            self.save(strict=True)
        except OSError:
            task.status=PAUSED
            task.recovery_required=True
            task.error="Queue completion persistence unavailable"
            task.add_history("paused",task.error)
            if self.on_change:
                try:
                    self.on_change()
                except Exception:
                    LOG.debug("Queue callback failed",exc_info=True)
            return False
        if self.on_change:
            try:
                self.on_change()
            except Exception:
                LOG.debug("Queue callback failed",exc_info=True)
        return True

    def mark_failed(self, task_id: str, error: str) -> bool:
        with self._save_lock:
            return self._mark_failed_locked(task_id, error)

    def _mark_failed_locked(self, task_id: str, error: str) -> bool:
        task = self.get(task_id)
        if task is None or task.settled or self._storage_fault:
            return False
        if task.active and self.running_id != task_id:
            return False
        task.status = FAILED
        task.finished_at = time.time()
        task.error = (error or "")[:2000]
        task.current_step = ""
        task.add_history("failed", error or "невідома помилка")
        if self.running_id == task_id:
            self.running_id = ""
        return self._changed(strict=True)

    def mark_paused(self, task_id: str, reason: str = "") -> bool:
        with self._save_lock:
            return self._mark_paused_locked(task_id, reason)

    def _mark_paused_locked(self, task_id: str, reason: str = "") -> bool:
        """Призупинити задачу (зупинка користувачем, не помилка)."""
        task = self.get(task_id)
        if task is None or task.status not in (*ACTIVE_STATUSES,PENDING,PAUSED):
            return False
        # A storage fault still requires a fail-closed in-memory pause.
        # save() refuses to overwrite the uncertain disk revision and returns False.
        if self._storage_fault:
            self.paused=True
            task.recovery_required=True
        if task.active:
            # A stopped worker may already have produced an unconfirmed effect.
            task.recovery_required = True
        task.status = PAUSED
        task.finished_at = time.time()
        task.current_step = ""
        if reason:
            task.error = reason[:2000]
        task.add_history("paused", reason or "зупинено користувачем")
        if self.running_id == task_id:
            self.running_id = ""
        return self._changed()

    def cancel(self, task_id: str) -> bool:
        with self._save_lock:
            return self._cancel_locked(task_id)

    def _cancel_locked(self, task_id: str) -> bool:
        task = self.get(task_id)
        if task is None or task.status in (DONE,FAILED,CANCELLED) or self._storage_fault:
            return False
        # Активну задачу теж можна скасувати. Раніше тут стояло
        # ``if task.active: return False``, і кнопка «Скасувати» для
        # поточної задачі просто НІЧОГО не робила: задача лишалась
        # «виконується» назавжди, а користувач не міг її прибрати.
        # Зупиняти сам потік агента — справа вікна (``agent.cancel``);
        # тут ми лише знімаємо задачу з виконання.
        if task.active:
            # A stopped worker may already have produced an unconfirmed effect.
            task.recovery_required = True
        task.status = CANCELLED
        task.finished_at = time.time()
        task.current_step = ""
        task.add_history("cancelled", "скасовано")
        if self.running_id == task_id:
            self.running_id = ""
        return self._changed(strict=True)

    def retry(self, task_id: str) -> bool:
        with self._save_lock:
            return self._retry_locked(task_id)

    def _retry_locked(self, task_id: str) -> bool:
        """Повернути задачу в чергу (невдалу, скасовану або призупинену)."""
        task = self.get(task_id)
        if task is None or task.status not in (FAILED, CANCELLED, PAUSED) or self._storage_fault:
            return False
        task.status = PENDING
        task.started_at = 0.0
        task.finished_at = 0.0
        task.result = ""
        task.error = ""
        task.current_step = ""
        # Лічильник спроб скидаємо: інакше після трьох падінь кнопка
        # «Повторити» нічого не давала — виконавець одразу відмовляв
        # («перевищено ліміт спроб»), і задача лишалась мертвою назавжди.
        # Повтор тут — це СВІДОМИЙ намір користувача, а не автоматика.
        task.attempts = 0
        task.add_history("retry", "повернуто в чергу")
        return self._changed(strict=True)

    def requeue_running(self, *, confirmed_unstarted: bool = False) -> Optional[QueueTask]:
        with self._save_lock:
            return self._requeue_running_locked(confirmed_unstarted=confirmed_unstarted)

    def _requeue_running_locked(self, *, confirmed_unstarted: bool) -> Optional[QueueTask]:
        """Release a stale active task; only a confirmed non-start may auto-requeue.

        Викликається, коли агент завершив роботу без звіту про статус
        (напр. виняток у чужому колбеку). Без цього ``running_id`` лишався
        зайнятим, і черга назавжди зупинялась.
        """
        task = self.get(self.running_id) if self.running_id else None
        self.running_id = ""
        if task is None:
            return None
        if task.active:
            if confirmed_unstarted and not task.recovery_required:
                task.status = PENDING
                task.current_step = ""
                task.finished_at = 0.0
                task.add_history("requeue", "повернено в чергу: старт не відбувся")
                self._changed()
            else:
                # Distinguish a vanished worker from an explicit user pause.
                # An empty durable journal is still required before auto-retry.
                task.recovery_required = True
                task.status = PAUSED
                task.finished_at = time.time()
                task.current_step = ""
                task.add_history("interrupted", "Worker completion was not observed")
                self._changed(strict=True)
        return task

    def move(self, task_id: str, delta: int) -> bool:
        task = self.get(task_id)
        if task is None or task.status!=PENDING or self._storage_fault or type(delta) is not int:
            return False
        index=self.tasks.index(task)
        target=max(0,min(len(self.tasks)-1,index+delta))
        if target == index:
            return False
        self.tasks.insert(target, self.tasks.pop(index))
        self._changed()
        return True

    def reorder(self, task_id: str, position: int) -> bool:
        """Поставити задачу на конкретну позицію (1 = початок черги)."""
        task = self.get(task_id)
        if task is None or task.status!=PENDING or self._storage_fault or type(position) is not int:
            return False
        index=self.tasks.index(task)
        target=max(0,min(len(self.tasks)-1,position-1))
        if target == index:
            return False
        self.tasks.insert(target, self.tasks.pop(index))
        self._changed()
        return True

    @property
    def storage_fault(self) -> bool:
        return self._storage_fault

    def set_paused(self, paused: bool) -> bool:
        with self._save_lock:
            self.paused = self._storage_fault or bool(paused)
            return self._changed(strict=True)

    def toggle_paused(self) -> bool:
        self.set_paused(not self.paused)
        return self.paused

    # ── запити ─────────────────────────────────────────────────────────────
    def get(self, task_id: str) -> Optional[QueueTask]:
        for task in self.tasks:
            if task.id == task_id:
                return task
        return None

    def counts(self) -> dict[str, int]:
        result = {status: 0 for status in STATUS_ORDER}
        for task in self.tasks:
            if task.status in result:
                result[task.status] += 1
        return result

    def progress(self, chat_id: str = "") -> dict[str, int]:
        """Зведення для шапки: усього / готово / у черзі / збої.

        З ``chat_id`` лічильники лише цього чату. Чужі кроки не
        потрапляють у шапку відкритої розмови.
        """
        mine = str(chat_id or "").strip()
        tasks = [task for task in self.tasks
                 if not mine or str(getattr(task, "chat_id", "") or "") == mine]
        counts = {status: 0 for status in STATUS_ORDER}
        for task in tasks:
            if task.status in counts:
                counts[task.status] += 1
        return {
            "total": len(tasks),
            "done": counts[DONE],
            "pending": counts[PENDING],
            "errors": counts[FAILED],
            "active": sum(counts[status] for status in ACTIVE_STATUSES),
            "paused": counts[PAUSED],
        }

    def percent_done(self) -> float:
        """Частка закритих успішно задач (0..100) для смуги прогресу."""
        total = len(self.tasks)
        if not total:
            return 0.0
        return 100.0 * self.counts()[DONE] / total

    def summary(self) -> str:
        counts = self.counts()
        parts = [f"{len(self.tasks)} задач"]
        if counts[PENDING]:
            parts.append(f"очікує {counts[PENDING]}")
        if counts[RUNNING]:
            parts.append("виконується")
        return " · ".join(parts)

    def suspend_pending(self, *, origin: str = "", chat_id: str | None = None) -> int:
        with self._save_lock:
            return self._suspend_pending_locked(origin=origin, chat_id=chat_id)

    def _suspend_pending_locked(self, *, origin: str, chat_id: str | None) -> int:
        """Прибрати задачі з черги на паузу (не скасовуючи їх).

        Використовується, коли автономний режим вимикають: задачі агента,
        які він сам собі напланував, не мають виконуватись після зупинки.
        Задачі користувача лишаються, якщо ``origin`` не задано.
        """
        self._hot_sync_disk()
        if self._storage_fault:
            raise OSError("Queue suspension requires reconciliation")
        removed = 0
        want = normalise_origin(origin) if origin else ""
        for task in self.tasks:
            if (task.status == PENDING and (not want or task.origin == want)
                    and (chat_id is None or task.chat_id == chat_id)):
                # Journal-bound work must remain recoverable, but must not
                # be dispatched by the ordinary queue pump after stop.
                task.status = PAUSED if task.recovery_required or task.operation_scope else CANCELLED
                task.finished_at = time.time()
                task.error = "автономний режим вимкнено"
                task.add_history("paused" if task.status == PAUSED else "cancelled", task.error)
                removed += 1
        if removed and not self._changed(strict=True):
            raise OSError("Queue suspension persistence unavailable")
        return removed


def split_batch(text: str) -> list[str]:
    """Розбити багаторядковий текст на задачі.

    Кожен рядок, що починається з ``-``, ``*``, ``•`` або числа з крапкою,
    стає окремою задачею; решта рядків — одна задача, якщо список відсутній.
    """
    lines = [line.strip() for line in (text or "").splitlines() if line.strip()]
    bulleted: list[str] = []
    for line in lines:
        stripped = line.lstrip()
        for marker in ("- ", "* ", "• "):
            if stripped.startswith(marker):
                bulleted.append(stripped[len(marker):].strip())
                break
        else:
            head, _, tail = stripped.partition(". ")
            if head.isdigit() and tail.strip():
                bulleted.append(tail.strip())
            else:
                bulleted.append(stripped)
    items = [item for item in bulleted if item]
    if len(items) <= 1:
        return [" ".join(lines).strip()] if lines else []
    return items
