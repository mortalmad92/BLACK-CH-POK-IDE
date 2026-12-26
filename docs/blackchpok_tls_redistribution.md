# BlackChpok TLS redistribution evidence

State: engineering notice mapping reviewed against exact collected bytes; legal and release acceptance remain open. This is not a license grant, legal opinion, or permission to distribute. Third-party materials retain their own licenses and are not relicensed under BCCL-1.0.

## Evidence identity

- Source revision: `3576e95a149e2ea526332eb79a778ca1447183c1`.
- Actual TLS CI run 51983894801, audit job 160726425036.
- Notice artifact [17926645054](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51983894801/artifacts/17926645054), expires 2027-01-09; regenerate with the pinned workflow if expired.
- ZIP SHA-256: `bf2c679f0e0ce5ab6df660937e12596fbbe872524fe341c3b3b8d9e611f2d7a2`, 3,303,460 bytes, matches GitHub API metadata.
- Cargo.lock SHA-256: `ecae2c9accb17c69f8aca586cc0f8a8525dfcc3af62cec613388481dfddb60cc`.
- Inventory SHA-256: `ad754b4d5c6dbf223b2274ce6fc2dd854b23a70ea9ca9b2c0493353e76897540`, 214,090 bytes.
- Independently checked all 870 inventoried file lengths and hashes without extraction, 17,421,288 bytes; 872 unique ZIP entries including inventory and lock; 33 registry packages, no missing notice candidates or skipped symlinks.
- CI now checks this exact inventory fingerprint after uploading the internally verified bundle. Drift fails closed; inspect and explicitly review changed inputs before replacing the fingerprint. The ZIP itself need not be byte-identical because archive metadata may vary. This is an evidence-change gate, not legal acceptance.

## Exact package mapping

Paths below are relative to each original `packages/<name>-<version>/` directory in the verified archive. All original Cargo.toml files and collected candidates are retained in the evidence archive. Proposed alternatives below concern only the declared OR expression for the named crate; they do not override nested or file-specific notices. No source-specific copyright statements are discarded.

| Exact package(s) | Proposed license basis | Retain original notice candidates |
|---|---|---|
| aws-lc-rs 1.20.0 | ISC and ISC alternative, subject to file-specific terms | LICENSE |
| aws-lc-sys 0.48.0 | All conjunctive requirements; no blanket single-license selection | LICENSE, aws-lc/LICENSE, all nested candidates |
| cc 1.16.0; cfg-if 1.0.5; cmake 0.1.58; find-msvc-tools 0.1.18 | MIT alternative | LICENSE-MIT, LICENSE-APACHE |
| getrandom 0.2.17; getrandom 0.4.4; jobserver 0.1.36; libc 0.2.192 | MIT alternative | LICENSE-MIT, LICENSE-APACHE |
| once_cell 1.21.4; pkg-config 0.3.34; shlex 2.0.1; zeroize 1.9.2; rustls-pki-types 1.16.0 | MIT alternative | LICENSE-MIT, LICENSE-APACHE |
| dunce 1.0.5 | CC0-1.0 alternative | LICENSE (actual CC0 text) |
| r-efi 7.2.0 | MIT alternative | AUTHORS (contains MIT permission text and alternative licensing statements; verify original copyright attribution) |
| ring 0.17.14 | Apache-2.0 AND ISC; inactive in prior six-target TLS feature checks, nevertheless in full lock/evidence | LICENSE, LICENSE-BoringSSL, LICENSE-other-bits, nested once_cell and fiat notices/source candidates |
| rustls 0.23.49 | MIT alternative | LICENSE-MIT, LICENSE-APACHE, LICENSE-ISC |
| rustls-webpki 0.103.17 | ISC | LICENSE |
| subtle 2.6.1 | BSD-3-Clause | LICENSE |
| untrusted 0.9.0 | ISC | LICENSE.txt |
| wasi 0.11.1+wasi-snapshot-preview1 | MIT alternative | LICENSE-MIT, LICENSE-APACHE, LICENSE-Apache-2.0_WITH_LLVM-exception |
| windows-sys 0.52.0; windows-targets 0.52.6 | MIT alternative | license-mit, license-apache-2.0 |
| windows_aarch64_gnullvm 0.52.6; windows_aarch64_msvc 0.52.6; windows_i686_gnu 0.52.6; windows_i686_gnullvm 0.52.6; windows_i686_msvc 0.52.6; windows_x86_64_gnu 0.52.6; windows_x86_64_gnullvm 0.52.6; windows_x86_64_msvc 0.52.6 | MIT alternative | license-mit, license-apache-2.0 |

### Bundled native source

