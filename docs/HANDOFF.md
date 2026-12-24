# Development handoff

## 2026-12-24 — single Windows IDE executable policy

- Owner decision recorded in AGENTS.md, native architecture and OI-014. At inspected STABLE `230672ccfac02dd129d1e2eb8721ce22341ebf3b`, root Cargo.toml declares `blackchpok-migration` and rlib/cdylib; rust/native_menu/Cargo.toml declares independent `blackchpok-menu` workspace with root path dependency. Separate development targets are confirmed; actual shipped artifact inventory is not yet verified.
- Owner clarification: Blockchain and Light Node are approved optional separate Windows executable/process exceptions, automatically launched and supervised by the IDE with safe restart, duplicate prevention, authenticated IPC and graceful shutdown. Other IDE components remain integrated by default. Preserve canonical Rust modules and existing security boundaries.
- Documentation only; no Rust/Python code, build targets, existing work, runtime, release or production changes. No readiness credit. Next: inventory all binary targets and packaging, map integrated entry point and approved node exceptions, preserve isolation and test harnesses, verify Windows release gate. Do not stop or update the running owner build for this documentation decision.

## 2026-12-24 — native historical continuity

- Base: `55c80089a59ed6fa74c78b71fbfa2c2f970c9e40` (STABLE). Current candidate: require the independent native ledger anchor in the complete historical projection; see the final appended entry in [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl) for source identities and tests. Existing Python reference untouched; no dependency or site changes.
- Verification: independent synthetic archive SHA-256 and block hash matched; two Rust tests added, not run. Local Rust toolchain unavailable; exact-candidate CI, native store concurrency/physical verification and role/Guardian checks pending. No readiness or acceptance credit.
- Canonical scope: [project status](PROJECT_STATUS.md), [website policy](PUBLIC_WEBSITE_MAINTENANCE.md), [owner idea OI-007](OWNER_IDEAS.md). The optional Web-node remains a design proposal. No production deployment, real payments, new genesis or key enrollment.
- Next: review exact CI and dependency admission, close native process-lock/receipt parity, then independently scoped publication key custody and durable publisher sequence/reconciliation before HTTPS or archival service activation. Do not request ordinary owner-PC update until pre-PC gates pass.

## 2026-12-24 — publisher restart reconciliation candidate

- Base: `d295a43af124def3b9a757f58ad8065f19f9a3a4`. STABLE shared Rust public feed now has a single-pending publication journal, strict canonical serialization/restore and exact fresh GET readback reconciliation. No Python or dependency changes; site R6 unchanged. See latest [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl).
- Verification: prior native-anchor commit agent rules and source filename policy passed; compiler/provider runs queued. Two new Rust tests added, not executed (no local toolchain). No acceptance credit or production activity.
- Blockers: journal has no persistent storage, trusted monotonic pin or transport yet; expired unresolved packet deliberately blocks; long-gap ancestry proof, key enrollment/custody, native lock and physical tests remain open. OI-007 Web-node remains design candidate.
- Next: inspect CI; integrate journal with shared durable writer and independent pin/recovery policy, then authenticated expired-state reconciliation, scoped signing and HTTPS. Do not update owner PC before pre-PC gates.

## 2026-12-24 — website-first priority and immutable publication bundle

- Base: `b7d510e9e0cdf26c75f9d0ad1dfe33ae9d7e6e49`. Owner revised priority: verified public explorer first, then Rust OWNER/MEMBER login. Updated OI-003, AGENTS.md and current roadmap; preserve existing work item/acceptance scope and original-history/security prerequisites.
- Implemented local immutable journal + pending wire bundle save/restore and exact fresh readback after restart in shared Rust public feed, reusing canonical durable helpers. No Python, dependency or site source changes. One new filesystem test, not executed. Prior 527f748 agent/source policy CI passed; compiler/provider queued, no local Rust toolchain.
- Blockers: independent monotonic pin/enrollment, exclusive ownership, retention/crash recovery, expired-request reconciliation, signer and HTTPS, native/physical and exact CI/Guardian gates. No real history, key/credential changes, deployment or payment activation. OI-007 optional Web-node remains a design candidate.
- Next: inspect actual CI; connect independently scoped publisher pin and key custody, then authenticated expired-state reconciliation and HTTPS. No ordinary owner-PC update until pre-PC gates pass.

## 2026-12-24 — native migration dependency diagnostics

- Base: `f39650c1390493a5d7c284a08aa3621ed38d4763` (STABLE). Preserve verified linked codes without invented spans; hold nonactionable dependency-side failures before any repair intent. Shared local Rust pipeline and existing exact pinned interface resolver only. No Python or privacy-policy edits.
- Verification: incremental REVIEW audit found no new unique Rust or receipt content. Two regression additions (one extended test, one new fixture); static review only, Rust toolchain unavailable, CI and real Guardian pending. No acceptance credit.
- Next: verify exact candidate CI, review dependency-only held cases and extend genuine module ownership mappings; do not restart the running owner overnight build. Existing migration-specific detail and append-only evidence: [NATIVE_MIGRATION_OVERNIGHT.md](NATIVE_MIGRATION_OVERNIGHT.md), [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl).

## 2026-12-24 — native mixed compiler repair

