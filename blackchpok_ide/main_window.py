"""Головне вікно BlackChpok IDE у стилі сучасного агентного редактора.

Розкладка повторює дизайн, до якого ми прагнемо:

    ┌────┬────────────────┬─────────────────────────┬───────────────┐
    │    │  бічна панель  │   редактор / нижня      │  агент        │
    │рейк│  (провідник,   │   панель (термінал,     │  (чат)        │
    │    │  скіли, черга) │   пошук, хаб, MCP)      │  + контекст   │
    └────┴────────────────┴─────────────────────────┴───────────────┘

Усе, що натискається, справді працює: кнопки рейки перемикають панелі,
вкладки закриваються хрестиком, термінал тримає живу сесію, а черга задач
виконується тим самим агентом, що й чат.
"""

from __future__ import annotations

import atexit
import logging
import os
import queue
import re
import sys
import threading
import time
import tkinter as tk
from pathlib import Path
from tkinter import filedialog, messagebox
from typing import Any, Optional

from . import (
    adaptive,
    app_control,
    auto_setup,
    autonomous,
    autonomy,
    autonomous_panel,
    browser_panel,
    cases_panel,
    changes_panel,
    chat_list_panel,
    chat_mode_menu,
    chat_store,
    commands,    context_panel,
    command_registry,
    conversation,
    deep_mode,
    diff_stats,
    header_bar,
    layout_profiles,
    longchat,
    mcp_client,
    mcp_panel,
    mcp_watch,
    cloud_agents,
    effort,
    hidpi,
    layout,
    memory_bridge,
    modes,
    modes_menu,
    model_selector,
    nav_sidebar,
    permissions,
    planner,
    power,
    project_gate,
    providers,
    pulse,
    rag,
    rag_panel,
    safe,
    server_state,
    session_header,
    task_plan,
    tools_panel,
    queue_engine,
    trace_store,
    voice,
    queue_panel,
    shell_session,
    skills as skills_module,
    skills_panel,
    task_center,
    task_executor,
    task_planner,
    theme,
    welcome,
    widgets,
    workspace as ws,
    workspace_menu,
)
from .agent import AgentRunner
from .agent_tools import ToolRegistry
from . import agent_tools
from .app_control import AppController
from .chat_panel import ChatPanel
from .config import APP_NAME, APP_VERSION, Settings, load_session, save_session
from . import model_hub as hub
from . import hardware
from . import runtime
from .editor import CodeEditor
from .file_tree import FileTree
from .first_run import FirstRunWizard
from .model_hub_panel import ModelHubPanel
from . import neuromesh_panel, runtime_panel
from . import live_edit, stream_apply
from . import vision as vision_module
from .native import api as native_api
from .native import bridge as native_bridge
from .outline_panel import OutlinePanel
from .palette import Palette, ProjectSearch, SearchDialog
from .preview_panel import PreviewPanel
from .live_preview import LivePreviewPanel
from .settings_dialog import SettingsDialog
from .tabs import EditorTabs
from .terminal import TerminalPanel

WELCOME_TEXT = """# BlackChpok IDE
Локальна IDE з агентом у стилі сучасного агентного редактора.

## З чого почати

1. Відкрий теку проєкту: **Файл → Відкрити папку**.
2. Підключи модель: **Вигляд → Хаб моделей** (`Ctrl+Shift+M`). IDE визначить
   залізо, підбере модель, поставить рушій llama.cpp і підключить усе сама.
   Можна вказати й будь-який OpenAI-сумісний сервер (LM Studio, Ollama).
3. Напиши задачу в чаті праворуч. Агент сам прочитає файли, внесе зміни й
   запустить перевірки.

## Що є в оболонці

- **Черга завдань** — складай задачі списком, агент виконує їх одну за одною.
- **Скіли** — тека `.agents/skills/<назва>/SKILL.md` з інструкцією для агента.
- **MCP-сервери** — інструменти із зовнішніх процесів (`.mcp.json` у проєкті).
- **Вбудований термінал** — жива сесія cmd.exe: `cd`, змінні й venv зберігаються.

## Гарячі клавіші

| Клавіші | Дія |
| --- | --- |
| `Ctrl+P` | швидке відкриття файлу |
| `Ctrl+Shift+P` | палітра команд |
| `Ctrl+Shift+M` | хаб моделей |
| `Ctrl+F` / `Ctrl+Shift+F` | пошук у файлі / у проєкті |
| `Ctrl+S` / `Ctrl+W` | зберегти / закрити вкладку |
| `Ctrl+B` / `Ctrl+Alt+B` / `Ctrl+`` ` | провідник / агент / термінал |
| `Ctrl+Alt+K` / `Ctrl+Alt+J` | скіли / черга завдань |
| `F5` / `Ctrl+F5` | запустити файл / тести |
"""

LOG = logging.getLogger("blackchpok.ui")

#: Префікс повідомлення про збій ВЛАСНОГО рушія.
#:
#: Потрібен, щоб відрізнити помилку від успіху: ``_autostart_native_model``
#: повертає РЯДОК в обох випадках (успіх — «власний рушій: назва · ctx…»),
#: і без окремого маркера текст помилки виглядав як успішний результат —
#: фолбек на llama-server не запускався взагалі.
NATIVE_FAILURE_PREFIX = "✗ власний рушій: "


class _Point:
    """Мінімальна «подія» з координатами для ``context_menu``.

    ``widgets.context_menu`` читає лише ``x_root``/``y_root``. Передавати
    справжню подію тут не можна (меню відкриває кнопка, а не мишка), тому
    використовуємо цей простий носій координат.
    """

    __slots__ = ("x_root", "y_root")

    def __init__(self, x: int, y: int) -> None:
        self.x_root = int(x)
        self.y_root = int(y)

#: Куди веде кожен розділ навігації: ключ розділу → панель бічної колонки.
#: ``None`` означає «це окрема дія, а не панель» (налаштування).
#:
#: «Чати» й «Агенти» — один розділ: кожна розмова і є сесія агента, тож
#: окремі пункти меню лише змушували перемикатись між двома списками того
#: самого. Тепер це ``chats`` (єдина панель сесій).
SECTION_PANELS: dict[str, str] = {
    "chats": "chats",
    "mcp": "mcp",
    "projects": "explorer",
    "knowledge": "rag",
    "runtime": "runtime",
    "neuromesh": "neuromesh",
}

#: Панель → розділ навігації, до якого вона належить (для підсвітки).
#: «Автономний», черга й скіли належать чату: вони прив'язані до сесії й
#: проєкту, а не до всього застосунку (див. ``chat_mode_menu``).
PANEL_SECTIONS: dict[str, str] = {
    "chats": "chats",
    "cases": "chats",          # «Справи» — це живі кроки тієї ж сесії
    "autonomous": "chats",
    "queue": "chats",
    "skills": "chats",
    "mcp": "mcp",
    "tools": "mcp",
    "explorer": "projects",
    "search": "projects",
    "changes": "projects",
    "outline": "projects",
    "rag": "knowledge",
    "runtime": "runtime",
    "neuromesh": "neuromesh",
}

#: Заголовки панелей бічної колонки (щоб користувач бачив, де він).
PANEL_TITLES: dict[str, str] = {
    "chats": "Чати й агенти",
    "cases": "Кроки агента",
    "autonomous": "Автономний режим",
    "queue": "Черга завдань",
    "skills": "Скіли агента",
    "mcp": "MCP-сервери",
    "tools": "Інструменти",
    "explorer": "Файли проєкту",
    "changes": "Зміни у файлах",
    "outline": "Структура файлу",
    "rag": "База знань",
    "runtime": "AI Runtime",
    "neuromesh": "NEUROMESH Пам'ять",
}


# ── Ознаки помилки вибору режиму (див. ``_learn_mode_choice``) ─────────────
#
# Слова, якими агент САМ каже «мій режим не підходить». Така відповідь —
# найчесніший сигнал: вона з'являється лише тоді, коли запит справді
# вимагав інструментів, а режим їх вимикав.
_SWITCH_MODE_MARKERS: tuple[str, ...] = (
    "перемкни режим", "увімкни режим", "зміни режим", "переключи режим",
    "потрібен режим", "без інструментів",
)

#: Слова відмови дозволів. ``permissions`` формує їх сам, і вони означають
#: рівно одне: режим був замалий для цієї роботи.
_DENIED_MARKERS: tuple[str, ...] = (
    "заборонено режимом дозволів", "лише читання", "тільки читання",
    "read-only", "read_only",
)


def _says_switch_mode(answer: str) -> bool:
    """Чи агент сам сказав, що режим не підходить для цього запиту."""
    low = str(answer or "").lower()
    return any(marker in low for marker in _SWITCH_MODE_MARKERS)


#: Символи, заборонені в іменах тек Windows. Перевіряємо самі, щоб людина
#: дізналась причину ДО створення теки, а не отримала OSError від системи.
_BAD_FOLDER_CHARS = '<>:"/\\|?*'

#: Імена, зарезервовані Windows (теку з таким ім'ям не створити ніколи).
_RESERVED_NAMES = frozenset({
    "con", "prn", "aux", "nul",
    *(f"com{index}" for index in range(1, 10)),
    *(f"lpt{index}" for index in range(1, 10)),
})


def folder_name_problem(name: str) -> str:
    """Чому таке ім'я теки не годиться. Порожній рядок — ім'я нормальне."""
    body = str(name or "").strip()
    if not body:
        return "Ім'я не може бути порожнім."
    if body in {".", ".."}:
        return "Ім'я не може бути «.» або «..»."
    bad = sorted({char for char in body if char in _BAD_FOLDER_CHARS})
    if bad:
        return f"Ім'я не може містити: {' '.join(bad)}"
    if body.endswith("."):
        return "Ім'я не може закінчуватись крапкою: Windows її відкидає."
    if body != body.strip():
        return "Ім'я не може починатись або закінчуватись пробілом."
    stem = body.split(".")[0].lower()
    if stem in _RESERVED_NAMES:
        return (f"«{body}» — зарезервоване ім'я Windows "
                f"(напр. CON, PRN, NUL, COM1).")
    if len(body) > 120:
        return "Ім'я задовге (понад 120 символів)."
    return ""


