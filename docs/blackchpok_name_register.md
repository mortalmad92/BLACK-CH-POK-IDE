# BlackChpok name register — RUST

Owner naming standard, 2026-12-24. Internal identifiers are namespaced to avoid collisions within the project. This register does not establish worldwide uniqueness, patent novelty or registered trademark rights.

| Name | Scope | Status / provenance |
|---|---|---|
| BlackChpok Chain | New Layer 1 blockchain | Owner-approved product name; not implemented |
| $CHPOK / CHPOK | Native asset display / machine symbol | Owner-approved; not issued |
| BLACK CH·POK IDE | Desktop product | Established product name |
| blackchpok_main | Rust binary source | Existing visual shell, renamed |
| blackchpok_visual | Visual primitives module | Existing first-party source extracted from STABLE 40d1559 |
| BlackChpokTheme | Visual theme type | Existing first-party type, renamed |
| BlackChpokVisualFoundation | Shell state type | Existing first-party type, renamed |
| blackchpok_run | Product entry implementation | Extracted from required Rust main |
| blackchpok_visuals / blackchpok_label / blackchpok_toggle | Owned UI methods | Renamed existing behavior |
| blackchpok_atom_icon / blackchpok_emblem / blackchpok_quick_action / blackchpok_panel_icon / blackchpok_language_button | Owned visual functions | Renamed existing behavior |
| BLACKCHPOK_ICON_SIZE | Icon dimension constant | Renamed existing constant |
| blackchpok_tests | Rust test module | Local to each source module |

## Exceptions and provenance

Rust requires `main`; Default requires `default`; the current eframe App trait requires `update` and defines `clear_color`. External API methods, standard algorithms (including NIST PQC), platform APIs, license names and required protocol identifiers keep their original names and attribution. Struct fields, enum variants and local names remain scoped and descriptive. Existing project artwork/code provenance is preserved. External name clearance has not been performed. New inventions must be assessed on their technical substance, not on renamed third-party code.

## Localization and continuity additions

- `blackchpok_language`, `BlackChpokLanguage`, `BlackChpokLanguages`: first-party language registry and bounded text parser.
- `blackchpok_language.txt`: canonical per-locale map filename; locale folder names use standard language codes, not the project prefix.
- `BLACKCHPOK_AI:`: project-owned searchable source-comment convention; not an external protocol or claim of invention.
- `BLACKCHPOK-I18N`, `BLACKCHPOK-UI-SHELL`, `BLACKCHPOK-VISUAL`: stable source marker IDs. Owned functions, methods, constants and translation keys use the required project namespace.

## Official product names and preferences

- BlackChpok Light Node, BlackChpok Explorer, BlackChpok Web Node, BlackChpok IDE, BlackChpok AI Agent (UA: BlackChpok AI-агент), BlackChpok Wallet: owner-directed full names; proposed components except the existing presentation shell. Historical BLACK CH·POK IDE artwork/branding retained.
- BlackChpok Preferences / `blackchpok_preferences` / `BLACKCHPOK-PREFERENCES`: first-party local preference module and stable marker; no claim of worldwide name clearance.

## Proposed BlackChpok Chain research modules

- blackchpok_chain_consensus, blackchpok_chain_propagation, blackchpok_chain_execution, blackchpok_chain_checkpoint: proposed internal module names only, not implemented or claims of technical invention. See [architecture research](blackchpok_architecture_research.md) for external idea provenance.

- BlackChpok Adaptive Swarm / `blackchpok_adaptive_swarm`: working name for proposed peer discovery and verified progressive dissemination optimization. Research only; no implemented module, trademark clearance or patent novelty established. See [research](blackchpok_swarm_research.md).

- BlackChpok Resilience / `blackchpok_resilience`: proposed fault-tolerance and recovery architecture, working name only; no implementation, novelty or trademark claim. See [research](blackchpok_resilience.md).

- BlackChpok Secure API / `blackchpok_secure_api`: proposed versioned process interface with Chain-side authority and OS-authenticated IPC; working name, not implemented or a cryptographic invention. Windows binary targets `blackchpok` (BlackChpok IDE), `blackchpok_chain`, `blackchpok_light_node` (`.exe`) are owner-required deployment architecture, not released binaries. The exact `blackchpok.exe` name is an explicit owner-approved exception to the first-party filename prefix rule. The Cargo package name `blackchpok-ide` and product name BlackChpok IDE remain unchanged. See [deployment](blackchpok_deployment.md).

- BlackChpok Host Lease / `blackchpok_host_lease` / `BLACKCHPOK-HOST-LEASE`: Windows lifecycle adapter with fixed role-specific global kernel names. Standard OS mutex, not a novelty claim. IDE integration implemented-unverified; other roles pending.

- `blackchpok_model_capacity.md`: canonical requirements for automatic model residency and admission; no implemented runtime module or invention claimed.

## Proposed autonomous agent modules

- BlackChpok Engine (`blackchpok_engine`), BlackChpok Context (`blackchpok_context`), BlackChpok Memory (`blackchpok_memory`), BlackChpok Planner (`blackchpok_planner`), BlackChpok Tools (`blackchpok_tools`), BlackChpok Guardian (`blackchpok_guardian`): working names for shared first-party modules, not separate executables, implemented components or trademark/novelty claims. Guardian continues the historical first-party concept. See [architecture](blackchpok_agent_architecture.md) for provenance and boundaries.

