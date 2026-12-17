"""Перевірка й доустановка середовища: пакети Python і зовнішні програми.

Ідея: перший запуск не має перетворюватись на «постав це сам». Модуль знає,
що саме потрібно IDE, перевіряє наявність і вміє поставити відсутнє:

* **пакети Python** — ставляться в поточне інтерпретаторське середовище через
  ``pip install`` (у .exe pip немає, тоді чесно кажемо «недоступно»);
* **зовнішні програми** (``git``, ``node``, ``npm``) — спершу ``winget``;
  якщо його немає або він відмовив, відкриваємо сторінку завантаження
  **у вбудованому браузері** (не в браузері користувача).

Модуль не тягне tkinter: він повертає стан і вміє кликати колбек прогресу.
Завдяки цьому логіку перевіряють тести без вікна.
"""

from __future__ import annotations

import logging
import os
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Iterable, Optional

LOG = logging.getLogger("blackchpok.env")

#: Стани елемента середовища.
STATE_OK = "є"
STATE_MISSING = "немає"
STATE_OPTIONAL = "необов'язково"
STATE_UNKNOWN = "невідомо"

#: Скільки чекати на ``pip install`` (перша установка колес буває довгою).
PIP_TIMEOUT = 900
#: Скільки чекати на ``winget install``.
WINGET_TIMEOUT = 900

#: Прапорці, з якими запускаємо підпроцеси без вікна консолі.
_NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)


@dataclass
class Requirement:
    """Один пакет Python, потрібний IDE."""

    #: Ім'я для pip (``python-docx``).
    package: str
    #: Модуль для імпорту (``docx``) — так перевіряємо реальну наявність.
    module: str
    #: Що втрачається без нього.
    purpose: str
    #: Без нього IDE не запуститься зовсім.
    required: bool = True
    #: Версія для показу (не для встановлення — ставимо останню сумісну).
    version: str = ""

    @property
    def label(self) -> str:
        return f"{self.package} {self.version}".strip()


@dataclass
class Tool:
    """Зовнішня програма (не пакет Python)."""

    exe: str
    label: str
    purpose: str
    winget_id: str = ""
    brew_pkg: str = ""
    brew_cask: bool = False
    linux_pkg: str = ""
    snap_pkg: str = ""
    posix_alt_exe: str = ""
    download_url: str = ""
    optional: bool = True


@dataclass
class ItemState:
    """Стан одного елемента середовища (пакета або програми)."""

    key: str
    label: str
    purpose: str
    state: str = STATE_UNKNOWN
    detail: str = ""
    required: bool = True
    #: Чим ставити: ``pip``, ``winget`` або ``url`` (лише сторінка).
    install_kind: str = ""
    #: Аргументи для встановлення (pip-специфікація або winget-id).
    install_target: str = ""
    #: Сторінка завантаження для запасного шляху.
    download_url: str = ""

    @property
    def ok(self) -> bool:
        return self.state == STATE_OK

    @property
    def actionable(self) -> bool:
        """Чи можна щось зробити (поставити або відкрити сторінку)."""
        if self.ok:
            return False
        return bool(self.install_kind or self.download_url)

    def describe(self) -> str:
        parts = [self.label]
        if self.detail:
            parts.append(self.detail)
        return " · ".join(parts)


# ── Що саме потрібно IDE ───────────────────────────────────────────────────

#: Бібліотеки Python. Порядок — від найважливіших.
REQUIREMENTS: tuple[Requirement, ...] = (
    Requirement("openai", "openai", "зв'язок із моделлю (OpenAI-сумісний API)",
                required=True),
    Requirement("cryptography", "cryptography", "шифрування ключів і гаманця",
                required=True),
    Requirement("mcp", "mcp", "MCP-сервери та їхні інструменти", required=True),
    Requirement("pypdf", "pypdf", "читання PDF у контексті", required=False),
    Requirement("python-docx", "docx", "читання .docx у контексті", required=False),
    Requirement("pymupdf", "fitz", "швидке читання PDF і рендер сторінок",
                required=False),
    Requirement("pikepdf", "pikepdf", "обробка та оптимізація PDF", required=False),
    Requirement("ollama", "ollama", "робота з локальним Ollama", required=False),
    Requirement("numpy", "numpy", "векторний пошук RAG", required=False),
    Requirement("pillow", "PIL", "скріншоти застосунку та зображення в чаті",
                required=False),
    Requirement("pygments", "pygments", "розширена підсвітка синтаксису",
                required=False),
)

#: Зовнішні програми.
TOOLS: tuple[Tool, ...] = (
    Tool("pwsh", "PowerShell 7.7.0", "сучасний термінал UTF-8 та запуск скриптів IDE",
         winget_id="Microsoft.PowerShell",
         brew_pkg="powershell", brew_cask=True,
         linux_pkg="powershell", snap_pkg="powershell",
         download_url="https://github.com"),
    Tool("GoogleDriveFS.exe",
         "Google Drive" if sys.platform != "linux" else "Google Drive (rclone)",
         "синхронізація проєктів і ключів між ПК",
         winget_id="Google.GoogleDrive",
         brew_pkg="google-drive", brew_cask=True,
         linux_pkg="rclone", posix_alt_exe="rclone",
         download_url="https://google.com"
         if sys.platform != "linux" else "https://rclone.org"),
    Tool("git", "Git", "історія комітів і точний diff",
         winget_id="Git.Git", brew_pkg="git", linux_pkg="git",
         download_url="https://git-scm.com"),
    Tool("node", "Node.js", "запуск Node.js-проєктів у живому прев'ю",
         winget_id="OpenJS.NodeJS.LTS", brew_pkg="node", linux_pkg="nodejs",
         download_url="https://nodejs.org"),
    Tool("npm", "npm", "менеджер пакетів для Node.js-проєктів",
         winget_id="", linux_pkg="npm",
         download_url="https://nodejs.org"),
)

#: Мінімальна версія Python, з якою працює проєкт.
MIN_PYTHON = (3, 11)


# ── Перевірка ──────────────────────────────────────────────────────────────

def python_version_text() -> str:
    return f"{sys.version_info.major}.{sys.version_info.minor}.{sys.version_info.micro}"


def python_ok() -> bool:
    return sys.version_info[:2] >= MIN_PYTHON


def module_available(module: str) -> bool:
    """Чи можна імпортувати модуль (без виконання важкого коду)."""
    name = (module or "").strip()
    if not name:
        return False
    import importlib.util

    try:
        return importlib.util.find_spec(name) is not None
    except (ImportError, ValueError, AttributeError):
        # ``find_spec`` може кинути на зламаному пакеті — тоді вважаємо,
        # що його немає, і пропонуємо переустановку.
        return False


