# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-06 SEC-01 native prefix inspection on Windows and pre-read search exclusion.
"""Робота з файлами робочої теки: безпечні шляхи, читання, запис, пошук."""

from __future__ import annotations

import fnmatch
from hashlib import sha256
import logging
import os
import re
import stat
import tempfile
from dataclasses import dataclass
from pathlib import Path
from typing import Iterable, Callable

LOG = logging.getLogger("blackchpok.workspace")

MAX_READ_BYTES = 8 * 1024 * 1024
MAX_SEARCH_RESULTS = 400
SKIP_DIRS = {
    ".git", ".hg", ".svn", "node_modules", ".venv", "venv", "__pycache__",
    ".pytest_cache", ".mypy_cache", ".ruff_cache", "dist", "build", "target",
    ".idea", ".vscode", ".blackchpok_rag", ".buildtmp", ".next", ".cache",
}
TEXT_EXT = {
    ".py", ".pyi", ".pyw", ".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".json", ".jsonc",
    ".md", ".mdx", ".txt", ".rst", ".html", ".htm", ".css", ".scss", ".less", ".xml", ".svg",
    ".yml", ".yaml", ".toml", ".ini", ".cfg", ".conf", ".env", ".sql", ".sh", ".bash",
    ".ps1", ".bat", ".cmd", ".c", ".h", ".cc", ".cpp", ".hpp", ".cs", ".java", ".kt",
    ".go", ".rs", ".rb", ".php", ".lua", ".swift", ".dart", ".dockerfile", ".gitignore",
    ".editorconfig", ".vue", ".svelte", ".graphql", ".proto",
}

ENCODINGS = ("utf-8", "utf-8-sig", "cp1251", "latin-1")

# BOM → кодування. Перевіряємо ДО вгадування, бо cp1251 «успішно» декодує
# будь-які байти і без цього utf-16 читався б як сміття.
# ``utf-16`` / ``utf-32`` (без -le/-be) самі визначають порядок байтів за BOM
# і прибирають його з результату.
_BOMS: tuple[tuple[bytes, str], ...] = (
    (b"\xff\xfe\x00\x00", "utf-32"),
    (b"\x00\x00\xfe\xff", "utf-32"),
    (b"\xff\xfe", "utf-16"),
    (b"\xfe\xff", "utf-16"),
    (b"\xef\xbb\xbf", "utf-8-sig"),
)


class WorkspaceError(RuntimeError):
    """Помилка роботи з файлами, яку можна показати користувачу."""


@dataclass(frozen=True)
class FileHit:
    path: Path
    line: int
    text: str


def is_text_file(path: Path | str) -> bool:
    # ``Path | str`` приймаємо свідомо: ці функції кличуть і з рядком
    # (змінна оточення, дані з інструмента). Раніше рядок падав з
    # ``AttributeError: 'str' object has no attribute 'suffix'`` — і вся
    # перевірка «це текст?» ламалась замість того, щоб відповісти.
    path = Path(path)
    if path.suffix.lower() in TEXT_EXT:
        return True
    if not path.suffix:
        try:
            if os.name=="nt":
                from .skill_security import verified_windows_reader
                with verified_windows_reader(path,path.parent) as (stream,_size):
                    chunk=stream.read(2048)
                return b"\x00" not in chunk or any(chunk.startswith(bom) for bom,_ in _BOMS)
            info=path.lstat()
            if not _regular(info):
                return False
            flags=os.O_RDONLY|getattr(os,"O_BINARY",0)|getattr(os,"O_NONBLOCK",0)|getattr(os,"O_NOFOLLOW",0)
            with os.fdopen(os.open(path,flags),"rb") as stream:
                opened=os.fstat(stream.fileno())
                if not _regular(opened) or _revision(info)!=_revision(opened):
                    return False
                chunk=stream.read(2048)
        except OSError:
            return False
        return b"\x00" not in chunk
    return False


