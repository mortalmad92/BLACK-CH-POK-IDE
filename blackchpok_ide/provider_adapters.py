# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-05 SEC-01 provider URL, payload, Anthropic SSE and Gemini function identity.
# Pass 45: bounded validated native inline image payloads; reject unsupported or silently discarded attachments.
# Pass 49: native Gemini function-call signatures and explicit provider IDs roundtrip.
# Remaining: signed non-call parts, provider switching, full streaming/live compatibility.
"""Адаптери провайдерів: справжні HTTP-протоколи, а не «всі схожі на OpenAI».

Навіщо цей шар. Раніше програма надсилала ОДИН формат запиту (OpenAI
``/chat/completions`` з ``Authorization: Bearer``) до будь-якої адреси.
Для OpenAI, DeepSeek, OpenRouter, Groq, Mistral, Gemini-OpenAI і локальних
серверів це правильно. Але:

* **Anthropic** має ``POST /v1/messages``, заголовки ``x-api-key`` +
  ``anthropic-version``, ``system`` окремим полем і інший SSE
  (``content_block_delta`` / ``input_json_delta`` / ``tool_use``). Запит
  у форматі OpenAI отримував 404 — «підтримка» була фіктивною;
* **Gemini** (нативний API) використовує заголовок ``x-goog-api-key`` і ``:generateContent``.

Тому кожен провайдер описується функцією, яка знає чотири речі: як
авторизуватись, на яку адресу йти, як перетворити наші повідомлення на
його формат і як прочитати його відповідь. Усе інше (мережа, стрімінг,
таймаути) лишається в :class:`llm_client.LLMClient`.

Модуль не тягне tkinter і не робить запитів під час імпорту.
"""

from __future__ import annotations

import base64
import binascii
import json
import re
import ipaddress
import urllib.parse
from dataclasses import dataclass, field
from typing import Any, Optional

#: Ключ адаптера OpenAI-сумісного протоколу (більшість провайдерів).
OPENAI = "openai"
ANTHROPIC = "anthropic"
GEMINI = "gemini"
#: Вбудований рушій BLACKCHPOK: не HTTP, а виклик llama.dll у власному процесі.
#: Стиль існує, щоб решта коду не робила спроб мережевого запиту до
#: псевдо-адреси ``native://blackchpok`` і отримувала зрозумілу помилку.
EMBEDDED = "embedded"


def is_embedded(base_url: str) -> bool:
    """Чи адреса означає вбудований рушій (``native://``, ``inproc://``)."""
    low=base_url.strip().lower() if isinstance(base_url,str) else ""
    return low.startswith(("native://", "inproc://", "blackchpok://"))


#: Хости, що вказують на СВІЙ комп'ютер. Порядок не важливий — це набір.
#:
#: Одне місце на весь проєкт. Раніше «локальний чи хмарний» визначалось
#: **сімома** незалежними способами (``llm_client._is_local_url``,
#: ``auto_setup._is_local_url`` з власним списком із 7 хостів,
#: ``providers.LocalProvider.is_local``, ``providers.ModelEntry.is_local``,
#: ``main_window._model_summary`` з інлайн-списком, ``browser_panel.is_local_url``,
#: ``config.LLMSettings.normalise``). Через це та сама адреса в різних
#: місцях інтерфейсу вважалась локальною або хмарною по-різному.
LOCAL_HOSTS: frozenset[str] = frozenset({
    "127.0.0.1", "localhost", "0.0.0.0", "::1", "[::1]",
    "host.docker.internal",
})

#: Префікси приватних мереж: теж «свій» сервер, хоч і не loopback.
LOCAL_PREFIXES: tuple[str, ...] = ("192.168.", "10.", "172.16.", "172.17.",
                                   "172.18.", "172.19.", "172.2", "172.30.",
                                   "172.31.")


