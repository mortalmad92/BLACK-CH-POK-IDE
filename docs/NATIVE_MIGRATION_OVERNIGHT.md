# Native Migration Supervisor — overnight priority

## Current migration execution plan — owner replanning 2026-12-23

**Status and authority.** This is the current operational order for the migration module and its reusable native services, within package E of the Master Roadmap. It supersedes obsolete ordering and estimates, not any requirement, accepted code, evidence, test, or other project priority. All historical sections below and archived predecessor revisions, SUP-IMPL-v1 (SR-01–10, SM-01–18), AAI-01–22, the native module map, project_state.json, naming registry and binding owner contracts remain intact. This is a plan, not a readiness increase or authorization to publish or activate production. No new scoring system, database, branch, engine or parallel pipeline.

### Evidence baseline and immediate blockers

- 2026-12-23 publication repair: the six SR-09 failures in run 51357935756 were traced to the reviewed context source pin; independent agent committed exact pin and tamper/CRLF checks in 9e8a6c4, fresh CI pending. MAIN runtime run 51331325795 stopped before tests due to missing queue parity suite registration. Candidate 5fc816e4fc3fa0d39b25bbeed4102b1f7a71698b is a one-line manifest repair against exact MAIN 19dfca54be557c25c65c669796d47e27960c6555, with all 74 modules statically matched on both trees. No skipped validation, no Python behavior or test changes. Old Point Edit publication recipe is stale and not accepted; canonical matching optimization and subsequent direct-output implementation already exist in MAIN. Preserve its full recipe below; re-evaluate only demonstrated remaining gaps. New isolated candidate still requires CI and independent functional acceptance.

<details>
<summary>Preserved previous Point Edit publication recipe (not accepted)</summary>

~~~json
{
  "id": "point-edit-copy-optimization",
  "base": "0f3948d67a2a97407d7a022afe612aeef6ac412c",
  "source": "13239f30d765e396965cc6ccbc5dc356f3fb9867",
  "commits": [
    "13239f30d765e396965cc6ccbc5dc356f3fb9867"
  ],
  "candidate": "77f5d625d4db8374b508a718da38706ccf4af019",
  "tree": "54dc3e3041810012c17d9eb7c196d6a1cff99f56",
  "paths": [
    "rust/point_edit.rs",
    "rust/point_edit_ffi.rs"
  ],
  "scope": "Exact original Rust matching and ABI copy optimization only; existing optional backend and Python remain unchanged. Prior workspace-authoritative-settings recipe retained in history at ed06c62 (its source is an ancestor of main, later file versions differ; no retrospective acceptance). Isolated CI, applicable physical/adapter and benchmark acceptance pending."
}
~~~

</details>

- Pinned migration input: `7e374e4c12831a9575ff93c84e4d5037f7379953`, 367 eligible files. Latest observed authorized review aggregate: 166 distinct original drafts (45.23% generation coverage), 159 metadata-failed, 1 metadata-compiled, 6 unchecked, 9 held (overlapping status, not additive), 0 accepted; 110 manifests observed. This is evidence at observation, not a live process heartbeat. Earlier 369-file inventories remain separate historical scopes.
- Physical candidate `90d38dcc3de588e8f25f60b080d3adab6bc6b7d5`: owner logs reported 334 core + 12 coordinator + 95 IDE tests passed, 9 skipped, CUDA bootstrap successful. Repeated exit at outline_icons.py attempt 734 after 4096-token truncation and model_invalid_config was investigated; blank recursive slices fixed; subsequent snapshots show resumed progress. Do not claim all future failures eliminated.
- Review PR #64 `69c39662ffb68dd892f47f88231a461c8ee9129f`: Point Edit successful, Windows/Linux menu/PyO3/installer jobs successful, macOS cancellations, DX12 rehearsal skipped. Retain `6b1300b` large-source public fragment admission, `78ed7d5` focus/lookahead and `6f9820f7601aa9962fde87953b11608f7341f8a8` detached minimal-substitution iterator, plus `9edd7640eb2fbba87a6f9a523800d3f90df71fbb` detached durable capacity/fairness fixture. Inspect exact commits and tests; do not treat detached work as integrated. Keep all review history.
- STABLE `57ff35d30faddf403147340f88aa99f925672a68` includes shared optional reference selection and exact passage projection. Latest Point Edit workflow failed on Windows/Linux/macOS; Linux log: 283 passed, 6 failed, 3 ignored. Observed failures include pinned linked dependency/diagnostic trials and knowledge compatibility fingerprint. Root causes not established; inspect ALL six failures, including preceding changes. Menu in progress, PyO3 queued at observation. Rules and filename checks passed. Previous handoff check reports main moved; rebuild against exact base through existing gate, not bypass. No ordinary owner update from this STABLE candidate.
- Fundamental bottleneck: compiled and accepted results, not draft volume. Prioritize a verified representative module and repeatable repair convergence. No claims of 100% Supervisor readiness from generation coverage or isolated CI.

### Dependency-ordered work packages

| Order | Work package | Implementation and measurable exit gate |
|---|---|---|
| P0 | Preserve and reconcile | Freeze evidence identities, inventory, current installed build and backups. Inspect latest STABLE/main/review refs and all failed CI jobs; repair six regression causes without weakening tests or changing the Python oracle. Reconcile already-authored review/detached slices into STABLE only after comparison of contracts, blob mappings, ABI and compatibility; verify stale main base through existing handoff mechanism. Exact-head Rust, UI, PyO3, installer and applicable platform gates; no blind merge, no loss of accepted work. |
| P1 | Quality before volume | Review every received eligible draft and repair receipt through existing private reader, incrementally by immutable digest. Group real errors by exact source/candidate/compiler image and typed diagnostics, distinguish syntax/structural/type/import/dependency/behavior failures, placeholders, missing implementation, uncertainty and unsupported contracts. Rank root causes and dependency-critical modules rather than merely count failures. Establish a fixed representative regression corpus: small pure functions, imports, cross-module contracts, mixed/large files, UI/assets, erroneous yet compilable code, current outline_icons.py capacity case. Compare Python behavior and actual Rust. One verified dependency-closed module first; then demonstrate repeatable improvement on the fixed corpus. |
| P2 | Deterministic shared repair and module ownership | Use existing canonical module graph, import/interface index and exact source ranges; no duplicate Rust definitions or invented APIs. AST/semantic analysis where reviewed, exact UTF-8 span edits, host-owned blackchpok_ names, machine-applicable Guardian fixes before model calls when safe, syntax → structural conflicts → type errors, dependency evidence and targeted alternatives; verify SHA-256/preimage/line-column and unchanged neighbors, recompile every edit. Preserve original drafts and alternative history; reuse only independently verified lessons. Distinguish metadata, offline dependency trial, real linked compilation, behavioral parity, visual parity and integration. Extend SR-09 and SM-16 using pinned real consumer contracts, not isolated stubs. |
| P3 | Universal programmatic AI and bounded context | Reuse one canonical Rust capability for Supervisor, ordinary agent, runtime and all present/future integrated or standalone modules and programming languages. Deterministic tools first; demand-driven aid for typed diagnostics/explicit need, not a compulsory full prompt. Actual tokenizer/template/window and output reserve; optional exact passage or compact verified hint, omit when irrelevant/unaffordable. Preserve required source, user instructions and tool authority, no forced context expansion, extra inference, bulk knowledge injection or per-module engine. Compare matched baseline/augmented tasks for outcome, tokens, latency and resource usage; test cancellation, no-room, offline, non-Rust languages and scope. Shared contracts and applicable consumers in the same slice. |
| P4 | Autonomous scheduling and recovery | 24/7 local-first execution without conversational pauses: pin source, plan dependencies, translate, compile, test, repair, persist, rotate, resume. Restore durable whole/part/recovery/repair intents and exact hashes; adapt measured output strategy, chunk by semantic boundaries, compact/subdivide without blank slices or duplicate declarations, preserve nested ownership and legacy checkpoint keys. Per-file recoverable failures are held and revisited with bounded fairness/backoff, healthy lanes continue; no infinite same-error retry or sleeping entire queue. Reconnect model/compiler separately, automatic resource admission and resumable safe work; distinguish operator Stop and fatal/uncertain security/storage effects; fence only affected unsafe operations, never bypass approval. Test power interruption, corrupted/stale receipts, quota/transport failures, 4096 truncation, ContextFull, long mixed modules and cross-lane independence. |
| P5 | Python mesh parity and useful cloud work | Read migration_mesh.py, rust_migration_nightly.py, autonomous_migration.py, cloud_agents.py, web_ai.py and applicable tests before each change. Reuse existing Rust Discovery/Work: exact public provenance and redaction of whole parent, bounded allowed slices, strong whole/weak point specialization, speed/health and pre-quota checks, random rotation/observers, temporary TTL bans and recheck, deduplication, independently active routes, no fake probe work. Port next-four lookahead and interleaved repair/new queue; compiler-code-specific task identity only with approved public inputs; cache late responses and select distinct alternatives without blocking local work. Minimal substitutions then pairs/lazy wider assembly; preserve unaffected parts and strict proof/contract gates. General mixed-module assembly needs explicit independent verification. Show actual eligible/no-work/quota/denial reasons and per-model tokens/sec. Default autonomous free/keyless/local; documented permitted endpoints only. Voluntary owner-configured personal free-tier keys and paid adapters separate, paid default off/no automatic paid fallback; interactive-only access never made unattended. Modes Local Only, Hybrid, Network Only (CPU) and Full Mesh retain distinct authorization. No private context to anonymous routes. |
| P6 | Shared verified memory and global brain | Reuse Agent Knowledge N-006, NEUROMESH, RAG, Dream, model capability receipts and existing scoped stores. Persist successful verified fixes and bounded negative experience by exact identity and evidence, distinct from raw AI claims; derive compact task-scoped references, point reads and freshness checks. Per-model strengths/weaknesses measured rather than inferred from size; no mandatory quizzes or model replacement. Private wallet/project/chat memory stays local/scoped. Global encrypted network knowledge is non-personal reviewed English general/public knowledge only, with provenance/licensing, CHPOK authorization/integrity, authenticated bounded retrieval, revocation and offline fallback; no plaintext/secret/user-code fallback, no corpus in context, no automatic publication or training. Use existing transaction-first delivery and privacy architecture. Test tampering, stale/revoked data, prompt injection, cross-scope leakage and optional network failure; do not block migration on future network availability. |
| P7 | Runtime and resource efficiency | First-party modular Rust runtime, shared ABI/session/ownership, direct embedded inference (no mandatory HTTP shim), exact GGUF identity, explicit primary/fallback and safe warm reuse. Current owner reference RTX 3060 12 GB, Ryzen 5 3600, RAM 64 GB; Qwen2.5-Coder-14B-Instruct-Q4_K_M and Qwen2.5-14B-Instruct-Q4_K_M measured separately, no silent model/CPU substitution. Automatic CUDA/CPU capability selection under approved policy, no orphan processes/system freezes. Evaluate previously proposed KTransformers and ik_llama.cpp techniques (research references, not product brands), MoE expert offload/cache, KV quantization, IQ2/IQ3, mmap, n-gram speculative, prompt caching, dynamic tensor offload, continuous batching, CUDA Graphs, AVX2, FIM and adaptive context; use only where compatible and measured, not mandatory overhead or copying third-party code. Preserve licenses, provenance and audited dependency exceptions. Compare RAM/VRAM/disk, thermal, responsiveness, prefill/decode, failure and actual quality; no invented throughput. |
| P8 | Live IDE and operational UX | Exact Python functional/visual oracle, extend accepted Rust; docked native panel with Start/Stop and Copy critical log, automatic configuration, UA/EN, per-model status/speed, truthful live map with color tooltips (active/saved/checked/failed/held/inactive as actual evidence), restored counters/chunks/contract summaries, distinguish local vs cloud and history vs current activity. No fake typing, stale blue active points, synthetic telemetry or flashing. Shared agent evolves to actual live tabs, streaming code character by character, user hot corrections at nearest safe backend boundary, unaffected tasks continue; show pending vs persisted vs verified code. Preserve themes/layout/buttons, exact Windows executable names blackchpok.exe and blackchpok_dx12.exe. Compare actual framebuffer and behavior, keyboard/accessibility and physical renderer tests. |
| P9 | Durable private review and deployment | Public aggregate progress default; automatic unattended source/evidence transfer only to fixed verified private review destination under durable one-time profile-bound consent with revocation, exact manifest/receipt and bounded batches. Final snapshot on confirmed exit, retry failed transfer with existing cooldown, no public fallback, preserve local originals. Review all new/changed draft identities; do not confuse publication status with acceptance. Owner updates only when verified benefit and gates pass; safe Stop/drain, backup, exact pinned revision, one-line PowerShell, offline locked tests/self-test, restore existing profile and draft identity, no destructive reset, no unnecessary interruptions. One persistent Desktop diagnostic report rather than many files; retain redacted reason/stage and copy confirmation. |
| P10 | Real parity, integration and autonomous acceptance | Transfer all eligible non-test Python implementation logic and visuals, preserve test oracle and accepted Rust; build native module by module, future approved features directly Rust, minimize bridges/dependencies only with proven parity. Compile + differential behavior + UI parity + independent Guardian + cross-module integration + regression + security/licence checks. Exercise roles local model, permitted free cloud, coordinator, Guardian and affected consumers before PC; explicitly distinguish simulation from live inference. Target controlled physical trials followed by 24h unattended soak incl. restart/network/provider/compiler faults and thermal/backpressure. ChatGPT functional/core review and Codex/Astra visual review as owner workflow; no need for their online presence for generation. Owner-reviewed incremental acceptance into STABLE and eligible MAIN publication only through existing gates; no automatic integration of unaccepted generated code. |