def decode_bytes(raw: bytes) -> tuple[str, str]:
    """Розпізнати кодування: спершу BOM, потім utf-8, потім cp1251."""
    for bom, encoding in _BOMS:
        if raw.startswith(bom):
            try:
                return raw.decode(encoding), encoding
            except UnicodeDecodeError:
                break
    for encoding in ENCODINGS:
        try:
            return raw.decode(encoding), encoding
        except UnicodeDecodeError:
            continue
    return raw.decode("utf-8", errors="replace"), "utf-8/replace"


def _regular(info):
    return (stat.S_ISREG(info.st_mode) and info.st_nlink==1
            and not getattr(info,"st_file_attributes",0)&0x400)


def _revision(info):
    return (info.st_dev,info.st_ino,info.st_size,info.st_mtime_ns,info.st_ctime_ns)


def _read_file(path):
    from .skill_security import read_bounded_bytes
    # Explicit editor paths may be outside a workspace; this helper does
    # not grant workspace access. It refuses linked or oversized files.
    path=Path(path).absolute()
    return read_bounded_bytes(path,path.parent,limit=MAX_READ_BYTES)


def _atomic_bytes(path,data,*,expected):
    """Stage on the same filesystem; check original revision before replace."""
    temporary=None
    try:
        with tempfile.NamedTemporaryFile(dir=path.parent,prefix=".chpok-edit-",delete=False) as stream:
            temporary=Path(stream.name)
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        try:
            current=path.lstat()
        except FileNotFoundError:
            current=None
        if current is None:
            if expected is not None:
                raise WorkspaceError("Файл зник під час запису.")
            os.link(temporary,path)
        else:
            if expected is None or not _regular(current) or _revision(current)!=_revision(expected):
                raise WorkspaceError("Файл змінився під час запису.")
            if os.name=="posix":
                os.chmod(temporary,stat.S_IMODE(expected.st_mode))
            os.replace(temporary,path)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def _existing(path):
    try:
        info=path.lstat()
    except FileNotFoundError:
        return None
    if not _regular(info):
        raise WorkspaceError("Неприпустимий тип файла або посилання.")
    return info


def read_text_revision(path: Path | str) -> tuple[str, str, str]:
    """Return display text and the digest of the exact same raw read."""
    path = Path(path)
    if not path.exists():
        raise WorkspaceError(f"Файл не знайдено: {path}")
    if not path.is_file():
        raise WorkspaceError(f"Це не файл: {path}")
    size = path.stat().st_size
    if size > MAX_READ_BYTES:
        raise WorkspaceError(f"Файл завеликий ({size / 1024 / 1024:.1f} МБ), редактор його не відкриє.")
    try:
        raw=_read_file(path)
    except (OSError,ValueError) as exc:
        raise WorkspaceError("Не вдалося прочитати стабільну ревізію файла.") from exc
    if b"\x00" in raw[:4096] and not any(raw.startswith(bom) for bom,_ in _BOMS):
        raise WorkspaceError("Це бінарний файл — редактор показує лише текст.")
    content, encoding = decode_bytes(raw)
    if "\x00" in content:
        raise WorkspaceError("Це бінарний файл.")
    return content.replace("\r\n", "\n").replace("\r", "\n"), encoding, sha256(raw).hexdigest()


def read_text_file(path: Path | str) -> tuple[str, str]:
    content, encoding, _ = read_text_revision(path)
    return content, encoding


def safe_join(root: Path | str, relative: str) -> Path:
    """Приєднати відносний шлях до кореня, не виходячи за його межі."""
    root = Path(root).resolve()
    candidate = Path(relative)
    resolved = (candidate if candidate.is_absolute() else root / candidate).resolve()
    if resolved != root:
        try:
            resolved.relative_to(root)
        except ValueError as exc:
            raise WorkspaceError(f"Шлях «{relative}» поза робочою текою.") from exc
    return resolved


def relative_to_root(root: Path | str, path: Path | str) -> str:
    """Показати шлях відносно кореня; якщо він зовні — абсолютний."""
    path = Path(path)
    try:
        return path.resolve().relative_to(Path(root).resolve()).as_posix()
    except (ValueError, OSError):
        return str(path)


