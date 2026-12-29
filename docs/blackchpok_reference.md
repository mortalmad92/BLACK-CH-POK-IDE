# BlackChpok engineering knowledge reference

Owner directive, 2026-12-24: the previous Python and Rust implementations are a knowledge well, not a migration target.

Owner clarification, 2026-12-27: mandatory progressive source audit and selective functional inheritance into native Rust are required. The historical branches are not wholesale migration targets; useful algorithms and behavior must not be abandoned merely because they were implemented in Python. The latest AGENTS.md acceptance gate applies.

## Mandatory reference-first workflow

Before designing or implementing each capability in RUST, inspect relevant historical Python AND Rust source, tests, roadmap, known failure evidence and architectural decisions at a pinned STABLE revision. Identify applicable invariants, proven patterns, shortcomings and lessons. Record exact source paths/revision, the decision to reuse, improve or reject a pattern, and the regression tests needed. Read deeper into the actual implementation as needed; a filename, comment or historical test claim alone does not establish correctness. If one language has no relevant implementation, document the gap. Use current authoritative standards when needed. Do not repeat a full repository scan for unrelated changes; reuse recorded evidence after checking applicability.

Build first-party Rust from the new design. Reuse verified first-party code selectively where it demonstrably fits; preserve attribution. No automatic file-by-file translation, mandatory legacy visual parity, legacy ledger migration, old genesis or reactivation of obsolete protocols. Never copy third-party code to disguise its origin. Preserve STABLE and main as historical sources for this scope; do not import legacy runtime dependencies or credentials.

## Initial reference reading — BlackChpok Chain and adjacent boundaries

Reference revision: 40d155931fb66121775cc0b65c0cdcb255c8cdd8. The following are findings from source excerpts actually read on 2026-12-24, not a full audit or executed test suite.

| Historical file and lines inspected | Useful lesson | New implementation direction |
|---|---|---|
| blackchpok_ide/consensus_rehearsal.py:1–85 | Bounded in-memory deterministic replay, exact fields, integer-only amounts, domain separation, sequence and previous-event binding; explicitly not live finality | Design canonical multi-asset transactions, network-bound signatures and deterministic state transitions independently of consensus |
| chain_node/transfer_ledger_review.py:1–110 | Synthetic ledger uses unique sender/nonce, nonnegative balances and supply conservation including reserved funds and burned amounts | Enforce checked per-asset conservation and atomic state changes; keep testnet fixtures separate from real issuance; do not inherit SQLite or historical token economics by default |
| chain_node/tests/test_transfer_review.py:1–110 | Regression cases cover signed replay after restart, wrong scope, tampering, expiry, insufficient balance and conflicting nonce concurrency | Preserve scenario coverage in Rust, add asset-specific authority/cap and cross-network tests |
| blackchpok_ide/ledger_transition.py:1–85 | Legacy migration depends on explicit attribution and separate authority, rejects unsupported historical states | No migration for the new chain; preserve separation of identities and reject ambiguous authority |
| rust/blackchpok_durable.rs:1–110 and blackchpok_ide/durable_io.py:1–85 | Bounded checked file access, link/reparse checks, same-directory publication and explicit limitations of flush guarantees | Design crash-safe ledger durability and test platform semantics; distinguish user settings write-on-change from required ledger commits |
| rust/blackchpok_chain_client.rs:1–110 | Read-only health/client state must not confer wallet or OWNER authority; revoked/expired session checks | Keep BlackChpok IDE, BlackChpok Wallet and BlackChpok Chain authorization boundaries distinct; do not reuse legacy pinned identities |
| light_node/blackchpok_light/relay_policy.py:1–110 | Scoped admission, authenticated peer binding, expiry, quota and replay controls in RAM; not a complete transport | Apply these invariants to BlackChpok Light Node and BlackChpok Web Node with vetted post-quantum authentication; do not reuse legacy Ed25519 protocol |

Historical sources include synthetic/review-only code. Their presence does not establish production readiness or passing tests. Future work must inspect full relevant modules and tests before implementation. The new chain remains testnet-only until separately authorized.

## Subsequent network reference

See [BlackChpok Adaptive Swarm research](blackchpok_swarm_research.md) for actual STABLE excerpts from historical DHT, directory, transport and relay modules and public prior-art review. No historical SHA-1/Ed25519 identity or public DHT protocol is imported into the new chain.

## Process separation and old-hardware reference

See [deployment architecture](blackchpok_deployment.md) for the historical Python/Rust source excerpts and documentation reviewed for independent service lifecycle, restricted API, identity preservation, old-hardware profiles and read-only public caching. The historical Web Node/legacy publication protocol is not inherited.

