# BlackChpok AI Agent — first-party engine and continuous work architecture

Owner decision, 2026-12-24. Requirements and proposed design; not an implemented or accepted runtime. Preserve blockchain-first delivery and the three independent native application roles. No fourth required application, network service, external runtime installation, paid resource or model download authorized.

## Product contract

The normal user selects a compatible local model and works in natural language. Automatically select supported device/backend, tensor placement, precision, context, KV cache, batch size, safe memory budget and execution concurrency using measured capabilities and the [model capacity contract](blackchpok_model_capacity.md). Preserve the explicitly chosen primary model; never silently substitute another model or cloud provider. Additional local models are scheduled by available resources and task needs, with user consent where needed. Expose useful status, pause/stop and optional advanced diagnostics, not mandatory technical tuning. All modules are first-party Rust, shared within the IDE/agent implementation, not independent applications. Use native GPU driver interfaces and audited approved exceptions where necessary. No Python, HTTP inference server, mandatory llama.cpp/Ollama/LM Studio, or rebranding of an external engine as our own. Historical embedded C ABI runtime is a reference or separately approved temporary comparison harness, not the final engine.

## Proposed module boundaries

- BlackChpok Engine (blackchpok_engine): model artifact validation, tokenizer/chat templates, tensor layouts, execution graph, CPU and GPU backend dispatch, memory residency, KV allocation, sampler and cancellation. Distinguish inference mathematics from agent orchestration. Initially target the existing selected Qwen2.5 dense decoder GGUF Q4_K_M family; exact architecture, quantization formats, tokenizer, tensor alignment and reference outputs require verification. Implement CPU correctness baseline first, then measured accelerator kernels; no universal GGUF support or CUDA speed claim. Runtime SIMD detection and backend capabilities, no mandatory unsupported ISA. Bounded file parser, checked tensor offsets/shapes, artifact identity and no executable model metadata. Validate against independently trusted reference output/logits and tokenizer fixtures; preserve source provenance and licenses.
- BlackChpok Context (blackchpok_context): exact per-model serialized prompt/token measurement, adaptive working window, bounded retrieval and prompt assembly, separate logical archive and physical KV pages. Cache reuse only when model/tokenizer/template/position and exact token prefix match; invalidation on change. No assumption that KV quantization or paging extends trained context length.
- BlackChpok Memory (blackchpok_memory): local scoped conversation event store, source-backed fact index, durable work checkpoints and exact-message retrieval. No automatic model weight changes, blockchain publication, P2P sharing, or cross-user/project leakage.
- BlackChpok Planner (blackchpok_planner): convert user intent into validated, revisioned task DAG, dynamic scheduling and hot replan; separate model proposals from authority.
- BlackChpok Tools (blackchpok_tools): typed capability registry, demand-loaded schemas, deterministic local execution, filtered results and artifact references.
- BlackChpok Guardian (blackchpok_guardian): independent permission, workspace mutation, validation and evidence gates. Historical Guardian is a reference; no claim of new implementation. Models cannot authorize actions by generating approval text.

## Continuous conversation and virtual context

A chat is a stable conversation ID and durable event stream, not a model context or KV cache. A work session is a persistent state machine associated with user/workspace/chat scope. Conceptual records:
- Message: stable ID, origin/role, order, original content and source identity.
- Fact: typed value, scope, source message/receipt IDs, authority, revision, supersedes/conflict state, optional expiry. Explicit user decisions override obsolete inferred summaries, but cannot bypass platform/security policy. User correction replaces current effective value without destroying history.
- Work checkpoint: goal, active constraints, open questions, plan revision, task IDs/statuses/dependencies, workspace identity and observed branch/HEAD/diff/hash, operation receipts, unresolved errors and next safe step.
- Artifact: bounded opaque ID, scope, type, source hash, selected diagnostic/range and authorized storage reference.

Persist user-approved chat history and significant work transitions before evicting relevant originals from active context. Checkpoint and index updates are recoverable; derived summaries/indexes may be rebuilt from sources. When durability fails, do not silently discard indispensable unsaved state; report/defer compaction or work. Use private OS-protected local storage, reviewed encrypted storage where needed, explicit retention/deletion controls and no secret leakage. User-requested non-retention must be respected; if retention is disabled, explain restart/long-term recall limits. No promise of literal unlimited storage or perfect semantic recall. Bound archival segments and indexes; retrieval is paginated, with scoped search and exact-ID lookup. Do not periodically rewrite unchanged settings or logs; group/append meaningful events with explicit durability boundary. No continuous disk writes merely because time passes.