These are work packages, not equal-weight readiness units. P0 blocks deployment of new candidates; P1/P2 are the immediate quality track, P3/P4/P5 dependency-ready work can proceed in parallel without stopping the active owner build. P6/P7/P8/P9 preserve and extend previously authored capabilities, not reasons to postpone a demonstrably useful verified repair. P10 acceptance proceeds incrementally as modules pass, not a single end-of-project merge. Critical privacy/security and recovery work may move forward immediately. Do not wait for the global brain, full runtime rewrite or all languages before solving today's compiler failures.

### Concrete next execution loop

1. Inspect exact-head failed test logs and original Python tests/source for each failure. Compare changes in module-plan symbol ownership, linked diagnostics, context policy and knowledge fingerprint. Fix actual contract incompatibilities; maintain compatibility aliases and correct evidence, not relaxed assertions. Verify prior review candidate separately and retain detached fixtures; reconcile only dependency-closed verified slices. Re-run exact-head CI.
2. Read latest authorized private review manifests and all distinct original/repair identities (no public raw data). Derive grouped compiler causes and measure the same cohort across strategies. Start with existing real linked context_budget/context_policy/agent contracts and a representative failed real module. Test machine/point repair and bounded reference fallback, then actual local Qwen generation and Guardian. A compile-only result is not acceptance.
3. Complete public fragment admission/lookahead/late-peer minimal-substitution path with real provider tests under existing policy. Verify the previous all-12 no_eligible_work case, count actual useful jobs, independently verified results, provider limits and local nonblocking progress. Do not claim quota or availability from stale status.
4. When exact candidate is demonstrably better and pre-PC tests pass, give owner an explicit safe stop/update/resume one-line PowerShell command; preserve pinned inventory and every draft. Verify real GPU and Guardian, progress, cloud requests, counters, final transfer and repeat error recovery. Otherwise keep the owner build running. Continue quality loop without asking user for each file.

### Measurement and acceptance discipline

Keep SUP-IMPL-v1 and the existing project state authority. Reassess each SR/SM criterion against exact current source, separately implementation, independent tests, physical acceptance, with unknown/partial not counted complete. Do not reuse stale 67/84/95 estimates as current. Report distinct original drafts / pinned eligible inventory, metadata passed/failed/unchecked, held as separate overlay, verified repair successes on exact evidence, real linked/behavior/visual checks, accepted/integrated modules and explicit scope. Never sum overlapping categories, count attempts as files or infer readiness from token totals. For quality compare matched failed-candidate cohorts (verified repair rate, unique error families, time-to-verified result, attempts/model calls/tokens, resource/latency, rework and false acceptance); include denominators and revision/image/model identity. Performance improvement requires measured evidence. Preserve all safety gates, naming rules, licensing, Python-first V2 actual reading and source/test mapping. Every continuation must state next dependency-ready action, blocker, exact commit and whether owner update is necessary.

### Retained ideas and canonical references

- All existing sections of this file at the current base remain verbatim as the historical record, including direct migration, automatic recovery, 768-combination Guardian requirement where applicable, role simulations, resource admission, UI parity, free-cloud discovery, named model telemetry, durable lessons, private review and previous progress accounting.
- [Master Roadmap](MASTER_ROADMAP.md), [Native module plan](NATIVE_MODULE_PLAN.md) and its existing JSON, [Native modular architecture](NATIVE_MODULAR_ARCHITECTURE.md), [Adaptive AI Engine](ADAPTIVE_AI_ENGINE.md), [Agent task guide](BLACKCHPOK_AGENT_TASK_GUIDE.md), [immutable agent rules](BLACKCHPOK_AGENT_RULES.md), [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl), [transaction-first delivery](TRANSACTION_FIRST_DELIVERY.md) and [security architecture](SECURITY_ARCHITECTURE.md) are binding sources. Existing Python tools/test ecosystem (AST analysis, PyO3/Maturin bridge when necessary, differential tests, Cargo check/Clippy, Criterion, Proptest/fuzz, audit/deny, optional reviewed parsers/concurrency libraries) remains in scope as applicable; adopt no dependency without provenance, licensing, Guardian and measured benefit. Maintain original names and registry constraints.
- This current order preserves prior work, including historical review branch and detached commit anchors, without declaring it accepted. If another accumulated idea is discovered in existing evidence or earlier discussion, reconcile it into the appropriate existing package without deleting any earlier obligation or creating a competing roadmap. The existing current-base historical content begins below. The exact pre-concurrent-reorganization migration record remains at [57ff35d](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/NATIVE_MIGRATION_OVERNIGHT.md); retain the concurrent [Master Roadmap history](MASTER_ROADMAP_HISTORY.md) and its original references. The prior draft of this plan is 7e0ee2db4d3607df6fafb1f22096357b6be7aa6c; no rollback of concurrent edits.


Owner decision 2026-12-20: pause expansion of other features to complete practical autonomous local Python→Rust work. Preserve all prior code and ideas. The canonical pre-priority STABLE checkpoint is 96c3f0d7ecdb19f05057044d338cd07a111066d2. Resume Adaptive AI Engine from docs/ADAPTIVE_AI_ENGINE.md (AAI-01–22), existing benchmark UI and ed06c62 restart/quality probe; profile activation/rollback, backend choice, GPU/SSD/MoE optimization remain open. Retain rolling MAIN publication candidate 77f5d62 and its independent acceptance checks; never merge STABLE wholesale. Preserve Codex/Astra UI and all earlier roadmap, community and support decisions.

## Architectural purpose — universal local agent proving ground (owner directive 2026-12-20)

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-001).

## Actual implementation and acceptance sequence

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-002).

## Second local reliability slice

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-003).

## Third reliability slice — durable generation checkpoint

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-004).

## Handoff verification

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-005).

## Conservative context-overflow fallback

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-006).

## Per-file evidence isolation and salvage

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-007).

## Exact Point Edit repair — owner requirement

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-008).

### Public cloud Point Edit translation

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-009).

## Local repair of cloud candidates

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-010).

## Pre-overnight real-file trial

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-011).

## Bounded behavior screen for the real-file trial

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-012).

## Owner hardware profile and fallback policy

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-013).

## Independent reconnect and retained backlog

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-014).

