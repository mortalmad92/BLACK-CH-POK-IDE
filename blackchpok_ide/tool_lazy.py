"""Лінива маршрутизація інструментів: компактний реєстр замість усіх схем.

Проблема, яку це вирішує. Коли підключено MCP-сервер, пам'ять NEUROMESH і
скіли, кількість інструментів переходить за шістдесят. Кожен — це повна
JSON-схема з описами параметрів: разом близько 20 000 токенів. Локальна
модель із вікном 16 384 не має куди подіти такий запит, і сервер обриває
з'єднання (``WinError 10054``) ще до першого токена відповіді. Користувач
бачить «модель не працює», хоч вона працює.

Що робить цей модуль. Замість «усе або нічого»:

1. **Компактний реєстр.** Моделі показують ОДИН рядок на інструмент:
   назву, коротке призначення й категорію. Параметрів там немає — вони
   займають 90% обсягу схеми.
2. **Повні схеми — на вимогу.** Модель бачить повну схему лише тоді, коли
   справді збирається викликати інструмент (``load_tools``) або коли
   схема вже завантажена в цьому діалозі.
3. **Жодних втрат.** Інструмент, схему якого не завантажено, усе одно
   можна викликати через ``run_tool`` — він приймає назву й аргументи.
   Тобто лінивість не «ховає» можливості, а лише економить місце.
4. **Кеш із правильною інвалідацією.** Схеми кешуються; коли реєстр
   змінюється (MCP перезапустився, пам'ять підключилась), кеш
   перебудовується, а «завантажені» назви, яких більше немає, зникають.

Коли лінивість НЕ вмикається. Якщо повний набір схем спокійно вміщається
в бюджет, він і передається повністю: зайва церемонія з
``load_tools`` коштувала б моделі зайвого кроку без жодної вигоди. Рішення
ухвалюється за РЕАЛЬНИМ розміром, а не за кількістю назв навмання.

Модуль не тягне tkinter, не робить мережевих викликів і не знає нічого про
конкретний виконавець: йому передають готові схеми, а виконує їх агент.
"""

from __future__ import annotations

import heapq
import json
import logging
import re
from dataclasses import dataclass, field
from typing import Any, Callable, Iterable, Mapping, Sequence

from . import context_budget

LOG = logging.getLogger("blackchpok.tool_lazy")

__all__ = [
    "COMPACT_DESCRIPTION_LIMIT",
    "COMPACT_DESCRIPTION_TIGHT",
    "COMPACT_PARAM_LIMIT",
    "COMPACT_PARAM_TIGHT",
    "CONTROL_FIND",
    "CONTROL_LOAD",
    "CONTROL_RUN",
    "CONTROL_TOOLS",
    "CORE_TOOLS",
    "LazyToolRouter",
    "ToolCard",
    "compact_schema",
    "compact_schemas",
    "control_schemas",
    "is_control_tool",
]

# ── Рівні пріоритету ────────────────────────────────────────────────────────
#
# Пріоритет визначає, чия ПОВНА схема лишається в запиті, коли місця
# бракує. Він НЕ визначає доступність: інструмент нижчого рівня однаково
# можна знайти в реєстрі та викликати.

TIER_CORE = 0        # без цього агент не працює зовсім
TIER_PROJECT = 1     # пошук і аналіз проєкту
TIER_SPECIAL = 2     # спеціалізовані можливості (сторінка, зір, застосунок)
TIER_RARE = 3        # рідко вживані
TIER_EXTERNAL = 4    # зовнішні джерела: MCP, пам'ять, скіли, соцмережі

TIER_TITLES: dict[int, str] = {
    TIER_CORE: "ядро",
    TIER_PROJECT: "проєкт",
    TIER_SPECIAL: "спеціальні",
    TIER_RARE: "рідкі",
    TIER_EXTERNAL: "зовнішні",
}

