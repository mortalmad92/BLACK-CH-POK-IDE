# Native migration — foundations and original implementation

Historical migration requirements, owner decisions and early implementation slices retained in full. Follow current execution order in [NATIVE_MIGRATION_OVERNIGHT.md](NATIVE_MIGRATION_OVERNIGHT.md); earlier sequencing and estimates are historical, but unique requirements remain binding.

Source: [exact pre-compaction version](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/c23b29ef4faf944ed5574b646378d04240ac5de7/docs/NATIVE_MIGRATION_OVERNIGHT.md). The section bodies below are retained verbatim; only navigation anchors were inserted. Read the applicable section, not the entire archive.

<a id="blackchpok-section-001"></a>

## Architectural purpose — universal local agent proving ground (owner directive 2026-12-20)

The Supervisor's results will define the reusable working potential of the real local computer agent. Every improvement that demonstrably helps a local model solve a task through tools, selective knowledge, adaptive planning, verification and recovery is implemented directly as a shared native service for applicable ordinary PC tasks in the same slice. The goal is not memorization or larger weights: supply the minimum sufficient task-specific context and only the tools needed for the current action. Optimize using actual tokenizer/template, measured runtime context and hardware, relevance, provenance and response reserve; keep policy enforced independently on the host. A Qwen2.5-14B-Instruct-Q4_K_M specialization is a reference adapter, not a requirement for other models. Support all compatible local model sizes and families through capability-driven adapters, narrow verified steps and typed-action fallback where native tool calling is absent; never claim that all models have identical abilities.

Continue current Supervisor work first. Record each useful improvement as shared, migration-specific or pending generalization with evidence and intended consumers; later integrate verified shared contracts into the existing agent runtime, task queue, LazyToolRouter, context_policy, NEUROMESH/RAG/Dream, Guardian and adaptive services without duplicating them. Require actual ordinary-PC-task acceptance independently of migration acceptance, with equivalent before/after task outcomes, tokens, latency, resource and recovery measurements across supported model profiles. No hardcoded monolithic context, no unauthorized cloud/private-data disclosure, no generated command execution outside authorized typed tools. See AGENTS.md, MASTER_ROADMAP shared-autonomy section and AAI-22. This is an owner-approved architecture direction, not implementation or new readiness credit. The latest engineering estimate remains 67/100, 33 remaining; prior Qwen specialization 0a1767d passed all three observed CI workflows (50653608802, 50653608803, 50653608813), but real Qwen and overnight acceptance remain unverified.

<a id="blackchpok-section-002"></a>

## Actual implementation and acceptance sequence

1. Existing native pinned inventory, draft store, local llama-server, Guardian metadata compiler, repeated repair, shared knowledge, independent approved public-source cloud lane and migration panel remain in use.
2. Explicit run_rust_migration.bat --native builds the native supervisor and IDE without invoking the legacy Python launcher. Existing legacy entry points remain available. Continuous repair retries exact pure-local inference intents only if no draft/evidence exists; partial bytes and uncertain compiler effects remain fenced. No deletion or automatic unsafe replay.
3. Local --migration-export <repository> <full SHA> <private profile> <compiler image sha256:...> <new export name> produces an inert private handoff directory under the pinned run. Exact source identity, verified compiled draft/repair, SHA-256 receipt and inventory; handoff.tsv is written last. No automatic upload, no acceptance claim. Review for confidential content before explicitly sharing. An incomplete export is not consumable.
4. Next: integrate export into existing native panel, owned local model launch and verified Guardian preflight, resource-aware sleep prevention, automatic transient model reconnect with cancellable backoff, durable recovery of safe partial stages, per-file failure isolation, semantic chunk/dependency planning, differential behavior tests and verified candidate integration. Reuse existing modules and UI; no arbitrary retries of uncertain external effects or disabling security.
5. Real Qwen/Docker end-to-end run and overnight fault soak on target PC are acceptance gates. Cloud providers remain independent and limited to approved exact public fragments; do not share local private context. Full parity and integration precede accepted migration credit or publication.

Existing coverage at checkpoint: 21/369 partial candidates (5.69%), 0 accepted. New supervisor infrastructure is not a migrated Python file. No numerical readiness estimate is a substitute for acceptance. No user PC launch required yet.

<a id="blackchpok-section-003"></a>

## Second local reliability slice

Continuous mode checks the existing approved Guardian Docker environment before model inference; retries only transient loopback unavailability with cancellable exponential backoff (1–30 s, no retry count ceiling), revalidating exact model identity on reconnect. HTTP authorization failures stop rather than retry. Compiler uncertainty is never automatically replayed. Windows requests temporary system-idle sleep inhibition via [SetThreadExecutionState](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-setthreadexecutionstate) only while continuous work is active; monitor sleep and explicit user sleep are unaffected. Other OS power inhibition remains unknown. Continuous exit attempts a private local handoff even after cancellation/adapter failure; UI shows latest round metadata count and allows explicit path copy. No live model or Docker test yet. Automatic model process ownership, semantic equivalence and full unattended fault recovery still pending.

<a id="blackchpok-section-004"></a>

## Third reliability slice — durable generation checkpoint

Persist a separate immutable generation proof for each new repair (source/attempt/compiler identity, SHA-256, length and generation token counts) before dispatching metadata compilation. Continuous mode resumes exact completed repair bytes after a stop/restart without paying for another model call; incomplete, modified or legacy unproven repair bytes remain held. The existing Guardian compiler environment and uncertain-container fence still govern any actual compilation; no unsafe replay, source overwrite, execution or acceptance credit. Added tests for cancellation after repair persistence, reopened store recovery without inference, and partial/modified evidence. CI and real Qwen/Docker testing pending.

<a id="blackchpok-section-005"></a>

## Handoff verification

Each completed local export is now read back and checked against the exact source inventory, compiler image, sorted unique indices, expected fixed filenames, SHA-256 and metadata receipts, manifest count and directory membership. The read-only `--migration-verify-handoff <trusted repository> <full commit SHA> <handoff directory> <expected compiler image>` repeats these checks independently on a transferred folder; unexpected files, incomplete manifests, mismatched revision or modified Rust bytes are refused. This is integrity checking, not authenticated provenance, actual compiler replay, functional parity or permission to publish. Explicit user review for confidential content is still required before sharing. Regression fixtures cover unexpected entries, count mismatch, changed code and revision mismatch. No automatic upload or product writes.

<a id="blackchpok-section-006"></a>

## Conservative context-overflow fallback

On actual local ContextFull/Truncated, try a dependency-free lexical partition of modules consisting solely of top-level synchronous functions, comments and blank lines; preserve exact byte ranges/order. Reject decorators, imports/module globals, multiline syntax, tabs/continuations and ambiguous boundaries instead of pretending to parse all Python. Each part uses the existing local model and measured context; durable versioned source-plan and part SHA-256 records resume completed pieces without another generation. Assemble only all verified pieces and send the whole result to the existing Guardian metadata compiler within its existing 64 KiB limit. Partial/corrupt part evidence holds that file, not unrelated jobs. No execution, functional parity, source replacement or cloud disclosure. General AST/dependency/type-aware splitting, large single functions, class-heavy modules and semantic differential tests remain open. CI pending.

<a id="blackchpok-section-007"></a>

## Per-file evidence isolation and salvage

InvalidData from per-file retained evidence reads now holds that file and emits EvidenceHeld while other files proceed; storage permissions, I/O, uncertain compiler/container and model identity errors still stop the relevant run. Handoff exports skip invalid per-file compiler evidence, report the excluded count separately and verify the complete remaining folder; neither overwritten evidence nor skipped work is counted as accepted. Existing bilingual migration panel adds saved-part and invalid-evidence event counters and the handoff exclusion count without changing layout/design. A synthetic regression corrupts one compiler receipt, completes another file, and independently validates the salvaged handoff. CI pending.

<a id="blackchpok-section-008"></a>

## Exact Point Edit repair — owner requirement

Use existing native Point Edit exact matching and byte-preserving apply for compiler-failed local migration candidates (continuous and explicit repair). Local model returns only a JSON base SHA-256 and disjoint unique old/new edits. Reject stale, ambiguous, overlapping, no-op and whole-file replacement proposals. Save the resulting inert candidate using existing immutable repair evidence, and recompile it through Guardian; no model-authored commands, writes to the product, or acceptance credit. Cloud agents must use the same exact-edit boundary for approved public work; never upload private local drafts, diagnostics or source. Cloud targeted work and automatic semantic equivalence remain pending. CI pending. Report supervisor estimated readiness and remaining percentage separately from migration coverage every pass.

<a id="blackchpok-section-009"></a>

### Public cloud Point Edit translation

The existing approved-route public-source lane now requests exact old/new edits against the published Python source SHA-256. It applies the native Point Edit engine locally, refusing stale/ambiguous/overlapping edits and invalid responses, and saves inert Rust alternatives for the existing Guardian compile action. Initial translation may replace an entire small public module; local Rust repair may not. Existing completed cloud drafts remain readable and no old request is redispatched. No local draft, private code or compiler diagnostic is sent to a cloud provider. Automatic cloud repair/review of unpublished candidate bytes is not authorized; local repair and semantic parity of cloud alternatives remain separate pending work. CI pending.


<a id="blackchpok-section-010"></a>

## Local repair of cloud candidates

New explicit `--public-local-repair <repository> <SHA> <profile> <loopback port> <exact model ID> <output tokens>` and additive EN/UA migration panel action. It verifies the existing exact-public source and cloud draft receipt, compiles using Guardian, then uses the local model's existing digest-bound Point Edit repair until metadata compilation succeeds, a duplicate output is found, a non-retryable error/stop occurs or policy refuses. Each alternative is an immutable generated record and separate compiler receipt anchored to the exact preceding failed draft, source blob, route identity and image. Reopen and reuse complete stages; no new cloud request and no sending unpublished Rust drafts to external APIs. The original cloud result remains unchanged. Local lane shares the existing compiler writer lease. Synthetic regression covers two successive repairs and zero extra model/compiler calls on restart. Separate mode for now; no behavioral parity, automatic integration, cloud repair export or real overnight acceptance. CI pending.


<a id="blackchpok-section-011"></a>

## Pre-overnight real-file trial

New `--migration-live-test <repository> <full SHA> <private profile> <loopback port> <exact model ID> <output tokens> <trusted curl> <approved routes.tsv> <refresh seconds>` and additive bilingual panel action. Two actual product files: context_policy.py and durable_io.py, exact pinned and publicly admitted bytes only. Fresh local and cloud candidate namespace, existing local model and Guardian metadata compiler, shared original provider permissions, quota history and compiler lease. No cached candidate can count as fresh. Require metadata compilation for both files in each lane and fresh responses; preserve failures and report actual counts, elapsed time, revision and image. Both UI lanes exclusive during trial. No generated code execution, semantic parity or overnight approval: a successful metadata trial is only the first real-device acceptance gate. Physical owner-device trial and differential tests remain necessary. CI pending.


<a id="blackchpok-section-012"></a>

## Bounded behavior screen for the real-file trial

The exact published context_policy.py blob (785fac8…) has a reviewed normalized Rust const-function contract. Local and public cloud prompts request this interface only for those exact source bytes. The existing isolated metadata compiler evaluates 768 compile-time cases over modes, intents, boundary step counts and flags, without linking or executing candidate binaries. Original compiled candidates remain immutable; separate probe receipts bind the original candidate hash, exact source blob, probe hash, compiler image and outcome. Both lanes must pass the screen in addition to their fresh metadata trial. It covers the normalized policy contract only, not arbitrary Python types, dynamic native fallback, durable_io filesystem behavior, integration or overnight approval. A candidate could implement a separate shim; independent full behavior acceptance remains necessary. No Guardian image changes. Fixed E0308 in report string sanitization. CI pending.


<a id="blackchpok-section-013"></a>

## Owner hardware profile and fallback policy