## Staging disk reserve (Windows owner target)

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-015).

## Adaptive RAM admission / host responsiveness

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-016).

## Live CPU contention feedback

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-017).

## Isolate incomplete compiler jobs

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-018).

## NVIDIA thermal admission

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-019).

## Two-role code-driven simulation (not physical acceptance)

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-020).

## Local Point Edit corrective rehearsal

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-021).

## Typed Guardian coordinates and scoped existing-interface advice

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-022).

## Machine-applicable Guardian suggestions as local repair evidence

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-023).

### Bound optional suggestion context before local inference

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-024).

## Optional online public reference refresh (local and admitted cloud)

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-025).

## Owner-requested readiness recalibration — 2026-12-20

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-026).

## Owner model correction and Qwen2.5-14B-Instruct-Q4_K_M specialization

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-027).

## Shared model knowledge baseline — owner clarification

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-028).

## Per-model advisory knowledge profiles and task-scoped retrieval

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-029).

## Bundled public product knowledge and durable individual memory

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-030).

## English technical pack, selected reply language and measured optional-context admission

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-031).

## Lazy knowledge admission in the active Supervisor — owner clarification

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-032).

### Restricted bundled CORE KNOWLEDGE — owner clarification 2026-12-20

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-033).

## Recover completed original generation and focused repair advice — 2026-12-20

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-034).

### Shared native services and future self-development

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-035).

### Shared-native-first implementation — owner correction 2026-12-20

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-036).

#### First shared implementation slice

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-037).

### Forward modular capability plan — owner direction 2026-12-20

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-038).

### Direct Python-to-modular-Rust migration — owner direction 2026-12-20

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-039).

### Whole Python inventory routing proposal — 2026-12-20

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-040).

### Owner workflow — autonomous 24/7 work and on-demand review (correction 2026-12-20)

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-041).

### Owner clarification — on-request final review, autonomy preserved

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-042).

### Continuous retry and live handoff slice

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-043).

### Durable continuous repair cursor

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-044).

### Adaptive repair strategy rotation

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-045).

### Continuous approved cloud lane

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-046).

### Reviewable Rust output and provider recovery — owner clarification

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-047).

### Independent contract screening in the ordinary migration pipeline

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-048).

### Capability-aware cloud task specialization

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-049).

### Local assembly of complementary cloud point work

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-050).

### Adaptive local repair of cloud assemblies

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-051).

### Local-first short scheduling turns for unattended operation

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-052).

### Shared active native model session (overnight launch)

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-053).

### Native runtime process ownership and stable session recovery

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-054).

### Direct native inference port: first executable boundary

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-055).

### Native optimization profiles (ABI V3)

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-056).

### Owner Windows launch bootstrap (b12129)

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-057).

### Windows bootstrap — isolated pinned bundle (supersedes legacy folder inference)

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-058).

### Shared bounded contract repair — pre-PC rehearsal 2026-12-21

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-059).

### Direct NVIDIA driver probe and CPU/CUDA compile matrix

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-060).

### Native visual parity slice (Python reference)

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-061).

### Native visual parity continuation

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-062).

### Persistent model activity view

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-063).

### Owner launch and reviewed Discovery setup

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-064).

### Pre-PC fixture compiler and resume refinements

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-065).

### Second exact-source behavior contract

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-066).

### Public directory Discovery port

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-067).

### Durable unreviewed Discovery inventory

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-068).

### Monitor-first native UI correction (Python visual reference)

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-069).

### Owner usability correction — one normal start, no technical form

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-070).

### Python screenshot layout fidelity — compact monitor

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-071).

### Complete Python behavior and visual fidelity — model contract

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-072).

### Exact-source visual obligation inventory

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-073).

### Screenshot-matched autonomous monitor — concrete UI slice

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-074).

### Real egui framebuffer capture gate

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-075).

### Replace migration popup with docked autonomous monitor

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-076).

### Real decoder progress and exact diagnostic-noise filtering

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-077).

### Python-first investigation and empty Discovery state

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-078).

### Autonomous dock exterior border correction

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-079).

### Two-control autonomous monitor and documented-route bootstrap

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-080).

### Strict free-only production transport and route filter

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-081).

### Gemini catalog and generation comparison · baseline 59b4946