#: Інструменти, без яких агент не виконує основну роботу. Їхні повні схеми
#: передаються завжди — навіть коли лінивість увімкнена. Причина проста:
#: економити один крок на читанні файлу означало б платити зайвим кроком
#: моделі в КОЖНОМУ завданні.
CORE_TOOLS: tuple[str, ...] = (
    "read_file", "write_file", "edit_file",
    "run_command",
    "project_screenshot",
    "app_screenshot", "append_file",
    "list_dir", "search_text", "find_files", "run_command",
    "project_tree", "python_check", "git_status", "git_diff",
    # ── ІНТЕРНЕТ — таке саме ядро, як читання файлу ──────────────────────
    # Заміряно 21.11.2026: на запит «Знайди актуальну ціну на SOL» у наборі
    # було 17 схем із 65, і ``search_web`` серед них НЕ було. Модель бачила
    # лише ``search_text`` (пошук по файлах проєкту) — і слухняно шукала
    # ціну SOLANи в репозиторії: «Нічого не знайдено».
    #
    # Причина: при звуженні набору інтернет-інструменти мали рівень
    # ``TIER_EXTERNAL``/нижчий і відкидались ПЕРШИМИ. Але без мережі агент
    # не може відповісти на жодне питання про свіжі дані — це не «рідка
    # можливість», а базова потреба, як читання файлу.
    "search_web", "fetch_url",
)

#: Інструменти керування реєстром. Вони завжди доступні — саме вони й
#: роблять лінивість безпечною, бо дають шлях до БУДЬ-ЯКОГО інструмента.
CONTROL_FIND = "find_tools"
CONTROL_LOAD = "load_tools"
CONTROL_RUN = "run_tool"
CONTROL_TOOLS: tuple[str, ...] = (CONTROL_FIND, CONTROL_LOAD, CONTROL_RUN)

#: Назви цих інструментів не можна передавати в ``run_tool``: інакше модель
#: зробила б нескінченну рекурсію замість роботи.
_RECURSION_GUARD: frozenset[str] = frozenset(CONTROL_TOOLS)


def is_control_tool(name: str) -> bool:
    """Чи це інструмент керування реєстром (``find_tools`` тощо)."""
    return str(name or "").strip() in _RECURSION_GUARD


#: Скільки символів опису ІНСТРУМЕНТА лишаємо при стисненні.
COMPACT_DESCRIPTION_LIMIT = 90

#: Скільки символів опису ПАРАМЕТРА лишаємо при стисненні.
COMPACT_PARAM_LIMIT = 60

#: Скільки символів опису лишаємо при СИЛЬНОМУ стисненні (вузьке вікно).
COMPACT_DESCRIPTION_TIGHT = 70

#: Скільки символів опису параметра при сильному стисненні.
COMPACT_PARAM_TIGHT = 40


