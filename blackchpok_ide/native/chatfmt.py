# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-05 QA-01 bounded writable chat rendering, strict tool JSON and no-tool admission.
# Remaining: native template semantics, parser complexity and real model acceptance.
"""Шаблони чату й адаптер tool calling для власного рушія.

llama.cpp уміє застосовувати Jinja-шаблон із метаданих GGUF
(``tokenizer.chat_template``). Це єдиний надійний спосіб отримати від
моделі те, що вона очікує: Qwen іде з ``<|im_start|>``, Llama 3 — з
``<|start_header_id|>``, Gemma — зі своїми маркерами.

Модуль дає:

* :class:`ChatFormatter` — рендер повідомлень через шаблон моделі;
* :func:`tool_schemas_prompt` — текстовий опис інструментів для моделей,
  які не мають нативного tool calling (безпечний адаптер: модель просять
  відповісти JSON-об'єктом, а розбір іде контрольовано);
* :func:`extract_tool_calls` — розбір тієї відповіді;
* :class:`ToolCallParser` — потоковий розбір, щоб не показувати
  користувачу сирий JSON замість відповіді.

Важливо: нативний формат інструментів підтримують далеко не всі моделі.
Тому ми не «вмикаємо» tool calling наосліп, а питаємо модель про
можливість (див. :mod:`.engine` → ``supports_native_tools``) і за потреби
переходимо на текстовий адаптер.
"""

from __future__ import annotations

import ctypes
import json
import logging
import re
from dataclasses import dataclass, field
from typing import Any

from ._abi import LlamaChatMessage
from ._bindings import LlamaLibrary

LOG = logging.getLogger("blackchpok.native.chatfmt")
_MAX_RENDER_BYTES = 64 * 1024 * 1024
_MAX_TOOL_TEXT = 8 * 1024 * 1024

#: Запасні шаблони, коли в GGUF їх немає (у порядку переваги).
FALLBACK_TEMPLATES = {
    "chatml": (
        "{% for m in messages %}<|im_start|>{{ m.role }}\n{{ m.content }}<|im_end|>\n"
        "{% endfor %}{% if add_assistant %}<|im_start|>assistant\n{% endif %}"
    ),
    "llama3": (
        "<|begin_of_text|>{% for m in messages %}<|start_header_id|>{{ m.role }}"
        "<|end_header_id|>\n\n{{ m.content }}<|eot_id|>{% endfor %}"
        "{% if add_assistant %}<|start_header_id|>assistant<|end_header_id|>\n\n{% endif %}"
    ),
    "plain": (
        "{% for m in messages %}{{ m.role }}: {{ m.content }}\n{% endfor %}"
        "{% if add_assistant %}assistant: {% endif %}"
    ),
}

#: Маркери архітектур → запасний шаблон.
_TEMPLATE_HINTS = (
    ("qwen", "chatml"),
    ("llama", "llama3"),
    ("mistral", "plain"),
    ("gemma", "chatml"),
    ("phi", "plain"),
    ("deepseek", "chatml"),
)


def guess_template(architecture: str, name: str = "") -> str:
    """Обрати запасний шаблон за архітектурою моделі."""
    haystack = f"{architecture} {name}".lower()
    for marker, template in _TEMPLATE_HINTS:
        if marker in haystack:
            return template
    return "chatml"


