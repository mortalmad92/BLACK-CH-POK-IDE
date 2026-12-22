# Community Development / Спільна розробка

Welcome to BLACK CH·POK IDE. We are building a Rust-first, local-first, multiplatform autonomous AI development environment. This is an active development project, not a production release and licensed as source-available under [BCCL-1.0](LICENSE), not as open source.

**Phase 1: public feedback and testing reports.** Anyone can propose ideas, report reproducible bugs, review public architecture and report results from isolated synthetic tests. External implementation PRs are held until contributor rights and repository security controls are approved. See [contributor rights](CONTRIBUTOR_AGREEMENT.md), [copyright](COPYRIGHT.md), [security](SECURITY.md) and [conduct](CODE_OF_CONDUCT.md).

## Branches and workflow

- `main`: published baseline, no direct external submissions or unaccepted product changes.
- `STABLE`: canonical integration and owner/maintainer development; [status](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/PROJECT_STATUS.md), [roadmap](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/MASTER_ROADMAP.md), [AGENTS](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/AGENTS.md).
- `COMMUNITY`: public contribution staging and coordination, based on STABLE; not a release. Use forks, not direct push. Discuss scope in [Issues](https://github.com/mortalmad92/BLACK-CH-POK-IDE/issues) before submitting implementation. Target COMMUNITY only after maintainer guidance; no merges until rights/security gates are cleared. No automatic promotion or whole-branch merge to STABLE/main.
- Use existing `help wanted` and `good first issue` labels; one bounded task, exact base SHA, reproducible evidence, Windows/Linux/macOS applicability and limitations. Preserve existing code, use Rust for new product functionality; Python is migration/reference only. Reuse shared [adaptive AI technology services](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/ADAPTIVE_AI_ENGINE.md). Do not run unknown code on a personal machine, upload private files or activate production features.
- Maintainers coordinate against the canonical roadmap and review provenance, legal rights, Guardian/security, isolated tests, CI and applicable physical acceptance before selected changes move to STABLE. MAIN publication remains governed by existing exact-candidate gates. No ownership, write access, automatic approval or payment is promised.

## Українська

Вітаємо всіх охочих допомогти розвитку BLACK CH·POK IDE. Поточна фаза — публічні ідеї, відтворювані звіти про помилки та результати ізольованого тестування без приватних даних. Сторонні PR із реалізацією не зливаються до затвердження прав на внески й технічного захисту.

`main` — опублікована база; `STABLE` — основна інтеграція; `COMMUNITY` — окрема гілка співпраці. Створюйте власний Fork, узгоджуйте завдання в Issues, зазначайте точний SHA і перевірені результати. Після дозволу відповідального розробника спрямовуйте PR у COMMUNITY. Нова функціональність — Rust, Python зберігається для міграції. Дотримуйтеся мультиплатформності, Guardian, локального пріоритету, чинної дорожньої карти та умов прав на внески. Прямий запис, автоматичне злиття та активація production не дозволені. Власні матеріали ліцензуються за [BCCL-1.0](LICENSE) ([переклад](LICENSE_UA.md)); комерційні права потребують окремої письмової угоди.
