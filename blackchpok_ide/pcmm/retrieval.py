# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-04/05 QA-01 exact embedding model filter and malformed vector handling.
# Pass 112: current-validity retrieval, bounded lexical candidates and exact file membership.
# Pass 113: bounded paged semantic scan, revision checks and graph candidate budget.
# Pass 114: correlate measured prediction outcomes by persisted row identity and nonce.
# Remaining: end-to-end caller instrumentation, approximate retrieval quality and large-store benchmarks.
"""Гібридний пошук по пам'яті: лексемний + векторний + граф + час.

Чому не «просто BM25» і не «просто косинус»:

* BM25 добре ловить збіг імен і шляхів (``agent_tools.read_file``), але
  провалюється на перефразуваннях;
* вектори ловлять зміст, але для точного імені інколи промахуються;
* граф дає те, чого немає в тексті: «це виправлення пов'язане з тією
  помилкою»;
* час важливий, бо застаріле рішення не має переважати свіже.

Тому оцінка — зважена сума, а ваги й набір каналів обирає
:class:`AdaptivePolicy` залежно від запиту. Це і є «адаптивна політика
пошуку»: не ганяємо всі механізми щоразу.

Усі ваги й формули — звичайні, відомі (BM25, косинус, RRF, часовий спад).
Власного «алгоритму» тут немає й не заявляється.
"""

from __future__ import annotations

import hashlib
import heapq
import json
import logging
import math
import re
import sqlite3
import time
import uuid
from dataclasses import dataclass, field
from typing import Any, Iterable, Sequence

from ..native.embeddings import encode_tagged_one, _valid_vector
from .models import KIND_WEIGHT, Memory, tokens_of
from .repository import ARCHIVE_PREFIX, MemoryRepository
from ..memory_bridge import _historical_archive


def _archive_record(memory):
    return memory.task.startswith("chat-v1:") or _historical_archive(memory.content, memory.source)


def _knowledge_filter(alias=""):
    # Canonical archives are excluded before bounded candidate selection.
    # Python checks legacy variants again before graph expansion and output.
    return (
        f" AND substr({alias}task,1,8) != 'chat-v1:'"
        f" AND substr({alias}content,1,?) != ?"
        f" AND substr({alias}content,1,?) != ?"
        f" AND {alias}source NOT IN (?,?)",
        (len(ARCHIVE_PREFIX), ARCHIVE_PREFIX,
         len("Хід розмови."), "Хід розмови.",
         "Контекст: вивільнено з вікна", "Контекст: хід завершено")
    )

LOG = logging.getLogger("blackchpok.pcmm.retrieval")

#: Ваги каналів за замовчуванням (сума = 1.0).
BASE_WEIGHTS = {
    "lexical": 0.34,
    "semantic": 0.34,
    "graph": 0.12,
    "temporal": 0.10,
    "confidence": 0.10,
}

#: Скільки кандидатів бере кожен канал.
CHANNEL_LIMIT = 60
LEXICAL_PAGE = 32
LEXICAL_SCAN_LIMIT = 4000
SEMANTIC_PAGE = 8
SEMANTIC_SCAN_LIMIT = 5000
SEMANTIC_BYTE_BUDGET = 64 * 1024 * 1024
MAX_VECTOR_BYTES = 4_000_000
#: Стала часового спаду: за 30 днів вага падає приблизно вдвічі.
TIME_HALF_LIFE_DAYS = 30.0

_QUOTED = re.compile(r'"([^"]+)"')
_IDENTIFIER = re.compile(r"[A-Za-z_][A-Za-z0-9_.]{2,}|[\w\-/]+\.(?:py|js|ts|go|rs|java|cs|json|md)")


@dataclass
class SearchPolicy:
    """Які канали вмикати для цього запиту."""

    lexical: bool = True
    semantic: bool = True
    graph: bool = True
    temporal: bool = True
    weights: dict[str, float] = field(default_factory=lambda: dict(BASE_WEIGHTS))
    reason: str = ""
    limit: int = 12

    def describe(self) -> str:
        active = [name for name in ("lexical", "semantic", "graph", "temporal")
                  if getattr(self, name)]
        return f"{'+'.join(active) or 'lexical'} ({self.reason})"


