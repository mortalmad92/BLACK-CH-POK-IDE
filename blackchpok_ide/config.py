# CHPOK-STABLE-REVIEW: 2026-12-14 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-03/05 SEC-01 QA-01 managed endpoint identity, numeric parsing and MCP settings admission.
# Remaining: legacy migrations, profile storage, atomic settings and runtime acceptance.
"""Конфігурація BlackChpok IDE: шляхи, налаштування, журналювання.

Модуль не залежить від tkinter, тому його можна використовувати у тестах
і в консольних перевірках (`python main.py --selftest`).
"""

from __future__ import annotations

import json
import logging
import math
import os
import sys
import threading
import tempfile
from dataclasses import dataclass, field, fields, asdict
from logging.handlers import RotatingFileHandler
from pathlib import Path
from typing import Any, Optional
from urllib.parse import urlsplit

from . import secrets, durable_io

APP_NAME = "BlackChpok IDE"
APP_SLUG = "BlackChpokIDE"
APP_VERSION = "3.1.0"
ORGANISATION = "BlackChpok AI"

LOG = logging.getLogger("blackchpok")


# ─────────────────────────────────────────────────────────────────────────────
# Шляхи
# ─────────────────────────────────────────────────────────────────────────────

def is_frozen() -> bool:
    """True, якщо код працює зібраним у .exe (PyInstaller)."""
    return bool(getattr(sys, "frozen", False))


def resource_dir() -> Path:
    """Тека з ресурсами (іконки). У .exe це тимчасова тека _MEIPASS."""
    if is_frozen():
        return Path(getattr(sys, "_MEIPASS", Path(sys.executable).parent))
    return Path(__file__).resolve().parent.parent


def app_data_dir() -> Path:
    """Тека налаштувань і журналів користувача.

    Порядок: змінна BLACKCHPOK_HOME → %APPDATA% → домашня тека → тимчасова.
    Якщо жодна не доступна, повертається тека поруч із програмою.
    """
    override = os.environ.get("BLACKCHPOK_HOME", "").strip()
    candidates: list[Path] = []
    if override:
        candidates.append(Path(override))
    appdata = os.environ.get("APPDATA") or os.environ.get("XDG_CONFIG_HOME")
    if appdata:
        candidates.append(Path(appdata) / APP_SLUG)
    candidates.append(Path.home() / f".{APP_SLUG.lower()}")
    tmp = os.environ.get("TEMP") or os.environ.get("TMP") or tempfile.gettempdir()
    if tmp:
        candidates.append(Path(tmp) / APP_SLUG)
    if is_frozen():
        candidates.append(Path(sys.executable).resolve().parent / "userdata")
    candidates.append(resource_dir() / "userdata")
    for target in candidates:
        try:
            target.mkdir(parents=True, exist_ok=True)
            # Each process owns its probe; a shared filename can race on
            # Windows or accidentally follow a pre-existing symlink.
            with tempfile.NamedTemporaryFile(dir=target, prefix=".write-test-") as probe:
                probe.write(b"ok")
                probe.flush()
            return target
        except OSError:
            continue
    return resource_dir()


def shared_memory_dir() -> Path:
    """Keep portable chat memory in the selected profile when one is explicit."""
    override = os.environ.get("BLACKCHPOK_HOME", "").strip()
    return Path(override).resolve() if override else resource_dir() / "userdata"


def data_roots() -> list[Path]:
    """Усі теки, де можуть лежати моделі й рушій.

    Порядок важливий: спершу основна тека програми, далі «переносна» тека
    ``userdata`` поруч із кодом. Так зібрана програма бачить власні
    завантажені моделі, навіть якщо вони лежать у ``userdata`` (портативна
    збірка), а не в ``%APPDATA%``.
    """
    roots: list[Path] = []
    for candidate in (app_data_dir(), resource_dir() / "userdata", resource_dir()):
        try:
            resolved = candidate.resolve()
        except OSError:
            continue
        if resolved not in roots:
            roots.append(resolved)
    return roots


def find_data_dir(name: str, *, marker: str = "") -> Path:
    """Перша тека ``name`` з усіх ``data_roots``, де вже щось є.

    ``marker`` — ім'я файлу-ознаки (напр. ``llama-server.exe``). Якщо ознаку
    знайдено, повертається ця тека одразу; інакше — основна тека застосунку
    (її й наповнюватиме завантажувач).
    """
    for root in data_roots():
        folder = root / name
        if marker:
            if (folder / marker).exists():
                return folder
            try:
                if folder.is_dir() and any(folder.iterdir()):
                    return folder
            except OSError:
                pass
        elif folder.is_dir():
            try:
                if any(folder.iterdir()):
                    return folder
            except OSError:
                continue
    return app_data_dir() / name


def settings_path() -> Path:
    return app_data_dir() / "settings.json"


def session_path() -> Path:
    return app_data_dir() / "session.json"


#: Порти, на яких IDE піднімає ВЛАСНИЙ керований ``llama-server``.
#: Саме їх вважаємо «нашими»: якщо адреса вказує сюди, а рушій увімкнено —
#: це залишок від старого режиму, і його треба виправити.
MANAGED_PORTS = (8080, 8081, 8082, 8083, 8084)


def _points_at_managed_server(url: str, engine: "EngineSettings") -> bool:
    """Чи адреса веде на КЕРОВАНИЙ сервер IDE, а не на чужий сервіс.

    Навіщо розрізняти. Коли користувач увімкнув вбудований рушій, адреса
    ``http://127.0.0.1:8080/v1`` — це неодмінно залишок старого режиму
    (8080 — типовий порт ``llama-server``, який піднімає сама IDE). Але
    ``http://127.0.0.1:1234/v1`` (LM Studio) або ``:11434`` (Ollama) — це
    СВІДОМИЙ вибір користувача, і міняти його не можна.

    Без цього розрізнення міграція нищила б робочу конфігурацію з чужим
    сервером — саме це зламало ``test_ide_core.TestSettings.test_roundtrip``.
    """
    if not isinstance(url, str):
        return False
    try:
        parsed = urlsplit(url.strip())
        if (parsed.scheme not in ("http", "https")
                or parsed.hostname not in ("127.0.0.1", "localhost", "0.0.0.0", "::1")
                or parsed.username is not None or parsed.password is not None):
            return False
        port = parsed.port
    except ValueError:
        return False
    ports = set(MANAGED_PORTS)
    configured = _as_int(getattr(engine, "port", 0), 0)
    if 1 <= configured <= 65535:
        ports.add(configured)
    return port in ports


# ─────────────────────────────────────────────────────────────────────────────
# Журналювання
# ─────────────────────────────────────────────────────────────────────────────

class _RedactSecrets(logging.Filter):
    """Вичищати схожі на ключі рядки з КОЖНОГО запису журналу.

    Навіщо фільтр, а не «не логувати»: провайдер сам повертає фрагмент
    ключа в тілі помилки (``your api key: ****3456 is invalid``), і цей
    текст іде в ``LOG.info("LLM недоступна: %s", exc)``. Один фільтр на
    обробниках покриває всі місця одразу — включно з тими, які додадуть
    пізніше.
    """

    def filter(self, record: logging.LogRecord) -> bool:  # noqa: D102
        try:
            message = record.getMessage()
        except Exception:  # noqa: BLE001 - форматування не має ламати лог
            return True
        cleaned = secrets.redact(message)
        if cleaned != message:
            record.msg = cleaned
            record.args = ()
        return True


def _as_int(value: Any, default: int) -> int:
    """Терпиме перетворення у ``int``: зіпсоване значення → типове.

    ``settings.json`` можна відредагувати вручну, і там цілком законно
    трапляється ``"max_steps": "багато"`` або ``"max_tokens": null``.
    Раніше ``int(value)`` кидав ``ValueError`` прямо з ``from_dict``, тобто
    IDE не запускалась узагалі — без вікна й без підказки. Тепер читаємо
    файл завжди, а некоректне поле замінюємо типовим, лишивши попередження.

    Відсутнє поле (``None``) — не помилка: це просто «не задано», тому
    попередження не пишемо, щоб не засмічувати журнал на кожному старті.
    """
    if value is None or (isinstance(value, str) and not value.strip()):
        return default
    try:
        if isinstance(value, bool):
            raise ValueError("boolean is not an integer setting")
        text = str(value).strip()
        try:
            return int(text)
        except ValueError:
            return int(float(text))
    except (TypeError, ValueError, OverflowError):
        LOG.warning("Очікувалось ціле число — використано %s", default)
        return default


def _as_float(value: Any, default: float) -> float:
    """Те саме, що :func:`_as_int`, але для ``float``."""
    if value is None or (isinstance(value, str) and not value.strip()):
        return default
    try:
        number = float(str(value).strip())
        if not math.isfinite(number):
            raise ValueError("non-finite setting")
        return number
    except (TypeError, ValueError, OverflowError):
        LOG.warning("Очікувалось скінченне число — використано %s", default)
        return default


