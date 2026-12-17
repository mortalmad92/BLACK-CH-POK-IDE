# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-05 SEC-01 structural integrity includes checked tensor extents.
# Pass 86: coherent native placement estimates, independent RAM/VRAM and metadata geometry.
# Remaining: architecture-specific cache allocation, cryptographic authenticity and GPU acceptance.
"""Діагностика моделі без завантаження ваг: метадані, quantization, прогнози.

Модуль поєднує два джерела істини:

* :mod:`.gguf` — швидке читання заголовка (архітектура, шари, контекст,
  словник, шаблон чату);
* :mod:`..hardware` — профіль заліза й бюджети RAM/VRAM.

На виході — :class:`ModelReport` із чесними прогнозами: скільки пам'яті
займуть ваги, KV-кеш і буфери, скільки шарів реально покласти на GPU і
чи модель узагалі запуститься на цьому залізі. Нічого не вигадуємо: якщо
метаданих немає, поля лишаються нульовими й позначаються як «невідомо».
"""

from __future__ import annotations

import logging
import math
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from ..hardware import GB, RUNTIME_OVERHEAD_GB, HardwareProfile
from . import gguf

LOG = logging.getLogger("blackchpok.native.inspect")

#: Скільки VRAM лишаємо драйверу й робочому столу.
VRAM_RESERVE_GB = 1.0
#: Резерв системної пам'яті.
RAM_RESERVE_GB = 3.0
#: Частка вільної RAM, яку дозволяємо зайняти моделі.
RAM_SHARE = 0.75
#: Байтів на елемент KV-кешу для різних типів.
KV_BYTES = {"f16": 2.0, "bf16": 2.0, "f32": 4.0, "q8_0": 34 / 32,
            "q5_1": 24 / 32, "q5_0": 22 / 32, "q4_1": 20 / 32, "q4_0": 18 / 32,
            "iq4_nl": 0.625}


@dataclass
class ModelReport:
    """Усе, що IDE знає про модель ПЕРЕД завантаженням."""

    path: str = ""
    exists: bool = False
    file_size_gb: float = 0.0
    error: str = ""

    architecture: str = ""
    name: str = ""
    quant: str = ""
    bits_per_weight: float = 4.8
    layer_count: int = 0
    context_train: int = 0
    embedding_length: int = 0
    head_count: int = 0
    head_count_kv: int = 0
    key_length: int = 0
    value_length: int = 0
    vocab_size: int = 0
    tokenizer_model: str = ""
    parameter_count: int = 0
    has_chat_template: bool = False
    is_embedding: bool = False
    is_vision_projector: bool = False
    meta_version: int = 0

    #: Прогнози для конкретного заліза (0 = не рахували).
    weights_gb: float = 0.0
    kv_gb: float = 0.0
    overhead_gb: float = 0.0
    suggested_ctx: int = 0
    suggested_gpu_layers: int = 0
    suggested_batch: int = 0
    suggested_threads: int = 0
    kv_cache_type: str = "q8_0"
    kv_in_ram: bool = False
    vram_needed_gb: float = 0.0
    ram_needed_gb: float = 0.0
    fits: str = "unknown"           # gpu | hybrid | cpu | impossible | unknown
    notes: list[str] = field(default_factory=list)
    raw_meta: dict[str, Any] = field(default_factory=dict)

    # ── похідні ────────────────────────────────────────────────────────────
    @property
    def params_b(self) -> float:
        """Параметрів у мільярдах (з метаданих або оцінка за розміром)."""
        if self.parameter_count:
            return self.parameter_count / 1e9
        if self.file_size_gb and self.bits_per_weight:
            return self.file_size_gb * 8.0 * 1024 ** 3 / (self.bits_per_weight * 1e9)
        return 0.0

    @property
    def display_name(self) -> str:
        return self.name or Path(self.path).stem

    def to_dict(self) -> dict[str, Any]:
        data = {
            key: value for key, value in self.__dict__.items()
            if key not in {"raw_meta", "notes"}
        }
        data.update(
            {
                "display_name": self.display_name,
                "params_b": round(self.params_b, 2),
                "notes": list(self.notes),
                "file_size_gb": round(self.file_size_gb, 2),
                "weights_gb": round(self.weights_gb, 2),
                "kv_gb": round(self.kv_gb, 2),
                "overhead_gb": round(self.overhead_gb, 2),
                "vram_needed_gb": round(self.vram_needed_gb, 2),
                "ram_needed_gb": round(self.ram_needed_gb, 2),
            }
        )
        return data

    def summary(self) -> str:
        """Один рядок для списку моделей."""
        parts = [self.display_name]
        if self.quant:
            parts.append(self.quant)
        if self.params_b:
            parts.append(f"{self.params_b:.1f}B")
        if self.context_train:
            parts.append(f"ctx {self.context_train // 1024}K")
        parts.append(f"{self.file_size_gb:.1f} ГБ")
        return " · ".join(parts)