def compact_schema(schema: Mapping[str, Any], *,
                   description_limit: int = COMPACT_DESCRIPTION_LIMIT,
                   param_limit: int = COMPACT_PARAM_LIMIT) -> dict[str, Any]:
    """Стиснути схему інструмента, НЕ змінюючи його можливостей.

    Навіщо. Вимога користувача (21.11.2026): «ніяких режимів лінивий, тільки
    повний режим». Але повний набір (60 інструментів) у сирому вигляді важить
    9302 токени, а бюджет схем у вікні 16k — 8113. Раніше вибір був «або
    ховати інструменти, або переповнити контекст».

    Третій шлях: лишити ВСІ інструменти, але скоротити описи. Заміряно на
    справжньому реєстрі: 9302 → 7058 токенів (на 24% менше), і всі назви,
    типи та обов'язкові параметри лишаються на місці.

    Що НЕ чіпаємо:
    * назву, ``type``, ``required``, ``enum``, ``default`` — тобто все, за
      чим модель дзвонить інструмент;
    * вкладені схеми (``items``, ``oneOf``) — там описи теж коротшають, але
      структура лишається.
    """
    try:
        clone = json.loads(json.dumps(schema, ensure_ascii=False))
    except (TypeError, ValueError):
        return dict(schema)
    fn = clone.get("function")
    if not isinstance(fn, dict):
        return clone
    body = " ".join(str(fn.get("description") or "").split())
    if len(body) > description_limit:
        cut = body[:description_limit]
        # Обриваємо на межі речення, а не посеред слова: «…; …» читається
        # моделлю як зламаний текст і плутає її більше, ніж короткий опис.
        for separator in (". ", " — ", "; ", ", "):
            position = cut.rfind(separator)
            if position > max(30, description_limit // 3):
                cut = cut[:position]
                break
        body = cut.rstrip(" .,;—-") + "…"
    fn["description"] = body
    parameters = fn.get("parameters")
    if isinstance(parameters, dict):
        _compact_properties(parameters.get("properties"), param_limit)
    return clone


def _compact_properties(properties: Any, limit: int) -> None:
    """Скоротити описи параметрів (рекурсивно, але структуру не чіпаємо)."""
    if not isinstance(properties, dict):
        return
    for spec in properties.values():
        if not isinstance(spec, dict):
            continue
        text = " ".join(str(spec.get("description") or "").split())
        if len(text) > limit:
            spec["description"] = text[: max(10, limit - 1)].rstrip(" .,;—-") + "…"
        elif not text:
            spec.pop("description", None)
        else:
            spec["description"] = text
        _compact_properties(spec.get("properties"), limit)
        items = spec.get("items")
        if isinstance(items, dict):
            _compact_properties(items.get("properties"), limit)


def compact_schemas(schemas: Iterable[Mapping[str, Any]], *,
                    description_limit: int = COMPACT_DESCRIPTION_LIMIT,
                    param_limit: int = COMPACT_PARAM_LIMIT
                    ) -> list[dict[str, Any]]:
    """Стиснути набір схем (усі інструменти лишаються)."""
    return [compact_schema(schema, description_limit=description_limit,
                           param_limit=param_limit) for schema in schemas]

#: Поріг, після якого повний набір схем вважається завеликим для передачі
#: цілком. Виміряно: одна повна схема — у середньому 350 токенів, тож
#: 60 інструментів дають ≈21 000 токенів, що саме й ламало вікно 16 384.
MAX_EAGER_TOOLS = 999

#: Скільки символів опису інструмента лишаємо в компактному реєстрі.
CARD_DESCRIPTION_LIMIT = 90


@dataclass(frozen=True)
class ToolCard:
    """Один рядок компактного реєстру.

    ``schema_key`` — ідентифікатор, за яким можна отримати ПОВНУ схему. Для
    вбудованих це власне назва, для зовнішніх — повне ім'я з префіксом, яке
    модель передає у ``load_tools``.
    """

    name: str
    purpose: str
    category: str = "files"
    tier: int = TIER_RARE
    schema_key: str = ""

    @property
    def tier_title(self) -> str:
        return TIER_TITLES.get(self.tier, "інші")

    def line(self) -> str:
        """Один рядок для моделі: назва, призначення, категорія."""
        purpose = self.purpose or "дія"
        return f"- {self.name} [{self.category}] — {purpose}"

    def searchable(self) -> str:
        return f"{self.name} {self.purpose} {self.category}".lower()


# ── Схеми інструментів керування реєстром ───────────────────────────────────
#
# Вони навмисно КОРОТКІ: це єдине, що додається до запиту постійно. Кожне
# зайве слово тут коштує токенів у кожному кроці кожного діалогу.

def control_schemas() -> list[dict[str, Any]]:
    """Три маленькі схеми, які роблять реєстр доступним для моделі."""
    return [
        {
            "type": "function",
            "function": {
                "name": CONTROL_FIND,
                "description": (
                    "Знайти інструмент у повному реєстрі IDE за словами. "
                    "Повертає назви й призначення; query=core:назва — офлайн довідка про модуль IDE. Виклич це, якщо потрібної "
                    "дії немає серед уже показаних інструментів."),
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": ("слова для пошуку: дія, об'єкт або "
                                            "частина назви (напр. «скріншот»)",
                                            ),
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Результатів на сторінку (1–24, типово 8)",
                        },
                        "offset": {
                            "type": "integer",
                            "description": "Зміщення для наступної сторінки (типово 0)",
                        },
                    },
                    "required": ["query"],
                },
            },
        },
        {
            "type": "function",
            "function": {
                "name": CONTROL_LOAD,
                "description": (
                    "Завантажити ПОВНІ схеми інструментів, щоб бачити їхні "
                    "параметри. Після цього інструмент можна викликати "
                    "звичайним способом у наступному кроці."),
                "parameters": {
                    "type": "object",
                    "properties": {
                        "names": {
                            "type": "array",
                            "items": {"type": "string"},
                            "description": ("точні назви інструментів із "
                                            "компактного реєстру"),
                        },
                    },
                    "required": ["names"],
                },
            },
        },
        {
            "type": "function",
            "function": {
                "name": CONTROL_RUN,
                "description": (
                    "Викликати БУДЬ-ЯКИЙ інструмент реєстру за назвою, навіть "
                    "якщо його повна схема не завантажена. Аргументи — об'єкт "
                    "із параметрами цього інструмента."),
                "parameters": {
                    "type": "object",
                    "properties": {
                        "name": {
                            "type": "string",
                            "description": "точна назва інструмента з реєстру",
                        },
                        "arguments": {
                            "type": "object",
                            "description": ("параметри виклику; якщо їх немає — "
                                            "порожній об'єкт"),
                        },
                    },
                    "required": ["name"],
                },
            },
        },
    ]


