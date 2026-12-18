# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-05 QA-01 KV lifetime, fail-closed recovery and capacity validation.
# Remaining: physical recurrent/sliding-window model behavior and native ABI acceptance.
"""Керування KV-кешем: переиспользование префікса, скидання, статистика.

Навіщо це окремо: у діалозі кожен новий запит містить увесь попередній
контекст. Якщо декодувати його щоразу з нуля, агент платить секундами на
кожен крок. llama.cpp уміє продовжити обчислення з наявного кешу — треба
лише сказати йому, скільки токенів уже є і з якої позиції продовжувати.

Модуль зберігає «дзеркало» того, що зараз лежить у кеші:

* ``tokens`` — послідовність токенів у кеші;
* після нового промпту шукає найдовший спільний префікс;
* якщо він збігається — ріже кеш до нього й декодує лише хвіст.

Це класичний prefix caching; нічого екзотичного, зате дає помітне
прискорення на довгих діалогах, бо неалізована частина промпту
(системний блок + історія) не перераховується.
"""

from __future__ import annotations

import logging
import threading
from dataclasses import dataclass, field

from ._bindings import LlamaLibrary

LOG = logging.getLogger("blackchpok.native.kv")


class CacheError(RuntimeError):
    """Native cache identity or lifetime cannot be established."""


@dataclass
class CacheState:
    """Що зараз у KV-кеші."""

    tokens: list[int] = field(default_factory=list)
    #: Скільки запитів скористались наявним кешем.
    reuse_hits: int = 0
    #: Скільки токенів перераховано замість повторного використання.
    recomputed: int = 0
    #: Скільки токенів зекономлено завдяки переиспользованию.
    saved: int = 0

    def reset(self) -> None:
        self.tokens = []

    @property
    def length(self) -> int:
        return len(self.tokens)


