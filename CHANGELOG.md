# Changelog

All notable product changes in BlackChpok IDE, BlackChpok Chain and BlackChpok Light Node are documented here. Versions follow Semantic Versioning. Internal implementation evidence remains in [HANDOFF](docs/blackchpok_handoff.md) and [progress](docs/blackchpok_progress.md). Development versions are not STABLE releases or authorization to deploy or activate the network.

## [Unreleased]

- Restore the Python/Tk workbench design in native Rust with scoped chat history, local archive preferences, file tabs, syntax highlighting and Model Hub tabs. Recover failed queue submissions without overwriting newer drafts.

- Restore the split workbench, project explorer, agent composer, command palette and workspace cards from STABLE in native Rust. Model Hub opens separately. Local drafts require an explicit handoff to a selected workspace and chat.

- Light Node refuses to start a file-resume service when recovery skipped the proof. Negative process checks identify each input separately.
- Native agent prompts distinguish completed reads and applied edits. Test diagnostics report token counts without model output.

## [0.1.0-dev.21] - 2026-12-31

- Add explicit native Windows registration for a new fixed-name offline Chain or Light Node as LocalService demand-start, after the real pinned preflight. No overwrite, automatic elevation, ACL changes, startup or live activation. Verify the created registration and stopped state; ambiguous outcomes require observation, not retry.
- Integrated release candidate gate: build the three optimized Windows x64 product executables from the same exact SHA, verify versions and distribution layout, inventory hashes and collect exact locked dependency notice candidates. No public binary redistribution before legal/security/physical acceptance.
- Full existing cross-platform candidate matrices requested. Prior dev.20 focused CI passed; original dev.21 Windows optimized layout, native bridge review and portability passed. Corrected Windows TLS test compilation boundary without adding GUI dependencies to the probe.
- Added explicit per-role Windows automatic/demand-start configuration and inspection. Changes affect future boot only and require protected exact registration; enabling repeats real preflight.
- Integrated cancellable Windows x64 Engine V5/Guardian host preparation in the normal IDE queue and `--agent-profile` entry. Exact independently reviewed build-pinned profile, retained runtime/model and compiler, budget and continuation checks, existing Start and effect approvals. No trust pins supplied yet; actual runtime admission remains outstanding.

- Connect independently admitted public research to Guardian host preparation, retain original workspace identity and accept the first goal directly on Start using durable single-writer acknowledgment. No private query egress or admission override.

- Extract callable authenticated history fetch/serve into the isolated TLS library, sharing existing bounded channel and native envelope with the independent process scenario. Real loopback TCP only until independent operational admission; no live network activation.

- Connect authenticated history transport to the existing leased segmented Chain source and retained Light Node cycle; share revocation-checked proof writing and durable synchronization, without duplicate storage or network activation.

- Add bounded native-service loopback history listener and retained Light Node consumer, exact provisioned ranges, continuous resource revocation, stop and end-to-end scenario on real finalized fixture storage.

- Remember exact admitted Engine/Guardian profile in IDE preferences and prepare once on next launch, with retained digest fence, cancellation and explicit Start. No trust elevation or idle save.

- Add explicit paired Chain/Light Node Start/Stop, independent exact SCM desired-state observations with bounded readiness wait and per-role results; no implicit registration or retry.

- Remember/forget separate inert node configurations, restore without execution, inspect exact registered role and wait for verified single-node SCM state using the existing bounded desired-state controller.

- Exercise real CPU inference, abort, sampled tokens, embedding and context reuse in the isolated native bridge review using a pinned public fixture; restore exact first-goal draft staging and resume unsaved worker drafts without resubmission.

- Reject unsupported CPU instruction sets before V5 loading, reserve host CPU capacity for IDE/Guardian/node roles, expose actual compatibility, and preserve exact remembered model context across restarts.

- Reuse the native role admission and host-wide leases for isolated TLS-managed Chain/Light Node synchronization and Explorer. Add bounded native action-format regeneration and real hosted LPAC/compiler/agent integration gates with the existing public model fixture. No independent admission or live activation.

- Select exact independently admitted models from Model Hub without rebuilding for each listed model, retain selected model identity and context, and strengthen native retained-service path separation. Correct typed TLS plan handoff.

- Resolve LPAC's own local application directory via Win32, retain exact scratch and isolation, capture immediate launch error/stage in hosted review, and trigger review for real Rust entrypoint changes.