def tool_available(exe: str, *, posix_alt: str = "") -> bool:
    if shutil.which(exe):
        return True
    if posix_alt and sys.platform != "win32" and shutil.which(posix_alt):
        return True
    low = (exe or "").lower()
    if sys.platform == "win32":
        if low in ("pwsh", "pwsh.exe"):
            for base in (os.environ.get("ProgramFiles", r"C:\Program Files"),
                         os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")):
                if (Path(base) / "PowerShell" / "7" / "pwsh.exe").exists():
                    return True
        if low in ("googledrivefs.exe", "googledrive"):
            for base in (os.environ.get("ProgramFiles", r"C:\Program Files"),
                         os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"),
                         os.environ.get("LOCALAPPDATA", "")):
                if not base:
                    continue
                dfs = Path(base) / "Google" / "Drive File Stream"
                if dfs.exists() and any(dfs.rglob("GoogleDriveFS.exe")):
                    return True
    elif sys.platform == "darwin":
        if low in ("pwsh", "pwsh.exe") and any(Path(x).exists() for x in ("/opt/homebrew/bin/pwsh", "/usr/local/bin/pwsh")):
            return True
        if low in ("googledrivefs.exe", "googledrive") and (
            Path("/Applications/Google Drive.app").exists() or (Path.home() / "Applications" / "Google Drive.app").exists()
        ):
            return True
    else:
        if low in ("pwsh", "pwsh.exe") and any(Path(x).exists() for x in ("/usr/bin/pwsh", "/usr/local/bin/pwsh", "/snap/bin/pwsh")):
            return True
        if low in ("googledrivefs.exe", "googledrive") and shutil.which("rclone"):
            return True
    return False


def _posix_pkg_manager() -> str:
    if sys.platform == "darwin":
        return "brew" if shutil.which("brew") else ""
    if sys.platform.startswith("linux"):
        for mgr in ("apt-get", "dnf", "pacman", "zypper", "brew", "snap"):
            if shutil.which(mgr):
                return mgr
    return ""


def pip_available() -> bool:
    """Чи можна взагалі ставити пакети в цьому середовищі.

    У зібраному .exe pip немає — там пакети вже всередині архіву, і чесна
    відповідь «недоступно» краща за спробу запустити неіснуючий модуль.
    """
    if getattr(sys, "frozen", False):
        return False
    try:
        import importlib.util

        return importlib.util.find_spec("pip") is not None
    except (ImportError, ValueError):
        return False


def winget_available() -> bool:
    return bool(shutil.which("winget"))


def check_requirements(
    *,
    requirements: Iterable[Requirement] = REQUIREMENTS,
) -> list[ItemState]:
    """Перевірити всі пакети Python."""
    can_install = pip_available()
    rows: list[ItemState] = []
    for req in requirements:
        present = module_available(req.module)
        rows.append(ItemState(
            key=req.package,
            label=req.label,
            purpose=req.purpose,
            state=STATE_OK if present else (
                STATE_MISSING if req.required else STATE_OPTIONAL),
            detail="" if present else ("відсутній" if req.required else "не встановлено"),
            required=req.required,
            install_kind="pip" if (not present and can_install) else "",
            install_target=req.package,
        ))
    return rows


def check_tools(*, tools: Iterable[Tool] = TOOLS) -> list[ItemState]:
    """Перевірити зовнішні програми (Windows / macOS / Linux)."""
    can_winget = winget_available()
    posix_mgr = _posix_pkg_manager() if sys.platform != "win32" else ""
    rows: list[ItemState] = []
    for tool in tools:
        present = tool_available(tool.exe, posix_alt=tool.posix_alt_exe)
        kind, target = "", ""
        if not present:
            if sys.platform == "win32" and can_winget and tool.winget_id:
                kind, target = "winget", tool.winget_id
            elif sys.platform == "darwin" and posix_mgr == "brew" and tool.brew_pkg:
                kind, target = ("brew_cask" if tool.brew_cask else "brew"), tool.brew_pkg
            elif sys.platform.startswith("linux"):
                if tool.snap_pkg and shutil.which("snap"):
                    kind, target = "snap", tool.snap_pkg
                elif posix_mgr == "brew" and tool.brew_pkg:
                    kind, target = "brew", tool.brew_pkg
                elif posix_mgr in ("apt-get", "dnf", "pacman", "zypper") and tool.linux_pkg:
                    kind, target = f"linux:{posix_mgr}", tool.linux_pkg
        rows.append(ItemState(
            key=tool.exe,
            label=tool.label,
            purpose=tool.purpose,
            state=STATE_OK if present else (STATE_OPTIONAL if tool.optional else STATE_MISSING),
            detail="" if present else "не встановлено",
            required=not tool.optional,
            install_kind=kind,
            install_target=target,
            download_url=tool.download_url,
        ))
    return rows


def check_all() -> list[ItemState]:
    """Повний зріз: пакети й програми."""
    return check_requirements() + check_tools()


def summary(rows: Iterable[ItemState]) -> dict[str, int]:
    """Скільки чого (для заголовка майстра)."""
    result = {"ok": 0, "missing": 0, "optional": 0, "total": 0}
    for row in rows:
        result["total"] += 1
        if row.state == STATE_OK:
            result["ok"] += 1
        elif row.required:
            result["missing"] += 1
        else:
            result["optional"] += 1
    return result


def describe_problems(rows: Iterable[ItemState]) -> str:
    """Один рядок про те, чого бракує (або «усе на місці»)."""
    missing = [row.label for row in rows if row.state == STATE_MISSING]
    optional = [row.label for row in rows if row.state == STATE_OPTIONAL]
    if missing:
        return "Бракує: " + ", ".join(missing[:5])
    if optional:
        return ("Усе потрібне є. Необов'язкові, без них частина можливостей "
                "вимкнена: " + ", ".join(optional[:4]))
    return "Усі бібліотеки й програми на місці."


# ── Встановлення ───────────────────────────────────────────────────────────

@dataclass
class StepResult:
    """Результат однієї установки."""

    key: str
    ok: bool = False
    message: str = ""
    output: str = ""
    #: True, якщо замість тихої установки відкрили сторінку завантаження.
    opened_page: bool = False
    # Machine-readable state for managed components; ordinary setup steps
    # leave this empty. Never infer execution permission from installation.
    details: dict = field(default_factory=dict)


def _run(command: list[str], *, timeout: int, cwd=None, env=None) -> tuple[int, str]:
    """Виконати команду й повернути (код, вивід). Помилки — у вивід."""
    try:
        proc = subprocess.run(
            command,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=timeout,
            creationflags=_NO_WINDOW,
            cwd=cwd, env=env,
        )
    except subprocess.TimeoutExpired:
        return -1, f"Перевищено час очікування ({timeout} с)."
    except FileNotFoundError:
        return -1, f"Команду не знайдено: {command[0]}"
    except OSError as exc:
        return -1, str(exc)
    output = ((proc.stdout or "") + (proc.stderr or "")).strip()
    return int(proc.returncode), output


def install_package(
    package: str,
    *,
    on_status: Optional[Callable[[str], None]] = None,
) -> StepResult:
    """Download wheels, inspect them, then install exact hash-pinned local files."""
    clean = (package or "").strip()
    if not clean:
        return StepResult(clean, False, "Порожнє ім'я пакета.")
    if not pip_available():
        return StepResult(
            clean, False,
            "pip недоступний у цьому середовищі  встанови пакет вручну "
            "або запусти IDE з коду з .venv.")
    from . import guardian_dependencies
    import zipfile
    # This setup surface is for the IDE's declared packages, not arbitrary
    # workspace requirements, URLs, indexes or pip options.
    if clean not in {req.package for req in REQUIREMENTS}:
        return StepResult(clean, False, "Guardian: package not in IDE setup catalog.")
    child_env = {key: value for key, value in os.environ.items()
                 if not key.upper().startswith(("PIP_", "PYTHON"))}
    child_env["PIP_CONFIG_FILE"] = os.devnull
    prefix = [sys.executable, "-I", "-m", "pip", "--disable-pip-version-check", "--no-input"]
    try:
        with tempfile.TemporaryDirectory(prefix="blackchpok-wheels-") as stage:
            folder = Path(stage) / "wheels"
            folder.mkdir()
            _status(on_status, f"Guardian: download and inspect {clean}")
            code, output = _run(prefix + ["download", "--only-binary=:all:",
                                          "--index-url", "https://pypi.org/simple",
                                          "--dest", str(folder), clean],
                                timeout=PIP_TIMEOUT, cwd=stage, env=child_env)
            if code != 0:
                return StepResult(clean, False, "Guardian: wheel download failed.", output)
            reviewed = guardian_dependencies.review_directory(folder)
            lock = Path(stage) / "reviewed.txt"
            lock.write_text("".join(path.as_uri() + " --hash=sha256:" + digest + "\n"
                                    for path, digest in reviewed), encoding="utf-8")
            _status(on_status, f"Guardian: install reviewed wheels for {clean}")
            code, output = _run(prefix + ["install", "--no-index", "--no-deps",
                                          "--only-binary=:all:", "--require-hashes",
                                          "-r", str(lock)],
                                timeout=PIP_TIMEOUT, cwd=stage, env=child_env)
    except (OSError, ValueError, RuntimeError, zipfile.BadZipFile, NotImplementedError):
        LOG.warning("Guardian blocked staged Python dependency installation")
        return StepResult(clean, False, "Guardian: wheel inspection failed or blocked.")
    if code == 0:
        return StepResult(clean, True, f"{clean}: встановлено.", output)
    tail = output[-400:] if output else "без виводу"
    return StepResult(clean, False, f"{clean}: не вдалось поставити. {tail}", output)


def install_tool_with_winget(
    winget_id: str,
    *,
    label: str = "",
    on_status: Optional[Callable[[str], None]] = None,
) -> StepResult:
    """Поставити програму через ``winget install``."""
    clean = (winget_id or "").strip()
    name = label or clean
    if not clean:
        return StepResult(clean, False, "Немає ідентифікатора winget.")
    if not winget_available():
        return StepResult(clean, False, "winget недоступний у цій системі.")
    _status(on_status, f"Встановлюю {name} через winget…")
    code, output = _run(
        ["winget", "install", "--id", clean, "--exact", "--silent",
         "--accept-package-agreements", "--accept-source-agreements"],
        timeout=WINGET_TIMEOUT)
    if code == 0:
        return StepResult(clean, True, f"{name}: встановлено через winget.", output)
    # 0x8A150061 = «вже встановлено»: це не помилка для користувача.
    low = (output or "").lower()
    if "уже установлен" in low or "already installed" in low:
        return StepResult(clean, True, f"{name}: уже встановлено.", output)
    tail = output[-400:] if output else "без виводу"
    return StepResult(clean, False, f"{name}: winget не впорався. {tail}", output)


def install_tool_posix(
    kind: str,
    target: str,
    *,
    label: str = "",
    on_status: Optional[Callable[[str], None]] = None,
) -> StepResult:
    """Поставити програму на macOS або Linux через brew / snap / системний менеджер."""
    name = label or target
    if not target:
        return StepResult(target, False, "Не вказано пакет для встановлення.")
    if kind == "brew":
        cmd = ["brew", "install", target]
    elif kind == "brew_cask":
        cmd = ["brew", "install", "--cask", target]
    elif kind == "snap":
        prefix = ["pkexec"] if shutil.which("pkexec") else ["sudo", "-n"]
        cmd = prefix + ["snap", "install", target, "--classic"]
    elif kind.startswith("linux:"):
        mgr = kind.split(":", 1)[1]
        prefix = ["pkexec"] if shutil.which("pkexec") else ["sudo", "-n"]
        if mgr == "apt-get":
            cmd = prefix + ["apt-get", "install", "-y", target]
        elif mgr == "dnf":
            cmd = prefix + ["dnf", "install", "-y", target]
        elif mgr == "pacman":
            cmd = prefix + ["pacman", "-S", "--noconfirm", target]
        elif mgr == "zypper":
            cmd = prefix + ["zypper", "--non-interactive", "install", target]
        else:
            return StepResult(target, False, f"Невідомий менеджер пакетів: {mgr}")
    else:
        return StepResult(target, False, f"Непідтримуваний спосіб: {kind}")

    _status(on_status, f"Встановлюю {name} ({cmd[0]})")
    code, output = _run(cmd, timeout=WINGET_TIMEOUT)
    if code == 0:
        return StepResult(target, True, f"{name}: встановлено.", output)
    tail = output[-400:] if output else "потрібні права адміністратора або ручна установка"
    return StepResult(target, False, f"{name}: не вдалось поставити автоматично. {tail}", output)


def _status(callback: Optional[Callable[[str], None]], text: str) -> None:
    if callback is None:
        return
    try:
        callback(text)
    except Exception:  # noqa: BLE001 - прогрес не має ламати установку
        LOG.debug("Колбек прогресу впав", exc_info=True)


def install_item(
    item: ItemState,
    *,
    on_status: Optional[Callable[[str], None]] = None,
) -> StepResult:
    """Поставити один елемент найкращим доступним способом (Windows / macOS / Linux)."""
    if item.ok:
        return StepResult(item.key, True, f"{item.label}: уже є.")
    if item.install_kind == "pip":
        result = install_package(item.install_target or item.key, on_status=on_status)
        if result.ok:
            return result
        if item.download_url and _open_page(item.download_url, on_status):
            result.opened_page = True
            result.message += " Відкрив сторінку завантаження."
        return result
    if item.install_kind == "winget":
        result = install_tool_with_winget(item.install_target, label=item.label,
                                          on_status=on_status)
        if result.ok:
            return result
        if item.download_url and _open_page(item.download_url, on_status):
            result.opened_page = True
            result.message += " Відкрив сторінку завантаження у вбудованому браузері."
        return result
    if item.install_kind in ("brew", "brew_cask", "snap") or item.install_kind.startswith("linux:"):
        result = install_tool_posix(item.install_kind, item.install_target,
                                    label=item.label, on_status=on_status)
        if result.ok:
            return result
        if item.download_url and _open_page(item.download_url, on_status):
            result.opened_page = True
            result.message += " Відкрив сторінку завантаження у вбудованому браузері."
        return result
    if item.download_url and _open_page(item.download_url, on_status):
        return StepResult(item.key, False,
                          f"{item.label}: відкрито сторінку завантаження. "
                          f"Встанови програму й натисни Перевірити.",
                          opened_page=True)
    return StepResult(item.key, False, f"{item.label}: немає способу встановити автоматично.")


def _open_page(url: str, on_status: Optional[Callable[[str], None]]) -> bool:
    """Показати сторінку у ВБУДОВАНОМУ браузері IDE.

    Використовуємо спільний відкривач із :mod:`browser_panel` — саме він
    гарантує, що системний браузер не відкриється.
    """
    from . import browser_panel

    _status(on_status, f"Відкриваю у вбудованому браузері: {url}")
    return browser_panel.open_url(url)


def install_missing(
    rows: Iterable[ItemState],
    *,
    on_status: Optional[Callable[[str], None]] = None,
    on_step: Optional[Callable[[ItemState, StepResult], None]] = None,
    only_required: bool = False,
) -> list[StepResult]:
    """Поставити все, чого бракує (послідовно).

    ``only_required=True`` ставить лише те, без чого IDE не працює —
    користувач може не хотіти тягнути опційні бібліотеки.
    """
    results: list[StepResult] = []
    for item in rows:
        if item.ok:
            continue
        if only_required and not item.required:
            continue
        result = install_item(item, on_status=on_status)
        results.append(result)
        if on_step is not None:
            try:
                on_step(item, result)
            except Exception:  # noqa: BLE001 - показ результату не має ламати цикл
                LOG.debug("on_step упав", exc_info=True)
    return results


def reload_path() -> None:
    """Оновити ``PATH`` після встановлення програм (Windows / macOS / Linux)."""
    if os.name != "nt":
        extra = ["/opt/homebrew/bin", "/usr/local/bin", "/snap/bin",
                 str(Path.home() / ".local" / "bin")]
        cur = os.environ.get("PATH", "").split(os.pathsep)
        for d in extra:
            if d not in cur and Path(d).exists():
                cur.append(d)
        os.environ["PATH"] = os.pathsep.join(p for p in cur if p)
        return
    try:
        import winreg
    except ImportError:
        return
    parts: list[str] = [os.environ.get("PATH", "")]
    for root, subkey in (
        (winreg.HKEY_LOCAL_MACHINE,
         r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"),
        (winreg.HKEY_CURRENT_USER, r"Environment"),
    ):
        try:
            with winreg.OpenKey(root, subkey) as key:
                value, _kind = winreg.QueryValueEx(key, "Path")
                if value:
                    parts.append(str(value))
        except OSError:
            continue
    merged: list[str] = []
    seen: set[str] = set()
    for chunk in parts:
        for piece in str(chunk or "").split(os.pathsep):
            item = piece.strip()
            if not item or item.lower() in seen:
                continue
            seen.add(item.lower())
            merged.append(item)
    if merged:
        os.environ["PATH"] = os.pathsep.join(merged)


def refresh_states() -> list[ItemState]:
    """Перевірити все заново (після установки)."""
    reload_path()
    return check_all()


__all__ = [
    "ItemState",
    "MIN_PYTHON",
    "PIP_TIMEOUT",
    "REQUIREMENTS",
    "Requirement",
    "STATE_MISSING",
    "STATE_OK",
    "STATE_OPTIONAL",
    "STATE_UNKNOWN",
    "StepResult",
    "TOOLS",
    "Tool",
    "WINGET_TIMEOUT",
    "check_all",
    "check_requirements",
    "check_tools",
    "describe_problems",
    "install_item",
    "install_missing",
    "install_package",
    "install_tool_with_winget",
    "module_available",
    "pip_available",
    "python_ok",
    "python_version_text",
    "refresh_states",
    "reload_path",
    "summary",
    "tool_available",
    "winget_available",
]


# Managed analyzer candidates. Exact release assets and licenses reviewed in
# docs/THIRD_PARTY_NOTICES.md. No floating versions, pip/npm scripts or PATH edits.
_ANALYZER_RELEASES = (
    ("ruff", "0.15.21", "win32", "x64", "ruff-x86_64-pc-windows-msvc.zip", "035c59abfd7bd1102e0b656f5771e6ae7a712a45ef54b5ab575541c7ff7d1eb0", 11124914, "https://github.com/astral-sh/ruff/releases/download/0.15.21/ruff-x86_64-pc-windows-msvc.zip"),
    ("ruff", "0.15.21", "win32", "arm64", "ruff-aarch64-pc-windows-msvc.zip", "52f05487f1e9e5c4d20b06e3659104507f23ef184e5b194c600fba945226e196", 10435890, "https://github.com/astral-sh/ruff/releases/download/0.15.21/ruff-aarch64-pc-windows-msvc.zip"),
    ("ruff", "0.15.21", "linux", "x64", "ruff-x86_64-unknown-linux-gnu.tar.gz", "7ddba1886f39ba918587f9ca37de9651008726834811c19ee83991705bd3e56b", 11156445, "https://github.com/astral-sh/ruff/releases/download/0.15.21/ruff-x86_64-unknown-linux-gnu.tar.gz"),
    ("ruff", "0.15.21", "linux", "arm64", "ruff-aarch64-unknown-linux-gnu.tar.gz", "9846136be7fe5b70351d5bde22fd21d4b3ab55b07c9793fdf190040b296ee9a3", 10461612, "https://github.com/astral-sh/ruff/releases/download/0.15.21/ruff-aarch64-unknown-linux-gnu.tar.gz"),
    ("ruff", "0.15.21", "darwin", "x64", "ruff-x86_64-apple-darwin.tar.gz", "7e6ff3bd585b5b7c47634c957ac84fb5806d3c7ab4ef0e5ec1c53ce272f489da", 10740033, "https://github.com/astral-sh/ruff/releases/download/0.15.21/ruff-x86_64-apple-darwin.tar.gz"),
    ("ruff", "0.15.21", "darwin", "arm64", "ruff-aarch64-apple-darwin.tar.gz", "0452f9d5da6e8051d332cf21ae82a608d8e2cfeec5a71a46ffa9e50adbb2381d", 10075239, "https://github.com/astral-sh/ruff/releases/download/0.15.21/ruff-aarch64-apple-darwin.tar.gz"),
    ("biome", "2.6.11", "win32", "x64", "biome-win32-x64.exe", "e9d5bfdb7fbcad553b1b3633b2001c6bba7d0c231c59618aaca8e749d3b7eb07", 107469824, "https://github.com/biomejs/biome/releases/download/%40biomejs/biome%402.6.11/biome-win32-x64.exe"),
    ("biome", "2.6.11", "win32", "arm64", "biome-win32-arm64.exe", "ff540c335813319ad8e1b6f060b29aada0868199ba3f2d4ccc8a0f348289a186", 91935744, "https://github.com/biomejs/biome/releases/download/%40biomejs/biome%402.6.11/biome-win32-arm64.exe"),
    ("biome", "2.6.11", "linux", "x64", "biome-linux-x64", "c94c3ec02725db5bbeef2904990238f0321e8ba7c6a9f98b94f294719b0d3173", 88052216, "https://github.com/biomejs/biome/releases/download/%40biomejs/biome%402.6.11/biome-linux-x64"),
    ("biome", "2.6.11", "linux", "arm64", "biome-linux-arm64", "d79702c12ec362865d8865a0ab4932797bb337bf3ab71377180bd7a174a0057e", 80231664, "https://github.com/biomejs/biome/releases/download/%40biomejs/biome%402.6.11/biome-linux-arm64"),
    ("biome", "2.6.11", "darwin", "x64", "biome-darwin-x64", "5f0719892639cbc60736db80f904a17dfbe678ac8828400c2aa6f568cae2f8ed", 80420912, "https://github.com/biomejs/biome/releases/download/%40biomejs/biome%402.6.11/biome-darwin-x64"),
    ("biome", "2.6.11", "darwin", "arm64", "biome-darwin-arm64", "d8242c51befc5685867cf6d103455e67a54a3de203f2287887806a95352f3f2b", 76725696, "https://github.com/biomejs/biome/releases/download/%40biomejs/biome%402.6.11/biome-darwin-arm64"),
)

_ANALYZER_SUFFIXES = {
    "ruff": frozenset({".py", ".pyw", ".pyi"}),
    "biome": frozenset({".js", ".mjs", ".cjs", ".jsx", ".ts", ".tsx", ".mts", ".cts",
                       ".json", ".jsonc", ".css", ".graphql", ".gql"}),
}
ANALYZER_CATALOG = {
    "python": ("ruff", "mypy", "bandit"),
    "web": ("biome", "typescript", "semgrep"),
    "rust": ("rust-analyzer", "clippy"),
    "c_cpp": ("clang-tidy", "cppcheck"),
    "csharp": ("roslyn",),
    "java_kotlin": ("checkstyle", "detekt"),
    "go": ("staticcheck",),
    "php": ("phpstan",),
    "ruby": ("rubocop",),
    "shell": ("shellcheck",),
    "lua": ("luacheck",),
    "other": ("tree-sitter", "semgrep"),
}
# Catalog entries beyond Ruff/Biome are plans, not download authority.
from threading import Lock as _AnalyzerLock
_ANALYZER_LOCK = _AnalyzerLock()
_ANALYZER_MAX_BYTES = 128 * 1024 * 1024


def analyzer_candidates(root: Path) -> tuple[str, ...]:
    """Bounded extension-only discovery, no source contents or project execution."""
    import stat
    found = set()
    pending = [(Path(root).resolve(strict=True), 0)]
    visited = 0
    while pending and visited < 2048:
        folder, depth = pending.pop()
        with os.scandir(folder) as entries:
            for entry in entries:
                visited += 1
                if visited > 2048:
                    break
                if entry.name.startswith(".") or entry.name in (
                        "node_modules", "venv", "__pycache__", "target", "dist", "build"):
                    continue
                info = entry.stat(follow_symlinks=False)
                if entry.is_symlink() or getattr(info, "st_file_attributes", 0) & 0x400:
                    continue
                if stat.S_ISDIR(info.st_mode) and depth < 3:
                    pending.append((Path(entry.path), depth + 1))
                elif stat.S_ISREG(info.st_mode):
                    suffix = Path(entry.name).suffix.lower()
                    found.update(k for k, extensions in _ANALYZER_SUFFIXES.items() if suffix in extensions)
                if len(found) == len(_ANALYZER_SUFFIXES):
                    return tuple(sorted(found))
    return tuple(sorted(found))


def _analyzer_rows(tool):
    import platform
    cpu = platform.machine().lower()
    arch = "x64" if cpu in ("amd64", "x86_64") else "arm64" if cpu in ("arm64", "aarch64") else ""
    return tuple(row for row in _ANALYZER_RELEASES
                 if row[0] == tool and row[2:4] == (sys.platform, arch))


def _analyzer_store():
    from .config import app_data_dir
    from .guardian_integrity import protect_runtime_directory
    base = app_data_dir().resolve()
    folder = base / "managed-analyzer-candidates"
    folder.mkdir(mode=0o700, exist_ok=True)
    info = folder.lstat()
    if folder.is_symlink() or getattr(info, "st_file_attributes", 0) & 0x400 or not folder.is_dir():
        raise PermissionError("linked analyzer store")
    if folder.resolve().parent != base:
        raise PermissionError("invalid analyzer store")
    protect_runtime_directory(folder)
    return folder


def _analyzer_download(row, stop):
    import hashlib
    import ssl
    import urllib.request
    from urllib.parse import urlsplit
    from time import monotonic
    hosts = {"github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com"}
    def allowed(url):
        u = urlsplit(url)
        return (u.scheme == "https" and u.hostname in hosts and u.port in (None, 443)
                and u.username is None and u.password is None)
    class Redirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, req, fp, code, msg, headers, newurl):
            if stop() or not allowed(newurl):
                raise PermissionError("analyzer redirect")
            return super().redirect_request(req, fp, code, msg, headers, newurl)
    if row not in _ANALYZER_RELEASES or not allowed(row[7]) or not 0 < row[6] <= _ANALYZER_MAX_BYTES:
        raise PermissionError("analyzer catalog")
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), Redirect(),
                                        urllib.request.HTTPSHandler(context=ssl.create_default_context()))
    deadline = monotonic() + 180
    data = bytearray()
    with opener.open(urllib.request.Request(row[7], headers={"User-Agent": "BlackChpokIDE-Analyzer",
                         "Accept-Encoding": "identity"}), timeout=10) as response:
        if not allowed(response.geturl()) or response.status != 200:
            raise PermissionError("analyzer response")
        while True:
            if stop() or monotonic() >= deadline:
                raise RuntimeError("analyzer download canceled")
            block = response.read(min(65536, row[6] + 1 - len(data)))
            if not block:
                break
            data.extend(block)
            if len(data) > row[6]:
                raise PermissionError("analyzer size")
    raw = bytes(data)
    if len(raw) != row[6] or hashlib.sha256(raw).hexdigest() != row[5]:
        raise PermissionError("analyzer hash")
    return raw


