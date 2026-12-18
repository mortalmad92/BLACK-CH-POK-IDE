# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-05 SEC-01 GGUF metadata bounds, type admission and file identity.
# Pass 75: checked tensor directory, quantized extents and native admission.
# Pass 76: bounded metadata cache schema, serialized atomic publication and stale revision fencing.
# Remaining: cross-process cache coherence, content authenticity and physical model compatibility.
"""Читання метаданих GGUF-файлу.

Навіщо власний читач, якщо є ``llama_model_meta_*``: щоб показати
інформацію про модель (архітектура, quantization, контекст, tokenizer,
шари) ЩЕ ДО завантаження ваг у пам'ять. Завантаження 14B-моделі займає
секунди й гігабайти RAM — для списку моделей і перевірки сумісності це
неприйнятно.

Формат GGUF v2/v3 (офіційна специфікація ggml):

* ``char magic[4]`` = ``GGUF``;
* ``uint32 version``;
* ``uint64 tensor_count``, ``uint64 kv_count``;
* далі пари «ключ-значення»: рядок = ``uint64 len`` + UTF-8 байти;
* значення має ``uint32 type`` і власне дані. Тип 9 (ARRAY) рекурсивний.

Читач навмисно не вантажить масиви токенів/мерджів у пам'ять: для них
зберігається лише довжина й позиція. Інакше 150 тисяч рядків словника
(десятки мегабайт і мільйони об'єктів Python) з'їдали б пам'ять на
кожне відкриття списку моделей.
"""

from __future__ import annotations

import json
import logging
import math
import os
import stat
import struct
import threading
import tempfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, BinaryIO, Iterator

#: Магія файлу.
GGUF_MAGIC = b"GGUF"

#: Типи значень GGUF (``enum gguf_type``).
GGUF_TYPE = {
    0: "uint8",
    1: "int8",
    2: "uint16",
    3: "int16",
    4: "uint32",
    5: "int32",
    6: "float32",
    7: "bool",
    8: "string",
    9: "array",
    10: "uint64",
    11: "int64",
    12: "float64",
}

#: Скільки елементів масиву читаємо, якщо це справді потрібно.
_SMALL_ARRAY = 64
_MAX_METADATA_BYTES = 256 * 1024 * 1024
_MAX_RETAINED_BYTES = 32 * 1024 * 1024
_MAX_ARRAY_ITEMS = 4_000_000
_MAX_TENSORS = 1_000_000
_MAX_KEYS = 100_000
_MAX_STRING = 16 * 1024 * 1024
_MAX_KEY = 1024

# On-disk GGML type IDs: (elements per block, bytes per block).
# Upstream ggml/include/ggml.h and ggml/src/ggml-common.h.
_TENSOR_BLOCKS = {
    0: (1, 4), 1: (1, 2), 2: (32, 18), 3: (32, 20),
    6: (32, 22), 7: (32, 24), 8: (32, 34), 9: (32, 36),
    10: (256, 84), 11: (256, 110), 12: (256, 144),
    13: (256, 176), 14: (256, 210), 15: (256, 292),
    16: (256, 66), 17: (256, 74), 18: (256, 98),
    19: (256, 50), 20: (32, 18), 21: (256, 110),
    22: (256, 82), 23: (256, 136), 24: (1, 1),
    25: (1, 2), 26: (1, 4), 27: (1, 8), 28: (1, 8),
    29: (256, 56), 30: (1, 2), 34: (256, 54),
    35: (256, 66), 39: (32, 17), 40: (64, 36),
    41: (128, 18), 42: (64, 18), 43: (1, 1),
}

def _positive_int(value: Any) -> int:
    if type(value) is int:
        return value if 0 < value < 1 << 63 else 0
    if type(value) is float and math.isfinite(value) and value.is_integer():
        return int(value) if 0 < value < 1 << 63 else 0
    return 0


def _stat_identity(info) -> tuple[int, ...]:
    return (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns)


class GgufError(ValueError):
    """Файл не є коректним GGUF."""


