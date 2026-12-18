# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-02/05 native terminal status, timeout and stream cleanup.
# Pass 83: selection epochs, explicit alias resolution, honest timestamps and context ownership.
# Remaining: direct runtime replacement races, native prefill deadlines and physical GPU acceptance.
"""Міст між наявним LLM-шаром IDE і власним рушієм.

Завдання: дати ``LLMClient`` (який уміє лише HTTP) можливість працювати з
моделлю, завантаженою В САМОМУ ПРОЦЕСІ. Для цього тут описаний той самий
контракт, що й у решти провайдерів:

* :func:`chat` — один блокуючий виклик, повертає ``dict`` у форматі
  відповіді OpenAI (``choices[0].message`` + ``usage``);
* :func:`chat_stream` — потокова віддача фрагментів через callback'и;
* :func:`list_models` — список локальних моделей для селектора;
* :func:`ping` — перевірка готовності.

Жодного HTTP: усе виконується викликами ``llama_decode`` у нашому процесі.
Це і є та сама автономність, якої вимагає продукт: IDE не потребує
запущеного LM Studio, Ollama чи llama-server.
"""

from __future__ import annotations

import logging
import os
import uuid
from contextlib import nullcontext
import threading
import time
from pathlib import Path
from typing import Any, Callable, Iterable, Sequence

from .api import NativeRuntime, RuntimeBusy
from .engine import EngineError
from .sampling import SamplingParams

LOG = logging.getLogger("blackchpok.native.bridge")

#: Псевдо-адреса вбудованого рушія. Саме її бачить решта IDE в налаштуваннях.
EMBEDDED_URL = "native://blackchpok"
#: Маркери, за якими адресу впізнають інші модулі.
EMBEDDED_MARKERS = ("native://", "inproc://", "blackchpok://")

_runtime: NativeRuntime | None = None
_runtime_lock = threading.Lock()
#: Модель, яку треба завантажити перед першим запитом (ставить UI).
_pending_model: str = ""
_selection_epoch = 0


def is_embedded_url(url: str) -> bool:
    """Чи адреса означає «вбудований рушій», а не HTTP-сервер."""
    low = (url or "").strip().lower()
    return any(low.startswith(marker) for marker in EMBEDDED_MARKERS)


def runtime() -> NativeRuntime:
    """Спільний екземпляр Runtime API (один рушій на процес)."""
    global _runtime
    with _runtime_lock:
        if _runtime is None:
            _runtime = NativeRuntime()
        return _runtime


def set_runtime(instance: NativeRuntime | None) -> None:
    """Підмінити екземпляр (тести, перезапуск рушія)."""
    global _runtime
    with _runtime_lock:
        previous = _runtime
        if previous is instance:
            return
        if isinstance(previous, NativeRuntime) and (
                previous.engine.loaded or getattr(previous, "_pending", 0)
                or getattr(previous.engine, "_active_operation", "")):
            raise RuntimeBusy("Cannot replace a native runtime that still owns work or a model")
        _runtime = instance


def remember_model(path_or_key: str) -> None:
    """Запам'ятати модель, яку треба завантажити за першої ж генерації."""
    global _pending_model, _selection_epoch
    with _runtime_lock:
        _pending_model = (path_or_key or "").strip()
        _selection_epoch += 1


def _selection():
    with _runtime_lock:
        return _pending_model, _selection_epoch


def _clear_selection(epoch: int) -> None:
    global _pending_model, _selection_epoch
    with _runtime_lock:
        if epoch == _selection_epoch:
            _pending_model = ""
            _selection_epoch += 1


def pending_model() -> str:
    return _selection()[0]


def _resolve_target(rt, target: str) -> str:
    """Resolve aliases through the real manager, including its ambiguity fence."""
    if not target:
        return ""
    if isinstance(rt, NativeRuntime):
        entry = rt.manager.get(target)
        if entry is not None:
            return str(Path(entry.path).resolve())
    return target


