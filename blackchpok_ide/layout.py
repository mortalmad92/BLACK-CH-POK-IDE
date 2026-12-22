# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-06 bounded layout restoration and exclusive temporary publication.
"""Збережувана розкладка панелей: позиції сашів і видимість.

Користувач може рухати межі панелей і ховати їх — програма запам'ятовує це
між запусками. Модуль не тягне tkinter: він лише зберігає й віддає числа,
а вікно застосовує їх до ``PanedWindow``.
"""

from __future__ import annotations

import json
import logging
import os
import tempfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from .config import app_data_dir
from . import point_edit

LOG = logging.getLogger("blackchpok.layout")
MAX_LAYOUT_BYTES = 1024 * 1024

#: Ключі панелей, які запам'ятовуємо.
KEYS: tuple[str, ...] = (
    "sidebar",       # ширина лівої колонки (список чатів)
    "sidebar_width",  # ширина лівої панелі після перетягування мишею
    "main_v",        # висота редактора над нижньою панеллю
    "main_h",        # ширина центральної колонки
    "chat_split",    # ширина розмови всередині правої колонки
    "chat_row",      # висота розмови над полем вводу
    "context_width",  # ширина колонки контексту
    "studio_width",   # embedded Live Studio width
    "preview_width",  # ширина колонки живого прев'ю (вбудований браузер)
    "composer_height",  # висота композера
    "bottom_height",    # висота нижньої панелі
    "window_size",      # розмір вікна "1560x940" після ручного розтягування
)


def layout_path() -> Path:
    return app_data_dir() / "layout.json"


@dataclass
class Layout:
    """Числа розкладки (у пікселях)."""

    values: dict[str, int] = field(default_factory=dict)
    visible: dict[str, bool] = field(default_factory=dict)
    text: dict[str, str] = field(default_factory=dict)

    def get_text(self, key: str, default: str = "") -> str:
        return self.text.get(key, default)

    def set_text(self, key: str, value: str) -> None:
        self.text[key] = str(value)

    # ── числа ──────────────────────────────────────────────────────────────
    def get(self, key: str, default: int = 0) -> int:
        try:
            return max(0, int(self.values.get(key, default)))
        except (TypeError, ValueError, OverflowError):
            return default

    def set(self, key: str, value: Any) -> None:
        try:
            number = int(value)
        except (TypeError, ValueError, OverflowError):
            return
        # 0 для sidebar_width — це теж осмислене «згорнуто», але ширина
        # панелі завжди > 0; зберігаємо лише додатні значення.
        if number > 0:
            self.values[key] = number

    def is_visible(self, key: str, default: bool = True) -> bool:
        return bool(self.visible.get(key, default))

    def set_visible(self, key: str, value: bool) -> None:
        self.visible[key] = bool(value)

    # ── серіалізація ───────────────────────────────────────────────────────
    def to_dict(self) -> dict[str, Any]:
        return {"values": dict(self.values), "visible": dict(self.visible),
                "text": dict(self.text)}

    @classmethod
    def from_dict(cls, data: Any) -> "Layout":
        if not isinstance(data, dict):
            return cls()
        values = data.get("values")
        visible = data.get("visible")
        clean_values: dict[str, int] = {}
        if isinstance(values, dict):
            for key, value in values.items():
                try:
                    number = int(value)
                except (TypeError, ValueError, OverflowError):
                    continue
                if number > 0:
                    clean_values[str(key)] = number
        clean_visible: dict[str, bool] = {}
        if isinstance(visible, dict):
            for key, value in visible.items():
                if type(value) is bool:
                    clean_visible[str(key)] = value
                elif type(value) is int and value in (0, 1):
                    clean_visible[str(key)] = bool(value)
                elif isinstance(value, str) and value.strip().lower() in ("true", "false", "0", "1"):
                    clean_visible[str(key)] = value.strip().lower() in ("true", "1")
        raw_text = data.get("text")
        clean_text = ({str(k): v for k, v in raw_text.items() if isinstance(v, str)}
                      if isinstance(raw_text, dict) else {})
        # Accept the legacy geometry string if it was written by older builds.
        if isinstance(values, dict) and isinstance(values.get("window_size"), str):
            clean_text.setdefault("window_size", values["window_size"])
        return cls(values=clean_values, visible=clean_visible, text=clean_text)