def write_text_file(path: Path | str, content: str) -> None:
    path = Path(path)
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        raw=content.encode("utf-8")
        if len(raw)>MAX_READ_BYTES:
            raise WorkspaceError("Файл перевищує ліміт редактора.")
        original=_existing(path)
        if original is not None:
            old=_read_file(path)
            if _revision(path.lstat())!=_revision(original):
                raise WorkspaceError("Файл змінився перед резервуванням.")
            backup=backup_path(path)
            _atomic_bytes(backup,old,expected=_existing(backup))
        _atomic_bytes(path,raw,expected=original)
    except OSError as exc:
        raise WorkspaceError(f"Не вдалось записати {path.name}: {exc}") from exc


def write_new_bytes(path: Path | str, raw: bytes) -> None:
    """Create only: a concurrent creator must never be overwritten."""
    path = Path(path)
    if type(raw) is not bytes or len(raw) > MAX_READ_BYTES:
        raise WorkspaceError("Invalid bounded new file")
    path.parent.mkdir(parents=True, exist_ok=True)
    try:
        _atomic_bytes(path, raw, expected=None)
    except OSError as exc:
        raise WorkspaceError(f"New file creation failed: {path.name}") from exc


def write_bytes_revision(path: Path | str, raw: bytes, *, expected_sha256: str) -> str:
    """Preserve exact bytes and reject a stale preimage before the atomic write.

    This is a cooperative revision fence, not a filesystem sandbox or an
    atomic compare-and-swap against hostile external writers.
    """
    path = Path(path)
    if (type(raw) is not bytes or len(raw) > MAX_READ_BYTES
            or type(expected_sha256) is not str
            or not re.fullmatch(r"[0-9a-f]{64}", expected_sha256)):
        raise WorkspaceError("Invalid bounded revision write")
    try:
        original = _existing(path)
        if original is None:
            raise WorkspaceError("File no longer exists")
        old = _read_file(path)
        if (sha256(old).hexdigest() != expected_sha256
                or _revision(path.lstat()) != _revision(original)):
            raise WorkspaceError("File revision changed; read the fragment again")
        if raw == old:
            return expected_sha256
        backup = backup_path(path)
        _atomic_bytes(backup, old, expected=_existing(backup))
        _atomic_bytes(path, raw, expected=original)
        observed = _read_file(path)
        if observed != raw:
            raise WorkspaceError("Edited file changed during readback; inspect current revision")
        return sha256(observed).hexdigest()
    except OSError as exc:
        raise WorkspaceError(f"Revision write failed: {path.name}") from exc


# --------------------------------------------------------------------------- #
# Прийняття та відкат змін
# --------------------------------------------------------------------------- #
#
# ``write_text_file`` перед перезаписом кладе поруч ``<файл>.bak``. Саме ця
# копія й дає дві дії, яких бракувало панелі «Зміни»:
#
# * **відкат** — повернути файл до вмісту копії (скасувати зміну агента);
# * **прийняти** — прибрати копію, тобто лишити поточний вміст назавжди.
#
# Обидві працюють на реальних файлах, а не на «візуальних заглушках»: після
# відкату панель справді показує інший diff, бо вміст файла вже інший.


def backup_path(path: Path | str) -> Path:
    """Шлях резервної копії для файла (``main.py`` → ``main.py.bak``)."""
    path = Path(path)
    return path.with_suffix(path.suffix + ".bak")


def has_backup(path: Path | str) -> bool:
    """Чи є для файла резервна копія попереднього вмісту."""
    try:
        return _existing(backup_path(path)) is not None
    except (OSError,WorkspaceError):
        return False


def restore_from_backup(path: Path | str) -> bool:
    """Повернути файл до вмісту ``.bak``. ``True`` — відкат виконано.

    Копію НЕ видаляємо: користувач може відкотити ще раз або порівняти.
    Повертає ``False``, якщо копії немає (тоді відкочувати нічого) або
    запис не вдався — мовчазного «ніби відкотили» тут немає.
    """
    path = Path(path)
    backup = backup_path(path)
    try:
        if _existing(backup) is None:
            return False
        data=_read_file(backup)
        path.parent.mkdir(parents=True,exist_ok=True)
        _atomic_bytes(path,data,expected=_existing(path))
        return True
    except (OSError,ValueError,WorkspaceError) as exc:
        LOG.warning("Відкат %s не вдався: %s", path.name, exc)
        return False


