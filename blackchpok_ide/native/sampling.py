# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-05 QA-01 sampler ownership, request parameter isolation and stop boundaries.
# Remaining: exact native ABI, grammar backend compatibility and GPU acceptance.
"""Параметри семплінгу й побудова ланцюжка семплерів llama.cpp.

Чому окремий модуль: параметри генерації — це те, що користувач міняє
найчастіше, і саме тут найлегше зробити «фільтр, що нічого не фільтрує».
Тому всі значення валідуються, а порядок семплерів фіксований і пояснений.

Порядок (як у llama.cpp і як радять автори квантизованих моделей):

    penalties → top_k → top_p → min_p → temp → dist

``penalties`` стоять першими, бо штраф має застосовуватись до сирих
логітів; ``temp`` — останнім перед випадковим вибором, інакше вона
масштабує вже відфільтрований розподіл і спотворює top_p.
"""

from __future__ import annotations

import logging
import math
import threading
import random
from dataclasses import dataclass, field, replace
from typing import Any

from ._abi import FLASH_ATTN
from ._bindings import LlamaLibrary

LOG = logging.getLogger("blackchpok.native.sampling")

#: Межі, за які користувач не може вийти (щоб не зламати генерацію).
LIMITS = {
    "temperature": (0.0, 5.0),
    "top_p": (0.0, 1.0),
    "top_k": (0, 1_000_000),
    "min_p": (0.0, 1.0),
    "repeat_penalty": (0.0, 4.0),
    "repeat_last_n": (-1, 100_000),
    "presence_penalty": (-2.0, 2.0),
    "frequency_penalty": (-2.0, 2.0),
    "max_tokens": (1, 1_000_000),
}

DEFAULT_STOP = ("<|im_end|>", "<|endoftext|>", "<|eot_id|>", "</s>")


def _validated_stops(stops) -> tuple[str, ...]:
    if stops is None:
        return ()
    if isinstance(stops, str):
        stops = (stops,)
    if not isinstance(stops, (list, tuple)) or len(stops) > 64:
        raise ValueError("Invalid stop sequence list")
    if any(not isinstance(item, str) or len(item) > 1024 for item in stops):
        raise ValueError("Invalid stop sequence")
    return tuple(dict.fromkeys(item for item in stops if item))


@dataclass
class SamplingParams:
    """Параметри генерації одного запиту."""

    temperature: float = 0.7
    top_p: float = 0.95
    top_k: int = 40
    min_p: float = 0.05
    repeat_penalty: float = 1.1
    repeat_last_n: int = 64
    presence_penalty: float = 0.0
    frequency_penalty: float = 0.0
    max_tokens: int = 1024
    seed: int = -1
    stop: tuple[str, ...] = field(default_factory=tuple)
    grammar: str = ""
    strict_output_reserve: bool = False
    isolated_context: bool = False

    def normalised(self) -> "SamplingParams":
        """Return request-local normalized settings; reject invalid grammar/stops."""
        result = replace(self)
        defaults = SamplingParams()
        def clamp(value: float, key: str) -> float:
            low, high = LIMITS[key]
            try:
                number = float(value)
            except (ValueError, TypeError, OverflowError):
                number = float(getattr(defaults, key))
            if not math.isfinite(number):
                number = float(getattr(defaults, key))
            return max(low, min(high, number))

        for key in LIMITS:
            value = clamp(getattr(result, key), key)
            if key in ("top_k", "repeat_last_n", "max_tokens"):
                value = int(value)
            setattr(result, key, value)
        if result.repeat_penalty <= 0:
            result.repeat_penalty = 1.0
        try:
            seed = int(result.seed)
        except (ValueError, TypeError, OverflowError):
            seed = -1
        result.seed = seed if 0 <= seed < 0xffffffff else random.randint(0, 2**31 - 1)
        result.stop = _validated_stops(result.stop)
        if type(result.strict_output_reserve) is not bool or type(result.isolated_context) is not bool:
            raise ValueError("Expected explicit output reserve and context isolation policy")
        if (not isinstance(result.grammar, str) or "\x00" in result.grammar
                or len(result.grammar.encode("utf-8")) > 65536):
            raise ValueError("Invalid or oversized native grammar")
        return result

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> "SamplingParams":
        """Створити зі словника, ігноруючи невідомі ключі."""
        known = {field_name for field_name in cls.__dataclass_fields__}
        payload = {key: value for key, value in (data or {}).items() if key in known}
        if "stop" in payload and isinstance(payload["stop"], str):
            payload["stop"] = (payload["stop"],)
        return cls(**payload).normalised()

    def to_dict(self) -> dict[str, Any]:
        return {
            "temperature": self.temperature,
            "top_p": self.top_p,
            "top_k": self.top_k,
            "min_p": self.min_p,
            "repeat_penalty": self.repeat_penalty,
            "repeat_last_n": self.repeat_last_n,
            "presence_penalty": self.presence_penalty,
            "frequency_penalty": self.frequency_penalty,
            "max_tokens": self.max_tokens,
            "seed": self.seed,
            "stop": list(self.stop),
            "grammar": self.grammar,
            "strict_output_reserve": self.strict_output_reserve,
            "isolated_context": self.isolated_context,
        }

    def describe(self) -> str:
        """Короткий підпис для інтерфейсу."""
        mode = "greedy" if self.temperature <= 0 else f"T={self.temperature:g}"
        return f"{mode} · top_p {self.top_p:g} · top_k {self.top_k}"