- BlackChpok Model Hub (`blackchpok_model_hub`): proposed autonomous IDE catalogue/download/admission module, continuation of historical Hub concept; no implemented new module or trademark claim. See [contract](blackchpok_model_hub.md).

- BlackChpok Exact Edit (`blackchpok_exact_edit`): historical first-party name, retained for default localized editing and incremental file authoring. New implementation pending; see [contract](blackchpok_exact_edit.md). No novelty claim.

- BlackChpok Chain Core (`blackchpok_chain_core`, `BLACKCHPOK-CHAIN-CORE`): deterministic multi-asset accounting library, tested in standalone CI. Package name `blackchpok-chain-core` follows Cargo conventions; chain/Cargo.toml is a tooling exception. Public Rust types and operations retain BlackChpok prefixes. Internal asset ID is not a final protocol digest. See [scope](blackchpok_chain_core.md).

- BlackChpok Chain Codec (`blackchpok_chain_codec`, `BLACKCHPOK-CHAIN-CODEC`): tested canonical unsigned binary review format, distinct domain, no production signature protocol or novelty claim. See [codec](blackchpok_chain_codec.md).

- BlackChpok Chain Admission (`blackchpok_chain_admission`, `BLACKCHPOK-CHAIN-ADMISSION`): tested fixture-based signed-review framing and trusted-provider admission boundary, no integrated crypto provider or live authority. See [admission](blackchpok_chain_admission.md).

- BlackChpok Adaptive Shield (`blackchpok_adaptive_shield`, `BLACKCHPOK-ADAPTIVE-SHIELD`): owner-approved local deterministic defensive policy, first ingress slice tested. Standard token buckets and bounded fault cooldown, not cryptographic invention or general antivirus. See [contract](blackchpok_adaptive_shield.md).

- BlackChpok ML-DSA Oracle (`blackchpok_mldsa_oracle`, `BLACKCHPOK-MLDSA-ORACLE`): development-only independent message/signature interoperability probe, not a new cryptographic primitive or a production provider. See [oracle](blackchpok_mldsa_oracle.md).

- BlackChpok Crypto (`blackchpok_crypto`, `BLACKCHPOK-CRYPTO`) and Chain Crypto adapter (`blackchpok_chain_crypto`, `BLACKCHPOK-CHAIN-CRYPTO`): implemented-unverified first-party integration of owner-approved AWS-LC-RS 1.20.0, standard ML-DSA-65 not original cryptography; crate manifest naming tooling exception. See [crypto](blackchpok_crypto.md).

- BlackChpok Discovery (`blackchpok_discovery`, `BLACKCHPOK-DISCOVERY`): owner-approved shared Adaptive Swarm peer-discovery architecture (PROPOSED, implementation pending); DHT, peer exchange, active Chain/IDE/Light Node/future mobile participation and optional website rendezvous. No novel cryptographic primitive or trademark claim. See [Discovery](blackchpok_discovery.md).

- BlackChpok Chain Replay (`blackchpok_chain_replay`, `BLACKCHPOK-CHAIN-REPLAY`) and Replay Crypto (`blackchpok_replay_crypto`, `BLACKCHPOK-REPLAY-CRYPTO`): bounded review framing/reconstruction and standard SHA-384 digest binding through approved provider. IMPLEMENTED_UNVERIFIED; not durable checkpoint/finality. See [replay](blackchpok_chain_replay.md).

- BlackChpok Checkpoint Store (`blackchpok_checkpoint_store`, `BLACKCHPOK-CHECKPOINT-STORE`) and Checkpoint Crypto (`blackchpok_checkpoint_crypto`, `BLACKCHPOK-CHECKPOINT-CRYPTO`): immutable bounded review candidate I/O and authenticated replay integration, implemented-unverified. No new cryptographic primitive or finality. See [checkpoint](blackchpok_checkpoint_store.md).

- BlackChpok Review WAL (`blackchpok_review_wal`, `BLACKCHPOK-REVIEW-WAL`): standard append-only write-ahead review journal with approved SHA-384 and ML-DSA-65, bounded exact-head recovery and local poison on I/O failure. Implemented-unverified, no novelty/finality claim. See [WAL](blackchpok_review_wal.md).

- BlackChpok WAL Anchor (`blackchpok_wal_anchor`, `BLACKCHPOK-WAL-ANCHOR`): independently signed review head/configuration certificate using approved ML-DSA-65 and SHA-384. Implemented-unverified; not a novel crypto primitive or consensus. See [anchor](blackchpok_wal_anchor.md).

- BlackChpok WAL Segments (`blackchpok_wal_segments` documentation; implementation in `blackchpok_review_wal`): bounded physical segment rotation preserving canonical record chain, implemented-unverified. No novel cryptographic claim. See [segments](blackchpok_wal_segments.md).

- BlackChpok WAL Inventory (`blackchpok_wal_inventory`, `BLACKCHPOK-WAL-INVENTORY`): signed bounded segment layout, implemented-unverified. See [inventory](blackchpok_wal_inventory.md).

- BlackChpok Storage Lease (`blackchpok_storage_lease`, `BLACKCHPOK-STORAGE-LEASE`): native cooperating writer lifetime lock and leased review recovery, implemented-unverified. Standard OS primitive, not novel crypto. See [lease](blackchpok_storage_lease.md).