def _analyzer_stage_verified(root, row, raw, stop):
    """Stage inert bytes only; do not relax the Guardian executable deny policy."""
    import hashlib
    from . import endpoint_security, skill_security
    if (row not in _ANALYZER_RELEASES or type(raw) is not bytes
            or len(raw) != row[6] or hashlib.sha256(raw).hexdigest() != row[5]
            or endpoint_security._signature_findings(raw) or stop()):
        raise PermissionError("analyzer candidate rejected")
    # Exact version/digest name, no .exe or archive suffix, no activation or
    # replacement of a previously staged release. A failed write leaves no slot.
    target = root / (row[0] + "-" + row[1] + "-" + row[5] + ".candidate")
    if target.exists() or target.is_symlink():
        current = skill_security.read_bounded_bytes(target, root, limit=_ANALYZER_MAX_BYTES)
        if hashlib.sha256(current).hexdigest() != row[5]:
            raise PermissionError("analyzer candidate changed")
        return "staged"
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(dir=root, prefix=".pending-", delete=False) as stream:
            temporary = Path(stream.name)
            stream.write(raw)
            stream.flush()
            os.fsync(stream.fileno())
        if stop() or target.exists() or target.is_symlink():
            raise PermissionError("analyzer stage changed")
        # Hard link publishes atomically without overwriting a concurrent slot.
        os.link(temporary, target)
        return "staged"
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def stage_project_analyzers(root: Path, *, stop=lambda: False, download=None,
                            allowed=None) -> dict[str, str]:
    """One new candidate per idle pass; never execute downloaded native code.

    Existing versions stay intact. Corruption/failure never changes an active
    installation. Native executable admission and smoke tests are separate gates.
    """
    from . import skill_security
    import hashlib
    if stop() or not _ANALYZER_LOCK.acquire(blocking=False):
        return {}
    results = {}
    try:
        store = _analyzer_store()
        if store.is_relative_to(Path(root).resolve()) or Path(root).resolve().is_relative_to(store):
            return {"status": "workspace-overlap"}
        for tool in analyzer_candidates(root):
            if allowed is not None and tool not in allowed:
                continue
            rows = _analyzer_rows(tool)
            if not rows or stop():
                continue
            row = rows[0]
            target = store / (row[0] + "-" + row[1] + "-" + row[5] + ".candidate")
            if target.exists() or target.is_symlink():
                try:
                    data = skill_security.read_bounded_bytes(target, store, limit=_ANALYZER_MAX_BYTES)
                    if len(data) != row[6] or hashlib.sha256(data).hexdigest() != row[5]:
                        raise PermissionError("candidate hash")
                    results[tool] = "staged"
                except (OSError, ValueError, RuntimeError):
                    results[tool] = "blocked"
                continue
            try:
                raw = (download or _analyzer_download)(row, stop)
                results[tool] = _analyzer_stage_verified(store, row, raw, stop)
            except Exception:
                results[tool] = "blocked"
            break
        return results
    except (OSError, ValueError, RuntimeError):
        return {"status": "unavailable"}
    finally:
        _ANALYZER_LOCK.release()