def inspect(path: str | Path, *, profile: HardwareProfile | None = None,
            ctx: int = 0, gpu_layers: int | None = None,
            cache_type: str = "") -> ModelReport:
    """Прочитати метадані моделі й (за потреби) спрогнозувати розміщення.

    ``ctx`` — бажаний контекст; 0 означає «підібрати автоматично».
    """
    target = Path(path)
    report = ModelReport(path=str(target))
    if not target.exists():
        report.error = "Файл не знайдено."
        return report
    report.exists = True
    try:
        report.file_size_gb = target.stat().st_size / GB
    except OSError as exc:
        report.error = str(exc)
        return report

    # Кешований варіант: ``inspect`` викликається для КОЖНОЇ моделі при
    # кожному ``ModelManager.refresh`` (а той — кілька разів за старт).
    # Заміряно: 22 розбори метаданих = 2257 мс із 6.3 с старту.
    # ``verify_integrity`` нижче навмисно лишається на ``read_meta_safe``:
    # там перевіряють ЩОЙНО завантажений файл, і кеш приховав би обрив.
    meta = gguf.read_meta_cached(target)
    if "_error" in meta.values:
        report.error = str(meta.values["_error"])
        return report

    report.meta_version = meta.version
    report.architecture = meta.architecture
    report.name = meta.name
    report.quant = meta.quant
    from ._quant import bits_per_weight

    report.bits_per_weight = bits_per_weight(report.quant)
    report.layer_count = meta.layer_count
    report.context_train = meta.context_length
    report.embedding_length = meta.embedding_length
    report.head_count = meta.head_count
    report.head_count_kv = meta.head_count_kv
    for field_name in ("key_length", "value_length"):
        value = meta.get(f"{meta.architecture}.attention.{field_name}")
        if type(value) is int and 0 < value <= 65536:
            setattr(report, field_name, value)
    report.vocab_size = meta.vocab_size
    report.tokenizer_model = meta.tokenizer_model
    report.parameter_count = meta.parameter_count
    report.has_chat_template = meta.has_chat_template
    report.is_embedding = meta.is_embedding_model
    report.is_vision_projector = meta.is_vision_projector
    report.raw_meta = {
        "tensor_count": meta.tensor_count,
        "kv_count": meta.kv_count,
        "version": meta.version,
        "tokenizer_model": meta.tokenizer_model,
    }
    if not report.layer_count:
        report.notes.append("У метаданих немає кількості шарів — offload рахуємо за оцінкою.")
    if not report.has_chat_template:
        report.notes.append("Немає шаблону чату в GGUF: потрібен адаптер формату повідомлень.")

    if profile is not None:
        predict(report, profile, ctx=ctx, gpu_layers=gpu_layers, cache_type=cache_type)
    return report


def kv_cache_gb(report: ModelReport, ctx: int, cache_type: str = "f16",
                *, value_cache_type: str | None = None) -> float:
    """Estimate dense KV storage, including quantization block overhead."""
    if ctx <= 0:
        return 0.0
    layers = report.layer_count or 48
    heads = report.head_count or 32
    kv_heads = report.head_count_kv or heads
    head_dim = (report.embedding_length / heads) if report.embedding_length else 128
    k = report.key_length or head_dim
    v = report.value_length or head_dim
    key_bytes = KV_BYTES.get(cache_type, 4.0)
    value_bytes = KV_BYTES.get(value_cache_type or cache_type, 4.0)
    return layers * kv_heads * (k * key_bytes + v * value_bytes) * ctx / GB


def _ctx_candidates(context_train: int, want: int) -> list[int]:
    if type(want) is not int or not 0 <= want <= 2_097_152:
        raise ValueError("Invalid requested native context")
    ceiling = min(context_train or 32768, 2_097_152)
    ceiling = min(ceiling, want) if want else min(ceiling, 65536)
    steps = {65536, 32768, 24576, 16384, 12288, 8192, 6144, 4096, 2048, 1024, 512, ceiling}
    return sorted((value for value in steps if 0 < value <= ceiling), reverse=True)


