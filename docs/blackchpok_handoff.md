# BlackChpok RUST handoff

2026-12-24 — base `010137e4ac6914ca1377d83b012c2c85091b7b94`.

- Owner decisions: first-party filenames use `blackchpok_`; official chain name BlackChpok Chain, native ticker $CHPOK (CHPOK), additional native-issued fungible assets required from the initial architecture.
- Rename the existing Rust entrypoint to `src/blackchpok_main.rs` without changing its bytes. Cargo explicitly selects it and disables automatic binary discovery. Keep established tool/legal filenames as documented exceptions.
- Add binding contributor instructions and an initial protocol design. Existing `eframe` dependency and visual code remain unchanged; native replacement is future verified work.
- Verification: source identity and manifest path to be checked against the committed tree. No local Rust compile, UI execution, protocol implementation, token issuance, live genesis, website deployment or old-chain mutation in this slice.
- Next: specify canonical transaction/asset encoding, state-machine invariants and vetted post-quantum provider interface; implement isolated testnet core with Rust tests. Preserve existing visual foundation.

## 2026-12-24 — first-party naming standard

- Base: `0981e6d35484d80b9382fbba9b69bc9ba23f78e3`. Apply BlackChpok names to existing owned Rust types, functions, methods, constants and tests; preserve mandatory entrypoints and trait contracts. Register provenance and naming exceptions in `docs/blackchpok_name_register.md`.
- Verification: mechanically review identifier definitions and references, retain visual behavior and test bodies. Rust compilation and UI execution not performed in this environment; no claim of passing tests or worldwide trademark uniqueness.
- Next: continue blockchain-first protocol implementation under the namespacing rules; use vetted cryptographic providers and preserve STABLE/main.

## 2026-12-24 — language maps and AI continuity

- Base: `db2f08d23f5c5e6b468f54352d87fb2ccb1f07ff`. Add first-party std-only language map parser, EN/UK maps, startup discovery and a selector for additional locales. Replace current shell translations with shared keys; retain original logo, theme colors, flags and panel controls.
- Add English source notices and BLACKCHPOK_AI markers, legal/provenance and localization contracts. Existing BCCL-1.0 terms and eframe dependency remain unchanged. No Python, old branch, site or chain changes.
- Verification: static source and key coverage checked before commit. Rust compilation, parser tests, release language packaging and physical UI checks (including 180 Hz) not executed in this environment. No acceptance credit or legal registration claimed.
- Next: run cargo check and cargo test; verify Italian folder discovery and UA/EN switching on Windows, then continue blockchain-first core. Maintain both maps and module markers as new capabilities are introduced.

## 2026-12-24 — autonomous preferences

- Base: `ee25404c7b075062a0eb5b236fbf9dc8953bea2f`. English first-run default, local versioned BlackChpok Preferences, automatic language/theme/panel visibility, panel dimensions, window size/maximized restoration. No additional dependency. Preference errors localized in both maps. Preserve malformed bounded snapshots before replacing them; refuse unknown schemas. Four preference unit tests added, not executed. Existing controls and tests retained.
- Updated contributor rules, language contract, official product naming register and preference specification. No STABLE/main, site or ledger changes.
- Verification: static review and map-key parity only in this connector environment; Rust compile and unit tests unavailable. Window position/monitor topology, native rendering, physical 180 Hz acceptance, slow-storage latency, multi-instance and power-loss behavior are not verified. Existing eframe remains.
- Next: run cargo check/test and physical restart/resize tests. Continue BlackChpok Chain first; require auto-persistence tests for every future visual preference.

## 2026-12-24 — change-driven preference persistence

- Base: `0daac80fc904314d6227244f12b0394991a88559`. Remove recurring two-second failure retries. BlackChpokSavePolicy gates attempts by actual changed snapshots, coalesces geometry changes, skips identical disk snapshots and initial window baseline, and does not retry a failed unchanged snapshot on shutdown. Panel sizes are captured during pointer gestures only; physical splitter precision and OS resize attribution remain platform acceptance tasks.
- Added two pure policy regression tests (10,000 unchanged observations, failure without retry, coalesced geometry and revert). Existing four preference tests retained. No new dependencies. Static review only until Rust toolchain/Windows checks can run; no actual SSD write count measured.

## 2026-12-24 — mandatory reference-first engineering

- Base: `a69cead5f02f5ff4fcbea676739b8d1e7a6bb1b1`. STABLE reference: `40d155931fb66121775cc0b65c0cdcb255c8cdd8`. Added binding historical Python/Rust review gate and initial source-excerpt findings in `docs/blackchpok_reference.md`. Reuse lessons and suitable first-party code, not mechanical migration. Initial review covers transaction replay, synthetic conservation, durability, authority and relay admission; full relevant source/test review is still required before implementing each component.
- Documentation-only change. No runtime code, dependencies, legacy branches, site, genesis or ledger changes. No tests or simulations run in this slice.
- Next: review complete relevant BlackChpok Chain sources/tests and specify new canonical transaction and asset state contracts with independently verified post-quantum provider requirements.

## 2026-12-24 — native issuance cap and PQ scale research

- Base: `a68fda86ef4bd33182f2c2c8018ec717509556de`. Owner approved maximum issuance of 777,000,000 CHPOK; all other economics and actual issuance remain unapproved. Protocol and contributor rules updated.
- Executed 35 numerical model invocations, 20 trials of 1800 slots each, 1,260,000 slots. Published assumptions, results, reproducible algorithm and limits in `docs/blackchpok_network_simulation.md`. No actual cryptographic execution, Rust build, network benchmark or consensus safety proof; container lacks Rust tools and direct GitHub DNS. No changes to runtime, genesis, old balances, website or other branches.
- Next: implement canonical multi-asset state and cap invariants after precision and issuance policy decisions, verify audited PQ provider and model assumptions, build isolated testnet consensus.

## 2026-12-24 — comparative network architecture research

- Base: b081c522b060f4ca7997b87d6a7fad0a13c8c202. Reviewed official references from 12 blockchain/data-availability projects and prior STABLE evidence. Selected compatible architecture principles, not third-party implementations.
- Executed 71 numerical cases plus 6 additional sensitivity cases (2,772,000 slots), including rerun baseline, candidate 2/4/8 MiB, bandwidth/duplication/offline sensitivity and quorum-loss refusal. Reproducible method and limitations recorded in docs/blackchpok_architecture_research.md. No live network, real crypto, Rust build, protocol implementation or consensus proof. The latency proxy is not actual finality; 1000 TPS is conditional research only.
- Owner-approved 777,000,000 CHPOK cap unchanged; other economics remain unapproved. Next: canonical asset state, vetted PQ interface and isolated BFT specification/tests before network optimization.

## 2026-12-24 — BlackChpok Adaptive Swarm research

- Base: `0170d065598c9924088c251ced80649ea24936fd`. Reviewed public prior art and initial patent hits plus historical DHT, directory, transport and relay excerpts. Working name registered; no novelty clearance. Four numerical passes, 1080 trial invocations (900 full dissemination simulations, 180 quorum-refusal exits), compare direct, random, ETA, batch and progressive exchange. Fixed progressive4 outperformed adaptive variant at 31 nodes; cold 8 MiB median quorum-ready 4.786 s, not finality. Documented assumptions and limitations. No Rust code, dependency, live networking, crypto, issuance, site or legacy branch changes.
- Next: independent Rust model with sparse local views and realistic network constraints, then integrate verified transport with the canonical ledger and BFT specification. See docs/blackchpok_swarm_research.md.

