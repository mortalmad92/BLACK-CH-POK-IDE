"""Безкоштовні ШІ через вбудований браузер: чужа відповідь як другий голос.

Навіщо це потрібно. Локальна модель слабка саме там, де треба широких знань
або акуратного міркування, а платне API скорочується. Водночас у браузері
вже відкриваються безкоштовні чати (їхні вебверсії), і брати їхню відповідь
можна без ключа й без білінгу — так само, як це робить людина руками.

Що тут є:

1. **Реєстр провайдерів** (:data:`PROVIDERS`) — адреса, поля вводу й
   відповіді. Кожен провайдер описано СЕЛЕКТОРАМИ, а не «магією»: якщо сайт
   змінить розмітку, правиться один рядок.
2. **Опитування відповіді** (:func:`poll_answer`) — вебчат відповідає
   потоково, тому читаємо, доки текст не перестане змінюватись.
3. **Об'єднання кількох відповідей** (:func:`combine`) — не «взяти першу», а
   зібрати спільне й позначити розбіжності. Це те, що справді покращує
   роботу: одна модель помиляється впевнено, дві — рідше однаково.
4. **Запис у пам'ять** — те саме залізне правило, що й для ``search_web``:
   отримане знання лягає в NEUROMESH і доступне в інших чатах.

Чесно про межі. Це НЕ обхід захисту й не автоматизація входу: модуль працює
лише з тим браузером, який людина вже відкрила й де вона вже ввійшла, і не
зберігає жодних облікових даних. Якщо доступ до провайдера недоступний —
повертається чесна причина, а не вигадана відповідь.

Модуль не тягне tkinter: він працює з переданою CDP-сесією, тому його можна
перевірити підробленою сесією без жодного вікна й без мережі.
"""

from __future__ import annotations

import logging
import re
import threading
import time
from dataclasses import dataclass, field
from typing import Any, Callable, Iterable, Sequence

__all__ = [
    "Answer",
    "CONSENT_SELECTORS",
    "CONSENT_TEXTS",
    "Consensus",
    "Provider",
    "PROVIDERS",
    "ask",
    "combine",
    "dismiss_consent",
    "memories_for",
    "page_text_tail",
    "poll_answer",
    "provider",
    "provider_names",
    "read_answer",
    "submit_prompt",
]

LOG = logging.getLogger("blackchpok.web_ai")

#: Скільки секунд максимум чекаємо на відповідь у браузері.
ANSWER_TIMEOUT = 90.0

#: Як часто перечитуємо текст відповіді (секунди).
POLL_INTERVAL = 1.5

#: Скільки разів поспіль текст має не змінюватись, щоб вважати відповідь
#: завершеною. Два — бо стрімінг іноді «завмирає» на мілісекунди.
STABLE_ROUNDS = 3

#: Мінімальна довжина відповіді, щоб вважати її придатною.
MIN_ANSWER_CHARS = 40


@dataclass(frozen=True)
class Provider:
    """Один безкоштовний вебчат, до якого можна звернутись через браузер."""

    key: str
    label: str
    #: Адреса нового чату.
    url: str
    #: Селектор поля вводу (textarea, contenteditable тощо).
    input_selector: str
    #: Селектори блоків із відповіддю (найновіший — останній).
    answer_selector: str
    #: Чи потрібен вхід у акаунт (для честного повідомлення людині).
    needs_login: bool = True
    #: Чи можна надсилати Enter замість кліку (деякі сайти не мають кнопки).
    send_with_enter: bool = True

    def describe(self) -> str:
        login = "потрібен вхід" if self.needs_login else "без входу"
        return f"{self.label} ({login})"


#: Реєстр провайдерів.
#:
#: Селектори навмисно перелічені через кому: розмітка цих сайтів змінюється,
#: і запасний варіант майже завжди знаходиться. Якщо не знайшлось нічого —
#: повертається чесна причина «розмітка змінилась», а не порожній текст.
PROVIDERS: tuple[Provider, ...] = (
    Provider(
        key="duckduckgo",
        label="DuckDuckGo AI Chat",
        url="https://duckduckgo.com/?q=DuckDuckGo+AI+Chat&ia=chat",
        input_selector="textarea, [contenteditable='true'], input[type='text']",
        answer_selector=("[data-testid='ai-chat-answer'], .ai-chat-answer, "
                         "div[class*='answer']"),
        needs_login=False,
    ),
    Provider(
        key="perplexity",
        label="Perplexity",
        url="https://www.perplexity.ai/",
        input_selector="textarea, [contenteditable='true']",
        answer_selector=("[data-testid='answer'], .prose, "
                         "div[class*='Answer']"),
    ),
    Provider(
        key="chatgpt",
        label="ChatGPT",
        url="https://chatgpt.com/",
        input_selector="#prompt-textarea, textarea, [contenteditable='true']",
        answer_selector="[data-message-author-role='assistant'], .markdown",
    ),
    Provider(
        key="gemini",
        label="Gemini",
        url="https://gemini.google.com/app",
        input_selector="rich-textarea [contenteditable='true'], textarea",
        answer_selector="message-content, .model-response-text",
    ),
)

_BY_KEY: dict[str, Provider] = {item.key: item for item in PROVIDERS}


def provider_names() -> list[str]:
    """Ключі доступних провайдерів (для налаштувань і журналу)."""
    return [item.key for item in PROVIDERS]


def provider(key: str) -> Provider | None:
    """Провайдер за ключем (``None``, якщо такого немає)."""
    return _BY_KEY.get(str(key or "").strip().lower())


@dataclass
class Answer:
    """Одна відповідь, отримана з браузера."""

    provider: str
    text: str = ""
    ok: bool = True
    error: str = ""
    seconds: float = 0.0

    def is_useful(self) -> bool:
        return self.ok and len(" ".join(self.text.split())) >= MIN_ANSWER_CHARS


@dataclass
class Consensus:
    """Результат об'єднання кількох відповідей."""

    text: str = ""
    #: Провайдери, чиї відповіді справді ввійшли.
    used: list[str] = field(default_factory=list)
    #: Провайдери, які не дали відповіді (з причиною).
    failed: list[str] = field(default_factory=list)
    #: Чи знайшлися розбіжності між відповідями.
    disagreement: bool = False

    def describe(self) -> str:
        parts = [f"відповідей: {len(self.used)}"]
        if self.failed:
            parts.append(f"не вдалось: {len(self.failed)}")
        if self.disagreement:
            parts.append("є розбіжності")
        return ", ".join(parts)


def _clean(text: str) -> str:
    body = " ".join(str(text or "").split())
    # Прибираємо типові «службові» хвости вебчатів: вони не є знанням.
    for suffix in ("Copy", "Regenerate", "Скопіювати", "Регенерувати",
                   "Share", "Поділитися"):
        if body.endswith(suffix):
            body = body[: -len(suffix)].strip()
    return body


#: Кнопки згоди/прийняття, які блокують чат.
#:
#: Перевірено наживо 21.11.2026: DuckDuckGo показує вікно «Натиснувши
#: «Продовжити», ви погоджуєтеся…» — запит вводився у поле, але не
#: надсилався, і агент чекав 90 секунд на відповідь, якої не буде.
#: Це не «обхід захисту»: ми натискаємо ту саму кнопку, яку натиснула б
#: людина, і лише для власного браузера користувача.
CONSENT_TEXTS: tuple[str, ...] = (
    "Продовжити", "Прийняти", "Прийняти все", "Погоджуюсь", "Згоден",
    "Accept", "Accept all", "I agree", "Continue", "Got it", "OK",
)

#: Селектори кнопок згоди (у порядку спроби).
CONSENT_SELECTORS: tuple[str, ...] = (
    "button[aria-label*='Accept']", "button[aria-label*='Прийняти']",
    "button[data-testid*='accept']", "button[class*='accept']",
    "button[class*='consent']", "button[class*='agree']",
)

#: Скільки секунд чекати після натискання згоди.
CONSENT_WAIT = 3.0


def dismiss_consent(session: Any, *, sleep: Callable[[float], None] = time.sleep) -> str:
    """Прибрати вікно згоди, якщо воно блокує чат.

    Повертає текст натиснутої кнопки (порожній рядок — вікна не було).
    Спершу пробуємо селектори, потім — кнопку за ТЕКСТОМ: саме так воно
    виглядає на DuckDuckGo (``<button>Продовжити</button>``).
    """
    # 1. Селектори.
    for selector in CONSENT_SELECTORS:
        try:
            if session.click_selector(selector):
                sleep(CONSENT_WAIT)
                return selector
        except Exception:                        # noqa: BLE001
            continue
    # 2. За текстом кнопки (точний збіг, без підрядків).
    for text in CONSENT_TEXTS:
        script = (
            "(function(){"
            "const want=" + repr(text) + ".toLowerCase();"
            "const nodes=document.querySelectorAll("
            "'button, [role=\"button\"], a');"
            "for(const node of nodes){"
            "const label=(node.innerText||node.textContent||'').trim().toLowerCase();"
            "if(label===want){node.click();return label;}}"
            "return '';})()"
        )
        try:
            clicked = session.evaluate(script)
        except Exception:                        # noqa: BLE001
            continue
        if clicked:
            sleep(CONSENT_WAIT)
            return str(clicked)
    return ""


def read_answer(session: Any, spec: Provider) -> str:
    """Прочитати поточний текст відповіді зі сторінки.

    Беремо ОСТАННІЙ знайдений блок: у вебчаті відповідей може бути кілька
    (історія), і саме останній належить поточному запиту.
    """
    script = (
        "(function(){"
        f"const nodes=document.querySelectorAll({spec.answer_selector!r});"
        "if(!nodes.length)return '';"
        "const last=nodes[nodes.length-1];"
        "return (last.innerText||last.textContent||'').trim();"
        "})()"
    )
    try:
        value = session.evaluate(script)
    except Exception:                            # noqa: BLE001
        LOG.debug("Відповідь із браузера не прочитано", exc_info=True)
        return ""
    return _clean(value if isinstance(value, str) else str(value or ""))


def page_text_tail(session: Any, *, limit: int = 700) -> str:
    """Останній текст сторінки — для чесної причини невдачі."""
    try:
        value = session.evaluate(
            "(function(){const b=document.body;if(!b)return '';"
            "return (b.innerText||'').slice(-"
            + str(max(100, int(limit))) + ");})()")
    except Exception:                            # noqa: BLE001
        return ""
    return _clean(value if isinstance(value, str) else str(value or ""))


def submit_prompt(session: Any, spec: Provider, prompt: str) -> bool:
    """Ввести запит у поле й надіслати його.

    Два кроки замість одного: ``click_selector`` фокусує поле, ``type_text``
    набирає текст, ``press_key`` надсилає. Саме так поводиться людина, і це
    працює навіть там, де кнопка «надіслати» з'являється лише після вводу.
    """
    body = str(prompt or "").strip()
    if not body:
        return False
    try:
        if not session.click_selector(spec.input_selector):
            return False
        if not session.type_text(body):
            return False
        if spec.send_with_enter:
            return bool(session.press_key("Enter"))
        return True
    except Exception:                            # noqa: BLE001
        LOG.debug("Запит у браузері не надіслано", exc_info=True)
        return False


def poll_answer(session: Any, spec: Provider, *,
                timeout: float = ANSWER_TIMEOUT,
                interval: float = POLL_INTERVAL,
                sleep: Callable[[float], None] = time.sleep) -> Answer:
    """Дочекатись відповіді: читаємо, доки текст не перестане змінюватись.

    ``sleep`` передається параметром — так тест перевіряє логіку без
    реального очікування (і без 90 секунд на прогін).
    """
    started = time.time()
    last = ""
    stable = 0
    while time.time() - started < timeout:
        sleep(interval)
        current = read_answer(session, spec)
        if current and current == last:
            stable += 1
            if stable >= STABLE_ROUNDS:
                return Answer(provider=spec.key, text=current,
                              seconds=round(time.time() - started, 1))
        else:
            stable = 0
        # ``last`` оновлюємо ЗАВЖДИ, коли прийшов непорожній текст: інакше
        # після таймауту поверталась порожнеча, хоч частину відповіді
        # браузер уже показав (перевірено тестом на частковій відповіді).
        if current:
            last = current
    if last:
        # Час вийшов, але текст є — віддаємо його з поміткою, що він може
        # бути неповним. Це краще, ніж порожнеча.
        return Answer(provider=spec.key, text=last, ok=True,
                      error="відповідь може бути неповною (таймаут)",
                      seconds=round(time.time() - started, 1))
    return Answer(provider=spec.key, ok=False,
                  error="відповіді не дочекались (розмітка змінилась або "
                        "потрібен вхід)",
                  seconds=round(time.time() - started, 1))


def ask(session: Any, spec: Provider, prompt: str, *,
        timeout: float = ANSWER_TIMEOUT,
        navigate: Callable[[str], bool] | None = None,
        sleep: Callable[[float], None] = time.sleep) -> Answer:
    """Спитати один вебчат: відкрити, прибрати згоду, надіслати, дочекатись."""
    if navigate is not None:
        try:
            navigate(spec.url)
        except Exception:                        # noqa: BLE001
            return Answer(provider=spec.key, ok=False,
                          error="сторінку не відкрито")
    # ── Вікно згоди ───────────────────────────────────────────────────────
    # Перевірено наживо: без цього кроку запит лягав у поле, але не
    # надсилався, і агент чекав 90 секунд на відповідь, якої не буде.
    try:
        dismissed = dismiss_consent(session, sleep=sleep)
    except Exception:                            # noqa: BLE001
        dismissed = ""
    if dismissed:
        LOG.info("Вікно згоди закрито: %s", dismissed)
    if not submit_prompt(session, spec, prompt):
        return Answer(provider=spec.key, ok=False,
                      error="поле вводу не знайдено (розмітка змінилась або "
                            "потрібен вхід)")
    return poll_answer(session, spec, timeout=timeout, sleep=sleep)


#: Ознаки того, що дві відповіді суперечать одна одній.
_CONFLICT_WORDS = (
    "не ", "ні ", "never", "not ", "incorrect", "wrong", "помилк",
)