- BlackChpok Revision Continuity (`blackchpok_revision_continuity` documentation; shared implementation in WAL, Inventory and Storage Lease): exact certificate binding and logical prefix verification for consecutive review revisions. Implemented-unverified; not independent monotonic authority or novel cryptography. See [revision continuity](blackchpok_revision_continuity.md).

- BlackChpok Revision Store (`blackchpok_revision_store` documentation; implementation in `blackchpok_storage_lease`): separate bounded local acceptance log and ordered publication. Implemented-unverified; no hardware anti-rollback or novel cryptography claim.

- BlackChpok Wallet Protection (`blackchpok_wallet_protection` documentation): proposed shared Vault, Backup Sync and Wallet Authorization architecture for independent transaction approval. No implemented module or trademark clearance claimed.

- BlackChpok hardware recovery (`blackchpok_hardware_recovery` documentation): capability-based hardware signer/factor and offline archive integration requirements under existing Wallet Protection and Resilience; proposed, not a new cryptographic primitive or branded physical product.

- BlackChpok Consensus Quorum (`blackchpok_consensus_quorum`, `BLACKCHPOK-CONSENSUS-QUORUM`): standard equal-vote threshold and scoped signed review certificates; implemented-unverified, no novel crypto or finality claim.

- BlackChpok Review Block (`blackchpok_review_block`, `BLACKCHPOK-REVIEW-BLOCK`): bounded canonical block and deterministic isolated state evaluation through existing admission/quorum, implemented-unverified. No novel crypto or finality claim.

[Review vote lock](blackchpok_vote_lock.md) adds conservative durable one-statement-per-height reservations and external exact confirmation before trusted signing. Not BFT round-lock protocol, external anchor implementation or finality.

- BlackChpok Consensus Rounds (`blackchpok_consensus_rounds`, `BLACKCHPOK-CONSENSUS-ROUNDS`): bounded authenticated review round scheduling and proposer verification, implemented-unverified. Not novel crypto or complete BFT.

- BlackChpok Round Store (`blackchpok_round_store`, `BLACKCHPOK-ROUND-STORE`): bounded signed review round history under native lease, implemented-unverified. Not novel cryptography or production consensus.

- BlackChpok Block Store (`blackchpok_block_store`, `BLACKCHPOK-BLOCK-STORE`): bounded create-only review block archive and exact signed replay, implemented-unverified; not novel crypto or production finality.

- BlackChpok Consensus Recovery (`blackchpok_consensus_recovery`, `BLACKCHPOK-CONSENSUS-RECOVERY`): exact bounded review bundle recovery, implemented-unverified; not full BFT or new cryptography.

- BlackChpok Mobile (`blackchpok_mobile` documentation): optional Android/iOS companion, device approval, backup and scoped remote IDE/agent; proposed design.
- BlackChpok recovery confirmation (shared `blackchpok_consensus_recovery` implementation): fixed canonical signed exact recovery bundle, implemented-unverified; not a new cryptographic primitive or user wallet key.

- BlackChpok Recovery Journal (`blackchpok_recovery_journal`, `BLACKCHPOK-RECOVERY-JOURNAL`): bounded signed confirmation history and exact externally anchored review head; implemented-unverified, not novel crypto or production authority.

- BlackChpok Recovery Freshness (`blackchpok_recovery_freshness`, `BLACKCHPOK-RECOVERY-FRESHNESS`): one-shot scoped signed head observation; implemented-unverified, standard challenge/response, not a new cryptographic primitive or freshness guarantee against a compromised authority.

- BlackChpok Recovery Anchor Store (`blackchpok_recovery_anchor_store`, `BLACKCHPOK-RECOVERY-ANCHOR-STORE`): concrete protected disk-backed anchor adapter, implemented-unverified; not new cryptography, hardware monotonic storage or production finality.

- BlackChpok Consensus Phases (`blackchpok_consensus_phases`, `BLACKCHPOK-CONSENSUS-PHASES`): bounded phase-specific BFT review evidence; implemented-unverified, standard quorum concepts, not a novel or complete consensus protocol.

- BlackChpok Phase Lock (`blackchpok_phase_lock`, `BLACKCHPOK-PHASE-LOCK`): bounded conservative durable phase reservation and replay; implemented-unverified, standard BFT locking concepts, not new cryptography or complete consensus.

- BlackChpok Phase Review (`BlackChpokPhaseReview`, `BLACKCHPOK-PHASE-REVIEW`): isolated volatile dual-quorum block acceptance facade; implemented-unverified, not a new consensus algorithm or production finality.

- BlackChpok Phase Block Store (`blackchpok_phase_block_store`, `BLACKCHPOK-PHASE-BLOCK-STORE`): bounded durable dual-phase review archive, implemented-unverified; not a new cryptographic primitive or production finality.

- BlackChpok Phase Archive Authority (`BlackChpokPhaseArchiveAuthority`, `BLACKCHPOK-PHASE-ARCHIVE-AUTHORITY`): protected dual-phase archive plus scoped persistent anchor, implemented-unverified; not independent hardware or production finality.

- BlackChpok Phase Signer Authority (`BlackChpokPhaseSignerAuthority`, `BLACKCHPOK-PHASE-SIGNER-AUTHORITY`): monotonic cross-parent review signing coordinator, implemented-unverified; not hardware custody or full BFT.