# Pure-Python, dependency-free wheel admission. Catalog changes require a
# source release review; metadata from a package index never grants authority.
_MANAGED_WHEELS = {
    "packaging": (
        "26.0", "Apache-2.0 OR BSD-2-Clause",
        "packaging-26.0-py3-none-any.whl",
        "b36f1fef9334a5588b4166f8bcd26a14e521f2b55e6b9de3aaa80d3ff7a37529",
        "https://files.pythonhosted.org/packages/b7/b9/c538f279a4e237a006a2c98387d081e9eb060d203d8ed34467cc0f0b9b53/packaging-26.0-py3-none-any.whl",
    ),
}
_MANAGED_FLAGS = {"packaging": "managed_packaging", "ruff": "managed_ruff", "biome": "managed_biome"}
_MANAGED_LIMIT = 4 * 1024 * 1024


def managed_library_enabled(settings, name):
    flag = _MANAGED_FLAGS.get(name) if type(name) is str else None
    return bool(flag and getattr(settings, "allow_managed_libraries", False) is True
                and getattr(settings, flag, False) is True)


def managed_library_catalog():
    return (
        ("packaging", "26.0", "Apache-2.0 OR BSD-2-Clause", "isolated wheel"),
        ("ruff", "0.15.21", "MIT", "candidate only"),
        ("biome", "2.6.11", "MIT OR Apache-2.0", "candidate only"),
    )


