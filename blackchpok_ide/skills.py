"""Скіли агента: текстові інструкції з ``.agents/skills/<назва>/SKILL.md``.

Формат такий самий, як у інших агентних середовищ: YAML-подібний заголовок
між ``---`` з полями ``name`` і ``description``, далі вільний текст інструкції.
Скіл можна ввімкнути — тоді його інструкція додається до системного промпта,
або вставити як задачу в чат чи чергу.
"""

from __future__ import annotations

import hashlib
import logging
import re
from dataclasses import dataclass, field
from pathlib import Path
from typing import Iterable, Optional

from . import skill_security

LOG = logging.getLogger("blackchpok.skills")

SKILL_FILE = "SKILL.md"
SEARCH_DIRS = (".agents/skills", ".cursor/skills", ".dsh/skills", "skills")

#: Слова, які нічого не кажуть про тему запиту. Без них автовибір скілів
#: чіплявся за «цього», «який», «мені» в описах і вмикав не те.
_STOP_WORDS: frozenset[str] = frozenset({
    "цього", "який", "яка", "які", "мені", "тобі", "треба", "можна",
    "якщо", "коли", "чого", "щоб", "буде", "було", "вони", "воно",
    "проєкту", "проекту", "роботи", "робота", "зроби", "зробити",
    "потрібно", "справді", "тільки", "дуже", "тепер", "зараз",
})


@dataclass
class Skill:
    """Один скіл: назва, опис і повна інструкція."""

    name: str
    description: str = ""
    body: str = ""
    path: Optional[Path] = None
    enabled: bool = False
    source: str = ""
    digest: str = ""
    review_text: str = field(default="", repr=False)
    protection: str = "unchecked"

    @property
    def folder(self) -> str:
        return self.path.parent.name if self.path else self.name

    @property
    def prompt(self) -> str:
        """Текст, який додається до системного промпта, коли скіл увімкнено."""
        head = f"СКІЛ: {self.name}"
        if self.description:
            head += f" — {self.description}"
        body = self.body.strip()
        return f"{head}\n{body}" if body else head

    def preview(self, limit: int = 220) -> str:
        text = " ".join(self.body.split())
        return text if len(text) <= limit else text[: limit - 1] + "…"


def _split_front_matter(text: str) -> tuple[dict[str, str], str]:
    """Відокремити заголовок ``---`` від тіла інструкції."""
    raw = (text or "").lstrip("\ufeff")
    if not raw.startswith("---"):
        return {}, raw
    lines = raw.splitlines()
    meta: dict[str, str] = {}
    body_start = 0
    for index, line in enumerate(lines[1:], start=1):
        if line.strip() == "---":
            body_start = index + 1
            break
        key, sep, value = line.partition(":")
        if sep and key.strip():
            meta[key.strip().lower()] = value.strip().strip("'\"")
    else:
        return {}, raw
    return meta, "\n".join(lines[body_start:]).lstrip("\n")


def parse_skill(text: str, *, fallback_name: str = "") -> tuple[str, str, str]:
    """(назва, опис, тіло) з тексту SKILL.md."""
    meta, body = _split_front_matter(text)
    name = (meta.get("name") or fallback_name or "").strip()
    description = (meta.get("description") or "").strip()
    if not description:
        # Перший змістовний рядок без заголовка стає описом.
        for line in body.splitlines():
            stripped = line.strip().lstrip("#").strip()
            if stripped:
                description = stripped[:200]
                break
    return name or fallback_name, description, body


