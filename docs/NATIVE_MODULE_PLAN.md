# Forward modular capability plan — BLACK CH·POK IDE

2026-12-20. Owner-directed hierarchical modular architecture plan, derived from the pinned STABLE roadmap and current source inventory. **Planning, not implementation, runtime registration or formal acceptance.** Canonical machine-readable planning catalog: [NATIVE_MODULE_PLAN.json](NATIVE_MODULE_PLAN.json). Do not create 33 crates or processes merely because there are 33 capability families. Actual module placement and interface names remain subject to source review and compatible implementation. No new public brand or wire ID is adopted.

## Architecture rule

Develop a capability in its canonical shared native module once. In the same implementation slice wire every currently applicable, safe consumer (Supervisor, ordinary local agent, Model Runtime/chat, authorized subagents, UI), with shared contract tests and consumer-specific checks. A missing or unsafe adapter is explicitly disabled with evidence; never create a parallel general implementation. Migration is a domain adapter and active workload, not a separate autonomy engine. Python remains a frozen reference until semantic replacement acceptance. Independently maintained test oracles, OS-specific adapters and security boundaries are legitimate distinct implementations when semantics or trust differ.

The plan describes full future capability dependencies. A small safe subset may ship earlier with only the dependencies it actually uses. Do not block the active UI or Supervisor on unbuilt mobile, chain, mesh, plugin or updater features. Optional consumers are gated by capability/permission availability, not assumed connected.

### Universal contract overlay — 2026-12-21