- Base: `805195a884d17be1f36b04f6d8fb5094a414e62a`. Shared compiler dispatcher admits a narrow exact mixed-failure mutability trial, with original receipt and batch proof identities preserved. Rust only.
- Checks: regression fixture authored, not executed; local compiler unavailable, CI and actual Guardian pending. REVIEW incremental audit has no new unique drafts or receipts. No acceptance credit.
- Next: verify exact candidate CI and actual repair evidence; retain running owner build.

## 2026-12-24 — independently pinned Publisher restore candidate

- Base: `23e35c4e43857261ac06e3a8fccc0685a66f14d7`. Read-only dedicated Windows Publisher metadata target and fixed local bundle selection, saved signature/metadata verification and post-read recheck using shared Rust and isolated verifier. Concurrent migration work preserved. No Python/dependency/site changes or native writes.
- Verification: prior publisher commit agent/source policy CI passed; compiler/provider queued, Point Edit cancelled. One synthetic filesystem Rust test added, not executed; no local compiler. See [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl).
- Blockers: authorized native enrollment and monotonic pin advance under exclusive ownership, key custody, authenticated expired-state reconciliation, HTTPS, CI/Guardian/physical Windows. Read rechecks are not atomic. No owner-PC update or restart before gates.
- Priority remains verified public explorer first, then OWNER/MEMBER login. Original-history and account security gates unchanged.

## 2026-12-24 — native Publisher reservation candidate

- Base: `ce988b04c73392aa55e13e3a619eeef2ae1de306`. Existing enrolled Publisher metadata may reserve one verified pending packet after immutable durable save, exact prior-state check and post-write readback. Fixed Windows exclusive writer marker and separate scoped CredWriteW metadata path; shared Rust and isolated fixed verifier wrapper. Python untouched, no dependencies, site or production changes.
- Verification: previous ce988b0 agent/source policy CI passed, compiler/provider queued. One new filesystem regression test with synthetic pin store and signature callback, not executed; no local Rust toolchain. Microsoft native API docs reviewed. No real store writes, tests/Guardian/physical acceptance or acceptance credit.
- Blockers: independent enrollment/authorization, key custody/signing, authenticated reconciliation (including expiry and pending-clear), HTTPS, actual native lock/store/CI/model verification. Cooperating lock only; no hostile same-user CAS guarantee. No owner-PC update before gates.
- Next: validate exact CI; finish safe publisher enrollment and signing, then authenticated transport/reconciliation. Verified website remains first, then OWNER/MEMBER login.

## 2026-12-24 — preserve safe failed repair seeds

- Base: `54685cc71b24b29187091f3e39258da65ebe2dbe`. Detect lexical regression in latest failed repair relative to immutable root, reuse earlier verified strict-subset progress or fall back to root. Shared review predicate, Rust only; prior evidence and dependency gates retained.
- Verification: synthetic restart fixture added, static review only; actual Rust CI and Guardian pending. Incremental private review found no new unique candidate/receipt bytes. No acceptance credit.
- Next: verify exact CI and actual model repair outcomes; do not restart the running owner overnight build.

## 2026-12-24 — bounded assembly provenance recovery

- Base: `e12b730c1c7c7c6a09db68b493da2c6000db9110`. Distinguish compiler source limit from exact reconstructed assembly evidence length; retain artifact identity, receipt verification and fail-closed storage rules. Rust only.
- Verification: 500-part restart/corruption/recovery fixture added; size arithmetic 11280 Rust bytes / 70387 manifest bytes checked independently. Actual Rust CI and Guardian pending. No acceptance credit. REVIEW head unchanged at inspection.
- Next: verify exact CI and representative real assembly results; keep running owner overnight build untouched.

## 2026-12-24 — dedicated Publisher enrollment and signing candidate

- Base: `175a84a1aa021fa76e6ff9716ca6388af0a62bfa`. Separate system-generated Publisher seed in native OS credential storage, explicit offline enrollment with initial immutable journal/pin, fixed isolated Ed25519 signer bound to pinned public key and typed payload. Python untouched, no new direct library; enable existing provider zeroize feature. Root graphs unchanged. No live key enrollment or site writes.
- Verification: independently matched RFC 8032 TEST 2 public key/signature with Python cryptography; one Rust regression added, not executed. Local Rust toolchain unavailable. See [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl). Prior concurrent migration work preserved.
- Blockers: exact locked dependency graph/advisories/notices and CI, actual Windows lock/store and partial enrollment recovery, trusted public projection and consent, authenticated pending-clear/expiry reconciliation, HTTPS and owner-approved deployment. No real credentials, transaction activation or owner PC update. Two-record enrollment not atomic; no same-user isolation guarantee.
- Next: verify build and native custody; complete authenticated reconciliation and fixed-destination HTTPS. Website first, then OWNER/MEMBER login.

## 2026-12-24 — recurring public repair regression review

- Base: `42f6597a8b23d97acec63720b355d301ecbd6995`. Reuse shared lexical retention comparison before unchecked model repair compilation in the recurring whole/assembly lane. Preserve held candidate bytes, exact round evidence, existing receipts, deterministic proof and finite mode. Rust only.
- Verification: new synthetic restart and subsequent-round recovery regression fixture, not executed; actual Rust CI and Guardian pending. REVIEW head unchanged. No acceptance credit.
- Next: validate exact CI and representative repair outcomes; keep running owner overnight build untouched.

## 2026-12-24 — local model repair lexical preflight

