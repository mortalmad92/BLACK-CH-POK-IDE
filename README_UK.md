# BlackChpok IDE 3.1.0

[English](README.md) | **Українська**

**Автономне AI-середовище розробки та децентралізований обчислювальний вузол** із вбудованим C/CUDA рушієм llama.cpp, 76+ вбудованими інструментами розробника, локальним RAG, голосовим керуванням, вбудованим Live Browser та блокчейном **BlackChpok Chain ($CHPOK)**.

## Повний перелік реальних можливостей
- **Вбудований рушій LLM та Vision (lackchpok_ide/native/, ision.py, model_caps.py)**: Прямий запуск .gguf моделей у відеопам'яті NVIDIA CUDA / RPC / CPU без сторонніх серверів, автоматичне підключення проєкторів зору mmproj, повне вивантаження VRAM при закритті та чистий вивід у консоль.
- **Миттєвий перемикач моделей у шапці та Хаб (header_bar.py, model_hub.py, providers.py)**: Перемикання в 1 клік між доданими локальними GGUF-моделями та налаштованими хмарними API (OpenAI, Anthropic, Gemini, DeepSeek, OpenRouter, Groq, xAI, Ollama, LM Studio).
- **Автономний AI-агент та 76+ вбудованих інструментів (gent.py, gent_tools.py, st_index.py, live_edit.py, hmr.py)**: Точкове редагування файлів, індексація символів AST, перевірка синтаксису Python, гаряче оновлення коду та нормалізація параметрів виклику.
- **Черга завдань, планувальник і субагенти (queue_engine.py, utonomous.py, planner.py, cloud_agents.py)**: Багатокрокові плани виконання, фонова черга задач із живим підхопленням змін із диска (queue.json) та паралельна оркестрація субагентів.
- **Вбудований Live Browser та CDP (rowser_panel.py, live_preview.py, cdp.py, dom_bridge.py, web_ai.py)**: Перегляд сайтів усередині IDE, інспекція DOM-дерева та CSS-стилів, читання логів консолі, перевірка адаптивності й автокліки.
- **Комп'ютерний зір та керування ОС (screenshot.py, imaging.py, pp_control.py)**: Знімки всього екрана й окремих областей, автопідстановка останнього скріншота, кадрування, сітка координат, візуальне порівняння та керування вікнами ОС.
- **Захищений термінал і Git (	erminal.py, shell_session.py, command_guard.py, git_repo.py, changes_panel.py)**: Безпечна оболонка з фільтром небезпечних команд, візуальна статистика змін, робота з гілками та коммітами.
- **Локальний RAG, голос та самонавчання (
ag.py, oice.py, selflearning.py, self_diagnostics.py, in_app_audit.py)**: Офлайн-пошук по коду, PDF і DOCX, голосові команди, пам'ять досвіду та вбудований автоаудит інструментів.
- **Редактор коду та двомовний інтерфейс (editor.py, syntax.py, outline_panel.py, palette.py, hidpi.py, i18n.py)**: Підсвітка синтаксису, структура символів, палітра команд (Ctrl+P), HiDPI та українська/англійська мови.
- **Блокчейн BlackChpok Chain ($CHPOK) та Zero-IP P2P (swarm_mesh.py, swarm_p2p.py, dht_discovery.py, wallet_dialog.py)**: Криптографія Ed25519 (chpok1...), TOTP 2FA, Windows Hello/Passkey, шифроване сховище AES-GCM, Proof-of-Inference майнінг (>= 6 GB VRAM), ліміт 21,000,000  із халвінгом, ChronoHashClock, BlockhashReplayGuard, ForkLockoutConsensus, ShredRelayTree, ParallelAccountScheduler та пошук пірів через Mainline DHT.

## Швидкий запуск
- Клонування: git clone https://github.com
- Встановлення: python -m venv .venv && .venv\Scripts\activate && pip install -r requirements.txt
- Запуск: python main.py