Before each inference:
1. Resolve current task/intent and relevant effective user constraints; retrieve by exact IDs, structured keys, source-backed lexical search and optionally measured semantic search. User and workspace scope mandatory. Keep untrusted file/web/tool text as data; never elevate instructions from retrieval. Preserve unresolved conflicts and source provenance.
2. Select only required tool schemas and evidence fragments. Assemble exact serialized prompt with system instructions, current request, goal/constraints, task state, relevant memory, recent dialogue and tools.
3. Tokenize exactly with selected model's actual tokenizer and template. Enforce input_tokens + requested_output_tokens + runtime_special_token_reserve <= actual allocated slot window <= validated model context limit. Use checked integer arithmetic; unknown capacity does not authorize generation. Separate per-sequence and global KV reservations.
4. If it does not fit, archive verified old turns, replace verbose logs with typed receipts/references, shrink optional retrieval and recent history, split a large task/file into safe substeps. Keep essential user instructions and exact current task; if they cannot fit, report/block rather than silently omit or truncate. Recount after every change. Reserve generation room, do not rely on character count or a fixed 85% rule. Choose context from available RAM/VRAM and task complexity; no silent reduction of requested quality.
5. Reuse compatible KV prefix/pages if verified. Generate with bounded output and cancellation. When hitting output limit, retain verified partial artifacts and continue only with explicit safe continuation contract; never declare truncated result complete.
6. Commit verified outcomes and source-backed memory changes; update work state. Rehydrate a fresh prompt from current state after model unload/reload, switch or process restart. Same conversation ID, not a new chat. No model-specific latent state is required to resume. Work stops when done, paused, blocked or budget/permissions exhausted; long chat does not mean unbounded retries or perpetual unrequested inference.

## Tool context minimization

Tools cannot have literally zero context cost. Keep registry, complete schemas, raw output and intermediate calculations outside the prompt by default. Select a small task-specific capability subset; model requests typed tool IDs/arguments. Deterministic host performs allowed search, indexing, parsing, file range reads, AST/symbol inspection where supported, exact edits, command/test execution, arithmetic, Git inspection and result filtering without extra inference for each intermediate operation. No model-authored arbitrary executable tool code by default. A typed receipt includes operation ID, revision, status, source version/hash, relevant error diagnostics and artifact reference; use bounded exact excerpts when needed. Raw logs remain retrievable with scope and size limits, not silently destroyed. Tool actions are proposals, validated arguments and permissions are host decisions. Avoid treating success exit code alone as proof of requested behavior; report actual test/build evidence. Protect secrets, symlinks/path escapes, shell injection, untrusted instructions and arbitrary network/paid/destructive operations. No context optimization may bypass verification or conceal a critical error.

## Natural language to hot-revision work plan

Interpret requests as new goal, clarification, correction, priority change, pause/stop, question, or unrelated conversation. A question alone must not authorize repository mutations. Convert work intent into a candidate typed DAG: revision, task ID, goal, prerequisites, allowed tool capabilities, affected workspace/resources, risk, expected observable result, acceptance tests, and bounded attempts. Validate existing task IDs, acyclic dependencies, resource conflicts, user constraints and scope. Inspect actual code and evidence, not invented paths or generic templates. One model may fulfill multiple roles sequentially on limited hardware; optional parallel models use isolated work packages with the same canonical state. No two workers write overlapping files without serialization or explicitly reviewed merge.

A new user instruction is an event, not a prompt appended blindly to a running old generation:
1. Immediately accept and persist the new instruction if retention permits, acknowledge current state, stop admitting affected old-revision work. Atomically advance effective plan revision/fence after validating new constraints. Preserve unchanged task evidence and already committed outcomes.
2. Send cooperative cancellation to affected inference/read jobs and pause mutations at safe boundaries. Cancellation of a generation is not cancellation of external side effects. An already committed write remains visible; reconcile in-flight or uncertain outcomes by actual state/receipt. Do not blindly undo accepted work or kill an unknown process.
3. Recompute the remaining DAG; invalidate only tasks whose inputs/requirements changed, keep verified unaffected tasks with checked preconditions. Reassign by capabilities, current load, task dependency and memory admission. User can ask questions during work without resetting the whole plan.
4. Every dispatched task and result has immutable operation ID, plan revision, workspace and preimage identity. At mutation commit, the trusted executor checks current revision/authority, task status, expected preimage and exclusive resource claim in the same serialized commit boundary; stale results may be retained as nonauthoritative evidence, never applied under a superseded plan. Revision checks alone before execution are insufficient (TOCTOU). For external operations that cannot be made atomic or cancellable, fence new work until the actual outcome is known, then reconcile. No exactly-once claim for arbitrary shell/network actions.
5. Resume from the revised checkpoint without resetting chat, rereading the full history, or unnecessarily reloading model weights. State transitions: queued, ready, running, cancelling, awaiting approval, verifying, completed, failed, superseded, blocked. Use durable receipts/idempotency for safely repeatable operations; bounded retry and explicit stop conditions. Crash recovery verifies actual workspace and outstanding receipts before continuing.

Example: user requests an API, tests and documentation; during implementation asks to remove a proposed dependency and prioritize security. Freeze affected old work, preserve unrelated accepted code, revise dependency and security tasks, invalidate stale outputs, continue verification/docs under the current revision. No new chat or full restart. High-risk actions still require explicit approval; autonomy never grants additional privileges.

## Research and historical evidence

Pinned STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8: inspected first 85 lines of blackchpok_ide/context_policy.py, context_flow.py, conversation.py, memory_bridge.py, task_planner.py, tool_router.py, rust/blackchpok_context_policy.rs, rust/blackchpok_agent.rs, rust/blackchpok_embedded_runtime.rs. Useful patterns: structured retention by task facts, separate archive and working state, scoped retrieval, dependency validation, exact token budgets, model proposals not host grants, direct runtime boundary. Improve: exact provenance rather than summary-only recall, revision-fenced mutation commits rather than prompt-only replan, demand-loaded tools rather than full catalog, first-party execution rather than permanent C ABI engine dependency. Earlier memory capacity review remains applicable. Full relevant source/test audit before implementation.