## Host lease reference

Reviewed complete STABLE light_node/blackchpok_light/singleton.py, blackchpok_ide/chain_process.py and blackchpok_ide/wallet_process_lock.py at 40d155931fb66121775cc0b65c0cdcb255c8cdd8. Preserve OS lifetime and independent data locks; replace port/path-scoped singleton with fixed role-specific Windows global kernel object. See deployment contract for sources and limits.

## Model resource admission reference

See [automatic model capacity](blackchpok_model_capacity.md) for historical Python/Rust source excerpts, current public runtime references, independent memory budgets and multi-model admission requirements. Historical single-model lifecycle is evidence, not a fixed restriction of the new product.

## Continuous agent reference

See [autonomous agent architecture](blackchpok_agent_architecture.md) for nine historical Python/Rust excerpts, research provenance, virtual context and revision-fenced work requirements. No legacy runtime migration or framework import.

## Model Hub reference

See [Model Hub contract](blackchpok_model_hub.md) for six historical Python/Rust source excerpts, public provider and resource references, and improved capability provenance, admission and resumable download requirements. Historical source inspection is not implementation acceptance.

## Exact Edit reference

See [Exact Edit contract](blackchpok_exact_edit.md) for pinned historical Python/Rust editor, Guardian and agent excerpts, regression fixtures and executed isolated simulation limits. Full relevant review remains required before implementation.

## First Chain Core implementation reference

Rechecked historical transfer ledger and tests, replay and actual Rust historical accounting (including incompatible 21m cap and fee rules). Adopt checked conservation, nonce and atomicity invariants, not legacy financial configuration. Private REVIEW migration drafts are low-trust reference only; manually reviewed PQ candidates require separate acceptance. See [Chain Core](blackchpok_chain_core.md) for pinned paths and evidence.

## Chain Codec reference

Reviewed historical Python transfer/review-wire and wire regression fixtures and historical Rust signature preimage reconstruction at pinned STABLE. Reuse bounded canonical schema and domain binding; no legacy cryptography or old wire compatibility. See [codec](blackchpok_chain_codec.md).

## PQ and verification gate

Reviewed the private historical PQ backend/harness contracts individually (low-trust REVIEW archive, no automatic import). Independent trusted key binding, strict signature sizes and no fallback are relevant; legacy OWNER upgrade and wallet migration are not. Candidate provider remains subject to approval, dependency/target/license review, official vectors and actual tests. Added standalone free public CI gate for Chain only.

## Adaptive Shield reference

Read pinned legacy relay policy/tests, Rust resource observations and Python Guardian integrity/quarantine plus security architecture. Reuse bounds, authenticated connection scope, RAM-only statistics, safe containment and explicit limitations. No legacy protocol or path-based sandbox claim. See docs/blackchpok_adaptive_shield.md.

Review history replay: inspected pinned historical trusted file reads/durability, operation journal and tests, synthetic transfer ledger. Reuse bounded framing, all-or-nothing candidate, exact scope and uncertain-recovery boundaries without copying SQLite or legacy economics. See docs/blackchpok_chain_replay.md.

Checkpoint storage: reviewed historical rust/blackchpok_durable.rs lines 23–86 and 471–477, operation journal and tests; preserve trusted directory, bounded exact reads, create-only/uncertain-state boundaries and honest sync evidence. No imported historical database or platform FFI. See docs/blackchpok_checkpoint_store.md.

Review WAL: re-read historical operation journal/test uncertain-effect handling, durable.rs sync boundary and transfer ledger unique nonce. Reused prepare-before-side-effect and no blind retry invariants, not legacy storage implementation. See docs/blackchpok_review_wal.md.

WAL anchor: inspected pinned historical public-feed external trusted digest/checkpoint and consensus rehearsal untrusted checkpoint boundaries; reused trust separation only. See docs/blackchpok_wal_anchor.md.

WAL segments reuse the canonical first-party record/replay implementation and historical STABLE rust/blackchpok_durable.rs exclusive create/uncertain sync invariants. No historical format imported.

Storage lease: inspected historical rust/blackchpok_durable.rs writer options, native flock and persistent marker behavior; reused native ABI and cooperating-writer boundaries, not historical data formats. See docs/blackchpok_storage_lease.md.

Revision continuity reuses canonical WAL/Inventory/Lease and pinned historical external checkpoint/uncertain outcome invariants. No copied old storage or cryptography. See docs/blackchpok_revision_continuity.md.