def _plan_text_for(task) -> str:
    """Короткий опис задачі людською мовою для плану автономного режиму."""
    who = "твоя задача" if getattr(task, "from_user", False) else "покращення"
    text = " ".join(str(getattr(task, "text", "") or "").split())
    if len(text) > 110:
        text = text[:109] + "…"
    return f"{who}: {text}"


def task_planner_available(settings: Settings) -> bool:
    """Чи є налаштована модель, якій можна доручити планування.

    Перевіряємо лише заповненість налаштувань, без мережі: сам запит до
    моделі однаково покаже помилку, якщо сервер не піднятий. Ця перевірка
    потрібна, щоб не ставити в чергу «крок» без моделі й не вдавати, що
    план існує.
    """
    try:
        return bool(str(getattr(settings.llm, "model", "") or "").strip())
    except AttributeError:
        return False


class BlackChpokIDE(tk.Tk):
    """Вікно застосунку: збирає всі панелі разом."""

    #: Скільки секунд крок може лишатися «активним» без роботи агента,
    #: перш ніж вважати його завислим і повернути в чергу.
    #:
    #: Число не мале навмисно: між позначенням кроку й стартом потоку
    #: агента минає кілька тіків, і миттєва перевірка повертала крок у
    #: чергу прямо під час роботи.
    STALE_STEP_SECONDS = 25.0

    def __init__(self, settings: Settings) -> None:
        super().__init__()
        self.settings = settings
        self.session = load_session()
        self.title(f"{APP_NAME} {APP_VERSION}")
        # На весь екран за замовчуванням: агентна IDE має багато колонок,
        # і на маленькому вікні діалог стає вузькою смужкою. Розмір вікна
        # запам'ятовується між запусками, тож користувач може змінити його
        # мишкою, і наступний запуск відкриється так само.
        self.minsize(1020, 640)
        self._apply_start_geometry()
        self._apply_icon()

        self.theme = theme.Theme(self, settings.ui.font_family, settings.ui.font_size,
                                 scale=getattr(settings.ui, "ui_scale", 1.0))
        # Тема з налаштувань (типово темна) діє одразу — до побудови віджетів,
        # тож жодного «світлого спалаху» при старті.
        theme.set_mode(getattr(settings.ui, "theme", theme.DEFAULT_MODE))
        self.theme.apply()
        # Чіткий рендер: без цього після оголошення DPI-обізнаності пункти
        # рахуються за старим припущенням 96 DPI і текст лишається дрібним.
        try:
            self._dpi_scale = hidpi.apply_scaling(self)
        except Exception:  # noqa: BLE001 - масштаб не має ламати старт
            self._dpi_scale = 1.0

        root = Path(settings.workspace or Path.cwd())
        if not root.exists():
            root = Path.cwd()
        self.settings.workspace = str(root)
        self.registry = ToolRegistry(root, confirm_commands=settings.agent.confirm_commands)
        self.registry.on_editor = self._agent_show_file
        self.registry.command_guard = self._confirm_command
        # Збережений режим дозволів діє одразу після старту.
        self.permission_mode = permissions.normalise_mode(settings.agent.permission_mode)
        self.current_goal = ""

        # Двигуни
        self.skill_book = skills_module.SkillBook(root)
        self.task_queue = queue_engine.TaskQueue()
        # ── виконавець плану: веде кроки черги реальними діями агента.
        # Створюється ДО розкладки, бо центр завдань у нижній панелі вже
        # показує кнопки, підключені до нього. Сам агент створюється
        # пізніше — виконавець кличе його лише під час роботи кроку.
        self.executor = task_executor.QueueExecutor(
            self.task_queue,
            validator=task_executor.TaskValidator(self._project_root),
            on_run_step=self._run_plan_step,
            # Колбеки йдуть із ПОТОКУ АГЕНТА, а чіпають віджети. Tkinter
            # цього не дозволяє: ``set_status`` і ``_update_queue_badge``
            # звертаються до статусбара, панелі черги, центру завдань і
            # панелі контексту. Тому маршалізуємо в головний потік — так
            # само, як це вже зроблено для ``mcp_watcher`` нижче.
            on_status=lambda text: self._ui_call(self.set_status, text),
            on_change=lambda: self._ui_call(self._update_queue_badge),
            chat_id_provider=self._active_chat_id,
        )
        #: Чи крок черги зараз виконує агент (щоб відрізняти звичайний чат).
        self._plan_step_active = False
        #: Останній план, який склала модель (щоб показати/перепланувати).
        self._last_plan: list[task_planner.PlanStep] = []
        self._planning = False
        self.mcp_manager = mcp_client.McpManager()
        # Наглядач MCP: періодично перевіряє, що сервери ЖИВІ, а не лише
        # «колись ініціалізувались». Без нього померлий або завислий сервер
        # лишався зі статусом «працює», і агент отримував помилки на кожному
        # виклику. Успішні сервери наглядач не чіпає.
        self.mcp_watcher = mcp_watch.Watcher(
            self.mcp_manager,
            on_status=lambda text: self._ui_call(self.set_status, text))
        self.chat_store = chat_store.ChatStore()
        self.case_book = cases_panel.CaseBook()
        # RAG: наявний рушій rag_engine.py, підключений до IDE.
        self.rag_service = rag.RagService(root)
        # ── BLACKCHPOK NATIVE RUNTIME + NEUROMESH ────────────────────────
        # Рушій один на процес; він не потребує llama-server, LM Studio чи
        # Ollama. Пам'ять — окрема SQLite-база в теці даних застосунку.
        self.native_runtime = native_api.NativeRuntime()
        # МІСТ мусить бачити САМЕ ЦЕЙ екземпляр. Інакше ``bridge.runtime()``
        # створить другий рушій зі своєю моделлю — і у VRAM опиняться дві
        # копії (14B ≈ 9 ГБ кожна), тобто OOM замість роботи.
        native_bridge.set_runtime(self.native_runtime)
        self.memory = self._open_memory()
        if self.memory is not None:
            try:
                self.registry.attach_memory(self.memory)
            except Exception:                        # noqa: BLE001
                LOG.warning("Пам'ять не підключено до реєстру", exc_info=True)
        self.layout = layout.load()
        # Живе тестування: агент запускає/клікає/знімає скріншоти застосунку.
        self.app = AppController(self._project_root)
        self.registry.attach_app_controller(self.app)
        # Сторінка як дані: агент читає консоль, DOM і робить знімок САМОЇ
        # сторінки через CDP. Провайдер лінивий — на момент реєстрації
        # вбудованого браузера ще немає.
        self.registry.attach_cdp_provider(self._browser_cdp)
        # Дозвіл на DOM-міст ЗОВНІШНІХ сторінок береться з налаштувань.
        # Типово вимкнений: міст існує для власного Live Preview, а читання
        # чужого сайту — це доступ до особистих даних у полях форми.
        try:
            self.registry.allow_external_page_inspection = bool(
                getattr(self.settings.mcp, "allow_external_page_inspection", False))
        except AttributeError:
            self.registry.allow_external_page_inspection = False
        # Дескриптор вікна вбудованого браузера — для знімка САМЕ проєкту
        # (а не «першого-ліпшого Chrome» на машині користувача).
        self.registry.attach_browser_hwnd_provider(self._browser_hwnd)
        # Показ сторінки людині: агент може відкрити посилання в панелі
        # «Сайт» і показати, де саме він знайшов інформацію.
        self.registry.attach_page_opener(self.open_live_browser)

        self._active_side = "chats"
        self._mcp_busy = False
        self._queue_pump_after: Optional[str] = None
        self._ui_after: Optional[str] = None
        self._resize_after: Optional[str] = None
        self._ui_queue: "queue.Queue[tuple[object, tuple[object, ...]]]" = queue.Queue()
        self._running_task_id = ""
        self._setup_busy = False
        self._welcome_shown = False
        self._setup_note = ""
        #: Чи показана права колонка живого прев'ю застосунку.
        self._preview_shown = False
        #: Режим роботи агента (реальні дозволи + кроки, див. :mod:`modes`).
        self.agent_mode = modes.normalise(getattr(settings.ui, "mode", modes.DEFAULT_MODE))
        #: Самонавчання на ВИБОРІ РЕЖИМУ (див. :mod:`mode_learning`).
        #:
        #: Режим агент обирає сам, і правилa іноді помиляються. Кожна
        #: доведена помилка (запит про факти пішов у «Чат», запис відхилено
        #: дозволами, повний цикл на вітання) стає правилом, і наступного
        #: разу ця сама фраза одразу отримує правильний режим.
        self.mode_learning: Any = None
        #: Текст останнього запиту — щоб записати помилку вибору режиму,
        #: коли хід завершиться (на той момент фраза вже не в аргументах).
        self._mode_text = ""
        #: Режим, обраний для цього ходу (для порівняння з потрібним).
        self._mode_chosen = ""
        #: Спливні картки (селектор моделі, меню режимів).
        self._model_selector = None
        self._mode_menu = None
        self._probe = None
        self._probe_summary = ""
        self._probe_after: Optional[str] = None
        #: Результати перевірки провайдерів: ключ → ProbeOutcome.
        self._probe_state: dict[str, providers.ProbeOutcome] = {}
        #: True, поки панель навігації схована автоматично через вузьке вікно.
        self._sidebar_auto_hidden = False
        #: True, коли панель згорнута до рейки (лишаються самі іконки).
        self._sidebar_collapsed = False
        #: Екран «спершу вибери проєкт» (замість чату). ``None`` — не показано.
        self.project_gate: Optional[project_gate.ProjectGate] = None
        #: Вибір користувача щодо колонки контексту: None = автоматично.
        self._context_user_choice: Optional[bool] = None
        #: Останні обчислені адаптивні розміри діалогу (див. :mod:`adaptive`).
        self._chat_metrics = adaptive.metrics_for(
            screen=adaptive.screen_size(self),
            sidebar=self.settings.ui.sidebar_width,
        )
        self._chat_lines_limit = self._chat_metrics.body_lines
        #: Рушій автономного режиму. Створюється до розкладки: панель
        #: автономного режиму вже його показує. Черга — ТА САМА, що в
        #: панелі завдань: інакше задачі агента й задачі користувача жили б
        #: у двох списках і губились між ними.
        self.autonomous_engine = autonomous.AutonomousEngine(
            queue=self.task_queue,
            on_change=self._after_autonomous_change,
            on_status=self.set_status,
        )
        #: Зупинка агента й вивантаження моделі з відеокарти.
        self._managed_server = None
        self.model_keeper = power.ModelKeeper(
            server_provider=lambda: getattr(self, "_managed_server", None),
            start_provider=self._wake_model,
            on_status=self.set_status,
            # Власний рушій теж має віддавати VRAM на простої: інакше 10 ГБ
            # залишаються зайнятими, навіть коли користувач пішов.
            native_provider=lambda: getattr(self, "native_runtime", None),
            native_start_provider=self._wake_native_model,
        )
        self.model_keeper.tracker.policy.enabled = bool(
            getattr(self.settings.engine, "unload_when_idle", True))
        self.model_keeper.tracker.policy.idle_seconds = int(
            getattr(self.settings.engine, "idle_unload_seconds", 300) or 300)
        self.model_keeper.tracker.policy.normalise()
        # ── Єдине джерело правди про стан сервера ──────────────────────────
        # Раніше стан збирали чотири різні місця з різними таймаутами, і
        # вони суперечили одне одному: «online» при мертвому сервері,
        # 32768 у налаштуваннях проти 16384 у сервера. Тепер усі питають
        # ОДИН кеш, а мережа ходить лише у фоновому потоці.
        self.server_state = server_state.ServerStateCache(
            settings_provider=lambda: self.settings,
            server_provider=lambda: getattr(self, "_managed_server", None),
            on_update=self._on_server_state,
        )
        #: Тека, для якої ввімкнено автономний режим (None — вимкнено).
        self.project: Optional[Path] = None
        self._idle_after: Optional[str] = None
        self._autonomous_after: Optional[str] = None
        #: True, поки чекаємо, щоб агент дописав файл перед вимкненням режиму.
        self._autonomous_stop_pending = False

        self._build_layout()
        self._build_menu()
        self._build_status()
        try:
            from . import swarm_mesh as _sm_init
            self.swarm_node = _sm_init.GlobalNeuroMeshNode(max_gpu_share_pct=30)
            self.swarm_node.start()
            from . import swarm_p2p as _sp2p
            def _swarm_local_infer(prompt: str, max_tok: int) -> str:
                srv = getattr(self, "_native_srv", None) or getattr(self, "server", None)
                if srv is not None and hasattr(srv, "complete_simple"):
                    return str(srv.complete_simple(prompt, max_tokens=max_tok))
                return f"[Swarm Node {self.swarm_node.verification.gpu_name}] Processed: {prompt[:120]}"
            self.swarm_p2p = _sp2p.SwarmP2PEngine(self.swarm_node, infer_callback=_swarm_local_infer)
            self.swarm_p2p.start()
        except Exception:
            self.swarm_node = None

        try:
            from . import i18n as _i18n_reg
            _i18n_reg.register_window(self)
        except Exception:
            pass

        # BlackChpok 3.1.0: Real-Time Diagnostic Log Stream inside built-in Terminal
        try:
            import logging as _log_rt
            class _LiveTermDiagHandler(_log_rt.Handler):
                def __init__(self, win):
                    super().__init__(level=_log_rt.INFO)
                    self._win = win
                def emit(self, record):
                    try:
                        msg = f"[DIAG {record.levelname}] {record.name}: {record.getMessage()}\n"
                        term = getattr(self._win, "terminal", None) or getattr(self._win, "shell", None)
                        if term is not None and hasattr(term, "append_output"):
                            self._win.after(0, lambda m=msg: term.append_output(m))
                        elif term is not None and hasattr(term, "write"):
                            self._win.after(0, lambda m=msg: term.write(m))
                    except Exception:
                        pass
            _rt_h = _LiveTermDiagHandler(self)
            _log_rt.getLogger("blackchpok").addHandler(_rt_h)
        except Exception:
            pass

        try:
            theme.apply_modern_ttk_2026(self)
        except Exception:
            pass

        self.agent = AgentRunner(self.registry, settings.llm, settings.agent, root)
        self.agent.skill_book = self.skill_book
        self.agent.mcp_manager = self.mcp_manager
        self.agent.on_finished = self._on_agent_finished
        self.agent.settings_ref = self.settings
        # «Що в цьому файлі» — роутер не бачить вікна, тож активний файл
        # редактора підставляє агент через цей провайдер.
        self.agent.active_path_provider = self._current_editor_path
        # ── Постійні побажання й вимірювання якості ────────────────────────
        # Побажання живуть у налаштуваннях (людина бачить і керує ними),
        # traces — у робочій теці програми: вони потрібні для порівняння
        # конфігурацій, а не для щоденної роботи.
        self._attach_profile(self.agent)
        self._attach_traces(self.agent)
        # Пам'ять NEUROMESH бере участь у розумінні запиту: факти й
        # обмеження проєкту потрапляють у контекст ДО запиту до моделі.
        self._attach_memory_bridge(self.agent)
        # Самонавчання на виборі режиму: правила живуть у файлі, а висновки
        # додатково йдуть у пам'ять (міст уже підключено вище).
        self._attach_mode_learning()
        self.chat.attach_runner(self.agent)
        self.chat._workspace_root = root
        # Адаптивний ліміт рядків однієї відповіді: на малому екрані
        # відповідь не має забирати всю стрічку, на великому — обрізатись.
        try:
            self.chat.set_max_lines(self._chat_lines_limit)
        except (tk.TclError, AttributeError):
            LOG.debug("Не вдалось задати адаптивний ліміт рядків", exc_info=True)

        self._wire_shortcuts()
        # Увесь застосунок відкриває сторінки ЛИШЕ у вбудованому браузері.
        # Без цього панель змін кликала webbrowser.open і викидала
        # користувача в Chrome на сторінку завантаження git.
        browser_panel.set_url_opener(self.open_url_in_browser)
        self.protocol("WM_DELETE_WINDOW", self.on_close)
        # ── Аварійний вихід: звільнити відеокарту навіть при збої ──────────
        # Штатний шлях — ``on_close``. Але якщо програма впаде, її вб'ють
        # через диспетчер задач або закриється вікно консолі, ``on_close``
        # не виконається, і ``llama-server`` лишиться живим із 8–11 ГБ VRAM.
        # Тоді користувач не може запустити гру, поки вручну не знайде
        # процес. ``atexit`` виконується при звичайному завершенні процесу
        # Python і при ``sys.exit``.
        atexit.register(self._release_model_now)
        self._drain_ui()
        self.after(150, self._startup)
        self.after(700, lambda: self.probe_providers(silent=True))

    # ── іконка ─────────────────────────────────────────────────────────────
    def _cleanup_orphans_quietly(self) -> None:
        """Прибрати «сирітські» рушії у фоні (не заважаючи старту)."""
        try:
            removed = runtime.cleanup_stale_processes()
        except Exception:  # noqa: BLE001 - старт не має падати
            LOG.debug("Прибирання сиріт не вдалось", exc_info=True)
            return
        if removed:
            LOG.info("На старті прибрано залишкових рушіїв: %s", removed)
            try:
                self._ui_call(self.set_status,
                              f"Звільнено відеопам'ять: зупинено "
                              f"залишкових рушіїв — {removed}")
            except Exception:  # noqa: BLE001
                pass

    def _apply_start_geometry(self) -> None:
        """Відкрити вікно на весь екран (або збереженим розміром).

        Чому на весь екран: в IDE чотири колонки — навігація, діалог,
        редактор і контекст. У вікні 1560×940 діалог лишався вузькою
        смужкою, а форма вводу зникала за межами екрана. Користувач просив:
        «розширити вікна на повному екрані».

        Якщо користувач змінив розмір мишкою, ``_remember_layout`` зберіг
        його — тоді відкриваємо саме той розмір, а не нав'язуємо свій.
        """
        saved = None
        try:
            saved = self.layout.get("window_size", "") if hasattr(self, "layout") else None
        except Exception:  # noqa: BLE001
            saved = None
        if saved and isinstance(saved, str) and "x" in saved:
            try:
                self.geometry(saved)
                return
            except tk.TclError:
                pass
        # Типово — максимальний робочий простір екрана (без панелі задач).
        try:
            screen_w = self.winfo_screenwidth()
            screen_h = self.winfo_screenheight()
            self.geometry(f"{max(1020, screen_w)}x{max(640, screen_h - 80)}+0+0")
        except tk.TclError:
            self.geometry("1560x940")
        # Розгорнути на весь екран після побудови — щоб Tk не скинув
        # розмір, коли віджети почнуть просити місце.
        try:
            self.state("zoomed")
        except tk.TclError:
            pass
        # Після розгортання саші ТРЕБА перерахувати: вони були розставлені
        # під початковий розмір, і при 3440 px діалог лишався вузькою
        # смужкою зліва, а решта вікна — порожньою.
        for delay in (60, 240, 600):
            self._sash_after(delay)

    def _apply_icon(self) -> None:
        from .config import resource_dir

        icon = resource_dir() / "assets" / "icon.ico"
        if icon.exists():
            try:
                self.iconbitmap(str(icon))
            except tk.TclError:
                pass

    # ── меню ───────────────────────────────────────────────────────────────
    def _build_menu(self) -> None:
        menubar = tk.Menu(self)

        file_menu = tk.Menu(menubar, tearoff=0)
        file_menu.add_command(label="Новий файл", accelerator="Ctrl+N", command=self.new_file)
        file_menu.add_command(label="Відкрити файл…", accelerator="Ctrl+O", command=self.open_file_dialog)
        file_menu.add_command(label="Відкрити папку…", command=self.open_folder_dialog)
        file_menu.add_separator()
        file_menu.add_command(label="Зберегти", accelerator="Ctrl+S", command=self.save_file)
        file_menu.add_command(label="Зберегти як…", accelerator="Ctrl+Shift+S", command=self.save_file_as)
        file_menu.add_command(label="Зберегти все", command=lambda: self.tabs.save_all())
        file_menu.add_separator()
        file_menu.add_command(label="Закрити вкладку", accelerator="Ctrl+W", command=self.close_tab)
        file_menu.add_command(label="Відкрити закриту вкладку", accelerator="Ctrl+Shift+T",
                              command=self.reopen_tab)
        file_menu.add_command(label="Закрити всі вкладки", command=self.close_all_tabs)
        file_menu.add_command(label="Стартовий екран", command=self.show_welcome)
        file_menu.add_separator()
        file_menu.add_command(label="Вихід", accelerator="Alt+F4", command=self.on_close)
        menubar.add_cascade(label="Файл", menu=file_menu)

        edit_menu = tk.Menu(menubar, tearoff=0)
        edit_menu.add_command(label="Скасувати", accelerator="Ctrl+Z", command=lambda: self._editor_event("<Control-z>"))
        edit_menu.add_command(label="Повторити", accelerator="Ctrl+Y", command=lambda: self._editor_event("<Control-y>"))
        edit_menu.add_separator()
        edit_menu.add_command(label="Вирізати", accelerator="Ctrl+X", command=lambda: self._editor_event("<<Cut>>"))
        edit_menu.add_command(label="Копіювати", accelerator="Ctrl+C", command=lambda: self._editor_event("<<Copy>>"))
        edit_menu.add_command(label="Вставити", accelerator="Ctrl+V", command=lambda: self._editor_event("<<Paste>>"))
        edit_menu.add_separator()
        edit_menu.add_command(label="Знайти в файлі…", accelerator="Ctrl+F", command=self.open_search)
        edit_menu.add_command(label="Пошук у проєкті…", accelerator="Ctrl+Shift+F", command=self.open_project_search)
        edit_menu.add_command(label="Перейти до рядка…", accelerator="Ctrl+G",
                              command=lambda: self.tabs.current() and self.tabs.current().focus_goto())
        edit_menu.add_separator()
        edit_menu.add_command(label="Командна палітра…", accelerator="Ctrl+Shift+P", command=self.command_palette)
        edit_menu.add_command(label="Швидке відкриття…", accelerator="Ctrl+P", command=self.quick_open)
        edit_menu.add_separator()
        edit_menu.add_command(label="Показати AST-дерево", accelerator="Ctrl+Shift+A",
                              command=self.show_ast_tree)
        edit_menu.add_command(label="Звіт про символи", command=self.show_symbols_report)
        edit_menu.add_command(label="Формат: коментар", accelerator="Ctrl+/",
                              command=lambda: self.tabs.current() and self.tabs.current()._toggle_comment())
        menubar.add_cascade(label="Правка", menu=edit_menu)

        view_menu = tk.Menu(menubar, tearoff=0)
        view_menu.add_command(label="Тільки чат", accelerator="Ctrl+Alt+F",
                              command=self.toggle_focus_mode)
        view_menu.add_separator()
        view_menu.add_command(label="Бічна панель", accelerator="Ctrl+B", command=self.toggle_sidebar)
        view_menu.add_command(label="Панель агента", accelerator="Ctrl+Alt+B", command=self.toggle_chat)
        view_menu.add_command(label="Колонка контексту", command=self.toggle_context)
        view_menu.add_command(label="Live Preview", accelerator="Ctrl+Alt+V", command=self.toggle_preview)
        view_menu.add_command(label="Термінал", accelerator="Ctrl+`", command=self.toggle_bottom)
        view_menu.add_command(label="Сайт у браузері", accelerator="Ctrl+Alt+P",
                              command=self.open_site)
        view_menu.add_separator()
        view_menu.add_command(label="Запустити застосунок", command=self.start_site)
        view_menu.add_command(label="Зупинити застосунок", command=self.stop_site)
        view_menu.add_command(label="Оновити сторінку", command=self.reload_site)
        view_menu.add_command(label="Відкрити адресу у вбудованому браузері…",
                              accelerator="Ctrl+Alt+L", command=self.open_url_dialog)
        view_menu.add_separator()
        # Радіо-пункти: галочка показує поточну тему без ручного перерахунку.
        self._theme_var = tk.StringVar(value=theme.current_mode())
        theme_menu = tk.Menu(view_menu, tearoff=0)
        theme_menu.add_radiobutton(
            label="Темна", variable=self._theme_var, value="dark",
            command=lambda: self.apply_theme_mode("dark"))
        theme_menu.add_radiobutton(
            label="Світла (cream)", variable=self._theme_var, value="light",
            command=lambda: self.apply_theme_mode("light"))
        theme_menu.add_separator()
        theme_menu.add_command(label="Зберегти поточну тему", command=self._save_theme)
        view_menu.add_cascade(label="Тема", menu=theme_menu)
        self._theme_menu = theme_menu
        view_menu.add_separator()
        view_menu.add_command(label="Скіли агента", accelerator="Ctrl+Alt+K", command=lambda: self.show_side("skills"))
        view_menu.add_command(label="Кроки агента", accelerator="Ctrl+Alt+D", command=lambda: self.show_side("cases"))
        view_menu.add_command(label="Автономний режим", accelerator="Ctrl+Alt+A",
                              command=self.show_autonomous)
        view_menu.add_command(label="Знання про проєкт (RAG)", accelerator="Ctrl+Alt+I",
                              command=lambda: self.show_side("rag"))
        view_menu.add_command(label="Інструменти агента", accelerator="Ctrl+Alt+T",
                              command=lambda: self.show_side("tools"))
        view_menu.add_command(label="Черга завдань", accelerator="Ctrl+Alt+J", command=lambda: self.show_side("queue"))
        view_menu.add_command(label="MCP-сервери", command=lambda: self.show_side("mcp"))
        view_menu.add_separator()
        view_menu.add_command(label="Хаб моделей…", accelerator="Ctrl+Shift+M", command=self.open_model_hub)
        view_menu.add_command(label="Майстер налаштування (бібліотеки, програми, модель)…",
                              command=self.open_first_run)
        view_menu.add_separator()
        view_menu.add_separator()
        view_menu.add_command(label="Скинути розкладку", command=self.reset_layout)
        view_menu.add_command(label="Зберегти розкладку", command=self._remember_layout)
        view_menu.add_command(label="Збільшити шрифт", accelerator="Ctrl+=", command=lambda: self.zoom(1))
        view_menu.add_command(label="Зменшити шрифт", accelerator="Ctrl+-", command=lambda: self.zoom(-1))
        view_menu.add_separator()
        view_menu.add_command(label="Налаштування…", accelerator="Ctrl+,", command=self.open_settings)
        view_menu.add_command(label="Показати журнал", command=self.show_log)
        menubar.add_cascade(label="Вигляд", menu=view_menu)

        agent_menu = tk.Menu(menubar, tearoff=0)
        agent_menu.add_command(label="Надіслати поточний файл агенту", accelerator="Ctrl+Alt+Enter",
                               command=self.send_file_to_agent)
        agent_menu.add_command(label="Пояснити виділене", command=self.explain_selection)
        agent_menu.add_command(label="Виправити виділене", command=self.fix_selection)
        agent_menu.add_separator()
        agent_menu.add_command(label="Додати задачу в чергу", accelerator="Ctrl+Alt+Q", command=self.add_queue_dialog)
        agent_menu.add_command(label="Запустити наступну задачу", command=self.run_next_task)
        agent_menu.add_command(label="Зупинити агента", command=self.stop_agent)
        agent_menu.add_separator()
        # ── план роботи: центр завдань і керування ним
        agent_menu.add_command(label="Центр завдань", accelerator="Ctrl+Alt+W",
                               command=lambda: self.show_bottom("tasks"))
        agent_menu.add_command(label="Призупинити план", command=self.pause_queue)
        agent_menu.add_command(label="Продовжити план", command=self.resume_queue)
        agent_menu.add_command(label="Зупинити виконання плану", command=self.stop_plan)
        agent_menu.add_command(label="Перепланувати залишок роботи", command=self.replan_now)
        agent_menu.add_command(label="Підсумковий звіт", command=self.finish_plan_report)
        agent_menu.add_separator()
        agent_menu.add_command(label="Автономний режим: старт / стоп",
                               accelerator="Ctrl+Alt+A", command=self.toggle_autonomous)
        agent_menu.add_command(label="Автономний режим: панель", command=self.show_autonomous)
        agent_menu.add_command(label="Вивантажити модель із відеокарти",
                               command=self.unload_model_now)
        agent_menu.add_separator()
        agent_menu.add_command(label="Новий чат", command=self.new_chat)
        agent_menu.add_command(label="Перевірити модель", command=lambda: self.probe_providers())
        agent_menu.add_command(label="Перепідключити MCP", command=self.reload_mcp)
        agent_menu.add_separator()
        # Реальні цифри про те, як агент працює: їх можна показати й
        # порівняти між конфігураціями, на відміну від «стало краще».
        agent_menu.add_command(label="Якість агента (метрики)", command=self.show_agent_quality)
        menubar.add_cascade(label="Агент", menu=agent_menu)

        git_menu = tk.Menu(menubar, tearoff=0)
        git_menu.add_command(label="Статус", command=lambda: self.terminal.run("git status --short --branch"))
        git_menu.add_command(label="Diff", command=lambda: self.terminal.run("git diff"))
        git_menu.add_command(label="Історія", command=lambda: self.terminal.run("git log --oneline -15"))
        git_menu.add_command(label="Додати все", command=lambda: self.terminal.run("git add -A"))
        self._cat_git_menu = git_menu
        menubar.add_cascade(label="Git", menu=git_menu)

        help_menu = tk.Menu(menubar, tearoff=0)
        help_menu.add_command(label="Гарячі клавіші", command=self.show_shortcuts)
        help_menu.add_command(label="Про програму", command=self.show_about)
        menubar.add_cascade(label="Довідка", menu=help_menu)

        self._top_menubar = menubar

    # ── розкладка ──────────────────────────────────────────────────────────
    def _build_layout(self) -> None:
        """Зібрати оболонку: навігація | заголовок сесії + робоча область.

        Композиція навмисно повторює організацію робочого простору сучасної
        агентної оболонки: вузька навігація зліва, центральна колонка діалогу
        комфортної ширини, робоча область (редактор) праворуч, контекст —
        окремою колонкою за бажанням.

            ┌──────┬──────────────────────────────────────────────┐
            │ нав. │  заголовок сесії                             │
            │      ├──────────────────────────────────────────────┤
            │ панель│  діалог (центр)  │  робоча область  │ контекст│
            │      │  ───────────────  │                  │         │
            │      │  композер         │                  │         │
            └──────┴──────────────────────────────────────────────┘
        """
        self.rowconfigure(0, weight=1)
        self.columnconfigure(0, weight=1)

        outer = tk.Frame(self, bg=theme.BG, bd=0, highlightthickness=0)
        outer.grid(row=0, column=0, sticky="nsew")
        outer.columnconfigure(1, weight=1)
        outer.rowconfigure(1, weight=1)
        self.outer = outer

        # ── нова верхня шапка: швидкий доступ до всього, що робить людина.
        # Вона йде ПЕРШОЮ, над панелями, і тримає власну висоту: це головна
        # панель керування, а не ще один рядок у робочій області.
        self._build_header(outer)

        # Ліва панель живе у власному PanedWindow: так її межу можна тягнути
        # мишею. Раніше вона була звичайним Frame із фіксованою шириною —
        # змінити її можна було лише в налаштуваннях, чого ніхто не робить.
        from tkinter import ttk

        self.side_split = ttk.PanedWindow(outer, orient="horizontal")
        self.side_split.grid(row=1, column=0, columnspan=2, sticky="nsew")
        self._build_sidebar(self.side_split)
        self._build_centre(self.side_split)

        # Саші ставимо кілька разів: панелі додаються вже після першої
        # розкладки, і одного after_idle не вистачає.
        self._sash_after(0)
        self._sash_after(120)
        self._sash_after(420)
        # Вікно можуть розтягнути або звузити — тоді саші треба перерахувати.
        self.bind("<Configure>", self._on_root_configure, add="+")
        # Користувач рухає межі — запам'ятовуємо це.
        # Важливо: після руху мишею саші НЕ перераховуються, інакше
        # ``_apply_sash_positions`` повертала б їх на місце й панель
        # «не розширювалась» — саме на це скаржився користувач.
        self._user_dragging = False
        for widget in ("h_split", "v_split", "editor_split", "side_split"):
            split = getattr(self, widget, None)
            if split is None:
                continue
            split.bind("<ButtonPress-1>", self._on_sash_press, add="+")
            split.bind("<ButtonRelease-1>", self._on_sash_release, add="+")

        # Тепер, коли всі панелі створені, можна безпечно зареєструвати
        # команди: кожна з них посилається на реальні віджети.
        self._register_commands()
        self._refresh_header()

    def _on_sash_press(self, _event=None) -> None:
        """Почався рух межі: перерахунки розкладки на паузі."""
        self._user_dragging = True
        job = getattr(self, "_resize_after", None)
        if job is not None:
            try:
                self.after_cancel(job)
            except (tk.TclError, ValueError):
                pass
            self._resize_after = None

    # ── нова шапка та реєстр команд ────────────────────────────────────────
    def _build_header(self, outer: tk.Misc) -> None:
        """Зібрати верхню панель швидкого доступу.

        Шапка — це не «красива смужка»: кожна її кнопка виконує ту саму
        команду, що й пункт меню, бо всі вони зареєстровані в
        :mod:`commands`. Завдяки цьому немає двох списків, які можуть
        розійтись.
        """
        self.header_bar = header_bar.HeaderBar(
            outer,
            self.theme,
            on_command=self.run_command,
            on_menu=self._header_menu,
            on_palette=self.command_palette,
            on_project_menu=lambda anchor: self._show_project_menu(anchor),
            on_model_menu=lambda anchor: self.show_model_selector(anchor=anchor),
            on_agent_menu=lambda anchor: self.show_mode_menu(anchor=anchor),
            on_git_menu=lambda anchor: self._show_git_menu(anchor),
            on_more_menu=lambda anchor: self._show_more_menu(anchor),
            # Клік по великому статусу моделі відкриває самодіагностику:
            # користувач бачить не лише «офлайн», а й причину.
            on_status_click=self._on_model_status_click,
        )
        self.header_bar.grid(row=0, column=0, columnspan=2, sticky="ew")
        # Рядок шапки мусить мати ВЛАСНУ висоту: без цього grid стискав
        # шапку до вмісту (34 px), і збільшені іконки обрізались зверху й
        # знизу. ``minsize`` тримає висоту, навіть коли діти нижчі.
        try:
            outer.rowconfigure(0, minsize=header_bar.HEADER_HEIGHT)
        except tk.TclError:
            pass
        # Реєстрацію команд відкладено до кінця ``_build_layout``: частина
        # команд посилається на віджети (термінал, вкладки, чат), яких на
        # момент створення шапки ще немає.

    def _register_commands(self) -> None:
        """Наповнити реєстр команд (ідемпотентно).

        Сама таблиця живе в :mod:`command_registry` — тут лишається
        лише делегування, щоб решта коду кликала як раніше.
        """
        command_registry.register_all(self)
    def run_command(self, key: str) -> bool:
        _header_quick = {
            "file.open_dialog": self.open_file_dialog,
            "file.save_all": lambda: self.tabs.save_all(),
            "edit.search_project": self.open_project_search,
            "side.explorer": lambda: self.show_side("explorer"),
            "side.changes": lambda: self.show_side("changes"),
            "side.rag": lambda: self.show_side("rag"),
            "side.skills": lambda: self.show_side("skills"),
            "side.tools": lambda: self.show_side("tools"),
            "view.queue": lambda: self.show_side("queue"),
            "view.autonomous": self.show_autonomous,
            "edit.palette": self.command_palette,
            "view.settings": self.open_settings,
            "ui.test_dropdowns": lambda: self.header_bar.run_dropdown_self_test(),
            "view.model_hub": self.open_model_hub,
            "view.terminal": self.toggle_bottom,
            "view.sidebar": self.toggle_sidebar,
            "run.start": self.start_site,
            "run.stop": self.stop_plan,
            "run.browser": self.open_live_browser,
            "agent.toggle_web": lambda: self.show_side("tools"),
        }
        if key in _header_quick:
            _header_quick[key]()
            return True
        """Виконати команду з реєстру (шапка, палітра, меню — усе через неї)."""
        command = commands.get(key)
        if command is None:
            LOG.debug("Невідома команда: %s", key)
            return False
        ok = command.run()
        if not ok and command.enabled is not None:
            self.set_status(f"«{command.label}» зараз недоступна.")
        self._refresh_header()
        return ok

    def _refresh_header(self) -> None:
        """Показати в шапці реальний стан (не вигаданий)."""
        bar = getattr(self, "header_bar", None)
        if bar is None:
            return
        name = Path(self.settings.workspace).name if self.has_project() else ""
        bar.set_project(name, workspace=str(self.settings.workspace or ""))
        try:
            mode = modes.get(getattr(self, "agent_mode", modes.DEFAULT_MODE))
            bar.set_agent(mode.label, busy=bool(getattr(self.chat, "_busy", False)))
        except Exception:  # noqa: BLE001 - шапка не має ламати старт
            LOG.debug("Режим агента недоступний", exc_info=True)
        entry = providers.current_entry(self.settings)
        bar.set_model(entry.name, local=entry.is_local, online=entry.online)
        # Git-чип раніше читав ``_git_branch``/``_git_changes``, які
        # НІКОЛИ не присвоювались — тобто завжди показував «⑂ —».
        # Тепер беремо справжні дані (з кешем: _refresh_header частий).
        branch, changes = self._git_badge_state()
        bar.set_git(branch, changes)
        for key in ("file.save", "edit.undo", "edit.redo", "agent.stop"):
            command = commands.get(key)
            if command is not None:
                bar.set_command_enabled(key, command.is_enabled())

    def _git_badge_state(self) -> tuple[str, int]:
        """Гілка й кількість змін для шапки — БЕЗ блокування інтерфейсу.

        Чому це критично. ``_refresh_header`` кличеться після КОЖНОЇ команди
        шапки, меню й палітри, тобто в головному потоці. Усередині
        ``diff_stats.detect_changes`` → ``git_changes`` виконується
        ``git status`` (таймаут 20 с) плюс зведений ``git diff --numstat``
        (20 с) і — для шляхів, яких немає у зведенні, — ТОЧКОВИЙ
        ``git diff --numstat HEAD -- <path>`` для кожного файлу (до
        ``MAX_FILES = 400``), кожен теж із таймаутом 20 с. На холодному або
        великому репозиторії це десятки секунд застиглого кадру: вікно
        виглядає як «програма зависла», хоч агент тут ні до чого.

        Тепер правило просте: **головний потік ніколи не чекає на git**.

        * є свіжий кеш — показуємо його одразу;
        * кешу немає або він застарів — показуємо останній відомий стан і
          запускаємо ОДИН фоновий перерахунок (повторні виклики не плодять
          паралельних ``git``);
        * результат фонового потоку повертається в інтерфейс через
          ``_ui_call`` і лише перемальовує чип.

        Поведінка для користувача та сама (чип показує реальний стан), але
        кадр більше не застигає.
        """
        root = self._project_root()
        if root is None:
            return "", 0
        now = time.time()
        cached = getattr(self, "_git_badge_cache", None)
        if cached is not None and (now - cached[0]) < 15.0:
            return cached[1], cached[2]
        # Застаріле значення показуємо одразу — краще трохи старі цифри,
        # ніж застигле вікно.
        if not getattr(self, "_git_badge_busy", False):
            self._git_badge_busy = True

            prev_loaded = loaded

        def work() -> None:
            req_ctx = int(getattr(self.settings.engine, "ctx_size", 0) or 0)
            info = None
            last_exc = None
            for try_ctx in ([req_ctx, 32768, 16384] if req_ctx > 32768 else [req_ctx]):
                try:
                    info = self.native_runtime.load_model(
                        target,
                        ctx=try_ctx,
                        gpu_layers=None if stored_layers == -1 else stored_layers,
                        cache_type=stored_cache,
                        flash_attn=stored_flash)
                    break
                except Exception as exc:
                    last_exc = exc
            if info is None:
                LOG.warning("Model switch failed: %s", last_exc)
                detail = str(last_exc or "load failed")
                if prev_loaded and Path(prev_loaded).is_file():
                    try:
                        rb = self.native_runtime.load_model(
                            prev_loaded,
                            ctx=req_ctx,
                            gpu_layers=None if stored_layers == -1 else stored_layers,
                            cache_type=stored_cache,
                            flash_attn=stored_flash)
                        self._on_native_model(str(rb.get("path") or prev_loaded))
                        self._ui_call(lambda: self.set_status(
                            f"Model load failed ({detail}) - restored previous model."))
                        return
                    except Exception:
                        pass
                self._ui_call(lambda: self.set_status(
                    f"Model load failed: {detail}"))
                return
            self._on_native_model(str(info.get("path") or target))

        threading.Thread(target=work, daemon=True, name="model-replace").start()

    def _on_native_model(self, path: str) -> None:
        """Модель завантажено у власний рушій: підключити її до чату.

        Саме тут налаштування перемикаються на вбудований рушій, щоб агент
        почав працювати з моделлю, яку виконала сама IDE — без
        llama-server і без ручного запуску сторонніх програм.

        ── ЧОМУ ПОТРІБЕН ``_ui_call`` ──────────────────────────────────────
        Метод кличеться з ФОНОВОГО потоку автозапуску
        (``_auto_setup_in_background`` → ``_autostart_local_model``). Тут
        змінюються віджети (``_on_model_changed`` → підписи, ``set_status`` →
        статусбар), а tkinter поза головним потоком падає:

            RuntimeError: main thread is not in main loop

        Через це чат НЕ перемикався на вбудований рушій: модель
        завантажена, а запити йдуть на стару HTTP-адресу. Тепер усе
        інтерфейсне виконується в головному потоці, а налаштування
        зберігаються одразу (це не віджет).
        """
        from .native import bridge

        # Частину, яка чіпає ВІДЖЕТИ, виконуємо в головному потоці.
        def apply_ui() -> None:
            try:
                self._on_model_changed()
                if self.memory is not None:
                    self.memory.attach_engine(self.native_runtime.engine)
                self._attach_memory_bridge(self.agent)
                self._wire_exact_tokens()
                # ── Статус «ОНЛАЙН» ставимо ТУТ, а не лише після автозапуску ──
                # Це єдина точка, через яку проходить КОЖНЕ завантаження
                # моделі у вбудований рушій: автозапуск при старті,
                # збереження налаштувань, пробудження після простою, вибір
                # моделі. Раніше статус у шапці оновлювався лише з
                # ``_after_auto_setup``, тож після інших шляхів лишався
                # «● МОДЕЛЬ ОФЛАЙН» на живій моделі.
                self._confirm_model_online(f"власний рушій: {Path(path).stem}")
                self.set_status(
                    f"Власний рушій: модель «{Path(path).stem}» готова до чату.")
            except (tk.TclError, AttributeError) as exc:
                LOG.warning("Підписи моделі не оновлено: %s", exc)

        try:
            bridge.remember_model("")
            self.settings.llm.base_url = bridge.EMBEDDED_URL
            self.settings.llm.model = Path(path).stem
            self.settings.llm.api_key = "local"
            self.settings.llm.auto_detect = False
            self.settings.engine.managed = True
            self.settings.engine.model_path = str(path)
            # Контекст — фактичний, з яким рушій завантажився.
            limit = self._native_context_limit()
            if limit:
                self.settings.engine.ctx_size = int(limit)
                self._context_limit = int(limit)
            safe.call_quiet(self.settings.save)
            # Агент бачить ту саму адресу — це чистий Python, без tkinter.
            self.agent.llm_settings = self.settings.llm
            self._context_limit = int(limit or self._context_limit or 0)
        except Exception as exc:                     # noqa: BLE001
            LOG.warning("Не вдалось активувати модель: %s", exc, exc_info=True)
            # Лямбда виконується ПІЗНІШЕ, коли змінна ``exc`` уже знищена
            # (Python прибирає її після виходу з ``except``), тому беремо
            # знімок тексту зараз — інакше замість причини був NameError.
            detail = str(exc)
            self._ui_call(lambda: self.set_status(
                f"Модель завантажена, але чат не перемкнувся: {detail}"))
            return
        # Інтерфейс — у головному потоці.
        self._ui_call(apply_ui)

    def _wire_exact_tokens(self) -> None:
        """Підключити точний підрахунок токенів до агента й статистики.

        Без цього агент рахує токени за «символи / 3.5», і для української
        кирилиці помиляється більш ніж удвічі: історія або ріжеться
        завчасно, або переповнює вікно. Точний tokenizer завантаженої
        моделі вже є — лишається віддати його тим, хто вирішує, скільки
        тексту влізе.
        """
        model = getattr(self.native_runtime.engine, "model", None)
        tokenizer = getattr(model, "tokenizer", None) if model else None
        if tokenizer is None:
            return
        def counter(text: str) -> int:
            """Точна кількість токенів у тексті за tokenizer моделі."""
            return tokenizer.count(str(text or ""), add_special=False)

        from . import agent as agent_module
        from . import context_stats as context_stats_module

        agent_module.set_token_counter(counter)
        setter = getattr(self.agent, "set_token_counter", None)
        if callable(setter):
            setter(counter)
        # Смуга статистики теж має рахувати ті самі токени.
        context_stats_module.set_token_counter(counter)

    def _show_memory_item(self, memory_id: str) -> None:
        """Показати деталі спогаду (виклик із панелі пам'яті)."""
        if self.memory is None:
            return
        data = self.memory.explain(memory_id)
        if not data:
            self.set_status(f"Спогад {memory_id} не знайдено.")
            return
        memory = data["memory"]
        lines = [
            f"ID: {memory['id']}",
            f"Тип: {memory['kind']} · впевненість {memory['confidence']}",
            f"Походження: {data.get('provenance') or 'невідомо'}",
            "",
            str(memory.get("content") or ""),
            "",
            f"Впевненість: {data.get('why_confidence')}",
        ]
        for event in (data.get("history") or [])[:10]:
            lines.append(f"· {event.get('action')}: {str(event.get('detail'))[:160]}")
        self.show_text_window(f"Спогад {memory_id[-8:]}", "\n".join(lines))

    # ── статус ─────────────────────────────────────────────────────────────
    def set_status(self, text: str) -> None:
        try:
            self.status_label.configure(text=text)
        except tk.TclError:
            return

    def _on_hidden_failure(self, count: int) -> None:
        """Реєстр збоїв повідомив про новий: оновити індикатор.

        Кличеться з будь-якого потоку, тому лише ставимо оновлення в чергу
        головного циклу — tkinter не потокобезпечний.
        """
        try:
            self._ui_call(self._paint_failures, count)
        except Exception:  # noqa: BLE001 - індикатор не має ламати роботу
            LOG.debug("Не вдалось поставити оновлення індикатора", exc_info=True)

    def _paint_failures(self, count: int) -> None:
        try:
            if count <= 0:
                self.failure_label.configure(text="")
            else:
                self.failure_label.configure(text=f"⚠ прихованих збоїв: {count}")
        except tk.TclError:
            pass

    def show_failures(self) -> None:
        """Показати список прихованих збоїв у редакторі."""
        rows = safe.failures()
        if not rows:
            messagebox.showinfo("Приховані збої",
                                "Збоїв не зафіксовано.", parent=self)
            return
        import time as _time

        lines = ["# Приховані збої", "",
                 f"Усього: {len(rows)} (останні зверху)", ""]
        for stamp, where, kind, text in reversed(rows):
            clock = _time.strftime("%H:%M:%S", _time.localtime(stamp))
            lines.append(f"## {clock} · {where}")
            lines.append(f"`{kind}`: {text}")
            lines.append("")
        lines.append("_Повний стек — у журналі `ide.log`._")
        editor = self.tabs.new_file()
        editor.filename = "приховані-збої.md"
        editor.set_text("\n".join(lines))
        self.tabs.rename_tab(editor, "Приховані збої")
        self.set_status(f"Прихованих збоїв: {len(rows)}")

    def show_log(self) -> None:
        from .config import app_data_dir

        log_file = app_data_dir() / "ide.log"
        if not log_file.exists():
            messagebox.showinfo("Журнал", "Журнал ще порожній.", parent=self)
            return
        self.tabs.open_file(log_file)

    # ── самодіагностика й вивід помилок ───────────────────────────────────
    def run_diagnostics(self) -> None:
        """Самодіагностика: чому модель не працює — з причиною й виправленням.

        У лозі користувача модель працювала на 8081 (8080 тримав Steam), а
        клієнт стукав у 8080 — і в інтерфейсі це було просто «модель
        недоступна». Діагностика проходить ланцюг «рушій → файл → порт →
        ключ → відповідь» і показує, де саме обрив.
        """
        self.show_bottom("terminal")
        terminal = getattr(self, "terminal", None)

        def note(text: str) -> None:
            if terminal is not None:
                try:
                    terminal.write_text(text + "\n")
                    return
                except (tk.TclError, AttributeError):
                    pass
            LOG.info("%s", text)

        note("── САМОДІАГНОСТИКА ─────────────────────────────────────────")
        self.set_status("Самодіагностика: перевіряю рушій, порт і модель…")

        def work() -> None:
            from . import diagnostics

            try:
                report = diagnostics.run(
                    settings=self.settings,
                    engine_log_tail=lambda n: self._engine_log_tail(n),
                )
            except Exception as exc:  # noqa: BLE001 - діагностика не має падати
                self._ui_call(note, f"✗ діагностика впала: {exc}")
                return
            self._ui_call(self._after_diagnostics, report)

        threading.Thread(target=work, daemon=True, name="diagnostics").start()

    def _engine_log_tail(self, lines: int = 25) -> str:
        """Останні рядки логу рушія (``server.log``)."""
        try:
            path = runtime.runtime_dir() / "server.log"
            if not path.exists():
                return ""
            raw = path.read_text(encoding="utf-8", errors="replace")
            return "\n".join(raw.splitlines()[-max(1, int(lines)):])
        except (OSError, AttributeError):
            return ""

    def _after_diagnostics(self, report) -> None:
        """Показати звіт у терміналі й оновити великий статус моделі."""
        text = report.text()
        terminal = getattr(self, "terminal", None)
        if terminal is not None:
            try:
                terminal.write_text(text + "\n")
            except (tk.TclError, AttributeError):
                LOG.info("Діагностика:\n%s", text)
        else:
            LOG.info("Діагностика:\n%s", text)
        # Статус у шапці — за фактичною відповіддю моделі.
        answered = any(item.name == "Відповідь моделі" and item.ok
                       for item in report.checks)
        try:
            self.header.set_model_status(
                True if answered else False,
                detail=report.verdict[:160])
        except (tk.TclError, AttributeError):
            pass
        # Адреса в налаштуваннях застаріла — пропонуємо виправити одразу.
        if report.working_url and not report.ok:
            from . import diagnostics as diagnostics_mod
            stale = any(item.name == "Робочий порт"
                        and item.status == diagnostics_mod.WARN
                        for item in report.checks)
            if stale:
                if messagebox.askyesno(
                        "Адреса сервера",
                        f"У налаштуваннях {self.settings.llm.base_url}, але "
                        f"робочий сервер на {report.working_url}.\n\n"
                        f"Перемкнутись на робочу адресу?",
                        parent=self):
                    self._apply_working_url(report.working_url)
                    return
        self.set_status(report.verdict[:200])

    def _apply_working_url(self, url: str) -> None:
        """Записати робочу адресу сервера й одразу перевірити її."""
        if not url:
            return
        self.settings.llm.base_url = url
        self.settings.llm.api_key = runtime.MANAGED_API_KEY
        safe.call_quiet(self.settings.save, where="збереження адреси сервера")
        self.agent.llm_settings = self.settings.llm
        try:
            self.header.set_model_status(True, detail=f"сервер: {url}")
        except (tk.TclError, AttributeError):
            pass
        self.set_status(f"Адресу сервера виправлено: {url}")
        terminal = getattr(self, "terminal", None)
        if terminal is not None:
            try:
                terminal.write_text(f"✓ адресу сервера виправлено: {url}\n")
            except (tk.TclError, AttributeError):
                pass
        self._on_model_changed()
        self.probe_providers(silent=True)

    def _on_model_status_click(self) -> None:
        """Клік по великому статусу моделі → самодіагностика."""
        self.run_diagnostics()

    def show_shortcuts(self) -> None:
        """Гарячі клавіші — ЗГЕНЕРОВАНІ з реєстру команд, а не списком.

        Раніше тут лежав рукописний текст. Він уже розійшовся з кодом:
        у переліку був ``Ctrl+D — дублювати рядок``, якого в реєстрі немає,
        натомість бракувало команд, доданих пізніше. Користувач бачив
        клавішу, що нічого не робить, і не бачив робочих.

        Тепер перелік складається з тих самих :class:`commands.Command`, які
        реально зареєстровані, тож розбіжність неможлива.
        """
        rows: list[str] = []
        for command in sorted(commands.all_commands(),
                              key=lambda item: (item.category, item.label)):
            if not command.shortcut:
                continue
            rows.append(f"{command.shortcut:<15} {command.label}")
        text = "ГАРЯЧІ КЛАВІШІ\n\n" + "\n".join(rows)
        text += ("\n\nПовний довідник (усі команди, слеш-команди й фрази "
                 "для агента) — пункт «Довідник користувача» в меню "
                 "«Довідка».")
        messagebox.showinfo(APP_NAME, text, parent=self)

    def show_user_guide(self) -> None:
        """Відкрити довідник користувача окремою вкладкою редактора.

        Чому вкладка, а не діалог: довідник довгий (усі команди, слеш-команди
        й фрази агента), у ньому працює пошук редактора (Ctrl+F), його можна
        скопіювати або зберегти. ``messagebox`` для такого обсягу не годиться:
        текст не прокручується й не шукається.
        """
        try:
            body = commands.reference_text()
        except Exception as exc:  # noqa: BLE001 - довідка не має падати
            LOG.warning("Довідник не складено: %s", exc, exc_info=True)
            messagebox.showwarning(APP_NAME, f"Довідник недоступний: {exc}",
                                   parent=self)
            return
        editor = self.tabs.new_file()
        try:
            editor.text.insert("1.0", body)
            editor.text.mark_set("insert", "1.0")
            editor.text.see("1.0")
            # Довідник — не робочий файл: не позначаємо як змінений, щоб
            # закриття вкладки не питало «зберегти?».
            editor.modified = False
            editor.title = "Довідник користувача"
        except (tk.TclError, AttributeError):
            LOG.debug("Довідник не вставлено у вкладку", exc_info=True)
        self.set_status("Довідник користувача відкрито у вкладці.")

    def show_about(self) -> None:
        messagebox.showinfo(
            "Про програму",
            f"{APP_NAME} {APP_VERSION}\n\n"
            "Локальна IDE з агентом у стилі сучасного агентного редактора.\n"
            "Модель: будь-який OpenAI-сумісний сервер (LM Studio, Ollama, llama.cpp).\n"
            "Без моделі працює вбудований офлайн-роутер інструментів.\n\n"
            f"Робоча тека: {self.settings.workspace}\n"
            f"Налаштування: {self.settings.save()}\n",
            parent=self,
        )

    # ── коректне закриття ──────────────────────────────────────────────────
    def _release_model_now(self) -> None:
        """Звільнити відеопам'ять: зупинити всі рушії, якими керує IDE.

        Це окремий метод, а не частина ``on_close``, бо його треба викликати
        з кількох місць: під час закриття вікна, в аварійному обробнику
        (``atexit``) і при виході з помилкою. Ідемпотентний: повторний виклик
        безпечний.

        Що зупиняємо:
        1. керований ``llama-server`` (``_managed_server``);
        2. сервер із хаба моделей (``model_hub.server``);
        3. власний вбудований рушій (``native_runtime``);
        4. будь-які залишкові рушії, записані у файл PID.
        """
        released = False
        # 1. Керований сервер.
        server = getattr(self, "_managed_server", None)
        if server is not None:
            try:
                server.stop()
                released = True
            except Exception:  # noqa: BLE001 - закриття не має падати
                LOG.debug("Керований сервер не зупинився", exc_info=True)
            self._managed_server = None
        # 2. Сервер із панелі хаба.
        try:
            hub_server = getattr(self.model_hub, "server", None)
            if hub_server is not None:
                hub_server.stop()
                self.model_hub.server = None
                released = True
        except Exception:  # noqa: BLE001
            LOG.debug("Сервер хаба не зупинився", exc_info=True)
        # 3. Власний рушій у процесі.
        try:
            self.native_runtime.shut_down()
            released = True
        except Exception:  # noqa: BLE001
            LOG.debug("Власний рушій не вивантажився", exc_info=True)
        # 4. Залишкові процеси від попередніх запусків.
        try:
            removed = runtime.cleanup_stale_processes()
            if removed:
                LOG.info("Прибрано залишкових рушіїв: %s", removed)
                released = True
        except Exception:  # noqa: BLE001
            LOG.debug("Прибирання залишкових процесів не вдалось", exc_info=True)
        if released:
            LOG.info("Відеопам'ять звільнено: рушії IDE зупинено.")
        return None

    def _editor_event(self, sequence: str) -> None:
        """Виконати дію редагування в поточному редакторі.

        ``event_generate("<Control-z>")`` НЕ працює: у Tk клас ``Text`` на
        Windows не має прив'язки ``<Control-z>`` (є лише віртуальна
        ``<<Undo>>``). Тобто «Скасувати» з меню й палітри мовчки нічого не
        робило — перевірено в живому вікні. Тому відомі дії виконуємо
        прямими методами ``Text``, а невідомі передаємо як віртуальні події.
        """
        editor = self.tabs.current()
        if not editor:
            return
        widget = getattr(editor, "text", None)
        if widget is None:
            return
        mapping = {
            "<Control-z>": lambda: widget.edit_undo(),
            "<<Undo>>": lambda: widget.edit_undo(),
            "<Control-y>": lambda: widget.edit_redo(),
            "<<Redo>>": lambda: widget.edit_redo(),
            "<<Copy>>": lambda: widget.event_generate("<<Copy>>"),
            "<<Cut>>": lambda: widget.event_generate("<<Cut>>"),
            "<<Paste>>": lambda: widget.event_generate("<<Paste>>"),
            "<<SelectAll>>": lambda: widget.event_generate("<<SelectAll>>"),
        }
        action = mapping.get(str(sequence or ""))
        try:
            if action is not None:
                action()
                return
            widget.event_generate(sequence)
        except tk.TclError:
            pass
        except Exception:  # noqa: BLE001 - «нічого скасовувати» не помилка
            LOG.debug("Дія редагування %s не виконалась", sequence, exc_info=True)

    def on_close(self) -> None:
        """Закрити застосунок рівно один раз.

        ``on_close`` викликається і кнопкою «×», і пунктом меню, і
        ``atexit``, і тестами. Другий виклик раніше падав з
        ``TclError: cannot invoke "destroy" command: application has been
        destroyed`` — бо вікно вже знищене, а ми знову чіпаємо Tk. Тепер
        повторний вхід тихо виходить.
        """
        if getattr(self, "_closing", False):
            return
        self._closing = True
        self._remember_layout()
        # Контекст активної розмови зберігаємо на диск: інакше після
        # перезапуску чат відкривався б із повідомленнями, але агент не
        # пам'ятав би жодного кроку попередньої роботи.
        try:
            self._save_chat_context(self._active_chat_id())
        except Exception:  # noqa: BLE001 - закриття не має падати
            LOG.debug("Контекст чату не збережено", exc_info=True)
        # Автономний режим має завершитись коректно: файл дописується й
        # зберігається, задачі агента знімаються з черги. Інакше наступний
        # запуск починався б із «обірваної» правки.
        try:
            if self.autonomous_engine.active:
                self._save_all_silently()
                self.autonomous_engine.confirm_stop(
                    reason="Автономний режим вимкнено разом із застосунком.")
        except Exception:  # noqa: BLE001 - закриття не має падати
            LOG.debug("Не вдалось коректно завершити автономний режим", exc_info=True)
        try:
            self.autonomous_engine.queue.save()
        except Exception:  # noqa: BLE001
            pass
        # Виконавець плану має лишити чергу в узгодженому стані: активний
        # крок стає «призупинено», а не «висить» у queue.json. Після
        # наступного запуску користувач натисне «Продовжити» й піде далі.
        try:
            if self.executor.current is not None:
                self.executor.stop(reason="IDE закрито під час виконання кроку")
            else:
                self.task_queue.save()
        except Exception:  # noqa: BLE001 - закриття не має падати
            LOG.debug("Чергу не вдалось зберегти під час закриття", exc_info=True)
        try:
            self.live_preview.on_close()
        except Exception:  # noqa: BLE001
            pass
        try:
            self.app.on_close()
        except Exception:  # noqa: BLE001
            pass
        # Власний рушій: модель має бути вивантажена, інакше процес
        # зависає на закритті, тримаючи гігабайти VRAM.
        #
        # Налаштування ``engine.native_unload_on_exit`` РАНІШЕ зберігалось,
        # але ніде не читалось: вивантаження було безумовним. Тепер його
        # поважаємо — воно потрібне тим, хто тримає модель «теплою» між
        # запусками (окремий рушій лишається живим).
        if getattr(self.settings.engine, "native_unload_on_exit", True):
            try:
                self.native_runtime.shut_down()
            except Exception:  # noqa: BLE001
                LOG.debug("Рушій не вивантажився при закритті", exc_info=True)
        else:
            LOG.info("Модель лишена завантаженою (native_unload_on_exit=False)")
        try:
            if self.memory is not None:
                self.memory.close()
        except Exception:  # noqa: BLE001
            LOG.debug("Пам'ять не закрилась коректно", exc_info=True)
        # Скасувати відкладені цикли, щоб не сипались «invalid command name».
        for job in (self._ui_after, self._queue_pump_after, self._resize_after,
                    self._probe_after, self._idle_after, self._autonomous_after):
            if job:
                try:
                    self.after_cancel(job)
                except (tk.TclError, ValueError):
                    pass
        # Відкладені перерахунки сашів: вони плануються на 60/240/600 мс і
        # на серію повторів, тож без цього циклу Tk друкував
        # «invalid command name ..._apply_sash_positions» уже після destroy.
        for job in list(getattr(self, "_sash_jobs", [])):
            try:
                self.after_cancel(job)
            except (tk.TclError, ValueError):
                pass
        self._sash_jobs = []
        if self._probe is not None:
            try:
                self._probe.cancel()
            except Exception:  # noqa: BLE001
                pass
        for card in (self._model_selector, self._mode_menu):
            if card is not None:
                try:
                    card.destroy()
                except tk.TclError:
                    pass
        # ``cancel_probe`` живе в ``chat.ModelBar``, а ``ModelBar``
        # ніде не створюється — тобто на ``ChatPanel`` такого методу немає
        # (перевірено: ``hasattr(ChatPanel, "cancel_probe") is False``).
        # Виклик через getattr був гарантованим no-op. Шукаємо метод там,
        # де він справді є: спершу в панелі, потім у її рядку моделі.
        for owner in (self.chat, getattr(self.chat, "model_bar", None),
                      getattr(self, "model_bar", None)):
            cancel = getattr(owner, "cancel_probe", None) if owner is not None else None
            if cancel is not None:
                try:
                    cancel()
                except (tk.TclError, AttributeError, RuntimeError):
                    pass
                break
        # Зупинити спінер і таймери чату.
        try:
            stop_spin = getattr(self.chat, "_stop_spinner", None)
            if stop_spin is not None:
                stop_spin()
            cancel_events = getattr(self.chat, "cancel_events", None)
            if cancel_events is not None:
                cancel_events()
        except Exception:  # noqa: BLE001
            pass
        # Таймери панелей: у кожної власна назва поля (_after, _drain_job,
        # _poll_job…). Без цього заплановані виклики лишаються в Tcl і
        # спрацьовують ПІСЛЯ destroy — Tk друкує «invalid command name»
        # і закриття падає з «application has been destroyed». Саме так
        # падав tests/live_every_button.py: 77 натискань проходили, а
        # закриття ламалось.
        cancelled = 0
        for widget in list(getattr(self, "_side_widgets", {}).values()) + [
                self.chat, self.chat.stage_strip, self.chat.queue_strip,
                self.terminal, self.context]:
            try:
                cancelled += widgets.cancel_after(widget)
            except Exception:  # noqa: BLE001 - зняття таймера не має валити вихід
                LOG.debug("Не вдалось зняти таймер віджета", exc_info=True)
        if cancelled:
            LOG.debug("Знято таймерів панелей: %s", cancelled)
        # Зупинити спільний тікер анімації «Справ» — інакше після закриття
        # вікна лишається таймер, що смикає знищені віджети.
        try:
            pulse.forget_ticker(self)
        except Exception:  # noqa: BLE001
            pass
        if not self.tabs.close_all():
            # Користувач відмовився закривати незбережені файли — вікно
            # лишається. Модель НЕ зупиняємо: робота продовжується. Але
            # якщо він усе ж закриє програму інакше (диспетчер задач),
            # спрацює ``atexit``-хук, зареєстрований у конструкторі.
            return
        # ── ВІДЕОКАРТА — ПЕРШИМ ДІЛОМ ───────────────────────────────────────
        #
        # Навіщо саме тут. ``llama-server`` тримає 8–11 ГБ VRAM. Якщо його не
        # зупинити, користувач закриває IDE, а відеокарта лишається зайнятою:
        # ігри не запускаються («щось грузить відеокарту»).
        #
        # Раніше зупинка стояла в кінці ``on_close`` і могла НЕ ВИКОНАТИСЬ:
        # будь-який виняток вище (а їх тут десятки, кожен у своєму try) або
        # достроковий ``return`` лишав процес живим. Тепер звільняємо пам'ять
        # до збереження стану: навіть якщо подальше закриття впаде, VRAM уже
        # вільна.
        self._release_model_now()
        save_session({"tabs": [str(p) for p in self.tabs.all_paths()]})
        self.settings.save()
        self.task_queue.save()
        try:
            self.agent.cancel()
        except Exception:  # noqa: BLE001
            pass
        try:
            self.terminal.stop()
        except Exception:  # noqa: BLE001
            pass
        try:
            # Наглядач має спинитись ДО зупинки серверів: інакше він
            # побачить мертві сервери й почне їх перезапускати під час виходу.
            self.mcp_watcher.stop()
        except Exception:  # noqa: BLE001
            pass
        try:
            threading.Thread(target=self.mcp_manager.stop_all, daemon=True).start()
        except Exception:  # noqa: BLE001
            pass
        try:
            self.model_hub.on_close()
            if self.model_hub.server is not None:
                self.model_hub.server.stop()
        except Exception:  # noqa: BLE001
            pass
        # Не лишаємо «сирітський» llama-server, який тримає гігабайти в пам'яті.
        # (Основне звільнення вже відбулось на початку — ``_release_model_now``;
        # тут повторна, ідемпотентна спроба, якщо щось піднялось заново.)
        self._release_model_now()
        if self._queue_pump_after is not None:
            try:
                self.after_cancel(self._queue_pump_after)
            except (tk.TclError, ValueError):
                pass
        try:
            self.destroy()
        except tk.TclError:
            # Вікно вже знищене (подвійний закрив, закриття з atexit).
            LOG.debug("Вікно вже знищене до destroy()")


def launch(settings: Settings) -> int:
    """Запустити застосунок і повернути код виходу."""
    app = BlackChpokIDE(settings)
    import os as _os_aud
    if _os_aud.environ.get("BLACKCHPOK_AUDIT_LIMIT") is not None:
        from . import in_app_audit as _ia
        _ia.attach_to_window(app, limit=int(_os_aud.environ["BLACKCHPOK_AUDIT_LIMIT"] or 0))
    app.mainloop()
    return 0
