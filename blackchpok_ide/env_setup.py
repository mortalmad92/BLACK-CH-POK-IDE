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