class GrammarUnsupported(RuntimeError):
    """Граматика несумісна з цією збіркою llama.cpp.

    Заміряно на build b12129: ``root ::= [A-C]+`` працює, а
    ``root ::= "AAA" | "BBB"`` валить процес C++-винятком
    (``OSError 0xe06d7363``) під час ``llama_sampler_sample``, хоч сам
    ``llama_sampler_init_grammar`` повертає валідний вказівник. Тобто
    перевірити граматику «на березі» неможливо — тільки під час семплінгу.
    """


class SamplerChain:
    """Ланцюжок семплерів llama.cpp із коректним звільненням пам'яті."""

    def __init__(self, lib: LlamaLibrary, params: SamplingParams, *,
                 n_vocab: int = 0, vocab: int = 0) -> None:
        self._lib = lib
        self.params = params.normalised()
        # Словник потрібен ДО побудови ланцюжка: граматика
        # (``llama_sampler_init_grammar``) бере його першим аргументом.
        # Раніше ``attach_vocab`` викликався після ``_build``, тому
        # граматика отримувала 0 і не працювала зовсім.
        self._vocab = int(vocab)
        self._n_vocab = int(n_vocab)
        self._grammar = bool(self.params.grammar.strip())
        self._chain = 0
        self._lock = threading.RLock()
        try:
            self._build()
        except BaseException:
            self.free()
            raise

    def _add(self, handle) -> None:
        if not handle:
            raise RuntimeError("Native sampler initialization returned no handle")
        try:
            self._lib.llama_sampler_chain_add(self._chain, handle)
        except BaseException:
            self._lib.llama_sampler_free(handle)
            raise

    def _require_live(self) -> None:
        if not self._chain:
            raise RuntimeError("Native sampler chain has been released")

    def _build(self) -> None:
        lib = self._lib
        settings = lib.llama_sampler_chain_default_params()
        chain = lib.llama_sampler_chain_init(settings)
        if not chain:
            raise RuntimeError("Не вдалось створити ланцюжок семплерів.")
        self._chain = chain
        params = self.params

        # Граматика мусить стояти ПЕРЕД вибором токена в будь-якому режимі —
        # зокрема при температурі 0. Раніше тут був ранній ``return`` для
        # greedy, і граматика просто не додавалась: модель відповідала
        # вільним текстом попри обмеження.
        if self._grammar:
            self._add(self._grammar_sampler())
        if params.repeat_penalty != 1.0 or params.presence_penalty or params.frequency_penalty:
            if self._n_vocab <= 0:
                raise RuntimeError("Native penalties require a valid vocabulary size")
            self._add(lib.llama_sampler_init_penalties(
                self._n_vocab, params.repeat_last_n, params.repeat_penalty,
                params.frequency_penalty, params.presence_penalty))
        if params.temperature <= 0.0:
            self._add(lib.llama_sampler_init_greedy())
            return
        if params.top_k > 0:
            self._add(lib.llama_sampler_init_top_k(params.top_k))
        if params.top_p < 1.0:
            self._add(lib.llama_sampler_init_top_p(params.top_p, 1))
        if params.min_p > 0.0:
            self._add(lib.llama_sampler_init_min_p(params.min_p, 1))
        self._add(lib.llama_sampler_init_temp(params.temperature))
        self._add(lib.llama_sampler_init_dist(params.seed))

    def _grammar_sampler(self) -> int:
        if not self._vocab:
            raise GrammarUnsupported("Native grammar requires a valid vocabulary")
        try:
            handle = self._lib.llama_sampler_init_grammar(
                self._vocab, self.params.grammar.strip().encode("utf-8"), b"root")
        except Exception as exc:
            raise GrammarUnsupported("Native grammar initialization failed") from exc
        if not handle:
            raise GrammarUnsupported("Native grammar rejected by backend")
        return int(handle)

    def attach_vocab(self, vocab: int, *, n_vocab: int = 0) -> None:
        """Запам'ятати словник (для діагностики й повторного використання)."""
        self._vocab = int(vocab)
        if n_vocab:
            self._n_vocab = int(n_vocab)

    @property
    def handle(self) -> int:
        return self._chain

    @property
    def size(self) -> int:
        with self._lock:
            return int(self._lib.llama_sampler_chain_n(self._chain)) if self._chain else 0

    def sample(self, ctx: int, index: int = -1) -> int:
        with self._lock:
            self._require_live()
            if not ctx:
                raise RuntimeError("Native sampling requires a live context")
            try:
                token = int(self._lib.llama_sampler_sample(self._chain, ctx, index))
            except OSError as exc:
                if self._grammar:
                    raise GrammarUnsupported("Native grammar sampling failed") from exc
                raise
            if token < 0 or (self._n_vocab > 0 and token >= self._n_vocab):
                raise RuntimeError("Native sampler returned an invalid token ID")
            return token

    def accept(self, token: int) -> None:
        with self._lock:
            self._require_live()
            if token < 0 or (self._n_vocab > 0 and token >= self._n_vocab):
                raise RuntimeError("Invalid token for native sampler")
            try:
                self._lib.llama_sampler_accept(self._chain, token)
            except OSError as exc:
                if self._grammar:
                    raise GrammarUnsupported("Native grammar acceptance failed") from exc
                raise

    def reset(self) -> None:
        with self._lock:
            self._require_live()
            self._lib.llama_sampler_reset(self._chain)

    def free(self) -> None:
        with self._lock:
            if self._chain:
                handle, self._chain = self._chain, 0
                self._lib.llama_sampler_free(handle)

    def __enter__(self) -> "SamplerChain":
        return self

    def __exit__(self, *_exc: object) -> None:
        self.free()

    def __del__(self) -> None:                       # pragma: no cover - страховка
        try:
            self.free()
        except Exception:                            # noqa: BLE001
            pass