def is_local_url(base_url: str) -> bool:
    """Чи адреса веде на локальний (або приватний) сервер.

    ЄДИНА реалізація для всього проєкту. Враховує: ``native://`` (вбудований
    рушій — теж локальний), loopback, ``localhost``, ``::1`` і приватні
    діапазони. Свідомо НЕ робить DNS-резолву: адреса може бути недоступною,
    а питання тут — «куди ми йдемо», а не «чи відповідає воно».
    """
    text=base_url.strip() if isinstance(base_url,str) else ""
    if not text:
        return False
    if is_embedded(text):
        return True
    try:
        parsed=urllib.parse.urlsplit(text if "://" in text else "//"+text)
        if parsed.scheme not in ("","http","https","ws","wss") or parsed.username is not None or parsed.password is not None:
            return False
        host=parsed.hostname
        if not host:
            return False
        if host in LOCAL_HOSTS:
            return True
        address=ipaddress.ip_address(host)
        if isinstance(address,ipaddress.IPv6Address) and address.ipv4_mapped:
            address=address.ipv4_mapped
        networks=("10.0.0.0/8","172.16.0.0/12","192.168.0.0/16","fc00::/7")
        return address.is_loopback or any(address in ipaddress.ip_network(net) for net in networks)
    except ValueError:
        return False


def is_cloud_url(base_url: str) -> bool:
    """Протилежність :func:`is_local_url` для непорожньої адреси."""
    return isinstance(base_url,str) and bool(base_url.strip()) and not is_local_url(base_url)


def detect_style(base_url: str) -> str:
    """Який протокол у адреси.

    ``native://…`` → ``embedded`` (власний рушій, без мережі),
    ``https://api.anthropic.com/...`` → ``anthropic``,
    ``generativelanguage.googleapis.com`` без ``/openai`` → ``gemini``,
    усе інше (зокрема Gemini-OpenAI шлях) → ``openai``.
    """
    if is_embedded(base_url):
        return EMBEDDED
    try:
        text=base_url.strip() if isinstance(base_url,str) else ""
        parsed=urllib.parse.urlsplit(text if "://" in text else "//"+text)
        host=parsed.hostname
    except ValueError:
        return OPENAI
    if host=="api.anthropic.com":
        return ANTHROPIC
    if host=="generativelanguage.googleapis.com":
        return OPENAI if "openai" in parsed.path.lower().split("/") else GEMINI
    return OPENAI


def normalise_base_url(base_url: str) -> str:
    """Use one API root for configuration, metadata and generation.

    Only an HTTP origin without a path gets the protocol's default prefix.
    Explicit gateway/version paths remain exactly the route the user chose.
    """
    base = (base_url or "").strip().rstrip("/")
    if not base or is_embedded(base):
        return base
    try:
        parsed = urllib.parse.urlsplit(base)
        if parsed.scheme in {"http", "https"} and parsed.hostname and not parsed.path:
            path = "/v1beta" if detect_style(base) == GEMINI else "/v1"
            return urllib.parse.urlunsplit((parsed.scheme, parsed.netloc, path,
                                            parsed.query, parsed.fragment))
    except ValueError:
        pass
    return base


@dataclass(frozen=True)
class Adapter:
    """Опис протоколу провайдера."""

    style: str
    #: Префікс шляху відносно базової адреси (без скісної риски).
    chat_path: str
    models_path: str
    #: Версія Anthropic API (для інших — порожньо).
    version: str = ""
    extra_headers: tuple[tuple[str, str], ...] = ()

    def headers(self, api_key: str) -> dict[str, str]:
        """Заголовки авторизації для цього протоколу."""
        key = (api_key or "").strip()
        headers = {
            "Content-Type": "application/json",
            "User-Agent": "BlackChpokIDE/2.0",
        }
        if self.style == ANTHROPIC:
            # Anthropic НЕ приймає Bearer: тільки x-api-key + версія.
            if key:
                headers["x-api-key"] = key
            headers["anthropic-version"] = self.version or "2023-06-01"
        elif self.style == GEMINI:
            # Native Gemini authenticates with a header, never a URL query.
            if key:
                headers["x-goog-api-key"] = key
        else:
            headers["Authorization"] = f"Bearer {key or 'local'}"
        for name, value in self.extra_headers:
            headers[name] = value
        return headers

    def url(self, base_url: str, path: str, api_key: str = "") -> str:
        """Build a request URL; credentials belong exclusively in headers.

        ``api_key`` remains accepted for existing callers. It must not be
        appended to URLs, which can appear in errors, retry logs and proxies.
        Protocol query parameters such as Gemini's ``alt=sse`` are preserved.
        """
        base=urllib.parse.urlsplit(base_url.strip())
        route=urllib.parse.urlsplit(path)
        if (base.scheme not in ("http","https") or not base.hostname
                or base.username is not None or base.password is not None
                or base.query or base.fragment or route.scheme or route.netloc or route.fragment
                or route.path.startswith("/") or any(p in (".","..") for p in route.path.split("/"))):
            raise ValueError("Invalid provider API route")
        return urllib.parse.urlunsplit((base.scheme,base.netloc,
            base.path.rstrip("/")+"/"+route.path,route.query,""))


