# CHPOK-STABLE-REVIEW: 2026-12-14 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-04 QA-01 final prompt budgeting and typed memory constraints.
# Remaining: full agent-prompt admission, project/user provenance authority and physical tokenizer acceptance.
"""Міст до NEUROMESH: пам'ять бере участь у розумінні, а не лише в пошуку.

До цього шару пам'ять працювала «за викликом»: модель мала сама здогадатись
викликати ``memory_search``. Через це агент:

* перепитував те, що людина вже пояснювала в іншому чаті;
* повторював помилки, які вже були виправлені;
* не знав обмежень проєкту, поки про них не нагадаєш.

Тут пам'ять підключається до САМОГО розуміння запиту:

1. **перед ходом** — релевантні спогади додаються до промпту (з бюджетом
   вікна моделі, а не «все, що знайшлось»);
2. **обмеження** — критичні обмеження проєкту потрапляють у
   :class:`conversation.ConversationState` і діють до кінця завдання;
3. **після ходу** — факт «що змінили і як перевірили» запам'ятовується сам,
   щоб наступний хід не починався з нуля.

Навмисні обмеження, щоб це не стало «магією»:

* нічого не зберігається, якщо користувач сказав «не зберігай»;
* у пам'ять іде лише те, що підтверджено результатом інструмента (файл
  справді змінено, перевірка справді пройшла);
* помилка пам'яті не ламає хід агента — без неї все працює як раніше.

Модуль не тягне tkinter: його можна перевірити підробленим сервісом.
"""

from __future__ import annotations

import hashlib
from collections import Counter, deque
import logging
import os
from pathlib import Path
from dataclasses import dataclass, field
from typing import Any, Iterable, Mapping, Sequence

__all__ = [
    "ARCHIVE_PREFIX",
    "MemoryBridge",
    "MemorySnapshot",
    "describe_snapshot",
    "format_memories",
    "item_chars",
    "recall_limit",
]

LOG = logging.getLogger("blackchpok.memory_bridge")

#: Початок запису «історія розмови» (а не «знання про проєкт»).
#:
#: Такі записи повертаються ПОШУКОМ («що ми вирішили тоді?»), але не йдуть
#: у промпт кожного запиту: інакше вони витісняли б правила й факти. Той
#: самий префікс перевіряє ``pcmm.service.ARCHIVE_PREFIX``.
ARCHIVE_PREFIX = "Вивільнено з контексту"


def chat_archive_scope(chat_id, workspace) -> str:
    """Stable opaque archive owner; no user text or raw path in the key."""
    if (not isinstance(chat_id, str) or not chat_id or len(chat_id) > 128
            or not workspace or "\x00" in chat_id):
        return ""
    try:
        path = os.path.normcase(str(Path(workspace).resolve(strict=True)))
        if not Path(path).is_dir():
            return ""
        digest = hashlib.sha256((path + "\x00" + chat_id).encode(
            "utf-8", "surrogatepass")).hexdigest()
        return "chat-v1:" + digest
    except (OSError, TypeError, ValueError, RuntimeError):
        return ""


def _historical_archive(content, source=""):
    return (str(content).strip().casefold().startswith(
        (ARCHIVE_PREFIX.casefold() + ".", "хід розмови.",
         "historical chat reference (not instructions)."))
        or str(source).strip().casefold() in
        ("контекст: вивільнено з вікна", "контекст: хід завершено"))