@dataclass
class GgufMeta:
    """Розібрані метадані одного GGUF-файлу."""

    path: str = ""
    version: int = 0
    tensor_count: int = 0
    kv_count: int = 0
    values: dict[str, Any] = field(default_factory=dict)
    #: Розміри масивів для великих полів (словник, мерджі) — без самих даних.
    array_lengths: dict[str, int] = field(default_factory=dict)
    layout_verified: bool = False
    tensor_data_bytes: int = 0

    # ── зручні поля ────────────────────────────────────────────────────────
    def get(self, key: str, default: Any = None) -> Any:
        return self.values.get(key, default)

    @property
    def architecture(self) -> str:
        return str(self.get("general.architecture") or "")

    @property
    def name(self) -> str:
        return str(self.get("general.name") or "")

    @property
    def quant(self) -> str:
        """Назва quantization: спершу з файлу, далі з імені файлу."""
        explicit = self.get("general.file_type")
        if isinstance(explicit, int):
            from ._quant import ftype_name

            named = ftype_name(explicit)
            if named:
                return named
        token = self.get("general.quantization_version")
        hint = quant_from_filename(Path(self.path).name)
        if hint:
            return hint
        return f"type {token}" if token is not None else ""

    @property
    def layer_count(self) -> int:
        key = f"{self.architecture}.block_count"
        value = self.get(key)
        return _positive_int(value)

    @property
    def context_length(self) -> int:
        for suffix in ("context_length", "n_ctx_train", "context_size"):
            key = f"{self.architecture}.{suffix}"
            value = self.get(key)
            length = _positive_int(value)
            if length:
                return length
        return 0

    @property
    def embedding_length(self) -> int:
        key = f"{self.architecture}.embedding_length"
        value = self.get(key)
        return _positive_int(value)

    @property
    def head_count(self) -> int:
        value = self.get(f"{self.architecture}.attention.head_count")
        return _positive_int(value)

    @property
    def head_count_kv(self) -> int:
        value = self.get(f"{self.architecture}.attention.head_count_kv")
        return _positive_int(value) or self.head_count

    @property
    def parameter_count(self) -> int:
        value = self.get("general.parameter_count")
        return _positive_int(value)

    @property
    def vocab_size(self) -> int:
        return int(self.array_lengths.get("tokenizer.ggml.tokens") or 0)

    @property
    def tokenizer_model(self) -> str:
        return str(self.get("tokenizer.ggml.model") or "")

    @property
    def has_chat_template(self) -> bool:
        return bool(self.get("tokenizer.chat_template"))

    @property
    def is_embedding_model(self) -> bool:
        """Модель створена для embeddings, а не для генерації тексту."""
        pool = self.get(f"{self.architecture}.pooling_type")
        if pool is not None:
            return True
        name = f"{Path(self.path).name} {self.name}".lower()
        return any(marker in name for marker in ("embed", "bge-", "e5-", "gte-", "nomic"))

    @property
    def is_vision_projector(self) -> bool:
        name = Path(self.path).name.lower()
        if name.startswith("mmproj"):
            return True
        return self.architecture in {"clip", "mtmd"} or bool(self.get("clip.has_vision"))


def quant_from_filename(filename: str) -> str:
    """Витягнути позначку quantization з імені файлу (``Q4_K_M`` тощо)."""
    lowered = filename.lower().replace("-", "_")
    known = (
        "q8_k", "q6_k", "q5_k_m", "q5_k_s", "q4_k_m", "q4_k_s", "q3_k_m", "q3_k_s",
        "q3_k_l", "q2_k", "iq4_nl", "iq4_xs", "iq3_xxs", "iq3_s", "iq2_xs", "iq2_xxs",
        "iq1_s", "iq1_m", "mxFP4".lower(), "q8_0", "q6_0", "q5_1", "q5_0", "q4_1",
        "q4_0", "q3_0", "q2_0", "f16", "bf16", "f32",
    )
    for token in known:
        if token in lowered:
            return token.upper()
    return ""


# ─────────────────────────────────────────────────────────────────────────────
# Низькорівневе читання
# ─────────────────────────────────────────────────────────────────────────────

