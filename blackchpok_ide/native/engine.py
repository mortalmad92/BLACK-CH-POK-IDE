# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-02/05 SEC-01 native prompt admission and terminal tool dispatch.
# Pass 62: model/context/projector lifetime ownership across generation and embeddings.
# Pass 64: loaded GGUF revision and deterministic partial-constructor cleanup.
# Pass 65: release unsuccessful load attempts before retry; publish only on success.
# Remaining: bridge/API selection atomicity, read-only handle access, prefill cancellation and physical GPU acceptance.
"""Ядро власного рушія: завантаження моделі, генерація, streaming, скасування.

Це серце BLACKCHPOK NATIVE INFERENCE ENGINE. Тут немає жодного зовнішнього
сервера: модель вантажиться в пам'ять процесу IDE, а токени генеруються
викликами ``llama_decode``.

Ключові рішення, які варто знати при читанні коду:

* **Один контекст на модель.** llama.cpp не дає паралелити декодування в
  межах одного контексту, тому всі запити серіалізуються ``threading.Lock``.
  Паралелізм дається іншим: генерація крутиться у фоновому потоці, а UI
  отримує токени через callback.
* **Скасування — через abort callback рушія.** Просте «перестати читати
  потік» не зупиняє обчислення: llama_decode вже всередині. Тому
  ставимо колбек, який повертає ``True``, і рушій сам перериває граф.
* **KV-кеш переиспользується.** Другий запит у тому ж діалозі декодує
  тільки новий хвіст (див. :mod:`.kv`).
* **Нічого не вигадуємо про GPU.** Шари offload-яться рівно на стільки,
  скільки попросив виклик; фактичне використання VRAM показує телеметрія
  ``nvidia-smi``, а не наши слова.
"""

from __future__ import annotations

import ctypes
import copy
import gc
import logging
import math
import os
import threading
import time
from contextlib import contextmanager
from dataclasses import dataclass, field, replace
from pathlib import Path
from typing import Any, Callable, Iterable, Iterator

from . import _abi, gguf, inspect as inspect_mod
from .vision import MtmdVision
from ._bindings import LlamaLibrary, NativeUnavailable, load_library
from .kv import CacheManager
from .embeddings import MAX_REQUEST_TEXTS, MAX_VECTOR_VALUES, model_revision, PRESERVE_GENERATION_KV
from .sampling import (
    GrammarUnsupported,
    SamplerChain,
    SamplingParams,
    StopMatcher,
    flash_attn_value,
)
from .tokenizer import Tokenizer

LOG = logging.getLogger("blackchpok.native.engine")

#: Скільки разів пробуємо зменшити контекст, якщо рушій не зміг виділити пам'ять.
OOM_RETRIES = 3
#: Мінімальний контекст, нижче якого не опускаємось.
MIN_CTX = 512

#: Скільки токенів контексту вважаємо «робочим» розміром.
#:
#: Заміряно 21.11.2026 на цій машині (RTX 3060 + 64 ГБ RAM, кеш у RAM):
#:
#:   токенів   час першої відповіді   швидкість
#:      2 000            3.6 с          560 т/с
#:      8 000           12.2 с          654 т/с
#:     16 000           23.0 с          695 т/с
#:     32 000           68.7 с          466 т/с
#:     64 000          229.5 с          279 т/с
#:
#: Тобто КОНТЕКСТ ПРАЦЮЄ ДО 131 072 (і навіть 262 144 завантажується), але
#: заповнювати його повністю — марно: 64k токенів це майже 4 хвилини
#: очікування на КОЖЕН запит. Тому рушій виділяє великий контекст (щоб
#: ніколи не впертись у стіну), а агент заповнює його в межах, де робота
#: лишається швидкою.
WORKING_CONTEXT_TOKENS = 32_768

#: Скільки байтів KV-кешу припадає на ОДИН токен (заміряно на 14B Q4).
#:
#: Формула з llama.cpp: ``2 (K і V) × шари × kv_heads × head_dim × байти``.
#: Для Qwen2.5-14B це ≈0.25 МБ на токен при f16 і ≈0.125 МБ при q8_0.
#: Число потрібне лише для ОЦІНКИ «чи влізе»: справжню перевірку робить
#: сам рушій при створенні контексту.
KV_BYTES_F16_PER_TOKEN = 256 * 1024

#: Те саме для q8_0-кешу (удвічі компактніший).
#:
#: Заміряно 21.11.2026: ctx 131 072 із q8_0 у RAM лишає 30.7 ГБ вільної RAM,
#: тобто на цій машині реально вміщається й 196 608 токенів.
KV_BYTES_Q8_PER_TOKEN = 128 * 1024

#: Розміри контексту, які пробуємо — від найбільшого до найменшого.
_CONTEXT_LADDER: tuple[int, ...] = (
    131_072, 98_304, 65_536, 49_152, 32_768, 24_576, 16_384, 8_192, 4_096,
)


def _free_ram_bytes() -> int:
    """Use the existing cross-platform available physical RAM probe."""
    try:
        from ..hardware import GB, _memory_gb
        total, available = _memory_gb()
        if math.isfinite(total) and math.isfinite(available) and total > 0:
            return int(max(0.0, min(total, available)) * GB)
    except Exception:
        LOG.debug("Available RAM probe failed", exc_info=True)
    return 0


def _free_vram_bytes() -> int:
    """Скільки вільної відеопам'яті (байти) — через nvidia-smi."""
    try:
        import subprocess

        out = subprocess.run(
            ["nvidia-smi", "--query-gpu=memory.free",
             "--format=csv,noheader,nounits"],
            capture_output=True, text=True, timeout=8).stdout.strip()
        first = out.splitlines()[0].strip() if out else ""
        return int(first) * 1024 * 1024 if first.isdigit() else 0
    except Exception:                                 # noqa: BLE001
        return 0


def _best_context(path: Path, *, gpu_layers: int = 0,
                  cache_type_k: str = "q8_0", cache_type_v: str = "q8_0",
                  offload_kqv: bool = False) -> int:
    """Estimate automatic capacity for the selected placement and KV formats.

    This is advisory: model allocation is still the final authority.
    Reserve memory for weights and runtime overhead before budgeting KV.
    Never borrow VRAM for a CPU KV cache or assume GPU memory is additive.
    """
    from ..hardware import GB, RUNTIME_OVERHEAD_GB

    try:
        report = inspect_mod.inspect(Path(path))
    except Exception:
        report = inspect_mod.ModelReport()
    ceiling = min(report.context_train or 32_768, _CONTEXT_LADDER[0])
    ceiling = max(1, ceiling)
    ram = _free_ram_bytes() / GB
    vram = _free_vram_bytes() / GB if gpu_layers else 0.0
    if not ram:
        return min(4096, ceiling)
    try:
        weights = Path(path).stat().st_size / GB
    except OSError:
        weights = report.file_size_gb
    # A positive offload request cannot imply more than all model layers.
    # If GPU capacity or layer geometry is unknown, reserve full CPU weights.
    share = (1.0 if gpu_layers == -1 else
             min(1.0, gpu_layers / report.layer_count) if report.layer_count > 0 else 0.0)
    if not vram:
        share = 0.0
    ram_budget = max(0.0, min(ram * 0.8, ram - 2.0))
    gpu_budget = max(0.0, min(vram * 0.9, vram - 0.5))
    cpu_weights = weights * (1.0 - share)
    gpu_weights = weights * share
    candidates = sorted({ceiling, *(_CONTEXT_LADDER), 2048, 1024, MIN_CTX},
                        reverse=True)
    for candidate in candidates:
        if candidate > ceiling:
            continue
        kv = inspect_mod.kv_cache_gb(report, candidate, cache_type_k,
                                     value_cache_type=cache_type_v)
        gpu_kv = kv * share if offload_kqv else 0.0
        ram_need = cpu_weights + kv - gpu_kv + RUNTIME_OVERHEAD_GB
        gpu_need = gpu_weights + gpu_kv + (RUNTIME_OVERHEAD_GB if share else 0.0)
        if ram_need <= ram_budget and gpu_need <= gpu_budget:
            return candidate
    # A minimal native attempt is retained; failure must not be reported as fit.
    return min(MIN_CTX, ceiling)


class EngineError(RuntimeError):
    """Помилка рушія: модель не завантажена, декодування зірвалось тощо."""


class NativeInputError(EngineError):
    """Request is invalid for the selected native model; do not retry elsewhere."""


class GenerationCancelled(EngineError):
    """Генерацію скасував користувач."""


