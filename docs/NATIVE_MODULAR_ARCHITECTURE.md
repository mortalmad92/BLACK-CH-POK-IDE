# Shared Rust modules and owner-controlled self-development

2026-12-20 — architecture proposal responding to the owner's request. Requirements for review and incremental adoption; no new standalone brand, deployed plugin runtime, hot-swap implementation or production release. Current names and canonical IDs unchanged; descriptive service labels are not trademark claims. Existing [name register](NAME_REGISTER.md) governs any eventual display-name changes.

## Baseline and reuse inventory

At [d94d0fc](https://github.com/mortalmad92/BLACK-CH-POK-IDE/commit/d94d0fc73243f5c1b05ad0256c750d6c1b233180), root Cargo package blackchpok-point-edit exposes both rlib and cdylib via rust/point_edit_ffi.rs, with dependency-free root and Rust 1.85-compatible build. rust/native_menu is a separate workspace requiring Rust 1.88 with pinned UI dependencies, linking the root as a path dependency. rust/migration_main.rs uses the same native crate. This is real source-level reuse, not yet a complete modular runtime; do not merge workspaces or introduce a new dependency merely for architecture symmetry. Retain root offline compiler/bridge tests and existing UI build.

| Capability family (descriptive) | Current canonical source / boundary | Reuse / limitation |
|---|---|---|
| Exact edits | rust/blackchpok_exact_edit.rs (legacy path adapter: rust/point_edit.rs), rust/point_edit_ffi.rs, rust/blackchpok_migration_point.rs | Shared exact byte edits, migration uses compiler-bound proposal, workspace permissions remain separate |
| Workspace authorization | rust/blackchpok_verification.rs | Typed read/list/preview and reviewed edit, not general shell/build/deploy authority |
| Durable state | rust/blackchpok_durable.rs, rust/blackchpok_queue.rs | Atomic publish, writer lease, ticket and effect evidence; no general distributed transaction |
| Agent and context | rust/blackchpok_agent.rs, rust/blackchpok_autonomous_policy.rs, rust/blackchpok_context_policy.rs | Typed actions and bounded context; extend existing agent, not new self-edit agent |
| Local inference | rust/blackchpok_local_model.rs, rust/blackchpok_gguf.rs, rust/blackchpok_runtime_profile.rs | Existing local adapter and profile candidates; preserve model ownership, avoid duplicate weights/KV |
| Resource admission | rust/blackchpok_resources.rs | Host/device observations, pacing; unknown capability is not unlimited capacity |
| Retrieval | rust/blackchpok_rag.rs, rust/blackchpok_vector_rank.rs, rust/blackchpok_agent_knowledge.rs | Scoped in-memory retrieval and reviewed hints, not complete persistent collective memory or encrypted pack |
| Migration | rust/blackchpok_migration_pipeline.rs, rust/blackchpok_migration_drafts.rs, rust/blackchpok_verification_compiler.rs, rust/blackchpok_migration_parts.rs | Durable candidate pipeline; metadata compile is not behavioral proof or deployable artifact |
| Discovery | rust/blackchpok_discovery.rs, rust/blackchpok_discovery_state.rs, rust/blackchpok_public_migration.rs | Public synthetic routes and explicit permissions; no private source export |
| Chain bridge | rust/blackchpok_chain_client.rs, rust/native_chain_windows.rs | Existing local health/cabinet handoff; not native consensus or wallet authority |
| UI | rust/native_menu/src/workspace.rs, local_chat.rs, migration_panel.rs, chain_panel.rs | Preserve Codex/Astra visual and session state; not a runtime module loader |

Before a new implementation, document the searched canonical contract, semantic differences, existing tests and why extension/reuse is not sufficient. Use dependency direction (contracts -> pure shared functions -> authorized adapters -> orchestration -> UI; lower layer never imports UI). Keep platform-specific code behind narrow interfaces and independently implemented test oracles where necessary. Do not merge functions with different semantics or permission boundaries; DRY does not mean a giant global service. Review duplicate schemas, tools, storage formats and dependency versions as well as source. Legacy Python stays as migration reference until accepted Rust replacement. Do not delete prior work based on textual similarity.

## Universal execution architecture — owner standard 2026-12-21

Normative across the product, self-development, local agent, eligible cloud/remote subagents, tools and migration. The four logical areas below are not prescribed folder names, four processes or a reason to rewrite existing Rust. Adopt incrementally in canonical services; no new external dependencies are required by this decision.

```mermaid
flowchart TB
  UI["Driving adapters: UI / CLI / local agent / approved subagent"]
  APP["Application: typed commands, workflow state, orchestration"]
  CORE["Domain: behavior, invariants, typed ports"]
  AD["Driven adapters: model / Guardian / storage / OS / network"]
  ROOT["Trusted composition root: grants, configuration, binding"]
  UI --> APP
  APP --> CORE
  AD --> CORE
  ROOT --> UI
  ROOT --> APP
  ROOT --> AD
```

Arrows above denote source dependencies, not the direction of runtime requests. Inner application/domain code may invoke a port at runtime; it must not import a concrete provider/UI/OS implementation to do so. Ports belong to the consuming contract; a pure function can be called directly without a trait or adapter when substitution is not needed. Four logical areas: (1) domain/contracts, (2) application/use cases, (3) infrastructure/driven adapters, (4) presentation/driving adapters. Composition root binds implementations outside those rules; cross-cutting policy has a canonical owner, not a fifth duplicated engine. Use typed Rust enums/structs/traits and Result; maintain existing workspace and build boundaries.

### Reuse map at pinned source 5e400b8a54e3195df7050ec3dd11841d53ae461b

This is a preliminary architectural inventory, not a complete migration symbol mapping or accepted implementation. Inspect pinned bodies, callers and tests for each implementation slice.

| Contract | Existing Python reference | Current native implementation / gap |
|---|---|---|
| Workflow state, dependency order, cancellation | agent.py, autonomous.py, autonomy.py, autonomous_migration.py, queue_engine.py | rust/blackchpok_agent.rs (Action, LocalModel, Phase, Agent::step), rust/blackchpok_autonomous_policy.rs (decide, migration_order, order_indices), rust/blackchpok_queue.rs; shared transition/retry contract still needs gap audit |
| Typed commands, tool catalog and route | tool_specs.py (ToolSpec, arg_issues), tool_protocol.py, tool_router.py (route), tool_select.py, tool_orchestrator.py | rust/blackchpok_verification.rs (NativeTool, Request, Observation, ToolCode, WorkspaceTools), rust/blackchpok_agent.rs (Action); existing bounded subset, not the complete Python tool catalog/router |
| Context / token admission | context_policy.py, context_budget.py, context_flow.py | rust/blackchpok_context_policy.rs, rust/blackchpok_local_model.rs, rust/blackchpok_rag.rs; exact backend tokenizer and retained mandatory context; no second budget engine |
| Model / provider ports and capability admission | runtime.py, provider_adapters.py, provider_admission.py, web_ai.py, cloud_agents.py | rust/blackchpok_local_model.rs, rust/blackchpok_runtime_profile.rs, rust/blackchpok_resources.rs, rust/blackchpok_discovery.rs, rust/blackchpok_discovery_state.rs, rust/blackchpok_public_migration.rs; separate permissions/health, shared policy where semantics match |
| Durable effect identity and authorization | queue_engine.py, durable_io.py, guardian_sandbox.py | rust/blackchpok_queue.rs (Ticket, OperationClaim, OperationState, OperationReceipt), rust/blackchpok_durable.rs, rust/blackchpok_verification.rs; never substitute an untrusted model response for a receipt |
| Migration specialization | tools/rust_migration_nightly.py (module_parts, draft_review, compiler_hints, compiler_repair_focus), autonomous_migration.py, migration_mesh.py | rust/blackchpok_rust_migration_plan.rs, rust/blackchpok_migration_parts.rs, rust/blackchpok_migration_pipeline.rs, rust/blackchpok_migration_drafts.rs, rust/blackchpok_migration_point.rs, rust/blackchpok_verification_compiler.rs, rust/blackchpok_migration_contract.rs, rust/blackchpok_agent_knowledge.rs; existing whole-file candidate pipeline is transitional; exact dependency-aware modular dispatch/semantic acceptance remains open |
| Driving adapters / UI | existing Python UI and tool panels | rust/native_menu and migration_main.rs; retain Python visual/behavioral contracts and existing Codex/Astra work |

### Canonical command and middleware contract

Stable capability ID plus presentation aliases; contract/schema version; description and typed input/output/error; read/write/external-effect class; required grants and scope; dependency and backend capabilities; cancellation/deadline/resources; operation identity and evidence. The registry exposes only eligible tools to a model; host authority does not depend on the model list. Generate or verify model-facing JSON Schema against the actual typed validator (including required/unknown fields, value ranges and bounds); serialization alone does not validate semantic constraints. Reuse existing protocol types rather than register a competing ITool hierarchy. A deterministic operation does not need an LLM; do not wrap every internal function as a model tool.

```mermaid
flowchart TD
  A["Request / scoped task"] --> B["Authorize and select eligible capability"]
  B --> C["Measure context, reserve budget and resources"]
  C --> D["Plan / model proposes typed command or inert code"]
  D --> E{"Decode, schema, semantic and scope validation"}
  E -->|Invalid| F["Bounded corrective trial with typed feedback"]
  F --> C
  E -->|Valid| G["Revalidate grants and claim operation identity"]
  G --> H["Execute authorized tool / stage candidate"]
  H --> I["Independent verification"]
  I -->|Verified| J["Durable outcome, commit if authorized"]
  I -->|Candidate failed| F
  H -->|Uncertain effect| K["Recovery fence"]
  J --> L["Complete / next independent task"]
```

States are conceptual roles, not a forced rename of existing enums: Idle/Queued, Planning, Validating, Executing/Generating, Verifying, Correcting, Waiting/Retry/Fallback, AwaitingApproval/Review, Completed, Failed/Held, Cancelled, RecoveryFenced. Use explicit transition guards and terminal outcomes; no infinite same-input retries. Cancellation, stale generation and lost authority fence effects at every boundary. Recheck authorization and exact task identity at dispatch, not just when assembling a prompt. Emit typed reason codes and bounded privacy-safe telemetry on transitions and significant events; avoid logging raw private source, secrets or full responses. Independently reconcile ambiguous side effects before retries. Do not treat a caught Rust panic as proof that state is safe; fence the affected scope and use isolation/recovery.

Use stable host-owned operation identity bound to validated arguments and scope, reuse it across retry/resume and retain effect evidence. A new candidate/attempt gets its own evidence identity, not permission to repeat confirmed effects. For transient failures use bounded backoff/jitter, provider Retry-After/quota and health-specific circuit breaker/half-open probes; permanent or policy failures are held, not retried blindly. Budgets apply per task/attempt or progress epoch (steps, tokens, wall time, resource use, repeated non-progress); 24/7 service can process independent ready work indefinitely. Unknown limits do not grant infinite resources. Preserve the user-selected autonomy mode, local priority, existing provider-admission terms and privacy. No fallback across a scope boundary without existing authorization.

### Adaptive capability routing, not parameter-count rules

Measure actual context/tokenizer, structured output and tool-call support, permitted tools, latency, VRAM/RAM, task quality/verification results, health and quota. Default small relevant tool shortlist (for example 3–5) is a tunable heuristic, not a universal hard limit or a reason to drop a required tool. Include mandatory policy, task and source constraints and exact evidence; compact dispensable history or retrieve scoped evidence. If mandatory inputs cannot fit, decompose into independently verifiable tasks, choose an eligible backend, or report a typed hold. Never silently truncate instructions, digests, recovery state or required source behavior. Validate all model outputs at the same trust boundary regardless of size. Select direct deterministic code, tool command, multi-step workflow, or evaluator/repair according to actual risk/complexity. Do not require an LLM where deterministic code suffices. Local-only remains local; an external provider never inherits local workspace grants, keys or private context.

### Apply the same scheme to Python→Rust

1. Pin source and dependencies; inspect full Python reference, callers, tests, UI, and canonical Rust capabilities. Classify equivalence/gaps; assign ownership of symbols, types, state and imports. A file is provenance, not the required destination.
2. Plan dependency-closed tasks with explicit versioned interfaces, available verified dependencies, cross-part symbol context and semantic acceptance obligations. Reuse existing Rust components; partition when measured context requires, but preserve lexical/semantic boundaries and record unresolved dependencies rather than inventing stubs.
3. Generate only the assigned missing behavior; stage exact inert bytes with source/revision/part/digest evidence. Detect ambiguous assembly, duplicates and placeholders with bounded independent analysis and compiler diagnostics; never automatically drop differing definitions or replace identity checks with constants.
4. Validate format, permissions, preimages and actual dependency availability. Distinguish an isolated metadata harness lacking a legitimate dependency from invented or broken imports; use the existing approved dependency/isolated-build admission gate, not model-chosen installation or removal.
5. Independently verify with Guardian and applicable behavioral/differential/UI tests. Feed typed codes and exact coordinates into the same bounded correction policy; small diagnostic views are trials, not proof that all problems were covered. Recompile the full edited candidate; preserve original and previous receipts, distinguish protocol rejection/context exhaustion/truncation/compiler failure/semantic failure. Revisit failed jobs fairly without starving generation or local-agent priority.
6. Only a candidate with required independent semantic, integration, security and visual evidence is eligible for authorized promotion. Immutable staged drafts, verified metadata, simulated roles and CI are separate evidence classes; no automatic execution or acceptance. Resume or rollback through current durable checkpoints.

Immediate practical application: use the existing pipeline/Point Edit/compiler/model adapter to address owner-PC evidence from 01bdedb (14/14 failed metadata receipts; 23 repair attempts, zero saved repairs; context overflow, invalid response and truncation). Changes 111c580, edfd318, b12bdd4 and 5e400b8 are development attempts at bounded cross-part context and diagnostic views; do not mark them live-accepted. Next functional work must distinguish the exact InvalidResponse stage, preserve strict schema/preimage validation, test bounded corrective feedback and dependency admission in the same canonical services. Shared improvements must connect each safe applicable current consumer, with specific tests and documented disabled/missing adapters. No mass rearrangement, new parallel router/engine or expansion of current permissions.

### References and universality limits

- [Ports & Adapters, original 2005 article](https://alistair.cockburn.us/hexagonal-architecture): technology-neutral application boundary, interchangeable adapters and testability; no prescribed count of ports or directories.
- [Command handling and pipeline behaviors](https://learn.microsoft.com/en-us/dotnet/architecture/microservices/microservice-ddd-cqrs-patterns/microservice-application-layer-implementation-web-api): separate typed requests and cross-cutting behaviors from domain logic; concept only, no required external framework.
- [W3C SCXML](https://www.w3.org/TR/scxml/): explicit states, event/guard transitions and run-to-completion semantics; no XML runtime mandated.
- [JSON Schema object validation](https://json-schema.org/understanding-json-schema/reference/object): required properties and additional-property controls; validate actual arguments and semantic constraints independently.
- [Retry](https://learn.microsoft.com/en-us/azure/architecture/patterns/retry) and [Circuit Breaker](https://learn.microsoft.com/en-us/azure/architecture/patterns/circuit-breaker): distinct transient-retry and health isolation roles, effect idempotency.
- [Idempotent tool actions](https://github.com/microsoft/agentdesignpatterns/blob/main/docs/patterns/idempotent-tool-actions.md): host-owned logical operation ID and durable outcomes.
- [Effective agent workflows](https://www.anthropic.com/research/building-effective-agents): measured routing, orchestration and evaluator feedback; add complexity only where justified.

These are complementary, language-independent design principles, not a universal guarantee of model intelligence, platform support, zero migration cost or correct output. No particular vendor, framework or library is required. Existing naming, reference-first, privacy, Guardian, release and pre-PC role rehearsal rules remain binding. This section records an owner-approved architectural requirement and reuse inventory only; implementation and readiness require separately verified evidence.

## Execution boundaries

- Static Rust modules/crates: data structures, pure operations, exact edits, serialization, reusable policy and performance-critical code; compile once per executable, call directly. Not individually hot reloadable without a service/extension boundary. A Rust crate alone is not a dynamically reloadable component.
- Native workers: independent process lifecycle for coarse-grained model/runtime, retrieval or approved tasks where isolation/replacement is useful. Versioned bounded local IPC, explicit peer identity and capability grants; OS restrictions, no arbitrary executable path or model-chosen shell. Avoid one process per small function and unnecessary IPC, RAM/VRAM duplication or forced service reload.
- Sandboxed extensions: consider WebAssembly Component Model and WIT for constrained versioned interfaces. No ambient file/network/wallet authority; bounded host calls, memory, execution fuel/time and cancellation, explicit imports, sandbox escape and host-resource tests. Evaluate pinned runtime/compiler MSRV, dependency review, licensing and actual overhead before adoption; none added here.
- Critical root: trusted launcher/recovery, authorization, update verification, key custody, financial/consensus contracts. Independently maintained, not replaceable by the code it is approving. A critical change is separately reviewed and normally a controlled restart/maintenance operation. No shared-wallet or consensus rebrand/rewriting.

References (engineering concepts and standards, not copied implementation): [Rust ABI](https://doc.rust-lang.org/reference/items/external-blocks.html) has no stable Rust ABI guarantee; [WIT](https://component-model.bytecodealliance.org/design/wit.html) defines component interface contracts; [Wasmtime security](https://docs.wasmtime.dev/security.html) describes sandboxing considerations; [Windows FreeLibrary](https://learn.microsoft.com/en-us/windows/win32/api/libloaderapi/nf-libloaderapi-freelibrary) describes DLL lifetime; [TUF security](https://theupdateframework.io/docs/security/) explains update threats. Do not claim these technologies are installed or implement our own crypto for uniqueness.

## Proposed versioned module/capability catalog

Separate stable internal capability ID from display label and provider generation. Record API/schema version and compatible range, platform/architecture, exact artifact digest and build inputs, dependency DAG, permissions, state ownership/schema, update class (static/reloadable/controlled restart), health/test evidence, resource requirements, approved signing identity and rollback policy. No manifest grants its own permissions. Resolve dependencies and conflicts before starting a candidate; unknown version, missing dependency, cycle, unexpected capabilities or ambiguous ownership blocks activation. A single canonical service provider per scope/generation, shared by UI, agent, migration and subagents via the same typed interfaces. Side-by-side versions are temporary lifecycle instances, not duplicated implementations. Instrument actual dispatch generation, latency and errors without exposing private inputs. Expose metadata to the local agent through lazy tool discovery; availability is not permission.

## Proposed hot replacement state machine

1. Build/stage immutable candidate in a distinct version directory. Verify exact bytes, pinned source/dependencies/toolchain, platform, ABI/API and manifest signature, trusted authorization, anti-rollback and freshness. Separate experimental local trust channel from public release signing. No live installation writes during build.
2. Start isolated candidate without production write grants, use disposable synthetic fixtures/read-only snapshots; verify actual health and interface behavior with independent checks. Candidate's own self-reported PASS is insufficient.
3. Fence new calls to retiring generation; drain bounded in-flight calls or checkpoint/cancel with confirmed effects. Uncertain effects require reconciliation, not retry. Preserve UI, chat, task and model session state where compatible. Do not unload running code or replace loaded binaries.
4. For mutable service state, obtain exclusive ownership, create verified snapshot and migrate on isolated copy; require proven backward compatibility/reversible migration or controlled restart. Never permit parallel financial/ledger writers. Switch versioned dispatch pointer and state owner as one recoverable activation protocol, with write-ahead intent, durable commit and fencing tokens; specify actual platform atomicity and recovery, not pretend a file rename is a distributed transaction.
5. Admit new traffic, monitor agreed independent probes and metrics. Retain previous compatible version and backup. If candidate fails, stop routing, reconcile in-flight effects and return to the known-good generation only when state permits. Otherwise fail closed and expose recovery action. An external side effect cannot be undone by switching binaries; never revert confirmed payments or signed chain history. Preserve security downgrade protection; rollback only to an explicitly allowed safe version.
6. After confirmed drain and retention period, clean up safely with disk reserve. Keep independent recovery launcher and known-good startup path. Interrupted stage, switch, rollback or cleanup must recover deterministically. UI must distinguish staged, validated, draining, activated, degraded, rolled back, restart required and review required.

## Develop the IDE inside itself (target)

Owner chooses explicit development workspace and requested change in the running native UI. Reuse the existing local agent/Exact Edit, Task queue, resource manager, knowledge and Guardian, with a scoped plan and existing approved tools. Read the exact project revision and naming/architecture contracts. Work in a separate pinned Git worktree with separate development profile and outputs, never rewrite running install or production credentials. Existing source editing permission is not build/install/publish permission. Approved unattended local task scope may generate, edit and test candidates without a prompt for each operation; changes outside scope and privileged activation need independent host authorization.

Build untrusted Rust including build.rs, proc macros, tests and dependency resolution in an approved isolated environment with no wallet/vault/OWNER keys, protected user files or uncontrolled network. Use pinned approved dependency inventory, offline builds where possible, exact source/changeset and artifact digests, contract/differential/integration and regression tests, resource limits and provenance. Keep independent oracles and known-good baselines outside candidate control; tests that candidate changes are not sufficient by themselves. Existing metadata-only migration compiler is not yet an executable test/build sandbox. If approval and exact checks pass, use the staged replacement protocol for eligible modules. Visualize diff, test result, actual activation generation and rollback. Owner can decide to retain local customization, revert it or submit a reviewed change through existing STABLE/publication gates. No automatic upstream push, public release, trust escalation or security-gate rewrite. Full OS access, wallet recovery or self-authorized activation is not part of this feature.

## Incremental implementation and acceptance

| Stage | Deliverable | Required evidence |
|---|---|---|
| M0 — current | Inventory, dependency review and reuse rules during Supervisor completion | Existing CI and exact call sites; no new updater scope or readiness credit |
| M1 | Typed read-only capability catalog backed by actual modules; reuse existing tool router and registry | Unique IDs/provider scope, dependency validation, no fabricated capabilities, no extra prompt bulk |
| M2 | First low-risk stateless isolated replaceable worker (e.g. pure analysis/formatting with no write permission), same shared Rust implementation | Windows/Linux/macOS supported build/IPC, version mismatch, timeout, cancel, old/new overlap and no active requests after retire, measured overhead |
| M3 | Durable staged promotion and recovery | Tamper/wrong signature/dependency/version, duplicate activation, resource exhaustion, crash before/during/after switch, bad health, rollback, offline and downgrade tests; exactly one active route |
| M4 | Owner-controlled local self-development on a disposable development copy | Local model edits original code, real isolated build and independent behavioral tests, visible activation and rollback without closing UI, no access to wallet/keys or unauthorized network |
| M5 | Stateful modules one by one; optional sandboxed extensions; critical changes separately | State-schema migration/recovery tests, active chat/jobs preservation, no duplicate model loading, permissions and external-effect fencing, separate critical restart procedure |

Do not claim any future stage complete from a diagram, test mock or compiled candidate. Use the shared native architecture now to finish the Native Rust Migration Supervisor and demonstrate real overnight Python-to-Rust generation, compile/repair, semantic evidence and recovery. Connect applicable native consumers in the same slice. Live update implementation follows independently accepted low-risk slices. No progress credit or MAIN publication for this architecture record.


### Shared-native-first implementation — owner correction 2026-12-20

See the binding duplicate in [ADAPTIVE_AI_ENGINE.md — Shared-native-first implementation — owner correction 2026-12-20](ADAPTIVE_AI_ENGINE.md#shared-native-first-implementation--owner-correction-2026-12-20). [Exact original paragraph](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/ADAPTIVE_AI_ENGINE.md#L209).


### Forward modular capability plan — owner direction 2026-12-20

Use [NATIVE_MODULE_PLAN.md](NATIVE_MODULE_PLAN.md) and its machine-readable planning catalog `NATIVE_MODULE_PLAN.json` to plan future capabilities before coding. Check the planned family, semantic capability ID, real existing implementation/call sites/tests and dependencies first; refine the catalog rather than duplicate a shared function. Logical families do not require separate crates or processes. Proposed IDs are not runtime tools, wire IDs, permissions or accepted functionality. Implement dependency-closed slices and connect all safe applicable consumers during the same slice; document exact disabled/missing adapters. Full future dependencies must not block present independent slices, the active Supervisor or existing UI. Python-to-Rust is a domain adapter; shared runtime, memory, queue, context, tooling, security, verification and resources have one canonical implementation per contract. Preserve separate scopes, independent oracles, platform adapters, owner-approved names, existing compatibility and release gates. Update planning coverage when the roadmap changes; keep formal acceptance in project_state.json. No progress or MAIN credit for planning alone.


### Incremental rebuild, live activation and targeted view refresh — owner clarification 2026-12-20

Treat minimal-scope rebuilding, controlled live replacement and dependent UI refresh as architectural requirements for every applicable module/submodule/function contract, not as a separate optional feature built after the product. Design independently replaceable boundaries from the start; ordinary statically linked functions are not individually loadable and must not be split into one process per function. For each capability record canonical implementation, build unit, replacement boundary, reverse dependencies, interface/state version, state owner, required grants, affected view IDs, activation strategy and rollback compatibility. Plan the smallest correct dependency closure; private implementation changes may rebuild one worker, while public contract changes may require dependent rebuilds and a larger coordinated activation. Reuse the common lifecycle (M27), evidence/verification (M08/M15) and UI state (M28), not a custom updater per module. The same owner-authorized development task must be able to request rebuild and staged activation from the running IDE (M29), without granting arbitrary build/deploy authority to a model.

Build in a separate pinned development worktree and isolated output directory with approved toolchain/dependencies. Reuse only compatible verified build cache; compile affected targets and their required dependency closure, run independent tests, verify artifact identity and existing admission gates. Stage immutable versions side by side; health-check, fence new calls, drain/cancel with effect reconciliation, transfer compatible state ownership and durably switch the route generation. The previous generation remains available for authorized rollback. Preserve chats, open/unsaved documents, editor cursor/selection, scroll, layout, theme, locale, independent running jobs and loaded model sessions wherever compatible. Do not claim preservation for a replaced model runtime without a compatible verified handoff. On committed activation/rollback, publish typed generation-bound events to all affected consumers; refresh only invalidated view models, cached derived data and declarative panel descriptors. Reject late results from retired generations, coalesce duplicate events and apply the new snapshot on the UI thread. Keep stable view IDs separate from generation IDs, and perform a bounded repaint rather than resetting the entire application. Existing immediate-mode Rust UI may redraw a frame; do not claim guaranteed pixel-region-only GPU rendering. Native code already linked into the UI cannot be replaced merely by repainting it; use a versioned descriptor or independently loadable, isolated extension boundary where justified.

Target activation classes: data/config refresh; compatible independently replaceable service; coordinated dependent-component activation; independently reviewed controlled restart for static/root/security-critical or incompatible state/ABI changes. Minimize restart scope, but do not force unsafe live updates, unload executing native code, bypass Guardian, alter keys/ledger/consensus or relax the separate authorization and recovery root. Keep current stable visual design and compatibility. Before accepting a live-update slice require actual build/activation/rollback, stale-event and state preservation tests, dependency-impact validation, cancellation/crash recovery, and measured rebuild time/activation latency/affected consumer scope. Failed candidate leaves the working route unchanged; no UI-only success indicator. No new runtime permission or capability merely from this plan. Supervisor remains the active practical workload of the shared architecture, and no readiness or MAIN credit is granted for documentation alone.

## Continuous development and live corrections — owner contract 2026-12-23

Normative clarification of the existing universal execution architecture and agent/Live Studio roadmap, not a second runtime. Reuse canonical task graph/queue, local model runtime, context, exact edit, Guardian, memory and UI events; Supervisor is the empirical workload. Do not require the migration process to be running for ordinary agent development.

| Contract area | Required behavior |
|---|---|
| Continuous execution | Host-owned project/task state, dependency-aware runnable selection, durable checkpoints and automatic next useful step; chat messages and narration do not own the worker lease. An independent authorized task can progress during another task's verification, retry, correction or unavailable provider. No busy spinning or fake activity. |
| Live owner intent | Nonblocking input accepts and durably records ordered requirement revisions with a prompt acknowledgement. Scope changes replan the affected dependency closure; unaffected work keeps its valid evidence. Acknowledge receipt separately from implementation and verification. New requirements may reopen completed work. |
| Revision fencing | Bind each generation/edit/result to project/task/attempt, requirement generation and exact source preimage. On correction or manual editor change, fence stale effects, preserve drafts and confirmed effects, re-read current bytes, reconcile or replan affected changes and test downstream dependencies. Never overwrite unsaved user edits or apply a stale patch. |
| Safe application | Reuse shared Point Edit and existing workspace grants. Stream model-produced source into an inert editor preview; only authorized validated operations can modify the working copy. Apply exact point changes and independently verify results. Untrusted code is not executed merely because it is displayed. |
| Live IDE | Project actual tab open/select and file/line activity plus ordered real Unicode text deltas in the existing editor; show incremental characters from the actual stream (batch repaint for responsiveness, never invent intermediate tokens). Corrective deltas/diffs follow the same route. Distinguish generating preview, pending, applied, verified, rejected and stale. Preserve input focus, user cursor and dirty buffers; do not open a competing Studio shell. |
| Cancellation and recovery | User Stop/Cancel, permissions, required reviews, hardware safety and budget limits remain authoritative. If an affected request cannot be safely changed mid-inference, fence its result and continue/replan at the earliest supported boundary. Durable resume reconciles confirmed effects and latest intent before work; late events cannot restore obsolete plans. |
| Completion | Version the agreed work breakdown and acceptance criteria; maintain implementation, test and accepted progress separately. 100% means all scoped independent gates passed; no hidden incomplete/blocked items. Stop unnecessary generation when complete; remain ready for new intent. |

Implementation order within the active approved slice: (1) inspect existing Python agent/queue/stream editing and pinned native contracts, (2) extend shared task/intent revision and event boundaries without duplicate writers, (3) connect actual local model and Point Edit/Guardian, (4) project real incremental code and navigation into existing native UI, (5) verify live correction and recovery on the actual local model and affected consumers. Use the same resource admission and optional provider policies; ordinary chat does not gain write authority, and no external provider receives private code by default. If a capability is unavailable, explicitly state the gap and preserve independent progress.

Acceptance must cover initial goal through actual executable/tested application, live correction during inference, simultaneous manual file changes, multiple ordered corrections, stale/out-of-order deltas, safe preemption, real compiler/test failure and repair, unavailable tools, cancellation, restart and resumption. Verify the user sees actual code/edits with low input latency, preserved unrelated work and no fabricated progress. Measure local model quality and resource overhead; retain platform and security gates. This is a requirement, not evidence of implementation or authority to publish.