_OPENAI_ADAPTER = Adapter(
    style=OPENAI,
    chat_path="chat/completions",
    models_path="models",
)

_ANTHROPIC_ADAPTER = Adapter(
    style=ANTHROPIC,
    chat_path="messages",
    models_path="models",
)

_GEMINI_ADAPTER = Adapter(
    style=GEMINI,
    # Нативний Gemini: модель підставляється в шлях, див. ``gemini_chat_path``.
    chat_path="models/{model}:generateContent",
    models_path="models",
)

#: Вбудований рушій: шляхи формальні (мережі немає), потрібні лише для
#: сумісності інтерфейсу ``Adapter``.
_EMBEDDED_ADAPTER = Adapter(
    style=EMBEDDED,
    chat_path="chat/completions",
    models_path="models",
)


def for_url(base_url: str) -> Adapter:
    """Адаптер для адреси."""
    style = detect_style(base_url)
    if style == ANTHROPIC:
        return _ANTHROPIC_ADAPTER
    if style == GEMINI:
        return _GEMINI_ADAPTER
    if style == EMBEDDED:
        return _EMBEDDED_ADAPTER
    return _OPENAI_ADAPTER


# ─────────────────────────────────────────────────────────────────────────────
# Anthropic: перетворення запиту й відповіді
# ─────────────────────────────────────────────────────────────────────────────

def _plain_text(content: Any) -> str:
    """Текст із частин повідомлення (без картинок).

    Потрібно там, де API приймає лише рядок: системний промпт Anthropic,
    ``tool_result``. Без цього список частин перетворювався на
    ``str(list)`` — у промпт потрапляв «{'type': 'text', …}».
    """
    if isinstance(content, str):
        return content
    if not isinstance(content, list):
        return str(content or "")
    pieces: list[str] = []
    for part in content:
        if isinstance(part, str):
            pieces.append(part)
        elif isinstance(part, dict) and str(part.get("type")) == "text":
            pieces.append(str(part.get("text") or ""))
    return "\n".join(piece for piece in pieces if piece)


def _tool_arguments(value):
    """Preserve exact tool arguments; never replace malformed JSON with {}."""
    def unique(pairs):
        out={}
        for key,item in pairs:
            if key in out:
                raise ValueError("Duplicate tool argument")
            out[key]=item
        return out
    def reject(value):
        raise ValueError("Invalid tool argument constant")
    if isinstance(value,str):
        if len(value)>262144:
            raise ValueError("Tool arguments too large")
        value=json.loads(value or "{}",object_pairs_hook=unique,parse_constant=reject)
    if value is None:
        value={}
    if type(value) is not dict:
        raise ValueError("Tool arguments must be an object")
    # Reject NaN/Infinity in in-memory argument objects as well.
    if len(json.dumps(value,ensure_ascii=False,allow_nan=False))>262144:
        raise ValueError("Tool arguments too large")
    return value


MAX_INLINE_IMAGE_BYTES=8*1024*1024
MAX_INLINE_TOTAL_BYTES=16*1024*1024
MAX_INLINE_IMAGES=16
_INLINE_MEDIA=frozenset(("image/png","image/jpeg","image/webp","image/gif","image/bmp"))


class InlineImageError(ValueError):
    """Safe attachment diagnostic: never includes source image bytes or URLs."""