@dataclass
class LoadOptions:
    """Параметри завантаження моделі в пам'ять."""

    n_ctx: int = 0
    n_gpu_layers: int = 0
    n_batch: int = 1024
    n_ubatch: int = 512
    n_threads: int = 0
    n_threads_batch: int = 0
    flash_attn: str = "auto"
    #: Тип KV-кешу. ``q8_0`` — удвічі компактніший за ``f16``, і саме він
    #: дозволяє тримати 131 072–196 608 токенів у RAM (заміряно 21.11.2026).
    cache_type_k: str = "q8_0"
    cache_type_v: str = "q8_0"
    #: Тримати KV-кеш в ОПЕРАТИВНІЙ пам'яті, а не на відеокарті.
    #:
    #: Вибір користувача (21.11.2026): «а з кешем у RAM — навіть 196 608,
    #: цей варіант мені більше подобається».
    #:
    #: Що це дає (заміряно на RTX 3060 12 ГБ + 64 ГБ RAM, модель 14B Q4):
    #:
    #:   кеш на GPU (True):  ctx 16 384  → 11.9 / 12.3 ГБ VRAM — УПРИТУЛ,
    #:                       будь-яке збільшення контексту падає з OOM;
    #:   кеш у RAM (False):  ctx 131 072 →  9.9 ГБ VRAM, 30.7 ГБ RAM вільно.
    #:
    #: Тобто відеокарта звільняється під саму модель та інші програми, а
    #: контекст зростає у ВІСІМ разів. Плата — трохи повільніше декодування
    #: (7.0 с проти 5.3 с на завантаженні), для агентської роботи непомітно.
    offload_kqv: bool = False
    mmproj_path: str = ""
    embeddings: bool = False
    use_mmap: bool = True
    use_mlock: bool = False
    #: Тримати інструменти для localhost: доки вантажиться модель, IDE може
    #: показати прогрес, а не «зависнути».
    verify_tensors: bool = False
    #: MTP-шари (speculative) — вмикаємо лише якщо модель їх має.
    load_mtp: bool = True

    def validated(self) -> "LoadOptions":
        """Validate before C integer conversion or eviction of a working model."""
        bounds = {"n_ctx": (0, 2_097_152), "n_gpu_layers": (-1, 65536),
                  "n_batch": (1, 65536), "n_ubatch": (1, 65536),
                  "n_threads": (0, 1024), "n_threads_batch": (0, 1024)}
        for name, (low, high) in bounds.items():
            value = getattr(self, name)
            if type(value) is not int or not low <= value <= high:
                raise NativeInputError(f"Invalid native load option: {name}")
        if self.flash_attn not in _abi.FLASH_ATTN:
            raise NativeInputError("Invalid native flash attention mode")
        for name in ("cache_type_k", "cache_type_v"):
            if getattr(self, name) not in _abi.GGML_TYPE:
                raise NativeInputError(f"Invalid native KV cache type: {name}")
        for name in ("offload_kqv", "embeddings", "use_mmap", "use_mlock",
                     "verify_tensors", "load_mtp"):
            if type(getattr(self, name)) is not bool:
                raise NativeInputError(f"Invalid native boolean option: {name}")
        if not isinstance(self.mmproj_path, str) or "\x00" in self.mmproj_path:
            raise NativeInputError("Invalid native projector path")
        batch = min(self.n_batch, self.n_ctx) if self.n_ctx else self.n_batch
        return replace(self, n_batch=batch, n_ubatch=min(self.n_ubatch, batch))

    def to_dict(self) -> dict[str, Any]:
        return {
            "n_ctx": self.n_ctx,
            "n_gpu_layers": self.n_gpu_layers,
            "n_batch": self.n_batch,
            "n_ubatch": self.n_ubatch,
            "n_threads": self.n_threads,
            "n_threads_batch": self.n_threads_batch,
            "flash_attn": self.flash_attn,
            "cache_type_k": self.cache_type_k,
            "cache_type_v": self.cache_type_v,
            "offload_kqv": self.offload_kqv,
            "mmproj_path": self.mmproj_path,
            "embeddings": self.embeddings,
            "use_mmap": self.use_mmap,
            "use_mlock": self.use_mlock,
            "verify_tensors": self.verify_tensors,
            "load_mtp": self.load_mtp,
        }


@dataclass
class GenerationStats:
    """Виміряні числа одного запиту (не оцінки)."""

    prompt_tokens: int = 0
    generated_tokens: int = 0
    prefill_ms: float = 0.0
    decode_ms: float = 0.0
    total_ms: float = 0.0
    cached_tokens: int = 0
    cancelled: bool = False
    stopped_by: str = ""

    @property
    def tokens_per_second(self) -> float:
        if self.decode_ms <= 0 or self.generated_tokens <= 0:
            return 0.0
        return self.generated_tokens / (self.decode_ms / 1000.0)

    @property
    def prompt_tokens_per_second(self) -> float:
        fresh = max(0, self.prompt_tokens - self.cached_tokens)
        if self.prefill_ms <= 0 or fresh <= 0:
            return 0.0
        return fresh / (self.prefill_ms / 1000.0)

    @property
    def time_to_first_token_ms(self) -> float:
        return self.prefill_ms

    def to_dict(self) -> dict[str, Any]:
        return {
            "prompt_tokens": self.prompt_tokens,
            "generated_tokens": self.generated_tokens,
            "prefill_ms": round(self.prefill_ms, 1),
            "decode_ms": round(self.decode_ms, 1),
            "total_ms": round(self.total_ms, 1),
            "cached_tokens": self.cached_tokens,
            "tokens_per_second": round(self.tokens_per_second, 2),
            "prompt_tokens_per_second": round(self.prompt_tokens_per_second, 2),
            "time_to_first_token_ms": round(self.time_to_first_token_ms, 1),
            "cancelled": self.cancelled,
            "stopped_by": self.stopped_by,
        }


@dataclass
class GenerationResult:
    """Повний результат генерації."""

    text: str = ""
    tokens: list[int] = field(default_factory=list)
    stats: GenerationStats = field(default_factory=GenerationStats)
    finish_reason: str = "stop"
    tool_calls: list[dict[str, Any]] = field(default_factory=list)
    model: str = ""

    def to_dict(self) -> dict[str, Any]:
        return {
            "text": self.text,
            "tokens": self.tokens,
            "stats": self.stats.to_dict(),
            "finish_reason": self.finish_reason,
            "tool_calls": self.tool_calls,
            "model": self.model,
        }


# ─────────────────────────────────────────────────────────────────────────────
# Завантажена модель
# ─────────────────────────────────────────────────────────────────────────────

class LoadedModel:
    """Модель у пам'яті + її словник і шаблон чату.

    Один екземпляр обслуговує один контекст. Перемикання моделі означає
    ``unload`` цієї та ``load`` нової — інакше VRAM/RAM подвоюються.
    """

    def __init__(self, lib: LlamaLibrary, path: Path, options: LoadOptions,
                 *, report: inspect_mod.ModelReport | None = None) -> None:
        self.lib = lib
        self.path = Path(path)
        self.options = options.validated()
        self.report = report
        self.handle = 0
        self.vocab = 0
        self.tokenizer: Tokenizer | None = None
        self.load_ms = 0.0
        self.loaded_at = 0.0
        try:
            self.revision = model_revision(self.path)
            self._load()
            if model_revision(self.path) != self.revision:
                raise EngineError("GGUF changed during loading")
        except BaseException:
            self.free()
            raise

    # ── завантаження ──────────────────────────────────────────────────────
    def _load(self) -> None:
        lib = self.lib
        params = lib.llama_model_default_params()
        # ``-1`` в llama.cpp означає «усі шари + вихідний шар». Значення
        # рівне ``layer_count`` кладе на GPU лише блоки трансформера й
        # лишає lm_head на CPU — це помітно повільніше (25.6 проти 31.2
        # ток/с для 14B Q4_K_M). Тому нормалізуємо «всі шари» у ``-1``.
        layers = int(self.options.n_gpu_layers)
        if layers == 0:
            params.n_gpu_layers = 0
        elif layers < 0:
            params.n_gpu_layers = -1
        elif self.report is not None and self.report.layer_count and \
                layers >= self.report.layer_count:
            params.n_gpu_layers = -1
        else:
            params.n_gpu_layers = layers
        params.use_extra_bufts = True
        params.check_tensors = bool(self.options.verify_tensors)
        params.load_mtp = bool(self.options.load_mtp)
        params.load_mode = (_abi.LOAD_MODE["mmap"] if self.options.use_mmap
                            else _abi.LOAD_MODE["none"])
        if self.options.use_mlock:
            params.load_mode = _abi.LOAD_MODE["mmap_mlock"]
        started = time.perf_counter()
        handle = lib.llama_model_load_from_file(str(self.path).encode("utf-8"), params)
        self.load_ms = (time.perf_counter() - started) * 1000.0
        if not handle:
            raise EngineError(
                f"Рушій не зміг завантажити модель: {self.path.name}. "
                "Перевір цілісність файлу й вільну пам'ять.")
        self.handle = handle
        self.vocab = lib.llama_model_get_vocab(handle)
        self.tokenizer = Tokenizer(lib, self.vocab)
        self.loaded_at = time.time()

    # ── інформація ────────────────────────────────────────────────────────
    def describe(self) -> str:
        buffer = ctypes.create_string_buffer(512)
        self.lib.llama_model_desc(self.handle, buffer, 512)
        return buffer.value.decode("utf-8", "replace")

    @property
    def parameter_count(self) -> int:
        return int(self.lib.llama_model_n_params(self.handle))

    @property
    def layer_count(self) -> int:
        return int(self.lib.llama_model_n_layer(self.handle))

    @property
    def context_train(self) -> int:
        return int(self.lib.llama_model_n_ctx_train(self.handle))

    @property
    def chat_template(self) -> str:
        raw = self.lib.llama_model_chat_template(self.handle, None)
        return (raw or b"").decode("utf-8", "replace")

    def meta(self) -> dict[str, str]:
        """Метадані з рушія (не з файлу) — для діагностики."""
        lib = self.lib
        count = int(lib.llama_model_meta_count(self.handle))
        result: dict[str, str] = {}
        key_buffer = ctypes.create_string_buffer(256)
        value_buffer = ctypes.create_string_buffer(4096)
        for index in range(min(count, 200)):
            if lib.llama_model_meta_key_by_index(self.handle, index, key_buffer,
                                                 len(key_buffer)) < 0:
                continue
            if lib.llama_model_meta_val_str_by_index(self.handle, index, value_buffer,
                                                     len(value_buffer)) < 0:
                continue
            key = key_buffer.value.decode("utf-8", "replace")
            result[key] = value_buffer.value.decode("utf-8", "replace")
        return result

    def free(self) -> None:
        tokenizer = getattr(self, "tokenizer", None)
        if tokenizer is not None:
            tokenizer.invalidate()
        if self.handle:
            self.lib.llama_model_free(self.handle)
            self.handle = 0
            self.vocab = 0
            self.tokenizer = None

    def __del__(self) -> None:                       # pragma: no cover - страховка
        try:
            self.free()
        except Exception:                            # noqa: BLE001
            pass