- BlackChpok Phase Scheduler (`BlackChpokPhaseScheduler`, `BLACKCHPOK-PHASE-SCHEDULER`): local monotonic review timeout coordinator, implemented-unverified, not full BFT network scheduling.

- BlackChpok Phase Ingress (`BlackChpokPhaseIngress`, `BlackChpokPhaseInbox`, `BLACKCHPOK-PHASE-INGRESS`): bounded vote framing and quota gate using existing phase verification and Adaptive Shield; implemented-unverified, not a transport or new cryptography.

- BlackChpok Phase Stream Ingress (`BlackChpokPhaseStreamIngress`, `BLACKCHPOK-PHASE-STREAM-INGRESS`): bounded incremental fixed-frame assembly and absolute deadline gate for authenticated transport; implemented-unverified, not a transport or cryptographic primitive.

- BlackChpok Phase Transport (`blackchpok_phase_transport`, `BLACKCHPOK-PHASE-TRANSPORT`): bounded receive adapter for already authenticated nonblocking streams; implemented-unverified, not TLS or novel cryptography.

- BlackChpok Phase Dispatch (`blackchpok_service_ready`, `BlackChpokTransportBatch`, `BLACKCHPOK-PHASE-DISPATCH`): bounded readiness batch for existing phase transport, implemented-unverified; not an OS poller or TLS backend.

- BlackChpok TLS Probe (`blackchpok_tls_probe`, `BLACKCHPOK-TLS-PROBE`): isolated evaluation of standard Rustls transport and approved AWS-LC provider, not a novel cryptographic protocol, production backend or live service.

- BlackChpok TLS Handshake Pool (`BlackChpokHandshakePool`, `BLACKCHPOK-TLS-HANDSHAKE-POOL`): bounded pre-authentication review lifecycle and start quota, implemented-unverified; not a live listener or Sybil proof.

- BlackChpok TLS Channel (`BlackChpokTlsChannel`, `BLACKCHPOK-TLS-CHANNEL`): bounded authenticated plaintext adapter and explicit encrypted wire service; isolated implemented-unverified, not live networking.

- BlackChpok Native Readiness (`blackchpok_native_readiness`, `BLACKCHPOK-NATIVE-READINESS`): isolated first-party wrapper of standard native poll/WSAPoll socket APIs; no novel algorithm, production event loop or registration claim.

- BlackChpok Audit Candidate (`blackchpok_audit_candidate`, `BLACKCHPOK-AUDIT-CANDIDATE`): first-party CI-only integration of the official RustSec 0.34.1 library, runner Git and exact sparse registry checks. Two candidate runs passed; mandatory gate transition implemented, pending combined CI. Not a novel vulnerability matching algorithm, a product runtime dependency, or independent security certification.

- BlackChpok Build Evidence (`blackchpok_build_evidence`, `BLACKCHPOK-BUILD-EVIDENCE`): CI-only collection of Cargo machine-readable build metadata and standard LLVM object/archive inspection for isolated test executables; implementation pending native verification, not an independent legal or binary reproducibility certification.

- BlackChpok Peer Pins (`BlackChpokPeerPins`, `BLACKCHPOK-PEER-PINS`): isolated bounded local trust snapshot and revision fence for exact TLS peer pins; implemented-unverified, not a trust distribution protocol, cryptographic primitive or persistent revocation mechanism.

- BlackChpok Public Archive (`blackchpok_public_archive`, `BLACKCHPOK-PUBLIC-ARCHIVE`): bounded canonical dual-phase proof bundle and non-signing verified archive query facade, reusing existing execution and storage. Implemented-unverified; not a new cryptographic proof, live service or claim of freshness.

- BlackChpok Proposal Exchange (`blackchpok_proposal_exchange`, `BLACKCHPOK-PROPOSAL-EXCHANGE`): bounded versioned proposal frame and shared proposer/proof validation with the durable phase lock. Implemented-unverified; no new cryptographic primitive or production network service.

- BlackChpok Archive Review Process (`blackchpok_archive_review`, `BLACKCHPOK-ARCHIVE-REVIEW-PROCESS`): feature-gated offline review executable reusing the approved local cryptographic provider and verified public archive; independent child-process testing, not an additional installed product role or production service. Implemented-unverified.

- BlackChpok Validator Review Process (`blackchpok_validator_review`, `BLACKCHPOK-VALIDATOR-REVIEW-PROCESS`): synthetic native process-local ephemeral validator key and durable phase scheduler with exact local supervisor floor acknowledgments. Implemented-unverified; not a production signer, installed role, or independent freshness service.

- BlackChpok Native Role Entry (`blackchpok_role_entry`, `BLACKCHPOK-NATIVE-ROLE-ENTRY`): explicitly gated offline product-named native role bootstrap and shared archive commands, with fixed native host lease and no signing or live authority. Implemented-unverified. Existing BlackChpok Host Lease name also covers the shared Unix adapter; reused existing flock ABI, not a new invention.

- BlackChpok Readonly Client (`blackchpok_readonly_client`, `BLACKCHPOK-READONLY-CLIENT`): std-only exact-receipt read-only local Light Node query boundary shared by BlackChpok IDE and isolated native integration tests. Implemented-unverified; no wallet authority, independent proof system or live secure API.