Initial target: RTX 3060 12 GiB, Ryzen 5 3600 (6c/12t, AVX2), 64 GiB RAM, Windows 11, 1 TB M.2 SSD, Qwen2.5-Coder-14B Q4_K_M. This is an owner target, not runtime-detected capacity or guaranteed throughput. Reuse Adaptive AI Engine's measured context/KV/placement/quality profiles; one resident GPU model and one inference slot first, overlapping a separate CPU Docker metadata compiler and existing independent provider lanes. Do not multiply GPU processes or compiler containers without measured capacity, throughput, thermal/stability and security evidence. Keep GPU inference priority; no arbitrary cloud worker cap beyond admitted provider quotas and real resources.

New continuous original-draft stage uses a scoped producer/consumer with only inventory indices in RAM; private immutable draft receipts are the durable queue. Compile the previous complete draft while Qwen generates the next. If Guardian is unavailable at startup or fails, retain/generate other originals; retry only through approved compiler and existing fence after staging, never clear uncertain state or run on host. Then repair only verified staged originals, preserving exact failures and old code. Explicit single-pass behavior unchanged. Tests cover concurrent overlap and compiler outage/reopen without regenerating originals. This is not yet a fully independent repair scheduler; repairs remain sequential and initial model connection still gates local staging. Existing cloud lanes can operate separately.

Fallbacks to implement/measure before physical overnight approval: backend process ownership/restart on observed stall; smaller context/chunk planning on truncation or VRAM exhaustion; CPU offload only if measured and authorized; provider rate-limit/backoff and local-only fallback, no private disclosure; skip duplicate/invalid repair and defer blocked dependencies; bounded disk usage/free-space monitoring, durable checkpoints and power-loss rehearsal; compiler retry only after preflight and verified absence of uncertain effects; contract-specific parity queue, no success from metadata alone. Stop admission on storage corruption, wrong model/image, missing authorization or actual resource exhaustion. No fixed duration or arbitrary total retry cap; no uncontrolled busy loops. Test on actual owner PC before recommending 24/7. CI pending.

<a id="blackchpok-section-014"></a>

## Independent reconnect and retained backlog

Continuous mode pins the approved image before starting, queues all already verified originals before the first new inference, and connects to the local model lazily. The dedicated compiler consumer reconnects on transient Preflight/Transport with cancellable 1–30 s backoff while generation continues; the same reconnect adapter serves subsequent repairs. It never replays uncertainty or invalid evidence, never clears fences, and refuses changed image or approval. The final local handoff uses the pinned approved image even if Docker was initially unavailable. Explicit one-pass behavior remains strict. Regression verifies a saved later file compiles even if the first new inference fails. One GPU inference slot and one isolated compiler remain the measured starting configuration; the repair stage still sequential. CI and physical tests pending.

<a id="blackchpok-section-015"></a>

## Staging disk reserve (Windows owner target)

Continuous local generation and compiler dispatch consult the existing fixed-drive capacity observer using the actual canonical staging profile drive (including verbatim disk paths). A known free-space shortage pauses new model/compiler work with cancellable 30-second rechecks and explicit status, without deleting drafts or stopping unrelated cloud quotas/permissions. Default safety reserve 1 GiB, configurable positive `BLACKCHPOK_MIGRATION_DISK_RESERVE_MIB`; it is not a task-count or duration limit. Unknown storage is logged as unknown and not treated as measured free space; Linux/macOS, UNC, Docker VM storage and space changes during an in-flight operation are not covered by this guard. Actual I/O errors retain existing fail-closed behavior. CI and physical validation pending.

<a id="blackchpok-section-016"></a>

## Adaptive RAM admission / host responsiveness

The continuous local supervisor now samples existing native HostMemory telemetry on an independent one-second worker. Both local inference admission (including reconnect retries) and Guardian dispatch share a hysteretic RAM pressure gate, in addition to the staging disk gate. On 64 GiB physical RAM, hold below 4 GiB available and resume at 6 GiB; smaller hosts scale with capacity. Unknown readings cannot clear an existing hold. No destructive eviction, OS-wide process killing, clock/voltage changes or extra model instances. Cancellation remains responsive while waiting. Tests cover hysteresis and smaller hosts. This is real-time *new-work admission*, not live VRAM/temperature/power or CPU quota control, not cancellation of active inference, not a guarantee against OS/driver/hardware freezes. Existing Guardian resource bounds unchanged; cloud lane unaffected. Further work: owned runtime watchdog and validated live CPU/GPU telemetry and adaptive profile changes between requests, then physical load/fault soak. CI pending.

<a id="blackchpok-section-017"></a>

## Live CPU contention feedback

Native Windows GetSystemTimes and Linux /proc/stat counter deltas measure aggregate CPU utilization (unknown on unsupported or invalid samples). Three consecutive samples >=95% enable up to one second of cancellable pacing before each new Guardian compiler request; three <=80% release pacing, and unknown readings cannot clear the active state. This preserves GPU-model priority and avoids waiting indefinitely for idle CPU. No change to existing Guardian quota, image, memory, security or timeout bounds, no system clock/voltage changes and no extra GPU instances. The bilingual panel displays actual sampled CPU percent and pacing state. Tests cover counter resets, guest accounting, invalid input and hysteresis. These thresholds are initial unbenchmarked engineering defaults, not a measured optimal policy. This is dispatch pacing, not in-flight CPU quota adjustment, GPU thermal/VRAM feedback or protection against OS hard locks. CI and physical benchmarking remain necessary.

<a id="blackchpok-section-018"></a>

## Isolate incomplete compiler jobs

Once an actual container dispatch has failed to return a valid transport result, but its removal and durable fence clearance are independently confirmed, classify transport failure as CandidateIncomplete rather than daemon-wide retry. Hold that file (including cloud alternatives and repair drafts), keep other files moving, and retain no false compiler receipt. A later sweep may retry the exact preserved draft. Preflight transport failure still reconnects; uncertain cleanup, changed approval/image and invalid compiler receipt still fail closed. This prevents one repeatedly timing-out or resource-failing candidate from monopolizing the compiler reconnect loop. Added regression tests for next-file progress, missing receipt and preservation of critical error classes. CI pending.

<a id="blackchpok-section-019"></a>

## NVIDIA thermal admission