# ─────────────────────────────────────────────────────────────────────────────
# Контекст (одна сесія декодування)
# ─────────────────────────────────────────────────────────────────────────────

class EngineContext:
    """Контекст декодування: KV-кеш, потоки, скасування."""

    def __init__(self, model: LoadedModel, *, options: LoadOptions | None = None) -> None:
        self.model = model
        self.lib = model.lib
        self.options = (options if options is not None else model.options).validated()
        self.handle = 0
        self.cache: CacheManager | None = None
        self._lock = threading.RLock()
        self._cancel = threading.Event()
        self._aborted = False
        # Тримаємо посилання на C-колбек: інакше Python збере збирач сміття,
        # і рушій викличе звільнену пам'ять.
        self._abort_cb = _AbortCallback(self)
        try:
            self._create()
        except BaseException:
            self.free()
            raise

    def _create(self) -> None:
        lib = self.lib
        options = self.options
        ctx_params = lib.llama_context_default_params()
        if options.n_ctx <= 0:
            raise NativeInputError("Native context must have explicit positive capacity")
        ctx_params.n_ctx = int(options.n_ctx)
        ctx_params.n_batch = min(options.n_batch, options.n_ctx)
        ctx_params.n_ubatch = min(options.n_ubatch, ctx_params.n_batch)
        ctx_params.n_seq_max = 1
        ctx_params.n_threads = int(options.n_threads or max(1, os.cpu_count() or 4))
        ctx_params.n_threads_batch = int(options.n_threads_batch or ctx_params.n_threads)
        ctx_params.flash_attn_type = flash_attn_value(options.flash_attn)
        ctx_params.type_k = _abi.GGML_TYPE.get(options.cache_type_k, _abi.GGML_TYPE["f16"])
        ctx_params.type_v = _abi.GGML_TYPE.get(options.cache_type_v, _abi.GGML_TYPE["f16"])
        ctx_params.offload_kqv = bool(options.offload_kqv)
        ctx_params.embeddings = bool(options.embeddings)
        ctx_params.no_perf = False
        handle = lib.llama_init_from_model(self.model.handle, ctx_params)
        if not handle:
            raise EngineError(
                f"Не вдалось створити контекст на {options.n_ctx} токенів. "
                "Спробуй менший контекст або менший offload на GPU.")
        self.handle = handle
        self._actual_context = int(lib.llama_n_ctx(handle))
        if self._actual_context <= 0:
            raise EngineError("Native context reports invalid capacity")
        self.cache = CacheManager(lib, handle, capacity=self._actual_context, lock=self._lock)
        lib.llama_set_abort_callback(handle, self._abort_cb.pointer, None)

    # ── властивості ───────────────────────────────────────────────────────
    @property
    def n_ctx(self) -> int:
        return self._actual_context if self.handle else 0

    @property
    def cancelled(self) -> bool:
        return self._cancel.is_set() or self._aborted

    def cancel(self) -> None:
        """Попросити рушій зупинити обчислення."""
        self._cancel.set()

    def reset_cancel(self) -> None:
        self._cancel.clear()
        self._aborted = False

    # ── декодування ───────────────────────────────────────────────────────
    def decode(self, tokens: list[int], *, start_pos: int = 0,
               last_logits: bool = True) -> bool:
        """Декодувати пакет токенів; ``False`` — скасовано."""
        with self._lock:
            if not self.handle:
                raise EngineError("Native context has been released")
            if (type(start_pos) is not int or not isinstance(tokens, (list, tuple))
                    or start_pos < 0 or start_pos + len(tokens) > self.n_ctx):
                raise NativeInputError("Decode exceeds native context capacity")
            vocab = self.model.tokenizer
            if vocab is None or any(type(token) is not int or not 0 <= token < vocab.size
                                    for token in tokens):
                raise NativeInputError("Decode contains invalid token IDs")
            return self._decode_locked(tokens, start_pos=start_pos, last_logits=last_logits)

    def _decode_locked(self, tokens, *, start_pos, last_logits):
        if not tokens:
            return True
        batch_capacity = int(self.lib.llama_n_batch(self.handle))
        if not 0 < batch_capacity <= 65536:
            raise EngineError("Native batch capacity is invalid")
        position = start_pos
        total = len(tokens)
        offset = 0
        while offset < total:
            chunk = tokens[offset:offset + batch_capacity]
            end = offset + len(chunk) >= total
            if self.cancelled or not self._decode_chunk(chunk, position, last_logits=last_logits and end):
                return False
            position += len(chunk)
            offset += len(chunk)
        return True

    def _decode_chunk(self, tokens: list[int], position: int, *,
                      last_logits: bool) -> bool:
        lib = self.lib
        count = len(tokens)
        batch = lib.llama_batch_init(count, 0, 1)
        try:
            _validate_batch(batch, count)
            for index, token in enumerate(tokens):
                batch.token[index] = token
                batch.pos[index] = position + index
                batch.n_seq_id[index] = 1
                batch.seq_id[index][0] = 0
                batch.logits[index] = 1 if (last_logits and index == count - 1) else 0
            batch.n_tokens = count
            code = int(lib.llama_decode(self.handle, batch))
        finally:
            lib.llama_batch_free(batch)
        if code == 0:
            return not self.cancelled
        if code == _abi.DECODE_ABORTED:
            # ── Скасування: рушій лишив пораховані ubatch-і в пам'яті ─────
            # ``llama.h`` прямо каже: «aborted (processed ubatches will
            # remain in the context's memory)». Наша мітка кешу про них не
            # знає, тож без синхронізації наступний хід декодує з хибної
            # позиції й дістає ``-1``. Заміряно: мітка 0 проти 1536
            # реальних токенів, і контекст заклинювало до перезавантаження
            # моделі — ззовні це «модель перестала відповідати».
            self._aborted = True
            if self.cache is not None:
                try:
                    self.cache.resync()
                except Exception:                    # noqa: BLE001 - не маємо падати
                    LOG.debug("Синхронізація KV після скасування не вдалась",
                              exc_info=True)
            return False
        # A real native error remains an error even if cancellation raced it.
        if self.cache is not None:
            try:
                self.cache.clear()
            except Exception:
                LOG.warning("Native KV recovery failed after decode error", exc_info=True)
        detail = _abi.DECODE_ERROR_TEXT.get(code, "невідомий код")
        raise EngineError(
            f"Декодування не вдалось (код {code}: {detail}). "
            f"Можливо, контекст переповнено або бракує пам'яті.")

    def clear_cache(self) -> None:
        if self.cache is not None:
            self.cache.clear()

    def free(self) -> None:
        with self._lock:
            if self.cache is not None:
                self.cache.invalidate()
                self.cache = None
            if self.handle:
                self.lib.llama_free(self.handle)
                self.handle = 0

    def __del__(self) -> None:                       # pragma: no cover
        try:
            self.free()
        except Exception:                            # noqa: BLE001
            pass


class _AbortCallback:
    """C-колбек скасування: доки Python-функція живе, рушій її викликає."""

    _PROTO = ctypes.CFUNCTYPE(ctypes.c_bool, ctypes.c_void_p)

    def __init__(self, context: EngineContext) -> None:
        self._context = context

        def _trampoline(_data: int) -> bool:          # noqa: ANN001 - C-сигнатура
            try:
                return bool(context.cancelled)
            except Exception:                        # noqa: BLE001 - не маємо падати в C
                return True

        self._callback = self._PROTO(_trampoline)

    @property
    def pointer(self) -> int:
        return ctypes.cast(self._callback, ctypes.c_void_p).value or 0


# ─────────────────────────────────────────────────────────────────────────────
# Фасад рушія
# ─────────────────────────────────────────────────────────────────────────────