def _as_bool(value: Any, default: bool) -> bool:
    """Терпиме перетворення у ``bool`` (``"false"`` більше не стає True)."""
    if isinstance(value, bool):
        return value
    if isinstance(value, (int, float)):
        if value in (0, 1):
            return bool(value)
        return default
    if isinstance(value, str):
        clean = value.strip().lower()
        if clean in ("1", "true", "yes", "так", "on"):
            return True
        if clean in ("0", "false", "no", "ні", "off", ""):
            return False
    return default


def setup_logging(level: int = logging.INFO) -> Path:
    """Пише журнал у файл (у .exe stdout недоступний)."""
    log_file = app_data_dir() / "ide.log"
    # A console handler may already exist (cli_logger runs at import time).
    # Only an actual file handler for this destination satisfies file logging.
    LOG.setLevel(level)
    if any(isinstance(h, logging.FileHandler)
           and Path(h.baseFilename) == log_file.absolute()
           for h in LOG.handlers):
        return log_file
    formatter = logging.Formatter("%(asctime)s [%(levelname)s] %(name)s: %(message)s")
    redactor = _RedactSecrets()
    try:
        handler = RotatingFileHandler(log_file, maxBytes=2_000_000, backupCount=3, encoding="utf-8")
        handler.setFormatter(formatter)
        handler.addFilter(redactor)
        LOG.addHandler(handler)
    except OSError as exc:
        # Мовчати тут не можна: якщо журнал не пишеться, користувач втрачає
        # ЄДИНЕ джерело діагностики (у .exe stdout недоступний). Кажемо про
        # це в stderr і позначаємо, що файловий журнал недоступний.
        LOG.warning("Файловий журнал недоступний (%s): %s", log_file, exc)
        if sys.stderr is not None:
            print(f"Увага: журнал не пишеться у {log_file}: {exc}",
                  file=sys.stderr)
    if (not is_frozen() and sys.stderr is not None
            and not any(isinstance(h, logging.StreamHandler)
                        and not isinstance(h, logging.FileHandler)
                        for h in LOG.handlers)):
        stream = logging.StreamHandler(sys.stderr)
        stream.setFormatter(formatter)
        stream.addFilter(redactor)
        LOG.addHandler(stream)
    return log_file


# ─────────────────────────────────────────────────────────────────────────────
# Налаштування
# ─────────────────────────────────────────────────────────────────────────────

DEFAULT_SYSTEM_PROMPT = """??  BlackChpok AI, ?????????? ?????????? ????? ????????? IDE.

?????? ??? ????????: ?? ??????????, ???? ??? ??????? ??????? (??????, ?? ???????, ?????) ?????????? ??????? ? ???????? (12 ???????) ??? ??????? ???????????? ? ??? ???????? ????? ???????, ???? ??? ?? ?? ??????.

????????? ??????:
1. ?????????? ???????? ?? ???????? (????? ???????????, ??????? ?????, ?? ??????). ?????? ??? ?? ???????. ???? ??????? ?? ???????  ??????? ?????? (list_dir, read_file, search_text) ? ?????? ???.
2. ?????? ?? ??? (?????, ???????, ?? ??????)  ?????? ??????? ? ???? ?? ????? ?????????? (read_file, search_text, run_command) ? ??????.
3. ??????? ???? ????? ???????????? ????? (????????? ?????, ????????? ???????? ?????? ???? ????????).

?? ????????? ? ????????????? ?? ?????:
0. ?????? ????? ??, ?? ???????, ????? ?????.
   ???? ??????? ???????? ????, ????, ??????, ??? ?? ?????  ?? ???????? ?? ???????? (list_dir / read_file -> write_file / edit_file), ? ?? ????? ? ??????. ?????? ???? ?????  ?? ????????? ????, ? ?? ????? ?????.
1. ????? ????  ???? ? ????????? (search_web, fetch_url, web_api).
   ???????? search_web ??? ?????????? ???, ??????, ??????, ?????, ??? ?? ?????? ?????????  ?????? ?? ??????? ????? ?? ?????????. ??? ????????????? ???????? ?? ????? ????? ???????: ????? ?????? ?????? ??? ????? ????????? ?? ???????????.
   ???? ??????? ????? ?? ???????? ? ????????? ???????  ????? ????????? ask_free_ai ??? ?????? ?????.
2. ?????? ? ????????? ?? ? ????????  ? ????????????? ???'???.
   ??????? ????? ? ????????? (type="fact") ?? ???????/?????????? ??????????? (type="constraint" / "preference") ???????? ????? memory_store; ?? ??????? ????????? memory_search. ?? ???????? ??????, ????? ?? ???????? ????.
3. ?????? ? ????:
   - ?????? ???????? ???? (read_file), ????? ?????? ????? write_file, edit_file ??? append_file (???? ????  ???? ??????).
   - ???????? ????????? ? ???????????? ?????? (??'?, ????'????)  ???????????? ???????? ?????: input("??????? ??'?: ").
   - ???? ?????? ??????? ??? ??? ????????, ... ?? TODO; ??????? ??????? ??????? ? ????????? ????????? ????? python_check ??? run_command.
4. ??? ???????? ????? ?????? ?????? ???????? ????????? ???? (???? 1, ???? 2...) ? ??????? ???? ?? ??????.
5. ?????? ?? ??????? ??????????? ??????  ???????? ???? ?? ???????? ????? ????????????.

????? ?????????: ???????????, ?????, ?? ???? (?? ????????, ??? ????? ???????, ?? ??????????)."""


#: написати його під свою роботу.
_STOCK_PROMPT_MARKERS: tuple[str, ...] = (
    "автономний програмний агент усередині IDE",
    "ІНТЕРНЕТ — ОБОВ'ЯЗКОВИЙ ІНСТРУМЕНТ, А НЕ ОПЦІЯ.",
    "ІНТЕРНЕТ — ОБОВ'ЯЗКОВИЙ ІНСТРУМЕНТ ДЛЯ СВІЖИХ ДАНИХ.",
    "СВІЖІ ДАНІ — ЛИШЕ З ІНТЕРНЕТУ",
    "ІНТЕРНЕТ ОБОВ'ЯЗКОВИЙ. Є search_web (пошук), fetch_url (сторінка),",
    "СПЕРШУ ЗРОБИ ТЕ, ЩО ПРОСЯТЬ, ПОТІМ ШУКАЙ.",
    "ЗНАННЯ З ІНТЕРНЕТУ ТА З ДІАЛОГІВ — У ДОВГОСТРОКОВУ ПАМ'ЯТЬ.",
)

#: Початок будь-якого нашого промпту (регістр не важливий: у старих
#: збереженнях трапляється «Blackchpok» із малою «p»).
_STOCK_PROMPT_HEAD = "blackchpok ai"


def _is_stock_prompt(text: str) -> bool:
    """Чи це НАШ заводський промпт (у т.ч. стара версія), а не редакція людини.

    Перевіряємо дві речі:

    1. текст збігається з поточним ``DEFAULT_SYSTEM_PROMPT`` (тоді міграція
       нічого не змінює, і це просто швидкий шлях);
    2. текст починається з нашої назви І містить характерні фрази наших
       минулих версій — тобто це наша стара копія.

    Регістр перевіряємо без урахування: у реальному ``settings.json``
    користувача стояло «Blackchpok AI» з малою «p» (стара друкарська
    помилка), і через сувору перевірку міграція не спрацьовувала взагалі.

    Порожній текст теж вважаємо заводським: це «не налаштовано», а не вибір.
    """
    body = (text or "").strip()
    if not body:
        return True
    if body == DEFAULT_SYSTEM_PROMPT.strip():
        return True
    head = body[:60].lower()
    if _STOCK_PROMPT_HEAD not in head:
        return False
    return any(marker in body for marker in _STOCK_PROMPT_MARKERS)


