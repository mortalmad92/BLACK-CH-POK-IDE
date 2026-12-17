"""Git-публікація проєкту: стан репозиторію, коміт і відправка на GitHub.

Навіщо окремий модуль. Уже були ``git_status`` і ``git_diff`` — вони лише
ЧИТАЮТЬ. Користувач просить інше: «щоб агент міг запитувати, чи потрібно
оновити файли на GitHub». Тобто потрібен шлях від «агент попрацював» до
«зміни на GitHub», із чесним питанням перед незворотною дією.

Правила, від яких не відступаємо:

* **Нічого не відправляємо без згоди.** ``push`` — незворотна зовнішня дія.
  :func:`publish` викликається ЛИШЕ після відповіді «так».
* **Токен не потрапляє ні в argv, ні в лог, ні в помилку.** На Windows
  аргументи команди видно іншим процесам через ``GetCommandLine``. Тому
  токен передається через оточення (``GIT_ASKPASS`` + змінна), а в текстах
  він завжди замінений на ``•••``.
* **Жодного ``--force``.** Сила ламає чужу історію; для «оновити файли»
  вона не потрібна ніколи.
* **Секрети не комітяться.** Перед комітом перевіряємо, чи серед змінених
  файлів немає ``.env``, ключів і подібного; якщо є — кажемо прямо.

Модуль не тягне tkinter: усе — чисті функції та ``subprocess``.
"""

from __future__ import annotations

import logging
import os
import re
import shutil
import subprocess
import tempfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Sequence

LOG = logging.getLogger("blackchpok.git_repo")

#: Скільки чекати на локальні git-команди (status/add/commit) — секунди.
LOCAL_TIMEOUT = 60.0

#: Скільки чекати на мережеві команди (push/pull) — секунди.
REMOTE_TIMEOUT = 180.0

# Host-only, startup-time read grant. Never accept a repository, URL or token
# from model arguments. This is independent of git_publish approval.
_GITHUB_REVIEW_CONFIG = (os.environ.get("BLACKCHPOK_GITHUB_REVIEW_ROOT", ""),
                         os.environ.get("BLACKCHPOK_GITHUB_REVIEW_REPO", ""))
_REPO_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9-]{0,38}/[A-Za-z0-9_.-]{1,100}\Z")
_GITHUB_SHA = re.compile(r"[0-9a-f]{40}\Z")
# Host-only startup grant. No token or model-selected identity; no ref movement.
_GIT_COMMIT_CONFIG = tuple(os.environ.get("BLACKCHPOK_GIT_COMMIT_" + key, "")
                           for key in ("ROOT", "BRANCH", "AUTHOR_NAME", "AUTHOR_EMAIL"))
# Independent, deliberately opt-in external-write grant. PATHS is an explicit
# semicolon-separated set of exact paths or directory prefixes ending in "/".
_GITHUB_PUBLISH_CONFIG = tuple(os.environ.get("BLACKCHPOK_GITHUB_PUBLISH_" + key, "")
                               for key in ("ROOT", "REPO", "BRANCH", "PATHS"))

#: Файли, які НЕ можна комітити навіть випадково: там ключі й паролі.
SECRET_NAMES: frozenset[str] = frozenset({
    ".env", ".env.local", ".env.production", ".env.development",
    "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519",
    ".npmrc", ".pypirc", "credentials.json", "secrets.json",
})

#: Розширення/шаблони, які теж вважаємо секретами.
SECRET_SUFFIXES: tuple[str, ...] = (".pem", ".pfx", ".p12", ".key", ".keystore")

#: Теки, які створює САМА IDE в теці проєкту, і які не мають їхати в чужий
#: репозиторій без відома людини.
#:
#: Заміряно живим прогоном: після відкриття проєкту в ньому з'являлась тека
#: ``.agents/`` (скіли, які IDE ставить автоматично), і ``git add -A``
#: закомітив її РАЗОМ із роботою агента — «оновлено app.py, .agents/».
#: Людина просила оновити свій сайт, а не вивантажити внутрішні файли IDE.
#:
#: Тому такі теки автоматично виводяться з-під контролю версій: додаємо їх
#: у ``.git/info/exclude`` (це ЛОКАЛЬНИЙ файл, він не змінює чужий
#: ``.gitignore`` у спільному репозиторії).
TOOL_OWNED_DIRS: tuple[str, ...] = (".agents", ".buildtmp", ".dsh")


class GitError(RuntimeError):
    """Git недоступний або команда не виконалась."""


@dataclass
class RepoState:
    """Що зараз із репозиторієм — одним знімком."""

    ok: bool = False
    #: Повідомлення для людини (причина, якщо ``ok`` = False).
    message: str = ""
    root: str = ""
    branch: str = ""
    #: Адреса ``origin`` (може бути порожня).
    remote: str = ""
    #: Змінені/нові файли (відносні шляхи).
    changed: list[str] = field(default_factory=list)

    @property
    def is_github(self) -> bool:
        return "github.com" in (self.remote or "").lower()

    @property
    def dirty(self) -> bool:
        return bool(self.changed)

    def has_secrets(self) -> list[str]:
        """Чи серед змінених файлів є схожі на секрети."""
        return [name for name in self.changed if looks_like_secret(name)]

    def describe(self) -> str:
        """Короткий стан людською мовою (для моделі й для журналу)."""
        if not self.ok:
            return self.message or "це не git-репозиторій"
        parts = [f"гілка {self.branch or '?'}"]
        if self.remote:
            parts.append(f"origin {self.remote}")
        else:
            parts.append("origin не налаштовано")
        parts.append(f"змін: {len(self.changed)}" if self.changed
                     else "змін немає")
        return " · ".join(parts)


def looks_like_secret(name: str) -> bool:
    """Чи схожий шлях на файл із секретами (не можна комітити)."""
    low = str(name or "").replace("\\", "/").lower()
    base = low.rsplit("/", 1)[-1]
    if base in SECRET_NAMES:
        return True
    if base.startswith(".env"):
        return True
    return any(base.endswith(suffix) for suffix in SECRET_SUFFIXES)


def tool_owned(name: str) -> bool:
    """Чи це внутрішня тека IDE, яку не треба вивантажувати в чужий репозиторій.

    Нормалізація важлива: git віддає ``.agents/`` (з рискою), а модель або
    ``git diff`` можуть дати ``./.agents`` чи ``.agents\\skills\\x.md``.
    ``lstrip("./")`` тут НЕ годиться — він зрізає будь-які символи з набору,
    тож ``.agents`` перетворювалось на ``agents`` і перевірка не спрацьовувала.
    """
    low = str(name or "").replace("\\", "/").strip()
    while low.startswith("./"):
        low = low[2:]
    low = low.lstrip("/").rstrip("/")
    head = low.split("/", 1)[0].lower()
    return head in TOOL_OWNED_DIRS


def exclude_tool_dirs(root: Path | str) -> list[str]:
    """Додати внутрішні теки IDE в ``.git/info/exclude`` (локально).

    Саме ``info/exclude``, а не ``.gitignore``: ``.gitignore`` — це файл
    ПРОЄКТУ, його бачать усі, і правка його без прохання змінювала б чужий
    репозиторій. ``info/exclude`` діє лише на цій машині.

    Повертає перелік доданих правил (порожній — нічого не змінилось).
    """
    try:
        base = Path(root)
        git_dir = base / ".git"
        if git_dir.is_file():
            # Worktree: ``.git`` — це файл із посиланням на справжню теку.
            text = git_dir.read_text(encoding="utf-8", errors="replace")
            match = re.search(r"gitdir:\s*(.+)", text)
            if not match:
                return []
            git_dir = Path(match.group(1).strip())
            if not git_dir.is_absolute():
                git_dir = (base / git_dir).resolve()
        if not git_dir.is_dir():
            return []
        target = git_dir / "info" / "exclude"
        target.parent.mkdir(parents=True, exist_ok=True)
        existing = target.read_text(encoding="utf-8", errors="replace") \
            if target.exists() else ""
        lines = {line.strip() for line in existing.splitlines()}
        added: list[str] = []
        for name in TOOL_OWNED_DIRS:
            rule = f"/{name}/"
            if rule in lines:
                continue
            added.append(rule)
        if not added:
            return []
        with target.open("a", encoding="utf-8", newline="\n") as stream:
            if existing and not existing.endswith("\n"):
                stream.write("\n")
            stream.write("# Теки, які створює BlackChpok IDE (не для чужих репозиторіїв)\n")
            for rule in added:
                stream.write(rule + "\n")
        LOG.info("Внутрішні теки IDE виключено з git: %s", ", ".join(added))
        return added
    except OSError:
        LOG.debug("info/exclude не оновлено", exc_info=True)
        return []