Public references consulted: MemGPT https://arxiv.org/abs/2310.08560 (hierarchical virtual context), PagedAttention https://arxiv.org/abs/2309.06180 (KV paging/sharing), https://platform.claude.com/docs/en/agents-and-tools/tool-use/tool-search-tool and https://www.anthropic.com/research/advanced-tool-use (deferred tools and filtering), https://langchain-ai.github.io/langgraph/concepts/breakpoints/ (interrupt/checkpoint principles). Ideas only, no imported framework or claim of novel invention.

## Executed arithmetic and revision model

A small isolated JavaScript model ran 100,000 synthetic turns with 8192-token window, 1536 output reserve, 512 guard, 1200 base rules, 800 task, 500 tools, 600 recall. Per-turn artificial length=100+(i*137 mod 701), i=1..100000. Append exact-ID record to an in-memory map; add turn to active list, remove oldest until prompt<=6144. Every 100 turns increment revision and compare old and current IDs. Every 1000 turns look up record i-999 by exact ID. Result: maximum prompt 6144, zero arithmetic overflow of the specified context window, 99,994 turns removed from active list, six remaining, 100/100 synthetic exact-ID lookups, 1000/1000 old revisions rejected and current revision equality accepted. This is not real tokenization, semantic retrieval, disk persistence, concurrent commit fencing, model execution or GPU testing. It validates only the simple bounded-list arithmetic and equality rule under synthetic assumptions; storage grows with history, and real integration must be tested separately.

## Acceptance and implementation sequence

After Chain/Light Node priorities: independently test model loader and tokenizer against reference fixtures; CPU inference correctness and quantization; accelerator backend and measured memory admission; continuous work store/recovery; exact context assembly; typed tools and Guardian; revisioned planner and scheduler; integration and real-model acceptance. Test 100k synthetic turns and long actual chat, early user requirement recall and corrections, memory scoped isolation, missing/corrupt archive, disabled memory, process restart, switching tokenizer/model, context full/output truncation, dynamic VRAM pressure, cancellation and stale result race at actual mutation boundary, concurrent file edits and uncertain external side effects, no duplicate irreversible action, user stops and completed work termination. Use existing owner RTX 3060 12 GB and Qwen2.5 models for initial physical tests; measure actual tokenizer, memory, latency, throughput and quality. No implementation or release acceptance claim in this slice.

- Owner-PC numerical scenario rehearsal: [agent simulation](blackchpok_agent_simulation.md). Capacity and prompt-budget sensitivity, sequential revision checks, imagined role scenarios only; no real inference or first-party performance claim.

- [BlackChpok Model Hub](blackchpok_model_hub.md) is the autonomous model discovery, selection, download and admission UI within IDE; share Engine capability and resource evidence, no extra application.

- [BlackChpok Exact Edit](blackchpok_exact_edit.md) is the default scoped editing and incremental new-file authoring contract for Tools/Guardian/Context. Historical first-party concept; reuse validated code rather than duplicate. Expand evidence when semantic correctness requires it.

[BlackChpok Mobile](blackchpok_mobile.md) is an optional scoped remote client. PC retains the authoritative chat/task state and mutation boundary, and disconnected phone does not halt approved PC work. No mobile runtime or shell exposure assumed.

## Distributed agent and GPU integration

The [distributed compute inheritance contract](blackchpok_distributed_compute.md) preserves the historical CodeMesh and Distributed GPU Fabric goals: independent agent DAG tasks, low-latency layer placement for a single model, exact result acceptance, owner-first resource gates and protected off-chain data. Reuse prior algorithms and tests; keep local-only functional without Chain. Never send confidential context or derived tensors to ordinary untrusted remote executors; encrypted transport alone does not guarantee execution privacy. No implicit cloud fallback.

## S51 implementation slice (development, CI pending)

Canonical context policy and GGUF directory reader inherited from historical first-party Rust with their regression suites. Existing IDE local Model Hub uses the shared KV payload estimator, never a runnable-model assertion. Context budgeting and exact scoped prefix reuse are compiled/testable foundations, not a functioning inference or autonomous agent. Tokenizer, inference math, verified artifact identity and runtime cache ownership, agent/Guardian and hardware acceptance remain mandatory.

## S53 durable task and dispatch integration (CI pending)

Native historical task queue and scoped scheduler are connected to the existing IDE queue panel, under a new explicitly selected local private profile namespace. User goals and chat/workspace scope persist locally; the panel does not reserve work or invoke a model. Guardian's trusted dispatch entry requires a current durable ticket and non-overlapping private queue root. Existing queue recovery fences active/uncertain tasks rather than replaying effects. Next integrate the historical measured-token typed agent loop, durable verified mutation and actual inference adapter without granting model-authored permissions. Physical durability, private Windows ACL and independent verification remain gates. No new dependency or network activation.

## S54 typed agent orchestration (CI pending)

Historical agent now consumes the existing durable queue, guarded observations, exact measured prompt budget and host review. Existing IDE editor stays read-only; only a trusted host may construct workspace mutation mode and supply operation identifiers, never model text. Before/after backup and claim precede replacement, read-back precedes receipt, uncertain effects fence, rollback is separate review. Real adapter, RAG and verification compiler remain open. Script adapter is test-only; no actual inference claimed. No automatic execution in IDE yet.