def predict(report: ModelReport, profile: HardwareProfile,
            *, ctx: int = 0, gpu_layers: int | None = None,
            cache_type: str = "") -> ModelReport:
    """Estimate model placement without pretending a capacity is a free-memory measurement."""
    if gpu_layers is not None and (type(gpu_layers) is not int or not -1 <= gpu_layers <= 65536):
        raise ValueError("Invalid requested GPU layers")
    if not isinstance(cache_type, str):
        raise ValueError("Invalid requested KV cache type")
    report.weights_gb = report.file_size_gb
    report.vram_needed_gb = report.ram_needed_gb = report.kv_gb = 0.0
    report.suggested_ctx = report.suggested_gpu_layers = report.suggested_batch = 0
    report.kv_cache_type, report.kv_in_ram = cache_type or "q8_0", False
    report.fits = "unknown"
    report.overhead_gb = RUNTIME_OVERHEAD_GB
    report.suggested_threads = max(1, min(profile.cpu_threads or 4, 16))
    # Remove only previous prediction messages, retaining parser diagnostics.
    report.notes[:] = [note for note in report.notes if not note.startswith("[placement] ")]
    def note(value):
        report.notes.append("[placement] " + value)
    if report.is_vision_projector:
        report.fits = "projector"
        note("Це файл проєктора, а не окрема модель.")
        return report
    if not math.isfinite(report.weights_gb) or report.weights_gb <= 0 or report.error:
        note("Немає достовірного розміру ваг.")
        return report
    if not (report.layer_count and report.head_count and report.embedding_length):
        note("Неповна геометрія GGUF: використано консервативну оцінку KV.")
    if report.architecture and any(token in report.architecture.lower()
                                   for token in ("mamba", "rwkv", "qwen3next")):
        note("Архітектурно-залежний кеш потребує нативної перевірки.")
    vram_budget = profile.vram_budget_gb
    ram_budget = profile.ram_budget_gb
    choices = _ctx_candidates(report.context_train, ctx)
    layers = report.layer_count or 0

    def estimate(context, gpu_layers, cache, in_ram):
        share = 1.0 if gpu_layers == -1 else min(1.0, gpu_layers / max(layers, 1))
        kv = kv_cache_gb(report, context, cache)
        gpu_kv = 0.0 if in_ram else kv * share
        gpu_need = report.weights_gb * share + gpu_kv + (report.overhead_gb if share else 0)
        ram_need = report.weights_gb * (1 - share) + kv - gpu_kv + report.overhead_gb
        return kv, gpu_need, ram_need

    def accept(context, gpu_layers, cache, in_ram):
        kv, gpu_need, ram_need = estimate(context, gpu_layers, cache, in_ram)
        if gpu_need > vram_budget or ram_need > ram_budget:
            return False
        shared = profile.shared_memory_budget_gb
        if shared is not None and gpu_need + ram_need > shared:
            return False
        report.suggested_ctx = context
        report.suggested_gpu_layers = gpu_layers
        report.suggested_batch = min(context, 512 if gpu_layers and vram_budget >= 8 and not in_ram else 256)
        report.kv_cache_type, report.kv_in_ram = cache, in_ram
        report.kv_gb, report.vram_needed_gb, report.ram_needed_gb = kv, gpu_need, ram_need
        full = gpu_layers == -1 or (layers > 0 and gpu_layers >= layers)
        report.fits = "gpu" if full else "hybrid" if gpu_layers else "cpu"
        return True

    cache_choices = ((cache_type, False), (cache_type, True)) if cache_type else (
        ("q8_0", False), ("f16", False), ("q8_0", True))
    primary_cache = cache_type or "q8_0"
    if gpu_layers is not None:
        # The load API must estimate the actual selected layers and format,
        # not silently use a fit calculated for another configuration.
        for context in choices:
            for cache, in_ram in cache_choices if gpu_layers else ((primary_cache, False),):
                if accept(context, gpu_layers, cache, in_ram):
                    return report
    elif vram_budget > 0:
        for context in choices:
            for cache, in_ram in cache_choices:
                if accept(context, -1, cache, in_ram):
                    return report
        if layers > 1:
            for context in choices:
                kv = kv_cache_gb(report, context, primary_cache)
                for in_ram in (False, True):
                    cost = report.weights_gb + (0 if in_ram else kv)
                    share = max(0.0, (vram_budget - report.overhead_gb) / cost)
                    count = min(layers - 1, int(layers * share))
                    if count and accept(context, count, primary_cache, in_ram):
                        note(f"Частковий offload: {count} із {layers} шарів.")
                        return report
    if gpu_layers is None:
        for context in choices:
            if accept(context, 0, primary_cache, False):
                return report

    report.fits = "impossible"
    report.suggested_ctx = choices[-1]
    report.suggested_gpu_layers = gpu_layers if gpu_layers is not None else 0
    report.suggested_batch = min(report.suggested_ctx, 256)
    report.kv_gb, report.vram_needed_gb, report.ram_needed_gb = estimate(
        report.suggested_ctx, report.suggested_gpu_layers, primary_cache, False)
    note(f"Немає розміщення в межах бюджетів RAM {ram_budget:.1f} ГБ / VRAM {vram_budget:.1f} ГБ.")
    return report