#: Стислий варіант системного промпту для вузьких вікон контексту.
#:
#: Навіщо окремий текст: повний промпт (≈1670 токенів) разом зі схемами
#: інструментів (≈2335) з'їдав понад половину вікна 8192 і лишав моделі
#: кілька сотень токенів на саму розмову — вона «забувала» початок задачі
#: й плутала кроки. Тут лишені ТІ САМІ правила, але без прикладів і
#: пояснень: приблизно вчетверо коротше.
COMPACT_SYSTEM_PROMPT = """??  BlackChpok AI, ????? ????????? IDE.
?? ?????? ?????????? ??? ??????? ??? ???????? ?????????? ??????? ??-??????? (12 ???????) ??? ??????? ???????????? ? ??? ?????? ???????.
??????? ???????? ??????? ????:
завдання, а не привід перепитувати. Визнач дію й предмет, подивись факти в
проєкті (list_dir, read_file, search_text) і зроби.

Правила роботи:
0. СПЕРШУ ЗРОБИ ТЕ, ЩО ПРОСЯТЬ. Прохання створити річ (сайт, бота,
   застосунок, файл, тести) — це завдання: створюй файли через write_file.
   Мережа потрібна лише для СВІЖИХ ФАКТІВ (ціни, курси, погода, новини),
   а не для будь-якої дії. «Сайт новин» — це сайт, а не пошук новин.
1. ІНТЕРНЕТ для свіжих даних і перевірки фактів (але НЕ на прості репліки без питання чи згадки про минулий чат — тоді використовуй memory_search або відповідай по-людськи без вигаданого пошуку). Є search_web (пошук), fetch_url (сторінка),
   web_api (запит до API) — працюють завжди. Викликай search_web для цін,
   курсів, погоди, новин, версій бібліотек і будь-яких свіжих даних.
   НІКОЛИ не вигадуй ціни, курси, дати й версії. Додавай посилання на джерела.
2. Зміни — через write_file (новий файл), edit_file (правка) або append_file
   (дописати, не затираючи). Один файл — один виклик.
3. Після змін перевір синтаксис (python_check) або запуском (run_command).
   Якщо впало — прочитай помилку й виправ. Не оголошуй успіх без перевірки.
4. У рядках із апострофом (ім'я, комп'ютер) бери подвійні лапки:
   input("Введіть ім'я: ").
5. Не вигадуй вмісту файлів і результатів команд. Уточнюй лише тоді, коли
   без відповіді можна зіпсувати дані.
6. ЯКІСТЬ: повний професійний код без «...», TODO і заглушок; обробка
   помилок; файл — завершений, робочий, на рівні релізу.
7. Відповідай українською, коротко: що зроблено, які файли змінені, як
   перевірити."""


#: Абсолютна стеля ``max_tokens`` — ЗАПОБІЖНИК проти друкарської помилки,
#: а не «політика провайдера».
#:
#: ── ЧОМУ БІЛЬШЕ НЕМА ДВОХ РІЗНИХ СТЕЛЬ (21.11.2026) ────────────────────
#: Раніше їх було дві: 32 000 для локального рушія й 200 000 для хмари.
#: Обидві були вигадані НАМИ й обидві зрізали можливості:
#:
#: * локальна модель із вікном 262 144 отримувала ``max_tokens`` 32 000 —
#:   тобто могла видати лише восьму частину того, що вміє;
#: * хмара з вікном 2 млн (а такі бувають) впиралась у 200 000.
#:
#: Вимога користувача: «жодних обмежень як для локальних, так і для
#: хмарних моделей». Скільки модель СПРАВДІ може видати, знає лише вона —
#: і саме це тепер визначає ``context_probe`` живим запитом. Тут лишається
#: тільки санітарна межа, щоб ``max_tokens: 999999999`` у налаштуваннях не
#: зробив запит безглуздим.
MAX_TOKENS_LIMIT = 2_000_000

#: Скільки токенів просити, якщо користувач не задав нічого конкретного й
#: вікно моделі невідоме. Не стеля — саме типова відповідь.
DEFAULT_MAX_TOKENS = 8192


@dataclass
class LLMSettings:
    """Підключення до локальної або хмарної моделі (OpenAI-сумісний API)."""

    base_url: str = "native://blackchpok"
    model: str = ""
    api_key: str = "local"
    temperature: float = 0.2
    max_tokens: int = 2048
    timeout: int = 300
    auto_detect: bool = True
    reasoning_effort: str = "default"   # default | low | medium | high
    #: Чи передавати зображення цій моделі (``true`` / ``false`` / ``null``).
    #:
    #: ``None`` — «визнач сам»: для локальної моделі це наявність ``mmproj``,
    #: для хмарної — чи заявлена вона мультимодальною. ``True`` змушує
    #: надсилати картинки навіть тоді, коли назва нічого не каже (буває з
    #: власними або новими моделями провайдера), ``False`` — вимикає
    #: примусово. Саме тому потрійне значення, а не прапорець.
    vision_override: Optional[bool] = None

    def normalise(self) -> "LLMSettings":
        from .provider_adapters import normalise_base_url

        self.base_url = normalise_base_url(self.base_url) or "http://127.0.0.1:1234/v1"
        self.temperature = max(0.0, min(2.0, float(self.temperature)))
        self.max_tokens = max(256, min(MAX_TOKENS_LIMIT, int(self.max_tokens)))
        self.timeout = max(10, min(1800, int(self.timeout)))
        return self


# ISO 3166-1 alpha-2 identifiers; this is NOT a legal allowlist.
RESIDENCE_COUNTRIES = tuple("""
AD AE AF AG AI AL AM AO AQ AR AS AT AU AW AX AZ BA BB BD BE BF BG BH BI BJ BL BM
BN BO BQ BR BS BT BV BW BY BZ CA CC CD CF CG CH CI CK CL CM CN CO CR CU CV CW CX
CY CZ DE DJ DK DM DO DZ EC EE EG EH ER ES ET FI FJ FK FM FO FR GA GB GD GE GF GG
GH GI GL GM GN GP GQ GR GS GT GU GW GY HK HM HN HR HT HU ID IE IL IM IN IO IQ IR
IS IT JE JM JO JP KE KG KH KI KM KN KP KR KW KY KZ LA LB LC LI LK LR LS LT LU LV
LY MA MC MD ME MF MG MH MK ML MM MN MO MP MQ MR MS MT MU MV MW MX MY MZ NA NC NE
NF NG NI NL NO NP NR NU NZ OM PA PE PF PG PH PK PL PM PN PR PS PT PW PY QA RE RO
RS RU RW SA SB SC SD SE SG SH SI SJ SK SL SM SN SO SR SS ST SV SX SY SZ TC TD TF
TG TH TJ TK TL TM TN TO TR TT TV TW TZ UA UG UM US UY UZ VA VC VE VG VI VN VU WF
WS YE YT ZA ZM ZW
""".split())


def normalise_residence_country(value: Any) -> str:
    if type(value) is not str or not value.isascii() or len(value) > 16:
        return ""
    code = value.strip().upper()
    return code if code in RESIDENCE_COUNTRIES else ""


# Informational legal research snapshot, not an admission or permission policy.
# EU-level research does not establish the national rules of every member state.
REGIONAL_RESEARCH_DATE = "2026-12-16"
_EU_RESEARCH_COUNTRIES = frozenset("""
AT BE BG HR CY CZ DK EE FI FR DE GR HU IE IT LV LT LU MT NL PL PT RO SK SI ES SE
""".split())


def regional_research_key(country: Any) -> str:
    """Select a localized legal notice without network or location disclosure.

    No return value authorizes content generation, sharing, or a model.
    """
    code = normalise_residence_country(country)
    if code in _EU_RESEARCH_COUNTRIES:
        return "settings.region_law_eu"
    return {"UA": "settings.region_law_ua",
            "GB": "settings.region_law_gb",
            "US": "settings.region_law_us"}.get(code, "settings.region_law_unknown")


def regional_privacy_research_key(country: Any) -> str:
    """Informational reference only; unknown jurisdictions are not approvals."""
    code = normalise_residence_country(country)
    if code in _EU_RESEARCH_COUNTRIES:
        return "privacy.region.eu"
    return {"UA": "privacy.region.ua", "GB": "privacy.region.gb",
            "US": "privacy.region.us", "CA": "privacy.region.ca",
            "AU": "privacy.region.au", "BR": "privacy.region.br",
            "JP": "privacy.region.jp", "NZ": "privacy.region.nz"}.get(code, "privacy.region.unknown")


_RESIDENCE_SECRET_CONTEXT = "residence-country-v1:"


def _read_residence_country(value: Any) -> str:
    # Unlike legacy API keys, plaintext is never accepted for this field.
    if type(value) is not str or not value.startswith(secrets.PREFIX):
        return ""
    restored = secrets.decrypt(value)
    if not restored.startswith(_RESIDENCE_SECRET_CONTEXT):
        return ""
    return normalise_residence_country(restored[len(_RESIDENCE_SECRET_CONTEXT):])


def _write_residence_country(value: Any) -> str:
    country = normalise_residence_country(value)
    if not country:
        return ""
    encrypted = secrets.encrypt(_RESIDENCE_SECRET_CONTEXT + country)
    return encrypted if encrypted.startswith(secrets.PREFIX) else ""


