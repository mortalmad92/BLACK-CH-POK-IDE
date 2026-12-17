# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-05/QA-01 embedding cache key alignment, revision and batch validation.
# Pass 66: atomic vector/tag handoff to downstream memory consumers.
# Pass 81: bounded requests, vector cache retention and stable similarity.
# Remaining: separate embedding context, cross-process storage quota and physical acceptance.
"""Локальний embedding-сервіс із кешем на диску.

Навіщо окремий шар поверх :meth:`NativeEngine.embed`:

* **Кеш.** Той самий фрагмент коду індексується повторно після кожної
  правки. Без кешу кожне оновлення коштує секунд GPU.
* **Стабільність.** Вектори зберігаються з підписом моделі й розмірністю:
  якщо модель змінилась, старі вектори не «тихо» дають нульову схожість,
  а чесно інвалідуються.
* **Батчі.** Один виклик рушія на кілька текстів, із прогресом.

Сховище — SQLite (той самий файл, що й у пам'яті NEUROMESH), таблиця
``embed_cache``. Ніяких зовнішніх серверів: вектори рахує завантажена
модель у процесі IDE.
"""

from __future__ import annotations

import contextlib
from contextvars import ContextVar
import hashlib
import heapq
import json
import logging
import math
import stat
import sqlite3
import threading
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Callable, Iterable, Iterator, Sequence

LOG = logging.getLogger("blackchpok.native.embeddings")

#: Скільки символів максимум беремо в один фрагмент для вектора.
MAX_TEXT = 4000
#: Розмір батчу за замовчуванням.
BATCH = 8
MAX_REQUEST_TEXTS = 256
MAX_VECTOR_VALUES = 4 * 1024 * 1024
MAX_CACHE_ROWS = 4096
MAX_CACHE_BYTES = 64 * 1024 * 1024
MAX_CACHE_AGE = 30 * 86400
MAX_VECTOR_JSON = 4_000_000

# Optional memory work must not destroy reusable generation state merely
# because the hardware cannot allocate an isolated embedding context.
PRESERVE_GENERATION_KV = ContextVar("preserve_generation_kv", default=False)


@contextlib.contextmanager
def preserve_generation_kv():
    token = PRESERVE_GENERATION_KV.set(True)
    try:
        yield
    finally:
        PRESERVE_GENERATION_KV.reset(token)


def text_hash(text: str) -> str:
    """Стабільний ключ кешу для тексту."""
    return hashlib.sha256(text.encode("utf-8", "replace")).hexdigest()[:32]


def model_revision(path: str | Path) -> str:
    """Cooperative file identity, not a cryptographic content proof."""
    canonical = Path(path).resolve(strict=True)
    info = canonical.stat()
    if not stat.S_ISREG(info.st_mode):
        raise OSError("GGUF is not a regular file")
    fields = (str(canonical), info.st_dev, info.st_ino, info.st_size,
              info.st_mtime_ns, info.st_ctime_ns)
    return hashlib.sha256(repr(fields).encode("utf-8", "surrogatepass")).hexdigest()


def _valid_vector(vector, dim=None):
    if (not isinstance(vector, (list, tuple)) or not 0 < len(vector) <= 65536
            or (dim is not None and len(vector) != dim)):
        return None
    try:
        if any(type(value) not in (int, float) for value in vector):
            return None
        values = [float(value) for value in vector]
        return values if all(math.isfinite(value) for value in values) else None
    except (ValueError, TypeError, OverflowError):
        return None


@dataclass
class EmbeddingResult:
    """Результат для одного тексту."""

    key: str
    vector: list[float]
    cached: bool = False
    model: str = ""

    @property
    def dim(self) -> int:
        return len(self.vector)