def accept_backup(path: Path | str) -> bool:
    """Прийняти зміну: прибрати ``.bak``. ``True`` — копію видалено.

    Після цього файл виходить із переліку змін, бо порівнювати його вже
    немає з чим. Сам вміст не чіпаємо.
    """
    backup = backup_path(path)
    try:
        if _existing(backup) is None:
            return False
        backup.unlink()
        return True
    except (OSError,WorkspaceError) as exc:
        LOG.warning("Копію %s не прибрано: %s", backup.name, exc)
        return False


def walk_text_files(root: Path, *, limit: int = 20_000) -> Iterable[Path]:
    if type(limit) is not int or limit<=0:
        return
    count=0
    def directory_ok(path):
        try:
            info=path.lstat()
            return stat.S_ISDIR(info.st_mode) and not getattr(info,"st_file_attributes",0)&0x400
        except OSError:
            return False
    for current, dirs, files in os.walk(root,followlinks=False):
        base=Path(current)
        dirs[:]=[d for d in sorted(dirs) if d not in SKIP_DIRS and not d.startswith(".") and directory_ok(base/d)]
        for name in files:
            path = base / name
            if path.suffix.lower() in {".pyc", ".pyo"} or name.endswith(".bak"):
                continue
            try:
                if not _regular(path.lstat()):
                    continue
            except OSError:
                continue
            yield path
            count += 1
            if count >= limit:
                return


def search_text(
    root: Path,
    needle: str,
    *,
    glob: str = "",
    regex: bool = False,
    case: bool = False,
    limit: int = MAX_SEARCH_RESULTS,
    exclude: Callable[[Path],bool] | None = None,
) -> list[FileHit]:
    """Пошук рядків у текстових файлах робочої теки."""
    if not isinstance(needle,str) or not needle or type(limit) is not int or limit<=0:
        return []
    limit=min(limit,MAX_SEARCH_RESULTS)
    if len(needle)>4096:
        raise WorkspaceError("Пошуковий запит завеликий.")
    pattern: re.Pattern[str] | None = None
    if regex:
        try:
            pattern = re.compile(needle, 0 if case else re.IGNORECASE)
        except re.error as exc:
            raise WorkspaceError(f"Помилка в регулярному виразі: {exc}") from exc
    lowered = needle if case else needle.lower()
    hits: list[FileHit] = []
    for path in walk_text_files(root):
        if exclude is not None and exclude(path):
            continue
        if glob and not fnmatch.fnmatch(path.name, glob) and not fnmatch.fnmatch(str(path), glob):
            continue
        if not is_text_file(path):
            continue
        try:
            raw=_read_file(path)
        except (OSError,ValueError):
            continue
        if b"\x00" in raw[:2048] and not any(raw.startswith(bom) for bom,_ in _BOMS):
            continue
        content, _encoding = decode_bytes(raw)
        for number, line in enumerate(content.splitlines(), start=1):
            matched = bool(pattern.search(line)) if pattern else (lowered in (line if case else line.lower()))
            if matched:
                hits.append(FileHit(path=path, line=number, text=line.strip()[:400]))
                if len(hits) >= limit:
                    return hits
    return hits


def quick_open_index(root: Path) -> list[Path]:
    files = []
    for path in walk_text_files(root):
        files.append(path)
        if len(files) >= 5000:
            break
    return files


def language_label(path: Path | str) -> str:
    from .syntax import language_for

    lang = language_for(Path(path).name)
    return {
        "python": "Python", "javascript": "JavaScript", "typescript": "TypeScript",
        "clike": "C/C++/Java", "sql": "SQL", "shell": "Shell", "markdown": "Markdown",
        "json": "JSON", "html": "HTML", "css": "CSS", "yaml": "YAML", "plain": "Текст",
    }.get(lang.name, lang.name)