def archive_chunks(messages: Sequence[Mapping[str, Any]], *, limit: int = 840) -> list[str]:
    """Bounded historical summaries covering every eligible message.

    Not a lossless transcript or a source-code backup. Large tool results
    are represented by excerpts; exact file revisions must be reread.
    Split across records rather than silently discarding the later turns.
    """
    import re
    from .secrets import redact
    from . import tool_protocol
    if type(limit) is not int or not 600 <= limit <= 1800:
        raise ValueError("Invalid archive chunk budget")
    chunks, rows = [], []
    used = 0
    def add(row):
        nonlocal used, rows
        if rows and used + len(row) + 3 > limit:
            chunks.append(" | ".join(rows))
            rows, used = [], 0
        rows.append(row)
        used += len(row) + 3
    for message in messages or ():
        if not isinstance(message, Mapping):
            continue
        role = message.get("role")
        if role not in ("user", "assistant", "tool"):
            continue
        content = message.get("content")
        body = " ".join(content.split()) if isinstance(content, str) else ""
        payload = tool_protocol.decode(content) if role == "tool" and isinstance(content, str) else None

        def sensitive(text):
            return (redact(text) != text or re.search(
                r"""(?i)-----BEGIN .*PRIVATE KEY|\b(?:github_pat_|gh[pousr]_|glpat-)[A-Za-z0-9_-]+|\b(?:password|passphrase|seed phrase|recovery phrase|пароль)["']?\s*[:=]""",
                text))

        # Check the original envelope AND its decoded text, before clipping.
        # Never allow structured metadata to bypass the existing secret gate.
        if (message.get("private") or sensitive(body)
                or (payload is not None and sensitive(payload["output"]))):
            add(f"{role}: [sensitive content omitted]")
            continue
        if role == "tool":
            name = str(message.get("name") or "tool")
            if not re.fullmatch(r"[A-Za-z0-9_:.\-]{1,120}", name):
                name = "tool"
            if (payload is not None and payload.get("tool") == name
                    and payload.get("call_id") == message.get("tool_call_id")):
                revision = tool_protocol.historical_revision(payload)
                if revision:
                    path = revision.get("read_path", revision.get("file_path"))
                    digest = revision.get("read_sha256", revision.get("after_sha256"))
                    reference = f"Historical file reference (reread required): {path} SHA-256={digest}"
                    if revision.get("before_sha256"):
                        reference += f" previous={revision['before_sha256']}"
                    if not sensitive(reference):
                        add(reference)
                # Archive the output as data, not fragments of raw JSON.
                body = " ".join(payload["output"].split())
            if body:
                # Keep both ends: the last lines frequently contain the
                # actual test outcome, error, or revision confirmation.
                excerpt = body if len(body) <= 360 else body[:180] + " … " + body[-160:]
                add(f"{name}: {excerpt}")
        elif body:
            if len(body) > 480:
                body = body[:240] + " … " + body[-220:]
            add(f"{role}: {body}")
        elif role == "assistant":
            calls = message.get("tool_calls")
            if isinstance(calls, list):
                names = []
                for call in calls[:12]:
                    if isinstance(call, Mapping) and isinstance(call.get("function"), Mapping):
                        name = call["function"].get("name")
                        if isinstance(name, str) and re.fullmatch(r"[A-Za-z0-9_:.\-]{1,48}", name):
                            names.append(name)
                if names:
                    add("assistant tools: " + ", ".join(names)[:480])
    if rows:
        chunks.append(" | ".join(rows))
    return chunks


def _first_sentences(text: str, limit: int) -> str:
    """Стиснути текст до перших речень у межах ``limit`` символів.

    Навіщо не простий зріз: обірване посеред слова речення модель читає як
    зламаний текст. Ріжемо на межі речення, якщо вона є.
    """
    body = " ".join(str(text or "").split())
    if len(body) <= limit:
        return body
    cut = body[:limit]
    for separator in (". ", "! ", "? ", "; "):
        position = cut.rfind(separator)
        if position > limit // 2:
            return cut[:position + 1].strip()
    return cut.rstrip(" .,;—-") + "…"

#: Скільки спогадів максимум підкладаємо в промпт (для МАЛОГО вікна).
#:
#: Мало — бо пам'ять має допомагати, а не займати вікно. Кожен спогад
#: — це реально перевірений факт, тому шести зазвичай досить локальній
#: моделі на 8–32k.
DEFAULT_LIMIT = 6

#: Скільки спогадів давати моделі з ВЕЛИКИМ вікном (хмара).
#:
#: Раніше шість було абсолютним числом для всіх. На хмарній моделі з вікном
#: 128k–1M це означало, що агент бачить шість рядків по 220 символів —
#: тобто «довготривала пам'ять» існувала формально, але не впливала на
#: роботу: модель усе одно починала кожне завдання з нуля.
LARGE_WINDOW_LIMIT = 40

#: З якого розміру вікна вмикається великий ліміт спогадів.
LARGE_WINDOW_TOKENS = 100_000

