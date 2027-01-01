# BlackChpok — acceptance ledger

2026-12-31. Weighted maturity **40.3/100**, remaining **59.7 points**. Original S81 baseline 38.3; Engine 30 -> 50 (+2.0 weighted points) based on real hosted CPU inference at exact f3b179e, not documentation, repeated CI or physical admission. Not a measured percentage of tasks/hours, release probability or production approval. Stage rubric: 0 not started; 10 design; 30 bounded implementation/authored tests; 50 representative implementation/test evidence; 75 integrated/adversarial and physical validation; 100 approved production acceptance. Chain's internal composite 47 retained. Keep original weights and evidence, no credit for repeated CI, authored-only changes or cancelled/ignored tests.

| Workstream | Weight | Maturity | Contribution | Next unmet gate |
| --- | ---: | ---: | ---: | --- |
| Chain | 30 | 47 | 14.1 | External retention, operational listener, independent security, live role and physical recovery |
| Adaptive Swarm | 9 | 30 | 2.7 | Distributed operational acceptance and privacy/resource limits |
| Light Node/Explorer | 9 | 50 | 4.5 | Real synchronized independent node and verified operational service |
| Wallet/Secure API | 9 | 30 | 2.7 | Independent factors, real secure API, protected devices/keys |
| Engine | 10 | 50 | 5.0 | Hosted real CPU/GGUF inference PASS; integrated agent/Guardian, independently admitted runtime, GPU and physical resources outstanding |
| Agent/Guardian | 10 | 50 | 5.0 | Integrated real model, isolated compiler/approval and physical acceptance |
| IDE/Model Hub | 10 | 50 | 5.0 | Actual admitted runtime launch, final UI/display/hardware acceptance |
| Mobile | 8 | 10 | 0.8 | Design only credited; native/device acceptance |
| Release/physical | 5 | 10 | 0.5 | Full exact candidate, physical/security/operational acceptance |
| Total | 100 | | 40.3 | Remaining 59.7 |

## Exact CI ledger

- `32d6ad0d3e7e594df5f103f2c64e5d0a87cc88fe`: Platform 53155281212 SUCCESS; Native Bridge Review 53155281176 FAILURE on the pre-fix full launcher. The hosted LPAC attribute matrix isolated `PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY` as the sole failing attribute: Job, handles and Job+handles passed; all child-policy variants returned `0xC0000142`.
- `561f49360d2348632c63f8212b9326b31cb267d3`: Platform 53156271937 SUCCESS; Native Bridge Review 53156271862 overall FAILURE. The LPAC hosted compiler/worker rehearsal passed; only the separate real-model Guardian integration failed with `Model(InvalidResponse)`.
- `68a10e0c9dcff53ced7e0d6395297bb50c3b166b`: Platform verification SUCCESS; Native Bridge Review 53157360287 FAILURE. Bounded diagnostics proved the 135M SmolLM2 fixture echoed the user prompt and could not produce a valid action. Hosted inference fixture upgraded to pinned Qwen2.5-0.5B-Instruct Q4_K_M.
- `744f6170410d05106fb94f0331330e30152ef69f`: model download, exact size and SHA verification PASS; native review then failed because Rust tests still pinned the previous model digest. Corrected by passing the single workflow-verified digest into both hosted tests.
- `ca33cb3f5179e96cb420289a90b26a329d84d39e`: native review compile caught a missing borrow of the workflow-provided SHA string in the CPU review test; corrected immediately. No product behavior/readiness change.
- `3c3b352a6a28332319c2b566bda6c2b7caf70b35`: Platform Verification SUCCESS; pinned Qwen2.5-0.5B download, SHA verification and native inference smoke passed. Full Guardian worker hit `ContextFull` at 2,048 tokens. The hosted integration now uses a 4,096-token context; rerun pending.
- TLS matrix `53160342603`: Linux and Windows ARM64 jobs SUCCESS; Windows x64 handshake step SUCCESS with final release checks still running. DPAPI consent-denial, exact-SPKI and TLS 1.3 handshake test executed on both Windows architectures.
- 1B file-backed `export-history` → `resume-target` integration scenario added to the real native role test; targeted Platform CI pending.
- Current TLS acceptance: Linux dependency audit and TLS 86/86 PASS. Windows review crate already had a DPAPI-backed ML-DSA-65 mutual-TLS test; it is strengthened for no-side-effect consent denial, wrong-SPKI rejection and TLS 1.3 assertions. Windows x64/ARM64 run pending.