class ChatFormatter:
    """Рендер повідомлень у промпт конкретної моделі."""

    def __init__(self, lib: LlamaLibrary, model: int, *,
                 template: str = "", stop: tuple[str, ...] | None = None) -> None:
        self._lib = lib
        self._model = model
        self._builtin_warning = False
        self.template = template or self._detect_template()
        self.stop = tuple(stop or ()) or self._detect_stop()

    def _detect_template(self) -> str:
        raw = self._lib.llama_model_chat_template(self._model, None)
        if raw:
            return raw.decode("utf-8", "replace")
        # Немає шаблону в GGUF — беремо типовий для архітектури.
        self._builtin_warning = True
        return ""

    def _detect_stop(self) -> tuple[str, ...]:
        template = self.template or ""
        stops: list[str] = []
        for marker in ("<|im_end|>", "<|eot_id|>", "<|end_of_text|>", "</s>",
                       "<end_of_turn>", "<|endoftext|>"):
            if marker in template:
                stops.append(marker)
        return tuple(stops) or ("<|im_end|>", "<|endoftext|>", "</s>")

    @property
    def uses_builtin_template(self) -> bool:
        """Шаблон узято не з моделі, а зі запасного набору."""
        return not self.template

    def render(self, messages: list[dict], *, add_assistant: bool = True,
               template: str = "") -> str:
        """Застосувати шаблон до списку повідомлень.

        ``template`` — явний Jinja-рядок; якщо порожній, беремо шаблон
        моделі, а якщо його немає — запасний chatml.
        """
        chosen = template or self.template
        if not isinstance(chosen, str) or "\x00" in chosen:
            raise ValueError("Invalid native chat template")
        if not chosen or "{%" not in chosen:
            chosen = FALLBACK_TEMPLATES["chatml"]
        template_bytes = chosen.encode("utf-8")
        if len(template_bytes) > _MAX_RENDER_BYTES // 4:
            raise ValueError("Native chat template exceeds input limit")
        if not isinstance(messages, list) or len(messages) > 100_000:
            raise ValueError("Invalid native chat message list")
        payload = []
        byte_count = 0
        for message in messages:
            if not isinstance(message, dict):
                raise ValueError("Invalid native chat message")
            role, content = message.get("role") or "user", message.get("content")
            content = "" if content is None else content
            if (not isinstance(role, str) or not isinstance(content, str)
                    or "\x00" in role or "\x00" in content):
                raise ValueError("Native chat requires text without embedded NUL")
            role_bytes, content_bytes = role.encode("utf-8"), content.encode("utf-8")
            if len(role_bytes) > 128:
                raise ValueError("Native chat role exceeds input limit")
            byte_count += len(role_bytes) + len(content_bytes) + 64
            if byte_count > _MAX_RENDER_BYTES // 2:
                raise ValueError("Native chat messages exceed input limit")
            payload.append(LlamaChatMessage(role=role_bytes, content=content_bytes))
        array = (LlamaChatMessage * len(payload))(*payload) if payload else None
        size = min(_MAX_RENDER_BYTES, max(1024, 2 * byte_count + 1024))
        for _ in range(4):
            buffer = ctypes.create_string_buffer(size)
            produced = int(self._lib.llama_chat_apply_template(
                template_bytes, array, len(payload), add_assistant, buffer, size))
            if produced <= 0:
                LOG.warning("Native template rejected (%s); using explicit ChatML fallback", produced)
                if chosen != FALLBACK_TEMPLATES["chatml"]:
                    return self.render(messages, add_assistant=add_assistant,
                                       template=FALLBACK_TEMPLATES["chatml"])
                return self._manual_chatml(messages, add_assistant=add_assistant)
            if produced < size:
                return buffer.raw[:produced].decode("utf-8", "strict")
            if produced >= _MAX_RENDER_BYTES:
                raise ValueError("Native chat rendered output exceeds limit")
            size = min(_MAX_RENDER_BYTES, produced + 64)
        raise ValueError("Native chat template output did not stabilize")

    @staticmethod
    def _manual_chatml(messages: list[dict], *, add_assistant: bool) -> str:
        """Останній рубіж: простий chatml без рушія."""
        parts = []
        for message in messages:
            role = str(message.get("role") or "user")
            parts.append(f"<|im_start|>{role}\n{message.get('content') or ''}<|im_end|>\n")
        if add_assistant:
            parts.append("<|im_start|>assistant\n")
        return "".join(parts)


# ─────────────────────────────────────────────────────────────────────────────
# Text-based tool calling (безпечний адаптер)
# ─────────────────────────────────────────────────────────────────────────────

TOOL_PROMPT_HEADER = (
    "Ти можеш викликати інструменти. Щоб викликати інструмент, відповідай ОДНИМ "
    "JSON-об'єктом без пояснень і без markdown:\n"
    '{"tool": "<назва інструмента>", "arguments": {<аргументи>}}\n'
    "Якщо інструмент не потрібен — відповідай звичайним текстом.\n\n"
    "Доступні інструменти:\n"
)