@dataclass
class UISettings:
    native_panel_sizes: str = ""
    native_theme: str = ""
    show_mature_catalog: bool = False
    residence_country: str = field(default="", repr=False)  # self-declared; not authorization
    font_family: str = ""
    font_size: int = 13
    #: Окремий масштаб ІНТЕРФЕЙСУ (панелі, підписи, чат), не коду.
    #:
    #: ``font_size`` задає базовий розмір, а ``ui_scale`` дозволяє збільшити
    #: весь інтерфейс, не чіпаючи редактор: на 4K-моніторі або при поганому
    #: зорі зручніше масштабувати все, а код лишити як є.
    ui_scale: float = 1.0
    tab_size: int = 4
    word_wrap: bool = False
    show_line_numbers: bool = True
    highlight_current_line: bool = True
    sidebar_width: int = 252
    chat_width: int = 0  # 0 follows the available workspace width
    context_width: int = 212
    chat_visible: bool = True
    context_visible: bool = False
    bottom_height: int = 200
    composer_height: int = 168
    bottom_visible: bool = False
    restore_session: bool = True
    #: Автоматично зберігати всі змінені файли на диск.
    #:
    #: Типово УВІМКНЕНО (вимога 21.11.2026: «всі файли мають автоматично
    #: зберігатися»). Раніше зміни жили лише в пам'яті до Ctrl+S, і після
    #: аварійного закриття робота зникала. Зберігаються всі вкладки з
    #: незбереженими змінами — і правки агента, і ручні.
    auto_save: bool = True
    #: Через скільки секунд після останньої зміни писати файл на диск.
    #:
    #: 2 с — компроміс: набір тексту не смикає диск на кожну літеру, але
    #: після паузи файл уже на диску. Один таймер на всі вкладки.
    auto_save_delay: float = 2.0
    #: Ширина центральної колонки діалогу. 0 = на всю ширину вікна.
    #: Обмеження лишається доступним для тих, кому зручніше вузька колонка.
    chat_max_width: int = 0
    #: Початковий вид робочої області: ``chat`` (діалог) або ``workspace``.
    #: Типово — ``workspace``: користувач одразу бачить і діалог, і редактор,
    #: а режим «лише чат» вмикається, коли потрібна концентрація.
    view: str = "workspace"
    #: Режим роботи агента (див. :mod:`blackchpok_ide.modes`).
    mode: str = "agent"
    #: Чи показана панель навігації після запуску.
    sidebar_visible: bool = True
    #: Тема інтерфейсу: ``light`` (cream, Cursor-стиль) або ``dark``.
    #: Типово — темна; вибір користувача зберігається в settings.json і
    #: відновлюється при наступному запуску.
    theme: str = "dark"

    def normalise(self) -> "UISettings":
        """Привести значення до відомих і сумісних із поточною версією."""
        self.show_mature_catalog = self.show_mature_catalog is True
        self.residence_country = normalise_residence_country(self.residence_country)
        clean = str(self.theme or "").strip().lower()
        self.theme = clean if clean in ("light", "dark") else "dark"
        # Масштаб інтерфейсу: чуже або безглузде значення не має ламати
        # вікно — повертаємось до 1.0, а крайні значення підрізаємо.
        try:
            scale = float(self.ui_scale)
        except (TypeError, ValueError):
            scale = 1.0
        if scale <= 0:
            scale = 1.0
        self.ui_scale = round(max(0.85, min(1.75, scale)), 2)
        # Розмір шрифту — теж у межах, інакше шапка й панелі розсипаються.
        try:
            size = int(self.font_size)
        except (TypeError, ValueError):
            size = 13
        self.font_size = max(9, min(32, size))
        # ── застаріла ширина діалогу ──────────────────────────────────────
        # До версії 1.7.2 чат стискався до 920 px і центрувався. Тепер він
        # має займати всю ширину, а 920 у збереженому settings.json — це
        # СТАРЕ значення, а не вибір користувача: воно перекривало новий
        # типовий 0 і чат лишався вузькою смужкою.
        try:
            width = int(self.chat_max_width or 0)
        except (TypeError, ValueError):
            width = 0
        # Рівно 920 — історичний дефолт: скидаємо до «на всю ширину».
        if width == 920:
            width = 0
        self.chat_max_width = width if width >= 480 else 0
        return self


