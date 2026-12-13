# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-05 SEC-01 model lookup, mutation name/path admission and no-overwrite download publication.
# Pass 70: strong HTTP resume validator and exclusive copy publication.
# Pass 83: recover complete staged downloads, preserve rejected artifacts and no-overwrite rename.
# Remaining: cross-process concurrent filesystem mutation, trusted full-content digests, runtime acceptance.
"""Менеджер моделей BLACKCHPOK: список, інспекція, завантаження, видалення.

Відмінності від наявного ``model_hub`` (він лишається для пошуку в HF):

* тут — ЖИТТЄВИЙ ЦИКЛ ФАЙЛІВ: додати локальний файл, перевірити
  цілісність, видалити з підтвердженням, показати точні метадані GGUF;
* прогноз RAM/VRAM рахується з реальних метаданих моделі, а не з назви;
* завантаження підтримує докачку, контроль вільного місця та скасування.

Модуль не залежить від tkinter і не робить мережевих запитів під час
звичайного читання списку: тільки локальний диск.
"""

from __future__ import annotations

import json
import hashlib
import tempfile
import logging
import os
import re
import stat
import shutil
import threading
import time
import urllib.error
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable, Iterable

from ..hardware import GB, HardwareProfile
from . import gguf, inspect as inspect_mod
from .embeddings import model_revision

LOG = logging.getLogger("blackchpok.native.manager")

#: Розширення, які вважаємо моделями.
MODEL_SUFFIXES = (".gguf",)
#: Скільки байт лишаємо на диску після завантаження.
DISK_MARGIN_GB = 1.0
#: Розмір блоку читання при завантаженні.
CHUNK = 1 << 20


class ModelManagerError(RuntimeError):
    """Операція з моделлю неможлива."""


def _model_filename(name: str) -> str:
    """A portable single filename, never an absolute or relative path."""
    if (not isinstance(name, str) or not name or name != name.strip()
            or name.endswith((".", " ")) or any(ord(c) < 32 or c in '/\\:<>|?*"' for c in name)
            or name in (".", "..")):
        raise ModelManagerError("Invalid model filename")
    if name.split(".", 1)[0].upper() in (
            {"CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"}
            | {f"{prefix}{i}" for prefix in ("COM", "LPT") for i in range(1, 10)}
            | {f"{prefix}{i}" for prefix in ("COM", "LPT") for i in "¹²³"}):
        raise ModelManagerError("Reserved model filename")
    filename = name if name.lower().endswith(".gguf") else name + ".gguf"
    try:
        if len(filename.encode("utf-8")) > 230:
            raise ModelManagerError("Model filename exceeds portable length limit")
    except UnicodeError as exc:
        raise ModelManagerError("Invalid model filename encoding") from exc
    return filename


def _linked(path: Path) -> bool:
    return path.is_symlink() or bool(getattr(path, "is_junction", lambda: False)())


def _regular_unlinked(path: Path) -> None:
    if _linked(path):
        raise ModelManagerError("Linked model files are not mutable")
    try:
        info = path.lstat()
    except FileNotFoundError:
        return
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
        raise ModelManagerError("Model file is not an unshared regular file")


def _strong_etag(value: str) -> str:
    return value if isinstance(value, str) and re.fullmatch(r'"[\x21\x23-\x7e]{1,512}"', value) else ""


def _url_identity(url: str, *, redirected: bool = False) -> str:
    parsed = urllib.request.urlparse(url)
    if parsed.scheme not in ("https", "http") or not parsed.hostname:
        raise ModelManagerError("Invalid HTTP model URL")
    if redirected:
        # Signed CDN query strings can rotate; bind the final origin/path.
        url = parsed._replace(query="", fragment="").geturl()
    return hashlib.sha256(url.encode("utf-8")).hexdigest()