#: Регулярка на «схожий на виклик» JSON у відповіді моделі.
#:
#: Об'єкти з тексту навколо витягує :func:`_balanced_objects` (за глибиною
#: дужок); жадібна регулярка ``\{.*\}`` для цього не годиться — вона
#: захоплює хвіст після виклику.
_JSON_BLOCK = re.compile(r"```(?:json)?\s*(\{.*?\})\s*```", re.DOTALL)


def tool_schemas_prompt(tools: list[dict]) -> str:
    """Текстовий опис інструментів для моделей без нативного tool calling."""
    if not tools:
        return ""
    lines = [TOOL_PROMPT_HEADER]
    for tool in tools:
        function = tool.get("function") if isinstance(tool, dict) else None
        if not isinstance(function, dict):
            function = tool if isinstance(tool, dict) else {}
        name = str(function.get("name") or "")
        if not name:
            continue
        description = str(function.get("description") or "").strip()
        params = function.get("parameters") or {}
        properties = params.get("properties") if isinstance(params, dict) else {}
        required = set(params.get("required") or []) if isinstance(params, dict) else set()
        arg_bits = []
        for key, spec in (properties or {}).items():
            kind = ""
            if isinstance(spec, dict):
                kind = str(spec.get("type") or "")
            mark = "" if key in required else "?"
            arg_bits.append(f"{key}{mark}:{kind}" if kind else f"{key}{mark}")
        signature = ", ".join(arg_bits)
        lines.append(f"- {name}({signature}) — {description}")
    lines.append("")
    lines.append("Пам'ятай: тільки JSON-об'єкт у форматі "
                 '{"tool": "...", "arguments": {...}}.\n')
    return "\n".join(lines)


@dataclass
class ParsedToolCall:
    """Один розпізнаний виклик інструмента."""

    name: str
    arguments: dict[str, Any] = field(default_factory=dict)
    raw: str = ""
    error: str = ""

    def to_openai(self, call_id: str = "") -> dict[str, Any]:
        """Подати у форматі OpenAI ``tool_calls`` (його чекає решта IDE)."""
        return {
            "id": call_id or f"call_{abs(hash(self.name + self.raw)) % 10 ** 10}",
            "type": "function",
            "function": {
                "name": self.name,
                "arguments": json.dumps(self.arguments, ensure_ascii=False),
            },
        }


def _coerce_arguments(value: Any) -> dict[str, Any] | None:
    from ..tool_dialect import _arguments
    return _arguments(value)


def _call_from_object(payload: dict[str, Any]) -> ParsedToolCall | None:
    """Витягти виклик із довільного JSON-об'єкта."""
    if not isinstance(payload, dict):
        return None
    # Формати, які реально зустрічаються в локальних моделях.
    name = payload.get("tool") or payload.get("name") or payload.get("tool_name")
    arguments = payload.get("arguments")
    if arguments is None:
        arguments = payload.get("parameters")
    if arguments is None:
        arguments = payload.get("args")
    function = payload.get("function")
    if isinstance(function, dict):
        name = name or function.get("name")
        arguments = arguments if arguments is not None else function.get("arguments")
    if not name or not isinstance(name, str):
        return None
    if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_.\-]{0,63}", name):
        return None
    data = _coerce_arguments(arguments)
    if data is None:
        return None
    try:
        raw = json.dumps(payload, ensure_ascii=False, allow_nan=False)
    except (ValueError, TypeError, RecursionError):
        return None
    return ParsedToolCall(name=name, arguments=data, raw=raw)


def _balanced_objects(text: str) -> list[str]:
    """Витягти всі збалансовані за дужками JSON-об'єкти з тексту.

    Чому не регулярка. ``re.compile(r"\\{.*\\}")`` жадібна: у рядку
    ``{"tool": "x"} Готово.`` вона бере від першої ``{`` до останньої ``}``
    і додає хвіст «Готово.», через що ``json.loads`` падає. А якщо модель
    пише ``{"tool": "a"} і ще {"tool": "b"}``, жадібний збіг злипається в
    одну невалідну купу. Тому рахуємо глибину дужок і беремо кожен
    завершений об'єкт окремо — з повагою до рядків у лапках.
    """
    found: list[str] = []
    depth = 0
    start = -1
    in_string = False
    escaped = False
    for index, char in enumerate(text):
        if in_string:
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                in_string = False
            continue
        if char == '"':
            in_string = True
        elif char == "{":
            if depth == 0:
                start = index
            depth += 1
        elif char == "}":
            if depth:
                depth -= 1
                if depth == 0 and start >= 0:
                    found.append(text[start:index + 1])
                    start = -1
    return found