def _managed_wheel_download(row, stop):
    import hashlib
    import ssl
    import urllib.request
    from time import monotonic
    from urllib.parse import urlsplit
    class NoRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, *args, **kwargs):
            raise PermissionError("managed wheel redirect")
    url = urlsplit(row[4])
    if (row not in _MANAGED_WHEELS.values() or url.scheme != "https"
            or url.netloc != "files.pythonhosted.org" or url.query or url.fragment):
        raise PermissionError("managed wheel origin")
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect(),
                                        urllib.request.HTTPSHandler(context=ssl.create_default_context()))
    deadline = monotonic() + 60
    data = bytearray()
    if stop():
        raise PermissionError("managed wheel canceled")
    with opener.open(urllib.request.Request(row[4], headers={"User-Agent": "BlackChpokIDE-Library",
                         "Accept-Encoding": "identity"}), timeout=10) as response:
        if response.status != 200 or response.geturl() != row[4]:
            raise PermissionError("managed wheel response")
        while True:
            if stop() or monotonic() >= deadline:
                raise PermissionError("managed wheel canceled")
            block = response.read(min(65536, _MANAGED_LIMIT + 1 - len(data)))
            if not block:
                break
            data.extend(block)
            if len(data) > _MANAGED_LIMIT:
                raise PermissionError("managed wheel size")
    raw = bytes(data)
    if hashlib.sha256(raw).hexdigest() != row[3]:
        raise PermissionError("managed wheel hash")
    return raw


