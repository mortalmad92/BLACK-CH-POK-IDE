# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-04/05 QA-01 context count degradation, stale counts and final token budget.
# Pass 115: honest default counter and exact-text context deduplication.
# Remaining: model-specific estimates and critical constraint policy acceptance.
"""Бюджет контексту: реальні токени моделі, а не «символи на токен».

Завдання модуля — зібрати з кандидатів (спогади, файли, результати
інструментів) такий блок, який:

1. влізе у вікно моделі з запасом на відповідь;
2. не містить дублів;
3. зберігає КРИТИЧНІ обмеження (їх не можна викидати ніколи);
4. має максимальну цінність на токен;
5. може пояснити, чому кожен фрагмент увійшов.

Підрахунок токенів — через :class:`~blackchpok_ide.native.tokenizer.Tokenizer`
завантаженої моделі. Якщо токенайзера немає, модуль ЧЕСНО повертає
``exact=False`` у звіті, а не вдає точність.
"""

from __future__ import annotations

import logging
from dataclasses import dataclass, field, replace
from typing import Any, Callable, Sequence

LOG = logging.getLogger("blackchpok.pcmm.budget")

#: Скільки вікна лишаємо під відповідь моделі (частка).
RESPONSE_SHARE = 0.30
#: Мінімальний запас під відповідь (токенів).
MIN_RESPONSE_TOKENS = 256
#: Частка бюджету, яку дозволено віддати «критичним» фрагментам.
CRITICAL_SHARE = 0.5

#: Скільки днів помилка лишається «свіжим сигналом» для промпту.
#:
#: Навіщо. У живій базі 75 спогадів типу ``error`` («Збій інструмента:
#: python_check: Файл не знайдено…»). Усі вони колись були правдою, але
#: тепер це ІСТОРІЯ, а не знання: на запит «як запускати тести» вони
#: витісняли справжнє правило проєкту («pytest не встановлено, запускай
#: unittest»), бо збігалися за словами. Свіжі помилки (минулий тиждень)
#: лишаються — саме вони допомагають не наступити на ті самі граблі.
ERROR_FRESH_DAYS = 7.0


@dataclass
class ContextPiece:
    """Один фрагмент, який претендує на місце в контексті."""

    text: str
    label: str = ""
    score: float = 0.0
    kind: str = "memory"
    critical: bool = False
    tokens: int = 0
    reason: str = ""
    payload: dict[str, Any] = field(default_factory=dict)

    def to_dict(self) -> dict[str, Any]:
        return {
            "label": self.label,
            "kind": self.kind,
            "score": round(self.score, 4),
            "tokens": self.tokens,
            "critical": self.critical,
            "reason": self.reason,
        }


@dataclass
class BudgetReport:
    """Що саме увійшло в контекст і скільки це коштувало."""

    pieces: list[ContextPiece] = field(default_factory=list)
    dropped: list[ContextPiece] = field(default_factory=list)
    budget: int = 0
    used: int = 0
    exact: bool = True
    note: str = ""

    @property
    def text(self) -> str:
        return "\n\n".join(piece.text for piece in self.pieces if piece.text)

    @property
    def free(self) -> int:
        return max(0, self.budget - self.used)

    def explain(self) -> list[str]:
        """Пояснення включення/виключення — для інтерфейсу й журналу."""
        lines = []
        for piece in self.pieces:
            lines.append(f"+ [{piece.label}] {piece.tokens} ток · {piece.reason}")
        for piece in self.dropped:
            lines.append(f"- [{piece.label}] {piece.tokens} ток · не влізло")
        return lines

    def to_dict(self) -> dict[str, Any]:
        return {
            "budget": self.budget,
            "used": self.used,
            "free": self.free,
            "exact": self.exact,
            "note": self.note,
            "included": [piece.to_dict() for piece in self.pieces],
            "dropped": [piece.to_dict() for piece in self.dropped],
        }


