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

## BlackChpok Treasury & Tokenomics — owner direction 2026-12-27 (design only)

The owner requests configurable genesis allocation for development, subsequent owner-initiated allocation to other users and to the owner, burning, and economic policy changes through the single BlackChpok IDE cabinet. 77,000,000 CHPOK (approximately 9.91% of cap) is an illustrative amount, not an approved genesis allocation; with that amount as the only genesis issuance, 700,000,000 remains unissued. No choice of final allocation, decimals, release schedule, rewards, fee rates, or initial live genesis is authorized here. Recommend a separate protected development treasury rather than conflating project assets with the owner's personal wallet; publish allocation, grant and issuance history and actual concentration risks. Distinguish already-issued treasury transfers from new issuance: transfers conserve supply and require the spending account's independent approval, whereas new native issuance consumes the remaining lifetime budget. Support owner-initiated mint proposals specifying exact network, recipient, units, policy revision, nonce and operation type, including an explicitly disclosed owner recipient. Do not grant a generic owner balance editor or unilateral mint power. Require primary and independently enrolled operation-bound approval signatures, local QR/TOTP step-up in the cabinet, active finalized issuance policy (including agreed budgets and rate/schedule limits), deterministic validation and finalized authorization under current consensus. Consensus nodes must enforce all constraints even for an alternate client. Economic policy proposals for fees, rewards, distribution schedules, treasury budgets and permitted burn rules must follow BlackChpok Protocol Governance with forward-only activation. No protocol change may weaken the fixed cap, historical finality or protected account authorization. No native minting or burning while current review ledger keeps native supply locked.

Accounting invariant in checked integer base units: lifetime_issued = genesis issuance + all subsequent native issuance (including rewards); circulating/outstanding supply = lifetime_issued - permanently_burned, where this measure includes treasury and other unspent balances and does not represent liquid/free-float supply; unissued_budget = cap - lifetime_issued. lifetime_issued <= 777,000,000 CHPOK in approved precision; burned <= lifetime_issued. Burns never replenish the issuance budget. Burns require explicit authorized spending of the relevant account or an independently authorized prospective protocol fee-burn rule, not a power to confiscate or destroy another user's holdings. Child tokens keep distinct issuance policies and cannot create native CHPOK. Preserve nonce/replay protection, checked arithmetic, atomic accounting, deterministic replay and independent approval for every outgoing value operation. Future implementation must cover cap boundary/overflow, competing issuance, wrong recipient/amount/signature, stale policy, replay, burn without remint, fee/reward accounting, treasury grants, historical replay, recovery and Explorer supply disclosure. Owner requests capabilities only; no actual ledger mutation, allocation, release, activation, live funds or new dependency in this stage.

## Synthetic treasury review v4 — implemented, CI pending

Separate exact-digest genesis v4, synthetic network [9;32], four independently pinned validators, recoverable dual-factor accounts and distinct owner/treasury IDs. Explicit sorted genesis allocations to independently enrolled accounts (including separate owner/treasury accounts), immutable lifetime budget no greater than the native cap, per-block issuance budget and inclusive expiry height are part of the pinned configuration and committed state. Height one must be accepted before later native mint records. The owner has no mutable policy/amount/balance override: exact dual-signed protected records bind genesis (policy), network, actor, recipient, amount, wallet epoch, nonce and operation; consensus stages and certifies the whole block. Native mint requires an enrolled recipient, owner account, active policy window and both budgets. Native transfer/grant and burn require the actual spending account's current independent signatures; only enrolled recipients receive native transfers. Burns reduce outstanding supply without restoring lifetime issuance headroom. Legacy v1/v2/v3, flat admission and WAL remain locked; native metadata retains no generic issuer or mintable flag. This is a fixed-policy synthetic accounting slice, not governance of future policy changes, a production allocation or a deployable wallet. Synthetic precision and boundary amounts used by tests are not approved economic parameters. Future work: finalized policy revisions, operation validity windows, fees/rewards, real multi-operator acceptance, protected native cabinet and Explorer projection. No actual CHPOK issued.

The v4 decoder validates a bounded sorted nonzero allocation list and exact total against the immutable cap and pinned policy. The canonical ledger audit additionally verifies the treasury mode/budget invariants. A direct TLS four-validator nine-block regression exercises genesis distribution to three accounts, owner issuance, owner key replacement while receiving a treasury grant, key-bound subsequent issuance, burns, unexpired versus expired policy with unused budget, independent native role replay and IDE head/native balance checks. Values are synthetic integer base units, not approved allocations. Dynamic economic policy revision and actual wallet UX remain separate gates.

Unsigned native transfer, mint and burn are fenced even in the provisioned synthetic ledger; only verified protected block execution can reach the private native accounting path. Native Explorer projection remains retained-only and live=false. No website feed activation or external publication.