- Base: `c75126b5378b5d484967d00040993ed3227672ca`. Share existing root-relative lexical review before unchecked local model repair compilation, including restart; origin is derived from verified generation or machine proof. Retain all exact held output, checked evidence, deterministic proofs and existing round rotation. Rust only.
- Verification: restart and later-round synthetic regression added, not executed; local Rust compiler unavailable. CI and real Guardian pending. REVIEW head unchanged at inspection. No acceptance credit.
- Next: verify exact CI and actual repair outcomes; keep owner overnight build unchanged.

## 2026-12-24 — fixed-origin Publisher HTTPS readback candidate

- Base: `79e81a1fc30bd34eed69899b3249ea90acc2b749`. Reuse actual Python bounded TLS/control transport references, current R6 GET contract, shared Rust journal/lease and verifier. Add Windows fixed-origin read-only WinHTTP and durable exact readback reconciliation. Refactor common pin commit path, retain all existing APIs and tests. No Python/dependency/site changes.
- Verification: one filesystem synthetic regression added, not executed; no Rust compiler locally. Previous 42f6597 agent/source policy checks passed; builds/provider queued, Point Edit cancelled. Official Microsoft API docs reviewed. See [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl). No live request or native writes.
- Blockers: actual compile/CI, Windows TLS/timeouts (per-operation, not hard deadline), provider lock admission, authorized fixed PUT and separately scoped token, expired-state reconciliation, key lifecycle/partial enrollment, trusted projection and owner-approved deployment. No ordinary owner-PC update before gates.
- Next: add authorized immutable-packet PUT path with no automatic resubmission of restored pending requests; retain GET exact readback and complete production gates. Website first, then OWNER/MEMBER login.

## 2026-12-24 — unblock Rust CI and coalesce STABLE push verification

- Base: `155c78c542f0532e8bf864ae7c3666a8d1b46717`. Correct E0597 lifetime in existing public-feed signature test fixture; no product behavior changes or removed assertions. Point Edit, native menu, PyO3, portable security and Ed25519 workflow concurrency now keeps running STABLE checks alive and coalesces superseded pending pushes. Other event and platform coverage retained.
- Verification: actual prior Point Edit three-OS failures inspected; static fixture and workflow review only. Exact-head CI pending. No hosted runner availability guarantee and no acceptance credit. No private candidate contents or local process changes.
- Next: allow a complete exact-head CI cycle instead of repeated superseding commits; inspect any real failures. Preserve all evidence and owner overnight process.

## 2026-12-24 — native Publisher one-shot PUT and CI regression repair

- Base: `0279208f8c554b4369292972bf98e31d4e918972`. Shared typed Publisher now composes native independently pinned review, fixed provider signature, immutable reservation and one application-level PUT via existing WinHTTP GET adapter; ACK leaves pending until exact fresh GET. Explicit consent and separately supplied host token; no product invocation or live publication.
- Previous actual CI workflow 51462591602 failed on Windows/Linux/macOS with E0597 at the historical signature test fixture; agent/source policy passed. Concurrent STABLE 0279208 independently fixed the same borrowed fixture lifetime; preserved its exact fix, workflow changes and all assertions. Added synthetic filesystem transport regression, including lost reply/replay refusal. Not compiled locally (no Rust toolchain); exact new CI pending.
- Blockers: provider lock/admission, real Windows TLS/credential tests, authorized token and configuration, owner-approved deployment, full original-history parity, expired pending reconciliation and OI-007 archive/bootstrap. No production action or PC update; website first then cabinet login.

## 2026-12-24 — automatic native Publisher cycle candidate

- Base: `ed3b62eb4a7990f760373139a297c455890db8fc`. Shared native journal chooses next sequence and pending GET route from verified local selection. One explicit host-driven fixed-provider cycle reuses existing publish and reconcile functions; valid ACK triggers immediate exact GET. Redacted outcomes only; no scheduler or product caller added. Python reference unchanged, no dependencies or site changes.
- Verification: exact base agent/source policy checks passed, build/provider checks pending. One portable Rust regression added, not executed; no local Rust toolchain. See [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl). No live request, credentials, writes or acceptance credit.
- Blockers: exact CI and provider lock/admission, physical Windows, trusted archive/authorization and host integration, durable time high-water, expired pending reconciliation, R6 config and owner-approved deployment; optional OI-007 remains design. Keep owner PC unchanged until pre-PC gates. Website first then cabinet login.

## 2026-12-24 — first exact canonical reuse repair lane

- Base: `a6fca0868c168868996eff77a77a3ea442c73a7b`. Real REVIEW observation identifies missing native ABI module and a nonfunctional normalized retention shim. Reuse only exact pinned M11 typed context.select ownership; existing canonical functions made const, same bodies and ABI; separate deterministic proof, original preserved, no model tokens. Existing Guardian metadata and fixed 768-case behavior oracle remain independent.
- Verification: old and new target digest arithmetic checked; new Rust fixture invokes real host rustc on checked-in canonical bytes and fixed oracle, tests interruption/recovery and no model dispatch. Fixture not executed here; CI and actual Guardian pending. No integration/acceptance credit. REVIEW unchanged unique corpus; 60 failed/156 unchecked of 216.
- Next: verify exact-head CI and real Guardian results, then expand only genuinely reviewed reusable contracts. Keep owner overnight build untouched.

## 2026-12-24 — shared checkpoint lock and pre-send history recheck