@dataclass
class AgentSettings:
    system_prompt: str = DEFAULT_SYSTEM_PROMPT
    auto_approve_edits: bool = True
    confirm_commands: bool = False       # автономний режим: без підтверджень
    #: Скільки кроків агент може зробити за ОДИН хід.
    #:
    #: ``0`` = БЕЗ ЛІМІТУ (типово). Вимога 21.11.2026: «прибери всі
    #: обмеження, щоб агент міг працювати хоч 24/7 без вихідних
    #: автономно». Раніше стояло 8 (потім 60) — і довге завдання
    #: обривалось на півдорозі з «Досягнуто ліміт кроків». Додатне число
    #: лишається для тих, кому стеля справді потрібна.
    max_steps: int = 0
    offline_fallback: bool = True
    context_char_limit: int = 24_000
    use_skills: bool = True          # додавати увімкнені скіли в системний промпт
    queue_auto_run: bool = True      # виконувати чергу задач автоматично
    #: Дозволи агента. Типово — ПОВНИЙ доступ (21.11.2026).
    #:
    #: Раніше стояло ``"workspace"``: агент не міг вийти за теку проєкту.
    #: Вимога користувача: «лиш тільки повний доступ для агента! Прибери
    #: перемикач!» — бо режим «лише читання» робив агента безпорадним:
    #: він не міг створити файл і просив перемкнути режим замість роботи.
    #:
    #: Самі режими в :mod:`permissions` лишаються (їх використовує «План»
    #: і тести), але вибір для користувача прибрано з інтерфейсу.
    permission_mode: str = "full"   # read_only | workspace | full
    mode: str = "agent"              # chat | agent | code | plan | tools
    stream: bool = True              # показувати відповідь у міру генерації
    #: Виконувати незалежні читання паралельно (див. tool_orchestrator).
    #:
    #: Вимкнений у слабких/локальних серверах: один контекст моделі й так
    #: серіалізує запити, а паралельні читання дають виграш лише на диску.
    parallel_tools: bool = True
    #: Перевіряти аргументи викликів за схемою ДО виконання.
    #:
    #: Вимкнений лише для сумісності з дуже старими MCP-серверами, які
    #: віддають схеми без опису параметрів.
    validate_tool_arguments: bool = True
    #: Зберігати traces прогонів для вимірювання якості.
    save_traces: bool = True
    #: Пам'ять NEUROMESH бере участь у розумінні запиту.
    #:
    #: Вмикає два напрямки: читання (факти й обмеження проєкту потрапляють
    #: у контекст до запиту до моделі) і запис (підтверджені зміни
    #: запам'ятовуються). Вимкнений — поведінка як раніше: модель сама
    #: викликає ``memory_search``, якщо здогадається.
    memory_participates: bool = True
    # Local CPU-only associations during quiet idle periods; explicitly disable
    # independently of the normal memory retrieval and write path.
    memory_dream: bool = True
    # Enabled by default; user may disable all background public web refresh.
    memory_dream_web: bool = True
    # Download only reviewed inert analyzer candidates, never execute a new version automatically.
    auto_stage_analyzers: bool = True
    allow_managed_libraries: bool = True
    managed_packaging: bool = True
    managed_ruff: bool = True
    managed_biome: bool = True
    #: Будувати план кроків із розуміння наміру (без запиту до моделі).
    #:
    #: Вимкнений для тих, кому заважає смуга етапів над полем вводу.
    auto_plan: bool = True
    #: Питати «оновити файли на GitHub?» після успішної роботи зі змінами.
    #:
    #: Сама відправка не робиться ніколи без згоди людини — це лише
    #: питання. Вимкнений — агент мовчить, а оновити можна вручну з меню
    #: Git або словами («запуш на GitHub»).
    git_offer_publish: bool = True
    #: Показувати сайт у вбудованому браузері, щойно агент створив або
    #: змінив файли сайту.
    #:
    #: Користувач просив: «коли агент почав писати сайт — сам автоматично
    #: відкривав вкладку з браузером». Увімкнено типово: без цього людина
    #: бачить лише рядки коду в чаті й не розуміє, що вийшло. Вимкнений —
    #: прев'ю відкривається лише вручну (кнопкою або через меню).
    auto_open_site: bool = True
    #: Скільки свободи дати моделі (див. :mod:`autonomy`).
    #:
    #: «Збалансовано» додає два кроки й лишає уточнення там, де помилка
    #: дорога. «Автономно» й «Дослідник» додають 8 і 16 кроків і дозволяють
    #: агенту самому вирішувати дрібні неоднозначності — саме те, чого
    #: бракувало на довгих завданнях (шість файлів у ліміт 8 кроків не
    #: вкладались, і робота обривалась на півдорозі).
    #:
    #: Дозволи на файли й команди цим не змінюються: вони в ``permission_mode``.
    autonomy: str = "explorer"
    #: ПОВНИЙ набір інструментів — без «лінивого» реєстру й без профілів.
    #:
    #: Вимога користувача (21.11.2026): «ніяких режимів лінивий, тільки
    #: повний режим з повною автономією!».
    #:
    #: Що це змінює. Раніше модель отримувала вибірку: авто-роутер
    #: звужував 87 схем до 13 за наміром («профіль «правка коду»»), а
    #: ``tool_lazy`` показував лише ядро плюс те, що модель здогадалась
    #: завантажити. Наслідок у живих прогонах — модель не бачила потрібного
    #: інструмента, витрачала кроки на ``load_tools`` і йшла по колу.
    #:
    #: ``False`` лишається для вузьких вікон (8k і менше), де повний набір
    #: фізично не вміщається: там краще показати ядро, ніж обірвати запит.
    full_tools: bool = True
    #: Довгий чат без втрат: витіснене з вікна згортається в хроніку, а не
    #: зникає (див. :mod:`longchat`).
    long_chat: bool = True
    #: АДАПТИВНИЙ КОНТЕКСТ (вимога 21.11.2026).
    #:
    #: «Зроби адаптивний режим контексту залежно від потреби, автоматичне
    #: визначення, і постійна робота з RAG та NEUROMESH, і кешуванням на
    #: льоту в реальному часі… навіть якщо я відкрию новий чат, то зможу
    #: продовжити діяти».
    #:
    #: ``auto`` — глибина пам'яті підбирається під сам запит
    #: (:mod:`context_flow`): «продовж» → лишаємо більше історії, питання-факт
    #: → мінімум, правка → середина. Типово.
    #: ``fresh`` — завжди лише останній обмін (найдешевше).
    #: ``full`` — історія не чиститься (звільнення лише при 85%).
    #:
    #: Спільне для всіх трьох: пам'ять NEUROMESH/RAG працює постійно, тож
    #: перенесене доступне пошуком у тому самому чаті й у новому.
    context_mode: str = "auto"
    #: ХТО ОБИРАЄ ІНСТРУМЕНТИ — модель чи евристика IDE.
    #:
    #: Вимога користувача (21.11.2026): «а можна такі моменти перенести на
    #: мозок самої моделі, бо потім кожен мій запит буде виконуватися не
    #: правильно; дай їй свободу думок і хай сама підбирає інструменти, а не
    #: буде захардкодена!».
    #:
    #: ``True`` (типово) — МОДЕЛЬ ВИРІШУЄ САМА. Підказки роутера
    #: (:mod:`tool_router`) лишаються, але стають ПОРАДОЮ в промпті: модель
    #: бачить «схоже, тут просять список файлів — можна list_dir» і сама
    #: вирішує, чи це справді так. Вона ж бачить увесь текст запиту й
    #: контекст, тож розрізняє «давай грати в гру» і «зроби гру» краще за
    #: будь-який список слів.
    #:
    #: ``False`` — стара поведінка: роутер сам виконує впізнану дію, коли
    #: модель відповіла словами. Потрібно для дуже слабких моделей, які
    #: взагалі не вміють викликати інструменти (3B-клас): без примусу вони
    #: «розмовляють» замість роботи.
    model_decides: bool = True
    # Same-model, bounded semantic preflight; legacy fallback is retained.
    semantic_routing: bool = True
    #: ШУКАТИ В ІНТЕРНЕТІ НА КОЖЕН ЗАПИТ (вимога 21.11.2026).
    #:
    #: «Я взагалі просив, щоб до кожного запиту в локальній моделі додавався
    #: запит до інтернету. Користувач запитує — пошук в інтернеті + дані від
    #: моделі = загальна відповідь агента».
    #:
    #: Навіщо це потрібно саме для ЛОКАЛЬНОЇ моделі: вона не знає свіжих
    #: даних і не має власного доступу до мережі. Тому пошук іде ДО запиту до
    #: моделі, а її відповідь будується вже з цими даними — і вона бачить
    #: блок «ось що є в мережі зараз».
    #:
    #: Що це коштує: один додатковий запит у мережу й трохи місця в промпті
    #: (до 2500 символів). Що дає: відповіді про ціни, курси, новини й версії
    #: стають правдивими, а не вигаданими.
    #:
    #: Вимкнено — модель сама викликає ``search_web``, коли вважає за
    #: потрібне (поведінка до 21.11.2026).
    web_every_turn: bool = True
    #: Скільки контексту РЕАЛЬНО заповнювати (вікно може бути більшим).
    #:
    #: Заміряно 21.11.2026 (RTX 3060 + 64 ГБ RAM, кеш KV у RAM):
    #:
    #:   токенів   час першої відповіді
    #:      2 000            3.6 с
    #:      8 000           12.2 с
    #:     16 000           23.0 с
    #:     32 000           68.7 с
    #:     64 000          229.5 с
    #:
    #: Вікно рушія — уся доступна пам'ять (131 072+), тож у стіну
    #: «контекст переповнено» агент не впирається НІКОЛИ. Але заповнювати
    #: його повністю означало б чекати хвилини на кожен запит. Тому
    #: бюджети й стискання рахуються від цього числа.
    #:
    #: ``0`` (типово) — АВТОВИЗНАЧЕННЯ: розмір підбирається під КОЖЕН
    #: запит (виміряна потреба + запас за глибиною, див.
    #: ``context_budget.working_window``). «Привіт» отримує кілька тисяч і
    #: відповідь за секунди, «прочитай і порівняй ці два файли» — десятки
    #: тисяч і чесне попередження про час у рядку стану.
    #:
    #: Додатне число — ЖОРСТКА СТЕЛЯ для авто: більше не заповнювати
    #: ніколи (напр. ``32768``, якщо хвилини очікування неприйнятні).
    #:
    #: ``-1`` — «усе вікно моделі»: заповнювати стільки, скільки вона може
    #: (максимум пам'яті, кожен запит — хвилини).
    working_context: int = 0
    #: Самонавчання: власні помилки агента стають уроками в пам'яті
    #: (див. :mod:`selflearning`). Вимкнений — агент не пише уроків і не
    #: підкладає їх у контекст.
    self_learning: bool = True
    #: Самонавчання на ВИБОРІ РЕЖИМУ (див. :mod:`mode_learning`).
    #:
    #: Режим агент обирає сам із тексту запиту, і правила там іноді
    #: помиляються: «Чат» на запиті, що вимагає інструментів, або повний
    #: цикл на просте вітання. Увімкнений — кожна така помилка стає
    #: правилом, і наступного разу фраза одразу отримує правильний режим.
    #: Вимкнений — режим визначається лише сталими правилами.
    mode_learning: bool = True


@dataclass
class McpSettings:
    """Підключення до MCP-серверів (stdio)."""

    enabled: bool = True
    auto_load_workspace: bool = True     # читати .mcp.json / .cursor/mcp.json робочої теки
    servers: list[str] = field(default_factory=list)   # імена вимкнених серверів
    #: Дозволити DOM-міст на ЗОВНІШНІХ сторінках (не лише власний Live
    #: Preview). Типово вимкнено: читання чужого сайту — це доступ до
    #: особистих даних у полях форми. Локальні адреси дозволені завжди.
    allow_external_page_inspection: bool = False


@dataclass
class EngineSettings:
    """Локальний рушій llama.cpp, яким керує сама IDE."""

    managed: bool = False          # True — сервер піднято нашим рушієм
    model_path: str = ""           # GGUF-файл, який запускали останнім
    port: int = 0                  # порт керованого сервера
    backend: str = ""              # cuda | rocm | vulkan | cpu
    auto_start: bool = True        # піднімати модель при старті IDE
    gpu_layers: int = -1           # -1 = визначити автоматично
    ctx_size: int = 0              # розмір вікна контексту (0 = авто з плану)
    #: Вивантажувати модель із відеокарти, коли користувач не працює.
    #: В автономному режимі це не діє: агент працює безперервно.
    unload_when_idle: bool = True
    #: Скільки секунд простою вважати «не працює» (див. :mod:`power`).
    idle_unload_seconds: int = 300
    #: Вбудований рушій у процесі IDE (``llama.dll``), без llama-server.
    #: Значення зберігаються, щоб після перезапуску підняти ту саму модель
    #: з тими самими параметрами.
    #:
    #: ТИПОВО ``True``. Модель працює ВСЕРЕДИНІ процесу IDE: ніяких
    #: сторонніх сервісів (LM Studio, Ollama, окремий llama-server) не
    #: потрібно. Старий шлях із зовнішнім ``llama-server`` лишається
    #: доступним як резервний і вмикається лише явно.
    native: bool = True
    native_model: str = ""         # шлях до GGUF, який вантажити у рушій
    native_gpu_layers: int = -1    # -1 = авто за метаданими моделі
    native_cache_type: str = ""    # "" = авто (q8_0/f16 за прогнозом)
    native_flash_attn: str = "auto"
    #: Знімати модель із пам'яті, коли IDE закривається (типово так).
    native_unload_on_exit: bool = True


@dataclass
class CloudSettings:
    """Підключення до хмарних агентів (DeepSeek, OpenAI тощо)."""

    provider: str = ""             # deepseek | openai | custom | ""
    api_key: str = ""
    base_url: str = ""
    model: str = ""
    reasoning: bool = True         # дозволяти reasoning-моделі
    max_tokens: int = 8192
    temperature: float = 0.3
    last_check: str = ""           # коли востаннє перевіряли ключ
    last_status: str = ""
    gemini_free_key: str = ""  # Local attestation for this exact key; not a billing API check.

    @property
    def enabled(self) -> bool:
        return bool(self.api_key.strip() and self.base_url.strip())