def git_available() -> bool:
    return shutil.which("git") is not None


def redact(text: str) -> str:
    """Прибрати з тексту все схоже на токен або пароль у URL."""
    body = str(text or "")
    # https://user:TOKEN@github.com/... → https://•••@github.com/...
    body = re.sub(r"(https?://)[^@/\s]+@", r"\1•••@", body)
    # ghp_xxx, github_pat_xxx, glpat-xxx тощо.
    body = re.sub(r"\b(gh[pousr]_|github_pat_|glpat-)[A-Za-z0-9_\-]{10,}",
                  "•••", body)
    body = re.sub(r"\b[A-Fa-f0-9]{40}\b", "•••", body)
    return body


def _run(args: Sequence[str], *, cwd: Path, timeout: float = LOCAL_TIMEOUT,
         env: dict[str, str] | None = None) -> tuple[int, str, str]:
    """Виконати git і повернути ``(код, stdout, stderr)`` — без винятків."""
    merged = os.environ.copy()
    if env:
        merged.update(env)
    try:
        completed = subprocess.run(
            ["git", *args],
            cwd=str(cwd),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=timeout,
            env=merged,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )
    except FileNotFoundError as exc:
        raise GitError("Git недоступний: встанови його з https://git-scm.com") from exc
    except subprocess.TimeoutExpired as exc:
        raise GitError(f"git {args[0]} не завершився за {int(timeout)} с") from exc
    except OSError as exc:
        raise GitError(f"git {args[0]} не запустився: {exc}") from exc
    return (completed.returncode, completed.stdout or "", completed.stderr or "")


def repo_root(folder: Path | str) -> Path:
    """Корінь репозиторію для теки (``folder`` — якщо це вже корінь)."""
    base = Path(folder)
    if not base.is_dir():
        raise GitError(f"Теки немає: {base}")
    code, out, _err = _run(["rev-parse", "--show-toplevel"], cwd=base)
    if code != 0 or not out.strip():
        raise GitError("це не git-репозиторій")
    return Path(out.strip())


def state(folder: Path | str) -> RepoState:
    """Зібрати стан репозиторію. Ніколи не кидає — причина в полі."""
    if not git_available():
        return RepoState(message="Git не встановлено на цій машині")
    base = Path(folder)
    if not base.is_dir():
        return RepoState(message=f"Теки немає: {base}")
    try:
        root = repo_root(base)
    except GitError as exc:
        return RepoState(message=str(exc))
    code, branch, _err = _run(["rev-parse", "--abbrev-ref", "HEAD"], cwd=root)
    current = branch.strip() if code == 0 else ""
    code, remote, _err = _run(["remote", "get-url", "origin"], cwd=root)
    origin = remote.strip() if code == 0 else ""
    code, status, _err = _run(["status", "--porcelain"], cwd=root)
    changed: list[str] = []
    if code == 0:
        for line in status.splitlines():
            if not line.strip():
                continue
            # Формат: "XY path" або "XY old -> new" (перейменування).
            path = line[3:].strip()
            if "->" in path:
                path = path.split("->", 1)[1].strip()
            changed.append(path.strip('"').replace("\\", "/"))
    return RepoState(ok=True, root=str(root), branch=current,
                     remote=redact(origin),
                     # Внутрішні теки IDE не показуємо як «зміни проєкту»:
                     # людина не робила їх і не просила їх відправляти.
                     changed=[item for item in changed
                              if not tool_owned(item)])


def _local_metadata(root: Path) -> Path:
    """Reject linked worktrees and explicit external object-store indirection."""
    import stat
    metadata = root / ".git"
    for part in (metadata, metadata / "objects", metadata / "objects" / "info",
                 metadata / "refs", metadata / "config", metadata / "HEAD"):
        try:
            info = part.lstat()
        except OSError:
            raise GitError("Expected ordinary workspace-local Git metadata.") from None
        if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400:
            raise GitError("Linked Git metadata is not supported.")
    if (not metadata.is_dir() or not (metadata / "objects").is_dir()
            or not (metadata / "refs").is_dir()
            or os.path.lexists(metadata / "commondir")
            or any(os.path.lexists(metadata / "objects" / "info" / name)
                   for name in ("alternates", "http-alternates"))):
        raise GitError("External Git metadata or object stores are not supported.")
    return metadata


def _local_object_reader(folder: Path | str):
    """Create a workspace-bound, non-network Git object reader.

    No inherited Git config injection, alternate object directories from the
    environment, replacement refs or optional index writes. Repository-local
    metadata remains Git-managed; this is not a sandbox for hostile Git binaries.
    """
    root = Path(folder).resolve(strict=True)
    _local_metadata(root)
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("GIT_")
           and k != "BLACKCHPOK_GITHUB_REVIEW_TOKEN"}
    env.update(GIT_NO_LAZY_FETCH="1", GIT_ALLOW_PROTOCOL="",
               GIT_TERMINAL_PROMPT="0", GIT_OPTIONAL_LOCKS="0",
               GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
    def read(*args):
        try:
            result = subprocess.run(
                ["git", "--no-replace-objects", "--literal-pathspecs",
                 "-c", "core.fsmonitor=false", "-c", "core.untrackedCache=false", *args],
                cwd=str(root), env=env, capture_output=True, timeout=LOCAL_TIMEOUT,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        except (OSError, subprocess.TimeoutExpired):
            raise GitError("Local Git read unavailable.") from None
        if result.returncode != 0:
            raise GitError("Git ref or committed object unavailable locally.")
        return result.stdout
    try:
        actual = read("rev-parse", "--show-toplevel").decode("utf-8", "strict").strip()
        if Path(actual).resolve() != root:
            raise GitError("Select the repository root as workspace.")
    except UnicodeError:
        raise GitError("Git repository path is not valid UTF-8.") from None
    return read


def github_review_available(folder: Path | str) -> bool:
    """Cheap admission check, not an assertion that GitHub is reachable."""
    configured_root, repo = _GITHUB_REVIEW_CONFIG
    try:
        return bool(configured_root and _REPO_NAME.fullmatch(repo)
                    and repo.split("/")[1] not in {".", ".."}
                    and Path(configured_root).resolve(strict=True) == Path(folder).resolve(strict=True))
    except (OSError, RuntimeError, TypeError, ValueError):
        return False


def _github_get(route: str) -> dict:
    """Public read-only GitHub API; no credentials, redirects or proxy."""
    if (type(route) is not str or not route.startswith("/repos/")
            or any(ord(c) < 33 or ord(c) > 126 for c in route)):
        raise GitError("Invalid GitHub API route.")
    import json
    import urllib.request
    from urllib.error import URLError
    class NoRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, req, fp, code, msg, headers, newurl):
            return None
    headers = {"Accept": "application/vnd.github+json", "User-Agent": "BlackChpokIDE",
               "X-GitHub-Api-Version": "2022-11-28"}
    request = urllib.request.Request("https://api.github.com" + route, headers=headers, method="GET")
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
    try:
        with opener.open(request, timeout=12) as response:
            raw = response.read(512 * 1024 + 1)
        if len(raw) > 512 * 1024:
            raise ValueError("response limit")
        data = json.loads(raw)
        if type(data) is not dict:
            raise ValueError("response type")
        return data
    except (URLError, OSError, ValueError, RecursionError):
        # Do not echo URLs, headers, remote body or credentials.
        raise GitError("GitHub read unavailable or response invalid.") from None


def github_review(folder: Path | str, branch: str, expected_commit: str = "") -> str:
    """Read exact live branch and Actions status within the approved origin."""
    import json
    from urllib.parse import quote, urlencode
    from . import secrets
    if not github_review_available(folder):
        raise GitError("GitHub review has no approved workspace/repository.")
    if (type(branch) is not str or not 1 <= len(branch) <= 200
            or re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_./-]*", branch) is None
            or ".." in branch or any(not part or part.startswith(".")
                or part.endswith((".", ".lock")) for part in branch.split("/"))
            or type(expected_commit) is not str
            or expected_commit and not _GITHUB_SHA.fullmatch(expected_commit)):
        raise GitError("Expected exact branch name and optional full commit SHA.")
    root = Path(folder).resolve(strict=True)
    _, repo = _GITHUB_REVIEW_CONFIG
    read = _local_object_reader(root)
    origin = read("config", "--local", "--no-includes", "--get-all", "remote.origin.url").decode("utf-8", "strict").strip()
    allowed = {"https://github.com/" + repo, "git@github.com:" + repo,
               "ssh://git@github.com/" + repo}
    if origin.casefold() not in {value.casefold() + suffix for value in allowed for suffix in ("", ".git")}:
        raise GitError("Configured repository does not match exact local origin.")
    base = "/repos/" + repo
    ref_route = base + "/git/ref/heads/" + quote(branch, safe="/")
    def tip():
        value = _github_get(ref_route)
        obj = value.get("object")
        if (value.get("ref") != "refs/heads/" + branch or type(obj) is not dict
                or obj.get("type") != "commit" or type(obj.get("sha")) is not str
                or not _GITHUB_SHA.fullmatch(obj["sha"])):
            raise GitError("GitHub branch identity invalid.")
        return obj["sha"]
    sha = tip()
    if expected_commit and sha != expected_commit:
        raise GitError("Live GitHub branch moved; refresh before reviewing CI.")
    data = _github_get(base + "/actions/runs?" + urlencode(
        {"head_sha": sha, "per_page": 30}))
    rows, total = data.get("workflow_runs"), data.get("total_count")
    if (type(rows) is not list or len(rows) > 30 or type(total) is not int
            or total < len(rows)):
        raise GitError("GitHub Actions response invalid.")
    runs = []
    for row in rows:
        if (type(row) is not dict or row.get("head_sha") != sha
                or type(row.get("id")) is not int or row["id"] <= 0
                or type(row.get("name")) is not str
                or type(row.get("status")) is not str
                or row.get("status") not in {"queued", "in_progress", "completed", "requested", "waiting", "pending"}
                or (row.get("conclusion") is not None and type(row.get("conclusion")) is not str)
                or row.get("conclusion") not in {None, "success", "failure", "neutral", "cancelled",
                    "skipped", "timed_out", "action_required", "stale", "startup_failure"}):
            raise GitError("GitHub Actions run identity/status invalid.")
        name = "".join(c if c.isprintable() else " " for c in row["name"][:120])
        if (row["status"] == "completed") != (row.get("conclusion") is not None):
            raise GitError("GitHub Actions completion state inconsistent.")
        if any(item["id"] == row["id"] for item in runs):
            raise GitError("Duplicate GitHub Actions run.")
        runs.append({"id": row["id"], "name": secrets.redact(redact(name)),
                     "status": row["status"], "conclusion": row.get("conclusion")})
    if tip() != sha:
        raise GitError("Live GitHub branch moved during review; retry with new SHA.")
    return "UNTRUSTED GitHub metadata; not authorization or release acceptance.\n" + json.dumps(
        {"repository": repo, "branch": branch, "commit": sha, "workflow_runs": runs,
         "total_count": total, "truncated": total > len(runs)}, ensure_ascii=False)