def load(path: Path | None = None) -> Layout:
    """Прочитати збережену розкладку (порожня, якщо файла немає).

    ``path`` приймає й рядок: його передають тести й палітра команд, а
    ``target.read_text()`` на рядку падає ``AttributeError``, і розкладка
    мовчки «не знаходилась» (перевірено ``tools/probe_module_str_args.py``).
    """
    target = Path(path) if path else layout_path()
    try:
        from .skill_security import read_bounded_bytes
        data = json.loads(read_bounded_bytes(target, target.parent,
                                           limit=MAX_LAYOUT_BYTES).decode("utf-8"))
    except (OSError, ValueError, RecursionError):
        return Layout()
    return Layout.from_dict(data)


def save(layout: Layout, path: Path | None = None) -> None:
    """Записати розкладку (тихо, без падіння на помилках диска)."""
    target = Path(path) if path else layout_path()
    temporary = None
    try:
        raw = json.dumps(layout.to_dict(), ensure_ascii=False, indent=2,
                         allow_nan=False).encode("utf-8")
        if len(raw)>MAX_LAYOUT_BYTES:
            raise ValueError("Layout exceeds size limit")
        target.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(dir=target.parent, prefix=".layout-",
                                         delete=False) as stream:
            temporary = Path(stream.name)
            stream.write(raw)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary,target)
    except (OSError, ValueError, TypeError) as exc:
        LOG.warning("Не вдалось зберегти розкладку: %s", type(exc).__name__)
    finally:
        if temporary is not None:
            try:
                temporary.unlink(missing_ok=True)
            except OSError:
                LOG.warning("Layout temporary cleanup failed")


def safe_geometry(raw: str, screen_w: int, screen_h: int,
                  min_w: int = 1, min_h: int = 1) -> str:
    """Restore normal geometry, clamped to a reachable primary screen."""
    import re
    match = re.fullmatch(r"(\d{1,9})x(\d{1,9})([+-]\d{1,9})([+-]\d{1,9})", str(raw or ""))
    if not match:
        return ""
    width, height, x, y = map(int, match.groups())
    if screen_w <= 0 or screen_h <= 0 or width <= 0 or height <= 0:
        return ""
    width = min(screen_w, max(min_w, width))
    height = min(max(1, screen_h - 40), max(min_h, height))
    x = max(0, min(x, screen_w - width))
    y = max(0, min(y, screen_h - height - 40))
    return f"{width}x{height}+{x}+{y}"


def clamp(value: int, low: int, high: int) -> int:
    local_formulas = point_edit.local_formulas
    if (local_formulas and type(value) is type(low) is type(high) is int
            and -2**63 <= value < 2**63 and -2**63 <= low < 2**63 and -2**63 <= high < 2**63):
        return local_formulas[0](value, low, high)
    return _python_clamp(value, low, high)


def _python_clamp(value: int, low: int, high: int) -> int:
    """Обмежити число розумними межами."""
    if high < low:
        high = low
    return max(low, min(int(value), high))


def sash_pos(fraction: float, total: int) -> int:
    """Перевести частку (0..1) у позицію саша для заданої довжини."""
    if total <= 0:
        return 0
    margin = min(60,total//2)
    return clamp(int(total * max(0.0, min(1.0, fraction))), margin, total-margin)


def fraction_of(position: int, total: int) -> float:
    """Зворотне: позиція саша → частка (для збереження відносних величин)."""
    if total <= 0:
        return 0.0
    return max(0.0, min(1.0, position / total))


__all__ = [
    "KEYS",
    "Layout",
    "clamp",
    "fraction_of",
    "layout_path",
    "load",
    "sash_pos",
    "save",
]