def _resume_record(path: Path) -> dict:
    _regular_unlinked(path)
    try:
        with path.open("rb") as handle:
            raw = handle.read(8193)
        if len(raw) > 8192:
            raise ValueError("oversized resume record")
        record = json.loads(raw)
        if not isinstance(record, dict):
            raise ValueError("invalid resume record")
        return record
    except (OSError, ValueError, RecursionError) as exc:
        raise ModelManagerError("Cannot authenticate partial download; retain or move the partial file") from exc


def _write_resume_record(path: Path, record: dict) -> None:
    _regular_unlinked(path)
    with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=path.parent,
                                     prefix=".resume-", delete=False) as handle:
        stage = Path(handle.name)
        try:
            json.dump(record, handle, allow_nan=False)
            handle.flush()
            os.fsync(handle.fileno())
        except BaseException:
            handle.close()
            stage.unlink(missing_ok=True)
            raise
    try:
        os.replace(stage, path)
    finally:
        stage.unlink(missing_ok=True)


@dataclass
class ModelEntry:
    """Один файл моделі в теці моделей."""

    path: str
    name: str = ""
    size_gb: float = 0.0
    quant: str = ""
    architecture: str = ""
    layers: int = 0
    context: int = 0
    parameters_b: float = 0.0
    has_chat_template: bool = False
    is_projector: bool = False
    is_embedding: bool = False
    fits: str = "unknown"
    suggested_ctx: int = 0
    suggested_gpu_layers: int = 0
    vram_needed_gb: float = 0.0
    ram_needed_gb: float = 0.0
    notes: list[str] = field(default_factory=list)
    error: str = ""
    modified_at: float = 0.0
    #: Чи файл повний (магія GGUF + читабельні метадані).
    complete: bool = True
    #: Файли-проєктори поруч (mmproj) — потрібні для зору.
    projector: str = ""

    @property
    def key(self) -> str:
        return Path(self.path).stem

    def to_dict(self) -> dict[str, Any]:
        data = dict(self.__dict__)
        data["key"] = self.key
        for field_name in ("size_gb", "parameters_b", "vram_needed_gb", "ram_needed_gb"):
            data[field_name] = round(float(data[field_name] or 0.0), 2)
        return data

    def summary(self) -> str:
        bits = [self.name or self.key]
        if self.quant:
            bits.append(self.quant)
        if self.parameters_b:
            bits.append(f"{self.parameters_b:.1f}B")
        if self.context:
            bits.append(f"ctx {self.context // 1024}K")
        bits.append(f"{self.size_gb:.1f} ГБ")
        if self.fits:
            bits.append({"gpu": "GPU", "hybrid": "гібрид", "cpu": "CPU",
                         "impossible": "не влізе", "projector": "проєктор",
                         "unknown": "?"}.get(self.fits, self.fits))
        return " · ".join(bits)


# ─────────────────────────────────────────────────────────────────────────────
# Тека моделей
# ─────────────────────────────────────────────────────────────────────────────

def models_dir() -> Path:
    """Тека моделей (та сама, що бачить решта IDE)."""
    from ..model_hub import models_dir as _models_dir

    return Path(_models_dir())


def _free_gb(path: Path) -> float:
    try:
        return shutil.disk_usage(path).free / GB
    except OSError:
        return 0.0


def _drop_part(path: Path, *, reason: str = "") -> bool:
    """Прибрати недокачуваний ``.part`` і сказати про це в журналі.

    Навіщо окрема функція: ``.part`` не показується в списку моделей
    (``_scan`` фільтрує за ``.gguf``), тому пошкоджений або скасований
    файл **невидимо** займає місце. На цій машині так лежало 945 МБ.

    Мережевий обрив сюди НЕ веде: такий ``.part`` придатний для докачки
    через ``Range``, і його треба зберегти.
    """
    try:
        if not path.exists():
            return False
        size_mb = path.stat().st_size / (1024 * 1024)
        path.unlink()
    except OSError as exc:
        LOG.warning("Не вдалось прибрати %s: %s", path.name, exc)
        return False
    LOG.info("Прибрано %s (%.1f МБ) — %s", path.name, size_mb,
             reason or "недокачуваний")
    return True