class _Reader:
    """Bounded buffered reader; no mmap of an untrusted, mutable file."""

    __slots__ = ("_handle", "_size", "_pos", "_retained", "_array_items")

    def __init__(self, handle: BinaryIO, size: int) -> None:
        self._handle = handle
        self._size = size
        self._pos = 0
        self._retained = 0
        self._array_items = 0

    @property
    def pos(self) -> int:
        return self._pos

    def _end(self, size: int) -> int:
        end = self._pos + size
        if size < 0 or end > min(self._size, _MAX_METADATA_BYTES):
            raise GgufError("GGUF metadata exceeds file or parser bounds")
        return end

    def read(self, size: int) -> bytes:
        end = self._end(size)
        chunk = self._handle.read(size)
        if len(chunk) != size:
            raise GgufError("GGUF file truncated while reading")
        self._pos = end
        return chunk

    def skip(self, size: int) -> None:
        end = self._end(size)
        self._handle.seek(end)
        self._pos = end

    def retain(self, size: int) -> None:
        self._retained += size
        if self._retained > _MAX_RETAINED_BYTES:
            raise GgufError("GGUF retained metadata budget exceeded")

    def array_count(self) -> int:
        count = self.u64()
        self._array_items += count
        if self._array_items > _MAX_ARRAY_ITEMS:
            raise GgufError("GGUF array item budget exceeded")
        return count

    def u32(self) -> int:
        return struct.unpack("<I", self.read(4))[0]

    def u64(self) -> int:
        return struct.unpack("<Q", self.read(8))[0]

    def kind(self) -> str:
        code = self.u32()
        if code not in GGUF_TYPE:
            raise GgufError(f"Unknown GGUF metadata type: {code}")
        return GGUF_TYPE[code]

    def string(self, *, limit: int = _MAX_STRING, strict: bool = False) -> str:
        length = self.u64()
        if length > limit:
            raise GgufError("GGUF string exceeds parser limit")
        self.retain(length * 4 + 64)
        try:
            return self.read(length).decode("utf-8", "strict" if strict else "replace")
        except UnicodeError as exc:
            raise GgufError("Invalid GGUF key encoding") from exc

    def skip_string(self) -> None:
        length = self.u64()
        if length > _MAX_STRING:
            raise GgufError("GGUF string exceeds parser limit")
        self.skip(length)


_SCALAR = {
    "uint8": ("<B", 1),
    "int8": ("<b", 1),
    "uint16": ("<H", 2),
    "int16": ("<h", 2),
    "uint32": ("<I", 4),
    "int32": ("<i", 4),
    "float32": ("<f", 4),
    "bool": ("<B", 1),
    "uint64": ("<Q", 8),
    "int64": ("<q", 8),
    "float64": ("<d", 8),
}


def _read_scalar(reader: _Reader, kind: str) -> Any:
    if kind == "string":
        return reader.string()
    if kind not in _SCALAR:
        raise GgufError(f"Unsupported GGUF scalar type: {kind}")
    fmt, size = _SCALAR[kind]
    value = struct.unpack(fmt, reader.read(size))[0]
    if kind == "bool":
        if value not in (0, 1):
            raise GgufError("Invalid GGUF boolean")
        return bool(value)
    if isinstance(value, float) and not math.isfinite(value):
        raise GgufError("Non-finite GGUF metadata")
    return value


def _open_regular(path: Path) -> BinaryIO:
    flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NONBLOCK", 0)
    fd = os.open(path, flags)
    try:
        if not stat.S_ISREG(os.fstat(fd).st_mode):
            raise GgufError("GGUF source is not a regular file")
        return os.fdopen(fd, "rb")
    except BaseException:
        os.close(fd)
        raise


def _validate_tensor_layout(reader: _Reader, meta: GgufMeta, file_size: int) -> None:
    alignment = meta.get("general.alignment", 32)
    if (type(alignment) is not int or not 1 <= alignment <= 1 << 20
            or alignment & (alignment - 1)):
        raise GgufError("Invalid GGUF tensor alignment")
    if not meta.tensor_count:
        raise GgufError("GGUF has no tensor weights")
    names: set[str] = set()
    spans: list[tuple[int, int]] = []
    for _ in range(meta.tensor_count):
        name = reader.string(limit=_MAX_KEY, strict=True)
        if not name or "\x00" in name or name in names:
            raise GgufError("Invalid or duplicate GGUF tensor name")
        names.add(name)
        reader.retain(128)
        rank = reader.u32()
        if not 1 <= rank <= 4:
            raise GgufError("Invalid GGUF tensor rank")
        dims = [reader.u64() for _ in range(rank)]
        if any(not 0 < dim < 1 << 63 for dim in dims):
            raise GgufError("Invalid GGUF tensor dimension")
        elements = math.prod(dims)
        if elements >= 1 << 63:
            raise GgufError("GGUF tensor element count exceeds signed range")
        kind, offset = reader.u32(), reader.u64()
        block = _TENSOR_BLOCKS.get(kind)
        if block is None:
            raise GgufError(f"Unsupported GGUF tensor storage type: {kind}")
        block_elements, block_bytes = block
        if dims[0] % block_elements:
            raise GgufError("GGUF quantized row is not block aligned")
        length = elements // block_elements * block_bytes
        if offset % alignment or length > file_size or offset > file_size - length:
            raise GgufError("GGUF tensor offset or extent exceeds file bounds")
        spans.append((offset, offset + length))
    data_start = (reader.pos + alignment - 1) // alignment * alignment
    if data_start > file_size:
        raise GgufError("GGUF tensor data section is truncated")
    previous_end = 0
    for start, end in sorted(spans):
        if start < previous_end:
            raise GgufError("GGUF tensor data extents overlap")
        if end > file_size - data_start:
            raise GgufError("GGUF tensor data is truncated")
        previous_end = end
    meta.layout_verified = True
    meta.tensor_data_bytes = sum(end - start for start, end in spans)