def _inline_image(url, budget, *, media_types):
    if not isinstance(url,str) or len(url)>4*((MAX_INLINE_IMAGE_BYTES+2)//3)+128:
        raise InlineImageError("Inline image exceeds size limit or has invalid type")
    header,separator,payload=url.partition(",")
    if not separator or not header.startswith("data:") or not header.endswith(";base64"):
        raise InlineImageError("Expected an inline base64 image; external URLs are not fetched")
    media=header[5:-7].lower()
    if media not in media_types or not payload:
        raise InlineImageError("Unsupported or empty inline image")
    if len(payload)>4*((MAX_INLINE_IMAGE_BYTES+2)//3):
        raise InlineImageError("Inline image exceeds size limit")
    if budget is not None and budget[0]>=MAX_INLINE_IMAGES:
        raise InlineImageError("Too many inline images")
    try:
        raw=base64.b64decode(payload,validate=True)
    except (ValueError,binascii.Error) as exc:
        raise InlineImageError("Invalid inline image base64") from exc
    if not raw or len(raw)>MAX_INLINE_IMAGE_BYTES:
        raise InlineImageError("Invalid inline image size")
    if budget is not None:
        if budget[1]+len(raw)>MAX_INLINE_TOTAL_BYTES:
            raise InlineImageError("Combined inline image limit exceeded")
        budget[0]+=1
        budget[1]+=len(raw)
    return media,payload


def _image_url_from_part(part):
    holder=part.get("image_url")
    if isinstance(holder,dict):
        return holder.get("url")
    if isinstance(holder,str):
        return holder
    return part.get("url")


def validate_message_images(messages, *, media_types=_INLINE_MEDIA):
    """Bound images across all messages before provider or native dispatch."""
    budget=[0,0]
    for message in messages:
        if not isinstance(message,dict):
            continue
        content=message.get("content")
        if not isinstance(content,list):
            continue
        for part in content:
            if not isinstance(part,dict) or part.get("type") not in ("image_url","image"):
                continue
            if message.get("role")!="user":
                raise InlineImageError("Image attachments require a user message")
            _inline_image(_image_url_from_part(part),budget,media_types=media_types)
    return tuple(budget)


def _anthropic_blocks(content: Any, budget=None) -> list[dict[str, Any]]:
    """Частини повідомлення → блоки Anthropic.

    Наш внутрішній формат — OpenAI vision: список ``{"type": "text"}`` і
    ``{"type": "image_url", "image_url": {"url": "data:image/png;base64,…"}}``.
    Anthropic хоче інше: ``{"type": "image", "source": {"type": "base64",
    "media_type": …, "data": …}}``.

    Раніше список частин просто перетворювався на ``str(content)`` — тобто
    зображення для Claude ставало рядком «{'type': 'image_url', …}» і
    модель його не бачила, хоч запит проходив успішно.
    """
    blocks: list[dict[str, Any]] = []
    if isinstance(content, str):
        if content.strip():
            blocks.append({"type": "text", "text": content})
        return blocks
    if not isinstance(content, list):
        text = str(content or "")
        if text.strip():
            blocks.append({"type": "text", "text": text})
        return blocks
    for part in content:
        if not isinstance(part, dict):
            continue
        kind = str(part.get("type") or "")
        if kind == "text":
            text = str(part.get("text") or "")
            if text.strip():
                blocks.append({"type": "text", "text": text})
            continue
        if kind in ("image_url", "image"):
            url = ""
            holder = part.get("image_url")
            if isinstance(holder, dict):
                url = str(holder.get("url") or "")
            elif isinstance(holder, str):
                url = holder
            if not url:
                url = str(part.get("url") or "")
            blocks.append(_anthropic_image(url,budget))
    return blocks


def _anthropic_image(url: str,budget=None) -> dict[str, Any]:
    """Convert validated inline image; never silently omit an attachment."""
    media,payload=_inline_image(url,budget,media_types=_INLINE_MEDIA-{"image/bmp"})
    return {"type":"image","source":{"type":"base64","media_type":media,"data":payload}}


def anthropic_payload(messages: list[dict[str, Any]], *, model: str,
                      max_tokens: int, temperature: float = 0.2,
                      tools: Optional[list[dict[str, Any]]] = None,
                      stream: bool = False) -> dict[str, Any]:
    """Наші повідомлення → формат Anthropic ``/v1/messages``.

    Головні відмінності, які треба врахувати:

    * ``system`` — не повідомлення, а окреме поле;
    * ``tool``-результати стають ``user``-повідомленням із блоком
      ``tool_result``;
    * виклики інструментів — блоки ``tool_use`` в ``assistant``;
    * ``max_tokens`` обов'язковий.
    """
    validate_message_images(messages or [],media_types=_INLINE_MEDIA-{"image/bmp"})
    system_parts: list[str] = []
    converted: list[dict[str, Any]] = []
    image_budget=[0,0]
    for message in messages or []:
        if not isinstance(message, dict):
            continue
        role = str(message.get("role") or "")
        content = message.get("content")
        if role == "system":
            # ``system`` — окреме поле Anthropic; картинок там не буває.
            text = content if isinstance(content, str) else _plain_text(content)
            if text.strip():
                system_parts.append(text)
            continue
        if role == "tool":
            converted.append({
                "role": "user",
                "content": [{
                    "type": "tool_result",
                    "tool_use_id": str(message.get("tool_call_id") or ""),
                    "content": _plain_text(content),
                }],
            })
            continue
        blocks: list[dict[str, Any]] = _anthropic_blocks(content,image_budget)
        calls = message.get("tool_calls")
        if isinstance(calls, list):
            for call in calls:
                if not isinstance(call, dict):
                    continue
                function = call.get("function") or {}
                arguments = function.get("arguments")
                parsed=_tool_arguments(arguments)
                blocks.append({
                    "type": "tool_use",
                    "id": str(call.get("id") or ""),
                    "name": str(function.get("name") or ""),
                    "input": parsed,
                })
        if not blocks:
            continue
        # Anthropic вимагає чергування user/assistant: зливаємо підряд.
        if converted and converted[-1]["role"] == role:
            converted[-1]["content"].extend(blocks)
        else:
            converted.append({"role": role, "content": blocks})
    payload: dict[str, Any] = {
        "model": model,
        "max_tokens": max(1, int(max_tokens or 4096)),
        "messages": converted or [{"role": "user", "content": [{"type": "text", "text": ""}]}],
    }
    if system_parts:
        payload["system"] = "\n\n".join(system_parts)
    if temperature is not None:
        payload["temperature"] = max(0.0, min(1.0, float(temperature)))
    if tools:
        payload["tools"] = [_anthropic_tool(tool) for tool in tools if isinstance(tool, dict)]
        payload["tool_choice"] = {"type": "auto"}
    if stream:
        payload["stream"] = True
    return payload


def _anthropic_tool(tool: dict[str, Any]) -> dict[str, Any]:
    """Схема OpenAI → схема Anthropic."""
    function = tool.get("function") or {}
    parameters = function.get("parameters") or {"type": "object", "properties": {}}
    return {
        "name": str(function.get("name") or ""),
        "description": str(function.get("description") or ""),
        "input_schema": parameters,
    }


def anthropic_result(data: dict[str, Any]) -> tuple[str, list[dict[str, Any]], str]:
    """Відповідь Anthropic → (текст, tool_calls, причина завершення)."""
    text, calls, reason, _thought = anthropic_result_split(data)
    return text, calls, reason


def anthropic_result_split(
        data: dict[str, Any]) -> tuple[str, list[dict[str, Any]], str, str]:
    """Те саме, але ще й окремо РОЗДУМИ (``thinking``).

    Claude з увімкненим розширеним мисленням повертає блоки
    ``{"type": "thinking", "thinking": "…"}``. Раніше вони просто
    відкидались: користувач не бачив ходу думки, а стрімінг ці самі блоки
    показував — тобто поведінка залежала від того, чи ввімкнено потік.
    """
    texts: list[str] = []
    thoughts: list[str] = []
    calls: list[dict[str, Any]] = []
    for block in data.get("content") or []:
        if not isinstance(block, dict):
            continue
        kind = block.get("type")
        if kind == "text":
            texts.append(str(block.get("text") or ""))
        elif kind == "thinking":
            thoughts.append(str(block.get("thinking") or ""))
        elif kind == "tool_use":
            arguments=_tool_arguments(block.get("input"))
            if not isinstance(block.get("id"),str) or not block["id"] or not isinstance(block.get("name"),str) or not block["name"]:
                raise ValueError("Incomplete provider tool call")
            calls.append({
                "id": str(block.get("id") or f"call_{len(calls)}"),
                "type": "function",
                "function": {
                    "name": str(block.get("name") or ""),
                    "arguments": json.dumps(arguments,
                                            ensure_ascii=False),
                },
            })
    return ("".join(texts), calls, str(data.get("stop_reason") or ""),
            "".join(thoughts))


def anthropic_stream_delta(data: dict[str, Any]) -> dict[str, Any]:
    """Подія SSE Anthropic → спрощена подія для нашого стрімінгу.

    Повертає ``{"text": …}``, ``{"reasoning": …}``,
    ``{"tool_start": {id, name}}``, ``{"tool_args": {id, delta}}``,
    ``{"tool_stop": {id}}`` або ``{}``.
    """
    kind=str(data.get("type") or "")
    if kind in ("content_block_start","content_block_delta","content_block_stop"):
        index=data.get("index")
        if type(index) is not int or not 0<=index<4096:
            raise ValueError("Invalid stream block index")
    if kind=="content_block_delta":
        delta=data.get("delta")
        if type(delta) is not dict:
            raise ValueError("Invalid stream delta")
        if delta.get("type") == "text_delta":
            return {"text": str(delta.get("text") or "")}
        if delta.get("type") == "input_json_delta":
            value=delta.get("partial_json")
            if type(value) is not str or len(value)>262144:
                raise ValueError("Invalid stream tool arguments")
            return {"tool_args":{"index":index,"delta":value}}
        if delta.get("type") == "thinking_delta":
            return {"reasoning": str(delta.get("thinking") or "")}
        return {}
    if kind == "content_block_start":
        block=data.get("content_block")
        if type(block) is not dict:
            raise ValueError("Invalid stream block")
        if block.get("type")=="tool_use":
            if any(type(block.get(k)) is not str or not 1<=len(block[k])<=256 for k in ("id","name")):
                raise ValueError("Incomplete stream tool identity")
            return {"tool_start":{"index":index,"id":block["id"],"name":block["name"],
                                  "input":_tool_arguments(block.get("input"))}}
        return {}
    if kind == "content_block_stop":
        return {"tool_stop":{"index":index}}
    return {}


def anthropic_usage(data: dict[str, Any]) -> dict[str, int]:
    """Використання токенів Anthropic → наш формат."""
    usage = data.get("usage") or {}
    prompt = int(usage.get("input_tokens") or 0)
    completion = int(usage.get("output_tokens") or 0)
    return {"prompt_tokens": prompt, "completion_tokens": completion,
            "total_tokens": prompt + completion}


# ─────────────────────────────────────────────────────────────────────────────
# Gemini: нативний API
# ─────────────────────────────────────────────────────────────────────────────

def _gemini_parts(content: Any,budget=None) -> list[dict[str, Any]]:
    """Частини повідомлення → ``parts`` Gemini.

    Зображення Gemini приймає як ``inline_data`` (base64 у тілі запиту).
    Наш внутрішній формат — OpenAI vision із ``image_url`` та ``data:``-URL,
    тож конвертуємо його. Раніше список частин ставав рядком, і Gemini
    отримував текст із «{'type': 'image_url', …}» замість картинки.
    """
    parts: list[dict[str, Any]] = []
    if isinstance(content, str):
        if content.strip():
            parts.append({"text": content})
        return parts
    if not isinstance(content, list):
        text = str(content or "")
        if text.strip():
            parts.append({"text": text})
        return parts
    for part in content:
        if not isinstance(part, dict):
            continue
        kind = str(part.get("type") or "")
        if kind == "text":
            text = str(part.get("text") or "")
            if text.strip():
                parts.append({"text": text})
            continue
        if kind in ("image_url", "image"):
            url = ""
            holder = part.get("image_url")
            if isinstance(holder, dict):
                url = str(holder.get("url") or "")
            elif isinstance(holder, str):
                url = holder
            if not url:
                url = str(part.get("url") or "")
            parts.append(_gemini_inline(url,budget))
    return parts


def _gemini_inline(url: str,budget=None) -> dict[str, Any]:
    """Convert validated inline image; never silently omit an attachment."""
    mime,payload=_inline_image(url,budget,media_types=_INLINE_MEDIA)
    return {"inline_data":{"mime_type":mime,"data":payload}}


def gemini_call_metadata(call):
    """Bound opaque provider continuation metadata; never invent a signature."""
    metadata=call.get("extra_content")
    google=metadata.get("google") if isinstance(metadata,dict) else None
    return google if isinstance(google,dict) else {}


def checked_gemini_signature(value):
    if not isinstance(value,str) or not 1<=len(value)<=524288:
        raise ValueError("Invalid Gemini thought signature")
    return value


def gemini_payload(messages: list[dict[str, Any]], *,
                   temperature: float = 0.2,
                   max_tokens: int = 4096,
                   tools: Optional[list[dict[str, Any]]] = None) -> dict[str, Any]:
    """Наші повідомлення → ``generateContent`` Gemini."""
    validate_message_images(messages or [])
    system_parts: list[str] = []
    contents: list[dict[str, Any]] = []
    call_identities={}
    signature_chars=0
    image_budget=[0,0]
    for message in messages or []:
        if not isinstance(message, dict):
            continue
        role = str(message.get("role") or "")
        content = message.get("content")
        text = content if isinstance(content, str) else _plain_text(content)
        if role == "system":
            if text.strip():
                system_parts.append(text)
            continue
        if role == "tool":
            name=str(message.get("name") or "tool")
            response={"name":name,"response":{"result":text}}
            local_id=message.get("tool_call_id")
            if not isinstance(local_id,str) or local_id not in call_identities:
                raise ValueError("Gemini tool response has no current matching call")
            expected,identity=call_identities.pop(local_id)
            if expected!=name:
                raise ValueError("Gemini tool response name mismatch")
            if identity is not None:
                response["id"]=identity
            part={"functionResponse":response}
            if contents and contents[-1]["role"]=="user" and all(
                    "functionResponse" in item for item in contents[-1]["parts"]):
                contents[-1]["parts"].append(part)
            else:
                contents.append({"role":"user","parts":[part]})
            continue
        # A new conversational message ends the previous response batch.
        # Local call IDs may repeat in later model turns.
        call_identities.clear()
        native_ids=set()
        parts: list[dict[str, Any]] = _gemini_parts(content,image_budget)
        calls = message.get("tool_calls")
        if isinstance(calls, list):
            for call in calls:
                if not isinstance(call, dict):
                    continue
                function = call.get("function") or {}
                arguments = function.get("arguments")
                parsed=_tool_arguments(arguments)
                name=str(function.get("name") or "")
                local_id=call.get("id")
                if not isinstance(local_id,str) or not local_id or local_id in call_identities or not name:
                    raise ValueError("Invalid Gemini call batch identity")
                metadata=gemini_call_metadata(call)
                native_id=metadata.get("native_call_id")
                function_call={"name":name,"args":parsed}
                if native_id is not None:
                    if type(native_id) is not str or not 1<=len(native_id)<=256:
                        raise ValueError("Invalid Gemini native call identity")
                    if native_id in native_ids:
                        raise ValueError("Duplicate Gemini native call identity")
                    native_ids.add(native_id)
                    function_call["id"]=native_id
                part={"functionCall":function_call}
                if "thought_signature" in metadata:
                    signature=checked_gemini_signature(metadata["thought_signature"])
                    signature_chars+=len(signature)
                    if signature_chars>2*1024*1024:
                        raise ValueError("Gemini signature budget exceeded")
                    part["thoughtSignature"]=signature
                parts.append(part)
                call_identities[local_id]=(name,native_id)
        if not parts:
            continue
        contents.append({"role": "model" if role == "assistant" else "user",
                         "parts": parts})
    payload: dict[str, Any] = {
        "contents": contents or [{"role": "user", "parts": [{"text": ""}]}],
        "generationConfig": {
            "temperature": max(0.0, min(2.0, float(temperature))),
            "maxOutputTokens": max(1, int(max_tokens or 4096)),
        },
    }
    if system_parts:
        payload["systemInstruction"] = {
            "parts": [{"text": "\n\n".join(system_parts)}]}
    if tools:
        declarations = []
        for tool in tools:
            if not isinstance(tool, dict):
                continue
            function = tool.get("function") or {}
            parameters = function.get("parameters") or {}
            declarations.append({
                "name": str(function.get("name") or ""),
                "description": str(function.get("description") or ""),
                "parameters": _gemini_schema(parameters),
            })
        if declarations:
            payload["tools"] = [{"functionDeclarations": declarations}]
    return payload


def _gemini_schema(schema: dict[str, Any]) -> dict[str, Any]:
    """Схема параметрів OpenAI → підмножина, яку приймає Gemini.

    Gemini не приймає ``additionalProperties`` і не любить порожніх
    ``properties``; типи мусять бути у верхньому регістрі лише для
    ``OBJECT``/``STRING`` — решта приймається як є.
    """
    if not isinstance(schema, dict):
        return {"type": "OBJECT", "properties": {}}
    clean: dict[str, Any] = {}
    kind = str(schema.get("type") or "object").upper()
    clean["type"] = kind
    properties = schema.get("properties")
    if isinstance(properties, dict) and properties:
        clean["properties"] = {
            str(name): _gemini_schema(value) if isinstance(value, dict)
            else {"type": "STRING"}
            for name, value in properties.items()
        }
    items = schema.get("items")
    if isinstance(items, dict):
        clean["items"] = _gemini_schema(items)
    required = schema.get("required")
    if isinstance(required, list) and required:
        clean["required"] = [str(name) for name in required]
    description = schema.get("description")
    if description:
        clean["description"] = str(description)
    if "enum" in schema and isinstance(schema["enum"], list):
        clean["enum"] = [str(value) for value in schema["enum"]]
    return clean


def gemini_result(data: dict[str, Any]) -> tuple[str, list[dict[str, Any]], str]:
    """Відповідь Gemini → (текст, tool_calls, причина завершення)."""
    text, calls, reason, _thought = gemini_result_split(data)
    return text, calls, reason


def gemini_result_split(
        data: dict[str, Any]) -> tuple[str, list[dict[str, Any]], str, str]:
    """Те саме, але ще й окремо РОЗДУМИ (``"thought": true``).

    Gemini 2.5+ віддає міркування окремими частинами з прапорцем
    ``thought``. Раніше вони склеювались із відповіддю: користувач бачив
    «Думаю… Можливо, треба…» всередині відповіді, а модель ще й отримувала
    ці роздуми як власний текст. Тепер вони йдуть у ``reasoning`` — так
    само, як у OpenAI-сумісному каналі.
    """
    texts: list[str] = []
    thoughts: list[str] = []
    calls: list[dict[str, Any]] = []
    candidates=data.get("candidates") or []
    if type(candidates) is not list or len(candidates)>1 or any(type(c) is not dict for c in candidates):
        raise ValueError("Expected single Gemini candidate")
    first=candidates[0] if candidates else {}
    for part in ((first.get("content") or {}).get("parts") or []):
        if not isinstance(part, dict):
            continue
        if part.get("text"):
            raw = str(part["text"])
            if part.get("thought"):
                thoughts.append(raw)
            else:
                texts.append(raw)
        call = part.get("functionCall")
        if isinstance(call,dict):
            arguments=_tool_arguments(call.get("args"))
            if not isinstance(call.get("name"),str) or not call["name"]:
                raise ValueError("Incomplete provider tool call")
            identity=call.get("id")
            if identity is not None and (type(identity) is not str or not 1<=len(identity)<=256):
                raise ValueError("Invalid Gemini function identity")
            google={"native_call_id":identity}
            if "thoughtSignature" in part:
                google["thought_signature"]=checked_gemini_signature(part["thoughtSignature"])
            calls.append({
                "id": identity or f"call_{len(calls)}",
                "type": "function",
                "function": {
                    "name": str(call.get("name") or ""),
                    "arguments": json.dumps(arguments,
                                            ensure_ascii=False),
                },
                "extra_content":{"google":google},
            })
    reason=str(first.get("finishReason") or "")
    if not first and (data.get("promptFeedback") or data.get("error")):
        reason="content_filter" if data.get("promptFeedback") else "error"
    return "".join(texts), calls, reason, "".join(thoughts)


def gemini_usage(data: dict[str, Any]) -> dict[str, int]:
    """Використання токенів Gemini → наш формат."""
    usage = data.get("usageMetadata") or {}
    prompt = int(usage.get("promptTokenCount") or 0)
    completion = int(usage.get("candidatesTokenCount") or 0)
    return {"prompt_tokens": prompt, "completion_tokens": completion,
            "total_tokens": int(usage.get("totalTokenCount") or (prompt + completion))}


def gemini_chat_path(model: str, *, stream: bool = False, base_url: str = "") -> str:
    """Шлях ``models/<model>:generateContent`` (або ``:streamGenerateContent``)."""
    name=model.strip() if isinstance(model,str) else ""
    # Повна назва «models/gemini-2.0-flash» — не дублюємо префікс.
    if name.startswith("models/"):
        name = name[len("models/"):]
    if not re.fullmatch(r"[A-Za-z0-9_.-]{1,256}",name) or name in (".",".."):
        raise ValueError("Invalid Gemini model identifier")
    action = "streamGenerateContent" if stream else "generateContent"
    path = f"models/{name}:{action}"
    if stream:
        path += "?alt=sse"
    return path


__all__ = [
    "ANTHROPIC",
    "Adapter",
    "EMBEDDED",
    "GEMINI",
    "OPENAI",
    "anthropic_payload",
    "anthropic_result",
    "anthropic_stream_delta",
    "anthropic_usage",
    "detect_style",
    "normalise_base_url",
    "for_url",
    "gemini_chat_path",
    "gemini_payload",
    "gemini_result",
    "gemini_usage",
    "is_cloud_url",
    "is_embedded",
    "is_local_url",
]