class EmbeddingService:
    """Вектори текстів: локальний розрахунок + кеш у SQLite."""

    def __init__(self, engine: "object", db_path: str | Path | None = None, *,
                 model_tag: str = "", normalize: bool = True) -> None:
        self.engine = engine
        self.normalize = normalize
        self._model_tag = model_tag
        self._db_path = Path(db_path) if db_path else None
        self._lock = threading.RLock()
        self._dim = 0
        self._dim_tag = ""
        self._stats = {"computed": 0, "cached": 0, "batches": 0, "errors": 0}
        if self._db_path is not None:
            self._init_db()

    # ── ідентифікація моделі ──────────────────────────────────────────────
    @property
    def model_tag(self) -> str:
        """Cache namespace binds the loaded revision and embedding options."""
        path = getattr(self.engine, "model_path", "") or ""
        if path:
            try:
                revision = model_revision(path)
            except (OSError, RuntimeError) as exc:
                raise EmbeddingUnavailable("Cannot verify embedding model revision") from exc
            loaded_revision = getattr(getattr(self.engine, "model", None), "revision", "")
            if isinstance(loaded_revision, str) and loaded_revision and loaded_revision != revision:
                raise EmbeddingUnavailable("Embedding model file changed; reload the model")
        elif self._model_tag:
            revision = self._model_tag
        else:
            return "none"
        capacity = getattr(getattr(self.engine, "context", None), "n_ctx", 0)
        namespace = ("embedding-v3", revision, self._model_tag, self.normalize, capacity)
        return hashlib.sha256(repr(namespace).encode("utf-8", "surrogatepass")).hexdigest()

    @property
    def dimension(self) -> int:
        try:
            tag = self.model_tag
        except EmbeddingUnavailable:
            return 0
        with self._lock:
            return self._dim if self._dim_tag == tag and self.ready else 0

    @property
    def ready(self) -> bool:
        """Чи можна рахувати вектори зараз (модель завантажена)."""
        return bool(getattr(self.engine, "loaded", False))

    # ── база ──────────────────────────────────────────────────────────────
    def _init_db(self) -> None:
        assert self._db_path is not None
        self._db_path.parent.mkdir(parents=True, exist_ok=True)
        with self._connect() as conn:
            conn.execute(
                """
                CREATE TABLE IF NOT EXISTS embed_cache (
                    key        TEXT PRIMARY KEY,
                    model      TEXT NOT NULL,
                    dim        INTEGER NOT NULL,
                    vector     TEXT NOT NULL,
                    created_at REAL NOT NULL
                )
                """
            )
            conn.execute(
                "CREATE INDEX IF NOT EXISTS idx_embed_model ON embed_cache(model, dim)"
            )
            conn.execute(
                "CREATE INDEX IF NOT EXISTS idx_embed_created ON embed_cache(created_at, key)"
            )
            self._prune(conn, time.time())
            conn.commit()

    @staticmethod
    def _prune(conn, now: float) -> None:
        """Bound logical cache size without vacuuming a shared memory database."""
        conn.execute("DELETE FROM embed_cache WHERE created_at < ? OR length(vector) > ?",
                     (now - MAX_CACHE_AGE, MAX_VECTOR_JSON))
        conn.execute(
            "DELETE FROM embed_cache WHERE key IN ("
            "SELECT key FROM (SELECT key, "
            "ROW_NUMBER() OVER (ORDER BY created_at DESC, key DESC) AS rn, "
            "SUM(length(vector)) OVER (ORDER BY created_at DESC, key DESC "
            "ROWS UNBOUNDED PRECEDING) AS bytes_used FROM embed_cache) "
            "WHERE rn > ? OR bytes_used > ?)",
            (MAX_CACHE_ROWS, MAX_CACHE_BYTES),
        )

    @contextlib.contextmanager
    def _connect(self) -> "Iterator[sqlite3.Connection]":
        """З'єднання, яке СПРАВДІ закривається після блоку.

        ``with sqlite3.connect(...)`` у Python **не закриває** з'єднання —
        він лише робить commit/rollback. Перевірено: після виходу з блоку
        ``conn.execute("SELECT 1")`` і далі працює. Кожен ``encode`` /
        запис у кеш лишав відкритий дескриптор і WAL-файл; на Windows це
        зрештою блокує базу й не дає видалити/перейменувати файл.

        Тепер ``_connect`` — контекстний менеджер, тож усі п'ять місць
        використання закривають з'єднання автоматично.
        """
        assert self._db_path is not None
        conn = sqlite3.connect(str(self._db_path), timeout=10.0)
        try:
            conn.execute("PRAGMA journal_mode=WAL")
            conn.execute("PRAGMA synchronous=NORMAL")
            with conn:                        # commit/rollback
                yield conn
        finally:
            conn.close()

    # ── основна операція ──────────────────────────────────────────────────
    def encode(self, texts: Sequence[str], *,
               on_progress: Callable[[int, int], None] | None = None,
               use_cache: bool = True,
               should_stop: Callable[[], bool] | None = None) -> list[list[float]]:
        """Порахувати вектори для списку текстів (з кешем)."""
        if (isinstance(texts, str) or not isinstance(texts, Sequence)
                or len(texts) > MAX_REQUEST_TEXTS):
            raise EmbeddingUnavailable("Embedding input count exceeds request limit")
        if any(not isinstance(text, str) for text in texts):
            raise EmbeddingUnavailable("Embedding inputs must be text")
        cleaned = [text[:MAX_TEXT] for text in texts]
        try:
            for text in cleaned:
                text.encode("utf-8", "strict")
        except UnicodeError as exc:
            raise EmbeddingUnavailable("Invalid Unicode embedding input") from exc
        if not cleaned:
            return []
        guard = getattr(self.engine, "_lock", None)
        ticket_fn = getattr(self.engine, "cancellation_ticket", None)
        ticket = ticket_fn() if callable(ticket_fn) else None

        def stopped():
            return (getattr(self.engine, "closing", False) is True
                    or (callable(ticket_fn) and ticket_fn() != ticket)
                    or (should_stop is not None and should_stop()))

        with (guard if guard is not None else contextlib.nullcontext()):
            if stopped():
                raise EmbeddingUnavailable("Embedding request cancelled")
            if not self.ready:
                raise EmbeddingUnavailable("Local embedding model is not loaded")
            model = getattr(self.engine, "model", None)
            context = getattr(self.engine, "context", None)
            tag = self.model_tag
            use_cache = bool(use_cache and self._db_path is not None and tag != "none")
            keys = [f"{tag}:{text_hash(text)}" for text in cleaned]
            vectors = self._load_cached(keys, tag) if use_cache else [None] * len(keys)
            missing = [i for i, vector in enumerate(vectors) if vector is None]
            hits = len(vectors) - len(missing)

            def check_model():
                if stopped():
                    raise EmbeddingUnavailable("Embedding request cancelled")
                if (not self.ready or getattr(self.engine, "model", None) is not model
                        or getattr(self.engine, "context", None) is not context
                        or self.model_tag != tag):
                    raise EmbeddingUnavailable("Embedding model changed during request")

            def compute(indices):
                # Repeated chunks within a single request need one native
                # decode, even with disk caching disabled or on a cold cache.
                index_set = set(indices)
                groups = {}
                for index in indices:
                    groups.setdefault(cleaned[index], []).append(index)
                texts = list(groups)
                def progress(done, _total):
                    if on_progress is not None:
                        on_progress(sum(len(groups[text]) for text in texts[:done]), len(indices))
                produced = self._compute(texts, on_progress=progress if on_progress else None,
                                         check_model=check_model)
                existing_values = sum(len(vector) for i, vector in enumerate(vectors)
                                      if i not in index_set and vector is not None)
                expanded_values = sum(len(vector) * len(groups[text])
                                      for text, vector in zip(texts, produced))
                if existing_values + expanded_values > MAX_VECTOR_VALUES:
                    raise EmbeddingUnavailable("Embedding response exceeds vector budget")
                for text, vector in zip(texts, produced):
                    for index in groups[text]:
                        # Caller mutation must not affect another result.
                        vectors[index] = list(vector)

            if missing:
                compute(missing)
            if len({len(v) for v in vectors if v is not None}) > 1:
                if not hits:
                    raise EmbeddingUnavailable("Inconsistent embedding dimensions")
                missing = list(range(len(cleaned)))
                hits = 0
                compute(missing)
            check_model()
            if sum(len(v) for v in vectors if v is not None) > MAX_VECTOR_VALUES:
                raise EmbeddingUnavailable("Embedding response exceeds vector budget")
            if any(v is None for v in vectors) or len({len(v) for v in vectors}) != 1:
                raise EmbeddingUnavailable("Inconsistent embedding dimensions")
            if use_cache and missing:
                unique = list({cleaned[i]: i for i in missing}.values())
                self._store([keys[i] for i in unique], [vectors[i] for i in unique],
                            tag, [cleaned[i] for i in unique])
            with self._lock:
                self._dim = len(vectors[0])
                self._dim_tag = tag
                self._stats["cached"] += hits
            return vectors

    def encode_one(self, text: str, *, use_cache: bool = True) -> list[float]:
        result = self.encode([text], use_cache=use_cache)
        return result[0] if result else []

    def _compute(self, texts: list[str],
                 on_progress: Callable[[int, int], None] | None = None,
                 check_model: Callable[[], None] | None = None
                 ) -> list[list[float]]:
        engine = self.engine
        embed = getattr(engine, "embed", None)
        if embed is None:
            raise EmbeddingUnavailable("Рушій не вміє рахувати вектори.")
        out: list[list[float]] = []
        total = len(texts)
        for start in range(0, total, BATCH):
            chunk = texts[start:start + BATCH]
            if check_model is not None:
                check_model()
            try:
                raw = embed(chunk, normalize=self.normalize)
                if not isinstance(raw, (list, tuple)) or len(raw) != len(chunk):
                    raise ValueError("Embedding result count mismatch")
                produced = [_valid_vector(vector) for vector in raw]
                if any(vector is None for vector in produced):
                    raise ValueError("Invalid embedding vector")
            except Exception as exc:                 # noqa: BLE001
                with self._lock:
                    self._stats["errors"] += 1
                raise EmbeddingUnavailable(f"Не вдалось порахувати вектори: {exc}") from exc
            with self._lock:
                self._stats["batches"] += 1
                self._stats["computed"] += len(produced)
            if sum(len(v) for v in out) + sum(len(v) for v in produced) > MAX_VECTOR_VALUES:
                raise EmbeddingUnavailable("Embedding response exceeds vector budget")
            out.extend(produced)
            if on_progress is not None:
                on_progress(min(total, start + len(chunk)), total)
        return out

    # ── кеш ───────────────────────────────────────────────────────────────
    def _load_cached(self, keys: list[str], tag: str) -> list[list[float] | None]:
        result: list[list[float] | None] = [None] * len(keys)
        try:
            with self._connect() as conn:
                values = 0
                for start in range(0, len(keys), 16):
                    part = keys[start:start + 16]
                    marks = ",".join("?" * len(part))
                    rows = conn.execute(
                        f"SELECT key, dim, vector FROM embed_cache "
                        f"WHERE model = ? AND created_at >= ? AND length(vector) <= ? "
                        f"AND key IN ({marks})",
                        [tag, time.time() - MAX_CACHE_AGE, MAX_VECTOR_JSON, *part],
                    ).fetchall()
                    by_key = {}
                    for key, dim, raw in rows:
                        if type(dim) is not int or not 0 < dim <= 65536:
                            continue
                        if not isinstance(raw, str) or len(raw) > MAX_VECTOR_JSON:
                            continue
                        try:
                            vector = _valid_vector(json.loads(raw), dim)
                        except (ValueError, TypeError, RecursionError):
                            continue
                        if vector is not None:
                            by_key[key] = vector
                    for offset, key in enumerate(part):
                        if key in by_key:
                            vector = by_key[key]
                            values += len(vector)
                            if values > MAX_VECTOR_VALUES:
                                raise EmbeddingUnavailable("Cached embeddings exceed vector budget")
                            result[start + offset] = list(vector)
        except sqlite3.Error as exc:                 # pragma: no cover - рідко
            LOG.warning("Кеш векторів недоступний: %s", exc)
        return result

    def _store(self, keys: list[str], vectors: list[Sequence[float] | None],
               tag: str, texts: list[str]) -> None:
        rows = []
        now = time.time()
        for key, vector, text in zip(keys, vectors, texts):
            if not vector:
                continue
            raw = json.dumps(vector, allow_nan=False, separators=(",", ":"))
            if len(raw) <= MAX_VECTOR_JSON:
                rows.append((key, tag, len(vector), raw, now))
        if not rows:
            return
        try:
            with self._connect() as conn:
                conn.executemany(
                    "INSERT OR REPLACE INTO embed_cache"
                    "(key, model, dim, vector, created_at) VALUES (?,?,?,?,?)",
                    rows,
                )
                self._prune(conn, now)
                conn.commit()
        except sqlite3.Error as exc:                 # pragma: no cover
            LOG.warning("Не вдалось зберегти вектори: %s", exc)

    def invalidate(self, *, model: str = "") -> int:
        """Прибрати кеш (усе або лише для моделі)."""
        if self._db_path is None:
            return 0
        try:
            with self._connect() as conn:
                if model:
                    cursor = conn.execute("DELETE FROM embed_cache WHERE model = ?", (model,))
                else:
                    cursor = conn.execute("DELETE FROM embed_cache")
                conn.commit()
                return int(cursor.rowcount or 0)
        except sqlite3.Error:
            return 0

    def stats(self) -> dict[str, object]:
        with self._lock:
            data: dict[str, object] = dict(self._stats)
        try:
            tag = self.model_tag
            ready = self.ready and tag != "none"
        except EmbeddingUnavailable:
            tag, ready = "", False
        data.update(
            {
                "model": tag,
                "dim": self.dimension if ready else 0,
                "ready": ready,
                "db": str(self._db_path) if self._db_path else "",
            }
        )
        if self._db_path is not None:
            try:
                with self._connect() as conn:
                    row = conn.execute(
                        "SELECT COUNT(*), COUNT(DISTINCT model) FROM embed_cache").fetchone()
                    data["cached_vectors"] = int(row[0] or 0)
                    data["models_cached"] = int(row[1] or 0)
            except sqlite3.Error:
                pass
        return data