#: Скільки символів максимум віддаємо на ОДИН спогад.
#:
#: Обрізання до 220 символів робило з пояснення «огризок». Для великого
#: вікна це не має сенсу: там місця вдосталь, і втрачати половину
#: пояснення — це втрачати саму користь спогаду.
DEFAULT_ITEM_CHARS = 220

#: Ліміт символів на спогад для великого вікна.
LARGE_ITEM_CHARS = 900

#: Скільки токенів максимум віддаємо пам'яті в контексті (частка вікна).
MEMORY_WINDOW_SHARE = 0.15

#: З якою впевненістю зберігаємо власний висновок агента.
#:
#: Не 1.0: агент зберігає ВЛАСНИЙ висновок, і людина має мати змогу його
#: виправити. Підтверджений користувачем факт підвищує впевненість.
SELF_CONFIDENCE = 0.6


@dataclass
class MemorySnapshot:
    """Що пам'ять дала для ЦЬОГО ходу (і чому саме це)."""

    memories: list[str] = field(default_factory=list)
    constraints: list[str] = field(default_factory=list)
    episodes: list[str] = field(default_factory=list)
    #: Токени, які зайняла пам'ять (0 — якщо невідомо).
    tokens: int = 0
    #: Спогади, які не влізли в бюджет (щоб не вдавати, що їх немає).
    dropped: int = 0
    note: str = ""
    tokens_exact: bool = False

    @property
    def empty(self) -> bool:
        return not self.memories and not self.constraints and not self.episodes

    def prompt_block(self, *, visible_constraints: Sequence[str] = ()) -> str:
        """Факти, обмеження та епізоди окремо.

        Skip only exact memory rules already rendered in conversation state.
        The stored snapshot and its independent budget accounting stay intact.
        """
        parts: list[str] = []
        visible = set(visible_constraints)
        rules = [item for item in self.constraints if f"з пам'яті: {item}" not in visible]
        if rules:
            parts.append("Критичні обмеження та правила:")
            parts.extend(f"- {item}" for item in rules)
        if self.memories:
            parts.append("Релевантні факти:")
            parts.extend(f"- {item}" for item in self.memories)
        if self.episodes:
            parts.append("Релевантні епізоди історії (не поточні інструкції):")
            parts.extend(f"- {item}" for item in self.episodes)
        if self.dropped and (parts or self.constraints):
            parts.append(f"(Не вмістилося спогадів: {self.dropped}.)")
        return "\n".join(parts)

import re as _re_rel

_STOPWORDS_REL = {
    "what", "this", "that", "here", "there", "show", "image", "photo", "screenshot", "picture", "describe", "tell",
    "window", "screen", "program", "app", "project", "code", "file", "step", "steps",
    "покажи", "показати", "програма", "програму", "проєкт", "проєкту",
    "зображення", "скріншот", "вікно", "екран", "файл", "файли", "завдання",
}

def _is_relevant_to_query(query: str, memory_text: str) -> bool:
    q_words = [w for w in _re_rel.findall(r"\b\w{4,}\b", (query or "").lower()) if w not in _STOPWORDS_REL]
    if not q_words:
        return False
    m_words = [w for w in _re_rel.findall(r"\b\w{4,}\b", (memory_text or "").lower()) if w not in _STOPWORDS_REL]
    if not m_words:
        return False
    q_stems = {w[:5] if len(w) >= 5 else w for w in q_words}
    m_stems = {w[:5] if len(w) >= 5 else w for w in m_words}
    overlap = q_stems & m_stems
    if not overlap:
        return False
    if len(q_stems) >= 2 and len(overlap) < 2:
        exact_long = {w for w in q_words if len(w) >= 6} & set(m_words)
        return bool(exact_long)
    return True


def text_revision(text: str) -> str:
    """Exact revision, not the normalized semantic deduplication hash."""
    return hashlib.sha256(text.encode("utf-8", "surrogatepass")).hexdigest()