def _managed_wheel_files(name, row, raw):
    """Validate a pinned wheel without pip, imports, startup hooks or scripts."""
    import hashlib
    import io
    import zipfile
    from email.parser import BytesParser
    from . import guardian_dependencies
    if (type(raw) is not bytes or len(raw) > _MANAGED_LIMIT
            or hashlib.sha256(raw).hexdigest() != row[3]):
        raise PermissionError("managed wheel hash")
    with tempfile.TemporaryDirectory(prefix="blackchpok-managed-wheel-") as folder:
        wheel = Path(folder) / row[2]
        wheel.write_bytes(raw)
        # This path only extracts a hash-pinned inert source snapshot outside
        # the project. It is not authority to import/execute any wheel.
        if guardian_dependencies.review_managed_source_snapshot(wheel) != row[3]:
            raise PermissionError("managed wheel review")
    files = {}
    info = name + "-" + row[0] + ".dist-info"
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        for member in archive.infolist():
            if member.is_dir():
                continue
            path = member.orig_filename
            if not path.startswith((name + "/", info + "/")):
                raise PermissionError("managed wheel layout")
            suffix = Path(path).suffix.lower()
            if path.startswith(name + "/") and suffix not in (".py", ".pyi", ".typed"):
                raise PermissionError("managed wheel content")
            if path.startswith(info + "/") and (
                    suffix in (".py", ".pyc", ".pth", ".exe", ".dll", ".so", ".dylib")
                    or Path(path).name.lower() in ("entry_points.txt",)):
                raise PermissionError("managed wheel executable metadata")
            data = archive.read(member)
            if path.startswith(name + "/") and suffix == ".py":
                compile(data, "<managed-library>", "exec", dont_inherit=True)
            files[path] = data
    metadata = BytesParser().parsebytes(files[info + "/METADATA"])
    wheel_meta = BytesParser().parsebytes(files[info + "/WHEEL"])
    if (metadata.get("Name", "").lower() != name or metadata.get("Version") != row[0]
            or metadata.get("License-Expression") != row[1]
            or metadata.get_all("Requires-Dist")
            or wheel_meta.get("Root-Is-Purelib", "").lower() != "true"
            or wheel_meta.get_all("Tag") != ["py3-none-any"]):
        raise PermissionError("managed wheel metadata")
    if not any(p.startswith(info + "/") and "license" in p.lower() and data
               for p, data in files.items()):
        raise PermissionError("managed wheel notices")
    return files