def same_model(loaded: str, wanted: str) -> bool:
    """Match explicit paths by identity; only bare keys may match a basename."""
    left=str(loaded or "").strip()
    right=str(wanted or "").strip()
    if not right:
        return True
    if not left:
        return False
    a,b=Path(left),Path(right)
    explicit=b.is_absolute() or "/" in right or "\\" in right or bool(b.drive)
    try:
        if explicit:
            return os.path.normcase(str(a.resolve()))==os.path.normcase(str(b.resolve()))
        if b.is_file():
            return os.path.normcase(str(a.resolve()))==os.path.normcase(str(b.resolve()))
        return os.path.normcase(right) in {os.path.normcase(a.name),os.path.normcase(a.stem)}
    except (OSError,RuntimeError,ValueError):
        return False


def _ensure_loaded(model: str = "") -> NativeRuntime:
    """Гарантувати, що завантажена САМЕ запитана модель.

    Якщо в пам'яті вже інша — ``load_model`` спершу її вивантажує
    (``Engine.load`` кличе ``unload``). Дві локальні моделі одночасно
    не тримаються: нова замінює попередню.
    """
    rt = runtime()
    pending, epoch = _selection()
    requested = (model or pending or "").strip()
    target = _resolve_target(rt, requested)
    if rt.engine.loaded and (not target or same_model(rt.engine.model_path, target)):
        if pending and requested == pending:
            _clear_selection(epoch)
        return rt
    if not target:
        raise EngineError(
            "Вбудований рушій не має завантаженої моделі. "
            "Відкрий «Налаштування → AI Runtime» і натисни «Завантажити».")
    rt.load_model(target)
    if not pending or requested == pending:
        _clear_selection(epoch)
    return rt


def _dispatch_identity(rt,target):
    from .engine import NativeInputError
    resolved = _resolve_target(rt, target)
    guard = getattr(rt.engine, "_lock", None)
    with guard if guard is not None else nullcontext():
        actual = str(rt.engine.model_path or "")
        if not actual or (resolved and not same_model(actual, resolved)):
            raise NativeInputError("Native model changed during request preparation")
        return str(Path(actual).resolve())


def clear_idle_context(model: str) -> bool:
    """Do not instantiate a runtime or load a model just to clear KV."""
    with _runtime_lock:
        rt = _runtime
    if not isinstance(rt, NativeRuntime) or not model:
        return False
    try:
        return rt.clear_idle_context(_resolve_target(rt, model))
    except (EngineError, OSError, ValueError):
        return False


def prepare_context(model: str = "") -> int:
    """Load the selected local model before sizing an actual agent request."""
    rt = _ensure_loaded(model)
    resolved = _resolve_target(rt, model)
    guard = getattr(rt.engine, "_lock", None)
    with guard if guard is not None else nullcontext():
        if resolved and isinstance(rt, NativeRuntime) and not same_model(rt.engine.model_path, resolved):
            raise EngineError("Native model changed before context measurement")
        context = rt.engine.context
        if context is None:
            raise EngineError("Native model has no active context")
        actual = int(context.n_ctx)
        if actual <= 0:
            raise EngineError("Native model has no usable context")
        return actual


def _params(temperature: float | None, max_tokens: int | None,
            *, seed: int = -1) -> SamplingParams:
    params = SamplingParams()
    if temperature is not None:
        params.temperature = float(temperature)
    if max_tokens is not None:
        params.max_tokens = int(max_tokens)
    params.seed = seed
    return params.normalised()


def _split_thinking(text: str) -> tuple[str, str]:
    stripped = text.lstrip()
    if not stripped.startswith("<think>"):
        return text, ""
    reasoning, _, answer = stripped[len("<think>"):].partition("</think>")
    return answer.lstrip(), reasoning.strip()