def _repair_json(text: str) -> str:
    """Полагодити типові вади JSON, які робить локальна модель.

    Головна й найчастіша: екранування апострофа (``\\'``). У JSON апостроф
    НЕ потребує екранування, а модель звикла до Python і пише
    ``"content": "input(\\'ім'я\\')"``. Такий текст непарситься, виклик
    відкидається, і файл не створюється — хоча модель усе зробила правильно
    (заміряно: «створи файл hello.py…» → порожня тека, у чаті сирий JSON).

    Прибираємо РІВНО ТЕ, ЩО ЗАВАЖАЄ, і не чіпаємо решту: лагодження має
    бути безпечним, інакше можна зіпсувати коректний вміст файлу.
    """
    if "\\'" not in text:
        return text
    return text.replace("\\'", "'")


def extract_tool_calls(text: str, *, known: set[str] | None = None) -> list[ParsedToolCall]:
    """Знайти виклики інструментів у текстовій відповіді моделі.

    ``known`` — перелік дозволених імен. Якщо переданий, усе інше
    відкидається: модель не має «вигадувати» інструменти.
    """
    if not text or not text.strip() or len(text) > _MAX_TOOL_TEXT:
        return []
    if known is not None and not known:
        return []
    from ..tool_dialect import _strict_decoder
    decoder = _strict_decoder()
    candidates: list[str] = []
    for match in _JSON_BLOCK.finditer(text):
        candidates.append(match.group(1))
    # Збалансовані об'єкти — ОСНОВНЕ джерело: вони коректно відокремлюють
    # виклик від тексту навколо (``{"tool": "x"} Готово.``).
    candidates.extend(_balanced_objects(text))
    stripped = text.strip()
    if stripped.startswith("{"):
        candidates.append(stripped)
    # Кілька об'єктів поспіль (модель іноді віддає список).
    try:
        parsed = decoder.decode(stripped)
    except (ValueError, RecursionError):
        parsed = None
    if isinstance(parsed, list):
        candidates.extend(json.dumps(item, ensure_ascii=False) for item in parsed)
    calls: list[ParsedToolCall] = []
    for candidate in candidates:
        try:
            payload = decoder.decode(candidate)
        except (ValueError, RecursionError):
            continue
        items = payload if isinstance(payload, list) else [payload]
        for item in items:
            call = _call_from_object(item)
            if call is None:
                continue
            if known is not None and call.name not in known:
                LOG.debug("Модель викликала невідомий інструмент %s", call.name)
                continue
            calls.append(call)
    # Прибираємо дублікати (та сама назва + ті самі аргументи).
    unique: list[ParsedToolCall] = []
    seen: set[tuple[str, str]] = set()
    for call in calls:
        key = (call.name, json.dumps(call.arguments, sort_keys=True, ensure_ascii=False))
        if key in seen:
            continue
        seen.add(key)
        unique.append(call)
    return unique