Wallet protection: reviewed pinned historical gdrive_vault.py, encrypted_wallet_storage.py and tests/test_2fa_binding_protocol.py. Reuse explicit OAuth consent, encrypted scoped storage and anti-replacement invariants; reject historical TOTP commitment as transaction approval, no legacy key migration. See docs/blackchpok_wallet_protection.md.

Hardware recovery: reviewed pinned STABLE encrypted_wallet_storage.py and tests/test_2fa_binding_protocol.py; preserve independent trusted checkpoints, no plaintext fallback and explicit recovery. Current signed inventory and revision store remain canonical. See docs/blackchpok_hardware_recovery.md.

Consensus quorum: inspected pinned historical blackchpok_ide/consensus_rehearsal.py, reused exact scoped bounded review and independently trusted authority invariants. Historical Rust rehearsal path unavailable at pinned public ref. No old implementation imported.

Review block: re-read pinned STABLE blackchpok_ide/consensus_rehearsal.py exact opening scope, ordered replay and conservation. Reused current admission, quorum and approved provider, no legacy code or economics. See docs/blackchpok_review_block.md.

Vote lock: re-read pinned STABLE tests/test_operation_journal.py interrupted claims and no blind reissue; reuse current block validation, native lease and create-only checkpoint store. See docs/blackchpok_vote_lock.md.

Consensus rounds: pinned historical consensus_rehearsal.py scoped canonical message and opening-state invariants; current quorum, block and vote lock reused. See docs/blackchpok_consensus_rounds.md.

## Distributed compute inheritance review — 2026-12-27

See [pinned distributed compute source inventory and integration contract](blackchpok_distributed_compute.md). Actual historical GPU layer planner, resource observations, verified weight chunks, owner-first admission, CodeMesh task/consent/transfer/evidence contracts, escrow simulator, NEUROMESH and native agent/context/runtime excerpts reviewed. All 765 STABLE blobs inventoried against main's 736; main contains no unique path missing from STABLE. Port useful tested algorithms and negative regressions, not obsolete runtime, cap, keys, transport or genesis. Old source availability is not acceptance.

## Mandatory staged inheritance evidence

For each functional slice, record historical pinned branch/commit and source/test paths, what was actually inspected and what remains unaudited, the current RUST overlap, and the disposition of each relevant capability: reuse compatible Rust, adapt/port useful logic to Rust, defer with prerequisite, or reject with reason. Record destination blackchpok_* module, provenance, regression coverage, exact verification results and remaining physical/security acceptance. Use linked canonical domain documents rather than duplicate reports. Missing or failing old tests are evidence gaps, not grounds to silently discard useful behavior or claim acceptance. Review the historical inventory progressively alongside integrated delivery. Do not modify main/STABLE, import obsolete financial/cryptographic authority or require Python at runtime.

### Native inheritance A