def choose_policy(query: str, *, vectors_ready: bool, limit: int = 12) -> SearchPolicy:
    """Обрати канали пошуку під конкретний запит.

    Правила свідомо прості й передбачувані:

    * точний ідентифікатор (ім'я функції, шлях) → лексемний пошук;
    * довгий описовий запит → додаємо семантику;
    * немає векторів → семантика вимикається (а не «працює на нулях»);
    * короткий запит із кількох слів → граф і час майже не потрібні.
    """
    text = (query or "").strip()
    words = tokens_of(text)
    policy = SearchPolicy(limit=limit)
    policy.semantic = vectors_ready
    has_identifier = bool(_IDENTIFIER.search(text)) or bool(_QUOTED.search(text))
    if not vectors_ready:
        policy.weights["lexical"] += policy.weights["semantic"]
        policy.weights["semantic"] = 0.0
        policy.reason = "немає векторів — лише лексемний пошук"
    elif has_identifier:
        policy.weights["lexical"] = 0.52
        policy.weights["semantic"] = 0.24
        policy.weights["graph"] = 0.10
        policy.weights["temporal"] = 0.06
        policy.weights["confidence"] = 0.08
        policy.reason = "точний ідентифікатор"
    elif len(words) >= 6:
        policy.weights["lexical"] = 0.24
        policy.weights["semantic"] = 0.46
        policy.weights["graph"] = 0.12
        policy.weights["temporal"] = 0.08
        policy.weights["confidence"] = 0.10
        policy.reason = "описовий запит"
    else:
        policy.reason = "короткий запит"
    if len(words) <= 2:
        policy.graph = False
        policy.temporal = False
        freed = policy.weights["graph"] + policy.weights["temporal"]
        if policy.semantic:
            policy.weights["lexical"] += freed * 0.5
            policy.weights["semantic"] += freed * 0.5
        else:
            policy.weights["lexical"] += freed
        policy.weights["graph"] = 0.0
        policy.weights["temporal"] = 0.0
    return policy


@dataclass
class Hit:
    """Один знайдений спогад із поясненням, чому він у списку."""

    memory: Memory
    score: float = 0.0
    channels: dict[str, float] = field(default_factory=dict)
    explanation: str = ""

    def to_dict(self) -> dict[str, Any]:
        return {
            "memory": self.memory.to_dict(),
            "score": round(self.score, 4),
            "channels": {key: round(value, 4) for key, value in self.channels.items()},
            "explanation": self.explanation,
        }