class EmbeddingUnavailable(RuntimeError):
    """Вектори порахувати неможливо (немає моделі або рушія)."""


def encode_tagged_batch(embedder: EmbeddingService,
                        texts: Sequence[str], *, preserve_kv: bool = False
                        ) -> tuple[list[list[float]], str]:
    """A bounded native batch with a single verified embedding namespace."""
    if not isinstance(embedder, EmbeddingService) or not 0 < len(texts) <= BATCH:
        raise EmbeddingUnavailable("Invalid tagged embedding batch")
    guard = getattr(embedder.engine, "_lock", None)
    with (guard if guard is not None else contextlib.nullcontext()):
        tag = embedder.model_tag
        if not isinstance(tag, str) or not tag or tag == "none":
            raise EmbeddingUnavailable("Embedding model identity is unavailable")
        with preserve_generation_kv() if preserve_kv else contextlib.nullcontext():
            raw = embedder.encode(texts)
        if not isinstance(raw, (list, tuple)) or len(raw) != len(texts):
            raise EmbeddingUnavailable("Invalid tagged embedding count")
        vectors = [_valid_vector(vector) for vector in raw]
        if (any(vector is None for vector in vectors)
                or len({len(vector) for vector in vectors if vector is not None}) != 1
                or sum(len(vector) for vector in vectors if vector is not None) > MAX_VECTOR_VALUES
                or embedder.model_tag != tag):
            raise EmbeddingUnavailable("Invalid vectors or changed embedding model")
        return vectors, tag


