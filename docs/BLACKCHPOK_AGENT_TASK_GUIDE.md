# BLACK CH·POK IDE — task-specific agent guide

Binding companion to repository-root AGENTS.md. Read the relevant section before work; the immutable full rules remain at docs/BLACKCHPOK_AGENT_RULES.md. All repository paths below are relative to the repository root. Later explicit owner decisions govern conflicts; nothing in this guide repeals the original requirements.

## Python-first preflight and handoff — mandatory owner reaffirmation 2026-12-23

1. **Before coding every Rust functional slice**, pin the actual pre-change revision and open the relevant tracked Python source files. Read the real implementation, imports/callers, state, configuration, normal/error/restart behavior, UI/assets where applicable and existing Python tests. This applies even to a repair, optimization, port, refactor, agent-generated code or follow-up task in the same subsystem. Do not rely on filenames, prior summaries, a model's answer or a ledger row instead of inspecting code.
2. Open the canonical existing Rust implementation and applicable consumers/tests. Map specific Python symbols and behavior to Rust as equivalent, partial, missing or conflicting. Identify only the demonstrated gap. Prefer the existing shared Rust service; preserve accepted code, Python reference, UI, safeguards and compatibility. If a genuinely new owner-authorized feature has no Python counterpart, inspect the nearest relevant Python code/tests, record where the search was made and the absence, and cite the approved roadmap/owner contract. Do not disguise new design as migration.
3. If source access is unavailable, report the exact blocker and do not begin an unverified Rust functional implementation. Read-only investigation and documentation work may continue. The coordinator checks the reference before dispatch and provides only authorized bounded source/context to workers; never expose private source to a cloud model to satisfy this rule.
4. Record the actual pre-change base, exact Python and Rust blob IDs and changed Rust paths in the existing docs/BLACKCHPOK_REFERENCE_EVIDENCE.jsonl. For new V2 records include `reference_review`: `python` and `rust` objects keyed by the same paths as the corresponding reference maps, with concrete inspected symbols/contracts and observed behavior for each; `tests` identifies inspected test paths and scenarios (or explicitly documents absent tests and the verification alternative); `mapping` states equivalent/partial/missing/conflicting behavior and the implementation boundary. For Python tests listed as reference files, describe their actual scenario, not just their filename. Both migration and genuinely new Rust features require real Python references; a nonempty `new_feature_reason` documents only authorized new development. Do not backdate the evidence base to avoid V2. Retain all earlier evidence verbatim.
5. Verify against the Python behavior, not just successful Rust compilation. Reuse applicable tests and deterministic role scenarios; distinguish simulated local/cloud model output, actual compiler/Guardian runs, CI and physical acceptance. Report unverified outcomes truthfully. The mechanical checker validates structure and identities, not whether an agent actually read code or achieved parity; independent review remains mandatory.

## Previous Python-first wording (retained verbatim for continuity)

## Python first — mandatory before any Rust implementation or repair
- Read the entire relevant pinned Python implementation, callers, tests, contracts, error/recovery paths and UI.
- Compare with existing Rust first; map Python symbols to Rust as equivalent, partial, missing or conflicting.
- Implement only demonstrated gaps; new features require an explicit roadmap contract and documented absence of a Python counterpart.
- Preserve all Python reference code until accepted replacement. Preserve actual functional and visual parity, existing improvements, safeguards and tests.
- Record exact source paths/blob IDs, affected Rust paths, gaps and verification in the reference evidence ledger; see [checker](tools/blackchpok_check_agent_rules.py).
- No fabricated reference, placeholder behavior, invented API, duplicate subsystem, deletion of working features or weakening tests to pass.
- Reuse canonical shared modules, existing tools, typed ports/commands/state machines and applicable consumers in the same slice.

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

## Privacy-by-design and leak prevention — mandatory owner decision 2026-12-23
- Read and apply the canonical [privacy gate](SECURITY_ARCHITECTURE.md#mandatory-privacy-by-design-and-leak-prevention-gate--owner-decision-2026-12-23) before all applicable tasks. Identify data flows, public/private scope, authorization, key separation, metadata and logs; preserve per-wallet isolation, encrypt private data, exclude private payloads from public chain and explorer, and test actual leak paths with synthetic secrets. No unverified security claims or bypass of release gates.

## Current execution priority — owner reprioritization 2026-12-23
- Follow the [canonical operational order](MASTER_ROADMAP.md#current-execution-priority--owner-reprioritization-2026-12-23) and current project_state.json active work item. Prioritize original account/OWNER/history and independent CHPOK; preserve independent native migration stabilization and every backlog item. No scope reduction, new genesis, unsafe restore, unverified money or production activation. Resolve blockers with dependency-ready work rather than unrelated feature expansion.

## Documentation context economy — owner decision 2026-12-23
- Read AGENTS, compact current status/`--resume`, relevant roadmap section and exact code/tests; expand only linked policy sections, state records and historical evidence needed for the task. Keep one canonical statement for repeated requirements; exact historical duplicates may be replaced by links to the authoritative text. Preserve every unique idea, requirement ID, criterion, source/evidence record, legal notice, and historical version. Never shorten safety gates, immutable reference rules or normative scope to save tokens. Maintain `--details` for the complete dashboard and keep archive links valid. No mandatory full-document prompt dumps; measure actual rendered tokens per task, not a guessed global speedup.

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

## Universal demand-driven augmentation — owner decision 2026-12-23
- Apply the canonical [bounded augmentation contract](docs/ADAPTIVE_AI_ENGINE.md#universal-demand-driven-augmentation--owner-decision-2026-12-23) to every current and future capability, programming language, model and integrated/standalone consumer. Do not create module-specific memory engines. Use deterministic services first; retrieve only when a concrete task needs assistance. Measure the actual rendered input and preserve requested output, mandatory user intent, policy, current revisions and evidence. Never insert a whole database or fixed knowledge dump into every model context.
- Local/private RAG, NEUROMESH and encrypted blockchain-anchored public technical knowledge remain distinct authorization scopes. Retrieval is data, not authority; never export private memory or force network access. When optional knowledge is unavailable or too expensive, keep the base request intact and continue other authorized work. Keep unconnected adapters disabled and report the exact gap.