The aws-lc-sys manifest contains conjunctive ISC, Apache-2.0, MIT, BSD-3-Clause and alternative clauses. Its actual top-level LICENSE identifies AWS-LC, BoringSSL, OpenSSL and other incorporated sources with their separate terms. Preserve both original LICENSE files, plus the 733 candidates under aws-lc/third_party/s2n-bignum, 20 under aws-lc/third_party/jitterentropy and 9 under aws-lc/third_party/fiat (765 candidates including Cargo.toml and both LICENSE files). These are candidate files, not 762 separate licenses; some are code collected by the directory rule. Do not distribute the candidate archive as a substitute for a reviewed binary notice bundle. The exact compiled native source list and inline attributions must be reconciled with build outputs and any applicable upstream NOTICE/patent conditions.

## Remaining acceptance checklist

- [x] Exact retained lock, manifest expressions, candidate path mapping and file-integrity evidence.
- [x] Engineering review of declared alternatives and bundled-source notice boundaries.
- [ ] Derive actual compiled/linked and source redistribution scope from each final release artifact, including native AWS-LC object provenance and target-specific runtime libraries; distinguish build-only, inactive and distributed code.
- [ ] Inspect relevant source headers and upstream notices outside filename-based collection; resolve missing copyright and file-specific exceptions, including all bundled native sources.
- [ ] Obtain independent legal/redistribution review of selected alternatives and final notices, including Apache NOTICE/patent provisions where applicable; no implication that BCCL replaces third-party conditions.
- [ ] Construct and verify exact release notice bundle for the actual shipped artifacts, preserve original text and attribution; test packaging on every mandatory target.
- [ ] Complete independent FFI review, current six-target native acceptance and owner-authorized release gates.

The 62-package auditor is CI tooling, not linked to the TLS probe or intended product. If ever redistributed, review its own lock and license scope separately. No production integration, installation, publication of binaries, or live activation is authorized by this record.

## 2026-12-26 — native release-test build evidence

Base d16400fa28026a576c050b2983bae3d4e5bbe913. Actual TLS CI 51984534163 all seven jobs succeeded: macOS Intel 160728459534, Windows ARM64 160728459716, Linux x64 160728459776, Linux ARM64 160728459830, Apple Silicon 160728459846, Windows x64 160728459848 each ABI and 43/43 Debug/Release (516 executions). Audit 160728459823 actual notice fingerprint OK, 1691 advisories, all 17 positive regressions, zero findings in both full locks. Platform run 51983894828 on 3576e95 completed 12/12: remaining macOS Crypto Apple Silicon 160726425245 and Intel 160726425253 each 128/128 Debug/Release including final-expiry regression; IDE 160726425236/160726425241 each 11/11. Combined actual platform count 1532 crypto + 72 IDE = 1604. Together with later TLS run 2120 executions across two revisions with unchanged product code. Do not imply a single combined run.