- BlackChpok Review Cabinet (`blackchpok_review_cabinet`, `BLACKCHPOK-REVIEW-CABINET`): localized explicit snapshot window with one cancellable read-only query and exact integer display. Implemented-unverified.

- BlackChpok Role Session (`blackchpok_role_protocol`, `BLACKCHPOK-ROLE-SESSION`): bounded trusted local review pipe, exact full receipt per operation, finite persistent native role lifecycle. Implemented-unverified; not a remote protocol or freshness authority.

- BlackChpok History Exchange (`blackchpok_history_exchange`, `BLACKCHPOK-HISTORY-EXCHANGE`): bounded one-shot authenticated review proof range exchange, exact provisioned scope and receipt binding. Implemented-unverified; uses existing TLS and frame codec, not a new cryptographic algorithm or freshness authority.

- BlackChpok Sync Plan (`BlackChpokSyncPlan`, `BLACKCHPOK-SYNC-PLAN`): bounded schedule of independently provisioned exact historical checkpoints with exact resume and confirmation. Implemented-unverified; no new consensus or freshness authority.
- BlackChpok Explorer Snapshot (`blackchpok_explorer_snapshot`, `BLACKCHPOK-EXPLORER-SNAPSHOT`): bounded native Light Node public retained-only JSON projection, exact base-unit supply strings and head identity. Implemented-unverified; no public endpoint or live authority.

- BlackChpok Explorer Cache (`blackchpok_explorer_cache`, `BLACKCHPOK-EXPLORER-CACHE`): bounded immutable local public snapshot storage and exact independently retained SHA-384 offline read with immutable cache-domain/genesis binding; no latest selection, overwrite, fallback or live freshness. Implemented-unverified.

- BlackChpok Explorer Attestation (`blackchpok_explorer_attestation`, `BLACKCHPOK-EXPLORER-ATTESTATION`): canonical externally signed public snapshot binding and independent pinned verification using existing ML-DSA-65/SHA-384; no new algorithm, consensus signing, or live freshness. Implemented-unverified.

- BlackChpok Explorer Web (`blackchpok_explorer_web`, `BLACKCHPOK-EXPLORER-WEB`): bounded static bilingual review projection generated only from verified attestation and exact snapshot, no new crypto, browser trust or deployed site. Implemented-unverified.

- BlackChpok Discovery Hint (`blackchpok_discovery_hint`, `BLACKCHPOK-DISCOVERY-HINT`): canonical signed scoped pseudonymous role hint and bounded RAM-only routing view using approved ML-DSA-65/SHA-384; no endpoint, identity enrollment, consensus or live authority. Implemented-unverified.

- BlackChpok Discovery Exchange (`BlackChpokDiscoveryExchange`, `BLACKCHPOK-DISCOVERY-EXCHANGE`): bounded source-isolated authenticated role-hint exchange with fixed independent pin policy and fair source selection. Implemented-unverified; no endpoint publication, DHT or new cryptographic primitive.

- BlackChpok Endpoint Offer (`BlackChpokEndpointScope`, `BlackChpokEndpointChallenge`, `BlackChpokEndpointGrant`, `BLACKCHPOK-ENDPOINT-OFFER`): signed recipient-specific short-lived one-use literal loopback dial authorization, encrypted in transit by existing mutually pinned TLS; no new primitive, public endpoint record or production authority. Implemented-unverified.

- BlackChpok Owner Route Approval (`BlackChpokOwnerRouteApproval`, `BLACKCHPOK-OWNER-ROUTE-APPROVAL`): exact dual-signature authorization of a managed route at independently provisioned policy revision; uses existing ML-DSA-65, not a consensus or wallet authority. Implemented-unverified.

- BlackChpok Owner Policy (`BlackChpokOwnerPolicy`, `BLACKCHPOK-OWNER-POLICY`): exact dual-signed full managed-route allowlist with independent digest/revision and revocation by omission.
- BlackChpok Owner Policy Store (`BlackChpokOwnerPolicyStore`, `BLACKCHPOK-OWNER-POLICY-STORE`): immutable local signed-policy records under existing cooperating lease; no self-issued floor or automatic fallback. Implemented-unverified.

- BlackChpok Protocol Governance (`BLACKCHPOK-PROTOCOL-GOVERNANCE`, design name): owner-initiated independently approved protocol upgrade proposals, current-consensus authorization and reviewed version handover. DESIGN ONLY; not implemented, no new cryptography or owner-only activation.

- BlackChpok Treasury & Tokenomics (`BLACKCHPOK-TREASURY-TOKENOMICS`): unified cabinet requirements for genesis allocation, protected grants, capped native issuance and governed economic parameters. Fixed-policy synthetic accounting implemented-unverified (Treasury Review); cabinet and dynamic governance DESIGN ONLY. No actual issuance, unilateral mint authority or cap change.

- BlackChpok Protected Admission (`BlackChpokApprovalPin`, `BLACKCHPOK-PROTECTED-ADMISSION`): immutable synthetic genesis dual ML-DSA-65 operation approval and policy-bound review state; implemented-unverified, not a new primitive or live wallet authority.

- BlackChpok Wallet Recovery (`BlackChpokRecoveryPin`, `BlackChpokRecoveryIntent`, `BLACKCHPOK-WALLET-RECOVERY`): synthetic consensus-bound delayed spend-factor replacement and cancellation, offline independent authorization, block-height and epoch binding, reserved/retired key fences; implemented-unverified. Not a cryptographic primitive or production recovery approval.