def flash_attn_value(mode: str) -> int:
    """Перевести ``on/off/auto`` у значення ``llama_flash_attn_type``."""
    return FLASH_ATTN.get((mode or "auto").strip().lower(), FLASH_ATTN["auto"])


class StopMatcher:
    """Детектор стоп-послідовностей у потоці тексту.

    Потрібен, щоб не віддавати користувачу службові токени на кшталт
    ``<|im_end|>`` і водночас не «з'їсти» легітимний текст, який лише
    починається так само. Тому тримаємо хвіст довжиною в найдовший стоп.
    """

    def __init__(self, stops: tuple[str, ...] | list[str] | None = None) -> None:
        self.stops = _validated_stops(stops)
        self._buffer = ""
        self._max = max((len(item) for item in self.stops), default=0)
        self.matched = ""

    def feed(self, text: str) -> str:
        """Додати текст; повернути безпечну частину (без хвоста-кандидата)."""
        if self.matched:
            return ""
        if not self.stops:
            return text
        self._buffer += text
        matches = [(pos, -len(stop), stop) for stop in self.stops
                   if (pos := self._buffer.find(stop)) >= 0]
        if matches:
            position, _, self.matched = min(matches)
            safe = self._buffer[:position]
            self._buffer = ""
            return safe
        if self._max <= 1:
            safe, self._buffer = self._buffer, ""
            return safe
        # Хвіст, який ще може стати початком стопа, лишаємо в буфері.
        keep = 0
        for size in range(min(self._max - 1, len(self._buffer)), 0, -1):
            tail = self._buffer[-size:]
            if any(stop.startswith(tail) for stop in self.stops):
                keep = size
                break
        if keep:
            safe = self._buffer[:-keep]
            self._buffer = self._buffer[-keep:]
            return safe
        safe, self._buffer = self._buffer, ""
        return safe

    def flush(self) -> str:
        """Віддати залишок буфера після завершення генерації."""
        rest, self._buffer = self._buffer, ""
        return rest

    @property
    def stopped(self) -> bool:
        return bool(self.matched)


__all__ = [
    "DEFAULT_STOP",
    "GrammarUnsupported",
    "LIMITS",
    "SamplerChain",
    "SamplingParams",
    "StopMatcher",
    "flash_attn_value",
]