- Base: `4f28013ebfa5609524222da645e9d8f1b341e31f`. Preserve concurrent migration work. Reuse Python's fixed native checkpoint marker with existing Rust verified exclusive handle helper; compare the exact native startup/anchor/recovery/receipt selection around audit and again before one-shot PUT. No wallet lock across audit/network; clock rechecked. No Python, dependency, site or wire changes.
- Verification: one Windows lock regression added and existing history regression extended for changed receipt. No local compiler; tests not executed. Prior a6fca08 agent/source policy passed, several builds cancelled, Ed25519 pending. See [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl).
- Blockers: physical Windows lock interoperability, exact CI/provider lock and admission, trusted archive and product host integration, expiry/reconciliation and site config/authorized deployment. Pre-send snapshot recheck is not atomic across network; no same-user ABA guarantee. No real credentials, live requests, acceptance credit or owner PC update. Website first, then cabinet login.

## 2026-12-24 — bounded structural repair before truncation

- Base: `fcc271abd99b7edae9d212f536512801fa126c84`. Reuse verified bounded exact repair as primary on focused strategy turns when line repair is unavailable and an exact diagnostic view exists. Short candidates with a verified location may retain the full <=2048-byte Rust view; preserve all Python, exact preimages, measured budget, other strategies and Guardian. No extra AI request for the bounded primary.
- Verification: new short structural regression plus existing long excerpt/failure cases retained; static review only, actual Rust CI and Guardian pending. REVIEW 216 originals, 65 failed, 151 unchecked, no new unique draft/receipt content. No acceptance credit.
- Next: verify exact CI and representative actual repair outcomes. Keep owner running overnight build unchanged.

## 2026-12-24 — repair actual Ed25519 CI MSRV blocker

- Base: `d490045eb94ff2711f9e8928e53bca16584d9e62`. Inspected exact isolated manifest, dedicated workflow, root/native-menu manifests and existing provider policy. CI run [51460880442](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51460880442), jobs 159025864270/159025864344/159025864392, failed before tests on all three OSes: sha2 0.11.3 requires rustc 1.88 while candidate used 1.85.1. Official sha2 manifest and Cargo resolver contract confirm the cause.
- Correct isolated manifest to Rust 1.88 and resolver 3; use one pinned Rust 1.88.0 value throughout existing resolve/fetch/test workflow, upload separate existing metadata file for review. Preserve exact Ed25519/curve25519 direct pins, zeroize, serial backend, all existing vectors/platforms and locked offline execution. Root/menu/bridge manifests and Python unchanged. No new dependency, source change, production linkage or test removal. No reference evidence row needed for this build-only correction; no new functional parity claim.
- Verification: actual prior failure confirmed; local Rust toolchain unavailable. Corrected exact-run build, lock graph/advisories/notices, physical Windows and Guardian/model acceptance pending. Do not admit old failed lock or request owner-PC update. Product host integration remains gated on provider acceptance. No live network request or deployment.

## 2026-12-24 — complete-archive Publisher continuity candidate

- Base: `b955a6a9b3a779848f5fdcb61c97f14f4faaeada`. Reuse Python full-ledger anchor invariant and existing Rust native pin, full historical audit and typed wire. Check independently retained previous committed Publisher tip even outside last 100 blocks. Private proof only; R6 wire and bundle schemas unchanged. No new dependency, Python edit, site change or production action.
- Verification: base agent/source filename policies passed, isolated Ed25519 and portable-key CI pending. Added synthetic Rust 103-height extension regression, wrong/missing/out-of-range prefix and byte-identical public envelope. Not executed; exact CI and Guardian/model/physical acceptance pending. See [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl).
- Blockers: remote ancestry proof, expired pending reconciliation, original history scope, provider lock/admission, actual Windows and host integration, site configuration/authorized deployment. No acceptance credit or owner-PC update. Website first then cabinet login.

## 2026-12-24 — adaptive durable quota cooldown

- Base: `a821453c81bd8fd440c408237ac6b520d4173df1`. Actual owner telemetry: repeated timed quota errors on one model with no saved proposals. Reuse native endpoint History delay for bounded adaptive no-progress quota backoff (2/4/8/16/30 minutes from a 2-minute floor); larger provider Retry-After and configured intervals win. Existing explicit quota/authorization/interruption holds and other endpoint lanes unchanged. No Python changes.
- Verification: durable reopen/backoff/floor/healthy reset/independent peer fixture authored, not executed; actual CI and physical verification pending. REVIEW 216 originals, 66 failed/150 unchecked, zero new unique drafts or receipts. No acceptance credit.
- Next: validate exact CI, then compare actual quota retries and useful drafts on same model/source cohort; local owner build unchanged.

## 2026-12-24 — issue-free member V2 historical receipt parity

- Base: `076c9a44ab0627f0245457364b63f155967e20a5`. Reuse actual Python reconstruction and existing Rust signature/accounting/receipt/public projection to admit only issue-free member V2 control bindings. No public binding data or money leg. Other receipt control types, V1, owner-scheme bindings and historical issues remain blocked. Python unchanged, no dependencies or site changes.
- Verification: synthetic member signature independently generated and verified with Python cryptography, archive/proposal/receipt digests independently computed; one new Rust regression with placeholder OWNER receipt callback, not executed (no local compiler). Exact base agent/source policy passed, Ed25519 pending. See [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl).
- Blockers: exact CI/provider admission, remaining receipt parity and real original-history scope, expired-state recovery, host integration, physical Windows and authorized site deployment. No real key/ledger access, acceptance credit or PC update. Website first then cabinet login.

