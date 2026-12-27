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