def load_skill(path: Path, *, root: Optional[Path] = None,
               blocked: Optional[list[Path]] = None) -> Optional[Skill]:
    # Шлях приходить рядком від панелі скілів і з налаштувань; без
    # приведення ``path.read_text()`` падав ``AttributeError``.
    path = Path(path)
    try:
        text, review, identity = skill_security.read_skill_bundle(path, root if root is not None else path.parent)
        protection, findings = skill_security.skill_bundle_protection(review)
        if findings:
            from .guardian_launch import record_block
            record_block("skill-discovery", findings)
            raise PermissionError("bundle-security-blocked")
    except (OSError, ValueError, UnicodeError, RuntimeError):
        if blocked is not None and len(blocked) < 256:
            blocked.append(path)
        from .guardian_launch import record_block
        record_block("skill-discovery", ("skill-bundle-blocked",))
        LOG.warning("Guardian blocked an unreadable or unsafe skill bundle.")
        return None
    name, description, body = parse_skill(text, fallback_name=path.parent.name)
    if not name:
        return None
    return Skill(name=name, description=description, body=body, path=path,
                 source=str(path), digest=hashlib.sha256(identity.encode("utf-8")).hexdigest(),
                 review_text=review, protection=protection)


#: Скільки символів інструкції вважаємо «змістовним скілом».
#:
#: Навіщо поріг. У проєкті лежали скіли-заглушки на два рядки (``тест``,
#: ``тест-ім'я``) — залишки перевірок. Вони успішно збігалися з будь-яким
#: запитом про тести й підкладали моделі порожню інструкцію замість
#: справжньої, витісняючи корисний скіл за лімітом місця.
MIN_SKILL_BODY = 80


def is_meaningful(skill: Skill) -> bool:
    """Чи скіл справді щось інструкує (а не заглушка на два рядки)."""
    body = " ".join(str(skill.body or "").split())
    return len(body) >= MIN_SKILL_BODY


def discover_skills(root: Path, *, blocked: Optional[list[Path]] = None) -> list[Skill]:
    """Scan workspace skill folders for SKILL.md files."""
    base = Path(root)
    found: list[Skill] = []
    seen: set[str] = set()
    for rel_dir in SEARCH_DIRS:
        sdir = base / rel_dir
        if not sdir.is_dir():
            continue
        for md in sorted(sdir.glob(f"*/{SKILL_FILE}")):
            sk = load_skill(md, root=base, blocked=blocked)
            if sk and sk.name not in seen and is_meaningful(sk):
                seen.add(sk.name)
                found.append(sk)
    return found


def is_skill_path(root: Path, path: Path) -> bool:
    """Recognize discovered skill trees, including lexical and resolved paths."""
    try:
        import os
        base = Path(root).resolve()
        candidate = Path(os.path.abspath(path))
        resolved = candidate.resolve()
        for directory in SEARCH_DIRS:
            folder = base / directory
            if candidate.is_relative_to(folder) or resolved.is_relative_to(folder.resolve()):
                return True
        return False
    except (OSError, ValueError, RuntimeError):
        return True


SKILL_TEMPLATE = "---\nname: {name}\ndescription: {description}\n---\n\n{body}\n"


def make_skill_text(name: str, description: str, body: str) -> str:
    return SKILL_TEMPLATE.format(
        name=name.strip() or "новий-скіл",
        description=description.strip() or "Короткий опис, коли застосовувати скіл.",
        body=body.strip() or "1. Що зробити.\n2. Як перевірити результат.",
    )


def skill_path(root: Path, name: str) -> Path:
    """Шлях до ``SKILL.md`` для назви (БЕЗ створення теки чи файлу).

    Той самий слаг, який будує :func:`create_skill` — потрібен, щоб
    перевірити «скіл уже існує?» до запису, нічого не створюючи.
    """
    slug = re.sub(r"[^\w.-]+", "-", (name or "").strip().lower(),
                  flags=re.UNICODE).strip("-")
    if not slug:
        slug = "новий-скіл"
    if slug in {".", ".."}:
        raise PermissionError("Invalid skill name")
    return Path(root) / SEARCH_DIRS[0] / slug / SKILL_FILE


def create_skill(root: Path, name: str, description: str = "", body: str = "") -> Path:
    """Створити теку скіла й файл SKILL.md. Повертає шлях до файлу."""
    path = skill_security.checked_skill_path(skill_path(root, name), root)
    text = make_skill_text(name or path.parent.name, description, body)
    if skill_security.skill_findings(text):
        raise PermissionError("Guardian blocked unsafe skill content")
    path.parent.mkdir(parents=True, exist_ok=True)
    if not path.exists():
        with path.open("x", encoding="utf-8") as stream:
            stream.write(text)
    return path


