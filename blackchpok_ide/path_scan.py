# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-02/06 single-pass path mentions with exact offsets, preserve absolute paths and trailing punctuation.
"""Лінійний пошук згадок файлів у тексті користувача.

Навіщо окремий модуль. Раніше і ``task_plan``, і ``tool_router`` шукали
шляхи регуляркою ``((?:[\\w.\\-]+[\\\\/])*[\\w.\\-]+\\.(?:py|js|…))``.
На короткій фразі це непомітно, але рушій regex пробує КОЖНУ стартову
позицію, і кожна невдала спроба сканує решту рядка. На вставленому тексті
без шляху це квадратичне зростання — заміряно:

| символів | час старої регулярки |
|---|---|
| 1 000 | 13 мс |
| 4 000 | 224 мс |
| 8 000 | 896 мс |
| 20 000 | 5 136 мс |
| 50 000 | 32 453 мс |

Інтерфейс на такому вводі просто зависав на десятки секунд.

Тут той самий пошук, але за один прохід: беремо фрагменти «словесних»
символів і перевіряємо, чи фрагмент закінчується відомим розширенням.
Слово з розширенням не може містити ані пробілу, ані дужки, тож межа
слова — це і є межа імені файлу. Час лінійний.

Публічний API:

* :func:`find_paths` — усі згадки (з підтеками, лапки й дужки обрізаються);
* :func:`first_path` — перша згадка або порожній рядок.
"""

from __future__ import annotations

import re

#: Розширення, які ми вважаємо «файлом проєкту».
EXTENSIONS: tuple[str, ...] = (
    "py", "pyi", "js", "ts", "tsx", "jsx", "json", "md", "txt", "html", "css",
    "yml", "yaml", "toml", "ini", "sql", "ps1", "bat", "cmd", "cfg", "cpp", "c",
    "h", "go", "rs", "java", "cs",
)

#: Один «шматок шляху»: літери (разом з кирилицею), цифри, ``_``, ``.``, ``-``.
#: Провідна крапка теж належить сегменту: без неї ``./main.py`` втрачало
#: крапку й перетворювалось на ``/main.py``.
_TOKEN_RE = re.compile(r"[.\w\-]+", re.UNICODE)

#: Той самий набір як множина — для ручного сканування назад.
_SEGMENT_CHARS = frozenset(
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_.-"
    "абвгґдеєжзиіїйклмнопрстуфхцчшщьюяАБВГҐДЕЄЖЗИІЇЙКЛМНОПРСТУФХЦЧШЩЬЮЯ"
    "øæåéèêëñçßäöüÄÖÜІіЇїЄєҐґ"
)

#: Суфікс, за яким визначаємо «це файл» (нижній регістр, з крапкою).
_SUFFIXES = frozenset("." + ext for ext in EXTENSIONS)

#: Файли проєкту БЕЗ розширення. Люди кажуть «додай у README розділ», і
#: без цього переліку шлях не знаходився зовсім — роутер не давав підказки,
#: і агент відповідав словами замість правки. Порівнюємо в нижньому регістрі.
_BARE_NAMES = frozenset({
    "readme", "license", "licence", "changelog", "makefile", "dockerfile",
    "procfile", "gemfile", "rakefile", "vagrantfile", "jenkinsfile",
    "requirements", "pipfile", "todo", "authors", "contributing", "notice",
    ".gitignore", ".gitattributes", ".dockerignore", ".editorconfig",
    ".env", ".flake8", ".pylintrc", ".npmrc", ".nvmrc", ".prettierrc",
})

#: Обгортки, які людина ставить навколо шляху в тексті.
_LEAD = " \t\n\r\"'«`([{<"
_TAIL = " \t\n\r\"'»`)]}>.,;:!?"


def _is_file_token(token: str) -> bool:
    """Чи це останній сегмент шляху з відомим розширенням."""
    if not token:
        return False
    # README, Makefile, Dockerfile — файли без розширення.
    if token.lower() in _BARE_NAMES:
        return True
    dot = token.rfind(".")
    if dot <= 0 or dot == len(token) - 1:
        return False
    stem = token[:dot]
    # У стовпці «calc.py додай» розширення немає — там пробіл усередині
    # токена неможливий, але перевіримо ще й на порожній корінь.
    return bool(stem) and token[dot:].lower() in _SUFFIXES


# Consume an entire unquoted path in one pass. A file-looking directory
# must not be emitted as a separate file, nor an absolute path as relative.
_PATH_RE = re.compile(r"(?:[A-Za-z]:)?[\\/]*(?:[.\w-]+[\\/]+)*[.\w-]+", re.UNICODE)
MAX_MENTION_LENGTH = 4096


def _iter_matches(text):
    if not isinstance(text,str):
        return
    seen=set()
    for match in _PATH_RE.finditer(text):
        raw=match.group(0)
        if len(raw)>MAX_MENTION_LENGTH:
            continue
        # URI paths are not local workspace suggestions.
        if match.start() and text[match.start()-1]==":":
            continue
        if match.end()<len(text) and text[match.end()] in "\\/":
            continue
        clean=raw.rstrip(_TAIL)
        if not clean or not _is_file_token(re.split(r"[\\/]",clean)[-1]):
            continue
        path=clean.replace("\\","/")
        if path in seen:
            continue
        seen.add(path)
        yield match.start(),match.start()+len(clean),path


def find_paths(text: str) -> list[str]:
    """File mentions in appearance order; never an access authorization."""
    return [path for _,_,path in _iter_matches(text)]


def first_path(text: str) -> str:
    return next((path for _,_,path in _iter_matches(text)), "")


def find_path_matches(text: str) -> list[tuple[int,int,str]]:
    return list(_iter_matches(text))


__all__ = ["EXTENSIONS", "find_paths", "find_path_matches", "first_path"]
