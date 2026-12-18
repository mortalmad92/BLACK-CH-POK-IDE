"""Professional bilingual engine (UA <-> EN) + crisp flag icons for BlackChpok IDE."""
from __future__ import annotations

import json
import logging
import os
from pathlib import Path
import re
import tempfile
import tkinter as tk
from tkinter import ttk
from weakref import WeakSet

from .config import app_data_dir

LOG = logging.getLogger(__name__)
LANGUAGE_CHANGED = "<<UILanguageChanged>>"
DEFAULT_LANGUAGE = "en"
SUPPORTED_LANGUAGES = ("en", "uk")
_CURRENT_LANG: str | None = None
_FLAG_CACHE: dict[tuple, tk.PhotoImage] = {}
_OPEN_WINDOWS = WeakSet()


def language_path() -> Path:
    return app_data_dir() / "lang.txt"


def _read_language() -> str:
    canonical = language_path()
    legacy = Path(os.environ.get("APPDATA") or Path.home() / "AppData" / "Roaming")
    for path in dict.fromkeys((canonical, legacy / "BlackChpokIDE" / "lang.txt",
                               Path.home() / ".blackchpok_lang")):
        try:
            value = path.read_text(encoding="utf-8").strip().lower()
        except (OSError, UnicodeError):
            continue
        if value in SUPPORTED_LANGUAGES:
            if path != canonical:
                _persist_language(value)
            return value
    return DEFAULT_LANGUAGE


def get_lang() -> str:
    global _CURRENT_LANG
    if _CURRENT_LANG is None:
        _CURRENT_LANG = _read_language()
    return _CURRENT_LANG


def _persist_language(language: str) -> None:
    path = language_path()
    pending = None
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8",
                                         dir=path.parent, delete=False) as output:
            pending = Path(output.name)
            output.write(language + "\n")
        pending.replace(path)
    except OSError:
        LOG.warning("Could not save the interface language", exc_info=True)
    finally:
        if pending is not None and pending.exists():
            try:
                pending.unlink()
            except OSError:
                LOG.debug("Could not remove temporary language file", exc_info=True)


def set_lang(lang: str) -> str:
    global _CURRENT_LANG
    code = str(lang).strip().lower().replace("_", "-").split("-", 1)[0]
    language = code if code in SUPPORTED_LANGUAGES else DEFAULT_LANGUAGE
    _CURRENT_LANG = language
    _persist_language(language)
    notify_all_windows(language)
    return language


def toggle_lang() -> str:
    return set_lang("en" if get_lang() == "uk" else "uk")