def chat(
    messages: list[dict[str, Any]],
    *,
    model: str = "",
    tools: list[dict[str, Any]] | None = None,
    temperature: float | None = None,
    max_tokens: int | None = None,
    should_stop: Callable[[], bool] | None = None,
    timeout: float | None = None,
    require_loaded: bool = False,
    known_tools: Iterable[str] | None = None,
    on_text: Callable[[str], None] | None = None,
) -> dict[str, Any]:
    """Блокуюча генерація у форматі відповіді OpenAI.

    Іде через :meth:`NativeRuntime.generate`, а не напряму через
    ``rt.engine``: так працюють черга (``_pending``), ``busy()``,
    тайм-аут і телеметрія ``_record``. Прямий виклик рушія обходив усе це,
    тому ``bridge.busy()`` не бачив роботи взагалі.

    ``timeout`` — СТЕЛЯ одного ходу. Раніше параметра не було взагалі, і
    завжди діяла типова 600 с із ``NativeRuntime.generate``: одна застрягла
    генерація тримала потік агента десять хвилин, і крок «висів» активним
    (заміряно ``tools/check_stability.py``: 600 і 855 с із ``active 1``).
    Тепер виклик передає власний тайм-аут із налаштувань.
    """
    target=(model or pending_model() or "").strip()
    if require_loaded:
        # Remote provider work must not trigger model load or eviction.
        # Host must hold the shared model lifecycle/admission boundary.
        rt = runtime()
        if (not model or not rt.engine.loaded
                or not same_model(rt.engine.model_path, model)):
            raise EngineError("Requested preloaded model unavailable")
    else:
        rt = _ensure_loaded(target)
    identity=_dispatch_identity(rt,target)
    started = time.perf_counter()
    payload_in = rt.generate(
        messages,
        params=_params(temperature, max_tokens),
        tools=tools,
        should_stop=should_stop,
        timeout=float(timeout) if timeout and timeout > 0 else 0.0,
        expected_model=identity,
        known_tools=known_tools,
        **({"on_text": on_text} if on_text is not None else {}),
    )
    text = payload_in.get("text") or ""
    text, reasoning = _split_thinking(text)
    tool_calls = payload_in.get("tool_calls") or []
    finish_reason = str(payload_in.get("finish_reason") or "incomplete")
    # ``NativeRuntime.generate`` віддає вже словник ``stats.to_dict()``,
    # а ``_usage`` уміє і об'єкт, і словник.
    usage = _usage(payload_in.get("stats") or {}, rt)
    if payload_in.get("timed_out"):
        finish_reason = "cancelled"
        usage["timed_out"] = True
    if finish_reason not in ("stop","tool_calls","function_call"):
        tool_calls=[]
    elif finish_reason in ("tool_calls","function_call") and not tool_calls:
        finish_reason="incomplete"
    payload = {
        "id": f"native-{uuid.uuid4().hex}",
        "object": "chat.completion",
        "created": int(time.time()),
        "model": identity,
        "choices": [
            {
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": _strip_calls(text, tool_calls),
                    "reasoning_content": reasoning,
                    **({"tool_calls": tool_calls} if tool_calls else {}),
                },
                "finish_reason": ("tool_calls" if tool_calls else finish_reason),
            }
        ],
        "usage": usage,
    }
    return payload


