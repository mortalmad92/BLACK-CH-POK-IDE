# BLACKCHPOK IDE — repository development rules

## Start here: resume and save progress

These instructions apply to every human or AI contributor, regardless of provider or chat history. At the start of a session or after losing context, read these three sources in order:

1. This `AGENTS.md`.
2. The [current project status](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/PROJECT_STATUS.md) on `STABLE`.
3. The relevant requirement, stage and acceptance sections of [MASTER_ROADMAP.md](docs/MASTER_ROADMAP.md).

The machine-readable operational record is `docs/project_state.json`; `docs/PROJECT_STATUS.md` is its generated view. The roadmap remains the requirements authority. Do not maintain a competing status in provider-specific memory files. [Coordination issue #17](https://github.com/mortalmad92/BLACK-CH-POK-IDE/issues/17) is a fallback pointer when a checkout or status link is stale; verify its referenced branch and revision too.

### Before implementation

- Run `python tools/project_state.py --resume` for the recorded task and `python tools/project_state.py --check` for local consistency. Both commands are read-only and offline; they do not establish live GitHub state.
- Verify the live remote working branch and full source SHA, the PR head/base, and applicable CI evidence. Compare them with the record before choosing work. Keep the last implementation SHA separate from later documentation commits; a recent timestamp does not establish that code or CI is current.
- Inspect the checkout, dirty/untracked paths and unpushed commits. Preserve existing work; do not reset, delete, overwrite or silently discard it to match a checkpoint. Continue useful recorded work on STABLE; do not resume retired branch workflows. Do not create a new branch merely because a new conversation began.
- Use one coordinator for shared status and integration claims. Publish branch changes against the expected remote revision with a non-forced update and verify the relevant per-run lease before editing. Keep one active writer and reconcile any newer historical refs before editing. The claim in `project_state.json` is advisory, not an enforced lock; review newer commits, partial work and ownership before taking over an expired claim.
- For implementation tasks, prioritize substantive code that completes the next bounded behavior. Run checks needed for the changed risk or an existing acceptance gate; reuse applicable evidence for unchanged scope. Do not spend successive sessions repeating passed checks or replacing implementation with reports.

### Single STABLE branch — owner decision 2026-12-16

All active development and continuity work uses `STABLE` and [PR #51](https://github.com/mortalmad92/BLACK-CH-POK-IDE/pull/51). Do not create separate worker/Codex branches or reactivate parallel automations. Historical branches and receipts must remain reachable until their exact changes and ancestry are reconciled. Preserve the original commit history, unfinished work, tests, and security boundaries. `main` remains the published baseline; no production release, migration, transfer or main merge is authorized by consolidation. Use non-forced expected-head publication and refresh exact evidence after every coherent batch. Old worker instructions and receipts are historical, not current authority.

### Owner-directed sequential stabilization — 2026-12-16

Follow the mandatory local-agent-first order at the top of MASTER_ROADMAP.md. Finish Local Only (native engine, tool calling/discovery/MCP, chat UI/history, point edit, verified execution, queue/cancel/recovery, Guardian), then NEUROMESH long-chat memory and bounded context plus safe KV/RAM/VRAM/model release/reload; both belong to the first acceptance phase. Local chat must not require wallet, cloud, blockchain or subagents. Only then resume cabinet/2FA/status/global chat, then independent Chain/Light Node/network, and finally subagent/fabric integration and release. Preserve existing code and unfinished items; no parallel expansion, no new branch or unnecessary file. A physical test blocker is not acceptance; continue only independent work within the current phase. Fix regression CI before feature expansion and prove actual end-to-end use. Existing security and production authorization rules remain mandatory.

### Checkpoint and handoff

- Save after each coherent code change and before yielding for CI, another blocker, a handoff or context exhaustion. The coordinator records the exact implemented revision, observed evidence, unresolved requirements and next atomic action in `docs/project_state.json`; update the corresponding roadmap evidence when its status changes and publication is authorized. Historical worker receipts remain immutable evidence.
- Distinguish published WIP commits from unpushed commits, dirty files, untracked files and unpublished patches. Publish authorized work to the recorded branch and verify the remote result before describing it as saved on GitHub. If publication is blocked, record the blocker and unavailable work without claiming another session can retrieve a local-only patch.
- The coordinator regenerates the shared view with `python tools/project_state.py --render`, then runs `python tools/project_state.py --check` after canonical checkpoint changes. Workers use read-only resume/check and publish their own receipts; they do not render or edit shared status. Update the existing PR/coordination record when authorized, and explicitly release or transfer the run claim. Keep checks pending, skipped or unavailable when that is their observed state.
- Context capacity and abrupt termination can prevent a final save; frequent published checkpoints reduce that risk. This protocol does not provide automatic execution or persistent chat memory. Do not reactivate disabled automations or authorize a main merge, migration, production deployment, rewards or live transfers merely through a status update. Verified incremental main merges follow the owner directive below. Existing release and owner-authorization rules still apply.

## Stable consolidation — mandatory owner directive (2026-12-16)

- **Default: zero new code files or modules.** Finish, integrate, optimize and test existing implementation before adding anything. This applies to humans, local agents and every delegated worker, even where an older autonomy policy permits arbitrary file scope. Do not create another review/prototype/simulation, parallel runtime, wallet, ledger, router, recovery stack, benchmark runner, compatibility facade or report merely to defer completion.
- Before an exception, inspect existing entry points, callers, tests, packages and equivalent modules. Record in the existing PR/checkpoint the exact unmet requirement, searched paths, why extension/reuse is unsafe or impossible, minimum necessary file, dependency/packaging impact, and tests. Exceptions are for demonstrable necessity (security isolation, independent install boundary, OS adapter, or otherwise unavoidable architecture/test boundary), not convenience. Reject unexplained new source/test modules during review. Prefer extending existing tests and benchmarks. No new branches without explicit owner direction.
- Consolidate overlapping implementations only after proving caller coverage, format/API compatibility, data preservation, independent product packaging and regression equivalence. Never delete a module based on its name, replace historical ledger or secrets, or strip a feature simply to reduce file count. Test fixtures remain isolated, not alternative production products.
- Follow the prioritized Stable closure sequence in MASTER_ROADMAP §8.3; complete an actual end-to-end slice, close blockers and reconcile CI before widening its scope. While a concrete blocker remains, finish independent work in existing modules, keeping the blocked item explicit. Do not add new product scope or reactivate disabled automations. Optimize measured hot paths, not speculative rewrites. No acceptance credit for more files, more fixtures or documentation alone.

## Public Stable publication — mandatory owner directive (2026-12-16)

- **Incrementally merge Stable-ready components into main; publish the full public Stable release only at 100% verified full-project readiness.** Owner clarification 2026-12-16 supersedes the blanket main freeze. Review a dependency-closed package against current main, require applicable exact-candidate CI, relevant physical checks, backward compatibility and no regressions or premature activation. Preserve unfinished packages in development/integration branches or draft PRs; an incomplete whole project does not by itself prohibit a verified component merge. No public Stable tags, release packages, auto-update rollout or production launch before all 47 requirements, S0–S7, P0–P4 and full-project release acceptance are recorded for the exact integrated candidate.
- Require complete current CI, actual supported-platform and hardware acceptance, no unresolved required checks or work items, separate explicit production authorization and verified release artifacts. Use `python tools/project_state.py --check-public-release` and the release workflow's candidate tree check. A local validator is not proof of live GitHub evidence: independently verify live refs, required jobs and owner decision. Preserve keys/history and rollout/rollback gates. Never bypass the publication check by creating tags on older revisions, editing acceptance records without evidence or changing workflow triggers.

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

## Continuous UI/UX and performance modernization (2026–2027)

- Treat MASTER_ROADMAP §3.1 modernization as an ongoing acceptance criterion for every affected UI package, not a separate rewrite or optional final polish. Compare current official IDE release notes before major UX work and releases; adopt proven useful patterns, distinguish future 2027 proposals from observed releases, keep BlackChpok identity. Improve existing themes, icons, layouts, editor, chat, onboarding/settings and cabinets in coherent increments.
- Preserve message-embedded Live Studio, left chat list, existing shortcuts, permissions and saved layouts. Use responsive/HiDPI and ultrawide layouts, accessible contrast, keyboard focus, UA/EN, reduced motion and low-resource behavior. No fake progress, duplicate UI architecture, unnecessary files or new framework without measured benefit.
- Profile same-workload before/after startup, input-to-paint p50/p95, streaming, scrolling and CPU/RAM/VRAM. Reuse existing tests, diagnostics and benchmarks; require actual interaction and sanitized screenshots on applicable Windows/Linux/macOS, relevant regression/CI and no unexplained slowdown before declaring a UI package Stable-ready. Incrementally merge verified packages into main; retain full public release gate.

## Interface localization

- Ukrainian and English are mandatory for new interface elements, including dynamic status, tooltips, error explanations, graph labels, preview controls and cost formatting. Reuse existing i18n with stable message IDs and named placeholders; keep protocol identifiers and user content unchanged. Design catalogs to allow future languages without rewriting UI components. Full multilingual coverage and real language-switching tests are required before claiming completion.

## Post-Stable multiplatform ecosystem — deferred owner roadmap

- Follow MASTER_ROADMAP §10 only after the first public Stable IDE/Chain/Light Node release, all current acceptance gates and tests, actual stable network operation, recovery evidence and explicit owner go-ahead. Do not open mobile work branches, add mobile dependencies, or create mobile prototypes during current Stable consolidation. Desktop executable/installable deliverables remain a first-Stable requirement; verified component merges into main continue.
- Subsequent scope: signed Android APK/AAB and iOS/iPadOS apps, other verified OS packages, unified wallet/profile, private messenger and voice/video calls, P2P file/photo/video exchange, social feed, mobile agent/remote-PC coding and token-paid Network Only, opt-in resource-bounded mobile DHT. Reuse the existing canonical protocol, consent, secure storage, Guardian, delivery and useful-result payment contracts. Never put private user/media data on an immutable public ledger, promise background availability or bypass OS permissions. Verify current platform/store/legal/security requirements at implementation.
- Apply §10.7 decentralization: independent bootstrap/routing/relay/storage roles, direct-first encrypted P2P, signed off-chain social events, opt-in encrypted offline delivery, no mandatory central identity or content server, no private payload on chain. Explicitly distinguish unavailable paths and OS background constraints. Preserve canonical chain finality, privacy, content controls, scoped remote execution and independently verified useful-service payment. Prove failure of an individual hosted service does not break available independent routes; do not promise unconditional availability or deletion of third-party copies.
- Keep this deferred phase out of the first release's 47-requirement denominator and unfinished-work gate; track as future scope, not current acceptance evidence. No feature or platform readiness is claimed by its roadmap entry.