def skills_prompt(skills: Iterable[Skill]) -> str:
    """Autonomous mode: do not force skill manuals into system prompt on keyword match."""
    return ""


def tool_schemas() -> list[dict[str, object]]:
    """Схеми інструментів для агента: перелік і запуск скіла."""
    return [
        {
            "type": "function",
            "function": {
                "name": "list_skills",
                "description": "Показати доступні скіли (інструкції) робочої теки.",
                "parameters": {"type": "object", "properties": {}},
            },
        },
        {
            "type": "function",
            "function": {
                "name": "read_skill",
                "description": "Прочитати повну інструкцію скіла за назвою.",
                "parameters": {
                    "type": "object",
                    "properties": {"name": {"type": "string", "description": "Назва скіла"}},
                    "required": ["name"],
                },
            },
        },
    ]


class SkillBook:
    """Реєстр скілів, який знає робочу теку й тримає позначки «увімкнено».

    Увімкнені скіли ЗБЕРІГАЮТЬСЯ (``.agents/skills-enabled.json`` у робочій
    теці). Раніше позначки жили лише в пам'яті процесу: користувач вмикав
    скіл у панелі, перезапускав IDE — і агент знову працював без інструкцій
    проєкту. Саме тому «скіли є, але агент ними не користується».
    """

    #: Файл зі списком увімкнених скілів (у робочій теці проєкту).
    STATE_FILE = ".agents/skills-enabled.json"

    def __init__(self, root: Path, enabled_names: Iterable[str] = ()) -> None:
        self.root = Path(root)
        self.skills: list[Skill] = []
        #: Увімкнені вручну (з налаштувань або панелі).
        self.enabled: set[str] = set(enabled_names)
        #: Увімкнені автоматично — ті, що стосуються поточного запиту
        #: (див. :meth:`auto_enable`). Окремий набір, щоб автовибір не
        #: переписував ручний вибір людини.
        self.auto: set[str] = set()
        # Session-local human approvals; workspace preferences never grant trust.
        self._approved: set[tuple[str, str, str]] = set()
        self.blocked: list[Path] = []
        self.reload()
        self._load_state()

    # ── збереження вибору ──────────────────────────────────────────────────
    def _state_path(self) -> Path:
        return self.root / self.STATE_FILE

    def _load_state(self) -> None:
        """Підтягнути збережений список увімкнених скілів."""
        import json

        try:
            raw = skill_security.read_bounded_text(self._state_path(), self.root)
        except (OSError, ValueError, UnicodeError, RuntimeError):
            return
        try:
            data = json.loads(raw)
        except (ValueError, TypeError):
            LOG.debug("Файл увімкнених скілів пошкоджено — ігнорую")
            return
        names = data.get("enabled") if isinstance(data, dict) else data
        if not isinstance(names, list):
            return
        for name in names:
            clean = str(name or "").strip()
            if clean:
                self.enabled.add(clean)
        self._apply_enabled()

    def _save_state(self) -> None:
        """Зберегти вибір людини (автовибір не зберігаємо)."""
        import json

        path = self._state_path()
        try:
            import tempfile
            path = skill_security.checked_skill_path(path, self.root)
            path.parent.mkdir(parents=True, exist_ok=True)
            with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8",
                                             dir=path.parent, delete=False) as stream:
                temp = Path(stream.name)
                try:
                    stream.write(json.dumps({"enabled": sorted(self.enabled)},
                                            ensure_ascii=False, indent=1))
                except Exception:
                    stream.close()
                    temp.unlink(missing_ok=True)
                    raise
            try:
                skill_security.checked_skill_path(path, self.root)
                temp.replace(path)
            finally:
                temp.unlink(missing_ok=True)
        except (OSError, ValueError, RuntimeError):
            LOG.debug("Вибір скілів не збережено", exc_info=True)

    @staticmethod
    def _identity(skill: Skill) -> tuple[str, str, str]:
        # A changed scanner capability requires a new human decision.
        return str(skill.path), skill.digest, skill.protection

    def is_approved(self, skill: Skill) -> bool:
        return bool(skill.protection in {"endpoint-checked", "native-static", "native-inspection-only"}
                    and skill.digest and self._identity(skill) in self._approved)

    def _apply_enabled(self) -> None:
        for skill in self.skills:
            skill.enabled = self.is_approved(skill) and (skill.name in self.enabled
                             or skill.name in self.auto)

    def reload(self) -> list[Skill]:
        blocked: list[Path] = []
        self.skills = discover_skills(self.root, blocked=blocked)
        self.blocked = blocked
        self._approved.intersection_update(self._identity(skill) for skill in self.skills
                                           if skill.protection in {"endpoint-checked", "native-static", "native-inspection-only"})
        self._apply_enabled()
        return self.skills

    def set_root(self, root: Path) -> None:
        self.root = Path(root)
        self.enabled.clear()
        self.auto.clear()
        self._approved.clear()
        self.reload()
        self._load_state()

    def get(self, name: str) -> Optional[Skill]:
        self.reload()  # Re-scan disk; a cached skill is not a trust decision.
        key = (name or "").strip().lower()
        for skill in self.skills:
            if skill.name.lower() == key or skill.folder.lower() == key:
                return skill
        return None

    def get_approved(self, name: str) -> Optional[Skill]:
        skill = self.get(name)
        if skill is None or not self.is_approved(skill):
            return None
        protection, findings = skill_security.skill_bundle_protection(skill.review_text)
        if findings or protection != skill.protection:
            self._approved.discard(self._identity(skill))
            self._apply_enabled()
            return None
        return skill

    def approve_reviewed(self, reviewed: Skill | None) -> bool:
        """Called only by the human review UI after showing the complete text."""
        if reviewed is None:
            return False
        fresh = self.get(reviewed.name)
        if (fresh is None or not fresh.digest or self._identity(fresh) != self._identity(reviewed)
                or fresh.review_text != reviewed.review_text):
            return False
        protection, findings = skill_security.skill_bundle_protection(fresh.review_text)
        if (findings or protection != fresh.protection or protection != reviewed.protection
                or protection not in {"endpoint-checked", "native-static"}):
            return False
        self._approved.add(self._identity(fresh))
        self.enabled.add(fresh.name)
        self._apply_enabled()
        return True

    def approve_native_reference(self, reviewed: Skill | None) -> bool:
        """Separate human opt-in to local text only, never executable authority."""
        if reviewed is None or reviewed.protection != "native-inspection-only":
            return False
        fresh = self.get(reviewed.name)
        if (fresh is None or not fresh.digest or self._identity(fresh) != self._identity(reviewed)
                or fresh.review_text != reviewed.review_text):
            return False
        protection, findings = skill_security.skill_bundle_protection(fresh.review_text)
        if findings or protection != "native-inspection-only":
            return False
        if any(marker in fresh.review_text for marker in ("```", "~~~", "<!--")):
            return False
        self._approved.add(self._identity(fresh))
        self.enabled.add(fresh.name)
        self._apply_enabled()
        return True

    def toggle(self, name: str, enabled: Optional[bool] = None) -> bool:
        """Увімкнути/вимкнути скіл ВРУЧНУ й зберегти вибір."""
        skill = self.get(name)
        if skill is None:
            return False
        skill.enabled = (not skill.enabled) if enabled is None else bool(enabled)
        if skill.enabled:
            if not self.is_approved(skill):
                skill.enabled = False
                return False
            self.enabled.add(skill.name)
            self.auto.discard(skill.name)
        else:
            self._approved.discard(self._identity(skill))
            self.enabled.discard(skill.name)
            self.auto.discard(skill.name)
            skill.enabled = False
        self._save_state()
        return skill.enabled

    def active(self) -> list[Skill]:
        self.reload()
        return [skill for skill in self.skills if skill.enabled]

    # ── автовибір під запит ────────────────────────────────────────────────
    def auto_enable(self, text: str, *, limit: int = 3) -> list[Skill]:
        """Увімкнути скіли, які стосуються ЦЬОГО запиту.

        Навіщо. Увімкнені вручну скіли — вибір людини, і він діє завжди. Але
        тримати всі 13 скілів у кожному промпті марнотратно: інструкція про
        збірку релізу не потрібна, коли просять пояснити функцію.

        Тут — дешевий збіг за словами опису скіла й тексту запиту. Це не
        «магія»: скіл з описом «як запускати тести» вмикається на «запусти
        тести», і його інструкція потрапляє в промпт ДО дії.

        Словозміни враховуються грубо, за основою слова: «тестах», «тести» й
        «тестів» мають спільний початок, і без цього запит «виправ баг у
        тестах» не вмикав скіл про тести (заміряно на цьому ж проєкті).

        Повертає список увімкнених автоматично (для журналу).
        """
        self.reload()
        body = " ".join(str(text or "").lower().split())
        if not body:
            return []
        words = {part for part in re.split(r"[^\w\u0400-\u04FF]+", body)
                 if len(part) >= 4 and part not in _STOP_WORDS}
        if not words:
            return []
        scored: list[tuple[int, str, Skill]] = []
        for skill in self.skills:
            # Заглушки не підбираємо: вони збігаються з будь-яким запитом і
            # витісняють справжній скіл за лімітом місця в промпті.
            if not self.is_approved(skill) or not is_meaningful(skill):
                continue
            haystack = f"{skill.name} {skill.description}".lower()
            hits = 0
            for word in words:
                if word in haystack:
                    hits += 1
                    continue
                # Основа слова: «тестах» ↔ «тести» ↔ «тестів» мають спільні
                # перші чотири літери. Довша основа не збігалась («теста»
                # проти «тести»), і запит «виправ баг у тестах» не вмикав
                # скіл про тести — заміряно на цьому ж проєкті.
                stem = word[:4]
                if len(stem) >= 4 and stem in haystack:
                    hits += 1
            if not hits:
                continue
            # Ручний вибір уже діє — не дублюємо його в автовибір.
            if skill.name in self.enabled:
                continue
            scored.append((-hits, skill.name, skill))
        scored.sort()
        chosen: list[Skill] = []
        self.auto.clear()
        for _hits, _name, skill in scored[:max(0, int(limit))]:
            self.auto.add(skill.name)
            skill.enabled = True
            chosen.append(skill)
        # Скіли, які більше не актуальні, вимикаємо: інакше автовибір лишався
        # б назавжди й накопичував інструкції з минулих завдань.
        for skill in self.skills:
            if skill.name in self.enabled:
                continue
            if skill.name not in self.auto:
                skill.enabled = False
        return chosen

    def prompt(self) -> str:
        """Workspace skill text never receives system-prompt authority."""
        return ""

    def describe(self) -> str:
        """Текстовий перелік — його бачить агент через інструмент list_skills."""
        self.reload()
        approved = [skill for skill in self.skills if self.is_approved(skill)]
        inspection = sum(skill.protection == "native-inspection-only" and not self.is_approved(skill)
                         for skill in self.skills)
        lines = [f"Guardian: {len(self.skills) - len(approved) - inspection} skills await human review; "
                 f"{inspection} inspection-only (native scan unavailable); "
                 f"{len(self.blocked)} bundles blocked (display limit 256)."]
        if not approved:
            return lines[0] + " No approved skills are available."
        for skill in approved:
            mark = "[x]" if skill.enabled else "[ ]"
            source = ""
            if skill.enabled:
                source = " (авто)" if skill.name in self.auto else ""
            if skill.protection == "native-inspection-only":
                source += " (local text reference only)"
            lines.append(
                f"{mark} {skill.name}{source} — "
                f"{skill.description or 'без опису'}")
        return "\n".join(lines)