def chat_stream(
    messages: list[dict[str, Any]],
    *,
    model: str = "",
    tools: list[dict[str, Any]] | None = None,
    temperature: float | None = None,
    max_tokens: int | None = None,
    on_text: Callable[[str], None] | None = None,
    on_reasoning: Callable[[str], None] | None = None,
    should_stop: Callable[[], bool] | None = None,
    known_tools: Iterable[str] | None = None,
    timeout: float | None = None,
) -> dict[str, Any]:
    """Потокова генерація: ``on_text`` викликається на кожен фрагмент.

    Іде через :meth:`NativeRuntime.generate_stream`, а не напряму через
    ``rt.engine``: інакше не працюють ні черга (``_pending``), ні
    ``busy()``, ні телеметрія ``_record``. Раніше ``busy()`` **завжди**
    повертав ``False``, бо лічильник збільшувався лише в ``api.py``, а
    агент ходить саме сюди.

    ``known_tools`` — ПОВНИЙ перелік назв інструментів, які взагалі існують.
    Рушій будує його лише з переданих схем, а в лінивому режимі схем мало
    (≈15 із 50+). Через це виклик ``write_file``, написаний моделлю ТЕКСТОМ,
    не розпізнавався як виклик: імені не було в ``known``, текст вважався
    звичайною відповіддю, і файл не створювався (заміряно: «створи файл
    hello.py…» → 11 с, порожня тека, у чаті сирий JSON).
    """
    target=(model or pending_model() or "").strip()
    rt = _ensure_loaded(target)
    identity=_dispatch_identity(rt,target)
    pending = ""
    phase = "prefix"
    text_parts: list[str] = []
    stats = None
    tool_calls: list[dict[str, Any]] = []
    finish_reason = "incomplete"
    timed_out=False
    started = time.perf_counter()
    stream=rt.generate_stream(
            messages, params=_params(temperature, max_tokens), tools=tools,
            should_stop=should_stop, known_tools=known_tools,
            timeout=float(timeout) if timeout and timeout > 0 else 0.0,
            expected_model=identity)
    try:
        for chunk in stream:
            if chunk.get("done"):
                stats = chunk.get("stats")
                tool_calls = chunk.get("tool_calls") or []
                finish_reason = str(chunk.get("finish_reason") or "incomplete")
                timed_out=bool(chunk.get("timed_out"))
                break
            piece = chunk.get("text") or ""
            if not piece:
                continue
            text_parts.append(piece)
            if phase != "answer":
                pending += piece
                if phase == "prefix":
                    prefix = pending.lstrip()
                    if not prefix or ("<think>".startswith(prefix) and prefix != "<think>"):
                        continue
                    if prefix.startswith("<think>"):
                        pending = prefix[len("<think>"):]
                        phase = "thinking"
                    else:
                        phase = "answer"
                if phase == "thinking":
                    before, end, after = pending.partition("</think>")
                    if not end:
                        # Keep a possible closing tag split across token boundaries.
                        cut = max(0, len(pending) - len("</think>") + 1)
                        before, pending = pending[:cut], pending[cut:]
                    if on_reasoning and before:
                        try:
                            on_reasoning(before)
                        except Exception:
                            LOG.debug("on_reasoning callback failed", exc_info=True)
                    if not end:
                        continue
                    pending = after
                    phase = "answer"
                piece, pending = pending, ""
            if on_text is not None:
                try:
                    on_text(piece)
                except Exception:                    # noqa: BLE001 - UI не має ламати стрім
                    LOG.debug("on_text упав", exc_info=True)
    finally:
        close=getattr(stream,"close",None)
        if callable(close):
            close()
    if timed_out:
        finish_reason="cancelled"
    if finish_reason not in ("stop","tool_calls","function_call"):
        tool_calls=[]
    elif finish_reason in ("tool_calls","function_call") and not tool_calls:
        finish_reason="incomplete"
    full = "".join(text_parts)
    answer, reasoning = _split_thinking(full)
    content = _strip_calls(answer, tool_calls)
    elapsed_ms = (time.perf_counter() - started) * 1000.0
    usage = _usage(stats, rt) if stats is not None else {
        "prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0}
    usage["total_duration_ms"] = round(elapsed_ms, 1)
    if timed_out:
        usage["timed_out"]=True
    return {
        "id": f"native-stream-{uuid.uuid4().hex}",
        "object": "chat.completion",
        "created": int(time.time()),
        "model": identity,
        "choices": [
            {
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": content,
                    "reasoning_content": reasoning,
                    **({"tool_calls": tool_calls} if tool_calls else {}),
                },
                "finish_reason": "tool_calls" if tool_calls else finish_reason,
            }
        ],
        "usage": usage,
    }


