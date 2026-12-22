## COMMUNITY intake / Внески спільноти

External implementation PRs are held until legal rights and technical security gates are approved. Identify provenance and third-party/AI assistance, exact base SHA, scope issue and applicable checks; do not publish signed agreements or private data. See [contributor rights](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/CONTRIBUTOR_AGREEMENT.md). Do not merge or execute untrusted code before review.

## Завдання та ревізія / Task and revision

- Roadmap ID та work item / Roadmap and work item IDs:
- Робоча гілка й повний SHA коду / Working branch and full source SHA:
- Цільова гілка / Target branch:

## Зміна / Change

Describe the concrete problem, what changed, and the resulting behavior.
Опишіть конкретну проблему, зміну та отриману поведінку.

## Попередня рольова симуляція / Pre-integration role rehearsal

- Exact base SHA and actual entry points, participants, inputs, contracts and state transitions / Точний SHA, входи, ролі, контракти та переходи стану:
- Normal path, malformed input, interruption/restart, permissions and applicable resource/failure scenarios / Нормальні та аварійні сценарії:
- Reproduced blocker, root cause, existing regression harness and baseline/candidate result / Блокер, причина, наявні тести та результат до/після:
- Applicable comparable performance measurements or explicit not measured / Порівнянні виміри або явно не виміряно:
- Separate simulated, compiled, real model/integration and physical evidence; for nonbehavioral changes explain why rehearsal is not applicable / Розмежуйте імітацію та реальні перевірки:

Follow the mandatory rehearsal rule in AGENTS.md. A filled template is not acceptance evidence. Never upload private inputs or claim an actual model call from a simulated role.

## Докази / Evidence

| Check command or CI link / Команда або посилання CI | Tested SHA / Перевірений SHA | Platform / Платформа | Observed result and skips / Результат і пропуски |
| --- | --- | --- | --- |
| | | | |

List only checks actually performed; label pending, skipped or unavailable checks explicitly. Choose checks for the changed scope and applicable acceptance gates; this template does not require a full product suite for every edit.
Наводьте лише виконані перевірки; явно позначайте очікування, пропуски й недоступні перевірки. Обирайте їх за обсягом змін та чинними критеріями приймання; шаблон не вимагає повного продуктового suite для кожної правки.

## Залишок і передача роботи / Remaining work and handoff

- Невирішені вимоги, обмеження та блокери / Open requirements, limits and blockers:
- Опублікований WIP і неопубліковані зміни / Published WIP and unpublished changes:
- Наступне атомарне завдання та власник / Next atomic task and owner:
- Оновлення `docs/project_state.json` і згенерованого `docs/PROJECT_STATUS.md`, результат `python tools/project_state.py --check` / State and generated-view update, check result:

Follow [AGENTS.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/AGENTS.md) and the [canonical handoff](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/PROJECT_STATUS.md); use [issue #17](https://github.com/mortalmad92/BLACK-CH-POK-IDE/issues/17) if the checkout is stale. A handoff update does not authorize main merge, production activation or automation reactivation.
Дотримуйтеся AGENTS.md і канонічного стану; для застарілої копії скористайтеся issue #17. Оновлення передачі роботи не дозволяє merge у main, активацію production чи відновлення автоматизацій.