class CacheManager:
    """Дзеркало KV-кешу конкретного контексту llama.cpp.

    Один екземпляр на :class:`~.engine.EngineContext`. Усі операції з
    рушієм серіалізовані зовнішнім ``threading.Lock`` — сам llama.cpp не
    потокобезпечний для одного контексту.
    """

    def __init__(self, lib: LlamaLibrary, ctx: int, *, capacity: int = 0,
                 lock=None) -> None:
        self._lib = lib
        self._ctx = ctx
        self._lock = lock if lock is not None else threading.RLock()
        self.state = CacheState()
        self.capacity = int(capacity or 0)
        self._dirty = False

    def invalidate(self) -> None:
        """Prevent retained references from using a freed native context."""
        with self._lock:
            self._ctx = 0
            self._dirty = True
            self.state.reset()

    def _require_live(self) -> None:
        if not self._ctx:
            raise CacheError("Native KV context has been released")

    def _memory(self):
        self._require_live()
        memory = self._lib.llama_get_memory(self._ctx)
        if not memory:
            raise CacheError("Native KV memory unavailable")
        return memory

    # ── стан ──────────────────────────────────────────────────────────────
    @property
    def length(self) -> int:
        return self.state.length

    def full(self) -> bool:
        """Чи кеш заповнений настільки, що новий промпт не влізе."""
        if not self.capacity:
            return False
        return self.state.length >= self.capacity

    def stats(self) -> dict[str, int]:
        with self._lock:
            return {
                "cached_tokens": self.state.length,
                "capacity": self.capacity,
                "reuse_hits": self.state.reuse_hits,
                "saved_tokens": self.state.saved,
                "recomputed_tokens": self.state.recomputed,
            }

    # ── операції ──────────────────────────────────────────────────────────
    def clear(self) -> None:
        """Повністю очистити кеш (нова розмова, зміна моделі)."""
        with self._lock:
            self._dirty = True
            self.state.reset()
            memory = self._memory()
            self._lib.llama_memory_clear(memory, True)
            position = int(self._lib.llama_memory_seq_pos_max(memory, 0))
            if position != -1:
                raise CacheError("Native KV memory did not clear")
            self._dirty = False

    def truncate(self, keep: int) -> int:
        """Лишити в кеші перші ``keep`` токенів; повернути фактичну довжину.

        Повернене значення — ДЖЕРЕЛО ІСТИНИ для виклику: якщо рушій не
        зміг відрізати хвіст і кеш довелось очистити, повертається 0, і
        промпт декодується заново. Раніше тут повертався «бажаний»
        ``keep`` навіть після повного очищення — і генерація йшла з
        порожнього кешу, даючи безглузді токени.
        """
        with self._lock:
            self._verify_against_engine()
            keep = max(0, min(int(keep), self.state.length))
            if keep == self.state.length:
                return keep
            if keep == 0:
                self.clear()
                return 0
            memory = self._memory()
            self._dirty = True
            removed = bool(self._lib.llama_memory_seq_rm(memory, 0, keep, -1))
            if not removed or int(self._lib.llama_memory_seq_pos_max(memory, 0)) != keep - 1:
                # Рушій не зміг відрізати хвіст — чистимо повністю, щоб не
                # отримати «брудний» контекст і хибні відповіді.
                LOG.debug("llama_memory_seq_rm відмовив — повне очищення")
                self.clear()
                return 0
            self.state.tokens = self.state.tokens[:keep]
            self._dirty = False
            return keep

    def resync(self) -> int:
        """Привести «дзеркало» до РЕАЛЬНОГО вмісту KV-кешу рушія.

        Навіщо це критично. ``llama_decode`` може повернути ``2``
        (``DECODE_ABORTED``), коли його перервав наш abort-callback. У цьому
        разі llama.cpp ЛИШАЄ в пам'яті вже пораховані ubatch-і (це прямо
        задокументовано в ``llama.h``: «processed ubatches will remain in the
        context's memory»), але наш ``prepare()`` про них не знає — він
        довіряє власній мітці (``state.tokens``).

        Заміряно на справжньому рушії (RTX 3060, Qwen2.5-Coder-14B): після
        скасування посеред prefill мітка показувала **0**, а
        ``llama_memory_seq_pos_max`` — **1535** (тобто в кеші лежало 1536
        токенів). Наступний хід брав ``skip = 0`` і декодував поверх наявних
        даних → ``llama_decode`` повертав ``-1`` («inconsistent sequence
        positions»), виняток летів у ``llm_client`` → ``LLMError`` → агент
        повторював ТУ САМУ зіпсовану генерацію, а контекст лишався
        зіпсованим до перезавантаження моделі. Ззовні це виглядало як
        «модель перестала відповідати / програма зависла».

        Повертає фактичну кількість токенів у кеші.
        """
        with self._lock:
            # After an aborted native decode, position alone cannot prove
            # which tokens were retained. Clear even if lengths match.
            self.clear()
            return 0

    def _verify_against_engine(self) -> None:
        """Звірити «дзеркало» з РЕАЛЬНОЮ позицією рушія перед новим промптом.

        Розсинхрон виникає після ``llama_decode`` з кодом ``2``
        (``DECODE_ABORTED``): рушій лишає в пам'яті вже пораховані ubatch-і,
        а наша мітка про них не знає (заміряно: мітка 0, реально 1536).

        Політика безпечна: якщо довжини розійшлись — ПОВНЕ очищення. Це
        коштує одного повторного prefill, але гарантує правильні позиції.
        Часткове «відновлення» неможливе: вміст обрізаних токенів нам
        невідомий, а позиції мусять бути точними.
        """
        self._require_live()
        if self._dirty:
            self.clear()
            return
        try:
            memory = self._memory()
            position = int(self._lib.llama_memory_seq_pos_max(memory, 0))
        except Exception:
            self.clear()
            return
        real = position + 1
        if position < -1 or real != self.state.length:
            self.clear()

    def prepare(self, tokens: list[int], *, reserve_logits: bool = False) -> int:
        """Підготувати кеш під новий промпт; повернути індекс початку декодування.

        Повернене значення ``skip`` означає: перші ``skip`` токенів уже
        лежать у кеші, декодувати треба з ``tokens[skip:]``. Значення
        завжди узгоджене з РЕАЛЬНИМ вмістом кешу після обрізання.
        """
        with self._lock:
            # ── Спершу звірка з рушієм ────────────────────────────────────
            # Мітка могла розійтись із реальним кешем (скасування посеред
            # decode лишає пораховані ubatch-і). Довіряти мітці наосліп
            # означало б декодувати з неправильної позиції — рушій відповідає
            # ``-1`` і контекст заклинює до перезавантаження моделі.
            self._verify_against_engine()
            if not tokens:
                self.clear()
                return 0
            if self.capacity and len(tokens) > self.capacity:
                raise CacheError("Prompt exceeds native KV capacity")
            common = self._common_prefix(self.state.tokens, tokens)
            # Generation needs fresh last-position logits, even on a full
            # prefix hit. Make that decision before truncation and accounting.
            if reserve_logits:
                common = min(common, len(tokens) - 1)
            actual = self.state.length
            if common < actual:
                actual = self.truncate(common)
            if actual:
                self.state.reuse_hits += 1
                self.state.saved += actual
            self.state.recomputed += max(0, len(tokens) - actual)
            return actual

    def committed(self, tokens: list[int]) -> None:
        """Зафіксувати, що токени справді декодовані й лежать у кеші."""
        with self._lock:
            self._require_live()
            if self._dirty or (self.capacity and self.state.length + len(tokens) > self.capacity):
                self._dirty = True
                raise CacheError("Cannot commit unverified native KV tokens")
            self.state.tokens.extend(tokens)

    def set_tokens(self, tokens: list[int]) -> None:
        """Задати вміст кешу явно (після повного перерахунку)."""
        with self._lock:
            self._require_live()
            if self._dirty or (self.capacity and len(tokens) > self.capacity):
                self._dirty = True
                raise CacheError("Cannot set unverified native KV tokens")
            self.state.tokens = list(tokens)

    @staticmethod
    def _common_prefix(left: list[int], right: list[int]) -> int:
        limit = min(len(left), len(right))
        index = 0
        while index < limit and left[index] == right[index]:
            index += 1
        return index

    # ── діагностика ───────────────────────────────────────────────────────
    def describe(self) -> str:
        data = self.stats()
        used = data["cached_tokens"]
        total = data["capacity"] or used
        percent = (used / total * 100) if total else 0.0
        return (f"KV: {used}/{total} токенів ({percent:.0f}%) · "
                f"переиспользовано {data['saved_tokens']}")


def estimate_kv_bytes(layers: int, kv_heads: int, head_dim: int,
                      ctx: int, bytes_per_element: float = 2.0) -> int:
    """Оцінити обсяг KV-кешу в байтах (для показу й планування)."""
    if min(layers, kv_heads, head_dim, ctx) <= 0:
        return 0
    return int(layers * kv_heads * head_dim * 2 * ctx * bytes_per_element)


__all__ = ["CacheError", "CacheManager", "CacheState", "estimate_kv_bytes"]