## 2026-12-24 — clean governance and chat historical review parity

- Base: `f4bb6ecb0180b3e4da68e8fac24839522c6d8aef`. Complete the clean control record path by reusing shared signature, governance/reward, private accounting and receipt checks for governance and chat; member-only V2 binding policy unchanged. No public control payloads or money legs, no new validation subsystem or dependency. Preserve Python and concurrent OI-008 progress rule.
- Verification: integrated Rust regression authored, not executed. Independent Python fixture: two new actual synthetic member Ed25519 signatures verified, exact archive/proposal/receipt digests calculated, previous V2 fixture reproduced. OWNER signatures in regression are placeholders checked by callback, not actual OWNER cryptographic verification. Previous agent/source policies passed; actual compilation/provider CI pending. See [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl).
- Blockers: exact Rust CI, provider admission, actual original history and unsupported legacy cases, expiry recovery, Windows host integration and authorized site deployment. No real ledger/keys/requests, acceptance credit or PC update. Website first then cabinet login.

## 2026-12-24 — unblock exact historical schema and repair fixture CI

- Base: `2aeabbea93578ef4b3b84e76b53600984a353b74`. Prior actual Point Edit job 159035387616: 367 passed, 16 failed, 3 ignored. Restore twelve canonical ChpokBlock fields (not eleven); retain all existing hash/accounting/signature/privacy checks and concurrent governance/chat work. Fix two exact JSON-escaped structural repair assertions without changing prompt behavior.
- Verification: independently parsed all three archive fixture rows, exact 12-field shape; added missing/extra/renamed-field regression. Local Rust unavailable; exact-head CI and physical Guardian pending. REVIEW 75 failed / 140 unchecked / 1 trivial compiled, no exported repair. No substantive acceptance credit.
- Next: complete exact-head Rust suite before stopping owner runtime; if validated on PC, resume exact existing source revision and preserve all local evidence. No new Python changes or deployment.

## 2026-12-24 — fixed local Publisher archive adapter

- Base: `e3565cd67621279f0183d2eb85f2b2f0a99c8a20`. Port Python's bounded canonical ledger-file read and independent archive digest check to shared native Rust. Fixed path reader reuses existing file identity checks, original 1 MiB generic cap retained, historical 4 MiB cap shared with parser. Existing cycle now accepts a lazy local source through the same orchestration; pending GET does not read archive. Add isolated fixed-provider wrapper, preserve caller-supplied API. Preserved concurrent canonical twelve-field archive validation repair and test. No Python, dependency or site changes.
- Verification: one filesystem regression authored, not executed; actual base agent/source policy checks passed, compiler/provider jobs pending. No local Rust toolchain. See [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl).
- Blockers: exact CI/provider admission, Windows physical checks, independent network/genesis configuration, real archive scope and stale selection, expired pending, product host invocation and owner-approved website configuration/deployment. No real ledger or credential access, live request, new authority, acceptance credit or PC update. Website first then OWNER/MEMBER login.

## 2026-12-24 — executable offline native Publisher preflight

- Base: `083357ebb1582ebe6a53dcf29d5f85000446de94`. Add isolated `blackchpok_publisher_check` binary and fixed-provider native history check, reusing existing canonical local archive, native selection, signed review and complete audit. Redacted counts/status only; no publish/token/key/activation command. No root/menu dependency or Python changes. Existing checkpoint marker may be created; no ledger or credential writes.
- Verification: three Rust regressions authored (redacted counts, strict CLI, unsupported OS), not executed; base agent/source filename policies passed, builds pending. Earlier Point Edit 367 passed/16 failed/3 ignored before canonical schema repair. No local Rust compiler. See [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl).
- Blockers: exact CI and provider admission, physical Windows preflight, trusted public network/genesis config, actual original-history parity, product host integration. Current site R6 GET freshness prevents expired recovery; coordinated non-deployed contract review needed. No site/ledger/credential access, live request, acceptance credit or PC update. Website first then OWNER/MEMBER login.

## 2026-12-24 — repair last reported Windows test failure

- Base: `c4a1e2a1fae0eafe2cdceb6a3b4e598ff54d1b73`. Fix obsolete simulated linked-compiler predicate in agent interface regression; recognize exact pinned snapshot and retain canonical const and suffix assertions, real compiler path and every existing outcome assertion. No production logic or Python change.
- Owner Windows e3565cd release tests: 395 passed, 1 failed, 3 ignored. Canonical context reuse real host compiler and fixed oracle test passed; final test failure traced to stale mock predicate. New commit not yet executed. Other agents' changes retained.
- Next: rerun complete local release and native-menu tests and bootstrap self-test before stopping original IDE; resume original pinned source revision. No acceptance or production activation credit.

## 2026-12-24 — offline historical Explorer retention review

- Website candidate: `mortalmad92/blackchpok_site@5ee9bbd7f452825581d33a0155ab1bbba7d9ae44`, `review/r6-offline-history.patch` outside deployment output. Six exact site preimages verified, no existing deployed source changed. Apply only to isolated review checkout after `git apply --check`; no auto deployment. Historical read mode retains signed bytes, timestamp and unknown network status; ordinary Rust GET/PUT freshness remains strict.
- Verification: actual Node 22.16.0, 8/8 tests, real synthetic Ed25519 signatures and mock D1 adapter, exact Worker/browser validator/test hashes confirmed. Browser DOM, full patch application and actual Cloudflare Preview/D1 not tested. No real ledger, keys, native store, live site request, paid resource or deployment.
- Blockers: native exact CI/provider admission, original-history/Windows acceptance, authenticated expired pending reconciliation, host integration, owner-approved site deployment. Keep owner PC and existing runtime unchanged; no new Python/Rust functional changes or acceptance credit. Preserve concurrent migration work and existing test gate.

