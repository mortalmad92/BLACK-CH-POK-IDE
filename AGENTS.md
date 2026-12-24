# BLACK CH·POK IDE — binding contributor rules

Applies to every human, ChatGPT, Codex, Astra, local model, cloud subagent and Supervisor.
The full original rules are preserved byte-for-byte in [BLACKCHPOK_AGENT_RULES.md](docs/BLACKCHPOK_AGENT_RULES.md).
Paths inside that preserved document are relative to the repository root. Its detailed rules remain binding;
later explicit owner decisions supersede conflicting older provisions. Do not treat this short index as a repeal.

## Start every task
- Pin actual STABLE; inspect current code, callers, tests, dependencies, prior work and local changes. Work in STABLE only; MAIN/COMMUNITY remain gated.
- Read this file, then `python tools/project_state.py --resume` (or only the active work item in [PROJECT_STATUS.md](docs/PROJECT_STATUS.md)); use `--find-work QUERY`, `--work-context ID`, `--work-overlap ID`, `--record COLLECTION ID` and `--sections` / `--section` for relevant [MASTER_ROADMAP.md](docs/MASTER_ROADMAP.md) content. `--details` and historical archives are on demand, never default prompt input.
- Follow [current execution order](docs/MASTER_ROADMAP.md#current-execution-priority--owner-reprioritization-2026-12-23): as revised by the owner on 2026-12-24, prioritize the verified read-only public explorer (including necessary original-history and security prerequisites), then restore OWNER/MEMBER login in the Rust IDE, then remaining independent CHPOK/Light Node and safe payments; parallel dependency-ready shared migration/runtime; retain all other scope, running processes and evidence. Preserve all publication, identity, privacy and activation gates.
- Capture only new or changed owner intent in [OWNER_IDEAS.md](docs/OWNER_IDEAS.md); one canonical record, no private material, no duplicated status. Ukrainian communication; English code; UA/EN product UI/errors.

## Task-specific owner directives
- Continuous autonomous development, hot corrections, real live IDE activity and shared programmatic AI augmentation: follow the binding [task guide](docs/BLACKCHPOK_AGENT_TASK_GUIDE.md) and architecture. No artificial conversational idle barrier; preserve Stop, safety limits and evidence-based completion.
- Public website/explorer and resilient recovery/independent payment approval: follow the same [task guide](docs/BLACKCHPOK_AGENT_TASK_GUIDE.md) and its canonical policy links when applicable.

## Transaction-first resilient data delivery — mandatory owner decision 2026-12-23
- Follow [TRANSACTION_FIRST_DELIVERY.md](docs/TRANSACTION_FIRST_DELIVERY.md): private-by-default knowledge, measured routing, bounded background traffic that yields to CHPOK, independently verified encrypted replicas, crash-safe resumable delivery, honest degraded status and no security downgrade. No new parallel network or unverified production activation.

## Mandatory privacy and leak prevention — owner decision 2026-12-23
- Follow the binding privacy-by-design and leak-prevention gate in [SECURITY_ARCHITECTURE.md](docs/SECURITY_ARCHITECTURE.md#mandatory-privacy-by-design-and-leak-prevention-gate--owner-decision-2026-12-23) for every component and development slice. Private data must remain protected and encrypted across software, storage, transport and authorized processing; blockchain enforces cryptographic authorization/integrity, not public storage of private material. Public exports are allowlisted; test for leakage and fail closed before release.

## Rust-only product development — binding owner correction 2026-12-23
- STOP modifying `.py` files: the existing Python program and Python tests are read-only functional/visual references, not implementation targets. All new product implementation, repairs, integrations and new tests belong to the new Rust program and its existing canonical shared Rust modules. This explicitly includes CHPOK Chain, OWNER/MEMBER cabinets, recovery, authentication, Light Node and the public website connection. No Python-side workarounds or new Python regression candidates; preserve all existing work and evidence, with no automatic rollback. Maintain applicable documentation and evidence separately. This rule supersedes any earlier permission to develop or fix the Python product.

## Python first — mandatory (PYTHON-FIRST-PREFLIGHT-V2)
- Before Rust functional work, follow the [task preflight](docs/BLACKCHPOK_AGENT_TASK_GUIDE.md#python-first-preflight-and-handoff--mandatory-owner-reaffirmation-2026-12-23): actual pinned Python/Rust code and tests, exact parity mapping, shared implementation and append-only [reference evidence](docs/BLACKCHPOK_REFERENCE_EVIDENCE.jsonl). No summaries in place of source, no invented references or missing tests disguised as success.
- Reuse actual retained source and observations only while their identities, scope and contracts remain verified unchanged; inspect new/changed dependencies and record the current base for every slice. If reference access or retained context is insufficient, read the source again or block unverified functional work.
- Preserve Python, accepted Rust, UI, behavior, safeguards and tests; no duplicate subsystems, placeholder APIs or weakening checks. [Checker](tools/blackchpok_check_agent_rules.py) validates evidence, not reading or semantic acceptance.

## Single Windows IDE executable — binding owner decision 2026-12-24
- Windows IDE ships one primary executable with one product entry point and shared Rust modules. Blockchain and Light Node are the only approved exceptions: they may be separate Windows processes/executables automatically started and lifecycle-managed by the IDE; no manual launch, duplicate instances or orphan processes. No other separately distributed IDE subsystem executables without explicit owner approval. Preserve existing security boundaries, transitional/test targets and Python reference; verify actual release packaging and integrated behavior. Binding details: [native architecture](docs/NATIVE_MODULAR_ARCHITECTURE.md#single-windows-ide-executable--binding-owner-decision-2026-12-24).

## Names, architecture and safety
- Progressively replace all replaceable third-party product libraries, dependencies and implementations with original shared first-party modules across the whole product; follow the binding [IP and dependency transition](docs/IP_DEPENDENCY_TRANSITION.md), audited necessary exceptions, parity, security, provenance and rollback before retirement.
- Universal programmatic AI and every memory source are demand-driven, language-independent, shared native capabilities; follow the [bounded augmentation contract](docs/ADAPTIVE_AI_ENGINE.md#universal-demand-driven-augmentation--owner-decision-2026-12-23) for every current and future module, including standalone hosts and migration.
- New first-party Rust filenames, modules and own symbols use blackchpok_; keep required trait/ABI/framework names and reviewed legacy aliases compatible.
- Generated Rust names are host-owned, deterministic, prefixed once; preserve original drafts and receipts. See [NAME_REGISTER.md](docs/NAME_REGISTER.md).
- Keep Windows/Linux/macOS adapters, independent security verification, pinned contracts, owner identity, data and rollback.
- Use [NATIVE_MODULE_PLAN.md](docs/NATIVE_MODULE_PLAN.md), `--migration-context PYTHON_PATH` and [NATIVE_MODULAR_ARCHITECTURE.md](docs/NATIVE_MODULAR_ARCHITECTURE.md); no arbitrary 300-line cutoff or whole-project rewrite.
- No private source, prompts, credentials, wallet data or raw logs outside approved scope. No destructive commands or live security changes without authorization.
- Default autonomous AI: local priority, documented anonymous free routes, real health/admission, quota fences, isolated retries, no random IP scans.
- Separate owner-configured verified Free Tier (Gemini) and optional paid adapters; paid off/default zero budget, explicit budget/consent, no automatic paid fallback.
- No secret harvesting, quota circumvention, guessed free access, fake progress or execution of untrusted model output.
- Public aggregate Supervisor GitHub statistics default on by owner decision; private source transfer requires one-time profile-bound owner consent and verified private destination; retain consent across restarts and allow revocation, then run automatically without per-file prompts.
- Keep BCCL-1.0, provenance, third-party terms and naming clearance; no automatic release, production activation, real payments or key/ledger changes.

## Small verified slices
- Define scope and acceptance; reproduce defects; reuse existing code and tests. Use existing Python tests as read-only reference evidence; add new product regression tests in Rust only. Execute applicable local/cloud/coordinator/Guardian/consumer role rehearsals and independent tests, compiler, Guardian, exact-candidate CI and platform/physical gates; scale additional checks to risk, not the number of chat turns. Documentation-only changes require documentation checks, not simulated model output.
- Preserve automatic defaults, minimal accessible UI, live measured telemetry, safe stop/recovery and Python visual parity. No ordinary owner-PC update before applicable pre-PC gate.
- Record coherent progress once in existing [project_state.json](docs/project_state.json) and generate status when state changes; use [migration plan](docs/NATIVE_MIGRATION_OVERNIGHT.md) for migration-specific evidence. No competing ledgers or invented percentages. Distinguish draft, compiled, verified, accepted and published; keep exact revision and next action.
- Rolling component acceptance before permitted MAIN publication; full release requires all gates and owner authorization.

## Required detailed reading by task
- Use the [task-specific guide](docs/BLACKCHPOK_AGENT_TASK_GUIDE.md) for binding contracts, immutable original-rule ranges and on-demand duplicate audits. Expand uncertain scope before acting; read the full archive only if targeted retrieval cannot resolve uncertainty. Carry only applicable constraints into worker prompts.
