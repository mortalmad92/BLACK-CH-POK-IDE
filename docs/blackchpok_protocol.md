# BlackChpok Chain — initial protocol requirements

Owner decision, 2026-12-24. Architectural requirements. Owner-approved maximum native issuance: 777,000,000 CHPOK. No live chain, actual issuance, consensus activation or other economic parameters are approved by this document.

## Identity and scope

- Network/product name: **BlackChpok Chain**.
- Native asset display ticker: **$CHPOK**; canonical symbol: `CHPOK`.
- Owner-approved hard maximum native issuance: **777,000,000 CHPOK** (whole-token denomination). It is a ceiling, not a genesis allocation, circulating supply, valuation or authorization to issue. All native issuance paths must enforce the cap in checked integer base units once decimals are approved; child assets must have independent limits and cannot mint native CHPOK. Conservative proposed lifetime issuance accounting includes genesis and rewards and does not automatically reopen the cap after burns; burn/remint policy remains subject to approval.
- New chain implementation in RUST, separate from the historical chain in STABLE. New testnet genesis and explicit network identity; no migration or deletion of old data.
- Additional fungible assets must be first-class protocol objects on the same chain, not independent blockchains. Native CHPOK is distinct from issued assets. A child token must not be able to impersonate CHPOK or affect its supply or consensus privileges.

## Proposed architecture and invariants

The following is a design proposal for implementation and adversarial verification, not a final wire specification.

- Versioned canonical transaction encoding, chain/network domain separation, nonce/replay checks and deterministic integer-only state transitions with checked arithmetic.
- Use a unique immutable asset ID (domain-separated hash of canonical creation identity, including creator identity and nonce) independent of mutable display name or ticker. Reserve the native asset identity and symbol; no ticker alone is trusted as an identity. Bind the asset ID and network to signed operations.
- Asset registry: asset ID, issuer/authority, display metadata, decimals (bounded and fixed at creation), supply policy and current total supply. Bound all fields and state growth; use explicit permissions, not arbitrary executable code.
- Native operations to support: create asset, transfer asset, mint under explicit authority/policy, burn under documented authorization. Creation and minting must never modify native CHPOK supply. Fixed and capped supply policies are candidates; optional authority transfer/revocation requires a separate protocol decision.
- Balance keys include account and asset ID. Transfers conserve supply for each asset; mint/burn change only the targeted supply within its policy. Reject overflow, unauthorized mint, duplicate creation, cross-network replay and negative/invalid amounts. Verify transaction and fee effects atomically.
- CHPOK as fee asset is a proposed default; fee schedule, initial/circulating supply, issuance schedule, distribution, rewards, decimals, validator admission and governance are not yet approved. The maximum native issuance alone is approved. No promise of market value or exchange listing.
- Start with a bounded native token registry/state machine. General smart-contract execution, NFTs, bridges and token marketplaces are later independent scope, not automatic consequences of token issuance.
- Post-quantum signatures and authenticated key establishment from the first protocol version: evaluate ML-DSA and ML-KEM with vetted providers (FIPS 204/203), version algorithms and encodings, fail closed if unavailable. No homegrown crypto, fake signatures or silent downgrade. Define consensus/finality and failure model independently of asset issuance.
- Explorer and Light Node must identify tokens by asset ID, expose only public state and verify proofs against authenticated finalized headers. A single bootstrap validator is not decentralized quorum. Existing website is https://blackchpok.pages.dev/; its chain role is read-only BlackChpok Explorer and retained verified public cache, not a validator, administrative gateway or consensus dependency.

## Acceptance gates

Deterministic serialization and state roots; independent replay; property tests for per-asset conservation, cap enforcement, atomic fee handling, collision/impersonation resistance, malformed input, replay, authorization and crash recovery; adversarial consensus and Light Node proof tests. Measure signature sizes, verification cost, block growth and finality under representative load before setting limits. Testnet only until separately authorized production activation.

## Scale research

See [BlackChpok network simulation](blackchpok_network_simulation.md) for the executed numerical scenario model, assumptions, throughput/storage/fault observations, and outstanding physical test gates. Simulated parameters are not final consensus constants.

- Comparative research: [BlackChpok architecture research v2](blackchpok_architecture_research.md). Proposed first-party separated propagation, execution, BFT finality and checkpoints; 2/4/8 MiB and 1000 TPS are numerical research settings, not protocol-approved limits.