def get_flag_icon(lang: str, master=None) -> tk.PhotoImage | None:
    code = "en" if str(lang).lower().startswith("en") else "uk"
    root = master._root() if master is not None else tk._default_root
    key = (root, code)
    if key in _FLAG_CACHE:
        return _FLAG_CACHE[key]
    if root is None:
        return None
    if not getattr(root, "_language_flags_bound", False):
        def release_flags(event):
            if event.widget is root:
                for flag_key in tuple(_FLAG_CACHE):
                    if flag_key[0] is root:
                        del _FLAG_CACHE[flag_key]
        root.bind("<Destroy>", release_flags, add="+")
        root._language_flags_bound = True
    try:
        w, h = 18, 12
        img = tk.PhotoImage(width=w, height=h, master=root)
        if code == "uk":
            img.put("#0057B7", to=(0, 0, w, h // 2))
            img.put("#FFD700", to=(0, h // 2, w, h))
        else:
            img.put("#012169", to=(0, 0, w, h))
            for x in range(w):
                y1 = int(x * (h - 1) / (w - 1))
                y2 = (h - 1) - y1
                img.put("#FFFFFF", to=(x, max(0, y1 - 1), x + 1, min(h, y1 + 2)))
                img.put("#FFFFFF", to=(x, max(0, y2 - 1), x + 1, min(h, y2 + 2)))
            img.put("#FFFFFF", to=(0, 4, w, 8))
            img.put("#FFFFFF", to=(7, 0, 11, h))
            img.put("#C8102E", to=(0, 5, w, 7))
            img.put("#C8102E", to=(8, 0, 10, h))
        _FLAG_CACHE[key] = img
        return img
    except Exception:
        return None


_STRINGS: dict[str, dict[str, str]] = {
    "rust.live_speed": {"uk": "{speed} симв/с", "en": "{speed} chars/s"},
    "rust.characters": {"uk": "{count} симв.", "en": "{count} chars"},
    "rust.metric.drafts": {"uk": "Чернетки", "en": "Drafts"},
    "rust.metric.ai_compiled": {"uk": "Збірки (meta)", "en": "Built (meta)"},
    "rust.metric.ai_compile_failed": {"uk": "Збої збірки", "en": "Build errors"},
    "rust.metric.ai_compile_blocked": {"uk": "Заблоковано", "en": "Blocked"},
    "rust.metric.quality_functional_passed": {"uk": "Тести виразів", "en": "Expr. checks"},
    "rust.metric.integrated_modules": {"uk": "Інтегровано", "en": "Integrated"},
    "rust.more": {"uk": "Деталі", "en": "Details"},
    "rust.brief.discovery": {"uk": "Кандидати {hits}    ·    Адреси API {urls}    ·    Допущено {apis}", "en": "Candidates {hits}    ·    API endpoints {urls}    ·    Admitted {apis}"},
    "rust.brief.work": {"uk": "Відповіді {count}    ·    Обрано {used}", "en": "Replies {count}    ·    Selected {used}"},
    "rust.brief.review": {"uk": "Відповіді {count}", "en": "Replies {count}"},
    "rust.queue": {"uk": "Оброблено файлів {done} / {total}", "en": "Processed files {done} / {total}"},
    "rust.session_clock": {"uk": "Сеанс: {elapsed}", "en": "Session: {elapsed}"},
    "rust.work_clock": {"uk": "Поточна операція: {elapsed}", "en": "Current operation: {elapsed}"},
    "rust.work_stats": {"uk": "Операцій за прохід: {count} · остання {last} · середня {average}", "en": "Operations this pass: {count} · last {last} · average {average}"},
    "rust.cargo_ready": {"uk": "Cargo: профіль налаштовано (не є доказом збірки)", "en": "Cargo: profile configured (not build evidence)"},
    "rust.cargo_missing": {"uk": "Cargo: профіль залежностей недоступний", "en": "Cargo: dependency profile unavailable"},
    "rust.stats": {"uk": "Скомпільовано функцій {compiled}\nЧернеток {drafts} · Помилок {failed}", "en": "Compiled functions {compiled}\nDrafts {drafts} · Failed {failed}"},
    "rust.integrated_modules": {"uk": "Інтегровано модулів: {count} / {total}", "en": "Integrated modules: {count} / {total}"},
    "rust.web_reference_stats": {"uk": "Інтернет: використано довідок {count}", "en": "Internet: references used {count}"},
    "rust.migration_context": {"uk": "NEUROMESH: записів {stored} · знайдено {remembered} · використано {recall}\nRAG: фрагментів {rag} · залежностей Git {deps}", "en": "NEUROMESH: saved {stored} · recalled {remembered} · used {recall}\nRAG: passages {rag} · Git dependencies {deps}"},
    "rust.quality_stats": {"uk": "Quality Lock: {quality_locked} · обмежені тести: {quality_functional_passed} · невідповідність: {quality_functional_failed}\nБез функціонального покриття: {quality_not_covered} · конфлікти захисту: {quality_conflicts}", "en": "Quality Lock: {quality_locked} · bounded checks passed: {quality_functional_passed} · mismatches: {quality_functional_failed}\nNo functional coverage: {quality_not_covered} · lock conflicts: {quality_conflicts}"},
    "rust.compile_stats": {"uk": "AI Rust (metadata): {ai_compiled} · помилок {ai_compile_failed} · заблоковано {ai_compile_blocked}\nВідновлено чернеток: {ai_restored}", "en": "AI Rust (metadata): {ai_compiled} · failed {ai_compile_failed} · blocked {ai_compile_blocked}\nRestored drafts: {ai_restored}"},
    "rust.repair_outcomes": {"uk": "Машинних правок: {machine} · часткових покращень: {partial} · без прогресу: {stalled}", "en": "Machine repairs: {machine} · partial improvements: {partial} · stalled modules: {stalled}"},
    "rust.point_stats": {"uk": "Точкових правок: {count} · Без ізоляції: {blocked}", "en": "Point repairs: {count} · Isolation unavailable: {blocked}"},
    "rust.point_diagnostics": {"uk": "Point Edit: запитів {requested} · успішно {applied} · пропущено {skipped} · відхилено {rejected}", "en": "Point Edit: requests {requested} · applied {applied} · skipped {skipped} · rejected {rejected}"},
    "rust.api_controls": {"uk": "Дозволи API · список", "en": "API permissions · list"},
    "rust.api_on": {"uk": "ВКЛ", "en": "ON"},
    "rust.api_off": {"uk": "ВИКЛ", "en": "OFF"},
    "rust.copy_api_addresses": {"uk": "Копіювати всі адреси API", "en": "Copy all API addresses"},
    "rust.copy_api_address": {"uk": "Копіювати адресу API", "en": "Copy API address"},
    "rust.copy_api_data": {"uk": "Копіювати дані API", "en": "Copy API details"},
    "rust.copy_staging": {"uk": "Копіювати фактичний шлях до Rust-файлів", "en": "Copy actual Rust output path"},
    "rust.artifact_stats": {"uk": "На диску перевірено ({checked}): {artifact_files} файлів · {artifact_bytes} байтів\nВідсутні або непідтверджені: {artifact_missing}", "en": "Verified on disk ({checked}): {artifact_files} files · {artifact_bytes} bytes\nMissing or unverified: {artifact_missing}"},
    "rust.sweep_stats": {"uk": "Прохід №{sweep_round} · Залишилось перевірити metadata: {metadata_remaining}", "en": "Sweep #{sweep_round} · Metadata pending: {metadata_remaining}"},
    "rust.stage_wait": {"uk": "Metadata перевірено; функціональне приймання окремо", "en": "Metadata checked; functional acceptance is separate"},
    "rust.wait": {"uk": "Очікування нової ревізії", "en": "Waiting for a new revision"},
    "rust.prepare": {"uk": "Підготовка черги…", "en": "Preparing queue…"},
    "tool.numbered_listing": {
        "uk": "Файл містить заголовок і номери рядків із read_file. Прочитай файл із raw=true і передай лише вихідний текст.",
        "en": "The file contains a read_file heading and line numbers. Read it with raw=true and submit only the source text.",
    },
    "cat_file": {"uk": "\u0424\u0430\u0439\u043b \u25be", "en": "File \u25be"},
    "cat_edit": {"uk": "\u041f\u0440\u0430\u0432\u043a\u0430 \u25be", "en": "Edit \u25be"},
    "cat_view": {"uk": "\u0412\u0438\u0433\u043b\u044f\u0434 \u25be", "en": "View \u25be"},
    "cat_mode": {"uk": "\u0420\u0435\u0436\u0438\u043c \u25be", "en": "Mode \u25be"},
    "cat_tools": {"uk": "Інструменти ▾", "en": "Tools ▾"},
    "cat_help": {"uk": "Допомога ▾", "en": "Help ▾"},
    "agent": {"uk": "\u0410\u0433\u0435\u043d\u0442 \u25be", "en": "Agent \u25be"},
    "model": {"uk": "\u041c\u043e\u0434\u0435\u043b\u044c \u25be", "en": "Model \u25be"},
    "copy": {"uk": "\u2398 \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438", "en": "\u2398 Copy"},
    "retry": {"uk": "\u21bb \u041f\u043e\u0432\u0442\u043e\u0440\u0438\u0442\u0438", "en": "\u21bb Retry"},
    "edit": {"uk": "\u270e \u0420\u0435\u0434\u0430\u0433\u0443\u0432\u0430\u0442\u0438", "en": "\u270e Edit"},
    "continue": {"uk": "\u25b6 \u041f\u0440\u043e\u0434\u043e\u0432\u0436\u0438\u0442\u0438", "en": "\u25b6 Continue"},
}

# Stable message IDs for new UI components. Do not translate protocol values.
_STRINGS.update({
    "dht.check": {"uk": "Перевірити DHT", "en": "Check DHT"},
    "dht.notice": {
        "uk": "Публічні вузли DHT бачать і можуть зберігати вашу IP-адресу. Перевірка не оголошує порт сервісу.",
        "en": "Public DHT nodes see and may retain your IP address. This check does not announce a service port.",
    },
    "dht.running": {"uk": "Опитування публічних вузлів DHT…", "en": "Querying public DHT nodes…"},
    "dht.busy": {"uk": "Попередній запит DHT ще триває. Спробуйте пізніше.", "en": "A DHT request is still running. Try again later."},
    "dht.timeout": {"uk": "Час очікування відповіді DHT вичерпано.", "en": "Timed out waiting for DHT responses."},
    "dht.error": {"uk": "Не вдалося перевірити DHT. Перевірте мережеве з’єднання.", "en": "DHT check failed. Check your network connection."},
    "dht.no_reply": {"uk": "Немає дійсних відповідей від вузлів DHT.", "en": "No valid DHT replies received."},
    "dht.result": {
        "uk": "Відповідей DHT: {replies} · Неперевірених адрес: {candidates}",
        "en": "DHT replies: {replies} · Unverified candidates: {candidates}",
    },
    "dht.network": {"uk": "Мережа P2P та DHT", "en": "P2P network and DHT"},
    "dht.public": {"uk": "Публічна Mainline DHT", "en": "Public Mainline DHT"},
    "dht.known": {"uk": "Відомих адрес: {count}", "en": "Known addresses: {count}"},
    "dht.verified": {"uk": "Перевірені вузли P2P", "en": "Verified P2P nodes"},
    "dht.peers": {"uk": "Відомі адреси P2P", "en": "Known P2P addresses"},
    "dht.wallet": {"uk": "Гаманець вузла", "en": "Node wallet"},
    "dht.protocol": {"uk": "Протокол пошуку", "en": "Discovery protocol"},
    "dht.empty": {"uk": "Немає відомих адрес P2P.", "en": "No known P2P addresses."},
    "dht.gpu": {"uk": "Телеметрія GPU", "en": "GPU telemetry"},
    "dht.limit": {"uk": "Ліміт: {limit:.0f} токенів/с", "en": "Limit: {limit:.0f} tokens/s"},
    "dht.network_status": {
        "uk": "Стан P2P: {state}\nВідомих адрес: {peers}\nОпитано вузлів DHT рушієм P2P: {queried}",
        "en": "P2P status: {state}\nKnown addresses: {peers}\nDHT nodes queried by P2P engine: {queried}",
    },
    "chat.flow.current": {"uk": "Поточний етап · {current}/{total}", "en": "Current stage · {current}/{total}"},
    "chat.flow.complete": {"uk": "Усі {total} етапів позначено завершеними", "en": "All {total} stages marked complete"},
    "chat.flow.count": {"uk": "Етапи · {done}/{total}", "en": "Stages · {done}/{total}"},
    "chat.flow.progress": {"uk": "Завершено {done}/{total} · {percent}%", "en": "Completed {done}/{total} · {percent}%"},
    "chat.flow.review": {"uk": "Перевір стан етапів", "en": "Review stage status"},
    "chat.flow.expand": {"uk": "План ▸", "en": "Plan ▸"},
    "chat.flow.collapse": {"uk": "План ▾", "en": "Plan ▾"},
    "chat.flow.more": {"uk": "Ще етапів: {count}", "en": "More stages: {count}"},
    "chat.flow.more_open": {"uk": "Ще етапів: {count} · відкрити план", "en": "More stages: {count} · open plan"},
    "chat.flow.window": {"uk": "Етапи {first}–{last} з {total}", "en": "Stages {first}–{last} of {total}"},
    "chat.flow.failed": {"uk": "Помилок: {count}", "en": "Failed: {count}"},
    "model.catalog.alignment": {"uk": "Без цензури / змінене вирівнювання (заявлено в каталозі)", "en": "Uncensored / modified alignment (catalog claim)"},
    "model.catalog.mature": {"uk": "18+ (позначка каталогу)", "en": "18+ (catalog label)"},
    "editor.delta_applied": {"uk": "Зміну на диску підтверджено", "en": "Disk change observed"},
    "setup.region_step": {"uk": "Регіон", "en": "Region"},
    "privacy.region.eu": {"uk": "Дані: GDPR — правова підстава, мінімізація, права суб’єктів, захист і міжнародні передачі. Національні правила також застосовуються.", "en": "Data: GDPR covers lawful basis, minimization, data subject rights, security and international transfers. National rules also apply."},
    "privacy.region.ua": {"uk": "Дані: Закон №2297-VI — мета обробки, права суб’єктів, захист та передача персональних даних.", "en": "Data: Law 2297-VI addresses processing purposes, data subject rights, safeguards and transfers."},
    "privacy.region.gb": {"uk": "Дані: UK GDPR, Data Protection Act 2018 та зміни DUAA 2025; перевіряйте умови міжнародної передачі.", "en": "Data: UK GDPR, Data Protection Act 2018 and DUAA 2025 amendments; check international transfer conditions."},
    "privacy.region.us": {"uk": "Дані: федеральні галузеві закони й закони штатів; зокрема CCPA/CPRA у Каліфорнії для охоплених організацій. Потрібна перевірка штату і сфери діяльності.", "en": "Data: federal sectoral and state laws, including California CCPA/CPRA for covered entities. State and activity-specific review required."},
    "privacy.region.ca": {"uk": "Дані: PIPEDA — відповідальність, мета, згода, обмеження зберігання, захист та доступ; також провінційні правила.", "en": "Data: PIPEDA covers accountability, purpose, consent, retention limits, safeguards and access; provincial rules also matter."},
    "privacy.region.au": {"uk": "Дані: Privacy Act та APP, зокрема APP 8 (закордонне розкриття) і APP 11 (захист). Перевіряйте сферу застосування.", "en": "Data: Privacy Act and APPs, including APP 8 (overseas disclosure) and APP 11 (security). Check applicability."},
    "privacy.region.br": {"uk": "Дані: LGPD та Resolução ANPD 19/2024 — права суб’єктів і механізми міжнародної передачі.", "en": "Data: LGPD and ANPD Resolution 19/2024 cover data subject rights and international transfer mechanisms."},
    "privacy.region.jp": {"uk": "Дані: APPI та правила PPC — перевіряйте мету, права суб’єктів і передачу третім особам, включно з іноземними отримувачами.", "en": "Data: APPI and PPC rules; review purpose, data subject rights and third-party disclosure including foreign recipients."},
    "privacy.region.nz": {"uk": "Дані: Privacy Act 2020 — збір, зберігання, доступ, виправлення та закордонне розкриття (принцип 12).", "en": "Data: Privacy Act 2020 covers collection, storage, access, correction and overseas disclosure (principle 12)."},
    "privacy.region.unknown": {"uk": "Законодавство щодо даних цього регіону ще не перевірено. Відсутність довідки не є дозволом передавати дані.", "en": "Data laws for this region have not been reviewed. Missing research does not authorize disclosure."},
    "privacy.history.legacy": {"uk": "Історія: старий незашифрований формат. Міграція до гаманця ще не активована.", "en": "History: legacy unencrypted format. Wallet migration not activated."},
    "privacy.history.encrypted": {"uk": "Історія: зашифровано ключем профілю гаманця.", "en": "History: encrypted with the wallet profile key."},
    "privacy.history.pending": {"uk": "Історія: захищене збереження ще не підтверджено.", "en": "History: protected save not yet confirmed."},
    "privacy.history.read_fault": {"uk": "Історія: потрібне відновлення або вихідний гаманець. Запис заблоковано.", "en": "History: recovery or original wallet required. Writes blocked."},
    "privacy.history.write_blocked": {"uk": "Історія: запис не підтверджено. Перевірте доступ до гаманця та сховища.", "en": "History: save not confirmed. Check wallet and storage access."},
    "privacy.history.unknown": {"uk": "Історія: стан захисту невідомий.", "en": "History: protection status unknown."},
    "privacy.audit_status": {"uk": "Аудит конфіденційності не завершено. Історія чатів наразі може зберігатися незашифрованою; локальне видалення не гарантує видалення резервних чи зовнішніх копій.", "en": "Privacy audit incomplete. Chat history may currently be stored unencrypted; local deletion does not guarantee removal of backups or external copies."},
    "privacy.export_title": {"uk": "Експорт приватних даних", "en": "Export private data"},
    "privacy.export_warning": {"uk": "Markdown зберігається відкритим текстом і може містити приватний код або персональні дані. Переконайтеся, що місце збереження безпечне. Продовжити?", "en": "Markdown is saved as plaintext and may contain private code or personal data. Ensure the destination is safe. Continue?"},
    "settings.residence_country": {"uk": "Країна проживання (код ISO)", "en": "Country of residence (ISO code)"},
    "settings.residence_country_note": {"uk": "Необов’язково. Вибір країни не є юридичним дозволом.", "en": "Optional. Country selection is not legal authorization."},
    "settings.region_law_date": {"uk": "Довідка станом на {date}. Не юридичний дозвіл; потрібна професійна перевірка.", "en": "Research snapshot as of {date}. Not legal authorization; professional review required."},
    "settings.region_law_ua": {"uk": "Україна: КК, ст. 301 — обмеження збуту, поширення та виготовлення/зберігання з такою метою; ЦК, ст. 308 — права зображеної особи. Законопроєкт 15294 ще очікує другого читання.", "en": "Ukraine: Criminal Code art. 301 restricts distribution and production/storage for that purpose; Civil Code art. 308 protects depicted persons. Bill 15294 awaits second reading."},
    "settings.region_law_eu": {"uk": "ЄС: AI Act, ст. 5 і 50 — обмеження інтимних матеріалів без згоди та вимоги прозорості. Директива 2024/1385; національні закони потребують окремої перевірки.", "en": "EU: AI Act arts. 5 and 50 address nonconsensual intimate material and transparency. Directive 2024/1385; national laws require separate review."},
    "settings.region_law_gb": {"uk": "Велика Британія: в Англії та Уельсі діють ст. 66B, 66E–66F Sexual Offences Act 2003; Шотландію та Північну Ірландію потрібно перевірити окремо.", "en": "UK: Sexual Offences Act 2003 ss. 66B, 66E–66F apply in England and Wales; Scotland and Northern Ireland require separate review."},
    "settings.region_law_us": {"uk": "США: TAKE IT DOWN Act — обмеження публікації інтимних матеріалів без згоди та вимоги видалення для охоплених платформ. Закони штатів потребують окремої перевірки.", "en": "US: TAKE IT DOWN Act addresses nonconsensual publication and removal duties for covered platforms. State laws require separate review."},
    "settings.region_law_unknown": {"uk": "Для обраного регіону правова довідка ще не підготовлена. Це не дозвіл на генерацію або поширення.", "en": "No legal research notice for this region yet. This does not authorize generation or distribution."},
    "settings.residence_session_only": {"uk": "Захищене сховище недоступне: країна зберігається лише до закриття IDE.", "en": "Protected storage unavailable: country is kept only until the IDE closes."},
    "settings.residence_unset": {"uk": "Не вибрано", "en": "Not selected"},
    "settings.mature_catalog": {"uk": "Мені є 18 років — показувати моделі з позначкою 18+", "en": "I am 18 or older — show models labeled 18+"},
    "settings.mature_catalog_note": {"uk": "Лише показ метаданих. Не змінює дозволи агента, Guardian або політику передачі даних.", "en": "Metadata visibility only. Does not change agent permissions, Guardian or data transfer policy."},
    "chat.flow.open_studio": {"uk": "Live Studio ▸", "en": "Live Studio ▸"},
    "studio.close": {"uk": "Згорнути", "en": "Collapse"},
    "activity.outputs": {"uk": "Результати інструментів", "en": "Tool outcomes"},
    "activity.files_count": {"uk": "Змінені шляхи: {count}", "en": "Changed paths: {count}"},
    "activity.capture_count": {"uk": "Звіти про знімки: {count}", "en": "Capture reports: {count}"},
    "activity.source_checks": {"uk": "Синтаксис (спроби): ✓ {ok} / ! {failed} / недоступно {unavailable} / не перевірено {unchecked}", "en": "Syntax checks (attempts): ✓ {ok} / ! {failed} / unavailable {unavailable} / not checked {unchecked}"},
    "activity.check_count": {"uk": "Перевірки: ✓ {ok} / ! {failed}", "en": "Checks: ✓ {ok} / ! {failed}"},
    "activity.command_count": {"uk": "Команди: ✓ {ok} / ! {failed}", "en": "Commands: ✓ {ok} / ! {failed}"},
    "activity.group.files": {"uk": "Зміни файлів", "en": "File changes"},
    "activity.group.captures": {"uk": "Знімки та графіка", "en": "Captures and graphics"},
    "activity.group.checks": {"uk": "Перевірки", "en": "Checks"},
    "activity.group.commands": {"uk": "Команди", "en": "Commands"},
    "activity.group.other": {"uk": "Інші результати", "en": "Other results"},
    "activity.no.files": {"uk": "Ще немає повідомлень про зміни файлів.", "en": "No file changes reported yet."},
    "activity.no.commands": {"uk": "Ще немає викликів команд.", "en": "No command calls yet."},
    "activity.no.results": {"uk": "Ще немає результатів інструментів.", "en": "No tool results yet."},
    "activity.open_result": {"uk": "Переглянути результат у чаті", "en": "View result in chat"},
    "activity.result_detail": {"uk": "Результат інструмента", "en": "Tool result"},
    "followup.stopping": {"uk": "Зупиняю агента…", "en": "Stopping the agent…"},
    "followup.paused": {"uk": "Чергу призупинено. Щоб продовжити, вибери «Черга» → «Запустити наступний запит».", "en": "Follow-ups paused. Choose Queue → Run next follow-up to continue."},
    "followup.enqueued": {"uk": "Запит додано в чергу. У черзі {count}.", "en": "Follow-up added. Queued requests: {count}."},
    "followup.badge": {"uk": "Черга: {count}", "en": "Queue: {count}"},
    "followup.title": {"uk": "Запити в черзі ({count})", "en": "Queued follow-ups ({count})"},
    "followup.run_next": {"uk": "Запустити наступний запит", "en": "Run next follow-up"},
    "followup.clear": {"uk": "Очистити чергу запитів", "en": "Clear queued follow-ups"},
    "followup.empty": {"uk": "Черга запитів порожня", "en": "No queued follow-ups"},
    "followup.tasks": {"uk": "Відкрити панель завдань →", "en": "Open task panel →"},
    "activity.back": {"uk": "До журналу", "en": "Back to log"},
    "activity.copy_result": {"uk": "Копіювати результат", "en": "Copy result"},
    "activity.result_truncated": {"uk": "Показано перші {count} символів. Кнопка копіювання містить весь отриманий результат.", "en": "Showing the first {count} characters. Copy includes the entire received result."},
    "activity.unavailable_file": {"uk": "Файл недоступний у поточному проєкті.", "en": "File unavailable in the current project."},
    "activity.summary": {"uk": "Дії · {total} останніх · ✓ {success} · ! {failed} · … {pending}", "en": "Actions · last {total} · ✓ {success} · ! {failed} · … {pending}"},
    "activity.latest": {"uk": "Остання дія: {kind} · {state}", "en": "Latest action: {kind} · {state}"},
    "activity.state.success": {"uk": "інструмент повідомив успіх", "en": "tool reported success"},
    "activity.state.failed": {"uk": "інструмент повідомив помилку", "en": "tool reported failure"},
    "activity.state.pending": {"uk": "результат ще не зафіксовано", "en": "no result recorded"},
    "activity.kind.read": {"uk": "Контекст", "en": "Context"},
    "activity.kind.code": {"uk": "Код", "en": "Code"},
    "activity.kind.run": {"uk": "Виконання", "en": "Execution"},
    "activity.kind.check": {"uk": "Перевірка", "en": "Check"},
    "activity.kind.vision": {"uk": "Зображення", "en": "Images"},
    "activity.kind.network": {"uk": "Мережевий інструмент", "en": "Network tool"},
    "activity.kind.other": {"uk": "Інструмент", "en": "Tool"},
    "activity.details": {"uk": "Журнал дій", "en": "Action log"},
    "swarm.legacy_blocked": {"uk": "Стара мережева обробка заблокована до інтеграції перевірки якості.", "en": "Legacy network execution is blocked pending quality verification integration."},
    "studio.title": {"uk": "Live Studio", "en": "Live Studio"},
    "studio.tasks": {"uk": "Центр завдань", "en": "Task Center"},
    "studio.chat": {"uk": "Поточний чат", "en": "Current chat"},
    "studio.network": {"uk": "Мережева сесія (testnet)", "en": "Network session (testnet)"},
    "studio.kind.local_task": {"uk": "Завдання агента", "en": "Agent task"},
    "studio.kind.code": {"uk": "Код", "en": "Code"},
    "studio.kind.vision": {"uk": "Vision", "en": "Vision"},
    "studio.kind.ocr": {"uk": "OCR", "en": "OCR"},
    "studio.kind.image_generate": {"uk": "Генерація графіки", "en": "Image generation"},
    "studio.kind.image_edit": {"uk": "Редагування графіки", "en": "Image editing"},
    "studio.kind.visual_qa": {"uk": "Візуальна перевірка", "en": "Visual review"},
    "studio.kind.assemble": {"uk": "Складання", "en": "Assembly"},
    "studio.kind.preview": {"uk": "Попередній перегляд", "en": "Preview"},
    "studio.kind.final_verify": {"uk": "Фінальна перевірка", "en": "Final review"},
    "studio.status.waiting": {"uk": "Очікує", "en": "Waiting"},
    "studio.status.analyzing": {"uk": "Аналіз", "en": "Analyzing"},
    "studio.status.running": {"uk": "Виконується", "en": "Running"},
    "studio.status.checking": {"uk": "Перевірка", "en": "Checking"},
    "studio.status.done": {"uk": "Завершено в черзі", "en": "Completed in queue"},
    "studio.status.failed": {"uk": "Помилка", "en": "Failed"},
    "studio.status.interrupted": {"uk": "Перервано · потрібна перевірка", "en": "Interrupted · review required"},
    "studio.status.paused": {"uk": "Пауза", "en": "Paused"},
    "studio.status.canceled": {"uk": "Скасовано", "en": "Canceled"},
    "studio.status.unknown": {"uk": "Невідомо", "en": "Unknown"},
    "studio.status.assigned": {"uk": "Призначено", "en": "Assigned"},
    "studio.status.verified": {"uk": "Перевірено", "en": "Verified"},
    "studio.session.no_chat": {"uk": "Відкрийте чат для перегляду його завдань.", "en": "Open a chat to see its tasks."},
    "studio.session.limit": {"uk": "Черга завелика для цього огляду. Відкрийте Центр завдань.", "en": "Queue too large for this overview. Open Task Center."},
    "studio.session.unavailable": {"uk": "Немає опублікованого мережевого стану.", "en": "No network snapshot available."},
    "studio.session.observed": {"uk": "Поточний знімок стану", "en": "Current snapshot"},
    "studio.session.paused": {"uk": "Пауза", "en": "Paused"},
    "studio.session.blocked": {"uk": "Заблоковано", "en": "Blocked"},
    "studio.session.error": {"uk": "Помилка сесії", "en": "Session error"},
    "studio.session.canceled": {"uk": "Локальне скасування зафіксовано.", "en": "Local cancellation recorded."},
    "studio.remote_cancel_unknown": {"uk": "Підтвердження віддаленого скасування недоступне.", "en": "Remote cancellation confirmation unavailable."},
    "studio.remote_cancel_count": {"uk": "Непідтверджені віддалені скасування: {count}. Це не доказ звільнення ресурсів.", "en": "Unconfirmed remote cancellations: {count}. This is not proof of resource release."},
    "studio.session.rejected": {"uk": "Результат відхилено.", "en": "Result rejected."},
    "studio.session.mixed_claims_complete": {"uk": "Зафіксовано перевірені твердження; не доставка чи оплата.", "en": "Verified claims recorded; not delivery or payment."},
    "studio.session.network_wait": {"uk": "Очікування мережі", "en": "Waiting for network"},
    "studio.session.stopped": {"uk": "Сесію зупинено", "en": "Session stopped"},
    "studio.session.terminal": {"uk": "Останній стан сесії", "en": "Last session state"},
    "studio.session.waiting": {"uk": "Очікування", "en": "Waiting"},
    "studio.session.default": {"uk": "Останній зафіксований стан", "en": "Last recorded state"},
    "studio.error": {"uk": "Стан недоступний", "en": "State unavailable"},
    "studio.error_detail": {"uk": "Не вдалося прочитати актуальний знімок.", "en": "Could not read the current snapshot."},
    "studio.code_counts": {"uk": "Перевірено фрагментів коду: {done} / {total} · Призначено: {leased} · Відхилено: {rejected}", "en": "Code pieces verified: {done} / {total} · Leased: {leased} · Rejected: {rejected}"},
    "studio.code_verified": {"uk": "Фрагменти перевірено. Приймання проєкту ще не підтверджено.", "en": "Pieces verified. Project acceptance remains unconfirmed."},
    "studio.code_aggregate": {"uk": "Сесія публікує лише загальні лічильники. Граф фрагментів недоступний.", "en": "This session reports totals only. The piece graph is unavailable."},
    "settings.memory_participation": {"uk": "Пам’ять: факти NEUROMESH і пошук у збереженому чаті", "en": "Memory: NEUROMESH facts and saved chat search"},
    "settings.memory_dream": {"uk": "NEUROMESH Dream: навчання під час простою (вільний GPU, резерв CPU)", "en": "NEUROMESH Dream: idle learning (free GPU, CPU fallback)"},
    "settings.allow_managed_libraries": {"uk": "Дозволити агенту автономно встановлювати допущені бібліотеки", "en": "Allow agent to autonomously install admitted libraries"},
    "settings.auto_stage_analyzers": {"uk": "Автоматично завантажувати перевірені кандидати аналізаторів", "en": "Automatically download reviewed analyzer candidates"},
    "settings.memory_dream_web": {"uk": "Dream Online: автоматично оновлювати публічні знання з інтернету", "en": "Dream Online: automatically refresh public knowledge from the internet"},
    "chat.quick_memory": {"uk": "Пам'ять", "en": "Memory"},
    "chat.quick_dream": {"uk": "Dream", "en": "Dream"},
    "chat.quick_online": {"uk": "Online", "en": "Online"},
    "chat.free_ai_idle": {"uk": "Free AI: очікує запиту локального агента", "en": "Free AI: waiting for local agent"},
    "chat.free_ai_off": {"uk": "Free AI: вимкнено (Online)", "en": "Free AI: disabled (Online)"},
    "chat.free_ai_rate": {"uk": "{rate} ток/с (API)", "en": "{rate} tok/s (API)"},
    "chat.free_ai_active": {"uk": "Використовую субагента: {endpoint}", "en": "Using subagent: {endpoint}"},
    "chat.free_ai_done": {"uk": "Субагент: {endpoint} · {seconds} с · Guardian ✓", "en": "Subagent: {endpoint} · {seconds} s · Guardian ✓"},
    "chat.free_ai_local": {"uk": "Free AI недоступний · продовжую локально", "en": "Free AI unavailable · continuing locally"},
    "chat.quick_learning": {"uk": "Навчання", "en": "Learning"},
    "chat.quick_history": {"uk": "Довгий чат", "en": "Long chat"},
    "chat.quick_on": {"uk": "ВКЛ", "en": "ON"},
    "chat.quick_off": {"uk": "ВИКЛ", "en": "OFF"},
    "chat.quick_paused": {"uk": "ПАУЗА", "en": "PAUSED"},
    "chat.quick_learning_tip": {"uk": "Зберігати уроки з роботи агента в NEUROMESH", "en": "Keep lessons from agent work in NEUROMESH"},
    "chat.quick_saved": {"uk": "Параметр агента збережено", "en": "Agent preference saved"},
    "chat.quick_save_failed": {"uk": "Не вдалося зберегти параметр агента", "en": "Could not save agent preference"},
    "settings.long_chat": {"uk": "Нескінченний чат: хроніка й пошук давніх реплік для локальної моделі", "en": "Long chat: rolling summary and past message search for local models"},
    "studio.summary": {"uk": "{label}: {done} / {total} · Активні: {active} · Помилки: {failed}", "en": "{label}: {done} / {total} · Active: {active} · Failed: {failed}"},
    "studio.unknown_total": {"uk": "Кількість завдань недоступна", "en": "Task count unavailable"},
    "studio.testnet_detail": {"uk": "TESTNET · {detail} · Знімок сесії, не доказ доставки або оплати.", "en": "TESTNET · {detail} · Session snapshot, not proof of delivery or payment."},
    "studio.truncated": {"uk": "Показано перші 128 завдань.", "en": "Showing the first 128 tasks."},
    "studio.quote": {"uk": "Кошторис: {quoted:.6f} CHPOK · залишок {remaining:.6f} · не списання", "en": "Quote budget: {quoted:.6f} CHPOK · remaining {remaining:.6f} · not a debit"},
    "studio.empty": {"uk": "Завдання з'являться після планування.", "en": "Tasks will appear after planning."},
    "studio.node": {"uk": "{number:02d} · {kind}", "en": "{number:02d} · {kind}"},
    "operations.title": {"uk": "Збережені результати операцій", "en": "Saved operation outcomes"},
    "operations.summary": {"uk": "Зафіксовано: {confirmed} · очікує підтвердження: {pending} · невизначено: {uncertain}", "en": "Recorded: {confirmed} · awaiting confirmation: {pending} · uncertain: {uncertain}"},
    "operations.compact": {"uk": "Зафіксовано: {confirmed}\nОчікує: {pending} · невизначено: {uncertain}", "en": "Recorded: {confirmed}\nPending: {pending} · uncertain: {uncertain}"},
    "operations.not_started": {"uk": "Відомості про операції ще не надійшли.", "en": "No operation records have been reported yet."},
    "operations.unavailable": {"uk": "Стан журналу операцій недоступний.", "en": "Operation journal state is unavailable."},
    "operations.recovery_required": {"uk": "Потрібна перевірка відновлення", "en": "Recovery review required"},
    "operations.recovery_detail": {"uk": "Попереднє виконання перервано. Перевірте наявні результати перед продовженням.", "en": "The previous execution was interrupted. Review existing results before continuing."},
    "operations.recorded_note": {"uk": "Записи описують попередні операції. Поточний стан файлів і завершення завдання перевіряються окремо.", "en": "These records describe earlier operations. Current file state and task completion are checked separately."},
    "operations.blocked.scope_mismatch": {"uk": "Не вдалося підтвердити відповідність операції цьому завданню. Нові зміни заблоковано.", "en": "This operation could not be matched to the task scope. New changes are blocked."},
    "operations.blocked.storage_unavailable": {"uk": "Журнал операцій недоступний. Нові зміни заблоковано.", "en": "The operation journal is unavailable. New changes are blocked."},
    "operations.blocked.unresolved_operation": {"uk": "Є операція з непідтвердженими наслідками. Перевірте її результат перед новими змінами.", "en": "An operation has unconfirmed effects. Review its result before making new changes."},
    "operations.blocked.stale_evidence": {"uk": "Поточний стан файлу відрізняється від зафіксованого результату. Потрібна перевірка.", "en": "The current file state differs from the recorded outcome. Review is required."},
    "operations.blocked.unverifiable_replay": {"uk": "Неможливо підтвердити попередній результат цієї операції. Автоматичне повторення заблоковано.", "en": "The previous outcome of this operation cannot be verified. Automatic replay is blocked."},
    "operations.blocked.invalid_operation": {"uk": "Не вдалося перевірити запис операції. Нові зміни заблоковано.", "en": "The operation record could not be validated. New changes are blocked."},
    "operations.replayed": {"uk": "Поточний стан файлу відповідає зафіксованому результату. Операцію не виконували повторно.", "en": "The current file state matches the recorded outcome. The operation was not executed again."},
    "operations.replayed_failure": {"uk": "Попередня операція завершилася помилкою. Поточний стан файлу перевірено; дію не повторювали. Перегляньте результат і виправте параметри перед новою спробою.", "en": "The recorded operation failed. Current file state was verified; the action was not run again. Inspect the result and adjust the arguments before a new attempt."},
    "operations.blocked.approval_mismatch": {"uk": "Поточна команда відрізняється від погодженої. Виконання заблоковано.", "en": "The current command differs from the approved command. Execution is blocked."},
    "operations.recovery_hint": {"uk": "Завдання має збережені записи операцій. Спочатку перевір наявні результати. Невизначені наслідки попередніх операцій забороняють нові зміни.", "en": "This task has saved operation receipts. Inspect existing results before taking action. Unresolved effects prohibit further changes."},
    "operations.recording": {"uk": "Зберігаю результат операції", "en": "Recording operation outcome"},
    "operation.storage_unavailable": {"uk": "Не вдалося зберегти або відкрити журнал операцій. Крок призупинено; потрібна перевірка.", "en": "The operation journal could not be saved or opened. The step is paused and requires review."},
    "operation.binding_mismatch": {"uk": "Журнал цього кроку прив’язаний до іншого чату або робочої теки.", "en": "This step’s operation journal belongs to a different chat or workspace."},
    "operation.legacy_recovery_unavailable": {"uk": "Цей перерваний крок не має журналу попередніх операцій. Перевірте наявний результат перед створенням нового завдання.", "en": "This interrupted step has no journal of its previous operations. Review the existing result before creating a new task."},
    "result.title": {"uk": "Файли цього завдання", "en": "Files from this task"},
    "result.files_tab": {"uk": "Файли", "en": "Files"},
    "result.opened": {"uk": "Відкрито перевірений файл: {path}", "en": "Opened verified file: {path}"},
    "result.editor_unsaved": {"uk": "Редактор уже має незбережені зміни. Вони збережені; точний результат показано в панелі.", "en": "The editor has unsaved changes. They are preserved; the exact result is shown in the panel."},
    "result.web_preview_unavailable": {"uk": "Для цього файла немає готового статичного прев’ю. Запусти проєкт його звичайною кнопкою запуску.", "en": "No ready static preview is available for this file. Start the project with its normal run control."},
    "result.preview_ready": {"uk": "Прев’ю файла: {path}", "en": "File preview: {path}"},
    "result.refreshing": {"uk": "Перевіряю фактичний стан файлів…", "en": "Checking the current file state…"},
    "result.file": {"uk": "Файл", "en": "File"},
    "result.path": {"uk": "Шлях: {path}", "en": "Path: {path}"},
    "result.freshness": {"uk": "Поточний стан", "en": "Current state"},
    "result.count": {"uk": "Зафіксовано файлів: {count}", "en": "Recorded files: {count}"},
    "result.file_range": {"uk": "Файли {first}–{last} із {total} збережених", "en": "Files {first}–{last} of {total} retained"},
    "result.previous_files": {"uk": "Попередні файли", "en": "Previous files"},
    "result.next_files": {"uk": "Наступні файли", "en": "Next files"},
    "result.truncated_files": {"uk": "Показано перші {count} файлів цього огляду.", "en": "Showing the first {count} files in this view."},
    "result.latest_retained": {"uk": "Огляд містить лише останні зафіксовані файли; список неповний.", "en": "This view contains only the latest recorded files; the list is incomplete."},
    "result.review": {"uk": "Переглянути результати", "en": "Review results"},
    "result.cached_note": {"uk": "Збережені результати цього кроку. Поточний стан перевіряється при відкритті.", "en": "Saved results of this step. Current state is checked when opened."},
    "result.task_status": {"uk": "Стан завдання: {status}. Стан файлів показано окремо.", "en": "Task status: {status}. File state is shown separately."},
    "result.acceptance_separate": {"uk": "Наявність файлів не підтверджує завершення завдання.", "en": "The presence of files does not establish task completion."},
    "result.empty": {"uk": "Зафіксованих файлів ще немає.", "en": "No files have been recorded yet."},
    "result.provenance": {"uk": "Походження: {origin}", "en": "Provenance: {origin}"},
    "result.origin.changed": {"uk": "зафіксована зміна", "en": "observed change"},
    "result.origin.restored": {"uk": "результат попередньої операції; дію не повторювали", "en": "outcome of an earlier operation; the action was not repeated"},
    "result.origin.deleted": {"uk": "зафіксоване видалення", "en": "observed deletion"},
    "result.origin.unconfirmed": {"uk": "наслідок операції ще не підтверджено", "en": "the operation's effect is not yet confirmed"},
    "result.source_check": {"uk": "Перевірка вихідного коду під час операції: {status}", "en": "Source check at the time of the operation: {status}"},
    "result.check.passed": {"uk": "успішна; не повне приймання проєкту", "en": "passed; not full project acceptance"},
    "result.check.failed": {"uk": "виявлено помилку", "en": "failed"},
    "result.check.unavailable": {"uk": "недоступна", "en": "unavailable"},
    "result.check.not_checked": {"uk": "не виконувалася", "en": "not performed"},
    "result.state.current": {"uk": "Відповідає запису", "en": "Matches record"},
    "result.state.stale": {"uk": "Змінено після запису", "en": "Changed since recording"},
    "result.state.missing": {"uk": "Файла немає", "en": "File missing"},
    "result.state.unavailable": {"uk": "Стан недоступний", "en": "State unavailable"},
    "result.detail.current": {"uk": "Під час останньої перевірки стан відповідав запису. Перед відкриттям його буде звірено знову.", "en": "The last check matched the recorded state. It will be checked again before opening."},
    "result.detail.stale": {"uk": "Поточний стан відрізняється від зафіксованої ревізії. Попередній перегляд не є актуальним результатом.", "en": "Current state differs from the recorded revision. The earlier preview is not a current result."},
    "result.detail.missing": {"uk": "За цим точним шляхом файла немає. Інший файл зі схожою назвою не підставляється.", "en": "No file exists at this exact path. A similarly named file is not substituted."},
    "result.detail.deleted": {"uk": "Остання перевірка підтвердила видалення за цим точним шляхом. Вміст для перегляду відсутній.", "en": "The last check confirmed deletion at this exact path. There is no content to inspect."},
    "result.detail.unavailable": {"uk": "Актуальність файла не підтверджено. Оновіть стан перед переглядом.", "en": "Current file state is unconfirmed. Refresh its state before inspecting it."},
    "result.action.open": {"uk": "У редакторі", "en": "Open in editor"},
    "result.action.diff": {"uk": "Зміни", "en": "Changes"},
    "result.action.preview": {"uk": "Переглянути", "en": "Inspect"},
    "result.refresh": {"uk": "Оновити стан", "en": "Refresh state"},
    "result.checking": {"uk": "Звіряю стан файла…", "en": "Checking file state…"},
    "result.inspector": {"uk": "Перегляд результату", "en": "Result inspector"},
    "result.select_hint": {"uk": "Виберіть файл і дію. Перегляд не запускає програму та не підтверджує завершення завдання.", "en": "Select a file and an action. Inspection does not run the program or accept the task."},
    "result.content.file": {"uk": "Файл · {path}", "en": "File · {path}"},
    "result.content.diff": {"uk": "Зміни · {path}", "en": "Changes · {path}"},
    "result.content.draft": {"uk": "Чернетка · {path}", "en": "Draft · {path}"},
    "result.draft_note": {"uk": "Модель пропонує цей текст. Його ще не записано до файла.", "en": "The model is proposing this text. It has not been saved to the file."},
    "result.truncated_text": {"uk": "Перегляд обмежено {count} байтами UTF-8. Сам файл не змінено.", "en": "Preview limited to {count} UTF-8 bytes. The file itself is unchanged."},
    "result.action_unavailable": {"uk": "Цей файл зараз недоступний для перегляду. Оновіть його стан.", "en": "This file is currently unavailable for inspection. Refresh its state."},
    "result.diff_unavailable": {"uk": "Немає достатніх доказів попередньої ревізії для порівняння.", "en": "There is insufficient evidence of the earlier revision to show a comparison."},
    "result.preview_unavailable": {"uk": "Не вдалося безпечно показати цей файл. Вміст відсутній, змінився або перевищує обмеження перегляду.", "en": "This file could not be safely displayed. Its content is missing, changed, or exceeds the preview limit."},
    "result.save_failed_title": {"uk": "Не вдалося зберегти чати", "en": "Could not save chats"},
    "result.save_failed_close": {
        "uk": "Останні повідомлення та записи про результати роботи з файлами можуть бути втрачені. Закрити IDE попри це?",
        "en": "Recent messages and file result history may be lost. Close the IDE anyway?",
    },
    "result.scope_changed": {"uk": "Активний чат або завдання змінилося. Перегляд скасовано.", "en": "The active chat or task changed. Inspection was cancelled."},
    "result.outcome.replied": {"uk": "Відповідь надано", "en": "Reply provided"},
    "result.outcome.result_ready": {"uk": "Результат відповідає умовам цього кроку", "en": "The result meets this step's requirements"},
    "result.outcome.partial": {"uk": "Частковий результат", "en": "Partial result"},
    "result.outcome.blocked": {"uk": "Заблоковано", "en": "Blocked"},
    "result.outcome.needs_input": {"uk": "Потрібне уточнення", "en": "Input required"},
    "result.outcome.degraded": {"uk": "Результат з обмеженнями", "en": "Result with limitations"},
    "project_result.validation_unavailable": {"uk": "Підтвердження файлового результату недоступне.", "en": "File result evidence is unavailable."},
    "project_result.validation_stale": {"uk": "Зафіксовані файли змінилися або зникли: {paths}", "en": "Recorded files changed or disappeared: {paths}"},
    "project_result.validation_missing": {"uk": "Запитаний результат не має перевіреного файлового підтвердження: {paths}", "en": "The requested output has no verified task result: {paths}"},
    "runtime.loading": {"uk": "Завантажую вибрану модель…", "en": "Loading the selected model…"},
    "runtime.ready": {"uk": "Вибрана модель готова до роботи.", "en": "The selected model is ready."},
    "runtime.cancelled": {"uk": "Підготовку моделі скасовано.", "en": "Model preparation was cancelled."},
    "runtime.unavailable": {"uk": "Середовище виконання моделі недоступне.", "en": "The model runtime is unavailable."},
    "runtime.authentication_failed": {"uk": "Не вдалося підтвердити доступ до сервера моделі.", "en": "Access to the model server could not be authenticated."},
    "runtime.model_mismatch": {"uk": "Сервер не підтвердив вибрану модель.", "en": "The server did not confirm the selected model."},
    "runtime.model_not_loaded": {"uk": "Вибрану модель ще не завантажено.", "en": "The selected model is not loaded yet."},
    "runtime.startup_timeout": {"uk": "Час очікування готовності моделі вичерпано.", "en": "The model readiness wait timed out."},
    "runtime.startup_failed": {"uk": "Не вдалося запустити вибрану модель.", "en": "The selected model could not be started."},
    "runtime.invalid_endpoint": {"uk": "Адреса сервера моделі некоректна.", "en": "The model server address is invalid."},
    "runtime.invalid_response": {"uk": "Сервер повернув некоректні дані про готовність моделі.", "en": "The server returned an invalid model readiness response."},
    "runtime.selection_changed": {"uk": "Вибір моделі змінився. Попередню підготовку скасовано.", "en": "The model selection changed. The earlier preparation was cancelled."},
    "runtime.external_selected": {"uk": "Збережено вибраний сервер моделі; автоматичне перемикання вимкнено.", "en": "The selected model server is preserved; automatic switching is disabled."},
    "runtime.native_available": {"uk": "Вбудований рушій і локальна модель доступні для запуску.", "en": "The native runtime and local model are available to start."},
})

_PAIRS: list[tuple[str, str]] = [
    ("\u0424\u0430\u0439\u043b \u25be", "File \u25be"),
    ("\u041f\u0440\u0430\u0432\u043a\u0430 \u25be", "Edit \u25be"),
    ("\u0412\u0438\u0433\u043b\u044f\u0434 \u25be", "View \u25be"),
    ("\u0420\u0435\u0436\u0438\u043c \u25be", "Mode \u25be"),
    ("\u0410\u0433\u0435\u043d\u0442 \u25be", "Agent \u25be"),
    ("\u041c\u043e\u0434\u0435\u043b\u044c \u25be", "Model \u25be"),
    ("+ \u041d\u043e\u0432\u0438\u0439 \u0447\u0430\u0442", "+ New chat"),
    ("\u041d\u043e\u0432\u0438\u0439 \u0447\u0430\u0442", "New chat"),
    ("\u041d\u043e\u0432\u0438\u0439 \u0430\u0433\u0435\u043d\u0442", "New agent"),
    ("\u0427\u0410\u0422\u0418 \u0419 \u0410\u0413\u0415\u041d\u0422\u0418", "CHATS & AGENTS"),
    ("\u041a\u041e\u041d\u0422\u0415\u041a\u0421\u0422", "CONTEXT"),
    ("\u0410\u0413\u0415\u041d\u0422 \u0406 \u041c\u041e\u0414\u0415\u041b\u042c", "AGENT & MODEL"),
    ("\u041f\u0420\u041e\u0404\u041a\u0422", "PROJECT"),
    ("\u0406\u041d\u0421\u0422\u0420\u0423\u041c\u0415\u041d\u0422\u0418", "TOOLS"),
    ("\u0412\u0406\u0414\u041a\u0420\u0418\u0422\u0406 \u0412\u041a\u041b\u0410\u0414\u041a\u0418", "OPEN TABS"),
    ("\u0424\u0410\u0419\u041b\u0418", "FILES"),
    ("\u0417\u041c\u0406\u041d\u0418", "CHANGES"),
    ("\u0427\u0430\u0442\u0438", "Chats"),
    ("\u0410\u0440\u0445\u0456\u0432\u043d\u0456", "Archived"),
    ("\u0410\u043a\u0442\u0438\u0432\u043d\u0456", "Active"),
    ("\u041f\u043e\u0448\u0443\u043a\u2026", "Search\u2026"),
    ("\u041d\u0435\u043c\u0430\u0454 \u0432\u0456\u0434\u043a\u0440\u0438\u0442\u0438\u0445 \u0444\u0430\u0439\u043b\u0456\u0432", "No open files"),
    ("\u041d\u0456\u0447\u043e\u0433\u043e \u043d\u0435 \u0437\u043d\u0430\u0439\u0434\u0435\u043d\u043e", "Nothing found"),
    ("\u041f\u043e\u0440\u043e\u0436\u043d\u044f \u0441\u0435\u0441\u0456\u044f", "Empty session"),
    ("\u0412\u0418", "YOU"),
    ("\u0410\u0413\u0415\u041d\u0422", "AGENT"),
    ("\u2398 \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438", "\u2398 Copy"),
    ("\u21bb \u041f\u043e\u0432\u0442\u043e\u0440\u0438\u0442\u0438", "\u21bb Retry"),
    ("\u270e \u0420\u0435\u0434\u0430\u0433\u0443\u0432\u0430\u0442\u0438", "\u270e Edit"),
    ("\u25b6 \u041f\u0440\u043e\u0434\u043e\u0432\u0436\u0438\u0442\u0438", "\u25b6 Continue"),
    ("\u041d\u0430\u0434\u0456\u0441\u043b\u0430\u0442\u0438", "Send"),
    ("Напишіть повідомлення…", "Write a message…"),
    ("Хід роботи", "Activity"),
    ("Запит", "Request"),
    ("Копіювати журнал", "Copy activity log"),
    ("Копіювати виділене", "Copy selection"),
    ("Копіювати запит", "Copy request"),
    ("Копіювати цю відповідь", "Copy this response"),
    ("Копіювати код", "Copy code"),
    ("Копіювати весь код відповіді", "Copy all code in response"),
    ("Копіювати всю розмову", "Copy conversation"),
    ("Вставити в редактор", "Insert into editor"),
    ("Вставити в поле вводу", "Paste into composer"),
    ("Додати в чат як контекст", "Add to chat as context"),
    ("Вирізати", "Cut"), ("Копіювати", "Copy"), ("Вставити", "Paste"),
    ("Виділити все", "Select all"), ("Очистити поле", "Clear input"),
    ("Enter — надіслати · Shift+Enter — новий рядок", "Enter — send · Shift+Enter — new line"),
    ("\u0417\u0443\u043f\u0438\u043d\u0438\u0442\u0438", "Stop"),
    ("\u041d\u0430\u043b\u0430\u0448\u0442\u0443\u0432\u0430\u043d\u043d\u044f", "Settings"),
    ("\u0422\u0435\u0440\u043c\u0456\u043d\u0430\u043b", "Terminal"),
    ("\u0411\u0440\u0430\u0443\u0437\u0435\u0440", "Browser"),
    ("\u0421\u043a\u0456\u043b\u0438", "Skills"),
    ("\u041f\u0430\u043c'\u044f\u0442\u044c", "Memory"),
    ("\u0413\u043e\u0442\u043e\u0432\u043e", "Ready"),
    ("\u0412\u0438\u043a\u043e\u043d\u0430\u043d\u043e", "Completed"),
    ("\u041f\u0440\u0430\u0446\u044e\u0454\u2026", "Working\u2026"),
    ("\u0423 \u0447\u0435\u0440\u0437\u0456", "Queued"),
]

_STRINGS.update({
    "autonomy.queue_24_7": {"en": "Universal task queue 24/7", "uk": "Універсальна черга завдань 24/7"},
    "autonomy.queue_short": {"en": "24/7 queue", "uk": "черга 24/7"},
    "autonomy.queue_idle": {"en": "Waiting for queued tasks…", "uk": "Очікую завдання черги…"},
})

_UK_TO_EN = dict(_PAIRS)
try:
    catalog = json.loads(Path(__file__).with_name("locale_uk_en.json").read_text(encoding="utf-8"))
    for source, translated in catalog.items():
        _UK_TO_EN.setdefault(source, translated)
except (OSError, ValueError, AttributeError):
    LOG.warning("Could not load the interface translation catalog")

for entry in _STRINGS.values():
    _UK_TO_EN.setdefault(entry["uk"], entry["en"])
_EN_TO_UK = {en: uk for uk, en in reversed(tuple(_UK_TO_EN.items()))}
_CAPTION = re.compile(r"^(?P<leading>[^\w]*)(?P<label>.*?)(?P<trailing>[ ▾▸…:.]*)$", re.DOTALL)


def translate_text(text: str, target_lang: str | None = None) -> str:
    if not isinstance(text, str) or not text.strip():
        return text
    mapping = _UK_TO_EN if (target_lang or get_lang()) == "en" else _EN_TO_UK
    stripped = text.strip()
    translated = mapping.get(stripped)
    if translated is not None:
        return text.replace(stripped, translated, 1)
    match = _CAPTION.fullmatch(text)
    if match is not None:
        leading, label, trailing = match.groups()
        translated = mapping.get(label)
        if translated is not None:
            return leading + translated + trailing
    return text


def tr(key: str, *, target_lang: str | None = None, **values) -> str:
    """Translate a trusted UI message ID, then format named display values.

    English and Ukrainian are the current supported interface languages.
    Missing entries in future catalogs fall back to English, then Ukrainian.
    Do not pass user content, prompts, paths or protocol values as message IDs.
    """
    lang = target_lang or get_lang()
    entry = _STRINGS.get(key)
    template = (entry.get(lang) or entry.get("en") or entry.get("uk") or key
                if entry else translate_text(key, lang))
    return template.format(**values) if values else template


_WIDGET_INIT = tk.Widget.__init__
_WIDGET_CONFIGURE = tk.Widget.configure
_WM_TITLE = tk.Wm.wm_title
_MENU_ADD = tk.Menu.add
_NOTEBOOK_ADD = ttk.Notebook.add
_NOTEBOOK_TAB = ttk.Notebook.tab
_TREE_HEADING = ttk.Treeview.heading
_TOPLEVEL_INIT = tk.Toplevel.__init__


def _localized_options(options, widget):
    if (not isinstance(options, dict) or not isinstance(options.get("text"), str)
            or getattr(widget, "_ui_preserve_text", False)):
        return options
    widget._ui_source_text = options["text"]
    return {**options, "text": translate_text(options["text"])}


def _widget_init(self, master, widgetName, cnf=None, kw=None, extra=()):
    _WIDGET_INIT(self, master, widgetName, _localized_options(cnf or {}, self),
                 _localized_options(kw or {}, self), extra)


def _widget_configure(self, cnf=None, **kw):
    return _WIDGET_CONFIGURE(self, _localized_options(cnf, self),
                             **_localized_options(kw, self))


def _wm_title(self, string=None):
    if not isinstance(string, str):
        return _WM_TITLE(self, string)
    self._ui_source_title = string
    return _WM_TITLE(self, translate_text(string))


def _menu_add(self, itemType, cnf=None, **kw):
    options = {**(cnf or {}), **kw}
    source = options.get("label")
    if isinstance(source, str):
        options["label"] = translate_text(source)
    result = _MENU_ADD(self, itemType, options)
    if isinstance(source, str):
        sources = self.__dict__.setdefault("_ui_menu_sources", {})
        sources[self.index("end")] = (source, options["label"])
    return result


def _track_column(widget, attr, key, option, options):
    source = options.get(option)
    if isinstance(source, str):
        widget.__dict__.setdefault(attr, {})[key] = source
        options[option] = translate_text(source)


def _notebook_add(self, child, **kw):
    _track_column(self, "_ui_tabs", str(child), "text", kw)
    return _NOTEBOOK_ADD(self, child, **kw)


def _notebook_tab(self, tab_id, option=None, **kw):
    if "text" in kw:
        child = self.tabs()[self.index(tab_id)]
        _track_column(self, "_ui_tabs", child, "text", kw)
    return _NOTEBOOK_TAB(self, tab_id, option, **kw)


def _tree_heading(self, column, option=None, **kw):
    _track_column(self, "_ui_headings", column, "text", kw)
    return _TREE_HEADING(self, column, option, **kw)


def apply_to_widget_tree(root: tk.Misc | None, target_lang: str | None = None) -> None:
    if root is None or not root.winfo_exists():
        return
    lang = target_lang or get_lang()
    pending = [root]
    while pending:
        widget = pending.pop()
        pending.extend(child for child in widget.winfo_children()
                       if not isinstance(child, tk.Toplevel))
        source = getattr(widget, "_ui_source_text", None)
        if source is not None:
            translated = translate_text(source, lang)
            if widget.cget("text") != translated:
                _WIDGET_CONFIGURE(widget, text=translated)
        title = getattr(widget, "_ui_source_title", None)
        if title is not None:
            _WM_TITLE(widget, translate_text(title, lang))
        if isinstance(widget, tk.Menu):
            sources = getattr(widget, "_ui_menu_sources", {})
            end = widget.index("end")
            for index in range((end + 1) if end is not None else 0):
                if widget.type(index) in ("tearoff", "separator"):
                    continue
                current = widget.entrycget(index, "label")
                source, rendered = sources.get(index, (current, current))
                if current != rendered:
                    source = current
                translated = translate_text(source, lang)
                if translated != current:
                    widget.entryconfigure(index, label=translated)
                sources[index] = (source, translated)
            widget._ui_menu_sources = sources
        elif isinstance(widget, ttk.Notebook):
            for child in widget.tabs():
                source = getattr(widget, "_ui_tabs", {}).get(child)
                if source is not None:
                    _NOTEBOOK_TAB(widget, child, text=translate_text(source, lang))
        elif isinstance(widget, ttk.Treeview):
            for column, source in getattr(widget, "_ui_headings", {}).items():
                try:
                    _TREE_HEADING(widget, column, text=translate_text(source, lang))
                except tk.TclError:
                    pass


def register_window(win: tk.Misc | None) -> None:
    if win is None or win in _OPEN_WINDOWS:
        return
    _OPEN_WINDOWS.add(win)

    def unregister(event):
        if event.widget is win:
            _OPEN_WINDOWS.discard(win)

    win.bind("<Destroy>", unregister, add="+")


def notify_all_windows(target_lang: str | None = None) -> None:
    lang = target_lang or get_lang()
    for window in tuple(_OPEN_WINDOWS):
        try:
            if not window.winfo_exists():
                _OPEN_WINDOWS.discard(window)
                continue
            apply_to_widget_tree(window, lang)
            window.event_generate(LANGUAGE_CHANGED)
        except tk.TclError:
            LOG.debug("Could not refresh the interface language for a window", exc_info=True)


def _toplevel_init(self, *args, **kwargs):
    _TOPLEVEL_INIT(self, *args, **kwargs)
    register_window(self)


tk.Widget.__init__ = _widget_init
tk.Widget.configure = tk.Widget.config = _widget_configure
tk.Wm.wm_title = tk.Wm.title = _wm_title
tk.Menu.add = _menu_add
ttk.Notebook.add = _notebook_add
ttk.Notebook.tab = _notebook_tab
ttk.Treeview.heading = _tree_heading
tk.Toplevel.__init__ = _toplevel_init


_STRINGS.update({
    "guardian.review_title": {"uk": "Guardian — перевірка скіла", "en": "Guardian — skill review"},
    "guardian.review_notice": {"uk": "Перегляньте повний вміст. Статична перевірка не гарантує безпечність. Дозвіл діє лише для цього файлу та поточного сеансу IDE.", "en": "Review the complete content. Static checks do not guarantee safety. Approval is limited to this file and IDE session."},
    "guardian.approve_session": {"uk": "Довіряти в цьому сеансі", "en": "Approve for this session"},
    "guardian.reject": {"uk": "Відхилити", "en": "Reject"},
    "guardian.skill_changed": {"uk": "Guardian: скіл змінено або заблоковано. Оновіть список.", "en": "Guardian: skill changed or blocked. Reload the list."},
    "guardian.skill_not_approved": {"uk": "Guardian: скіл не дозволено. Перевірте його в панелі скілів.", "en": "Guardian: skill not approved. Review it in the Skills panel."},
})

_STRINGS.update({
    "guardian.tool_review_title": {"uk": "Guardian — запуск власного інструмента", "en": "Guardian — custom tool execution"},
    "guardian.tool_review_notice": {"uk": "Код та аргументи нижче буде передано ізольованому контейнеру. За відсутності налаштованого Sandbox виконання блокується.", "en": "The code and arguments below will be passed to an isolated container. Execution is blocked if the sandbox is not configured."},
    "guardian.approve_once": {"uk": "Дозволити один запуск", "en": "Approve one execution"},
})

_STRINGS.update({
    "guardian.blocked_bundles": {"uk": "Guardian: заблоковані пакети (до 256): {count}. Файли залишено на диску; виконання через Skills заборонено.", "en": "Guardian: blocked bundles (up to 256): {count}. Files remain on disk; use through Skills is denied."},
})

_STRINGS.update({
    "guardian.quarantine_title": {"uk": "Guardian — переміщення заблокованого пакета", "en": "Guardian — relocate blocked bundle"},
    "guardian.quarantine_action": {"uk": "Перемістити в карантин", "en": "Move to quarantine"},
    "guardian.quarantine_confirm": {"uk": "Перемістити весь пакет з {path} у локальне сховище поза проєктом? Файли не видаляються. Це не системний антивірусний карантин.", "en": "Move the entire bundle from {path} into local storage outside the project? Files are not deleted. This is not OS antivirus quarantine."},
    "guardian.quarantine_failed": {"uk": "Guardian: переміщення не підтверджено. Перевірте стан файлів; автоматичного копіювання або видалення немає.", "en": "Guardian: relocation not confirmed. Inspect file state; no automatic copying or deletion is performed."},
    "guardian.quarantine_saved": {"uk": "Guardian: пакет переміщено до {path}. Збережено запис походження.", "en": "Guardian: bundle relocated to {path}. Origin receipt retained."},
})

_STRINGS.update({
    "guardian.import_zip": {"uk": "Імпорт Skill ZIP", "en": "Import Skill ZIP"},
    "guardian.import_confirm": {"uk": "Перевірити завантажений ZIP без виконання? Приймаються лише текстові Skills. Після імпорту потрібен окремий дозвіл користувача.", "en": "Inspect the downloaded ZIP without executing it? Only text-only Skills are accepted. Separate human approval is required after import."},
    "guardian.import_blocked": {"uk": "Guardian заблокував імпорт. Архів не активовано; оригінал залишено без змін.", "en": "Guardian blocked the import. The archive was not activated; the original is unchanged."},
    "guardian.import_done": {"uk": "Skill перевірено та імпортовано. Для використання потрібен окремий дозвіл.", "en": "Skill inspected and imported. Separate approval is required before use."},
    "guardian.center": {"uk": "Центр безпеки Guardian", "en": "Guardian Security Center"},
    "guardian.center_notice": {"uk": "Блокування операцій за поточний сеанс IDE (до 200 подій). Це не загальносистемний моніторинг.", "en": "Operation blocks in this IDE session (up to 200 events). This is not system-wide monitoring."},
    "guardian.center_empty": {"uk": "Немає зареєстрованих блокувань запуску.", "en": "No recorded launch blocks."},
    "guardian.center_refresh": {"uk": "Оновити журнал", "en": "Refresh history"},
    "guardian.npm_install": {"uk": "Встановити перевірені npm-пакети", "en": "Install reviewed npm packages"},
    "guardian.npm_install_confirm": {"uk": "Встановити нове дерево node_modules із зафіксованих архівів registry.npmjs.org без запуску скриптів? Закрий інші процеси, які змінюють проєкт. Наявні залежності не призначені для заміни.", "en": "Install a fresh node_modules tree from locked registry.npmjs.org archives without running scripts? Close other processes that modify the workspace. Existing dependencies are not intended to be replaced."},
    "guardian.npm_install_running": {"uk": "Guardian: підготовка перевірених npm-пакетів.", "en": "Guardian: staging reviewed npm packages."},
    "guardian.npm_install_done": {"uk": "Guardian: встановлено {checked}/{total} перевірених пакетів без запуску скриптів. Це не гарантія безпеки виконання.", "en": "Guardian: installed {checked}/{total} reviewed packages without running scripts. This is not a guarantee of execution safety."},
    "guardian.npm_audit": {"uk": "Перевірити npm-архіви", "en": "Audit npm archives"},
    "guardian.npm_audit_confirm": {"uk": "Завантажити архіви з registry.npmjs.org відповідно до lock-файлу для перевірки? Реєстр отримає запити з назвами пакетів. Встановлення та виконання не відбуватимуться.", "en": "Download locked archives from registry.npmjs.org for inspection? The registry receives package-name requests. Nothing will be installed or executed."},
    "guardian.npm_audit_running": {"uk": "Guardian: перевірка npm-архівів виконується.", "en": "Guardian: npm archive audit running."},
    "guardian.npm_audit_done": {"uk": "Guardian: перевірено {checked}/{total} архівів. Це не перевірка встановлених файлів і не дозвіл на встановлення.", "en": "Guardian: reviewed {checked}/{total} archives. Installed files are not verified; installation is not authorized."},
    "guardian.npm_audit_blocked": {"uk": "Guardian: аудит не пройдено ({checked}/{total}): {reason}.", "en": "Guardian: audit not passed ({checked}/{total}): {reason}."},
    "guardian.npm_audit_stale": {"uk": "Guardian: робочий проєкт змінився; результат попереднього аудиту не застосовано.", "en": "Guardian: workspace changed; previous audit result not applied."},
})

_STRINGS.update({
    "guardian.npm_installed_audit": {"uk": "Звірити встановлені npm-файли", "en": "Compare installed npm files"},
    "guardian.npm_installed_confirm": {"uk": "Завантажити зафіксовані архіви з registry.npmjs.org та порівняти їх із файлами встановлених пакетів? Реєстр отримає запити з назвами пакетів. Файли не будуть змінені, встановлені або виконані.", "en": "Fetch locked archives from registry.npmjs.org and compare them with installed package files? The registry receives package-name requests. Nothing is modified, installed or executed."},
    "guardian.npm_installed_done": {"uk": "Guardian: звірено файли пакетів із {checked}/{total} архівів. Це разова перевірка; сторонні пакети відхиляються. Командні обгортки та запуск не сертифіковано.", "en": "Guardian: compared package files against {checked}/{total} archives. Point-in-time check; unlocked packages are rejected. Generated shims and execution are not certified."},
})


_STRINGS.update({
    "computer.title": {"uk": "Керування комп’ютером", "en": "Computer Control"},
    "computer.windows_only": {"uk": "Керування комп’ютером доступне лише у Windows.", "en": "Computer Control is available only on Windows."},
    "computer.review": {"uk": "Guardian — підтвердити одну дію", "en": "Guardian — approve one action"},
    "computer.intro": {"uk": "Виберіть одне вікно (у браузері — поточну активну вкладку). Лише локальна Native-модель, повний режим, окремий інтерактивний хід. Не вибирайте вікна з секретами.", "en": "Select one window (in a browser, the active tab). Native local model, full mode and a separate interactive turn only. Never select a window containing secrets."},
    "computer.refresh": {"uk": "Оновити вікна", "en": "Refresh windows"},
    "computer.grant": {"uk": "Дозволити вибрану ціль", "en": "Grant selected target"},
    "computer.stop": {"uk": "Зупинити / передати керування", "en": "Stop / return control"},
    "computer.select": {"uk": "Виберіть вікно зі списку.", "en": "Select a window from the list."},
    "computer.grant_prompt": {"uk": "Дозволити агенту вибрану ціль на один хід (до 15 хв)? Кожне читання й дія потребують окремого підтвердження. Вміст може потрапити в локальний контекст моделі; не дозволяйте доступ до секретів.", "en": "Grant this target for one turn (up to 15 min)? Each read and action requires separate approval. Content may enter local model context; do not allow access to secrets."},
    "computer.unavailable": {"uk": "Ціль або дозволи недоступні. Перевірте локальну Native-модель, активний чат, повний режим і доступність UI Automation.", "en": "Target or permission unavailable. Check native local model, active chat, full mode, and UI Automation availability."},
    "computer.active": {"uk": "АКТИВНО — введіть завдання нижче", "en": "ACTIVE — enter the task below"},
    "computer.selecting": {"uk": "Перевірка вибраної цілі…", "en": "Verifying selected target…"},
    "computer.stopped": {"uk": "ЗУПИНЕНО — керує користувач", "en": "STOPPED — user control"},
    "computer.revoked": {"uk": "ДОЗВІЛ ВІДКЛИКАНО — зупиніть сеанс перед новим завданням.", "en": "GRANT REVOKED — stop the session before a new task."},
    "computer.finishing": {"uk": "Завершується вже допущена операція; нові заблоковані.", "en": "Previously admitted operation finishing; new actions blocked."},
    "computer.journal": {"uk": "Журнал сеансу (без вмісту)", "en": "Session journal (no content)"},
    "computer.turn_active": {"uk": "Локальне керування: лише вибрана ціль.", "en": "Local desktop control: selected target only."},
    "computer.tool_ok": {"uk": "Керування: {tool} — отримано стан.", "en": "Desktop: {tool} — state obtained."},
    "computer.tool_failed": {"uk": "Керування: {tool} — не підтверджено.", "en": "Desktop: {tool} — not confirmed."},
    "computer.unconfirmed": {"uk": "Керування припинено: виконання або потрібний результат не підтверджено. Перевірте ціль вручну.", "en": "Desktop control stopped: execution or intended result not confirmed. Inspect the target manually."},
    "computer.busy": {"uk": "Спочатку зупиніть поточний хід агента.", "en": "Stop the current agent turn first."},
})

_STRINGS.update({
    "computer.image_notice": {"uk": "Перевірте точний знімок. Він буде переданий лише локальній Native-моделі. Якщо видно приватні дані або секрети, відхиліть.", "en": "Review this exact image before sending it to the local Native model. Reject if private data or secrets are visible."},
})

_STRINGS.update({
    "computer.task": {"uk": "Завдання для локального агента (без історії чату)", "en": "Local agent task (not in chat history)"},
    "computer.run": {"uk": "Виконати в дозволеній цілі", "en": "Run on approved target"},
    "computer.use_panel": {"uk": "Активне керування ПК. Введіть завдання у панелі Computer Control або зупиніть сеанс.", "en": "Desktop control reserved. Enter the task in Computer Control or stop the session."},
})

_STRINGS.update({
    "setup.intro": {
        "uk": "Перевіримо комп’ютер, виберемо модель або продовжимо без неї. Додаткові програми встановлюються лише за вашим рішенням.",
        "en": "Check your computer, select a model or continue without one. Optional software is installed only with your approval."
    },
    "setup.continue_without": {
        "uk": "До IDE без моделі",
        "en": "Continue to IDE"
    },
    "setup.recommended": {
        "uk": "Рекомендований шлях",
        "en": "Recommended setup"
    },
    "setup.cancel_tip": {
        "uk": "Зупинити наступні кроки. Поточне встановлення пакета може завершитися; встановлені файли не відкочуються.",
        "en": "Stop further steps. A package installation already running may finish; installed files are not rolled back."
    },
    "setup.recommended_tip": {
        "uk": "Перевірити обов’язкові бібліотеки й перейти до вибору моделі. Без автоматичного встановлення сторонніх програм.",
        "en": "Review required libraries and proceed to model selection. No automatic optional system software installation."
    },
    "setup.hardware_ready": {
        "uk": "Обладнання перевірено. Оберіть модель або продовжте без неї.",
        "en": "Hardware checked. Select a model or continue without one."
    },
    "setup.winget_missing": {
        "uk": "winget недоступний; доступні ручні способи встановлення.",
        "en": "winget unavailable; manual installation options remain."
    },
    "setup.tools": {
        "uk": "Додаткові програми",
        "en": "Optional programs"
    },
    "setup.nothing_to_install": {
        "uk": "Немає доступних відсутніх компонентів для встановлення.",
        "en": "No missing installable components."
    },
    "setup.confirm_title": {
        "uk": "Підтвердження налаштування",
        "en": "Confirm setup"
    },
    "setup.confirm_tools": {
        "uk": "Встановити або відкрити сторінки цих компонентів: {items}? Це може потребувати мережі та системних дозволів.",
        "en": "Install or open download pages for: {items}? This may require network access and system permissions."
    },
    "setup.checked_results": {
        "uk": "Успішні операції: {done} з {total}. Стан перевірено повторно.",
        "en": "Successful operations: {done} of {total}. Status rechecked."
    },
    "setup.runtime_unavailable": {
        "uk": "Автовстановлення рушія недоступне. Продовжте до IDE та налаштуйте сумісний локальний сервер.",
        "en": "Automatic runtime installation unavailable. Continue to the IDE and configure a compatible local server."
    },
    "setup.memory_unavailable": {
        "uk": "Недостатньо доступної пам’яті для моделі. Виберіть меншу або пропустіть крок.",
        "en": "Not enough available memory for the model. Choose a smaller one or skip."
    },
    "setup.disk_unavailable": {
        "uk": "Недостатньо підтвердженого вільного місця для завантаження моделі та запасу.",
        "en": "Not enough confirmed free disk space for the model and headroom."
    },
    "setup.confirm_model": {
        "uk": "Налаштувати {model} (приблизно {size} ГБ ваг плюс рушій за потреби)? Потрібен інтернет; мережеву роздачу та платежі не вмикаємо.",
        "en": "Set up {model} (about {size} GB of weights plus runtime if needed)? Internet required; resource sharing and payments stay off."
    },
    "setup.repair_first": {
        "uk": "Спочатку перевірте відсутні обов’язкові бібліотеки. Інші програми необов’язкові.",
        "en": "Review missing required libraries first. Other programs are optional."
    },
    "setup.review_model": {
        "uk": "Перевірте модель та підтвердьте завантаження або продовжте до IDE.",
        "en": "Review the model and approve the download, or continue to the IDE."
    },
    "setup.stopped": {
        "uk": "Зупинено. Завершені встановлення збережено. Можна повторити або продовжити.",
        "en": "Stopped. Completed installations retained. Retry or continue."
    },
    "setup.stopping": {
        "uk": "Зупиняю наступні кроки; очікую завершення поточної операції.",
        "en": "Stopping further steps; waiting for the current operation to finish."
    },
    "setup.save_failed": {
        "uk": "Не вдалося зберегти налаштування: {detail}",
        "en": "Could not save settings: {detail}"
    },
    "setup.owner_busy": {
        "uk": "Спочатку завершіть або зупиніть активний запит.",
        "en": "Finish or stop the active request first."
    }
})

_STRINGS.update({
    "settings.search_sections": {
        "uk": "Пошук розділів",
        "en": "Find a section"
    },
    "settings.no_sections": {
        "uk": "Нічого не знайдено",
        "en": "No matching sections"
    },
    "settings.save_failed": {
        "uk": "Не вдалося зберегти зміни. Попередні налаштування залишено.",
        "en": "Could not save changes. Previous settings retained."
    },
    "settings.setup_wizard": {
        "uk": "Майстер першого запуску",
        "en": "First-run setup"
    },
    "settings.network_not_ready": {
        "uk": "CodeMesh і NeuralMesh: публічна роздача ресурсів та оплата CHPOK ще недоступні. Налаштування участі з’являться після перевірки реального диспетчера.",
        "en": "CodeMesh and NeuralMesh: public sharing and CHPOK payments are not available yet. Participation controls require verified runtime admission."
    }
})

_STRINGS.update({"setup.existing_runtime": {"uk": "Модель уже підключено. Для зміни використовуйте Хаб моделей; майстер не запускатиме другий рушій.", "en": "A model is already connected. Use Models Hub to change it; setup will not start a second engine."}})

_STRINGS.update({"setup.checking_environment": {"uk": "Ще перевіряю бібліотеки та програми. Можна продовжити до IDE без моделі.", "en": "Still checking libraries and programs. You can continue to the IDE without a model."}})

_STRINGS.update({
  "rust.models": {
    "uk": "AI-МОДЕЛІ · ЖИВА ТЕЛЕМЕТРІЯ",
    "en": "AI MODELS · LIVE TELEMETRY"
  },
  "rust.repair_wait": {
    "uk": "Черга оброблена; очікування повторного виправлення",
    "en": "Queue processed; awaiting repair round"
  },
  "rust.model.unknown": {
    "uk": "не підтверджено",
    "en": "unverified"
  },
  "rust.model.disabled": {
    "uk": "мережу вимкнено",
    "en": "network disabled"
  },
  "rust.model.waiting": {
    "uk": "очікування / watchdog",
    "en": "waiting / watchdog"
  },
  "rust.model.generating": {
    "uk": "генерує",
    "en": "generating"
  },
  "rust.model.working": {
    "uk": "запит / завантаження",
    "en": "request / loading"
  },
  "rust.model.error": {
    "uk": "помилка",
    "en": "error"
  },
  "rust.model.stopped": {
    "uk": "процес зупинено",
    "en": "process stopped"
  },
  "rust.model.cancelled": {
    "uk": "запит скасовано",
    "en": "request cancelled"
  },
  "rust.model.incomplete": {
    "uk": "неповна відповідь",
    "en": "incomplete response"
  },
  "rust.model.responded": {
    "uk": "відповідь отримано",
    "en": "response received"
  },
  "rust.model.last_reply": {
    "uk": "остання відповідь",
    "en": "last response"
  },
  "rust.model.health_counts": {"uk": "Відомо моделей: {known} · проблемні (2+ поспіль): {unreliable} · карантин: {quarantined} · готові до повтору: {recoverable} · відновлень: {recovered}", "en": "Known models: {known} · repeated failures (2+): {unreliable} · quarantined: {quarantined} · retry eligible: {recoverable} · recoveries: {recovered}"},
  "rust.model.health_failures": {"uk": "Невдалих запитів: {failed} · порожніх: {empty} · неповних: {incomplete} · недоступність: {unavailable}", "en": "Failed requests: {failed} · empty: {empty} · incomplete: {incomplete} · unavailable: {unavailable}"},
  "rust.model.health_model": {"uk": "Оцінка {model}: невдалих {failed} · повних відповідей {successes} · поспіль {streak}", "en": "Health {model}: failed {failed} · complete replies {successes} · streak {streak}"},
  "rust.model.health_retry": {"uk": "Повтор {model} через {seconds} с", "en": "Retry {model} in {seconds}s"},
  "rust.model.catalog_ready": {"uk": "каталог оновлено", "en": "catalog refreshed"},
  "rust.group.discovery": {"uk": "DISCOVERY · ПОШУК І ДОПУСК", "en": "DISCOVERY · SEARCH AND ADMISSION"},
  "rust.group.local": {"uk": "ЛОКАЛЬНА МОДЕЛЬ", "en": "LOCAL MODEL"},
  "rust.group.cloud": {"uk": "ДОПУЩЕНІ ХМАРНІ API ТА МОДЕЛІ", "en": "ADMITTED CLOUD APIs AND MODELS"},
  "rust.group.review": {"uk": "ДОПОМІЖНА РЕВІЗІЯ", "en": "AUXILIARY REVIEWS"},
  "rust.access.translation": {"uk": "Допущено · публічний код і ревізія", "en": "Admitted · public code and review"},
  "rust.access.review": {"uk": "Допущено до ревізії · переклад ще не підтверджено", "en": "Admitted for review · translation not yet confirmed"},
  "rust.access.protected": {"uk": "Захищений допуск · нейтральні завдання", "en": "Protected admission · neutral tasks"},
  "rust.access.pending": {"uk": "Очікує допуску", "en": "Pending admission"},
  "rust.model.catalog_names": {"uk": "Доступні моделі: {count}", "en": "Eligible models: {count}"},
  "rust.model.pending_name": {"uk": "Очікує: {name} · {endpoint}", "en": "Pending: {name} · {endpoint}"},
  "rust.model.discovery_counts": {"uk": "Сканувань: {scans} · допущено API: {apis} · знайдено кандидатів: {candidates}", "en": "Scans: {scans} · admitted APIs: {apis} · candidates: {candidates}"},
  "rust.model.discovery_directories": {"uk": "Каталоги: {sources}/2 · адрес (до дедуплікації): {endpoints} · адрес у черзі ревізії: {reviews} · допусків із відповіддю: {admitted}", "en": "Directories: {sources}/2 · endpoints before deduplication: {endpoints} · review queue endpoints: {reviews} · verified admissions: {admitted}"},
  "rust.model.discovery_evidence": {"uk": "Знайдено адрес API: {endpoints} · нових допусків із реальною відповіддю: {verified}", "en": "API endpoints found: {endpoints} · new admissions with real replies: {verified}"},
  "rust.model.discovery_protected": {"uk": "Захищені ревізори: {admitted} · повтор після паузи: {backoff}", "en": "Protected reviewers: {admitted} · retry backoff: {backoff}"},
  "rust.model.discovery_admission": {"uk": "Очікують допуску: {pending} · повтор після паузи: {backoff}", "en": "Pending admission: {pending} · retry backoff: {backoff}"},
  "rust.model.discovery_requests": {"uk": "Пошукових запитів: {total} · успішних: {ok}", "en": "Search requests: {total} · successful: {ok}"},
  "rust.model.discovery_last": {"uk": "Останнє сканування: {seconds} с тому", "en": "Last scan: {seconds}s ago"},
  "rust.model.loaded": {
    "uk": "модель завантажено",
    "en": "model loaded"
  },
  "rust.model.counts": {
    "uk": "Відповіді {responses} · помилки {failed} · обрано {selected}",
    "en": "Responses {responses} · errors {failed} · selected {selected}"
  },
  "rust.model.translation_count": {
    "uk": "Відповідей на міграцію: {count}",
    "en": "Translation responses: {count}"
  },
  "rust.model.last": {
    "uk": "Остання відповідь {seconds} с тому",
    "en": "Last response {seconds}s ago"
  },
  "rust.model.no_data": {
    "uk": "Очікування фактичних даних",
    "en": "Waiting for actual telemetry"
  },
  "rust.model.events": {
    "uk": "ОСТАННІ ПОДІЇ МОДЕЛЕЙ",
    "en": "RECENT MODEL EVENTS"
  }
})

_STRINGS.update({
  "rust.model.open_log": {"uk": "Відкрити журнал · LIVE", "en": "Open log · LIVE"},
  "rust.dependency_stats": {"uk": "Cargo успішно (окремо): {cargo} · Транспільовано та META: {transpiled}", "en": "Cargo passed (separate): {cargo} · Transpiled and META: {transpiled}"},
  "rust.cargo_outcomes": {"uk": "Cargo: потребують перевірки {eligible} · помилки {failed} · блок {blocked} · скасовано {cancelled}", "en": "Cargo: eligible {eligible} · failed {failed} · blocked {blocked} · cancelled {cancelled}"},
  "rust.model.copy_debug": {"uk": "Копіювати для відладки", "en": "Copy debug report"},
  "rust.model.debug_copied": {"uk": "Діагностику скопійовано. Можна вставити в чат.", "en": "Diagnostics copied. Ready to paste into chat."},
  "rust.model.debug_copy_failed": {"uk": "Не вдалося скопіювати діагностику", "en": "Could not copy diagnostics"},
  "rust.model.follow_log": {"uk": "Стежити за кінцем", "en": "Follow tail"},
  "rust.model.log_unavailable": {"uk": "Журнал ще недоступний", "en": "Log not yet available"},
  "rust.api_search": {"uk": "Пошук API", "en": "Search APIs"},
  "rust.api_col_endpoint": {"uk": "Адреса API", "en": "API endpoint"},
  "rust.api_col_provider": {"uk": "Провайдер", "en": "Provider"},
  "rust.api_col_permission": {"uk": "Дозвіл", "en": "Permission"},
  "rust.api_col_status": {"uk": "Стан", "en": "Status"},
  "rust.api_show_all": {"uk": "Усі збережені API", "en": "All stored APIs"},
  "rust.api_recovery_authorization": {"uk": "Потрібен дозволений доступ; повторна перевірка пізніше", "en": "Authorized access required; recheck later"},
  "rust.api_recovery_free_access": {"uk": "Перевірити наявність безкоштовного доступу", "en": "Recheck free access"},
  "rust.api_recovery_quota": {"uk": "Пауза за квотою провайдера", "en": "Provider quota cooldown"},
  "rust.api_recovery_catalog": {"uk": "Оновлення каталогу моделей", "en": "Refresh model catalog"},
  "rust.api_recovery_format": {"uk": "Перевірка сумісності формату запиту", "en": "Recheck request compatibility"},
  "rust.api_recovery_dns": {"uk": "Повторне DNS-розпізнавання", "en": "Resolve DNS again"},
  "rust.api_recovery_tls": {"uk": "Повторна захищена TLS-перевірка", "en": "Retry verified TLS"},
  "rust.api_recovery_security": {"uk": "Блокування небезпечного підключення", "en": "Unsafe connection blocked"},
  "rust.api_recovery_reconnect": {"uk": "Нове з'єднання після паузи", "en": "Reconnect after cooldown"},
  "rust.api_recovery_model": {"uk": "Карантин моделі, інші працюють", "en": "Model quarantine; others continue"},
  "rust.api_recovery_recheck": {"uk": "Повторна фонова перевірка", "en": "Background recheck"},
  "rust.model.quality_score": {"uk": "Якість {model}: {score}% · спостережень: {samples}", "en": "Quality {model}: {score}% · observations: {samples}"},
  "rust.model.discovery_registry": {"uk": "Реєстр: {total} · допущено: {admitted} · очікує: {pending}", "en": "Registry: {total} · admitted: {admitted} · pending: {pending}"},
  "rust.model.discovery_more_reasons": {"uk": "Інші категорії помилок: {count} (див. таблицю API)", "en": "Other error categories: {count} (see API table)"},
  "rust.api_col_models": {"uk": "Моделі", "en": "Models"},
  "rust.api_col_reason": {"uk": "Причина / перевірка", "en": "Reason / check"},
  "rust.api_permission": {"uk": "Автоматично використовувати після перевірки", "en": "Automatically use after verification"},
  "rust.api_permission_hint": {"uk": "Дозвіл збережено. До успішної перевірки робочі запити не надсилаються.", "en": "Permission saved. Work requires successful admission."},
  "rust.api_permission_error": {"uk": "Не вдалося зберегти дозвіл", "en": "Unable to save permission"},
  "rust.api_status_disabled": {"uk": "Вимкнено", "en": "Disabled"},
  "rust.api_status_offline": {"uk": "Без мережі", "en": "Offline"},
  "rust.api_status_pending": {"uk": "Очікує тесту", "en": "Awaiting test"},
  "rust.api_status_ready": {"uk": "Перевірено", "en": "Verified"},
  "rust.api_status_retry": {"uk": "Очікує відновлення", "en": "Awaiting recovery"},
  "rust.model.probe_pass": {
    "uk": "Тест відповіді: пройдено",
    "en": "Response probe: passed"
  },
  "rust.model.probe_failed": {
    "uk": "Тест відповіді: помилка",
    "en": "Response probe: failed"
  },
  "rust.model.probe_unexpected": {
    "uk": "Тест: неочікувана відповідь",
    "en": "Probe: unexpected response"
  }
})


_STRINGS.update({
  "rust.activity.open": {"uk": "AI Live Activity · Відкрити", "en": "AI Live Activity · Open"},
  "rust.activity.follow": {"uk": "Автопрокручування", "en": "Follow live events"},
  "rust.activity.notice": {"uk": "Реальні події та доступні фрагменти відповідей. Приватні міркування і локальний код не записуються.", "en": "Real events and available response previews. Private reasoning and local code are not logged."},
  "rust.activity.empty": {"uk": "Подій цієї моделі ще немає.", "en": "No events from this model yet."}
})