## 2026-12-24 — native expired Publisher readback

- Base: `9ee9400a23b4841fcec240079442f4a9023e940c`. Reuse Python exact independently selected recovery/checkpoint invariants and existing Rust native lease, signature, journal, durable pin and WinHTTP exchange. Distinct fixed historical GET reconciles expired pending only on identical retained signed bytes; no re-PUT, new sequence, token, or archive read on recovery. Fresh GET/PUT unchanged. Site patch remains unapplied and no live request made.
- Verification: one filesystem Rust regression authored, not executed. Prior c4a1e2a Windows CI 397 passed, 1 failed, 3 ignored (migration pipeline test); concurrent 4615f9e correction preserved, exact later CI not confirmed. Local compiler unavailable. See [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl).
- Blockers: exact CI/provider acceptance, Windows/Cloudflare physical tests, host integration, trusted original history and owner-approved site deployment. Missing/different expired envelope remains blocked; no automatic release without positive proof. No acceptance credit, Python change, new dependency or owner PC update.

## 2026-12-24 — Explorer wire validation and integration-level test evidence

- Base: `970d53e794128c8b685559e8a28dd58439daf503`. Website review `0a995f0a8e5f0eebb87c18eea85885dd927b09b7` updates existing unapplied patch outside site/ only. Canonical Base64 and mint sender alignment with Rust, preserve specific unavailable status during search. No Python/Rust functional changes or dependencies, no deployment.
- Verification: actual Node 22.16.0, 11 passed/0 failed. Actual SQLite engine executed existing Worker UPSERT with fixture schema, actual synthetic Ed25519 and exact readback; both UA/EN explorer module paths with simulated DOM. Exact hashes of tested Worker/validator/explorer/tests match site patch outputs. Chromium local navigation blocked by administrator policy, not a browser pass. Latest 970d53e agent rules and filename policy passed; five build/provider workflows pending (no jobs yet). Local Rust compiler unavailable.
- Blockers: exact native CI and crypto-provider admission (lock graph, advisories, licenses and physical tests), actual browser/Cloudflare D1/Windows, trusted real history, IDE host integration and authorized deployment. Missing/different retained packet remains blocked; no remote finality or independent rollback claim. No PC update, real credentials, production requests, paid resources or acceptance credit.

## 2026-12-24 — measured compact exact diagnostics

- Base: `6623093fb07249ca57ecd6ca96bead6cf4855ed5`. Preserve complete Python and reserved ranked exact diagnostic rows; omit optional Rust neighborhoods only on measured context shortage. Reuse existing exact protocol and suffix. Focused mixed structural errors can use bounded exact primary when available line is lower priority. Existing full strategies and Guardian unchanged; Rust only.
- Verification: synthetic exact-row, mixed-diagnostic and measured-capacity regressions authored, not executed. Last owner snapshot: no new substantive compile, 35 local errors, last 9185 prompt / 1875 truncated output. Kilo has unresolved Worker plus in-flight intent, so no automatic fence clearing. No acceptance credit or PC change.
- Next: exact CI and physical repair evidence; separately investigate original Kilo worker failure without clearing unknown outcome. Preserve active overnight process.

- Follow-up: corrected synthetic compact prompt count to 6800; 12288 - 1228 reserve - 6800 = 4260 available. No production policy change; actual tests pending.

## 2026-12-24 — executable Publisher setup and one-shot host

- Base: `bf2286ab93d016528d776730377d81fb3a114658`. Preserve concurrent work. Existing native fixed provider now has a runnable candidate `blackchpok_publisher` with explicit setup and sync-once. Setup checks exact original pinned review, fixed directory, matching existing native seed/pin/bundle or new enrollment; returns only public config. Sync invokes existing signed PUT/GET cycle with environment-only token. No separate crypto, new dependency, Python edit or production host linkage.
- Verification: three Rust tests authored (fixed directory, CLI consent, unsupported OS), not run; local compiler absent. Prior agent/source CI passed, provider and Point Edit queued/pending. Actual site R12 Worker schema and variables reviewed; owner screenshot confirms binding only. Added empty-schema initialization guidance, not executed. Website main already R12, no new deployment or site edits.
- Blockers: exact provider lock/admission and CI, Windows actual preflight and independently trusted network/genesis and history receipt, D1 schema/runtime vars/browser public config, secure token provisioning, product scheduler/IDE integration and explicit authorized live acceptance. No real ledger, token, credential, native write, production request or activation. Do not update owner PC before pre-PC gates. See reference evidence.

## 2026-12-24 — isolate damaged cloud dispatch cache identities

- Base: `7daf41755dd85a329043a59cacb8ba3407e9829f`. Share immutable cache identity validation across whole/point dispatch. Invalid cached data is held and skipped; any previously used/partial identity remains non-dispatchable. Physical I/O, unsafe paths and new write failures still fence the worker. No Python, dependency or permission change.
- Verification: new synthetic whole/point cache, restart and non-file regression authored, not executed. REVIEW 334fab8: 89 failed,126 unchecked, one trivial compiled; no new unique drafts/receipts or exported repairs. Existing Kilo hold and its actual cause remain unresolved; no automatic reset or acceptance credit.
- Next: exact CI and real physical outcome; inspect existing held provider evidence before any authorized recovery. Running owner build unchanged.