class Retriever:
    """Гібридний пошук по пам'яті з поясненням оцінки."""

    def __init__(self, repository: MemoryRepository,
                 embedder: Any | None = None) -> None:
        self.repository = repository
        self.embedder = embedder
        self.store = repository.store
        self._stats = {
            "searches": 0, "hits_served": 0, "semantic_used": 0,
            "lexical_used": 0, "cache_hit": 0,
        }

    # ── публічне ──────────────────────────────────────────────────────────
    @property
    def vectors_ready(self) -> bool:
        """Чи є хоч один вектор у базі (без нього семантика не вмикається)."""
        if self.embedder is None:
            return False
        try:
            tag = getattr(self.embedder, "model_tag", "")
        except Exception:
            return False
        if not isinstance(tag, str) or not tag or tag == "none":
            return False
        stamp = time.time()
        row = self.store.one(
            "SELECT 1 FROM memories WHERE embedding != '' AND embed_model = ? "
            "AND superseded_by = '' AND valid_from <= ? AND (valid_to = 0 OR valid_to > ?) LIMIT 1",
            (tag, stamp, stamp))
        return row is not None

    def search(self, query: str, *, limit: int = 12, kinds: Sequence[str] | None = None,
               task: str = "", files: Sequence[str] | None = None,
               policy: SearchPolicy | None = None,
               activate: bool = True, exclude_archives: bool = False) -> list[Hit]:
        """Знайти релевантні спогади."""
        self._stats["searches"] += 1
        text = (query or "").strip()
        if not text:
            return []
        limit = max(1, min(500, int(limit)))
        chosen = policy or choose_policy(text, vectors_ready=self.vectors_ready,
                                         limit=limit)
        candidates: dict[str, dict[str, float]] = {}
        memories: dict[str, Memory] = {}

        scope = {"exclude_archives": True} if exclude_archives else {}
        if chosen.lexical:
            self._stats["lexical_used"] += 1
            self._lexical(text, kinds, candidates, memories, **scope)
        if chosen.semantic and self.embedder is not None:
            self._stats["semantic_used"] += 1
            self._semantic(text, kinds, candidates, memories, **scope)
        if exclude_archives:
            for identifier in list(memories):
                if _archive_record(memories[identifier]):
                    memories.pop(identifier)
                    candidates.pop(identifier, None)
        if chosen.graph:
            self._graph(candidates, memories)
        if files:
            self._by_files(files, candidates, memories)

        if not candidates:
            return []
        ranked: list[Hit] = []
        now = time.time()
        for identifier, channels in candidates.items():
            memory = memories.get(identifier)
            if memory is None or not memory.is_active:
                continue
            if kinds and memory.kind not in kinds:
                continue
            if exclude_archives and _archive_record(memory):
                continue
            foreign_task = bool(task and memory.task and memory.task != task)
            channels["temporal"] = self._temporal(memory, now) if chosen.temporal else 0.0
            channels["confidence"] = memory.confidence
            channels["kind"] = min(1.0, memory.kind_weight - 0.7) * 2.0
            total = 0.0
            for name, weight in chosen.weights.items():
                total += weight * channels.get(name, 0.0)
            total += 0.05 * channels.get("kind", 0.0)
            total += 0.08 * channels.get("task", 0.0)
            if foreign_task:
                total *= 0.6
            hit = Hit(memory=memory, score=total, channels=dict(channels))
            hit.explanation = self._explain(hit, chosen)
            ranked.append(hit)
        ranked.sort(key=lambda item: item.score, reverse=True)
        top = ranked[:max(1, limit)]
        if top:
            self._stats["hits_served"] += len(top)
        if activate:
            for hit in top:
                self.repository.touch(hit.memory.id)
        return top

    # ── канали ────────────────────────────────────────────────────────────
    def _lexical(self, query: str, kinds: Sequence[str] | None,
                 candidates: dict[str, dict[str, float]],
                 memories: dict[str, Memory], *, archive_scope: str = "",
                 exclude_archives: bool = False) -> None:
        """BM25 через FTS5; у разі відсутності — підрахунок збігів."""
        terms = [term for term in tokens_of(query)][:24]
        if not terms:
            return
        # FTS5 не має стемера, тому словоформи не збігаються: «небезпека» не
        # знаходить «небезпечний». Дві стандартні можливості FTS5 це лікують
        # частково: префіксний запит (``term*``) і скорочена основа. Друге —
        # свідомо груба евристика для слов'янських мов (відкидаємо до двох
        # останніх літер), і вона не прикидається лематизацією.
        parts: list[str] = []
        for term in terms:
            parts.append(f'"{term}"')
            if len(term) >= 4:
                parts.append(f'"{term}"*')
            if len(term) >= 7:
                stem = term[:-2]
                parts.append(f'"{stem}"*')
        fts_query = " OR ".join(parts)
        rows: list[sqlite3.Row] = []
        stamp = time.time()
        filters = " AND m.kind IN (" + ",".join("?" for _ in kinds) + ")" if kinds else ""
        args = list(kinds or ())
        if archive_scope:
            filters += " AND m.task = ? AND substr(m.content,1,?) = ?"
            prefix = ARCHIVE_PREFIX + ". "
            args.extend((archive_scope, len(prefix), prefix))
        elif exclude_archives:
            clause, params = _knowledge_filter("m.")
            filters += clause
            args.extend(params)
        try:
            rows = self.store.query(
                """
                SELECT m.*, bm25(memory_fts) AS rank_score
                FROM memory_fts JOIN memories m ON m.rowid = memory_fts.rowid
                WHERE memory_fts MATCH ? AND m.superseded_by = ''
                AND m.valid_from <= ? AND (m.valid_to = 0 OR m.valid_to > ?)
                """ + filters + " ORDER BY rank_score, m.id LIMIT ?",
                (fts_query, stamp, stamp, *args, CHANNEL_LIMIT),
            )
        except sqlite3.Error as exc:
            LOG.debug("FTS-пошук не вдався (%s) — беру підрахунок збігів", exc)
        if not rows:
            options = ({"archive_scope": archive_scope} if archive_scope else
                       {"exclude_archives": True} if exclude_archives else {})
            rows = self._lexical_fallback(terms, kinds, **options)
        if not rows:
            return
        # BM25 у SQLite від'ємний і менший = кращий — нормалізуємо в 0..1.
        scores = []
        for row in rows:
            raw = float(row["rank_score"]) if "rank_score" in row.keys() else 0.0
            scores.append(-raw)
        best = max(scores) if scores else 1.0
        worst = min(scores) if scores else 0.0
        span = max(best - worst, 1e-9)
        for row, score in zip(rows, scores):
            memory = Memory.from_row(row)
            memories[memory.id] = memory
            value = 1.0 if best == worst else (score - worst) / span
            candidates.setdefault(memory.id, {})["lexical"] = value

    def chat_archive(self, query: str, scope: str, *, limit: int = 4) -> list[Hit]:
        """Exact chat owner before candidate ranking; no graph or vector expansion."""
        if not isinstance(scope, str) or not re.fullmatch(r"chat-v1:[0-9a-f]{64}", scope):
            return []
        candidates, memories = {}, {}
        self._lexical(query[:4096], ("task",), candidates, memories, archive_scope=scope)
        hits = [Hit(memory=memory, score=candidates[identifier]["lexical"],
                    channels=dict(candidates[identifier]), explanation="same-chat historical reference")
                for identifier, memory in memories.items()
                if memory.is_active and memory.kind == "task" and memory.task == scope
                and memory.content.startswith(ARCHIVE_PREFIX + ". ")]
        hits.sort(key=lambda hit: (hit.score, hit.memory.updated_at, hit.memory.id), reverse=True)
        return hits[:max(1, min(8, int(limit)))]

    def _lexical_fallback(self, terms: list[str],
                          kinds: Sequence[str] | None = None, *,
                          archive_scope: str = "", exclude_archives: bool = False) -> list[sqlite3.Row]:
        stamp = time.time()
        filters = " AND kind IN (" + ",".join("?" for _ in kinds) + ")" if kinds else ""
        args = list(kinds or ())
        if archive_scope:
            prefix = ARCHIVE_PREFIX + ". "
            filters += " AND task = ? AND substr(content,1,?) = ?"
            args.extend((archive_scope, len(prefix), prefix))
        elif exclude_archives:
            clause, params = _knowledge_filter()
            filters += clause
            args.extend(params)
        # Fetch only searchable fields in bounded pages; hydrate complete
        # records (including vectors) only for the best candidates.
        base = ("SELECT id, updated_at, content_hash, content, summary, tags "
                "FROM memories WHERE superseded_by = '' "
                "AND valid_from <= ? AND (valid_to = 0 OR valid_to > ?)" + filters)
        params = (stamp, stamp, *args)
        heap = []
        scanned = 0
        cursor = None
        while scanned < LEXICAL_SCAN_LIMIT:
            clause = "" if cursor is None else (
                " AND (updated_at < ? OR (updated_at = ? AND id > ?))")
            paging = () if cursor is None else (cursor[0], cursor[0], cursor[1])
            rows = self.store.query(base + clause + " ORDER BY updated_at DESC, id LIMIT ?",
                                    (*params, *paging, min(LEXICAL_PAGE, LEXICAL_SCAN_LIMIT - scanned)))
            if not rows:
                break
            for row in rows:
                scanned += 1
                cursor = (row["updated_at"], row["id"])
                haystack = f"{row['content']} {row['summary']} {row['tags']}".lower()
                hits = sum(haystack.count(term) for term in terms)
                if hits:
                    entry = (hits, -scanned, row["id"], row["updated_at"], row["content_hash"])
                    if len(heap) < CHANNEL_LIMIT:
                        heapq.heappush(heap, entry)
                    elif entry > heap[0]:
                        heapq.heapreplace(heap, entry)
        out = []
        for hits, _, identifier, updated, digest in sorted(heap, reverse=True):
            row = self.store.one(
                "SELECT * FROM memories WHERE id=? AND updated_at=? AND content_hash=? "
                "AND superseded_by='' AND valid_from<=? AND (valid_to=0 OR valid_to>?)" + filters,
                (identifier, updated, digest, stamp, stamp, *args))
            if row is not None:
                clone = dict(row)
                clone["rank_score"] = -hits
                out.append(clone)
        return out

    def _semantic(self, query: str, kinds: Sequence[str] | None,
                  candidates: dict[str, dict[str, float]],
                  memories: dict[str, Memory], *, exclude_archives: bool = False) -> None:
        """Векторний канал — ЛИШЕ у просторі поточної embedding-моделі.

        ── ЧОМУ ФІЛЬТР ЗА МОДЕЛЛЮ КРИТИЧНИЙ (перевірено 21.11.2026) ───────
        Вектори різних моделей живуть у РІЗНИХ просторах: «схожість» між
        вектором запиту моделі B і спогадом, порахованим моделлю A, — це
        випадкове число, а не зміст. Раніше тут перевірялась лише довжина
        вектора, тож після перемикання локальної моделі на хмарну (або на
        іншу локальну тієї самої розмірності) пошук підмішував сміття в
        топ результатів — і людина бачила «пам'ять зламалась».

        Тепер спогади без ``embed_model`` (старі записи) і спогади з ІНШИМ
        підписом моделі не беруть участі в семантиці. Вони не зникають:
        лексемний канал, граф і час їх і далі знаходять. Це навмисний
        компроміс — краще чесний BM25, ніж випадкова схожість.
        """
        embedder = self.embedder
        if embedder is None:
            return
        # A lexical-only or foreign-namespace corpus does not justify
        # decoding an embedding query (and destroying shared native KV).
        stamp = time.time()
        filters = " AND kind IN (" + ",".join("?" for _ in kinds) + ")" if kinds else ""
        args = list(kinds or ())
        if exclude_archives:
            clause, params = _knowledge_filter()
            filters += clause
            args.extend(params)
        try:
            expected_tag = getattr(embedder, "model_tag", "")
            if not isinstance(expected_tag, str) or not expected_tag or expected_tag == "none":
                return
            eligible = self.store.one(
                "SELECT 1 FROM memories WHERE embedding != '' AND superseded_by = '' "
                "AND embed_model = ? AND valid_from <= ? AND (valid_to = 0 OR valid_to > ?) "
                "AND length(CAST(embedding AS BLOB)) <= ?" + filters + " LIMIT 1",
                (expected_tag, stamp, stamp, MAX_VECTOR_BYTES, *args))
            if eligible is None:
                return
            query_vector, tag = encode_tagged_one(embedder, query, preserve_kv=True)
            if self.embedder is not embedder or tag != expected_tag:
                return
        except Exception:                            # noqa: BLE001
            LOG.debug("Вектор запиту не пораховано", exc_info=True)
            return
        query_vector = _valid_vector(query_vector)
        if query_vector is None or not isinstance(tag, str) or not tag or tag == "none":
            return
        left_norm = math.hypot(*query_vector)
        if not left_norm or not math.isfinite(left_norm):
            return
        unit = [value / left_norm for value in query_vector]
        # Only load vectors and revision keys, never 5000 complete memories.
        # Keyset pagination is deterministic for an unchanged database.
        # Concurrent edits may reduce recall; stale results are checked again.
        base = (
            "SELECT id, updated_at, content_hash, embedding FROM memories "
            "WHERE embedding != '' AND superseded_by = '' AND embed_model = ? "
            "AND valid_from <= ? AND (valid_to = 0 OR valid_to > ?) "
            "AND length(CAST(embedding AS BLOB)) <= ?" + filters)
        params = (tag, stamp, stamp, MAX_VECTOR_BYTES, *args)
        scored = []
        seen = set()
        scanned = consumed = 0
        cursor = None
        exhausted = False
        while scanned < SEMANTIC_SCAN_LIMIT and not exhausted:
            clause = ""
            paging = ()
            if cursor is not None:
                clause = " AND (updated_at < ? OR (updated_at = ? AND id > ?))"
                paging = (cursor[0], cursor[0], cursor[1])
            rows = self.store.query(base + clause +
                                    " ORDER BY updated_at DESC, id LIMIT ?",
                                    (*params, *paging, min(SEMANTIC_PAGE, SEMANTIC_SCAN_LIMIT - scanned)))
            if not rows:
                break
            for row in rows:
                scanned += 1
                cursor = (row["updated_at"], row["id"])
                raw = row["embedding"]
                if not isinstance(raw, str):
                    continue
                encoded = raw.encode("utf-8")
                consumed += len(encoded)
                if consumed > SEMANTIC_BYTE_BUDGET:
                    exhausted = True
                    break
                identifier = row["id"]
                if identifier in seen:
                    continue
                seen.add(identifier)
                try:
                    vector = _valid_vector(json.loads(raw), len(unit))
                except (ValueError, TypeError, RecursionError):
                    continue
                if vector is None:
                    continue
                right_norm = math.hypot(*vector)
                if not right_norm or not math.isfinite(right_norm):
                    continue
                dot = math.fsum(a * (b / right_norm) for a, b in zip(unit, vector))
                if math.isfinite(dot) and dot > 0:
                    scored.append((dot, identifier, row["updated_at"], row["content_hash"],
                                   hashlib.sha256(encoded).digest()))
            scored.sort(key=lambda item: (-item[0], item[1]))
            del scored[CHANNEL_LIMIT:]
        for dot, identifier, updated, digest, vector_hash in scored:
            row = self.store.one(
                "SELECT * FROM memories WHERE id = ? AND updated_at = ? "
                "AND content_hash = ? AND embed_model = ? AND superseded_by = '' "
                "AND length(CAST(embedding AS BLOB)) <= ?",
                (identifier, updated, digest, tag, MAX_VECTOR_BYTES))
            if row is None or not isinstance(row["embedding"], str):
                continue
            if hashlib.sha256(row["embedding"].encode("utf-8")).digest() != vector_hash:
                continue
            memory = Memory.from_row(row)
            if not memory.is_active:
                continue
            memories[memory.id] = memory
            candidates.setdefault(memory.id, {})["semantic"] = min(1.0, dot)

    def _graph(self, candidates: dict[str, dict[str, float]],
               memories: dict[str, Memory]) -> None:
        """Підтягнути сусідів знайдених спогадів (один крок, не обхід)."""
        seeds = sorted(candidates, key=lambda key: sum(candidates[key].values()),
                       reverse=True)[:8]
        if not seeds:
            return
        marks = ",".join("?" * len(seeds))
        # Dream edges are tentative and task-bound, even after a restored
        # database or a manually modified legacy graph. Validate both ends
        # before ranking so unrelated guesses cannot crowd out real links.
        now = time.time()
        rows = self.store.query(
            f"SELECT e.other, MAX(CASE WHEN e.relation = 'dream_related' "
            f"THEN MIN(e.weight, 0.4) ELSE e.weight END) AS weight FROM ("
            f"SELECT src AS seed, dst AS other, weight, relation FROM memory_links WHERE src IN ({marks}) "
            f"UNION ALL SELECT dst AS seed, src AS other, weight, relation FROM memory_links WHERE dst IN ({marks})"
            ") e JOIN memories a ON a.id=e.seed JOIN memories b ON b.id=e.other "
            "WHERE a.superseded_by='' AND b.superseded_by='' "
            "AND a.valid_from<=? AND b.valid_from<=? "
            "AND (a.valid_to=0 OR a.valid_to>?) AND (b.valid_to=0 OR b.valid_to>?) "
            "AND (e.relation!='dream_related' OR (a.task!='' AND a.task=b.task "
            "AND substr(a.task,1,8)!='chat-v1:' AND a.kind=b.kind "
            "AND a.kind IN ('fact','fix','dependency','lesson') "
            "AND substr(a.content,1,?)!=? AND substr(b.content,1,?)!=?)) "
            "GROUP BY e.other ORDER BY weight DESC, e.other LIMIT ?",
            [*seeds, *seeds, now, now, now, now,
             len(ARCHIVE_PREFIX), ARCHIVE_PREFIX, len(ARCHIVE_PREFIX), ARCHIVE_PREFIX,
             CHANNEL_LIMIT],
        )
        for row in rows:
            other = str(row["other"])
            if other in candidates:
                continue
            memory = self.repository.get(other)
            if memory is None or not memory.is_active:
                continue
            memories[memory.id] = memory
            weight = float(row["weight"] or 0)
            if math.isfinite(weight) and weight > 0:
                candidates.setdefault(memory.id, {})["graph"] = min(1.0, weight)

    def _by_files(self, files: Sequence[str], candidates: dict[str, dict[str, float]],
                  memories: dict[str, Memory]) -> None:
        """Спогади, прив'язані до поточних файлів (сильний сигнал)."""
        for memory in self.repository.by_files(files, limit=20):
            memories[memory.id] = memory
            entry = candidates.setdefault(memory.id, {})
            entry["task"] = max(entry.get("task", 0.0), 0.8)

    @staticmethod
    def _temporal(memory: Memory, now: float) -> float:
        """Часовий спад: свіже важливіше, але старе не стає нулем."""
        age_days = max(0.0, (now - memory.created_at) / 86400.0)
        decay = math.exp(-math.log(2.0) * age_days / TIME_HALF_LIFE_DAYS)
        recency = memory.accessed_at / now if memory.accessed_at and now else 0.0
        return max(0.0, min(1.0, 0.7 * decay + 0.3 * recency))
    @staticmethod
    def _explain(hit: Hit, policy: SearchPolicy) -> str:
        """Пояснити, чому спогад потрапив у контекст."""
        parts: list[str] = []
        channels = hit.channels
        if channels.get("lexical", 0) > 0.25:
            parts.append(f"збіг слів {channels['lexical']:.2f}")
        if channels.get("semantic", 0) > 0.35:
            parts.append(f"схожість змісту {channels['semantic']:.2f}")
        if channels.get("graph", 0) > 0:
            parts.append("пов'язаний через граф")
        if channels.get("task", 0) > 0:
            parts.append("стосується поточного завдання/файлів")
        if channels.get("temporal", 0) > 0.6:
            parts.append("свіжий")
        parts.append(f"впевненість {hit.memory.confidence:.2f}")
        parts.append(f"тип {hit.memory.kind}")
        return f"{policy.describe()}: " + "; ".join(parts)

    def stats(self) -> dict[str, Any]:
        data = dict(self._stats)
        data["vectors_ready"] = self.vectors_ready
        return data


