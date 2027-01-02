# Як відновлювати дизайн BlackChpok IDE у Rust

**Рішення власника.** Python/Tk у гілках main і STABLE є еталоном дизайну та взаємодії для кожного екрана. Перенеси цей дизайн у нативний Rust. Якщо стара Rust-версія відрізняється візуально, відтворюй Python-версію. Зберігай чинні перевірки безпеки й підтвердження дій.

Інструкція для ChatGPT, який продовжує роботу в [RUST](https://github.com/mortalmad92/BLACK-CH-POK-IDE/tree/RUST). Читай разом із [AGENTS.md](../AGENTS.md) та [передачею роботи](blackchpok_handoff.md). Працюй із поточною ревізією. Збережи локальні зміни користувача.

## Що відкрити перед зміною екрана

1. Перевір `git status -sb`, `git fetch origin`, `git log -1 --oneline` і тести для відповідної ревізії. Порівняй історичні версії потрібного модуля в main і STABLE. Для старих файлів використовуй `git show origin/STABLE:шлях` або `git archive` у тимчасову папку. Працюй у RUST.
2. Відкрий самі зображення з таблиці. Для вигляду і взаємодії орієнтуйся на **Python/Tk**. У [старій реалізації Rust](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/40d155931fb66121775cc0b65c0cdcb255c8cdd8/rust/native_menu/src/blackchpok_workspace.rs) шукай придатні функції, шрифти, розрахунки геометрії та тести. Перевір сумісність із поточними API й обмеженнями. Зберігай походження запозиченого коду.
3. Запусти актуальну збірку й порівняй той самий стан, мову, тему, масштаб та розміри. Екран з історією, порожній проєкт і відкритий файл мають різну композицію. Коли середовище чату не дає запустити програму, вкажи, які саме перевірки залишилися невиконаними.

## Карта еталонів

| Сценарій та зображення | Що відновити | Де працювати в RUST |
| --- | --- | --- |
| [Робоча область](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/40d155931fb66121775cc0b65c0cdcb255c8cdd8/docs/ui-redesign/15-logo-atom.png) і [широкий екран](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/40d155931fb66121775cc0b65c0cdcb255c8cdd8/docs/tk-reference/main-explorer.png) | Логотип, графітові поверхні, м’ятні акценти, дві верхні смуги, рейка з підписами, ліва панель, агент, редактор та нижній статус. Зберігай розміри, вибрані користувачем. | src/blackchpok_main.rs, blackchpok_workbench.rs, blackchpok_visual.rs, blackchpok_preferences.rs |
| [Історія](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/40d155931fb66121775cc0b65c0cdcb255c8cdd8/docs/ui-redesign/10-chat-history.png) і [активна задача](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/40d155931fb66121775cc0b65c0cdcb255c8cdd8/docs/ui-redesign/09-chat-reference.png) | Новий чат, пошук, історія, архів, картки, підтверджені результати, прогрес виконаних кроків, дії й поле введення внизу. Показуй лише доступні події, діагностику та метрики. | src/blackchpok_conversations.rs, blackchpok_queue_panel.rs, blackchpok_agent_worker.rs |
| [Світлий редактор](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/40d155931fb66121775cc0b65c0cdcb255c8cdd8/docs/ui-redesign/08-light-editor.png), [відкриття](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/40d155931fb66121775cc0b65c0cdcb255c8cdd8/docs/ui-redesign/02-quick-open.png), [пошук](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/40d155931fb66121775cc0b65c0cdcb255c8cdd8/docs/ui-redesign/03-search.png) | Вкладки файлів, рядки, підсвічування синтаксису, пошук, повернення до стартових карток. Зміна файлу має зберігати перевірки ревізій, чернеток і підтверджень. | src/blackchpok_editor.rs, blackchpok_verification.rs |
| [Моделі](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/40d155931fb66121775cc0b65c0cdcb255c8cdd8/docs/ui-redesign/06-models.png), [налаштування](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/40d155931fb66121775cc0b65c0cdcb255c8cdd8/docs/ui-redesign/07-settings.png) | Вкладки, реальне обладнання, каталог і фільтр, перевірка сумісності, вибір моделі. Розділяй вибір, перевірку й запуск. | src/blackchpok_model_hub.rs, blackchpok_host_memory.rs, blackchpok_preferences.rs |
| [Завдання](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/40d155931fb66121775cc0b65c0cdcb255c8cdd8/docs/ui-redesign/05-task-center.png), [термінал](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/40d155931fb66121775cc0b65c0cdcb255c8cdd8/docs/ui-redesign/04-terminal.png), [Chain](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/40d155931fb66121775cc0b65c0cdcb255c8cdd8/docs/ui-redesign/11-chain-dark.png) | Показуй фактичні стани служб, черги та дозволених операцій. Залишай незалежні ролі й перевірку повноважень. | src/blackchpok_queue_panel.rs, blackchpok_review_cabinet.rs, blackchpok_service_observation.rs |

Джерело поведінки — [blackchpok_ide у main](https://github.com/mortalmad92/BLACK-CH-POK-IDE/tree/143591b59d6bd0758375c6528d3c10d47bda05ee/blackchpok_ide) та [у STABLE](https://github.com/mortalmad92/BLACK-CH-POK-IDE/tree/40d155931fb66121775cc0b65c0cdcb255c8cdd8/blackchpok_ide). Простеж виклики від main_window.py до chat_list_panel.py, chat_panel.py, chat_activity_ribbon.py, workspace_geometry.py, theme.py та відповідного модуля. Старі коментарі й окремі невикористані класи можуть описувати іншу версію екрана.

## Як переносити

- Вибери одну незавершену дію, доведи її від кнопки до перевіреного результату, потім переходь до наступної. Усі нові модулі, утиліти й тести пиши на Rust. Використовуй наявні eframe/egui, сховище, чергу й захищені операції. Python залишається в історії. Не додавай інтерпретатор, міст, запуск старої програми або перенесення старих даних.
- Під’єднуй кнопки до справжніх функцій. Не вигадуй листування, прогрес, баланс, активну модель чи стан мережі. Не вставляй скриншот як інтерфейс. Якщо функція недоступна, поясни причину. Не замінюй її кнопкою без дії.
- Користуйся ключами в languages/en та languages/uk. Зберігай тему, мову, розкладку, робочі файли, непідтверджений текст та джерело даних. Вибір історичного чату не запускає задачу. Архів не видаляє історію. Обробляй довгі операції поза потоком малювання.
- Не виводь вміст приватних чатів, файлів, ключів або моделей у журнали CI, публічні скриншоти чи тестові дані. Для демонстрації створи окрему тимчасову робочу папку.

## Як перевірити та передати результат

1. Додай регресійний тест, виконай `cargo test --locked`, `cargo build --release --locked --bin blackchpok` і `git diff --check`. Для змінених компонентів виконай додаткові профільні тести. Вкажи пропущені перевірки.
2. Перевір у вікні 1390×931 і на моніторі 3440×1440. Перемкни EN/UK, темну, світлу й чорну теми. Перевір, що підписи й меню вміщаються, поле введення досяжне, скрол не перекриває кнопок, панелі змінюють ширину. Закрий і відкрий програму, перевір збережені параметри.
3. Для чату перевір створення в обраному проєкті, повторне відкриття, пошук, архівування, повернення, відмову запису й збереження чернетки. Для редактора перевір вибір файлу, пошук, зміну зовнішньої ревізії та відмову при конфлікті. Не зараховуй запуск EXE як перевірку функцій.
4. Покажи знімок фактичного вікна поруч із відповідним еталоном. Перелічи помітні розбіжності. Якщо доступний тільки код, не заявляй про візуальну відповідність.
5. Публікуй у RUST, не переписуй main і STABLE. При локальному оновленні синхронізуй C:\BlackChpokIDE\source через fast-forward, збережи попередню збірку, онови змінені EXE, мовні ресурси, REVISION.txt і SHA256SUMS.txt. Не перезаписуй користувацькі файли. Якщо відкрита чернетка, дочекайся штатного закриття без втрати даних. Вкажи перевірену ревізію, результати та невирішені питання.