- BlackChpok Treasury Review (`BlackChpokTreasuryPolicy`, `BLACKCHPOK:CHAIN:TREASURY-REVIEW-STATE:v4`): isolated fixed-policy genesis and dual-authorized native accounting with phase-certified replay, lifetime and per-block limits. Extension of BlackChpok Treasury & Tokenomics, implemented-unverified; no live economic authority or new primitive.

- BlackChpok Economic Governance Review (`BlackChpokEconomicIntent`, `BlackChpokEconomicReview`, `BLACKCHPOK:CHAIN:ECONOMIC-POLICY:v1`, `BLACKCHPOK:CHAIN:GOVERNED-MINT:v1`): synthetic v5 exact dual-signed economic proposal/cancel, delayed certified revision, revision/expiry-bound native mint and retained public policy view. Implemented-unverified; subset of BlackChpok Protocol Governance, not a new cryptographic primitive or executable upgrade authority.

- BlackChpok Fee & Reward Review (`BlackChpokFeePolicy`, `BlackChpokFeeReview`, `BLACKCHPOK:CHAIN:FEE-POLICY:v1`, `BLACKCHPOK:CHAIN:FEE-TRANSFER:v1`): synthetic v6 revision-bound native fee transfer and deterministic fee-funded distribution to four protected reward accounts plus treasury remainder; no supply creation or proof-of-service claim. Implemented-unverified, no production schedule.

- BlackChpok Distributed Compute: integration contract for existing BlackChpok Adaptive Swarm, CodeMesh, Distributed GPU Fabric and BlackChpok AI Agent goals from pinned STABLE; design/source-audit only. Existing names retained, no new algorithm or trademark claim. See blackchpok_distributed_compute.md.

- BlackChpok GPU Fabric: blackchpok_gpu_fabric.rs, BlackChpokGpuPreview; checked shared native placement preview inherited from STABLE. BlackChpok CodeMesh: blackchpok_code_mesh.rs, BlackChpokMeshRequest/BlackChpokDisclosure; bounded DAG and exact consent gate. BlackChpok Escrow: blackchpok_escrow.rs, BlackChpokEscrowIntent, BLACKCHPOK:CHAIN:ESCROW:v1; synthetic v7 locked native reserve/refund. Implemented-unverified; no live compute or payout.

- BlackChpok Attested Settlement: BlackChpokSettlement, BLACKCHPOK:CHAIN:ESCROW-SETTLEMENT:v1; isolated v8 prior-hold payout with exact payer/provider/auditor signatures. CodeMesh transport/retry extension uses existing name and exact session/attempt-bound result attestations. Implemented-unverified; no claim of actual GPU service or production authority.

- BlackChpok Mesh Disclosure Store (`blackchpok_mesh_disclosure_store.rs`, `BlackChpokMeshDisclosureStore`, `BLACKCHPOK:CODE-MESH:DISCLOSURE-FLOOR:INITIAL:v1`, `BLACKCHPOK:CODE-MESH:DISCLOSURE-FLOOR:LINK:v1`): bounded immutable signed outbound consent-attempt floor under existing lease and SHA-384/ML-DSA-65, independently retained before transport. Implemented-unverified; no new primitive, external anchor service, result persistence or production authority.

- BlackChpok Disclosure Replica Acknowledgement (`BLACKCHPOK:CODE-MESH:DISCLOSURE-REPLICA-ACK:v1`): scope and exact predecessor/successor bound ML-DSA-65 acknowledgement after separate-root create-only record validation and sync. Extension of BlackChpok Mesh Disclosure Store, implemented-unverified; no remote service or hardware durability claim.
- BlackChpok Dot Review (`BLACKCHPOK:CODE-MESH:DOT-I16:v1`): bounded deterministic integer dot-product test contract and independent recomputation before existing result attestation; implemented-unverified, standard arithmetic, not GPU inference or a new cryptographic primitive.

- BlackChpok Compact Transport: design name for exact canonical compact block relay, verified public key references and bounded lossless transport compression; no new cryptographic primitive, approved codec or runtime implementation.
- BlackChpok Chunk Fabric: design name for scope-bound ordered artifact manifests, verified chunk repair and reconstruction; no new erasure-code or confidentiality claim.
- BlackChpok Resource Rewards: design name for independently verified optional resource service compensation and governed owner cabinet policy; no live rates, mint authority or proof-of-service implementation.

- BlackChpok Chunk Fabric native review (`blackchpok_chunk_fabric.rs`, `BlackChpokChunkManifest`, `BlackChpokChunkAssembly`, `BLACKCHPOK:CHUNK-FABRIC:MANIFEST:v1`): signed bounded public/synthetic manifest and raw missing-only reconstruction, existing consent frame; implemented-unverified, no new cryptographic primitive or compression codec.
- BlackChpok Mesh Result Store (`blackchpok_mesh_result_store.rs`, `BlackChpokMeshResultStore`, `BLACKCHPOK:CODE-MESH:ACCEPTED-DOT:SCOPE:v1`, `BLACKCHPOK:CODE-MESH:ACCEPTED-DOT:LINK:v1`): immutable exact accepted synthetic output and independent floor, no payment authority; implemented-unverified.