- Resume a previously interrupted native Light Node history intent through bounded authenticated loopback exchange, retaining the original role/receipt fences and continuing the same managed synchronization path after verified recovery.

- Add suspended-child package access comparison to Guardian's Windows LPAC gate, retaining fail-closed checks and adding a real ordinary AppContainer negative rehearsal.

- Resume exact partially published Light Node history without fetching or applying the same block twice; reconcile only missing durable receipts after canonical replay.

## [0.1.0-dev.20] - 2026-12-31

- Add cooperative Windows SCM Stop for the exact provisioned offline Chain/Light Node, with retained executable pin, exact registration, running state, STOP capability and stable PID observation. No process termination or automatic retry.
- Unify Check/Start/Stop cabinet worker and CLI control, serialize other cabinet operations during the request, refresh SCM observations after effects, and distinguish requested control from readiness or recovery.
- Authored focused lifecycle state regressions; Windows IDE CI pending. Actual installed service start/stop and ACL review remain outstanding.

## [0.1.0-dev.19] - 2026-12-31

### Added

- IDE cabinet and explicit native CLI can request a Windows SCM start of an independently provisioned, exact offline Chain or Light Node service. Reuses retained executable pin and real local admission, checks stopped state, exact canonical local command, LocalService account and dependency-free demand-start registration, and sends no extra service arguments. A request receipt is not a readiness claim.
- The worker distinguishes an accepted start request from a completed read-only check, does not retry an ambiguous effect, and does not cancel a submitted start on IDE closure. The service repeats its own admission under its account; no service registration, elevation, automatic startup, online activation or stop authority.

### Verification

- Authored canonical registration negative cases. Targeted Windows IDE CI pending; actual installed SCM start and independently reviewed registration/storage ACLs remain physical acceptance prerequisites.

## [0.1.0-dev.18] - 2026-12-31

### Added

- Continuous AI Agent retrieves optional semantic context from up to four recently read small files in the same resident workspace/chat, using the already admitted native local embedding capability. Current files are checked through Guardian and the current task ticket. No cloud export, background crawl, new persistent writes or edit authorization.
- Native Engine V5 propagates the actual worker cancellation flag to embeddings, checks exact model scope and decoding position, and invalidates prefix reuse on failure. Unavailable optional embeddings do not publish partial recall.
- Revalidate retrieved excerpts even when subsequent observations follow them; preserve their visibility in the exact measured optional prompt budget. Expose actual retrieval counts in the IDE.

### Verification

- Authored Rust regressions for resident recall, stale excerpts, cross-chat isolation, unavailable capability, cancellation and native cache integrity. Candidate CI pending, including targeted Windows IDE compilation. No physical V5/Guardian acceptance or deployment claimed.

## [0.1.0-dev.17] - 2026-12-31

### Added

- IDE cabinet runs the pinned native Chain or Light Node retained-service preflight in a cancellable background worker. Explicit structured inputs, no shell, no persistence or service start. Closing the cabinet fences late responses and shutdown waits for its owned worker.
- Initial independently admitted V5 read-only and Guardian starts now support automatic CPU/F16 context selection within the exact model geometry, independently admitted RAM ceiling and current protected host reserve. The resolved context is frozen into the session identity; resume still requires an explicit unchanged identity.

### Verification

- Authored targeted admission and cabinet lifecycle regressions; candidate CI pending. Physical V5/Guardian and live network acceptance remain separate.

## [0.1.0-dev.16] - 2026-12-30

### Added

- IDE `--service-preflight` uses the real native retained service check for either role, with an independently supplied executable pin, strict role-specific argument validation, retained executable handle and bounded child supervision. No service start or recovery.
- Extend actual IDE/native process regressions for successful checks, wrong executable digest, stale retained floor, missing cache root and forbidden extra arguments.

### Verification

- Candidate CI pending. No installed service registration, live transport or independently admitted Engine/Guardian runtime is claimed.

## [0.1.0-dev.15] - 2026-12-30

### Added

- Both independent native roles expose an explicit one-shot `service-check` using the exact ordinary retained-service admission path. It checks existing canonical storage, independent retained authority and the verified tail without starting a service manager, signaling readiness, publishing the Explorer cache, allowing recovery or enabling networking.
- Actual native process regressions cover both role checks, wrong role, stale receipt, missing cache root and rejected recovery arguments.

### Verification

- Candidate CI pending; this check is not live service readiness, installation, activation, or independent native runtime approval.

## [0.1.0-dev.14] - 2026-12-30

### Fixed