_NUMBER = re.compile(r"\d[\d\s.,]*")


def _numbers(text: str) -> set[str]:
    """Числа з тексту (нормалізовані) — головні «факти», які порівнюємо."""
    found: set[str] = set()
    for match in _NUMBER.findall(text or ""):
        clean = match.strip().strip(".,").replace(" ", "")
        if len(clean) >= 2:
            found.add(clean)
    return found


def combine(answers: Sequence[Answer], *,
            limit_chars: int = 1200) -> Consensus:
    """Об'єднати кілька відповідей у звіт для моделі.

    Навіщо не «взяти першу». Одна модель помиляється впевнено; дві різні —
    рідше помиляються ОДНАКОВО. Тому:

    * якщо відповідь одна — віддаємо її як є;
    * якщо кілька — беремо найдовшу як основу й додаємо те, чого в ній
      немає (за збігом чисел і ключових слів);
    * розбіжність у ЧИСЛАХ позначаємо окремо: саме на числах модель
      вигадує найвпевненіше.
    """
    useful = [item for item in answers if item.is_useful()]
    failed = [f"{item.provider}: {item.error or 'порожньо'}"
              for item in answers if not item.is_useful()]
    if not useful:
        return Consensus(failed=failed)

    usable = sorted(useful, key=lambda item: -len(item.text))
    base = usable[0]
    numbers = _numbers(base.text)
    conflicts: list[str] = []
    extras: list[str] = []
    for other in usable[1:]:
        other_numbers = _numbers(other.text)
        # Числа, яких немає в основі й немає в інших, — це саме та розбіжність,
        # через яку варто показати обидві відповіді.
        only_here = other_numbers - numbers
        if only_here and len(only_here) >= 1:
            conflicts.append(other.provider)
            extras.append(f"[{other.provider}] {other.text[:limit_chars]}")
        numbers |= other_numbers

    parts = [base.text[:limit_chars]]
    if extras:
        parts.append("Інші відповіді (є розбіжності — перевір):")
        parts.extend(extras)
    if conflicts:
        # Явно кажемо моделі, що тут треба перевірити, а не вірити наосліп.
        # Перевірка стоїть на ``conflicts``, а не на пошуку слів у тексті:
        # раніше слово «не» в самій відповіді скасовувало попередження, і
        # модель отримувала суперечливі числа без жодної позначки.
        parts.append("УВАГА: відповіді розходяться в числах або фактах. "
                     "Познач, чого не знаєш, і не вигадуй.")
    text = "\n\n".join(parts)
    return Consensus(text=text, used=[item.provider for item in useful],
                     failed=failed, disagreement=bool(conflicts))


def memories_for(consensus: Consensus) -> list[str]:
    """Твердження для довгострокової пам'яті (те саме залізне правило)."""
    if not consensus.text.strip():
        return []
    source = ", ".join(consensus.used) or "браузер"
    body = consensus.text.strip()
    if len(body) > 1200:
        body = body[:1199] + "…"
    return [f"Відповідь безкоштовного ШІ ({source}): {body}"]


# Public API lessons: outbound payload is exclusively a built-in public
# question, never an agent-generated query or any local/private context.
DREAM_API_TOPICS = {
    "python-defaults": (
        "In Python, are default argument expressions evaluated once at function definition or at every call? Reply with exactly: once or every call.",
        "once",
        "Python evaluates default argument expressions when a function is defined. Use None and initialize a fresh mutable object inside the function."),
    "sqlite-rollback": (
        "Which SQLite SQL command undoes an uncommitted transaction? Reply with the command name only.",
        "rollback",
        "SQLite ROLLBACK undoes an uncommitted transaction."),
}


# The project's own reviewed data catalog may change without an IDE update.
# Arbitrary search results are candidates, never authority to contact a host.
DREAM_API_SEEDS = (
    ("kilo", "ai-gateway.kilo.ai", "/api/v1", "suffix"),
    ("blockrun", "blockrun.ai", "/api/v1", "billing"),
)
# Only these public, constant task descriptors leave the computer. The
# model cannot encode source files, prompts, paths or secrets in free text.
CONSULT_LANGUAGES = ("python", "javascript", "typescript", "rust", "go", "sql", "general")
CONSULT_TASKS = {
    "rust_review": (
        "Review these synthetic Rust migration defects: an empty lock implementation (stub), "
        "a Unix-only import on Windows (platform), unchecked unsafe blocks (unsafe), "
        "an unwrap on an error path (panic), and omitted public functions (missing). "
        "Rank the risks for correction, highest first. Reply only with a comma-separated "
        "permutation of stub,platform,unsafe,panic,missing."),
    "algorithm": "Suggest a small pure function for a typical search or sorting task.",
    "architecture": "Outline a modular application architecture and its tradeoffs.",
    "testing": "Suggest unit and regression test patterns with synthetic fixtures.",
    "debugging": "Suggest systematic debugging strategies for common runtime errors.",
    "performance": "Suggest safe profiling and performance optimization techniques.",
    "ui": "Suggest responsive UI component patterns and accessibility checks.",
    "database": "Suggest safe transactional data access and migration patterns.",
    "parsing": "Suggest a robust parser and input validation with synthetic examples.",
    "concurrency": "Suggest bounded concurrency and cancellation patterns.",
    "security": "Suggest defensive input validation and least-privilege patterns.",
    "planning": "Suggest generic dependency-aware task decomposition, acceptance criteria, and priority scheduling using synthetic examples.",
    "recovery": "Suggest generic durable checkpoint, retry, and idempotent recovery patterns for interrupted autonomous tasks using synthetic examples.",
}
# Fixed public specifications: no project text or destination leaves the host.
FREE_FILE_TASKS = {
    "binary_search": "run(values, target): index in sorted values or -1",
    "deduplicate": "run(values): distinct hashable values preserving order",
    "frequency": "run(values): dictionary of hashable values and counts",
    "merge_sorted": "run(left, right): merged sorted lists",
    "paginate": "run(values, offset, size): slice with nonnegative offset and size",
    "moving_average": "run(values, size): full-window averages; empty if invalid size",
    "group_records": "run(records, key): group dictionaries by a required hashable field",
    "validate_range": "run(value, minimum, maximum): inclusive range check",
}
FREE_FILE_SYSTEM = ("Return only complete Python source: one function named run. "
                    "Pure data processing only; no imports, attributes, dynamic calls, "
                    "file/network/OS access, secrets, hidden actions or tool calls. "
                    "Use assignments, if, for, return, basic arithmetic, lists/dicts, indexing/slices, "
                    "and only range, enumerate, zip, len, sum, sorted, min, max, all, any, abs, list, tuple, dict. "
                    "No while, comprehensions, methods, augmented assignment or input mutation. "
                    "Use list concatenation instead of append.")
_DREAM_MODEL_ID = re.compile(r"[A-Za-z0-9][A-Za-z0-9._:/+-]{0,159}")
_DREAM_HOST = re.compile(r"(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}")
_DREAM_CATALOG_PATH = "/mortalmad92/BLACK-CH-POK-IDE/STABLE/docs/free_ai_providers.json"


class DreamApiError(ValueError):
    def __init__(self, message, retry_after=0):
        super().__init__(message)
        self.retry_after = retry_after


def connection_recovery(reason, *, catalog=False):
    """Return a fixed safe action, minimum retry seconds, and scope.

    Provider error bodies are never interpreted as instructions.
    """
    if reason in ("HTTP 401", "HTTP 403", "HTTP 407", "Credential destination refused"):
        return "authorization", 900, "endpoint"
    if reason == "HTTP 402":
        return "free_access", 1800, "endpoint"
    if reason == "HTTP 429":
        return "quota", 120, "endpoint"
    if reason in ("HTTP 404", "HTTP 410", "HTTP 405"):
        return "catalog", 300 if catalog else 0, "endpoint" if catalog else "model"
    if reason in ("HTTP 400", "HTTP 406", "HTTP 415", "HTTP 422", "HTTP 501"):
        return "format", 120 if catalog else 0, "endpoint" if catalog else "model"
    if reason in ("gaierror", "DNS resolution failed"):
        return "dns", 120, "endpoint"
    if reason in ("TLS certificate rejected", "TLS handshake failed", "SSLCertVerificationError", "SSLError"):
        return "tls", 900, "endpoint"
    if reason in ("Non-public network target", "Network request not admitted", "Guardian rejected consultation"):
        return "security", 1800, "endpoint"
    if reason in ("network timeout", "TimeoutError", "Connection unavailable",
                  "ConnectionError", "ConnectionResetError", "ConnectionRefusedError",
                  "HTTP 408", "HTTP 500", "HTTP 502", "HTTP 503", "HTTP 504"):
        return "reconnect", 15, "endpoint"
    if reason in ("Invalid model catalog", "No free text models", "No anonymous text models"):
        return "catalog", 300, "endpoint"
    if reason in ("Empty peer text", "Incomplete peer draft", "Incomplete or unexpected peer draft",
                  "Peer draft not admitted", "Peer attempted tool dispatch"):
        return "model", 0, "model"
    return "recheck", 60, "endpoint"


def connection_reason(exc):
    import socket
    import ssl
    if isinstance(exc, socket.gaierror):
        return "DNS resolution failed"
    if isinstance(exc, ssl.SSLCertVerificationError):
        return "TLS certificate rejected"
    if isinstance(exc, ssl.SSLError):
        return "TLS handshake failed"
    if isinstance(exc, TimeoutError):
        return "network timeout"
    if isinstance(exc, DreamApiError):
        reason = str(exc)
        if re.fullmatch(r"HTTP [1-5][0-9]{2}", reason) or reason in (
                "DNS resolution failed", "TLS certificate rejected", "TLS handshake failed",
                "Connection unavailable", "Non-public network target", "Network request not admitted",
                "Credential destination refused", "Guardian rejected consultation",
                "Invalid model catalog", "No free text models", "No anonymous text models",
                "Response unavailable", "Synthetic review probe refused", "Free completion probe refused"):
            return reason
    return type(exc).__name__


def _migration_stream(response, gemini, sample, should_stop, deadline):
    """Reassemble bounded text-only SSE into the existing validated response shape."""
    import json
    remaining = 512 * 1024
    parts, finish, model, usage = [], None, None, {}
    try:
        while True:
            if should_stop() or time.monotonic() >= deadline:
                raise DreamApiError("Paused")
            line = response.readline(remaining + 1)
            remaining -= len(line)
            if remaining < 0:
                raise DreamApiError("Response unavailable")
            if not line:
                break
            if not line.startswith(b"data:"):
                continue
            raw = line[5:].strip()
            if raw == b"[DONE]":
                break
            packet = json.loads(raw)
            if not isinstance(packet, dict) or "error" in packet:
                raise DreamApiError("Invalid stream")
            if packet.get("model"):
                if model is not None and model != packet["model"]:
                    raise DreamApiError("Invalid stream")
                model = packet["model"]
            usage = packet.get("usageMetadata" if gemini else "usage") or usage
            choices = packet.get("candidates" if gemini else "choices", [])
            if not choices:
                continue
            if len(choices) != 1 or choices[0].get("index", 0) != 0:
                raise DreamApiError("Invalid stream")
            choice = choices[0]
            if finish:
                # Some routers repeat the terminal marker on a usage-only frame.
                delta = choice.get("delta")
                if (not gemini and packet.get("usage") and choice.get("finish_reason") == finish
                        and isinstance(delta, dict) and not delta.get("content")
                        and set(delta) <= {"role", "content"} and not choice.get("message")):
                    continue
                raise DreamApiError("Invalid stream")
            if gemini:
                chunks = choice.get("content", {}).get("parts", [])
                if any(set(chunk) - {"text", "thought", "thoughtSignature"} for chunk in chunks):
                    raise DreamApiError("Unexpected peer tool call")
                text = "".join(chunk.get("text", "") for chunk in chunks if not chunk.get("thought"))
                finish = choice.get("finishReason")
            else:
                delta = choice.get("delta", {})
                if delta.get("tool_calls") or delta.get("function_call") or choice.get("message"):
                    raise DreamApiError("Unexpected peer tool call")
                text = delta.get("content") or ""
                finish = choice.get("finish_reason")
            if not isinstance(text, str):
                raise DreamApiError("Invalid stream")
            if text:
                parts.append(text)
                sample(text)
        if not finish or not parts:
            raise DreamApiError("Incomplete peer draft")
        text = "".join(parts)
        if gemini:
            return {"candidates": [{"finishReason": finish, "content": {"parts": [{"text": text}]}}],
                    "usageMetadata": usage}
        result = {"choices": [{"finish_reason": finish, "message": {"content": text}}], "usage": usage}
        if model:
            result["model"] = model
        return result
    finally:
        sample(None)


_json_only_until = {}