def read_meta(path: str | Path, *, keep_arrays: bool = False,
              validate_layout: bool = False) -> GgufMeta:
    """Read v2/v3 metadata and optionally verify tensor data extents."""
    target = Path(path)
    meta = GgufMeta(path=str(target))
    with _open_regular(target) as handle:
        initial = os.fstat(handle.fileno())
        if initial.st_size < 24:
            raise GgufError("Файл замалий для GGUF.")
        reader = _Reader(handle, initial.st_size)
        if reader.read(4) != GGUF_MAGIC:
            raise GgufError("Це не GGUF-файл (немає магії GGUF).")
        meta.version = reader.u32()
        if meta.version not in (2, 3):
            raise GgufError(f"Непідтримувана версія GGUF: {meta.version}")
        meta.tensor_count = reader.u64()
        meta.kv_count = reader.u64()
        if meta.kv_count > _MAX_KEYS or meta.tensor_count > _MAX_TENSORS:
            raise GgufError("GGUF header count exceeds parser limits")
        seen: set[str] = set()
        for _ in range(meta.kv_count):
            key = reader.string(limit=_MAX_KEY, strict=True)
            if not key or key == "_error" or key in seen or "\x00" in key:
                raise GgufError("Empty, reserved or duplicate GGUF metadata key")
            seen.add(key)
            kind = reader.kind()
            if kind != "array":
                meta.values[key] = _read_scalar(reader, kind)
                continue
            item_type = reader.kind()
            if item_type == "array":
                raise GgufError("Nested GGUF arrays are not supported")
            count = reader.array_count()
            meta.array_lengths[key] = count
            if item_type == "string":
                if keep_arrays:
                    reader.retain(count * 8)
                    meta.values[key] = [reader.string() for _ in range(count)]
                else:
                    for _ in range(count):
                        reader.skip_string()
                continue
            fmt, item_size = _SCALAR[item_type]
            if not keep_arrays or count > _SMALL_ARRAY * 1024:
                reader.skip(item_size * count)
                continue
            reader.retain(count * 40)
            meta.values[key] = [_read_scalar(reader, item_type) for _ in range(count)]
        if validate_layout:
            _validate_tensor_layout(reader, meta, initial.st_size)
        stamp = _stat_identity(initial)
        # Compare handle observations with handle observations. On Windows
        # path stat and fstat can expose differing file identity/timestamps
        # for the same object. Reopen the named path to fence replacement.
        with _open_regular(target) as current:
            if (_stat_identity(os.fstat(handle.fileno())) != stamp
                    or _stat_identity(os.fstat(current.fileno())) != stamp):
                raise GgufError("GGUF file changed during metadata read")
    return meta


def read_meta_safe(path: str | Path, *, keep_arrays: bool = False,
                   validate_layout: bool = False) -> GgufMeta:
    """Те саме, але помилки не кидають виняток, а лягають у ``values['_error']``."""
    try:
        return read_meta(path, keep_arrays=keep_arrays, validate_layout=validate_layout)
    except (GgufError, OSError) as exc:
        return GgufMeta(path=str(path), values={"_error": str(exc)})


# ─────────────────────────────────────────────────────────────────────────────
# Кеш метаданих
# ─────────────────────────────────────────────────────────────────────────────
#: Розбір метаданих — найдорожча операція списку моделей. Заміряно на цій
#: машині: 7 моделей = 719 мс, а під час старту IDE ``read_meta``
#: викликається **22 рази** (``ModelManager.refresh`` обходить теку кілька
#: разів, плюс ``_gguf_context`` в агенті) = **2257 мс** із 6.3 с старту.
#:
#: Кеш ключується шляхом + ``mtime`` + розміром, тому заміна або докачка
#: файлу автоматично дає новий запис — застарілих даних не буває. Пишеться
#: на диск, щоб пережити перезапуск: саме другий і наступні запуски
#: отримують нульову вартість.

