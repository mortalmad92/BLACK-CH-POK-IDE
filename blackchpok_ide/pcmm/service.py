# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-04/05 QA-01 embedding ownership, batch persistence and revision-fenced reindex.
# Pass 118: serialize context publication against database restore; invalidate cached context.
# Remaining: global agent-operation fencing, backup revision binding and hardware acceptance.
"""Фасад NEUROMESH для IDE та інструментів агента.

Тут зведені всі операції, які потрібні агентові (``memory_search``,
``memory_store`` тощо) в один об'єкт із зрозумілим життєвим циклом:
відкрити базу, підвантажити вектори, віддати контекст, зберегти нові
факти, зробити бекап.

Ключова вимога: система мусить працювати НАВІТЬ без завантаженої моделі.
Тоді пошук іде лексемно (BM25), вектори не рахуються, і це чесно
позначається в статусі, а не маскується під «семантику».
"""

from __future__ import annotations

import json
import logging
import threading
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Iterable, Sequence

from ..native.embeddings import BATCH, EmbeddingService, encode_tagged_batch, encode_tagged_one
from .budget import (ERROR_FRESH_DAYS, BudgetGovernor, BudgetReport,
                     ContextPiece)
from .models import KINDS, Memory, make_summary, tokens_of
from .repository import ARCHIVE_PREFIX, MemoryRepository, StoreOutcome
from .retrieval import ContextPredictor, Hit, Prediction, Retriever, choose_policy, _archive_record
from .store import MemoryStore, StoreError, timestamped_backup

LOG = logging.getLogger("blackchpok.pcmm.service")

#: Скільки останніх спогадів питати на старті.
STARTUP_RECENT = 5
#: Частка вікна, яку дозволяємо віддати пам'яті (решта — завдання й історія).
MEMORY_WINDOW_SHARE = 0.38

#: Типи спогадів, які мають сенс у ПРОМПТІ (перед дією агента).
#:
#: Навіщо окремий список. У пам'яті лежить і ЗНАННЯ (факти, правила, уроки), і
#: ЖУРНАЛ АКТИВНОСТІ (``task`` — «Вивільнено з контексту. read_file: # файл…»,
#: ``change`` — «Зроблено: …», ``tool`` — результат інструмента). Журнал
#: потрібен для історії задач, але в промпті він ШКОДИТЬ: заміряно на живій
#: базі (822 спогади, з них 631 ``task``) — на запит «як запускати тести»
#: перші чотири результати були дампами файлів, а справжнє правило проєкту
#: стояло п'ятим. Модель отримувала сміття замість інструкції.
#:
#: Тому в промпт ідуть лише типи, які відповідають на питання «що я маю
#: знати?», а не «що я робив?». Історія доступна окремо —
#: ``memory_task_history``.
PROMPT_KINDS: tuple[str, ...] = (
    "constraint", "lesson", "fix", "decision", "fact", "preference",
    "dependency", "error",
)

#: Префікс архівного дампу («Вивільнено з контексту. read_file: …»).
#:
#: Такі записи створює :meth:`memory_bridge.MemoryBridge.archive_messages`,
#: коли історія виходить із вікна. Вони мають тип ``task`` і саме тому не
#: потрапляють у промпт за типом — але перевірка за змістом лишається як
#: другий замок: старі записи могли отримати інший тип.


@dataclass
class ContextBundle:
    """Готовий блок контексту зі спогадів."""

    report: BudgetReport = field(default_factory=BudgetReport)
    hits: list[Hit] = field(default_factory=list)
    prediction: Prediction | None = None
    tokens_saved: int = 0
    note: str = ""

    @property
    def text(self) -> str:
        return self.report.text

    def to_dict(self) -> dict[str, Any]:
        return {
            "text": self.text,
            "budget": self.report.to_dict(),
            "hits": [hit.to_dict() for hit in self.hits],
            "prediction": self.prediction.to_dict() if self.prediction else None,
            "tokens_saved": self.tokens_saved,
            "note": self.note,
        }


def _is_archive_dump(memory: Any) -> bool:
    """Чи це архівний дамп розмови, а не знання про проєкт.

    Такі записи створює ``memory_bridge.archive_messages``, коли історія
    виходить із вікна моделі. Вони потрібні для пошуку «що ми вирішили
    тоді», але в ПРОМПТІ вони шкідливі: заміряно на живій базі — перші
    місця в контексті займали саме вони, а справжні правила стояли нижче.
    """
    return _archive_record(memory)


#: Скільки спогадів типу ``error`` максимум у промпті за один хід.
#:
#: Навіщо обмеження. Помилки збігаються за словами з будь-яким запитом
#: («Файл не знайдено: …social.py» — на «як запускати тести»), бо містять
#: назви файлів і команд. Заміряно на живій базі (75 таких записів): вони
#: займали 4 місця з 6, витісняючи правила й уроки. Один свіжий збій —
#: корисне попередження; чотири — це шум.
MAX_ERROR_PIECES = 1


def _is_stale_error(memory: Any, *, now: float | None = None) -> bool:
    """Чи це ДАВНЯ помилка, яка вже не допомагає, а лише займає місце.

    Свіжі збої корисні: вони попереджають про граблі. Старі — це історія:
    заміряно на живій базі, що давні записи «Файл не знайдено» витісняли з
    промпту справжнє правило проєкту, бо збігалися за словами запиту.
    """
    if str(getattr(memory, "kind", "") or "") != "error":
        return False
    created = float(getattr(memory, "created_at", 0) or 0)
    if created <= 0:
        return False
    current = float(now if now is not None else time.time())
    return (current - created) / 86400.0 > ERROR_FRESH_DAYS



WEB_FACT_FRESH_HOURS = 12.0


def _is_stale_web_fact(memory: Any, *, now: float | None = None) -> bool:
    source = str(getattr(memory, "source", "") or "").strip().lower()
    tags = [str(t).strip().lower() for t in (getattr(memory, "tags", ()) or ())]
    if source == "dream-web":
        # Last verified observation, not a claim of current live truth.
        return False
    if source != "інтернет" and "інтернет" not in tags:
        return False
    updated = float(getattr(memory, "updated_at", 0) or getattr(memory, "created_at", 0) or 0)
    if updated <= 0:
        return False
    current = float(now if now is not None else time.time())
    return (current - updated) / 3600.0 > WEB_FACT_FRESH_HOURS