# ─────────────────────────────────────────────────────────────────────────────
# Пакетна перевірка
# ─────────────────────────────────────────────────────────────────────────────

def inspect_many(paths: list[str | Path], *,
                 profile: HardwareProfile | None = None) -> list[ModelReport]:
    """Прочитати кілька файлів; збій одного не валить решту."""
    reports: list[ModelReport] = []
    for path in paths:
        try:
            reports.append(inspect(path, profile=profile))
        except Exception as exc:                     # noqa: BLE001 - список не має падати
            LOG.debug("Не вдалось прочитати %s", path, exc_info=True)
            reports.append(ModelReport(path=str(path), error=f"{type(exc).__name__}: {exc}"))
    return reports


def verify_integrity(path: str | Path, *, expected_size: int = 0,
                     chunk: int = 1 << 20) -> dict[str, Any]:
    """Перевірити цілісність файлу моделі.

    Перевіряємо три речі, які реально ловлять обірване завантаження:
    магія GGUF на початку, читабельність метаданих і (якщо відомий)
    очікуваний розмір. Повний SHA-256 рахується лише на вимогу — на
    14-гігабайтному файлі це десятки секунд, і робити це мовчки не можна.
    """
    target = Path(path)
    result: dict[str, Any] = {"path": str(target), "ok": False, "problems": []}
    if not target.exists():
        result["problems"].append("Файл відсутній.")
        return result
    try:
        size = target.stat().st_size
    except OSError as exc:
        result["problems"].append(f"Немає доступу: {exc}")
        return result
    result["size_bytes"] = size
    result["size_gb"] = round(size / GB, 2)
    if size == 0:
        result["problems"].append("Файл порожній.")
        return result
    if expected_size and size != expected_size:
        result["problems"].append(
            f"Розмір {size} не збігається з очікуваним {expected_size} "
            f"(не докачано {max(0, expected_size - size)} байт).")
    if not gguf.looks_like_gguf(target):
        result["problems"].append("Немає магії GGUF — це не файл моделі або він обірваний.")
        return result
    meta = gguf.read_meta_safe(target, validate_layout=True)
    if "_error" in meta.values:
        result["problems"].append(f"Метадані не читаються: {meta.values['_error']}")
        return result
    result["architecture"] = meta.architecture
    result["quant"], result["layers"] = meta.quant, meta.layer_count
    result["tensors"] = meta.tensor_count
    result["layout_verified"] = meta.layout_verified
    result["tensor_data_bytes"] = meta.tensor_data_bytes
    result["content_authenticated"] = False
    if not meta.layout_verified:
        result["problems"].append("Tensor layout was not verified.")
    if meta.tensor_count <= 0:
        result["problems"].append("У файлі немає тензорів — ваги не завантажені.")
    result["ok"] = not result["problems"]
    return result


def sha256_of(path: str | Path, *, chunk: int = 1 << 20,
              on_progress: "Any | None" = None) -> str:
    """SHA-256 файлу (для звірки з опублікованим хешем)."""
    import hashlib

    digest = hashlib.sha256()
    total = Path(path).stat().st_size
    done = 0
    with open(path, "rb") as handle:
        while True:
            block = handle.read(chunk)
            if not block:
                break
            digest.update(block)
            done += len(block)
            if on_progress is not None:
                on_progress(done, total)
    return digest.hexdigest()


__all__ = [
    "KV_BYTES",
    "ModelReport",
    "inspect",
    "inspect_many",
    "kv_cache_gb",
    "predict",
    "sha256_of",
    "verify_integrity",
]