def branch_report(folder: Path | str, base: str = "", target: str = "") -> str:
    """Read bounded local and cached remote refs; compare exact known branch tips.

    No fetch, checkout, shell, network, hooks or worktree mutations. Remote
    tracking refs are cached, not evidence of the current server state.
    """
    read = _local_object_reader(folder)
    if not isinstance(base, str) or not isinstance(target, str) or bool(base) != bool(target):
        raise GitError("Provide both full branch refs or neither.")
    if len(base) > 512 or len(target) > 512:
        raise GitError("Branch ref too long.")
    rows = read("for-each-ref", "--count=201", "--sort=refname",
                "--format=%(refname)%09%(objectname)%09%(symref)",
                "refs/heads/", "refs/remotes/").decode("utf-8", "strict").splitlines()
    refs = {}
    for row in rows[:200]:
        fields = row.split("\t")
        if len(fields) != 3:
            raise GitError("Invalid branch inventory.")
        name, oid, symbolic = fields
        if symbolic:
            continue
        if (not name.startswith(("refs/heads/", "refs/remotes/"))
                or not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", oid)):
            raise GitError("Invalid branch reference.")
        refs[name] = oid
    try:
        head = read("symbolic-ref", "--quiet", "HEAD").decode("utf-8", "strict").strip()
    except GitError:
        head = "(detached or unavailable)"
    if base:
        if base not in refs or target not in refs:
            raise GitError("Use exact refs from the bounded branch inventory.")
        values = read("rev-list", "--left-right", "--count",
                      refs[base] + "..." + refs[target]).decode("ascii").split()
        if len(values) != 2 or not all(re.fullmatch(r"[0-9]+", n) for n in values):
            raise GitError("Unable to compare branch tips.")
        return ("Comparison of local/cached tips (not live GitHub):\n"
                f"base {base} {refs[base]}\ntarget {target} {refs[target]}\n"
                f"base-only: {values[0]}\ntarget-only: {values[1]}")
    lines = ["Local/cached branch refs (not live GitHub):", "HEAD: " + head]
    lines.extend(f"{name} {oid}" for name, oid in refs.items())
    if len(rows) > 200:
        lines.append("Inventory truncated at 200 refs.")
    if not refs:
        lines.append("No branch tips found.")
    return "\n".join(lines)


def read_revision_file(folder: Path | str, ref: str, path: str, *,
                       expected_commit: str = "", start_line: int = 1,
                       end_line: int = 120) -> str:
    """Read exact committed text without checkout, filters, hooks or fetching."""
    oid_pattern = r"[0-9a-f]{40}|[0-9a-f]{64}"
    if (not isinstance(ref, str) or len(ref) > 512
            or not ref.startswith(("refs/heads/", "refs/remotes/"))
            or any(ord(ch) < 32 for ch in ref)):
        raise GitError("Use an exact full branch ref from git_branches.")
    if (not isinstance(expected_commit, str)
            or expected_commit and not re.fullmatch(oid_pattern, expected_commit)):
        raise GitError("Invalid expected commit.")
    if (not isinstance(path, str) or not path or len(path) > 1024
            or "\\" in path or ":" in path
            or any(ord(ch) < 32 or ord(ch) == 127 for ch in path)
            or any(part in ("", ".", "..") or part.casefold() == ".git"
                   or part.rstrip(" .") != part for part in path.split("/"))
            or any(looks_like_secret(part) for part in path.split("/"))
            or tool_owned(path)):
        raise GitError("Invalid or protected repository path.")
    from .skill_security import _sensitive_path_spelling
    if _sensitive_path_spelling(path):
        raise GitError("Invalid or protected repository path.")
    if (type(start_line) is not int or type(end_line) is not int
            or not 1 <= start_line <= end_line <= 65536
            or end_line - start_line >= 200):
        raise GitError("Request at most 200 lines of committed text.")
    read = _local_object_reader(folder)
    commit = read("show-ref", "--verify", "--hash", ref).decode("ascii").strip()
    if not re.fullmatch(oid_pattern, commit) or expected_commit and commit != expected_commit:
        raise GitError("Branch changed; refresh inventory before reading.")
    if read("cat-file", "-t", commit).strip() != b"commit":
        raise GitError("Branch does not identify a commit.")
    entry = read("ls-tree", "-z", commit, "--", path)
    records = entry.split(b"\0")
    if len(records) != 2 or records[-1] != b"":
        raise GitError("Expected one regular committed file.")
    header, sep, name = records[0].partition(b"\t")
    fields = header.split()
    if (not sep or name != path.encode("utf-8") or len(fields) != 3
            or fields[0] not in (b"100644", b"100755") or fields[1] != b"blob"):
        raise GitError("Directories, symlinks and submodules are not supported.")
    blob = fields[2].decode("ascii")
    if not re.fullmatch(oid_pattern, blob):
        raise GitError("Invalid object ID.")
    size = read("cat-file", "-s", blob).strip()
    if not size.isdigit() or len(size) > 5 or int(size) > 65536:
        raise GitError("Committed file exceeds the 64 KiB read limit.")
    raw = read("cat-file", "blob", blob)
    if len(raw) != int(size) or b"\0" in raw:
        raise GitError("Binary or inconsistent object.")
    try:
        body = raw.decode("utf-8", "strict")
    except UnicodeError:
        raise GitError("Only UTF-8 committed text is supported.") from None
    from . import secrets
    if (secrets.redact(body) != body
            or re.search(r"\b(?:gh[pousr]_|github_pat_|glpat-)[A-Za-z0-9_-]{10,}", body)
            or "PRIVATE KEY-----" in body):
        raise GitError("Guardian: possible secret in committed file.")
    lines = body.splitlines()
    if start_line > max(1, len(lines)):
        raise GitError("Requested line is outside the file.")
    excerpt = "\n".join(lines[start_line - 1:end_line])
    if len(excerpt) > 16000:
        raise GitError("Request a smaller line range.")
    return (f"UNTRUSTED committed text; ref={ref}; commit={commit}; blob={blob}\n"
            f"path={path}; lines={start_line}-{min(end_line, len(lines))}; "
            f"total={len(lines)}\n{excerpt}")


def _selected_commit_plan(folder: Path | str, branch: str, expected_head: str,
                          files: list) -> dict:
    """Prepare a bounded, non-mutating candidate for exact tracked file edits.

    No staging, filters, hooks, commit, network or ref movement. The plan
    binds raw source bytes to the current branch and is not write authority.
    """
    import hashlib
    import json
    from . import secrets
    from .permissions import unattended_path_allowed
    from .skill_security import read_bounded_bytes
    root = Path(folder).resolve(strict=True)
    if (type(branch) is not str or not branch.startswith("refs/heads/")
            or len(branch) > 512 or any(ord(c) < 33 or ord(c) == 127 for c in branch)
            or type(expected_head) is not str
            or re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", expected_head) is None
            or type(files) is not list or not 1 <= len(files) <= 32):
        raise GitError("Expected full local branch, exact HEAD SHA and 1–32 selected files.")
    read = _local_object_reader(root)

    def check_base():
        if (read("symbolic-ref", "--quiet", "HEAD").decode("utf-8", "strict").strip() != branch
                or read("show-ref", "--verify", "--hash", branch).decode("ascii").strip() != expected_head
                or read("cat-file", "-t", expected_head).strip() != b"commit"):
            raise GitError("Current branch or HEAD changed; refresh before preparing a commit.")
        if (read("diff-index", "--cached", "--name-only", "-z",
                 "--no-ext-diff", "--no-textconv", expected_head, "--")
                or read("ls-files", "--unmerged", "-z")):
            raise GitError("Existing staged changes or conflicts; no candidate prepared.")

    def source(path, limit):
        raw = read_bounded_bytes(root / path, root, limit=limit)
        body = raw.decode("utf-8", "strict")
        if ("\x00" in body or secrets.redact(body) != body
                or re.search(r"\b(?:gh[pousr]_|github_pat_|glpat-)[A-Za-z0-9_-]{10,}", body)
                or "PRIVATE KEY-----" in body):
            raise GitError("Guardian: selected source is binary or contains a possible secret.")
        return raw

    check_base()
    seen, selected = set(), []
    remaining = 256 * 1024
    for item in files:
        if type(item) is not dict or set(item) != {"path", "sha256"}:
            raise GitError("Each selected file requires path and exact current SHA-256.")
        path, digest = item["path"], item["sha256"]
        if (type(path) is not str or not 1 <= len(path) <= 512
                or "\\" in path or ":" in path or any(ord(c) < 32 or ord(c) == 127 for c in path)
                or any(part in {"", ".", ".."} or part.rstrip(" .") != part for part in path.split("/"))
                or path.casefold() in seen or not unattended_path_allowed(root, path)
                or type(digest) is not str or re.fullmatch(r"[0-9a-f]{64}", digest) is None):
            raise GitError("Invalid, duplicate or protected selected source path/revision.")
        seen.add(path.casefold())
        entry = read("ls-tree", "-z", expected_head, "--", path)
        records = entry.split(b"\0")
        if len(records) != 2 or records[-1] != b"":
            raise GitError("Only existing tracked files can be selected in this protocol.")
        header, sep, name = records[0].partition(b"\t")
        fields = header.split()
        if (not sep or name != path.encode("utf-8") or len(fields) != 3
                or fields[0] not in {b"100644", b"100755"} or fields[1] != b"blob"):
            raise GitError("Selected path is not a regular tracked file.")
        blob = fields[2].decode("ascii")
        if re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", blob) is None or len(blob) != len(expected_head):
            raise GitError("Invalid base blob identity.")
        raw = source(path, min(remaining, 64 * 1024))
        remaining -= len(raw)
        if hashlib.sha256(raw).hexdigest() != digest:
            raise GitError("Selected source changed; reread its exact revision.")
        object_bytes = b"blob " + str(len(raw)).encode("ascii") + b"\0" + raw
        raw_oid = hashlib.new("sha1" if len(blob) == 40 else "sha256", object_bytes).hexdigest()
        if raw_oid == blob:
            raise GitError("Selected source is unchanged from the base.")
        selected.append({"path": path, "sha256": digest, "base_blob": blob,
                         "candidate_blob": raw_oid, "mode": fields[0].decode("ascii"),
                         "size": len(raw)})
    for item in selected:
        if hashlib.sha256(source(item["path"], 64 * 1024)).hexdigest() != item["sha256"]:
            raise GitError("Selected source changed during preparation.")
    check_base()
    plan = {"protocol": "selected-commit-plan-v1", "branch": branch,
            "base_commit": expected_head, "files": sorted(selected, key=lambda row: row["path"])}
    canonical = json.dumps(plan, ensure_ascii=True, sort_keys=True, separators=(",", ":"))
    plan["plan_sha256"] = hashlib.sha256(canonical.encode("ascii")).hexdigest()
    return plan


def prepare_selected_commit(folder: Path | str, branch: str, expected_head: str,
                            files: list) -> str:
    import json
    plan = _selected_commit_plan(folder, branch, expected_head, files)
    return ("Read-only commit plan; raw UTF-8 bytes, no filters, no Git writes or publication.\n"
            + json.dumps(plan, ensure_ascii=False, sort_keys=True))


class GitCommitRefused(GitError):
    """Validation refused before any repository object write."""


def selected_commit_available(folder, branch=None) -> bool:
    configured_root, configured_branch, name, email = _GIT_COMMIT_CONFIG
    try:
        return bool(configured_root and configured_branch.startswith("refs/heads/")
                    and 11 < len(configured_branch) <= 512
                    and (branch is None or branch == configured_branch)
                    and 1 <= len(name) <= 100 and all(c.isprintable() and c not in "<>" for c in name)
                    and re.fullmatch(r"[A-Za-z0-9_.+%-]{1,100}@[A-Za-z0-9.-]{1,150}", email)
                    and Path(configured_root).resolve(strict=True) == Path(folder).resolve(strict=True))
    except (OSError, RuntimeError, TypeError, ValueError):
        return False


def _candidate_message(message):
    from . import secrets
    if (type(message) is not str or not 1 <= len(message) <= 200
            or message != message.strip() or not all(c.isprintable() for c in message)
            or secrets.redact(message) != message
            or re.search(r"\b(?:gh[pousr]_|github_pat_|glpat-)[A-Za-z0-9_-]{10,}", message)):
        raise GitCommitRefused("Use a short, single-line, non-sensitive commit message.")
    return (message + "\n").encode("utf-8")


def _candidate_plan(folder, branch, expected_head, files, plan_sha256):
    if type(plan_sha256) is not str or not re.fullmatch(r"[0-9a-f]{64}", plan_sha256):
        raise GitCommitRefused("Expected exact prepared plan SHA-256.")
    plan = _selected_commit_plan(folder, branch, expected_head, files)
    if plan["plan_sha256"] != plan_sha256:
        raise GitCommitRefused("Commit plan changed; prepare it again.")
    return plan


def _verify_commit_object(read, plan, commit, message):
    """Verify the exact parent, tree, message and all changed paths from Git."""
    if (type(commit) is not str or not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", commit)
            or len(commit) != len(plan["base_commit"])):
        raise GitError("Invalid candidate commit ID.")
    if read("cat-file", "-t", commit).strip() != b"commit":
        raise GitError("Candidate is not a commit object.")
    size = read("cat-file", "-s", commit).strip()
    if not size.isdigit() or len(size) > 5 or int(size) > 16384:
        raise GitError("Candidate commit metadata too large.")
    raw = read("cat-file", "commit", commit)
    header, sep, body = raw.partition(b"\n\n")
    lines = header.splitlines()
    parents = [line[7:].decode("ascii") for line in lines if line.startswith(b"parent ")]
    trees = [line[5:].decode("ascii") for line in lines if line.startswith(b"tree ")]
    if (not sep or len(raw) != int(size) or body != message
            or parents != [plan["base_commit"]] or len(trees) != 1
            or not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", trees[0])):
        raise GitError("Candidate parent, tree or message differs from the plan.")
    changed = read("diff-tree", "--no-commit-id", "--name-only", "-r", "-z",
                   "--no-renames", "--no-ext-diff", "--no-textconv", plan["base_commit"], commit, "--")
    expected = sorted(row["path"].encode("utf-8") for row in plan["files"])
    if sorted(changed.split(b"\0")[:-1]) != expected or not changed.endswith(b"\0"):
        raise GitError("Candidate contains missing or unselected changes.")
    for row in plan["files"]:
        entry = (row["mode"] + " blob " + row["candidate_blob"] + "\t" + row["path"]).encode("utf-8") + b"\0"
        if read("ls-tree", "-z", commit, "--", row["path"]) != entry:
            raise GitError("Candidate file mode or blob differs from the plan.")
    return {"git_commit": commit, "git_tree": trees[0], "git_parent": parents[0],
            "git_plan_sha256": plan["plan_sha256"], "git_object_verified": True,
            "git_ref_updated": False}


def verify_selected_commit(folder, branch, expected_head, files, plan_sha256, message, commit):
    """Read-only reconciliation; never recreate a lost or uncertain commit."""
    plan = _candidate_plan(folder, branch, expected_head, files, plan_sha256)
    return _verify_commit_object(_local_object_reader(folder), plan, commit, _candidate_message(message))


def _candidate_metadata(root, read):
    """Reject external config includes and linked object-store directories."""
    import stat
    metadata = _local_metadata(root)
    config = read("config", "--local", "--no-includes", "--name-only", "-z", "--list")
    keys = config.decode("utf-8", "strict").casefold().split("\0")
    if any(key.startswith(("include.", "includeif.", "extensions."))
           and key not in {"extensions.objectformat"} or key == "core.worktree"
           or key.endswith(".promisor") for key in keys):
        raise GitCommitRefused("Candidate writes require ordinary local Git configuration.")
    for path in (metadata / "objects").iterdir():
        info = path.lstat()
        if (not stat.S_ISDIR(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400):
            raise GitCommitRefused("Unexpected or linked Git object-store entry.")
    if os.path.lexists(metadata / "index.lock"):
        raise GitCommitRefused("Git index is busy; no object write attempted.")


def create_selected_commit(folder, branch, expected_head, files, plan_sha256, message, *, stop=None):
    """Create an actual verified, unreferenced Git commit object.

    A private temporary index isolates the selected bytes. No branch, HEAD,
    real index, working file, hook, signing helper, filter, or network is
    modified/invoked. Promotion is a separate future operation.
    """
    import hashlib
    from .skill_security import read_bounded_bytes
    if not selected_commit_available(folder, branch):
        raise GitCommitRefused("No host grant for this exact commit workspace and branch.")
    if stop is not None and not callable(stop):
        raise GitCommitRefused("Invalid cancellation callback.")
    try:
        root = Path(folder).resolve(strict=True)
        body = _candidate_message(message)
        plan = _candidate_plan(root, branch, expected_head, files, plan_sha256)
        read = _local_object_reader(root)
        _candidate_metadata(root, read)
        captured = {}
        for row in plan["files"]:
            raw = read_bounded_bytes(root / row["path"], root, limit=64 * 1024)
            if hashlib.sha256(raw).hexdigest() != row["sha256"]:
                raise GitCommitRefused("Selected source changed before object creation.")
            captured[row["path"]] = raw
        if stop is not None and stop():
            raise GitCommitRefused("Canceled before Git object creation.")
        executable = shutil.which("git")
        if not executable:
            raise GitCommitRefused("Git unavailable.")
        executable = str(Path(executable).resolve(strict=True))
    except GitCommitRefused:
        raise
    except (GitError, OSError, UnicodeError, ValueError, RuntimeError, TypeError):
        raise GitCommitRefused("Commit preflight refused; refresh workspace and plan.") from None

    with tempfile.TemporaryDirectory(prefix="chpok-commit-") as temporary:
        private = Path(temporary)
        hooks = private / "empty-hooks"
        hooks.mkdir()
        _, _, author, email = _GIT_COMMIT_CONFIG
        env = {key: value for key, value in os.environ.items()
               if key.upper() in {"PATH", "SYSTEMROOT", "WINDIR", "SYSTEMDRIVE", "LANG", "LC_ALL"}}
        env.update(HOME=temporary, USERPROFILE=temporary, TEMP=temporary, TMP=temporary,
                   TMPDIR=temporary, GIT_INDEX_FILE=str(private / "index"),
                   GIT_NO_LAZY_FETCH="1", GIT_ALLOW_PROTOCOL="", GIT_TERMINAL_PROMPT="0",
                   GIT_OPTIONAL_LOCKS="0", GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull,
                   GIT_AUTHOR_NAME=author, GIT_AUTHOR_EMAIL=email,
                   GIT_COMMITTER_NAME=author, GIT_COMMITTER_EMAIL=email)
        def run(*args, payload=None):
            if stop is not None and stop():
                raise GitError("Git candidate interrupted; no branch was moved by this tool.")
            try:
                result = subprocess.run([executable, "--no-replace-objects", "--literal-pathspecs",
                    "-c", "core.hooksPath=" + str(hooks), "-c", "core.fsmonitor=false",
                    "-c", "core.splitIndex=false", "-c", "core.sparseCheckout=false",
                    "-c", "commit.gpgSign=false", *args],
                    cwd=str(root), env=env, input=payload, capture_output=True,
                    timeout=LOCAL_TIMEOUT, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
            except (OSError, subprocess.TimeoutExpired):
                raise GitError("Git candidate operation interrupted; inspect before retry.") from None
            if result.returncode != 0:
                raise GitError("Git candidate plumbing failed; inspect before retry.")
            return result.stdout
        run("read-tree", expected_head)
        index_rows = []
        for row in plan["files"]:
            oid = run("hash-object", "-w", "--stdin", "--no-filters",
                      payload=captured[row["path"]]).decode("ascii").strip()
            if oid != row["candidate_blob"]:
                raise GitError("Created blob differs from planned bytes.")
            index_rows.append((row["mode"] + " " + oid + "\t" + row["path"]).encode("utf-8") + b"\0")
        run("update-index", "-z", "--index-info", payload=b"".join(index_rows))
        tree = run("write-tree").decode("ascii").strip()
        if not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", tree):
            raise GitError("Invalid candidate tree.")
        commit = run("commit-tree", tree, "-p", expected_head, "--no-gpg-sign", "-F", "-",
                     payload=body).decode("ascii").strip()
        details = _verify_commit_object(_local_object_reader(root), plan, commit, body)
        if details["git_tree"] != tree:
            raise GitError("Candidate tree readback mismatch.")
        # This checks that current branch, real index and selected file
        # revisions still satisfy the original plan after object creation.
        _candidate_plan(root, branch, expected_head, files, plan_sha256)
        if stop is not None and stop():
            raise GitError("Git candidate interrupted after object creation; no branch moved.")
        return details


def _publish_paths():
    from .permissions import protected_repository_path
    raw = _GITHUB_PUBLISH_CONFIG[3]
    paths = raw.split(";") if raw else []
    if not 1 <= len(paths) <= 64 or len(raw) > 8192:
        return ()
    for path in paths:
        parts = path.rstrip("/").split("/")
        if (not path or path.startswith("/") or "\\" in path or ":" in path
                or any(not part or part.startswith(".") or part.rstrip(" .") != part
                       or re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_. -]*", part) is None for part in parts)
                or protected_repository_path(path)):
            return ()
    return tuple(paths)


def github_publish_available(folder, branch=None, token=None) -> bool:
    root, repo, approved_branch, _ = _GITHUB_PUBLISH_CONFIG
    try:
        return bool(root and _REPO_NAME.fullmatch(repo) and repo.split("/")[1] not in {".", ".."}
                    and approved_branch.startswith("refs/heads/")
                    and re.fullmatch(r"refs/heads/[A-Za-z0-9_][A-Za-z0-9_./-]{0,199}", approved_branch)
                    and ".." not in approved_branch
                    and all(part and not part.startswith(".") and not part.endswith((".", ".lock"))
                            for part in approved_branch.split("/"))
                    and (branch is None or branch == approved_branch)
                    and _publish_paths()
                    and Path(root).resolve(strict=True) == Path(folder).resolve(strict=True)
                    and (token is None or type(token) is str and len(token) <= 512
                         and re.fullmatch(r"github_pat_[A-Za-z0-9_]{20,}", token)))
    except (OSError, RuntimeError, TypeError, ValueError):
        return False


_GITHUB_COMMIT_FIELDS = "oid tree { oid } parents(first: 2) { totalCount nodes { oid } }"
_GITHUB_BRANCH_QUERY = """query CandidateBranch($owner:String!,$repo:String!,$ref:String!) {
 repository(owner:$owner,name:$repo) { nameWithOwner ref(qualifiedName:$ref) {
 name prefix target { ... on Commit { """ + _GITHUB_COMMIT_FIELDS + """ } } } } }"""
_GITHUB_COMMIT_MUTATION = """mutation PublishCandidate($input:CreateCommitOnBranchInput!) {
 createCommitOnBranch(input:$input) { clientMutationId commit { """ + _GITHUB_COMMIT_FIELDS + """
 } ref { name prefix repository { nameWithOwner } target { oid } } } }"""


def _github_graphql(document, variables, token):
    """Only fixed, host-owned documents; never send a model-supplied query."""
    import json
    import urllib.request
    if document not in (_GITHUB_BRANCH_QUERY, _GITHUB_COMMIT_MUTATION):
        raise GitError("Unsupported GitHub operation.")
    if (type(token) is not str or len(token) > 512
            or re.fullmatch(r"github_pat_[A-Za-z0-9_]{20,}", token) is None):
        raise GitError("GitHub publication requires a configured fine-grained credential.")
    class NoRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, req, fp, code, msg, headers, newurl):
            return None
    payload = json.dumps({"query": document, "variables": variables}, ensure_ascii=True).encode("ascii")
    if len(payload) > 512 * 1024:
        raise GitError("GitHub request exceeds budget.")
    request = urllib.request.Request("https://api.github.com/graphql", data=payload, method="POST",
        headers={"Authorization": "Bearer " + token, "Content-Type": "application/json",
                 "Accept": "application/json", "User-Agent": "BlackChpokIDE"})
    try:
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
        with opener.open(request, timeout=25) as response:
            raw = response.read(512 * 1024 + 1)
        if len(raw) > 512 * 1024:
            raise ValueError("response budget")
        response = json.loads(raw)
        if type(response) is not dict or response.get("errors") or type(response.get("data")) is not dict:
            raise ValueError("invalid GraphQL response")
        return response["data"]
    except (OSError, ValueError, RecursionError):
        # Never log the response, request body, URL parameters or credential.
        raise GitError("GitHub operation unavailable or outcome unconfirmed.") from None


def _github_branch_target(data, repo, branch):
    try:
        repository = data["repository"]
        ref = repository["ref"]
        target = ref["target"]
        if (repository["nameWithOwner"].casefold() != repo.casefold()
                or ref["prefix"] != "refs/heads/" or ref["name"] != branch[11:]
                or not _GITHUB_SHA.fullmatch(target["oid"])):
            raise ValueError("identity")
        return target
    except (KeyError, TypeError, AttributeError, ValueError):
        raise GitError("GitHub branch identity could not be verified.") from None


def _verify_remote_commit(target, expected_head, expected_tree, commit=None):
    try:
        oid = target["oid"]
        parents = target["parents"]
        if (not _GITHUB_SHA.fullmatch(oid) or oid == expected_head
                or (commit is not None and oid != commit)
                or target["tree"]["oid"] != expected_tree
                or type(parents["totalCount"]) is not int or parents["totalCount"] != 1
                or parents["nodes"] != [{"oid": expected_head}]):
            raise ValueError("postcondition")
        return oid
    except (KeyError, TypeError, AttributeError, ValueError):
        raise GitError("GitHub commit postcondition could not be verified.") from None


def publish_selected_candidate(folder, branch, expected_head, files, plan_sha256, message,
                               commit, *, token, base_revisions=None, stop=None):
    """Append exact selected bytes with GitHub's server-side expectedHeadOid CAS.

    No local ref/index changes, force push, branch creation, deletions, shell,
    hooks, or automatic retries. A lost mutation response is uncertain.
    """
    import base64
    import hashlib
    if type(token) is not str or not github_publish_available(folder, branch, token):
        raise GitCommitRefused("No exact GitHub publication grant or fine-grained credential.")
    if stop is not None and not callable(stop):
        raise GitCommitRefused("Invalid cancellation callback.")
    try:
        root = Path(folder).resolve(strict=True)
        if type(expected_head) is not str or not _GITHUB_SHA.fullmatch(expected_head):
            raise GitCommitRefused("GitHub publication requires a SHA-1 base commit.")
        _, repo, _, _ = _GITHUB_PUBLISH_CONFIG
        plan = _candidate_plan(root, branch, expected_head, files, plan_sha256)
        read = _local_object_reader(root)
        origin = read("config", "--local", "--no-includes", "--get-all", "remote.origin.url").decode("utf-8", "strict").strip()
        origins = {"https://github.com/" + repo, "git@github.com:" + repo,
                   "ssh://git@github.com/" + repo}
        if origin.casefold() not in {url.casefold() + suffix for url in origins for suffix in ("", ".git")}:
            raise GitCommitRefused("Exact approved GitHub origin mismatch.")
        candidate = _verify_commit_object(read, plan, commit, _candidate_message(message))
        approved_paths = _publish_paths()
        if (type(base_revisions) is not dict
                or set(base_revisions) != {row["path"] for row in plan["files"]}):
            raise GitCommitRefused("Missing host-observed task preimages.")
        additions = []
        for row in plan["files"]:
            path = row["path"]
            if (row["mode"] != "100644" or any(part.startswith(".") for part in path.split("/"))
                    or not any(path.startswith(entry) if entry.endswith("/") else path == entry
                               for entry in approved_paths)):
                raise GitCommitRefused("Candidate contains a path or mode outside publication grant.")
            before_size = read("cat-file", "-s", row["base_blob"]).strip()
            if not before_size.isdigit() or len(before_size) > 5 or int(before_size) > 65536:
                raise GitCommitRefused("Base blob exceeds verified preimage budget.")
            before = read("cat-file", "blob", row["base_blob"])
            if (len(before) != int(before_size)
                    or hashlib.sha256(before).hexdigest() != base_revisions[path]):
                raise GitCommitRefused("Task began on dirty source or its preimage is unavailable; no publication.")
            raw = read("cat-file", "blob", row["candidate_blob"])
            if len(raw) != row["size"] or hashlib.sha256(raw).hexdigest() != row["sha256"]:
                raise GitCommitRefused("Candidate bytes could not be verified.")
            additions.append({"path": path, "contents": base64.b64encode(raw).decode("ascii")})
        owner, repository = repo.split("/")
        variables = {"owner": owner, "repo": repository, "ref": branch}
        current = _github_branch_target(_github_graphql(_GITHUB_BRANCH_QUERY, variables, token), repo, branch)
        if current["oid"] != expected_head:
            raise GitCommitRefused("Remote HEAD changed; no publication attempted.")
        if stop is not None and stop():
            raise GitCommitRefused("Canceled before GitHub mutation.")
        _candidate_plan(root, branch, expected_head, files, plan_sha256)
        if stop is not None and stop():
            raise GitCommitRefused("Canceled before GitHub mutation.")
    except GitCommitRefused:
        raise
    except (GitError, OSError, UnicodeError, ValueError, RuntimeError, TypeError):
        raise GitCommitRefused("GitHub publication preflight refused.") from None

    mutation_id = hashlib.sha256((plan_sha256 + commit).encode("ascii")).hexdigest()
    data = _github_graphql(_GITHUB_COMMIT_MUTATION, {"input": {
        "branch": {"repositoryNameWithOwner": repo, "refName": branch},
        "expectedHeadOid": expected_head, "clientMutationId": mutation_id,
        "message": {"headline": message}, "fileChanges": {"additions": additions}}}, token)
    try:
        result = data["createCommitOnBranch"]
        remote = _verify_remote_commit(result["commit"], expected_head, candidate["git_tree"])
        ref = result["ref"]
        if (result["clientMutationId"] != mutation_id or ref["prefix"] != "refs/heads/"
                or ref["name"] != branch[11:] or ref["repository"]["nameWithOwner"].casefold() != repo.casefold()
                or ref["target"]["oid"] != remote):
            raise ValueError("mutation identity")
        # Even if canceled after dispatch, reconcile the effect before
        # returning. Never turn cancellation into a claim of no side effect.
        current = _github_branch_target(_github_graphql(_GITHUB_BRANCH_QUERY, variables, token), repo, branch)
        _verify_remote_commit(current, expected_head, candidate["git_tree"], remote)
    except (KeyError, TypeError, AttributeError, ValueError):
        raise GitError("GitHub publication outcome unconfirmed; review before retry.") from None
    return {"git_remote_commit": remote, "git_tree": candidate["git_tree"], "git_parent": expected_head,
            "git_plan_sha256": plan_sha256, "git_publication_verified": True}


def is_clean_enough(folder: Path | str) -> tuple[bool, str]:
    """Чи можна публікувати: репозиторій є, origin є, секретів немає."""
    current = state(folder)
    if not current.ok:
        return False, current.message or "не git-репозиторій"
    if not current.remote:
        return False, ("origin не налаштовано — додай адресу GitHub, "
                       "напр. git remote add origin https://github.com/…")
    found = current.has_secrets()
    if found:
        return False, ("серед змін є файли з секретами: " + ", ".join(found)
                       + " — їх не можна відправляти на GitHub")
    if not current.branch:
        return False, "не вдалось визначити поточну гілку"
    return True, current.describe()


def default_message(changed: Sequence[str]) -> str:
    """Повідомлення коміту, яке описує ЗМІНУ, а не «оновлення»."""
    items = [name for name in changed if name]
    if not items:
        return "оновлення з BlackChpok IDE"
    if len(items) == 1:
        return f"оновлено {items[0]} (BlackChpok IDE)"
    head = ", ".join(items[:3])
    tail = f" та ще {len(items) - 3}" if len(items) > 3 else ""
    return f"оновлено {head}{tail} (BlackChpok IDE)"


def _askpass_env(token: str) -> tuple[dict[str, str], Path | None]:
    """Оточення, яке віддає токен git БЕЗ появи в командному рядку.

    Навіщо так. ``git push https://user:TOKEN@…`` видно іншим процесам
    через список аргументів, а ``git remote set-url`` ще й записує токен у
    ``.git/config`` назавжди. ``GIT_ASKPASS`` розв'язує обидві проблеми:
    токен лежить у тимчасовому файлі, а git питає його сам.
    """
    if not token:
        return {}, None
    if os.name == "nt":
        script = "@echo off\r\necho %BLACKCHPOK_GIT_TOKEN%\r\n"
        suffix = ".bat"
    else:
        script = "#!/bin/sh\nprintf '%s\\n' \"$BLACKCHPOK_GIT_TOKEN\"\n"
        suffix = ".sh"
    handle, name = tempfile.mkstemp(prefix="blackchpok-askpass-", suffix=suffix)
    path = Path(name)
    try:
        with os.fdopen(handle, "w", encoding="utf-8", newline="") as stream:
            stream.write(script)
        if os.name != "nt":
            path.chmod(0o700)
    except OSError:
        try:
            path.unlink()
        except OSError:
            pass
        return {}, None
    return ({"GIT_ASKPASS": str(path),
             "BLACKCHPOK_GIT_TOKEN": token,
             "GIT_TERMINAL_PROMPT": "0"}), path


def _drop_askpass(path: Path | None) -> None:
    if path is None:
        return
    try:
        path.unlink()
    except OSError:
        LOG.debug("Тимчасовий askpass не видалено: %s", path, exc_info=True)


@dataclass
class PublishResult:
    """Що сталося під час публікації."""

    ok: bool = False
    committed: bool = False
    pushed: bool = False
    message: str = ""
    commit: str = ""
    remote: str = ""
    branch: str = ""


def publish(
    folder: Path | str,
    *,
    message: str = "",
    token: str = "",
    timeout: float = REMOTE_TIMEOUT,
) -> PublishResult:
    """Закомітити зміни й відправити їх на ``origin``.

    Викликати ЛИШЕ після згоди користувача: ``push`` незворотний.

    Повертає :class:`PublishResult` — з чесною причиною, якщо щось не так.
    """
    if not git_available():
        return PublishResult(message="Git не встановлено на цій машині")
    ready, reason = is_clean_enough(folder)
    if not ready:
        return PublishResult(message=reason)
    current = state(folder)
    root = Path(current.root)
    result = PublishResult(remote=current.remote, branch=current.branch)

    if not current.changed:
        # Комітити нічого — але відправити вже закомічене все одно може бути
        # потрібно (локальні коміти без push).
        result.message = "змін для коміту немає"
    else:
        # Спершу ховаємо те, що створила сама IDE: інакше ``git add -A``
        # докомітить ``.agents/`` до чужого репозиторію.
        exclude_tool_dirs(root)
        code, out, err = _run(["add", "-A"], cwd=root)
        if code != 0:
            return PublishResult(message="git add не вдався: "
                                         + redact((err or out).strip())[:400])
        text = (message or "").strip() or default_message(current.changed)
        code, out, err = _run(["commit", "-m", text], cwd=root)
        if code != 0:
            body = redact((err or out).strip())
            # «nothing to commit» — не помилка, а стан.
            if "nothing to commit" in body.lower():
                result.message = "змін для коміту немає"
            else:
                return PublishResult(
                    message="git commit не вдався: " + body[:400],
                    remote=current.remote, branch=current.branch)
        else:
            result.committed = True
        code, sha, _err = _run(["rev-parse", "--short", "HEAD"], cwd=root)
        if code == 0:
            result.commit = sha.strip()

    env, askpass = _askpass_env(token)
    try:
        code, out, err = _run(["push", "origin", current.branch],
                              cwd=root, timeout=timeout, env=env)
    finally:
        _drop_askpass(askpass)
    if code != 0:
        body = redact((err or out).strip())
        hint = _push_hint(body)
        return PublishResult(
            ok=False, committed=result.committed, pushed=False,
            message=(f"git push не вдався: {body[:400]}" + (f"\n{hint}" if hint else "")),
            commit=result.commit, remote=current.remote, branch=current.branch)

    result.ok = True
    result.pushed = True
    parts = []
    if result.committed:
        parts.append(f"закомічено {result.commit or 'зміни'}")
    else:
        # Коміту немає — це важлива частина підсумку: інакше людина читає
        # «відправлено» й думає, що поїхали ЇЇ зміни, хоч їх не було.
        parts.append("нових змін для коміту не було")
    parts.append(f"відправлено на {current.remote or 'origin'} "
                 f"({current.branch})")
    result.message = ", ".join(parts)
    LOG.info("Git-публікація: %s → %s (%s)", root, current.remote,
             result.commit or "без нового коміту")
    return result


def _push_hint(body: str) -> str:
    """Підказка під конкретну причину збою push (а не «спробуй ще раз»)."""
    low = (body or "").lower()
    if "authentication failed" in low or "could not read username" in low \
            or "403" in low or "permission denied" in low:
        return ("GitHub не прийняв вхід. Збережи токен у Налаштуваннях → "
                "Git (потрібен доступ «repo»), або увійди через "
                "Git Credential Manager.")
    if "rejected" in low and "fetch first" in low:
        return ("Віддалена гілка пішла вперед. Спершу отримай зміни "
                "(git pull), потім відправляй.")
    if "remote origin already exists" in low:
        return "Origin уже налаштований — зміни його адресу за потреби."
    if "repository not found" in low:
        return ("GitHub не бачить репозиторій: перевір адресу origin і права "
                "токена на цей репозиторій.")
    if "no configured push destination" in low:
        return "Додай адресу: git remote add origin https://github.com/…"
    return ""


__all__ = [
    "GitError",
    "LOCAL_TIMEOUT",
    "REMOTE_TIMEOUT",
    "PublishResult",
    "RepoState",
    "TOOL_OWNED_DIRS",
    "default_message",
    "exclude_tool_dirs",
    "git_available",
    "is_clean_enough",
    "looks_like_secret",
    "publish",
    "redact",
    "repo_root",
    "state",
    "tool_owned",
]


def ensure_folder_git(folder: Path | str) -> Path:
    """BlackChpok IDE 3.0.0."""
    root = Path(folder).resolve()
    root.mkdir(parents=True, exist_ok=True)
    if not (root / ".git").exists():
        _run(["init", "-b", "main"], cwd=root)
        exclude_tool_dirs(root)
    return root


def has_meaningful_changes(folder: Path | str, min_lines: int = 15) -> tuple[bool, int, list[str]]:
    """BlackChpok IDE 3.0.0."""
    root = Path(folder).resolve()
    if not (root / ".git").exists():
        return False, 0, []
    ignored_ext = (".log", ".tmp", ".pyc", ".pyo", ".cache")
    try:
        st_res = _run(["status", "--porcelain"], cwd=root)
        raw_lines = [ln for ln in (st_res.stdout or "").splitlines() if len(ln) > 3]
        files = [ln[3:].strip().strip('"') for ln in raw_lines]
        files = [f for f in files if f and not any(f.lower().endswith(x) for x in ignored_ext)]
    except Exception:
        return False, 0, []
    if not files:
        return False, 0, []
    changed_lines = 0
    try:
        res = _run(["diff", "--numstat"], cwd=root)
        for ln in (res.stdout or "").splitlines():
            parts = ln.split("\t")
            if len(parts) >= 2 and parts[0].isdigit() and parts[1].isdigit():
                changed_lines += int(parts[0]) + int(parts[1])
    except Exception:
        pass
    untracked_bonus = sum(20 for f in files if not (root / f).is_dir())
    total_weight = max(changed_lines, untracked_bonus if len(files) >= 1 else 0)
    return (total_weight >= min_lines or len(files) >= 2), total_weight, files


def smart_auto_sync(folder: Path | str, token: str = "", min_lines: int = 15) -> tuple[bool, str]:
    """BlackChpok IDE 3.0.0."""
    root = Path(folder).resolve()
    ok, weight, files = has_meaningful_changes(root, min_lines=min_lines)
    if not ok:
        return False, f"......?? ...? ...?? ({weight} ......)  ......? ...?."
    st = state(root)
    if not st.remote_url:
        return False, "... ...? ...?? ?? ?? .........? .........? .........?? GitHub."
    msg = default_message(files)
    pub = publish(root, message=msg, token=token)
    return pub.ok, pub.summary

_ASKED_GH_FOLDERS: set[str] = set()


def prompt_create_and_publish_github(folder: Path | str, token: str = "", suggested_name: str = "") -> tuple[bool, str]:
    """Ask user to confirm repository name and publish on GitHub when project has meaningful code."""
    root = Path(folder).resolve()
    key = str(root).lower()
    if key in _ASKED_GH_FOLDERS:
        return False, "Already prompted for this folder."
    ok_meaningful, lines_cnt, _ = has_meaningful_changes(root, min_lines=25)
    if not ok_meaningful:
        return False, f"Not enough meaningful lines ({lines_cnt}) yet."
    st = state(root)
    if st.remote_url:
        return smart_auto_sync(root, token=token)
    tok = str(token or "").strip()
    if not tok:
        return False, "GitHub account not linked."
    _ASKED_GH_FOLDERS.add(key)

    import re as _re_gh, json as _j_gh, urllib.request as _u_gh
    base_slug = _re_gh.sub(r"[^a-zA-Z0-9._-]+", "-", (suggested_name or root.name or "blackchpok-project")).strip("-").lower()
    if not base_slug or base_slug in ("tests", "blackchpokprojects", "project"):
        base_slug = "smart-project-2026"

    repo_name = base_slug
    try:
        import tkinter as _tk_gh
        from tkinter import simpledialog as _sd_gh
        if getattr(_tk_gh, "_default_root", None) is not None:
            ans = _sd_gh.askstring(
                "GitHub",
                f"Project ready ({lines_cnt} lines). Confirm GitHub repository name to create and publish:",
                initialvalue=base_slug,
                parent=_tk_gh._default_root,
            )
            if not ans or not ans.strip():
                return False, "Cancelled by user."
            repo_name = _re_gh.sub(r"[^a-zA-Z0-9._-]+", "-", ans.strip()).strip("-")
    except Exception:
        pass

    try:
        req_body = _j_gh.dumps({"name": repo_name, "private": False, "auto_init": False}).encode("utf-8")
        req = _u_gh.Request(
            "https://api.github.com/user/repos",
            data=req_body,
            headers={
                "Authorization": f"token {tok}",
                "Accept": "application/vnd.github+json",
                "Content-Type": "application/json",
                "User-Agent": "BlackChpokIDE",
            },
        )
        with _u_gh.urlopen(req, timeout=12) as resp:
            created = _j_gh.loads(resp.read().decode("utf-8"))
        clone_url = str(created.get("clone_url") or "")
        if clone_url:
            ensure_folder_git(root)
            _run(["git", "remote", "add", "origin", clone_url], cwd=root)
            return publish(root, token=tok, message=f"feat: initial release of {repo_name}")
    except Exception as exc:
        return False, f"GitHub create failed: {exc}"
    return False, "Could not obtain repository URL."


_CODE_EXTS = {".py", ".js", ".ts", ".tsx", ".jsx", ".html", ".css", ".cpp", ".c", ".h", ".rs", ".go", ".java", ".cs", ".php", ".rb"}

def assess_project_maturity(folder: Path | str, *, min_files: int = 2, min_lines: int = 60) -> tuple[bool, int, int]:
    """Return (ready_for_git, code_files_count, meaningful_lines_count) for a new project without .git."""
    root = Path(folder).resolve()
    if not root.is_dir() or (root / ".git").exists():
        return False, 0, 0
    ide_root = Path(__file__).resolve().parent.parent
    if root == Path.home().resolve() or root == root.anchor or root == ide_root or root in ide_root.parents:
        return False, 0, 0
    files_cnt, lines_cnt = 0, 0
    skip_dirs = {".venv", "venv", "node_modules", "__pycache__", ".git", ".mcp_rag", ".blackchpok_rag", "userdata"}
    for cur, dirs, files in os.walk(root):
        dirs[:] = [d for d in dirs if d not in skip_dirs and not d.startswith(".")]
        for fn in files:
            fp = Path(cur) / fn
            if fp.suffix.lower() not in _CODE_EXTS:
                continue
            try:
                raw = fp.read_text("utf-8", errors="ignore").splitlines()
                meaningful = [ln for ln in raw if ln.strip() and not ln.strip().startswith(("#", "//", "/*", "*"))]
                if len(meaningful) >= 8:
                    files_cnt += 1
                    lines_cnt += len(meaningful)
            except OSError:
                continue
        if files_cnt >= 12:
            break
    return (files_cnt >= min_files and lines_cnt >= min_lines), files_cnt, lines_cnt

def was_git_prompted(folder: Path | str) -> bool:
    key = os.path.normcase(str(Path(folder).resolve()))
    if key in _ASKED_GH_FOLDERS:
        return True
    store = Path(__file__).resolve().parent.parent / "userdata" / "git_prompted.json"
    try:
        if store.is_file():
            items = json.loads(store.read_text("utf-8"))
            if isinstance(items, list) and key in {os.path.normcase(str(x)) for x in items}:
                _ASKED_GH_FOLDERS.add(key)
                return True
    except Exception:
        pass
    return False

def mark_git_prompted(folder: Path | str) -> None:
    key = os.path.normcase(str(Path(folder).resolve()))
    _ASKED_GH_FOLDERS.add(key)
    store = Path(__file__).resolve().parent.parent / "userdata" / "git_prompted.json"
    try:
        store.parent.mkdir(parents=True, exist_ok=True)
        existing = json.loads(store.read_text("utf-8")) if store.is_file() else []
        if not isinstance(existing, list):
            existing = []
        if key not in {os.path.normcase(str(x)) for x in existing}:
            existing.append(key)
            store.write_text(json.dumps(existing[-100:], indent=2), "utf-8")
    except Exception:
        pass