- Distinguish confirmed transport outages from identically typed local I/O failures. Only the explicit transport failure provenance permits local-only continuation; compiler, body and executable verification failures retain the existing fence.
- Add a real agent-core regression for local result review and settlement after a confirmed outage, no refetch, unchanged workspace, and rejection of unconfirmed failures.

### Verification

- Candidate CI pending. Independent runtime and operational gates unchanged.

## [0.1.0-dev.13] - 2026-12-30

### Changed

- Agent continues local work after a confirmed optional public research transport outage, with an explicit unavailable observation, no partial documents or automatic retry. Permission, integrity, response policy and cancellation failures remain fenced.
- Native prompt preparation prioritizes accepted local history and admits up to two ranked references per category within one measured budget; optional context scales with actual window (1/32, at most 1024 tokens), preserving reply room and guarded source observations.
- Agent UI reports the offline research state.

### Verification

- Authored transport/failure-fence and exact measured prompt regressions; candidate CI pending. Real native model, compiler and live role admission remain separate.

## [0.1.0-dev.12] - 2026-12-30

### Changed

- Model Hub estimates and admitted Engine V5 CPU loads use the same protected host RAM reserve as the resident agent governor. Existing independent host budgets can only shrink, and the native loader rejects a post-allocation headroom violation before task reservation.
- Agent metrics expose last sampled available RAM and the protected reserve; no additional idle sampling or persistence.

### Verification

- Candidate CI pending; native model admission and physical resource acceptance remain independent.

## [0.1.0-dev.11] - 2026-12-30

### Fixed

- Acquire the history inspection borrow only after navigation and exact ID refresh have cleared stale state. Resolves the dev.9 E0506 compile error without retaining obsolete inspection data.

### Verification

- Extend the real native process acceptance fixture to use a pinned Chain installation through the actual IDE, deny balance and duplicate role, and reject missing archive paths without creation. Successor CI pending.
- Dev.8 focused CI completed successfully. Dev.9 Chain and isolated TLS passed; Platform failed at the IDE borrow error.

## [0.1.0-dev.10] - 2026-12-30

### Added

- The existing IDE cabinet and pinned query can inspect the exact retained head of either native Chain or Light Node. Public balance remains Light Node only.
- The pinned client uses a dedicated inspection session on both binaries. The server requires existing storage and rejects ingest, export and other non-inspection commands before dispatch. Legacy review modes remain available to their existing callers.

### Verification

- Authored client, cabinet and native opcode regressions; candidate CI pending. Independent live network and operational acceptance remain open.

## [0.1.0-dev.9] - 2026-12-30

### Added

- Find an exact task ID directly in the active queue or immutable archive from the IDE. Existing digest-pinned indexes and revision checks are reused; only the matching row is displayed and cold content remains on demand.
- Return to the prior history page without changing the draft or task scope. Exact absence is distinct from a failed read; no new history writes or authority.

### Verification

- Candidate CI pending; no release or physical acceptance.

## [0.1.0-dev.8] - 2026-12-30

### Added

- Model Hub lists both standard local model folders with one explicit action, retaining available results when the other directory is missing or denied.
- Search the combined catalog by model name or folder; distinguish identical filenames by their directories and highlight the selected file. Existing model pin and independent runtime admission rules remain unchanged.
- Catalog cancellation discards late results; no provisioning, model load, download, or automatic writes.

### Verification

- Candidate focused CI pending. Prior dev.7 completed all six executed jobs, including Windows IDE; portability skipped under the existing focus policy.

## [0.1.0-dev.7] - 2026-12-30

### Added

- The ordinary IDE cabinet reads the actual Windows Service Control Manager state of both fixed native node services. Local, least-privilege, read-only observation distinguishes missing, stopped, pending, running, paused and inaccessible services; no service registration or start/stop authority.
- Inert `--service-status` query and shared exact service names used by native service entrypoints and the IDE. Other platforms explicitly report unsupported manager observation.

### Verification

- Exact dev.7 commit `8e7640f5e4a8d4ec0c423edc2cb43471eaacaeb4`: all six executed jobs passed (Linux and Windows IDE, Crypto, Chain, TLS probe and RustSec); portability skipped under the focused policy.

## [0.1.0-dev.6] - 2026-12-30

### Fixed

- Share the exact same native file verification and SHA-256 admission helpers between the IDE, Guardian, Engine bundle verification and isolated TLS review, without importing the IDE runtime into the TLS probe.
- Recheck the pinned local Light Node executable while the review session is idle and before sending Stop.
- Stage the exact native Light Node build as a single-link test installation, preserving rejection of hard-linked executables.