## 2026-12-24 — BlackChpok Resilience requirements

- Base: `f03e777f7826861d0b68e3f309d85c277b203d16`. Added mandatory fault-survival requirements and proposed protection layers for consensus, swarm, storage, archives, recovery, key authority and software faults. Reviewed external BFT, WAL and erasure-code references with previously recorded STABLE evidence.
- Executed exact availability convolution for nine validator and nine archive scenarios; documented model, inputs, results and limitations in docs/blackchpok_resilience.md. This is not a running chain, actual fault injection or archive encoding. No runtime code, new dependency, network deployment, issuance or legacy change.
- Next: canonical multi-asset ledger and independently verified PQ provider, durable storage/anti-double-sign state, then BFT and swarm tests with explicit fault budgets; measure actual RPO/RTO before acceptance.

## 2026-12-24 — independent three-process bootstrap

- Base: `ad6d746e886ba21c7027fe21620157a3ae418a52`. Owner approved single-PC bootstrap, second old PC for BlackChpok Light Node, old hardware admission, consented native autostart and three independent native executables. BlackChpok IDE presents MEMBER/OWNER cabinets via BlackChpok Secure API; BlackChpok Chain retains authority. Existing site is read-only BlackChpok Explorer with retained verified public cache, not a validator or fourth required binary. Updated rules, protocol, reference, resilience, name register and README.
- Historical excerpts reviewed at STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8; detailed sources and physical acceptance gates in docs/blackchpok_deployment.md. Documentation only; no Cargo target changes, service install, code build, tests, deployment, website changes, real issuance or old-branch mutation. Resource profiles remain untested goals. 777,000,000 CHPOK cap unchanged.
- Next: implement isolated Chain ledger/protocol and vetted PQ provider, define versioned secure process API, then independent headless Light Node and public cache adapter. Test on owner's two PCs; do not treat light node as validator.

## 2026-12-24 — direct Windows executable launch

- Base: `b4edd9d91606e46187d2a42fbb7acf693050009a`. Owner requires root-level `blackchpok.exe`, `blackchpok_chain.exe`, `blackchpok_light_node.exe`, no BAT/CMD or script-dependent Windows launch. Renamed existing IDE Cargo bin target from `blackchpok-ide` to `blackchpok`; source path and package/dependencies unchanged. Updated release layout, owner-approved name exception and documentation. Linux/macOS packaging remains open. Native autostart must invoke actual executable after consent.
- Static manifest and tree verification only; no compiled exe, service registration, packaging or physical double-click test performed. Chain and Light Node targets still pending; no placeholder binaries created. STABLE/main/site unchanged.

## 2026-12-24 — independent startup settings

- Base: `ae589c01564515ba5b8a1d8be1fcbb337573f2c3`. Owner requests all three applications on manual IDE launch by default, optional IDE+Chain, independent Windows autostart for all three roles. Added IDE-only convenience profile and proposed clean-install Windows autostart off until explicit consent; OS-started IDE suppresses companion profile so separate startup flags remain independent. Existing services attach without duplicate launch or termination. Historical supervisor/lease source excerpts inspected; do not inherit parent lifetime coupling.
- Documented in AGENTS, deployment, preferences and README. Documentation-only; no functional startup controls, preference schema changes, native registration, executable launches, runtime tests or builds. Chain/Light Node binaries and secured lifecycle API remain prerequisites. Test 3 manual profiles and 8 Windows combinations before acceptance. No STABLE/main/site changes.

## 2026-12-24 — strict per-host application exclusivity

- Base: `621ff5ce9b3ced2e31f94e35b5b1b14b3b726884`. Owner requires one IDE, one Chain, one Light Node per PC, independently launchable/autostartable. Added Windows Global named-mutex adapter, fixed role names, IDE guard before GUI/preferences and three Windows tests. Narrow unsafe FFI exception only in adapter; no dependencies, disk lock or service registration. Reviewed historical complete lease modules and official Win32 docs.
- Static verification only; no Rust toolchain or Windows execution. Chain/Light Node integration, native autostart, other OS adapters and focus-existing-window IPC pending. OS namespace singleton is cooperative, not physical hardware proof; no bypass on access denied. No other branch/site/genesis change authorized.
- Next: compile/test on Windows, verify cross-process/session and crash/restart; integrate same guard into independent Chain and Light Node before acceptance. Continue canonical ledger/PQ provider work.

## 2026-12-24 — automatic local model capacity

- Base: `a95c853f65f4a6999027517a4002eaa371126d11`. Owner requires automatically determined simultaneous model count based on available VRAM and model weights. Recorded complete peak-memory budgeting, per-device and RAM separation, serialized admission, active-task protection, adaptive queue/eviction, safe allocation failure and write-on-change evidence. Reviewed relevant historical Python/Rust excerpts and public CUDA/runtime fitting documentation; see docs/blackchpok_model_capacity.md.
- Documentation-only. No new model allocator, runtime changes, dependencies, download, GPU measurement, compilation or inference test. Blockchain-first implementation order unchanged. No site or legacy branch changes.

## 2026-12-24 — first-party engine and continuous agent architecture

- Base: `3339f2c2ae7e79702d795e4c59468acff8665bd5`. Owner requires model-only selection, autonomous native inference, low-context tools, adaptive context, continuous chat across eviction, hot task reassignment and natural-language revisioned plans. Defined six shared proposed modules, exact prompt admission, source-backed scoped memory, durable work checkpoints and revision-fenced commits. Reviewed nine historical excerpts and public virtual-memory/paging/tool/interrupt references.
- Executed isolated arithmetic model: 100,000 synthetic turns, 6144 max input in 8192 window with 2048 reserved, zero modeled budget violations, 100 exact-ID lookups and 1000 stale revision equality rejections. No real tokenizer, storage, GPU, semantic recall or concurrent mutation test. Documentation-only; no runtime code, dependency, deployment or model change. Blockchain-first order and three application roles unchanged. See docs/blackchpok_agent_architecture.md.

## 2026-12-24 — owner-PC agent scenario simulation

- Base: `6fab4a3aff8dcc0dd9e2e7b747f25572eb0f2958`. Verified public Qwen model configuration and GGUF size, computed 36 model placement cases, 24 synthetic prompt budgets and 1000 revision cycles. Recorded assumptions, hypothetical role rehearsal and physical acceptance limits in docs/blackchpok_agent_simulation.md. Historical decode rates only; no new model inference, GPU, persistence or concurrency test. Documentation only; no dependencies or other branch/site changes. Preserve Chain-first priority.

## 2026-12-24 — autonomous Model Hub

