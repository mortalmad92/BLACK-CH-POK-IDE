# BlackChpok Chain — initial protocol requirements

Owner decision, 2026-12-24. Architectural requirements; no live chain, issuance, consensus activation or economic parameters are approved by this document.

## Identity and scope

- Network/product name: **BlackChpok Chain**.
- Native asset display ticker: **$CHPOK**; canonical symbol: `CHPOK`.
- New chain implementation in RUST, separate from the historical chain in STABLE. New testnet genesis and explicit network identity; no migration or deletion of old data.
- Additional fungible assets must be first-class protocol objects on the same chain, not independent blockchains. Native CHPOK is distinct from issued assets. A child token must not be able to impersonate CHPOK or affect its supply or consensus privileges.

## Proposed architecture and invariants

The following is a design proposal for implementation and adversarial verification, not a final wire specification.

- Versioned canonical transaction encoding, chain/network domain separation, nonce/replay checks and deterministic integer-only state transitions with checked arithmetic.
- Use a unique immutable asset ID (domain-separated hash of canonical creation identity, including creator identity and nonce) independent of mutable display name or ticker. Reserve the native asset identity and symbol; no ticker alone is trusted as an identity. Bind the asset ID and network to signed operations.
- Asset registry: asset ID, issuer/authority, display metadata, decimals (bounded and fixed at creation), supply policy and current total supply. Bound all fields and state growth; use explicit permissions, not arbitrary executable code.
- Native operations to support: create asset, transfer asset, mint under explicit authority/policy, burn under documented authorization. Creation and minting must never modify native CHPOK supply. Fixed and capped supply policies are candidates; optional authority transfer/revocation requires a separate protocol decision.
- Balance keys include account and asset ID. Transfers conserve supply for each asset; mint/burn change only the targeted supply within its policy. Reject overflow, unauthorized mint, duplicate creation, cross-network replay and negative/invalid amounts. Verify transaction and fee effects atomically.
- CHPOK as fee asset is a proposed default; fee schedule, supply, issuance, distribution, rewards, decimals, validator admission and governance are not yet approved. No promise of market value or exchange listing.
- Start with a bounded native token registry/state machine. General smart-contract execution, NFTs, bridges and token marketplaces are later independent scope, not automatic consequences of token issuance.
- Post-quantum signatures and authenticated key establishment from the first protocol version: evaluate ML-DSA and ML-KEM with vetted providers (FIPS 204/203), version algorithms and encodings, fail closed if unavailable. No homegrown crypto, fake signatures or silent downgrade. Define consensus/finality and failure model independently of asset issuance.
- Explorer and Light Node must identify tokens by asset ID, expose only public state and verify proofs against authenticated finalized headers. A single bootstrap validator is not decentralized quorum. Existing website is https://blackchpok.pages.dev/; public cache/gateway is not a consensus dependency.

## Acceptance gates

Deterministic serialization and state roots; independent replay; property tests for per-asset conservation, cap enforcement, atomic fee handling, collision/impersonation resistance, malformed input, replay, authorization and crash recovery; adversarial consensus and Light Node proof tests. Measure signature sizes, verification cost, block growth and finality under representative load before setting limits. Testnet only until separately authorized production activation.