class ToolCallParser:
    """Потоковий розбір відповіді: текст відділяємо від JSON-виклику.

    Модель може спершу написати пояснення, а потім JSON. Користувачу
    треба показати пояснення, а виклик — виконати. Тому тримаємо
    «підозрілий» хвіст у буфері й не віддаємо його, доки не стане ясно,
    що це не початок JSON-об'єкта.
    """

    def __init__(self, *, known: set[str] | None = None,
                 dialect: Any = None) -> None:
        self.known = known
        self.text = ""
        #: Діалект інструментів моделі. Для Mistral потрібен окремий режим:
        #: виклик починається маркером ``[TOOL_CALLS]``, а не дужкою, тож
        #: звичайний пошук ``{`` показав би користувачу сирі аргументи.
        self.dialect = dialect
        self._buffer = ""
        self._inside = False

    def feed(self, chunk: str) -> str:
        """Повернути безпечний текст, який можна показати користувачу.

        Ховаємо ЛИШЕ те, що справді є викликом інструмента. Раніше
        приховувався будь-який JSON-об'єкт: відповідь моделі «ось план:
        ``[{"title": "a"}, {"title": "b"}]```» перетворювалась на
        ``[, ]`` — тобто вміст зникав, а дужки лишались. Саме через це
        планувальник отримував порожній масив від вбудованого рушія.
        """
        if not chunk:
            return ""
        if self.known is not None and not self.known:
            return chunk
        if len(self._buffer) + len(self.text) + len(chunk) > _MAX_TOOL_TEXT:
            raise ValueError("Native tool-call buffer exceeds limit")
        self._buffer += chunk
        return self._drain()

    def _drain(self) -> str:
        """Віддати все, що вже точно не є викликом інструмента."""
        visible: list[str] = []
        while True:
            if self._inside:
                closed = self._close_if_complete()
                if closed is None:
                    break            # об'єкт ще не завершено — чекаємо
                self._inside = False
                if self._is_call(closed):
                    # Справжній виклик: ховаємо від користувача.
                    self.text += closed
                else:
                    # Звичайний JSON у відповіді — це ВМІСТ, показуємо.
                    visible.append(closed)
                continue
            # ── Маркер виклику в діалекті моделі ──────────────────────────
            # Три стани, і плутати їх не можна: «немає маркера» → звичайна
            # логіка з дужками; «оброблено» → буфер зсунуто, йдемо далі;
            # «тримати» → виклик ще не дописаний, чекаємо нових токенів.
            # Раніше «тримати» поверталось як «оброблено», і коли нічого не
            # з'їдалось (напр. прийшло лише ``[``), цикл крутився вічно.
            state, before = self._open_marker()
            if before:
                visible.append(before)
            if state == "hold":
                break
            if state == "handled":
                continue
            # ── XML-обгортки виклику: <tool_call>…</tool_call>, <|DSML| …> ──
            # Заміряно: користувач бачив у чаті порожні ``<tool_call>`` і
            # ``</tool_call>`` навколо прихованого виклику. Дужки всередині
            # ховали, а самі теги — ні, бо їх не вважали частиною виклику.
            #
            # Те саме стосується ``<|DSML|``: модель віддає його по токенах,
            # і поки тег неповний, він виглядає як звичайний текст ``<``.
            cut = _wrapper_start(self._buffer)
            brace = self._buffer.find("{")
            if cut is not None and (brace < 0 or cut[0] < brace):
                index, opener, closer = cut
                if index > 0:
                    # Перед тегом є звичайний текст — віддаємо саме його.
                    visible.append(self._buffer[:index])
                    self._buffer = self._buffer[index:]
                    continue
                if opener == "<tool_call>":
                    from ..tool_dialect import qwen_call_end
                    end = qwen_call_end(self._buffer)
                else:
                    close_at = self._buffer.lower().find(closer, len(opener))
                    end = close_at + len(closer) if close_at >= 0 else None
                if end is None:
                    break
                self.text += self._buffer[:end]
                self._buffer = self._buffer[end:]
                continue
            position = self._buffer.find("{")
            if position < 0:
                # ── Обірваний початок тега в хвості ───────────────────────
                # Модель віддає ``<``, ``<t``, ``<tool_``… по одному токену.
                # Раніше кожен такий шматок одразу йшов у чат, і користувач
                # бачив «<tool_call>» окремими символами (перевірено
                # наскрізним прогоном).
                hold = _partial_opener(self._buffer)
                if hold:
                    rest = self._buffer[:len(self._buffer) - hold]
                    if rest:
                        visible.append(rest)
                    self._buffer = self._buffer[len(self._buffer) - hold:]
                    break
                # Хвіст може бути початком JSON — тримаємо один символ.
                if self._buffer.endswith("`"):
                    break
                visible.append(self._buffer)
                self._buffer = ""
                break
            visible.append(self._buffer[:position])
            self._buffer = self._buffer[position:]
            self._inside = True
        return "".join(visible)

    def _open_marker(self) -> tuple[str, str]:
        """Обробити маркер виклику в діалекті моделі.

        Повертає ``(стан, текст_до_маркера)``:

        * ``("none", "")`` — маркера немає, далі працює логіка з дужками;
        * ``("hold", …)`` — виклик почався, але не дописаний: чекаємо токенів;
        * ``("handled", …)`` — виклик приховано, буфер зсунуто.

        Виклик Mistral має вигляд ``[TOOL_CALLS]write_file[ARGS]{…}``: дужка
        стоїть у СЕРЕДИНІ виклику, тому звичайна логіка показала б
        користувачу ім'я інструмента й сирі аргументи замість відповіді.

        Окремо — XML-протокол DeepSeek (``<|DSML| invoke …>``). У ньому
        немає ні дужок, ні маркера ``[TOOL_CALLS]``, тож без цієї гілки
        службовий XML ішов у чат як звичайний текст (заміряно на
        ``deepseek-v4.1-flash``).
        """
        # ── DeepSeek DSML: вирізаємо ЗАКРИТИЙ блок цілком ────────────────
        # Тег шукаємо БУДЬ-ДЕ в буфері, а не лише на початку: модель
        # пише звичайне речення, а вже потім виклик. Перевірка «на
        # початку» пропускала такий випадок, і весь XML ішов у чат
        # (заміряно на ``deepseek-v4.1-flash`` живим прогоном).
        from .. import tool_dialect

        dsml_at = tool_dialect.dsml_start(self._buffer)
        brace = self._buffer.find("{")
        wrapper = _wrapper_start(self._buffer)
        mistral_at = self._buffer.find("[TOOL_CALLS]")
        earlier = [index for index in (brace, wrapper[0] if wrapper else -1)
                   if index >= 0]
        if dsml_at is not None and (not earlier or dsml_at < min(earlier)) and (
                mistral_at < 0 or dsml_at < mistral_at):
            if dsml_at > 0:
                # Перед протоколом є текст — віддаємо саме його й
                # СУВАЄМО буфер, інакше наступний прохід побачить той
                # самий стан і цикл не завершиться (перевірено: скрипт
                # висів до таймауту).
                prefix = self._buffer[:dsml_at]
                self._buffer = self._buffer[dsml_at:]
                return "handled", prefix
            closed = _closed_dsml(self._buffer)
            if closed is None:
                # Виклик ще не дописаний — не показуємо ані маркера,
                # ані аргументів.
                return "hold", ""
            self.text += self._buffer[:closed]
            self._buffer = self._buffer[closed:]
            return "handled", ""
        # ── Самотнє закриття DSML ────────────────────────────────────────
        # Коли виклик уже вирізано, у буфері може лишитись ТІЛЬКИ
        # ``</|DSML| calls>`` — і без цієї гілки воно йшло в чат окремими
        # символами (заміряно покроковим прогоном при чанку 1).
        stray = tool_dialect.dsml_stray_close(self._buffer)
        if stray == -1:
            return "hold", ""
        if stray is not None:
            self._buffer = self._buffer[stray:]
            return "handled", ""
        marker = getattr(self.dialect, "call_marker", "") if self.dialect else ""
        if marker != "[TOOL_CALLS]":
            return "none", ""
        index = self._buffer.find(marker)
        if earlier and (index < 0 or min(earlier) < index):
            return "none", ""
        if index < 0:
            # Хвіст може бути ПОЧАТКОМ маркера (модель віддає його по
            # токенах: «[», «TOOL», «_CALLS]»). Притримуємо рівно стільки
            # символів, щоб не показати шматок службового тегу в чаті.
            keep = _partial_marker(self._buffer, marker)
            if not keep:
                return "none", ""
            visible = self._buffer[:-keep]
            self._buffer = self._buffer[-keep:]
            # Більше нічого не прийшло — далі чекаємо токенів.
            return "hold", visible
        visible = self._buffer[:index]
        rest = self._buffer[index + len(marker):]
        args_at = rest.find("[ARGS]")
        if args_at < 0:
            # Ім'я чи маркер аргументів ще не прийшли — тримаємо виклик.
            self._buffer = self._buffer[index:]
            return "hold", visible
        body_start = args_at + len("[ARGS]")
        while body_start < len(rest) and rest[body_start].isspace():
            body_start += 1
        try:
            _data, end = json.JSONDecoder().raw_decode(rest, body_start)
        except (ValueError, RecursionError):
            # JSON ще не завершено (або він зламаний). Тримаємо далі — на
            # ``finish()`` все одно забере :func:`strip_native_calls`.
            self._buffer = self._buffer[index:]
            return "hold", visible
        self.text += self._buffer[index:index + len(marker) + end]
        self._buffer = rest[end:]
        return "handled", visible

    def _is_call(self, payload: str) -> bool:
        """Чи цей JSON-об'єкт є викликом інструмента."""
        try:
            calls = extract_tool_calls(payload, known=self.known)
        except Exception:  # noqa: BLE001 - розбір не має ламати стрім
            return False
        return bool(calls)

    def _close_if_complete(self) -> str | None:
        """Відрізати завершений об'єкт; ``None`` — він ще не завершений."""
        depth = 0
        in_string = False
        escaped = False
        for index, char in enumerate(self._buffer):
            if in_string:
                if escaped:
                    escaped = False
                elif char == "\\":
                    escaped = True
                elif char == '"':
                    in_string = False
                continue
            if char == '"':
                in_string = True
            elif char == "{":
                depth += 1
            elif char == "}":
                depth -= 1
                if depth == 0:
                    closed = self._buffer[:index + 1]
                    self._buffer = self._buffer[index + 1:]
                    return closed
        if not self._buffer.strip():
            self._buffer = ""
            return ""
        return None

    def finish(self) -> str:
        """Завершити розбір: віддати залишок, якщо це не виклик."""
        tail = self._buffer
        self._buffer = ""
        if not tail:
            return ""
        # ── Обірваний виклик у діалекті моделі — НЕ показуємо ────────────
        # Замірено на скріншоті користувача: модель спинилась посеред
        # аргументів, і в чаті лишалося ``let[ARGS]`` з уривком JSON.
        # Маркер виклику в залишку означає, що це службовий текст, а не
        # відповідь: віддаємо те, що стоїть ДО маркера.
        from ..tool_dialect import has_explicit_tool_call
        if has_explicit_tool_call(tail):
            self.text += tail
            return ""
        marker = getattr(self.dialect, "call_marker", "") if self.dialect else ""
        if marker and marker in tail:
            head = tail[:tail.find(marker)]
            self.text += tail[len(head):]
            return head.strip()
        if extract_tool_calls(tail, known=self.known):
            return ""
        return tail

    @property
    def tool_payload(self) -> str:
        return self.text

    def calls(self) -> list[ParsedToolCall]:
        """Розпізнані виклики (після завершення стріму)."""
        return extract_tool_calls(self.text, known=self.known)

    def native_calls(self) -> list[dict[str, Any]]:
        """Виклики у ВЛАСНОМУ форматі моделі (``[TOOL_CALLS]``, ``<tool_call>``).

        Окремо від :meth:`calls`, бо той розуміє лише JSON-об'єкт. Виклик
        Mistral — не JSON, тож без цього методу рушій вважав його
        звичайним текстом, приховував із стріму й повертав ``tool_calls=[]``.
        """
        from .. import tool_dialect

        payload = self.text
        if not payload:
            return []
        return tool_dialect.extract_native_calls(payload, self.known)