def _projectors_in(folder: Path) -> list[Path]:
    return sorted(
        (item for item in folder.glob("*.gguf")
         if _is_projector(item)),
        key=lambda item: item.name,
    )


def _is_projector(path: Path) -> bool:
    """Чи це файл проєктора зору (а не модель).

    Правило беремо з :func:`blackchpok_ide.model_hub.is_projector_path`, а
    не з власної перевірки: раніше тут стояло ``startswith("mmproj")``, і
    офіційний файл mistralai ``…-BF16-mmproj.gguf`` (``mmproj`` у кінці)
    вважався МОДЕЛЛЮ. Через це список моделей показував проєктор, а вибір
    «найбільшої моделі» міг віддати шлях до нього.
    """
    from ..model_hub import is_projector_path

    return is_projector_path(path)


def _match_projector(model: Path, candidates: Iterable[Path]) -> str:
    """Підібрати файл-проєктор для мультимодальної моделі.

    Правило просте: збіг за «сімейством» у назві (``Qwen3VL``, ``Qwen2.5-VL``),
    інакше — єдиний проєктор у теці.
    """
    pool = list(candidates)
    if not pool:
        return ""
    stem = model.stem.lower()
    families = [token for token in ("qwen3vl", "qwen3-vl", "qwen2.5-vl", "qwen2vl",
                                    "llava", "minicpm", "gemma3", "internvl")
                if token in stem]
    for family in families:
        flat = family.replace(".", "").replace("-", "")
        for candidate in pool:
            name = candidate.stem.lower().replace(".", "").replace("-", "")
            if flat in name:
                return str(candidate)
    return str(pool[0]) if len(pool) == 1 else ""


# ─────────────────────────────────────────────────────────────────────────────
# Менеджер
# ─────────────────────────────────────────────────────────────────────────────

