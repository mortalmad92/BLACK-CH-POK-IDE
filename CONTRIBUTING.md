Contributing to BlackChpok IDE (EN)

Start or resume by reading [AGENTS.md](AGENTS.md), the [canonical project status](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/integration/design-and-blockchain/docs/PROJECT_STATUS.md), then the relevant [Master Roadmap](docs/MASTER_ROADMAP.md) sections. The same handoff applies to every AI provider and human contributor; verify its live branch, source SHA, PR and CI before editing. Use [coordination issue #17](https://github.com/mortalmad92/BLACK-CH-POK-IDE/issues/17) as the fallback pointer for a stale checkout.



Thank you for your interest in developing BlackChpok IDE—an autonomous AI development environment and decentralized computing node based on C/CUDA llama.cpp. It features over 63 agent tools, an extended context system (NEUROMESH + Local RAG), and the BlackChpok Chain ($CHPOK) network.



1\. Quick Start and Environment



• Requirements: Windows 10/11 (x64), Linux, or macOS; Python 3.11+; PowerShell 7.7.0+ (on Windows); optionally an NVIDIA GPU (with at least 6 GB VRAM) and Node.js.

• Setup: Clone the repository, create a virtual environment, install dependencies via `requirements.txt`, and run a diagnostic check (`python -X utf8 main.py --selftest`). Full guidelines—covering code style, localization (`i18n.py`), architecture (from agent modules and `agent\_tools.py` to `swarm\_mesh.py` and P2P nodes), security requirements for sensitive data, and the Pull Request process—can be found directly within the repository files.



2\. PR Structure and Commits



1\. Continue the existing working branch and base recorded in the project status. A new conversation is not a reason to branch from `main`; create another branch only when the task needs it and coordinate the scope first.

2\. Use clear, descriptive "Conventional Commits."

3\. Choose targeted tests or local checks for the changed behavior and existing acceptance gates. Record exact commands, tested revision, results and limitations in the PR; do not repeat passed checks for unchanged scope without a concrete reason.

4\. Checkpoint coherent changes and partial work as described in AGENTS.md. Update `docs/project_state.json`, regenerate `docs/PROJECT_STATUS.md` with `python tools/project_state.py --render`, and validate with `python tools/project_state.py --check`. Verify remote publication before handing off; neither local validation nor an unpushed patch is a saved GitHub checkpoint.



Contributing to BlackChpok IDE (UA)

Починайте або відновлюйте роботу з [AGENTS.md](AGENTS.md), [канонічного стану проєкту](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/integration/design-and-blockchain/docs/PROJECT_STATUS.md), потім відповідних розділів [Master Roadmap](docs/MASTER_ROADMAP.md). Цей порядок однаковий для всіх AI-провайдерів і людей: перед змінами звірте актуальні гілку, SHA коду, PR і CI. [Координаційне issue #17](https://github.com/mortalmad92/BLACK-CH-POK-IDE/issues/17) — резервний вказівник для застарілої копії.



Дякуємо за інтерес до розвитку BlackChpok IDE — автономного AI-середовища розробки та децентралізованого обчислювального вузла на базі C/CUDA llama.cpp, понад 63 інструментів агента, розширеного контексту (NEUROMESH + Local RAG) та мережі BlackChpok Chain ($CHPOK).



1\. Швидкий старт та середовище



• Вимоги: Windows 10/11 (x64), Linux або macOS; Python 3.11+; PowerShell 7.7.0+ (на Windows); опціонально NVIDIA GPU (від 6 GB VRAM) та Node.js.

• Налаштування: клонуйте репозиторій, створіть віртуальне середовище, встановіть залежності через requirements.txt та виконайте перевірку діагностикою (python -X utf8 main.py --selftest). Повний текст правил оформлення коду, роботи з локалізацією (i18n.py), архітектури (від модулів агента та agent\_tools.py до swarm\_mesh.py та P2P-вузлів), вимог безпеки ключових даних та процесу Pull Request доступний безпосередньо у вихідному файлі репозиторію.



2\. Коротко про структуру PR та коміти



1\. Продовжуйте наявну робочу гілку з базою, записаною в стані проєкту. Нова розмова не є причиною створювати гілку від `main`; інша гілка потрібна лише за обґрунтованої потреби завдання та після координації обсягу роботи.

2\. Використовуйте зрозумілі Conventional Commits.

3\. Обирайте цільові тести або локальні перевірки для зміненої поведінки й наявних критеріїв приймання. У PR записуйте точні команди, перевірену ревізію, результати та обмеження; не повторюйте успішні перевірки незміненого обсягу без конкретної причини.

4\. Зберігайте завершені пакети змін і незавершену роботу за правилами AGENTS.md. Оновіть `docs/project_state.json`, згенеруйте `docs/PROJECT_STATUS.md` командою `python tools/project_state.py --render` і перевірте узгодженість через `python tools/project_state.py --check`. Перед передачею роботи підтвердьте публікацію на GitHub; локальна перевірка чи неопублікований patch не є збереженим GitHub checkpoint.