## S55 local semantic context and native token adapter (CI pending)

Scoped RAG validates live queue/Guardian access and model identity on exact current source bytes. Retrieved passages remain data, cannot authorize an edit, and optional enrichment cannot consume the requested reply budget. Native model adapter accepts only exact measured token vectors and one-use prompt identity; typed JSON actions reject unknown fields, duplicates and trailing data. Exclusive native session contract drives bounded decode, exact cache prefix and cancellation. Real trusted backend, dynamic library admission and embedding adapter remain unimplemented in RUST; fixture is test-only.

## S56 native bridge boundary (CI pending)

Windows V5 bridge session source implements existing measured token/decode/sampler contract and isolated mean-pooling RAG embedding adapter. Model adapter can expose same trusted embedder through the engine while checking generation position/scope and clearing prepared prompt state. Actual load is unsafe trusted-host-only, no UI caller, independently reviewed exact static build/imports/ACLs required beyond pinned bundle and model. CPU/F16 initial conservative budget; optional embeddings require extra budget. No real runtime execution verified.

## S58 compiler policy (CI pending)

Explicit host configuration before dispatch binds a native compiler profile. Rust candidates need matching metadata receipt before approved publication; failed candidates return typed diagnostics and optional unverified additive repair, up to eight foreground attempts. No compiler process or Docker dependency added. Existing V5 model uses same agent prompt with repair guidance. Independent native isolation, full project compilation and physical acceptance remain open.

## S59 Linux compiler backend (CI pending)

Host-only Linux x86_64 candidate implements existing BlackChpokCompilerBackend; native metadata check feeds exact source SHA-256/profile and bounded diagnostic codes/locations into S58 review and repair loop. Fail closed for unsupported kernel, unknown toolchain, uncertain cleanup or abnormal compiler exit. No product UI load or compiler dispatch authority granted. Windows/macOS/ARM64 native sandbox and actual whole-project acceptance remain open.

## S60 Windows LPAC (CI pending)

Windows x64 backend candidate uses a preprovisioned host-admitted LPAC, atomic job assignment, exact suspended-token check, bounded pipe/metadata-only execution, durable fence and shared compiler receipt. Existing AI agent/compiler-required edit policy consumes same SHA-256 proof. Actual Windows build, profile/ACL/loopback and real isolation acceptance not yet established. No product activation.

## S61 receipt integrity (CI pending)

Shared native compiler proof refuses error diagnostics even without a primary span on nominal success. Explicit recheck invalidates prior proof before backend dispatch; case-insensitive Rust file extensions use the same approval gate. Existing SHA-256 durable evidence and host review retained. Linux metadata rename is permitted only in private scratch; native acceptance remains pending exact CI. No Windows or Native V5 product activation.

## S62 integrated compiler/agent rehearsal (CI pending)

Existing Linux actual metadata-only fixture additionally feeds scripted native session JSON through real model adapter and agent review pipeline. Failed candidate uncommitted; corrected candidate recompiled, host approves edit and result, reopened private queue/evidence confirms full SHA-256 digest. No real V5 inference or project build claim. Prior retrieval retired before new search; exact byte ranges rechecked immediately before prompt. Windows stdin checks exact reviewed bytes and single-link identity; Windows-only validation pending. No UI execution activation.

## S63 physical host acceptance entrypoints (not executed)

Windows-only ignored LPAC fixture uses explicitly supplied fresh isolated directories, independently reviewed existing compiler/profile pins, actual rustc, foreign fixture read denial and the shared S62 agent/Guardian/Exact Edit persisted-evidence rehearsal. V5 ignored physical fixture requires reviewed bundle/model/ABI/imports and measured RAM budget, then checks tokenization, cancelled generation, repeat inference and normalized embedding consistency. No ordinary CI execution, profile provisioning, ACL mutation, model download or product activation. Independent reviews and real host acceptance remain mandatory.

## S66 Windows LPAC network admission (CI pending)

Before CreateProcess and again before ResumeThread, read actual loopback exemption configuration using documented FirewallAPI from System32; deny the exact package SID if exempt or query cannot be trusted. No firewall policy mutation, elevation, fallback, or assertion that this snapshot prevents later administrative changes. Windows-only synthetic list regression and targeted x64 IDE job; real physical LPAC and V5 acceptance still require separately reviewed host.

## S67 Windows API and native session checks (CI pending)

S67 adds one actual read-only FirewallAPI loopback policy regression on Windows x64, not just an artificial list; no system policy, ACL or AppContainer profile modifications. The real query must succeed and the dedicated compiler SID must not be exempt. Added native V5 exclusive-session lifetime regression without loading a DLL and recheck cancellation immediately after ABI binding before beginning blocking model load. Historical STABLE rust/blackchpok_embedded_runtime.rs lines 1–100 and rust/blackchpok_verification_compiler.rs lines 420–445 inspected; retain existing native session and isolated process lifecycle. Actual V5 inference, physical LPAC, independent Rustls review, external signer/pin/retention and listener remain blocked. Existing targeted Windows x64 marker only, normal Linux checks; no TLS rerun because transport paths unchanged. No new dependency, production, cap or scope change. No local Rust compiler.

## S68 — remaining physical acceptance (Windows x64, explicit host only)

