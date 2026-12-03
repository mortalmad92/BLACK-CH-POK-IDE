# BlackChpok IDE 3.1.0

[English](README.md) | **Українська**

**Автономне AI-середовище розробки та децентралізований обчислювальний вузол** із вбудованим C/CUDA рушієм `llama.cpp`, 63+ вбудованими інструментами розробника, **рушієм безкінечного контексту 65.5K (NEUROMESH + RAG + Хроніка чату)**, безперервним виконанням багатоетапних задач, голосовим керуванням, вбудованим Live Browser та блокчейном **BlackChpok Chain (`$CHPOK`)**.

## Повний перелік можливостей (185 модулів)
- **Безкінечний контекст та безперервний автономний цикл (`agent.py`, `longchat.py`, `memory_bridge.py`, `rag_engine.py`)**: Робоче вікно **65 536 токенів (`~65.5K`)** з автоматичним розвантаженням при досягненні **62%** заповнення одразу в довгострокову пам'ять **NEUROMESH**, локальний **RAG** (FTS5 + векторний індекс) та **Хроніку чату**, а також безперервне поетапне виконання складних задач до маркера `[ЗАВЕРШЕНО]`.
- **Вбудований рушій LLM та Vision (`blackchpok_ide/native/`, `vision.py`, `model_caps.py`)**: Прямий запуск `.gguf`-моделей у відеопам'яті NVIDIA CUDA / RPC / CPU без сторонніх серверів, автоматичне підключення проєкторів зору `mmproj`, повне вивантаження VRAM при закритті та чистий вивід у консоль.
- **Миттєвий перемикач моделей у шапці та Хаб (`header_bar.py`, `model_hub.py`, `providers.py`)**: Перемикання в 1 клік між доданими локальними GGUF-моделями та налаштованими хмарними API (OpenAI, Anthropic, Gemini, DeepSeek, OpenRouter, Groq, xAI, Ollama, LM Studio).
- **Автономний AI-агент, скіли та саморозширення (`agent.py`, `agent_tools.py`, `skills.py`, `extensions.py`, `ast_index.py`, `live_edit.py`, `hmr.py`)**: Точкове редагування файлів, індексація символів AST, перевірка синтаксису Python, гаряче оновлення коду, виявлення файлів `SKILL.md` та створення власних Python-інструментів.
- **Черга завдань, планувальник і субагенти (`queue_engine.py`, `autonomous.py`, `planner.py`, `cloud_agents.py`)**: Багатокрокові плани виконання, фонова черга задач із живим підхопленням змін із диска (`queue.json`) та паралельна P2P Map-Reduce оркестрація субагентів.
- **Вбудований Live Browser та CDP (`browser_panel.py`, `live_preview.py`, `cdp.py`, `dom_bridge.py`, `web_ai.py`)**: Перегляд сайтів усередині IDE, інспекція DOM-дерева та CSS-стилів, читання логів консолі, перевірка адаптивності й автокліки.
- **Комп'ютерний зір та керування ОС (`screenshot.py`, `imaging.py`, `app_control.py`)**: Знімки всього екрана й окремих областей, автопідстановка останнього скріншота, кадрування, сітка координат, візуальне порівняння та керування вікнами ОС.
- **Захищений термінал і Git (`terminal.py`, `shell_session.py`, `command_guard.py`, `git_repo.py`, `changes_panel.py`)**: Безпечна оболонка з фільтром небезпечних команд, візуальна статистика змін, робота з гілками та коммітами.
- **Локальний RAG, голос та самонавчання (`rag.py`, `voice.py`, `selflearning.py`, `self_diagnostics.py`, `in_app_audit.py`)**: Офлайн-пошук по коду, PDF і DOCX, голосові команди, безперервне самонавчання з діалогів і правок коду (`TurnFacts` + `record_turn`) та автоматична діагностика при запуску.
- **Редактор коду та двомовний інтерфейс (`editor.py`, `syntax.py`, `outline_panel.py`, `palette.py`, `hidpi.py`, `i18n.py`)**: Підсвітка синтаксису, структура символів, палітра команд (`Ctrl+P`), HiDPI та українська/англійська мови.
- **Блокчейн BlackChpok Chain (`$CHPOK`) та Zero-IP P2P (`swarm_mesh.py`, `swarm_p2p.py`, `dht_discovery.py`, `wallet_dialog.py`)**: Криптографія Ed25519 (`chpok1...`), TOTP 2FA, Windows Hello/Passkey, шифроване сховище AES-GCM, Proof-of-Inference майнінг (`>= 6 GB VRAM`), ліміт `21,000,000 $CHPOK` із халвінгом, `ChronoHashClock`, `BlockhashReplayGuard`, `ForkLockoutConsensus`, `ShredRelayTree`, `ParallelAccountScheduler` та пошук пірів через Mainline DHT.

## Швидкий запуск
- Клонування: `git clone https://github.com`
- Встановлення: `python -m venv .venv && .venv\Scripts\activate && pip install -r requirements.txt`
- Запуск: `python main.py`