class ModelManager:
    """Керування файлами моделей у теці IDE."""

    def __init__(self, folder: str | Path | None = None) -> None:
        self.folder = Path(folder) if folder else models_dir()
        self._cache: dict[str, ModelEntry] = {}
        self._cache_time = 0.0
        self._lock = threading.RLock()
        self._download_lock = threading.Lock()

    # ── читання ───────────────────────────────────────────────────────────
    def refresh(self, *, profile: HardwareProfile | None = None,
                force: bool = True) -> list[ModelEntry]:
        """Перечитати теку моделей."""
        with self._lock:
            if not force and self._cache and (time.time() - self._cache_time) < 30:
                return list(self._cache.values())
            entries = self._scan(profile)
            self._cache = {entry.path: entry for entry in entries}
            self._cache_time = time.time()
            return entries

    def _scan(self, profile: HardwareProfile | None) -> list[ModelEntry]:
        folder = self.folder
        if not folder.exists():
            return []
        projectors = _projectors_in(folder)
        entries: list[ModelEntry] = []
        for item in sorted(folder.iterdir()):
            if not item.is_file() or item.suffix.lower() not in MODEL_SUFFIXES:
                continue
            entry = self._describe(item, profile)
            if entry.is_projector:
                continue                      # проєктори показуємо окремо
            entry.projector = _match_projector(item, projectors)
            entries.append(entry)
        entries.sort(key=lambda item: item.size_gb, reverse=True)
        return entries

    def _describe(self, path: Path, profile: HardwareProfile | None) -> ModelEntry:
        entry = ModelEntry(path=str(path), name=path.stem)
        try:
            stat = path.stat()
            entry.size_gb = stat.st_size / GB
            entry.modified_at = stat.st_mtime
        except OSError as exc:
            entry.error = str(exc)
            entry.complete = False
            return entry
        report = inspect_mod.inspect(path, profile=profile)
        entry.error = report.error
        entry.architecture = report.architecture
        entry.quant = report.quant
        entry.layers = report.layer_count
        entry.context = report.context_train
        entry.parameters_b = round(report.params_b, 2)
        entry.has_chat_template = report.has_chat_template
        entry.is_projector = report.is_vision_projector
        entry.is_embedding = report.is_embedding
        entry.fits = report.fits
        entry.suggested_ctx = report.suggested_ctx
        entry.suggested_gpu_layers = report.suggested_gpu_layers
        entry.vram_needed_gb = report.vram_needed_gb
        entry.ram_needed_gb = report.ram_needed_gb
        entry.notes = list(report.notes)
        entry.complete = not report.error
        if report.name:
            entry.name = report.name
        return entry

    def get(self, key_or_path: str) -> ModelEntry | None:
        """Знайти модель за шляхом, іменем файлу або ключем (без розширення)."""
        target = (key_or_path or "").strip()
        if not target:
            return None
        candidate = Path(target)
        if candidate.is_absolute() or "/" in target or "\\" in target:
            matches = [candidate]
        else:
            matches = [candidate]
            with self._lock:
                matches.extend(Path(entry.path) for entry in self._cache.values())
            if self.folder.is_dir():
                matches.extend(self.folder.iterdir())
            target_key = os.path.normcase(target)
            matches = [path for path in matches if target_key in
                       (os.path.normcase(path.name), os.path.normcase(path.stem))]
        valid = {}
        for path in matches:
            if path.suffix.lower() not in MODEL_SUFFIXES or not path.is_file():
                continue
            canonical = path.resolve()
            valid.setdefault(os.path.normcase(str(canonical)), path)
        if len(valid) > 1:
            raise ModelManagerError("Ambiguous model alias; specify the full GGUF path")
        if not valid:
            return None
        path = next(iter(valid.values()))
        entry = self._describe(path, None)
        entry.projector = _match_projector(path, _projectors_in(path.parent))
        return entry

    def mutable_path(self, path: str | Path) -> Path:
        """Validate a model mutation without following linked descendants."""
        source = Path(path).absolute()
        root = self.folder.absolute()
        try:
            relative = source.relative_to(root)
            source.resolve().relative_to(root.resolve())
        except ValueError as exc:
            raise ModelManagerError("Model is outside the model folder") from exc
        current = root
        if not relative.parts or ".." in relative.parts:
            raise ModelManagerError("Invalid model mutation path")
        for part in relative.parts:
            current = current / part
            if _linked(current):
                raise ModelManagerError("Linked model path is not mutable")
        if source.suffix.lower() not in MODEL_SUFFIXES:
            raise ModelManagerError("Not a GGUF model")
        _regular_unlinked(source)
        return source

    def local_models(self) -> list[ModelEntry]:
        return self.refresh()

    # ── зміни ─────────────────────────────────────────────────────────────
    def add_local(self, source: str | Path, *, copy: bool = False,
                  on_progress: Callable[[str], None] | None = None) -> ModelEntry:
        """Додати наявний локальний файл моделі.

        ``copy=False`` (типово) НЕ переносить файл: він лишається там, де
        лежить, а IDE просто бере його в обіг. Копіювання вмикають явно —
        інакше на 14-гігабайтній моделі воно б мовчки зайняло диск.
        """
        target = Path(source)
        if not target.exists() or not target.is_file():
            raise ModelManagerError(f"Файл не знайдено: {target}")
        if target.suffix.lower() not in MODEL_SUFFIXES:
            raise ModelManagerError("Підтримуються лише файли .gguf.")
        original = model_revision(target)
        check = inspect_mod.verify_integrity(target)
        if not check.get("ok") or model_revision(target) != original:
            raise ModelManagerError("Local model failed structural preflight")
        self.folder.mkdir(parents=True, exist_ok=True)
        destination = self.folder / _model_filename(target.name)
        if copy:
            if destination.exists() and destination.resolve() != target.resolve():
                raise ModelManagerError(f"У теці моделей уже є {destination.name}.")
            if destination.resolve() != target.resolve():
                needed = target.stat().st_size / GB
                if _free_gb(self.folder) < needed + DISK_MARGIN_GB:
                    raise ModelManagerError(
                        f"Недостатньо місця: потрібно {needed:.1f} ГБ + запас.")
                if on_progress:
                    on_progress(f"Копіюю {target.name}…")
                _regular_unlinked(destination)
                if model_revision(target) != original:
                    raise ModelManagerError("Source model changed before copy")
                expected = target.stat().st_size
                stage = None
                try:
                    with tempfile.NamedTemporaryFile(dir=self.folder, prefix=".model-copy-",
                                                     suffix=".part", delete=False) as handle:
                        stage = Path(handle.name)
                        with target.open("rb") as source_handle:
                            shutil.copyfileobj(source_handle, handle, length=CHUNK)
                        handle.flush()
                        os.fsync(handle.fileno())
                    if model_revision(target) != original or stage.stat().st_size != expected:
                        raise ModelManagerError("Source model changed during copy")
                    check = inspect_mod.verify_integrity(stage, expected_size=expected)
                    if not check["ok"]:
                        raise ModelManagerError("Copied GGUF did not pass structural validation")
                    os.link(stage, destination)
                finally:
                    if stage is not None:
                        stage.unlink(missing_ok=True)
            target = destination
        if on_progress:
            on_progress(f"Модель доступна: {target.name}")
        return self._describe(target, None)

    def delete(self, key_or_path: str, *, confirm: bool = False) -> bool:
        """Видалити модель. Без ``confirm=True`` нічого не робить.

        Це навмисно: видалення ваг — незворотна дія на гігабайти. Виклик
        без підтвердження повертає ``False`` і НЕ чіпає файл.
        """
        if not confirm:
            LOG.info("Видалення %s скасовано: немає підтвердження", key_or_path)
            return False
        entry = self.get(key_or_path)
        if entry is None:
            raise ModelManagerError(f"Модель не знайдено: {key_or_path}")
        path = self.mutable_path(entry.path)
        try:
            path.unlink()
        except OSError as exc:
            raise ModelManagerError(f"Не вдалось видалити: {exc}") from exc
        with self._lock:
            self._cache.pop(str(path), None)
        LOG.info("Модель видалено: %s", path)
        return True

    def verify(self, key_or_path: str, *, expected_size: int = 0) -> dict[str, Any]:
        """Перевірити цілісність файлу моделі."""
        entry = self.get(key_or_path)
        if entry is None:
            raise ModelManagerError(f"Модель не знайдено: {key_or_path}")
        return inspect_mod.verify_integrity(entry.path, expected_size=expected_size)

    def rename(self, key_or_path: str, new_name: str) -> ModelEntry:
        """Перейменувати файл моделі (розширення .gguf додається саме)."""
        entry = self.get(key_or_path)
        if entry is None:
            raise ModelManagerError(f"Модель не знайдено: {key_or_path}")
        clean = _model_filename(new_name)
        source = self.mutable_path(entry.path)
        destination = self.folder / clean
        _regular_unlinked(destination)
        if destination.exists():
            raise ModelManagerError(f"Файл {clean} уже існує.")
        try:
            # os.rename replaces existing files on POSIX. Publish a new
            # hardlink exclusively, then remove the old name.
            os.link(source, destination)
            source.unlink()
        except OSError as exc:
            raise ModelManagerError(f"Не вдалось перейменувати без перезапису: {exc}") from exc
        with self._lock:
            self._cache.clear()
        return self._describe(destination, None)

    # ── завантаження ──────────────────────────────────────────────────────
    def download(self, url: str, *, filename: str = "", on_progress=None,
                 on_status: Callable[[str], None] | None = None,
                 cancel: Callable[[], bool] | None = None) -> dict[str, Any]:
        if not self._download_lock.acquire(blocking=False):
            raise ModelManagerError("A model download is already active")
        try:
            return self._download_locked(url, filename=filename, on_progress=on_progress,
                                         on_status=on_status, cancel=cancel)
        finally:
            self._download_lock.release()

    def _download_locked(self, url: str, *, filename: str, on_progress,
                         on_status, cancel) -> dict[str, Any]:
        """Завантажити модель із докачкою, перевіркою місця й цілісності.

        Файл пишеться в ``<name>.part`` і перейменовується лише після
        успішної перевірки — обірване завантаження ніколи не виглядає як
        готова модель.
        """
        name = _model_filename(filename or Path(urllib.request.urlparse(url).path).name or "model.gguf")
        self.folder.mkdir(parents=True, exist_ok=True)
        destination = self.folder / name
        part = destination.with_suffix(destination.suffix + ".part")
        sidecar = part.with_suffix(part.suffix + ".meta")
        identity = _url_identity(url)
        _regular_unlinked(destination)
        _regular_unlinked(part)
        _regular_unlinked(sidecar)
        if destination.exists():
            raise ModelManagerError("Model already exists; choose a new filename")

        already = part.stat().st_size if part.exists() else 0
        previous = _resume_record(sidecar) if already else {}
        if already and (previous.get("source") != identity
                        or not _strong_etag(previous.get("etag", ""))
                        or type(previous.get("total")) is not int
                        or not 0 < already <= previous["total"]):
            raise ModelManagerError("Partial download has no matching strong validator; file retained")
        if already and already == previous["total"]:
            # Recovery after a verified transfer could not be published.
            # This does not assert cryptographic artifact authenticity.
            return self._publish_download(part, destination, sidecar, already, on_status)
        total = 0
        try:
            request = urllib.request.Request(url, method="HEAD")
            request.add_header("User-Agent", "BlackChpokIDE/2.0")
            with urllib.request.urlopen(request, timeout=30) as response:
                total = int(response.headers.get("Content-Length") or 0)
        except (urllib.error.URLError, OSError, ValueError):
            total = 0
        if already:
            if total and total != previous["total"]:
                raise ModelManagerError("Remote model size changed; partial retained")
            total = previous["total"]

        # 1. Місце на диску: рахуємо те, чого ще немає в .part.
        needed_gb = max(0, total - already) / GB
        if needed_gb and _free_gb(self.folder) < needed_gb + DISK_MARGIN_GB:
            raise ModelManagerError(
                f"Недостатньо місця: потрібно {needed_gb + DISK_MARGIN_GB:.1f} ГБ, "
                f"вільно {_free_gb(self.folder):.1f} ГБ.")

        if on_status:
            on_status(f"Завантажую {name}"
                      f"{f' ({total / GB:.1f} ГБ)' if total else ''}…")
        request = urllib.request.Request(url, method="GET")
        request.add_header("User-Agent", "BlackChpokIDE/2.0")
        request.add_header("Accept-Encoding", "identity")
        if already:
            request.add_header("Range", f"bytes={already}-")
            request.add_header("If-Range", previous["etag"])
        mode = "ab" if already else "wb"
        written = already
        condition = {"reason": ""}      # чому саме прибираємо .part

        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                etag = _strong_etag(response.headers.get("ETag", ""))
                final_identity = _url_identity(response.geturl(), redirected=True)
                if urllib.request.urlparse(url).scheme == "https" and urllib.request.urlparse(response.geturl()).scheme != "https":
                    raise OSError("HTTPS model download redirected to an insecure transport")
                if response.headers.get("Content-Encoding", "identity").lower() != "identity":
                    raise OSError("Encoded model response cannot be resumed safely")
                if already:
                    if etag != previous["etag"] or final_identity != previous.get("final"):
                        raise OSError("Remote model revision changed; partial retained")
                    match = re.fullmatch(r"bytes (\d+)-(\d+)/(\d+)",
                                         response.headers.get("Content-Range", ""))
                    if (response.getcode() != 206 or match is None
                            or int(match[1]) != already
                            or int(match[2]) != int(match[3]) - 1
                            or (total and int(match[3]) != total)):
                        raise OSError("Server did not honor the exact resume range")
                    total = int(match[3])
                elif response.getcode() != 200:
                    raise OSError("Unexpected model download response")
                else:
                    try:
                        total = int(response.headers.get("Content-Length", ""))
                    except (TypeError, ValueError):
                        raise OSError("Model response has no declared size")
                    if total <= 0:
                        raise OSError("Invalid model response size")
                    if _free_gb(self.folder) < total / GB + DISK_MARGIN_GB:
                        raise OSError("Insufficient disk space for model response")
                    _write_resume_record(sidecar, {"source": identity, "final": final_identity,
                                                   "etag": etag, "total": total})
                _regular_unlinked(part)
                if (part.stat().st_size if part.exists() else 0) != already:
                    raise OSError("Partial download changed before writing")
                with open(part, mode) as handle:
                    while True:
                        if cancel is not None and cancel():
                            condition["reason"] = "скасовано"
                            raise ModelManagerError("Завантаження скасовано.")
                        block = response.read(CHUNK)
                        if not block:
                            break
                        if total and written + len(block) > total:
                            raise OSError("Model response exceeds declared size")
                        handle.write(block)
                        written += len(block)
                        if on_progress is not None:
                            on_progress(written, total or written)
                    handle.flush()
                    os.fsync(handle.fileno())
        except (urllib.error.URLError, OSError) as exc:
            # Мережа впала — .part ЛИШАЄМО: його можна докачати (Range).
            raise ModelManagerError(f"Завантаження перервано: {exc}") from exc
        except ModelManagerError:
            # Скасування користувачем — недокачаний шматок йому не потрібен.
            if condition["reason"]:
                _drop_part(part, reason=condition["reason"])
                sidecar.unlink(missing_ok=True)
            raise

        if total and written < total:
            # Обірвано, але .part придатний для докачки — лишаємо.
            raise ModelManagerError(
                f"Файл обірвано: {written} з {total} байт. "
                "Завантаження можна продовжити — .part збережено.")

        return self._publish_download(part, destination, sidecar, written, on_status)

    def _publish_download(self, part: Path, destination: Path, sidecar: Path,
                          written: int, on_status=None) -> dict[str, Any]:
        _regular_unlinked(part)
        _regular_unlinked(destination)
        revision = model_revision(part)
        check = inspect_mod.verify_integrity(part, expected_size=written)
        if not check["ok"]:
            # A conservative parser may reject a new format. Preserve the
            # received artifact for explicit user review instead of deleting it.
            raise ModelManagerError("GGUF failed structural validation; partial retained: "
                                    + "; ".join(check["problems"]))
        if model_revision(part) != revision:
            raise ModelManagerError("Partial changed during validation; file retained")
        try:
            os.link(part, destination)
        except OSError as exc:
            raise ModelManagerError(f"Cannot publish model without replacing a file: {exc}") from exc
        part.unlink()
        sidecar.unlink(missing_ok=True)
        with self._lock:
            self._cache.clear()
        if on_status:
            on_status(f"Готово: {destination.name}")
        return {
            "path": str(destination),
            "size_bytes": written,
            "size_gb": round(written / GB, 2),
            "integrity": check,
        }

    # ── підсумки ──────────────────────────────────────────────────────────
    def summary(self, *, profile: HardwareProfile | None = None) -> dict[str, Any]:
        """Стислий стан менеджера моделей для інтерфейсу."""
        entries = self.refresh(profile=profile)
        total_gb = sum(entry.size_gb for entry in entries)
        return {
            "folder": str(self.folder),
            "count": len(entries),
            "total_gb": round(total_gb, 2),
            "free_gb": round(_free_gb(self.folder), 2),
            "models": [entry.to_dict() for entry in entries],
            "projectors": [{"path": str(item), "size_gb": round(item.stat().st_size / GB, 2)}
                           for item in _projectors_in(self.folder)],
        }

    def export_index(self, target: str | Path) -> Path:
        """Зберегти список моделей у JSON (для діагностики й бенчмарків)."""
        path = Path(target)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(self.summary(), ensure_ascii=False, indent=2),
                        encoding="utf-8")
        return path


__all__ = [
    "DISK_MARGIN_GB",
    "MODEL_SUFFIXES",
    "ModelEntry",
    "ModelManager",
    "ModelManagerError",
    "models_dir",
]