# ─────────────────────────────────────────────────────────────────────────────
# Прогнозування контексту (Predictive Context Prefetch)
# ─────────────────────────────────────────────────────────────────────────────

@dataclass
class Prediction:
    """Прогноз: які спогади й файли знадобляться наступними."""

    memories: list[Hit] = field(default_factory=list)
    files: list[str] = field(default_factory=list)
    reason: str = ""
    confidence: float = 0.0
    prediction_id: str = ""

    def to_dict(self) -> dict[str, Any]:
        return {
            "prediction_id": self.prediction_id,
            "memories": [hit.to_dict() for hit in self.memories],
            "files": list(self.files),
            "reason": self.reason,
            "confidence": round(self.confidence, 3),
        }


class ContextPredictor:
    """Передбачення потрібного контексту за поточним станом роботи.

    Сигнали (усі — з реальної історії, не вигадані):

    1. **файли, які зараз відкриті** — найсильніший сигнал;
    2. **переходи між файлами** з ``task_history`` (хто за ким редагувався);
    3. **спогади про ці файли** й сусіди в графі;
    4. **незавершені завдання** (помилки без виправлення).

    Точність прогнозу зберігається в ``predictions`` і показується в
    інтерфейсі: обіцяти «розумне передбачення» без вимірювання не можна.
    """

    def __init__(self, repository: MemoryRepository, retriever: Retriever) -> None:
        self.repository = repository
        self.retriever = retriever
        self.store = repository.store

    def predict(self, *, current_files: Sequence[str] = (),
                task: str = "", query: str = "", limit: int = 8) -> Prediction:
        limit = max(1, min(64, int(limit)))
        files = list(dict.fromkeys(item for item in current_files[:64]
                                  if isinstance(item, str) and 0 < len(item) <= 4096))
        prediction = Prediction()
        signals: list[str] = []

        if files:
            signals.append("відкриті файли")
            for memory in self.repository.by_files(files, limit=limit):
                if _archive_record(memory):
                    continue
                prediction.memories.append(Hit(memory=memory, score=memory.confidence,
                                               explanation="прив'язано до відкритого файлу"))
        history = self.repository.task_history(task=task, limit=60) if task else \
            self.repository.task_history(limit=60)
        transitions = self._transitions(history)
        for path in files:
            ordered = sorted(transitions.get(path, {}).items(),
                             key=lambda item: (-item[1], item[0]))
            for following, _ in ordered:
                if len(prediction.files) >= limit:
                    break
                if following not in files and following not in prediction.files:
                    prediction.files.append(following)
                    signals.append(f"після {path} зазвичай іде {following}")
        if query:
            for hit in self.retriever.search(query, limit=limit, activate=False,
                                             exclude_archives=True):
                if any(existing.memory.id == hit.memory.id for existing in prediction.memories):
                    continue
                prediction.memories.append(hit)
        # Незавершені помилки — те, що найчастіше «забувається».
        for memory in self.repository.list(kind="error", limit=5):
            if memory.superseded_by or _archive_record(memory):
                continue
            if not self._has_fix(memory.id):
                prediction.memories.append(Hit(
                    memory=memory, score=0.4,
                    explanation="помилка без зафіксованого виправлення"))
                signals.append("незакрита помилка")

        prediction.memories.sort(key=lambda hit: (-hit.score, hit.memory.id))
        unique = {}
        for hit in prediction.memories:
            if hit.memory.is_active and not _archive_record(hit.memory):
                unique.setdefault(hit.memory.id, hit)
        prediction.memories = list(unique.values())[:limit]
        if signals:
            prediction.reason = "; ".join(dict.fromkeys(signals))
            prediction.confidence = min(1.0, 0.25 + 0.15 * len(set(signals)))
        self._record(prediction)
        return prediction

    @staticmethod
    def _transitions(history: Sequence[dict[str, Any]]) -> dict[str, dict[str, float]]:
        """Порахувати переходи «файл A → файл B» з історії завдань."""
        import json

        counts: dict[str, dict[str, float]] = {}
        for row in history[:60]:
            raw = row.get("files") or "[]"
            if not isinstance(raw, str) or len(raw) > 262144:
                continue
            try:
                files = json.loads(raw)
            except (json.JSONDecodeError, TypeError, RecursionError):
                continue
            if not isinstance(files, list):
                continue
            files = list(dict.fromkeys(path for path in files[:64]
                                      if isinstance(path, str) and 0 < len(path) <= 4096))
            for index, path in enumerate(files):
                for following in files[index + 1:]:
                    if following == path:
                        continue
                    bucket = counts.setdefault(str(path), {})
                    bucket[str(following)] = bucket.get(str(following), 0.0) + 1.0
        for bucket in counts.values():
            total = sum(bucket.values()) or 1.0
            for key in bucket:
                bucket[key] = bucket[key] / total
        return counts

    def _has_fix(self, error_id: str) -> bool:
        links = self.repository.links(error_id)
        return any(
            str(item.get("relation")) in {"fixed_by", "supersedes"}
            for item in links["out"] + links["in"]
        )

    @staticmethod
    def _ids(values: Sequence[str]) -> list[str]:
        if isinstance(values, (str, bytes)) or len(values) > 4096:
            raise ValueError("Invalid prediction memory IDs")
        if any(type(value) is not str or not 0 < len(value) <= 128 for value in values):
            raise ValueError("Invalid prediction memory ID")
        return sorted(set(values))

    def _record(self, prediction: Prediction) -> None:
        prediction.prediction_id = ""
        try:
            ids = self._ids([hit.memory.id for hit in prediction.memories])
            if not ids:
                return
            token = uuid.uuid4().hex
            # Keep the schema compatible, but use versioned-by-shape JSON
            # rather than truncated CSV. Old measurements are uncorrelated.
            payload = json.dumps({"token": token, "ids": ids}, separators=(",", ":"))
            with self.store.transaction() as conn:
                cursor = conn.execute(
                    "INSERT INTO predictions (context, predicted, score, at) "
                    "VALUES (?,?,?,?)",
                    (prediction.reason[:300], payload, 0.0, time.time()),
                )
                row_id = cursor.lastrowid
            prediction.prediction_id = f"{row_id}:{token}"
        except Exception:                            # noqa: BLE001
            LOG.debug("Прогноз не записано", exc_info=True)

    def record_outcome(self, *, used_ids: Sequence[str],
                       predicted_ids: Sequence[str] | None = None,
                       prediction_id: str = "", context: str = "") -> dict[str, Any]:
        """Measure an exact prediction once; unbound calls never modify history."""
        used = set(self._ids(used_ids))
        predicted = set(self._ids(predicted_ids)) if predicted_ids is not None else set()
        recorded = False
        match = re.fullmatch(r"([1-9][0-9]{0,18}):([0-9a-f]{32})", prediction_id) if isinstance(prediction_id, str) else None
        if match and int(match.group(1)) <= 2**63 - 1:
            try:
                with self.store.transaction() as conn:
                    row = conn.execute(
                        "SELECT predicted, actual FROM predictions WHERE id = ?",
                        (int(match.group(1)),)).fetchone()
                    if row is not None and not row["actual"]:
                        raw = row["predicted"]
                        if not isinstance(raw, str) or len(raw) > 65536:
                            raise ValueError("Invalid persisted prediction")
                        data = json.loads(raw)
                        if (type(data) is dict and set(data) == {"token", "ids"}
                                and data["token"] == match.group(2)
                                and type(data["ids"]) is list):
                            stored = set(self._ids(data["ids"]))
                            if stored and (predicted_ids is None or predicted == stored):
                                predicted = stored
                                hits = len(used & predicted)
                                precision = hits / len(predicted)
                                cursor = conn.execute(
                                    "UPDATE predictions SET actual = ?, hit = ?, score = ? "
                                    "WHERE id = ? AND predicted = ? AND actual = ''",
                                    (json.dumps(sorted(used), separators=(",", ":")),
                                     int(bool(hits)), precision, int(match.group(1)), raw))
                                recorded = cursor.rowcount == 1
            except Exception:                            # noqa: BLE001
                recorded = False
                LOG.debug("Результат прогнозу не записано", exc_info=True)
        hits = len(used & predicted)
        precision = hits / len(predicted) if predicted else 0.0
        return {"predicted": len(predicted), "used": len(used), "hits": hits,
                "precision": round(precision, 3), "context": context,
                "prediction_id": prediction_id, "recorded": recorded}

    def accuracy(self, limit: int = 200) -> dict[str, Any]:
        """Only explicitly correlated, measured outcomes count as samples."""
        rows = self.store.query(
            "SELECT score, hit FROM predictions WHERE actual != '' "
            "AND predicted LIKE '{\"token\":\"%' AND actual LIKE '[%' "
            "AND json_valid(predicted) AND json_valid(actual) "
            "AND score BETWEEN 0 AND 1 AND hit IN (0,1) "
            "ORDER BY id DESC LIMIT ?", (max(1, min(5000, int(limit))),))
        if not rows:
            return {"samples": 0, "precision": 0.0, "hit_rate": 0.0}
        precisions = [float(row["score"]) for row in rows]
        hits = sum(1 for row in rows if row["hit"])
        return {
            "samples": len(rows),
            "precision": round(sum(precisions) / len(precisions), 3),
            "hit_rate": round(hits / len(rows), 3),
            "last": rows[0]["score"],
        }


__all__ = [
    "BASE_WEIGHTS",
    "CHANNEL_LIMIT",
    "ContextPredictor",
    "Hit",
    "Prediction",
    "Retriever",
    "SearchPolicy",
    "TIME_HALF_LIFE_DAYS",
    "choose_policy",
]