- `606fd15719536ea0300faceb3dff7d06e004061b`: Platform 52877166646 all four executed jobs PASS; hosted 52877166552 inference, ordinary-container rejection and LPAC access differential PASS; first actual compiler call Unavailable. `3b169b9648e9a7aa87e0f7248a1b6e9dbb7c66fa`: targeted TLS 52877525388 Linux and advisory PASS. New exact partial-publication recovery and compiler exit observation pending CI; no maturity change.

- Separate managed Chain process candidate uses independent consensus checkpoints and tests exclusive native ownership, actual authenticated retained recovery, cooperative shutdown and reopen. Isolated TLS CI pending; no maturity change.

- `dd88081fa416a356b2a0e1105402c7c57a487ecb`: Platform 52873331417 and isolated TLS 52873331468 PASS. `a8228025f7b68ec4a26258865528efafeee45166`: Platform 52873694105 PASS; native review 52873694023 real inference PASS, suspended LPAC class 46 query Win32 87, joint agent not reached. Behavioral access verification candidate pending positive/negative hosted and independent review. No maturity change.

- `bb1c52ed4ac1281377ebf2ba8cbb2641924bd5c5` TLS 52872094749 PASS all 4 jobs. `fd3e51c587edcf2f49139df752da83e400bb14df` Platform 52872580634 executed jobs PASS; hosted 52872580639 inference PASS, LPAC Approval refusal, no joint run. `dd88081fa416a356b2a0e1105402c7c57a487ecb` native resume pending targeted Platform/TLS. No maturity change.

- `bb1c52ed4ac1281377ebf2ba8cbb2641924bd5c5`: Platform [52872094751](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52872094751) PASS; TLS Linux job 163679820013 PASS, other TLS jobs incomplete at inspection. New authenticated native resume authored, pending verification. No maturity change.

- `bf05adc49ebd945e213d5d6962a9050788fbad19` native hosted 52871024032 job 163676220124: actual inference PASS, first LPAC compile returned Uncertain, joint agent not run. Correct explicit AppContainer environment and capture actual failure stage without weakening security. `bb1c52ed4ac1281377ebf2ba8cbb2641924bd5c5` Model Hub/TLS correction queued/running at inspection. No weighted maturity change.

- `bf05adc49ebd945e213d5d6962a9050788fbad19`: Platform Windows x64 IDE job 163676222246 PASS; TLS Linux job 163676220501 failed E0282 (identity channel type), corrected in successor. Native hosted joint review and remaining jobs incomplete at inspection. No readiness credit.

- `ad7533813dc2b33c9dd0e9079c8b835c240fe299`: [Platform 52868423077](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52868423077) PASS. Current 1A/1B integration authored, targeted CI pending; maturity unchanged.

- `f3b179e49dc068e366fe5275e61de8b0a848d1be`: [native bridge review 52867707404](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52867707404) PASS; exact hosted job 163665027707 emitted actual `BLACKCHPOK_V5_HOSTED_CPU_INFERENCE_REVIEW_OK tokens=7 bytes=27 elapsed_ms=74 embedding_dim=576` and 1 passed, 0 failed/ignored. [Platform 52867707394](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52867707394) PASS. Representative Engine evidence only, not a benchmark on the owner's hardware or independent admission. Current product `ad7533813dc2b33c9dd0e9079c8b835c240fe299` Platform 52868423077 in progress at initial inspection. No other score change. See [execution roadmap](blackchpok_roadmap.md).

- `55e84e3f76f5fee4d833e5cd571c04075d767c14`: [Platform 52866639470](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52866639470) PASS. `f3b179e49dc068e366fe5275e61de8b0a848d1be`: BlackChpok native bridge review 52867707404: completed/success; BlackChpok platform verification 52867707394: completed/success. No additional maturity credit.

- `4e8440b1422245be9e5bbf084ac35aa25128c047`: [Platform 52866242320](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52866242320) PASS. Persistent role draft CI 52866639470 incomplete at inspection. New hosted real-inference review authored; no credit before execution.

- `7c806d725ee82f6ed876cce631aa94951b618afd`: [Platform 52865746649](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52865746649) PASS. Paired node lifecycle 4e8440b1422245be9e5bbf084ac35aa25128c047 under Platform verification 52866242320. No physical acceptance credit.

- Managed loopback service bef445a58b1468b6ca5e3e330e66d4335eb0dc15 passed Platform 52865111608 and TLS 52865111607. Remembered host preparation 7c806d725ee82f6ed876cce631aa94951b618afd remains under Platform verification (52865746649). No new physical acceptance credit.