def encode_tagged_one(embedder, text: str, *, preserve_kv: bool = False) -> tuple[list[float], str]:
    """Return the vector and its namespace together, never a guessed owner."""
    guard = getattr(embedder.engine, "_lock", None) if isinstance(embedder, EmbeddingService) else None
    with (guard if guard is not None else contextlib.nullcontext()):
        tag = getattr(embedder, "model_tag", "")
        if not isinstance(tag, str) or not tag or tag == "none":
            raise EmbeddingUnavailable("Embedding model identity is unavailable")
        with preserve_generation_kv() if preserve_kv else contextlib.nullcontext():
            vector = _valid_vector(embedder.encode_one(text))
        if vector is None or getattr(embedder, "model_tag", "") != tag:
            raise EmbeddingUnavailable("Invalid vector or changed embedding model")
        return vector, tag


# ─────────────────────────────────────────────────────────────────────────────
# Векторні операції без numpy
# ─────────────────────────────────────────────────────────────────────────────

def cosine(left: Sequence[float], right: Sequence[float]) -> float:
    """Косинусна схожість; 0.0 для різних розмірностей (не «тихо» 1.0)."""
    a, b = _valid_vector(left), _valid_vector(right)
    if a is None or b is None or len(a) != len(b):
        return 0.0
    scale_a, scale_b = max(map(abs, a)), max(map(abs, b))
    if not scale_a or not scale_b:
        return 0.0
    a = [v / scale_a for v in a]
    b = [v / scale_b for v in b]
    denominator = math.sqrt(math.fsum(v*v for v in a) * math.fsum(v*v for v in b))
    if not denominator:
        return 0.0
    return max(-1.0, min(1.0, math.fsum(x*y for x, y in zip(a, b)) / denominator))


def top_k(query: Sequence[float], vectors: Iterable[tuple[str, Sequence[float]]],
          k: int = 10) -> list[tuple[str, float]]:
    """Bound ranking memory to k entries instead of materializing the corpus."""
    if k <= 0:
        return []
    return heapq.nlargest(k, ((key, cosine(query, vector)) for key, vector in vectors),
                          key=lambda item: item[1])


__all__ = [
    "BATCH",
    "MAX_TEXT",
    "EmbeddingResult",
    "EmbeddingService",
    "EmbeddingUnavailable",
    "cosine",
    "text_hash",
    "top_k",
]