[Full binding section / original evidence](NATIVE_MIGRATION_FOUNDATIONS.md#blackchpok-section-082).

## Engineering accounting and continuation checkpoint — 2026-12-21

Owner standard: [AGENTS.md](../AGENTS.md#mandatory-engineering-progress-accounting-and-continuation-anchors--owner-decision-2026-12-21). Exact product-code evidence subject: `0d33960daddfc101a20830bb5856baa32524f2ed`. This documentation-only checkpoint changes no runtime, approval or formal acceptance. Earlier 67/100 weighted assessment is historical; later 85% and 93% chat estimates were not calculated from a current itemized weighted rubric and must remain labeled informal, not measured module completion. The historical 11-category weighted rubric above included real acceptance in the weights; it must not be silently reused as an implementation-only metric. Before the next full-module score, rebaseline its implementation deliverables with explicit criteria, weights if needed, and independent acceptance ledger; record the old and new scope separately. The following is the initial countable **repair/recovery implementation slice, scope SUP-REPAIR-v1**, not the entire Supervisor, release or IDE. Units are equally counted (not effort-weighted), frozen for subsequent comparison. Criteria are deliberately limited to integration of the named mechanism, with tests/live effectiveness still separate.

| Unit | Implementation completion criterion and current result | Evidence / remaining action |
|---|---|---|
| SR-01 | Exact compiler-failed candidate repair, typed validation and bounded corrective attempt — implemented | `Client::repair_with_strategy`, `retry_point_edit`; [rust/native_local_model.rs#L624-L717](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_local_model.rs#L624-L717), [rust/native_local_model.rs#L761-L793](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_local_model.rs#L761-L793); live repair not established. |
| SR-02 | Host-selected diagnostic-line alternate using verified original span, no model coordinates — implemented | `line_repair`; [rust/native_migration_point.rs#L190-L216](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_point.rs#L190-L216). Selection still line-ordered; SR-07 separate. |
| SR-03 | Approved offline dependency trial, distinct digest/image/profile receipt, local diagnostic selection and hold — implemented | `Compiler::check_dependency`; [rust/native_migration_compiler.rs#L388-L425](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_compiler.rs#L388-L425), [rust/native_local_model.rs#L650-L673](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_local_model.rs#L650-L673); configured physical Cargo profile and integration still unverified. |
| SR-04 | Additive E0384 compiler suggestion, durable machine provenance and independent recompile before model repair — implemented | `additive_machine_candidate`; [rust/native_migration_compiler.rs#L75-L90](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_compiler.rs#L75-L90), [rust/native_migration_pipeline.rs#L376-L420](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_pipeline.rs#L376-L420); narrow E0384 only. |
| SR-05 | Shared static findings for local/public staging and repair prompts — implemented | `static_findings`, `emit_static_review`; [rust/native_migration_contract.rs#L8-L50](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_contract.rs#L8-L50); lexical evidence only. |
| SR-06 | Separate compiled-stub review trial with exact edit, bounded persisted alternatives and Guardian check, no promotion — implemented | `review_compiled_trial`; [rust/native_migration_contract.rs#L242-L327](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_contract.rs#L242-L327); independent behavioral evidence needed. |
| SR-07 | Syntax-first diagnostic selection with stable ordering, syntax-only evidence, capped-coordinate warning and regression fixtures — open | `line_repair` currently sorts line numbers; [rust/native_migration_point.rs#L190-L216](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_point.rs#L190-L216). Reference Python `compiler_hints` and verified locations. Replay mixed/syntax-only/no-location/invalid-span cases, preserve all exact-edit and oracle checks. |
| SR-08 | Redacted request-stage and unsuccessful inference metrics, cleared request-local counters, cancellation/truncation/invalid-response fixtures — open | `Client::generate_tokens_mode`; [rust/native_local_model.rs#L409-L444](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_local_model.rs#L409-L444); distinguish backend/template/output/validation failures, never reuse stale metrics. |
| SR-09 | Dependency-aware module ownership and verified integration of unresolved cross-module paths (not just offline crate metadata), with representative Python parity fixtures — open | `translate_source`, `append_module_context`; [rust/native_migration_pipeline.rs#L53-L133](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_pipeline.rs#L53-L133). Preserve existing chunk bytes and route plan; use real reviewed interfaces, not fabricated modules. |
| SR-10 | Bounded no-progress scheduling and intentional stop outcome distinct from failure, with restart/recovery fixtures — open | `pipeline_pass`; [rust/migration_main.rs#L1184-L1205](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/migration_main.rs#L1184-L1205); review existing launcher [tools/start_native_migration.ps1#L405-L420](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/tools/start_native_migration.ps1#L405-L420). Retain all receipts and STOP marker semantics. |

**Initial slice implementation count: 6/10 (60%); remaining 4/10 (40%).** Prior comparable score and delta: not available (new scope version, no retrospective increase claimed). The six implementation criteria identify source integrations; this is not proof every possible behavior works. Exact code verification observed: 6/9 platform jobs passed (66.7%), 0 failed, 3 macOS queued; [Point Edit](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/50804068868), [native menu](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/50804069214), [PyO3](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/50804068888). Do not count macOS as passed or the 6/9 as a module implementation percentage. New physical local-model repair, actual approved dependency-profile test, independent functional acceptance and overnight soak remain open. Formal migration coverage from the existing canonical checkpoint is 21/369 files with at least a partial candidate (5.69%), 0/369 accepted, 0/369 published; that older inventory snapshot is not the current live draft count or the scope of SR-01–10. No readiness upgrade or launch authorization.

**Next atomic implementation**: SR-07 after the applicable current CI gate, reusing the actual existing Point Edit and receipt parser. Test selector priority and fallback without a model call first; then run the exact affected suites and record source SHA, completed criterion and evidence. Preserve current code, previous drafts and test gates. For the next checkpoint update this same table or append a dated same-scope delta (e.g. 6/10 → 7/10 only after SR-07 meets its criterion); keep historical rows and use immutable source/test permalinks in PR comments. Do not infer a whole-Supervisor percentage from these ten repair-slice units.

## Supervisor implementation baseline SUP-IMPL-v1 — 2026-12-21

**Scope:** current native autonomous migration launch target, not the entire IDE, future general-agent/runtime feature roadmap, or formal release readiness. Code subject `0d33960daddfc101a20830bb5856baa32524f2ed`; previous policy/checkpoint `1284842159c4b773a02627005a3204994c1ea778`. This is a first auditable, proposed equal-count work-breakdown baseline, subject to owner review; it does not allocate effort weights or estimate time, probability of success or percent of code. The 10 already frozen SR-01–10 units above are retained unchanged as a subset. Define the 18 additional implementation criteria below once; these cover the other current Supervisor responsibilities from the historical capability assessment, owner launch/monitor requirements and existing architecture. Count each criterion once, not each file, test, consumer or attempt. Code inspection assesses only the explicit bounded criterion; complete here does not mean full feature parity or verified behavior. Partial/unknown earns zero, not fractional credit. Future scope corrections must version the breakdown rather than silently remove unfinished work.

| ID | Implementation completion criterion | State at baseline | Exact code anchor | Remaining action / boundary |
|---|---|---|---|---|
| SM-01 | Pin exact Git revision, enumerate source blobs, refuse overlapping workspace/profile; read exact blobs through controller. | complete | [`pipeline_pass`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/migration_main.rs#L852-L879) | Keep fixed canonical coverage inventory separate from current live queue. |
| SM-02 | Order exact mapped sources through validated dependency-family graph; retain stale/unknown slots without claiming mapping. | complete | [`Plan::schedule`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_module_migration.rs#L305-L329) | Actual cross-module linkage is SR-09, not this scheduling unit. |
| SM-03 | Direct native model startup with approved ABI, explicit existing GGUF, CUDA/CPU selection and real generation preflight; no required HTTP server. | complete | [`native bootstrap`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/tools/start_native_migration.ps1#L359-L415); [`native preflight`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/migration_main.rs#L1107-L1124) | Explicit model path supported; automatic selection is SM-04. |
| SM-04 | Automatically honor owner-selected installed Coder model before reserve; validate ambiguity and never silently substitute unrelated model. | partial | [`model selection`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/tools/start_native_migration.ps1#L170-L179) | Current branch favors non-Coder; use exact configured primary and reserve, add selection fixtures. |
| SM-05 | Shared native inference session, cancellation and bounded transport reconnect; no replay on unrelated failure. | complete | [`generate_observed`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_embedded.rs#L334-L409); [`retry_local`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/migration_main.rs#L639-L658) | Real repeated stall recovery remains physical verification, SR-10 handles controller no-progress. |
| SM-06 | Immutable original staging, digest/intent recovery and exclusive writer lease; recover valid complete output only. | complete | [`Store::open`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_drafts.rs#L135-L161); [`recover_original`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_drafts.rs#L652-L678) | Interrupted-write and power-loss physical tests separate. |
| SM-07 | Measured whole-source fallback to bounded chunks, preserved chunk plan, reuse completed chunks, assemble in source order. | complete | [`translate_source`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_pipeline.rs#L81-L133); [`chunk plan/store`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_drafts.rs#L589-L636) | No claim every oversized function converges. |
| SM-08 | Approved immutable Guardian image, isolation limits, no network, cancellation and cleanup fence; exact metadata receipt. | complete | [`Compiler::open/preflight/check`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_compiler.rs#L329-L391); [`run_snapshot`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_compiler.rs#L429-L475) | Offline Cargo-specific lane counted only in SR-03. |
| SM-09 | Local generation first, independent staged compiler consumer, optional cloud lane cannot gate local generation. | complete | [`stage_originals_window`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_pipeline.rs#L166-L200); [`start`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_menu/src/migration_panel.rs#L1239-L1268) | Sustained actual concurrent operation is a separate acceptance check. |
| SM-10 | Admit only reviewed free routes and allowed source, persist quota/interruption fences and prevent duplicate request identity. | complete | [`route_policy`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_discovery.rs#L308-L349); [`watch_public_continuous/watch_work`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_discovery_state.rs#L371-L404) | No claim arbitrary listed providers are admitted. |
| SM-11 | Full autonomous discovery and recheck of eligible free sources with Python-reference speed/availability/rotation/observer behavior, independent of manual manifest selection. | partial | [`provision_documented_route`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_menu/src/migration_panel.rs#L1209-L1238); [`maintain_directory`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_menu/src/migration_panel.rs#L1313-L1339) | Compare actual Python discovery/monitor paths, preserve terms and quotas; documented routes alone do not satisfy full criterion. |
| SM-12 | Assemble exact admitted public fragments and independently compile/local-repair saved alternatives; never send private Rust repair context to provider. | complete | [`assemble_and_repair_round`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_public_migration.rs#L372-L468); [`repair_candidate_round`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_public_migration.rs#L471-L550) | No credit for accepted/published modules. |
| SM-13 | Shared scoped reviewed knowledge card retrieval and durable per-model scoring/history outside prompt; bounded optional enrichment. | complete | [`focused_advice/local_project_advice`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_knowledge.rs#L79-L103); [`load_score/save_score`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_knowledge.rs#L409-L448) | Not a claim of model weight training or full future encrypted knowledge vault. |
| SM-14 | Resource admission and sampling of disk/RAM/CPU/GPU; defer work on pressure without discarding evidence. | complete | [`storage reserve`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/migration_main.rs#L900-L917); [`resource samplers`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/migration_main.rs#L1040-L1096) | Physical VRAM, thermal and disk-pressure acceptance separate. |
| SM-15 | Exact Python-reference monitor parity, Start/Stop and copy critical log, accurate local/cloud speed, progress and states with automatic settings; reconcile all behavior and visual obligations. | partial | [`Snapshot event projection`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_menu/src/migration_panel.rs#L264-L486); [`start`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_menu/src/migration_panel.rs#L1239-L1268) | Compare actual Python autonomous_panel/migration_monitor; preserve prior Rust UI; complete missing projection and controls. |
| SM-16 | Generalize independent bounded behavioral screening beyond three pinned sources, include wrong-but-compilable regressions and explicit unsupported contracts without false acceptance. | partial | [`cases/probe_source`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_contract.rs#L163-L176); [`screen_round`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_contract.rs#L326-L370) | Existing three exact oracles remain; Python bounded comparison not fully transferred. SR-06 is static-review trial, not behavioral coverage. |
| SM-17 | Generate immutable digest-bound handoff and verify manifest, exact compiled bytes and available contract evidence; zero automatic acceptance. | complete | [`verify_handoff`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_drafts.rs#L57-L129); [`export_compiled`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/native_migration_drafts.rs#L382-L430) | Owner review/integration and publication remain separate. |
| SM-18 | Native embedded bounded diagnostic run with observed milestones, cancellation and single owner report, without requiring loopback model server or repeated manual commands. | partial | [`real_migration_trial`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/rust/migration_main.rs#L1228-L1253); [`console watch`](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/0d33960daddfc101a20830bb5856baa32524f2ed/tools/start_native_migration.ps1#L405-L420) | Reuse existing live-test/monitor; current bounded trial is loopback and native console is continuous. Do not build a duplicate runtime. |

**Calculated baseline:** SM units 13/18 complete, 5 partial; SR units 6/10 complete, 4 open; combined **19/28 (67.86%)** count-of-criteria implementation, **9/28 (32.14%)** remaining. Prior comparable SUP-IMPL-v1 score/delta: not available (new scope). SUP-REPAIR-v1 remains 6/10 (60%) → 6/10 (60%), delta 0 percentage points. Historical 93% remains informal and is not comparable; do not subtract the new count from 93% or call it a regression. The newly recorded baseline gives no implementation points for documentation and does not grant physical launch or acceptance. This is the count of the currently enumerated criteria, not an effort-weighted estimate of all work.

**Verification and coverage — independent dimensions.** Exact code CI last observed 6/9 platform jobs passed, 0 failed, 3 queued (macOS). [Point Edit](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/50804068868), [menu](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/50804069214), [PyO3](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/50804068888). Required physical gates remain open: exact native end-to-end generation/repair with the selected Coder model; approved Cargo profile and actual Guardian dependency check; real cloud admission and independent local progress; visual parity; interruption/recovery and 24h soak; independent behavioral acceptance. These are gates, not implementation units or evidence of failed tests. Canonical source coverage recomputed read-only from `project_state.json` at policy checkpoint: fixed baseline `4780cc6d8cb6d722af8f1f1465425cc40b800a16`, 369 non-test Python paths, 21 candidate-or-better (5.69%), 0 accepted, 0 published. The prior physical 14 failed drafts belong to a different live revision/profile and cannot be added to these canonical counts. No project_state or generated status change.

**Continuation order:** SR-07 (syntax-first selection and regression fixtures), SR-08 (actual request outcomes), SR-09 (reviewed dependency interfaces), SR-10 (bounded scheduling/intentional stop), plus SM-04 (selected model), SM-11 (Discovery parity), SM-15 (monitor parity), SM-16 (behavioral screening), SM-18 (bounded native diagnostic). Choose smallest dependency-closed slice according to observed failure impact. SR-07 code anchor `native_migration_point::line_repair` and exact fixture `host_selected_line_trial_uses_exact_receipt_and_preserves_repeated_neighbors`; preserve original digest, reject stale/overlapping/invalid bytes, add syntax-first/capped-location tests. Add adjacent source anchors with these stable IDs when the corresponding code is changed, remove/resolve them with evidence. This checkpoint deliberately leaves tested runtime bytes unchanged to avoid cancelling pending push CI; GitHub immutable code links are the current continuation anchors. No new work credited, no physical launch authorization.

### SUP-IMPL-v1 checkpoint — SR-07 and SM-04 implementation

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-001).

### SUP-IMPL-v1 checkpoint — SR-08, SR-10 and partial SR-09

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-002).

### SUP-IMPL-v1 checkpoint — SM-16 and SM-18

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-003).

### SUP-IMPL-v1 checkpoint — SR-09 pinned dependency priority and typed references (partial)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-004).

### SUP-IMPL-v1 checkpoint — SM-15 typed failure and repair telemetry (partial)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-005).

### SM-11 / SM-15 provider recovery checkpoint — 26e1a3c3f5fe559484470411e87b84a2cee72fb8

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-006).

### Discovery recovery and physical offline Guardian trial

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-007).

### SR-09 G2 — first pinned cross-module trial, partial

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-008).

### SR-09 G3 — two live embedded GPU translations and typed Guardian linkage

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-009).

### SR-09 G4 / SM-15 monitor and SM-11 catalog cancellation

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-010).

### SR-09 G6 / SM-15 fresh evidence — shared native continuation

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-011).

### SR-09 G7 / SM-11 current availability / SM-15 telemetry boundary

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-012).

### SR-09 G8 — linked failure diagnostics reach the real local repair lane

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-013).

### SM-04 / SM-18 local queue rehearsal and SR-09 fixture repair — 2026-12-22 10:50 UTC

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-014).

### SM-15 mixed launcher and monitor · 2026-12-22T13:00:49.5522589+02:00

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-015).

### SM-15 compact monitor · 2026-12-22T13:12:10.7214297+02:00

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-016).

### SM-11 / SM-15 · independent model dispatch · 2026-12-22T13:24:44.6274449+02:00

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-017).

### SM-15 — explicit copy feedback in Supervisor

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-section-018).

### Runtime audit correction: bounded recovery and truthful pending progress

Base 6224ddaf800acf7c22b38ea0dc2efc0e4b329e2f. Owner PC audit 2026-12-22 13:38:43 local: 8 current local originals, all metadata failed, 17 saved chunks, one public whole draft and one Point proposal; no acceptance. Last local failures include ContextFull and Truncated. Compare Python module_parts and native exact v1 chunk plan; keep existing parent chunks/receipts, subdivide a failed parent at most two levels using the existing UTF-8/line splitter and compact strategy; never save truncated output or skip source bytes. Smaller trials are in memory until a complete parent is saved; interrupted subtrial may repeat. This is still lexical draft generation, not equivalence. A distinct host-selected exact-line repair is attempted on capacity failure if not already tried; full original receipt and recompile remain mandatory. Ready-only sweeps distinguish pending/resumable generation from actually held evidence, preserving historical terminal counts; monitor ignores AwaitingDraft as processed or active and displays pending. Explicit ResumeRevision allows restarting the new binary against old durable evidence only if ancestor and unchanged Python tree and existing namespace; no copying or rewriting receipts. Added two native regression fixtures and expanded monitor fixture; execution pending. No provider admission changes; live cloud failures require typed reason evidence, not relaxed limits. SUP-IMPL-v1 remains 25/28 (89.29%), no formal acceptance. STABLE only.

### Owner API exception and curated discovery (2026-12-22)

Explicit owner request: add personal free Gemini without manual model/URL/quota setup, keep anonymous discovery autonomous. Native Settings gains one masked key input, Free Tier save and remove; same private migration profile, DPAPI same-user encryption on Windows, exact existing GeminiConfig attestation and immutable session validation, no legacy Python settings overwrite. Uses existing Gemini adapter, live catalog intersection, one parallel lane/60-second minimum pacing, durable provider holds, public-source manifest, no credentials in discovery or logs. Restart/Start is required for a changed key; owner verifies unbilled project in AI Studio, no billing-status API assumed. Non-Windows refuses save. Add fixed public curated GitHub README alongside existing directories; parse explicit HTTPS API bases as hints only, not automatic permission. No new packages; no random-IP scanning, no guessed quota or paid fallback. Tests authored for encoding, bounded hints and exact credential destination. Physical Windows DPAPI, UI, live key and exact CI pending; no owner key requested or tested. No readiness credit. STABLE only.
- Added Windows-only local DPAPI fixture for encrypted persistence, invalid-key refusal, key rotation, revocation and session invalidation; no real network or account credentials. Execution pending exact CI.

### Restart continuity and live cloud rows

Base 3a16345c5166114ec0217acb8448bc8630c77fcd. Preserve all existing namespaces. On recurring local start, scan previous Git-ancestor inventories, validate against exact Git tree and existing private Store checks, reuse complete originals and validated saved parent chunks by exact path and blob even when inventory indices move. Do not transfer old compilation/repair or contract acceptance evidence across changed revisions; recheck newly imported originals, retain all old records. Existing same-revision recovery and cloud receipts remain authoritative. Project recovered original counts on startup. Move compact cloud rows directly below local model; show in-flight age and last completed measured rate, never present a nonstreaming response as live tokens/sec. Regression fixtures for changed source/index, repeated import, compilation separation and cloud measurement. Exact CI and physical PC pending. File-point visualization and full cross-revision repair reuse remain open. SUP-IMPL-v1 unchanged 25/28. STABLE only.

### SM-15 live per-file evidence map

Base c26947586cf7cbec3486d6a36401f2f451f2560a. Emit typed source inventory, exact parent chunk ordinal/total and actual cloud task identity/blob events after existing admission, inference and durable receipt operations. UI is read-only, separate local and cloud evidence; amber saved fragment is not compiled, red/blue reflect failure and retry; green checkpoint reflects verified original receipt, metadata or reference contract. Four explicit checkpoints including final acceptance (not emitted by this pipeline); never imply semantic completion or 100%. Cloud proposals are grouped by exact source path/blob, not summed into local coverage. Verified handoff manifest supplies read-only .rs preview with private path and SHA256 checks; no execution. Added event fixture. New event projection is in-session; durable original/chunk reuse from prior commit preserved; complete historical cloud dot replay and fine-grained per-fragment semantic acceptance remain open. CI/physical PC pending, no readiness credit. Latest owner log: Admission ContextFull prompt_tokens=11876, no generated tokens, metadata_ready=0. This change does not claim to fix remaining context overflow. STABLE only.

### Capacity recovery: compact exact source and bounded subdivisions

Base a26a592e789ab13d5f9177e78a8ddfda49fbf772. Owner log: Admission ContextFull, 11876 prompt tokens, no generation. Python tools/rust_migration_nightly.py::module_parts uses 3600-byte slices; translate_module restores previous parts. Keep Rust persisted v1 parents unchanged. ContextFull on a part gets one compact same-source trial retaining required parent project/interface hints; truncated outputs split directly. Cap recovery children at 3600 bytes and split further up to five levels, with 64 calls per parent; stop checked before calls. No partial parent publication; all Guardian and acceptance fences retained. Added deterministic compact/context-budget fixture, retained existing split and restart tests. Interrupted nested child work can still repeat; real model and CI not yet verified. No readiness credit. STABLE only.

### Short mixed-source capacity recovery

Base f17bc19c2f649e8da428d4cb2c4329e800488025. Python nightly module_parts always yields a nonempty short source; Rust v1 local_parts returns None for short mixed modules without a safe function split. Preserve existing durable v1 plans. After an actual whole-source ContextFull/Truncated failure on such a module, use the existing bounded compact recovery in memory, preserving exact source and required hints. Never save an incomplete result; only the normal original draft receipt can persist the completed candidate. Check stop before first dispatch and during recovery. Added deterministic fixture for the previously missing path, no v1 plan creation, and stop before dispatch. Child results remain in memory; real model and exact CI pending. No readiness credit.

### Cloud diagnostics: preserve typed failure reasons

Base 6918647ca99b3537f694f20a6b49b4cea9f56206. Owner log shows 26 cloud errors, but compact critical report previously exported only count/current state; catalog events can clear the original detail. Preserve bounded counts for existing typed Discovery Failure variants and last reason/validated HTTP status independently of transient state. Unknown text is mapped to Unknown; no raw provider reply, credentials, endpoint or model IDs are exported. Regression fixture exercises timeout, quota, HTTP rejection, unknown input and catalog/cooldown. No change to provider admission, credentials, request pacing or inference. CI pending. Latest local log: 1777 prompt tokens, 4096 generated/budget, 153894 ms, Truncated; existing capacity-recovery changes are not yet verified on PC. No readiness credit.

### Restore cloud file dots on restart

Base 16aaf3e32c4176208a8116382c08b308fbd5ae32. Reuse exact current source/blob and existing durable cloud whole/point receipt verifiers. Factor the whole verifier from compiler input, observe verified points before alternative deduplication, replay saved proposals during public-watch startup without API requests. Pending intents remain fenced, invalid evidence is held and other revisions are ignored. No reply/save counters or acceptance credit are incremented by replay. Added synthetic restart/tampering/stop/source-identity regression; CI and physical UI pending. Existing repair and quota policies unchanged. STABLE only.

### Restore local chunk visualization on startup

Base e58926771760c3adf23de2187de13b25364e5310. Reuse the same exact chunk-plan verifier as cross-revision draft recovery and existing durable chunk result validation. On startup project saved local parent chunk slots, even for completed originals, from pinned source bytes before generation reaches them. Missing slots stay unknown/waiting, invalid evidence held, no mutation or new inference. Stop checked before and during replay. Added synthetic restart/unchanged bytes/wrong source/tampered record fixture; no acceptance credit or live performance claim. Nested recovery subparts and cross-revision repair continuity remain open. CI pending. STABLE only.

### Durable adaptive recovery checkpoints

Base 023dcba0ccb6db770aa41c1796b6dd7cb3a0d4f7. Reuse existing private Store part codec and Model interface. Save successful local part calls (including nested recovery) in create-new records keyed by pinned source identity, parent slot, exact input/context digests and strategy; revalidate on reuse. Invalid/torn records fence storage instead of being overwritten or counted as model failures. No failed/truncated reply persisted as a result. Parent result still requires normal draft/Guardian/contract flow. A failed parent capacity probe may repeat before reaching cached children; cross-revision transfer of nested records is not yet implemented. New deterministic restart, context/slot/strategy/source mismatch and tampering fixture authored; no CI/physical validation yet. No new dependencies or manual settings. STABLE only.

### Single Supervisor diagnostic copy action

Base d3f440e64a76bb01ebbfed7acc99ee74b3943530. Owner requested one global copy button instead of separate statistics, API, permissions, history and log controls. Put the single UA/EN Copy diagnostics action above all four tabs; retain existing clipboard success/error acknowledgement and all on-screen data/controls. Build one typed snapshot with per-lane statistics, local measured generation/hardware/Guardian counters, cloud usage/rates/errors/cooldown, current file checkpoint evidence and provider permission/history status. Unknown data remains None, configuration and historical state are explicitly separate from live observations; per-lane snapshots are not cross-worker atomic. Do not export API keys, raw logs, prompts, absolute paths or arbitrary names; fixed provider labels and stable hashed identifiers correlate rows. Added deterministic coverage and privacy fixture; no CI or physical clipboard test yet. No generation, admission, or quota policy changes. Cross-revision nested checkpoint transfer remains open. STABLE only.

### Live monitor redraw stability (owner flicker report)

Base 1678489d7541bd0cddc80a1dd7585630c0078b91. Python blackchpok_ide/autonomous_panel.py::refresh documents change-sensitive widget refresh; autonomous_migration.py::_poll_telemetry preserves last good data. Rust drain previously requested an immediate repaint per output line, while Panel::poll already schedules 200 ms updates. Retain every event and the existing terminal notification; request scheduled repaint once per read batch on the existing cadence. Keep live file map in pinned inventory order rather than moving rows whenever their first checkpoint changes; the active-file display remains. No change to inference, worker lifecycle, receipts, telemetry precision, or controls. Added deterministic row order regression; existing drain/replay tests retained. Actual flicker cause, screenshot comparison and physical GPU/display behavior not verified; no CI credit. Do not interrupt current owner run. STABLE only.

### Whole IDE presentation stability and visible Gemini settings

Base 70da82ba2bc7bd16828fe416f151accbd4c1f567. Owner reports flicker inside IDE, requests whole-program correction and accessible Gemini key entry. Python settings_dialog.py cloud controls (API key and explicit Free Tier confirmation), main_window.py::open_settings and autonomous_panel.py::refresh are references. Share explicit opaque themed clear color and synchronized native presentation options across launcher, desktop and native workspace; retain Glow renderer and animations. Coalesce chat streaming repaint requests, not tokens; preserve immediate completion and error events. Previous monitor redraw/row-order fix retained. Add global Settings > Cloud AI / API and visible Supervisor Gemini shortcut, reusing the same existing Windows DPAPI credential editor and stopped-worker fence; no second key store, no automatic billing or private input transfer. Test fixture for common native presentation options added. Actual cause of physical flicker is not proven; no renderer/backend switch or monitor setting change. Exact compile, runtime screenshot and physical flicker acceptance pending. Paid capability requirement unchanged, no paid adapter implemented here. STABLE only.

### Owner-authorized GitHub collaboration: aggregate progress first slice

Base 3ee919656801a4433f4d1be076048455326ce3df. Python blackchpok_ide/git_repo.py requires consent for external writes and bounds network commands. Existing Rust --migration-export and --migration-verify-handoff remain local and unchanged. Add one shared native UI progress publisher, using a fixed GitHub issue #62 in the public repository and existing GitHub CLI stored login (no key added, no raw stderr or token export). Session-scoped owner opt-in in shared cloud settings; no posting by default. At most one send per five minutes per IDE instance, bounded 20-second subprocess, nonblocking, cancellation on opt-out/close, no new branches, no commits from local worker. Only typed aggregate counts and finite measured rate; unknown acceptance stays unknown. No source text, filenames, model/endpoint IDs, hardware details or paths. Issue body is an observation, not an acceptance or instruction channel. No remote code execution or update, no uploading of drafts. Private package exchange, durable multi-session consent, multi-instance coordination and bidirectional reviewed tasks remain open. Synthetic aggregate/consent/cadence fixtures added; no live posting test or compile verification yet. STABLE only.

### Persistent whole-window flicker: layout and draw timing isolation

Base 5408846c419d69616cf6efaa9ec7aa60f08640fa. Owner reports flashing persists with opaque clear and VSync. Native workspace stored animated/clamped panel widths each frame, unlike the existing Desktop guard for active user interaction. Preserve requested widths outside user drag; retain animation, resizing and saved session. Group cloud file evidence once per frame instead of scanning all cloud tasks for every file. Measure CPU-side whole-workspace update duration in the single diagnostics report (not FPS, GPU timing or successful presentation). Added layout and measured timing fixtures. No inference, credentials, GitHub sync, display-driver setting or renderer dependency changes. Physical flashing root cause remains unconfirmed. Use an app-specific fixed-refresh A/B check and compare CPU timing before choosing an alternative graphics backend. Exact compile/CI pending. STABLE only.

### Compact per-file square heatmap and global presentation trial

Base f6fece29881d14638ae584daa918ae1996403539. Owner reference is a 693x91 dark grid with seven rows of small square cells, three-pixel gutters and green results. Replaced text-dot rows with separate fixed-height painted cards (7 rows, 10-point cells, 3-point gutters, 2-point corners; background RGB 14/17/23, empty RGB 22/27/35, successful RGB 123/208/107 sampled from owner reference). No untouched inventory rows. Include actual local and cloud evidence by source path/blob, even before local whole-draft verification. Active zero-checkpoint cards display Started, not invented percent; partial local progress is bounded within first checkpoint. Oversized task lists partition into contiguous groups with worst-state precedence and explicit tooltip, not silently discarded. Saved fragments remain amber, verified checks green. Retain existing read-only verified handoff preview, distinguish preview from final file. Virtualize cards via show_rows, fixed geometry, stable inventory ordering, one grouped cloud scan. Existing receipt replay and all acceptance fences remain unchanged. Exact screenshot comparison not yet performed.

Persistent flicker: add shared focused-visible Windows 33ms repaint scheduling trial to launcher/desktop/workspace, retaining VSync and existing immediate input/terminal wakes; no CUDA or model settings changed. This is a requested cadence, not measured FPS, and may add UI load. Disable trial with BLACKCHPOK_UI_STEADY_FRAMES=0. Avoid redundant startup maximization (viewport already maximized). Existing opaque clear, stable panel sizes and CPU draw telemetry retained. No new graphics dependency or lockfile change; alternative renderer and physical flashing root cause remain open. Deterministic tests for card eligibility, grouping, progress, palette, pacing authored; exact CI/PC tests pending. Owner diagnostic on 3ee9196: 29 recovered drafts, 29 failed checks, 2 saved chunks, Gemini confirmed with one Rejected and one Timeout, no verified new cloud saves. STABLE only.

### Smaller file heatmaps and presentation isolation

Base c15b463503ff86d160d5fc5ee1b69b93518ec4f1. Physical Windows owner report: persistent whole-IDE flashing after steady repaint trial; 10,565 CPU-side workspace draws, last 431us, max 4285us, zero over 33ms. This is not GPU present latency and does not establish a renderer fault. Disable periodic 33ms redraw by default; existing input, animation, worker completion and live telemetry notifications remain. Keep explicit BLACKCHPOK_UI_STEADY_FRAMES=1 trial available. Add optional BLACKCHPOK_UI_SOFTWARE=1 through shared eframe HardwareAcceleration::Off for an isolated rendering-path A/B test; not a guarantee that software GL is supported, nor a change to CUDA generation. Report requested mode, not observed GPU backend. Default retains hardware-preferred Glow and VSync. No driver/system setting changes or new dependencies.

Owner screenshot confirms square cards but requests smaller visual footprint: retain 7 rows, reduce cells 10->6, gutters 3->2, height 144->92, max width 312, responsive 1–4 cards per row. Virtualize rows, keep exact underlying evidence and existing tooltip/preview; no changes to receipt/acceptance rules. Geometry regression extended. Compile and physical visual verification pending. STABLE only.

### Live-work presentation and per-cell tooltips

Base 858e539ab7b084dc0f0a5e99f30b4f8cd35ce72a. Owner requests precise square hover, copy/paste context menu, live parallel cloud rows and improved module palette. Python autonomous_panel.py provides model/provider status and shared theme reference. Use per-cell egui hit IDs and bounded semantic tooltip including source and grouped task states; preserve compact map and actual evidence. Context menu on editable fields uses native clipboard actions (Gemini paste only); heading copies the same redacted diagnostics and shows result, no second report implementation. Apply scoped contrast and status colors in the module, preserving themes. Existing provider and model parallel execution stays unchanged: Kilo shared pacing and OVH per-model pacing, Gemini serial pending actual project quota evidence. Separate controller Started (queued admission) from RequestStarted (transport call), show real concurrent requests and scheduled provider rows. Non-streaming cloud requests cannot prove current generation speed, show last completed measured rate only. Rehearsal test covers two overlapping model requests and queued third. No new live request, no compilation evidence. Persistent Windows flashing: upstream egui issues #903/#838 describe related Windows/Glow flicker but not proof of this root cause. First isolate event-driven and software GL mode from previous slice, then independently resolve WGPU/DX12 dependency/lockfile and physical test; no global driver change. STABLE only.

### Read-only review export for active migration (owner GitHub collaboration)

Base 083ed5f395d5b61ca1894994534134c695ec38ee. Public progress issue #62 is working; last observed 2026-12-22 15:47:02 UTC with 36 original draft slots and 35 failures, unknown acceptance. Owner wants actual Rust code for review. Existing compiled handoff excludes failed originals and acquires the exclusive writer lease. Extract original receipt validation from Store into the same private helper used by a read-only reviewer; validate/return the same bytes. New explicit --migration-review-export command verifies exact Git inventory and private profile, exports bounded original candidates plus valid image-bound compiler receipts (including failures) into exclusive local blackchpok_review-* directory, with blackchpok_ source filenames and a final manifest. No replacement of original data, no compiler invocation, no lease acquisition, no automatic public publication. A partial or changed record is held; unchecked candidates labelled separately. Not a single atomic view of all live lanes. Added fixture of active writer, failed candidate, incomplete intent, changed bytes, wrong inventory, duplicate destination. Cloud alternatives, repair alternatives, automatic private transport, remote review verification and feedback are not implemented in this slice. Private destination/access must be established before sending drafts outside PC; issue #62 remains aggregates only. No actual compile/CI/model credit. Physical report on 7e374e4: 275+11+79=365 passed, 8 ignored, 0 failed; release built but software Glow refused OpenGL <2.0, do not select it again on this host. Default hardware GL remains available; alternative renderer not tested. STABLE only.

### Private GitHub review transport (original candidate slice)

Base 9f414931631985280e78059fc92e556f24b40534. Owner asks for actual Rust files. Public issue #62 stays numeric only. No accessible private repository exists yet. Fixed separate data destination mortalmad92/BLACKCHPOK-REVIEW, private/non-fork/non-archived, main initialized, current stored gh login must have push permission; no automatic creation, public fallback, or change to source STABLE branch. Owner separately enables source transfer for the IDE session. Reuse existing Publisher worker/cadence/cancellation and --migration-review-export. Verify exact manifest identity, every deterministic filename, candidate SHA-256 and typed image-bound receipt again before constructing a bounded private Git tree (8 MiB JSON cap). Immutable snapshot path by manifest digest; identical tree does not create a commit. Upload tree, create commit, non-force ref update based on observed parent; check visibility and permission before source transmission and publication. No credentials, raw logs, arbitrary profile files, remote instructions, or execution of generated code. Keep original records untouched; remove only the unique temporary review copy after successful export and worker exit. On partial export preserve evidence. Network failure and competing ref update retry at normal cadence; cancellation cannot revoke an already accepted remote request. Repository visibility can be changed externally, so owner must retain private visibility and control access. New remote data repository is not a development branch. No live remote upload or private repo creation performed; app access must be granted by owner before ChatGPT can read it. Fixture covers failed compiler evidence, deterministic payload, corrupt bytes, traversal, invalid acceptance and cancellation. Still missing repair/cloud candidates, batching above cap, persistent owner consent, exact remote readback, feedback import, compile/CI and physical tests. Current owner report on 7e374e4: 36 verified draft slots, 35 failed checks, 12 chunk events, 27.65 tok/s, no new cloud requests, public publication disabled, hardware Glow. STABLE only.

Owner correction: enable the public aggregate publisher by default on Supervisor construction, not the private review publisher. Approved running guard, manual off switch, five-minute cadence and stored login remain. Correct private export compiler-image lookup to BLACKCHPOK_GUARDIAN_IMAGE, matching the actual bootstrap and Python/Rust Guardian contract. Prior session-only public opt-in text superseded. Compile and live private upload not verified.

### Windows DX12 isolated renderer rehearsal (owner reports persistent whole-IDE flashing)

Base 463b96d50c478507e80c4d7c3b6e0b1ce2fc6cbc. Read the Python references: blackchpok_ide/main_window.py (85cfd7ddbd0f3870f01adb4ed2c1cded6cb4bd55), including _on_root_configure (120 ms debounce) / _apply_after_resize and its sash behavior; blackchpok_ide/point_edit.py (478d667dcbc6ee0e2b874052749dc9436d4fe576) uses ctypes for Python fallback/bridge; blackchpok_ide/autonomous_panel.py (793c23ff5597f0b2c01774e23ec0d15e917dd449) has its own Tk resize and refresh callbacks. These do not own the native window: run_native_ide.bat executes blackchpok-menu.exe --native-workspace; native workspace and menu use eframe 0.33.3 with Glow. Owner's previous CPU-side frame report max 4384us, none over 33ms; software Glow failed on OpenGL version; steady repaint and layout stabilization did not cure flashing. Do not change Python, CUDA, user drivers, or the active pinned session. Review reference: upstream eframe 0.33.3 README and egui issues #7943 (explicit DX12/Vulkan feature on Windows), #903/#838 (flicker is not uniquely attributable to Glow). Existing lock includes wgpu 27.0.1 but no DX12 feature resolution. Trial uses existing CI, exact eframe version, explicit wgpu 27.0.1 DX12 feature and a temporary checkout patch for shared NativeOptions and redacted requested-renderer diagnostic. Existing Glow remains selectable. Candidate patch, dependency delta, resolved lock and file digests are preserved for review. CI refuses changed existing registry pins; locked compile/tests plus release link precede any proposal to integrate. Production source/manifest/lock remain unchanged in this commit. This is an isolated executable rehearsal, not physical evidence or an accepted fix; no actual GPU/present measurement, live API requests, or private transfer. If CI succeeds, review dependency rights and exact lock, record the reference ledger for real Rust integration, then compare native Glow and DX12 with identical settings and physical workload. No new branch, no MAIN publication, no owner restart yet.

### Public web/index discovery — Python-first bounded port

Base 1997219a7643c8d2aa75c9e4085794872d6dc9fa. Reference mapping in BLACKCHPOK_REFERENCE_EVIDENCE.jsonl. Python web_ai.py _discover_parallel/_discover_readmes/_explicit_api_mentions/_endpoint_candidate, autonomous_migration.py DreamApiPool maintenance and autonomous_panel.py monitor; relevant Python test_autonomous_continuous.py. Rust existing scan_directories uses pinned HTTPS curl and durable normalized hints. Add fixed public GitHub repository query, up to four official README GETs per scan, and DuckDuckGo HTML result anchors with local redirect decoding (no redirect fetch). No access to unknown endpoints, no keys, no execution or auto-admission; new hints still require documented free policy and real proof. Preserve three directory sources, existing background scan, 15-minute cadence and deduplication; stop GitHub README series on first failed response. GitHub REST search/contents docs support public unauthenticated metadata and raw media type. The bounded subset does not yet port all four rotating queries, GitLab/npm, broad host-only candidates, persistent metadata-specific Retry-After or provider-documentation admission; unknown routes remain disabled. Search markup challenge/failure is reported, not called a successful result. Tests authored for duplicate/private/traversal repo metadata, URL/credential/query rejection, malformed redirect, challenge, exact endpoint extraction and no authority. No compiler available in this environment; exact CI/physical test pending. Owner public report at 17:27:28 UTC: 42 processed, 41 draft slots, 72 chunk events, 39 failures, 0 accepted, cloud requests 3/errors 2, saved tasks 4 incl restored. Windows DX12 rehearsal job 157866216836 succeeded; normal Windows/Linux UI jobs succeeded, macOS pending. Renderer integration and private GitHub transport live verification remain separate. STABLE only.

### Owner Windows executable names

Normal launcher installs SHA-256-identical `blackchpok.exe` from the existing locked Cargo build; unchanged Python reference still consumes the internal legacy target. Native bootstrap accepts only the fixed names in its existing trusted root, and process guard recognizes both canonical names and legacy process. DX12 rehearsal output is `blackchpok_dx12.exe`, selected automatically by its name in the trial code, with separate SHA-256. Not a locally installed DX12 yet; CI artifact cannot substitute for a local build with pinned workspace. No Python change or draft reset. Tests authored, CI pending. Cloud optimization and file-first scheduling remain open. STABLE only.

### File-first native migration scheduling (owner 2026-12-22)

Base 7eff4f59c4af184561e3174909819748b0e8917e. Python nightly _run_pass immediately repairs after translating, with bounded repair evidence and interleaved fairness. Native watch formerly staged four originals then repaired the entire inventory. New focus: one pinned source per turn, generation/chunk recovery/metadata compiler/repair/static and applicable contract review on same file; prefer a saved unfinished original or chunk at first launch. Retry up to five turns per visit (not a total attempt limit), then park blocked or repeatedly failing file and rotate dependency-ordered inventory; compiled originals never regenerated. Independent cloud requests remain live, but any local repair of saved public whole/point alternatives is restricted to the focused source. Existing full-sweep APIs and diagnostic behavior retained. Focus checkpoint binds revision/image/attempt/slot/turn/source identity and SHA-256; publish next focus before advancing existing round cursor; interrupted transitions resume prior attempt and use immutable next focus. No source or prior evidence deletion. Actual global inventory counts reconstructed from stored receipts, not one-file counts. Focus cloud summaries explicitly scoped, not full inventory. A metadata compile or a supported contract pass is not semantic acceptance. First actual local file requires physical review and GitHub private transport remains unverified. No compiler available in this environment; test fixture authored, CI/real model pending. No update/restart authorization until applicable tests pass. STABLE only.

### Resume after policy-tool additions (2026-12-22)

Owner update command found no unique running worker. No local changes inferred. The 7e374e4 to 9869550 comparison shows only two added Python policy tools. Resume keeps the old exact pinned source revision, inventory and receipts; allow only additions of tools/blackchpok_check_agent_rules.py and tools/blackchpok_test_agent_rules.py, reject any other added, modified, removed or renamed Python path. No bypass of ancestry, profile or evidence validation. Python nightly python_sources/read at pinned revision remain the reference. Bootstrap self-test includes empty diff, both exact additions and rejected modification/deletion/unrelated addition; not executed here. Prior Windows/Linux core tests and native menu CI passed on 9869550; PyO3 wheel failed, macOS core cancelled. This script-only change needs bootstrap self-test and new locally compiled UI because script bytes are pinned. No live PC actions performed. STABLE only.

### NET-01 and SEC/CHAIN-01 · native cabinet diagnostic · 2026-12-22T20:36:45.5442928+02:00

Baseline 4d63c93add02009d7d662653a420ccb87aa1a481 to 3a644b8e326afc0082440ab1ef6b9a96af494483. Scope native node availability, explicit existing-service startup, protected cabinet entry, opt-in read-only DHT checks. No Supervisor score, inventory or formal acceptance change. See exact reference ledger for blob IDs. [Panel and service preflight](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/3a644b8e326afc0082440ab1ef6b9a96af494483/rust/native_menu/src/blackchpok_chain_panel.rs#L54-L110) map chain_supervisor.command/_spawn and parent EOF to an explicit installed service request. [Panel::draw](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/3a644b8e326afc0082440ab1ef6b9a96af494483/rust/native_menu/src/blackchpok_chain_panel.rs#L230-L280) keeps the legacy login and native OWNER denial. [blackchpok_check](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/3a644b8e326afc0082440ab1ef6b9a96af494483/rust/native_menu/src/blackchpok_dht.rs#L152-L227) implements only bootstrap lookup from dht_diagnostic.check_dht.

Windows locked offline Rust 278 library, 11 CLI, 84 UI passed, 0 failed, 9 ignored. Explicit manual DHT test (one of the nine) received correlated replies, no peer verification. Python test_chain_supervisor and test_dht_diagnostic 23 passed. Agent rule fixtures 10 passed and checker covered both Rust paths. Release built with warnings, isolated workspace smoke NATIVE_WORKSPACE_OK. No model route changes. No live keys, writes to ledger, signing, authenticated login or OWNER activation tested. Next use approved isolated chain fixtures for the installed service launch and authenticated session, verify EOF and account rejection. Live restoration requires original history and identity. Cross-platform, Guardian, CI and release gates pending.

### Windows native launcher compatibility — owner physical report

Base 62f47d6dfc32cca47cb267567d86677e609e96d7. Owner local audit confirms 278 library + 11 CLI + 84 UI tests passed (373, zero failed, nine ignored), including file-first resume, cloud discovery and private-review fixtures. CUDA adapter built and RESUME_PINNED_SOURCE 7e374e4c12831a9575ff93c84e4d5037f7379953 selected. Launch stopped after release link in blackchpok_install_windows_ide.ps1 because Windows PowerShell lacks Get-FileHash. Python reference native_menu.py configured_binary uses streaming SHA-256, and existing tools/run_rust_migration.cmd uses .NET SHA-256 for the ctypes artifact. Preserve exact hash checks, no process termination, original executable, atomic same-directory replacement, source identity and private migration records. Installer now streams using .NET SHA256 with disposal and explicit NullString for replacement; regular-file checks retained. Root native launcher selects PowerShell 7 when installed using the existing migration shell selector, with existing legacy fallback. CI fixture shadows Get-FileHash, checks known SHA-256, installation, idempotence, replacement, temporary cleanup and Windows PowerShell invocation. No Rust/Python source changed, no blockchain/ledger/key actions. Static review only here; exact Windows CI and physical launch pending. No change to acceptance count. STABLE only.

### Private review includes repaired Rust files (owner 2026-12-22)

Base 9e4f4f49923620d125b28671261e53ef9f3f8277. Owner requests actual .rs delivery while local generation continues. Python git_repo.py selected-candidate Git publication and nightly repair_compiler_failure/reference evidence compared to existing BlackchpokReviewReader and Publisher. The previous read-only exporter delivered only original drafts, even after a compiled repair. Shared exact immutable repair proof reader and attempt enumeration now serve both Store and read-only reviewer. Preserve original and send at most one additional repair per source: earliest metadata-compiled alternative (same ordering as Store), otherwise latest verified failed repair. Ignore torn or modified repair without suppressing original; verify receipt and original lineage before export. Private tree parser allows only host-generated canonical repair filenames, same original index/blob/path, failed parent, positive attempt and valid receipt. No execution or acceptance credit. Existing async five-minute private-only publisher, independent consent, privacy check, original files and public aggregate reporting unchanged. Existing 8 MiB JSON snapshot limit remains; incremental bounded transfer and cloud candidates remain open. Current connector could not confirm private destination; owner may use existing session checkbox if approved private repository already exists, otherwise provision/authorize it separately. Local session remains on 9e4f4f49923620d125b28671261e53ef9f3f8277; no restart or live upload attempted. Exact CI and physical verification pending. Last observed public aggregate at 19:32:57 UTC: 45 drafts, 6 processed, 27 local errors, 0 metadata compiled/accepted, one cloud request and one error. Discovery improvements remain open. STABLE only.

### Owner unattended private Rust synchronization (2026-12-22)

Base 3132a712e04a3a56da353dbd63ec0885594d5496. Owner requires full unattended file delivery while asleep, no per-file or repeated restart prompts. Reuse existing asynchronous five-minute publisher and exact validated source/repair receipts. Persist separate one-time consent in the active private profile, bound to mortalmad92/BLACKCHPOK-REVIEW, atomic staged record, deny on missing/invalid record, no authority from another profile, restore on Start and recheck immediately before each remote mutation. Checkbox can revoke; failed persistence is visible and does not silently grant new permission. Already in-flight network effects cannot be undone; original drafts never removed. Python persistent permission separation in autonomous_panel._set_api_switch and durable_io publication, git_repo selected publication compared. Current installed build has only session consent; later build needs one-time local enable. The private repository must exist with write permission and main initialized, must remain private, and the review reader must have access. No public fallback, no auto-merge, no keys/raw logs/wallet files. Prior code exports original and selected repaired Rust files; cloud alternatives and incremental upload beyond current 8 MiB limit remain open. Authored deterministic consent fixture; no native compiler here, exact CI/physical transfer pending. Current generation not interrupted. STABLE only.

### Bounded private review transport (2026-12-22)

Base b477f31aa3be28ae484101a0801fe1767792966d. Python git_repo.publish_selected_candidate exact byte verification and single guarded ref effect, nightly separate progress, compared with Rust private review tree publisher and read-only draft exporter. Prior single 8 MiB request rejected large snapshots. Now validate the entire snapshot before any source-bearing request, partition deterministic JSON tree entries into <=8 MiB request bodies, chain returned tree SHAs and create one commit only after every batch succeeds. Existing snapshot directory and manifest format unchanged. Privacy and durable consent checked before each batch, and existing no-force ref update is preserved. A failed intermediate tree never becomes a published partial ref; next interval retries from current ref, reusing content-addressed data where applicable. Not a persistent incremental upload cursor; a changing snapshot can repeat uploads. A single escaped entry larger than the request cap and the existing 64 MiB export cap remain limits; cloud alternatives remain separate. Fixture authored for boundaries, deterministic order, chained identity, cancellation and damaged evidence. No compiler or actual private destination access here. CI/physical upload pending. No restart. Last issue 62 observed 19:52:50 UTC: 45 drafts, 48 local errors, 4 cloud requests, 2 cloud errors, 0 accepted. STABLE only.

### Prefer compact diagnostic-line repair before full exact edits (2026-12-22)

Base 22dd2970f58b25afcd9e233847687ca1b186ef87. Python nightly try_point_repair selects a bounded span using verified diagnostics and exact sha256, then validates replacement and unchanged surrounding bytes. Existing Rust LineRepair implements the single-line subset but was used only after failed full exact-edit or context/truncation fallback. On Focused and MinimalAlternative turns use it first if its existing evidence validator permits; cap line inference to min(requested,1024), retaining other three full exact-edit strategies, complete Python source, exact candidate-bound validation, machine fixes, compiler checks and file-first checkpoint. Error or cancellation returns normally to the existing pipeline; no new inference replay. The cap may reject a complex line that would require a larger response; remaining strategies retain the full configured budget. Static review and fixture authored; no native compiler or physical inference here. Last public report 20:07:51 UTC shows 45 drafts, 72 local errors, 0 metadata/accepted, 4 cloud requests/2 errors. No claimed performance increase until measured. Private sync batch transport and durable consent still require CI and live destination. STABLE only.

### Cloud scheduling capacity and actual request pacing (2026-12-22)

Base 5292b1a42d64ba6a3a05935613cc9b7a9d55b7cd. Python migration_mesh._peer_success/_provider_failure and web_ai model recovery compared with existing shared Discovery, state and public-work adapter. Kilo had two independent pacing gates: one before preparing work, another at actual request permit. Exhausted/cached jobs need no network and must not consume 31 seconds of provider scheduling. Remove only the redundant Kilo queue gate; existing shared network clock and all provider-wide fences remain. Session-local adaptive capacity halves once after a completed quota-fenced cycle and gradually restores up to configured policy after useful verified work-first successes; no increase from a late fenced reply, no new paid admission, no changed provider limits. Gemini remains serial; durable unknown quota or interrupted state requires review, not automatic bypass. Two deterministic fixtures authored; exact CI and physical provider performance pending. Current report 20:22:50 UTC: 45 drafts, 94 local errors, 4 cloud requests/2 errors, 0 accepted. No claimed measured speed gain. STABLE only.

### Repair admission regression at 12288-token physical context (2026-12-22)

Base b2756ee1f009b4ea2d666156d9caefd2cba59ffe. Owner screenshot and diagnostic show 45 verified drafts, 42 stored failed metadata receipts with no compiled repair, 3 held, 322 pending, 0 accepted, zero current pipeline crashes, 19 local errors and 12 failed inference requests; last backend truncation at 10593 prompt / 467 output (window 12288), active prompt 10628 / cap 432. The inventory failure count is not a crash counter and individual original compiler codes are not present in aggregate diagnostics. Python context_budget and nightly try_point_repair checked against canonical Rust context policy and line/exact repair. Fix all diagnostic-line dispatch paths to reserve the full bounded response cap through measured tokenization, and larger exact-edit paths to retain at least shared MIN_ROOM (or full requested if smaller). If rich context is too large, reprepare using required migration rules and complete source, visual and linked/dependency notes; omit supplementary advice only, then use existing exact diagnostic Rust excerpt if necessary. Do not send a known undersized repair request; ContextFull is a typed hold, not a compiler success. Preserve model, runtime size, immutable drafts, exact receipt/Guardian checks and independent cloud lanes. No claim that the 42 failures are repaired or that all have the same cause. Fixture uses actual reported values; no physical or compiler test executed here. Exact CI pending. Existing live session not interrupted. Private review disabled in owner report; no source export attempted. STABLE only.