def _partial_marker(text: str, marker: str) -> int:
    """Довжина хвоста ``text``, який є початком ``marker`` (0 — немає)."""
    limit = min(len(text), len(marker) - 1)
    for size in range(limit, 0, -1):
        if marker.startswith(text[-size:]):
            return size
    return 0


def _closed_dsml(text: str) -> int | None:
    """Довжина ЗАКРИТОГО блоку DSML на початку ``text`` (``None`` — ще ні).

    Потрібно стріму: поки модель друкує виклик, показувати його не можна.
    Закритим вважаємо блок із ``</|DSML| calls>``, а якщо зовнішньої
    обгортки немає — із ``</|DSML| invoke>``.
    """
    from .. import tool_dialect

    return tool_dialect.dsml_block_end(text)


#: XML-обгортки власних форматів моделей: ``(відкриття, закриття)``.
#:
#: Потрібні стріму: JSON-виклик усередині ховався, а самі теги
#: просочувались у чат порожніми — користувач бачив ``<tool_call>`` і
#: ``</tool_call>`` без жодного змісту.
#:
#: ``</|DSML| calls>`` теж тут: коли виклик розібрано, буфер лишається з
#: самим закриттям, і без цього запису воно йшло в чат окремим рядком
#: (заміряно покроковим прогоном при чанку 1 символ).
_WRAPPERS: tuple[tuple[str, str], ...] = (
    ("<tool_call>", "</tool_call>"),
    ("<tools>", "</tools>"),
)