- Network research: [BlackChpok Adaptive Swarm](blackchpok_swarm_research.md). Discovery, authenticated chunk exchange and BFT authority remain separate. Numerical cold-dissemination results challenge the 2-second/8 MiB research assumption; do not approve it as a protocol limit. No novelty or throughput claim.

- Resilience requirement and proposed fault-domain/archival research: [BlackChpok Resilience](blackchpok_resilience.md). Safety before liveness; no autonomous quorum reduction, emergency issuance or finalized-state rollback. Actual fault tolerance depends on independent operators, validated durable storage and approved recovery rules.

- Owner-approved bootstrap and process topology: [BlackChpok deployment architecture](blackchpok_deployment.md). Single founding validator, second older PC as independent BlackChpok Light Node, three separate native binaries and chain-authorized cabinet API. No finalization during sole validator outage; website retains last verified public history. No production activation or economic changes.

- First implementation slice: [BlackChpok Chain Core](blackchpok_chain_core.md). Bounded deterministic in-memory accounting with native issuance/burn locked, explicit evaluation precision and candidate child lifetime supply semantics. Internal typed asset identity is not the final public ID. Unsigned execution requests are NOT authenticated transactions; no live admission until a vetted signature/canonical framing layer is accepted. No production constants or activation selected.

- [BlackChpok Chain Codec](blackchpok_chain_codec.md): canonical binary **unsigned review** request encoding, not production transaction framing or a signature preimage. Authenticated admission remains pending; no external execution or financial authorization.

- [BlackChpok Chain Admission](blackchpok_chain_admission.md): isolated signed-review framing and trusted-provider contract, no actual ML-DSA implementation integrated. Native supply stays locked. Production provider and identity provisioning remain gated.

- Mandatory [BlackChpok Adaptive Shield](blackchpok_adaptive_shield.md): local ingress defense separate from consensus, no AI or paid dependency; initial guarded review path only. Malicious input, resource bounds, signer isolation and signed update gates required before production.

- Owner-approved local AWS-LC-RS 1.20.0 verifier adapter implemented-unverified in [shared crypto](blackchpok_crypto.md). No consensus/real issuance enabled. Windows, Linux and macOS use identical protocol and verification rules; platform readiness requires actual tests.

- Owner-approved [BlackChpok Discovery](blackchpok_discovery.md): active Chain, IDE, Light Node and future mobile discovery, DHT, authenticated peer exchange and optional website rendezvous with recipient-bound encrypted contact offers. Discovery hints never establish chain authority; no ordinary participant IPs or endpoints on-chain, no global census or guaranteed anonymity. Architecture only; no site deployment.

Discovery is an off-chain networking function of every product role, never an immutable presence registry, financial transaction, source of consensus authority or prerequisite to wallet unlock. The same scoped protocol is required across desktop and future mobile platforms.

- Discovery channel extension: Internet-only, no local hardware search; independent seeds, DNS, bounded gossip, signed HTTPS manifests, scoped cache and invitations augment existing DHT/PEX/website. Transport candidates and privacy/cost gates are separate. See [Discovery](blackchpok_discovery.md). No financial or consensus rule change.

[Wallet protection](blackchpok_wallet_protection.md): owner-required encrypted remote backup and independent transaction approval for protected spend-capable wallet accounts. Public versioned authorization policy and transaction-bound signatures target Chain admission; TOTP/Google login alone never consensus authority. No live protocol change.

[Review quorum certificate foundation](blackchpok_consensus_quorum.md) implements bounded equal-vote ML-DSA-65 verification with independently pinned membership. Verification-only, not finality or approved production validator configuration.

[Review blocks](blackchpok_review_block.md) bind canonical ordered signed operations, prior/resulting state and pinned validator set to exact quorum statement. Volatile isolated evaluation only, not production finality.

- BlackChpok Vote Lock (`blackchpok_vote_lock`, `BLACKCHPOK-VOTE-LOCK`): bounded durable review reservation and conservative anti-equivocation gate, implemented-unverified. Not novel crypto or full consensus.

[Review consensus rounds](blackchpok_consensus_rounds.md) adds scoped timeout quorum and scheduled proposer authentication without unlocking existing durable votes. Volatile review scheduling only.