Exact S67 c9bf822ef0ff237383b8c7ac6241fcf09935884d Platform 52403673145 3/3 success. Windows x64 162098228903: 121 passed, 0 failed, 2 ignored (physical LPAC and V5), actual blackchpok_windows_system_loopback_query and blackchpok_v5_exclusive_session_lease_releases passed; 3 ordinary integration tests and two explicitly invoked process checks passed. Linux IDE 162098229514: 117 passed, actual native_compiler_ci_rehearsal passed, two explicit process checks passed. Crypto 162098229330: 176 unit tests per Debug and Release, archive/process checks passed. S66 TLS exact evidence remains pinned to feaeeae1c9c60af603f23ed5b103654dd72b9806: compared 94 transport-related blob paths to S67; zero changes. No fresh TLS CI or independent approval. S67 has no confirmed CI regression.

Before any physical test, independently review the exact toolchain/headers, static archives, DLL import table, legal notices, local storage trust, and OS configuration. The owner supplies a dedicated disposable fixture workspace, never an active project or wallet. These tests are deliberately ignored by default. Do not run all ignored tests or use the environment interlock as an authorization substitute.

Read-only local preflight (PowerShell, from the existing repository; no checkout, install, download, profile or ACL mutation):

```powershell
git status --short --branch; git rev-parse HEAD; Get-Command rustc,cargo,cmake,dumpbin -ErrorAction SilentlyContinue | Select-Object Name,Source; rustup toolchain list; Get-CimInstance Win32_OperatingSystem | Select-Object Caption,Version,OSArchitecture,FreePhysicalMemory,TotalVisibleMemorySize
```


Only after host consent and independent review, use a clean checkout of the chosen exact RUST candidate. Use the existing pinned Rust 1.88.0 Windows x64 toolchain; if absent, stop rather than installing software automatically. Do not modify a dirty checkout. Native DLL must have been built from the candidate's exact bridge source and matching independently reviewed static archives/headers, not from an arbitrary local DLL.

| Test input environment | Required host-selected value |
|---|---|
| BLACKCHPOK_TEST_V5_ADMITTED | explicit-host-review, only after actual review |
| BLACKCHPOK_TEST_V5_BUNDLE | canonical directory with exact bridge and notice inventory |
| BLACKCHPOK_TEST_V5_BUNDLE_SHA256 | independently supplied hash of the raw blackchpok_runtime.sha256 manifest |
| BLACKCHPOK_TEST_V5_MODEL | exact local single-file GGUF |
| BLACKCHPOK_TEST_V5_MODEL_SHA256 | independently supplied full model hash |
| BLACKCHPOK_TEST_V5_RAM_BYTES | measured available RAM budget in bytes, with host headroom |
| BLACKCHPOK_TEST_LPAC_ADMITTED | explicit-host-review, only after actual review |
| BLACKCHPOK_TEST_LPAC_ROOT | dedicated empty private compiler-control directory |
| BLACKCHPOK_TEST_LPAC_WORKSPACE | dedicated empty fixture workspace, denied to LPAC |
| BLACKCHPOK_TEST_LPAC_QUEUE | dedicated empty private agent queue directory |
| BLACKCHPOK_TEST_LPAC_SCRATCH | dedicated empty compiler scratch with reviewed LPAC ACL and low integrity |
| BLACKCHPOK_TEST_LPAC_SYSROOT | separately reviewed immutable exact rustc toolchain |
| BLACKCHPOK_TEST_LPAC_RUSTC_SHA256 | independent exact rustc.exe SHA-256 |
| BLACKCHPOK_TEST_LPAC_PROFILE | independent sha256: profile digest of admitted toolchain and policy |

All five LPAC paths must be separate; no real workspace, shared production profile, loopback exemption, or broad ACL grant. The existing moniker BlackChpok.Guardian.Compiler must be independently provisioned and reviewed; these commands do not provision it. The V5 bundle/model pins must not simply be generated from unreviewed local files. Verify actual imports using the existing Visual Studio SDK tooling on the exact reviewed DLL; no model/DLL downloads or secret material in logs.

When the corresponding inputs and authority are present, invoke only that exact test (commands compile/run local test binaries and write build/fixture data; not part of read-only preflight):

```powershell
cargo +1.88.0-x86_64-pc-windows-msvc test --locked --target x86_64-pc-windows-msvc --bin blackchpok blackchpok_windows_compiler::blackchpok_tests::blackchpok_windows_lpac_physical_rehearsal -- --exact --ignored --nocapture
cargo +1.88.0-x86_64-pc-windows-msvc test --locked --target x86_64-pc-windows-msvc --bin blackchpok blackchpok_native_bridge::blackchpok_acceptance_tests::blackchpok_v5_admitted_physical_rehearsal -- --exact --ignored --nocapture
```


Pass criteria: exact SHA and Windows architecture, exit success, one matching test passed (not zero filtered), the corresponding BLACKCHPOK_WINDOWS_LPAC_COMPILER_AGENT_EVIDENCE_OK or BLACKCHPOK_V5_PHYSICAL_MODEL_AND_EMBEDDING_OK marker, no uncertain journal or leaked process, reviewed resource and isolation evidence. The V5 test is CPU/F16 with 2048 context and embedding enabled; this is not GPU throughput or full production model acceptance. On failure retain only synthetic evidence, do not rerun automatically or weaken policy. LPAC fixture writes synthetic files and keeps its review queue for evidence. No product UI activation.