- BlackChpok Chunk Cache (`blackchpok_chunk_cache.rs`, `BlackChpokChunkCache`, `BLACKCHPOK:CHUNK-CACHE:v1`): scoped create-only verified public/synthetic cache under Storage Lease. Compact inventory uses full SHA-384 manifest reference and bounded presence bitmap; compact proposal verification reuses canonical frame admission. Implemented-unverified, no confidentiality/physical persistence or compression claim.
- BlackChpok Resource Receipt (`BLACKCHPOK:RESOURCE-REWARDS:RECEIPT:v1`): salted retained synthetic output and exact v8 reserve/settlement commitment, existing four-signature staging. Implemented-unverified; no payment, mint, new rates or proof of physical service.

- BlackChpok Resource Gate (`blackchpok_resource_gate.rs`, `BlackChpokResourceGate`, `BlackChpokResourceLease`): shared cooperative in-process RAM/slot admission with reserved priority lane and generation-fenced optional work, implemented-unverified; not a host-wide OS quota or physical cancellation guarantee.

- BlackChpok Adaptive Storage: owner-approved design for portable segmented self-growing archive and protected native storage adapters; no new kernel driver or implemented production format.
- BlackChpok Personal Block: owner-requested portable account-scoped offline certified evidence package; off-chain, not consensus or spend authority. Design only; proposed filename blackchpok_personal_block.bin.

- BlackChpok Device Manager (`blackchpok_device_manager.rs`, `BlackChpokDeviceGrant`, `BlackChpokDeviceSession`, `BLACKCHPOK:DEVICE:PUBLIC-ARCHIVE:v1`): explicit local review grant, cloneable archive marker, incremental public certified history and staged historical account view. Implemented-unverified core, no hardware identity, wallet authorization or OS eject claim.

- BlackChpok Public Media (`blackchpok_public_media.rs`): separate bounded create-only public archive file backend, no private-store permissions relaxation; implemented-unverified, no physical FAT/exFAT or mount identity claim.
- BlackChpok Device Registry (`BlackChpokDeviceRegistry`, `BlackChpokDeviceBinding`, `BLACKCHPOK:DEVICE:REGISTRY:v1`, `BLACKCHPOK:DEVICE:BINDING:v1`): local exact retained grant/revocation records and opaque salted scope; implemented-unverified, external authenticated policy and independent head required.

- BlackChpok Native Media (`blackchpok_native_media.rs`, `BlackChpokNativeVolume`, `BlackChpokNativeRemoval`): conservative USB mount/capacity observations, ordinary Unix unmount and explicit Windows system-removal handoff; implemented-unverified, not hardware identity or physical acceptance.

- BlackChpok Media Events (`blackchpok_media_events.rs`, `BlackChpokMediaEvents`): opt-in OS volume-change hints, coalesced read-only discovery; no authorization or physical media identity. Implemented-unverified.

- BlackChpok Device Service (`blackchpok_device_service.rs`, `BlackChpokDeviceService`, `BlackChpokDeviceStatus`, `BLACKCHPOK:DEVICE:SERVICE:v1`): local signed one-use device operation and separately anchored registry/progress service core; implemented-unverified, no authenticated IPC or wallet authority.

- BlackChpok Device IPC (`blackchpok_device_ipc.rs`, `BLACKCHPOK:DEVICE:IPC:v1`): bounded one-shot signed operator exchange over host-provisioned private streams; implemented-unverified, no OS endpoint authentication claim.

- BlackChpok Adaptive Archive (`blackchpok_adaptive_archive.rs`, `BlackChpokAdaptiveArchive`, `BLACKCHPOK:ADAPTIVE:SEGMENT:v1`): auxiliary sealed multi-block archive with independent retained digest head, implemented-unverified; no primary ledger migration or physical acceptance.

- BlackChpok Chain Adaptive Archive (`BlackChpokChainAdaptiveArchive`, `BLACKCHPOK:ADAPTIVE:ANCHOR:v1`, `BLACKCHPOK_ADAPTIVE_HEAD_V1`): explicit Chain maintenance adapter and separate retained segment authority; implemented-unverified, no primary ledger replacement.

- BlackChpok Host Storage Lease (`blackchpok_host_storage.rs`, `BlackChpokHostStorageLease`): fixed OS-wide cooperative optional storage slot, not physical global quota. Implemented-unverified.
- BlackChpok canonical segmented review (`blackchpok_canonical_publish`, `blackchpok_canonical_identity`, `blackchpok_canonical_export`): explicit retained segment-only store with unchanged canonical proof and state digests. Implemented-unverified; no automatic migration.

- BlackChpok bounded auto-sync permit (`BlackChpokAutoSync`, `AuthorizeSync`, `BlackChpokDeviceApproval`): volatile signed exact-target public archive copy scope, revocable, no persistent signer or unattended restart permission. Implemented-unverified.

- BlackChpok Device Cabinet (`blackchpok_device_cabinet.rs`, `blackchpok_device_wire.rs`, `BlackChpokDeviceCabinet`, `BLACKCHPOK_DEVICE_STATUS_V1`): supervised local native status and externally signed revocation, implemented-unverified; no private key or automatic signer.

- BlackChpok Device Key Vault (`blackchpok_device_key_vault.rs`, `BLACKCHPOK:DEVICE:LOCAL-KEY:v1`): dedicated native credential-store operator identity, current-user protection, no wallet authority. Implemented-unverified.