- Fixture follow-up: point dispatch test uses one parent with two functions, as required by the existing strict partitioner; whole mode retains two parents. All assertions retained; tests pending.

## 2026-12-24 — Windows Publisher binary delivery

- Base: `c3fa4d4883ebe80e6bb887fe25c4b27cf78d7a85`. Existing Ed25519 Windows matrix job now builds the two executable candidates after its tests and uploads a bounded candidate artifact with exact lock, SHA-256 checksums and commit/run provenance. No new job, dependency, permissions, test removal or production release. Retained Linux/macOS jobs and existing concurrency policy.
- Verification: prior 7daf417 agent and filename policy passed; provider run 51481999605 pending, no compiler locally. Reviewed actual workflow and manifest, GitHub artifact documentation. New workflow not executed. No Python/Rust functional change. Site R12 still has null public browser config, owner D1 binding exists but schema unverified.
- Blockers: actual successful Windows build, full three-OS checks, lock review/admission and physical acceptance, independent real archive/genesis/network, Cloudflare schema/credentials/browser configuration. No automatic install, deployment or owner data access.

## 2026-12-24 — pin exact built Publisher candidate graph

- Exact CI run 51482621112, commit `38774645bd845e90482578629900778205e7a1e8`: resolver success, Windows 5/5 and Linux 7/7 candidate tests passed, both Windows EXEs built; macOS queued at review. Downloaded resolver lock, metadata and binary ZIP artifacts 17726676167, 17726586465 and 17726696185. Independently inspected ZIP CRC, both EXE SHA256 (match owner-reported hashes), exact lock bytes in both archives and metadata package set. 23 registry packages and 2 local packages; all registry checksums present, declared MSRV <=1.88. The exact generated lock has SHA256 `1ba909e17b7f7b151bcbcc2fdcda307d6e5787a279817d5a33860a280ac4194c` and Git blob `621ef89c88e4d81f04a5378ea35c3d00c894ca60`. Pin this exact artifact without dependency changes. RustSec RUSTSEC-2026-0620 specifically affects earlier curve25519-dalek AVX-512 backend; 5.1.0 and serial selection retained. This targeted advisory review is not a full graph vulnerability audit or license-notice clearance.
- Owner screenshot confirms successful D1 CREATE TABLE IF NOT EXISTS; actual schema compatibility not independently queried. Owner downloaded candidate and reported both hashes matching. No owner EXE invoked. Next read-only diagnostic: canonical existing ledger file size, block count and candidate genesis hash only; no private record output, no guessed network ID, no new genesis, enrollment or PUT. Independent history/identity, full RustSec/OSV and notices, root/native integration and physical acceptance remain blocked. No production admission, Python change, site deployment, new dependency or runtime change.

## 2026-12-24 — inspect independently pinned encrypted history backup in Rust

- Owner reports missing canonical ledger and one 4,999-byte cloud historical backup with SHA256 matching its filename. Matching filename is not independent authenticity. Preserve original; do not create a new genesis or replace history.
- Base: `20d7a5d9d2841f8b4af431d503e175481ba9b84c`. Reuse existing native pinned backup/receipt/anchor selection, bounded file reader, strict JSON/Base64, Argon2id provider and Windows CNG. Native read-only candidate reads only selected backup ID, verifies exact ciphertext and matching replicas if present, authenticates original binary header, checks exact archive and receipt, reuses complete existing signed historical review and rechecks selection/ciphertext. Return redacted counts only. No raw export, repair, active restore, publish, new dependencies or Python changes.
- Verification: synthetic Argon2id/AESGCM fixture independently generated and verified locally; two new Rust regressions authored, not run (no local compiler). No actual owner backup/password or native store access. Existing vault AES test retained. See reference evidence.
- Blockers: actual Rust/Windows tests, combined admitted KDF and Ed25519 host, native startup/recovery/receipt/anchor availability, independently trusted genesis/network, actual backup authentication and full audit, conservative 1 MiB limit and clean-history limitations. No live deployment or owner-PC update. Do not assume backup is latest or signed correctly.

## 2026-12-24 — standalone encrypted-history inspection candidate

- Base: `faf11adf97fe5f2b2ae60517cb117196272c11bd`. A missing local archive and unknown network/genesis prevented the earlier pinned checker from running. Reuse existing verified file reader, Argon2id/CNG, strict bundle decoder and Ed25519 signed-review audit in isolated `blackchpok_history_inspection.exe` build target. Explicitly selected ciphertext only; local hidden prompt via bounded UTF8 stdin pipe, no secret argv/environment/output. Candidate genesis and block count only, distinct signed-review result; native pin, publication and activation flags always false. Original pinned check remains mandatory before publication. No plaintext export, active restore, automatic trust selection, new genesis or site changes.
- Verification: independently rechecked previous synthetic AES-GCM fixture SHA256 and decrypted plaintext locally; three new Rust regressions authored, not executed. Dedicated Windows workflow resolves separate combined graph, runs existing native history/CNG and new CLI tests, builds and packages EXE with lock/metadata/hashes. Existing isolated locks and product graph unchanged. No new third-party library, but combined resolved graph is unreviewed. See reference evidence.
- Blockers: actual Windows CI/artifact, complete graph audit, physical inspection of owner's backup, independent native pins and signed-review compatibility. Candidate genesis is not trusted configuration. Existing Publisher binaries lack this path. No owner-PC update or production admission, real backup/password access, native writes, deployment or authorization.

