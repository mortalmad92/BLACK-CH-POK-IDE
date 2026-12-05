# BLACKCHPOK IDE — repository development rules

## Mandatory cross-platform architecture

BLACKCHPOK IDE targets Windows, Linux and macOS. Cross-platform compatibility is a design requirement, not an optional extension. Do not introduce Windows-only assumptions into shared application, agent, wallet, blockchain or security code.

- Keep shared cryptography, key formats, ledger validation, consensus, signatures and protocol behavior independent of the operating system.
- Put platform-specific functionality behind adapters with explicit capability detection and honest unavailable/error results. Never treat an unavailable authentication provider as successful authentication.
- Use platform-appropriate paths, process launching and permissions. Preserve existing user data and functionality during changes.
- The target secure storage architecture and migration requirements are specified in [docs/SECURITY_ARCHITECTURE.md](docs/SECURITY_ARCHITECTURE.md).
- Never read, collect, transmit, commit or log real private keys, wallet seeds, TOTP secrets, recovery credentials or user vault contents during development. Use disposable synthetic fixtures only. Local application operations may access credentials solely for authorized functions; never send them to development agents.
- Preserve wallet identity, owner privileges, balances, transaction history, existing 2FA and bidirectional backup/recovery. Never replace an existing identity or silently weaken authentication to fix a compatibility issue.
- Use reviewed standard cryptographic libraries, not custom cryptography. Treat changes to consensus or signing rules as versioned protocol changes with an explicit compatibility and activation plan.
- Test portable functionality on Windows, Linux and macOS before claiming support. Platform-specific tests must report unavailable capabilities or explicit skips; do not report a skipped test as a verified platform feature.
- Preserve existing features, avoid unrelated changes, and document limitations and unverified behavior.

These requirements apply to human contributors and all AI coding agents.

## Master roadmap and release gates

[docs/MASTER_ROADMAP.md](docs/MASTER_ROADMAP.md) is the canonical project requirements and readiness register. Read it before starting work; preserve requirement IDs and update the corresponding status, evidence, remaining work and approximate readiness after each coherent change package. Never claim completion based solely on code existence or test count. Maintain a single repository and shared chain protocol, with independently installable IDE, standalone chain service and Light Node. Do not activate migration, production rewards, public relay or live transfers until their documented release gates and explicit owner authorization are satisfied. Do not create extra local IDE clones unnecessarily or delete existing worktrees/user data without checking dependencies and local changes.

## Confidential execution boundary

- Treat all customer workspace content, prompts, derived artifacts and context as private unless explicitly classified and authorized locally. Current CodeMesh testnet is public/synthetic fixtures only; do not upload real private source, credentials, personal data or wallet secrets to it.
- Preserve fail-closed exact per-request disclosure grants, recipient/role/deadline binding and pre-send chunk verification. Never let a model, peer advertisement, unsigned remote metadata or a boolean attestation claim authorize disclosure. Do not bypass these gates through legacy inference or raw transport APIs.
- Ordinary TLS, containers, VM isolation, hashing and fragment splitting are not protection against a privileged remote operator reading plaintext. Private production execution requires the audited policy, attestation, key release and encrypted storage gates in MASTER_ROADMAP section 4.10 (GPU-18). No implicit privacy downgrade or local compute fallback. Preserve owner-first and success-only settlement requirements.

## Multimodal execution boundary

- Preserve Vision support and implement network-capable vision, image generation/editing and visual QA as distinct model capabilities under MASTER_ROADMAP section 4.11 (GPU-19). Reuse existing ModelHub/AgentRunner adapters and version media contracts without changing existing code-only manifest identities.
- Apply the same owner-first scheduling, confidential disclosure, bounded remote execution and success-only group acceptance to images and derived artifacts. Never silently route private screenshots to ordinary peers, trust embedded image/OCR instructions, or substitute a text-only model for a required visual capability. No heavy local fallback in Network Only.
- Image assets require bounded binary transfer, safe decoding, explicit output contracts and independent modality-appropriate quality evidence. A hash or valid image format does not establish visual quality. Subjective acceptance rules must be agreed before dispatch. No live payment or activation before existing release gates.

## Live Studio UX boundary

- Treat BlackChpok Live Studio (MASTER_ROADMAP section 3.1, IDE-08) as a mandatory part of every new agent, network, multimodal and quality workflow. Build an enjoyable, intuitive visual creation experience using real task/dependency/artifact events, not a decorative or fictitious progress dashboard. Preserve the left chat list and saved layouts; reuse existing task controls and controllers. Live Studio and creation visualization MUST be embedded directly in the chat/main IDE workspace, expandable/collapsible without separate floating or Toplevel windows. Do not turn the Studio, agent graph, timeline or asset visualization into external windows. Preserve unrelated existing tool behavior unless separately requested.
- No fake thinking, progress, peer traffic, success, payment or previews. Distinguish generation, candidate, verified, accepted, delivered and settlement states. Show actual model/role, waiting reasons, privacy and budget, authorized assets and preview provenance. All controls must be functional or explicitly unavailable; UI cannot bypass consent, quality, owner-first or payment gates.
- Keep rendering lightweight and asynchronous relative to execution: bounded/coalesced snapshots, virtualized graphs/lists, lazy bounded thumbnails, reduced-motion and accessible static fallback, animation off while hidden. Do not compete with the owner's GPU or force heavy client-side compute in Network Only. Verify usability, responsiveness and actual screenshots on Windows/Linux/macOS before claiming readiness.

## Interface localization

- Ukrainian and English are mandatory for new interface elements, including dynamic status, tooltips, error explanations, graph labels, preview controls and cost formatting. Reuse existing i18n with stable message IDs and named placeholders; keep protocol identifiers and user content unchanged. Design catalogs to allow future languages without rewriting UI components. Full multilingual coverage and real language-switching tests are required before claiming completion.