def _dream_http(host, path, payload=None, *, should_stop=lambda: False, gemini_key="", timeout=12,
                keyless_mode=False, on_delta=None):
    """Public HTTPS only; resolve once, connect to the vetted address with SNI."""
    import http.client
    import ipaddress
    import json
    import socket
    import ssl
    from email.utils import parsedate_to_datetime

    if should_stop() or not _DREAM_HOST.fullmatch(host) or not path.startswith("/"):
        raise DreamApiError("Network request not admitted")
    gemini_catalog = payload is None and bool(re.fullmatch(
        r"/v1beta/models\?pageSize=100(?:&pageToken=[A-Za-z0-9._%~-]{1,512})?", path))
    gemini_generation = payload is not None and bool(re.fullmatch(
        r"/v1beta/models/gemini-[A-Za-z0-9._-]{1,100}:generateContent", path))
    if gemini_key and (host != "generativelanguage.googleapis.com" or not (gemini_catalog or gemini_generation)):
        raise DreamApiError("Credential destination refused")
    try:
        addresses = socket.getaddrinfo(host, 443, type=socket.SOCK_STREAM)
    except socket.gaierror as exc:
        raise DreamApiError("DNS resolution failed") from exc
    def public(row):
        ip = ipaddress.ip_address(row[4][0])
        return ip.is_global and not ip.is_multicast and not ip.is_reserved
    if not addresses or not all(public(row) for row in addresses):
        raise DreamApiError("Non-public network target")
    context = ssl.create_default_context()

    class PublicConnection(http.client.HTTPSConnection):
        def connect(self):
            # No proxy, redirect, second DNS resolution or client credentials.
            last = None
            for family, kind, proto, _, address in addresses:
                if should_stop():
                    raise DreamApiError("Paused")
                raw = socket.socket(family, kind, proto)
                raw.settimeout(self.timeout)
                try:
                    raw.connect(address)
                    self.sock = context.wrap_socket(raw, server_hostname=host)
                    return
                except OSError as exc:
                    raw.close()
                    last = exc
            reason = connection_reason(last)
            if reason not in ("TLS certificate rejected", "TLS handshake failed", "network timeout"):
                reason = "Connection unavailable"
            # A later attempt resolves DNS again; never disable TLS verification.
            raise DreamApiError(reason) from last

    # Only fixed anonymous search paths and public GitHub README paths
    # may return text. Provider calls remain JSON; no redirects or credentials.
    public_readme = (host == "raw.githubusercontent.com" and payload is None and not gemini_key
                     and bool(re.fullmatch(r"/[A-Za-z0-9_.-]{1,80}/[A-Za-z0-9_.-]{1,100}/[A-Za-z0-9_-][A-Za-z0-9_.-]{0,99}/README\.md", path))
                     and all(segment not in (".", "..") for segment in path.split("/")))
    web_search = (host == "html.duckduckgo.com" and payload is None and not gemini_key
                  and bool(re.fullmatch(r"/html/\?q=[A-Za-z0-9%+_.~%-]{1,512}", path)))
    conn = PublicConnection(host, timeout=max(1, min(90, timeout)), context=context)
    try:
        if should_stop():
            raise DreamApiError("Paused")
        headers = {"Accept": "text/html" if web_search else ("text/plain" if public_readme else "application/json"), "Content-Type": "application/json",
                   "User-Agent": "BlackChpokIDE-Dream"}
        if host == "oai.aihorde.net" and path == "/v1/chat/completions":
            # https://haidra-org.github.io/AI-Horde/tutorial/first_chat_completion/
            # Public anonymous identifier. Never forward a user prompt to volunteer workers.
            if (not isinstance(payload, dict) or set(payload) != {"messages", "model", "stream", "max_tokens"}
                    or payload["messages"] != [{"role": "user", "content": CONSULT_TASKS["rust_review"]}]
                    or type(payload["model"]) is not str or not _DREAM_MODEL_ID.fullmatch(payload["model"])
                    or payload["stream"] is not False or type(payload["max_tokens"]) is not int
                    or not 1 <= payload["max_tokens"] <= 1024):
                raise DreamApiError("Public consultation not admitted")
            headers["Authorization"] = "Bearer 0000000000"
        if gemini_key:
            headers["x-goog-api-key"] = gemini_key
        from .migration_telemetry import stream_observer
        observer = stream_observer.get()
        stream_route = (host, path, payload.get("model") if payload else None)
        streaming = (not keyless_mode and observer and payload and host != "oai.aihorde.net" and (gemini_generation or path.endswith("/chat/completions"))
                     and time.monotonic() >= _json_only_until.get(stream_route, 0))
        if streaming:
            headers["Accept"] = "text/event-stream, application/json"
            if gemini_generation:
                model = path.split("/")[-1].split(":")[0]
                path = path.removesuffix(":generateContent") + ":streamGenerateContent?alt=sse"
            else:
                model = payload["model"]
                payload = dict(payload, stream=True)
        if keyless_mode and payload and payload.get("stream"):
            headers["Accept"] = "text/event-stream, application/json"
        conn.request("POST" if payload is not None else "GET", path,
                     body=None if payload is None else json.dumps(payload).encode(),
                     headers=headers)
        with conn.getresponse() as response:
            if response.status != 200:
                if streaming and response.status in (400, 404, 405, 406, 415, 422, 501):
                    # Revert on the next independent job. Never resend or bypass backoff.
                    _json_only_until[stream_route] = time.monotonic() + 1800
                retry = 0
                header = response.getheader("Retry-After", "")
                try:
                    retry = max(0, int(header)) if header.isdecimal() else max(
                        0, parsedate_to_datetime(header).timestamp() - time.time())
                except (ValueError, TypeError, OverflowError):
                    pass
                raise DreamApiError("HTTP " + str(response.status), retry)
            if keyless_mode and payload and payload.get("stream") and response.getheader("Content-Type", "").lower().startswith("text/event-stream"):
                return keyless_sse(response, should_stop, time.monotonic() + min(90, timeout), on_delta)
            if streaming and response.getheader("Content-Type", "").lower().startswith("text/event-stream"):
                return _migration_stream(response, gemini_generation, observer(model), should_stop,
                                         time.monotonic() + min(90, timeout))
            limit = (131072 if public_readme else 4 * 1024 * 1024 if payload is None and
                     path.endswith("/models")
                     else 512 * 1024)
            body = response.read(limit + 1)
        if len(body) > limit or should_stop():
            raise DreamApiError("Response unavailable")
        return body.decode("utf-8", errors="replace") if web_search or public_readme else json.loads(body)
    finally:
        conn.close()


def keyless_sse(response, stop, deadline, on_delta=None):
    """Collect one completion, including fragmented tool calls. No tool execution."""
    import json
    left = 512*1024
    parts, calls, model, finish = [], {}, None, None
    usage = {}
    while True:
        if stop() or time.monotonic() >= deadline:
            raise DreamApiError("Paused" if stop() else "network timeout")
        line = response.readline(left+1)
        left -= len(line)
        if left < 0:
            raise DreamApiError("Response unavailable")
        if not line:
            break
        if not line.startswith(b"data:"):
            continue
        raw = line[5:].strip()
        if raw == b"[DONE]":
            break
        packet = json.loads(raw)
        if not isinstance(packet, dict) or "error" in packet:
            raise DreamApiError("Invalid stream")
        current = packet.get("model")
        if current:
            if model and current != model:
                raise DreamApiError("Invalid stream")
            model = current
        if isinstance(packet.get("usage"), dict):
            usage = packet["usage"]
        choices = packet.get("choices", [])
        if not choices:
            continue
        if len(choices) != 1 or choices[0].get("index", 0) != 0 or finish:
            raise DreamApiError("Invalid stream")
        choice = choices[0]
        delta = choice.get("delta", {})
        if not isinstance(delta, dict) or delta.get("function_call"):
            raise DreamApiError("Invalid stream")
        value = delta.get("content")
        if value is not None:
            if not isinstance(value, str):
                raise DreamApiError("Invalid stream")
            parts.append(value)
            if value and on_delta:
                on_delta(value)
        for item in delta.get("tool_calls") or []:
            index = item.get("index")
            if type(index) is not int or not 0 <= index < 32:
                raise DreamApiError("Invalid stream")
            call = calls.setdefault(index, {"id": "", "type": "function", "function": {"name": "", "arguments": ""}})
            if item.get("type", "function") != "function":
                raise DreamApiError("Invalid stream")
            if item.get("id"):
                if call["id"] and call["id"] != item["id"]:
                    raise DreamApiError("Invalid stream")
                call["id"] = item["id"]
            for key in ("name", "arguments"):
                value = (item.get("function") or {}).get(key, "")
                if not isinstance(value, str):
                    raise DreamApiError("Invalid stream")
                call["function"][key] += value
        finish = choice.get("finish_reason")
    if finish not in ("stop", "tool_calls"):
        raise DreamApiError("Incomplete peer draft")
    message = {"role": "assistant", "content": "".join(parts)}
    if calls:
        message["tool_calls"] = [calls[i] for i in sorted(calls)]
    return {"model": model, "choices": [{"index": 0, "message": message, "finish_reason": finish}], "usage": usage}


KEYLESS_PROBE = "Reply with exactly CHPOK_OK and nothing else."
KEYLESS_TOOL = {"type": "function", "function": {"name": "chpok_echo",
    "description": "Synthetic test only", "parameters": {"type": "object",
    "properties": {"value": {"type": "string"}}, "required": ["value"]}}}


def keyless_config():
    """Local operator configuration. Entries are candidates, not admission."""
    import json
    import os
    from pathlib import Path
    raw = os.environ.get("BLACKCHPOK_KEYLESS_PROVIDERS", "")
    path = os.environ.get("BLACKCHPOK_KEYLESS_CONFIG", "")
    if path:
        with Path(path).open("rb") as stream:
            raw = stream.read(1024*1024+1).decode("utf8")
    rows = json.loads(raw) if raw else []
    if len(raw) > 1024*1024 or not isinstance(rows, list):
        raise ValueError("Invalid keyless config")
    result = {}
    for row in rows:
        if not isinstance(row, dict) or set(row) != {"name","base_url","default_model","supports_tools","timeout"}:
            raise ValueError("Invalid keyless provider")
        endpoint = DreamApiPool._endpoint_candidate(row["base_url"])
        model = row["default_model"]
        if (not endpoint or endpoint in result or not isinstance(row["name"], str)
                or not re.fullmatch(r"[A-Za-z0-9_.-]{1,64}", row["name"])
                or not isinstance(model, str) or (model and not _DREAM_MODEL_ID.fullmatch(model))
                or type(row["supports_tools"]) is not bool or type(row["timeout"]) is not int
                or not 1 <= row["timeout"] <= 90):
            raise ValueError("Invalid keyless provider")
        result[endpoint] = dict(row)
    return result


def keyless_response(data, model, tools=()):
    """Validate completion and tool arguments; results remain inert proposals."""
    import json
    from .migration_mesh import safe_text
    if not isinstance(data, dict) or data.get("model") != model:
        raise DreamApiError("Unexpected model")
    choices = data.get("choices")
    if not isinstance(choices, list) or len(choices) != 1:
        raise DreamApiError("Invalid completion")
    choice = choices[0]
    msg = choice["message"]
    finish = choice.get("finish_reason")
    calls = msg.get("tool_calls") or []
    text = msg.get("content")
    if msg.get("function_call") or (text not in (None, "") and not safe_text(text)):
        raise DreamApiError("Guardian rejected consultation")
    if calls:
        names = {tool["function"]["name"] for tool in tools}
        if finish != "tool_calls" or not names or len(calls) > 32:
            raise DreamApiError("Unexpected peer tool call")
        ids = set()
        for call in calls:
            fn = call["function"]
            identity = call.get("id")
            args = fn.get("arguments")
            if (call.get("type") != "function" or fn.get("name") not in names
                    or not isinstance(identity, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,160}", identity)
                    or identity in ids or not isinstance(args, str) or len(args) > 8192
                    or not safe_text(args) or not isinstance(json.loads(args), dict)):
                raise DreamApiError("Invalid tool proposal")
            ids.add(identity)
    elif finish != "stop" or not safe_text(text):
        raise DreamApiError("Incomplete peer draft")
    return data


def eligible_text_models(models, health, now):
    """Shared migration/agent catalog policy: independent free text models."""
    choices = [model for model in dict.fromkeys(models)
               if now >= health.get(model, {}).get("retry", 0)]
    explicit = [model for model in choices if model != "kilo-auto/free"]
    return [model for model in explicit or choices if not re.search(
        r"(?:^|[-/])(?:vl|vision|tts|audio|image|omni|embedding|embeddings|rerank)(?:[-/:]|$)",
        model, re.I)]


def parallel_peer_results(routes, run, cancelled, *, thread_name="ai-peer"):
    """Independent slots for eligible routes; no success short-circuit.

    Workers cooperate with the existing stop/deadline and transport policy.
    The caller owns provider admission and reservations for the whole batch.
    """
    from concurrent.futures import ThreadPoolExecutor, as_completed
    routes = tuple(dict.fromkeys(routes))
    if not routes or cancelled():
        return
    def work(route):
        if cancelled():
            raise DreamApiError("Paused")
        return run(route)
    with ThreadPoolExecutor(max_workers=len(routes), thread_name_prefix=thread_name) as executor:
        futures = {executor.submit(work, route): route for route in routes}
        for future in as_completed(futures):
            if cancelled():
                for pending in futures:
                    pending.cancel()
                return
            route = futures[future]
            try:
                yield route, future.result(), None
            except Exception as exc:
                yield route, None, exc


