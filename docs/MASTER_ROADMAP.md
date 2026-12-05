# BLACKCHPOK — єдина дорожня карта / Master roadmap

**Зріз: 2026-12-05.** Гілка інтеграції: `integration/design-and-blockchain`. Документ є єдиним реєстром вимог, а не оголошенням готового mainnet.

## Як читати відсотки

Оцінки інженерної готовності приблизні, не відсотки написаних рядків коду та не результат формального аудиту. Шкала: 0% — лише задум; 25% — прототип; 50% — суттєва реалізація, але відсутні критичні компоненти; 75% — інтегровано, потрібні практичні перевірки; 100% — виконані всі критерії приймання, включно з реальними тестами на цільових ОС. Проміжні значення — експертна оцінка. Усі оцінки нижче необхідно уточнювати на основі доказів, не підвищувати автоматично від кількості тестів. Позначати окремо код, модульні тести, інтеграційні тести та фізичні випробування.

## 1. Єдиний репозиторій, незалежні продукти

- **BlackChpok IDE**: автономне локальне AI-середовище, також Compute Node за явною згодою користувача.
- **BlackChpok Chain**: незалежний headless сервер без Tk, IDE, GPU та моделей; спільна версійована логіка консенсусу й RPC для обох клієнтів.
- **BlackChpok Light Node**: окремий інстальований клієнт (пакет `light_node/`) для CPU-only ПК, із фоновим сервісом та необов'язковим легким GUI гаманця; не вимагає IDE.
- Один репозиторій, один набір протоколів, одна історія мережі, сумісні гаманці. Не дублювати реалізації консенсусу або гаманця між клієнтами. Роздільні пакети та релізні артефакти дозволені; декілька локальних копій IDE не є вимогою продукту.
- Windows, Linux, macOS; ARM/старі x86 та 32-bit лише після перевірки сумісності runtime і бібліотек. Dell Optiplex 740 — кандидат на реальний тест, без обіцянки неперевірених мінімальних ресурсів.
- Тимчасові Git worktree не видаляти, доки не перевірені локальні зміни, залежності, дані та резервні копії. Не переносити реальні секрети до репозиторію. Для переходу до однієї робочої копії зберегти Git metadata, створити власне середовище залежностей та перевірити запуск перед очищенням. Не видаляти дані користувача.

## 2. Реєстр готовності

| ID | Напрям | Оцінка | Доказ / що залишилось |
|---|---|---:|---|
| IDE-01 | Редизайн робочого простору | 80% | Інтегрована оболонка та UI-тести; перевірити всі вікна, іконки, дублікати, теми, доступність |
| IDE-02 | Автономний агент і багатокрокові завдання | 65% | agent_runtime, task lifecycle, runner; реальні довгі локальні задачі, відновлення після збоїв |
| IDE-03 | MCP, lazy tool router, бюджет контексту | 75% | semantic_router, tool_router; реальний контекст 16k/32k, без переповнення та втрати інструментів |
| IDE-04 | RAG, NEUROMESH, персистентна пам'ять | 65% | memory_bridge, локальний індекс; crash-safe Rust/Mycelial Context Mesh та якість retrieval не підтверджені повністю |
| IDE-05 | Model Hub, runtime, провайдери, Vision | 75% | Локальна 14B модель завантажувалась; точні метрики, ресурсні ліміти, всі ОС |
| IDE-06 | Редактор, пошук, terminal, preview, inline edit | 70% | Існуючі функції та оболонка; перевірка реальних проєктів, Ctrl+K, усіх кнопок |
| IDE-07 | Пакування, перший запуск, мультиплатформність | 50% | Скрипти встановлення; чистий запуск на трьох ОС, тест відновлення налаштувань |
| SEC-01 | OWNER/MEMBER, 2FA, локальне/Drive сховище | 85% | Підтверджені резервні копії та авторизація; тест відновлення на іншому ПК, завершення аудиту |
| SEC-02 | HISTORY, NEW_MEMBER, контрольна точка, репетиція | 90% | Реальні звіти BACKUP_VERIFIED, STAGED_ROTATION_VERIFIED, OPENING_STATE_REHEARSAL_VERIFIED; повна активація окремо |
| CHAIN-01 | Незалежний сервер та локальний RPC | 55% | chain_server, chain_control; повний wallet/compute RPC, restart, підключення клієнтів |
| CHAIN-02 | Консенсус v2, фінальність, захист від розгалуження | 25% | consensus_rehearsal: лише підписані перекази в пам'яті, без мережевої фінальності |
| CHAIN-03 | Атомарне збереження і міграція | 45% | ledger_disk, підписаний початковий стан; журнал переходу, rollback-safe activation, відновлення після падіння |
| CHAIN-04 | Спільні гаманці, реальні перекази, квитанції | 40% | Legacy wallet і review-only light wallet; підтверджений баланс, nonce, fees, broadcast, історія у v2 |
| NET-01 | P2P, DHT, discovery | 45% | IPv4 Mainline DHT і LAN, кореляція відповідей; підписані peer records, IPv6, постійний routing, міжмережеві тести |
| NET-02 | NAT/CGNAT, encrypted transport, relay | 20% | Старі STUN/UPnP; authenticated transport, реальний hole punching та обмежений relay не підтверджено |
| NET-03 | Anti-Sybil / незалежні оператори | 15% | Локальна single-instance lease; мережеве admission, proof-of-service і collusion resistance відсутні |
| GPU-01 | Виявлення GPU, sharing, scheduling | 45% | Legacy GPU probe/розподіл задач; справжній контроль навантаження, пріоритет локального користувача, Linux/macOS |
| GPU-02 | Віддалена генерація локальної моделі | 35% | Старий /swarm/infer; усунути fallback-заглушку, обов'язкові підписи, точний backend usage, opt-in |
| GPU-03 | Proof-of-Inference і винагорода за GPU | 20% | Старий self-mint та евристики не достатні; незалежне підтвердження, квитанції та settlement v2 |
| LIGHT-01 | Автономний легкий клієнт | 35% | Незалежний CLI, Ed25519 challenge, package; автозапуск, трей, reconnect, headless service, вимірювання RAM/CPU |
| LIGHT-02 | Одна нода на ПК | 45% | Фіксований loopback lease; тести ОС та серверна унікальність, VM/Sybil не вирішені |
| LIGHT-03 | Кабінет гаманця Light Node | 35% | Tk, encrypted PKCS#8 key, адреса, чернетка; backup/recovery, balance та live transfer відсутні |
| LIGHT-04 | Діагностика інтернету та корисності | 35% | Signed 64 KiB probe, RTT, variation, success; upload, relay receipts, observers, вимірювання WAN |
| LIGHT-05 | Синхронізація, мережеве обслуговування 24/7 | 15% | Reachability prototype; header/finality proofs, обмін блоками, bounded sync, reconnect, relay та фізичний тест |
| LIGHT-06 | Винагороди за підтверджені хвилини | 15% | Калькулятор бюджету; незалежні докази, унікальність minute receipts, batch settlement відсутні |
| ECON-01 | Токеноміка 20 років | 45% | Integer budget prototype; simulation, governance approval, fees, інтеграція в консенсус |
| QA-01 | Тести, аудит, реальний глобальний запуск | 30% | 536/536 підтверджено на e6c947d; пізніші звіти локальних операцій успішні, але повний новий suite і WAN/24h не підтверджені |