class NativeEngine:
    """Єдина точка входу до рушія: load / generate / stream / embeddings.

    Приклад:

        engine = NativeEngine()
        info = engine.load("model.gguf", LoadOptions(n_ctx=8192, n_gpu_layers=99))
        for chunk in engine.generate_stream([{"role": "user", "content": "Привіт"}]):
            print(chunk.text)
    """

    def __init__(self) -> None:
        self._lib: LlamaLibrary | None = None
        self.model: LoadedModel | None = None
        self.context: EngineContext | None = None
        # Temporary second context borrows the same loaded model weights.
        self._embedding_context: EngineContext | None = None
        self._lock = threading.RLock()
        self._active_operation = ""
        self._cancel_epoch = 0
        self._cancel_lock = threading.Lock()
        self._shutdown_requested = threading.Event()
        self._shutdown_done = threading.Event()
        self._shutdown_error = ""
        self._description_snapshot: dict[str, Any] = {"loaded": False}
        self._formatter: Any = None
        #: Кеш діалекту інструментів: ``(id(моделі), Dialect)``. Рахуємо один
        #: раз на модель — шаблон у пам'яті не змінюється.
        self._dialect_cache: tuple[int, Any] | None = None
        self._stats = {
            "loads": 0, "unloads": 0, "generations": 0,
            "tokens_generated": 0, "tokens_prompted": 0,
            "embedding_isolated_batches": 0, "embedding_shared_batches": 0,
            "embedding_deferred_batches": 0,
        }
        self.last_error = ""

    # ── бібліотека ────────────────────────────────────────────────────────
    @property
    def lib(self) -> LlamaLibrary:
        if self._lib is None:
            self._lib = load_library()
        return self._lib

    @property
    def available(self) -> bool:
        """Чи є рушій і чи він уміє GPU offload."""
        try:
            return bool(self.lib)
        except (NativeUnavailable, OSError):
            return False

    def library_info(self) -> dict[str, Any]:
        """Версія, системна інформація, пристрої — без завантаження моделі."""
        try:
            lib = self.lib
        except (NativeUnavailable, OSError) as exc:
            return {"ok": False, "error": str(exc), "devices": []}
        return {
            "ok": True,
            "version": lib.version(),
            "path": str(lib.path),
            "system": lib.system_info(),
            "supports_gpu_offload": lib.supports_gpu_offload,
            "abi_verified": bool(getattr(lib, "abi_verified", False)),
            "devices": [device.to_dict() for device in lib.devices],
        }

    # ── життєвий цикл моделі ──────────────────────────────────────────────
    @property
    def loaded(self) -> bool:
        return self.model is not None and self.context is not None

    @property
    def model_path(self) -> str:
        model = self.model
        return str(model.path) if model else ""

    def cancellation_ticket(self) -> int:
        with self._cancel_lock:
            return self._cancel_epoch

    def request_cancel(self) -> bool:
        """Cancel admitted work without waiting on the native lifetime lock."""
        with self._cancel_lock:
            self._cancel_epoch += 1
            context = self._embedding_context or self.context
            if context is not None:
                context.cancel()
            return context is not None

    @property
    def closing(self) -> bool:
        return self._shutdown_requested.is_set()

    def request_shutdown(self) -> None:
        """Close admission and release resources once the last owner leaves."""
        with self._cancel_lock:
            if self.closing:
                return
            self._shutdown_requested.set()
            self._cancel_epoch += 1
            context = self._embedding_context or self.context
            if context is not None:
                context.cancel()
        # A request may own an RLock even when the caller is a reentrant
        # callback. A separate owner waits for the full lifetime lock.
        try:
            worker = threading.Thread(target=self._shutdown_worker,
                                      name="native-engine-shutdown", daemon=True)
            worker.start()
        except Exception as exc:
            self._shutdown_error = str(exc) or type(exc).__name__
            self._shutdown_done.set()
            LOG.exception("Unable to start native shutdown")

    def _shutdown_worker(self) -> None:
        try:
            with self._lock:
                self._unload_locked()
        except Exception as exc:
            self._shutdown_error = str(exc) or type(exc).__name__
            LOG.exception("Native shutdown failed")
        finally:
            self._shutdown_done.set()

    def wait_shutdown(self, timeout: float = 0.0) -> bool:
        """Bounded wait for callers that do not hold the engine lock."""
        return self._shutdown_done.wait(max(0.0, timeout)) and not self._shutdown_error

    def shutdown_status(self) -> dict[str, Any]:
        done = self._shutdown_done.is_set()
        return {"requested": self.closing, "finished": done,
                "released": done and not self._shutdown_error,
                "error": self._shutdown_error}

    def _request_stopped(self, ticket: int, should_stop=None) -> bool:
        return (self.closing or self.cancellation_ticket() != ticket
                or (should_stop is not None and bool(should_stop())))

    @contextmanager
    def _model_access(self, operation: str, *, wait: bool = True):
        """Own the model/context/projector before dereferencing native handles."""
        acquired=self._lock.acquire(blocking=wait)
        if not acquired:
            raise EngineError("Native engine is busy; cancel the active request first")
        try:
            if self.closing:
                raise EngineError("Native engine is shutting down")
            # RLock admits the same thread: callbacks must not reenter native
            # generation or free the handles held by the outer request.
            if getattr(self,"_active_operation",""):
                raise EngineError("Native engine operation already active")
            self._active_operation=operation
            try:
                yield
            finally:
                self._active_operation=""
        finally:
            self._lock.release()

    def load(self, path: str | Path, options: LoadOptions | None = None, *,
             on_progress: Callable[[str], None] | None = None) -> dict[str, Any]:
        with self._model_access("load",wait=False):
            return self._load_locked(path,options,on_progress=on_progress)

    def _load_locked(self, path: str | Path, options: LoadOptions | None = None, *,
                     on_progress: Callable[[str], None] | None = None) -> dict[str, Any]:
        """Завантажити модель; попередню вивантажити.

        Якщо рушій не зміг виділити пам'ять (OOM), контекст зменшується
        вдвічі й спроба повторюється — це краще, ніж показати користувачу
        помилку там, де вистачить меншого вікна.
        """
        ticket = self.cancellation_ticket()
        def check_cancelled():
            if self._request_stopped(ticket):
                raise GenerationCancelled("Model load cancelled")

        target = Path(path)
        if not target.is_file():
            raise EngineError(f"Файл моделі не знайдено: {target}")
        if options is not None and not isinstance(options, LoadOptions):
            raise NativeInputError("Invalid native load options")
        settings = (options or LoadOptions()).validated()
        revision = model_revision(target)
        check = inspect_mod.verify_integrity(target)
        if not check.get("ok"):
            raise NativeInputError("GGUF preflight failed: " + "; ".join(check.get("problems", [])))
        if model_revision(target) != revision:
            raise NativeInputError("GGUF changed during preflight")
        check_cancelled()
        # ── КОНТЕКСТ ЗА РЕАЛЬНОЮ ПАМ'ЯТТЮ, А НЕ ФІКСОВАНІ 4096 ───────────
        # Вимога користувача (21.11.2026): «а збільшити контекст за допомогою
        # великої кількості RAM, яка є в мене на комп'ютері, не варіант?».
        #
        # Заміряно на цій машині (RTX 3060 12 ГБ + 64 ГБ RAM, модель 14B Q4):
        #
        #   ctx  16 384 · f16 · GPU  → 11.9 / 12.3 ГБ VRAM (упритул)
        #   ctx  32 768 · q8_0 · GPU → 11.9 ГБ VRAM, 43 ГБ RAM вільно
        #   ctx  65 536 · q8_0 · GPU → 11.9 ГБ VRAM, 39.7 ГБ RAM вільно
        #   ctx 131 072 · q8_0 · GPU → 11.9 ГБ VRAM, 32.9 ГБ RAM вільно
        #   ctx 131 072 · q8_0 · RAM →  9.9 ГБ VRAM, 30.7 ГБ RAM вільно
        #
        # Тобто 131 072 токени (тренувальне вікно моделі) працюють — це у
        # ВІСІМ разів більше за те, що стояло типово. Обираємо найбільший
        # контекст, який справді вміщається, замість «4096 навмання».
        if settings.n_ctx <= 0:
            settings.n_ctx = _best_context(
                target, gpu_layers=settings.n_gpu_layers,
                cache_type_k=settings.cache_type_k, cache_type_v=settings.cache_type_v,
                offload_kqv=settings.offload_kqv)
            LOG.info("Контекст підібрано за пам'яттю: %s токенів", settings.n_ctx)
        if not settings.n_threads:
            settings.n_threads = max(1, min(os.cpu_count() or 4, 16))
        if not settings.n_threads_batch:
            settings.n_threads_batch = settings.n_threads
        settings = settings.validated()

        with self._lock:
            check_cancelled()
            lib = self.lib
            if model_revision(target) != revision:
                raise NativeInputError("GGUF changed during load preparation")
            self._unload_locked()
            report = None
            try:
                report = inspect_mod.inspect(target)
                if not report.layer_count and settings.n_gpu_layers:
                    LOG.debug("Немає метаданих шарів — offload лишаємо як є")
                if settings.n_ctx > (report.context_train or settings.n_ctx):
                    LOG.info("Запрошений контекст %d > тренувального %d",
                             settings.n_ctx, report.context_train)
            except gguf.GgufError as exc:
                LOG.warning("Метадані не прочитані: %s", exc)

            last_error: Exception | None = None
            attempt = settings.n_ctx
            for attempt_index in range(OOM_RETRIES):
                model = context = vision = None
                committed = False
                try:
                    check_cancelled()
                    if on_progress:
                        on_progress(
                            f"Завантажую модель у пам'ять "
                            f"({settings.n_gpu_layers} шарів на GPU, ctx {attempt})…")
                    check_cancelled()
                    if model_revision(target) != revision:
                        raise NativeInputError("GGUF changed after preflight")
                    model = LoadedModel(lib, target, _replace_ctx(settings, attempt),
                                        report=report)
                    if model_revision(target) != revision:
                        raise NativeInputError("GGUF changed during native load")
                    check_cancelled()
                    context = EngineContext(model)
                    check_cancelled()
                    _mm = str(getattr(settings, "mmproj_path", "") or "").strip()
                    if not _mm:
                        _cands = sorted(Path(target).parent.glob(f"*{Path(target).stem.split('-Q')[0]}*mmproj*.gguf"))
                        if _cands:
                            _mm = str(_cands[0])
                    if _mm:
                        projector = inspect_mod.verify_integrity(Path(_mm))
                        if not projector.get("ok"):
                            LOG.warning("Vision projector failed structural preflight; vision disabled")
                            _mm = ""
                    vision = MtmdVision(
                        lib.folder if isinstance(getattr(lib, "folder", None), Path)
                        else Path(getattr(self, "runtime_dir", "userdata/runtime")),
                        _mm,
                        getattr(model, "handle", 0) or 0,
                    )
                    check_cancelled()
                    self.model, self.context, self._vision = model, context, vision
                    self._formatter = None
                    self._dialect_cache = None
                    info = self.describe()
                    LOG.info("Модель завантажена за %.1f с: %s",
                             model.load_ms / 1000.0, info["description"])
                    check_cancelled()
                    self._stats["loads"] += 1
                    self.last_error = ""
                    committed = True
                    return info
                except (GenerationCancelled, NativeInputError):
                    raise
                except (EngineError, NativeUnavailable) as exc:
                    last_error = exc
                except BaseException as exc:
                    self.last_error = str(exc)
                    raise
                finally:
                    if not committed:
                        self.model = self.context = self._vision = None
                        self._formatter = self._dialect_cache = None
                        self._description_snapshot = {"loaded": False}
                        # Free dependent native handles before their owner.
                        # Never retry allocation while a prior cleanup failed.
                        if vision is not None:
                            vision.free()
                        if context is not None:
                            context.free()
                        if model is not None:
                            model.free()
                        gc.collect()
                check_cancelled()
                if attempt_index + 1 >= OOM_RETRIES or attempt <= MIN_CTX:
                    break
                shrunk = max(MIN_CTX, attempt // 2)
                LOG.warning("Не вдалось з ctx %d: %s — пробую %d",
                            attempt, last_error, shrunk)
                if on_progress:
                    on_progress(f"Бракує пам'яті — пробую контекст {shrunk}.")
                attempt = shrunk
            self.last_error = str(last_error or "невідома помилка")
            raise EngineError(f"Модель не завантажилась: {last_error}")

    def unload(self) -> bool:
        """Release native handles only when no request owns them."""
        with self._model_access("unload",wait=False):
            return self._unload_locked()

    def _unload_locked(self) -> bool:
        context=self.context
        model=self.model
        vision=getattr(self,"_vision",None)
        if context is not None:
            context.cancel()
            with context._lock:
                if vision is not None:
                    vision.free()
                    self._vision=None
                context.free()
        elif vision is not None:
            vision.free()
            self._vision=None
        if model is not None:
            model.free()
            self._stats["unloads"]+=1
        had=model is not None
        self.model=None
        self.context=None
        self._formatter=None
        self._dialect_cache=None
        self._description_snapshot = {"loaded": False}
        if had:
            gc.collect()
        return had

    def describe(self) -> dict[str, Any]:
        """Read native metadata only while holding the model lifetime lock."""
        if not self._lock.acquire(blocking=False):
            return dict(copy.deepcopy(self._description_snapshot), busy=True, stale=True)
        try:
            result = self._describe_locked()
            self._description_snapshot = copy.deepcopy(result)
            return result
        finally:
            self._lock.release()

    def _describe_locked(self) -> dict[str, Any]:
        model = self.model
        context = self.context
        if model is None or context is None:
            return {"loaded": False}
        tokenizer = model.tokenizer
        formatter = self.formatter
        return {
            "loaded": True,
            "path": str(model.path),
            "description": model.describe(),
            "parameters": model.parameter_count,
            "parameters_b": round(model.parameter_count / 1e9, 2),
            "layers": model.layer_count,
            "context_train": model.context_train,
            "context_actual": context.n_ctx,
            "vocab": tokenizer.size if tokenizer else 0,
            "chat_template": bool(model.chat_template),
            "uses_builtin_template": bool(getattr(formatter, "uses_builtin_template", False)),
            "native_tools": self.supports_native_tools,
            "gpu_layers": model.options.n_gpu_layers,
            "cache_type": model.options.cache_type_v,
            "flash_attn": model.options.flash_attn,
            "threads": model.options.n_threads,
            "load_ms": round(model.load_ms, 1),
            "kv": context.cache.stats() if context.cache else {},
        }

    # ── шаблон чату ───────────────────────────────────────────────────────
    @property
    def formatter(self):
        """Форматер чату для завантаженої моделі (створюється один раз)."""
        with self._lock:
            if self._formatter is None and self.model is not None:
                from .chatfmt import ChatFormatter

                self._formatter = ChatFormatter(self.lib, self.model.handle)
            return self._formatter

    @property
    def dialect(self):
        """Формат виклику інструментів, який очікує САМЕ ця модель.

        Читаємо шаблон із GGUF: у ньому буквально записано, як модель зве
        інструмент (``[TOOL_CALLS]`` у Mistral, ``<tool_call>`` у Qwen).
        Без цього IDE показувала всім моделям один текстовий протокол, і
        модель, яка слухняно відповідала своїм форматом, виглядала як
        «порожня відповідь» (заміряно на Ministral-3-14B у GUI).
        """
        with self._lock:
            return self._dialect_locked()

    def _dialect_locked(self):
        from .. import tool_dialect

        model = self.model
        if model is None:
            return tool_dialect.Dialect()
        key = id(model)
        cached = self._dialect_cache
        if cached is not None and cached[0] == key:
            return cached[1]
        dialect = tool_dialect.dialect_for_template(model.chat_template)
        self._dialect_cache = (key, dialect)
        return dialect

    @property
    def supports_native_tools(self) -> bool:
        """Чи шаблон моделі має ВЛАСНИЙ формат виклику інструментів."""
        return bool(self.dialect.native)

    def render_chat(self, messages: list[dict], *,
                    add_assistant: bool = True) -> str:
        with self._lock:
            formatter = self.formatter
            if formatter is None:
                raise EngineError("Модель не завантажена.")
            return formatter.render(messages, add_assistant=add_assistant)

    # ── генерація ─────────────────────────────────────────────────────────
    def generate(self, messages: list[dict] | str, *,
                 params: SamplingParams | None = None,
                 tools: list[dict] | None = None,
                 on_text: Callable[[str], None] | None = None,
                 on_reasoning: Callable[[str], None] | None = None,
                 should_stop: Callable[[], bool] | None = None,
                 stop: tuple[str, ...] | None = None,
                 known_tools: Iterable[str] | None = None) -> GenerationResult:
        """Згенерувати відповідь (блокуюче); токени йдуть у ``on_text``."""
        with self._lock:
            result=GenerationResult(model=self.model_path,finish_reason="incomplete")
            stream=self.generate_stream(messages,params=params,tools=tools,
                                        should_stop=should_stop,stop=stop,
                                        known_tools=known_tools)
            try:
                for chunk in stream:
                    if chunk.text:
                        result.text+=chunk.text
                        if on_text is not None:
                            on_text(chunk.text)
                    if chunk.reasoning and on_reasoning is not None:
                        on_reasoning(chunk.reasoning)
                    if chunk.done:
                        result.stats=chunk.stats
                        result.finish_reason=chunk.finish_reason
                        result.tokens=chunk.tokens
                        result.tool_calls=chunk.tool_calls
                        break
            finally:
                stream.close()
            return result

    def generate_stream(self, messages: list[dict] | str, *,
                        params: SamplingParams | None = None,
                        tools: list[dict] | None = None,
                        should_stop: Callable[[], bool] | None = None,
                        stop: tuple[str, ...] | None = None,
                        known_tools: Iterable[str] | None = None) -> Iterator["StreamChunk"]:
        ticket = self.cancellation_ticket()
        def stopped():
            return self._request_stopped(ticket, should_stop)

        terminal = None
        with self._model_access("generate"):
            stream = self._generate_stream_locked(messages, params=params, tools=tools,
                should_stop=stopped, stop=stop, known_tools=known_tools)
            try:
                for chunk in stream:
                    if chunk.done:
                        terminal = chunk
                        break
                    yield chunk
            finally:
                stream.close()
        # A consumer may stop iterating immediately upon the terminal chunk.
        # Release the lifetime lock and native generator BEFORE yielding it.
        if terminal is not None:
            if stopped():
                terminal.finish_reason = "cancelled"
                terminal.tool_calls = []
                terminal.stats.cancelled = True
            yield terminal

    @staticmethod
    @contextmanager
    def _vision_cache_scope(context,active,*,isolated=False):
        # Scoped coding must not borrow the owner's cached prompt. This is
        # logical KV cleanup, not physical VRAM zeroization or tenant isolation.
        if isolated and context.cache is None:
            raise NativeInputError("Scoped request cannot verify KV isolation")
        try:
            if isolated:
                context.clear_cache()
            yield
        finally:
            if active or isolated:
                context.clear_cache()

    def _generate_stream_locked(self, messages: list[dict] | str, *,
                        params: SamplingParams | None = None,
                        tools: list[dict] | None = None,
                        should_stop: Callable[[], bool] | None = None,
                        stop: tuple[str, ...] | None = None,
                        known_tools: Iterable[str] | None = None) -> Iterator["StreamChunk"]:
        """Потокова генерація: кожен виклик ``next`` дає новий фрагмент.

        ``known_tools`` — ПОВНИЙ перелік назв, які існують у реєстрі. Рушій
        інакше знає лише ті схеми, що передані в ``tools``, а в лінивому
        режимі їх ≈15 із 50+. Через це виклик, написаний моделлю ТЕКСТОМ
        (``{"tool": "write_file", …}``), не розпізнавався: імені не було в
        ``known``, текст вважався відповіддю, і файл не створювався.
        """
        model = self.model
        context = self.context
        if model is None or context is None:
            raise EngineError("Спочатку завантаж модель (load).")
        tokenizer = model.tokenizer
        if tokenizer is None:
            raise EngineError("У моделі немає словника.")

        settings = (params or SamplingParams()).normalised()
        if stop:
            settings.stop = tuple(stop) + tuple(settings.stop)
            settings = settings.normalised()

        vision = getattr(self, "_vision", None)
        image_blobs: list[bytes] = []
        if isinstance(messages,list):
            from .. import provider_adapters
            try:
                count,_=provider_adapters.validate_message_images(messages)
                if count and (vision is None or not vision.ready):
                    raise NativeInputError("Native vision projector unavailable")
                if vision is not None and vision.ready:
                    messages,image_blobs=vision.extract_images(messages)
                if len(image_blobs)!=count:
                    raise NativeInputError("Native image count mismatch")
            except ValueError as exc:
                raise NativeInputError("Invalid native image attachments") from exc
        prompt = self._prepare_prompt(messages, tools)
        if image_blobs and (not vision.marker or prompt.count(vision.marker)!=len(image_blobs)):
            raise NativeInputError("Native rendered prompt has incorrect image markers")
        prompt_tokens = tokenizer.encode(prompt, add_special=tokenizer.adds_bos)
        budget = context.n_ctx
        if not prompt_tokens or len(prompt_tokens)>=budget:
            # Never delete system instructions or user evidence to fit the
            # physical context; the caller must rebuild a valid request.
            raise NativeInputError(f"Native prompt does not fit context ({len(prompt_tokens)}/{budget})")
        if settings.strict_output_reserve and len(prompt_tokens) + settings.max_tokens > budget:
            raise NativeInputError("Native prompt plus reserved output exceeds physical context")
        stats = GenerationStats(prompt_tokens=len(prompt_tokens))
        started = time.perf_counter()
        with context._lock, self._vision_cache_scope(
                context,bool(image_blobs),isolated=settings.isolated_context):
            context.reset_cancel()
            if should_stop is not None and should_stop():
                stats.cancelled=True
                yield StreamChunk(done=True,stats=stats,finish_reason="cancelled")
                return
            skip = context.cache.prepare(prompt_tokens) if context.cache and not image_blobs else 0
            # Випадок «промпт повністю в кеші»: декодувати нічого, але й
            # логітів для семплінгу тоді немає. Тому відкочуємось на один
            # токен назад і декодуємо його знову — це дешево й дає свіжі
            # логіти саме після останнього токена промпту.
            if skip >= len(prompt_tokens) and prompt_tokens:
                if context.cache is not None:
                    skip = context.cache.truncate(len(prompt_tokens) - 1)
                else:
                    skip = len(prompt_tokens) - 1
            stats.cached_tokens = skip
            fresh = prompt_tokens[skip:]
            prefill_started = time.perf_counter()
            vision_past = -1
            if image_blobs and vision is not None and vision.ready:
                context.clear_cache()
                try:
                    vision_past=vision.eval_prompt_with_images(
                        context_handle=context.handle,prompt=prompt,image_blobs=image_blobs,
                        n_batch=int(getattr(context.options,"n_batch",512) or 512),
                        add_bos=bool(tokenizer.adds_bos),
                        should_stop=lambda: bool(getattr(context, "cancelled", False))
                        or (should_stop is not None and should_stop()))
                    if getattr(context, "cancelled", False) or (should_stop is not None and should_stop()):
                        raise GenerationCancelled("Native vision prefill cancelled")
                    if not 0<vision_past<budget-1:
                        raise NativeInputError("Native vision prefill failed or exhausted context")
                    if settings.strict_output_reserve and vision_past + 1 + settings.max_tokens > budget:
                        raise NativeInputError("Native vision context cannot reserve requested output")
                    tail=tokenizer.encode(" ",add_special=False) or [tokenizer.eos]
                    ok=context.decode(tail[:1],start_pos=vision_past,last_logits=True)
                    vision_past+=1
                    stats.prompt_tokens=vision_past
                    stats.cached_tokens=0
                    if not ok:
                        context.clear_cache()
                except BaseException:
                    context.clear_cache()
                    raise
            else:
                ok = context.decode(fresh, start_pos=skip)
            stats.prefill_ms = (time.perf_counter() - prefill_started) * 1000.0
            if not ok or context.cancelled or (should_stop is not None and should_stop()):
                context.clear_cache()
                stats.cancelled = True
                stats.total_ms = (time.perf_counter() - started) * 1000.0
                self._stats["generations"] += 1
                yield StreamChunk(done=True, stats=stats, finish_reason="cancelled")
                return
            if context.cache is not None and vision_past <= 0:
                context.cache.set_tokens(prompt_tokens)

            chain = SamplerChain(self.lib, settings,
                                n_vocab=tokenizer.size,
                                vocab=self.model.vocab if self.model else 0)
            # Декодер стріму притримує незавершені байти UTF-8. Без нього
            # кожен другий токен кирилиці давав ``��`` у відповіді: один
            # символ «є» розкладається на два токени, і жоден із них
            # окремо не є валідним UTF-8.
            from .tokenizer import StreamingDecoder

            decoder = StreamingDecoder(tokenizer, skip_special=True)
            matcher = StopMatcher(settings.stop)
            # ``known`` обмежує розбір відомими назвами інструментів, інакше
            # будь-яка фігурна дужка у відповіді вважалась би викликом.
            #
            # Беремо І схеми цього запиту, І ПОВНИЙ перелік реєстру
            # (``known_tools``). Друге критичне: у лінивому режимі схем ≈15
            # із 50+, тому ``write_file`` міг бути ПОЗА ними — і виклик,
            # написаний моделлю текстом, відкидався як «невідомий інструмент»
            # (файл не створювався взагалі).
            from .chatfmt import ToolCallParser

            schema_names = {
                str(item.get("function", {}).get("name") or "")
                for item in (tools or []) if isinstance(item, dict)
            } - {""}
            if known_tools:
                schema_names |= {str(name) for name in known_tools if str(name).strip()}
            tool_parser = ToolCallParser(known=schema_names,
                                         dialect=self.dialect)
            produced: list[int] = []
            text_parts: list[str] = []
            reasoning_parts: list[str] = []
            grammar_fallback = ""
            decode_started = time.perf_counter()
            finish_reason = "length"
            try:
                occupied=vision_past if vision_past>0 else len(prompt_tokens)
                for _ in range(min(settings.max_tokens,max(0,budget-occupied))):
                    if should_stop is not None and should_stop():
                        context.cancel()
                    if context.cancelled:
                        stats.cancelled = True
                        finish_reason = "cancelled"
                        break
                    try:
                        token = chain.sample(context.handle, -1)
                    except GrammarUnsupported as exc:
                        raise EngineError("Native grammar failed; constrained generation aborted") from exc
                    if tokenizer.is_eog(token):
                        finish_reason = "stop"
                        stats.stopped_by = tokenizer.token_text(token, skip_special=False)
                        break
                    try:
                        chain.accept(token)
                    except GrammarUnsupported as exc:
                        raise EngineError("Native grammar failed; constrained generation aborted") from exc
                    produced.append(token)
                    piece = decoder.push(token)
                    if piece:
                        safe = matcher.feed(piece)
                        if safe:
                            # ``ToolCallParser`` прибирає з показу сирий
                            # JSON виклику: користувач має бачити пояснення,
                            # а виклик — виконуватись окремо. Раніше клас
                            # був оголошений і не використовувався, тому в
                            # стрімі протікав ``{"name": "read_file", …}``.
                            shown = tool_parser.feed(safe)
                            if shown:
                                text_parts.append(shown)
                                yield StreamChunk(text=shown)
                    if context.cancelled or (should_stop is not None and should_stop()):
                        stats.cancelled = True
                        finish_reason = "cancelled"
                        break
                    if matcher.stopped:
                        finish_reason = "stop"
                        stats.stopped_by = matcher.matched
                        break
                    _next_pos = (
                        (vision_past + len(produced) - 1)
                        if vision_past > 0
                        else (context.cache.length if context.cache else len(prompt_tokens) + len(produced) - 1)
                    )
                    if not context.decode([token], start_pos=_next_pos):
                        stats.cancelled = True
                        finish_reason = "cancelled"
                        break
                    if context.cache is not None and vision_past <= 0:
                        context.cache.committed([token])
                else:
                    finish_reason = "length"
                # Залишок декодера — це або незавершений байт (тоді він
                # невалідний і нічого не додає), або хвіст, який стоп-метчер
                # притримував як можливий початок маркера.
                rest = decoder.flush()
                if rest:
                    safe_tail = matcher.feed(rest)
                    if safe_tail:
                        shown_tail = tool_parser.feed(safe_tail)
                        if shown_tail:
                            text_parts.append(shown_tail)
                            yield StreamChunk(text=shown_tail)
                tail = matcher.flush()
                if tail:
                    shown = tool_parser.feed(tail) + tool_parser.finish()
                else:
                    shown = tool_parser.finish()
                if shown and finish_reason != "stop":
                    text_parts.append(shown)
                    yield StreamChunk(text=shown)
            finally:
                stats.decode_ms = (time.perf_counter() - decode_started) * 1000.0
                chain.free()

        stats.generated_tokens = len(produced)
        stats.total_ms = (time.perf_counter() - started) * 1000.0
        self._stats["generations"] += 1
        self._stats["tokens_generated"] += stats.generated_tokens
        self._stats["tokens_prompted"] += stats.prompt_tokens

        full_text = "".join(text_parts)
        # ── ДЕ ШУКАТИ ВИКЛИК ──────────────────────────────────────────────
        # ``ToolCallParser`` ВИРІЗАЄ JSON-виклик із ``text_parts`` (щоб
        # користувач не бачив сирий JSON у стрімі). Тому ``full_text``
        # містить лише «безпечний» текст — і пошук виклику в ньому ніколи
        # нічого не знаходив: агент отримував ``tool_calls = []`` і
        # відповідав текстом замість роботи.
        #
        # ``tool_parser.text`` накопичує САМЕ той хвіст, який було
        # приховано, — там і лежить виклик.
        searchable = tool_parser.text or full_text
        # Спершу — ВЛАСНИЙ формат моделі: ``[TOOL_CALLS]`` у Mistral не є
        # JSON, тож загальний розбирач його не бачить і виклик губився.
        tool_calls=[]
        # A parsed JSON object does not make interrupted generation complete.
        if finish_reason=="stop" and schema_names:
            tool_calls = tool_parser.native_calls()
            if not tool_calls:
                tool_calls = self._extract_calls(searchable, tools, matcher.stopped, known_names=schema_names)
            else:
                # Розбирач уже віддав виклики; про всяк випадок додаємо те, що
                # знайшов рушій у прихованому тексті.
                seen = {(call["function"]["name"], call["function"]["arguments"])
                        for call in tool_calls}
                for call in self._extract_calls(searchable, tools, matcher.stopped, known_names=schema_names):
                    key = (call["function"]["name"], call["function"]["arguments"])
                    if key not in seen:
                        seen.add(key)
                        tool_calls.append(call)
            if tool_calls:
                finish_reason = "tool_calls"
            else:
                from ..tool_dialect import has_explicit_tool_call
                if has_explicit_tool_call(searchable):
                    finish_reason = "invalid_tool_call"
        payload = StreamChunk(done=True, stats=stats, finish_reason=finish_reason,
                              tokens=produced, tool_calls=tool_calls,
                              text="", reasoning="".join(reasoning_parts))
        payload.grammar_fallback = grammar_fallback
        yield payload

    # ── допоміжне ─────────────────────────────────────────────────────────
    def _prepare_prompt(self, messages: list[dict] | str,
                        tools: list[dict] | None) -> str:
        """Збудувати промпт у ТОМУ форматі інструментів, який знає модель.

        Чому це не «просто render_chat». ``LlamaChatMessage`` містить лише
        ``role`` і ``content``: ні ``tools``, ні ``tool_calls`` у шаблон
        фізично не потрапляють. Заміряно на Ministral-3-14B:

            промпт 2-го кроку = '[INST] … [/INST] </s> Записано a.txt</s>'

        Тобто модель бачила результат інструмента БЕЗ самого виклику й без
        пояснення, що це результат, а опису інструментів у промпті не було
        взагалі — його додавав лише загальний текстовий протокол. Модель,
        чий шаблон очікує ``[AVAILABLE_TOOLS]`` / ``[TOOL_CALLS]``, такої
        інструкції не розуміла й віддавала виклик у СВОЄМУ форматі, якого
        ніщо не розпізнавало → «порожня відповідь».

        Тому власні маркери моделі вписуємо в текст самі:

        * блок інструментів — у системне повідомлення;
        * виклик з історії — текстом у діалекті моделі (``tool_calls`` у
          повідомленні лишаємо: його читають інші шаблони й HTTP-сервери).
        """
        if isinstance(messages, str):
            return messages
        dialect = self.dialect
        payload = list(messages)
        # ── власний формат моделі замість загального текстового протоколу ──
        if tools:
            block = dialect.tools_block(tools)
            if block:
                # Опис інструментів додаємо в системне повідомлення: так він
                # не губиться в історії й не дублюється на кожен хід.
                if payload and payload[0].get("role") == "system":
                    payload[0] = dict(payload[0])
                    payload[0]["content"] = (str(payload[0].get("content") or "")
                                             + "\n\n" + block)
                else:
                    payload.insert(0, {"role": "system", "content": block})
        # ── власний рендер, коли шаблон рушія не справляється ─────────────
        # ``llama_chat_apply_template`` для шаблону Mistral НЕ обгортає роль
        # ``tool`` у ``[TOOL_RESULTS]`` і не відкриває хід асистента в кінці.
        # Замірено: промпт 2-го кроку виходив ``… [/INST] A</s> T</s>`` —
        # модель не знала, що це результат інструмента, і не мала де почати
        # відповідь (звідси порожній текст на другому кроці).
        own = dialect.render_history(payload)
        if own:
            return own
        return self.render_chat(payload, add_assistant=True)

    def _extract_calls(self, text: str, tools: list[dict] | None,
                       stop_marker: str, *, known_names: set[str] | None = None) -> list[dict[str, Any]]:
        """Знайти виклики в тексті — спершу у ВЛАСНОМУ форматі моделі.

        Порядок важливий: ``[TOOL_CALLS]`` моделі не є JSON, тож загальний
        розбирач його не бачить. Раніше через це виклик Mistral вважався
        звичайним текстом, текст вирізався як службовий, і агент зупинявся.
        """
        if not text or (not tools and not known_names):
            return []
        from .. import tool_dialect
        from .chatfmt import extract_tool_calls

        known = set(known_names or ())
        for tool in tools or ():
            function = tool.get("function") if isinstance(tool, dict) else None
            name = (function or tool or {}).get("name") if isinstance(tool, dict) else None
            if name:
                known.add(str(name))
        if not known:
            return []
        native = tool_dialect.extract_native_calls(text, known)
        if native or tool_dialect.has_explicit_tool_call(text):
            return native
        calls = extract_tool_calls(text, known=known)
        return [call.to_openai() for call in calls]

    # ── embeddings ────────────────────────────────────────────────────────
    def embed(self, texts: list[str], *, normalize: bool = True,
              batch_size: int = 8) -> list[list[float]]:
        ticket = self.cancellation_ticket()
        with self._model_access("embed"):
            return self._embed_locked(texts, normalize=normalize, batch_size=batch_size,
                                      should_stop=lambda: self._request_stopped(ticket))

    def _embedding_headroom(self, model: LoadedModel, context: EngineContext) -> bool:
        """Conservative admission for an additional context, not another model."""
        from ..hardware import detect, RUNTIME_OVERHEAD_GB

        try:
            report = model.report
            options = context.options
            if (report is None or not report.layer_count or not report.head_count
                    or not report.embedding_length or report.error
                    or any(name in (report.architecture or "").lower()
                           for name in ("mamba", "rwkv", "qwen3next"))):
                return False
            profile = detect()
            if profile.ram_available_known is not True:
                return False
            kv = inspect_mod.kv_cache_gb(report, context.n_ctx, options.cache_type_k,
                                         value_cache_type=options.cache_type_v)
            if not math.isfinite(kv) or kv <= 0:
                return False
            # Reserve twice the dense KV estimate for padding/architecture
            # variation, plus scratch and compute buffers on each used device.
            overhead = max(2.0, RUNTIME_OVERHEAD_GB)
            layers = options.n_gpu_layers
            share = 1.0 if layers == -1 else min(1.0, layers / report.layer_count)
            gpu_kv = 2 * kv * share if options.offload_kqv else 0.0
            ram_need = 2 * kv - gpu_kv + overhead
            gpu_need = gpu_kv + (overhead if layers else 0.0)
            if layers and (profile.best_gpu is None or not profile.vram_budget_gb):
                return False
            shared = profile.shared_memory_budget_gb
            return (ram_need <= profile.ram_budget_gb and gpu_need <= profile.vram_budget_gb
                    and (shared is None or ram_need + gpu_need <= shared))
        except Exception:
            LOG.debug("Cannot establish embedding context headroom", exc_info=True)
            return False

    @contextmanager
    def _embedding_scope(self, model, context, pooling, should_stop):
        """Use an isolated context only with verified budget and equal geometry.

        Keep the existing embedding namespace: capacity, KV formats, offload,
        batch geometry and pooling must match the primary context. Free the
        extra allocation after every batch, including errors and cancellation.
        """
        isolated = None
        if context.cache is not None and context.cache.length > 0:
            if self._embedding_headroom(model, context):
                try:
                    options = replace(context.options, n_ctx=context.n_ctx,
                                      embeddings=True).validated()
                    isolated = EngineContext(model, options=options)
                    if (isolated.n_ctx != context.n_ctx
                            or self.lib.llama_pooling_type(isolated.handle) != pooling
                            or self.lib.llama_n_batch(isolated.handle) !=
                            self.lib.llama_n_batch(context.handle)):
                        isolated.free()
                        isolated = None
                except (EngineError, NativeUnavailable, MemoryError, OSError):
                    if isolated is not None:
                        isolated.free()
                        isolated = None
                    LOG.debug("Isolated embedding allocation unavailable", exc_info=True)
        if isolated is None:
            if context.cache is not None and context.cache.length > 0:
                if PRESERVE_GENERATION_KV.get():
                    self._stats["embedding_deferred_batches"] += 1
                    raise EngineError("Optional embeddings deferred to preserve generation KV")
                LOG.info("Embeddings use shared KV: separate context budget unavailable")
            self._stats["embedding_shared_batches"] += 1
            yield context
            return
        try:
            with self._cancel_lock:
                self._embedding_context = isolated
            if should_stop is not None and should_stop():
                raise GenerationCancelled("Embeddings скасовано.")
            self._stats["embedding_isolated_batches"] += 1
            yield isolated
        finally:
            with self._cancel_lock:
                self._embedding_context = None
            isolated.free()

    def _embed_locked(self, texts: list[str], *, normalize: bool = True,
                      batch_size: int = 8, should_stop=None) -> list[list[float]]:
        """Локальні вектори тією самою моделлю (mean pooling).

        Чому mean pooling, а не «останній токен»: у генеративних моделях
        останній токен кодує насамперед «що буде далі», тому вектори
        різних тем виходили майже однаковими (перевірено: косинус між
        кодом і SQL був 0.90). Усереднення прихованих станів усіх токенів
        дає розділення, придатне для пошуку, і працює для будь-якої
        GGUF-моделі — без окремої embedding-моделі.
        """
        if not self.loaded:
            raise EngineError(
                "Для embeddings потрібна завантажена модель. "
                "Завантаж embedding-модель або скористайся тією самою.")
        model = self.model
        context = self.context
        tokenizer = model.tokenizer
        if model is None or context is None or tokenizer is None:
            raise EngineError("Модель не завантажена.")
        if (not isinstance(texts, (list, tuple)) or len(texts) > MAX_REQUEST_TEXTS
                or any(not isinstance(text, str) or len(text) > 65536 for text in texts)):
            raise NativeInputError("Invalid native embedding inputs")
        if not texts:
            return []
        del batch_size
        vectors: list[list[float]] = []
        dim = int(self.lib.llama_model_n_embd(model.handle)) or 0
        if not 0 < dim <= 65536 or dim * len(texts) > MAX_VECTOR_VALUES:
            raise NativeInputError("Native embedding output exceeds dimension budget")
        pooling = int(self.lib.llama_pooling_type(context.handle))
        if pooling not in (_abi.POOLING["none"], _abi.POOLING["mean"],
                           _abi.POOLING["cls"], _abi.POOLING["last"]):
            raise NativeInputError("Unsupported native embedding pooling mode")
        batch_capacity = int(self.lib.llama_n_batch(context.handle))
        if not 0 < batch_capacity <= 65536:
            raise NativeInputError("Invalid native embedding batch capacity")
        # Validate every input before changing the shared generation cache.
        # A rejected or already cancelled embedding request must not force
        # the next chat turn to prefill its entire prompt again.
        token_batches = []
        total_tokens = 0
        for text in texts:
            if should_stop is not None and should_stop():
                raise GenerationCancelled("Embeddings скасовано.")
            tokens = tokenizer.encode(text, add_special=True)
            if (not tokens or len(tokens) > min(context.n_ctx, batch_capacity)
                    or any(type(token) is not int or not 0 <= token < tokenizer.size for token in tokens)):
                raise NativeInputError("Embedding text does not fit one native batch")
            total_tokens += len(tokens)
            if total_tokens > MAX_VECTOR_VALUES:
                raise NativeInputError("Embedding input exceeds token budget")
            token_batches.append(tokens)
        if should_stop is not None and should_stop():
            raise GenerationCancelled("Embeddings скасовано.")
        with self._embedding_scope(model, context, pooling, should_stop) as context:
            with context._lock:                            # noqa: SLF001
                context.reset_cancel()
                self.lib.llama_set_embeddings(context.handle, True)
                try:
                    for tokens in token_batches:
                        if context.cancelled or (should_stop is not None and should_stop()):
                            raise GenerationCancelled("Embeddings скасовано.")
                        if context.cache:
                            context.cache.clear()
                        if (not self._decode_all_outputs(context, tokens) or context.cancelled
                                or (should_stop is not None and should_stop())):
                            raise GenerationCancelled("Embeddings скасовано.")
                        if pooling == _abi.POOLING["none"]:
                            summed = [0.0] * dim
                            for index in range(len(tokens)):
                                if context.cancelled or (should_stop is not None and should_stop()):
                                    raise GenerationCancelled("Embeddings скасовано.")
                                raw = self.lib.llama_get_embeddings_ith(context.handle, index)
                                if not raw:
                                    raise EngineError("Native token embedding output missing")
                                for position in range(dim):
                                    summed[position] += float(raw[position])
                            vector = [value / len(tokens) for value in summed]
                        else:
                            raw = self.lib.llama_get_embeddings_seq(context.handle, 0)
                            if not raw:
                                raise EngineError("Native pooled embedding output missing")
                            vector = [float(raw[position]) for position in range(dim)]
                        if not all(math.isfinite(value) for value in vector):
                            raise EngineError("Native model returned non-finite embedding")
                        vectors.append(_normalise(vector) if normalize else vector)
                finally:
                    try:
                        self.lib.llama_set_embeddings(context.handle, bool(context.options.embeddings))
                    finally:
                        if context.cache:
                            context.cache.clear()
        return vectors

    def _decode_all_outputs(self, context: "EngineContext", tokens: list[int]) -> bool:
        """Декодувати промпт так, щоб рушій віддав прихований стан КОЖНОГО токена."""
        lib = self.lib
        count = len(tokens)
        if (not 0 < count <= min(65536, context.n_ctx)
                or any(type(token) is not int or not 0 <= token < context.model.tokenizer.size
                       for token in tokens)):
            raise NativeInputError("Invalid embedding token batch")
        batch = lib.llama_batch_init(count, 0, 1)
        try:
            _validate_batch(batch, count)
            for index, token in enumerate(tokens):
                batch.token[index] = token
                batch.pos[index] = index
                batch.n_seq_id[index] = 1
                batch.seq_id[index][0] = 0
                batch.logits[index] = 1        # усі токени = виходи
            batch.n_tokens = count
            code = int(lib.llama_decode(context.handle, batch))
        finally:
            lib.llama_batch_free(batch)
        if code == 0:
            return True
        if code == _abi.DECODE_ABORTED:
            # Той самий розсинхрон, що й у звичайному decode: після аборту
            # рушій лишає пораховані ubatch-і, і мітку треба відновити.
            if context.cache is not None:
                try:
                    context.cache.resync()
                except Exception:                    # noqa: BLE001
                    LOG.debug("KV не синхронізовано після аборту embeddings",
                              exc_info=True)
            return False
        detail = _abi.DECODE_ERROR_TEXT.get(code, "невідомий код")
        raise EngineError(
            f"Декодування для embeddings не вдалось (код {code}: {detail}).")

    # ── діагностика ───────────────────────────────────────────────────────
    def stats(self) -> dict[str, Any]:
        if not self._lock.acquire(blocking=False):
            snapshot = self._description_snapshot
            return dict(self._stats, loaded=bool(snapshot.get("loaded")),
                        model=snapshot.get("path", ""), context=snapshot.get("context_actual", 0),
                        kv=copy.deepcopy(snapshot.get("kv", {})), last_error=self.last_error,
                        busy=True, stale=True)
        try:
            return self._stats_locked()
        finally:
            self._lock.release()

    def _stats_locked(self) -> dict[str, Any]:
        data = dict(self._stats)
        data.update(
            {
                "loaded": self.loaded,
                "model": self.model_path,
                "context": self.context.n_ctx if self.context else 0,
                "kv": self.context.cache.stats() if self.context else {},
                "last_error": self.last_error,
            }
        )
        return data

    def benchmark(self, *, prompt: str = "Поясни, що таке рекурсія, у трьох реченнях.",
                  max_tokens: int = 64, runs: int = 2,
                  should_stop: Callable[[], bool] | None = None) -> dict[str, Any]:
        """Keep one loaded model for all benchmark samples."""
        if not self._lock.acquire(blocking=False):
            raise EngineError("Native engine is busy")
        try:
            if self.closing:
                raise EngineError("Native engine is shutting down")
            if self._active_operation:
                raise EngineError("Native engine operation already active")
            return self._benchmark_locked(prompt=prompt, max_tokens=max_tokens,
                                          runs=runs, should_stop=should_stop)
        finally:
            self._lock.release()

    def _benchmark_locked(self, *, prompt, max_tokens, runs, should_stop):
        if not 1 <= runs <= 20 or not 1 <= max_tokens <= 4096:
            raise NativeInputError("Benchmark limits exceeded")
        if not self.loaded:
            raise EngineError("Спочатку завантаж модель.")
        params = SamplingParams(temperature=0.0, max_tokens=max_tokens,
                                top_k=1, top_p=1.0, min_p=0.0,
                                repeat_penalty=1.0).normalised()
        samples: list[dict[str, Any]] = []
        ticket = self.cancellation_ticket()
        def stopped():
            return self._request_stopped(ticket, should_stop)
        for run in range(runs):
            if stopped():
                raise GenerationCancelled("Benchmark cancelled")
            if self.context is not None and self.context.cache is not None:
                self.context.cache.clear()
            result = self.generate(prompt, params=params, should_stop=stopped)
            if result.finish_reason not in ("stop", "length") or result.stats.cancelled:
                raise GenerationCancelled("Benchmark sample incomplete")
            payload = result.stats.to_dict()
            payload["text"] = result.text[:200]
            payload["run"] = run + 1
            samples.append(payload)
        ttfts = sorted(item["time_to_first_token_ms"] for item in samples)
        speeds = sorted(item["tokens_per_second"] for item in samples)

        def percentile(values: list[float], share: float) -> float:
            if not values:
                return 0.0
            index = min(len(values) - 1, max(0, int(round(share * (len(values) - 1)))))
            return round(values[index], 2)

        return {
            "model": self.model_path,
            "gpu_layers": self.model.options.n_gpu_layers if self.model else 0,
            "context": self.context.n_ctx if self.context else 0,
            "runs": samples,
            "tokens_per_second": percentile(speeds, 0.5),
            "tokens_per_second_p50": percentile(speeds, 0.5),
            "tokens_per_second_p95": percentile(speeds, 0.95),
            "time_to_first_token_ms": percentile(ttfts, 0.5),
            "time_to_first_token_ms_p50": percentile(ttfts, 0.5),
            "time_to_first_token_ms_p95": percentile(ttfts, 0.95),
        }


@dataclass
class StreamChunk:
    """Один фрагмент потокової відповіді."""

    text: str = ""
    reasoning: str = ""
    done: bool = False
    stats: GenerationStats = field(default_factory=GenerationStats)
    finish_reason: str = ""
    tokens: list[int] = field(default_factory=list)
    tool_calls: list[dict[str, Any]] = field(default_factory=list)
    #: Причина, чому граматику довелось знято (порожньо — граматика діяла
    #: або не задавалась). Порожній рядок означає «все гаразд».
    grammar_fallback: str = ""

    @property
    def has_tool_calls(self) -> bool:
        return bool(self.tool_calls)


def _validate_batch(batch, count: int) -> None:
    """Do not dereference a partially allocated native token batch."""
    if (not 0 < count <= 65536 or not batch.token or not batch.pos
            or not batch.n_seq_id or not batch.seq_id or not batch.logits):
        raise EngineError("Native token batch allocation incomplete")
    if any(not batch.seq_id[index] for index in range(count)):
        raise EngineError("Native token batch sequence allocation incomplete")


def _replace_ctx(options: LoadOptions, n_ctx: int) -> LoadOptions:
    """Копія параметрів із новим контекстом (для повторної спроби)."""
    return LoadOptions(
        n_ctx=n_ctx,
        n_gpu_layers=options.n_gpu_layers,
        n_batch=options.n_batch,
        n_ubatch=options.n_ubatch,
        n_threads=options.n_threads,
        n_threads_batch=options.n_threads_batch,
        flash_attn=options.flash_attn,
        cache_type_k=options.cache_type_k,
        cache_type_v=options.cache_type_v,
        offload_kqv=options.offload_kqv,
        mmproj_path=options.mmproj_path,
        embeddings=options.embeddings,
        use_mmap=options.use_mmap,
        use_mlock=options.use_mlock,
        verify_tensors=options.verify_tensors,
        load_mtp=options.load_mtp,
    ).validated()


def _normalise(vector: list[float]) -> list[float]:
    """L2-нормалізація: косинус тоді дорівнює скалярному добутку."""
    scale = max(map(abs, vector), default=0.0)
    if not scale:
        return vector
    scaled = [value / scale for value in vector]
    total = math.sqrt(math.fsum(value * value for value in scaled))
    return [value / total for value in scaled]


__all__ = [
    "EngineContext",
    "EngineError",
    "GenerationCancelled",
    "GenerationResult",
    "GenerationStats",
    "LoadOptions",
    "LoadedModel",
    "MIN_CTX",
    "NativeEngine",
    "OOM_RETRIES",
    "StreamChunk",
]