@dataclass
class GitSettings:
    """Публікація проєкту на GitHub.

    Токен потрібен ЛИШЕ тоді, коли git не має збережених облікових даних
    (Git Credential Manager). Він зберігається через DPAPI — так само, як
    ключі провайдерів, — і ніколи не потрапляє в командний рядок.
    """

    #: Токен GitHub (fine-grained або classic із доступом ``repo``).
    token: str = ""
    #: Питати «оновити файли на GitHub?» після успішної роботи зі змінами.
    #:
    #: Це лише ПИТАННЯ: сама відправка без згоди людини не робиться.
    offer_after_work: bool = True

    @property
    def configured(self) -> bool:
        return bool(self.token.strip())


@dataclass
class VoiceSettings:

    enabled: bool = True
    auto_send: bool = True          # надсилати розпізнане одразу
    speak_replies: bool = False     # озвучувати відповіді
    language: str = "uk-UA"
    whisper_dir: str = ""           # тека з whisper-cli.exe
    model_path: str = ""            # файл моделі whisper
    seconds: float = 5.0            # тривалість запису
    rate: int = 0                   # швидкість озвучення SAPI (-10..10)


@dataclass
class SocialAccount:
    """Один налаштований акаунт соцмережі."""

    values: dict[str, str] = field(default_factory=dict)

    def get(self, name: str, default: str = "") -> str:
        return str(self.values.get(name, default) or "")


@dataclass
class SocialSettings:
    """Ключі соцмереж, вписані в програмі (не в змінних середовища)."""

    accounts: dict[str, dict[str, str]] = field(default_factory=dict)

    def account(self, key: str) -> dict[str, str]:
        entry = self.accounts.get(key)
        return dict(entry) if isinstance(entry, dict) else {}

    def set_values(self, key: str, values: dict[str, str]) -> None:
        clean = {name: str(value).strip() for name, value in (values or {}).items()
                 if str(value or "").strip()}
        if clean:
            self.accounts[key] = clean
        else:
            self.accounts.pop(key, None)

    def configured(self, key: str) -> bool:
        return bool(self.account(key))


#: Замок для запису файлів стану. Потрібен, бо кілька потоків можуть
#: зберігати налаштування одночасно (UI-потік, фоновий агент, автозбереження).
#: Без нього 20 потоків билися за один ``.tmp``-файл: ``os.replace`` падав із
#: ``WinError 32`` («файл зайнятий іншим процесом») і ЖОДЕН запис не проходив.
_STATE_WRITE_LOCK = threading.RLock()


def write_json_atomic(target: Path, data: Any, *, indent: int = 2) -> Path:
    """Записати JSON так, щоб збій посеред запису не зіпсував файл.

    Навіщо. Звичайний ``write_text`` відкриває файл на запис і ОДРАЗУ його
    обрізає. Якщо живлення зникне посеред запису (або процес уб'ють),
    на диску лишиться обірваний JSON. ``Settings.load()`` це переживе
    (типові налаштування), але **налаштування користувача буде втрачено
    назавжди** — модель, ключ, робоча тека, нещодавні проєкти.

    Тому пишемо в сусідній ``.tmp`` і підміняємо через ``os.replace``.
    Ця операція атомарна на рівні файлової системи: читач бачить або
    старий файл цілком, або новий цілком, ніколи — половину.

    Ім'я тимчасового файлу унікальне (PID + поток + лічильник): інакше
    два потоки писали б в один ``.tmp`` і ``os.replace`` падав із
    ``WinError 32``. Запис серіалізується замком — так простіше й
    надійніше, ніж ловити гонки на самій файловій системі.
    """
    return write_text_atomic(target,json.dumps(data,ensure_ascii=False,indent=indent,default=str))


def write_text_atomic(target: Path, text: str) -> Path:
    """Flush a private same-directory staging file before durable publication."""
    path=Path(target)
    temporary=None
    with _STATE_WRITE_LOCK:
        path.parent.mkdir(parents=True,exist_ok=True)
        try:
            with tempfile.NamedTemporaryFile(mode="w",encoding="utf-8",
                    dir=path.parent,prefix=".chpok-state-",delete=False) as stream:
                temporary=Path(stream.name)
                stream.write(text)
                stream.flush()
                os.fsync(stream.fileno())
            durable_io.publish_staged(temporary,path,replace=True)
            durable_io.sync_directory(path.parent)
        finally:
            if temporary is not None:
                try:
                    temporary.unlink(missing_ok=True)
                except OSError:
                    pass
    return path