- BlackChpok Reconnect Policy (`blackchpok_device_reconnect.rs`, `BlackChpokReconnectPolicy`, `BLACKCHPOK:DEVICE:RECONNECT:v1`): independently retained finite signed reconnect generation with terminal revocation. Implemented-unverified, host scheduler and independent retention required.

- BlackChpok Anchored Reconnect (`BlackChpokAnchoredReconnect`, `BLACKCHPOK:DEVICE:RECONNECT:ANCHOR:v1`): separate durable reconnect authority and one bounded scheduler tick, implemented-unverified.

- BlackChpok Device Profile (`blackchpok_device_profile.rs`, `BlackChpokProfileReceipt`, `BLACKCHPOK_DEVICE_PROFILE_V1`): create-only native host profile provisioner, independently pinned authority and initial state. Implemented-unverified.

- BlackChpok Device Setup (`--device-setup`, `device-profile-provision-native`, `BlackChpokDeviceSetupReceipt`): explicit supervised setup wizard for native credential and immutable profile, implemented-unverified.

- BlackChpok Device Rotation (`blackchpok_device_rotation.rs`, `BlackChpokRotationApproval`, `BLACKCHPOK:DEVICE:ROTATION:v1`): dual-authorized successor-generation handover, implemented-unverified; old generation terminal before new initialization.

- BlackChpok History Retention (`BlackChpokHistoryRetention`, `BlackChpokHistoryReceipt`, `BLACKCHPOK:HISTORY:RETENTION:v1`): scoped persistent application intent and completion over the existing recovery anchor CAS, implemented-unverified; trusted independent host retention and exact local verification required.

- BlackChpok Role Process (`blackchpok_role_process`, `BlackChpokRoleProcess`): shared owned native development-role host extracted from existing role-process fixtures, implemented-unverified; no new protocol, service registration or live activation.

- BlackChpok Retained Role (`BlackChpokRetainedRole`): typed owned native Light Node review lifecycle within the existing History Exchange; automatic capacity rollover and exact durable receipt admission, implemented-unverified. No new wire protocol or installed role.

- BlackChpok Service Control (`blackchpok_service_control`, `BlackChpokServiceControl`, `BlackChpokSystemRole`): native service-manager stop/readiness adapter for existing retained-role lifecycle, implemented-unverified; no installation, network authority or new binary.

- BlackChpok Context (`blackchpok_context`): inherited first-party exact-token budget and KV payload arithmetic, scoped prefix comparison; implemented-unverified, no inference backend.
- BlackChpok GGUF (`blackchpok_gguf`): inherited canonical bounded metadata/tensor-directory reader; existing standardized GGUF/GGML names and rights preserved, no ownership claim over the format.
- BlackChpok Model Hub (`blackchpok_model_hub`, `BlackChpokModelHub`): explicit local inspection panel using shared context and GGUF code, implemented-unverified; no extra executable or automatic download.

- `BlackChpok Exact Edit` / `blackchpok_exact_edit` and `BlackChpok Guardian` observation / `blackchpok_verification`: existing approved first-party concepts, historical STABLE Rust algorithms and Python parity oracle; `blackchpok_editor` connects read-only preview to existing BlackChpok IDE. No novelty or trademark claim; no mutation or runtime activation in S52.

- `BlackChpok Queue` / `blackchpok_queue`, `blackchpok_autonomous_policy`, `blackchpok_durable`, `blackchpok_queue_panel`: inherited first-party durable scheduler/receipt store with explicit IDE queue management and Guardian scoped read authority. No independent novelty or trademark claim; no automatic agent dispatch in S53.

- `blackchpok_runtime_bundle`, `blackchpok_os_sha256`, `blackchpok_native_bridge`: complete pinned inventory, OS cryptography and inherited V5 C ABI session candidate. No new trademark/novelty claim; no automatic execution.

- `blackchpok_linux_compiler`: Linux x86_64 OS-native Guardian metadata isolation candidate, no novel security primitive or acceptance claim.

- `blackchpok_windows_compiler`: Windows x64 LPAC + Job Object metadata backend candidate. No novel cryptography or security acceptance claim.

## 2026-12-29 — S64 register reconciliation

- BlackChpok Verification Compiler (`blackchpok_verification_compiler`): native metadata-only review/typed repair and exact SHA-256 receipt contract; no independent security approval.
- BlackChpok Native Model (`blackchpok_native_model`) and BlackChpok Native Engine (`blackchpok_native_engine`): existing native session, token/cache and strict action adapter, physical V5 acceptance pending.
- BlackChpok RAG (`blackchpok_rag`): scoped local reference retrieval/revalidation.
- `blackchpok_model_json`: bounded existing first-party strict JSON action codec, not a novel JSON standard.
- Existing V5 C bridge inherits `bc_*` exported ABI identifiers, private C implementation names and build macros from historical STABLE `rust/native_engine_bridge.c`; historical spellings recorded for compatibility review, not an exception for newly authored first-party internal helpers. A future private-name cleanup must preserve exported ABI and be verified against reviewed headers/archives. Standard Rust trait names and OS FFI symbols remain unchanged.

- `BlackChpokTransportPinRetention`: existing BlackChpok Recovery Anchor Store adapter for exact signed TLS pin record retention; implemented-unverified, no independent authority or novel crypto claim.