def _schema_name(schema: Mapping[str, Any]) -> str:
    function = schema.get("function") if isinstance(schema, Mapping) else None
    if isinstance(function, Mapping):
        return str(function.get("name") or "").strip()
    return ""


def _schema_purpose(schema: Mapping[str, Any]) -> str:
    function = schema.get("function") if isinstance(schema, Mapping) else None
    if not isinstance(function, Mapping):
        return ""
    text = str(function.get("description") or "").strip()
    if not text:
        return ""
    # Беремо перше речення: повний опис у реєстрі не потрібен, він є у схемі.
    for stop in (". ", ".\n", "; "):
        cut = text.find(stop)
        if 0 < cut <= CARD_DESCRIPTION_LIMIT:
            text = text[:cut]
            break
    text = " ".join(text.split())
    return text if len(text) <= CARD_DESCRIPTION_LIMIT \
        else text[: CARD_DESCRIPTION_LIMIT - 1] + "…"


def _category_of(name: str, spec_category: str = "") -> str:
    """Категорія для реєстру: зі специфікації, інакше — за префіксом."""
    if spec_category:
        return spec_category
    if name.startswith("mcp__"):
        parts = name.split("__")
        return parts[1] if len(parts) > 2 else "mcp"
    if name.startswith("router:"):
        return "mcp"
    if name.startswith("memory_"):
        return "memory"
    if name in ("list_skills", "read_skill"):
        return "skill"
    return "files"