Reference-first: retained notice mapping, existing native CI and Cargo graph, actual AWS-LC compiler logs and standard Cargo machine-readable artifact/build-script format (https://doc.rust-lang.org/cargo/reference/external-tools.html). Add CI-only BlackChpok Build Evidence collector using Python stdlib and free pinned Rust toolchain LLVM tools, following https://rust-lang.github.io/rustup/concepts/components.html. After ordinary release tests, repeat exact release no-run with JSON; require fresh probe executable, successful build-finished, expected compiled provider identities, no compiled ring, one AWS-LC 0.48.0 build out directory and nonempty native archive list. Hash actual compiler file outputs, executable and AWS-LC archives; preserve archive member lists and executable private headers/import metadata via llvm-ar and llvm-objdump, plus declared native link libs/paths and compiled crate features. Upload only text/JSON evidence, not binaries, raw logs, environment variables or secrets. Bound archive count, input sizes, tool time and output lengths. Distinguish compilation evidence from actual selected linked objects: archive members are not all necessarily linked; test executable is not a production deliverable, and native source mapping/inline notice review is still open. No product code/dependency/lock changes, deployment or paid service; new Python collector and LLVM tool availability on pinned six native targets not yet verified. Next: inspect actual CI evidence and fix any runner/tool incompatibility; derive selected linked source provenance and seek independent legal/FFI review before production attachment.

## 2026-12-26 — native linker map tied to tested executable

Base 2ecb4cf368bcf5b1581e877b64220ea93f1ae48b. Actual TLS CI 51985887176 audit 160732735743 passed pinned notice inventory, 1691 advisories, all 17 positive findings and clean 62/36 package locks. Linux ARM64 160732736105, Linux x64 160732736142, Windows ARM64 160732736154, Windows x64 160732736223, macOS Intel 160732736296 each ABI and 43/43 Debug and Release, plus collector success (430 executions). Apple Silicon 160732736120 queued at review. Independently downloaded and verified all five build artifact ZIP SHA-256 values against API; ZIP CRC and exact two entries checked by inspection. Source revision and target confirmed, 25 compiler artifact records and four build scripts each; Linux ARM64 artifact 17926956197: 391 archive members; Linux x64 17926242990: 394; Windows ARM64 17927370532: 278 per archive; Windows x64 17926971711: 283 per archive; Intel macOS 17925644777: 393. Both Windows archive variants have the same reported member counts and ordered member lists still require full equality check if claiming exact identity. Binary headers identify respective ELF/COFF/Mach-O targets, not evidence of complete source coverage. Archive member counts are not linked object counts. All five show static aws_lc_0_48_0_crypto declared, no compiled ring. No independent binary-byte check possible because only reports were uploaded.

Reference-first: existing collector, actual five build reports and original native CI. Use Cargo explicit target plus diagnostic-only CARGO_ENCODED_RUSTFLAGS for the isolated release build, documented in https://doc.rust-lang.org/cargo/reference/config.html; GNU linker -Map (https://sourceware.org/binutils/docs/ld/Options.html), MSVC /MAP (https://learn.microsoft.com/en-us/cpp/build/reference/map-generate-mapfile), Apple ld -map (https://keith.github.io/xcode-man-pages/ld.1.html). Preserve ordinary Debug and Release cargo test gates including doc tests. Release build uses fresh isolated target directory, no-run JSON, exact executable and map SHA-256 before test, ordinary locked offline cargo test and second fresh no-run JSON, then compare both file identities and digests. Collector includes bounded raw map and AWS-LC reference-line count with exact map SHA-256, rejects missing map or zero references; keep original CLI direct collection. Map may contain discarded sections and runner paths; not a claim of precise live-object inclusion or full legal coverage. Public CI-only diagnostic data; no executable uploads, runtime dependencies, Cargo lock change, production activation or paid services. Native linker compatibility and new collector path pending CI; local ZIP inspection verified previous results only. Next: inspect actual maps by format, reconcile selected source/object provenance conservatively and complete independent FFI and legal review. Do not claim legal or production acceptance.

## 2026-12-26 — conservative native linker member reconciliation

Base 7668df0843569c3f137b574fcf54f8e65188bda0. Actual TLS CI 51986927905 all seven jobs completed successfully. Native Windows x64 160736024243, Windows ARM64 160736024339, Apple Silicon 160736024413, macOS Intel 160736024418, Linux ARM64 160736024435, Linux x64 160736024454 each ABI and 43/43 Debug/Release (516 executions), with executable/map identity verified after tests. Audit 160736023967 passed pinned notice fingerprint, 1691 advisories, 17 positive historical findings and clean 62/36 package locks. Previous run 51985887176 Apple Silicon cancelled; do not treat it as complete. All six actual current build ZIPs downloaded, SHA-256 compared with API, ZIP CRC checked and embedded map SHA-256/length verified locally. Artifact IDs: Linux x64 17927436740, Linux ARM64 17926259984, Windows x64 17926743736, Windows ARM64 17927342376, Apple Silicon 17926884755, Intel macOS 17927691202.

Reference-first: prior exact archive inventory, current actual GNU ld/MSVC/Apple ld map formats and existing collector. Add conservative member reconciliation based on exact AWS-LC archive member names and the aws_lc_sys rlib identity. GNU ld: distinguish discarded sections from positive addressed/length records in the mapped section; these are not necessarily loadable or reachable instructions. Apple ld: resolve object table indices and distinguish positive symbol records from dead-stripped records. MSVC: record nonzero segment public/static symbol references; discard evidence unavailable (null), not zero discarded. Report distinct names, positive and discarded evidence (may overlap), reported without positive evidence and not reported; never treat absence as proof of exclusion. Local prototype exercised against all six actual maps; counts below. Exact new integrated collector still requires CI verification. No new dependency, unsafe, product source, lock or activation changes. Actual linked-source/inline attribution and independent legal/FFI review remain open.

| Target | Unique archive names | Reported | Positive records | Discard evidence | Reported without positive | Not reported |
|---|---:|---:|---:|---:|---:|---:|
| Linux x64 | 394 | 185 | 182 | 185 | 3 | 209 |
| Linux ARM64 | 391 | 185 | 182 | 185 | 3 | 206 |
| Windows x64 | 283 | 89 | 89 | unavailable | 0 | 194 |
| Windows ARM64 | 278 | 89 | 89 | unavailable | 0 | 189 |
| Apple Silicon | 391 | 185 | 171 | 54 | 14 | 206 |
| macOS Intel | 393 | 185 | 172 | 54 | 13 | 208 |
