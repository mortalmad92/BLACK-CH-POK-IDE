# BLACK CH·POK IDE — RUST

Development version: **0.1.0-dev.3** (not a stable release). See [CHANGELOG.md](CHANGELOG.md) for product changes and [progress](docs/blackchpok_progress.md) for verified acceptance. IDE, Chain and Light Node use one coordinated product version; protocol compatibility remains independently governed.

New first-party Rust product foundation. Official blockchain: **BlackChpok Chain**. Native token: **$CHPOK** (symbol CHPOK). Additional independently identified tokens on the same chain are a required protocol capability; nothing has been issued or activated.

The presentation-only shell preserves existing artwork and UI primitives from STABLE commit `40d155931fb66121775cc0b65c0cdcb255c8cdd8`, `rust/native_menu/src/main.rs`. It is not full visual or functional parity. The old Python runtime, migration engine, wallet, chain, filesystem editing and AI services are not included. Empty panels are presentation surfaces, not implemented services.

See [contributor rules](AGENTS.md), [protocol requirements](docs/blackchpok_protocol.md) and [handoff](docs/blackchpok_handoff.md). First-party filenames use `blackchpok_` except established tool/legal conventions and the owner-approved main executable name `blackchpok.exe`. Current visual backend is eframe 0.33.3 pending a verified first-party replacement.

Build: `cargo check --locked`; tests: `cargo test --locked`; development run: `cargo run --locked --bin blackchpok`. Rust 1.88+. See the exact CI evidence and acceptance gates in [progress](docs/blackchpok_progress.md). STABLE and main remain reference branches. The following historical design notes are not a current release claim.

## Language packs and continuity

The current shell uses shared UTF-8 language maps under `languages/en` and `languages/uk`. Copy an existing folder to `languages/it`, edit only the values and restart to add Italian. Release maps belong beside the executable. See [language instructions](docs/blackchpok_languages.md), [AI continuity](docs/blackchpok_ai_continuity.md) and [legal baseline](docs/blackchpok_legal.md). No additional dependency is used for language loading.

## Autonomous preferences

Fresh profiles use English. BlackChpok Preferences automatically saves language, theme, panel visibility and dimensions, window size and maximized state. See [preference contract](docs/blackchpok_preferences.md). Complex under the hood, simple on the outside.

## BlackChpok Chain supply and scale

Owner-approved maximum native issuance: **777,000,000 $CHPOK**. No actual issuance or genesis activation. See [protocol](docs/blackchpok_protocol.md) and [numerical scale research](docs/blackchpok_network_simulation.md).

## Independent native applications

The intended deployment comprises BlackChpok IDE, BlackChpok Chain and BlackChpok Light Node as three independently installable native executables. Start on the owner's PC, add the older second PC as a CPU-only light node, and use the existing website for the read-only BlackChpok Explorer and retained verified cache, plus optional isolated encrypted discovery rendezvous. Chain, IDE and Light Nodes independently participate in [BlackChpok Discovery](docs/blackchpok_discovery.md) through DHT and peer exchange; future Android/iOS clients will reuse the same protocol and portable core. See [deployment requirements](docs/blackchpok_deployment.md). The separate Chain/Light Node binaries now provide explicitly gated native review operations; the IDE includes supervised review and Device Service cabinets. Live authenticated service attachment and production BlackChpok Secure API acceptance remain open.

Windows release: `blackchpok.exe`, `blackchpok_chain.exe`, `blackchpok_light_node.exe` in the application root, launched directly without BAT/CMD files or mandatory scripts. The existing IDE Cargo binary target is `blackchpok`; other executables and release packaging are pending. Linux/macOS packaging decisions remain open.