class LazyToolRouter:
    """Реєстр інструментів, який віддає моделі повні схеми на вимогу.

    Один екземпляр живе в :class:`blackchpok_ide.agent.AgentRunner` і
    переживає кроки циклу. Виклик :meth:`update` перебудовує реєстр із
    АКТУАЛЬНОГО набору схем — саме там відбувається інвалідація кешу.
    """

    def __init__(
        self,
        *,
        priority: Sequence[str] = (),
        max_eager: int = MAX_EAGER_TOOLS,
        emit: Callable[..., None] | None = None,
    ) -> None:
        self._priority: dict[str, int] = {
            str(name): index for index, name in enumerate(priority or ())
        }
        self._max_eager = max(len(CORE_TOOLS) + len(CONTROL_TOOLS),
                              int(max_eager or MAX_EAGER_TOOLS))
        self._emit_callback = emit
        #: Усі схеми, які зараз існують (джерело істини для реєстру).
        self._all: dict[str, dict[str, Any]] = {}
        #: Компактний реєстр у порядку показу.
        self._cards: list[ToolCard] = []
        #: Назви, чиї повні схеми вже показані моделі.
        self._loaded: set[str] = set()
        self._recent: dict[str, None] = {}
        self._economical = False
        #: Чи ввімкнено лінивість для ПОТОЧНОГО набору.
        self._lazy = False
        #: Причина рішення — для журналу й для індикатора в інтерфейсі.
        self._reason = ""
        #: Бюджет схем у токенах (0 = не заданий).
        self._budget = 0
        #: Відбиток набору схем: за ним визначаємо, що реєстр змінився.
        self._signature = ""
        #: Лічильники для інтерфейсу (скільки схем реально пішло моделі).
        self.eager_count = 0
        self.total_count = 0
        self.loaded_count = 0

    # ── реєстр ──────────────────────────────────────────────────────────────
    def update(
        self,
        schemas: Iterable[Mapping[str, Any]],
        *,
        budget_tokens: int = 0,
        token_counter: Callable[[Any], int] | None = None,
        specs: Mapping[str, Any] | None = None,
        force_full: bool = False,
        economical: bool = False,
    ) -> bool:
        """Перебудувати реєстр. Повертає ``True``, якщо ввімкнено лінивість.

        ``budget_tokens`` — скільки токенів відведено під схеми. Якщо 0,
        рішення ухвалюється лише за кількістю (:data:`MAX_EAGER_TOOLS`).

        ``force_full=True`` — НЕ вмикати лінивість, навіть якщо набір
        завеликий за кількістю чи бюджетом.

        Навіщо прапорець. Вимога користувача (21.11.2026): «ніяких режимів
        лінивий, тільки повний режим з повною автономією!». Лінивість
        економила токени, але коштувала дорожче: модель не бачила потрібного
        інструмента, витрачала кроки на ``load_tools`` і застрягала. Тепер
        рішення ухвалює викликач, а не поріг навмання; для вузьких вікон
        запобіжник лишається (див. ``AgentRunner.tool_schemas``).
        """
        fresh: dict[str, dict[str, Any]] = {}
        for schema in schemas or ():
            if not isinstance(schema, Mapping):
                continue
            name = _schema_name(schema)
            if not name or name in _RECURSION_GUARD:
                continue
            fresh[name] = dict(schema)
        if not fresh:
            self._all = {}
            self._cards = []
            self._loaded.clear()
            self._recent.clear()
            self._lazy = False
            self._reason = "інструментів немає"
            self._signature = ""
            self.eager_count = self.total_count = self.loaded_count = 0
            return False

        signature = "\u0000".join(sorted(fresh))
        if signature != self._signature:
            # Реєстр змінився: старі схеми більше не дійсні, а «завантажені»
            # назви, яких уже немає, прибираємо — інакше модель бачила б
            # кнопку, якої не існує.
            gone = self._loaded - set(fresh)
            if gone:
                LOG.info("Інструменти зникли з реєстру: %s",
                         ", ".join(sorted(gone)))
            self._loaded &= set(fresh)
            self._recent = {name: None for name in self._recent if name in fresh}
            self._signature = signature
        self._all = fresh
        self._rebuild_cards(specs or {})

        # Cache estimates, not the caller's potentially model-bound counter.
        self._schema_costs = {name: self._cost([item], token_counter)
                              for name, item in fresh.items()}
        total_tokens = sum(self._schema_costs.values())
        over_count = len(fresh) > self._max_eager
        over_budget = bool(budget_tokens) and total_tokens > int(budget_tokens)
        self._economical = bool(economical)
        self._lazy = not force_full and (over_count or over_budget
                                         or (economical and len(fresh) > 8))
        self._budget = int(budget_tokens or 0)
        self._discovery_cost = (self._cost(control_schemas(), token_counter)
                                if self._lazy and self._budget > 0 else 0)
        if force_full and (over_count or over_budget):
            why = []
            if over_budget:
                why.append(f"схеми {total_tokens} токенів > бюджету "
                           f"{int(budget_tokens)}")
            if over_count:
                why.append(f"інструментів {len(fresh)} > {self._max_eager}")
            self._reason = ("повний набір на вимогу (" + "; ".join(why)
                            + ") — лінивість вимкнено")
        elif self._lazy:
            why = ["economical on-demand registry"] if economical else []
            if over_budget:
                why.append(f"схеми {total_tokens} токенів > бюджету "
                           f"{int(budget_tokens)}")
            if over_count:
                why.append(f"інструментів {len(fresh)} > {self._max_eager}")
            self._reason = "лінивість: " + "; ".join(why)
        else:
            self._reason = (f"усе вміщається ({len(fresh)} інструментів, "
                            f"{total_tokens} токенів)")
        self._recount()
        LOG.info("Реєстр інструментів: %s — %s", self._reason,
                 "лінивий" if self._lazy else "повний")
        return self._lazy

    def _rebuild_cards(self, specs: Mapping[str, Any]) -> None:
        """Побудувати компактні картки з поточних схем."""
        cards: list[ToolCard] = []
        for name, schema in self._all.items():
            spec_category = ""
            spec = specs.get(name) if specs else None
            if spec is not None:
                spec_category = str(getattr(spec, "category", "") or "")
            cards.append(ToolCard(
                name=name,
                purpose=_schema_purpose(schema),
                category=_category_of(name, spec_category),
                tier=self._tier_of(name),
                schema_key=name,
            ))
        cards.sort(key=lambda card: (card.tier, card.name))
        self._cards = cards

    def _tier_of(self, name: str) -> int:
        """Рівень пріоритету інструмента (менший — важливіший)."""
        if name in CORE_TOOLS:
            return TIER_CORE
        if name.startswith(("mcp__", "router:")) or name.startswith("memory_"):
            return TIER_EXTERNAL
        # Скіли й соцмережі — ЗОВНІШНІ, і перевірка мусить стояти ДО
        # ``_priority``. Інакше назви, які є і в SCHEMA_PRIORITY, і тут,
        # діставали рівень «проєкт», а ``eager_schemas`` додає лише
        # TIER_EXTERNAL — тобто скіли тихо зникали зі схем при лінивості
        # (``test_features``: «агент бачить інструменти скілів»).
        if name in ("list_skills", "read_skill", "publish_social"):
            return TIER_EXTERNAL
        if name in self._priority:
            # Порядок із SCHEMA_PRIORITY: перші 40% — «проєкт».
            position = self._priority[name]
            scale = max(1, len(self._priority))
            if position < scale * 0.45:
                return TIER_PROJECT
            if position < scale * 0.8:
                return TIER_SPECIAL
            return TIER_RARE
        return TIER_RARE

    # ── вибір схем ──────────────────────────────────────────────────────────
    @property
    def lazy(self) -> bool:
        """Чи ввімкнено лінивість для поточного набору."""
        return self._lazy

    @property
    def reason(self) -> str:
        return self._reason

    def eager_schemas(self) -> list[dict[str, Any]]:
        """Схеми, які треба передати моделі ЦЬОГО разу.

        Повний режим — усе. Лінивий — у такому порядку:

        1. **ядро** (:data:`CORE_TOOLS`) — без нього агент не працює;
        2. **зовнішні** інструменти (MCP, пам'ять, скіли) — у них назви на
           кшталт ``mcp__demo__echo``, які модель фізично не може вгадати;
           ховати їх означало б «MCP підключено, але недосяжне»;
        3. **завантажені на вимогу** — те, що модель попросила сама;
        4. **інструменти керування реєстром** — вони й дають шлях до решти.

        Спеціалізовані й рідкі вбудовані інструменти лишаються в
        компактному реєстрі: їхні назви зрозумілі з опису, і модель дістане
        повну схему через ``load_tools``, коли вони справді знадобляться.
        """
        if not self._all:
            return []
        if not self._lazy:
            return [self._all[card.name] for card in self._cards]

        mandatory = [name for name in self._all
                     if name in CORE_TOOLS or name in self._loaded]
        external = [card.name for card in self._cards
                    if card.tier == TIER_EXTERNAL and card.name not in mandatory]
        if getattr(self, "_economical", False):
            # Preserve the complete host-side registry. Admit loaded tools
            # before core tools, and never eagerly inject unrelated MCP
            # schemas. The runner still applies its final prompt budget.
            recent = list(reversed(self._recent))
            ordered = recent + sorted(
                (name for name in mandatory if name not in self._loaded),
                key=lambda name: (self._tier_of(name), name))
            remaining = max(0, self._budget - self._discovery_cost)
            selected = []
            for name in ordered:
                if len(selected) >= 12:
                    break
                cost = self._schema_costs[name]
                if self._budget > 0 and cost > remaining:
                    continue
                selected.append(name)
                remaining -= cost
            return [self._all[name] for name in selected] + control_schemas()

        # Зовнішні додаємо, доки вистачає бюджету. Обмеження навмисно м'яке:
        # недоступний MCP-інструмент дорожчий за кілька сотень токенів.
        selected = list(mandatory)
        remaining = self._budget
        if remaining > 0:
            remaining -= self._discovery_cost + sum(self._schema_costs[n] for n in mandatory)
            for name in external:
                cost = self._schema_costs[name]
                if cost > remaining:
                    continue
                selected.append(name)
                remaining -= cost
        else:
            selected.extend(external)

        ordered = sorted(
            set(selected),
            key=lambda name: (
                0 if name in CORE_TOOLS else
                1 if name in self._loaded else
                2 if self._tier_of(name) == TIER_EXTERNAL else 3,
                self._tier_of(name), name))
        schemas = [self._all[name] for name in ordered if name in self._all]
        schemas.extend(control_schemas())
        return schemas

    def all_schemas(self) -> list[dict[str, Any]]:
        """Повний набір схем — для реєстру специфікацій і для перевірки."""
        return [self._all[card.name] for card in self._cards]

    def schema_for(self, name: str) -> dict[str, Any] | None:
        """Повна схема за назвою (``None``, якщо такого інструмента немає)."""
        schema = self._all.get(str(name or ""))
        return dict(schema) if schema else None

    def knows(self, name: str) -> bool:
        return str(name or "") in self._all

    # ── дії моделі ──────────────────────────────────────────────────────────
    def find(self, query: str, *, limit: int = 8, offset: int = 0) -> list[ToolCard]:
        """Знайти інструменти за словами запиту (найрелевантніші першими).

        Спершу — збіг у назві (це найточніше), потім у призначенні, далі в
        категорії. Порожній запит повертає найважливіші інструменти.
        """
        normalized = str(query or "")[:512].strip().lower()
        words = list(dict.fromkeys(part for part in re.split(r"[^\w\u0400-\u04FF]+",
                                           normalized) if part))[:32]
        try:
            count = max(1, min(24, int(limit or 8)))
        except (TypeError, ValueError, OverflowError):
            count = 8
        try:
            start = max(0, int(offset or 0))
        except (TypeError, ValueError, OverflowError):
            start = 0
        if start >= len(self._cards):
            return []
        if not words:
            # _rebuild_cards already sorts by (tier, name).
            return self._cards[start:start + count]
        phrase = normalized.strip()

        def scores():
            for card in self._cards:
                haystack = card.searchable()
                hits = sum(1 for word in words if word in haystack)
                if not hits:
                    continue
                low_name = card.name.lower()
                bonus = 2 if any(word in low_name for word in words) else 0
                if phrase in low_name:
                    bonus = 4
                yield (0 if low_name == phrase else 1,
                       card.tier - bonus, -hits, card.name, card)

        return [item[4] for item in heapq.nsmallest(start + count, scores())[start:]]


    def activate(self, names: Iterable[str]) -> tuple[list[str], list[str]]:
        """Позначити схеми як завантажені.

        Повертає ``(завантажено, невідомі)``. Невідомі назви не мовчать:
        модель має дізнатися, що вона вигадала ім'я, а не «все гаразд».
        """
        loaded: list[str] = []
        unknown: list[str] = []
        for raw in names or ():
            name = str(raw or "").strip()
            if not name:
                continue
            if name in _RECURSION_GUARD:
                unknown.append(name)
                continue
            if name not in self._all:
                unknown.append(name)
                continue
            if name not in self._loaded:
                self._loaded.add(name)
                loaded.append(name)
            elif self._economical and next(reversed(self._recent), None) != name:
                # A previously loaded but displaced schema can be requested again.
                loaded.append(name)
            self._recent.pop(name, None)
            self._recent[name] = None
            if self._economical:
                while len(self._recent) > 12:
                    oldest = next(iter(self._recent))
                    del self._recent[oldest]
                    self._loaded.discard(oldest)
        if loaded:
            self._recount()
            LOG.info("Схеми інструментів завантажено на вимогу: %s",
                     ", ".join(loaded))
        return loaded, unknown

    def active_priority(self, name: str) -> int:
        """Recently requested schemas take precedence over older active ones."""
        try:
            return list(reversed(self._recent)).index(name)
        except ValueError:
            return len(self._recent)

    def reset_active(self) -> None:
        """Free the working schema selection, without losing the host catalog."""
        self._loaded.clear()
        self._recent.clear()
        self._recount()

    def is_control(self, name: str) -> bool:
        return str(name or "") in _RECURSION_GUARD

    # ── компактний реєстр для промпту ───────────────────────────────────────
    def catalog_text(self, *, include_external: bool = True) -> str:
        """Текст компактного реєстру — його бачить модель у кожному запиті.

        Групуємо за рівнем пріоритету: моделі важливо спершу побачити те, що
        знадобиться найчастіше, а не алфавітний список із вісімдесяти назв.
        """
        if not self._cards:
            return ""
        lines = ["Реєстр інструментів (повні схеми — на вимогу):"]
        grouped: dict[int, list[ToolCard]] = {}
        for card in self._cards:
            if not include_external and card.tier >= TIER_EXTERNAL:
                continue
            grouped.setdefault(card.tier, []).append(card)
        for tier in sorted(grouped):
            title = TIER_TITLES.get(tier, "інші")
            lines.append(f"{title}:")
            lines.extend(f"  {card.line()}" for card in grouped[tier])
        lines.append(
            f"Усього інструментів: {len(self._cards)}. Щоб побачити параметри — "
            f"виклич {CONTROL_LOAD} із назвами; щоб виконати без завантаження — "
            f"{CONTROL_RUN}; щоб знайти потрібний — {CONTROL_FIND}.")
        return "\n".join(lines)

    def compact_text(self, *, visible_names=None, max_chars: int = 1600) -> str:
        """Найкоротший реєстр: назви того, чого НЕМАЄ серед показаних схем.

        Повний ``catalog_text`` (з описами) — це ≈2000 токенів у КОЖНОМУ
        кроці. Для інструментів, чиї схеми модель уже бачить, ці описи
        дублюють саму схему; для решти достатньо назви, бо призначення
        знаходиться через ``find_tools`` (він шукає і за описом).

        Замір на локальній моделі: повний реєстр 1993 ток. → цей 194 ток.
        Економія йде в історію розмови, а не «в нікуди».
        """
        if not self._cards:
            return ""
        visible = ({_schema_name(schema) for schema in self.eager_schemas()}
                   if visible_names is None else set(visible_names))
        hidden = [card for card in self._cards if card.name not in visible]
        if not hidden:
            return ""
        lines = ["Інші інструменти (повна схема — через "
                 f"{CONTROL_LOAD}, виконати за назвою — {CONTROL_RUN}):"]
        for tier in sorted({card.tier for card in hidden}):
            names = [card.name for card in hidden if card.tier == tier]
            lines.append(f"{TIER_TITLES.get(tier, 'інші')}: " + ", ".join(names))
        footer = (f"Усього інструментів: {len(self._cards)}; пошук за словами — "
                  f"{CONTROL_FIND}.")
        result = "\n".join([*lines, footer])
        if len(result) <= max_chars:
            return result
        # Long names/custom catalogs are host data, not a reason to fill
        # the model window. All omitted tools remain searchable/callable.
        return (f"{len(hidden)} інших інструментів доступні за запитом. "
                f"{CONTROL_FIND}: пошук за призначенням або назвою; "
                f"{CONTROL_LOAD}: параметри; {CONTROL_RUN}: виконання. "
                + footer)

    # ── стан для інтерфейсу ─────────────────────────────────────────────────
    def stats(self) -> dict[str, Any]:
        """Реальні показники реєстру (без декоративних чисел)."""
        return {
            "total": self.total_count,
            "eager": self.eager_count,
            "loaded": self.loaded_count,
            "lazy": bool(self._lazy),
            "reason": self._reason,
        }

    def indicator_text(self) -> str:
        """Один рядок для індикатора контексту в інтерфейсі."""
        if not self.total_count:
            return "інструментів немає"
        if not self._lazy:
            return f"інструментів {self.total_count} (усі схеми)"
        return (f"інструментів {self.total_count} · схем у запиті "
                f"{self.eager_count} · завантажено на вимогу "
                f"{self.loaded_count}")

    # ── внутрішнє ───────────────────────────────────────────────────────────
    def _recount(self) -> None:
        self.total_count = len(self._all)
        self.loaded_count = len(self._loaded)
        self.eager_count = len(self.eager_schemas())

    @staticmethod
    def _cost(schemas: Iterable[Mapping[str, Any]],
              counter: Callable[[Any], int] | None) -> int:
        """Оцінити вартість схем у токенах."""
        schemas = list(schemas)
        if counter is not None:
            try:
                total = 0
                for schema in schemas:
                    total += int(counter(json.dumps(schema, ensure_ascii=False)))
                if total > 0:
                    return total
            except Exception:  # noqa: BLE001 - оцінка не має ламати реєстр
                LOG.debug("Точний підрахунок схем не вдався", exc_info=True)
        # Єдина евристика проєкту (``context_budget``) замість власної
        # «len/3.5»: інакше та сама схема рахувалась по-різному в реєстрі,
        # в агенті й у смузі статистики.
        total = 0
        for schema in schemas:
            try:
                total += context_budget.estimate_tokens(
                    json.dumps(schema, ensure_ascii=False))
            except (TypeError, ValueError):
                total += 350
        return total

    def invalidate(self, *, reason: str = "") -> None:
        """Скинути кеш схем: наступний :meth:`update` перебудує все.

        Викликається після зміни моделі, перезапуску MCP або зміни
        конфігурації агента — тобто коли старі схеми можуть бути хибними.
        """
        if reason:
            LOG.info("Кеш реєстру інструментів скинуто: %s", reason)
        self._signature = ""
        self._all = {}
        self._cards = []
        self._loaded.clear()
        self._recent.clear()
        self._lazy = False
        self._reason = ""
        self.eager_count = self.total_count = self.loaded_count = 0