- Base: `ab1a31503b5948e1b204b25406f76485a7630753`. Owner requires automatic hardware discovery, green/blue/red compatibility, speed forecast before load, unified percent download progress across accessible sources, capability and alignment icons, no mandatory tuning. Added gray unknown and explicit CPU-only distinction, evidence/provenance, safe resume, shared admission and forecast contract. Inspected six historical source excerpts and official provider/GPU documentation. Executed 12 illustrative weight-placement/bandwidth cases; not actual inference or allocation. See docs/blackchpok_model_hub.md.
- Documentation-only. No new Hub code, providers, actual downloads, GPU tests, dependencies, settings changes or deployment. Preserve existing startup/privacy/consent controls and Chain-first sequence. Other branches unchanged.

## 2026-12-24 — Exact Edit default and simulation

- Base: `70ee9a7ef4a19363a399a358e2a72eed997de664`. Owner requires point editing and localized incremental file writing by default. Reviewed seven historical excerpts/adapter/test fixtures at pinned STABLE. Defined revision-bound scoped retrieval, byte preservation, safe staging and complete verification; broad edits may require larger context. Ran seven synthetic edit budgets, six-block creation comparison and 1000 toy byte-preservation iterations with valid/stale/ambiguous/absent and creation assertions. Results and assumptions in docs/blackchpok_exact_edit.md. Large 12k example saves 89.18% total tokens; new-file chunking saves 56.94% against repeated prefix rewrite, costs more than one-shot but fits 8K in example.
- Documentation only. No Rust compiler/cargo or Qwen tokenizer in analysis container; no real inference, historical test execution, filesystem/commit concurrency or production runtime implementation. No dependencies, deployment or other branch changes. Chain-first priority unchanged.

## 2026-12-24 — first BlackChpok Chain Core code

- Base: `bcd17909367a8a4a978fd505a280eec6bcfda82b`. Implemented separate std-only `chain/` library (no GUI dependency). Native 777m ceiling calculated with checked u128, no native supply changes, explicit evaluation precision/limits, fixed/capped child assets, transfer/mint/burn, scoped nonce and capacity checks, staged atomic logical updates and full audit. No signature/finality/ledger persistence or service claim. Historical Python/Rust accounting reviewed; old 21m cap/fees/addresses not imported. REVIEW drafts low-trust; no private code copied.
- Authored 15 Rust tests, including 10,000 deterministic replay operations in one test. Not executed: toolchain and DNS unavailable. No CI run or lockfile fabricated. Next: actual compile/test (standalone offline manifest), then canonical encoding and vetted PQ authentication; only after that durable state and consensus. New crate adds zero dependencies. No production activation, website or historical branch changes. See docs/blackchpok_chain_core.md.

## 2026-12-24 — canonical unsigned review codec

- Base: `ab12eee5f5d77d68ffbd10c828ce95a89ba7dc9a`. Implemented BlackChpok Chain Codec, separate bounded std-only binary review encoder/decoder for all accounting operation variants. Versioned review domain, fixed big-endian integers, strict tags/lengths, shared symbol validation, no trailing bytes. No signature authority or production wire compatibility. Reviewed pinned historical Python wire/transfer tests and Rust preimage checks. No private REVIEW code imported.
- Authored nine Rust tests (24 total including preserved core tests); calculated three independent byte vectors in JavaScript. No Rust execution, compiler/Cargo or live network; actual test results pending. No dependencies, economic changes, service, activation or other branch/site edits. Next: actual offline Cargo tests and vetted PQ admission. See docs/blackchpok_chain_codec.md.

## 2026-12-24 — establish standalone Chain verification gate