def _wrapper_start(buffer: str) -> tuple[int, str, str] | None:
    """Найраніший початок XML-обгортки: ``(індекс, відкриття, закриття)``."""
    best: tuple[int, str, str] | None = None
    lowered = buffer.lower()
    for opener, closer in _WRAPPERS:
        index = lowered.find(opener)
        if index < 0:
            continue
        if best is None or index < best[0]:
            best = (index, opener, closer)
    return best


def _partial_opener(buffer: str) -> int:
    """Довжина хвоста буфера, що є НЕЗАКІНЧЕНИМ початком обгортки.

    Модель віддає тег по символах: ``<``, ``<t``, ``<to``… Поки він
    неповний, це ще не виклик — але й не відповідь. Без цієї перевірки
    кожен такий шматок ішов у чат окремим символом.

    Те саме для ``<|DSML|``: живий прогін давав у чаті шматки
    ``<\uff5c`` та ``<\uff5cDS``, бо тег приходить по токенах.
    """
    limit = min(len(buffer), max(len(opener) for opener, _ in _WRAPPERS) - 1)
    lowered = buffer.lower()
    for size in range(limit, 0, -1):
        tail = lowered[-size:]
        if any(opener.startswith(tail) for opener, _ in _WRAPPERS):
            return size
    # ── Частковий DSML ──────────────────────────────────────────────────
    # ``<``, ``<|``, ``<|D``, ``<|DS``, ``<|DSM``, ``<|DSML``, ``<|DSML|``…
    #
    # Крім самого маркера буває його ПРОДОВЖЕННЯ без закривної дужки:
    # ``<|DSML| `` або ``<|DSML| inv``. Попередня перевірка порівнювала
    # лише з самими маркерами, тож пробіл після ``|DSML|`` не впізнавався
    # і йшов у чат — з нього починалась відповідь «<|DSML| », за якою
    # слідував увесь протокол (заміряно покроковим прогоном).
    head = lowered.replace("\uff5c", "|")
    if head.startswith("<|dsml") and ">" not in head:
        return len(buffer)
    for size in range(min(len(buffer), len(_DSML_OPENERS[0]) - 1), 0, -1):
        tail = lowered[-size:].replace("\uff5c", "|")
        if any(opener.startswith(tail) for opener in _DSML_OPENERS):
            return size
    return 0


#: Початки тегів DSML (обидві вертикальні риски зведені до ``|``).
_DSML_OPENERS: tuple[str, ...] = (
    "<|dsml", "<|dsml|", "</|dsml", "</|dsml|",
)


def has_native_tool_support(template: str) -> bool:
    """Чи шаблон моделі вміє нативні інструменти.

    Перевіряємо наявність змінної ``tools`` у Jinja-шаблоні — саме так
    llama.cpp дізнається, що модель підтримує tool calling (так роблять
    шаблони Qwen, Llama 3.1+, Hermes тощо).
    """
    if not template:
        return False
    lowered = template.lower()
    return "tools" in lowered and ("{%- if tools" in lowered or "{% if tools" in lowered
                                   or "tool_calls" in lowered)


__all__ = [
    "ChatFormatter",
    "FALLBACK_TEMPLATES",
    "ParsedToolCall",
    "TOOL_PROMPT_HEADER",
    "ToolCallParser",
    "extract_tool_calls",
    "guess_template",
    "has_native_tool_support",
    "tool_schemas_prompt",
]