**Стан mainnet: НЕ ГОТОВИЙ.** Жодна оцінка вище не дозволяє активацію. Загальний відсоток не обчислюється простим середнім: без консенсусу, реального PoI, мережевої безпеки і settlement навіть готовий UI не робить екосистему придатною до production.

## 3. Незмінні вимоги до IDE

- Інтуїтивний інтерфейс без дубльованих елементів; список чатів ліворуч; окремі вікна Models Hub, Terminal, Tasks, Search; переміщення, зміна розміру та відновлення геометрії після перезапуску. Оновлені іконки, відсутність перекреслених назв, справжня робота кожної кнопки.
- Спочатку стабілізація UI, потім глибока оптимізація агента. Локальна модель реально виконує тестові завдання, не зовнішній агент замість неї. Черга, нумерація, pause/resume/cancel, inline edit, контроль виконання та перевірка результатів у браузері/файлах.
- Модульний tool router, lazy MCP schema loading, контроль контексту, локальний RAG, crash-safe пам'ять NEUROMESH, автозапуск моделі/MCP, прозорі логи без секретів.
- Підтримка локальних моделей і сумісних провайдерів; збереження функціональності, відсутність заглушок і фіктивних success status.

## 4. Compute Network — головна функція

1. Користувач явно дозволяє роздачу ресурсів та конкретної локальної моделі; не копіювати ваги моделі іншим без дозволу. Надавати доступ до inference API, а не до диска або приватного workspace.
2. Підписані запити з унікальним job ID, model identity/hash, повним digest запиту, лімітом токенів, deadline і політикою конфіденційності; не відсилати приватний контекст без згоди.
3. GPU/VRAM, backend, фактичні output tokens, TTFT, decode tok/s, час та ресурси вимірювати з реального inference runtime; відрізняти оцінки та вимірювання. Немає моделі — чесна помилка, нуль винагороди.
4. Обмеження одночасних завдань, VRAM/compute budget, пріоритет локальної роботи, pause/resume, backpressure, захист від DoS.
5. Незалежна перевірка job receipt, anti-replay, anti-wash mining, challenge/audit sampling, контроль змови. Ed25519 підпис підтверджує автора, не сам факт GPU-обчислення; модель/токени/швидкість не можна довести лише самозвітом.
6. Відокремити реальні обчислення від економічного settlement. Винагорода лише за підтверджену корисну роботу, а не idle GPU чи текст-заглушку. Скасовані/відхилені завдання не оплачуються повторно.
7. Приймання: два фізичні ПК, різні мережі; один запитує, другий генерує своєю моделлю; незалежна перевірка, одна фіналізована винагорода, обидва клієнти бачать однаковий баланс.

### 4.1. Global Context Mesh і паралельні субагенти (нові вимоги, не реалізація)

| ID | Напрям | Оцінка | Доказ / що залишилось |
|---|---|---:|---|
| GPU-04 | Координатор розподілених AI-субагентів | 25% | Legacy fan-out у swarm_p2p; потрібні DAG залежностей, capability routing, leased jobs, retries, локальна перевірка результатів |
| GPU-05 | Пріоритет власника GPU та ізоляція паралельних сесій | 10% | Legacy pause state існує, але не узгоджено з усіма запитами; admission scheduler, backend slots, KV-cache reservation і вимірювання затримки відсутні |
| GPU-06 | Приватний Global Context Mesh на базі NEUROMESH | 10% | Є локальний контекст та P2P-запити; немає scoped context packets, versioned project snapshots, remote patch validation та access control |

