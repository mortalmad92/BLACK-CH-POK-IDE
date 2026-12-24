# First-party Rust transition and IP audit / Перехід на власний Rust-код і аудит прав

Owner directive: 2026-12-22. Baseline STABLE [b204d4b](https://github.com/mortalmad92/BLACK-CH-POK-IDE/commit/b204d4b2dda2340b94fe952778eae00a765bf62a). This is an initial scoped audit and mandatory transition policy, not legal clearance, an SBOM, a completed migration or a claim of ownership of every line.

## 1. Scope and acceptance

Move all avoidable third-party product functionality into original shared first-party Rust modules across IDE, Supervisor, local agent, Model Runtime, Guardian, document processing, networking, Chain, Light Node and wallet. Existing Python remains the exact behavioral/visual oracle, not a new development target. Compare accepted Rust before implementing missing behavior. No removal, shortcut, visual change, or weakened security to meet an independence metric. Do not copy upstream code or rewrite copied code to hide its origin. Use standards, independently derived specifications, original implementations and tests. Reuse accepted canonical modules.

Exceptions: OS APIs, compiler/standard libraries, hardware drivers, licensed model weights, security-reviewed cryptography and other indispensable dependencies only with documented necessity, exact version/hash, source, license, transitive obligations, safety review and owner-visible rationale. Never invent crypto primitives or bypass OS keystores. BCCL-1.0 covers only rights that can be licensed; upstream licenses remain effective.

For each component: identify usage and artifact boundaries; verify exact dependency licenses and notices; classify keep/replace/isolate/remove-after-parity; define Python oracle and acceptance tests; implement shared Rust; compare security/functional/UI/performance/cross-platform behavior; run role simulation and Guardian, CI and applicable physical checks; retain rollback; only then remove obsolete dependency. Separate policy, implementation, and accepted replacement statistics. No fabricated independence percentage.

## 2. Measured baseline — manifest scope

Recursive STABLE Git tree returned 717 entries, not truncated. Three Cargo.lock files reviewed. Counts are package entries, not code size or necessarily active target dependencies; duplicates across lockfiles may exist.

| Lockfile | Total entries | Registry entries | Git-source entries |
|---|---:|---:|---:|
| Cargo.lock | 1 | 0 | 0 |
| rust/native_menu/Cargo.lock | 358 | 356 | 0 |
| rust/python_bridge/Cargo.lock | 16 | 14 | 0 |

Reviewed Python manifests: requirements.txt, pyproject.toml, chain_node/requirements.txt, light_node/requirements.txt, light_node/pyproject.toml, rust/python_bridge/pyproject.toml. Core Python metadata has 10 direct dependency declarations; full extra 3; dev extra 1. Chain has 3 direct dependencies, Light Node 1. Build tooling also includes setuptools and maturin. Resolved versions, transitive Python wheels, native libraries, assets, fonts, models, optional downloads, installer and redistribution boundaries remain unverified. Rust registry package licenses have not been individually resolved. No SBOM or legal pass claimed.

| Group | Observed declaration or use | Priority and treatment |
|---|---|---|
| PyMuPDF | requirements.txt, pyproject.toml; default-branch search found direct import in rag_engine.py, installer import check, env_setup.py registration | P0: AGPLv3/commercial dual license, unresolved combination risk. Map all callers and packaging; native PDF extraction, layout and render parity; compatible temporary implementation only after review. Do not simply delete PDF functionality or claim subprocess separation resolves licensing. |
| pikepdf / pypdf | Python manifest; installer and optional environment checks | P1: upstream MPL-2.0 / BSD-3-Clause respectively, exact artifacts and transitive obligations pending. Preserve extraction, repair, encryption, rendering and editing capabilities as applicable. |
| openai / ollama | Python manifests | P1: shared native typed protocol clients and local engine, preserve provider terms and no-key admission rules; review exact SDK terms until replacement. |
| python-docx / numpy / pillow / pygments / pywinauto | Python manifests and extras | P2: use existing native modules, original document/array/image/highlight/automation implementations where justified; preserve parity and OS behavior. |
| cryptography / argon2-cffi / keyring | IDE and/or chain/light manifests | SECURITY EXCEPTION candidate: retain audited standards-based crypto and OS vaults until a verified compatible maintained implementation is accepted. No homemade primitives. |
| eframe / getrandom / tempfile / arboard | native_menu manifest | P2: inventory exact transitive tree and features/fonts, migrate avoidable UI/product behavior incrementally; retain necessary OS/entropy facilities under reviewed exception. |
| pyo3 / maturin | bridge manifests | Transitional: retire only when full native parity removes Python bridge need. |
| Ruff / Biome, optional runtimes/models, Git/Node tools | existing notices / launcher declarations | Distinguish external user tools, downloaded runtime and bundled artifacts. Respect each license; prefer own implementation for product behavior, not blanket ownership of tools, standards or user-selected models. |

Search excerpts are from the default-branch index, not an exhaustive STABLE source scan. Direct PyMuPDF import in rag_engine.py and installer/environment references warrant follow-up. Source/ZIP packaging allowlists in chain_node/package_standalone.py and light_node/package_standalone.py were inspected at excerpt level: no explicit license inclusion seen in those excerpts; validate full archive contents and add canonical LICENSE, notices, applicable translated terms and attribution to standalone packaging before release. Do not copy notices blindly or remove required notices. Review binary builds, wheels and every Cargo package too.

Sources: https://pymupdf.io/licensing ; https://github.com/pikepdf/pikepdf/blob/main/third-party-licenses/README.md ; https://github.com/py-pdf/pypdf/blob/main/docs/meta/faq.md . Exact selected artifact terms remain release gates.

## 3. AI-assisted code and rights provenance

Ukraine Law 2811-IX Art. 33 recognizes a sui generis right for qualifying non-original computer-generated objects, with a 25-year term calculated from January 1 following generation; entitlement depends on program rights, lawful use, contract and third-party rights. Human-created original expression using AI tools is assessed separately. Do not treat every prompt, acceptance click, test or review as authorship or assume all generated material is exclusively owned. US Copyright Office 2025 guidance distinguishes sufficient human creative expression from prompts alone. OpenAI individual terms allocate output rights as between provider and user to the extent allowed by law, but output can be similar to others and third-party rights still apply. Review the actual product/account/API terms for ChatGPT, Codex, Astra, local Qwen and every other model/service used; no provider-wide presumption.

For every new material change, preserve accurate private provenance: commit and file/module, date, responsible human, provider/model and version if known, applicable terms/version, original human design/specification, creative changes and choices actually made, AI-generated sections or substantial assistance, reference sources/licenses, similarity review, tests and acceptance. Store raw prompts only where safe and necessary; do not publish confidential data, secrets or personal records. Backfill historical entries from real evidence; mark unknown when not recoverable. Never fabricate human authorship, clean-room status or signatures. An AI similarity scan is not a guarantee. If unclear rights, quarantine from commercial release pending review. Contributor agreement remains required for external copyrightable work.

Sources: https://data.rada.gov.ua/ogd/zak/perv/text/d521966.htm (Art. 33); https://openai.com/policies/terms-of-use/ ; https://www.copyright.gov/newsnet/2025/1060.html .

## 4. Chain / CHPOK legal and technical protection

Existing N-002 designations remain unchanged: BlackChpok Chain, CHPOK Blockchain, CHPOK, $CHPOK. Follow [NAME_REGISTER.md](NAME_REGISTER.md). Priority trademark clearance for umbrella IDE, chain name, asset mark and logos, with intended goods/services and territory; 9/42 and possibly 36 subject to actual services and counsel. Potential prior similar marks/symbols remain unresolved. Copyright registration of eligible human-authored source/documentation is separate; prepare dated release snapshots and selected source fragments, identify actual rights holder, distinguish AI contributions. Patent review only for qualifying technical inventions; public disclosure can impair novelty, so do not publish new confidential inventions before advice. No trademark, patent or copyright filing performed.

Technical identity: preserve verified genesis/network ID and canonical protocol identifiers; signed release/checkpoint manifests, authenticated official endpoints, verified key rotation and replay/domain separation, secure offline key custody, reproducible builds and independent consensus/security review. Record only verified non-secret identifiers; never publish private keys, invent genesis values, alter live ledger, or activate network. Token ticker alone is not proof of authenticity. License cannot prevent independent competing implementation or all unauthorized copies. Commercial activity, token issuance, payments and regulatory obligations require separate legal and production review.

Official sources: https://nipo.gov.ua/torhovelni-marky/ ; https://nipo.gov.ua/derzhreiestratsiia-avtorskoho-prava/ ; https://www.epo.org/en/news-events/in-focus/digital-innovations/patentability-digital-inventions .

## 5. Next actions / gates

1. Complete exact dependency SBOMs and license/provenance inventory by target and distribution artifact. Review actual PyMuPDF callers, resolved versions and installer. P0 compatibility blocker remains open.
2. Define and test first-party Rust PDF capabilities against Python oracle. Remove incompatible dependencies only after full parity and release/legal review.
3. Verify standalone archive/license metadata and upstream notices, including native menu and bridge packages; keep original rights notices.
4. Backfill human/AI provenance and review provider terms; ensure future changes record evidence.
5. Prepare trademark clearance and eligible copyright registration dossier for IDE and Chain, including ownership, dates, actual name searches and prior disclosure. No fees/filing without owner authorization.
6. Continue shared Rust migration and security gates; measure actual accepted replacements, not documents or compilation alone.

Status: policy and initial manifest audit only. No functionality replaced, no complete dependency licensing clearance, no filing or network activation, no claim of 100% first-party code.

## 2026-12-22 — legal notice distribution candidate

The full Chain and Light Node source packagers were inspected. Neither included the canonical project license or third-party notices. This change adds explicit mandatory legal-file inclusion in both standalone ZIP exporters, the Windows Light Node portable builder and the IDE PyInstaller spec; adds first-party license metadata to the remaining Python and Rust manifests; and adds archive tests for file presence, exact byte equality (Light Node), deterministic repackaging and incomplete local legal-set rejection. The Light Node source ZIP can be rebuilt from an extracted complete copy without the original checkout. The documents remain canonical in the repository and are copied at packaging time, not edited independently. Packaging still does not constitute a complete third-party dependency inventory or commercial distribution clearance; CI and physical binary acceptance remain pending. No runtime, ledger, network or PDF behavior is changed.

## 2026-12-22 — naming during first-party Rust transition

Owner clarification: no branding-only Python code changes. Apply original screened names from NAME_REGISTER.md in native Rust as each migration slice is implemented or reconciled; preserve the Python reference and existing accepted functionality. Keep stable external identifiers and backward compatibility; record old-to-new symbol mapping and actual acceptance evidence. Follow AGENTS.md for all AI and human contributors. No new name clearance, implementation or readiness credit is claimed by this policy update.

## 2026-12-23 — isolated Argon2id migration candidate

The single [native KDF candidate](../rust/blackchpok_vault_kdf/README.md) uses a separate exact-version/checksum lock graph and bounded, zeroized caller-owned working memory. Proposed security exception only; no production linkage or upstream code copied. Root, menu and bridge graphs unchanged. Exact Cargo validation, current RustSec/OSV audit, complete licenses/notices, parity and independent physical acceptance remain mandatory before admission.

## 2026-12-23 — isolated Ed25519 verification candidate

The [native Ed25519 provider candidate](../rust/blackchpok_ed25519/README.md) reuses the existing historical signature projection, with exact ed25519-dalek 3.0.0 and patched curve25519-dalek 5.1.0 (RUSTSEC-2026-0620). It is a proposed security exception only, not a product dependency. Dedicated CI resolves a candidate lock and tests it on three platforms; pin and review the resolved graph, upstream notices, current RustSec/OSV, parity, performance and physical acceptance before admission. No signing or publication authority. Root, menu and bridge graphs unchanged.

### 2026-12-24 — scoped signing candidate feature update

Existing isolated Ed25519 candidate now additionally uses `SigningKey`/`Signer` and explicitly enables upstream `zeroize` for secret-key lifetime. No new direct library or root dependency. The changed feature graph (including transitive zeroize version/checksum/notices) must be locked and independently reviewed before admission. Windows system CSPRNG and current-user WinVault remain platform adapters; no custom primitive, wallet signing service or production authority. Official contracts: https://docs.rs/ed25519-dalek/3.0.0/ed25519_dalek/struct.SigningKey.html and https://docs.rs/crate/ed25519-dalek/3.0.0/features .

### 2026-12-24 — isolated provider build compatibility repair

Actual CI run 51460880442 resolved the Ed25519 candidate graph but failed Windows/Linux/macOS before tests because `sha2 0.11.3` requires Rust 1.88. Correct only the isolated provider MSRV/toolchain to 1.88/1.88.0 (already the native menu's minimum), use MSRV-aware resolver 3, retain exact direct crypto pins, serial backend and locked offline tests on all three platforms. Upload the existing resolved metadata as a separate review artifact alongside the candidate lock. No downgrade, root MSRV change, production link, security admission or new library. Corrected exact-run lock and metadata, advisories, notices, actual tests and independent acceptance are still required.

## 2026-12-24 — pin exact built Publisher candidate graph

- Exact CI run 51482621112, commit `38774645bd845e90482578629900778205e7a1e8`: resolver success, Windows 5/5 and Linux 7/7 candidate tests passed, both Windows EXEs built; macOS queued at review. Downloaded resolver lock, metadata and binary ZIP artifacts 17726676167, 17726586465 and 17726696185. Independently inspected ZIP CRC, both EXE SHA256 (match owner-reported hashes), exact lock bytes in both archives and metadata package set. 23 registry packages and 2 local packages; all registry checksums present, declared MSRV <=1.88. The exact generated lock has SHA256 `1ba909e17b7f7b151bcbcc2fdcda307d6e5787a279817d5a33860a280ac4194c` and Git blob `621ef89c88e4d81f04a5378ea35c3d00c894ca60`. Pin this exact artifact without dependency changes. RustSec RUSTSEC-2026-0620 specifically affects earlier curve25519-dalek AVX-512 backend; 5.1.0 and serial selection retained. This targeted advisory review is not a full graph vulnerability audit or license-notice clearance.
- Owner screenshot confirms successful D1 CREATE TABLE IF NOT EXISTS; actual schema compatibility not independently queried. Owner downloaded candidate and reported both hashes matching. No owner EXE invoked. Next read-only diagnostic: canonical existing ledger file size, block count and candidate genesis hash only; no private record output, no guessed network ID, no new genesis, enrollment or PUT. Independent history/identity, full RustSec/OSV and notices, root/native integration and physical acceptance remain blocked. No production admission, Python change, site deployment, new dependency or runtime change.