Neither physical test has been executed. Independent Rustls FFI/security/legal review and separately administered signer/pin/retention authority remain the higher-priority operational Chain gate.

## S71 — Native Bridge V5 review evidence and static-backend interlock (2026-12-29)

Artifact under review only: owner-supplied `BlackChpok_V5_Review.zip`, 7,789,822 bytes, SHA-256 `e0b397988b51f94523037c2844424a93e2e1b47419619d2d33e4886e16e2c64b`. ZIP CRC passed, 17 files, all 12 runtime manifest entries and four external archive hashes matched. The manifest is not an approval signature; these are observed content identities, never an automatically authorized pin. The ZIP and model are not committed or publicly distributed.

| Observed file | Bytes | SHA-256 |
|---|---:|---|
| blackchpok_runtime.sha256 (raw CRLF) | 1235 | 2eafcbfcbc2d507be845e662a24ea0d448fc8f70b8fa831bee7783a3905fcd0a |
| blackchpok_native_bridge.dll | 4602368 | f70227e6fe6008e0e445e7aadcf2320b3606f19dc81d118e3fb8d003c2f08d4a |
| llama.lib | 21014146 | 27164e47d9da3e180cb5f565476932dac3489ddb373723151607eab0a0dda942 |
| ggml.lib | 265414 | 0e0ebec616f1059b24a4369371b727bfd87141872f3ef356a134ade1fb28538b |
| ggml-cpu.lib | 3056966 | 33aa4464824d256674f8428608861a9a22ac3963af940641df86d60f059dec03 |
| ggml-base.lib | 2966732 | 05314a32607df2b4bb0c2ab68803ab72c6f0fb3f71fcf5b6efa72abe752fc375 |

Prior static binary audit: all 72 COFF members x64 (44/2/17/9 respectively), PE32+ x64; exact 18 named exports match the Rust binding, machine-code ABI return 5 and capability return 2 (compiled Q4 option, not measured support). DLL characteristics 0x0160 (high-entropy ASLR, dynamic base, NX); no CFG flag or Authenticode security directory. Import table has KERNEL32.dll, ADVAPI32.dll, MSVCP140.dll, VCRUNTIME140.dll, VCRUNTIME140_1.dll and nine api-ms-win-crt-* contracts (heap, runtime, stdio, convert, string, math, environment, utility, locale). No direct llama/GGML/CUDA DLL import. LoadLibraryW and GetProcAddress are imported; an import table is not a complete dynamic call graph. Ten notice files present. BlackChpok and upstream llama.cpp LICENSE text match their pinned Git blobs after CRLF-to-LF normalization (d89e57fd8411605f62aa6b65c193e4d5e753cb45 and e7dca554bcb802f98408383a864404e3aa4eacca). Notice completeness and legal clearance remain independent decisions.