class BudgetGovernor:
    """Збирає контекст під бюджет вікна моделі."""

    def __init__(self, counter: Callable[[str], int] | None = None, *,
                 exact: bool = True) -> None:
        self._counter = counter
        self.exact = bool(exact and counter is not None)

    @classmethod
    def for_tokenizer(cls, tokenizer: Any) -> "BudgetGovernor":
        """Губернатор на реальному токенайзері моделі."""
        return cls(counter=lambda text: tokenizer.count(text, add_special=False),
                   exact=True)

    @classmethod
    def heuristic(cls) -> "BudgetGovernor":
        """Запасний варіант: оцінка. Позначається як НЕточна."""
        def counter(text: str) -> int:
            cyrillic = sum(1 for char in text if "\u0400" <= char <= "\u04FF")
            share = cyrillic / len(text) if text else 0.0
            per_token = 1.7 if share > 0.5 else 3.6
            return max(1, int(len(text) / per_token))

        return cls(counter=counter, exact=False)

    def count(self, text: str) -> int:
        if not text:
            return 0
        if self._counter is None:
            return BudgetGovernor.heuristic().count(text)
        try:
            value = self._counter(text)
            if type(value) is not int or value < 0 or (text.strip() and value == 0):
                raise ValueError("Invalid token count")
            return value
        except Exception:
            self.exact = False
            self._counter = BudgetGovernor.heuristic()._counter
            return self.count(text)

    # ── основний відбір ───────────────────────────────────────────────────
    def fit(self, pieces: Sequence[ContextPiece], *, window: int,
            reserve_tokens: int = 0, max_share: float = 0.7) -> BudgetReport:
        """Обрати фрагменти, що влізають у ``window``.

        Порядок: спершу критичні (обмеження, помилки), далі — за
        співвідношенням «цінність / токен». Дублі відкидаються.
        """
        window = max(0, int(window))
        reserve = max(MIN_RESPONSE_TOKENS, reserve_tokens)
        budget = max(0, int(window * max(0.0, min(1.0, max_share))) - reserve)
        report = BudgetReport(budget=budget, exact=self.exact)
        if budget <= 0:
            report.note = "Бюджету немає: вікно надто мале."
            report.dropped = list(pieces)
            return report

        seen: set[str] = set()
        prepared: list[ContextPiece] = []
        for piece in sorted(pieces, key=lambda item: (not item.critical, -item.score)):
            text = (piece.text or "").strip()
            if not text:
                continue
            # Case and whitespace may be meaningful in source code, file
            # names, shell commands and project constraints.
            if piece.text in seen:
                continue
            seen.add(piece.text)
            prepared.append(replace(piece, tokens=self.count(piece.text)))
        if report.exact and not self.exact:
            # Do not mix exact and heuristic counts within the same report.
            return self.fit(pieces, window=window, reserve_tokens=reserve_tokens, max_share=max_share)

        prepared.sort(key=lambda item: (not item.critical, -item.score))
        critical_limit = int(budget * CRITICAL_SHARE)
        used = 0
        for piece in prepared:
            if piece.critical and used + piece.tokens <= max(critical_limit, budget):
                report.pieces.append(piece)
                used += piece.tokens
        # Решта — за співвідношенням цінність/токен.
        rest = [piece for piece in prepared if piece not in report.pieces]
        rest.sort(key=lambda item: (item.score / max(1, item.tokens)), reverse=True)
        for piece in rest:
            if used + piece.tokens <= budget:
                report.pieces.append(piece)
                used += piece.tokens
            else:
                report.dropped.append(piece)
        # Include separators and tokenization at fragment boundaries.
        while report.pieces:
            actual = self.count(report.text)
            if report.exact and not self.exact:
                return self.fit(pieces, window=window, reserve_tokens=reserve_tokens, max_share=max_share)
            if actual <= budget:
                report.used = actual
                break
            index = next((i for i in range(len(report.pieces) - 1, -1, -1)
                          if not report.pieces[i].critical), len(report.pieces) - 1)
            report.dropped.append(report.pieces.pop(index))
        report.exact = self.exact
        if any(piece.critical for piece in report.dropped):
            report.note = "Не всі критичні фрагменти вмістилися в бюджет."
        return report

    # ── готові блоки ──────────────────────────────────────────────────────
    @staticmethod
    def memory_piece(memory: Any, *, score: float, reason: str,
                     query: str = "", max_chars: int = 0) -> ContextPiece:
        """Фрагмент контексту зі спогаду PCMM."""
        from .models import Memory

        if isinstance(memory, Memory):
            label = f"{memory.kind}:{memory.id[-6:]}"
            source = f" ({memory.provenance or memory.source})" if (
                memory.provenance or memory.source) else ""
            if memory.source == "dream-web":
                from datetime import datetime, timezone
                checked = datetime.fromtimestamp(memory.updated_at, timezone.utc).isoformat()
                source += f" (last checked {checked}; verify current facts)"
            critical = memory.kind in {"constraint", "preference"}
            payload = memory.to_dict()
            body = memory.content
            if max_chars > 0 and not critical:
                from ..memory_bridge import focused_text
                body = focused_text(body, query, max_chars)
                payload["excerpt"] = body
            text = f"[{memory.kind}]{source} {body}"
            return ContextPiece(text=text, label=label, score=score,
                                kind="memory", critical=critical, reason=reason,
                                payload=payload)
        raise TypeError("Очікується Memory")

    @staticmethod
    def text_piece(text: str, *, label: str, score: float = 0.5,
                   kind: str = "text", critical: bool = False,
                   reason: str = "") -> ContextPiece:
        return ContextPiece(text=text, label=label, score=score, kind=kind,
                            critical=critical, reason=reason)


def trim_to_tokens(text: str, governor: BudgetGovernor, limit: int) -> str:
    """Обрізати текст до ``limit`` токенів, не рвучи посеред слова."""
    if limit <= 0:
        return ""
    if governor.count(text) <= limit:
        return text
    # Двійковий пошук по довжині: символи не лінійні щодо токенів.
    low, high = 0, len(text)
    best = ""
    while low <= high:
        middle = (low + high) // 2
        candidate = text[:middle]
        if governor.count(candidate) <= limit:
            best = candidate
            low = middle + 1
        else:
            high = middle - 1
    if not best:
        return ""
    cut = best.rstrip()
    # Дотягуємо до межі слова/рядка, щоб не обривати ім'я навпіл.
    for separator in ("\n", " "):
        position = cut.rfind(separator)
        if position > len(cut) * 0.7:
            cut = cut[:position]
            break
    while cut and governor.count(cut + "…") > limit:
        cut = cut[:-1].rstrip()
    return cut + "…" if cut else ""


__all__ = [
    "BudgetGovernor",
    "BudgetReport",
    "CRITICAL_SHARE",
    "ContextPiece",
    "MIN_RESPONSE_TOKENS",
    "RESPONSE_SHARE",
    "trim_to_tokens",
]
