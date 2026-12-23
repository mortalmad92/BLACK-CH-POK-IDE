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
- Owner-required whole-corpus private review, 2026-12-23: every received generated Rust file must undergo actual content review, not only filename/manifest counting or an error sample. Use immutable blob identity to avoid repeating identical archived bytes; review every new or changed candidate, and independently process changed compiler/repair evidence even when the draft bytes are unchanged. Preserve all original snapshots and privacy boundaries. At this audit of two input revisions, complete enumeration of 174 pinned snapshots (including the directories omitted by a truncated recursive Git tree) identified 218 distinct Rust blobs; all 218 underwent full-text lexical screening. All 212 distinct published compiler receipts were read: 211 failed and one historical metadata-only compiled receipt in the earlier format (not current acceptance). A subsequent snapshot added no new Rust content; its tenth failed receipt was already present in history. Latest observed manifest on input 2b22b7f6779e481733f7c97340a31b0fa39dcd9d: 216 drafts, 206 unchecked, 10 metadata-failed, 12 held overlay, 0 accepted. Error-code incidence across the 212 distinct historical receipts (overlapping, not additive): E0432 110, E0433 101, E0599 71, E0308 57, E0425 54, E0277 51, E0428 44, E0252 28; 83 receipts carry syntax locations. These are receipt observations, not 212 unique files or a measured repair success rate. Lexical flags are triage hints, not semantic, security or behavior proof. No private candidate text, path, identifier, digest or raw receipt is published here. No new compilation was dispatched in the audit. First quality work: verify module/import ownership against existing canonical Rust contracts before inference, distinguish standalone metadata environment from approved offline dependency/interface evidence, prioritize deterministic syntax and duplicate-declaration corrections, and retain safe exact typed repairs for reuse through the shared programmatic AI/knowledge services. Do not remove valid dependencies or functionality merely to compile. Compare a fixed cohort before/after under unchanged gates; report reviewed unique blobs, unreviewed/new identities, actual verified repair outcomes and integration separately. Keep the active owner overnight process untouched.
- Next deterministic repair slice: shared Rust compiler repair dispatcher now includes a narrowly scoped E0252 exact duplicate-import candidate for the initial unconditional simple import preamble (typed location, exact failed receipt, unchanged other bytes, durable proof and independent Guardian recompile). E0384 behavior retained; local/public consumers use the same dispatcher. No claim of fixing all archived duplicate cases; separated or attributed imports, groups and ambiguous scopes remain review/model work. New regression fixtures authored, CI and representative real-candidate outcome pending. Keep current owner overnight build running; next: inspect CI, validate actual duplicate cases, then expand verified dependency/import ownership. No raw private candidate data in public docs.
- Shared interface review now recognizes the existing canonical `blackchpok_context_policy` and `blackchpok_autonomous_policy` aliases for the exact previously reviewed agent and task-executor consumers. It uses the same pinned source bytes and narrow reexports, preserves legacy snapshot identity without canonical references and retains separate linked/standalone evidence. Regression fixtures authored; exact-head CI and real approved Guardian verification pending. Next: confirm eligible real cases, then expand the reviewed dependency closure without invented APIs. Active overnight build untouched.
- Linked diagnostic convergence: exact unlocated typed linked errors remain advisory codes with no fabricated positions; explicitly located dependency-side-only failures or empty evidence hold the affected candidate instead of requesting a misleading standalone import rewrite. Existing cached linked and standalone receipts remain separate. New Rust fixtures cover restart and independent healthy work; exact-head CI and actual Guardian checks pending. Existing private-source exclusions unchanged. Next: review CI and representative dependency cases, extend only verified shared contracts. Keep overnight build running.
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

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-001).

### Owner API exception and curated discovery (2026-12-22)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-002).

### Restart continuity and live cloud rows

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-003).

### SM-15 live per-file evidence map

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-004).

### Capacity recovery: compact exact source and bounded subdivisions

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-005).

### Short mixed-source capacity recovery

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-006).

### Cloud diagnostics: preserve typed failure reasons

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-007).

### Restore cloud file dots on restart

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-008).

### Restore local chunk visualization on startup

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-009).

### Durable adaptive recovery checkpoints

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-010).

### Single Supervisor diagnostic copy action

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-011).

### Live monitor redraw stability (owner flicker report)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-012).

### Whole IDE presentation stability and visible Gemini settings

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-013).

### Owner-authorized GitHub collaboration: aggregate progress first slice

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-014).

### Persistent whole-window flicker: layout and draw timing isolation

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-015).

### Compact per-file square heatmap and global presentation trial

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-016).

### Smaller file heatmaps and presentation isolation

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-017).

### Live-work presentation and per-cell tooltips

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-018).

### Read-only review export for active migration (owner GitHub collaboration)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-019).

### Private GitHub review transport (original candidate slice)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-020).

### Windows DX12 isolated renderer rehearsal (owner reports persistent whole-IDE flashing)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-021).

### Public web/index discovery — Python-first bounded port

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-022).

### Owner Windows executable names

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-023).

### File-first native migration scheduling (owner 2026-12-22)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-024).

### Resume after policy-tool additions (2026-12-22)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-025).

### NET-01 and SEC/CHAIN-01 · native cabinet diagnostic · 2026-12-22T20:36:45.5442928+02:00

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-026).

### Windows native launcher compatibility — owner physical report

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-027).

### Private review includes repaired Rust files (owner 2026-12-22)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-028).

### Owner unattended private Rust synchronization (2026-12-22)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-029).

### Bounded private review transport (2026-12-22)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-030).

### Prefer compact diagnostic-line repair before full exact edits (2026-12-22)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-031).

### Cloud scheduling capacity and actual request pacing (2026-12-22)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-032).

### Repair admission regression at 12288-token physical context (2026-12-22)

[Full binding section / original evidence](NATIVE_MIGRATION_VERIFICATION_HISTORY.md#blackchpok-preserved-checkpoint-033).