See [distributed compute](blackchpok_distributed_compute.md#native-inheritance-slice-a--implemented-ci-pending) for pinned historical Python/Rust code disposition, destinations, regression scope and pending acceptance. No legacy execution or economics imported.

## 2026-12-28 — owner reconfirmation: IDE, AI Agent and Engine inheritance

Pinned historical STABLE `40d155931fb66121775cc0b65c0cdcb255c8cdd8`, main `143591b59d6bd0758375c6528d3c10d47bda05ee`; active RUST base `e2496b159bc046f1af4b801f16bf549d3a68e706`. Rechecked all three recursive tree inventories (not a complete source audit). Owner explicitly requires preservation and selective implementation reuse, particularly historical visual design, agent behavior and own engine. Chain-first order and scope freeze remain unchanged. The following are actual source excerpts inspected this cycle, not historical test execution or acceptance.

| Area | Pinned implementation and tests inspected | Disposition and existing RUST boundary |
|---|---|---|
| Visual identity and themes | STABLE `blackchpok_ide/theme.py` semantic PALETTES, font scaling and live retheme; `layout_profiles.py` for_window and preferred_chat_width; `tests/test_workspace_dock.py` test_chat_is_left_after_every_workspace_transition, test_slow_chat_events_yield_to_tk_and_preserve_fifo | Reuse semantic palette roles, accessible contrast, responsive profile defaults, persistent user overrides and bounded UI event draining. Existing RUST `src/blackchpok_visual.rs` already extracts original atom, emblem and panel/action primitives from STABLE; `blackchpok_main.rs` and `blackchpok_preferences.rs` hold theme/language/size persistence. Extend this shell, not a new UI. Preserve accepted design, no forced refresh-rate reduction; actual high-refresh, scaling and layout regression acceptance remains open. Do not copy Tk or reintroduce legacy repaint problems. |
| Workspace/editor | main `rust/native_menu/src/blackchpok_workspace.rs` save_checked: explicit authorization, exact preimage, no-op save, durable unique backup, staged write and second preimage check; STABLE dock tests inspected above | Adapt first-party Rust editor/workspace logic and safe async UI behavior into existing IDE; preserve external edit detection, point edits, no write for unchanged buffers, dirty tab protection and chat-scoped layout. Cooperative preimage check is not an OS-level CAS; review original dependencies and tests before reuse. No import of legacy egui workspace wholesale or legacy data migration. |
| Agent | STABLE `rust/blackchpok_agent.rs` step: live ticket and permission checks, exact prompt measurement/output budget, cancellation before and after generation; `blackchpok_ide/agent_runtime.py` bounded deterministic diagnostics; `tests/test_agent_runtime.py` test_numbered_tool_listing_cannot_overwrite_its_source | Adapt agent state machine, typed model actions, task ownership, bounded context, edit review, cancellation, deterministic verification and negative regression cases. Preserve existing approved auto/hybrid modes, Guardian and resource priority. Current RUST `docs/blackchpok_agent_architecture.md` is design, not an implemented runtime. Reuse compatible first-party Rust only after checking queue/tool/verification dependencies and current permissions. |
| Engine | STABLE `blackchpok_ide/native/engine.py` _best_context and _load; `rust/blackchpok_embedded_runtime.rs` exact common-prefix and cache regression, runtime options and checked adapter admission; main `rust/native_engine_bridge.c` CUDA driver probe | Retain model/context ownership, exact token-prefix reuse (never final logits), cancellation, adaptive CPU/GPU/KV allocation, load validation, timings and native driver discovery. Improve approximate placement with actual tensor sizes and measured allocations; no Python, permanent llama.cpp backend, legacy adapter dependency or copied third-party inference math. Existing first-party engine design in agent architecture remains authoritative; native kernel correctness, independent reference outputs and RTX 3060 measurements must be demonstrated. Historical bridge is reference or separately approved comparison only, not the new inference engine. |
| Model Hub and Guardian | STABLE `blackchpok_ide/model_hub.py` source/model metadata and variant helpers; `rust/native_guardian.rs` is only a path adapter to canonical `blackchpok_verification.rs`, not a second Guardian | Reuse model discovery, GGUF selection and bounded worker patterns subject to current artifact/license/privacy/admission gates. Inspect canonical verification implementation and download/resume code plus tests at relevant functional stage; no claim those bodies have been fully audited in this pass. Existing RUST `docs/blackchpok_model_hub.md` is design, not completed Hub. |
| Distributed execution | Existing pinned distributed compute inheritance review above and `chain/src/blackchpok_gpu_fabric.rs` in active RUST tree | Continue recorded CodeMesh/GPU Fabric/NeuralMesh inheritance, preserving resource consent, independently verified receipts, privacy and consensus priority; source presence does not establish all functionality. |

Do not assign completion credit for reading, old implementation existence or documentation. Before each relevant integrated delivery, inspect complete applicable implementations/tests and old failure evidence, map reusable behaviors to existing RUST destinations, carry forward regression cases, record verified outcomes and unresolved gaps. Preserve historical branches and source provenance. This is a clarification of existing requirements, not an expansion or new parallel subsystem. No production, new dependencies, secrets, old ledger or old runtime migration.

## S50 targeted functional inheritance — 2026-12-28

Pinned STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8: actual `blackchpok_ide/theme.py` light/dark semantic palettes and contrast correction for muted text; `rust/native_menu/src/main.rs` semantic egui widget state/black mode handling, historical black-mode regression. Adapt the existing panel/input/editor/hover/active/text/selection roles into current `src/blackchpok_main.rs`, retaining Dark/Light/Black and existing preference format. Add numeric contrast regression (normal text on four opaque widget fills); not a full accessibility/physical rendering test. No new UI framework or dependency. Historical `rust/blackchpok_process.rs` exact installed executable check and `blackchpok_ide/ledger_disk.py` exact predecessor validation inform direct retained service recovery; reuse existing Rust recovery authority rather than porting legacy ledger or launching another role. Agent, Engine, Model Hub, Guardian, CodeMesh, GPU Fabric and NeuralMesh remain mapped to their existing approved stages; no acceptance credit from this targeted UI/service inheritance.

## S51 functional inheritance — context, GGUF and local model inspection

Pinned STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8: actual rust/blackchpok_context_policy.rs (retention/working-window/partition/output admission, reference passage, KV estimates and all original tests), rust/blackchpok_gguf.rs (bounded metadata/tensor-directory parsing, checked GGML extents, GQA geometry and all original tests), rust/blackchpok_embedded_runtime.rs exact common prefix and final-logits regression; blackchpok_ide/model_hub.py is_vision_projector including suffix and alternative spellings; rust/blackchpok_verification.rs protected-component and no-follow/nonblocking local read patterns. Reuse canonical first-party algorithms in src/blackchpok_context.rs and src/blackchpok_gguf.rs with namespaced APIs, refuse unknown actual working window rather than legacy guessed default, scope prefix reuse to a nonzero exact externally established cache identity, adapt file opening and before/after metadata checks, and expose explicit local model inspection in existing agent panel via src/blackchpok_model_hub.rs. Preserve source/test provenance and existing third-party rights; do not import legacy engine adapters or inference dependencies. GGUF directory validation and payload estimates are not tensor-content authentication, supported inference, residency admission or complete artifact-set validation; no automatic load, download, RAM/VRAM claims or mutation. Worker is bounded in parse size, not hard wall-clock/cancellable kernel I/O; user-selected path ancestry trusted, Windows metadata identity best effort. Full Guardian workspace authorization, planner/execution, Model Hub remote discovery/resume, CPU/GPU math and measured hardware fit remain open. Historical ledger/process predecessor and exclusive lease invariants from earlier pinned S49/S50 audit reused for direct pre-publication recovery; no legacy ledger or new network service.

## S52 functional Exact Edit and Guardian inheritance — 2026-12-28

Pinned STABLE `40d155931fb66121775cc0b65c0cdcb255c8cdd8`: reviewed full `rust/blackchpok_exact_edit.rs` algorithms and tests, read/list/preview and security boundaries of `rust/blackchpok_verification.rs` including hardlink, traversal, stale revision and unknown tool regressions, `rust/blackchpok_agent.rs` exact live-ticket/read-bound proposal and cancellation path, `blackchpok_ide/point_edit.py` byte/line invariants and `tests/test_point_edit.py` 7489-case oracle generator. Port compatible first-party Rust exact core into `src/blackchpok_exact_edit.rs` with current names; adapt strictly read-only Guardian observation subset to `src/blackchpok_verification.rs`; connect explicit host-selected editor preview in `src/blackchpok_editor.rs`. No model authority, mutation or durable queue receipt; defer historical write/rollback until separately integrated task authority and durable publication, not discarded. Windows uses historical narrow read-only handle link query; hostile rename/mount/same-user confinement remains unproven. Python source fetched at pinned commit for test-only oracle within existing CI, isolated from package initialization. Historical source reviewed, new Rust tests authored; no historical tests or local Rust compile executed here. Remaining full agent, engine, Guardian verification, physical UI and independent network acceptance.

## S53 functional durable queue inheritance — 2026-12-28

Pinned STABLE `40d155931fb66121775cc0b65c0cdcb255c8cdd8`: inspected `rust/blackchpok_queue.rs` full codec, lease, enqueue/reserve, operation begin/finish/reconcile, staged recovery and actual subprocess-crash regression; `rust/blackchpok_autonomous_policy.rs` pure scheduler and graph/negative tests; `rust/blackchpok_durable.rs` OS writer options, flock, MoveFileExW and fsync; `rust/blackchpok_verification.rs` scoped read ticket and private evidence boundary; `rust/blackchpok_agent.rs` live dispatch and measured-context contract; `tests/test_native_queue_selection_parity.py` historical 8192-case scope selection fixture design. Adapt these existing first-party cores to RUST `src/blackchpok_queue.rs`, `blackchpok_autonomous_policy.rs`, `blackchpok_durable.rs` (reuse current Unix lock), `blackchpok_verification.rs` and existing UI `blackchpok_queue_panel.rs`. New namespace; old profile and legacy data not imported. Historical Rust regressions retained and panel/Guardian regressions added. Python parity for scheduler remains an explicit future CI test, not claimed executed. No mutation, runtime agent, paid inference, data migration or new dependency. Physical power-loss and Windows private ACL verification remain open; local plaintext task metadata is not suitable for secrets. Exact CI pending.

## S54 functional agent, Guardian and runtime profile inheritance — 2026-12-28

Pinned STABLE `40d155931fb66121775cc0b65c0cdcb255c8cdd8`: inspected `rust/blackchpok_agent.rs` complete typed proposal/host review loop and four tests, `rust/blackchpok_verification.rs` mutation/rollback/evidence codec and five negative/integration regressions, `rust/blackchpok_durable.rs` ReplaceFileW/Unix publication, `tests/test_operation_journal.py` interruption, wrong-scope and evidence regression list, `rust/blackchpok_runtime_profile.rs` full typed capability parser/catalog and three tests, and opening portions of `rust/blackchpok_local_model.rs` (host CPU/identity and local transport contract) and `rust/blackchpok_embedded_runtime.rs` (exact bundle requirement, placement/context policy, FFI loader). Adapt into current `src/blackchpok_agent.rs`, `blackchpok_verification.rs`, `blackchpok_durable.rs`, `blackchpok_runtime_profile.rs` and `blackchpok_model_hub.rs`; retain typed decisions and source-byte invariants, default read-only UI, explicit trusted host mutation review, separate rollback, scoped live ticket, no auto-replay. Historical FNV checksum remains only corruption detection; do not assert SHA-256 evidence/authentication or secure sandbox. Defer RAG until its scoped index/embedding dependency, actual native loader until approved verified binary bundle and adapter, server transport until local identity and parser integrated; no fallback to external providers. New tests authored, no local execution. No dependency or production activation.

## S55 historical RAG and native inference — 2026-12-28

Pinned STABLE `40d155931fb66121775cc0b65c0cdcb255c8cdd8`: inspected `rust/blackchpok_rag.rs`, `rust/blackchpok_vector_rank.rs` complete implementations and tests, `rust/blackchpok_embedded_runtime.rs` option policy and generation/token/cache/cancellation loop, `rust/native_engine_bridge.c` header-compiled ABI boundary, `rust/blackchpok_local_model.rs` exact typed action schema/optional reference selector/one-use token preparation, `rust/blackchpok_migration.rs` isolated strict JSON decoder (not migration workflow). Adapted first-party algorithms to current Guardian and queue. Historical runtime loading via environment and bridge hash alone is not accepted as a trusted full bundle admission; no loader or external backend activated. Native-session contract retains exact token, prefix, bounded output and position invariants. Actual trusted local model and embedder remain open. Test fixtures are synthetic only. Preserved original numerical/retrieval/profile regression coverage and added native adapter/loop regressions. No new dependency, production or old code migration; local compiler unavailable.

## S56 native runtime and embedding inheritance — 2026-12-28

Pinned STABLE `40d155931fb66121775cc0b65c0cdcb255c8cdd8`: inspected full `rust/native_engine_bridge.c`, `rust/native_engine_bridge/CMakeLists.txt`, `rust/blackchpok_embedded_runtime.rs` ABI binding/load/tokenize/decode/cache and cancellation, `blackchpok_ide/native/engine.py` `_embedding_scope` and `_embed_locked`, `blackchpok_ide/native/_bindings.py` exact symbol names, `blackchpok_ide/native/embeddings.py` model revision/pooling/normalization and bounded batch contracts. Reuse historical V4 functions as V5 candidate with isolated mean pooling, explicit extra memory, no plugin scanning or shared KV fallback. Reject old bridge-only hash and environment approval; use OS SHA-256 complete pinned inventory and separately pinned model, no homemade crypto. C ABI is compiled against exact external reviewed headers/archives only; unavailable in current environment. Windows system32-only import search is not proof of transitive trust; trusted host gate remains deliberately unreachable from product UI/model. New native session directly implements existing engine and RAG traits; no fake product inference. Preserve GPU/MoE policy as review-only until actual backend admission; non-Windows loader deferred. New focused regressions pending. No new dependency or production.

## S57 Guardian cryptographic evidence inheritance

Inspected pinned STABLE `40d155931fb66121775cc0b65c0cdcb255c8cdd8` `rust/blackchpok_verification_compiler.rs` receipt/source SHA-256 binding and empty/abc/1000-byte vectors, plus existing inherited queue and Guardian journal/restart tests. Reuse current OS SHA-256 provider rather than historical custom implementation. Full digest of complete evidence record is persisted with exact operation claim before edit; V1/V2 records retain absent digest and cannot silently grant rollback. Exact source/receipt identity and independent recovery review retained. No cryptographic signature or malicious-profile authentication claim. No compiler execution authority added.

## S58 historical Guardian compiler inheritance

Pinned STABLE `40d155931fb66121775cc0b65c0cdcb255c8cdd8` `rust/blackchpok_verification_compiler.rs`: examined typed error/location/suggestion parser, exact source SHA-256 receipt, deterministic additive E0384 repair and historical Docker preflight/cleanup. Reused parser and atomic exact suggestion logic, replaced historical image identity by explicitly admitted compiler+isolation profile digest, rejected Docker/Python harness and custom hash implementation. Historical container runner, offline dependency trial and environment approvals not copied; no replacement unconfined process execution. Synthetic backend tests only. Native OS isolation and real compiler acceptance pending.

## S59 native Guardian isolation inheritance

Historical STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8 `rust/blackchpok_verification_compiler.rs` lines 399–445 and 543–592 inspected: retain exact bounded input/output, timeout, durable pre-dispatch fence and verified termination, replace Docker invocation with Linux Landlock and seccomp native candidate. Kernel Landlock UAPI https://docs.kernel.org/userspace-api/landlock.html and Rust compiler metadata/JSON arguments https://doc.rust-lang.org/rustc/command-line-arguments.html consulted. Existing queue writer lease and OS SHA-256 reused. No old migration harness, container or runtime dependencies. No claim that source screening replaces isolation; OS and complete toolchain trust remain independent gates.

## S60 Windows compiler inheritance

Revisited historical STABLE `40d155931fb66121775cc0b65c0cdcb255c8cdd8` `rust/blackchpok_verification_compiler.rs` lines 420–445 bounded process I/O/cancel lifecycle and S59 native receipt/parser. Reuse current queue lease, durable fence, SHA-256 provider and typed receipt conversion. Windows native API contracts reviewed against Microsoft Learn AppContainer launch, UpdateProcThreadAttribute, CreateProcessW, token information and Job Object limits. Use LPAC with explicit handle/job list, not historical Docker, no copied container runner. No broad ACL or security exemption provisioning.

## S61 exact metadata publication inheritance

Rechecked historical STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8 rust/blackchpok_verification_compiler.rs lines 420–445 bounded process lifecycle and current S59/S60 code. Exact upstream rustc 1.88.0 compiler/rustc_metadata/src/fs.rs confirms temporary metadata subdirectory and rename. Linux kernel Landlock https://docs.kernel.org/6.8/userspace-api/landlock.html documents REFER/EXDEV. Reuse same sandbox and existing compiler evidence path; restrict REFER to scratch only. No broad /tmp grant, disabled checks, old Docker runner, extra dependency or synthetic compiler pass. Retain real fixture and add kernel cross-boundary regression.

## S62 native acceptance and current retrieval inheritance

Inspected pinned STABLE `40d155931fb66121775cc0b65c0cdcb255c8cdd8` `rust/blackchpok_rag.rs` search/revalidation, `rust/blackchpok_agent.rs` retrieve/step and historical embedded runtime token/cache interface. Current RAG search still validates complete indexed source before ranking; additionally retire prior retrieval on failed search and recheck exact excerpt ranges just before native prompt. Reuse existing synthetic native session and actual Linux metadata sandbox. Windows exact stdin validation reuses guarded read; official API references https://learn.microsoft.com/windows/win32/api/winnt/ne-winnt-token_information_class and https://learn.microsoft.com/windows/win32/secauthz/implementing-an-appcontainer. No old Docker/Python runner copied or V5 execution claim.

## S63 exact native model acceptance inheritance

Revisited pinned STABLE `40d155931fb66121775cc0b65c0cdcb255c8cdd8` `rust/blackchpok_embedded_runtime.rs` generate_observed and `rust/blackchpok_runtime_profile.rs` review-only geometry/placement. Retain exact token/cache/permission contracts and existing bounded GGUF parser/OS SHA provider; parse pinned model metadata from retained original revision rather than reopening pathname. Added opt-in ignored native physical acceptance fixtures only. Microsoft documented AppContainer launch and token contract reviewed; no relaxation of existing fail-closed LPAC verification. No historical server runner, Docker, Python runtime, dependency or automatic admission copied.

## S65 — transport pin retention

S65: reuse BlackChpokRecoveryAnchorStore for a concrete local transport pin retention adapter, binding network, policy and authority public key via domain-separated approved SHA-384, explicit initialization, disjoint private roots, exact externally retained revision/digest on restart, consecutive CAS and file+directory synchronization. New isolated TLS regression uses real signed pin records, real filesystem CAS, simulated lost acknowledgement after durable CAS, stop, stale/wrong-scope rejection and exact restore. No physical independence, power-loss or remote authority claim. Linux/macOS only; Windows explicitly rejects this adapter because verified directory durability is unavailable. Existing volatile policy and production manifests unchanged. Caller remains trusted to validate signed pin record and retain exact receipt independently; no live endpoint. Historical STABLE rust/blackchpok_chain_client.rs blackchpok_authenticate_current_revision_envelopes and current BlackChpokHistoryRetention reviewed, reused existing storage, no new crypto primitive. Exact S63 CI remains separate; new targeted Platform/TLS CI required for changed code. Independent Rustls audit, separately administered authority, Windows LPAC and V5 physical acceptance remain blocked.

## S66 — durable transport and native isolation

Historical STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8 `rust/blackchpok_verification_compiler.rs` lines 420–445 inspected for bounded process lifecycle. Current scoped-owner revocation fixture reused in S65 durable CAS test, no duplicated runtime or wire format. Native loopback query uses documented Microsoft Win32 interface https://learn.microsoft.com/windows/win32/api/netfw/nf-netfw-networkisolationgetappcontainerconfig and LPAC contract https://learn.microsoft.com/windows/win32/secauthz/implementing-an-appcontainer; fixed System32 DLL load and documented heap cleanup, no firewall modification or shell. Existing names reused. Physical concurrent administrative changes, ACLs, broker and kernel trust remain external gates.

## S67 — existing native boundaries

S67 adds one actual read-only FirewallAPI loopback policy regression on Windows x64, not just an artificial list; no system policy, ACL or AppContainer profile modifications. The real query must succeed and the dedicated compiler SID must not be exempt. Added native V5 exclusive-session lifetime regression without loading a DLL and recheck cancellation immediately after ABI binding before beginning blocking model load. Historical STABLE rust/blackchpok_embedded_runtime.rs lines 1–100 and rust/blackchpok_verification_compiler.rs lines 420–445 inspected; retain existing native session and isolated process lifecycle. Actual V5 inference, physical LPAC, independent Rustls review, external signer/pin/retention and listener remain blocked. Existing targeted Windows x64 marker only, normal Linux checks; no TLS rerun because transport paths unchanged. No new dependency, production, cap or scope change. No local Rust compiler. Microsoft API contract: https://learn.microsoft.com/windows/win32/api/netfw/nf-netfw-networkisolationgetappcontainerconfig. No new module or invention name; existing BlackChpok Guardian and Native Runtime V5 retained.

## S68 physical dependency inventory

S68 is an acceptance handoff only, not a new runtime revision. Inspected complete recursive Git trees of S67 and historical STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8 (neither truncated): no checked-in V5 DLL, .lib/.a archives, llama.h, ggml-backend.h or GGUF. Historical bridge/CMake contract uses reviewed external headers/libraries; current CMake requires reviewed static archives. Cannot substitute historical shared DLLs, infer current exact ABI from filenames or manufacture an independent pin. Real V5 assets and Windows LPAC provisioned test profile, external security/legal review and independently administered authority remain blockers. No runtime modification, extra CI, new dependency, real data, cap change or production. See exact host-only commands in blackchpok_agent_architecture.md. Read-only system API test is not proof of running an LPAC child.
 
## S77 — bounded shared frame allocation (2026-12-29)

Historical STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8 light_node/blackchpok_light/review_wire.py (f86ee90d41d81b14a37513cb390720d37d5b8952), review_channel.py (e8191b1d5ff45db4a7f3321c0482f59a1e95d870), and light_node/tests/test_review_wire.py (820e4fbe935ecb23fbf6fc1f3793b3607803c07f) inspected. Reuse strict 4-byte big-endian length, reject oversized before body, preserve caller-owned deadline and close-on-error policy; no old Python crypto or network implementation port. Current shared src/blackchpok_role_wire.rs (9c4981da1c1526fcbe33ba981ab6e626abaada62), crypto/src/blackchpok_role_protocol.rs (429c779a889d4175ff65b52fdfd364bd2984db92), history exchange and archive command callers inspected. Existing bounded reader allocated/zero-filled entire declared length before a single body byte arrived. Change to 8 KiB scratch reads and fallible geometric Vec growth capped at declared frame length after complete chunks arrive. Clean EOF, truncated input, Interrupted, zero/oversize and exact framing semantics retained; no protocol bytes, cap, authorization, signature, timeout or receipt changes. Actual allocator may round capacity; not a global memory quota or OS OOM guarantee. New shared regressions cover fragmented/interrupted read, 8192 boundary, adjacent frames, clean EOF, huge declared length without body, oversized rejection before body, and truncated final chunk. Rust compiler unavailable locally; tests pending on focused Platform and TLS CI because both consume this file. No native bridge changes, no new dependencies.

## S78 — preserve cancellation across measurement

Historical STABLE rust/blackchpok_local_model.rs (503e73382bdb828224328ad9432f56db43de203c) and current src/blackchpok_agent.rs (8ef8475a666f97606c60e393f8afb2d38cd1d424) reviewed; existing stop-aware generation and queue recovery fence reused for measurement before error/budget processing. Deterministic regression covers cancellation and durable recovery without workspace changes. Native review and structured CTest report correction in agent architecture S78. No legacy server, new dependency, consensus, cap or TLS provider change.