Planned startup settings: manual BlackChpok IDE launch starts all three installed/eligible applications by default, or only Chain + IDE / IDE alone according to saved preference. Each application has a separate consented Windows autostart control; Windows-started IDE does not override those controls. See the [startup contract](docs/blackchpok_deployment.md#independent-launch-preferences-owner-clarification).

Strict host policy: one instance per application role. The Windows IDE entrypoint uses a native global host lease (implementation unverified); Chain and Light Node must reuse the adapter when implemented. Other OS adapters and physical acceptance remain pending.

## Isolated BlackChpok Chain Core

The first native accounting library is under `chain/`, with no third-party dependencies and no IDE dependency. It is an in-memory execution component, not a running blockchain. Native issuance is locked. See [scope and verification](docs/blackchpok_chain_core.md). Run `cargo test --manifest-path chain/Cargo.toml --offline` in a Rust 1.88+ environment. Compilation and actual tests are pending; no released Chain executable.

Chain accounting and codec passed 24 tests on Windows and Linux, debug and release (96 executions, CI run 51640006053). The standalone lockfile is committed. Signed-review admission is implemented-unverified, with a mandatory trusted verifier contract and no concrete crypto provider yet; see [admission](docs/blackchpok_chain_admission.md).

The prior 32-test Chain suite passed Windows/Linux debug/release (CI 51640929750). [Adaptive Shield](docs/blackchpok_adaptive_shield.md) adds a std-only bounded local ingress guard, with 39 tests authored in total; new CI pending. General OS malware protection and real PQ authentication remain acceptance gates.

Adaptive Shield and admission passed 39 tests on Windows/Linux debug/release (CI 51643893331). Independent [ML-DSA oracle](docs/blackchpok_mldsa_oracle.md) passed 15 local cryptographic checks on synthetic data; real Rust provider integration and approval remain pending.

Windows, Linux and macOS are mandatory concurrent targets for all three native programs. The shared [BlackChpok Crypto](docs/blackchpok_crypto.md) crate integrates the owner-approved local AWS-LC-RS 1.20.0 ML-DSA-65 verifier. Four-target CI (including Intel and Apple Silicon macOS) now covers Chain and adds provider and existing IDE shell checks. New CI and exact provider/IDE lock audits pending; no released native apps claimed.

Discovery scope is Internet-only: DHT, peer exchange, bounded gossip, independent configured/community/DNS seeds, optional website and signed HTTPS bootstrap manifests, scoped cache and invitations. NAT traversal and consented free/volunteer relays are separate transport mechanisms; Tor/I2P are optional reviewed privacy transports. No LAN probing, Bluetooth or Wi-Fi Direct, mandatory paid service or automatic privacy downgrade. Implementation pending; [requirements](docs/blackchpok_discovery.md).

Native Windows ARM64 (`aarch64-pc-windows-msvc`) added to the public CI matrix alongside Windows/Linux x64 and both macOS architectures. ARM64 results and complete platform acceptance pending. [Platform requirements and evidence](docs/blackchpok_crypto.md).

Six native 64-bit targets (Windows/Linux x64 and ARM64, macOS Intel/Apple Silicon), plus separate Chain-only source portability checks for 16 additional target triples. See [platform coverage](docs/blackchpok_platforms.md) for exact evidence and limitations. No claim of full application support for cross-check-only targets.

Committed actual matching CI-generated Crypto and IDE lockfiles. [Bounded review-history replay](docs/blackchpok_chain_replay.md) reconstructs a fresh candidate through signed admission, with optional approved-provider SHA-384 binding to a separately trusted digest. 45 Chain and 6 Crypto tests authored, CI pending. Not durable storage or production recovery.

[Immutable review checkpoint storage](docs/blackchpok_checkpoint_store.md) adds bounded create-only disk candidates and independently authenticated digest/signed replay save/restore. Prior Chain replay 45/45 passed on six native targets; new tests pending. No live WAL, automatic rollback or physical power-loss guarantee.

[BlackChpok Review WAL](docs/blackchpok_review_wal.md) adds an isolated bounded append-only signed journal, SHA-384 link and sync-before-accounting commit, with exact trusted-head recovery and fail-closed uncertain writes. New tests pending; independent durable head authority and physical crash acceptance remain required.

[BlackChpok WAL Anchor](docs/blackchpok_wal_anchor.md) adds independent signed scope/head verification before review WAL recovery, with externally trusted exact revision and separate authority. Five new Crypto tests authored (19 total), CI pending; no production finality or durable freshness claim.

[Bounded WAL segment rotation](docs/blackchpok_wal_segments.md) preserves the global hash chain and verifies exact independently anchored history across retained files. 24 Crypto tests authored; new CI pending. Durable inventory and production storage remain open.

[WAL inventory](docs/blackchpok_wal_inventory.md): bounded signed layout and create-only candidate storage, new tests pending.

[Native storage lease](docs/blackchpok_storage_lease.md): exclusive cooperating review storage and leased signed inventory recovery, six new tests authored, CI pending. No production storage or consensus acceptance.

[Revision continuity](docs/blackchpok_revision_continuity.md): exact certificate identity and prefix-checked successor validation under storage lease. Three new Crypto tests authored, CI pending; external durable monotonic authority remains required.

[Revision Store](docs/blackchpok_revision_store.md) adds separate create-only acceptance log and ordered publication under both storage leases; three new tests authored, CI pending. Not a hardware monotonic counter or production finality.

[Wallet protection](docs/blackchpok_wallet_protection.md): planned mandatory encrypted remote recovery enrollment and independent transaction authorization for spend-capable wallets. No mandatory specific vendor, cloud consensus dependency, live financial activation or plaintext key backup.

Revision Store supports explicit recovery of a complete interrupted inventory candidate, retaining exact identity/prefix checks and create-only publication. Two tests authored; see docs/blackchpok_revision_store.md. No automatic adoption or production recovery guarantee.

[Hardware wallet and offline recovery](docs/blackchpok_hardware_recovery.md) requirements include non-exportable device keys and verified encrypted offline archive/key-file backups. Actual device compatibility and implementation pending.

Revision publication has four private deterministic failure-test boundaries and two new tests for restart/reconciliation and torn authority records. Previous recovery CI passed all six native targets; new tests pending. See docs/blackchpok_revision_store.md.

[Review consensus quorum](docs/blackchpok_consensus_quorum.md): canonical pinned membership and bounded exact ML-DSA-65 certificate verification, six tests authored; no production BFT/finality yet.

[Review block execution](docs/blackchpok_review_block.md) adds canonical state commitments, bounded signed block evaluation and exact quorum-bound volatile acceptance. Five new tests authored, CI pending; no production finality.

[Review vote lock](docs/blackchpok_vote_lock.md) adds durable exact-statement reservation and independently confirmed signing gate. Four new tests authored, CI pending; no production signer or BFT round protocol.

[Review consensus rounds](docs/blackchpok_consensus_rounds.md) adds authenticated bounded timeout quorum and deterministic proposer scheduling; no automatic vote unlock, production BFT or durable round state. Five tests authored, CI pending.

Explicit round reconstruction verifies the independently retained ordered timeout certificates in a private temporary context, then checks the durable reservation at the final round before exposing the restored scheduler. A fifth test covers restoration at round two, missing/reordered certificate history and the retained lock. No durable certificate archive or independent freshness proof is added.

[Review Round Store](docs/blackchpok_round_store.md): exact identity recovery and create-only signed timeout history, two tests authored; CI pending. External freshness and production BFT remain open.

[Review Block Store](docs/blackchpok_block_store.md): durable create-only quorum block history, exact independent identity recovery, shared bounded read. Three new tests authored, CI pending; no production finality.

[Consensus Recovery](docs/blackchpok_consensus_recovery.md) adds exact block/round/vote recovery and cross-history consistency under existing leases, two tests authored, CI pending. [Engineering progress rubric](docs/blackchpok_progress.md) records provisional weighted maturity, not release certification.

[BlackChpok Mobile](docs/blackchpok_mobile.md) defines optional Android/iOS companion requirements. Signed recovery confirmation extends existing Consensus Recovery with exact independent scope and ML-DSA-65 verification before archive access; three tests authored, CI pending. No mobile implementation or production activation.

[Recovery Journal](docs/blackchpok_recovery_journal.md) persists signed recovery confirmations under exclusive lease with exact external head and conservative metadata transitions. Two tests authored, CI pending. No standalone anti-rollback backend or production finality.

Recovery Journal supports exact signed extension replication and explicit single orphan reconciliation with independent prior/successor heads and same-handle checked resync. No automatic repair or external freshness proof; new tests pending.

[Recovery Freshness](docs/blackchpok_recovery_freshness.md) adds single-use scoped head challenge and signed local-floor comparison. Three tests authored, CI pending. Independent durable authority remains necessary.

Recovery Journal offers an authority-side review-next gate comparing actual verified archive prefixes and requiring pending proposal bytes before producing an exact signing message. Two tests authored, CI pending; existing trusted direct APIs and independent external anchor boundary remain.

Recovery Journal now offers a reviewed authority signing/publication path that retains archive leases through signature verification and local sync. Two new tests authored, CI pending. Independent retention and protected signer host remain mandatory.

Recovery Journal adds a host-owned authority facade with exact independent-head checks, compare-and-set retention and readback before certificate release. External anchor backend remains unimplemented; two tests authored, CI pending.

Recovery Authority can retrieve an already independently retained exact confirmation after a lost response, without signing again or adopting an unconfirmed suffix. Platform CI isolates exact revisions; three new tests versus the prior RUST HEAD, pending CI.

[Recovery Anchor Store](docs/blackchpok_recovery_anchor_store.md): concrete protected disk-backed retention, exclusive CAS and exact floor recovery. Three tests authored; CI pending. No remote backend or physical anti-rollback guarantee.

[Consensus Phases](docs/blackchpok_consensus_phases.md) adds isolated Prevote/Precommit and NIL/block evidence with bounded distinct-validator collection. Two tests authored; CI pending. No production phase signing or finality.

[Phase Lock](docs/blackchpok_phase_lock.md) adds durable conservative one-parent phase reservations with exact external head, verified evidence replay and no NIL unlock. Two tests authored; CI pending. Not full BFT finality or liveness.

BlackChpok Phase Review accepts isolated review blocks only after exact same-round Prevote and Precommit certificates and deterministic state execution. Three tests authored, CI pending; no production finality or durable phase archive.

[Phase Block Store](docs/blackchpok_phase_block_store.md) adds bounded create-only dual-phase archive with exact replay and sync before logical acceptance. Three tests authored, CI pending; independent retention and cross-parent signer coordination remain open.

Phase Archive Authority gates dual-phase archive receipts and read-only state on protected scoped anchor retention; three tests authored, CI pending. Separate-device deployment and full BFT remain open.

Phase Signer Authority binds durable phase reservations and retained parent changes to a single monotonic signer anchor. Two tests authored, CI pending. Trusted local review only.

Phase Lock accepts bounded authenticated mixed precommit evidence for conservative round advance without unlocking. Three adversarial regression tests authored, CI pending; full scheduler and distributed finality remain open.

Phase Scheduler owns the retained signer facade and enforces monotonic local timeouts before NIL/mixed phase transitions. Two tests authored, CI pending. Full network coordination remains open.

Phase Ingress adds fixed-size vote frames, separate bounded two-phase inbox and reusable Shield quotas before cryptographic verification. Three tests authored, CI pending; authenticated transport remains open.

Phase Stream Ingress charges vote quotas before fixed-frame assembly, bounds concurrent partial frames and enforces absolute monotonic deadlines. Three tests authored, CI pending. Actual authenticated transport remains open.

[Phase Transport](docs/blackchpok_phase_transport.md) owns bounded nonblocking vote readers and the existing Shield lane; four tests authored, CI pending. Standard encrypted transport backend remains open.

Phase Transport now also queues one outbound signed vote per session, bounded writes and flush, absolute deadlines and explicit backpressure. Three tests authored; CI pending. TLS backend not approved or integrated.

Phase Transport now supports bounded coalesced readiness batches and isolates failed channels; three tests authored, CI pending. TLS dependency approval remains open.

A bounded test-only three-node phase exchange exercises mixed round recovery, durable lock replay and matching dual-quorum state through Phase Transport. One integration test authored, CI pending; no TLS or live consensus claim.

Owner-approved conditional Rustls evaluation is isolated in `review/blackchpok_tls_probe`: pinned PQ mutual TLS tests and six-target dependency audit workflow. No production dependency change; verification pending.

TLS probe passed six native targets; [exact dependency evidence](docs/blackchpok_tls_dependencies.md) retains Cargo lock and strict RustSec audit gate. Tampered ciphertext regression authored; new CI pending.

Retained TLS graph passed native tests and RustSec scan. Private bounded handshake gate prototype adds three real loopback regressions; CI pending. Production integration remains gated.

TLS Handshake Gate passed six native targets and RustSec; isolated handshake pool bounds pending gates and construction attempts before TLS allocation. Three tests authored, CI pending.

TLS Handshake Pool passed six native targets and RustSec; isolated TLS application channel adds bounded bidirectional plaintext/record I/O after verified handoff. Three tests authored, CI pending; Phase Transport integration remains open.

TLS Channel passed native CI. Isolated encrypted phase transport integration adds two genuine signed-vote loopback regressions and a constrained Cargo local-path lock transition; new CI pending. Production dependencies unchanged.

Encrypted Phase Transport integration passed six native targets and RustSec. Retained the exact Cargo-generated integration lock; independent TLS read readiness fixes write-first blocking in the review channel. One regression authored, CI pending; no production activation.
