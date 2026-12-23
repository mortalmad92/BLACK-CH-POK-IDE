# BLACK CH·POK IDE — binding contributor rules

Applies to every human, ChatGPT, Codex, Astra, local model, cloud subagent and Supervisor.
The full original rules are preserved byte-for-byte in [BLACKCHPOK_AGENT_RULES.md](docs/BLACKCHPOK_AGENT_RULES.md).
Paths inside that preserved document are relative to the repository root. Its detailed rules remain binding;
later explicit owner decisions supersede conflicting older provisions. Do not treat this short index as a repeal.

## Start every task
- During relevant owner conversations, maintain the compact project-specific [owner ideas register](docs/OWNER_IDEAS.md): capture and deduplicate ideas and decisions, link canonical requirements, preserve unique content/history, and never confuse proposals with acceptance or publish private material.
- Read this file, compact [PROJECT_STATUS.md](docs/PROJECT_STATUS.md) (or `python tools/project_state.py --resume`), only applicable [MASTER_ROADMAP.md](docs/MASTER_ROADMAP.md) sections and detailed rules below. Full historical state: `--details`; exact record: `--record COLLECTION ID`; never load entire archives into every AI prompt. Follow linked full sections for applicable contracts; compact indexes do not replace detailed requirements.
- Pin the actual STABLE revision; inspect current code, callers, tests, dependencies, prior work and local changes.
- Work in STABLE only; no new development branches or MAIN/COMMUNITY changes without the existing authorization and publication gates.
- Priority: follow the [current execution order](docs/MASTER_ROADMAP.md#current-execution-priority--owner-reprioritization-2026-12-23): existing MEMBER/OWNER and history recovery, independent CHPOK/Light Node and safe payments, truthful public feed; stabilize shared native migration/runtime in parallel where dependency-ready, then resume wider roadmap. Preserve running owner processes, all accumulated ideas, immutable results and every acceptance gate.
- Communicate with the owner in Ukrainian; code identifiers/comments in English, product UI and user-facing errors in UA/EN.

## Task-specific owner directives
- Continuous autonomous development, hot corrections, real live IDE activity and shared programmatic AI augmentation: follow the binding [task guide](docs/BLACKCHPOK_AGENT_TASK_GUIDE.md) and architecture. No artificial conversational idle barrier; preserve Stop, safety limits and evidence-based completion.
- Public website/explorer and resilient recovery/independent payment approval: follow the same [task guide](docs/BLACKCHPOK_AGENT_TASK_GUIDE.md) and its canonical policy links when applicable.

## Transaction-first resilient data delivery — mandatory owner decision 2026-12-23
- Follow [TRANSACTION_FIRST_DELIVERY.md](docs/TRANSACTION_FIRST_DELIVERY.md): private-by-default knowledge, measured routing, bounded background traffic that yields to CHPOK, independently verified encrypted replicas, crash-safe resumable delivery, honest degraded status and no security downgrade. No new parallel network or unverified production activation.

## Mandatory privacy and leak prevention — owner decision 2026-12-23
- Follow the binding privacy-by-design and leak-prevention gate in [SECURITY_ARCHITECTURE.md](docs/SECURITY_ARCHITECTURE.md#mandatory-privacy-by-design-and-leak-prevention-gate--owner-decision-2026-12-23) for every component and development slice. Private data must remain protected and encrypted across software, storage, transport and authorized processing; blockchain enforces cryptographic authorization/integrity, not public storage of private material. Public exports are allowlisted; test for leakage and fail closed before release.

## Python first — mandatory before every Rust functional change (PYTHON-FIRST-PREFLIGHT-V2)
- Before starting EVERY slice, actually open and read the relevant pinned Python implementation, callers, tests, state, error/recovery paths and UI. Repeat for follow-ups; file names, summaries or copied hashes are not a substitute.
- Inspect current Rust and map exact Python/Rust symbols and behavior as equivalent, partial, missing or conflicting. Reuse and extend canonical shared Rust; implement only demonstrated gaps. For new authorized features inspect the nearest Python code/tests and document absence and roadmap authority.
- If reference access is blocked, do not start unverified functional implementation; continue read-only investigation and report the blocker. No privacy exceptions for cloud workers.
- Preserve Python reference, accepted Rust, safeguards, tests and functional/visual parity. No fabricated references, duplicate subsystems, placeholders, invented APIs, deletion of working features or weakened tests.
- Before coding, follow the binding [task preflight](docs/BLACKCHPOK_AGENT_TASK_GUIDE.md). Append exact source/blob evidence, actual inspected symbols, test basis and parity mapping (`reference_review`) to the existing [ledger](docs/BLACKCHPOK_REFERENCE_EVIDENCE.jsonl). See [checker](tools/blackchpok_check_agent_rules.py); CI validates evidence shape and identity, not actual reading or parity.

## Names, architecture and safety
- Progressively replace all replaceable third-party product libraries, dependencies and implementations with original shared first-party modules across the whole product; follow the binding [IP and dependency transition](docs/IP_DEPENDENCY_TRANSITION.md), audited necessary exceptions, parity, security, provenance and rollback before retirement.
- Universal programmatic AI and every memory source are demand-driven, language-independent, shared native capabilities; follow the [bounded augmentation contract](docs/ADAPTIVE_AI_ENGINE.md#universal-demand-driven-augmentation--owner-decision-2026-12-23) for every current and future module, including standalone hosts and migration.
- New first-party Rust filenames, modules and own symbols use blackchpok_; keep required trait/ABI/framework names and reviewed legacy aliases compatible.
- Generated Rust names are host-owned, deterministic, prefixed once; preserve original drafts and receipts. See [NAME_REGISTER.md](docs/NAME_REGISTER.md).
- Keep Windows/Linux/macOS adapters, independent security verification, pinned contracts, owner identity, data and rollback.
- Use [NATIVE_MODULE_PLAN.md](docs/NATIVE_MODULE_PLAN.md) and [NATIVE_MODULAR_ARCHITECTURE.md](docs/NATIVE_MODULAR_ARCHITECTURE.md); no arbitrary 300-line cutoff or whole-project rewrite.
- No private source, prompts, credentials, wallet data or raw logs outside approved scope. No destructive commands or live security changes without authorization.
- Default autonomous AI: local priority, documented anonymous free routes, real health/admission, quota fences, isolated retries, no random IP scans.
- Separate owner-configured verified Free Tier (Gemini) and optional paid adapters; paid off/default zero budget, explicit budget/consent, no automatic paid fallback.
- No secret harvesting, quota circumvention, guessed free access, fake progress or execution of untrusted model output.
- Public aggregate Supervisor GitHub statistics default on by owner decision; private source transfer requires one-time profile-bound owner consent and verified private destination; retain consent across restarts and allow revocation, then run automatically without per-file prompts.
- Keep BCCL-1.0, provenance, third-party terms and naming clearance; no automatic release, production activation, real payments or key/ledger changes.

## Small verified slices
- Define scope and acceptance first. Reuse existing tests; reproduce defect, implement smallest dependency-closed fix and test neighboring behavior.
- Rehearse actual roles: local model, free cloud model, coordinator, Guardian, and affected consumers; simulate normal/error/restart/cancellation cases.
- Run independent tests, Guardian, compiler, exact-candidate CI and required platform/physical acceptance; record unavailable or skipped checks honestly.
- Do not request ordinary owner-PC updates before the applicable pre-PC gate passes. Narrow authorized diagnostic runs are separate.
- Keep automatic defaults, intuitive minimal controls, accessible UI, live measured telemetry and safe stop/recovery. Preserve Python visual behavior.
- Commit coherent progress with exact revision and continuation anchors; distinguish draft, compiled, verified, accepted and published.
- Track implementation, test results, real model/hardware acceptance and full migration separately using fixed scopes and evidence; no invented percentages.
- Use existing [project_state.json](docs/project_state.json), generated status and [NATIVE_MIGRATION_OVERNIGHT.md](docs/NATIVE_MIGRATION_OVERNIGHT.md); do not create competing readiness records.
- Follow rolling component acceptance before any permitted MAIN publication; full release needs all applicable gates and owner authorization.

## Required detailed reading by task
- Use the [task-specific guide](docs/BLACKCHPOK_AGENT_TASK_GUIDE.md) to select the applicable immutable original-rule ranges and canonical documents. If scope is uncertain, read the full preserved rules. Carry applicable constraints into bounded worker prompts, not the entire archive by default.