- Base: `25854d8cfd9fb7bd0ac39d8f3309de0c958070e7`. Rechecked actual core/codec, local rustc/cargo absent and GitHub DNS unavailable. Confirmed repository public and official standard GitHub-hosted runners free for public repositories (https://docs.github.com/en/actions/reference/runners/github-hosted-runners). Added read-only standard Windows/Linux CI with exact commit checkout, pinned Rust 1.88.0, generated offline lockfile, dependency tree, all-target check, debug and release tests. No third-party action or new Cargo dependency, no deployment. Existing 24 tests preserved. CI execution/results remain unverified until inspected.
- Reviewed private historical PQ backend and harness excerpts at 55cb8d1f8a62d6710fd33a5d6a5177471f0b8e4f: vetted-library candidate with fixed ML-DSA-65 signature checks, independent trusted key binding, no classical-only fallback; legacy hybrid wallet/OWNER migration not applicable. AWS-LC candidate remains unapproved for the new production dependency graph. No private source imported. Next: inspect exact-head CI and fix actual failures; canonical signed admission, vetted provider approval, then persistence/consensus. No real issuance.

## Verified CI evidence — 2026-12-24

Exact commit a0e4570abe64991cdb57b7506d0a7375a085892e, [run 51640006053](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51640006053), Windows job 159620066470 and Linux job 159620066883. Actual Rust 1.88.0/Cargo 1.88.0 logs show 24 passed, 0 failed, 0 ignored in each debug/release run (96 executions of 24 unique tests). All-target check and dependency tree succeeded; no dependencies in standalone Chain. This establishes TESTED for unchanged accounting/codec behavior, not production acceptance. New admission tests are separate and pending.

- Added isolated signed-review admission module, immutable trusted pins, bounded ML-DSA-65-shaped envelope, caller-provided verifier contract, atomic in-process nonce admission. No concrete provider or production security claim, no new dependency. Eight authored tests, 32 total; new CI pending. Committed actual generated Chain Cargo.lock from successful CI logs and switched workflow to verify it without regeneration. Existing core and codec logic preserved. Next: real provider approval and integration, then durability/consensus. No site or historical branch edits.

## 2026-12-24 — Adaptive Shield first implementation

- Exact prior commit 10e87cbab6be3867ce0ebc490229caf14bf13480: [CI run 51640929750](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51640929750), Windows job 159623152944 and Linux job 159623153302, all 32 passed in each debug/release run (128 executions, no failed or ignored tests). This covers the existing fixture admission, not real ML-DSA or the newly added guard.
- Owner-approved no-AI/no-paid-service defense; implemented bounded volatile ingress registry, shared/per-session token buckets, frame validation, local fault cooldown and guarded review admission. Six shield tests and one integration test authored (39 total), new CI pending. No new dependencies or lockfile change. Historical source reviewed; no private code imported. OS/supply-chain malware controls recorded as mandatory gates, not implemented antivirus. No transport, real PQ provider, financial activation or other branch/site changes. See docs/blackchpok_adaptive_shield.md.

## 2026-12-24 — verified Adaptive Shield and independent ML-DSA oracle

- Exact commit 017bc1b8b0b6a1fca5b0cd4a53a3ae061b9d9071: [CI run 51643893331](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51643893331), Ubuntu job 159633009800 and Windows job 159633010249. 39 passed, 0 failed, 0 ignored in each of four debug/release runs, including the 100,000 unknown-session loop and guarded admission recovery. 156 executions, 39 unique tests. Not a live network flood or real Rust PQ verification.
- Local OpenSSL 3.5.5 synthetic actual ML-DSA-65 signing/verification: 15/15 checks, including wrong-key and 12 other modifications; 173-byte message, 3309-byte signature. Added reproducible dev-only oracle and exact independent byte vector test (40 Rust tests authored). No Rust crypto provider integrated. Official upstream 1.20.0 candidate reviewed, dependency approval and resolved graph audit pending; no new Cargo dependency. See docs/blackchpok_mldsa_oracle.md. No runtime Python/OpenSSL subprocess requirement, production keys, issuance, site or other branch changes.

## 2026-12-24 — owner-approved local provider and Windows/Linux/macOS

- Exact previous commit cc6a9ebe0141bd42cf2c0c339d1b9f881bddca59, CI https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51645184669, jobs 159637259920 (Linux), 159637260308 (Windows). Logs show 40 passed, 0 failed, 0 ignored in each debug/release run, 160 executions. Only prior std-only Chain, not real Rust crypto or macOS.
- Owner approved exact AWS-LC-RS 1.20.0 security exception and simultaneous three-OS product development. Implemented separate shared local ML-DSA-65 verifier crate and optional review-admission adapter; four actual-crypto tests authored, not yet executed. Opaque upstream rejection classified without claiming confirmed peer fault. No dependency change to std-only Chain. Upstream stable API and runner labels verified. Extended Chain CI and added provider/IDE shell four-target matrices, public standard runners only. Initial crypto/IDE lock generation and tests pending; no fabricated locks. macOS/Unix host lease, packaging and Chain/Light Node binaries remain unimplemented. No mainnet, paid resources, private source import or other branch/site changes. See docs/blackchpok_crypto.md.

## 2026-12-24 — owner-approved hybrid Discovery and active Light Nodes

- Base d02019ba9920ec304a5624b2060445f1ca86445f. Owner approved the existing website as optional discovery rendezvous and active discovery participation by Light Nodes. Updated canonical architecture and previously Explorer-only wording, preserved independent P2P and consensus. Specified recipient-bound endpoint encryption, cold-start key exchange, no global user census or plaintext IP history, separate relay consent and hosting metadata limitations. Reviewed actual website main 5f4dfb70d7cc9e2a239b3e1e2b13a490057c930f site/_worker.js; no discovery endpoint exists yet. No site/hosting deployment, code, dependencies, keys or real network changes. Existing Chain/platform CI queued at inspection; no new results claimed. Next: inspect existing provider/platform CI and continue Chain-first engineering, then implement and test Discovery boundaries and isolated website staging. See docs/blackchpok_discovery.md.

## 2026-12-24 — ecosystem-wide Discovery participation

- Base 1f9cc94531b6500fc7f1b9438e4dc922fa8b84d4. Owner requires Chain, IDE, Light Node and future mobile applications to participate in network discovery. Updated existing canonical contract and aligned role documentation; standalone IDE discovery no longer requires an authorized companion process. Shared portable implementation, optional scoped local-service reuse, Chain networking not ledger, Android/iOS lifecycle/consent/resource constraints, no mandatory mobile background service. Added independent-role and cross-platform acceptance requirements. Documentation-only; no code, dependency, network, site, release or financial change. Existing Chain-first priority and provider/CI gates preserved. See docs/blackchpok_discovery.md.

## 2026-12-24 — free Internet-only Discovery channels

- Owner approved extending Discovery to practical free Internet mechanisms, excluding local/mobile hardware discovery, LAN probing, Bluetooth and Wi-Fi Direct. Desktop scope now; preserve prior future mobile Internet client requirements. Added explicit channel/transport matrix, trust boundaries, automatic bounded selection, free-tier failure policy, privacy rules and acceptance gates. No live support or external provider selection, code, dependencies, site publication or deployment in this documentation-only change.
- Prior platform CI inspected: runs 51646501984 and 51646502191 on d02019ba9920ec304a5624b2060445f1ca86445f report overall failure; job metadata shows success for Linux, Windows and macOS Intel Chain/Crypto/IDE jobs, cancelled Apple Silicon jobs. No full matrix acceptance; inspect exact logs, lock graphs and rerun/correct cancelled target before claiming verified provider/platform readiness. No new execution in this slice.

## 2026-12-24 — Windows ARM64 native target

- Added `windows-11-arm` to Chain, Crypto and IDE CI matrices; explicit native host triple, runner architecture checks, pinned Rust 1.88.0 and exact target check/test across five runners. No production code, dependencies, existing tests, lockfiles, paid runner, release or website changes. Windows ARM64 acceptance pending, not x64 emulation. Future Chain/Light Node binaries require their own target gates. Linux ARM64 not added in this slice.
- Exact prior commit d02019ba9920ec304a5624b2060445f1ca86445f: [Chain run 51646501984](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51646501984) and [platform run 51646502191](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51646502191). Actual successful job logs: Chain 40/40 debug and release each on Windows x64 (159641647631), Linux x64 (159641647724), macOS Intel (159641647333); Crypto 4/4 debug and release each on Windows x64 (159641648145), Linux x64 (159641648331), macOS Intel (159641648256); IDE shell 14/14 Windows x64 (159641648334), 11/11 Linux x64 (159641648038), 11/11 macOS Intel (159641648295). Total 300 successful nonempty test executions across these nine jobs. Platform logs identify native x64 compiler hosts. Apple Silicon jobs cancelled; both overall runs failed, not full matrix acceptance. No ARM result, native GUI execution, dependency audit, common provider/IDE lock or production acceptance claimed.

## 2026-12-24 — maximum platform coverage

- Exact prior commit b1a512e190f726b48c6ce398cfb2a3a0f0270e38: [Chain CI 51653035747](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51653035747) completed successfully. Actual logs show 40/40 debug and release on each of Windows x64 (159663539238), Windows ARM64 (159663539302), Linux x64 (159663539217), macOS Intel (159663538815), Apple Silicon (159663539234); all five architecture/host assertion steps succeeded, 400 nonempty test executions, zero failed/ignored. [Platform CI 51653035782](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51653035782) still incomplete at inspection; actual Windows ARM64 Crypto job 159663538880 passed 4/4 debug and release, IDE shell job 159663538474 passed 14/14. No complete platform matrix, physical GUI, release or Light Node binary claimed.
- Added Linux ARM64 native entry to all three CI matrices, separate 16-target Chain source-only cross-check workflow grouped into four jobs; preserve in-progress CI (cancel-in-progress false). No changes to existing product source, dependency graphs, lockfiles, site, release or paid services. New runs pending. Documented distro, physical-device and future OS port acceptance; no new mobile development. See docs/blackchpok_platforms.md.

## 2026-12-24 — compact hardware coverage

- Clarified owner-requested maximum coverage for Raspberry Pi, other SBCs/mini PCs, RTX Spark, DGX Spark, Jetson, NAS and compact Apple/Qualcomm/Intel/AMD systems in canonical platform/model capacity requirements. No physical hardware tests, new runtime backend, dependencies, downloads or device-specific code. Actual prior native Chain CI 51653640376 success, Linux ARM64 40/40 debug/release; portability CI 51653640557 15/16 source checks pass, aarch64 FreeBSD blocked by missing Rust 1.88.0 artifacts (not a compiler error in Chain). Current full provider/IDE matrix pending. No site, deployment or other branch changes. See docs/blackchpok_platforms.md.

## 2026-12-24 — locked builds and bounded signed history replay

- Prior Chain CI 51653640376 passed all six native jobs; Linux ARM64 actual 40/40 debug and release, host verified. Prior platform run 51653035782: recovered actual Cargo-generated v4 lock text from successful Windows ARM64/x64, Linux x64, macOS Intel jobs. Four independent crypto lock copies equal (3264 bytes, 16 package entries including two first-party packages); four independent IDE copies equal (91780 bytes, 357 entries including root), normalized log timestamp/CRLF and final newline. Crypto pins aws-lc-rs 1.20.0, aws-lc-sys 0.48.0. IDE retains eframe 0.33.3. Exact package resolution now committed, no manifest/provider changes. No full dependency advisory/license audit, ARM macOS full platform run or Linux ARM64 Crypto/IDE acceptance claimed. Prior portability 15/16 source checks, FreeBSD ARM64 lacks pinned toolchain std artifacts.
- Implemented bounded canonical review history encoding/recovery, with existing signed admission and final audit; approved provider SHA-384 expected digest comparison and actual signature replay. Five Chain and two Crypto tests authored; 45/6 total. No durable I/O, rollback authority, release, dependencies, financial activation or site changes. See docs/blackchpok_chain_replay.md. Next inspect new CI, audit lock graphs and implement trusted durable journal/checkpoint commit boundary.

## 2026-12-24 — immutable review checkpoint storage

- Exact prior commit ce679a2d08e32dff2ab43f58f28eab6b888d605f: [Chain run 51655424265](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51655424265) successful, actual logs: Windows x64 159671474384, Windows ARM64 159671474801, Linux x64 159671475081, Linux ARM64 159671474759, macOS Intel 159671474778, Apple Silicon 159671474830. 45 passed, zero failed/ignored on each debug/release run, 540 executions. Platform run 51655424235 pending without jobs at inspection; new provider replay tests not verified. Portability run 51655424191 failed only on missing Rust 1.88.0 aarch64 FreeBSD prebuilt target artifacts; no target relaxation.
- Added std-only create-new immutable candidate storage and optional provider-validated save/restore. No overwrite/deletion/automatic latest or rollback; trusted revision/digest/pins, bounded read, sync receipt differentiated by OS. Four portable and one Unix-only core tests plus three provider tests authored (49 Windows/50 Unix Chain, nine Crypto). New CI pending. Private-directory ACL/lease, Windows directory durability, authenticated WAL and crash/physical acceptance remain blockers. No manifests/locks, real ledger, deployment or site changes. See docs/blackchpok_checkpoint_store.md.

## 2026-12-24 — bounded signed review WAL

- Exact prior commit 1a8cebdfac5c83f3c1dec5fd3ef4a98c54b3434b: [Chain CI 51656078347](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51656078347) actual logs Windows x64 159673672515, ARM64 159673672399: 49/49 each debug/release; Linux x64 159673672605, ARM64 159673672629, macOS Intel 159673672037: 50/50 each; 496 executions, zero failed/ignored. Apple Silicon queued at inspection. [Platform CI 51656078302](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51656078302) actual Linux x64 159673906181, ARM64 159673905897 Crypto logs 9/9 each debug/release, 36 executions. Remaining jobs not accepted. Portability 51656078289 15/16 source-only checks; FreeBSD ARM64 missing Rust 1.88.0 target artifacts.
- Factored existing ledger prepare/commit and signed admission, added trusted before-commit persistence hook; optional shared-provider append-only WAL writes and syncs one hash-linked signed operation before accounting commit. Exact external trusted head, bounded replay, poison on uncertain I/O, no automatic tail adoption or rollback. Two core and five provider tests authored, totals 51 Windows/52 Unix Chain and 14 Crypto, not yet executed. No new dependencies, live chain, release, website, or other branch changes. Independent durable anchor, lease, segment rotation and power-loss acceptance remain open. See docs/blackchpok_review_wal.md.

## 2026-12-24 — independently signed WAL head anchor

- Base aaf44ab26489e7f1a5ef37648d6d4fdf7761637c: native Chain run 51656892480 and platform run 51656892401 pending, no jobs at inspection; no new WAL runtime result claimed. Portability 51656892421: legacy32, musl and server CPU groups passed; Unix group FreeBSD x64/NetBSD x64/illumos x64 passed, aarch64 FreeBSD blocked by missing Rust 1.88.0 target artifacts (15/16 source-only). Earlier checkpoint platform run 51656078302 job metadata now shows successful Crypto Linux x64/ARM64, Windows x64/ARM64 and Apple Silicon, and IDE Linux x64/ARM64, Windows x64/ARM64, macOS Intel; macOS Intel Crypto and Apple Silicon IDE queued. These job statuses are not exact test-count log evidence or full matrix acceptance.
- Added optional BlackChpok WAL Anchor canonical signed head and config digest, exact externally trusted sequence, distinct authority key, bounded pin canonicalization and verify-before-WAL-open adapter. Five real-provider tests authored (19 total); existing Chain tests unchanged. No dependency or old behavior removal. No automatic anchor signing, external durable freshness, equivocation protection, segment rotation, live authority or deployment. See docs/blackchpok_wal_anchor.md. Inspect CI before acceptance.

## 2026-12-24 — bounded WAL segment rotation

- Base 80ec6835aea0309bc540ca64fb1077f7688ea7e5: anchor platform CI 51657589066 pending; preceding WAL Chain CI 51656892480 queued, platform 51656892401 cancelled. No WAL/anchor runtime acceptance yet. Portability run 51656892421 has 15/16 source-only checks, FreeBSD ARM64 blocked by missing Rust 1.88.0 target artifacts.
- Implemented shared single/multi-file WAL replay, explicit bounded rotation preserving global sequence/digest/accounting, and anchored segmented recovery. Five Crypto tests authored (24 total); no new dependencies, Chain edits, production storage changes or deployment. Full independent durable inventory, lease, revision/anchor publication and crash acceptance remain blockers. See docs/blackchpok_wal_segments.md.

## 2026-12-24 — WAL inventory

Base c72f809e925bc7546e6030bcdfafcb3a4c1e88c7: platform CI 51658183921 verified Crypto 24/24 Debug and Release on Windows x64/ARM64, Linux x64/ARM64 and macOS Intel, 240 executions. Apple Silicon queued. Prior Chain partial 516 executions on five platforms. No full matrix acceptance.
Implemented signed bounded layout, exact revision/head, verified resolution and create-only persistence. Four new Crypto tests authored, not executed. See docs/blackchpok_wal_inventory.md. End-to-end disk test, independent publication/lease and crash gates remain open.

## 2026-12-24 — native review storage lease

Base ba4d08a56f1b652cac0464f27d16645fc200bc56: inventory CI 51659441679 pending, no jobs at inspection. Previous 51658183921 Crypto 24/24 Debug/Release on five native platforms (240 executions), Apple Silicon queued. No newer result claimed.
Added cooperative native lifetime lock, canonical numeric segment resolver and lease-borrowed signed inventory save/recovery. Six tests authored (33 Windows/34 Unix Crypto including subprocess helper); pending CI. Single scoped Linux/macOS flock FFI exception, crypto root deny unsafe otherwise, Chain forbid unchanged. No new dependency. Private ACLs, local filesystem, external durable revision/head and crash/finality gates remain. See docs/blackchpok_storage_lease.md.

## 2026-12-24 — inventory revision continuity

- Exact base 0a481c7fb00d43cbd4de0f88426669369c8b186a: inventory predecessor ba4d08a56f1b652cac0464f27d16645fc200bc56 platform run 51659441679 has actual 28/28 Debug/Release test logs on Windows x64 job 159688342179, Windows ARM64 159688342285, Linux x64 159688342360, Linux ARM64 159688342273, macOS Intel 159688342475; 280 executions, zero failed/ignored. Apple Silicon Crypto cancelled; run overall failure. Storage Lease run 51660847700 actual Linux x64 159695510855 and ARM64 159695510292 each 34/34 Debug/Release; 136 executions, zero failed/ignored. Remaining platform jobs incomplete at inspection; no full acceptance.
- Added exact certificate identities, consecutive append/rotation layout constraints and shared prefix-aware WAL replay, lease-bound successor save/exact recovery. Three tests authored (36 Windows/37 Unix Crypto), CI pending. Previous signatures, record format, APIs and tests preserved. No new dependency, unsafe call, release or website change. External durable accepted-identity publication, ACL/directory and power-loss gates remain open. See docs/blackchpok_revision_continuity.md.

## 2026-12-24 — independent local revision publication

Storage Lease exact commit 0a481c7fb00d43cbd4de0f88426669369c8b186a CI 51660847700: actual Windows x64 159695510579 and ARM64 159695510603 logs 33/33 Debug/Release each; Linux x64 159695510855, ARM64 159695510292 and macOS Intel 159695510775 34/34 each Debug/Release; 336 executions, zero failed/ignored. Apple Silicon incomplete. Base 80f4a6f5b39fb19b5da1dec4cb99f9e6b153043a revision continuity run 51663276306 pending at inspection, no jobs. No full matrix acceptance.
Added bounded create-only acceptance log under separate native lease, exact trusted floor recovery and data-sync/inventory-before-authority ordering. Three tests authored (39 Windows/40 Unix Crypto), execution pending. No new dependencies or unsafe, previous APIs retained. Separately protected local root does not prove hardware monotonic freshness; orphan reconciliation, ACLs and physical crash gates remain. See docs/blackchpok_revision_store.md.

## 2026-12-24 — protected wallet backup and withdrawal requirement

Owner requests mandatory cloud backup and authenticator synchronization for withdrawals linked to Chain. Documented portable consented free-provider integration instead of forced desktop client installation; encrypted independent recovery domains, OTP step-up and target chain-enforced transaction-bound second signer, incremental verified finalized archive and no cloud consensus dependence. Reviewed historical gdrive_vault.py, encrypted_wallet_storage.py and test_2fa_binding_protocol.py. No code, tests, dependency, key, account, upload or production activation. Continue current Chain resilience gates; see docs/blackchpok_wallet_protection.md.

## 2026-12-24 — explicit orphan candidate recovery

## Explicit interrupted-candidate reconciliation

Revision Store commit 1a268709ae083bdf569b9f27f51c02faf88bde98 platform CI 51664694666 completed success, all twelve jobs. Actual Crypto logs: Windows x64 159707816995 and ARM64 159707817216 each 39/39 debug and release; Linux x64 159707817199, ARM64 159707817226, macOS Intel 159707817025 and Apple Silicon 159707816932 each 40/40 debug and release. 476 nonempty Crypto test executions, zero failures/ignored. Current base e7199ce4bed7d276b23e254a67a3955f787b6172 adds wallet requirements documentation, not new crypto implementation.
Added an explicit recovery path using an independently authorized exact next inventory identity and both cooperating leases. Missing, torn or different candidates are refused; no automatic candidate adoption. Reuse full signed replay and previous-prefix verification, resync exact existing candidate without rewriting it, then create-only acceptance record. Duplicate or nonconsecutive revisions rejected. This handles a complete orphan candidate only, not a torn authority record or external rollback. Two synthetic tests authored, expected Crypto 41 Windows/42 Unix. No new dependency, unsafe, cloud connection, key export or production activity. CI pending; physical power-loss, Windows ACL/directory sync and independent anti-rollback remain open.

## 2026-12-24 — hardware wallet and offline recovery scope

Owner requests hardware wallets for key files and chain history. Documented distinct non-exportable signer, hardware factor and capacity-qualified offline archive capabilities; no mandatory purchase, preserve remote backup and independent approval requirements. Reference-first historical encrypted wallet session and binding tests inspected; vendor guidance confirms hardware storage/signing limitations. Exact ML-DSA-65 support and physical device tests remain pending. No code, SDK, account, device access, secret export, production activation or website change. Base 7ae42d8c109fa4e085300f8329d59cf9e63519d5 CI 51667592409 queued at inspection. Continue interrupted-publication and crash acceptance before consensus. See docs/blackchpok_hardware_recovery.md.

## 2026-12-24 — publication boundary interruption tests

## Publication interruption matrix

Prior exact implementation commit 7ae42d8c109fa4e085300f8329d59cf9e63519d5 passed platform CI [51667592409](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51667592409). Actual logs Windows x64 159711749245 and ARM64 159711749404: 41/41 Debug/Release each; Linux x64 159711749240 and ARM64 159711749448, macOS Intel 159711749296 and Apple Silicon 159711749225: 42/42 each. 500 Crypto test executions, zero failed/ignored. Base b8aa4e1001000a78d0ff872384071a410d7cc58a only extends hardware recovery documentation.

Added four private observation points to the actual publication path, with no-op hooks in both normal and reconciliation entrypoints. Test-only injected Interrupted errors before segment sync, after segment sync, after inventory sync and after authority sync. Two new tests: four-scenario signed successor matrix with fresh leases, exact file preservation, poisoned retry refusal, explicit candidate reconciliation or explicitly authorized publication and already-accepted receipt detection; plus torn authority-record refusal without fallback or mutation. Expected 43 Windows / 44 Unix Crypto tests including existing helper. These are controlled boundary failures and synthetic torn bytes, not forced process termination, syscall-level partial-write/sync fault injection or hardware power-cut tests. New CI pending. No public fault injection interface, environment flag, format/dependency/unsafe changes, cloud/hardware access or live activation. Reuses historical STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8 tests/test_operation_journal.py uncertain-effect, interrupted claim and confirmed receipt invariants. Remaining gates: physical crash, Windows ACL/directory durability, independent anti-rollback and scalable consensus storage.

## 2026-12-24 — review consensus quorum foundation

Exact base 2ec3c64d24d3226a639590ec7425139288e6d745: platform CI 51669282781 actual Crypto logs Windows x64 159717331145 and ARM64 159717331288 43/43 Debug/Release each; Linux x64 159717331242, ARM64 159717331215 and Apple Silicon 159717331351 44/44 each; 436 executions, zero failed/ignored. macOS Intel Crypto/IDE still running at inspection.
Added bounded canonical trusted validator-set commitment and exact scoped ML-DSA-65 review quorum certificate verification. Six tests authored (49 Windows/50 Unix Crypto); pending CI. No new dependencies, unsafe, ledger changes or production consensus. Block execution, durable signer locks, round protocol and membership transitions remain open. See docs/blackchpok_consensus_quorum.md.

## 2026-12-24 — canonical review blocks

Exact base 3a21f39f8aa4abeec2791e5680e04b04bb22ef43: CI 51669952175 actual Crypto logs Windows ARM64 159719633663 and x64 159719634129 49/49 each Debug/Release; Linux x64 159719634054, ARM64 159719634106 and macOS Intel 159719634163 50/50 each, 496 executions, zero failures/ignored. Apple Silicon queued at inspection.
Added canonical streaming state commitment and bounded isolated block fork/evaluation, exact quorum-bound block acceptance with full signed replay and state check before volatile swap. Five new Crypto tests authored (54 Windows/55 Unix); CI pending. No new dependencies, unsafe, live ledger, deployment or finality. Whole-state review copy per block, durable block integration and signer lock remain pending. See docs/blackchpok_review_block.md.

## 2026-12-24 — conservative review vote lock

Exact base 63541487745c484615b5d74f95038eaf23dbc473: Chain CI 51670756767 actual logs Windows x64 159722256907 and ARM64 159722256804 each 51/51 Debug/Release; Linux x64 159722256819 and ARM64 159722256782, macOS Intel 159722256736 each 52/52 Debug/Release; 516 executions, zero failed/ignored. Apple Silicon queued. Platform CI 51670756706 pending without jobs at inspection. Portability 51670756757 15/16 source checks, FreeBSD ARM64 missing pinned Rust 1.88.0 target artifacts.
Implemented bounded durable exact-statement reservation under existing lease, fixed genesis/member scope, no conflicting same-height round or block, exact external confirmation before trusted signer callback and returned ML-DSA-65 check. Four tests authored (58 Windows/59 Unix Crypto), new CI pending. Existing APIs/formats preserved; shared canonical record enumeration. No dependencies/unsafe/live activation. Strict rule sacrifices liveness; independent signer anchor, durable block publication, crash/rollback and BFT round gates remain. See docs/blackchpok_vote_lock.md.

## 2026-12-24 — conservative authenticated round scheduling

Base ad171f8a3209e80a9680b3292ebede644453c539: platform CI 51671683162 pending, no jobs at inspection; predecessor 63541487745c484615b5d74f95038eaf23dbc473 platform CI 51670756706 cancelled. Chain CI 51670756767 actual five-platform 516 executions reported in prior handoff; Apple Silicon queued. No new Crypto runtime evidence.
Added bounded scoped timeout quorum, deterministic proposer rotation and authenticated reservation adapter; local Vote Lock cannot be overridden by a timeout. Five tests authored (63 Windows/64 Unix Crypto), pending CI. No production BFT/liveness or durable round authority; strict lock can halt. See docs/blackchpok_consensus_rounds.md.

Explicit round reconstruction verifies the independently retained ordered timeout certificates in a private temporary context, then checks the durable reservation at the final round before exposing the restored scheduler. A fifth test covers restoration at round two, missing/reordered certificate history and the retained lock. No durable certificate archive or independent freshness proof is added.

## 2026-12-24 — exact durable review round history

Base d2a2823195464ec6b1a8a5d96af328016499a69d: platform CI 51672537653 pending, no jobs at inspection. Previous Vote Lock ad171f8a3209e80a9680b3292ebede644453c539 run 51671683162 actual Windows x64 159726580663 and ARM64 159726580882 58/58 each Debug/Release; Linux x64 159726580417, ARM64 159726580694 and macOS Intel 159726580818 59/59 each; 586 executions, zero failed/ignored. Apple Silicon running at inspection.
Added Round Store with bounded signed timeout history, exact independent identity and create-only sync before scheduler publication. Two new tests authored (65 Windows/66 Unix Crypto), CI pending. No new dependency/unsafe or production authority. External durable identity, full BFT and physical crash gates remain. See docs/blackchpok_round_store.md.

Additional verified predecessor evidence: Apple Silicon Crypto job 159726581001 also passed 59/59 Debug and Release, bringing exact Vote Lock CI 51671683162 to 704 Crypto test executions on all six native targets, zero failed/ignored. Overall platform run still had Apple Silicon IDE queued. Round Store additionally exposes timeout certificate encoding and exact-confirmed proposer message via the existing scheduler, without separate mutable scheduler state or signing authority.

## 2026-12-24 — durable review block archive

Base 51906cce785ede5b68abfd8e344ebf5815780f5e: Round Store CI 51673254477 pending without jobs; preceding Consensus Rounds 51672537653 also has no jobs at inspection. Previous Vote Lock 51671683162 Crypto 704 successful executions on six native targets as recorded in handoff; no new runtime evidence.
Added exact scoped create-only quorum block archive, streaming full signed replay and shared validation-before-sync-before-state-swap gate. Shared bounded checkpoint read used by Block and Round stores. Three Crypto tests authored (68 Windows/69 Unix), CI pending. No new dependencies/unsafe or production activation. Independent publication, physical crash, full BFT and scalable storage remain open. See docs/blackchpok_block_store.md.

## 2026-12-24 — coordinated consensus recovery

Base a0571922920cd520633be9de33961d7da01bd47a: Chain CI 51673861871 five native jobs successful, Apple Silicon queued; platform CI 51673861873 pending without jobs at inspection. Portability 51673861860 fails only known FreeBSD ARM64 missing Rust 1.88 target artifacts. Predecessor Round Store CI 51673254477 actual 65/65 Windows x64/ARM64 and 66/66 Linux x64/ARM64/macOS Intel each Debug and Release, 656 executions, zero failed/ignored; Apple Silicon pending.
Added exact read-only recovery of block/round/vote bundle, bounded shared replay observers, cross-check all committed vote history and pending reservation, retain three leases. Two tests authored (70 Windows/71 Unix Crypto), pending CI. No dependencies/unsafe or production activation. Conservative contiguous-vote requirement intentionally limits catch-up. External bundle publication, BFT and physical crash remain open. See docs/blackchpok_consensus_recovery.md and provisional weighted progress baseline docs/blackchpok_progress.md (module 30%, Chain 27%, project 18%, remaining 82%).

## 2026-12-25 — signed consensus recovery and Mobile scope

## Independent signed recovery confirmation

Exact base 47ebcad603f7671fbd9263ec6b3021872b889eb5: platform CI 51675104124 completed success (12/12 jobs). Actual Crypto logs Windows ARM64 159738659516 and x64 159738659573 each 70/70 Debug/Release; Linux x64 159738659570 and ARM64 159738659818, macOS Apple Silicon 159738659638 and Intel 159738659641 each 71/71 Debug/Release. 848 Crypto executions, zero failed/ignored. Six IDE jobs successful; no physical device acceptance.
Added fixed-width canonical ML-DSA-65 confirmation of exact independent revision and block/round/vote identity, bound to journal, genesis state/block, network, membership and validator. Reject validator keys as recovery authority; separate custody and account-key separation are host provisioning requirements. Verify signature and exact expected bytes before archive path access; then reuse all three verified recovery leases. Three tests authored (73 Windows/74 Unix Crypto), including real signature, scope/revision/identity substitution, truncation, rejected authority and pre-I/O gate. No new dependency or unsafe. No signing key generation outside tests, no actual durable external acceptance log/anti-rollback backend, no live authority or BFT finality. Existing trusted direct API preserved. This review authority is not an additional user wallet key. New CI pending.

Recorded owner Mobile requirements (Android/iOS, biometric approval, encrypted backups, scoped remote agent, Internet-only Light Node) in docs/blackchpok_mobile.md and AGENTS. No phone integration or transport implemented. Updated progress rubric: signed confirmation 30%, Chain 30%, overall 18%, remaining 82% after Mobile scope expansion. See docs/blackchpok_progress.md.

## 2026-12-25 — signed recovery confirmation journal

Exact base e616d8fea5279e46c1e10e3241611f84bc97d92f: platform CI 51689677298 completed 12/12 jobs successfully. Crypto logs Windows x64 159784756615 and ARM64 159784756735: 73/73 Debug and Release; Linux x64 159784756738, ARM64 159784756555, macOS Intel 159784756529, Apple Silicon 159784756528: 74/74 each Debug and Release. Total 884 executions, zero failed/ignored. Six IDE jobs successful. No physical acceptance.
Added bounded create-only signed confirmation journal with exact externally retained head, linked SHA-384 and conservative one-transition metadata checks. Two tests authored (75 Windows/76 Unix Crypto), pending CI. No new dependencies/unsafe or wallet keys. No autonomous external anchor backend, full archive ancestry proof or production finality; full verified recovery and independently retained anchor remain required. See docs/blackchpok_recovery_journal.md.

## 2026-12-25 — exact replica extension and orphan reconciliation

Exact base f2b80fa8745b814b289174c226d044897aa77248: platform CI 51793857664, five Crypto jobs completed success at inspection. Windows x64 160121230360 and ARM64 160121230637 each 75 Debug/Release; Linux x64 160121230736, ARM64 160121230816 and macOS Intel 160121230738 each 76 Debug/Release; 756 executions, zero failed/ignored. Apple Silicon Crypto and macOS Intel IDE still running.
Added checked bounded same-handle resync for existing exact checkpoint bytes, one-extension journal export/import and explicit recovery of a complete orphan suffix. Both independently trusted heads are checked, entire prefix and signatures replayed, same existing file compared and synced before returning. Existing claim does not adopt a suffix. No repair or overwrite. One Chain and one Crypto test authored; expected Chain 52 Windows/53 Unix, Crypto 76 Windows/77 Unix (feature suite); pending CI. Tests use separate synthetic directories, not independently controlled hardware. Caller-supplied trusted heads remain a trust boundary; no authenticated network transport, external monotonic counter, independent freshness authority, real smartphone access or full BFT. Windows directory durability and physical crash remain unverified. No new dependency or unsafe. Historical STABLE tests/test_operation_journal.py at 40d155931fb66121775cc0b65c0cdcb255c8cdd8 re-read for uncertain outcome/no blind retry. Existing signed formats unchanged.

## 2026-12-25 — authenticated recovery head challenge

Exact base 953d8aba068f72c4e9164a12e7d744f8456169dd: Chain CI 51794850131 6/6 jobs, 52/52 Windows and 53/53 Unix each Debug/Release (632 executions). Platform CI 51794850134 12/12 jobs, Crypto 76/76 Windows and 77/77 Unix each Debug/Release (920 executions), six IDE jobs successful. Actual logs confirm zero failures/ignored. Portability CI 51794850163: 15/16 source targets; aarch64-unknown-freebsd lacks Rust 1.88.0 prebuilt artifacts, not a demonstrated code failure. No physical acceptance.
Added single-use 32-byte provider-random challenge, scoped fixed-width signed response and local monotonic 60-second deadline. Journal response message binds only its exact separately confirmed head, never requester-supplied head. Verify pinned ML-DSA-65 signature before comparing trusted floor; reject lower revision or equal-height different digest, report higher revision only as observation, not ancestry or authority. Three tests authored (79 Windows/80 Unix Crypto), pending CI. No new dependencies, unsafe, transport, automatic signing, device enrollment, production activation or wallet key. No guarantee of freshness if independent authority itself is rolled back or compromised. External anchor, protected signer integration, request rate/resource limits and BFT/physical gates remain. See docs/blackchpok_recovery_freshness.md.

## 2026-12-25 — authority-side verified archive extension

Exact base b8946ca3ad6d1c4696e5e3362b7079baab820d5d platform CI 51796400566: actual Crypto logs Windows x64 160129308485 and ARM64 160129308908 each 79/79 Debug/Release; Linux x64 160129308945, ARM64 160129308791, macOS Intel 160129308907, Apple Silicon 160129308803 each 80/80 Debug/Release. 956 executions, zero failures/ignored. Five IDE jobs successful, Apple Silicon IDE queued at inspection. No physical acceptance.
Added read-only authority-side review-next gate under existing journal and three archive leases. Enforce one allowed transition, independently retained prior head, exact prior block and vote prefix identity during full signed replay, same-parent timeout prefix, previous reserved round on new block, and actual pending proposal validation and equality to stored reservation. Return canonical message only while the reviewed archive session and immutable journal borrow are held; no signer service or independent anchor backend. Two tests authored (81 Windows/82 Unix Crypto), CI pending. No dependency or unsafe additions. Prior confirmed identity and protected local storage remain trusted. Existing public direct review/publish APIs preserved; host must enforce reviewed signing path. Past-parent round archive not replayed again at height transition; rely on prior independently verified prefix and exact reserved statement. No physical durability or full BFT, no new wallet keys. Reference-first pinned STABLE consensus_rehearsal.py 40d155931fb66121775cc0b65c0cdcb255c8cdd8: exact opening scope and previous commitment; no legacy implementation imported.

## 2026-12-25 — reviewed authority signing and publication

Exact base 4d82bdc015c96909d3b4b6c87b954345fdb9817a platform CI 51798404535: actual Crypto logs Windows x64 160135670436 and ARM64 160135670345 each 81/81 Debug/Release; Linux x64 160135670391 and ARM64 160135670462, macOS Intel 160135670411 each 82/82 Debug/Release. 816 executions, zero failed/ignored. Apple Silicon Crypto and two macOS IDE jobs queued at inspection; four IDE jobs successful. No physical acceptance.
Refactored existing archive review into a shared private preparation path. New preferred trusted authority method holds journal and all three archive leases across verified replay, synchronous external signer callback, canonical pinned signature validation and create-only sync. Return certificate and receipt only after successful local publication; storage failure poisons journal. Reject archive/journal root overlap before archive claim. Signer callback is trusted, must not independently release signatures or perform external side effects; local receipt is not independent durable retention. Existing direct review/publish APIs remain for compatibility; production host must expose only reviewed path, enforce independent anchor retention and separately validate custody. No signing service, key generation outside fixtures, physical crash proof, distributed atomic commit, full BFT or new dependency/unsafe. Two tests authored (83 Windows/84 Unix Crypto), pending CI. Tests cover invalid/overlapping archive, unavailable and wrong signer, leases held during callback, persisted exact certificate, stale/reopened head and conflicting file poison. Reference-first pinned STABLE tests/test_operation_journal.py (40d155931fb66121775cc0b65c0cdcb255c8cdd8) claim/receipt and uncertain-write invariants.