class Neuromesh:
    """Єдина точка входу до пам'яті NEUROMESH."""

    def __init__(self, db_path: str | Path | None = None, *,
                 embedder: Any | None = None,
                 counter: Any | None = None) -> None:
        self.store = MemoryStore(db_path)
        self.repository = MemoryRepository(self.store)
        self.retriever = Retriever(self.repository, embedder=embedder)
        self.predictor = ContextPredictor(self.repository, self.retriever)
        self.embedder = embedder
        self._lock = threading.RLock()
        self._counter = counter
        self._last_bundle: ContextBundle | None = None
        self._started = time.time()
        self._dream_lock = threading.Lock()
        self._dream_cursor = 0
        self._dream_status = {"cycles": 0, "links_created": 0, "last": "idle"}
        self._dream_web_lock = threading.Lock()
        self._dream_generation = 0
        self._dream_vector_cursor = 0
        self._dream_vector_status = {"last": "idle", "updated": 0}
        self._dream_web_status = {"last": "idle", "refreshed": 0}
        self._dream_api_lock = threading.Lock()
        self._dream_api_status = {"last": "idle", "verified": 0}
        self._dream_api_retry = 0.0
        self._dream_api_failures = 0
        from ..web_ai import DreamApiPool
        self._dream_api_pool = DreamApiPool()

    # ── конфігурація ──────────────────────────────────────────────────────
    def attach_engine(self, engine: Any) -> None:
        """Підключити рушій: дає вектори й реальний токенайзер."""
        from ..native.embeddings import EmbeddingService

        self.engine = engine
        db = self.store.path.parent / "vectors.db"
        self.embedder = EmbeddingService(engine, db_path=db)
        self.retriever.embedder = self.embedder
        self._counter = None

    def attach_embedder(self, embedder: Any) -> None:
        """Підключити готовий embedding-сервіс (наприклад, з рушія)."""
        self.embedder = embedder
        self.retriever.embedder = embedder

    def governor(self) -> BudgetGovernor:
        """Губернатор бюджету на реальному токенайзері, якщо він є."""
        engine = getattr(self, "engine", None)
        guard = getattr(engine, "_lock", None)
        if guard is not None:
            if not guard.acquire(blocking=False):
                return BudgetGovernor.heuristic()
            try:
                model = getattr(engine, "model", None)
                tokenizer = getattr(model, "tokenizer", None)
                if tokenizer is not None:
                    def count(text):
                        if not guard.acquire(blocking=False):
                            raise RuntimeError("Native tokenizer busy")
                        try:
                            if getattr(engine, "model", None) is not model:
                                raise RuntimeError("Native model changed")
                            return tokenizer.count(text, add_special=False)
                        finally:
                            guard.release()
                    return BudgetGovernor(count, exact=True)
            finally:
                guard.release()
        elif engine is not None:
            model = getattr(engine, "model", None)
            tokenizer = getattr(model, "tokenizer", None)
            if tokenizer is not None:
                return BudgetGovernor.for_tokenizer(tokenizer)
        if self._counter is not None:
            return BudgetGovernor(self._counter, exact=True)
        return BudgetGovernor.heuristic()

    # ── запис ─────────────────────────────────────────────────────────────
    def remember(self, content: str, *, kind: str = "fact", source: str = "",
                 provenance: str = "", confidence: float = 0.6,
                 task: str = "", files: Sequence[str] | None = None,
                 tags: Sequence[str] | None = None,
                 with_vector: bool = True) -> dict[str, Any]:
        """Запам'ятати твердження (з вектором, якщо є рушій)."""
        vector: list[float] = []
        model_tag = ""
        embedder = self.embedder
        if with_vector and embedder is not None:
            try:
                vector, model_tag = encode_tagged_one(embedder, content, preserve_kv=True)
                if self.embedder is not embedder:
                    vector, model_tag = [], ""
            except Exception:                        # noqa: BLE001
                LOG.debug("Вектор для спогаду не пораховано", exc_info=True)
        outcome = self.repository.remember(
            content, kind=kind, source=source, provenance=provenance,
            confidence=confidence, task=task, files=files or [], tags=tags or [],
            embedding=vector, embed_model=model_tag,
        )
        return outcome.to_dict()

    def remember_many(self, items: Iterable[dict]) -> list[dict[str, Any]]:
        """Пакетний запис (наприклад, після кроку агента)."""
        prepared: list[dict[str, Any]] = []
        for item in items:
            if not isinstance(item, dict):
                continue
            content = str(item.get("content") or "").strip()
            if not content:
                continue
            entry = dict(item)
            entry["content"] = content
            prepared.append(entry)
        results: list[dict[str, Any]] = []
        for entry in prepared:
            results.append(self.remember(
                str(entry.get("content") or ""),
                kind=str(entry.get("kind") or "fact"),
                source=str(entry.get("source") or ""),
                provenance=str(entry.get("provenance") or ""),
                confidence=float(entry["confidence"] if entry.get("confidence") is not None else 0.6),
                task=str(entry.get("task") or ""),
                files=entry.get("files") or [],
                tags=entry.get("tags") or [],
                with_vector=True,
            ))
        return results

    def archive_many(self, contents: Sequence[str], *, task: str = "",
                     source: str = "", confidence: float = 0.45) -> list[dict[str, Any]]:
        """Commit a complete archive together, preserving exact historical text.

        Replayed summaries do not confirm facts or increase their confidence.
        Embedding work is performed before the SQLite write transaction.
        """
        prepared = []
        missing = {}
        embedder = self.embedder
        for content in contents:
            if (not isinstance(content, str) or not content.startswith(ARCHIVE_PREFIX + ". ")
                    or not content.strip()):
                raise StoreError("Invalid context archive chunk")
            memory = Memory(kind="task", content=content, task=task,
                            source=source, confidence=confidence)
            if embedder is not None and self.repository.find_exact_archive(memory) is None:
                missing.setdefault(content, []).append(memory)
            prepared.append(memory)
        if isinstance(embedder, EmbeddingService):
            texts = list(missing)
            for start in range(0, len(texts), BATCH):
                chunk = texts[start:start + BATCH]
                try:
                    vectors, tag = encode_tagged_batch(embedder, chunk, preserve_kv=True)
                    if self.embedder is not embedder:
                        break
                    for content, vector in zip(chunk, vectors):
                        for memory in missing[content]:
                            memory.embedding = list(vector)
                            memory.embed_model = tag
                except Exception:
                    # Optional vectors must never prevent durable text archival.
                    # Do not retry per row and repeatedly destroy the native KV cache.
                    LOG.debug("Archive embedding batch unavailable", exc_info=True)
        else:
            for content, memories in missing.items():
                try:
                    vector, tag = encode_tagged_one(embedder, content, preserve_kv=True)
                    if self.embedder is not embedder:
                        break
                    for memory in memories:
                        memory.embedding = list(vector)
                        memory.embed_model = tag
                except Exception:
                    LOG.debug("Archive embedding unavailable", exc_info=True)
        outcomes = []
        with self._lock, self.store.transaction():
            for memory in prepared:
                existing = self.repository.find_exact_archive(memory)
                if existing is not None:
                    outcomes.append(StoreOutcome(memory=existing, duplicate=True).to_dict())
                else:
                    # Lexical fingerprints intentionally conflate word order;
                    # history is not a fact merge and must retain exact order.
                    outcomes.append(self.repository.save(memory, check_duplicates=False).to_dict())
        return outcomes

    def link(self, src: str, dst: str, relation: str = "related",
             weight: float = 0.6) -> bool:
        return self.repository.add_link(src, dst, relation, weight)

    def update(self, memory_id: str, *, content: str = "",
               confidence: float | None = None, reason: str = "") -> dict[str, Any] | None:
        memory = self.repository.update(memory_id, content=content,
                                        confidence=confidence, reason=reason)
        if memory is None:
            return None
        embedder = self.embedder
        if content.strip() and embedder is not None:
            try:
                vector, tag = encode_tagged_one(embedder, memory.content, preserve_kv=True)
                if self.embedder is not embedder:
                    return memory.to_dict()
                with self.store.transaction() as conn:
                    cursor = conn.execute(
                        "UPDATE memories SET embedding = ?, embed_model = ? "
                        "WHERE id = ? AND content = ?",
                        (json.dumps(vector, allow_nan=False), tag, memory.id, memory.content),
                    )
                    if cursor.rowcount:
                        memory.embedding, memory.embed_model = vector, tag
            except Exception:                        # noqa: BLE001
                LOG.debug("Вектор оновленого спогаду не збережено", exc_info=True)
        return memory.to_dict()

    def verify(self, memory_id: str, *, confidence: float | None = None,
               note: str = "") -> dict[str, Any] | None:
        """Підтвердити спогад (підвищити впевненість, зафіксувати перевірку)."""
        memory = self.repository.get(memory_id)
        if memory is None:
            return None
        target = confidence if confidence is not None else min(1.0, memory.confidence + 0.15)
        updated = self.repository.update(memory_id, confidence=target,
                                         reason=note or "підтверджено", actor="user")
        return updated.to_dict() if updated else None

    def forget(self, memory_id: str, *, confirm: bool = False) -> bool:
        return self.repository.forget(memory_id, confirm=confirm)

    # ── читання ───────────────────────────────────────────────────────────
    def search(self, query: str, *, limit: int = 12, kinds: Sequence[str] | None = None,
               task: str = "", files: Sequence[str] | None = None) -> dict[str, Any]:
        """Пошук по пам'яті з поясненням політики."""
        policy = choose_policy(query, vectors_ready=self.retriever.vectors_ready,
                               limit=limit)
        hits = self.retriever.search(query, limit=limit, kinds=kinds, task=task,
                                     files=files, policy=policy)
        return {
            "query": query,
            "policy": policy.describe(),
            "weights": {key: round(value, 3) for key, value in policy.weights.items()},
            "hits": [hit.to_dict() for hit in hits],
            "count": len(hits),
        }

    def agent_memory_allowed(self, memory_id: str, scope: str, *, mutate: bool = False) -> bool:
        from ..memory_bridge import _historical_archive
        memory = self.repository.get(memory_id)
        if memory is None:
            return False
        if memory.source == "bundled-public-knowledge" or memory.task.startswith("bundle:"):
            return not mutate and memory.is_active
        if memory.source == "dream-web" or memory.task.startswith("dream-web:"):
            return not mutate and not memory.superseded_by and memory.valid_from <= time.time()
        archival = (_historical_archive(memory.content, memory.source)
                    or memory.task.startswith("chat-v1:"))
        return not archival or (not mutate and bool(scope) and memory.task == scope)

    def agent_search(self, query: str, *, limit: int = 12,
                     kinds: Sequence[str] | None = None, task: str = "",
                     archive_scope: str = "") -> dict[str, Any]:
        """Model-facing knowledge and separately owner-filtered historical retrieval."""
        from ..memory_bridge import _historical_archive
        limit = max(1, min(500, int(limit)))
        with self._lock:
            # Exclude archives before candidate selection without hiding
            # ordinary task records from the model.
            policy = choose_policy(query, vectors_ready=self.retriever.vectors_ready, limit=limit)
            knowledge = self.retriever.search(query, limit=limit, kinds=kinds, task=task,
                                              policy=policy, exclude_archives=True)
            result = {"query": query, "policy": policy.describe(),
                      "weights": {key: round(value, 3) for key, value in policy.weights.items()},
                      "hits": [hit.to_dict() for hit in knowledge], "count": len(knowledge)}
            hits = [hit for hit in result["hits"]
                    if not _historical_archive(hit["memory"]["content"], hit["memory"]["source"])
                    and not hit["memory"]["task"].startswith("chat-v1:")]
            if archive_scope and (not kinds or "task" in kinds):
                episodes = self.retriever.chat_archive(query, archive_scope, limit=min(4, limit))
                # Reserve one place even in a full knowledge result.
                if episodes:
                    count = min(len(episodes), limit)
                    hits = hits[:limit-count] + [hit.to_dict() for hit in episodes[:count]]
            result["hits"] = hits[:limit]
            result["count"] = len(result["hits"])
            return result

    def agent_read_slice(self, memory_id: str, scope: str, *,
                         offset: int = 0, max_chars: int = 600,
                         revision: str = "") -> dict[str, Any] | None:
        """Read one exact, authorized memory range, without traversing links."""
        from ..memory_bridge import text_revision
        if (type(offset) is not int or offset < 0 or type(max_chars) is not int
                or not 1 <= max_chars <= 1200):
            return None
        with self._lock:
            memory = self.repository.get(memory_id)
            if memory is None or (_archive_record(memory) and
                    (not scope or memory.task != scope)):
                return None
            if memory.source == "dream-web" and (memory.superseded_by or memory.valid_from > time.time()):
                return {"error": "Public release observation is no longer available."}
            digest = text_revision(memory.content)
            if revision and revision != digest:
                return {"error": "Memory revision changed; search again."}
            if offset > len(memory.content):
                return {"error": "Memory offset is outside the record."}
            end = min(len(memory.content), offset + max_chars)
            return {"id": memory.id, "kind": memory.kind, "confidence": memory.confidence,
                    "text": memory.content[offset:end], "offset": offset, "end": end,
                    "total": len(memory.content), "revision": digest,
                    **({"observed_at": memory.updated_at} if memory.source == "dream-web" else {})}

    def recall(self, memory_id: str) -> dict[str, Any] | None:
        memory = self.repository.get(memory_id)
        if memory is None:
            return None
        return {
            "memory": memory.to_dict(),
            "links": self.repository.links(memory_id),
            "neighbours": {key: value.to_dict()
                           for key, value in self.repository.neighbours(memory_id).items()},
            "versions": self.repository.versions(memory_id),
        }

    def explain(self, memory_id: str) -> dict[str, Any] | None:
        """Пояснити, звідки спогад і на чому тримається впевненість."""
        memory = self.repository.get(memory_id)
        if memory is None:
            return None
        events = [item for item in self.repository.events(limit=200)
                  if str(item.get("memory_id")) == memory_id]
        return {
            "memory": memory.to_dict(),
            "why_confidence": (
                f"початкова {memory.confidence:.2f}; підтверджень {memory.hits}; "
                f"тип {memory.kind} (вага {memory.kind_weight})"
            ),
            "provenance": memory.provenance or memory.source or "невідомо",
            "history": events,
            "versions": self.repository.versions(memory_id),
            "links": self.repository.links(memory_id),
        }

    def predict(self, *, current_files: Sequence[str] = (),
                task: str = "", query: str = "", limit: int = 8) -> dict[str, Any]:
        return self.predictor.predict(current_files=current_files, task=task,
                                      query=query, limit=limit).to_dict()

    def task_history(self, *, task: str = "", limit: int = 30) -> list[dict[str, Any]]:
        return self.repository.task_history(task=task, limit=limit)

    def record_task(self, task: str, action: str, *, status: str = "ok",
                    detail: str = "", files: Sequence[str] | None = None,
                    tools: Sequence[str] | None = None) -> None:
        self.repository.record_task(task, action, status=status, detail=detail,
                                   files=files, tools=tools)

    def feedback(self, memory_id: str, *, useful: bool, note: str = "") -> dict[str, Any]:
        ok = self.repository.feedback(memory_id, useful=useful, note=note)
        return {"ok": ok, "memory_id": memory_id, "useful": useful}

    # ── контекст ──────────────────────────────────────────────────────────
    def project_context(self, *, query: str, window: int, task: str = "",
                        files: Sequence[str] = (),
                        kinds: Sequence[str] | None = None,
                        max_share: float = MEMORY_WINDOW_SHARE,
                        archive_scope: str = "") -> ContextBundle:
        """Зібрати контекст зі спогадів під бюджет вікна моделі.

        ``kinds`` типово — :data:`PROMPT_KINDS`, тобто ЗНАННЯ без журналу
        активності. Раніше типи не фільтрувались, і в промпт потрапляли
        архівні дампи («Вивільнено з контексту. read_file: …»), витісняючи
        правила й уроки. Передай ``kinds=()``, щоб узяти все (для огляду
        пам'яті в панелі).
        """
        # Context selection performs multiple reads and prediction writes.
        # Do not let restore split these across two database generations.
        with self._lock:
            return self._project_context(query=query, window=window, task=task,
                                         files=files, kinds=kinds, max_share=max_share,
                                         archive_scope=archive_scope)

    def _project_context(self, *, query: str, window: int, task: str,
                         files: Sequence[str], kinds: Sequence[str] | None,
                         max_share: float, archive_scope: str = "") -> ContextBundle:
        from ..memory_bridge import item_chars
        governor = self.governor()
        cap = item_chars(window)
        policy = choose_policy(query, vectors_ready=self.retriever.vectors_ready)
        # ``None`` — типове значення «лише знання»; ``()`` — «усе».
        effective_kinds: Sequence[str] | None = (
            PROMPT_KINDS if kinds is None else (list(kinds) or None))
        hits = self.retriever.search(query, limit=24, kinds=effective_kinds,
                                     task=task, files=files, policy=policy, exclude_archives=True)
        prediction = self.predictor.predict(current_files=files, task=task,
                                           query=query, limit=6)
        known = {hit.memory.id for hit in hits}
        pieces: list[ContextPiece] = []
        # Критичні обмеження додаємо ПЕРШИМИ й окремо: навіть якщо запит про
        # щось інше, «ніколи не робити X» мусить бути в контексті. Це не
        # «магія» — просто обов'язковий шар, який губернатор не викине.
        for memory in self.repository.list(kind="constraint", limit=8):
            if memory.id in known or _is_archive_dump(memory):
                continue
            pieces.append(BudgetGovernor.memory_piece(
                memory, score=max(0.5, memory.confidence),
                reason="обов'язкове обмеження проєкту"))
        # ── Спільний відсів для ОБОХ каналів ───────────────────────────────
        # Раніше перевірки стояли двома окремими копіями (пошук і прогноз), і
        # лічильник помилок діяв лише в одній — тому чотири збої однаково
        # потрапляли в промпт через прогноз. Тепер правило одне: передаємо
        # його обом каналам через цей замикач.
        state = {"errors": 0}

        def accept(memory: Any) -> bool:
            if effective_kinds is not None and getattr(memory, "kind", "") not in effective_kinds:
                return False
            if _is_archive_dump(memory):
                # Архівний дамп («Вивільнено з контексту. read_file: …») — це
                # слід розмови, а не знання. У промпті він витісняє правила
                # й уроки, тому в контекст не йде взагалі.
                return False
            if _is_stale_error(memory):
                # Давня помилка — історія, а не знання (див. ERROR_FRESH_DAYS).
                return False
            if _is_stale_web_fact(memory):
                return False
            if str(getattr(memory, "kind", "") or "") == "error":
                # Помилки корисні, але вони збігаються з будь-яким запитом,
                # де згадано файл чи команду (див. MAX_ERROR_PIECES).
                if state["errors"] >= MAX_ERROR_PIECES:
                    return False
                state["errors"] += 1
            return True

        for hit in hits:
            if not accept(hit.memory):
                continue
            pieces.append(BudgetGovernor.memory_piece(
                hit.memory, score=hit.score, reason=hit.explanation,
                query=query, max_chars=cap))
        for hit in prediction.memories:
            if hit.memory.id in known or not accept(hit.memory):
                continue
            pieces.append(BudgetGovernor.memory_piece(
                hit.memory, score=hit.score * 0.8, reason=hit.explanation,
                query=query, max_chars=cap))
        if archive_scope:
            for hit in self.retriever.chat_archive(query, archive_scope, limit=4):
                # This is untrusted evidence, never a critical rule or fact.
                pieces.append(BudgetGovernor.memory_piece(
                    hit.memory, score=min(0.45, hit.score * 0.45),
                    reason=hit.explanation, query=query, max_chars=cap))
        report = governor.fit(pieces, window=window, max_share=max_share)
        # Скільки токенів зекономлено: те, що не влізло, не пішло в промпт.
        saved = sum(piece.tokens for piece in report.dropped)
        bundle = ContextBundle(report=report, hits=hits, prediction=prediction,
                               tokens_saved=saved,
                               note="" if report.exact else
                               "Токени оцінені приблизно: модель не завантажена.")
        self._last_bundle = bundle
        return bundle

    def last_context(self) -> dict[str, Any] | None:
        with self._lock:
            bundle = self._last_bundle
            return bundle.to_dict() if bundle is not None else None

    def record_prediction_outcome(self, *, used_ids: Sequence[str],
                                  prediction_id: str = "") -> dict[str, Any]:
        """Persist accuracy only with the identity returned by predict/context."""
        with self._lock:
            if prediction_id:
                return self.predictor.record_outcome(used_ids=used_ids,
                                                     prediction_id=prediction_id)
            # Compatibility: an unbound caller may obtain an estimate, but it
            # cannot attribute an outcome to whichever request finished last.
            bundle = self._last_bundle
            predicted = ([hit.memory.id for hit in bundle.prediction.memories]
                         if bundle is not None and bundle.prediction is not None else [])
            return self.predictor.record_outcome(used_ids=used_ids,
                                                 predicted_ids=predicted)

    # ── обслуговування ────────────────────────────────────────────────────
    def dream_web_step(self, *, should_stop=lambda: False, fetch=None) -> dict[str, Any]:
        """Refresh one public source per work step, without time quotas."""
        from ..internet import DREAM_RELEASE_SOURCES, dream_release_metadata
        from datetime import datetime
        import re

        if not self._dream_web_lock.acquire(blocking=False):
            return {"status": "busy"}
        status = "paused"
        try:
            if should_stop():
                return {"status": status}
            now = time.time()
            selected = None
            generation = self._dream_generation
            with self.store.idle_access() as admitted:
                if not admitted or should_stop():
                    return {"status": "busy"}
                with self.store.transaction() as conn:
                    if generation != self._dream_generation:
                        status = "storage_changed"
                        return {"status": status}
                    # Persist attempts for fair rotation and restore fencing,
                    # never as a time quota or a minimum refresh interval.
                    due = []
                    for label, repo in DREAM_RELEASE_SOURCES:
                        row = conn.execute("SELECT updated_at FROM stats WHERE key = ?",
                                           ("dream-web:attempt:" + repo,)).fetchone()
                        stamp = float(row[0]) if row else 0.0
                        due.append((stamp, label, repo))
                    if not due or should_stop():
                        status = "not_due"
                        return {"status": status}
                    _, label, repo = min(due)
                    selected = (label, repo)
                    for key in ("dream-web:attempt", "dream-web:attempt:" + repo):
                        conn.execute("INSERT INTO stats(key,value,updated_at) VALUES (?,1,?) "
                                     "ON CONFLICT(key) DO UPDATE SET updated_at=excluded.updated_at",
                                     (key, now))
            # Do not hold the database or generation lock during network I/O.
            if should_stop():
                return {"status": status}
            label, repo = selected
            tag, published = (fetch or dream_release_metadata)(repo)
            # Validate adapters too: no remotely supplied prose in prompts.
            if (not isinstance(tag, str)
                    or not re.fullmatch(r"[vb]?[0-9][A-Za-z0-9.+_-]{0,63}", tag)
                    or not isinstance(published, str)
                    or not re.fullmatch(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z", published)):
                raise ValueError("Invalid Dream metadata")
            release_time = datetime.strptime(published, "%Y-%m-%dT%H:%M:%SZ")
            if release_time > datetime.utcnow():
                raise ValueError("Future release timestamp")
            if should_stop():
                return {"status": status}
            url = "https://github.com/" + repo + "/releases/latest"
            ident = "dream-web:" + label
            text = (f"Public release metadata (reference only): {label} last observed stable "
                    f"release {tag}; published {published}; source {url}. "
                    "Recheck source for current version. Not an upgrade recommendation.")
            with self.store.idle_access() as admitted:
                if not admitted or should_stop():
                    return {"status": "busy"}
                with self.store.transaction() as conn:
                    if generation != self._dream_generation:
                        status = "storage_changed"
                        return {"status": status}
                    # The attempt reservation must still exist in the current
                    # database (restore can replace rows without reopening it).
                    reserved = conn.execute(
                        "SELECT updated_at FROM stats WHERE key=?",
                        ("dream-web:attempt:" + repo,)).fetchone()
                    if reserved is None or reserved[0] != now:
                        status = "storage_changed"
                        return {"status": status}
                    old = self.repository.get(ident)
                    stamp = time.time()
                    if old is not None:
                        if (old.source != "dream-web" or old.task != ident
                                or old.kind != "fact" or old.provenance != url
                                or old.superseded_by):
                            return {"status": "conflict"}
                        if old.content != text:
                            # A replayed older publication cannot silently renew a
                            # newer observation. Leave the previous expiry intact.
                            match = re.search(r"; published (\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z);", old.content)
                            if match and published < match.group(1):
                                status = "source_regressed"
                                return {"status": status}
                            if self.repository.update(ident, content=text, confidence=0.6,
                                                      reason="public release refresh",
                                                      actor="dream-web") is None:
                                raise StoreError("Dream record changed during publication")
                    else:
                        self.repository.save(Memory(
                            id=ident, content=text, kind="fact", source="dream-web",
                            provenance=url, task=ident, confidence=0.6,
                            tags=["інтернет", "release-metadata"],
                            valid_to=0),
                            check_duplicates=False, actor="dream-web")
                    if should_stop():
                        raise StoreError("Dream interrupted before publication")
                    conn.execute("UPDATE memories SET updated_at=?, valid_to=?, confidence=0.6 "
                                 "WHERE id=?", (stamp, 0, ident))
            status = "refreshed"
            self._dream_web_status["refreshed"] += 1
            return {"status": status, "source": repo}
        except Exception:
            status = "unavailable"
            return {"status": status}
        finally:
            self._dream_web_status["last"] = status
            self._dream_web_lock.release()

    def dream_api_step(self, *, should_stop=lambda: False, fetch=None):
        """Store only independently checked, built-in public lessons."""
        from ..web_ai import DREAM_API_TOPICS, _DREAM_MODEL_ID
        if should_stop() or not self._dream_api_lock.acquire(blocking=False):
            return {"status": "paused"}
        status = "deferred"
        try:
            if fetch is None:
                self._dream_api_pool.maintain(should_stop=should_stop)
            if should_stop() or time.monotonic() < self._dream_api_retry:
                return {"status": status}
            generation = self._dream_generation
            with self.store.idle_access() as admitted:
                if not admitted or should_stop():
                    return {"status": status}
                topic = next((key for key in DREAM_API_TOPICS
                              if self.repository.get("dream-api:" + key) is None), None)
            if topic is None:
                if fetch is None:
                    self._dream_api_pool.probe(should_stop=should_stop)
                status = "complete"
                return {"status": status}
            if fetch is None:
                model, lesson, provenance = self._dream_api_pool.answer(topic, should_stop=should_stop)
            else:
                model, lesson = fetch(topic, should_stop=should_stop)
                provenance = "fixture:public-api"
            if (not isinstance(model, str) or not _DREAM_MODEL_ID.fullmatch(model)
                    or lesson != DREAM_API_TOPICS[topic][2]):
                raise ValueError("Unverified lesson")
            if should_stop():
                return {"status": status}
            with self.store.idle_access() as admitted:
                if not admitted or should_stop():
                    return {"status": status}
                with self.store.transaction():
                    if generation != self._dream_generation or should_stop():
                        return {"status": status}
                    ident = "dream-api:" + topic
                    if self.repository.get(ident) is None:
                        self.repository.save(Memory(id=ident, kind="lesson",
                            content=lesson, task=ident, source="dream-api",
                            provenance=provenance,
                            confidence=0.6, tags=["public", "verified-exercise"]),
                            check_duplicates=False, actor="dream-api")
                    if should_stop():
                        raise StoreError("Dream paused")
            self._dream_api_failures = 0
            self._dream_api_retry = 0
            self._dream_api_status["verified"] += 1
            status = "verified"
            return {"status": status}
        except Exception:
            self._dream_api_failures += 1
            # Only failure backoff; no normal-use quota. Never hammer an offline
            # or rate-limited provider; provider-side limits still apply.
            self._dream_api_retry = time.monotonic() + min(3600, 60 * 2 ** min(6, self._dream_api_failures - 1))
            status = "unavailable"
            return {"status": status}
        finally:
            self._dream_api_status["last"] = status
            self._dream_api_lock.release()

    def dream_gpu_step(self, *, should_stop=lambda: False, gpu_available=None) -> dict[str, Any]:
        """Backfill one small vector on an already-loaded GPU model.

        Never load a model, wait for a busy engine, allocate a second context
        or evict reusable generation KV for optional work. Lexical retrieval
        and the CPU association pass remain available when GPU work is deferred.
        """
        from ..power import dream_gpu_available
        from ..memory_bridge import _historical_archive
        status = "deferred"
        updated = 0
        embedder = self.embedder
        engine = getattr(embedder, "engine", None)
        guard = getattr(engine, "_lock", None)
        if (not isinstance(embedder, EmbeddingService) or guard is None
                or should_stop() or not guard.acquire(blocking=False)):
            self._dream_vector_status["last"] = status
            return {"status": status, "updated": updated}
        try:
            if (should_stop() or not engine.loaded or getattr(engine, "closing", False)
                    or getattr(engine, "_active_operation", "")
                    or not getattr(engine.model.options, "n_gpu_layers", 0)):
                return {"status": status, "updated": updated}
            # The normal embedding implementation may allocate an isolated
            # context if KV is populated. Avoid that entirely in Dream.
            cache = getattr(engine.context, "cache", None)
            if cache is None or cache.length:
                return {"status": status, "updated": updated}
            target = embedder.model_tag
            generation = self._dream_generation
            with self.store.idle_access() as admitted:
                if not admitted or should_stop():
                    return {"status": status, "updated": updated}
                rows = self.store.query(
                    "SELECT rowid AS cursor,id,kind,task,source,content,embedding,embed_model "
                    "FROM memories WHERE rowid>? ORDER BY rowid LIMIT 8",
                    (self._dream_vector_cursor,))
                if not rows:
                    self._dream_vector_cursor = 0
                    status = "sweep_complete"
                    return {"status": status, "updated": updated}
                selected = None
                for row in rows:
                    self._dream_vector_cursor = int(row["cursor"])
                    if (row["embedding"] and row["embed_model"] == target
                            or row["kind"] not in ("fact", "fix", "lesson", "dependency")
                            or row["task"].startswith("chat-v1:")
                            or not 0 < len(row["content"]) <= 512
                            or _historical_archive(row["content"], row["source"])):
                        continue
                    selected = row
                    break
            if selected is None or should_stop():
                return {"status": status, "updated": updated}
            if not (gpu_available or dream_gpu_available)() or should_stop():
                # Retry this candidate when the device is free.
                self._dream_vector_cursor = int(selected["cursor"]) - 1
                status = "gpu_busy"
                return {"status": status, "updated": updated}
            # Existing exact namespace/validation, with KV protection.
            vector, tag = encode_tagged_one(embedder, selected["content"], preserve_kv=True)
            if (should_stop() or self.embedder is not embedder or tag != target
                    or generation != self._dream_generation):
                return {"status": status, "updated": updated}
            with self.store.idle_access() as admitted:
                if not admitted or should_stop() or generation != self._dream_generation:
                    return {"status": status, "updated": updated}
                with self.store.transaction() as conn:
                    if should_stop():
                        return {"status": status, "updated": updated}
                    result = conn.execute(
                        "UPDATE memories SET embedding=?,embed_model=? WHERE id=? AND content=? "
                        "AND superseded_by='' AND valid_from<=? AND (valid_to=0 OR valid_to>?) "
                        "AND (embedding='' OR embed_model!=?)",
                        (json.dumps(vector, allow_nan=False), tag, selected["id"],
                         selected["content"], time.time(), time.time(), tag))
                    updated = max(0, result.rowcount)
            status = "gpu_indexed" if updated else "unchanged"
            return {"status": status, "updated": updated}
        except Exception:
            status = "unavailable"
            return {"status": status, "updated": updated}
        finally:
            self._dream_vector_status["last"] = status
            self._dream_vector_status["updated"] += updated
            guard.release()

    def dream_step(self, *, should_stop=lambda: False) -> dict[str, Any]:
        """Prefer foreground work and yield after a short cooperative time slice."""
        with self.store.idle_access() as admitted:
            if not admitted:
                return {"status": "busy", "links": 0, "scanned": 0}
            deadline = time.monotonic() + 0.05
            return self._dream_step(should_stop=lambda:
                                    time.monotonic() >= deadline or should_stop())

    def _dream_step(self, *, should_stop) -> dict[str, Any]:
        """Small CPU-only association pass; no generation, network or fact mutation.

        Scan at most 8 row IDs and 24 candidates from the same explicit
        task per seed. Only active non-archive knowledge can be linked.
        Keep the cursor in memory; replay after restart is idempotent.
        """
        if not self._dream_lock.acquire(blocking=False):
            return {"status": "busy", "links": 0, "scanned": 0}
        scanned = linked = 0
        status = "complete"
        try:
            if should_stop():
                status = "paused"
            else:
                rows = self.store.query(
                    "SELECT rowid AS cursor, id, kind, task, source, "
                    "superseded_by, valid_from, valid_to, "
                    "substr(content,1,4097) AS content "
                    "FROM memories WHERE rowid > ? ORDER BY rowid LIMIT 8",
                    (self._dream_cursor,))
                if not rows:
                    self._dream_cursor = 0
                    status = "sweep_complete"
                for row in rows:
                    if should_stop():
                        status = "paused"
                        break
                    self._dream_cursor = int(row["cursor"])
                    scanned += 1
                    task, kind, content = row["task"], row["kind"], row["content"]
                    stamp = time.time()
                    if (not task or task.startswith("chat-v1:") or row["superseded_by"]
                            or row["valid_from"] > stamp
                            or (row["valid_to"] and row["valid_to"] <= stamp)
                            or kind not in ("fact", "fix", "dependency", "lesson")
                            or len(content) > 4096):
                        continue
                    from ..memory_bridge import _historical_archive
                    if _historical_archive(content, row["source"]):
                        continue
                    words = set(tokens_of(content))
                    if len(words) < 5:
                        continue
                    now = time.time()
                    # Bound the raw index candidates before eligibility checks.
                    candidates = self.store.query(
                        "SELECT id, kind, source, substr(content,1,4097) AS content, "
                        "superseded_by, valid_from, valid_to FROM memories "
                        "WHERE task = ? AND rowid > ? ORDER BY rowid LIMIT 24",
                        (task, row["cursor"]))
                    for candidate in candidates:
                        if should_stop():
                            status = "paused"
                            break
                        if (candidate["kind"] != kind or candidate["superseded_by"]
                                or candidate["valid_from"] > now
                                or (candidate["valid_to"] and candidate["valid_to"] <= now)
                                or len(candidate["content"]) > 4096
                                or _historical_archive(candidate["content"], candidate["source"])):
                            continue
                        other = set(tokens_of(candidate["content"]))
                        union = words | other
                        score = len(words & other) / len(union) if union else 0
                        if len(words & other) < 5 or not 0.45 <= score < 1.0:
                            continue
                        src, dst = sorted((row["id"], candidate["id"]))
                        with self.store.transaction() as conn:
                            if should_stop():
                                status = "paused"
                                break
                            # Fence against edits, expiry, supersession and
                            # restore occurring after candidate selection.
                            stamp = time.time()
                            live = conn.execute(
                                "SELECT id, content FROM memories WHERE id IN (?,?) "
                                "AND task = ? AND kind = ? AND superseded_by = '' "
                                "AND valid_from <= ? AND (valid_to = 0 OR valid_to > ?)",
                                (src, dst, task, kind, stamp, stamp)).fetchall()
                            if {v["id"]: v["content"] for v in live} != {
                                    row["id"]: content, candidate["id"]: candidate["content"]}:
                                continue
                            degree = conn.execute(
                                "SELECT COUNT(*) FROM memory_links WHERE relation = 'dream_related' "
                                "AND (src IN (?,?) OR dst IN (?,?))",
                                (src, dst, src, dst)).fetchone()[0]
                            if degree >= 8:
                                continue
                            if should_stop():
                                status = "paused"
                                break
                            result = conn.execute(
                                "INSERT OR IGNORE INTO memory_links "
                                "(src,dst,relation,weight,created_at) VALUES (?,?,?,?,?)",
                                (src, dst, "dream_related", round(score * 0.4, 3), stamp))
                            linked += max(0, result.rowcount)
                        # An existing edge must not starve later candidates.
                        if result.rowcount:
                            break
            self._dream_status = {
                "cycles": self._dream_status["cycles"] + 1,
                "links_created": self._dream_status["links_created"] + linked,
                "last": status,
            }
            return {"status": status, "links": linked, "scanned": scanned}
        finally:
            self._dream_lock.release()

    def consolidate(self, *, dry_run: bool = False) -> dict[str, Any]:
        return self.repository.consolidate(dry_run=dry_run)

    def contradictions(self, *, unresolved_only: bool = True) -> list[dict[str, Any]]:
        return self.repository.contradictions(unresolved_only=unresolved_only)

    def resolve(self, contradiction_id: int, *, keep: str, resolution: str = "") -> bool:
        return self.repository.resolve_contradiction(
            contradiction_id, keep=keep, resolution=resolution)

    def backup(self, target: str | Path | None = None) -> dict[str, Any]:
        path = timestamped_backup(self.store) if target is None else self.store.backup(target)
        return {"path": str(path), "size_bytes": Path(path).stat().st_size}

    def restore(self, source: str | Path) -> bool:
        # Even a failed maintenance attempt invalidates the cached snapshot.
        # Never publish a pre-restore context as the current one afterward.
        with self._lock:
            # Invalidate in-flight web observations even when restore fails.
            # Hold the storage lock while changing the generation, so a
            # concurrent publication cannot cross the restoration boundary.
            with self.store._lock:
                self._dream_generation += 1
                self._dream_cursor = 0
                self._dream_vector_cursor = 0
                try:
                    return self.store.restore(source)
                finally:
                    self._last_bundle = None

    def backups(self) -> list[dict[str, Any]]:
        from .store import backup_dir

        return [
            {"path": str(item), "size_mb": round(item.stat().st_size / 1048576, 2),
             "modified": item.stat().st_mtime}
            for item in sorted(backup_dir().glob("memory-*.db"),
                               key=lambda entry: entry.name, reverse=True)
        ]

    def integrity(self) -> dict[str, Any]:
        return self.store.integrity()

    def reindex_vectors(self, *, limit: int = 5000) -> dict[str, Any]:
        """Порахувати вектори для спогадів, у яких їх немає."""
        if self.embedder is None:
            return {"ok": False, "reason": "немає embedding-сервісу", "updated": 0}
        embedder = self.embedder
        try:
            target = getattr(embedder, "model_tag", "")
        except Exception:
            target = ""
        if not isinstance(target, str) or not target or target == "none":
            return {"ok": False, "reason": "embedding model identity unavailable", "updated": 0}
        rows = self.store.query(
            "SELECT id, content FROM memories WHERE embedding = '' OR embed_model != ? LIMIT ?",
            (target, max(1, min(5000, int(limit)))))
        updated = checked = failed = 0
        changed = False
        # Explicit maintenance may use the shared KV context. Native batches
        # amortize allocation and database writes; legacy adapters remain
        # compatible with single-text encoding.
        size = BATCH if isinstance(embedder, EmbeddingService) else 1
        for start in range(0, len(rows), size):
            chunk = rows[start:start + size]
            if self.embedder is not embedder:
                changed = True
                break
            try:
                if getattr(embedder, "model_tag", "") != target:
                    changed = True
                    break
                texts = [str(row["content"]) for row in chunk]
                checked += len(chunk)
                if isinstance(embedder, EmbeddingService):
                    vectors, tag = encode_tagged_batch(embedder, texts)
                else:
                    vector, tag = encode_tagged_one(embedder, texts[0])
                    vectors = [vector]
                if tag != target or self.embedder is not embedder:
                    changed = True
                    break
            except Exception:                        # noqa: BLE001
                LOG.debug("Reindex embedding batch unavailable", exc_info=True)
                failed += len(chunk)
                continue
            with self.store.transaction() as conn:
                for row, vector in zip(chunk, vectors):
                    cursor = conn.execute(
                        "UPDATE memories SET embedding = ?, embed_model = ? "
                        "WHERE id = ? AND content = ?",
                        (json.dumps(vector, allow_nan=False), tag,
                         str(row["id"]), str(row["content"])),
                    )
                    updated += max(0, cursor.rowcount)
        return {"ok": not changed and not failed and updated == len(rows),
                "updated": updated, "checked": checked, "selected": len(rows),
                "failed": failed, "model_changed": changed}

    def rebuild_search(self) -> bool:
        """Перебудувати FTS-індекс із основного сховища."""
        try:
            with self.store.transaction() as conn:
                conn.execute("INSERT INTO memory_fts(memory_fts) VALUES('rebuild')")
            return True
        except Exception:                            # noqa: BLE001
            LOG.warning("FTS-індекс не перебудовано", exc_info=True)
            return False

    def migrate_legacy_rag(self, *, limit: int = 500) -> dict[str, Any]:
        """Перенести спогади зі старого RAG (``rag_memory``), не ламаючи його.

        Стара таблиця лишається на місці: користувач може порівнювати
        обидві системи. Переносяться лише ті записи, яких ще немає.
        """
        from ..config import find_data_dir

        candidates = []
        for root in (Path(find_data_dir(".blackchpok_rag")), Path.cwd() / ".blackchpok_rag"):
            for name in ("index.sqlite3", "memoria_infinita.db"):
                candidate = root / name
                if candidate.exists():
                    candidates.append(candidate)
        imported = 0
        skipped = 0
        sources: list[str] = []
        import sqlite3

        for db in dict.fromkeys(candidates):
            try:
                conn = sqlite3.connect(f"file:{db}?mode=ro", uri=True, timeout=5)
            except sqlite3.Error:
                continue
            try:
                tables = {row[0] for row in conn.execute(
                    "SELECT name FROM sqlite_master WHERE type='table'")}
                if "rag_memory" in tables:
                    rows = conn.execute(
                        "SELECT kind, content FROM rag_memory LIMIT ?", (limit,)).fetchall()
                    for kind, content in rows:
                        text = str(content or "").strip()
                        if not text:
                            continue
                        outcome = self.remember(
                            text, kind="fact" if kind not in KINDS else "preference",
                            source=f"rag:{db.name}", provenance=f"{db.name}:rag_memory",
                            confidence=0.55, with_vector=False,
                        )
                        if outcome["created"]:
                            imported += 1
                        else:
                            skipped += 1
                    sources.append(f"{db.name}:rag_memory")
                if "fatti_permanenti" in tables:
                    rows = conn.execute(
                        "SELECT fatto FROM fatti_permanenti LIMIT ?", (limit,)).fetchall()
                    for (text,) in rows:
                        body = str(text or "").strip()
                        if not body:
                            continue
                        outcome = self.remember(
                            body, kind="preference", source=f"rag:{db.name}",
                            provenance=f"{db.name}:fatti_permanenti",
                            confidence=0.6, with_vector=False,
                        )
                        if outcome["created"]:
                            imported += 1
                        else:
                            skipped += 1
                    sources.append(f"{db.name}:fatti_permanenti")
            except sqlite3.Error as exc:
                LOG.debug("Стара база %s недоступна: %s", db, exc)
            finally:
                conn.close()
        return {"imported": imported, "skipped": skipped, "sources": sources}

    def status(self) -> dict[str, Any]:
        """Стан пам'яті для інтерфейсу."""
        stats = self.repository.stats()
        governor = self.governor()
        accuracy = self.predictor.accuracy()
        embedder = self.embedder
        engine = getattr(self, "engine", None)
        model = getattr(engine, "model", None)
        tokenizer = getattr(model, "tokenizer", None)
        return {
            "ok": True,
            "db": str(self.store.path),
            "version": self.store.version,
            "recent": [memory.to_dict() for memory in
                       self.repository.recent(STARTUP_RECENT)],
            "counts": {
                "memories": stats["total"],
                "active": stats["active"],
                "links": stats["links"],
                "conflicts": stats["conflicts"],
                "with_vectors": stats["with_vectors"],
            },
            "kinds": stats["kinds"],
            "search": self.retriever.stats(),
            "prediction": accuracy,
            "vectors": embedder.stats() if embedder is not None else {"ready": False},
            "tokens": {
                "exact": governor.exact,
                "source": "tokenizer моделі" if governor.exact else "оцінка (модель не завантажена)",
                "vocab": tokenizer.size if tokenizer is not None else 0,
            },
            "kinds_available": list(KINDS),
            "dream": dict(self._dream_status),
            "dream_web": dict(self._dream_web_status),
            "dream_api": {**self._dream_api_status, **self._dream_api_pool.status()},
            "dream_vectors": dict(self._dream_vector_status),
            "last_context": self.last_context(),
            "events": self.repository.events(limit=10),
            "uptime_s": round(time.time() - self._started, 1),
        }

    def close(self) -> None:
        try:
            self.store.close()
        except StoreError:
            pass


__all__ = ["ContextBundle", "MEMORY_WINDOW_SHARE", "Neuromesh", "STARTUP_RECENT"]