def _strip_calls(text: str, tool_calls: Sequence[dict[str, Any]]) -> str:
    """Прибрати з тексту сирий JSON виклику, який уже став ``tool_calls``."""
    if not tool_calls or not text:
        return text or ""
    from .chatfmt import extract_tool_calls

    known = {str((call.get("function") or {}).get("name") or "") for call in tool_calls}
    known.discard("")
    if not known:
        return text
    # The native parser already strips admitted calls; never erase unrelated
    # visible prose just because it contains a JSON example.
    body = text.strip()
    calls = extract_tool_calls(body, known=known)
    if len(calls) == 1:
        import json
        try:
            payload = json.loads(body)
        except (ValueError, RecursionError):
            return text
        if isinstance(payload, dict) and calls[0].raw == json.dumps(payload, ensure_ascii=False):
            return ""
    return text


def _usage(stats: Any, rt: NativeRuntime) -> dict[str, Any]:
    """Перевести телеметрію рушія у формат ``usage`` OpenAI."""
    data = stats.to_dict() if hasattr(stats, "to_dict") else dict(stats or {})
    prompt = int(data.get("prompt_tokens") or 0)
    completion = int(data.get("generated_tokens") or 0)
    details: dict[str, Any] = {
        "prompt_tokens": prompt,
        "completion_tokens": completion,
        "total_tokens": prompt + completion,
        "prompt_tokens_details": {"cached_tokens": int(data.get("cached_tokens") or 0)},
        "native": data,
    }
    del rt
    return details


def list_models() -> list[str]:
    """Список локальних моделей (для наявного селектора моделей)."""
    rt = runtime()
    models: list[str] = []
    for entry in rt.manager.local_models():
        models.append(entry.key)
    loaded = rt.engine.model_path
    if loaded:
        from pathlib import Path

        name = Path(loaded).stem
        if name not in models:
            models.insert(0, name)
    return models


def ping() -> tuple[bool, str]:
    """Готовність вбудованого рушія (без завантаження моделі)."""
    rt = runtime()
    if not rt.engine.available:
        return False, "Рушій llama.cpp не встановлено (розділ «AI Runtime»)."
    if rt.engine.loaded:
        info = rt.engine.describe()
        return True, (f"Вбудований рушій: {info.get('description', '')} · "
                      f"ctx {info.get('context_actual', 0)} · "
                      f"GPU-шарів {info.get('gpu_layers', 0)}")
    # Модель могла бути завантажена іншим екземпляром рушія (наприклад, до
    # того, як міст отримав спільний екземпляр). Тоді чесно кажемо про
    # наявність моделей, але не вдаємо, що модель уже в пам'яті.
    models = list_models()
    pending = pending_model()
    if pending:
        return True, (f"Рушій готовий. Обрана модель «{Path(pending).stem}» "
                      f"завантажиться перед першим запитом.")
    if not models:
        return False, "Рушій готовий, але локальних моделей немає."
    return True, (f"Рушій готовий (модель не завантажена). "
                  f"Доступно моделей: {len(models)}")


def load(path_or_key: str, **kwargs: Any) -> dict[str, Any]:
    """Завантажити модель у вбудований рушій."""
    _, epoch = _selection()
    info = runtime().load_model(path_or_key, **kwargs)
    _clear_selection(epoch)
    return info


def unload() -> dict[str, Any]:
    return runtime().unload_model()


def busy() -> bool:
    """Чи виконується зараз генерація (для індикатора й черги)."""
    return getattr(runtime(), "_pending", 0) > 0


__all__ = [
    "EMBEDDED_MARKERS",
    "EMBEDDED_URL",
    "RuntimeBusy",
    "busy",
    "chat",
    "chat_stream",
    "is_embedded_url",
    "list_models",
    "load",
    "pending_model",
    "ping",
    "prepare_context",
    "remember_model",
    "runtime",
    "set_runtime",
    "unload",
]