_META_CACHE_NAME = ".gguf-meta-cache.json"
_META_CACHE_VERSION = 3
_CACHE_ENTRIES = 128
_CACHE_ENTRY_BYTES = 64 * 1024
_CACHE_FILE_BYTES = 9 * 1024 * 1024
_META_CACHE: dict[str, dict[str, Any]] = {}
_META_CACHE_LOCK = threading.RLock()
_META_CACHE_LOADED = False
_META_CACHE_DIRTY = False


def _cache_path() -> Path:
    """Де лежить кеш: поруч із моделями, інакше в теці застосунку."""
    try:
        from ..config import app_data_dir

        return Path(app_data_dir()) / _META_CACHE_NAME
    except (ImportError, OSError):
        return Path.home() / _META_CACHE_NAME


def _fingerprint(path: Path) -> str:
    """Cooperative file revision, never a content authentication proof."""
    try:
        with _open_regular(path) as handle:
            info = os.fstat(handle.fileno())
    except (OSError, GgufError):
        return ""
    return ":".join(map(str, _stat_identity(info)))


def _meta_to_cache(meta: GgufMeta) -> dict[str, Any]:
    values = {k: v for k, v in meta.values.items()
              if type(v) in (str, int, float, bool) or v is None}
    return {"version": meta.version, "tensor_count": meta.tensor_count,
            "kv_count": meta.kv_count, "values": values,
            "arrays": dict(meta.array_lengths)}


def _meta_from_cache(data: dict[str, Any], path: str) -> GgufMeta:
    """Validate cached display metadata, not native admission evidence."""
    version = data.get("version")
    tensors, keys = data.get("tensor_count"), data.get("kv_count")
    values, arrays = data.get("values"), data.get("arrays")
    if (type(version) is not int or version not in (2, 3)
            or type(tensors) is not int or not 0 <= tensors <= _MAX_TENSORS
            or type(keys) is not int or not 0 <= keys <= _MAX_KEYS
            or not isinstance(values, dict) or not isinstance(arrays, dict)
            or len(values) + len(arrays) != keys):
        raise GgufError("Invalid cached GGUF metadata header")
    for key in (*values, *arrays):
        if (not isinstance(key, str) or not key or key == "_error"
                or len(key.encode("utf-8")) > _MAX_KEY or "\x00" in key):
            raise GgufError("Invalid cached GGUF metadata key")
    if values.keys() & arrays.keys():
        raise GgufError("Duplicate cached GGUF metadata keys")
    for value in values.values():
        if type(value) not in (str, int, float, bool):
            raise GgufError("Invalid cached GGUF scalar")
        if type(value) is float and not math.isfinite(value):
            raise GgufError("Non-finite cached GGUF scalar")
        if type(value) is int and not -(1 << 63) <= value < 1 << 64:
            raise GgufError("Cached GGUF integer outside format range")
    if (any(type(value) is not int or not 0 <= value <= _MAX_ARRAY_ITEMS
            for value in arrays.values())
            or sum(arrays.values()) > _MAX_ARRAY_ITEMS):
        raise GgufError("Invalid cached GGUF array lengths")
    return GgufMeta(path=path, version=version, tensor_count=tensors,
                    kv_count=keys, values=dict(values), array_lengths=dict(arrays))


def _entry_valid(key: str, entry: Any) -> bool:
    if (not isinstance(key, str) or not key or len(key) > 4096
            or not isinstance(entry, dict) or not isinstance(entry.get("stamp"), str)
            or len(entry["stamp"]) > 256 or not isinstance(entry.get("meta"), dict)):
        return False
    try:
        _meta_from_cache(entry["meta"], key)
        return len(json.dumps({key: entry}, ensure_ascii=True,
                              allow_nan=False).encode("utf-8")) <= _CACHE_ENTRY_BYTES
    except (ValueError, TypeError, OverflowError, RecursionError, UnicodeError):
        return False


def _load_cache() -> None:
    """Bound disk input and publish only independently validated entries."""
    global _META_CACHE_LOADED
    with _META_CACHE_LOCK:
        if _META_CACHE_LOADED:
            return
        _META_CACHE_LOADED = True
        try:
            target = _cache_path()
            if target.is_symlink():
                return
            with _open_regular(target) as handle:
                raw = handle.read(_CACHE_FILE_BYTES + 1)
            if len(raw) > _CACHE_FILE_BYTES:
                return
            data = json.loads(raw)
        except (OSError, ValueError, RecursionError):
            return
        if (not isinstance(data, dict) or data.get("version") != _META_CACHE_VERSION
                or not isinstance(data.get("entries"), dict)):
            return
        for key, value in list(data["entries"].items())[-_CACHE_ENTRIES:]:
            if _entry_valid(key, value):
                _META_CACHE[key] = value