- Локальний deterministic orchestrator зберігає роль координатора (головна модель локальна або віддалена залежно від режиму), формує DAG задач із залежностями, делегує лише незалежні частини (код, тести, рев'ю, діагностика). Не розподіляти один autoregressive token stream між випадковими моделями через WAN. Не обіцяти прискорення послідовних задач.
- Вибір субагента за capabilities: model/version, backend, фактична швидкість на схожих задачах, доступний context/slot, очікувані queue/TTFT/latency, вартість CHPOK, надійність. Якщо offload не дає очікуваної вигоди або мережа недоступна — локальний fallback лише в Hybrid за наявності моделі; у Network Only pause/queue з чесним статусом. Обмежити fan-out та recursion depth, дедлайни, cancellation, retries, idempotent settlement.
- Один процес inference за можливості спільно використовує ваги завантаженої моделі для кількох незалежних sequences; KV-cache кожного запиту окремий. llama.cpp parallel slots / continuous batching використовувати лише після runtime capability detection і перевірки фактичного контексту кожного slot. Не ділити VRAM за відсотком як гарантію compute quota. Паралельність може зменшити tok/s одного користувача, збільшити TTFT та KV memory; не завантажувати другу копію моделі автоматично.
- Режими роздачі: OFF за замовчуванням; idle-only (рекомендовано для 12GB VRAM); adaptive sharing (лише перевірені spare slots, VRAM headroom, обмежений context/output, low-priority queue); dedicated worker за явною згодою. Один централізований scheduler для локального чату, агента й remote jobs; локальні запити завжди пріоритетні. При появі локальної роботи — припинити admission, за можливості cooperative cancel/checkpoint remote job, перенаправити або завершити за коротким бюджетом. Не вбивати inference server, не втрачати локальний контекст. Якщо backend не підтримує безпечне переривання, використовувати idle-only з короткими обмеженими remote jobs або відмовляти в sharing; абсолютна відсутність затримки не гарантується. Не обіцяти точне resume KV після перенесення на іншу модель.
- Global Context Mesh — приватна версійована пам'ять конкретного проєкту, не глобальна база чужого коду або спільний KV-cache. NEUROMESH/RAG залишають master context локально. Передавати лише мінімальний схвалений context packet: job ID, snapshot/commit hash, relevant snippets, symbols, interfaces, dependencies, allowed files, acceptance tests. Відокремлювати проєкти та користувачів; secrets, .env, credentials, history, private files не передавати автоматично. Transport encryption не захищає plaintext від самого виконавця; приватні задачі — локально або довіреним вузлам.
- Субагент повертає структурований результат (patch/diff, base snapshot, test evidence, usage receipt), не отримує прямого доступу до ПК, shell або workspace координатора. Координатор перевіряє conflicts, prompt injection, небезпечний код, застосовує дозволені патчі, запускає локальні тести в обмеженому середовищі. Відхилити stale або неперевірений результат; оплата лише за визначеними правилами підтвердженої роботи.
- Приймання: один реальний проєкт із паралельними незалежними підзадачами на фізично різних вузлах; порівняти local-only / swarm end-to-end time, correctness, network overhead, локальний TTFT/tok/s, VRAM, context isolation, cancellation та reconnect. На GPU-провайдері одночасно виконати власну задачу і чужий запит, підтвердити збереження контексту й пріоритет власника; при відсутності spare capacity remote request має бути відкладений/відхилений, а не спричиняти OOM. Немає заглушок і оплати непідтверджених результатів.

### 4.2. Compute Marketplace — мережевий підбір, зусилля та обіг CHPOK

| ID | Напрям | Оцінка | Доказ / що залишилось |
|---|---|---:|---|
| GPU-07 | Latency-aware / throughput-aware вибір субагентів | 30% | `compute_market.py` (5148e09), детермінований preview ranking; потрібні DHT capabilities, незалежні виміри, scheduler і реальні WAN тести |
| GPU-08 | Режими зусилля, fan-out, бюджет і UI | 20% | Quote preview та ліміти 2/4/8/16; потрібні UI, DAG scheduler, atomic reservation, cancellation і recovery |
| ECON-02 | Оплата обчислень та обіг між гаманцями | 15% | Integer quote та aggregate preview; немає escrow/consensus settlement, verified receipts та live transfer |
| ECON-03 | Utility CHPOK, зовнішнє поповнення, сумісність бірж | 5% | Вимоги; немає активованої мережі, біржового лістингу або депозитного API |

- DHT знаходить кандидатів, а не вимірює географічну близькість. Використовувати signed peer capabilities, активні RTT/jitter/availability probes, перевірені фактичні prefill/decode tok/s для моделі та схожих контекстів, queue/TTFT, context/slot availability, relay overhead, task-quality history і quoted price. Не довіряти лише самозвіту. Прогнозувати повний час завершення (queue + RTT + transfer + prefill + decode + validation); відсіяти невідповідні, зайняті, ненадійні та надто дорогі вузли. Вибирати найкращий end-to-end час, а не найменший ping. Зберігати резервних кандидатів з інших failure domains; не розкривати місцезнаходження користувача.
- Режими допомоги: Local-only (0 віддалених задач), Low (до 2), Medium (до 4), High (до 8), Maximum (до 16). Це запропоновані soft ceilings, а не обов'язкова кількість; реальний fan-out обмежують незалежність DAG задач, доступні slots, budget, latency, consent та ресурси. Можливі великі DAG з багатьма хвилями задач. За замовчуванням paid offload вимкнений до явної згоди.
- Кабінет показує поточний підтверджений баланс, зарезервовані кошти, доступний баланс, очікувану вартість та гарантовану верхню межу перед запуском, кількість субагентів, usage (input/output model tokens окремо від CHPOK), витрачено/зарезервовано/повернено, fee breakdown, job ID, виконавців, статус. Користувач установлює ліміт на задачу/сесію/день; автоматичні запити тільки в його межах. Підвищення ліміту потребує явного погодження. Нульовий баланс — локальна AI-робота лише за наявності налаштованої локальної моделі; у Network Only платні AI-операції зупиняються, редактор і ручні інструменти залишаються доступні.
- Ціна — підписана версійована quote з обмеженим TTL, model ID, max input/output tokens, rates in integer micro-CHPOK per 1000 tokens, all-inclusive fees, peer ID і job ID. Різні тарифи моделей можливі. До запуску атомарно зарезервувати aggregate maximum у finalized state; паралельні заявки не можуть витратити одні й ті самі кошти. Після роботи — verified usage/acceptance receipt, exactly-once settlement, release unused reservation. Збої, expiry, cancel і disputes мають детерміновані правила, захист від collusion/replay і журнал recovery. Не платити за фіктивну генерацію; правила оплати частково виконаних завдань визначити окремо та погоджувати до запуску. Не перевищувати узгоджений cap навіть у retry.
- Розмежувати два потоки: (1) user-funded payment за compute — переказ вже існуючих CHPOK без нової емісії; (2) протокольна incentive issuance за незалежно підтверджену роботу — лише в межах 20-річного Compute/Light budget. Не створювати монети повторно через оплату. Винагороди Light Node та Compute надходять на спільний гаманець; можна витрачати на AI, переказувати, отримувати. Перевірити Sybil/wash mining та економіку самозамовлень.
- Пропозиція для fee split user-funded compute payment: 90% worker, 5% useful relay/network service, 5% treasury; за відсутності qualifying relay його частка повертається замовнику. Це не активні параметри, не автоматична заміна legacy 90/7/3; погодити окремо, визначити цілочисельне округлення та fee schedule. Усі частки разом не можуть перевищити зарезервований бюджет. Не вимагати обов'язковий burn для кожної оплати; вирішити окремою governance policy.
- Utility: куплені, зароблені або отримані через переказ CHPOK після фіналізації мають однакові права оплати inference/agent assistance у мережі; не потрібно мати GPU або виконувати mining. Підтримати canonical address, network ID, deposit/withdrawal compatibility, confirmation policy, history, spendable balance, standard documented RPC/indexer, exchange integration лише після окремої перевірки та угоди. Немає обіцянки лістингу, ринкової ціни, прибутку або гарантованого попиту. Не прив'язувати CHPOK до фіксованого USD курсу без механізму та обґрунтування; тарифи ринку можуть адаптуватися.
- Приймання: фізично різні вузли, вибір швидшого end-to-end виконавця, різні effort levels, паралельні tasks, незмінний локальний пріоритет, реальні ліміти контексту, підтверджена генерація; атомарна reservation under concurrent requests, timeout/retry/dedup, release/refund, exact wallet conservation, однаковий finalized balance у IDE/Light Node, звичайний transfer до compute-only користувача без GPU, використання переказаного CHPOK на допомогу агента. Підтверджене зарахування зовнішнього депозиту лише в окремому testnet сценарії перед production integration.
- Поточний код: `compute_market.py` — pure review-only integer quote, ranking by predicted completion, profile ceilings, aggregate preview; без підключення до live wallet, DHT або dispatch. П'ять regression tests додано в `tests/test_agent_runtime.py` (d9cba2e), запуск ще не підтверджено. Немає authorization to spend.

### 4.3. Network Only — повноцінна IDE без локальної моделі та GPU

| ID | Напрям | Оцінка | Доказ / що залишилось |
|---|---|---:|---|
| GPU-09 | Network Only / CPU-only compute consumer | 5% | Вимога зафіксована; є загальний agent runtime, legacy P2P і quote preview, але немає production remote inference provider, повного agent protocol та settlement |

**Це обов'язковий самостійний сценарій користувача, а не допоміжний режим Hybrid.** Користувач може встановити IDE на підтримуваний старий CPU-only ПК, не завантажувати GGUF, llama.cpp, CUDA, драйвери GPU чи інший локальний inference runtime, не реєструватися compute/light provider і не заробляти монети самостійно. Після отримання фіналізованих CHPOK переказом або через майбутній підтримуваний біржовий депозит він може замовляти всю AI-генерацію через BlackChpok Network. Куплені, зароблені та отримані CHPOK мають рівні права. Біржовий лістинг і прямий fiat on-ramp не є наявними можливостями.

- Розділити спосіб виконання AI (Local Only, Hybrid, Network Only) та незалежний opt-in режим Compute Provider. Споживач Network Only не зобов'язаний надавати CPU/GPU, бути валідатором або relay; використовує CPU/RAM/диск/мережу лише для IDE та явно дозволених локальних інструментів. Може окремо обрати Light Node, але це не умова доступу. Не підміняти Network Only хмарним API стороннього провайдера.
- Перший запуск: вибір режиму до hardware/model setup. Network Only пропускає обов'язковий GPU check, завантаження та автозапуск локальної моделі, model keeper/wake, provider mining registration. Дозволити вхід у workspace, wallet creation/import, receive address і перевірку фіналізованого балансу без локального inference server. Збережений режим відновлюється після рестарту; режим можна змінити явно.
- Реалізувати повноцінний BlackChpok remote inference adapter для наявного LLMClient/AgentRunner: головна модель, streaming, structured tool calls, context window negotiation, cancellation, retries, usage receipts, model capability routing (code/vision за наявності), без локального fallback, якщо користувач не має локальної моделі. Локальний deterministic orchestrator зберігає task state, tool permissions, approvals, RAG та project context. Головний віддалений агент може планувати, а інші віддалені моделі виконувати незалежні підзадачі; subagent fan-out/effort/budget діють також на coordinator inference. Remote peer не отримує прямого shell, довільного доступу до файлів чи секретів.
- Вибір сумісних віддалених моделей автоматично за фактичними latency/throughput/quality, контекстом, слотами, ціною, надійністю; підписані заявки, lease, deadlines і failover через захищений P2P/relay. За відсутності вузлів показати чесний статус і можливість продовжити ручну роботу; не повертати шаблонну генерацію, не запускати CPU inference приховано.
- Кабінет: receive/copy address, finalized balance, pending deposits, reserved/available funds, price quote, максимальний бюджет на головного агента і субагентів разом, effort, usage, receipts, history. Reserve aggregate before paid dispatch; verified exactly-once settlement, release unused funds, explicit limit increase. За недостатнього балансу чи відсутності відповідних вузлів зупинити/відкласти платну AI-операцію з поясненням, зберегти чат/задачу; редактор і локальні ручні інструменти залишаються доступні. Не обіцяти безплатну AI-генерацію без моделі, коштів чи доступної мережі.
- Приймання: чисте встановлення на CPU-only ПК (кандидат Dell Optiplex 740, якщо підтримується ОС/runtime), немає GGUF/локального model server, sharing вимкнено, тестовий фіналізований переказ у гаманець; реальна багатокрокова розробка через remote coordinator + паралельні субагенти, зміни локальних файлів і запуск тестів тільки через дозволені локальні tools, правильні receipts і баланси на обох сторонах. Окремо перевірити first launch/restart, відсутність GPU/model, нульовий баланс, недоступні peers, disconnect, retries, cancel, недостатній budget, приватність та відсутність прихованого локального inference. Реальна підтримка старих ОС/архітектур і витрати CPU/RAM потребують замірів. Не оголошувати готовність за самим UI або mock tests.

### 4.4. Distributed Intelligence Engine — якість, координація та інтеграція коду

**Обов'язкові вимоги для Local Only, Hybrid і Network Only; не підтверджена реалізація.** Головна модель не є довіреним виконавцем або джерелом остаточного стану: локальний deterministic orchestrator IDE володіє дозволами, бюджетом, журналом завдань та версіями workspace. У Network Only усі AI-ролі можуть бути віддаленими, але локальна перевірка/інтеграція не потребує GPU або локальної LLM. Compute Provider не отримує прямий доступ до workspace замовника.

| ID | Напрям | Оцінка | Доказ / що залишилось |
|---|---|---:|---|
| GPU-10 | Quality Verification Engine / незалежне рев'ю | 0% | Нова вимога; спеціалізований pipeline і критерії приймання ще не перевірені |
| GPU-11 | Smart Code Integration Engine / транзакційні changesets | 0% | Нова вимога; багатофайлова інтеграція, конфлікти, журнал та rollback не підтверджені |
| GPU-12 | Evidence-based model/provider reputation | 0% | Нова вимога; відтворювані benchmarks, історія якості та anti-collusion |
| GPU-13 | Quality-aware repair, acceptance and settlement | 0% | Нова вимога; обмежені цикли виправлення, докази, спори та оплата без дублів |

#### A. Оркестрація і спільний контекст

- Спочатку інвентаризація workspace, baseline стан/тести, критерії приймання, план та DAG залежностей. Ролі: planner/architect, coder (frontend/backend), UI/UX, debugger, reviewer, security, tester, optimizer, integrator, documentation. Одна модель може виконувати кілька ролей; незалежне рев'ю критичних змін призначати іншому оператору/моделі, де доступно. Не обіцяти незалежність лише за різними peer ID.
- Versioned project manifest: snapshot/tree digest, unsaved-buffer versions, project structure, symbols, API contracts, dependency/lockfile versions, coding/style/design rules, decisions, acceptance tests та task read/write sets. NEUROMESH зберігає master context локально; кожен worker отримує лише дозволений мінімум, з provenance, версією та обмеженням доступу. При зміні контракту оновити залежні задачі або анулювати їх результати. Не пересилати весь репозиторій, секрети чи чужий контекст за замовчуванням.
- Паралелити незалежні задачі за DAG, а не довільно роздавати всі файли. Координатор призначає write leases з fencing token, base snapshot і scope; спільні інтерфейси та lockfiles мають одного логічного власника або послідовну інтеграцію. Конфліктні задачі серіалізувати чи перепланувати; пізні/дубльовані результати ігнорувати. Не дозволяти субагентам самовільно делегувати нові платні задачі.
- Структурований versioned TaskResult: job/task/attempt ID, base digest, model/operator identity, change manifest, bounded diff або повний вміст нового файлу, expected preimage hashes, API/dependency changes, rationale, declared tests, findings та signed usage receipt. Підпис засвідчує автора/цілісність, а не коректність. Не довіряти заяві worker про успішний тест; перевіряти локально або незалежним дозволеним runner.

#### B. Quality Verification Engine

- Обов'язкові gates: schema/signature/lease/scope/base validation; path traversal, symlink/reparse point, oversized patch, binary/executable та secret policy; парсер/AST, syntax, imports, typecheck, lint, build; змістовна відповідність завданню, API contracts, залежності та security scan. Інструменти вибирати за мовою і проєктом, не вважати пропущений чи недоступний тест успішним.
- Незалежний reviewer повертає конкретні findings (severity, file/line, evidence, reproduction, proposed fix), а не просто оцінку або згоду. Reviewer не може одноосібно затвердити власний patch, змінити acceptance policy, підписати локальні test results або здійснити оплату. AI-консенсус не замінює виконання тестів.
- Виконувати unit/integration/regression/build та за потреби E2E/browser smoke/visual checks у staging sandbox з обмеженням часу/CPU/RAM/мережі/FS, без wallet keys, credentials, host shell, небезпечних install hooks. Для важких збірок на CPU-only ПК дозволити окремий довірений remote test runner лише за явною згодою, з підписаним evidence і перевіркою provenance; неперевірені claims позначати як такі. Не запускати код на host автоматично. Baseline failures фіксувати окремо; нові регресії блокують приймання. Заборонено послаблювати/видаляти тести, ховати помилки чи підміняти реальний результат моками для зеленого статусу.
- Acceptance checklist покриває первинний запит, відсутність нових критичних/високих findings, пройдені обов'язкові перевірки та відсутність неузгоджених змін. Для неоднозначного дизайну/UX потрібні preview і підтвердження користувача за політикою. Якщо перевірки недоступні або неоднозначні — статус needs_review/blocked, не success. Не обіцяти 100% безпомилковий код.

#### C. Smart Code Integration Engine

- Субагенти не пишуть напряму в робочі файли: результат надходить у staging changeset (ізольований worktree/snapshot або еквівалент для не-Git workspace). Застосувати patch тільки до очікуваної версії. Перевірити перетини file/symbol scopes, 3-way merge від спільної бази, семантичні конфлікти API/типів/залежностей/схеми БД; не concatenation, не last-writer-wins, не безумовний overwrite.
- Інтегрувати у топологічному порядку; після кожної хвилі перевірити локальні контракти/тести, після об'єднання — повний релевантний suite. Якщо базовий snapshot застарів через користувацькі редагування або іншу хвилю, зробити перевірений rebase/merge або повернути задачі актуальний контекст; конфлікт не вирішувати мовчазною втратою коду. Зберігати unsaved buffers, untracked/dirty файли та сторонні зміни.
- Preview єдиного багатофайлового diff (create/update/rename/delete), список findings і test evidence. Дозволені зміни застосовувати під локальним workspace lock із повторною перевіркою version/hash, durable journal, backup/preimage, recoverable commit/rollback та idempotent transaction ID. Не називати послідовні записи в кілька файлів filesystem-atomic; забезпечити узгоджене відновлення після crash. Undo/rollback не повинні затерти пізніші зміни користувача; при конфлікті показати review. Git commit/push, видалення, міграції, network/install та привілейовані операції — лише за політикою дозволів. Заборонено віддаленому peer виконувати host commands напряму.
- Рушій IDE оновлює відкриті редактори, project index/RAG/NEUROMESH, task status і загальний snapshot після інтеграції; не зберігати частковий результат як завершений. При збої IDE відновлює staging/журнал та не повторює застосування або списання.

#### D. Репутація та підбір моделі

- Окремо model fingerprint (weights/build, quantization, backend, context/capabilities) і operator identity. Вести роль/мова/клас задач, кількість підтверджених спроб, first-pass acceptance, regression/critical finding rate, retries, patch applicability, benchmark correctness, RTT/TTFT/tok/s, timeout rate, total cost per accepted result; розрізняти локально спостережені, незалежно підтверджені та self-reported метрики.
- DHT знаходить кандидатів, але не є довіреним рейтингом чи доказом якості. Спочатку mandatory capabilities/privacy/reliability gates, потім прогноз quality-adjusted end-to-end latency/cost, враховуючи queue, verification та repair; не вибирати лише за швидкістю. Вести confidence/sample count, decay та обмежений budget exploration нових вузлів; не давати абсолютні привілеї за самозаявлені параметри або зірки.
- Відтворювані версійовані coding benchmarks, незалежні test cases, challenge sampling, signed attestations, anti-replay/anti-Sybil/collusion checks. Репутація не дає права на доступ до даних, виконання коду чи mint. Відокремити технічну помилку моделі, недоступність інфраструктури та доказове шахрайство; quarantine/appeal/відновлення рейтингу за політикою. Не публікувати код/промпти/логи в DHT або chain.

#### E. Repair loop, бюджет CHPOK та UX

- Стани: planned → leased → generated → validating → needs_repair / rejected / accepted_for_integration → staged → verified → applied / rolled_back / blocked. Для кожного зберігати evidence та причину. Repair loop повертає точні помилки й актуальний snapshot автору або іншій моделі; обмежені attempts, deadlines, fan-out, recursion, budgets; при вичерпанні зупинка з partial report та безпечним збереженням чернетки. Не повторювати однаковий провал без нових доказів/стратегії.
- Low/Medium/High/Max — профілі зусилля з різною глибиною додаткового рев'ю, паралельністю й бюджетом; на всіх рівнях однакові mandatory security/consistency gates. Цифри і ціни не фіксувати без benchmark/затвердження. Кабінет показує максимальний aggregate quote (main model + workers + reviewers + repair + remote tests, якщо є), зарезервовано, фактичні витрати, залишок і estimated vs verified. Збільшення ліміту лише явно. На слабкому ПК не вимагати локальної LLM навіть для рев'ю.
- Окремі стани technical acceptance, proof-of-service, billing acceptance і finality. Не плутати коректність коду з доказом виконання inference. Перед dispatch погодити payable units, price cap, критерії приймання, правила partial/cancel/timeout/rejected work та dispute; не стягувати за malformed/fraudulent/duplicate receipts або несанкціоновані повтори, не обіцяти безплатні нескінченні repair. Політика оплати добросовісного виконання, яке не пройшло functional acceptance, потребує окремого governance рішення; до нього settlement review/test-only. Валідатори перевіряють детерміновані квитанції/правила, не суб'єктивну якість коду; on-chain лише необхідні commitments без приватного коду. Reserve atomically, enforce caps, idempotent settle/release/refund; не вводити нові mint/fee rules автоматично.
- Tasks UI: дерево залежностей, активні ролі/моделі, status, evidence, actual/estimated CHPOK, diff, repair history, pause/cancel, review/approve та rollback. Користувачу показувати єдиний результат у редакторі, а не змушувати вручну копіювати відповіді субагентів.

#### F. Критерії приймання та релізні ворота

- Test-first модулі у test/review: task/result schema, DAG + lease/fencing, scoped context, patch validation, transactional staging/rollback/recovery, quality gate adapter, reputation/routing, repair budget, receipt reconciliation. Поступово інтегрувати в чинні AgentRunner/LLMClient, task center, editor, tool router і NEUROMESH; не дублювати runtime/гаманець.
- Детерміновані regression cases: conflicting edits same file/symbol, incompatible API across files, stale/late/duplicate responses, malicious path/symlink/secret/tool request, fake green test, removed tests, baseline failure, peer disconnect, crash during multi-file apply, user edits/unsaved buffer during generation, rollback conflict, insufficient funds, simultaneous budget reservations, replay receipts, colluding reviewers; перевірити відсутність silent success, втрати даних і подвійної оплати.
- Реальний E2E: CPU-only IDE без локальної моделі та sharing; кілька фізично незалежних WAN compute workers, remote main model, frontend/backend/tests паралельно, навмисно некоректний patch та несумісний API, independent review, обмежений repair, staging/build/test/preview, один узгоджений changeset у редакторі, restart/rollback і узгоджені testnet receipts. Порівняти Local Only/Hybrid/Network Only за correctness, first-pass rate, total time/cost per accepted task, retries, CPU/RAM/traffic та failure recovery. Усі обов'язкові gates застосовуються до mainnet release; жодного автоматичного merge/activation. Прогрес GPU-10–13 підвищувати лише за SHA, реальними тестами і доказами.

## 5. Light Node — вимоги

- Старі ПК без GPU/моделей; CLI + необов'язковий легкий GUI, сервіс Windows/Linux/macOS, запуск разом з ОС, системний трей, робота без монітора, auto-reconnect після IP change, обмеження CPU/RAM/disk/bandwidth, crash restart. Не заявляти конкретні мінімальні ресурси до заміру.
- Один активний екземпляр на одному ПК (кооперативний системний lease незалежно від install path). Одна реєстрована ідентичність і одна винагорода за хвилину; не вважати IP/MAC/HWID доказом фізичної унікальності. Розробити admission із протидією масовим VM/ключам та змові, не блокувати справжні окремі ПК за одним NAT. Підхід до мережевої унікальності потребує окремого затвердження.
- Підтримка DHT, peer records, signed reachability, актуальних заголовків/фінальності, поширення перевірених блоків, обмеженого authenticated relay. Light Node не є повним валідатором за замовчуванням.
- Користувацький гаманець: create/import, encrypted storage, recovery/backup, canonical address, receive, copy/QR, підтверджений баланс, fees, history, send/confirm; однакові правила з IDE. Ключ сервісу не може витрачати кошти.
- Підтверджені хвилини service availability, relay receipts, independent observers. Не оплачувати просто таймер, підпис власної ноди, fake traffic, самоперевірку або повторний receipt. Пакетне фіналізоване нарахування, не окрема on-chain транзакція щохвилини.
- Рейтинг корисності (пропозиція): availability 40%, useful relay 30%, bandwidth 15%, latency/stability 10%, chain freshness 5%. Вимірювати upload/download, RTT, jitter, loss/success, фактичний relay; тестові пакети обмежені, ніякої прихованої витрати трафіку. Рейтинг не є готовою формулою винагороди.
- Приймання: Dell Optiplex 740 + основний GPU ПК + окремий WAN вузол; 24/7 24-годинне випробування, відновлення після розриву та перезапуску, підтверджені хвилини, відхилення дублікатів, однаковий фіналізований баланс і реальний переказ.

## 6. Глобальна мережа

DHT discovery != reachability != verified identity != finality. Mainline DHT IPv4 є експериментом, не гарантією світової доступності. Потрібні signed peer records, окремий network/version ID, IPv6, перевірка доступності, STUN/AutoNAT, direct connection/hole punching, fallback Circuit Relay для CGNAT, authenticated encrypted transport (перевірена бібліотека, не власна криптографія), bounded messages, anti-abuse та rate limits. Не перетворювати relay на відкритий proxy. Потрібні bootstrap nodes, але не єдина точка відмови. Розмежувати DHT test namespace і production protocol. Не відкривати поточний TCP-прототип у публічний інтернет. Міжконтинентальний тест, різні ISP, CGNAT, IPv4/IPv6, відсутність bootstrap, змінні IP та relay failover — обов'язкові критерії.

## 7. Економіка (пропозиція, не активні правила)

- Lifetime cap: 21 000 000 CHPOK, включно з історичною емісією; спалювання не відновлює mint capacity.
- Підтверджений арифметичний historical review: 1 000 001.000560 CHPOK; treasury 1 000 000.000168, attributed member 1.000000, unresolved 0.000392. Це review, не активація. Непідтверджений баланс зберігається за оригінальною адресою, не перепризначається; поки блокує активацію.
- Невипущений резерв 19 999 998.999440. Пропозиція: Compute 70% = 13 999 999.299608; Light 20% = 3 999 999.799888; unissued reserve 10% = 1 999 999.899944.
- 20 protocol years = 10 512 000 finalized minutes. Цілочисельні cumulative floor differences, глобальний бюджет на хвилину; орієнтовно 1.3318 CHPOK/min Compute, 0.3805 CHPOK/min Light. Невикористане не випускати. Немає автоматичного mint reserve або емісії після терміну.
- Light per-node ceiling: 0.001 CHPOK/min, до 1.44 CHPOK/day за 1440 підтверджених хвилин. Розподіл у межах глобального бюджету, не фіксована необмежена виплата. Модель рівного розподілу — лише прототип; рейтинг, eligibility та settlement ще не реалізовані.
- Старі 90/7/3 worker/treasury/burn, 0.04 CHPOK/1000 tokens base, halving кожні 2 млн, 60k tokens/hour, 8 CHPOK/day — legacy параметри, не переносити мовчки в v2. Потрібно формально визначити нові правила fee, worker payment, burn, treasury, compute budget, adaptive rewards та довгострокове фінансування через комісії; не обіцяти ринкову ціну або дохід.
- Моделювання 10/100/1000/10000+ нод, пікового навантаження, відсутності попиту, Sybil/collusion, округлення, cap, блокування дублювання, довгострокової стійкості. Затвердити політику окремим governance decision перед activation.

## 8. План робіт і релізні ворота

**P0 — безпека зараз:** завершити аудит старого self-mint, автоматичної роздачі та незашифрованого P2P; нові функції лише test/review до проходження воріт. Захистити поточні ключі, 2FA, історію та резервні копії. Ніякого автоматичного переходу.

**P1 — спільний протокол:** версійований консенсус/finality, durable state, атомарний migration journal, verified wallet RPC, explicit governance, resolved/quarantined fund policy. Перевірка негативних сценаріїв та crash recovery.

**P2 — Compute + Light network:** безпечний transport/discovery/relay, реальна локальна генерація і usage receipts, одна нода/eligibility, незалежна перевірка service minutes, економіка та пакетне settlement у тестовій мережі.

**P3 — клієнти:** Distributed Intelligence Engine (GPU-10–13), обов'язкові quality gates, транзакційна інтеграція, bounded repair і Network Only E2E; інтеграція незалежного сервера з IDE, справжні balance/send/receive, Light Node installer/service/tray, UI та підтримка старих ПК і всіх заявлених платформ.

**P4 — практичне приймання:** full suite, реальна генерація, дві незалежні мережі та relay, 24h soak, рестарти, recovery, security audit, signed release. Лише після окремої згоди власника й підтвердження усіх воріт — рішення щодо активації та merge у main.

## 9. Правила оновлення документа

Після кожного пакета змін оновлювати відповідні ID, оцінку, SHA, конкретний доказ (назва тесту/результат практичного запуску) і залишок робіт. Не зберігати приватні адреси користувача, ключі, recovery phrases, TOTP, локальні шляхи чи персональні дані. Не вигадувати пройдені тести. Не називати прототип mainnet-ready. Групувати сумісні зміни, не вимагати повторного створення перевірених резервних копій. Зміни відсотків — з обґрунтуванням, не механічно. Документ є українським master roadmap; англійський README посилається на нього.

### Докази на момент зрізу

- Інтегрована версія: коміт e6c947d, 536 tests OK, Windows запуск та завантаження локальної моделі підтверджено користувачем.
- HISTORY/NEW_MEMBER/opening rehearsal: успішні фактичні звіти користувача, по дві перевірені копії; `activation_authorized: false`. Це не підтверджує повний пізніший suite.
- v2 transfer replay: 82bb81e, in-memory rehearsal; немає фінальності та production settlement.
- Light Node 0.1: 194c476, окремий CLI, DHT scan, singleton, encrypted wallet draft, benchmark; нові тести не підтверджені запуском, WAN reachability і реальна винагорода відсутні.
- Поточні архітектурні обмеження: [SECURITY_ARCHITECTURE.md](SECURITY_ARCHITECTURE.md), [TEST_SUITES.md](TEST_SUITES.md), [Light Node README](../light_node/README.md).