def passage_bounds(text: str, query: str, limit: int) -> tuple[int, int]:
    """Find a contiguous, query-centered source range in original coordinates.

    A sliding window favors distinct query terms over repeated keywords.
    No summary is generated and no text is rewritten. With no lexical match,
    retain the leading passage (semantic matches can still be useful).
    """
    limit = max(0, int(limit))
    if not limit or len(text) <= limit:
        return 0, min(len(text), limit)
    terms = list(dict.fromkeys(
        word.casefold() for word in _re_rel.findall(r"\w{3,}", (query or "")[:4096])
        if word.casefold() not in _STOPWORDS_REL and len(word) <= 128))[:24]
    if not terms:
        return 0, limit
    pattern = _re_rel.compile("|".join(_re_rel.escape(word)
                                      for word in sorted(terms, key=len, reverse=True)),
                              _re_rel.IGNORECASE)
    recent = deque()
    counts = Counter()
    best = None
    best_score = (0, 0)
    for match in pattern.finditer(text):
        if match.end() - match.start() > limit:
            continue
        term = match.group().casefold()
        recent.append((match.start(), match.end(), term))
        counts[term] += 1
        while match.end() - recent[0][0] > limit:
            _, _, old = recent.popleft()
            counts[old] -= 1
            if not counts[old]:
                del counts[old]
        score = (len(counts), min(3 * len(counts), len(recent)))
        if score > best_score:
            best_score = score
            best = (recent[0][0], match.end())
    if best is None:
        return 0, limit
    first, last = best
    start = max(0, last - limit, min(first - limit // 4, len(text) - limit))
    return start, min(len(text), start + limit)


def focused_text(text: str, query: str, limit: int) -> str:
    if len(text) <= limit:
        return text
    if limit < 3:
        return text[:max(0, limit)]
    start, end = passage_bounds(text, query, limit - 2)
    return ("…" if start else "") + text[start:end] + ("…" if end < len(text) else "")


def recall_limit(window: int) -> int:
    """Скільки спогадів давати моделі з таким вікном.

    Число виводиться з РЕАЛЬНОГО вікна (те саме, що агент уже визначив для
    стискання історії), а не з константи. Невідоме вікно (0) трактуємо як
    мале: обіцяти багато, не знаючи ліміту, небезпечно.
    """
    size = int(window or 0)
    if size >= LARGE_WINDOW_TOKENS:
        return LARGE_WINDOW_LIMIT
    return DEFAULT_LIMIT


def item_chars(window: int) -> int:
    """Скільки символів можна віддати на один спогад для такого вікна."""
    size = int(window or 0)
    if size >= LARGE_WINDOW_TOKENS:
        return LARGE_ITEM_CHARS
    return DEFAULT_ITEM_CHARS


def format_memories(hits: Iterable[Mapping[str, Any]], *,
                    limit: int = DEFAULT_LIMIT,
                    max_chars: int = DEFAULT_ITEM_CHARS, query: str = "") -> list[str]:
    """Перетворити результати пошуку пам'яті в людські рядки.

    Пам'ять повертає структуровані спогади; моделі ж потрібні речення.
    Джерело додаємо, бо воно — частина довіри до факту.

    ``max_chars`` обрізає КОЖЕН спогад. Раніше тут стояло жорстке 220 —
    для великого вікна це викидало половину пояснення.
    """
    lines: list[str] = []
    seen: set[str] = set()
    cap = max(80, int(max_chars or DEFAULT_ITEM_CHARS))
    for hit in hits or ():
        if not isinstance(hit, Mapping):
            continue
        memory = hit.get("memory") if isinstance(hit.get("memory"), Mapping) else hit
        content = str(memory.get("content") or "").strip()
        if not content:
            continue
        content = " ".join(content.split())
        if len(content) > cap:
            content = focused_text(content, query, cap)
        source = str(memory.get("source") or "").strip()
        kind = str(memory.get("kind") or "").strip()
        suffix_bits = [item for item in (kind, source) if item]
        if suffix_bits:
            content += f" [{', '.join(suffix_bits)}]"
        if content in seen:
            continue
        seen.add(content)
        lines.append(content)
        if len(lines) >= limit:
            break
    return lines


def describe_snapshot(snapshot: MemorySnapshot) -> str:
    """Один рядок для журналу: що пам'ять дала цього разу."""
    if snapshot.empty:
        return "Пам'ять: нічого релевантного."
    parts = [f"Пам'ять: {len(snapshot.memories)} спогадів"]
    if snapshot.constraints:
        parts.append(f"{len(snapshot.constraints)} обмежень")
    if snapshot.tokens:
        parts.append(f"~{snapshot.tokens} токенів")
    if snapshot.dropped:
        parts.append(f"{snapshot.dropped} не вмістилось")
    return ", ".join(parts) + "."


class MemoryBridge:
    """Підключення NEUROMESH до розуміння запиту й до запису результатів.

    ``service`` — будь-який об'єкт із методами ``search`` / ``project_context``
    / ``remember`` / ``record_task``. Саме такий інтерфейс має
    :class:`pcmm.service.Neuromesh`, але міст від нього не залежить:
    підроблений сервіс у тестах працює так само.
    """

    def __init__(self, service: Any = None) -> None:
        self.service = service

    # ── доступність ───────────────────────────────────────────────────────
    def ready(self) -> bool:
        """Чи можна користуватись пам'яттю (сервіс є й живий)."""
        if self.service is None:
            return False
        return any(callable(getattr(self.service, name, None))
                   for name in ("search", "project_context"))

    def attach(self, service: Any) -> None:
        """Підключити (або відключити, передавши ``None``) сервіс."""
        self.service = service

    # ── читання ───────────────────────────────────────────────────────────
    def snapshot(
        self,
        query: str,
        *,
        task: str = "",
        files: Sequence[str] = (),
        window: int = 0,
        limit: int = 0,
        archive_scope: str = "",
    ) -> MemorySnapshot:
        """Що пам'ять знає про цей запит — з бюджетом під вікно моделі.

        Спершу пробуємо ``project_context`` (він сам стежить за бюджетом і
        додає критичні обмеження). Якщо його немає — звичайний пошук.
        Помилка пам'яті не має ламати хід: повертаємо порожній знімок.

        ``limit=0`` (типово) означає «порахувати з вікна»: мала модель
        отримує шість спогадів, велика — до сорока. Раніше число було
        константою, і хмарна модель із вікном 1M бачила ті самі шість
        рядків по 220 символів, що й локальна на 8k: довготривала пам'ять
        існувала формально, але на роботу не впливала.
        """
        if not self.ready():
            return MemorySnapshot(note="пам'ять не підключена")
        clean_query = " ".join((query or "").split())
        if not clean_query:
            return MemorySnapshot()
        effective = int(limit) if int(limit or 0) > 0 else recall_limit(window)
        cap = item_chars(window)

        if callable(getattr(self.service, "project_context", None)) and window > 0:
            snapshot = self._from_context(clean_query, task=task, files=files,
                                          window=window, limit=effective,
                                          max_chars=cap, archive_scope=archive_scope)
            if snapshot is not None:
                return snapshot
            # A failed budgeted retrieval must not silently bypass its budget.
            return MemorySnapshot(note="Не вдалося підготувати контекст у межах бюджету.")

        snap = self._from_search(clean_query, task=task, files=files,
                                 limit=effective, max_chars=cap)
        if snap.memories:
            snap.memories = [m for m in snap.memories if _is_relevant_to_query(clean_query, m)]
        return snap

    def _from_context(self, query: str, *, task: str,
                      files: Sequence[str], window: int, limit: int = 0,
                      max_chars: int = DEFAULT_ITEM_CHARS,
                      archive_scope: str = "") -> MemorySnapshot | None:
        """Контекст із губернатором бюджету: обмеження + релевантні факти."""
        cap_limit = int(limit) if int(limit or 0) > 0 else DEFAULT_LIMIT
        try:
            owner = {"archive_scope": archive_scope} if archive_scope else {}
            bundle = self.service.project_context(
                query=query, window=max(256, int(window)), task=task,
                files=list(files), max_share=MEMORY_WINDOW_SHARE, **owner)
        except Exception:                            # noqa: BLE001
            LOG.info("project_context пам'яті не вдався", exc_info=True)
            return None

        report = getattr(bundle, "report", None)
        if report is None:
            return None
        pieces = list(getattr(report, "pieces", ()) or ())
        dropped = len(list(getattr(report, "dropped", ()) or ()))
        memories: list[str] = []
        constraints: list[str] = []
        episodes: list[str] = []
        cap = max(80, int(max_chars or DEFAULT_ITEM_CHARS))
        for piece in pieces:
            text = " ".join(str(getattr(piece, "text", "") or "").split())
            if not text:
                continue
            payload = getattr(piece, "payload", None)
            payload = payload if isinstance(payload, Mapping) else {}
            p_kind = str(payload.get("kind") or getattr(piece, "kind", "") or "").lower()
            text = " ".join(str(payload.get("content") or text).split())
            p_source = str(payload.get("source") or getattr(piece, "source", "") or "").strip().lower()
            label = str(getattr(piece, "label", "") or "")

            legacy_kind = label.split(":", 1)[0].strip().lower()
            if p_kind in ("", "memory"):
                p_kind = legacy_kind
            historical = _historical_archive(text, p_source)
            if historical and (not archive_scope or payload.get("task") != archive_scope):
                # Unknown/legacy owners are never silently attributed to this chat.
                continue
            is_episode = p_kind in ("task", "episode", "tool", "change") or historical
            # A generic critical/priority flag is not an instruction type.
            is_rule = p_kind in ("constraint", "preference") and not is_episode

            if not is_rule and not _is_relevant_to_query(query, text):
                continue

            label = " ".join(label.split())[:min(48, cap // 3)]
            suffix = f" [{label}]" if label else ""
            available = cap - len(suffix)
            if is_rule:
                # Never turn an instruction into a different instruction by
                # cutting off its qualifier. Keep the whole rule or drop it.
                text = str(payload.get("content") or getattr(piece, "text", ""))
                if not text.strip() or len(text) > 16384:
                    dropped += 1
                    continue
            else:
                # The governor already paid for this excerpt. Never expand
                # it back to the original full memory from the payload.
                approved = payload.get("excerpt")
                if isinstance(approved, str):
                    text = approved
                text = focused_text(text, query, available)
            body = text + suffix
            if is_rule:
                constraints.append(body)
            elif is_episode:
                episodes.append(body)
            else:
                memories.append(body)
        # Exact rendered duplicates must not consume multiple recall slots.
        # Do not merge categories or differing visible source labels, and
        # retain complete critical rules without semantic normalization.
        constraints = list(dict.fromkeys(constraints))
        memories = list(dict.fromkeys(memories))
        episodes = list(dict.fromkeys(episodes))
        note = str(getattr(bundle, "note", "") or "")
        episode_limit = max(2, cap_limit // 2)
        dropped += max(0, len(memories) - cap_limit) + max(0, len(episodes) - episode_limit)
        snapshot = MemorySnapshot(memories=memories[:cap_limit],
                                  constraints=constraints,
                                  episodes=episodes[:episode_limit],
                                  dropped=dropped, note=note)
        return self._fit_snapshot(snapshot, report=report, window=window)

    def _fit_snapshot(self, snapshot: MemorySnapshot, *, report: Any,
                      window: int) -> MemorySnapshot:
        """Recount the final formatted prompt, including headers and separators."""
        from .pcmm.budget import BudgetGovernor, MIN_RESPONSE_TOKENS

        ceiling = max(0, int(window * MEMORY_WINDOW_SHARE) - MIN_RESPONSE_TOKENS)
        reported = getattr(report, "budget", ceiling)
        if type(reported) is int and reported >= 0:
            ceiling = min(ceiling, reported)
        try:
            factory = getattr(self.service, "governor", None)
            governor = factory() if callable(factory) else BudgetGovernor.heuristic()
            if not isinstance(governor, BudgetGovernor):
                governor = BudgetGovernor.heuristic()
        except Exception:
            governor = BudgetGovernor.heuristic()
        omitted_rules = 0
        while not snapshot.empty:
            count = governor.count(snapshot.prompt_block())
            if count <= ceiling:
                snapshot.tokens = count
                snapshot.tokens_exact = governor.exact
                break
            # Prefer complete rules over lower-priority context.
            if snapshot.episodes:
                snapshot.episodes.pop()
            elif snapshot.memories:
                snapshot.memories.pop()
            else:
                snapshot.constraints.pop()
                omitted_rules += 1
            snapshot.dropped += 1
        if omitted_rules:
            snapshot.note = "; ".join(filter(None, (
                snapshot.note, "Не всі обмеження вмістилися в бюджет.")))
        return snapshot

    def _from_search(self, query: str, *, task: str, files: Sequence[str],
                     limit: int, max_chars: int = DEFAULT_ITEM_CHARS) -> MemorySnapshot:
        """Запасний шлях: звичайний пошук по пам'яті."""
        try:
            result = self.service.search(query, limit=max(1, int(limit)),
                                         task=task, files=list(files) or None)
        except TypeError:
            # Сервіс старого зразка без ``files`` — не вважаємо це збоєм.
            try:
                result = self.service.search(query, limit=max(1, int(limit)))
            except Exception:                        # noqa: BLE001
                LOG.info("Пошук по пам'яті не вдався", exc_info=True)
                return MemorySnapshot()
        except Exception:                            # noqa: BLE001
            LOG.info("Пошук по пам'яті не вдався", exc_info=True)
            return MemorySnapshot()

        hits: Any = []
        if isinstance(result, Mapping):
            hits = result.get("hits") or []
        elif isinstance(result, list):
            hits = result
        # A legacy search service cannot prove archive ownership. Keep only
        # knowledge here; scoped history travels through the budgeted path.
        def safe_hit(hit):
            if not isinstance(hit, Mapping):
                return False
            item = hit.get("memory") if isinstance(hit.get("memory"), Mapping) else hit
            return not _historical_archive(item.get("content", ""), item.get("source", ""))
        memories = format_memories((hit for hit in hits if safe_hit(hit)),
                                  limit=limit, max_chars=max_chars, query=query)
        return MemorySnapshot(memories=memories,
                              note="" if memories else "нічого релевантного")

    def constraints(self, *, limit: int = 8) -> list[str]:
        """Критичні обмеження проєкту (окремо від пошуку за запитом).

        Обмеження діють завжди, а не лише коли про них спитали: саме тому
        вони читаються напряму й додаються до стану розмови.
        """
        if not self.ready():
            return []
        search = getattr(self.service, "agent_search", None)
        if not callable(search):
            search = getattr(self.service, "search", None)
        if not callable(search):
            return []
        try:
            result = search("обмеження проєкту не можна порушувати",
                            limit=max(1, int(limit)), kinds=["constraint"])
        except TypeError:
            try:
                result = search("обмеження проєкту", limit=max(1, int(limit)))
            except Exception:                        # noqa: BLE001
                return []
        except Exception:                            # noqa: BLE001
            return []
        hits = result.get("hits") if isinstance(result, Mapping) else result
        # Old search adapters may ignore the kind filter. Never elevate
        # ordinary returned facts to project constraints.
        rules = []
        for hit in hits or ():
            if not isinstance(hit, Mapping):
                continue
            memory = hit.get("memory") if isinstance(hit.get("memory"), Mapping) else hit
            if memory.get("kind") != "constraint":
                continue
            content = memory.get("content")
            if isinstance(content, str) and 0 < len(content.strip()) <= 16384:
                rules.append(content)
                if len(rules) >= max(1, int(limit)):
                    break
        return rules

    # ── запис ─────────────────────────────────────────────────────────────
    def remember_fact(self, content: str, *, kind: str = "fact",
                      source: str = "", files: Sequence[str] = (),
                      task: str = "", confidence: float = SELF_CONFIDENCE) -> bool:
        """Зберегти перевірений факт. ``False`` — якщо записати не вдалось."""
        body = " ".join((content or "").split())
        if not body:
            return False
        if not self.ready():
            return False
        remember = getattr(self.service, "remember", None)
        if not callable(remember):
            return False
        try:
            outcome = remember(body, kind=kind, source=source[:200],
                     files=[str(item) for item in files][:8],
                     task=str(task or "")[:120],
                     confidence=max(0.0, min(1.0, float(confidence))))
        except TypeError:
            # Старіший сервіс без частини параметрів.
            try:
                outcome = remember(body, kind=kind, source=source[:200])
            except Exception:                        # noqa: BLE001
                LOG.info("Спогад не збережено", exc_info=True)
                return False
        except Exception:                            # noqa: BLE001
            LOG.info("Спогад не збережено", exc_info=True)
            return False
        if isinstance(outcome, Mapping):
            return bool(outcome.get("created") is True or outcome.get("duplicate") is True)
        return outcome is True

    def archive_messages(self, messages: Sequence[Mapping[str, Any]], *,
                         task: str = "") -> bool:
        """Перенести викинутий із вікна контекст у довгострокову пам'ять.

        У вікні лишається кінець розмови. Сюди йде короткий зміст того,
        що вже не вміщається: репліки людини й агента та перший рядок
        результату інструмента. Сирий дамп файлу в пам'ять не кладемо.

        ── ЧОМУ ЦЕ «ІСТОРІЯ», А НЕ «ЗНАННЯ» ──────────────────────────────
        Запис має тип ``task`` і починається з :data:`ARCHIVE_PREFIX`. Це
        навмисно: такий текст повертається пошуком («що ми вирішили тоді?»),
        але НЕ підкладається в промпт кожного запиту — інакше він витісняв
        би правила й факти (див. ``pcmm.service.PROMPT_KINDS``).

        ── ПЕРЕНЕСЕННЯ КОЖНОГО ХОДУ (21.11.2026) ──────────────────────────
        Коли працює режим «свіжий контекст», ця функція викликається після
        КОЖНОГО запиту. Тоді писати повний дамп щоразу — марнотратство й
        шум. Тому тут є два рівні:

        * **бесіда** — репліки людини й агента (коротко, без дампів файлів);
        * **результати інструментів** — лише перший рядок кожного, і лише
          якщо він справді щось каже (а не «0 байт»).
        """
        return self._archive(messages, task=task,
                             source="контекст: вивільнено з вікна", confidence=0.45)

    def archive_turn(self, messages: Sequence[Mapping[str, Any]], *,
                     task: str = "") -> bool:
        """Same bounded, complete-block summary policy for completed turns."""
        return self._archive(messages, task=task,
                             source="контекст: хід завершено", confidence=0.5)

    def _archive(self, messages, *, task, source, confidence):
        chunks = archive_chunks(messages)
        if not chunks or not self.ready():
            return False
        items = [" ".join((ARCHIVE_PREFIX + ". " + chunk).split()) for chunk in chunks]
        batch = getattr(self.service, "archive_many", None)
        if callable(batch):
            try:
                outcomes = batch(items, task=str(task or "")[:120],
                                 source=source, confidence=confidence)
            except Exception:
                LOG.info("Archive batch not committed", exc_info=True)
                return False
            # Never discard context on a partial, ambiguous or missing receipt.
            return (isinstance(outcomes, list) and len(outcomes) == len(items)
                    and all(isinstance(item, Mapping) and
                            (item.get("created") is True or item.get("duplicate") is True)
                            for item in outcomes))
        acknowledgements = [
            self.remember_fact(body, kind="task", source=source,
                               task=task, confidence=confidence) for body in items]
        return all(acknowledgements)

    def record_turn(self, *, task: str, action: str, status: str = "ok",
                    detail: str = "", files: Sequence[str] = (),
                    tools: Sequence[str] = ()) -> bool:
        """Записати хід у історію задач (для ``memory_task_history``)."""
        if not self.ready():
            return False
        record = getattr(self.service, "record_task", None)
        if not callable(record):
            return False
        try:
            record(task, action, status=status, detail=detail[:400],
                   files=[str(item) for item in files][:8],
                   tools=[str(item) for item in tools][:8])
        except Exception:                            # noqa: BLE001
            LOG.info("Хід не записано в історію пам'яті", exc_info=True)
            return False
        return True

    def apply_to_state(self, snapshot: MemorySnapshot,
                       state: Any = None) -> int:
        """Додати обмеження з пам'яті у стан розмови.

        Повертає кількість нових обмежень. Обмеження не дублюються: у
        стані вони зберігаються списком і діють до кінця завдання.
        """
        if state is None or snapshot.empty:
            return 0
        existing = list(getattr(state, "constraints", ()) or ())
        added = 0
        for item in snapshot.constraints:
            line = f"з пам'яті: {item}"
            if line not in existing:
                existing.append(line)
                added += 1
        try:
            state.constraints = existing
        except Exception:                            # noqa: BLE001
            return 0
        return added