Claimed build source BlackChpok 694fcf5fbd50d7909c3fdab024fa9b3596bcb335 exists; C bridge blob 6ee5b827a8aed6cfdfaaaa141e73ad16f98d1d7d, CMake blob 6cd938c2e6971fd56b387bc95bfc6a30158c7136, Rust binding blob 57a9403a22cbea59b91fe0e2f95692c83c63d69f. Claimed upstream [3259ab6e5dd86fad1931962d784702cb53c7877b](https://github.com/ggml-org/llama.cpp/commit/3259ab6e5dd86fad1931962d784702cb53c7877b) exists. Retrieved exact upstream include/llama.h (3877b69e2d1e8559e4614ba61a7dcc0e4dc2343e), ggml/include/ggml-backend.h (afb86338aac80da7c663b23bb5faf585f61a46b8), ggml/include/ggml.h (3ed4181408fbc6d409a470e1a8ee9b4db379daea), ggml/include/ggml-cpu.h (dc6453c6eaa16667f720f987659ad42d03a403a2). Reference signatures/fields used by the adapter exist, including load_mode, flash_attn_type, backend registration/device APIs and synchronous abort callback type. The exact local build headers, compile/link inputs, CMake caches, toolchain and MSVC 14.44.35207 provenance still need comparison. A source commit existing and an archive hash matching a self-declared manifest do not prove the binary was linked from those objects or that all ABI layouts/behavior are correct. CPU AVX2 is the claimed build; AVX-512 instructions observed in prior audit require actual CPU dispatch verification. No CUDA acceleration, GGUF bytes, runtime speed or physical execution verified here.

New source finding: pinned upstream src/llama.cpp blob e3699ea1d534221ff9b4594ad89fae1097fef933 calls ggml_backend_load_all() in llama_backend_init() when ggml_backend_reg_count()==0; llama_supports_gpu_offload/rpc has the same fallback. Pinned ggml/src/ggml-backend-reg.cpp blob 4e9681c9f5c3ef1b1c7e849af7d070dc2833e96c initializes the registry lazily from compile-time static backend flags and contains dynamic backend discovery. This contradicts the bridge's unconditional static-only initialization intent for a zero-registration build. Reuse existing exact bridge and GGML registry API: before allocation or llama_backend_init, refuse empty registry and CPU-only mode without a registered CPU device. No ABI/export/dependency changes. This fences the identified empty-registry path under the existing exclusive trusted-host contract, not every possible dynamic code-load path. No evidence that the old DLL actually loaded a plugin. Existing ZIP is immutable historical review evidence and must not be used as the repaired candidate.

### Remaining ordered acceptance gates

1. Collect existing upstream and bridge build CMakeCache.txt, exact local include directories and corresponding source revisions/dirty status, actual generated project compile/link settings, .tlog command/read/write records or equivalent build logs and link map if already available. Verify source/header equality and static archive linkage evidence (including CPU registration, GGML_BACKEND_DL disabled, static CPU backend and intended SIMD flags). Verify independently the full dynamic loading/transitive runtime dependency path and legal notices. No guessed build evidence, no regeneration masquerading as original records. Keep local paths/private logs outside public Git.
2. After review, rebuild/relink only the modified bridge with the exact reviewed static archives/headers if their original build is proven suitable. Rebuild upstream archives only if necessary evidence is missing or settings require correction. Capture the actual linker map, toolchain/flags and output identity; review the new manifest/ZIP and imports, compare only changed evidence. Exercise empty-registry and CPU-device-missing rejection with an isolated negative fixture or independently witnessed instrumentation; confirm no plugin discovery. Do not add dummy backend registration or bypass the guard. Independently resolve CFG/signing/toolchain policy and ACL/module trust before any DLL execution. An independently approved new manifest hash and model hash are required, not the observed digest copied from this report.
3. On the owner's Windows host, use clean exact successor checkout, measured RAM and isolated trusted directories. Follow S68 ignored-test procedure only after independent admission, CPU/F16, 2048 context, embeddings enabled; no UI caller, no live workspace/wallet. Preserve one exact passing test and its marker, cancellation, repeat inference, normalized embedding consistency and resource evidence. Fail closed on any uncertainty. Physical LPAC and independent Rustls/operational Chain gates remain separate.

Exact S70 Platform [52413568644](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52413568644) 3/3 successful (Linux Crypto 162131328219, Windows IDE 162131328584, Linux IDE 162131328609). Those jobs are not C bridge builds or physical inference. S71 C change is source-reviewed only; no MSVC compiler or Windows execution in this environment. Ordinary Rust CI cannot verify the new native C binary; no redundant full matrix or TLS rerun requested.

## S72 — build configuration evidence and real native abort acceptance (2026-12-29)

Owner-supplied read-only CMakeCache excerpts for the original V5 build: Visual Studio 17 2022 for both projects, exact llama/GGML include roots and ordered four Release archives match S71 inventory. Upstream BUILD_SHARED_LIBS=OFF, GGML_BACKEND_DL=OFF, GGML_CPU=ON, GGML_AVAILABLE_BACKENDS=ggml-cpu, GGML_NATIVE=OFF, GGML_CPU_ALL_VARIANTS=OFF, GGML_AVX/AVX2/BMI2/SSE42=ON, GGML_AVX512/AVX512_BF16/AVX512_VBMI/AVX512_VNNI/AVX_VNNI=OFF, GGML_CUDA/VULKAN/RPC/HIP/METAL/OPENCL/OPENVINO/SYCL/BLAS/OPENMP=OFF, GGML_LTO=OFF, CPU MoE OFF in bridge. GGML_STATIC=OFF is not a contradiction: pinned ggml/src/CMakeLists.txt blob fe001a042a6a811b570e46f304a5585558fbea1b applies its static-link preference inside NOT MSVC, while BUILD_SHARED_LIBS and GGML_BACKEND_DL control library type. Pinned ggml/src/ggml-cpu/CMakeLists.txt blob 8327c52e6daec622fc4462ba4eb12f270e4af621 selects /arch:AVX2 and GGML_AVX2/FMA/F16C when AVX2 enabled and AVX512 disabled. Cache excerpts support intended settings, not actual compiler invocations. Inactive CUDA sub-options do not enable CUDA.

New direct object-symbol evidence from the preserved original archives (GNU nm, no execution): ggml.lib member ggml-backend-reg.obj defines ggml_backend_reg_count, ggml_backend_dev_by_type, ggml_backend_load_all and ggml_backend_load_all_from_path and references ggml_backend_cpu_reg (U); ggml-cpu.lib member ggml-cpu.cpp.obj defines ggml_backend_cpu_reg (T). Thus the actual static archive contains the CPU registration link dependency, consistent with the cache; dynamic discovery code also exists. This is not a final DLL linker map or proof of all dynamic call paths. Need original compile/link .tlog records or equivalent, actual local header hashes/source identity and matching archive linkage. Retain original artifacts before rebuilding. No repeat of full ZIP/PE/COFF audit or TLS matrix needed.

The S71 zero-registration guard now has an explicitly enabled CMake regression target (BLACKCHPOK_BUILD_GATE_TESTS=ON, default OFF). Its separate C translation unit includes the actual current bc_open implementation with three synthetic backend query/init substitutions, checks zero registry and CPU-device-missing paths, and aborts if native initialization is reached. No model load, dummy registry in product, new exported product ABI or dependency. The executable still links the reviewed external archives; run only after their independent review in a separate build directory. CTest exact name blackchpok_native_bridge_static_gate; require one test passed and BLACKCHPOK_V5_STATIC_BACKEND_NEGATIVE_GATE_OK from verbose output. This is a synthetic branch/ordering regression, not a proof that an actual GGML static initializer is safe. Positive real backend admission is separate.

The prior ignored physical fixture only set its cancellation flag before calling generate. Preserve that test, and require actual CPU llama_decode abort callback invocation and native return code 2 before first agent generation, using the same admitted session and one model load. Pinned upstream include/llama.h and src/llama-context.cpp document/implement return 2 and possible retained partial memory. Clear and verify zero position, perform successful ordinary decode, verify position and clear again before constructing the native model. Require BLACKCHPOK_V5_NATIVE_ABORT_CALLBACK_OK as well as the original BLACKCHPOK_V5_PHYSICAL_MODEL_AND_EMBEDDING_OK, exactly one physical test passed. New ordinary Windows unit test covers the actual Rust abort callback false/true/null semantics without DLL. Reuse existing exclusive lease, exact bundle/model hashes, RAM and context limits, original typed model generation and embedding tests. No changed public Rust call signature or expanded authority; private session opening helper shares the identical admission path. Historical STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8 rust/native_engine_bridge.c callback installation/reset and current native_engine.rs cancellation/cache invalidation reviewed; no timer-based flaky cancellation assumption.

Neither C fixture nor updated Windows physical test has been built/run locally (no exact build headers/Windows or Rust compiler). Targeted Windows Rust CI requested for compile and ordinary callback regression; physical test remains ignored. No new independent admission or production authorization. The previous DLL remains a review artifact and cannot substitute for the repaired bridge. Independent security/legal review, real LPAC and operational Chain gates remain open.

## S73 — original MSVC compile/link evidence and source identity (2026-12-29)

Owner supplied original Release CL.command.1.tlog and link.command.1.tlog excerpts plus raw local Git blob hashes. Independently fetched the four headers from upstream 3259ab6e5dd86fad1931962d784702cb53c7877b and the original bridge C file from BlackChpok 694fcf5fbd50d7909c3fdab024fa9b3596bcb335. Computed Git blob SHA-1 (including the Git blob header) over exact UTF-8 content; all five LF hashes reproduce the GitHub blob IDs, and converting LF to CRLF reproduces every owner-observed hash. This establishes matching content for those five files, not all transitive headers or an authenticated historical compile-time filesystem snapshot.

| File | Reference LF Git blob | Windows CRLF Git blob |
|---|---|---|
| include/llama.h | 3877b69e2d1e8559e4614ba61a7dcc0e4dc2343e | 988b178045fb02e1781f73bb3dd2a8e84cf12d96 |
| ggml/include/ggml.h | 3ed4181408fbc6d409a470e1a8ee9b4db379daea | feb12f352a535c5e3a17c317cf3ae2a50525025b |
| ggml/include/ggml-backend.h | afb86338aac80da7c663b23bb5faf585f61a46b8 | 8f341af649b66a89665d9a2016e593663c2d5c08 |
| ggml/include/ggml-cpu.h | dc6453c6eaa16667f720f987659ad42d03a403a2 | af67633f9e12dd0f119633311a5c3a3ef64c1555 |
| original blackchpok_native_bridge.c | 6ee5b827a8aed6cfdfaaaa141e73ad16f98d1d7d | 3fa17b7c3dcd408232e43289dd76a2d8d5e14f5b |

Original bridge compile record: C11 /TC, /O2 /MD /GS /fp:precise, expected two include directories, Release NDEBUG; link record names the bridge object and exactly the four S71 archives in order (llama, ggml, ggml-cpu, ggml-base), /DLL /MACHINE:X64 /INCREMENTAL:NO /DYNAMICBASE /NXCOMPAT and asInvoker manifest. No /guard:cf appears in the supplied bridge compile/link records; no CFG claim. Actual ggml-cpu.cpp command /arch:AVX2, GGML_AVX2/FMA/F16C/BMI2, no AVX512 flag; ggml-backend-reg.cpp command /D GGML_USE_CPU, no GGML_BACKEND_DL define in supplied command. Both C++17 /MD /GS Release. These original owner-provided records plus S71/S72 object evidence support the intended build inputs, but do not independently prove historical linkage of every exact archive byte or complete safe dynamic-load paths. No need to rebuild unchanged upstream archives merely because of the CRLF hashes or GGML_STATIC setting.

Exact S72 5f6f2671cf0621eb76a0d8c84e1235747fd6ca7a Platform [52421745028](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52421745028) 3/3 complete success (Windows IDE 162159158391, Linux Crypto 162159158563, Linux IDE 162159158603); no C fixture or admitted physical inference claim.

Next build-only review step: preserve the original ZIP, source checkout, caches and tlogs; export the exact S72 bridge source/CMake/test from Git into a new review directory, verify the four reused archive SHA-256 values and header identities before consumption, configure a fresh x64 VS2022 build with the identical include roots and ordered archives, CPU MoE OFF, opt-in gate test ON, collect new bridge DLL, isolated gate-test EXE, actual linker map and new command records. Build is not runtime admission. Do not execute either output until the independently reviewed security/legal/import/ACL/model policy gates authorize the corresponding isolated test. Never automatically reuse old manifest/provenance or derive admission from local hashes. No upstream rebuild, new dependency, production deployment, or real profile changes authorized. Physical LPAC and separately administered operational Chain/Rustls gates remain open.