def _managed_verify_slot(slot, store, files, stop):
    """Require the complete exact directory and regular-file inventory."""
    from .skill_security import read_bounded_bytes, checked_skill_path
    checked_skill_path(slot, store)
    if not slot.is_dir() or stop():
        raise PermissionError("managed slot unavailable")
    expected_dirs = {
        parent.as_posix()
        for relative in files
        for parent in Path(relative).parents
        if parent != Path(".")
    }
    actual_dirs = set()
    actual_files = set()

    def fail_walk(error):
        raise error

    for folder, dirs, names in os.walk(slot, followlinks=False, onerror=fail_walk):
        if stop():
            raise PermissionError("managed install canceled")
        for item in dirs:
            path = Path(folder) / item
            rel = path.relative_to(slot).as_posix()
            if stop() or rel not in expected_dirs:
                raise PermissionError("managed installed directory")
            checked_skill_path(path, store)
            if not path.is_dir():
                raise PermissionError("managed installed directory type")
            actual_dirs.add(rel)
        for item in names:
            if stop():
                raise PermissionError("managed install canceled")
            path = Path(folder) / item
            rel = path.relative_to(slot).as_posix()
            if rel not in files or read_bounded_bytes(path, store, limit=_MANAGED_LIMIT) != files[rel]:
                raise PermissionError("managed installed revision")
            actual_files.add(rel)
    if stop() or actual_files != set(files) or actual_dirs != expected_dirs:
        raise PermissionError("managed installed inventory")


def _managed_install_source(store, name, row, raw, stop):
    """Publish exact reviewed files into an independent immutable-version slot."""
    files = _managed_wheel_files(name, row, raw)
    if stop():
        raise PermissionError("managed install canceled")
    slot = store / (name + "-" + row[0] + "-" + row[3])
    if slot.exists() or slot.is_symlink():
        _managed_verify_slot(slot, store, files, stop)
        return "installed-isolated"
    with tempfile.TemporaryDirectory(dir=store, prefix=".install-") as folder:
        staging = Path(folder) / "payload"
        staging.mkdir()
        for relative, data in files.items():
            if stop():
                raise PermissionError("managed install canceled")
            target = staging / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            with target.open("xb") as stream:
                stream.write(data)
        _managed_verify_slot(staging, store, files, stop)
        if stop() or slot.exists() or slot.is_symlink():
            raise PermissionError("managed install canceled or raced")
        # Never modify an existing version directory. Neither the slot nor its
        # contents are added to PATH/sys.path or imported by the IDE.
        staging.rename(slot)
    return "installed-isolated"


def _managed_install_cached(store, name, row, stop, download):
    """Reuse only the exact pinned wheel; re-review it and the installed slot."""
    import hashlib
    from .skill_security import read_bounded_bytes

    cache = store / (name + "-" + row[0] + "-" + row[3] + ".wheel-cache")
    if stop():
        raise PermissionError("managed install canceled")
    cached = cache.exists() or cache.is_symlink()
    if cached:
        raw = read_bounded_bytes(cache, store, limit=_MANAGED_LIMIT)
    else:
        raw = download(row, stop)
    if (type(raw) is not bytes or len(raw) > _MANAGED_LIMIT
            or hashlib.sha256(raw).hexdigest() != row[3] or stop()):
        raise PermissionError("managed wheel cache rejected")

    state = _managed_install_source(store, name, row, raw, stop)
    if stop():
        raise PermissionError("managed install canceled")
    if not cached:
        # Cache only after the original wheel and installed inventory pass
        # admission. No executable suffix, import, or overwrite.
        temporary = None
        try:
            with tempfile.NamedTemporaryFile(dir=store, prefix=".wheel-pending-",
                                             delete=False) as stream:
                temporary = Path(stream.name)
                stream.write(raw)
                stream.flush()
                os.fsync(stream.fileno())
            if stop():
                raise PermissionError("managed install canceled")
            os.link(temporary, cache)
        finally:
            if temporary is not None:
                temporary.unlink(missing_ok=True)
    return state


# First functional slice: only the three strictly scanned, pure Python
# files required for packaging.version. Never execute the platform probes
# admitted solely for inert source storage, or import anything on the host.
_PACKAGING_VERSION_FILES = (
    "packaging/__init__.py", "packaging/_structures.py", "packaging/version.py",
)
_PACKAGING_VERSION_TEST = """\
import unittest
import packaging
from packaging.version import Version, InvalidVersion

class ManagedVersionSmoke(unittest.TestCase):
    def test_exact_version(self):
        self.assertEqual(packaging.__version__, "26.0")

    def test_order(self):
        self.assertLess(Version("1.0rc1"), Version("1.0"))
        self.assertLess(Version("1.9"), Version("1.10"))
        self.assertGreater(Version("1!1.0"), Version("999.0"))

    def test_normalization(self):
        self.assertEqual(str(Version("v01.02RC1")), "1.2rc1")
        self.assertEqual(Version("1.0"), Version("1.0.0"))

    def test_invalid(self):
        with self.assertRaises(InvalidVersion):
            Version("not-a-version")
"""


def _managed_packaging_smoke(store, row, stop):
    """Run only a dependency-closed public snapshot in the existing sandbox.

    No model-supplied source, private workspace, network, host import, shell,
    or executable-wheel exception. Do not persist an activation marker.
    """
    import hashlib
    from . import endpoint_security, guardian_sandbox
    from .skill_security import read_bounded_bytes

    if stop():
        return "canceled"
    if not guardian_sandbox.project_tests_available():
        return "unavailable"
    if row != _MANAGED_WHEELS.get("packaging") or row[0] != "26.0":
        return "blocked"
    cache = store / ("packaging-" + row[0] + "-" + row[3] + ".wheel-cache")
    raw = read_bounded_bytes(cache, store, limit=_MANAGED_LIMIT)
    files = _managed_wheel_files("packaging", row, raw)
    slot = store / ("packaging-" + row[0] + "-" + row[3])
    _managed_verify_slot(slot, store, files, stop)
    selected = {}
    for name in _PACKAGING_VERSION_FILES:
        if stop():
            return "canceled"
        data = files.get(name)
        # Strict policy applies to each executable source. Inert-source
        # exceptions are deliberately not available to this execution path.
        if not data or endpoint_security.scan_findings(data):
            return "blocked"
        selected[name] = data
    selected["test_managed_version.py"] = _PACKAGING_VERSION_TEST.encode("utf-8")
    expected = {name: hashlib.sha256(data).hexdigest()
                for name, data in selected.items()}
    with tempfile.TemporaryDirectory(prefix="blackchpok-packaging-smoke-") as folder:
        root = Path(folder).resolve()
        for name, data in selected.items():
            if stop():
                return "canceled"
            path = root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            with path.open("xb") as stream:
                stream.write(data)
        ok, _output, evidence = guardian_sandbox.run_python_snapshot(
            root, list(selected), "test_managed_version.py", stop=stop)
    if stop():
        return "canceled"
    if (ok is not True or type(evidence) is not dict
            or evidence.get("isolated") is not True
            or evidence.get("snapshot_current") is not True
            or type(evidence.get("exit_code")) is not int
            or evidence["exit_code"] != 0
            or evidence.get("snapshot_sha256") != expected
            or evidence.get("test_file") != "test_managed_version.py"):
        return "failed"
    # An accepted result is for the tested exact source subset only.
    # Revalidate the original slot before returning current evidence.
    if read_bounded_bytes(cache, store, limit=_MANAGED_LIMIT) != raw:
        return "blocked"
    _managed_verify_slot(slot, store, files, stop)
    return "canceled" if stop() else "passed"