### Verification

- Chain, Platform and isolated TLS/RustSec passed all five executed jobs at exact commit `c0b19cc41ed0482fd87ee544c086f405aee4da22`. The native process test confirmed Cargo's build artifact had two hard links and the staged installed executable one.

## [0.1.0-dev.5] - 2026-12-30

### Added

- Advanced local Light Node offline review in the existing IDE cabinet: explicit independent trust confirmation, exact executable SHA-256 and retained receipt, optional public asset/account balance, owned read/stop session. No service registration, live network, signing or wallet authority.
- Same pinned session available through the native IDE command-line query, which requires acknowledged Stop before returning.

### Verification

- Chain, IDE and TLS advisory passed; TLS probe failed to compile due to missing shared module imports. The native Crypto process test failed with Scope (probable Cargo hard-link fixture mismatch; successor verification required). No physical or operational network acceptance.

## [0.1.0-dev.4] - 2026-12-30

### Fixed

- Preserve unsaved editor preview drafts when switching files, search results or workspaces; require explicit discard.
- Keep the verified workspace directory identity across browsing, direct file reads, project search and transfer to the local AI task queue. Refuse replaced directories and retain failed task drafts.
- Keep a drafted task bound to its selected conversation and workspace until it is saved or discarded.

### Verification

- Chain, Platform and isolated TLS CI passed all five executed jobs at exact commit `9509432fc30f13de1d278b11c1bcd720cc69cef4`. Portability skipped under focused policy; no native provider or live network admission implied.

## [0.1.0-dev.3] - 2026-12-30

### Added

- One-click local model discovery in the existing Model Hub for the historical portable userdata/models layout and the standard local app profile. No folders created or models loaded by scanning.
- Coordinate Model Hub inspection and the prepared/running agent session so a large inspection cannot overlap GUI Start or change model selection during the session.

### Verification

- Chain, Platform and isolated TLS CI passed all five executed jobs. Independent native provider and network admission remain open.

## [0.1.0-dev.2] - 2026-12-30

### Added

- The three actual product executables report their synchronized version using `--version` without starting services or opening user data.

### Fixed

- Unknown IDE command-line arguments no longer silently open a graphical session.
- The isolated TLS audit now compares the exact previously reviewed dependency and notice inventory after restoring only the two coordinated local package version fields. The current artifact and full RustSec audit still use the actual lock.

### Verification

- Chain, Platform and isolated TLS CI passed all five executed jobs, including the strict notice fingerprint and RustSec gate. Portability was skipped by the focused matrix policy. Native provider and network admission remain open.

## [0.1.0-dev.1] - 2026-12-30

Initial coordinated Rust development version. This entry summarizes the existing development baseline through `2bd0cf2`, not a newly released production product.

### Added

- A unified product version for IDE, Chain core and the shared crypto package used by Chain and Light Node; IDE version displayed in its window title and home panel.
- Native IDE panels for workspace editing, local queue, Model Hub, agent review and retained Explorer snapshots, including explicit local profile setup and conversation selection.
- Scoped, indexed long-term task history and prepared native agent start/resume paths for independently admitted models.
- Retained-only native Chain and Light Node service entrypoints, independent receipt recovery and pinned Explorer cache reading.

### Changed

- Native session lifecycle and cooperative cancellation, including post-load retained model/bundle checks and token preparation/cache fences.
- IDE coordinated shutdown protects outstanding drafts and waits for owned workers to settle.
- Ordinary native archive reopening is separated from explicit provisioning; retained Explorer verification checks exact externally supplied SHA-384 pins.

### Verification and limitations

- Parent `2bd0cf2`: [Platform CI 52807398167](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52807398167) succeeded. Versioned successor requires its own CI.
- Earlier integrated candidate `ab06c33`: 29/30 matrix jobs passed; macOS ARM64 TLS job was cancelled, not a confirmed test failure.
- Independent native Engine V5, Guardian and Rustls admission, physical platform acceptance and operational authenticated network activation remain open. No production release or live issuance is implied. CHPOK maximum supply remains 777,000,000.

Verification update for 0.1.0-dev.1: Chain and Platform plus isolated TLS probe passed (4 jobs); TLS advisory job rejected the changed notice fingerprint before RustSec execution. Fixed in the next development candidate, not retroactively marked accepted.
