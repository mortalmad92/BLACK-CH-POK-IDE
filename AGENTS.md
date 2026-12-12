# BLACKCHPOK IDE — repository development rules

## Start here: resume and save progress

These instructions apply to every human or AI contributor, regardless of provider or chat history. At the start of a session or after losing context, read these three sources in order:

1. This `AGENTS.md`.
2. The [current project status](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/integration/design-and-blockchain/docs/PROJECT_STATUS.md) on `integration/design-and-blockchain`.
3. The relevant requirement, stage and acceptance sections of [MASTER_ROADMAP.md](docs/MASTER_ROADMAP.md).

The machine-readable operational record is `docs/project_state.json`; `docs/PROJECT_STATUS.md` is its generated view. The roadmap remains the requirements authority. Do not maintain a competing status in provider-specific memory files. [Coordination issue #17](https://github.com/mortalmad92/BLACK-CH-POK-IDE/issues/17) is a fallback pointer when a checkout or status link is stale; verify its referenced branch and revision too.

### Before implementation

- Run `python tools/project_state.py --resume` for the recorded task and `python tools/project_state.py --check` for local consistency. Both commands are read-only and offline; they do not establish live GitHub state.
- Verify the live remote working branch and full source SHA, the PR head/base, and applicable CI evidence. Compare them with the record before choosing work. Keep the last implementation SHA separate from later documentation commits; a recent timestamp does not establish that code or CI is current.
- Inspect the checkout, dirty/untracked paths and unpushed commits. Preserve existing work; do not reset, delete, overwrite or silently discard it to match a checkpoint. Continue useful recorded work on its existing branch; the authorized autonomous team may choose its next ready roadmap task under the policy below. Do not create a new branch merely because a new conversation began.
- Use one coordinator for shared status and integration claims. Publish branch changes against the expected remote revision with a non-forced update and verify the relevant per-run lease before editing. Prefer complementary scopes; the scheduled team uses isolated branches and reconciles overlaps as described below. The claim in `project_state.json` is advisory, not an enforced lock; review newer commits, partial work and ownership before taking over an expired claim.
- For implementation tasks, prioritize substantive code that completes the next bounded behavior. Run checks needed for the changed risk or an existing acceptance gate; reuse applicable evidence for unchanged scope. Do not spend successive sessions repeating passed checks or replacing implementation with reports.

### Authorized scheduled implementation team

The owner requested the maximum available project automation team on 2026-12-12 and then explicitly granted freedom to decide what to implement. The current role registry and autonomy policy are in docs/project_state.json under coordination.automation_team. These operational permissions do not change roadmap acceptance or production authorization.

- Workers independently choose and refine the next useful, unblocked roadmap behavior, its implementation, necessary refactors, supporting dependencies and focused verification. Finish useful existing work first. Initial work items and seed_paths are starting points; they are not permanent task or file limits. Prefer the role's mission, then take complementary ready work elsewhere when blocked. Ordinary implementation decisions need no new owner or coordinator approval.
- Read the latest policy and registry from integration/design-and-blockchain, then live refs, peer receipts and PRs; a worker checkout's older copy does not restore superseded task/file restrictions. Record the selected task, roadmap IDs, priority rationale, dependencies and actual scope in the worker's own run_receipt_path. Prefer complementary work; avoid duplicating the same active task when independent useful work exists. Necessary production, test, UI glue and UA/EN changes are allowed on the worker's own branch.
- Use an isolated worktree/checkout and a stable dedicated branch. Before edits, acquire a per-run expected-head, non-forced lease in that branch's receipt, with a unique run nonce and expiry of at most four hours. Respect another live run and preserve all prior work. Role authority persists until explicitly reassigned/revoked; old initial assignment expiry alone does not revoke it. No idle heartbeat commits. A lease protects its branch only, not files in other branches.
- Publish coherent code batches and focused evidence on the worker branch, optionally one draft PR to automation/agent-runtime. Append ready_batches with immutable base/source SHAs, task/roadmap IDs, paths, dependencies and actual check results. A ready batch pins that SHA, not the entire branch: workers may continue with fast-forward commits without waiting for another generation. Never rewrite or silently replace an advertised batch. Preserve predecessor dependencies: a descendant of a rejected batch is not independent; publish a corrective descendant or separately based independent work.
- The coordinator pins each intended batch SHA and integrates exactly that reviewed range; a newer PR/branch head is not automatically included. Advance the per-worker integration_cursor only after checked integration and record which source SHA/batch it includes. Shared runtime/UI/catalog overlaps are resolved during integration by checking both implementations and their contracts. No worker may overwrite another branch or discard its work. Self-selection and receipt discovery are advisory coordination, not guaranteed global exclusion.
- Only the coordinator writes canonical checkpoint/rules/workflow files listed in coordinator_owned_paths, aggregates ready work, maintains acceptance evidence and performs checked integration merges. Workers record completion and handoff in their own receipts. The coordinator adds the required central checkpoint before one coherent integration PR; the existing integration gate remains intact. Runtime integration_hotspots are not blanket edit prohibitions.
- The coordinator can reprioritize missions and dependencies, reassign stalled work, and complete required glue without asking the owner for ordinary engineering choices. Verify unique role/branch/receipt identities, live refs, lease ownership, changed-path overlaps and dependencies. The standard checkpoint validator does not validate this team extension or live runs.
- A completed seed task, a ready batch awaiting integration, lack of the preferred model, or one blocked item does not justify stopping. Select another ready implementation. Pause only for explicit owner instruction, verified full-project acceptance, or a concrete access/environment/authorization blocker that prevents all useful authorized work. Report that blocker once and resume when it changes. A saved schedule does not establish model identity, successful execution or completed product behavior.

### Checkpoint and handoff

- Save after each coherent code change and before yielding for CI, another blocker, a handoff or context exhaustion. The coordinator records the exact implemented revision, observed evidence, unresolved requirements and next atomic action in `docs/project_state.json`; update the corresponding roadmap evidence when its status changes and publication is authorized. Delegated workers put these details and ready batch SHAs in their own branch receipts for coordinator aggregation.
- Distinguish published WIP commits from unpushed commits, dirty files, untracked files and unpublished patches. Publish authorized work to the recorded branch and verify the remote result before describing it as saved on GitHub. If publication is blocked, record the blocker and unavailable work without claiming another session can retrieve a local-only patch.
- The coordinator regenerates the shared view with `python tools/project_state.py --render`, then runs `python tools/project_state.py --check` after canonical checkpoint changes. Workers use read-only resume/check and publish their own receipts; they do not render or edit shared status. Update the existing PR/coordination record when authorized, and explicitly release or transfer the run claim. Keep checks pending, skipped or unavailable when that is their observed state.
- Context capacity and abrupt termination can prevent a final save; frequent published checkpoints reduce that risk. This protocol does not provide automatic execution or persistent chat memory. Do not reactivate disabled automations, merge into `main`, or authorize migration, production deployment, rewards or live transfers through a status update. Existing release and owner-authorization rules still apply.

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