- `4f8ef9cc2e6c9a673ca0baad1c3c8c546220b412`: [TLS 52863470329](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52863470329) PASS. `b2b43d5c9bcf3c6d25922e503fb81f64742dbe0c`: [Platform 52864122427](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52864122427) and [TLS 52864122460](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52864122460) PASS. Managed listener successor `bef445a58b1468b6ca5e3e330e66d4335eb0dc15`: Platform Linux IDE/crypto and Linux TLS/advisory PASS, Windows TLS incomplete at inspection. No new weighted physical acceptance credit.

- `5e0e61fee6e2ec62a2878fd0f2a30e374c2316e1` dev.21 first-goal/public research: [Platform 52862788377](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52862788377) PASS. No physical admission or weighted maturity change.

- `8cb27330e13693642d2a4b4179ee72746b61b7b9` dev.21 host-profile integration: [Platform 52860975681](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52860975681) PASS. Actual independent profile remains unavailable; no additional acceptance credit.

- `1fbe87c546c960b17c498b2076d1aa200b2465b1` dev.21 correction: [Platform 52859193161](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52859193161) PASS and [TLS 52859193101](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52859193101) PASS. Targeted Windows x64/ARM64 and Linux correction; prior full evidence remains tied to original SHA. Maturity unchanged.

Original dev.21 `a0a3e1ee21991fe373ff7c72bd621c9d0b25594c`: optimized Windows layout job 163632016328 PASS; native bridge review 52857981277 PASS; portability 52857981284 PASS. Windows TLS x64 163632016414 and ARM64 163632016870 failed E0433; Linux TLS and advisory PASS. Remaining macOS work incomplete at inspection. No full acceptance or physical credit. Corrected shared-module boundary and targeted Windows checks on successor.

Dev.5 partial evidence at exact commit `4a1e0ae9d7927c32ab703186f4a49a526472b0dd`: [Platform](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52816088841) IDE PASS, Crypto native process failure (Scope); [Chain](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52816088807) PASS; [TLS](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52816088825) advisory PASS, isolated probe compile failure. Successor dev.6 passed all five executed jobs, confirming the native fixture hard-link mismatch.

| Tested SHA | Evidence | Status |
| --- | --- | --- |
| `0043c812e6eff42b09a80cbeaa0762009301ad21` dev.20 | [Platform 52856614067](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52856614067), [Chain 52856613985](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52856613985), [TLS 52856614102](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52856614102) | Focused PASS; portability skipped |
| `61e2fd5f9a06cc2a5f1401f45ddf2f11771b6316` dev.19 | [Platform 52855747894](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52855747894), [Chain 52855747873](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52855747873), [TLS 52855747985](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52855747985) | Focused PASS; portability skipped |
| `1b8d737c20226d0def394ae5f868be80da680856` dev.18 | [Platform 52854279475](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52854279475), [Chain 52854280733](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52854280733), [TLS 52854279474](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52854279474) | Focused PASS including Windows IDE; portability skipped |
| `c378d2530e7438239645c342f43e133227f8ac31` dev.17 | [Platform 52850254616](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52850254616), [Chain 52850254554](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52850254554), [TLS 52850254507](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52850254507) | Focused PASS; portability skipped |
| `63492d7e187ae8893dc74075a07ea7c7f7a72dff` dev.16 | [Platform 52848356843](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52848356843), [Chain 52848356927](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52848356927), [TLS 52848357133](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52848357133) | Focused PASS; portability skipped |
| `59a8c9fe8641b7ca4d2c62142e047619ad8af1d8` dev.14 | [Platform 52836705722](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52836705722), [Chain 52836705757](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52836705757), [TLS 52836705729](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52836705729) | Focused PASS; portability skipped |
| `234bcc250359368beb6ba42abf987b4c4a4da4dd` dev.12 | [Platform 52835346126](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52835346126), [Chain 52835346103](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52835346103), [TLS 52835346065](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52835346065) | Focused PASS; portability skipped |
| `8ea03ebeb626f7c69f25b7cabf23de426dbd752c` dev.11 | [Platform 52833530452](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52833530452), [Chain 52833530443](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52833530443), [TLS 52833530545](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52833530545) | Focused 5/5 PASS; portability skipped |
| `8044373ad4a9f25e4b404d5a23086ded28ac6661` dev.8 | [Platform 52832185362](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52832185362), [Chain 52832185368](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52832185368), [TLS 52832185346](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52832185346) | Focused PASS; portability skipped |
| `bd9df1b54c81f16bffb1ad494636d830d864b05c` dev.9 | [Platform 52832600237](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52832600237), [Chain 52832600209](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52832600209), [TLS 52832600299](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52832600299) | Chain/TLS PASS, Platform E0506 FAIL; fix pending CI |
| `8e7640f5e4a8d4ec0c423edc2cb43471eaacaeb4` dev.7 | [Platform 52819277117](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52819277117), [Chain 52819277964](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52819277964), [TLS 52819277150](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52819277150) | 6/6 executed PASS; portability skipped |
| `c0b19cc41ed0482fd87ee544c086f405aee4da22` dev.6 | [Platform 52817344244](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52817344244), [Chain 52817344090](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52817344090), [TLS 52817344175](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52817344175) | 5/5 executed PASS |
| `9509432fc30f13de1d278b11c1bcd720cc69cef4` dev.4 | Platform [52812345840](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52812345840), Chain [52812345921](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52812345921), TLS [52812345748](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52812345748) | 5/5 executed PASS; [52812345706](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52812345706) portability skipped |
| `a36edc5625d33cc0c7b61bc70fc7ae0591d73ae0` dev.3 | Platform [52810951156](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52810951156), Chain [52810951053](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52810951053), TLS [52810951063](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52810951063) | 5/5 executed PASS |
| `ab06c3372e834cdec1cda9defc976159ac76c12c` | Platform [52792972933](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52792972933), Chain [52792972998](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52792972998), TLS [52792972907](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52792972907), portability [52792973094](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52792973094), bridge [52792973047](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/52792973047) | 29/30 PASS; TLS macOS ARM64 cancelled on retry |