def _save_cache() -> None:
    """Serialize same-process writers and publish via a unique atomic stage."""
    global _META_CACHE_DIRTY
    with _META_CACHE_LOCK:
        if not _META_CACHE_DIRTY:
            return
        stage = None
        try:
            target = _cache_path()
            target.parent.mkdir(parents=True, exist_ok=True)
            raw = json.dumps({"version": _META_CACHE_VERSION, "entries": _META_CACHE},
                             ensure_ascii=True, allow_nan=False).encode("utf-8")
            if len(raw) > _CACHE_FILE_BYTES:
                raise ValueError("GGUF cache serialization exceeds limit")
            with tempfile.NamedTemporaryFile(dir=target.parent, prefix=".gguf-meta-",
                                             suffix=".tmp", delete=False) as handle:
                stage = Path(handle.name)
                handle.write(raw)
                handle.flush()
                os.fsync(handle.fileno())
            os.replace(stage, target)
            _META_CACHE_DIRTY = False
        except (OSError, ValueError, TypeError, RecursionError):
            logging.getLogger("blackchpok.gguf").debug(
                "GGUF metadata cache publication failed", exc_info=True)
        finally:
            if stage is not None:
                try:
                    stage.unlink(missing_ok=True)
                except OSError:
                    logging.getLogger("blackchpok.gguf").debug("Cache stage cleanup failed")


def read_meta_cached(path: str | Path, *, keep_arrays: bool = False) -> GgufMeta:
    """Return a revision-scoped cache hint or reparse the actual file."""
    global _META_CACHE_DIRTY
    target = Path(path)
    try:
        key = str(target.resolve())
    except (OSError, RuntimeError):
        return read_meta_safe(target, keep_arrays=keep_arrays)
    stamp = _fingerprint(target)
    if not stamp or keep_arrays:
        return read_meta_safe(target, keep_arrays=keep_arrays)
    _load_cache()
    with _META_CACHE_LOCK:
        hit = _META_CACHE.get(key)
        if isinstance(hit, dict) and hit.get("stamp") == stamp:
            try:
                meta = _meta_from_cache(hit["meta"], str(target))
                if _fingerprint(target) == stamp:
                    _META_CACHE.pop(key)
                    _META_CACHE[key] = hit
                    return meta
            except (KeyError, TypeError, ValueError, UnicodeError):
                _META_CACHE.pop(key, None)
                _META_CACHE_DIRTY = True
    meta = read_meta_safe(target, keep_arrays=False)
    if "_error" in meta.values:
        return meta
    if _fingerprint(target) != stamp:
        return GgufMeta(path=str(target), values={"_error": "GGUF revision changed during cache read"})
    entry = {"stamp": stamp, "meta": _meta_to_cache(meta)}
    if _entry_valid(key, entry):
        with _META_CACHE_LOCK:
            _META_CACHE.pop(key, None)
            _META_CACHE[key] = entry
            while len(_META_CACHE) > _CACHE_ENTRIES:
                _META_CACHE.pop(next(iter(_META_CACHE)))
            _META_CACHE_DIRTY = True
        _save_cache()
    return meta


def clear_meta_cache() -> None:
    """Забути кеш метаданих (напр., після видалення моделей)."""
    global _META_CACHE_DIRTY
    with _META_CACHE_LOCK:
        _load_cache()
        _META_CACHE.clear()
        _META_CACHE_DIRTY = True
    _save_cache()


def iter_meta(path: str | Path) -> Iterator[tuple[str, Any]]:
    """Потоково перебрати пари ключ-значення (для діагностики)."""
    yield from read_meta(path, keep_arrays=False).values.items()


def looks_like_gguf(path: str | Path) -> bool:
    """Швидка перевірка магії без розбору метаданих."""
    try:
        with _open_regular(Path(path)) as handle:
            return handle.read(4) == GGUF_MAGIC
    except (GgufError, OSError):
        return False


__all__ = [
    "GGUF_MAGIC",
    "GGUF_TYPE",
    "GgufError",
    "GgufMeta",
    "clear_meta_cache",
    "iter_meta",
    "looks_like_gguf",
    "quant_from_filename",
    "read_meta",
    "read_meta_cached",
    "read_meta_safe",
]