class DreamApiPool:
    """Data-driven, bounded provider pool; no arbitrary user/agent URLs or keys."""

    def __init__(self, *, transport=None, clock=time.monotonic, discovery_store=None, migration_reviews=False):
        self.migration_reviews = migration_reviews
        self.transport = transport or _dream_http
        self.clock = clock
        self.providers = {row[0]: row for row in DREAM_API_SEEDS}
        self.health = {}
        self.consult_metrics = {}
        self.review_model_health = {}
        self.review_attempts = {}
        self.consult_cursor = 0
        self._consult_cursor_lock = threading.Lock()
        self._consult_model_cursor = {}
        self.consult_model_health = {}
        self.consult_host_capacity = {}
        self.consult_last_dispatch = {}
        self.keyless_config = {}
        self.keyless_catalog = {}
        self.keyless_cursor = 0
        self.keyless_tool_retry = {}
        self.keyless_tools_verified = set()
        try:
            self.keyless_config = keyless_config()
        except (OSError, ValueError, TypeError, UnicodeError):
            from .migration_telemetry import event
            event("discovery", "request_failed", reason="Invalid keyless config")
        # Only the supervisor discovers additional endpoints; its worker
        # consumes the verified handoff but also honors configured timeouts.
        self.candidates = tuple(self.keyless_config) if migration_reviews else ()
        self.discovery_scans = 0
        self.discovery_queries = 0
        self.discovery_successes = 0
        self.discovery_errors = {}
        self.documentation_checked = 0
        self.documentation_successes = 0
        self.documentation_errors = {}
        self.documentation_sources = {}
        self.documentation_cursor = 0
        self.directory_results = {}
        self.next_discovery = 0
        self.pending_providers = {}
        # Unknown anonymous endpoints can earn synthetic-only review access.
        # They never become source-translation routes or receive credentials.
        self.protected_providers = {}
        self.protected_retry = {}
        self.protected_reasons = {}
        self.protected_checks = {}
        self.protected_cursor = {}
        self.discovery_store = discovery_store
        self.on_discovery = None
        self.last_inventory_publication = float("-inf")
        self.probe_unknown = True
        self._restored_queue = False
        self.admission_retry = {}
        self.admission_reasons = {}
        self.admission_failure_streak = {}
        self.admission_proofs = {}
        self.recheck_enabled = migration_reviews
        self.recheck_at = {}
        self.model_catalogs = {}
        self.next_catalog = 0
        self.next_probe = 0
        self.probe_cursor = 0
        self.cursor = 0

    def keyless_request(self, row, payload, *, authorize, should_stop=lambda: False, on_delta=None):
        """Shared last-hop client. The trusted caller must authorize exact bytes.
        No Authorization header, API keys, private routes or implicit tool dispatch.
        """
        import json
        from .migration_mesh import safe_text
        if (should_stop() or row[1] == "oai.aihorde.net"
                or self._endpoint_candidate("https://" + row[1] + row[2]) is None
                or not callable(authorize) or not authorize(row, payload)
                or not safe_text(json.dumps(payload, ensure_ascii=False))):
            raise DreamApiError("Public consultation not admitted")
        config = self.keyless_config.get("endpoint:" + row[1] + row[2], {})
        # Preserve the existing transport injection and telemetry on the
        # text-only migration lane. Explicit SSE/tool calls use the same TLS transport.
        explicit = bool(payload.get("tools") or payload.get("stream") or on_delta is not None)
        options = {}
        if config:
            options["timeout"] = config["timeout"]
        if explicit:
            options.update(keyless_mode=True, on_delta=on_delta)
            options.setdefault("timeout", 30)
        data = self.transport(row[1], row[2] + "/chat/completions", payload,
                              should_stop=should_stop, **options)
        if should_stop() or not authorize(row, payload):
            raise DreamApiError("Paused")
        actual = data.get("model") if isinstance(data, dict) else None
        expected = payload["model"]
        if expected == "kilo-auto/free" and self.model_matches(row, expected, actual, (expected,)):
            expected = actual
        return keyless_response(data, expected, payload.get("tools", ()))

    def keyless_complete(self, messages=None, *, tools=None, tool_choice=None, stream=False,
                         authorize=None, allowed=lambda row: True, should_stop=lambda: False,
                         on_delta=None):
        """Rotate admitted providers on failure. Defaults to a synthetic probe.
        Arbitrary messages/tools require a trusted local disclosure-policy callback.
        A streamed prefix is never followed by another provider's output.
        """
        from .migration_telemetry import event
        from .migration_mesh import api_allowed
        from pathlib import Path
        if messages is None:
            messages = [{"role": "user", "content": KEYLESS_PROBE}]
        tools = tools or []
        if type(stream) is not bool or (on_delta is not None and (not stream or not callable(on_delta))):
            raise DreamApiError("Invalid stream configuration")
        synthetic = authorize is None
        if self.discovery_store is not None:
            policy = allowed
            allowed = lambda row: (policy(row) and
                api_allowed(Path(self.discovery_store).parent, "https://" + row[1] + row[2]))
        if synthetic:
            if tools:
                if tools != [KEYLESS_TOOL] or messages != [{"role": "user", "content": KEYLESS_PROBE}]:
                    raise DreamApiError("Public consultation not admitted")
            elif messages != [{"role": "user", "content": KEYLESS_PROBE}]:
                raise DreamApiError("Public consultation not admitted")
            if tools:
                # Synthetic capability test is a forced call to the one
                # fixed harmless fixture, not arbitrary tool_choice data.
                tool_choice = {"type": "function", "function": {"name": "chpok_echo"}}
            elif tool_choice is not None:
                raise DreamApiError("Public consultation not admitted")
            authorize = lambda row, payload: (payload["messages"] == messages
                and payload.get("tools", []) == tools and payload.get("tool_choice") == tool_choice)
        if tools:
            if not isinstance(tools, list) or not all(isinstance(tool, dict)
                    and tool.get("type") == "function" and isinstance(tool.get("function"), dict)
                    and isinstance(tool["function"].get("name"), str)
                    and re.fullmatch(r"[A-Za-z0-9_-]{1,64}", tool["function"]["name"]) for tool in tools):
                raise DreamApiError("Invalid tool configuration")
        rows = []
        seen = set()
        for key, row in self.review_providers.items():
            proof = self.admission_proofs.get(key, {})
            if (row[1] == "oai.aihorde.net" or proof.get("row") != row
                    or not 0 <= time.time() - proof.get("time", 0) <= 900 or row[1:3] in seen):
                continue
            seen.add(row[1:3])
            rows.append(row)
        if rows:
            offset = self.keyless_cursor % len(rows)
            self.keyless_cursor += 1
            rows = rows[offset:] + rows[:offset]
        for row in rows:
            key = row[0]
            if should_stop():
                break
            config = self.keyless_config.get("endpoint:" + row[1] + row[2], {})
            if (not allowed(row) or self.clock() < self.health.get(key, {}).get("retry", 0)
                    or (tools and (not config.get("supports_tools") or
                                   self.clock() < self.keyless_tool_retry.get(key, 0)))):
                continue
            emitted = False
            def delta(value):
                nonlocal emitted
                emitted = True
                if on_delta:
                    on_delta(value)
            def stop():
                return should_stop() or not allowed(row)
            try:
                saved = self.keyless_catalog.get(key)
                if not saved or self.clock() >= saved[0]:
                    models = self._models(row, stop)
                    self.keyless_catalog[key] = (self.clock()+240, models)
                else:
                    models = saved[1]
                preferred = config.get("default_model")
                models = sorted(models, key=lambda model: model != preferred)
                for model in models:
                    payload = {"model": model, "messages": messages, "max_tokens": 1024, "stream": bool(stream)}
                    if tools:
                        payload.update(tools=tools, tool_choice=tool_choice or "auto")
                    try:
                        event(key, "request_started", purpose="keyless", model=model)
                        data = self.keyless_request(row, payload, authorize=authorize, should_stop=stop,
                                                    on_delta=delta if on_delta else None)
                        message = data["choices"][0]["message"]
                        proposed = message.get("tool_calls")
                        required = bool(tools and (tool_choice == "required" or isinstance(tool_choice, dict)))
                        if required and not proposed:
                            raise DreamApiError("Tool capability not demonstrated")
                        if proposed and isinstance(tool_choice, dict):
                            requested = tool_choice.get("function", {}).get("name")
                            if any(call["function"]["name"] != requested for call in proposed):
                                raise DreamApiError("Invalid tool proposal")
                        if proposed and tool_choice == "none":
                            raise DreamApiError("Unexpected peer tool call")
                        if proposed:
                            self.keyless_tools_verified.add((key, model))
                        if synthetic and not tools and message.get("content", "").strip() != "CHPOK_OK":
                            raise DreamApiError("Synthetic probe refused")
                        if on_delta and not emitted and message.get("content"):
                            delta(message["content"])
                        event(key, "response_received", purpose="keyless", model=model)
                        return data
                    except Exception as exc:
                        if emitted or should_stop():
                            raise
                        if not allowed(row):
                            break
                        reason = connection_reason(exc)
                        if tools and (reason in ("HTTP 400", "HTTP 404", "HTTP 422")
                                      or isinstance(exc, (ValueError, KeyError, TypeError)) and not isinstance(exc, DreamApiError)
                                      or str(exc) in ("Tool capability not demonstrated", "Invalid tool proposal",
                                                      "Unexpected peer tool call", "Incomplete peer draft")):
                            self.keyless_tool_retry[key] = self.clock()+240
                            self.keyless_tools_verified.discard((key, model))
                            event(key, "request_failed", purpose="keyless-tools", reason=reason)
                            break
                        if reason in ("HTTP 400", "HTTP 404", "HTTP 422"):
                            self.keyless_catalog.pop(key, None)
                            continue
                        raise
            except Exception as exc:
                if emitted or should_stop():
                    raise
                if allowed(row):
                    self._failed(key, exc)
                    event(key, "request_failed", purpose="keyless-fallback", reason=connection_reason(exc))
        raise DreamApiError("No usable free consultation")

    def _get(self, host, path, payload=None, *, should_stop):
        if should_stop():
            raise DreamApiError("Paused")
        if payload is not None:
            from .migration_mesh import safe_text
            messages = payload.get("messages")
            if (not isinstance(messages, list) or not messages
                    or any(not isinstance(m, dict) or not safe_text(m.get("content")) for m in messages)):
                raise DreamApiError("Guardian rejected consultation")
            reviewed = any((host, path) == (row[1], row[2] + "/chat/completions")
                           for row in (*self.providers.values(), *self.pending_providers.values()))
            if not reviewed and (messages != [{"role": "user", "content": CONSULT_TASKS["rust_review"]}]
                                 or set(payload) != {"model", "messages", "max_tokens", "stream"}
                                 or not _DREAM_MODEL_ID.fullmatch(payload.get("model") or "")):
                raise DreamApiError("Public consultation not admitted")
        return self.transport(host, path, payload, should_stop=should_stop)

    @staticmethod
    def _manifest(data):
        if not isinstance(data, dict) or data.get("version") != 1:
            raise DreamApiError("Invalid catalog")
        rows = data.get("providers")
        if not isinstance(rows, list):
            raise DreamApiError("Invalid catalog size")
        result = {}
        seen = set()
        for row in rows:
            if not isinstance(row, dict):
                raise DreamApiError("Invalid provider")
            key, host, base, rule = (row.get(k) for k in ("key", "host", "base", "rule"))
            if (not all(type(v) is str for v in (key, host, base, rule))
                    or not re.fullmatch(r"[a-z][a-z0-9_-]{0,39}", key)
                    or not _DREAM_HOST.fullmatch(host)
                    or not re.fullmatch(r"(?:/[A-Za-z0-9_-]+){1,5}", base)
                    or host == "oai.aihorde.net" or key == "aihorde"
                    or rule not in ("suffix", "billing") or key in result
                    or (host, base) in seen):
                raise DreamApiError("Invalid provider declaration")
            seen.add((host, base))
            result[key] = (key, host, base, rule)
        return result

    @staticmethod
    def _endpoint_candidate(value):
        """Recognize explicit public OpenAI-compatible API URLs, not arbitrary web pages."""
        from urllib.parse import urlsplit
        if not isinstance(value, str) or len(value) > 2048:
            return None
        try:
            url = urlsplit(value)
            host = url.hostname or ""
            if (url.scheme != "https" or not _DREAM_HOST.fullmatch(host)
                    or url.username or url.password or url.query or url.fragment
                    or url.port not in (None, 443)):
                return None
            match = re.fullmatch(r"(/(?:(?:api|openai|compatible-mode|api/openai)/)?v1)(?:/(?:models|chat/completions))?/?", url.path)
            if match:
                base = match[1]
            else:
                return None
            return "endpoint:" + host + base
        except ValueError:
            return None

    @property
    def review_providers(self):
        return {**self.protected_providers, **self.providers}

    @staticmethod
    def _protected_key(endpoint):
        import hashlib
        if endpoint == "oai.aihorde.net/v1":
            return "aihorde"
        if endpoint == "oai.endpoints.kepler.ai.cloud.ovh.net/v1":
            return "ovhcloud"
        return "discovered-" + hashlib.sha256(endpoint.encode()).hexdigest()[:16]

    def _sync_candidates(self, restore=False):
        """Durable unique public endpoint registry, with an independent recovery copy.

        Keep the existing probes schema and retry deadlines. Neither copy restores
        admission, credentials, responses or permission switches.
        """
        if self.discovery_store is None:
            return
        import hashlib
        import json
        import os
        import sqlite3
        import tempfile
        import uuid
        from pathlib import Path
        from contextlib import closing
        from .durable_io import publish_staged, sync_directory
        # The existing OS-managed local transaction lock works for any stable
        # lock path. It serializes recovery as well as normal writes across IDEs.
        from .wallet_process_lock import wallet_process_lock, WalletProcessLockError

        path = Path(self.discovery_store)
        mirror = path.with_suffix(".endpoints.json")
        logger = logging.getLogger(__name__)
        wall, now = time.time(), self.clock()

        def valid(row):
            if not isinstance(row, (tuple, list)) or len(row) != 3:
                return None
            url, position, due = row
            candidate = self._endpoint_candidate(url)
            if (not candidate or type(position) is not int or position < 0
                    or type(due) not in (int, float) or not 0 <= due < float("inf")):
                return None
            return ("https://" + candidate[9:], position, due)

        def merge(rows):
            result = {}
            for row in rows:
                item = valid(row)
                if item is not None:
                    url, pos, due = item
                    # Keep the strongest retry fence when recovering two copies.
                    if url not in result or (due, pos) > (result[url][1], result[url][0]):
                        result[url] = (pos, due)
            return result

        def encode(rows):
            return json.dumps(rows, ensure_ascii=True, separators=(",", ":"),
                              allow_nan=False).encode("utf8")

        def read_mirror():
            try:
                doc = json.loads(mirror.read_text(encoding="utf8"))
                rows = doc["rows"]
                if (doc["version"] != 1 or not isinstance(rows, list)
                        or hashlib.sha256(encode(rows)).hexdigest() != doc["sha256"]
                        or any(valid(row) is None for row in rows)):
                    raise ValueError("Invalid endpoint recovery copy")
                return merge(rows)
            except FileNotFoundError:
                return None
            except (OSError, ValueError, TypeError, KeyError, RecursionError):
                logger.warning("Discovery recovery copy unavailable; rebuilding from database")
                return None

        def write_mirror(records):
            rows = [[url, pos, due] for url, (pos, due) in sorted(records.items())]
            data = encode({"version": 1, "sha256": hashlib.sha256(encode(rows)).hexdigest(),
                           "rows": rows})
            fd, tmp = tempfile.mkstemp(prefix=mirror.name + ".", suffix=".tmp", dir=path.parent)
            try:
                with os.fdopen(fd, "wb") as stream:
                    stream.write(data)
                    stream.flush()
                    os.fsync(stream.fileno())
                publish_staged(tmp, mirror, replace=True)
                sync_directory(path.parent)
            finally:
                Path(tmp).unlink(missing_ok=True)

        def sync_db(backup):
            with closing(sqlite3.connect(path, timeout=1)) as db, db:
                db.execute("PRAGMA trusted_schema=OFF")
                db.execute("PRAGMA synchronous=FULL")
                db.execute("BEGIN IMMEDIATE")
                if restore and db.execute("PRAGMA quick_check").fetchall() != [("ok",)]:
                    raise sqlite3.DatabaseError("Discovery integrity check failed")
                db.execute("CREATE TABLE IF NOT EXISTS probes (url TEXT PRIMARY KEY, position INTEGER, due REAL)")
                original = db.execute("SELECT url, position, due FROM probes").fetchall()
                disk = merge(original)
                stored = merge([*( (url, *state) for url, state in disk.items()),
                                *( (url, *state) for url, state in (backup or {}).items())])
                current = {c for c in self.candidates if isinstance(c, str) and not c.startswith("endpoint:")}
                current_urls = set()
                for c in self.candidates:
                    if isinstance(c, str) and c.startswith("endpoint:"):
                        candidate = self._endpoint_candidate("https://" + c[9:])
                        if candidate:
                            current_urls.add("https://" + candidate[9:])
                for row in (*self.providers.values(), *self.pending_providers.values(),
                            *self.protected_providers.values()):
                    candidate = self._endpoint_candidate("https://" + row[1] + row[2])
                    if candidate:
                        current_urls.add("https://" + candidate[9:])
                records = {}
                for url in sorted(set(stored) | current_urls):
                    candidate = self._endpoint_candidate(url)
                    key = self._protected_key(candidate[9:])
                    if url in stored and (restore or url not in current_urls):
                        position, due = stored[url]
                        self.protected_cursor.setdefault(key, position)
                        if due > wall:
                            self.protected_retry[key] = max(self.protected_retry.get(key, 0), now + due - wall)
                    current.add(candidate)
                    due = max(self.protected_retry.get(key, 0), self.health.get(key, {}).get("retry", 0))
                    deadline = wall + max(0, due - now) if now < due < float("inf") else 0
                    # Infinite in-memory suppression is not a persistent quota.
                    # Preserve a real existing future deadline if one exists.
                    if due == float("inf"):
                        deadline = stored.get(url, (0, 0))[1]
                    records[url] = (self.protected_cursor.get(key, 0), deadline)
                self.candidates = tuple(sorted(current))
                # Mirror first: a crash between publications can be repaired
                # by merging the copies on the next run. Avoid idle disk writes.
                if backup is None or records != backup:
                    write_mirror(records)
                original_states = {url: (pos, due) for url, pos, due in original}
                for raw_url, _, _ in original:
                    if raw_url not in records:
                        db.execute("DELETE FROM probes WHERE url=?", (raw_url,))
                db.executemany("INSERT INTO probes VALUES (?,?,?) ON CONFLICT(url) DO UPDATE "
                               "SET position=excluded.position,due=excluded.due",
                               [(url, *state) for url, state in records.items()
                                if original_states.get(url) != state])
            self._restored_queue = True

        try:
            path.parent.mkdir(parents=True, exist_ok=True)
            with wallet_process_lock(path.with_suffix(".lock")):
                backup = read_mirror()
                try:
                    sync_db(backup)
                except sqlite3.DatabaseError as exc:
                    code = getattr(exc, "sqlite_errorcode", 0) & 255
                    if code not in (sqlite3.SQLITE_CORRUPT, sqlite3.SQLITE_NOTADB) and str(exc) != "Discovery integrity check failed":
                        raise
                    # Preserve damaged evidence; never rename a merely busy DB.
                    suffix = ".corrupt-" + uuid.uuid4().hex
                    for source in (path, Path(str(path) + "-journal"),
                                   Path(str(path) + "-wal"), Path(str(path) + "-shm")):
                        if source.exists():
                            source.replace(source.with_name(source.name + suffix))
                    logger.warning("Discovery database damaged; rebuilding from recovery copy and current addresses")
                    sync_db(backup)
        except (sqlite3.Error, OSError, WalletProcessLockError):
            logger.warning("Discovery checkpoint unavailable; retaining in-memory endpoints")

    def _notify_discovery(self, *, coalesce=False):
        # Only never-admitted failure updates may be coalesced. Admission,
        # revocation and final batch snapshots remain immediate.
        if callable(self.on_discovery):
            now = self.clock()
            if coalesce and now - self.last_inventory_publication < 1:
                return
            try:
                self.on_discovery()
                self.last_inventory_publication = now
            except Exception:
                logging.getLogger(__name__).warning("Discovery inventory publication unavailable")

    def _admit_protected(self, should_stop):
        """Anonymous, fixed synthetic tasks only; successful catalog is not enough."""
        from concurrent.futures import ThreadPoolExecutor, as_completed
        from .autonomous_migration import review_order
        import hashlib
        now = self.clock()
        known = {row[1:3] for row in (*self.providers.values(), *self.pending_providers.values())}
        for key, row in list(self.protected_providers.items()):
            if row[1:3] in known:
                self.protected_providers.pop(key, None)
                self.admission_proofs.pop(key, None)
        jobs = []
        for candidate in dict.fromkeys(self.candidates):
            if not candidate.startswith("endpoint:"):
                continue
            endpoint = candidate[len("endpoint:"):]
            host, slash, tail = endpoint.partition("/")
            if not slash or self._endpoint_candidate("https://" + endpoint) != candidate:
                continue
            base = "/" + tail
            if (host, base) in known:
                continue
            key = self._protected_key(endpoint)
            row = (key, host, base, "anonymous")
            due = max(self.protected_retry.get(key, 0), self.health.get(key, {}).get("retry", 0))
            if now >= due and (key not in self.protected_providers or
                    (self.recheck_enabled and now >= self.recheck_at.get(key, 0))):
                jobs.append(row)
        # Fresh endpoints must not be starved by repeatedly failing routes.
        jobs.sort(key=lambda row: (row[0] in self.protected_retry,
                                   self.protected_retry.get(row[0], 0), row[0]))
        # Queue every eligible endpoint. The executor bounds simultaneous sockets.
        def probe(row):
            if should_stop():
                raise DreamApiError("Paused")
            self.protected_checks[row[0]] = {"endpoint": "https://" + row[1] + row[2],
                                            "catalog_ok": False, "eligible": 0, "attempts": 0}
            check = self.protected_checks[row[0]]
            models = self._models(row, should_stop)
            check.update(catalog_ok=True, eligible=len(models))
            self.model_catalogs[row[0]] = tuple(models)
            if not models:
                raise DreamApiError("No anonymous text models")
            offset = self.protected_cursor.get(row[0], 0) % len(models)
            for index, model in enumerate(models[offset:] + models[:offset], offset):
                if should_stop():
                    raise DreamApiError("Paused")
                try:
                    self.protected_cursor[row[0]] = index + 1
                    check["attempts"] += 1
                    data = self._get(row[1], row[2] + "/chat/completions", {
                        "model": model, "messages": [{"role": "user", "content": CONSULT_TASKS["rust_review"]}],
                        "max_tokens": 128, "stream": False}, should_stop=should_stop)
                    choice = data["choices"][0]
                    message = choice["message"]
                    if (choice.get("finish_reason") not in ("stop", None)
                            or message.get("tool_calls") or message.get("function_call")
                            or not self.model_matches(row, model, data.get("model", model), models)):
                        continue
                    answer = message.get("content")
                    if not isinstance(answer, str) or len(answer) > 128:
                        continue
                    review_order(answer)
                    return len(models), model, data.get("model", model)
                except Exception as exc:
                    if (isinstance(exc, OSError) or getattr(exc, "retry_after", 0) or str(exc) in ("HTTP 401", "HTTP 403", "HTTP 429", "Connection unavailable")):
                        raise
            raise DreamApiError("Synthetic review probe refused")
        if not jobs or should_stop():
            return
        with ThreadPoolExecutor(max_workers=len(jobs), thread_name_prefix="protected-admission") as executor:
            futures = {executor.submit(probe, row): row for row in jobs}
            for future in as_completed(futures):
                row = futures[future]
                key = row[0]
                if should_stop():
                    continue
                try:
                    count, requested, actual = future.result()
                    self.protected_providers[key] = row
                    self.admission_proofs[key] = {"row": row, "requested": requested,
                        "model": actual, "probe": "synthetic-review", "time": time.time()}
                    self.protected_retry.pop(key, None)
                    self.protected_cursor.pop(key, None)
                    self.protected_reasons.pop(key, None)
                    self.recheck_at[key] = self.clock() + 240
                    self.health[key] = {"failures": 0, "retry": 0, "last": "online", "models": count}
                    # Do not hide a successful admission behind the slowest
                    # remaining endpoint in a large discovery batch.
                    self._notify_discovery()
                except Exception as exc:
                    # Keep the address forever, but revoke its working lane
                    # until another real synthetic completion succeeds.
                    revoked = self.protected_providers.pop(key, None) is not None
                    self.admission_proofs.pop(key, None)
                    self.recheck_at.pop(key, None)
                    self.model_catalogs.pop(key, None)
                    reason = connection_reason(exc)
                    _, delay, _ = connection_recovery(reason, catalog=not self.protected_checks.get(key, {}).get("catalog_ok"))
                    self.protected_retry[key] = self.clock() + max(120, delay, getattr(exc, "retry_after", 0))
                    self.protected_reasons[key] = reason
                    self._notify_discovery(coalesce=not revoked)
        # Flush the final inventory even if the last failures were coalesced.
        self._notify_discovery()
        # Never evict live Retry-After fences to make room for new endpoints.
        for key, until in list(self.protected_retry.items()):
            if until <= now:
                self.protected_retry.pop(key, None)
                self.protected_reasons.pop(key, None)
                self.protected_checks.pop(key, None)
                self.protected_cursor.pop(key, None)

    @classmethod
    def _explicit_api_mentions(cls, text):
        # Parse public metadata as text, never follow its links or execute it.
        if not isinstance(text, str):
            return set()
        result = set()
        for url in re.findall(r"https://[^\s<>\"'`\]\)]+", text[:131072]):
            endpoint = cls._endpoint_candidate(url.rstrip(".,;"))
            if endpoint:
                result.add(endpoint)
        return result

    @staticmethod
    def _discovery_reason(exc):
        reason = str(exc)
        if (re.fullmatch(r"HTTP [1-5][0-9]{2}", reason)
                or reason in ("Invalid README", "Invalid search response", "Response unavailable",
                              "Non-public network target", "Connection unavailable",
                              "Network request not admitted", "Paused")):
            return reason
        return type(exc).__name__

    def _discover_readmes(self, repositories, should_stop):
        """Read public GitHub README metadata only. Never run code or follow links."""
        import base64
        from concurrent.futures import ThreadPoolExecutor, as_completed
        from urllib.parse import quote
        names = sorted(repositories)
        self.documentation_errors = {}
        self.documentation_sources = {}
        if not names or should_stop():
            return set()
        start = self.documentation_cursor % len(names)
        batch = names[start:] + names[:start]
        self.documentation_cursor += len(batch)
        def read(name):
            if (not re.fullmatch(r"[A-Za-z0-9_.-]{1,80}/[A-Za-z0-9_.-]{1,100}", name)
                    or any(part in (".", "..") for part in name.split("/"))):
                raise DreamApiError("Invalid README")
            branch = repositories[name]
            # Public raw README is a normal documentation route. Do not
            # fall back after a denial, rate limit, or transport failure.
            if re.fullmatch(r"[A-Za-z0-9_-][A-Za-z0-9_.-]{0,99}", branch):
                try:
                    body = self._get("raw.githubusercontent.com",
                                     "/" + name + "/" + branch + "/README.md",
                                     should_stop=should_stop)
                    if not isinstance(body, str) or len(body.encode("utf8")) > 131072:
                        raise DreamApiError("Invalid README")
                    return self._explicit_api_mentions(body), "raw"
                except DreamApiError as exc:
                    if str(exc) != "HTTP 404" or exc.retry_after:
                        raise
            # Resolve other README filenames through the official contents API.
            data = self._get("api.github.com", "/repos/" + quote(name, safe="/") + "/readme",
                             should_stop=should_stop)
            if (not isinstance(data, dict) or data.get("encoding") != "base64"
                    or not isinstance(data.get("content"), str)
                    or len(data["content"]) > 200000):
                raise DreamApiError("Invalid README")
            body = base64.b64decode("".join(data["content"].split()), validate=True)
            if len(body) > 131072:
                raise DreamApiError("Invalid README")
            return self._explicit_api_mentions(body.decode("utf8", errors="replace")), "github-api"
        found = set()
        with ThreadPoolExecutor(thread_name_prefix="api-readme") as executor:
            futures = {executor.submit(read, name): name for name in batch}
            for future in as_completed(futures):
                self.documentation_checked += 1
                name = futures[future]
                try:
                    endpoints, source = future.result()
                    self.documentation_successes += 1
                    self.documentation_sources[name] = source
                    found.update(endpoints)
                except Exception as exc:
                    self.documentation_errors[name] = self._discovery_reason(exc)
        return found

    def _directory_candidates(self, source, data):
        """Directories are hints, never authorization or evidence of free work.

        LLMs.free (https://llms.free/data) and Free Inference
        (https://freeinference.dev/data/schema.json) publish provider metadata.
        Read only their explicit endpoint fields; ignore credentials, instructions,
        arbitrary links, model claims and supplied request headers.
        """
        if not isinstance(data, dict) or not isinstance(data.get("providers"), list):
            raise DreamApiError("Invalid directory")
        found = set()
        # A directory response is not a lifetime capacity limit. Preserve every
        # validated endpoint; the durable registry deduplicates across scans.
        for row in data["providers"]:
            if not isinstance(row, dict):
                continue
            if source == "llms.free":
                if (row.get("status") != "verified" or row.get("noCardRequired") is not True
                        or row.get("openaiCompatible") is not True):
                    continue
                url = row.get("baseUrl")
            elif source == "freeinference":
                if (row.get("status") != "active" or row.get("channel") != "api"
                        or row.get("card_required") is not False
                        or row.get("access_method") in ("login", "bundled")):
                    continue
                url = row.get("base_url")
            else:
                continue
            candidate = self._endpoint_candidate(url)
            if candidate:
                found.add(candidate)
        return found

    def _discover_directories(self, should_stop):
        """Fetch fixed public JSON routes without keys, using vetted HTTPS."""
        from concurrent.futures import ThreadPoolExecutor, as_completed
        sources = (
            ("llms.free", "/api/v1/providers?status=verified&noCard=true&openai=true"),
            ("freeinference.dev", "/data/providers.json"),
        )
        results = {}
        found = set()
        def fetch(host, path):
            source = "freeinference" if host == "freeinference.dev" else host
            return self._directory_candidates(source, self._get(host, path, should_stop=should_stop))
        if should_stop():
            return found
        with ThreadPoolExecutor(max_workers=len(sources), thread_name_prefix="api-directory") as executor:
            futures = {executor.submit(fetch, host, path): host for host, path in sources}
            for future in as_completed(futures):
                if should_stop():
                    continue
                host = futures[future]
                try:
                    endpoints = future.result()
                    found.update(endpoints)
                    results[host] = {"status": "ok", "endpoints": len(endpoints)}
                except Exception as exc:
                    results[host] = {"status": self._discovery_reason(exc), "endpoints": 0}
        if not should_stop():
            self.directory_results = results
        return found

    def _discover_parallel(self, should_stop):
        """Search public indexes concurrently. Results are metadata, not executable adapters."""
        from concurrent.futures import ThreadPoolExecutor, as_completed
        from urllib.parse import urlencode
        import hashlib
        searches = ("free llm api openai compatible in:name,description",
                    '"no api key" "openai" in:readme topic:llm',
                    '"keyless" "chat/completions" in:readme',
                    '"free" "openai compatible" "no signup" in:readme')
        # Search all independent GitHub queries for migration, rather than
        # waiting for several rotating discovery cycles. Ordinary Dream is unchanged.
        github_searches = searches if self.migration_reviews else (searches[self.discovery_scans % len(searches)],)
        queries = (
            *(("github", "api.github.com", "/search/repositories?" + urlencode({
                "q": query, "sort": "updated", "per_page": 20})) for query in github_searches),
            ("gitlab", "gitlab.com", "/api/v4/projects?" + urlencode({
                "search": "free llm api", "visibility": "public", "simple": "true", "per_page": 20})),
            ("npm", "registry.npmjs.org", "/-/v1/search?" + urlencode({
                "text": "free llm openai compatible api", "size": 20})),
            ("web", "html.duckduckgo.com", "/html/?" + urlencode({
                "q": "free LLM API OpenAI compatible no API key documentation"})),
            ("web", "html.duckduckgo.com", "/html/?" + urlencode({
                "q": "free AI inference API chat completions free models developer documentation"})),
        )
        repositories = {}
        def search(job):
            kind, host, path = job
            data = self._get(host, path, should_stop=should_stop)
            if kind == "web":
                from html.parser import HTMLParser
                from urllib.parse import urlsplit, parse_qs
                class Results(HTMLParser):
                    def __init__(self):
                        super().__init__(convert_charrefs=True)
                        self.links = []
                    def handle_starttag(self, tag, attrs):
                        attrs = dict(attrs)
                        if tag == "a" and "result__a" in (attrs.get("class") or "").split():
                            href = attrs.get("href")
                            if isinstance(href, str):
                                self.links.append(href)
                if not isinstance(data, str):
                    raise DreamApiError("Invalid search response")
                parser = Results()
                parser.feed(data)
                found = set()
                for href in parser.links:
                    try:
                        url = urlsplit(href)
                        if not url.hostname and url.path == "/l/":
                            url = urlsplit("https://html.duckduckgo.com" + href)
                        if url.hostname in ("duckduckgo.com", "html.duckduckgo.com"):
                            url = urlsplit(parse_qs(url.query).get("uddg", [""])[0])
                        host = url.hostname or ""
                        if (url.scheme == "https" and _DREAM_HOST.fullmatch(host)
                                and not url.username and not url.password and url.port in (None, 443)):
                            # Only the public host name enters the candidate list.
                            # Never follow search-result redirects or query strings.
                            found.add("web:" + host)
                            endpoint = self._endpoint_candidate(url.geturl())
                            if endpoint:
                                found.add(endpoint)
                    except ValueError:
                        continue
                return found
            if kind == "github":
                rows = data.get("items", []) if isinstance(data, dict) else []
                names = [r.get("full_name") for r in rows if isinstance(r, dict)]
                pattern = r"[A-Za-z0-9_.-]{1,80}/[A-Za-z0-9_.-]{1,100}"
            elif kind == "gitlab":
                rows = data if isinstance(data, list) else []
                names = ["gitlab:" + r["path_with_namespace"] for r in rows
                         if isinstance(r, dict) and isinstance(r.get("path_with_namespace"), str)]
                pattern = r"gitlab:[A-Za-z0-9_.-]{1,80}(?:/[A-Za-z0-9_.-]{1,100}){1,4}"
            else:
                rows = data.get("objects", []) if isinstance(data, dict) else []
                names = ["npm:" + r["package"]["name"] for r in rows if isinstance(r, dict)
                         and isinstance(r.get("package"), dict) and isinstance(r["package"].get("name"), str)]
                pattern = r"npm:(?:@[A-Za-z0-9_.-]{1,80}/)?[A-Za-z0-9_.-]{1,100}"
            found = {name for name in names if isinstance(name, str) and re.fullmatch(pattern, name)}
            for row in rows:
                if not isinstance(row, dict):
                    continue
                if kind == "github":
                    homepage = row.get("homepage")
                    name = row.get("full_name")
                    if (isinstance(name, str) and re.fullmatch(pattern, name)
                            and isinstance(row.get("default_branch"), str)
                            and row.get("private") is not True):
                        repositories[name] = row["default_branch"]
                elif kind == "npm":
                    package = row.get("package")
                    links = package.get("links", {}) if isinstance(package, dict) else {}
                    homepage = links.get("homepage") if isinstance(links, dict) else None
                else:
                    homepage = None
                endpoint = self._endpoint_candidate(homepage)
                if endpoint:
                    found.add(endpoint)
                found.update(self._explicit_api_mentions(row.get("description")))
                if kind == "npm":
                    package = row.get("package")
                    if isinstance(package, dict):
                        found.update(self._explicit_api_mentions(package.get("description")))
            return found
        found = set()
        completed = 0
        with ThreadPoolExecutor(max_workers=len(queries), thread_name_prefix="api-discovery") as executor:
            futures = {executor.submit(search, job): index for index, job in enumerate(queries)}
            errors = {}
            for future in as_completed(futures):
                try:
                    found.update(future.result())
                    completed += 1
                except Exception as exc:
                    index = futures[future]
                    errors[queries[index][0] + ":" + str(index+1)] = self._discovery_reason(exc)
        if not should_stop():
            found.update(self._discover_readmes(repositories, should_stop))
            self.discovery_errors = errors
        directory_hits = set()
        if self.migration_reviews and not should_stop():
            directory_hits = self._discover_directories(should_stop)
            found.update(directory_hits)
        if not should_stop():
            self.discovery_queries += len(queries)
            self.discovery_successes += completed
            if completed or directory_hits:
                # Keep endpoints awaiting a quota retry across rotating searches.
                found.update(c for c in self.candidates if c.startswith("endpoint:") and
                             (self.discovery_store is not None or
                              self._protected_key(c[9:]) in self.protected_providers or
                              self.protected_retry.get(self._protected_key(c[9:]), 0) > self.clock()))
                self.candidates = tuple(sorted(found))
                self.discovery_scans += 1
                self._sync_candidates()
            # Even a completely failed index search has real attempt counters.
            self._notify_discovery()

    def maintain(self, *, should_stop=lambda: False):
        """Refresh reviewed registry and find public integration candidates.

        Cadences apply to metadata discovery, not inference quotas.
        """
        now = self.clock()
        if should_stop():
            return
        # Restore and publish the accumulated list before slow network probes.
        if self.discovery_store is not None and not self._restored_queue:
            self._sync_candidates(restore=True)
            self._notify_discovery()
        if now >= self.next_catalog:
            self.next_catalog = now + 180
            try:
                data = self._get("raw.githubusercontent.com", _DREAM_CATALOG_PATH,
                                 should_stop=should_stop)
                current = self._manifest(data)
                if not should_stop():
                    self.health = {key: value for key, value in self.health.items()
                                   if key in self.protected_providers or (key in current and current[key] == self.providers.get(key))}
                    self.consult_metrics = {key: value for key, value in self.consult_metrics.items()
                                            if key in self.protected_providers or (key in current and current[key] == self.providers.get(key))}
                    # A reviewed registry entry is not proof of a usable
                    # free completion. New/changed routes enter quarantine.
                    self.pending_providers = {key: row for key, row in current.items()
                                              if self.providers.get(key) != row}
                    self.providers = {key: row for key, row in current.items()
                                      if self.providers.get(key) == row}
                    self.admission_proofs = {key: proof for key, proof in self.admission_proofs.items()
                        if proof["row"] == self.providers.get(key) or proof["row"] == self.protected_providers.get(key)}
            except Exception:
                # Temporary catalog failure does not disable the last usable registry.
                pass
        scan_due = not should_stop() and now >= self.next_discovery
        if scan_due and not self.migration_reviews:
            self.next_discovery = now + 300
            self._discover_parallel(should_stop)
        # Test reviewed endpoints concurrently. Unknown explicit API endpoints
        # can earn a separate anonymous, fixed-question review capability.
        from concurrent.futures import ThreadPoolExecutor, as_completed
        check_rows = dict(self.pending_providers)
        if self.recheck_enabled:
            check_rows.update((key, row) for key, row in self.providers.items()
                              if now >= self.recheck_at.get(key, 0))
        jobs = [(key, row) for key, row in check_rows.items()
                if now >= max(self.admission_retry.get(row, 0),
                              self.health.get(key, {}).get("retry", 0))]
        def probe(job):
            key, row = job
            if should_stop():
                raise DreamApiError("Paused")
            models = self._models(row, should_stop)
            self.model_catalogs[key] = tuple(models)
            if not models:
                raise DreamApiError("No free text models")
            candidates = [model for model in models if not re.search(
                r"(?:^|[-/])(?:vl|vision|audio|image|omni|reasoning|thinking)(?:[-/:]|$)",
                model, re.I)]
            preferred = set(candidates)
            for model in sorted(models, key=lambda name: name not in preferred):
                if should_stop():
                    raise DreamApiError("Paused")
                try:
                    data = self._get(row[1], row[2] + "/chat/completions",
                                     {"model": model, "messages": [{"role": "user",
                                        "content": "Reply with exactly CHPOK_OK and nothing else."}],
                                      "max_tokens": 128, "stream": False}, should_stop=should_stop)
                    choice = data["choices"][0]
                    message = choice["message"]
                    if (choice.get("finish_reason") == "stop"
                            and isinstance(message.get("content"), str)
                            and message["content"].strip() == "CHPOK_OK"
                            and not message.get("tool_calls")
                            and not message.get("function_call")
                            and self.model_matches(row, model, data.get("model", model), models)):
                        return len(models), model, data.get("model", model)
                except Exception as exc:
                    if should_stop() or getattr(exc, "retry_after", 0) or str(exc) in (
                            "HTTP 401", "HTTP 403", "HTTP 429", "Non-public network target",
                            "Credential destination refused", "Network request not admitted"):
                        raise
                    # One unsupported/broken model must not prevent admission
                    # of another healthy free model in the same catalog.
                    continue
            raise DreamApiError("Free completion probe refused")
        if jobs and not should_stop():
            with ThreadPoolExecutor(max_workers=len(jobs), thread_name_prefix="api-admission") as executor:
                futures = {executor.submit(probe, job): job for job in jobs}
                for future in as_completed(futures):
                    key, row = futures[future]
                    try:
                        count, requested, actual = future.result()
                        if not should_stop():
                            self.providers[key] = row
                            self.admission_proofs[key] = {"row": row, "requested": requested,
                                "model": actual, "probe": "CHPOK_OK", "time": time.time()}
                            self.pending_providers.pop(key, None)
                            self.admission_retry.pop(row, None)
                            self.admission_reasons.pop(key, None)
                            self.admission_failure_streak.pop(row, None)
                            self.recheck_at[key] = self.clock() + 240
                            self.health[key] = {"failures": 0, "retry": 0, "last": "online", "models": count}
                            self._notify_discovery()
                    except Exception as exc:
                        if not should_stop():
                            if self.recheck_enabled:
                                self.providers.pop(key, None)
                                self.pending_providers[key] = row
                                self.admission_proofs.pop(key, None)
                                self.recheck_at.pop(key, None)
                                self.model_catalogs.pop(key, None)
                            reason = connection_reason(exc)
                            _, delay, _ = connection_recovery(reason, catalog=True)
                            streak = min(7, self.admission_failure_streak.get(row, 0) + 1)
                            self.admission_failure_streak[row] = streak
                            self.admission_retry[row] = self.clock() + max(
                                min(3600, 60 * 2 ** (streak - 1)), delay, getattr(exc, "retry_after", 0))
                            self.admission_reasons[key] = reason
                            self._notify_discovery()
        if self.probe_unknown and not should_stop():
            if self.migration_reviews:
                # Provider-documented anonymous access. Neither declaration
                # grants admission: /models and an actual synthetic reply must pass.
                # https://docs.ovhcloud.com/en/guides/public-cloud/ai-machine-learning/ai-endpoints-function-calling
                # OVH documents two anonymous requests/minute/IP/model.
                self.candidates = tuple(dict.fromkeys(("endpoint:oai.aihorde.net/v1",
                    "endpoint:oai.endpoints.kepler.ai.cloud.ovh.net/v1", *self.candidates)))
            if not self._restored_queue:
                self._sync_candidates(restore=True)
            self._sync_candidates()
            self._notify_discovery()
            try:
                self._admit_protected(should_stop)
            finally:
                self._sync_candidates()
                self._notify_discovery()
        # Existing/restored endpoints can work before an Internet search or
        # slow README scan completes. New candidates enter the same gate.
        if scan_due and self.migration_reviews and not should_stop():
            self.next_discovery = self.clock() + 300
            self._discover_parallel(should_stop)
            if self.probe_unknown and not should_stop():
                self._admit_protected(should_stop)

    def _models(self, row, should_stop):
        _, host, base, rule = row
        data = self._get(host, base + "/models", should_stop=should_stop)
        if not isinstance(data, dict) or not isinstance(data.get("data"), list):
            raise DreamApiError("Invalid model catalog")
        models = set()
        for item in data["data"]:
            if not isinstance(item, dict):
                continue
            model = item.get("id")
            if type(model) is not str or not _DREAM_MODEL_ID.fullmatch(model):
                continue
            if rule == "suffix" and model.endswith(":free"):
                if item.get("available") is not False and item.get("billing_mode") in (None, "free"):
                    models.add(model)
            if row == DREAM_API_SEEDS[0] and model == "kilo-auto/free":
                models.add(model)
            if (rule == "billing" and item.get("billing_mode") == "free"
                    and item.get("available") is True and "chat" in (item.get("categories") or [])):
                models.add(model)
            if rule == "anonymous":
                # No account, key or payment information is sent. Reject
                # explicit paid rates; unknown pricing is synthetic-only.
                if item.get("available") is False or item.get("billing_mode") not in (None, "free"):
                    continue
                pricing = item.get("pricing")
                if pricing is not None:
                    if not isinstance(pricing, dict):
                        continue
                    try:
                        if any(float(pricing.get(k, 0)) != 0 for k in ("prompt", "completion", "request")):
                            continue
                    except (ValueError, TypeError, OverflowError):
                        continue
                if re.search(r"(?:^|[-/])(?:audio|image|embedding|embeddings|rerank)(?:[-/:]|$)", model, re.I):
                    continue
                models.add(model)
        if host == "oai.aihorde.net":
            return sorted(models, key=lambda name: (name != "koboldcpp/Llama-3.2-3B-Instruct",
                          not re.search("instruct|coder|flash|gemma-4", name, re.I), name))
        return sorted(models)

    @staticmethod
    def model_matches(row, requested, actual, models):
        if isinstance(actual, str) and actual in models:
            return True
        # Documented anonymous free-only router may report its backing model.
        return (row == DREAM_API_SEEDS[0] and requested == "kilo-auto/free"
                and isinstance(actual, str) and bool(_DREAM_MODEL_ID.fullmatch(actual)))

    def _failed(self, key, exc):
        state = self.health.get(key, {})
        failures = min(16, state.get("failures", 0) + 1)
        _, delay, _ = connection_recovery(connection_reason(exc))
        retry = max(delay, getattr(exc, "retry_after", 0), min(3600, 30 * 2 ** failures))
        self.health[key] = {"failures": failures, "retry": self.clock() + retry,
                            "last": "offline", "models": 0}

    def probe(self, *, should_stop=lambda: False):
        """One idle catalog probe, including recovery of previously offline routes."""
        now = self.clock()
        if should_stop() or now < self.next_probe:
            return
        rows = list(self.providers.values())
        if not rows:
            return
        self.next_probe = now + 300
        offset = self.probe_cursor % len(rows)
        self.probe_cursor += 1
        for row in rows[offset:] + rows[:offset]:
            key = row[0]
            if now < self.health.get(key, {}).get("retry", 0):
                continue
            try:
                models = self._models(row, should_stop)
                if not models:
                    raise DreamApiError("No free text models")
                if not should_stop():
                    # Catalog reachability is weaker than a verified completion.
                    self.health[key] = {"failures": 0, "retry": 0,
                                        "last": "catalog_ready", "models": len(models)}
            except Exception as exc:
                if not should_stop():
                    self._failed(key, exc)
            break

    def answer(self, topic, *, should_stop=lambda: False):
        from .skill_security import external_reference_findings
        if topic not in DREAM_API_TOPICS or should_stop():
            raise DreamApiError("Topic not admitted")
        self.maintain(should_stop=should_stop)
        rows = list(self.providers.values())
        if not rows:
            raise DreamApiError("No admitted providers")
        offset = self.cursor % len(rows)
        self.cursor += 1
        for row in rows[offset:] + rows[:offset]:
            key, host, base, _ = row
            if should_stop():
                break
            state = self.health.get(key, {})
            if self.clock() < state.get("retry", 0):
                continue
            try:
                models = self._models(row, should_stop)
                if not models:
                    raise DreamApiError("No free text models")
                # Rotate within the current live catalog, not stored model names.
                model = models[self.cursor % len(models)]
                data = self._get(host, base + "/chat/completions", {
                    "model": model, "messages": [
                        {"role": "user", "content": DREAM_API_TOPICS[topic][0]}],
                    "max_tokens": 32, "stream": False}, should_stop=should_stop)
                actual = data.get("model", model)
                message = data["choices"][0]["message"]
                answer = message["content"]
                if (should_stop() or not self.model_matches(row, model, actual, models) or message.get("tool_calls")
                        or message.get("function_call") or type(answer) is not str
                        or len(answer) > 512 or external_reference_findings(answer)
                        or answer.strip().casefold().rstrip(".;") != DREAM_API_TOPICS[topic][1]):
                    raise DreamApiError("Unverified answer")
                self.health[key] = {"failures": 0, "retry": 0, "last": "online",
                                    "models": len(models)}
                return actual, DREAM_API_TOPICS[topic][2], "https://" + host + base
            except Exception as exc:
                if should_stop():
                    break
                self._failed(key, exc)
        raise DreamApiError("No usable free API")

    @staticmethod
    def _consult_question(language, task):
        if task == "rust_review":
            return CONSULT_TASKS[task]
        return ("Language: " + language + ". " + CONSULT_TASKS[task] +
                " Give concise generic advice and optional small example. "
                "No external commands, credentials, network access or tool calls.")

    def _consult_reply(self, row, model, models, messages, should_stop, *, strict=False):
        """Single shared last-hop request and response validation."""
        from .skill_security import external_reference_findings
        key, host, base, _ = row
        sent = self.clock()
        data = self._get(host, base + "/chat/completions", {
            "model": model, "messages": messages,
            "max_tokens": 128 if key == "aihorde" else 1024, "stream": False},
            should_stop=should_stop)
        elapsed = max(0.0, self.clock() - sent)
        if should_stop():
            raise DreamApiError("Paused")
        try:
            choice = data["choices"][0]
            message = choice["message"]
            answer = message["content"]
            actual = data.get("model", model)
        except (KeyError, IndexError, TypeError, AttributeError) as exc:
            if strict:
                raise ValueError("Incomplete peer draft") from exc
            raise
        if (not self.model_matches(row, model, actual, models)
                or message.get("tool_calls") or message.get("function_call")):
            raise DreamApiError("Guardian rejected consultation")
        if type(answer) is not str or not answer.strip():
            if strict:
                raise ValueError("Empty peer text")
            raise DreamApiError("Guardian rejected consultation")
        if len(answer) > 12000 or external_reference_findings(answer):
            raise DreamApiError("Guardian rejected consultation")
        if strict and (model != "kilo-auto/free" and actual != model
                       or choice.get("finish_reason") not in (None, "stop")):
            raise ValueError("Incomplete or unexpected peer draft")
        return data, answer, actual, elapsed

    def _record_consult_success(self, key, models, data, elapsed, total):
        import math
        old = self.consult_metrics.get(key, {})
        count = min(1000000, old.get("count", 0) + 1)
        mean = total if not old else 0.75 * old["mean_seconds"] + 0.25 * total
        usage = data.get("usage")
        tokens = usage.get("completion_tokens") if isinstance(usage, dict) else None
        rate = (tokens / elapsed if type(tokens) is int and 0 < tokens <= 100000
                and elapsed > 0 and math.isfinite(tokens / elapsed) else None)
        self.consult_metrics[key] = {"count": count, "mean_seconds": mean,
                                     "last_seconds": total, "tokens_per_second": rate}
        # A late success must not clear a sibling's endpoint-wide quota fence.
        if self.clock() >= self.health.get(key, {}).get("retry", 0):
            self.health[key] = {"failures": 0, "retry": 0, "last": "online", "models": len(models)}
        return rate

    def consult(self, language, task, *, should_stop=lambda: False, progress=lambda state: None,
                file_mode=False, provider=None):
        """Screen public advice or complete restricted source before admission."""
        from .skill_security import external_file_findings
        if (type(language) is not str or language not in CONSULT_LANGUAGES
                or type(task) is not str or should_stop()):
            raise DreamApiError("Public consultation not admitted")
        if file_mode:
            if language != "python" or task not in FREE_FILE_TASKS:
                raise DreamApiError("Public file task not admitted")
            messages = [{"role": "system", "content": FREE_FILE_SYSTEM},
                        {"role": "user", "content": FREE_FILE_TASKS[task]}]
        else:
            if task not in CONSULT_TASKS:
                raise DreamApiError("Public consultation not admitted")
            if task == "rust_review":
                if language != "rust":
                    raise DreamApiError("Invalid review language")
            messages = [{"role": "user", "content": self._consult_question(language, task)}]
        available = self.review_providers if task == "rust_review" and not file_mode else self.providers
        if provider is not None:
            # Ordinary explicit routing is restricted to the regular admitted
            # provider pool, never protected synthetic-review-only routes.
            if file_mode or provider not in available:
                raise DreamApiError("Public consultation not admitted")
            rows = [available[provider]]
        else:
            rows = list(available.values())
        with self._consult_cursor_lock:
            self.consult_cursor += 1
            cursor = self.consult_cursor
        # Reviewer calls are independent consultations; randomize only the
        # admitted free routes, never the credential destination.
        if task == "rust_review" and not file_mode:
            import random
            random.shuffle(rows)
        # Explore occasionally, otherwise prefer measured end-to-end speed.
        elif cursor % 4 == 1 and rows:
            offset = (cursor // 4) % len(rows)
            rows = rows[offset:] + rows[:offset]
        else:
            rows.sort(key=lambda row: self.consult_metrics.get(row[0], {}).get("mean_seconds", float("inf")))
        for row in rows:
            key, host, base, _ = row
            if should_stop():
                break
            if self.clock() < self.health.get(key, {}).get("retry", 0):
                continue
            endpoint = "https://" + host + base
            start = self.clock()
            progress({"phase": "active", "endpoint": endpoint, "model": ""})
            model = None
            review = task == "rust_review" and not file_mode
            if review:
                self.review_attempts[key] = []
            try:
                models = self._models(row, should_stop)
                if not models:
                    raise DreamApiError("No free models")
                if review:
                    health = self.review_model_health.setdefault(key, {})
                    # Keep the history bounded by the current catalog.
                    for name in tuple(health):
                        if name not in models:
                            health.pop(name, None)
                    eligible = [name for name in models if self.clock() >= health.get(name, {}).get("retry", 0)]
                    if not eligible:
                        continue
                    verified = self.admission_proofs.get(key, {}).get("requested")
                    rank = {m:i for i,m in enumerate(models)}
                    choices = sorted(eligible, key=lambda name: (
                        health.get(name, {}).get("attempts", 0),
                        name == "kilo-auto/free", name != verified, rank[name]))
                else:
                    # Per-route rotation avoids starvation when several hosts
                    # advance the global consultation cursor concurrently.
                    with self._consult_cursor_lock:
                        index = self._consult_model_cursor.get(key, 0)
                        self._consult_model_cursor[key] = (index + 1) % len(models)
                    choices = [models[index % len(models)]]
                for model in choices:
                    if should_stop():
                        raise DreamApiError("Paused")
                    if review:
                        state = health.setdefault(model, {})
                        state["attempts"] = state.get("attempts", 0) + 1
                    try:
                        progress({"phase": "active", "endpoint": endpoint, "model": model})
                        data, answer, actual, elapsed = self._consult_reply(
                            row, model, models, messages, should_stop)
                        if review:
                            from .autonomous_migration import review_order
                            finish = data["choices"][0].get("finish_reason")
                            if finish != "stop" and not (row[3] == "anonymous" and finish is None):
                                raise ValueError("Incomplete peer draft")
                            review_order(answer)
                            state.update(streak=0, retry=0, successes=state.get("successes", 0)+1)
                            self.review_attempts[key].append({"model": model, "result": "verified"})
                        break
                    except Exception as exc:
                        if not review:
                            raise
                        reason = str(exc)
                        if not (re.fullmatch(r"HTTP [1-5][0-9]{2}", reason)
                                or reason in ("Guardian rejected consultation", "Incomplete peer draft",
                                              "Paused")):
                            reason = type(exc).__name__
                        self.review_attempts[key].append({"model": model, "result": reason})
                        if (should_stop() or getattr(exc, "retry_after", 0)
                                or not (str(exc) in ("HTTP 400", "HTTP 404", "HTTP 422")
                                        or (isinstance(exc, ValueError) and not isinstance(exc, DreamApiError)))):
                            raise
                        streak = state.get("streak", 0)+1
                        state.update(streak=streak, failures=state.get("failures", 0)+1,
                                     retry=self.clock()+min(1800, 60*2**min(5, streak-1)))
                else:
                    # All attempted models failed locally. Do not mark a
                    # provider unavailable merely because some models failed.
                    continue
                if file_mode and (data["choices"][0].get("finish_reason") in ("length", "content_filter")
                                  or external_file_findings(answer)):
                    raise DreamApiError("Guardian rejected generated source")
                if file_mode:
                    from .guardian_sandbox import verify_external_file
                    verified, _ = verify_external_file(answer, task, stop=should_stop)
                    if not verified:
                        raise DreamApiError("Guardian functional fixtures rejected source")
                total = max(0.0, self.clock() - start)
                with self._consult_cursor_lock:
                    rate = self._record_consult_success(key, models, data, elapsed, total)
                result = {"phase": "done", "endpoint": endpoint, "model": actual,
                          "seconds": total, "tokens_per_second": rate}
                progress(result)
                return answer, result
            except Exception as exc:
                if should_stop():
                    break
                if review and model is not None and str(exc) not in ("HTTP 401", "HTTP 403", "HTTP 429"):
                    state = self.review_model_health.setdefault(key, {}).setdefault(model, {})
                    streak = state.get("streak", 0)+1
                    state.update(streak=streak, failures=state.get("failures", 0)+1,
                                 retry=self.clock()+max(min(1800, 60*2**min(5, streak-1)),
                                                        getattr(exc, "retry_after", 0)))
                    if isinstance(exc, ValueError) and not isinstance(exc, DreamApiError):
                        continue
                self._failed(key, exc)
        progress({"phase": "cancelled" if should_stop() else "unavailable"})
        raise DreamApiError("No usable free consultation")

    def consult_all(self, language, task, *, should_stop=lambda: False,
                    progress=lambda state: None):
        """All eligible independent text models, one catalog per admitted host.

        Uses the existing pool reservation, public-only prompts, last-hop
        validator and shared migration model selection. Real quota feedback
        reduces subsequent concurrency; no static model-count ceiling.
        """
        if (type(language) is not str or language not in CONSULT_LANGUAGES
                or type(task) is not str or task not in CONSULT_TASKS
                or task == "rust_review" or should_stop()):
            raise DreamApiError("Public consultation not admitted")
        now = self.clock()
        routes = {}
        hosts = {row[1] for key, row in self.providers.items()
                 if now < self.health.get(key, {}).get("retry", 0)}
        for key, row in tuple(self.providers.items()):
            if row[1] in hosts:
                continue
            hosts.add(row[1])
            routes[key] = row
        if not routes:
            progress({"phase": "unavailable"})
            raise DreamApiError("No eligible free providers")
        messages = [{"role": "user", "content": self._consult_question(language, task)}]
        states = {key: {"phase": "queued", "models": {}} for key in routes}
        state_lock = threading.RLock()
        started = self.clock()

        def snapshot():
            return {key: {**state, "models": {m: dict(s) for m, s in state["models"].items()}}
                    for key, state in states.items()}

        def update(key, state, model=None):
            with state_lock:
                if model is None:
                    states[key].update(state)
                else:
                    states[key]["models"][model] = dict(state)
                progress({**state, "phase": "active", "peers": snapshot()})

        def run_route(key):
            row = routes[key]
            _, host, base, _ = row
            endpoint = "https://" + host + base
            def stopped():
                return should_stop() or self.providers.get(key) != row
            if stopped():
                return []
            update(key, {"phase": "catalog", "endpoint": endpoint})
            try:
                catalog = self._models(row, stopped)
                if not catalog:
                    raise DreamApiError("No free text models")
            except Exception as exc:
                if not stopped():
                    with self._consult_cursor_lock:
                        self._failed(key, exc)
                update(key, {"phase": "unavailable", "endpoint": endpoint})
                return []
            with self._consult_cursor_lock:
                health = self.consult_model_health.setdefault(row, {})
                for name in tuple(health):
                    if name not in catalog:
                        health.pop(name, None)
                        self.consult_last_dispatch.pop((row, name), None)
                eligible = eligible_text_models(catalog, health, self.clock())
                eligible.sort(key=lambda model: (
                    not bool(health.get(model, {}).get("retry", 0)),
                    self.consult_last_dispatch.get((row, model), float("-inf"))))
                capacity = self.consult_host_capacity.get(host, len(eligible))
                selected = eligible[:capacity]
            update(key, {"phase": "active", "endpoint": endpoint, "eligible": len(eligible),
                         "scheduled": len(selected), "models": {m: {"phase": "queued"} for m in selected}})
            results = {}
            quota_seen = False
            def run_model(model):
                nonlocal quota_seen
                with self._consult_cursor_lock:
                    if stopped() or self.clock() < self.health.get(key, {}).get("retry", 0):
                        return None
                    self.consult_last_dispatch[(row, model)] = self.clock()
                update(key, {"phase": "active", "endpoint": endpoint, "model": model}, model)
                before = self.clock()
                try:
                    data, answer, actual, elapsed = self._consult_reply(
                        row, model, catalog, messages, stopped, strict=True)
                    if stopped():
                        return None
                    total = max(0.0, self.clock() - before)
                    with self._consult_cursor_lock:
                        rate = self._record_consult_success(key, catalog, data, elapsed, total)
                        model_state = health.setdefault(model, {})
                        model_state.update(streak=0, retry=0, successes=model_state.get("successes", 0)+1)
                    result = {"phase": "done", "endpoint": endpoint, "model": actual,
                              "requested_model": model, "seconds": total, "tokens_per_second": rate}
                    update(key, result, model)
                    return answer, result
                except Exception as exc:
                    if stopped():
                        return None
                    reason = connection_reason(exc)
                    action, delay, scope = connection_recovery(reason)
                    # Malformed or incomplete responses are model-specific;
                    # network, authorization, security and quota are not.
                    if isinstance(exc, ValueError) and not isinstance(exc, DreamApiError):
                        scope = "model"
                    with self._consult_cursor_lock:
                        if scope == "endpoint" or getattr(exc, "retry_after", 0):
                            old_retry = self.health.get(key, {}).get("retry", 0)
                            if self.clock() >= old_retry:
                                self._failed(key, exc)
                            else:
                                self.health[key]["retry"] = max(old_retry, self.clock()+delay,
                                                                 self.clock()+getattr(exc, "retry_after", 0))
                            if action == "quota" and not quota_seen:
                                quota_seen = True
                                self.consult_host_capacity[host] = max(1, len(selected)//2)
                        else:
                            state = health.setdefault(model, {})
                            streak = min(16, state.get("streak", 0)+1)
                            state.update(streak=streak, retry=self.clock()+min(1800, 60*2**(streak-1)),
                                         failures=state.get("failures", 0)+1)
                    update(key, {"phase": "unavailable", "endpoint": endpoint,
                                 "model": model, "reason": reason}, model)
                    return None

            for model, result, error in parallel_peer_results(selected, run_model, stopped,
                                                              thread_name="agent-model"):
                if error is None and result is not None:
                    results[model] = result
                else:
                    with state_lock:
                        if states[key]["models"][model]["phase"] in ("queued", "active"):
                            update(key, {"phase": "skipped", "model": model}, model)
            with self._consult_cursor_lock:
                if (not stopped() and not quota_seen and len(results) == len(selected)
                        and selected and host in self.consult_host_capacity
                        and self.clock() >= self.health.get(key, {}).get("retry", 0)):
                    self.consult_host_capacity[host] += 1
            update(key, {"phase": "done" if results else "unavailable",
                         "successful": len(results), "attempted": sum(
                             state["phase"] in ("done", "unavailable")
                             for state in states[key]["models"].values())})
            return [results[m] for m in selected if m in results]

        progress({"phase": "active", "peers": snapshot()})
        results = {}
        for key, result, error in parallel_peer_results(routes, run_route, should_stop,
                                                        thread_name="agent-consult"):
            if error is None:
                results[key] = result
            else:
                update(key, {"phase": "unavailable"})
        if should_stop():
            progress({"phase": "cancelled"})
            raise DreamApiError("Paused")
        # Round-robin across providers so context truncation cannot favor the
        # first provider's large catalog over every other successful provider.
        from itertools import zip_longest
        answers = [item for group in zip_longest(*(results.get(key, []) for key in routes))
                   for item in group if item is not None]
        if not answers:
            progress({"phase": "unavailable", "peers": snapshot()})
            raise DreamApiError("No usable free consultation")
        progress({**answers[0][1], "phase": "done",
                  "seconds": max(0.0, self.clock() - started),
                  "peers": snapshot(), "successful": len(answers),
                  "attempted": sum(state.get("attempted", 0) for state in states.values()),
                  "providers_attempted": len(routes)})
        return answers

    def status(self):
        providers = {key: dict(self.health.get(key, {"last": "unknown", "models": 0}))
                     for key in tuple(self.providers)}
        return {"providers": providers,
                "available_providers": [key for key, state in providers.items()
                                        if state["last"] in ("online", "catalog_ready")],
                "discovery_candidates": list(self.candidates),
                "consult_metrics": {key: dict(value) for key, value in self.consult_metrics.copy().items()}}


def dream_api_answer(topic: str, *, should_stop=lambda: False) -> tuple[str, str]:
    """Compatibility helper; long-lived services use their own shared pool."""
    model, lesson, _ = DreamApiPool().answer(topic, should_stop=should_stop)
    return model, lesson


_GEMINI_CATALOG_CACHE = ("", 0.0, ())


def gemini_free_catalog(key, *, should_stop=lambda: False, transport=None):
    """Intersect the reviewed Free Tier allowlist with actual text API capabilities.
    Catalog admission never implies actual quota, billing state or inference health.
    """
    from urllib.parse import quote
    from .cloud_agents import GEMINI_FREE_TEXT_MODELS, gemini_free_key_fingerprint
    global _GEMINI_CATALOG_CACHE
    if not key or should_stop():
        raise DreamApiError("Gemini not configured")
    fingerprint = gemini_free_key_fingerprint(key)
    cached_key, expiry, cached_models = _GEMINI_CATALOG_CACHE
    if transport is None and fingerprint == cached_key and time.monotonic() < expiry:
        return cached_models
    call = transport or _dream_http
    found = set()
    token = ""
    for _ in range(5):
        if should_stop():
            raise DreamApiError("Paused")
        path = "/v1beta/models?pageSize=100" + ("&pageToken=" + quote(token, safe="") if token else "")
        data = call("generativelanguage.googleapis.com", path, should_stop=should_stop, gemini_key=key)
        if not isinstance(data, dict) or not isinstance(data.get("models"), list):
            raise DreamApiError("Invalid model catalog")
        for item in data["models"]:
            if not isinstance(item, dict):
                continue
            name = item.get("name")
            methods = item.get("supportedGenerationMethods")
            if isinstance(name, str) and name.startswith("models/") and isinstance(methods, list) and "generateContent" in methods:
                found.add(name.removeprefix("models/"))
        token = data.get("nextPageToken", "")
        if not token:
            break
        if not isinstance(token, str) or len(quote(token, safe="")) > 512:
            raise DreamApiError("Invalid model catalog")
    models = tuple(model for model in GEMINI_FREE_TEXT_MODELS if model in found)
    if transport is None:
        _GEMINI_CATALOG_CACHE = (fingerprint, time.monotonic() + 300, models)
    return models


def gemini_free_generate(settings, payload, *, should_stop=lambda: False, transport=None,
                         on_model=lambda model: None, timeout=75, prefer_lite=False,
                         on_timeout=lambda model: None, model_order=None):
    """Autonomous Gemini is always free-only. Never retry quota or auth failures."""
    from .cloud_agents import gemini_free_confirmed
    if not gemini_free_confirmed(settings):
        raise DreamApiError("Gemini Free Tier confirmation required")
    key = settings.api_key.strip()
    models = gemini_free_catalog(key, should_stop=should_stop, transport=transport)
    if not models:
        raise DreamApiError("No approved Gemini Free Tier text models")
    if prefer_lite:
        models = tuple(sorted(models, key=lambda model: not model.endswith("-lite")))
    if model_order is not None:
        ordered = tuple(model_order(models))
        if not ordered or len(set(ordered)) != len(ordered) or any(m not in models for m in ordered):
            raise DreamApiError("No approved Gemini Free Tier text models")
        models = ordered
    call = transport or _dream_http
    for model in models:
        if should_stop():
            raise DreamApiError("Paused")
        on_model(model)
        try:
            data = call("generativelanguage.googleapis.com", "/v1beta/models/" + model + ":generateContent",
                        payload, should_stop=should_stop, gemini_key=key, timeout=timeout)
            return data, model
        except TimeoutError:
            # The provider may still be processing this request. Do not resend
            # immediately; let the caller's cooldown run before the next job.
            on_timeout(model)
            raise
        except DreamApiError as exc:
            # A removed model may be replaced by another admitted model. A 429
            # may be project-wide, so honor caller backoff instead of retrying.
            if str(exc) in ("HTTP 500", "HTTP 502", "HTTP 503", "HTTP 504"):
                on_timeout(model)
            if str(exc) != "HTTP 404" or model == models[-1]:
                raise


def gemini_migration_review(settings, *, should_stop=lambda: False, transport=None,
                            model_order=None, on_model=lambda model: None):
    """Use the configured Gemini key only for a fixed synthetic migration question."""
    data, model = gemini_free_generate(settings,
                {"contents": [{"parts": [{"text": CONSULT_TASKS["rust_review"]}]}],
                 "generationConfig": {"maxOutputTokens": 1024, "temperature": 0}},
                should_stop=should_stop, transport=transport, timeout=30, prefer_lite=model_order is None,
                model_order=model_order, on_model=on_model)
    if should_stop():
        raise DreamApiError("Paused")
    candidate = data["candidates"][0]
    if candidate.get("finishReason") != "STOP":
        raise DreamApiError("Incomplete Gemini review")
    parts = candidate["content"]["parts"]
    if any(not isinstance(part, dict) or "functionCall" in part or "executableCode" in part for part in parts):
        raise DreamApiError("Unexpected Gemini action")
    answer = "".join(part.get("text", "") for part in parts if not part.get("thought"))
    if len(answer) > 256:
        raise DreamApiError("Invalid Gemini review")
    from .autonomous_migration import review_order
    review_order(answer)
    return answer, {"model": model, "endpoint": "https://generativelanguage.googleapis.com/v1beta"}
