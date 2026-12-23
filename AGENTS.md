# BLACK CH·POK IDE — binding contributor rules

Applies to every human, ChatGPT, Codex, Astra, local model, cloud subagent and Supervisor.
The full original rules are preserved byte-for-byte in [BLACKCHPOK_AGENT_RULES.md](docs/BLACKCHPOK_AGENT_RULES.md).
Paths inside that preserved document are relative to the repository root. Its detailed rules remain binding;
later explicit owner decisions supersede conflicting older provisions. Do not treat this short index as a repeal.

## Start every task
- Read this file, [PROJECT_STATUS.md](docs/PROJECT_STATUS.md), the applicable [MASTER_ROADMAP.md](docs/MASTER_ROADMAP.md) sections and detailed rules below.
- Pin the actual STABLE revision; inspect current code, callers, tests, dependencies, prior work and local changes.
- Work in STABLE only; no new development branches or MAIN/COMMUNITY changes without the existing authorization and publication gates.
- Priority: complete actual autonomous native migration; preserve the running owner's process and immutable results.
- Communicate with the owner in Ukrainian; code identifiers/comments in English, product UI and user-facing errors in UA/EN.

## Continuous autonomous software developer — owner decision 2026-12-23
- The primary development experience is a continuously working autonomous agent, not chat turns (generate, stop, answer, wait). One user goal starts end-to-end software development from 0% to 100% evidence-based completion; no routine requests for the next prompt.
- Accept user corrections during active generation. Durably acknowledge and incorporate them into the current plan, re-evaluate affected dependencies and apply targeted revision-bound edits without stopping independent productive work or discarding verified progress. New owner intent supersedes affected older work, not unrelated tasks.
- Show actual agent activity in the existing IDE: real file/tab navigation, incremental character-level code from live generation and exact corrective edits, with draft/verified/applied states. No fabricated typing, fake progress or blocking narration.
- Develop the shared programmatic AI augmentation layer for less capable local models on top of the proven Supervisor mechanisms; one shared native Rust implementation per contract, not a second general engine or a requirement to launch migration. See [roadmap](docs/MASTER_ROADMAP.md#continuous-autonomous-software-development--owner-decision-2026-12-23), [architecture](docs/NATIVE_MODULAR_ARCHITECTURE.md#continuous-development-and-live-corrections--owner-contract-2026-12-23) and [Adaptive AI Engine](docs/ADAPTIVE_AI_ENGINE.md#programmatic-agent-augmentation--owner-decision-2026-12-23).
- "Never stop" means no conversational or artificial idle barrier while authorized actionable work remains. Preserve explicit Stop/Cancel, required consent, hard safety/resource limits and truthful blocked/completed states. Do not keep generating useless work after verified completion, bypass Guardian, or claim 100% from generated code. Continue the current Supervisor-first acceptance sequence; this decision binds all future applicable implementation slices, not immediate deployment.

## Public website and explorer — mandatory owner decision 2026-12-23
- Read and follow [PUBLIC_WEBSITE_MAINTENANCE.md](docs/PUBLIC_WEBSITE_MAINTENANCE.md) for every applicable product, network, documentation or security change. Maintain both languages, verify actual public data, review at least weekly during active development, urgently address confirmed security issues, version a single tested ZIP and retain source/evidence in STABLE. Never expose secrets or bypass deployment/acceptance gates.

## Resilient recovery and independent payment approval — mandatory owner decision 2026-12-23
- Follow [RESILIENT_RECOVERY_POLICY.md](docs/RESILIENT_RECOVERY_POLICY.md). All platforms and integrated/standalone components must support automated encrypted multi-provider backup and authenticated recovery, preserving existing history and account identity. QR/TOTP and PIN for account access; validator-enforced independent transaction-bound mobile/hardware approval for outgoing funds. No plaintext recovery secrets in cloud, no automatic genesis, no bypass or production activation before acceptance.

## Python first — mandatory before any Rust implementation or repair
- Read the entire relevant pinned Python implementation, callers, tests, contracts, error/recovery paths and UI.
- Compare with existing Rust first; map Python symbols to Rust as equivalent, partial, missing or conflicting.
- Implement only demonstrated gaps; new features require an explicit roadmap contract and documented absence of a Python counterpart.
- Preserve all Python reference code until accepted replacement. Preserve actual functional and visual parity, existing improvements, safeguards and tests.
- Record exact source paths/blob IDs, affected Rust paths, gaps and verification in the reference evidence ledger; see [checker](tools/blackchpok_check_agent_rules.py).
- No fabricated reference, placeholder behavior, invented API, duplicate subsystem, deletion of working features or weakening tests to pass.
- Reuse canonical shared modules, existing tools, typed ports/commands/state machines and applicable consumers in the same slice.

## Names, architecture and safety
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
Read applicable sections of the preserved full rules (line ranges refer to the immutable original), plus the linked canonical documents:
- Python/Rust mapping and Supervisor: lines 63–141, 178–271, 455–517; [overnight evidence](docs/NATIVE_MIGRATION_OVERNIGHT.md).
- Naming and rights: lines 3–26, 434–454, 476–480; [name register](docs/NAME_REGISTER.md), [IP transition](docs/IP_DEPENDENCY_TRANSITION.md), [LICENSE](LICENSE).
- Architecture, model/runtime, modular lifecycle: lines 84–95, 193–262, 279–312, 416–433, 455–495; [architecture](docs/NATIVE_MODULAR_ARCHITECTURE.md).
- Verification, continuity, metrics and publication: lines 37–62, 96–145, 166–177, 263–337; [roadmap](docs/MASTER_ROADMAP.md).
- UI, accessibility, cross-platform and confidentiality: lines 27–36, 146–151, 338–385, 481–505; [security](docs/SECURITY_ARCHITECTURE.md).
- Community/support, deferred ecosystem and specialized capabilities: lines 152–165, 386–426; [roadmap](docs/MASTER_ROADMAP.md).
- Discovery, credentials, paid opt-in and Python-first obligations: lines 506–517 plus actual Python web_ai.py and relevant Rust adapters.
- If scope is uncertain, read the full preserved rules. The coordinator carries applicable constraints into bounded worker prompts, not the entire archive by default.