## 2026-12-24 — owner-requested clean post-quantum network evaluation

Owner raised a possible new genesis while reporting sole use. Record OI-009 as IDEA, not approval or change to current execution order. Actual Python review: swarm_mesh.py uses Ed25519 and 38-hex addresses, float CHPOK values and conflicting halving intervals (2.1M in effective_reward_rate vs 2.0M in mint/audit), historical 21M cap; Light Node economics uses integer micro-units and proposed 20-year 70/20/10 remaining pools; hybrid_session.py already uses both Ed25519 and ML-DSA-65, X25519+ML-KEM-768, pinned identities and transcript confirmation; consensus_rehearsal.py is not production finality. reward_binding.py and funded_service.py retain Ed25519 review-only signatures. Security architecture/roadmap have existing PQ proposals; choose one versioned suite after measured and audited review, not a new cryptographic primitive. Sources: https://csrc.nist.gov/pubs/fips/203/final ; https://csrc.nist.gov/pubs/fips/204/final ; https://datatracker.ietf.org/doc/html/rfc10024 . Prefer a new network implementation in Rust with separate genesis and network ID if explicitly approved, preserve all legacy bytes and independently resolve initial allocation/balances/identity and liabilities. Do not write genesis, activate, reset accounts or deploy from this discussion. Earlier combined offline inspection candidate is preserved at 3ad0317468e1310d1c64bce5a44720932dc1c8b9; CI in progress, no real archive opened. No functional changes in this documentation commit.

## 2026-12-24 — naming clarification and Bitcoin architecture review

Owner clarifies BlackChpok Chain (network) versus $CHPOK (native coin). Recorded N-002 display rule and OI-010, expanded OI-009 with Bitcoin reference contracts and explicit PoW/BFT trust-model distinction. Sources reviewed: Bitcoin developer chain/operating modes/P2P guides and BIP 152; Solana current finality docs. Proposal only: preserve independent full-node validation, bounded gossip, compact relay and Merkle proofs; keep account versus UTXO choice and validator admission open. No Rust/Python, signed identifiers, balances, genesis, website or production changes; no test execution required for this documentation-only edit.

## 2026-12-24 — future ecosystem protocol and monetary design research

Recorded OI-011 as IDEA, preserving OI-009 and all existing roadmap gates. Reviewed canonical roadmap, SECURITY_ARCHITECTURE.md, TRANSACTION_FIRST_DELIVERY.md and owner index. Proposed layered Rust architecture, explicit Zero IP threat model, post-quantum key separation and E2EE boundaries, torrent-inspired immutable chunks and mutable pointers, developer asset/API extensibility and hard-cap vs discretionary issuance alternatives. Sources and details in OI-011. Optional products remain post-Stable possibilities, not approved new requirements. No implementation, genesis, supply policy, balances, credentials, website, deployment, branch or acceptance change. No code tests required for documentation-only record.

## 2026-12-24 — future ecosystem scenario stress review

Recorded OI-013. Executed arithmetic workload model and seeded Python Monte Carlo quorum availability (not real protocol execution). Compared existing proposed 20% Light allocation with exploratory 4% scenario, not approved policy. Key gaps: economic sustainability, validator admission/failure-domain diversity, compact state and data availability, resource isolation/relay capacity, private recovery and abuse controls, developer asset and upgrade boundaries. Assumptions/results recorded in OI-013; no live tests, code, genesis, supply, site or production changes; all acceptance gates retained. No new protocol or performance claim accepted.

## 2026-12-24 — adjustable monetary policy direction

Owner requests no fixed initial economic allocation, initial 21m and ongoing OWNER-controlled finite issuance policy. Recorded latest OI-012 and clarified roadmap §7 for the proposed future network. Interpret 21m as provisional active ceiling, not initial minted supply; immutable absolute finite maximum, allocations and policy activation details remain undecided. Preserve legacy cap and balances, earlier scenarios as research, signed funded contracts, accounting and PoQ gates. No implementation, genesis, live mint, production action or tests performed. Documentation only.

## 2026-12-24 — native-only ecosystem settlement

Owner drops USD linkage and embedded fiat/card P2P exchange. Updated OI-012 and roadmap §7: native $CHPOK internal pricing, transfers, rewards and escrow; self-custody and ordinary authorized transfers without discretionary owner approval. Earlier dollar research superseded, not erased. Preserve finite issuance direction, governance, legacy records, third-party asset/SDK research and acceptance gates. No code, genesis, balances, live payments, deployment or tests changed. Documentation only.

## 2026-12-24 — correction: economic discussion is not approval

Owner explicitly clarified that none of the discussed economic options has been approved. Previous handoff wording suggesting a final native-only decision or binding adjustable monetary direction was premature and is superseded by this correction. OI-012 remains IDEA; roadmap §7 labels both options as unapproved research. All alternatives are retained. No change to existing legacy rules, implementation, balances, genesis, release gates or production; documentation-only correction. Require explicit owner approval before treating any economic design alternative as an accepted requirement.