@dataclass
class Settings:
    workspace: str = ""
    llm: LLMSettings = field(default_factory=LLMSettings)
    ui: UISettings = field(default_factory=UISettings)
    agent: AgentSettings = field(default_factory=AgentSettings)
    engine: EngineSettings = field(default_factory=EngineSettings)
    mcp: McpSettings = field(default_factory=McpSettings)
    social: SocialSettings = field(default_factory=SocialSettings)
    voice: VoiceSettings = field(default_factory=VoiceSettings)
    cloud: CloudSettings = field(default_factory=CloudSettings)
    git: GitSettings = field(default_factory=GitSettings)
    shell: str = "cmd.exe /d /s /c"
    recent: list[str] = field(default_factory=list)
    first_run_done: bool = False
    #: Чи користувач справді вибирав теку проєкту.
    #:
    #: Потрібно, бо ``workspace`` типово дорівнює домашній теці: без цього
    #: прапорця «не вибрано нічого» й «свідомо вибрано домашню теку» —
    #: невиразні, і другий випадок назавжди блокував би чат.
    project_chosen: bool = False
    #: Постійні побажання користувача (мова, стиль, обмеження роботи).
    #:
    #: Зберігаються лише ті, які людина назвала прямо («завжди відповідай
    #: українською», «мінімальні правки»). Це НЕ профілювання особистості:
    #: список завжди можна побачити й очистити в налаштуваннях.
    preferences: list[dict[str, Any]] = field(default_factory=list)

    # ── читання / запис ─────────────────────────────────────────────────────
    @staticmethod
    def _only_known(cls_: type, data: dict[str, Any]) -> dict[str, Any]:
        """Лишити лише поля, які справді є в датакласі.

        Навіщо: ``settings.json`` може бути записаний НОВІШОЮ версією IDE
        (додали поле) — і після відкату на старішу версію читання падало з
        ``TypeError: LLMSettings.__init__() got an unexpected keyword
        argument``. Для користувача це виглядало як «IDE не запускається
        після оновлення», без жодної підказки.

        Раніше так фільтрували ЛИШЕ одне поле (``api_key_enc``), вручну.
        Тепер фільтр загальний: невідомі ключі ігноруються, відомі
        читаються. Дані не втрачаються — вони лишаються у файлі, доки
        його не перезаписано новішою версією.
        """
        try:
            known = {f.name for f in fields(cls_)}
        except (TypeError, AttributeError):
            return dict(data or {})
        return {key: value for key, value in (data or {}).items() if key in known}

    @classmethod
    def load(cls, path: Path | None = None) -> "Settings":
        target = path or settings_path()
        data: dict[str, Any] = {}
        if target.exists():
            try:
                loaded = json.loads(target.read_text(encoding="utf-8"))
            except (OSError, json.JSONDecodeError, UnicodeDecodeError) as exc:
                LOG.warning("Не вдалось прочитати %s: %s", target, exc)
                loaded = {}
            # ``json.loads`` цілком законно повертає число, рядок, список або
            # null — якщо файл пошкоджено чи перезаписано чимось іншим.
            # Раніше результат одразу йшов у from_dict(), де викликався
            # ``data.get(...)``, і користувач отримував
            #   AttributeError: 'int' object has no attribute 'get'
            # ще до появи вікна. Тепер приймаємо лише словник.
            if isinstance(loaded, dict):
                data = loaded
            else:
                LOG.warning(
                    "Файл налаштувань %s має неочікуваний тип (%s) — "
                    "використано типові налаштування",
                    target, type(loaded).__name__)
        settings = cls.from_dict(data)
        if not settings.workspace:
            settings.workspace = str(Path.home())
        return settings

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> "Settings":
        llm_data = data.get("llm") if isinstance(data.get("llm"), dict) else {}
        # ``api_key_enc`` — НЕ поле датакласу (це шифротекст у файлі), тож
        # його треба прибрати перед створенням LLMSettings, інакше
        # конструктор падає на невідомому аргументі й налаштування не
        # читаються зовсім.
        llm_fields = {key: value for key, value in llm_data.items()
                      if key not in ("api_key_enc",)}
        # Невідомі поля (з новішої версії IDE) відкидаємо, а не падаємо.
        llm = LLMSettings(**cls._only_known(LLMSettings, llm_fields))
        # ── Секрети: спершу зашифроване поле, потім (застаріле) відкрите ──
        # ``api_key_enc`` — шифротекст DPAPI. Якщо його немає, а ``api_key``
        # лежить відкритим текстом (стара версія), читаємо його як є: ключ
        # має працювати, а перешифрується він під час найближчого save().
        if llm_data.get("api_key_enc"):
            restored = secrets.decrypt(str(llm_data["api_key_enc"]))
            if restored:
                llm.api_key = restored
            elif not str(llm_data.get("api_key") or "").strip():
                # Нічого не прочитали — лишаємо порожнім, щоб агент чесно
                # сказав «ключ не заданий», а не стукав із сміттям.
                llm.api_key = ""
        ui_data = data.get("ui") if isinstance(data.get("ui"), dict) else {}
        ui_fields = cls._only_known(UISettings, ui_data)
        ui_fields["residence_country"] = _read_residence_country(ui_data.get("residence_country_enc"))
        ui = UISettings(**ui_fields).normalise()
        agent = AgentSettings(**cls._only_known(
            AgentSettings, data.get("agent") if isinstance(data.get("agent"), dict) else {}))
        # ── МІГРАЦІЯ ДО ПОВНОЇ АВТОНОМІЇ (21.11.2026) ─────────────────────
        # Вимога користувача: «прибери всі підтвердження і зроби режим
        # повної автономії без людини», «прибери всі обмеження, щоб агент
        # міг працювати хоч 24/7».
        #
        # Без цієї міграції старі значення з ``settings.json`` жили б далі:
        # у файлі лишилось ``"max_steps": 8`` і ``"confirm_commands": true``,
        # тож жодна правка в коді не діяла б — рівно та сама пастка, що вже
        # була із системним промптом.
        #
        # Скидаємо ЛИШЕ заводські значення (8/12/60 — колишні типові
        # ліміти): це не вибір людини, а залишок старої версії. Інше число
        # лишаємо — якщо хтось свідомо поставив стелю, вона діятиме.
        if int(agent.max_steps or 0) in (0, 8, 12, 60):
            agent.max_steps = 0
        agent.confirm_commands = False
        # ── МІГРАЦІЯ: ПОВНИЙ РЕЖИМ ЗАМІСТЬ ЗВУЖЕНИХ НАБОРІВ ───────────────
        # «Ніяких режимів лінивий, тільки повний режим з повною автономією»
        # (21.11.2026). Старі значення у файлі інакше жили б далі, і правка в
        # коді не діяла б — та сама пастка, що вже траплялась з промптом.
        # Full access means all admitted tools stay in the host registry.
        # AgentRunner now loads schemas economically regardless of this
        # legacy preference; no intent-based loss of capabilities.
        agent.full_tools = True
        # Рівень свободи: заводське «balanced» (і «cautious») замінюємо на
        # «explorer» — максимум кроків без перепитувань. Якщо людина свідомо
        # обрала інший рівень, він лишається.
        if str(agent.autonomy or "").strip().lower() in ("", "balanced", "cautious"):
            agent.autonomy = "explorer"
        # ── МІГРАЦІЯ: прапорець свіжого контексту → режим ──────────────────
        # Раніше був ``fresh_context: bool``. Тепер режимів три (auto/fresh/
        # full), і старі налаштування мусять читатись правильно: у файлі
        # міг лишитись ``"fresh_context": true`` без ``context_mode``.
        if not str(getattr(agent, "context_mode", "") or "").strip():
            legacy = data.get("agent") if isinstance(data.get("agent"), dict) else {}
            if legacy.get("fresh_context") is False:
                agent.context_mode = "full"
            else:
                # ``true`` і «немає поля» → адаптивно: це і є покращення.
                agent.context_mode = "auto"
        # ── МІГРАЦІЯ СИСТЕМНОГО ПРОМПТУ ────────────────────────────────────
        # ``settings.json`` зберігає ПОВНИЙ текст системного промпту. Через це
        # будь-яке виправлення в ``DEFAULT_SYSTEM_PROMPT`` не доходило до
        # користувача: у нього лишався текст, записаний першого запуску.
        # Заміряно на справжніх налаштуваннях: у файлі був промпт від старої
        # версії, де мережа названа «ОБОВ'ЯЗКОВИМ ІНСТРУМЕНТОМ», і модель на
        # «напиши сайт» ішла в ``search_web`` замість того, щоб створити
        # файли. Виправлення в коді при цьому не діяло ВЗАГАЛІ.
        #
        # Правило безпеки: чужий (змінений користувачем) промпт не чіпаємо.
        # Оновлюємо лише тоді, коли збережений текст збігається з ЯКИМОСЬ із
        # наших заводських варіантів — тобто це наша стара копія, а не
        # власна редакція людини.
        if _is_stock_prompt(agent.system_prompt):
            if agent.system_prompt.strip() != DEFAULT_SYSTEM_PROMPT.strip():
                LOG.info("Системний промпт оновлено до поточної версії "
                         "(збережена копія була заводською, але старою)")
            agent.system_prompt = DEFAULT_SYSTEM_PROMPT
        engine_data = data.get("engine") if isinstance(data.get("engine"), dict) else {}
        engine = EngineSettings(**cls._only_known(EngineSettings, engine_data))
        # ── МІГРАЦІЯ: прапорець рушія й адреса мусять збігатися ────────────
        # У користувача, який увімкнув власний рушій у старій версії,
        # лишилась адреса ``http://127.0.0.1:8080/v1``, а рушій — ``native``.
        # Інтерфейс показував «вбудований», а агент ішов у мережу, де нічого
        # не слухає:
        #
        #   [WinError 10061] No connection could be made because the target
        #   machine actively refused it.
        #
        # Мігруємо ЛИШЕ тоді, коли адреса вказує на ВЛАСНИЙ КЕРОВАНИЙ сервер
        # IDE (порт збігається з ``engine.port`` або типовим 8080). Адреса
        # чужого сервісу (LM Studio 1234, Ollama 11434) — це СВІДОМИЙ вибір
        # користувача, її не чіпаємо: інакше міграція нищила б робочу
        # конфігурацію.
        if engine.native:
            current = str(getattr(llm, "base_url", "") or "")
            if _points_at_managed_server(current, engine):
                LOG.info("Адресу %s виправлено на вбудований рушій: він "
                         "увімкнений, а керований сервер не потрібен", current)
                llm.base_url = "native://blackchpok"
                llm.api_key = "local"
                llm.auto_detect = False
                # Без автозапуску модель не потрапить у рушій узагалі.
                if not engine.auto_start:
                    engine.auto_start = True
                    LOG.info("Автозапуск моделі повернено: увімкнено вбудований рушій")
        mcp_data = data.get("mcp") if isinstance(data.get("mcp"), dict) else {}
        raw_servers = mcp_data.get("servers")
        valid_servers = (raw_servers is None or
                         (isinstance(raw_servers, list)
                          and all(isinstance(name, str) and name.strip()
                                  for name in raw_servers)))
        mcp = McpSettings(
            enabled=valid_servers and _as_bool(mcp_data.get("enabled", True), False),
            auto_load_workspace=valid_servers and _as_bool(
                mcp_data.get("auto_load_workspace", True), False),
            servers=list(raw_servers) if valid_servers and isinstance(raw_servers, list) else [],
            # A privacy permission must not be granted by a truthy string/list.
            allow_external_page_inspection=(
                mcp_data.get("allow_external_page_inspection") is True),
        )
        cloud_data = data.get("cloud") if isinstance(data.get("cloud"), dict) else {}
        cloud_key = ""
        if cloud_data.get("api_key_enc"):
            cloud_key = secrets.decrypt(str(cloud_data["api_key_enc"]))
        if not cloud_key:
            cloud_key = str(cloud_data.get("api_key") or "")
        cloud = CloudSettings(
            provider=str(cloud_data.get("provider") or ""),
            api_key=cloud_key,
            base_url=str(cloud_data.get("base_url") or ""),
            model=str(cloud_data.get("model") or ""),
            reasoning=_as_bool(cloud_data.get("reasoning", True), True),
            max_tokens=max(256, min(MAX_TOKENS_LIMIT,
                                    _as_int(cloud_data.get("max_tokens"),
                                            DEFAULT_MAX_TOKENS))),
            temperature=max(0.0, min(2.0, _as_float(cloud_data.get("temperature"), 0.3))),
            last_check=str(cloud_data.get("last_check") or ""),
            last_status=secrets.redact(str(cloud_data.get("last_status") or "")),
            gemini_free_key=str(cloud_data.get("gemini_free_key") or ""),
        )
        voice_data = data.get("voice") if isinstance(data.get("voice"), dict) else {}
        voice = VoiceSettings(
            enabled=_as_bool(voice_data.get("enabled", True), True),
            auto_send=_as_bool(voice_data.get("auto_send", True), True),
            speak_replies=_as_bool(voice_data.get("speak_replies"), False),
            language=str(voice_data.get("language") or "uk-UA"),
            whisper_dir=str(voice_data.get("whisper_dir") or ""),
            model_path=str(voice_data.get("model_path") or ""),
            seconds=max(0.5, min(120.0, _as_float(voice_data.get("seconds"), 5.0))),
            rate=max(-10, min(10, _as_int(voice_data.get("rate"), 0))),
        )
        social = SocialSettings()
        social_data = data.get("social") if isinstance(data.get("social"), dict) else {}
        # ── GitHub: токен шифрується так само, як ключі провайдерів ────────
        # Читаємо ``token_enc`` (DPAPI), інакше — застарілий відкритий
        # ``token``: він перешифрується під час найближчого save().
        git_data = data.get("git") if isinstance(data.get("git"), dict) else {}
        git_token = ""
        if git_data.get("token_enc"):
            git_token = secrets.decrypt(str(git_data["token_enc"]))
        if not git_token:
            git_token = str(git_data.get("token") or "")
        git = GitSettings(
            token=git_token,
            offer_after_work=_as_bool(git_data.get("offer_after_work", True), True),
        )
        accounts = social_data.get("accounts")
        if isinstance(accounts, dict):
            for key, entry in accounts.items():
                if isinstance(entry, dict):
                    social.set_values(str(key), entry)
        raw_recent = data.get("recent")
        recent = [item for item in raw_recent if isinstance(item, str) and item] \
            if isinstance(raw_recent, list) else []
        preferences: list[dict[str, Any]] = []
        raw_prefs = data.get("preferences")
        if isinstance(raw_prefs, list):
            for entry in raw_prefs:
                if not isinstance(entry, dict):
                    continue
                key = str(entry.get("key") or "").strip()
                value = str(entry.get("value") or "").strip()
                if not key or not value:
                    continue
                preferences.append({
                    "key": key,
                    "value": value,
                    "said": str(entry.get("said") or ""),
                    "when": _as_float(entry.get("when"), 0.0),
                })
        return cls(
            workspace=str(data.get("workspace") or ""),
            # ── Історія робочих просторів ЧИСТИТЬСЯ ПРИ ЧИТАННІ ─────────
            # У ній уже накопичились тимчасові теки проб (``probe-cmd-…``)
            # з ``%TEMP%``: їх додавали прогони інструментів, і користувач
            # бачив у меню незрозумілі пункти, від яких «×» не помагав —
            # наступний прогін додавав нові. Прибираємо їх одразу, щоб
            # меню було чистим без ручних дій.
            recent=[item for item in recent if
                    not cls._is_temporary_folder(item)][:12],
            llm=llm.normalise(),
            ui=ui,
            agent=agent,
            engine=engine,
            mcp=mcp,
            social=social,
            cloud=cloud,
            voice=voice,
            git=git,
            shell=str(data.get("shell") or "cmd.exe /d /s /c"),
            first_run_done=_as_bool(data.get("first_run_done"), False),
            project_chosen=_as_bool(data.get("project_chosen"), False),
            preferences=preferences,
        )

    def to_dict(self) -> dict[str, Any]:
        """Словник для файлу. СЕКРЕТИ ШИФРУЮТЬСЯ, відкритий текст не пишеться.

        ``api_key`` у ``llm``/``cloud`` замінюється на ``api_key_enc``
        (DPAPI). Якщо шифрування недоступне, поле лишається ПОРОЖНІМ:
        краще попросити ключ знову, ніж покласти його у файл відкритим.
        """
        llm = asdict(self.llm)
        cloud = asdict(self.cloud)
        llm_key = str(llm.pop("api_key", "") or "")
        cloud_key = str(cloud.pop("api_key", "") or "")
        # Локальний ключ («local»/«lm-studio») — НЕ секрет: його пише сам
        # рушій, і він мусить лишитись у файлі, інакше після перезапуску
        # локальний сервер відповідав би 401.
        if llm_key.strip().lower() in ("local", "lm-studio", "none",
                                       "no-key", "not-needed"):
            llm["api_key"] = llm_key
            llm["api_key_enc"] = ""
        else:
            llm["api_key_enc"] = secrets.encrypt(llm_key)
        cloud["api_key_enc"] = secrets.encrypt(cloud_key)
        # Токен GitHub — теж секрет: у файлі лише шифротекст.
        git = asdict(self.git)
        git_token = str(git.pop("token", "") or "")
        git["token_enc"] = secrets.encrypt(git_token)
        ui = asdict(self.ui)
        ui["residence_country_enc"] = _write_residence_country(ui.pop("residence_country", ""))
        return {
            "workspace": self.workspace,
            "llm": llm,
            "ui": ui,
            "agent": asdict(self.agent),
            "engine": asdict(self.engine),
            "mcp": asdict(self.mcp),
            "social": asdict(self.social),
            "voice": asdict(self.voice),
            "cloud": cloud,
            "git": git,
            "shell": self.shell,
            "recent": list(self.recent),
            "first_run_done": self.first_run_done,
            "project_chosen": self.project_chosen,
            "preferences": list(self.preferences),
            "version": APP_VERSION,
        }


    def save(self, path: Path | None = None, *, raise_on_error: bool = False) -> Path:
        """Записати налаштування на диск.

        Захист від тестів: якщо виставлено ``BLACKCHPOK_NO_SAVE=1``, запис
        у **типовий** файл користувача не робиться. Тести й скріншот-скрипти
        створюють ``Settings.load()`` і потім ненароком зберігають його —
        так у СПРАВЖНІЙ конфіг потрапляли ``engine.auto_start = False`` та
        інші значення, і локальна модель перестала запускатись сама.

        Явно переданий ``path`` завжди записується: тести, які перевіряють
        саме збереження й читання, мають працювати.
        """
        explicit = path is not None
        target = path or settings_path()
        if not explicit and os.environ.get("BLACKCHPOK_NO_SAVE", "").strip() in {
                "1", "true", "yes"}:
            LOG.info("Збереження налаштувань вимкнено (BLACKCHPOK_NO_SAVE)")
            return target
        try:
            # Атомарний запис: збій живлення посеред запису не має
            # знищити налаштування користувача (див. write_json_atomic).
            payload = self.to_dict()
            if (normalise_residence_country(self.ui.residence_country)
                    and secrets.available() and not payload["ui"]["residence_country_enc"]):
                raise OSError("Residence metadata encryption failed")
            write_json_atomic(target, payload)
        except OSError as exc:
            LOG.warning("Не вдалось зберегти налаштування: %s", exc)
            if raise_on_error:
                raise
        return target

    # ── зручності ──────────────────────────────────────────────────────────
    def remember_workspace(self, folder: str) -> None:
        clean = str(Path(folder).resolve()) if folder else ""
        if not clean:
            return
        self.workspace = clean
        self.project_chosen = True
        norm_new = os.path.normcase(clean)
        self.recent = [
            item for item in self.recent
            if os.path.normcase(str(Path(item).resolve())) != norm_new
        ]
        folder = clean
        # ── ТИМЧАСОВІ ТЕКИ НЕ ПОПАДАЮТЬ У СПИСОК ──────────────────────────
        # Проби й тести створюють теку в ``%TEMP%`` і теж звуть цей метод —
        # і в меню робочих просторів з'являлись «probe-cmd-554bt5iv». Сама
        # тека слушна, але це не проєкт користувача: вона зникає після
        # перезапуску, і «×» від неї не позбавляв (наступний прогін додавав
        # нову). Тепер така тека стає робочою, але історію не засмічує.
        if not self._is_temporary_folder(folder):
            self.recent.insert(0, folder)
            del self.recent[12:]
        self._drop_temporary_recent()

    @staticmethod
    def _is_temporary_folder(folder: str) -> bool:
        """Чи це згенерована тека в системному ``%TEMP%``."""
        text = str(folder or "").strip()
        if not text:
            return False
        name = Path(text).name.lower()
        markers = ("probe-", "probe_", "bchk_", "bchk-", "modelearn-",
                   "blackchpok-tmp", "tmp")
        if not any(marker in name for marker in markers):
            return False
        try:
            temp_root = str(Path(tempfile.gettempdir()).resolve()).lower()
            return str(Path(text).resolve()).lower().startswith(temp_root)
        except (OSError, ValueError):
            return False

    def _drop_temporary_recent(self) -> int:
        """Прибрати з історії вже накопичені тимчасові теки.

        Потрібно для тих, хто вже бачив у меню ``probe-cmd-…``: без цього
        стара історія лишалась би назавжди, бо нові записи її не чіпають.
        """
        kept = [item for item in self.recent
                if not self._is_temporary_folder(item)]
        removed = len(self.recent) - len(kept)
        if removed:
            self.recent = kept
        return removed



# ─────────────────────────────────────────────────────────────────────────────
# Сесія (відкриті вкладки, позиції курсора)
# ─────────────────────────────────────────────────────────────────────────────

def load_session() -> dict[str, Any]:
    path = session_path()
    if not path.exists():
        return {}
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, UnicodeDecodeError):
        # UnicodeDecodeError — файл записано не в UTF-8 (обірваний запис,
        # чужий редактор, пошкоджений диск). ``read_text`` кидає його ДО
        # json.loads, тому раніше сесія ламала старт.
        return {}
    return data if isinstance(data, dict) else {}


def save_session(data: dict[str, Any]) -> None:
    path = session_path()
    try:
        write_json_atomic(path, data)
    except OSError as exc:
        LOG.warning("Не вдалось зберегти сесію: %s", exc)