Independent read-only installed system nvidia-smi query (temperature.gpu, memory.free, utilization.gpu; https://docs.nvidia.com/deploy/nvidia-smi/). Pause new local inference at 82 C, resume after three consecutive readings <=75 C, retain hot hold when sensors disappear. Conservative starting policy, not vendor limits; no changes to voltage, clocks or power. CPU compiler remains independent. Unknown data stays unknown. Active external model requests are not forcibly interrupted. No CPU thermal sensor yet. Physical validation and CI pending.

<a id="blackchpok-section-020"></a>

## Two-role code-driven simulation (not physical acceptance)

Cloud role: exact published context_policy.py and durable_io.py bytes, real manifest, real request builder/Point Edit parser and provider queue, synthetic OpenAI-style transport. First response deliberately malformed, second normalized policy answer. The old worker stopped scheduling that model after any rejected answer. A new explicit RejectedCompleted result requeues only the model's next distinct source after a completed invalid reply, keeping the prior immutable intent; no repeat of uncertain transport, no false PublicSaved, no quota or permission bypass. Regression asserts two calls, one rejected and one saved, no replay. Local loopback protocol fixture now uses real context_policy.py with the exact contract prompt, but fixture tokens and reply remain synthetic. Neither test is real Qwen, live provider or semantic acceptance. CI pending.

Remaining observed bottlenecks: cloud source <=3600 bytes and response <=12000 bytes, strict model ID/JSON/end marker, pending intent after invalid response (same-file retry needs distinct safe retry lineage), cloud watch_public is once per invocation, local/cloud live trial runs sequentially, invalid local response holds a file, class/import-heavy source cannot use simple function split, metadata compiler discards harness locations/suggestions and supplies only codes, standalone dependency-free rustc -F unsafe_code cannot verify Windows durable_io semantics via existing trusted native_durable primitives or project imports, context contract covers normalized values only. Real trial cloud compilation does not yet invoke local cloud repair. Integration requires reviewed project dependency context and isolated cross-platform behavioral tests; never relax Guardian or claim a successful metadata stub is migrated. No host execution of generated files.

<a id="blackchpok-section-021"></a>

## Local Point Edit corrective rehearsal

Role walkthrough: a completed local model answer can fail the exact-patch parser even though its transport and token checks passed. Previously this immediately held the repair. The existing local client now requests one corrective JSON response with the same digest-bound draft and explicit unique/disjoint edit constraints, without feeding rejected text back. A valid first answer costs one request; two invalid answers return InvalidResponse. Transport, identity, truncation, context and cancellation errors are not replayed by this helper. Successful retry aggregates both completed requests' token counts in the durable completion; live latest-request metrics remain per-request. No new code file, permission change, cloud disclosure or change to Guardian. Added deterministic role regression to the existing native client tests. CI and real Qwen/Guardian acceptance pending; no performance gain measured. PR template and existing test-suite guide now explicitly request role rehearsal evidence across the project.

<a id="blackchpok-section-022"></a>

## Typed Guardian coordinates and scoped existing-interface advice

Role rehearsal found that the approved metadata harness already emits primary locations, but the Rust host discarded them. Native receipts now retain at most 16 canonical typed code/line/column locations on failed results, bind them to the existing candidate digest and image, preserve exact v1 encoding for empty locations and read old v1 receipts. v2 adds a canonical location line only when present. Invalid, duplicate, out-of-range or non-failure locations are refused; raw messages, paths and machine suggestions remain excluded. Local Point Edit prompt receives 1-based locations as hints, not authority to edit. Existing exact preimage validation and Guardian recompilation remain mandatory. No new Guardian image or host execution.

Local source-specific curated interface advice now names actual native_durable and context_policy interfaces and the limits of the standalone dependency-free compiler. It explicitly identifies the missing general no-replace publish_staged equivalent instead of encouraging a fake success. Only local migration/repair prompts receive this map; public cloud prompt remains unchanged. This is a two-module reviewed map, not an automatic full-project index or dependency-aware compilation. Three new deterministic tests cover retained typed locations, prompt binding and local-only interface advice; prior receipt fixture constructors updated without changing fixture meaning. CI and real device validation pending; no measured speedup, no semantic acceptance. Older binaries cannot read new v2 receipts; retain old profile backups and use the updated reader when opening such evidence. No release or migration credit.

<a id="blackchpok-section-023"></a>

## Machine-applicable Guardian suggestions as local repair evidence

Role rehearsal: the pinned harness already provides bounded alternative byte-edit groups, but the native host retained only codes/locations. Retain valid groups in canonical v3 receipts, still read and reproduce v1/v2 exactly. Validate UTF-8 and CRLF boundaries via existing Point Edit, bounded sizes, no overlap/shared starts, no-op/full-source replacements or duplicate groups; invalid optional advice is discarded rather than losing valid compiler result. The local model sees quoted exact old/new text as alternative untrusted hints. It must still return digest-bound unique Point Edit JSON; no automatic application of raw compiler suggestions, no product changes or generated-code execution. The same isolated compiler must recheck the candidate. Cloud prompts unchanged; no private diagnostics sent externally. Added two regression tests in existing modules. CI/actual model acceptance pending, no measured performance gain. Old binaries cannot read v3 evidence. No new image or dependencies.

<a id="blackchpok-section-024"></a>

### Bound optional suggestion context before local inference

Retain full validated suggestion receipts but do not repeat source preimages over 128 bytes in local prompt hints; omit whole alternative groups when the total rendered hints would exceed 2048 bytes. The complete original draft and its digest remain in the prompt. The actual local tokenizer determines output room: if optional suggestions reduce the requested budget, try a compact prompt without those suggestions before generating any tokens, and select it only if it improves the measured available output room. No duplicate inference or change to exact Point Edit requirements, no cloud disclosure. Two new unit regressions for hint size and room selection; real Qwen throughput and end-to-end CI remain unverified.

<a id="blackchpok-section-025"></a>

## Optional online public reference refresh (local and admitted cloud)

Existing native curl HTTPS transport reused for fixed official rust-lang/rust main error-code Markdown GETs: E0308, E0382, E0597, E0432, E0277, E0502, E0599. All seven upstream paths checked against the official GitHub repository before implementation. Explicit EN/UA Migration panel toggle and trusted curl, or BLACKCHPOK_MIGRATION_ONLINE_KNOWLEDGE=1 with the existing BLACKCHPOK_MIGRATION_CURL for local modes. CLI --knowledge-refresh <trusted absolute curl> audits retrieval without inference. Continuous local work starts independently with static knowledge; worker refreshes hourly, retains successful last-good excerpts in RAM for at most 24h, does not persist external content. Cloud public pass and knowledge exercise prime their own process cache before dispatch; separate processes fetch independently. No general arbitrary web search yet; network calls are fixed public URLs only, no source-derived requests, credentials, redirects, private data or external execution. No cloud admission change; health probes remain unchanged. HTTP authorization/quota fences further requests in that cycle. Each bounded first explanatory paragraph is attributed to URL, SHA-256 and fetch time; rank by typed errors and source relevance, include at most two as quoted untrusted user-context references. Rust 1.85.1 and Guardian remain authoritative; newer upstream docs are not compatibility proof. Local tokenizer may omit references if they would reduce output room. Cloud uses only public source and public reference data; no local diagnostics exported. Existing static knowledge remains available when offline or retrieval fails. UI displays fresh/available counts; no claim of training, persistent NEUROMESH integration, provider reply, or actual PC network operation. Two existing test modules extended for expiry/relevance/privacy and UI counters. CI pending. DNS retains existing blocking resolver limitation, scope exit may wait for a currently running bounded curl request; one-shot cloud priming can delay first dispatch. No new files or dependencies.

<a id="blackchpok-section-026"></a>

## Owner-requested readiness recalibration — 2026-12-20

Assessment base: 66a5b07c3fa36eac5b10850d52f2e6fb3769f93e. Replace the earlier informal 94% estimate with a transparent weighted engineering estimate of 67/100 (33 remaining). This is a scope-and-evidence review, not a measured completion probability, not an acceptance gate, and not a count of commits or tests. The weights and partial scores are an engineering choice, not an owner-approved immutable contract. Reassess against current evidence; do not award points for documentation alone or increase a score merely because CI ran.

| Capability | Earned | Weight | Principal remaining evidence or implementation |
| --- | ---: | ---: | --- |
| Pinned source inventory and task queue | 8 | 8 | Core implementation and scheduling fixtures; integration covered separately |
| Local inference and recovery | 9 | 13 | Owned backend lifecycle, active stall recovery, real Qwen execution |
| Durable staging and recovery | 9 | 10 | Fault/power-loss and ambiguous-effect recovery validation |
| Guardian isolated compiler | 9 | 12 | Real approved Docker run, project dependency context, cross-platform verification |
| Point Edit and iterative repair | 10 | 12 | Robust convergence with real model, hard failed/large candidate recovery |
| Semantic splitting and dependency planning | 4 | 8 | Classes, imports, large individual functions and project dependency graph |
| Cloud Discovery and subagents | 6 | 9 | Autonomous discovery/admission within provider terms, sustained independent dispatch and live responses |
| Shared knowledge, RAG and online freshness | 4 | 7 | Persistent reviewed knowledge, generalized retrieval/search, real reference and model use |
| Resource admission | 6 | 8 | Actual target-device load, CPU thermal/VRAM behavior, adaptive backend and profile validation |
| Semantic equivalence | 2 | 8 | Pinned normalized context contract only; independent behavioral differential suite and integration checks across source modules |
| Real overnight trial and fault soak | 0 | 5 | Actual target-device end-to-end trial, restart/failure scenarios and overnight acceptance |
| Total | 67 | 100 | 33 points remaining |

Exact prior code b2c69db28093d4f965e5390da9a11f85085fbac5: all three observed workflows completed successfully (50652173697, 50652173706, 50652173793). Exact current online-reference candidate 66a5b07c3fa36eac5b10850d52f2e6fb3769f93e: workflows 50652855569, 50652855524, 50652855527 in progress at assessment; no passed result claimed. Earlier native-menu failure at 00a704b is retained in history, not counted as a pass; later b2c69db workflows succeeded. The online code is provisional until exact-code CI and live execution. No local target-device Qwen/Docker or overnight run observed in this session. Fixed inventory remains 369 Python paths, 21 partial candidates (5.69%), zero accepted source replacements and zero published puzzle credit at canonical checkpoint. This assessment does not supersede project_state.json or authorize a release/main merge. The numeric score cannot waive any remaining mandatory gate. Report implementation score, remaining score and real acceptance separately in subsequent development reports.

<a id="blackchpok-section-027"></a>

## Owner model correction and Qwen2.5-14B-Instruct-Q4_K_M specialization

Owner identifies the general Qwen2.5-14B-Instruct-Q4_K_M, not Coder. The official GGUF card (https://huggingface.co/Qwen/Qwen2.5-14B-Instruct-GGUF) specifies 32768 context and 8192 generation tokens, not the actual runtime allocation. Preserve exact advertised model ID and measured token budget; no model switch, download, quantization or weights changes. Add scoped compact semantic checklists to local translation/repair for the exact advertised basename (including .gguf); aliases and unrelated models remain generic. On an already required corrective Point Edit request, optional BLACKCHPOK_MIGRATION_POINT_GRAMMAR=1 sends a fixed GBNF grammar to a compatible llama-server /completion endpoint (https://github.com/ggml-org/llama.cpp/blob/master/grammars/README.md). Default disabled until backend support is verified. The grammar constrains JSON shape only; the existing digest, exact preimage, overlap, UTF-8 and compiler checks remain mandatory. No extra inference requests or replay on transport failure. Add a separate --migration-model-quality <loopback port> <exact model id> --dedicated-synthetic-server using existing exclusive synthetic probe and ten Python/Rust semantic multiple-choice questions, with actual pass count. Existing 3-case Adaptive profile gate unchanged. New regression checks scoped model recognition, grammar JSON body, and probe separation; no real GGUF or GBNF execution verified. This is prompt engineering and a reasoning smoke suite, not fine tuning or proof of migration. The 67/100 estimate remains unchanged until exact CI and stronger acceptance evidence. Prior online knowledge commit 66a5b07 all three CI passed at review. No new dependencies, files or UI changes. Actual model inference, grammar support and throughput need owner-device evaluation at the agreed later acceptance stage.

<a id="blackchpok-section-028"></a>

## Shared model knowledge baseline — owner clarification

Moved the ten public Python/Rust semantic questions into one versioned shared suite migration-reasoning-v2. Local explicit dedicated-server probe and cloud --knowledge-once now use the same fixed system and user prompt, one compact ten-letter response and one independently evaluated scoring contract; no coaching cards, online excerpts, private source or answer key in baseline. Local retains exact model, actual tokenizer, exclusive slot, truncation and response budget checks; cloud retains exact identity, finished response, no calls, existing provider quotas and health probe separation. Valid partial cloud answers emit per-model KnowledgeScore, not a verified all-correct exercise; malformed/transport failures remain distinct from scores. Existing three-case adaptive performance gate is unchanged. Existing cloud history counters remain cycle-level; persistent per-model profiles and general-agent domain/augmented task comparisons are future work. Different backend sampling/templates are not controlled equivalence. No live model benchmark or migration acceptance; CI pending. No new files or dependencies. 

See the binding duplicate in [ADAPTIVE_AI_ENGINE.md — Upstream reference starting points (verify exact pinned versions and licenses before adoption)](ADAPTIVE_AI_ENGINE.md#upstream-reference-starting-points-verify-exact-pinned-versions-and-licenses-before-adoption). [Exact original paragraph](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/ADAPTIVE_AI_ENGINE.md#L180).

<a id="blackchpok-section-029"></a>

## Per-model advisory knowledge profiles and task-scoped retrieval

Role review: the shared suite returned only a total, so a wrong Unicode, ownership or numeric answer could not influence later context. Preserve the ten-bit missed-topic mask and independently derive the score and topic labels. Use the same versioned score contract for local and admitted cloud models; no model name/size determines ability. Explicit local --migration-model-quality accepts an optional existing private profile path; cloud --knowledge-once saves valid complete-format scores, including partial scores, under the existing private profile. Cache records are lane-separated and SHA-256-bound to suite version and exact advertised identity (local port/model/runtime window; cloud endpoint/model). This is an advisory identity, not weights/backend authenticity. Read only canonical bounded records, expire after 24 hours, reject future timestamps, changed identity, corrupt or uncertain staged evidence. Existing durable lease, staging, sync and atomic publication reused. No answers, private prompts, credentials, raw model identity or IP in the profile payload; no new authority. Local pass/repair/pipeline and local repair of cloud drafts load relevant profile; public cloud task builder loads only that cloud model's public quiz score. Missed topics prioritize already-relevant static cards within the existing four-card budget, below actual compiler error relevance; never add unrelated cards or remove CORE on quiz success. Missing/expired/corrupt profiles fall back to existing retrieval. No live scores, actual quality gain, weight training or broad daily-PC-task assessment claimed. Existing UI log receives score/topic events; dedicated local test remains explicit CLI, not auto-run on a busy server. Unit fixtures check ranking, identity, expiry and corruption; CI pending. Persistent profiles are last valid advisory score, not full longitudinal history; backend aliases can change weights behind the same identity. No additional runtime dependency or source file.

Follow-up score-store regression exercises actual temporary-directory save/reopen, per-lane isolation, replacement and interrupted stage hold with last-known-good bytes unchanged. Score validation uses checked arithmetic. Previous universal baseline commit 788350a completed all three CI successfully; current profile implementation and new test still require exact-revision CI.

<a id="blackchpok-section-030"></a>

## Bundled public product knowledge and durable individual memory

Owner requires a GitHub-versioned offline knowledge pack shipped with the program, plus private model-specific durable observations. Extend the existing compiled Rust migration handbook (no extra download or dependency) with 11 source-attributed local-agent tool references grounded in native_agent, Guardian, queue, Point Edit, RAG and Supervisor contracts. The existing AgentModel selects at most one relevant card by latest typed event or explicit goal and attaches it only when actual tokenization preserves the existing 1024-token response-room target; no new permissions, direct RAG action, shell or network access. --product-knowledge prints the bundled handbook; ordinary agent keeps exact prepared tokens and existing action parser. This is an initial static reviewed pack, not a full product catalog or a persistent NEUROMESH index. Cloud translation does not receive the product pack.

Extend private advisory knowledge record to canonical BC-KNOWLEDGE-2: lifetime sample count and correct/incorrect observations per ten existing baseline topics, last observation and identity/version/digest. Read v1 as one historic sample even after expiry; update atomically through the existing writer lease, staging and sync path. Keep history after 24h; only the fresh last score influences current card ranking. CLI --model-knowledge-history inspects actual accumulated counts without running models. Old binaries cannot read v2; retain backups. No actual model score is bundled or fabricated; no private history upload. Identity remains advertised endpoint/model/context rather than cryptographic weights proof; observations are aggregate counts, not a full timestamped trajectory or actual task-performance evidence. Added regressions for legacy retention, per-topic counts, typed tool advice and privacy. Exact-revision CI and physical acceptance pending. Readiness estimate remains 67/100 until stronger evidence. 

See the binding duplicate in [ADAPTIVE_AI_ENGINE.md — Upstream reference starting points (verify exact pinned versions and licenses before adoption)](ADAPTIVE_AI_ENGINE.md#upstream-reference-starting-points-verify-exact-pinned-versions-and-licenses-before-adoption). [Exact original paragraph](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/ADAPTIVE_AI_ENGINE.md#L183).

<a id="blackchpok-section-031"></a>

## English technical pack, selected reply language and measured optional-context admission

Review at 7fb6e9d: all three CI succeeded (50656239295, 50656239342, 50656239304). Native Model Hub chat currently starts a private loopback llama-server with a temporary port-derived alias; it cannot safely use that alias as stable long-term model identity. Do not attach another model's history or automatically test at load. Existing native chat now passes selected EN/UA locale per message to the local client; old direct APIs retain MatchUser behavior, agent adapter has a typed optional presentation preference for final text only. Exact user text/history, machine-readable actions and code remain unchanged; plain chat gains no tool access. Curated product advice stays local and English; new shared context_policy optional_knowledge_fits admits only a measured delta <= min(128, window/32) with full requested response room in both baseline and enriched prompts. Ordinary agent uses it for one optional product card, keeping existing preimage/observations and schema. This conservative cap is a policy choice for optional product hints only, not a hard limit on required task context or migration cards. No automatic inference or remote translation introduced. Actual response language depends on model capability; no language classifier, enforced translation or actual GGUF run yet. Stable artifact/backend identity and complete Model Hub profile binding are pending, as is universal dynamic tool-schema retrieval; no new dependencies or UI redesign. Regression tests for token admission and locale serialization added; exact CI pending. Readiness unchanged at 67/100. 

See the binding duplicate in [ADAPTIVE_AI_ENGINE.md — Upstream reference starting points (verify exact pinned versions and licenses before adoption)](ADAPTIVE_AI_ENGINE.md#upstream-reference-starting-points-verify-exact-pinned-versions-and-licenses-before-adoption). [Exact original paragraph](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/ADAPTIVE_AI_ENGINE.md#L186).

<a id="blackchpok-section-032"></a>

## Lazy knowledge admission in the active Supervisor — owner clarification

Knowledge is stored outside each request; do not load the handbook merely because a model exists. Local translation and repair now use a compact invariant floor plus exact applicable source contract and reviewed project interface, not the full CORE, four-card stack or automatic Qwen checklist. Retrieve zero or one relevant card, rank by verified compiler codes and observed weakness, suppress redundant cards for exact source contracts. Local repair prefers one candidate-bound suggestion payload, otherwise one relevant card, otherwise a diagnostic-scoped upstream reference. Corrective JSON retry uses only the required evidence and output-format correction. Measure the complete baseline and at most one enriched prompt using the actual tokenizer; optional delta must fit the existing min(128,window/32) policy and preserve the requested output budget. If optional context does not fit, keep the exact baseline; no extra model generation. Required source, draft, digest, locations, contract and policy are never truncated. Cloud public translation uses the same invariant floor and at most one relevant static English card; no speculative web excerpts. Cloud tokenization is unavailable; this is a structural reduction, not a measured token guarantee. All stored knowledge and existing curated retrieval APIs remain available. The conservative optional cap can omit useful large suggestions; actual convergence and token/latency gains require real-model comparisons. New tests cover focused selection, no relevant reference, pinned contract, compiler relevance and measured admission. No new dependencies or files; no general agent feature expansion. Current readiness estimate 67/100, 33 remaining; no migration acceptance credit.


<a id="blackchpok-section-033"></a>

### Restricted bundled CORE KNOWLEDGE — owner clarification 2026-12-20

See the binding duplicate in [ADAPTIVE_AI_ENGINE.md — Restricted bundled CORE KNOWLEDGE — owner clarification 2026-12-20](ADAPTIVE_AI_ENGINE.md#restricted-bundled-core-knowledge--owner-clarification-2026-12-20). [Exact original paragraph](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/ADAPTIVE_AI_ENGINE.md#L191).

- See the binding duplicate in [ADAPTIVE_AI_ENGINE.md — Restricted bundled CORE KNOWLEDGE — owner clarification 2026-12-20](ADAPTIVE_AI_ENGINE.md#restricted-bundled-core-knowledge--owner-clarification-2026-12-20). [Exact original paragraph](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/ADAPTIVE_AI_ENGINE.md#L193).
- See the binding duplicate in [ADAPTIVE_AI_ENGINE.md — Restricted bundled CORE KNOWLEDGE — owner clarification 2026-12-20](ADAPTIVE_AI_ENGINE.md#restricted-bundled-core-knowledge--owner-clarification-2026-12-20). [Exact original paragraph](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/ADAPTIVE_AI_ENGINE.md#L194).
- See the binding duplicate in [ADAPTIVE_AI_ENGINE.md — Restricted bundled CORE KNOWLEDGE — owner clarification 2026-12-20](ADAPTIVE_AI_ENGINE.md#restricted-bundled-core-knowledge--owner-clarification-2026-12-20). [Exact original paragraph](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/ADAPTIVE_AI_ENGINE.md#L195).
- See the binding duplicate in [ADAPTIVE_AI_ENGINE.md — Restricted bundled CORE KNOWLEDGE — owner clarification 2026-12-20](ADAPTIVE_AI_ENGINE.md#restricted-bundled-core-knowledge--owner-clarification-2026-12-20). [Exact original paragraph](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/ADAPTIVE_AI_ENGINE.md#L196).
- See the binding duplicate in [ADAPTIVE_AI_ENGINE.md — Restricted bundled CORE KNOWLEDGE — owner clarification 2026-12-20](ADAPTIVE_AI_ENGINE.md#restricted-bundled-core-knowledge--owner-clarification-2026-12-20). [Exact original paragraph](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/ADAPTIVE_AI_ENGINE.md#L197).

Implementation review at 8ed431c: root Cargo.toml has no dependencies; existing Python knowledge_pack.py, portable_key_vault.py and encrypted_owner_storage.py are reference mechanisms, not an accepted native encrypted knowledge-pack implementation. No key provisioning, encrypted artifact, private authoring source or approved native crypto dependency was established in this pass. Existing development cards remain readable in Git history and the current handbook command. Do not present these as encrypted. Supervisor engineering readiness remains 67/100 (33 remaining); no runtime change, release or MAIN update.


<a id="blackchpok-section-034"></a>

## Recover completed original generation and focused repair advice — 2026-12-20

Before writing the legacy draft/receipt pair, save immutable BC-ORIGINAL-GENERATED-1 with source identity, exact generated UTF-8 bytes, SHA-256 and actual token counts. Existing private lease, create-new writes and sync reused. Continuous producer backlog and repeated sweeps recover complete canonical records with an exact pre-existing draft or absent draft and no receipt. Torn/conflicting/legacy unproven evidence stays held. Distinct DraftRecovered event, not a new generation. Existing verified receipts remain compatible. Record duplicates generated text on disk; reserve still applies, partial draft/receipt or torn record requires review. Not protection against hostile same-user writers or semantic parity. No uploads or acceptance count. Added restart and conflict tests, producer no-inference and repeated recovery. Physical outage soak pending. Local repair selects one smallest complete machine suggestion group (rendered <=1024 bytes), rather than stacking alternatives. Actual tokenizer still enforces optional-context budget; no eligible group falls back to focused card. If measured group does not fit, use baseline. No suggestion auto-execution, extra inference or removal of required source/draft/receipt data. Legacy public prompt helper retained. UI display title adopts register N-012 BlackChpok Rust Migration prefix; unchanged Supervisor identity, egui ID, CLI, paths, settings and protocol. Estimate remains 67/100 pending CI and real-model/Guardian/semantic/recovery evidence; no accepted file or MAIN update.


<a id="blackchpok-section-035"></a>

### Shared native services and future self-development

The [native modular architecture](NATIVE_MODULAR_ARCHITECTURE.md) specifies the owner-proposed reuse and live replacement direction. Continue the active Supervisor using the existing edit, durable store, queue, resource, compiler, local model and knowledge contracts; do not fork these into a second agent/tool engine or divert the migration into a general updater rewrite. Existing candidate receipts are metadata evidence only, not executable deployment permissions. Module extraction must retain Rust 1.85.1 offline harness compatibility, existing CLI/profile formats, cancellation, isolation and recovery. A future in-IDE development workspace may reuse the Supervisor's staging and evidence mechanisms, but must independently verify executable build provenance, integration/behavior and deployment policy. No runtime hot swap implemented or readiness credit from this note; Supervisor engineering estimate remains 67/100 pending further real evidence.


<a id="blackchpok-section-036"></a>

### Shared-native-first implementation — owner correction 2026-12-20

See the binding duplicate in [ADAPTIVE_AI_ENGINE.md — Shared-native-first implementation — owner correction 2026-12-20](ADAPTIVE_AI_ENGINE.md#shared-native-first-implementation--owner-correction-2026-12-20). [Exact original paragraph](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/ADAPTIVE_AI_ENGINE.md#L209).


<a id="blackchpok-section-037"></a>

#### First shared implementation slice

rust/native_local_model.rs now uses Client::prepare_with_reference and select_optional_context for both migration translate/repair and AgentModel prompt preparation. One baseline and at most one optional measured variant, same exact token admission, same fallback only on optional capacity, transport/identity/cancellation errors propagated. The agent's explicit migration goal uses the same compact MIGRATION_RULES and zero/one relevant tool or migration reference, rather than a separate full handbook injection. Task-specific mandatory content, JSON schemas, permissions, local/cloud data boundaries and exact prepared tokens stay separate. No new crates, dependencies, UI capability or model inference. New synthetic contract tests check retained base, accepted enrichment, single preparation, skipped preparation without room, and error propagation. Exact CI and live local-model comparison pending; no broader agent or cloud acceptance claimed. Supervisor engineering estimate remains 67/100, 33 remaining.


<a id="blackchpok-section-038"></a>

### Forward modular capability plan — owner direction 2026-12-20

See the binding duplicate in [NATIVE_MODULAR_ARCHITECTURE.md — Forward modular capability plan — owner direction 2026-12-20](NATIVE_MODULAR_ARCHITECTURE.md#forward-modular-capability-plan--owner-direction-2026-12-20). [Exact original paragraph](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/NATIVE_MODULAR_ARCHITECTURE.md#L161).


<a id="blackchpok-section-039"></a>

### Direct Python-to-modular-Rust migration — owner direction 2026-12-20

See the binding duplicate in [NATIVE_MODULE_PLAN.md — Direct Python-to-modular-Rust migration — owner direction 2026-12-20](NATIVE_MODULE_PLAN.md#direct-python-to-modular-rust-migration--owner-direction-2026-12-20). [Exact original paragraph](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/NATIVE_MODULE_PLAN.md#L127).

First shared target slice: extend native_durable with trusted-directory publish_staged, reusing the existing platform replacement primitive rather than copying the Python file. POSIX no-replace hard link leaves source; Windows no-replace move consumes it, existing destination is not overwritten. Parent canonicalization is not a hostile-directory sandbox. The old publish_replace entry point retains its lexical same-parent guard and calls the same OS helper. New typed adapter is not yet connected to a production no-replace workflow. Add fixture for collision, cross-parent and replace, and 768 normalized retention assertions directly against existing context_policy. Exact CI and physical/semantic acceptance pending; Supervisor estimate 67/100, 33 remaining. No full-file acceptance credit.


<a id="blackchpok-section-040"></a>

### Whole Python inventory routing proposal — 2026-12-20

See the binding duplicate in [NATIVE_MODULE_PLAN.md — Whole Python inventory routing proposal — 2026-12-20](NATIVE_MODULE_PLAN.md#whole-python-inventory-routing-proposal--2026-12-20). [Exact original paragraph](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/57ff35d30faddf403147340f88aa99f925672a68/docs/NATIVE_MODULE_PLAN.md#L134).


<a id="blackchpok-section-041"></a>

### Owner workflow — autonomous 24/7 work and on-demand review (correction 2026-12-20)

This supersedes the prior concurrent-roles interpretation. When the owner sleeps, the PC runs the native migration autonomously without an active ChatGPT, Codex or Astra session, user prompts, manual task assignment, or dependency on those services. The local model and existing approved tools handle analysis, generation, verification, repair, checkpointing and safe recovery. Approved optional public-source cloud subagents may assist within existing policy; their unavailability must not stop independent local work.

The target is a morning-ready, durable handoff of successful candidates and failures: pinned revision and source identities, exact candidate hashes, compiler and available semantic evidence, dependency/route information, changes proposed, held/failed tasks and reasons, token/time/resource statistics and restart state. Reuse the existing private draft store, export and verification commands. Extend them to produce a consistent morning snapshot even without a normal exit, without interrupting ongoing work or exposing private source, credentials or unreviewed logs. Keep successful evidence immutable; do not overwrite source or automatically publish or activate generated candidates. Where the current implementation cannot do this, record the missing functionality explicitly.

In the morning, when the owner opens the chat and makes the reviewed handoff available, ChatGPT inspects the actual overnight outputs, independently verifies behavior and compatibility, reuses or extends the shared Rust implementation and integrates only successful reviewed work into STABLE. Codex/Astra focus on the native visual interface and connect verified functional interfaces. Their sessions are not part of the overnight runtime and no simultaneous chat-agent participation is required. A handoff is not automatically visible to a chat: access requires the owner to provide it, or an explicitly authorized and available transfer mechanism. Preserve the Python reference, existing Codex/Astra work, Guardian and independent acceptance gates. Do not equate metadata compilation with functional success. Current export is on continuous-mode exit or explicit export; periodic non-disruptive snapshots, full morning manifest, real target-PC overnight acceptance and automatic handoff access are not yet demonstrated. No readiness increment or MAIN change from this clarification.

Owner clarification: night/day and sleep/wake are illustrative, not scheduling constraints. The target is continuous 24/7 autonomous local migration whenever the owner enables it, regardless of active ChatGPT, Codex or Astra sessions. Results must be available for on-demand review while the local workload continues, not only in the morning or after shutdown. Resume safe work from checkpoints; re-evaluate unresolved tasks without an arbitrary daily cutoff or retry-count ceiling, using cancellable backoff, verified resource/permission boundaries and explicit owner stop. Completed verified work remains immutable. No busy loop when all eligible work is exhausted, and no bypass of held or uncertain evidence. Nightly-only wording elsewhere describes earlier acceptance scenarios, not a restriction on operation. This is a clarified target, not evidence of 24/7 acceptance or automatic result transfer.


<a id="blackchpok-section-042"></a>

### Owner clarification — on-request final review, autonomy preserved

Autonomous Migration 24/7 retains its full independent local analysis, generation, isolated compilation, testing, repair, permitted subagent assistance, durable checkpoints and result accumulation. Neither a day/night boundary nor the availability of ChatGPT, Codex or Astra is a prerequisite for local work. The final review and integration of generated Rust candidates by these assistants occurs only upon an explicit owner request, never automatically or through unattended chat sessions. ChatGPT reviews functional/core/shared-service candidates; Codex/Astra review native visual/UI candidates. Cross-cutting candidates require the relevant interface and integration checks. Review uses actual preserved candidate evidence, independently verifies behavioral compatibility and security, and determines acceptance or further repair before integration. Local processing continues independently during review; no waiting for external assistant decisions on unrelated eligible work. Local successful compilation or tests do not by themselves authorize final product integration, MAIN publication or activation. The owner provides or explicitly authorizes access to the relevant handoff. This clarification changes the final review workflow only, not the autonomy target or acceptance gates; no implementation/readiness credit.

<a id="blackchpok-section-043"></a>

### Continuous retry and live handoff slice

The existing native --pipeline-watch reuses the same ordered producer and isolated repair sweep. When eligible originals or repairs remain, it revisits them with new repair attempt identities; no-progress held rounds use cancellable 30–300 second backoff. The existing durable evidence/permission fences still stop unsafe work; metadata-complete inventory exits normally. A separate scoped worker attempts a private verified full handoff at start and after new distinct metadata-ready slots, coalesced to at most one attempt per five minutes, with a conservative disk-reserve check. It never requests inference or a second writer lease. Export may omit a concurrent incomplete receipt; only fully decoded candidates count, and subsequent snapshots/final export can include later evidence. Snapshot directories remain private, inert and immutable; no auto-upload or acceptance. Existing panel consumes MIGRATION_HANDOFF. Runtime recovery after PC restart still requires relaunch; actual overnight/24-hour test, complete semantic parity, consolidated failure/metrics manifest and on-demand sharing remain pending.

<a id="blackchpok-section-044"></a>

### Durable continuous repair cursor

Continuous mode now persists the current repair round in the existing private pinned-revision store, independently for each exact compiler image. It resumes the same interrupted sweep and advances only after a completed sweep; the record is revision/image-bound, SHA-256 checked, flushed and atomically replaced using the shared native durable primitive under the existing writer lease. A torn temporary file is not a cursor; invalid published evidence is held for review. Legacy stores without a cursor start from the explicitly supplied attempt; existing draft/repair identities are not changed. No automatic OS startup or model-process launch added. Regression covers restart, image isolation, stale advance, orphan temp and corrupt cursor. Real power-loss test and CI pending.

The existing native migration panel now labels the continuous action Autonomous Migration 24/7 and shows the resumed/last completed repair round, last retry backoff, latest verified handoff candidate count, disk-reserve deferral, and import candidate summary independently of acceptance. No new runtime or automatic publication; existing user stop and private handoff path remain intact.

<a id="blackchpok-section-045"></a>

### Adaptive repair strategy rotation

The continuous local repair pipeline rotates five typed strategies by durable repair attempt: focused diagnostic, behavior contract, independent original failed base, type/ownership flow, and minimal alternative. The actual local model receives the selected approach in its existing exact-edit prompt; the original-base strategy uses the original exact compiler receipt. Optional reference and corrective JSON requests retain the strategy. Duplicate failed bytes reuse verified receipts, not another compile. Distinct model invalid-response/context-full/truncated and strategy events are emitted. No strategy weakens Guardian, Point Edit, permission or independent behavior checks. A deterministic fixture exercises repeated failed bytes, alternate base and convergence; no real model convergence claim. The rotation repeats, not a guarantee of novel outputs, and original-generation failures still need wider semantic partition support.

Original translation also rotates four distinct prompt approaches across durable rounds, including recovery after invalid responses; verified original drafts and saved chunks are retained. Native panel displays last generation/repair strategy, typed model issue and duplicate-repair count. No additional model/provider admission, execution or acceptance. Synthetic regression covers an invalid response followed by successful alternative generation and reuse. This is prompt-level diversity, not a guarantee of unique outputs or semantic parity.

<a id="blackchpok-section-046"></a>

### Continuous approved cloud lane

New --public-watch uses the existing per-provider recurring watcher, shared durable quota and authorization history, and exact-public-source work store. All eligible catalog models are queued without a model-count ceiling, within the route's actual authorized concurrency/pacing and host resources. Verified models join the tail of the queue so remaining catalog probes receive a turn. Independent provider refresh discovers changed catalogs; previously attempted exact source/model/endpoint identities are not redispatched. Timed quota waits are honored; authorization, unknown quota and uncertain effects retain existing review fences. The native panel adds Public cloud 24/7 and an explicit opt-in to launch it alongside Autonomous Migration 24/7; local work starts first and proceeds even when cloud configuration or launch fails. Existing manual single-pass and health-only actions remain. No private drafts or unrestricted source upload, no guessed provider quotas, no new credential access, no cloud candidate integration or automatic compilation in this slice. Regression exercises three recurring cycles and cooperative stop. Live provider availability and CI pending.

<a id="blackchpok-section-047"></a>

### Reviewable Rust output and provider recovery — owner clarification

New private handoffs use actual `.rs` files with exact source identity and SHA-256/Guardian metadata receipts; the verifier accepts both V1 `.rs.txt` and V2 `.rs` formats. These are compiled candidates, NOT proof of complete Python functionality, and are never activated automatically. A final-review-ready candidate needs independent contract coverage, differential Python/Rust behavior (including failure and boundary cases), compatible dependencies/interfaces and security/integration checks; performance is measured separately. Rank eligible passing candidates by independently measured behavior, resource use and maintainability, not model vote, first answer or compilation alone. Complete automatic parity and assembly remain pending.

Discovery automatically admits operational models only after a verified generation on an authorized free endpoint, not catalog presence alone; permission for source sharing is a separate explicit route/public-blob gate. Unknown endpoints may be probed only in an authorized synthetic context; no guessed billing rights. Temporary unavailable, timeout/catalog rejection and all-model failed cycles use persisted exponential retry pacing (30 seconds to 15 minutes, never shorter than configured provider interval), reset on a healthy cycle. The existing explicit Retry-After and authorization/unknown-quota/uncertain-effect fences remain. No cap on eligible model count or total retry cycles. Corrected the exact queue fairness regression to assert both probes occur before the first public task's provider quota fence and no second public task is dispatched. No real provider or full parity evidence from this slice.

<a id="blackchpok-section-048"></a>

### Independent contract screening in the ordinary migration pipeline

The exact existing context_policy.py contract (768 normalized retention cases) now runs through the approved metadata compiler during normal and repeated pipeline sweeps, not only the finite trial. The candidate is not executed. Immutable atomic receipts bind the exact combined probe and compiler image; pending/unsupported/failed/passed remain distinct, and cached checks are reused. V3 handoffs retain real .rs files, label each candidate's bounded screen and include the decoded evidence for checked candidates. V1/V2 remain readable. The verifier reconstructs the trusted probe from the exact source identity and candidate and rejects altered or extra evidence. The native panel displays screen counts independently of metadata or acceptance. A failed screen remains visible and does not authorize product use; no automatic semantic repair/selection or all-source oracle is implemented in this slice. Synthetic regression validates caching and tamper refusal, not real model behavior; existing trusted compiler fixture covers good/bad const assertion. No MAIN or Python change.

Model-level HTTP diagnostics now preserve numeric 400/404/405/409/410/415/422 and temporary 408/5xx status in typed events. A single model returning these codes no longer fences healthy sibling models; catalog failure and all-model failure continue through persisted endpoint retry pacing. 401/402/403, 429 and uncertain transport effects retain their existing permission/quota fences. Fresh catalogs and probes are rechecked on the next authorized cycle, not automatic replay of an uncertain generation. Regression checks 404/503 isolation and classification. No live provider test, and no claim of repairing provider-side configuration.

<a id="blackchpok-section-049"></a>

### Capability-aware cloud task specialization

The existing recurring public lane now calibrates models with the existing ten-case synthetic knowledge exercise, in a separate paced scheduler turn, only when the cached score is absent/expired. Unscored or partial-score models are routed first to exact public point tasks; a full score is an advisory whole-module preference, not proof of coding ability or a permission gate. A shared rotating queue distributes different function slices, retaining independent alternatives. Point ranges come only from the existing strict partitioner or exact reviewed source routes confirmed by the shared declaration review. Exact public source admission, source-size limits, provider permissions and quotas are unchanged. If a small approved module has no safe point boundary it remains fallback work; no model is excluded for weak knowledge. Point .rs proposals and source-range/digest evidence have distinct identities and are deliberately not treated as complete module receipts. Calibration with malformed replies remains unscored and can be retried after 15 minutes; valid cached results follow existing expiry. Old finite public passes remain compatible. Synthetic tests cover two weak models working on different slices and a stronger model on the whole module. Cross-model assembly, independent behavior checking of point proposals, broader whole-file admission and actual provider performance calibration remain unfinished. No new dependencies or changes to Python/MAIN.

Model names with unambiguous parameter-size tokens now provide an initial advisory hint: below 14B or unknown prefers point work, 14B and above prefers whole approved small modules if no valid knowledge score is available. Valid observed scores override the hint, including promotion of small models and rerouting large models. MoE/ambiguous labels remain unknown; no inference from parameter count about permission, actual context or correctness. This is a provisional policy threshold, not an empirical capability boundary. Native panel separates point proposals and calibration events from full-module drafts. Fixed the Linux/macOS contract receipt regression (transient hard link rejected by plain_file) by using the existing exclusive-writer atomic replacement primitive with destination check. New CI pending.

<a id="blackchpok-section-050"></a>

### Local assembly of complementary cloud point work

The ordinary recurring native pipeline now reads exact immutable point proposals from the existing public store and assembles candidates only when the strict partitioner covers the entire source. Each slice must match the published source blob, byte range, digest, endpoint/model identity, intent and complete evidence. Incomplete, corrupt or unsupported coverage never becomes a whole-file candidate. Deterministic content-deduplicated combinations are checked with the same approved Guardian compiler, at most one new combination per source per sweep for fairness; prior receipts are decoded and reused. Real `.rs` assemblies and separate provenance/metadata receipts remain private in `native-public-drafts`, accepted=0. No model text is executed or sent back to cloud. A synthetic multi-model fixture tests failed combined compilation, reuse and corrupted point rejection. This is not semantic parity, automatic semantic repair, ranking, or a unified final handoff; complex modules with imports/classes still require reviewed composition. A blocked combination can defer later alternatives, and the current local pipeline exits on metadata completion. No new dependencies or MAIN changes.

The existing migration panel now displays the last cloud assembly sweep's compiled, failed, held, incomplete and reused counts separately from local handoff and final acceptance. The parser rejects nonzero acceptance and stderr as telemetry.

<a id="blackchpok-section-051"></a>

### Adaptive local repair of cloud assemblies

The existing native continuous sweep now offers one local exact-edit repair per source per durable round for compiler-failed assembled alternatives, with rotating strategy and deterministic selection among previously failed assemblies. The original bytes, provenance and receipts stay immutable. The new `.rs` repair proposal, round evidence and image-bound content-addressed compiler receipt are separate; identical failed original bytes skip compilation, identical proposals reuse the receipt, and a cached compiled repair is revalidated before reuse. No external disclosure or acceptance. Existing finite cloud repair also receives the rotating strategy. Regression extends the multi-model fixture with duplicate refusal, a successful alternative and cached reuse. This is not behavior parity or final ranking; assembled repair artifacts remain in the private public-draft store, not yet a unified export. The current host still exits on local metadata completion. CI pending.

The normal recurring pipeline also checks saved whole-file cloud alternatives and offers them the same round-specific local repair/cache. Distinct whole and assembly namespaces preserve provenance. Per-source sweep fairness permits one new whole-file compile and one repair per source per sweep, not a total limit; the round changes scan order. Continuous mode no longer exits merely because local metadata is complete, but keeps checking for newly arrived cloud work on the existing cancellable idle backoff until stopped. The panel reports whole-file checks, assembly repairs and continued watch separately. Finite mode is unchanged. Corrupt public evidence can still defer a whole-file sweep; cloud artifacts remain outside the unified local handoff. CI and real 24/7 operation are not yet confirmed.

<a id="blackchpok-section-052"></a>

### Local-first short scheduling turns for unattended operation

The direct local producer remains independent of all providers and uses the same pinned Python source, immutable store, Qwen client and Guardian. In continuous mode with configured compiler approval, a scheduling turn attempts four new original sources before the existing repair/review sweep. The starting position rotates by durable round; no total file or attempt ceiling. Previously verified backlog retains its original priority. Progress immediately starts another round, rather than the idle wait. If the optional online-reference helper is missing, the native continuous panel falls back to bundled knowledge, never refuses local startup for that reason. The cloud lane is still independent and optional. Synthetic offline-only fixture exercises three source windows, local repair and verified handoff without a cloud service; actual Qwen/Guardian run and overnight performance remain unverified. Window four is an initial fairness choice, not a measured optimal batch. No changes to Python/MAIN or approval gates.

<a id="blackchpok-section-053"></a>

### Shared active native model session (overnight launch)

The existing native IDE llama-server owner now hands its exact loopback port, alias and process-local secret to the approved migration child via its environment only. No second model, scanning credentials, config-file secret, or global environment mutation. Session change revokes stale UI approval, mismatched identities are refused, and the chat/owner inference queue and unload action are fenced while the migration child owns the inference turn. Existing external-server setup remains supported. A separate explicit Load for migration action reuses the trusted installed native launcher, one slot, 16K context and host KV; normal 4K chat and benchmark profiles are preserved. This is exclusive session sharing, not a complete shared request scheduler or automatic model crash restart. Physical load, token capacity, Guardian configuration and CI must still be verified. Previous 94698e9: owner Windows 196/196 unit tests and all three observed CI workflows passed. No Python/MAIN change.

<a id="blackchpok-section-054"></a>

### Native runtime process ownership and stable session recovery

Prefer the reference runtime's loopback 8080 when free; otherwise use an available loopback port and communicate the exact active session through the already connected UI. On Windows attach each newly launched trusted llama-server/help child to a non-inheritable kill-on-close Job Object using the actual Child handle; failure refuses the launch and normal Drop still kills/waits. This covers abrupt IDE exit after job assignment; the short spawn-to-attach interval and historical unowned processes are not covered. Never search/kill arbitrary existing PIDs. A confirmed server exit during a reserved migration turn triggers re-launch of the same selected model/profile with the exact session port, alias and secret; transient startup failure retries with cancellable 1–30 second delay while reservation remains. No competing model or takeover of a busy port. Supervisor's existing connection retry revalidates the same ID. A Windows subprocess fixture checks job-close termination, not a physical GPU or full IDE-crash test. Linux/macOS retain normal RAII only. CI pending.

<a id="blackchpok-section-055"></a>

### Direct native inference port: first executable boundary

The reference `blackchpok_ide/native/{_abi,_bindings,engine,tokenizer,sampling,kv}.py` uses direct llama/GGML, not HTTP. Added `rust/native_embedded.rs` and `rust/native_engine_bridge.c`: Rust owns the local model/context lifetime, exact token budgeting, prefill/decode loop, UTF-8 streaming, cancellation, model revision check and process-local exclusive runtime lease. The narrow C adapter is required because the installed build's by-value structs are not established by Python ctypes sizes; compile against the exact reviewed matching llama/GGML headers and link against the matching libraries. The adapter is not included precompiled; do not use unrelated upstream headers or infer ABI safety from a version string. An explicit trusted runtime bundle, adapter SHA-256, and `BLACKCHPOK_NATIVE_ABI_APPROVED=1` are prerequisites, not set automatically. `BLACKCHPOK_NATIVE_BRIDGE` is the absolute adapter path beside the trusted native libraries; `BLACKCHPOK_NATIVE_CONTEXT` defaults to 32768 and `BLACKCHPOK_NATIVE_GPU_LAYERS` defaults to CPU 0; the operator may select -1 for full supported GPU offload. The V1 adapter uses host Q8 KV, a cold prompt per request and greedy sampler; no cache reuse, embeddings, vision, tool-template parity, adaptive loading or full sampling yet. Windows adapter uses DLL-load-directory/system32 search, POSIX requires the verified runtime library search configuration. Header/linked library and backend dependency provenance need separate review; adapter digest alone is not whole-bundle verification. Shared Client routes the existing translation/repair and basic chat methods directly with no HTTP fallback, and the native supervisor gains `--pipeline-native-watch <repo> <SHA> <private profile> native://blackchpok <absolute GGUF> <tokens> <attempt>`. Ordinary server modes remain compatibility paths. Direct UI binding and shared single-process ownership across agent and supervisor are not yet wired; never load both separately for the same task. Physical build and inference are unverified; CI compiles Rust only, no installed native headers/libraries present. This is partial port, not acceptance. No Python or MAIN change.

Native panel adds explicitly experimental Direct native migration 24/7 and absolute GGUF path. Matching approved adapter is mandatory; existing chat must be unloaded. No HTTP key inheritance, auto fallback or claim of shared loaded UI context. Fixed initial Rust compile mismatch (GGUF context is u32). CI pending.

Direct ABI V2 adds exact KV prefix reuse: retain only verified previous token IDs, truncate to common prefix, verify actual sequence positions, re-decode final prompt token for logits, and clear on incompatible or uncertain state. Only a completed generation publishes a new cache label; failed/cancelled/truncated requests cannot reuse partial state. Actual cached/prefill/decode counts are reported through existing metrics. Unit test covers prefix boundaries; physical llama memory behavior remains to be tested with matching approved headers/runtime. Adapter V1 is intentionally refused by V2. No claim of full sampling/embeddings/vision parity.

<a id="blackchpok-section-056"></a>

### Native optimization profiles (ABI V3)

The direct engine now passes typed F16/Q8_0/Q4_0 independent K/V cache settings, host/device KV placement, mmap/read, flash attention, CPU thread count and optional expert-only CPU placement into the header-compiled adapter. Defaults preserve host Q8 and mmap. Q4 requires explicit flash attention; CPU-only requests cannot claim GPU KV or hybrid expert offload. The exact model GGUF metadata must identify multiple experts before the fixed CPU expert tensor override is requested. `BC_ENABLE_CPU_MOE` is a deliberate compile-time opt-in requiring the reviewed matching header/CPU buffer API, not an automatically enabled flag; absent capability rejects the request. Storage counts identify IQ2_XXS/XS/S and IQ3_XXS/S tensors supported by the existing directory parser; the installed backend must actually load and decode them. Model weights are not converted, downloaded or rewritten. Runtime profile log describes requests, not verified placement or speed. Adapter V3 requires a newly reviewed binary; older ABI is refused. KTransformers and ik_llama.cpp are upstream evaluation candidates, not integrated backends or replacements for the primary runtime. Each needs its own audited compatible adapter and physical acceptance; no package install, unsafe ABI substitution or automatic fallback. References: https://github.com/kvcache-ai/ktransformers ; https://github.com/ikawrakow/ik_llama.cpp ; https://github.com/ggml-org/llama.cpp/blob/master/common/common.h (expert override API and naming). No changes to Python/MAIN or Guardian gates.

ABI V4 uses the reviewed backend's own device memory query and chooses a model-specific default for every GGUF: declared context ceiling, known uniform KV shape, actual tensor payload, current host RAM and one observed discrete GPU. No summed VRAM or guessed partial layer geometry. Auto GPU selects full offload only when payload plus a provisional 2 GiB margin fits observed free memory; otherwise conservative CPU placement. Explicit layers/cache/offload remain authoritative and incompatible requests are rejected. Default context is capped at the 32K working preference, not a model limit; explicit context remains supported up to the adapter's 131072 implementation ceiling. Known KV budget can reduce only auto context. Unknown geometry does not get a fabricated estimate. MoE expert CPU placement requires explicit compatible profile, not an automatic assumption based on model name. Synthetic tests cover small/large models, explicit CPU, context pressure and dense/MoE capability. No physical performance or allocation guarantee. Windows/Linux/macOS header build remains required.

Per-model automatic MoE selection now uses exact GGUF tensor payload matched by the fixed reviewed expert override, not parameter-count heuristics. If full GPU is not estimated to fit, and separate host/expert and GPU/nonexpert budgets each meet the provisional margin, and the adapter was built with expert CPU capability, select hybrid. Otherwise leave expert offload disabled in automatic mode. Explicit `BLACKCHPOK_NATIVE_CPU_MOE=0` disables it; explicit `1` requires a compatible model/backend. No weight quantization, placement success or speed claim until real inference. Test fixtures cover matched expert bytes, capability refusal and the hybrid-vs-CPU decision. This supersedes the earlier manual-only MoE policy.

<a id="blackchpok-section-057"></a>

### Owner Windows launch bootstrap (b12129)

Run `powershell -NoProfile -File tools/start_native_migration.ps1` from the trusted STABLE checkout after closing existing model/IDE processes and starting Docker. The launcher detects the existing reference runtime and GGUF, reads the exact previous per-user Guardian approval without modifying it, checks its image, verifies the pinned official b12129 x64 CPU/CUDA archive SHA-256 and matching installed core DLLs, retrieves seven header blobs from the reviewed upstream commit with exact Git blob hashes, builds the C adapter with installed MSVC and generated import libraries from actual DLL exports, and launches the **new Rust** supervisor with `native://blackchpok`. It stages DLLs separately, never replaces the Python runtime or downloads model weights, and records a local console log. CUDA 12.4/13.4 asset selection requires evidence from existing CUDA runtime filenames; unknown tags/backends are refused rather than mixed. `-ModelPath` / `-RuntimeDir` select existing paths; `-OpenIde` prepares the same adapter for the existing native panel and approved optional cloud lane. Console mode is local-only. The process-local ABI approval applies only to the freshly built verified bundle for this owner-invoked trial, not release acceptance. It is not a claim of physical CUDA inference or unattended operation: those are checked on the owner's PC by the existing real-generation preflight and subsequent Guardian pipeline. Prior `1c81a08` Rust workflows all succeeded; script/adapter build on Windows and model operation still require actual execution. No Python or MAIN changes.

<a id="blackchpok-section-058"></a>

### Windows bootstrap — isolated pinned bundle (supersedes legacy folder inference)

Owner launch no longer depends on the old Python runtime directory, marker files, or mixed backend DLLs. Select CUDA 12.4 when the NVIDIA driver reports CUDA >= 12.4 (including 13.0); otherwise explicit CPU or automatic CPU only when no NVIDIA device is detected. No HTTP/server fallback. Existing SHA-256-pinned b12129 archives and exact header blobs are staged independently; never copy or overwrite legacy DLLs. Explicit -RuntimeDir is an optional strict core hash reference, not a DLL source. MSVC is checked before downloading. -SelfTest covers synthetic backend and hash cases, and -Backend Cpu -BuildAdapterOnly compiles the real CPU adapter without model loading, Guardian approval, or queue start. New Windows CI exercises both; physical CUDA/model/overnight acceptance remains pending. No MAIN or Python changes. Reported 95% was an engineering estimate, not confirmed readiness.

<a id="blackchpok-section-059"></a>

### Shared bounded contract repair — pre-PC rehearsal 2026-12-21

Baseline 5bfdce9715b0d6b25d4d10ff8f72db2c7c7a27c6: continuous local screen recorded failures but did not schedule correction; continuous public whole/assembly accepted metadata-ready results without the same screen. Role simulation (reference Python logic, not actual Qwen/API): 768 inputs, simulated local 768/768; simulated cloud strict >6 boundary 760/768; correction 768/768; unchanged, removed or modified oracle suffix rejected by reference fixture. New shared Rust contract lane uses actual failed combined-probe receipt, existing local Point Edit, immutable oracle suffix, separate bare and probe compilation receipts, per-round immutable proposal and verified winner. Both continuous lanes use it for the exact admitted context_policy.py blob; local handoff can select the verified corrected code. Cloud never receives private Rust/repair evidence. The original and failed alternatives remain. Existing metadata counts are not semantic acceptance; other files, full Python dynamic parity, physical CUDA and real overnight acceptance remain open. Added deterministic Rust fake-role test for both lanes, tamper, corrected winner and restart; CI pending. No claim of executing real local/cloud models, Guardian or physical GPU. No Python or MAIN changes.

<a id="blackchpok-section-060"></a>

### Direct NVIDIA driver probe and CPU/CUDA compile matrix

Owner startup 5bfdce9 stopped before adapter build because nvidia-smi was not found/parsed. This launch path now builds a small trusted Windows C driver probe from the existing native bridge source and calls cuInit, cuDriverGetVersion and cuDeviceGetCount via System32 nvcuda.dll only. CUDA 12.4 requires an observed version >=12040 and at least one device; no WMI version inference, nvidia-smi dependence or automatic CPU fallback for explicit CUDA. Missing/misconfigured driver is reported separately. The approved staged backend must also observe GPU memory and select nonzero GPU layers before model open. Auto selection still refuses unverified devices; explicit Cpu remains available. BuildAdapterOnly requires an explicit backend and does not claim GPU acceptance. Existing Windows workflow now compiles both pinned CPU and CUDA adapter bundles plus the driver probe, with synthetic parse/selection cases. CI and physical RTX/model acceptance pending. No Python or MAIN modifications.

<a id="blackchpok-section-061"></a>

### Native visual parity slice (Python reference)

Reference UI: blackchpok_ide/autonomous_panel.py (MigrationModels), migration_monitor.py and migration_telemetry.py. Rehearsal: separate local generation, cloud health and draft events, endpoint quota fence, same model name on two endpoints, Guardian deferred, malformed/truncated/stderr input, stopped worker, bounded log. Native panel now projects typed existing events; displays local state, measured prompt/output tokens, request speed/time, cache timings, last file/phase, Guardian preflight and per-endpoint/model last event, probes/drafts/errors/latency, search/copy and activity log follow. Main native launch and stop-both are prominent, other controls preserved. EN/UA and existing egui theme retained. The per-view model-row bound is presentation-only. No live cloud usage counts are invented; historical statuses are not live availability. No Python runtime, new UI files or dependencies. Added deterministic replay/headless draw test; exact-revision CI and physical UI acceptance pending. Remaining Python visual parity: permission controls, persistent searchable history, full provider inventory and actual per-cloud request/token timing, controller-specific activity. No readiness credit until verification.

<a id="blackchpok-section-062"></a>

### Native visual parity continuation

Existing public-work disable markers now have a shared Rust operator API, scoped to an already approved manifest route. Native panel reads controls and historical endpoint counters asynchronously; history is the last atomically committed record, never live admission. Re-enable cannot clear quota/authorization holds. Added per-catalog-model events and a transport measurement adapter for actual request latency and model-bound provider-reported token usage (missing/malformed usage remains unknown). No prompts or response bodies are persisted by this addition. Role rehearsal fixtures: disabled route/re-enable, invalid marker, unapproved route, same model across providers, missing/incorrect-model usage, quota isolation and UI replay. Exact revision tests/CI pending; no real provider or desktop acceptance asserted. Per-model persistent activity history and automatic public API discovery parity remain incomplete.

<a id="blackchpok-section-063"></a>

### Persistent model activity view

The native Discovery watch now keeps a bounded, checksum-bound metadata-only activity tail of up to 512 observed events per approved endpoint in its existing private profile, committed at the cycle boundary under the existing Discovery writer lease. Records contain timestamp, canonical model ID, typed outcome and optional measured request usage; never raw answers, prompts, credentials, IP addresses, or source code. History is read asynchronously by explicit API selection, searchable and copyable; it never restores live admission. An invalid history or interrupted activity write is reported without changing authoritative quota state or stopping the local model. A crash before cycle completion may lose the current display-only activity tail; the existing authoritative intent remains fenced. Added regression coverage of re-open, missing usage, raw-response exclusion and corruption. Exact candidate CI pending; no live API or physical PC launch claimed.

<a id="blackchpok-section-064"></a>

### Owner launch and reviewed Discovery setup

The Windows launcher now opens the native Supervisor panel directly, supplies the absolute built Supervisor executable and locates installed System32 curl if no explicit curl path was supplied. Optional -RoutesPath and -CurlPath select existing trusted files. An existing private approved-routes.tsv is only a configuration suggestion, still requiring UI approval. -Resume is explicit and validates every stop marker before removing only the exact native UI stop-marker bytes; no deletion of quota/Guardian/uncertainty records. UI route setup uses the repository's existing reference provider registry, supports manual TSV entries, requires actual operator-reviewed concurrency and spacing, and creates a new private manifest with a staged no-overwrite publication. No guessed quotas, automatic admission, credential collection, or claim that candidates are currently free. The provider/history view refreshes independently every five seconds. This is a route onboarding and monitoring slice, not autonomous internet-wide discovery parity. Regression fixtures cover malformed quota fields, no-overwrite manifest publication and mixed foreign/native stop markers. Exact CI pending; no physical model run or real API requests made.

<a id="blackchpok-section-065"></a>

### Pre-PC fixture compiler and resume refinements

The existing local/cloud behavioral-repair role fixture now invokes the real host rustc metadata compiler ONLY for four exact checked-in fixture strings (bad/good candidates and their immutable oracle-appended forms); no model-generated content can reach the host compiler. Both role lanes must observe the actual E0080 failure, repair, compile the bare and oracle variants, and reopen without more calls. These remain fixture roles, not Qwen/HTTP or Guardian acceptance. The continuous snapshot watcher also reacts to changed bounded contract results even when the metadata-ready file count stays unchanged. On Windows a versioned manifest produced by the native panel is suggested on restart if no explicit manifest or conventional operator file is present; UI approval remains mandatory. Completion telemetry clears the in-flight indicator while awaiting validation, rather than pretending a completed transport call is still generating. No Python/MAIN changes. Exact CI pending.

<a id="blackchpok-section-066"></a>

### Second exact-source behavior contract

The shared bounded screen/repair/receipt implementation now selects an oracle by exact path and Git blob. Added context_budget.py bounded_output_tokens integer-domain contract: 8 windows × 7 prompts × 5 requests × 5 reserve choices (1400 cases), including invalid inputs, default and explicit safety, and exhausted context. Existing context_policy.py 768-case screen retained, including receipt namespace compatibility. Both local and public candidate lanes use the same selected oracle, and local handoff validates the selected winner. Checked-in fixture role compiler test covers correct local, incorrect cloud and corrected candidate, mismatched source and oracle tampering. These are bounded sub-function contracts, not complete module parity or actual Qwen/API/Guardian acceptance. CI pending. No Python or MAIN changes.

<a id="blackchpok-section-067"></a>

### Public directory Discovery port

Ported the existing Python directory discovery sources (llms.free and freeinference.dev) into the shared Rust Discovery parser and the native supervisor's pinned HTTPS GET transport. Parallel fixed-source scans, explicit schema/eligibility checks, canonical endpoint deduplication, typed diagnostics, UI scan and optional recurring 15-minute refresh while the panel is open. Results are unreviewed hints, never automatic provider admission or proof of free access. No source prompts, credentials, guessed quotas or requests to newly discovered endpoints. Directory failure does not stop the local or approved cloud lanes. Deterministic fixture checks deduplication, paid/login/unsafe entries, invalid directory and no conversion to approved routes. Current real directory response/schema availability and exact CI remain unverified; GitHub/GitLab/npm/web README discovery parity and persisted unreviewed hints remain open. Python and MAIN unchanged.

<a id="blackchpok-section-068"></a>

### Durable unreviewed Discovery inventory

Separate private checksum-bound directory hint inventory merges canonical public endpoint names with a dedicated writer lease and atomic same-directory publication. Previous hints reload in the Rust panel after restart and merge across scans without becoming approved routes. A 4 MiB storage safety bound rejects oversized evidence rather than truncating or removing candidates; this is not a scheduler/model limit. Invalid storage or interrupted stages preserve previous evidence and are reported, while the local and approved cloud lanes remain independent. Auto directory refresh moved outside the collapsible setup section; it still requires an open panel and explicit approval/opt-in. Search filters hints, stale profile worker results are ignored. Role fixtures cover duplicate inputs, restarts, malformed hints, interrupted publication, corruption and no restored admission. CI pending; no real directory calls or target-device changes. Python and MAIN unchanged.

<a id="blackchpok-section-069"></a>

### Monitor-first native UI correction (Python visual reference)

Owner screenshot of 6bd1217 showed the configuration form dominating the window. The exact Python autonomous_panel.py MigrationProgress and MigrationModels classes are the layout reference: progress/current file/metric band/elapsed clock, Discovery then local and cloud cards, separate activity/API controls. Native Rust now opens Monitor by default, with start/stop above it, six truthful metric tiles, separate metadata progress and accepted count, HH:MM:SS, current file, hardware and live role cards. Configuration, API setup/history and detailed log move to independent tabs; no functionality removed, no new dependencies or Python use. Review/approval still explicit. Role fixture covers unknown inventory, valid and invalid counts and headless default Monitor before any process starts; existing local/cloud/fence replay retained. This is visual hierarchy parity, not a pixel-identical screenshot or complete parity of Python review/controller cards; exact CI and physical visual review pending. Owner's running pinned version untouched.

<a id="blackchpok-section-070"></a>

### Owner usability correction — one normal start, no technical form

The screenshot of 6bd1217 confirms direct native model preflight, 32768 context and 8.03 measured output tok/s for the synthetic request; no verified compilation or accepted replacement yet. Cloud launch reported missing route configuration. Normal native launcher now offers a single explicit Start action with exact automatically detected settings; if advanced values differ from launcher-selected values, manual review still required. Automatic public directory hint search starts with the cloud-enabled continuous mode even without an approved route file. Existing approved routes start independently; missing configuration is shown as a waiting state, not a generic path error. Route onboarding uses normal labeled fields and can save a reviewed route list while local migration runs, then start the cloud lane without restarting local; raw TSV is advanced only. The owner must still review genuine provider limits and authorization for unverified routes; no fabricated free/anonymous claims or quota rights. Added deterministic form fixture and preserved prior role replay. Actual cloud API use, automatic verified admission of new unknown routes, full internet discovery parity, exact CI and physical UI acceptance remain open. Current running owner version untouched.

<a id="blackchpok-section-071"></a>

### Python screenshot layout fidelity — compact monitor

Owner supplied the actual Python monitor screenshot: autonomous state, thin green progress track, six metric tiles, Start/Stop, activity log, Discovery, local model, cloud provider cards and AI Live Activity. Rust monitor now follows this order; normal controls sit beneath progress, recent actual stdout events precede model telemetry, provider rows group by endpoint with collapsed per-model detail and copy controls, local detail is collapsed, green accent adapts to theme. Separate advanced settings remain available. Metadata progress is labeled metadata; no invented processed/selected/online counters or copied screenshot values. Existing roles replay now includes compact cards and activity rendering. This is a source-level visual correction, not physical screenshot parity; exact CI and visual review are pending. No change to running owner process, scheduling or permissions.

<a id="blackchpok-section-072"></a>

### Complete Python behavior and visual fidelity — model contract

Owner requires exact functional and visual parity across every migrated IDE module. The shared mandatory MIGRATION_RULES now includes UI/UX preservation for every local whole/chunk generation, repair, migration-agent prompt and admitted public whole/slice task. Recognizable GUI source receives a concise additional static checklist; public slices select it using the authorized parent source, without exposing any additional private data. Point Edit also explicitly rejects redesign as a repair objective. Added shared guidance and actual public payload fixtures, and updated existing role replay to check the invariant. These are prompt constraints and fixture assertions, NOT a complete UI inventory, independent screenshot comparator, functional parity verifier or native replacement. Existing accepted=0 handoff remains unchanged. Exact candidate CI and visual/functional acceptance pending. No Python or MAIN changes; running pinned owner process unaffected.

<a id="blackchpok-section-073"></a>

### Exact-source visual obligation inventory

Extended the existing masked Python lexical planning scanner, not a second parser. It records each recognized control constructor, geometry/layout, interaction and appearance call with line and byte column; quoted/comment text is excluded. The pinned module-plan command emits per-occurrence candidates and aggregate counts. Continuous native pipeline source reads automatically verify the Git blob and report declaration/UI occurrence counts once per source per run. The scanner is explicitly advisory: dynamic widget factories, aliases, callbacks passed as arguments, literal values, runtime state, actual geometry and screenshots require independent evidence. No acceptance is granted by scanning or compilation. Added role fixture for repeated controls, layout, bindings, appearance, masked decoys and incomplete input. CI pending; no changes to Python, MAIN or running owner version.

<a id="blackchpok-section-074"></a>

### Screenshot-matched autonomous monitor — concrete UI slice

Reference: owner 980×1276 screenshot SHA-256 a041f8951eb6fea6c71d56ba5decece72f0758ffb6909dc4878ff62b29cb8153, Python autonomous_panel.py MigrationProgress/MigrationModels, theme.py, widgets.tsv and controls.tsv. Native migration_panel.rs now uses actual Python theme palette for square card surfaces, thin border/track, equal metric widths, right-aligned progress/time, distinct terminal-file session coverage vs metadata count and accepted integration, collapsed staging details, vector start/stop controls inside the main card, timestamped observed events, full-width provider cards, Discovery copy/permission actions and bottom activity/status. Provider snapshots refresh independently of selected tab. Existing actions remain backed by existing workers and approved-route store. Unknown metrics stay unknown; UTC timestamp is local receipt time. Headless egui shape regression fixture at 980×1276, 1366×768, 1920×1080 and 3440×1440, duplicate/held slot and adaptive columns. Not a rendered screenshot comparison. Current limits: precise font metrics, full Python dialogs/context menus, actual screenshots/hover/focus/HiDPI interaction, reviewer and expression-specific metrics, NEUROMESH/RAG event projection, live automatic admission and physical acceptance remain open. Repository binary screenshot assets were indexed but not decoded in this environment; supplied image examined. No Python/MAIN or running session changes. Exact CI pending; estimate not raised.

<a id="blackchpok-section-075"></a>

### Real egui framebuffer capture gate

The existing standalone workspace display smoke gains an explicit opt-in capture mode only in smoke execution. It opens the real migration panel with labeled synthetic typed events (no actual Supervisor, model, provider, permission or Guardian work), requests an egui framebuffer screenshot and writes PPM. Existing Linux Xvfb job now runs four requested viewport dimensions, verifies actual capture dimensions and reference palette presence, converts losslessly to PNG with Python standard library in CI only, and uploads the captures and diagnostics. No Python runtime dependency or new rendering shell. This is not pixel-diff acceptance: the reference is a different active Windows state, the smoke image is synthetic Linux, and matched state/DPI/font/interaction comparisons remain open. Exact CI pending.

Reference follow-up: the actual repository main-autonomous.png and workspace.png were decoded and inspected through the GitHub connector after the initial network restriction; both show the original docked left autonomous/navigation layout. The active 980×1276 owner image remains the primary running monitor reference. Remaining repository screenshot states are indexed but have not all been individually inspected. Canonical RUST-RUNTIME-MIGRATION work item records exact code SHAs, sources, capture gate and blockers without changing acceptance.

<a id="blackchpok-section-076"></a>

### Replace migration popup with docked autonomous monitor

The existing Rust Panel now renders the same monitor body in a resizable left workspace dock, before other panels; no independent migration/configuration window. Navigation toggles the same Panel and worker state; technical settings remain a secondary view. Closing/hiding the dock is not a stop command. The first actual Linux capture run produced all four framebuffer PPMs but failed an exact success-color assertion on 1366x768 (card/border/accent present); Windows/macOS compiled and Linux unit tests passed (49 passed, 3 ignored). Updated capture check counts aligned RGB pixels and checks panel/card/border plus either actual mint accent or success color. This is a surface sanity check, not a pixel-parity pass; capture comparison and exact current CI remain pending. No Python or MAIN changes; no modification to running owner process.

<a id="blackchpok-section-077"></a>

### Real decoder progress and exact diagnostic-noise filtering

Owner runtime log showed repeated llama.cpp set_abort_callback: call stderr, CPU 41–43%, and unknown NVIDIA temperature/free/busy samples. The callback remains installed/cleared by the reviewed adapter exactly as before. Native Rust Engine now optionally reports actual completed prompt positions and generated tokens, migration client emits bounded numeric-only progress telemetry roughly once per second with request budget and elapsed time, and UI shows current progress distinct from last reply speed. Exact informational stderr line filtered in display only; real failures remain. Missing progress for 30 seconds is an observation warning, not proof of a hang and not automatic cancellation. Existing model chat API unchanged, no ABI change. Role replay fixture rejects regressing progress, resets at completion, and verifies exact-only noise filter. GPU telemetry source failure, automatic recovery/admission, physical end-to-end acceptance remain open. Exact CI pending; running owner's process untouched.

<a id="blackchpok-section-078"></a>

### Python-first investigation and empty Discovery state

Owner requires reading existing Python solutions before every corresponding Rust change; mandatory workflow recorded in AGENTS.md. Rechecked blackchpok_ide/web_ai.py::_admit_protected (catalog, fixed synthetic response, model identity, retry), autonomous_panel.py and native provider_snapshot. The owner screenshot's Absolute trusted file path required on Read/refresh approved routes comes from passing an empty optional manifest path to executable(). Empty approved inventory now returns a valid empty read-only snapshot, never authorizes a toggle or history access, and displays a clear waiting state. Nonempty invalid paths still fail closed. Added fixture for empty list, forbidden mutation, history, invalid path and no private data writes. This is not automatic protected-provider admission parity; the existing Python synthetic admission/health mechanisms remain the reference for that unfinished Rust work. Exact CI pending. Running pinned owner session unchanged.

<a id="blackchpok-section-079"></a>

### Autonomous dock exterior border correction

Owner screenshot showed a dark exterior gutter. Python `blackchpok_ide/autonomous_panel.py::AutonomousPanel` explicitly sets `bd=0, highlightthickness=0`. The existing Rust dock now fills its background with the active workspace panel color, removes the transparent 8-point outer gutter and disables the idle egui separator line. Internal card borders and interactive resizing remain unchanged. Added a three-palette frame regression fixture. Current CI and physical screenshot confirmation pending. No runtime changes or interruption of the owner's session.

<a id="blackchpok-section-080"></a>

### Two-control autonomous monitor and documented-route bootstrap

Owner clarified that Start/Stop are the only operation controls; other normal actions are read-only telemetry, disclosure-safe copying and details. The normal monitor no longer links to manual settings, route editing, or separate cloud Start. The existing compatibility functions are retained but not exposed in the ordinary monitor. Start runs local first and asynchronously provisions an immutable documented anonymous OVHcloud route only if cloud operation is enabled and no previously selected manifest exists. All eight owner endpoints are durably merged into the unreviewed inventory. Catalog → fixed synthetic reply → admitted public-only work → periodic durable recheck already implemented in native_discovery/native_discovery_state is reused, not duplicated. Official documentation confirms anonymous 2 RPM/IP/model; conservative current host-level 31 s spacing, one concurrent request; per-model rate scheduling remains unfinished. Unknown endpoints stay candidates; no automatic claims of authorization or billing rights. Existing holds and disabled markers retained. Stop clears pending automatic cloud launch/search. Critical copy contains typed failure/counter information rather than raw stderr, credentials, private paths or provider responses. Added role fixtures; exact CI and real provider requests pending. Same-session stop-marker restart and full automatic unknown-provider admission remain open; no 100% claim.

<a id="blackchpok-section-081"></a>

### Strict free-only production transport and route filter

Python web_ai.py::_models and _admit_protected were rechecked: metadata, synthetic response and retry are separate. Added native provider policy, route filtering across all four production manifest entry points, last-mile host check before DNS, explicit model credential/payment/trial flag rejection, and catalog-before-direct-probe. Automatically rebuild the route manifest from verified anonymous OVH and Kilo documentation; preserve stricter prior pacing and existing disable/hold records. Kilo exact base https://ai-gateway.kilo.ai/api/v1, free suffix or kilo-auto/free, official https://kilo.ai/docs/gateway/authentication and https://kilo.ai/docs/getting-started/rate-limits-and-costs. OVH 2 RPM/IP/model: https://docs.ovhcloud.com/en/guides/public-cloud/ai-machine-learning/ai-endpoints-capabilities. LLM7 requires account-issued nontransferable token per official https://github.com/chigwell/llm7.io/blob/main/TERMS.md (2026-11-30); not admitted on outdated directory claim. Synap402 excluded as paid. Public shared keys only with express provider permission and zero-cost terms; none verified, no key searching or storing. Kilo 31s spacing is conservative local choice, not published quota. Tests added for legacy manifest bypass, wrong host/base/rule, paid/auth catalog flags and preserving stricter pacing. CI and actual live model response pending; no full readiness claim.

<a id="blackchpok-section-082"></a>

### Gemini catalog and generation comparison · baseline 59b4946

Scope is the configured Gemini migration lane. Other providers, deployment settings and ordinary chat remain separate. No migration credit.

| Python reference | Rust counterpart | Gap or intentional difference |
|---|---|---|
| cloud_agents.gemini_free_key_fingerprint, gemini_free_confirmed | native_discovery::GeminiConfig::confirms, migration_main::GeminiSession::key | Recheck configured key on use. No plaintext fallback. |
| config load/save cloud settings, secrets decrypt | GeminiConfig::load, decrypt_gemini | Read only, Windows DPAPI. Other credential adapters pending. |
| web_ai.gemini_free_catalog | ConfiguredCurl::catalog, gemini_catalog_page, gemini_catalog_wire | Five pages, reviewed text list, generateContent and escaped page tokens. Missing Python 300 second session cache. Rust rejects unfinished pagination. |
| web_ai._dream_http, _migration_stream | request_url_inner, gemini_curl_config, Metered | Bounded response and end-to-end usage. Incremental text rate and in-flight cancellation parity pending. |
| web_ai.gemini_free_generate | ConfiguredCurl::probe, gemini_payload, gemini_reply | 75 s deadline, require complete text. Scheduler handles pacing and failures. Live response pending. |
| web_ai.gemini_migration_review | native_public_migration::Work, native_discovery::route_audit_cycle | Synthetic order review is distinct from authorized public translation. No claim of review parity. |
| autonomous_migration.gemini_order, gemini_started | shared provider scheduling, model recovery and cycle rotation | Rotation differs from Python least-attempt ordering. |
| DreamApiPool and provider catalog helpers | native_discovery_state and native_discovery | Anonymous lanes retain separate policy. Never reuse a keyed catalog there. |

Offline Python rehearsal used patched web_ai._dream_http and monotonic time with synthetic keys and one eligible model. At 0, 299, 300, 301 seconds (last key changed), cumulative catalog fetches were 1, 1, 2, 3. No network or owner secrets. Require expiry, no stale fallback, reauthorization and independent session tests in Rust.