# Only host-defined diagnostic codes are exposed to the agent. Exception
# messages may contain local paths, URLs or sensitive environment details.
_MANAGED_DENIAL_CODES = frozenset({
    "managed wheel redirect", "managed wheel origin", "managed wheel response",
    "managed wheel canceled", "managed wheel size", "managed wheel hash",
    "managed wheel review", "managed wheel layout", "managed wheel content",
    "managed wheel executable metadata", "managed wheel metadata",
    "managed wheel notices", "managed wheel cache rejected",
    "managed slot unavailable", "managed installed directory",
    "managed installed directory type", "managed installed revision",
    "managed installed inventory", "managed install canceled",
    "managed install canceled or raced", "linked analyzer store",
    "invalid analyzer store", "analyzer candidate rejected",
    "analyzer candidate changed", "analyzer stage changed",
    "analyzer redirect", "analyzer catalog", "analyzer response",
    "analyzer size", "analyzer hash",
    "wheel-not-regular", "wheel-size-limit", "wheel-endpoint-block",
    "wheel-member-limit", "wheel-unsafe-path", "wheel-duplicate-path",
    "wheel-file-directory-conflict", "wheel-special-or-encrypted-entry",
    "wheel-invalid-directory", "wheel-invalid-file", "wheel-expanded-size-limit",
    "wheel-member-size-mismatch", "wheel-member-endpoint-block",
    "wheel-script-encoding", "wheel-static-block", "wheel-python-startup-hook",
    "wheel-pth-encoding", "wheel-active-pth", "wheel-metadata-limit",
    "wheel-invalid-metadata", "wheel-direct-dependency",
    "skill-outside-workspace", "skill-link", "skill-not-regular",
    "skill-file-changed", "skill-file-size-changed", "file-size-limit",
    "file-size-limit-or-changed",
})


def _managed_failure(stage, exc):
    from urllib.error import URLError
    from .guardian_dependencies import WheelEndpointDenied
    from . import skill_security

    reason = "unavailable"
    if isinstance(exc, PermissionError):
        reason = "policy-or-access-denied"
        if len(exc.args) == 1 and type(exc.args[0]) is str and exc.args[0] in _MANAGED_DENIAL_CODES:
            reason = exc.args[0].replace(" ", "-")
        if isinstance(exc, WheelEndpointDenied):
            allowed = {
                key for key, _ in (*skill_security._COMMAND_RULES,
                                   *skill_security._SKILL_RULES,
                                   *skill_security._DATA_RISK_RULES,
                                   *skill_security._EXTERNAL_RULES)
            } | {"native-test-signature", "native-hidden-control",
                 "native-scan-budget", "native-invalid-input",
                 "native-invalid-container", "native-opaque-artifact",
                 "native-scan-unavailable", "external-invalid",
                 "external-sensitive", "external-hidden-control",
                 "hidden-control-character", "command-scan-budget",
                 "skill-invalid-or-too-large", "skill-too-large",
                 "skill-invalid-encoding", "command-too-large", "invalid-command"}
            reason += ":" + (",".join(sorted(set(exc.findings) & allowed)) or "unknown-rule")
    elif isinstance(exc, URLError):
        reason = "network-unavailable"
    elif isinstance(exc, TimeoutError):
        reason = "timeout"
    elif isinstance(exc, SyntaxError):
        reason = "source-syntax-invalid"
    elif isinstance(exc, OSError):
        reason = "filesystem-or-io-unavailable"
    elif isinstance(exc, (ValueError, KeyError)):
        reason = "invalid-artifact-or-metadata"
    return "Guardian: managed component blocked or unavailable [" + stage + "/" + reason + "]."


def install_managed_library(name, workspace, *, stop=lambda: False, download=None):
    """Host-owned, exact catalog install; no arbitrary installer command."""
    if type(name) is not str or name not in _MANAGED_FLAGS:
        return StepResult(str(name)[:40], False, "Guardian: library not in reviewed catalog.")
    if stop() or not _ANALYZER_LOCK.acquire(blocking=False):
        return StepResult(name, False, "Guardian: installation canceled or busy.")
    stage = "store"
    try:
        store = _analyzer_store()
        stage = "workspace"
        root = Path(workspace).resolve(strict=True)
        if store.is_relative_to(root) or root.is_relative_to(store):
            return StepResult(name, False, "Guardian: workspace overlaps managed store.")
        if name in _MANAGED_WHEELS:
            row = _MANAGED_WHEELS[name]
            stage = "wheel-install"
            state = _managed_install_cached(store, name, row, stop,
                                            download or _managed_wheel_download)
            stage = "version-smoke"
            health = _managed_packaging_smoke(store, row, stop)
            # A verified source cache is useful offline, but it is not
            # an activated library. Report this separately from tool success.
            return StepResult(name, health == "passed",
                              name + " " + row[0] + ": " + state +
                              "; isolated version smoke: " + health +
                              "; no host import or project activation.",
                              details={"version": row[0], "sha256": row[3],
                                       "source_installed": True,
                                       "isolated_version_smoke": health,
                                       "host_activation": False,
                                       "project_activation": False,
                                       "execution_scope": "version-smoke-only"})
        rows = _analyzer_rows(name)
        if not rows:
            return StepResult(name, False, "Guardian: no approved platform artifact.")
        row = rows[0]
        stage = "analyzer-download"
        raw = (download or _analyzer_download)(row, stop)
        stage = "analyzer-stage"
        _analyzer_stage_verified(store, row, raw, stop)
        return StepResult(name, False, name + " " + row[1] +
                          ": candidate staged; executable activation not yet supported.",
                          details={"version": row[1], "candidate_staged": True,
                                   "host_activation": False, "project_activation": False})
    except Exception as exc:
        return StepResult(name, False, _managed_failure(stage, exc))
    finally:
        _ANALYZER_LOCK.release()