Older exact verification, original S81 calibration and full historical workstream evidence: [docs/blackchpok_progress.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_progress.md). Prior history is not retested because documentation changed.

## STABLE gates (all mandatory)

- Approved functionality integrated end-to-end, no critical defects or unresolved security/authority/recovery boundaries.
- Exact final candidate full Chain/Platform/TLS/portability native matrices and applicable native bridge review; Windows/Linux x64/ARM64, macOS Intel/Apple Silicon; preserve locked graph/licensing/advisory controls. Current marker [acceptance candidate](blackchpok_acceptance_candidate.md) is not updated by docs-only changes.
- Independent real V5/provider, Guardian/compiler/LPAC and Rustls security/legal/ABI acceptance; no self-authorized pins, no ignored physical credit.
- Real operational role and authenticated networking acceptance, signer/independent retention, wallet, storage/device/power-loss recovery, measured CPU/GPU/RAM, high-refresh UI and platform compatibility as applicable. Explicit human consent for activation or actual data/funds.
- Update exact evidence and blockers when a gate changes. Documentation alone earns no maturity credit; the Engine recalibration above records already executed product evidence.

- `2d83e82cc4dae61e037b9d7c995e069c21b97476`: Platform 52879450989 Linux IDE/crypto PASS; TLS 52879451006 Linux probe and advisory PASS. Hosted LPAC at prior review returned process status `0xC0000142` with no output after effective-access validation. Candidate pins child PATH to toolchain/bin + System32 and adds a restricted `rustc --version` startup gate before real Guardian compile. Pending Windows hosted proof; no maturity change.

- TLS product integration candidate from c4f86efb42d21a067c0745dcdf886639f571d1c8: move the reviewed bounded Rustls channel/history transport into the feature-gated product crypto crate; replace review copies with re-exports. Add OS-vault-backed ML-DSA-65 Rustls signing (signature-only boundary; no seed export) and native Chain/Light Node host wrappers. Windows DPAPI handshake test pending; external network remains unadmitted; no readiness increase.

- LPAC root-cause gate: compare copied rustc with identical sanitized environment on host, ordinary AppContainer and LPAC; only --version in controls. Capture safe Application Error / SideBySide / Code Integrity module fields. No unconfined compile, AppContainer fallback, capability expansion or relaxation. Fix Windows environment fixture to use a real temporary sysroot.
- Product TLS advisory gate normalizes only the new direct blackchpok-crypto -> already reviewed rustls 0.23.49 edge. Third-party package versions, sources, checksums and notice bytes remain pinned.

- Product 1B adapter candidate: add Chain `export-history` and Light Node `resume-target <height> <digest> <absolute-envelope-path>` for one authenticated successor. The Light Node reuses the same native recovery fence and starts the retained managed service only after exact request/predecessor/target validation. File import is offline; no external networking or peer-selected paths. Hosted acceptance pending.

- LPAC: host-only rustc startup works; ordinary AppContainer and LPAC both still exit 0xC0000142 despite a created profile and non-inheriting parent RX. registryRead experiment removed. New minimal hosted matrix runs whoami/rustc with only security-capabilities and optional LPAC policy, excluding Job/handles/child policy to isolate loader root cause. No LPAC acceptance credit yet.
- TLS: Linux x64 and Windows ARM64/x64 review matrices pass at 043097c. Add a direct Windows DPAPI-backed ML-DSA-65 mutual-TLS integration test to the review crate because dependency unit tests are not run by the existing probe workflow.