The owner-mandated [universal execution architecture](NATIVE_MODULAR_ARCHITECTURE.md#universal-execution-architecture--owner-standard-2026-12-21) applies to every existing family and future capability. This is a cross-cutting contract overlay, not a new family, capability ID, crate or additional dependency edge. For each implementation slice record inner domain contract, typed input/output/error and port, driving and driven adapters, composition owner, authorization/effects, guarded states and middleware ordering, measured resource/context budgets, retry and recovery policy, evidence, and actual consumer integration. Use existing queue, Guardian, context, model, tool and migration modules; classify existing implementations before changing them. Model size is not a permission or validation criterion. Unknown capabilities and unresolved dependencies remain held. The migration-specific adapter preserves pinned Python behavior/UI and verifies exact candidates independently. No changes to machine-readable family identities, source routes, formal acceptance counters or release scope follow merely from this overlay.

### Engineering progress and continuation overlay — 2026-12-21

Apply the [mandatory progress accounting and continuation standard](../AGENTS.md#mandatory-engineering-progress-accounting-and-continuation-anchors--owner-decision-2026-12-21) to every family and consumer. Freeze the scoped work breakdown and criteria first; track implementation, tests, live verification and formal acceptance independently. Record exact source/function/test permalinks, previous/current earned units or fixed weighted contributions, remaining work and concrete next action in the existing checkpoint. One common implementation earns one implementation unit; required adapters may earn distinct predeclared integration units, not duplicated credit. The 33 planning families are not equally sized work packages, and a partial native reference is not an accepted capability. Formal project accounting remains in `project_state.json` and the generated view. This overlay does not modify the 33-family catalog or grant acceptance.

### Continuous autonomous developer overlay — 2026-12-23

Apply the [continuous development and live correction contract](NATIVE_MODULAR_ARCHITECTURE.md#continuous-development-and-live-corrections--owner-contract-2026-12-23) to existing task graph/recovery, runtime, context, memory, exact edit, verification, resource and UI families. The ordinary agent progresses from goal to independently accepted application without conversational waits, consumes versioned owner corrections during active generation, and visibly streams actual code and point changes in the existing IDE. Reuse Supervisor evidence and the shared programmatic AI augmentation mechanisms. This overlay introduces no new capability ID or parallel runtime; existing machine-readable family identities and formal acceptance counters are unchanged. Map real source gaps and consumers per slice; retain safety/cancel/recovery and release gates.

## Logical building blocks and full-capability dependencies

| ID | Family | Wave | Dependencies | Status |
|---|---|---|---|---|
| M01 | Platform and hardware | foundation | — | partial native references |
| M02 | Data formats and integrity | foundation | — | partial native references |
| M03 | Durable storage and artifacts | foundation | M01, M02 | partial native references |
| M04 | Identity, vault and cryptographic adapters | foundation | M01, M02, M03 | partial native references |
| M05 | Authorization, safety and privacy | foundation | M01, M02, M03, M04 | partial native references |
| M06 | Resource scheduling | foundation | M01, M05 | partial native references |
| M07 | Task graph, journal and recovery | foundation | M02, M03, M05, M06 | partial native references |
| M08 | Telemetry and verified evidence | foundation | M02, M03, M05 | partial native references |
| M09 | Model catalog and verified profiles | ai | M01, M02, M03, M04, M05, M06, M08 | partial native references |
| M10 | Inference and generation runtime | ai | M06, M07, M09 | partial native references |
| M11 | Context and selective retrieval admission | ai | M05, M10 | partial native references |
| M12 | Memory, retrieval and knowledge | ai | M03, M04, M05, M08, M09, M10, M11 | partial native references |
| M13 | Tool catalog and dispatch | ai | M05, M07, M11 | partial native references |
| M14 | Exact edits, search and project changes | ai | M02, M03, M05, M07, M13 | partial native references |
| M15 | Independent build, testing and verification | ai | M02, M03, M05, M06, M07, M08, M14 | partial native references |
| M16 | Discovery and model/provider routing | ai | M05, M06, M07, M08, M09, M10 | partial native references |
| M17 | Shared agent orchestration | ai | M07, M10, M11, M12, M13, M14, M15, M16 | partial native references |
| M18 | Python to Rust domain adapter | ai | M07, M10, M11, M12, M14, M15, M16, M17 | partial native references |
| M19 | Authenticated P2P transport | network | M01, M02, M03, M04, M05, M06, M08 | planned |
| M20 | Chain state and consensus | network | M02, M03, M04, M05, M08, M19 | partial native references |
| M21 | Wallet, cabinet and settlement | network | M04, M05, M08, M20 | partial native references |
| M22 | Light Node and peer services | network | M03, M04, M05, M06, M07, M08, M19, M20, M21 | planned |
| M23 | Distributed compute and GPU placement | network | M06, M07, M08, M09, M10, M15, M16, M17, M19, M21 | planned |
| M24 | Verified pieces and remote delivery | network | M03, M05, M07, M08, M14, M15, M19, M23 | planned |
| M25 | Media and device input | apps | M01, M05, M06, M07, M09, M10, M13, M15 | partial native references |
| M26 | Extension and integration host | apps | M03, M04, M05, M07, M13, M15 | planned |
| M27 | Module lifecycle and release engineering | apps | M01, M02, M03, M04, M05, M06, M07, M08, M15, M26 | planned |
| M28 | Desktop UI and workbench | apps | M13, M14, M17, M18, M25, M26, M27 | partial native references |
| M29 | Owner-controlled IDE self-development | apps | M14, M15, M17, M27, M28 | planned |
| M30 | Distributed experience and research | future | M07, M08, M09, M12, M15, M17, M19, M23 | planned |
| M31 | Private messaging and file transfer | future | M03, M04, M05, M07, M19 | planned |
| M32 | Calls and social publishing | future | M04, M05, M06, M19, M25, M31 | planned |
| M33 | Mobile client and device bridge | future | M04, M05, M06, M17, M19, M21, M22, M23, M25, M27, M31, M32 | planned |

The JSON records proposed capability IDs, current actual Rust source paths, Python reference paths, intended contract, dependency edges, mapped roadmap/AAI IDs, update class and independent acceptance criteria for every family. References indicate relevant existing code, not that a file fully implements the family. Repeated reference paths show cross-cutting implementation today, not duplicate ownership. Existing source files remain untouched.

## Consumer composition

| Product/scenario | Composition (direct families plus their applicable dependencies) |
|---|---|
| Local desktop IDE and chat | M28, M10, M11, M12, M14; ordinary chat cannot execute tools |
| Local autonomous agent | M17, M13, M14, M15; scope-controlled task/effect journal M07 |
| Migration Supervisor | M18 plus common M07–M17 as relevant; exact language-specific source and compile contracts only |
| Authorized external subagents | M16, M17, M13, M05, M08; explicit consent, separate public/private context, provider restrictions |
| Local model optimization / Model Hub | M09, M10, M06, M11, M12; measured hardware and backend compatibility |
| Collective memory, Dream, research | M12, M30; private memory separate from protected shared knowledge |
| Blockchain and wallet cabinets | M20, M21, M04; stable existing CHPOK identities, independent security and finality |
| Light Node | M22 plus the applicable network/identity/storage services, independent portable process |
| Full Mesh / Network Only / Hybrid | M23, M24, M16, M19, M21; optional local model and owner-first resource policy |
| Plugins, hot swap, in-IDE self-development | M26, M27, M29; trust root independent of candidate; critical controlled restart |
| Media, Live Studio and computer interaction | M25, M28, M13; remote media only after applicable M23 gates |
| Android/iOS, messenger, files, calls, social | M31–M33; post-STABLE owner gate, same wallet/transport/agent, not another runtime |

## Next implementation sequence — dependency-closed slices, not a waterfall

1. Active now: shared context admission already in commit 87c6eb3; check exact CI. Consolidate existing M07/M10/M11/M12/M14/M15 contracts where there is an actual shared semantic operation. For the next Supervisor slice prioritize independently verified task outcome, model-specific recovery evidence and semantic comparison; connect ordinary agent and other safe callers to the same generic primitives now. Keep migration-only evidence format and behavior oracle in M18 adapters. Do not claim executable parity from metadata compile.
2. Strengthen shared tool routing, task lifecycle, resource gating, local inference, durable evidence and per-model knowledge; finish the real overnight migration and applicable general-agent tests together. No required model training, cloud access or UI redesign for this.
3. Connect accepted modules incrementally to the existing Rust UI, preserving code/data/API compatibility. Establish actual scoped capability discovery and dependency checks using existing services, not a duplicate registry or all-tool prompt.
4. Complete shared security/identity/storage, independent Chain and P2P/Light Node dependencies in existing release order; then distributed compute, delivery and media where applicable. Acceptance of one scope does not certify another.
5. Prove one low-risk hot-replaceable stateless worker using M27 with independent trust, health and rollback; then owner-controlled self-development with M29. Critical security and financial changes use independent controlled activation, not model self-approval.
6. Future research and mobile phases only after relevant roadmap and owner gates. Reuse common modules; do not implement speculative features prematurely just to fill the catalog.

## Per-function planning contract (for every contributor/AI)

Before adding or changing a function: identify a capability ID or extend the plan with a justified new semantic contract; search actual Rust interfaces, callers and tests and legacy reference. Record canonical implementation location (not merely planned family), input/output/error/cancellation types, required state ownership and scope, dependency versions, performance budget, applicable consumers, integration/adaptor state and independent tests. Preserve exact policy, preimages, provenance and public identifiers. If a similar function has different semantics, document why separation is necessary rather than blindly merging. Existing approved dependencies/crypto and independent test implementations are not duplication to eliminate.

Do not treat a proposed ID as an exposed tool. Host registry may advertise only actually implemented, available, permitted contracts with compatible versions. Runtime availability, user permissions, local/remote mode and acceptance are separate. Retain canonical source function, unit and integration tests, and versioned interface; no model-controlled permission. A shared implementation improvement must be tested in each applicable live consumer; incompatible/unavailable adapters remain visibly blocked, not silently copied.

## Coverage and validation

Generation-time static checks verified 33 unique module IDs, 158 unique proposed capability IDs, 185 dependency edges with topological ordering (every dependency precedes consumer), referenced existing source files, coverage of all 47 current formal roadmap requirement IDs and 22 adaptive technology IDs, and the following six mobile phase mappings. This is coverage of planning IDs, not proof that all details, source functions or requirements are implemented or accepted. Full function/caller inventory is to be refined from real source during each slice. No new persistent validator executable or CI gate installed here.

| Mobile phase | Families | Scope |
|---|---|---|
| MOBILE-0 | M01, M04, M19, M20, M22, M27, M28 | Stable desktop/chain/light-node baseline, signed builds and owner gate before mobile |
| MOBILE-1 | M33, M17, M21, M23 | Mobile identity/chat and authorized remote PC or paid AI |
| MOBILE-2 | M31, M33 | Private messaging and P2P files |
| MOBILE-3 | M32, M33 | Voice/video calls |
| MOBILE-4 | M32, M33 | Social feed and media |
| MOBILE-5 | M22, M27, M33 | Optional mobile node and signed release |

Formal project acceptance state remains in project_state.json; plan statuses are deliberately not acceptance scores. No Supervisor readiness increase, production release, runtime change or MAIN publication from this planning record. See [native modular architecture](NATIVE_MODULAR_ARCHITECTURE.md), [names](NAME_REGISTER.md), [security](SECURITY_ARCHITECTURE.md) and [Supervisor](NATIVE_MIGRATION_OVERNIGHT.md).


### Third-party brand avoidance — owner correction 2026-12-20

Do not use third-party protected brands as project names, component names, metaphors, slogans, visual motifs or marketing identifiers. Use neutral descriptive language such as modular architecture, component composition and hierarchical module decomposition. This rule applies to all AI contributors, local agents, subagents, documentation, code comments, UI and generated project materials. Preserve accurate necessary factual references, dependency names, standards, legal notices and required attribution; never erase mandatory license notices or claim ownership of third-party intellectual property. Screen proposed public names under the existing name register process. No new brand is adopted by this correction.


### Incremental rebuild, live activation and targeted view refresh — owner clarification 2026-12-20

Treat minimal-scope rebuilding, controlled live replacement and dependent UI refresh as architectural requirements for every applicable module/submodule/function contract, not as a separate optional feature built after the product. Design independently replaceable boundaries from the start; ordinary statically linked functions are not individually loadable and must not be split into one process per function. For each capability record canonical implementation, build unit, replacement boundary, reverse dependencies, interface/state version, state owner, required grants, affected view IDs, activation strategy and rollback compatibility. Plan the smallest correct dependency closure; private implementation changes may rebuild one worker, while public contract changes may require dependent rebuilds and a larger coordinated activation. Reuse the common lifecycle (M27), evidence/verification (M08/M15) and UI state (M28), not a custom updater per module. The same owner-authorized development task must be able to request rebuild and staged activation from the running IDE (M29), without granting arbitrary build/deploy authority to a model.

Build in a separate pinned development worktree and isolated output directory with approved toolchain/dependencies. Reuse only compatible verified build cache; compile affected targets and their required dependency closure, run independent tests, verify artifact identity and existing admission gates. Stage immutable versions side by side; health-check, fence new calls, drain/cancel with effect reconciliation, transfer compatible state ownership and durably switch the route generation. The previous generation remains available for authorized rollback. Preserve chats, open/unsaved documents, editor cursor/selection, scroll, layout, theme, locale, independent running jobs and loaded model sessions wherever compatible. Do not claim preservation for a replaced model runtime without a compatible verified handoff. On committed activation/rollback, publish typed generation-bound events to all affected consumers; refresh only invalidated view models, cached derived data and declarative panel descriptors. Reject late results from retired generations, coalesce duplicate events and apply the new snapshot on the UI thread. Keep stable view IDs separate from generation IDs, and perform a bounded repaint rather than resetting the entire application. Existing immediate-mode Rust UI may redraw a frame; do not claim guaranteed pixel-region-only GPU rendering. Native code already linked into the UI cannot be replaced merely by repainting it; use a versioned descriptor or independently loadable, isolated extension boundary where justified.

Target activation classes: data/config refresh; compatible independently replaceable service; coordinated dependent-component activation; independently reviewed controlled restart for static/root/security-critical or incompatible state/ABI changes. Minimize restart scope, but do not force unsafe live updates, unload executing native code, bypass Guardian, alter keys/ledger/consensus or relax the separate authorization and recovery root. Keep current stable visual design and compatibility. Before accepting a live-update slice require actual build/activation/rollback, stale-event and state preservation tests, dependency-impact validation, cancellation/crash recovery, and measured rebuild time/activation latency/affected consumer scope. Failed candidate leaves the working route unchanged; no UI-only success indicator. No new runtime permission or capability merely from this plan. Supervisor remains the active practical workload of the shared architecture, and no readiness or MAIN credit is granted for documentation alone.


### Direct Python-to-modular-Rust migration — owner direction 2026-12-20

The source file is a provenance container, not the required destination file or unit of implementation. Start each migration slice with the exact tracked source inventory and the shared module plan. Map functions, types, constants, state ownership, dependencies and observable contracts to canonical Rust capabilities; reuse reviewed equivalent implementations, extend gaps, and create a new shared module only if needed. A Python file may split across multiple modules and multiple Python files may map to one implementation. Preserve imports, initialization, callers, errors, state and platform differences; do not infer equivalence from a name. Use exact blob-bound function routes, review ambiguous/unmapped sources, and preserve separate oracle/tests and acceptance. `--migration-module-plan <repository> <full commit SHA>` reads the pinned Git inventory and planning catalog, emits path hints, split-review/unassigned rows, exact reviewed function routes and stale counts without dispatch or mutation. Initial reviewed routes cover six functions in context_policy.py, context_budget.py and durable_io.py. This is a read-only starting point, not a complete symbol/dependency extractor or automatic modular generation/assembly pipeline. Existing whole-file candidate commands/stores remain compatible transitional evidence, not final Rust module replacements. Connect applicable consumers in the same slice; only accepted semantic and integration evidence counts toward migration completion. Maintain independent security, offline compiler and publication gates. No new brand, no MAIN update.

The machine-readable plan now has migration_function_routes bound to exact Python Git blob, source symbol and reviewed line range, target module/capability/path/symbol and reuse/extend review disposition. Line spans are navigation hints, not independently parsed semantic boundaries. Six initial entries; unreviewed functions are not covered by a file-level hint. Future extraction must handle classes, imports, decorators, dynamic dependencies and module initialization before autonomous task dispatch.


### Whole Python inventory routing proposal — 2026-12-20

At pinned revision c6b74a53eb3edd7d6a87729db0f915d7ea5b49b3, mapped all 367 tracked non-test Python paths to 60 proposed submodule groups within the existing 33-family plan. Each row binds exact path/blob, primary family, submodule, candidate capability set, prior cross-family references and role. This is complete file-level coverage, not a complete body-by-body function decomposition: candidate capability sets are group scope, not assertions about every file; six separately reviewed function routes retained. Before generation of a modular task, review exact symbols/imports/state/callers, shared Rust interfaces and independent parity. The read-only CLI prints exact/stale/missing target rows. Local full-source translation/repair and already-admitted public cloud fragments receive compact matching public planning IDs; no additional source disclosure, request, full-map prompt or permission. Changed or ambiguous source-only hashes and source partitions get no guessed hint. Existing standalone draft workflow remains transitional: dependency-bound modular dispatch/assembly is not implemented here. Development/composition/compatibility roles require separate decisions, not automatic product migration. Fixed stale knowledge fixture and advice for newly existing publish_staged, which caused the prior Point Edit CI failure. CI for this revision pending. Supervisor estimate 67/100, no acceptance credit or MAIN change.


### Native lexical outline and exact reviewed prompt references

`--migration-module-plan <repository> <full commit SHA>` now also reads each exact tracked Python Git blob (UTF-8, up to 1 MiB) and reports declaration candidates, class/function scope names, source line numbers and unresolved lexical import hints. Strings, comments and bracket/line continuations are excluded from header recognition. Separate counts identify unfinished or unavailable scans and reviewed route declarations not confirmed by the outline. This is deliberately not a Python AST, body extraction, call graph, resolved dependency graph, equivalence proof or generation authorization. The existing strict partitioner remains unchanged. The embedded public route hint now includes up to eight exact blob-bound reviewed function references for the local and admitted public-cloud prompts; stale or ambiguous sources do not get those references. No private source names enter cloud prompts through the outline. Standalone draft compilation, semantic review, shared-module composition and existing acceptance gates remain required.

Three additional blob-bound reviewed references cover `autonomous_decision` (shared typed scheduling policy), `TaskQueue.add` (durable enqueue extension) and `TaskQueue.next_pending` (shared user-first selection extension). Qualified Python method symbols are supported; bounded review notes accompany exact public prompt references. Queue scope, metadata, persistence and recovery differences remain explicit; no dispatch authority or acceptance is granted. Total reviewed routes: nine.

### Pinned-plan scheduling in the existing native pipeline

The native `--pipeline-pass` and `--pipeline-watch` now read the planning catalog from the exact pinned Git revision and visit original source slots in dependency-first module order (exact primary module only; stable inventory order within each module). Stale and unknown sources remain eligible for existing isolated standalone draft processing at the end; they are never silently removed. Missing/invalid planning metadata produces an explicit inventory-order fallback. The same schedule drives original generation, compiler backlog, repair sweeps and the read-only `MODULE_SCHEDULE` output. Durable inventory ordering, slot IDs, source identities, receipts and store format remain unchanged; existing verified backlog is reconciled and queued before inference. A schedule bound to another inventory is rejected before model/compiler calls. Module ordering is advisory, not a resolved Python dependency graph, functional task authorization or semantic integration. New deterministic fixtures cover dependency priority, stale/unknown retention, inventory mismatch, ordered generation/repair and restart reuse. Real model/Docker acceptance remains pending.

The existing native migration panel displays advisory schedule mode and exact/stale/unknown route counts, or an explicit inventory-order fallback. The schedule event does not change compiled/accepted counters or progress. Malformed, truncated, stderr or nonzero-acceptance schedule records do not overwrite valid telemetry. No layout redesign, new service or Python code.

### Declaration review backlog and native panel

The existing pinned-plan command emits typed `MODULE_REVIEW_TASK`, `MODULE_REVIEW_GROUP` and `MODULE_REVIEW_SUMMARY` records. Each declaration candidate is keyed by exact source Git blob, path, line, qualified name and kind, and classified as reviewed reference, needs route, ambiguous symbol, stale/unknown mapping, non-product review, or incomplete scan. Source bytes are checked against the Git SHA-1 identity before review; unsupported/invalid inputs stay unavailable. A reviewed reference requires a unique matching declaration and in-range route on a finished lexical scan; it is not parity or dispatch authority. Group totals and incomplete/unavailable files remain visible. The existing native panel adds a read-only bilingual Module review action using the trusted pinned CLI (no model, compiler, profile or network required), validates the summary arithmetic and displays the backlog independently of compiled/accepted counters. The lexical scan is not a complete AST, scope/call graph or proof of functionality. No new files or dependencies.

### Repository-local import review

The existing lexical scanner retains simple from-import members. The pinned review builds an index of tracked Python blobs and reports conservative relative/absolute import path candidates, ambiguity, unresolved imports, self-reference and incomplete scans. A package initializer and a possible submodule are both retained, not guessed. `MODULE_IMPORT_REVIEW` records include candidate Git identities; `MODULE_IMPORT_SUMMARY` reports counts, with accepted=0. These candidates are not runtime dependency edges and do not authorize dispatch. The CLI now reuses the single integrity-checked outline and the same route-confirmation evidence instead of scanning source twice. Dynamic imports, re-exports, multiline members and Python search-path behavior still require semantic review. No dependencies or Python changes.
