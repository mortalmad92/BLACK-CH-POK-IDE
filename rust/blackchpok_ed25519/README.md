# Native Ed25519 verification and scoped Publisher signing candidate — not admitted

A single local Rust crypto provider for the existing CHPOK signature adapter.
No custom cryptographic arithmetic, generic signing service, network or
production authority. The Windows-only Publisher enrollment/signing candidate
uses a separately scoped native seed and existing typed payload. The root IDE, menu and bridge dependency
graphs are unchanged; the candidate is a separate one-way consumer.

Proposed security exception: exact ed25519-dalek 3.0.0 and curve25519-dalek
5.1.0 (BSD-3-Clause upstream; exact artifact and transitive notices pending).
The latter is the patched release identified by RustSec/OSV RUSTSEC-2026-0620
(2026-11-29). CI additionally selects the serial backend for the candidate.
Default features disabled; upstream `zeroize` explicitly enabled for signing.
Strict verification plus canonical encoding and
prime-order subgroup checks intentionally reject ambiguous/weak keys and
signatures; this is a conservative candidate, not a claim of full historical
compatibility. The previous Python validator remains read-only reference.

The dedicated read-only CI workflow resolves a candidate lock once with
Rust 1.88.0 (candidate MSRV 1.88, resolver 3) and uploads that lock and a separate resolved metadata artifact, then tests its exact graph on Windows,
Linux and macOS using locked offline execution after fetch. The lock is NOT
yet checked in or admitted: local Cargo is unavailable, and resolution,
all transitive versions/checksums/licenses, current RustSec/OSV audit and
review remain mandatory. Once a reviewed lock is committed, the workflow
uses it without regenerating it. No automatic dependency admission.

Tests: RFC 8032 TEST 1, mutated message/signature, zero and identity keys,
weak R, noncanonical point and scalar, and an independently generated
synthetic signed legacy archive (reward and transfer), including rehashed
forgery rejection and private canary exclusion. Both synthetic signatures
were verified independently with Python cryptography, not with this Rust
provider yet. No real ledger or keys used.

Sources:
- https://docs.rs/crate/ed25519-dalek/3.0.0
- https://docs.rs/crate/curve25519-dalek/latest
- https://docs.rs/ed25519-dalek/3.0.0/ed25519_dalek/struct.VerifyingKey.html
- https://rustsec.org/advisories/RUSTSEC-2026-0620
- https://osv.dev/vulnerability/RUSTSEC-2026-0620
- https://www.rfc-editor.org/rfc/rfc8032#section-7.1
- Python swarm_mesh.py verify_ed25519_signature and ledger_migration.py
  verify_review_receipt; shared Rust blackchpok_public_feed.rs.

The signed-archive adapter returns the existing unsigned offline candidate.
Actual PoI economics, governance state, native independently pinned review
receipt, public-field approval, separate publication signing key, durable
sequence, transport, cross-repository acceptance and owner deployment
approval remain open. No public website or real transfer change.

2026-12-24: Added exact-byte Publisher signing and explicit offline enrollment wrappers. Native CSPRNG supplies the 32-byte seed; separate WinVault seed and public pin, existing trusted private directory and cooperating lock required. No real enrollment or secret export; partial enrollment blocks, not atomic CAS. RFC 8032 TEST 2 independently reproduced using Python cryptography; Rust tests and native custody tests pending. Updated feature graph requires lock review. No transport or production admission.

2026-12-24 CI diagnosis: run [51460880442](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51460880442) resolved a candidate lock but all three vector jobs failed before tests: transitive sha2 0.11.3 requires rustc 1.88. The isolated candidate now uses Rust 1.88.0 consistently and Cargo resolver 3; direct cryptographic versions, serial backend, strict checks, locked offline matrix and root MSRV remain unchanged. No downgrade or --ignore-rust-version. The new lock and metadata must be reviewed from the exact corrected CI run; earlier failed lock is not accepted. Official sources: https://docs.rs/crate/sha2/0.11.3/source/Cargo.toml and https://doc.rust-lang.org/cargo/reference/resolver.html . New CI pending; no production dependency admission.

Offline native acceptance binary: `blackchpok_publisher_check --check-local NETWORK_ID GENESIS_HASH`. Only independently verified public hex inputs are accepted. The Windows candidate reuses the existing pinned local historical review and actual strict verifier and returns redacted status/counts only, with publication and activation authorization always false. It never sends, signs, enrolls or requests a secret; no alternate file selection. Existing checkpoint marker may be created. Other platforms return unsupported. This is not a production host or an admitted dependency. Build and physical acceptance are pending; do not run against owner data until pre-PC gates pass.

Explicit isolated setup/send candidate binary: `blackchpok_publisher --setup NETWORK_ID GENESIS_HASH --confirm-enrollment` verifies the exact native signed historical review first, then creates only the fixed private child directory and invokes existing enrollment, or checks matching retained seed/pin/bundle. Returns only public Base64 key and network ID. `blackchpok_publisher --sync-once NETWORK_ID GENESIS_HASH --confirm-publication` runs the existing one-shot native Publisher cycle; a scoped token is supplied exclusively in `BLACKCHPOK_PUBLISH_TOKEN` process environment. No arbitrary URL, token argv, retry loop, reset or secret export. Missing token still allows pending GET. Both modes are Windows-only; no production linkage, provider admission, actual invocation or live authorization. Independently trusted network/genesis, provider/CI/physical gates and owner consent are mandatory before use. Existing read-only checker remains unchanged.

Windows binary handoff (2026-12-24): after the existing Windows vector tests succeed, the same CI job builds both candidate executables with the exact resolved lock, serial backend, pinned Rust 1.88.0 and offline release build. The `blackchpok-publisher-windows-candidate` workflow artifact contains only the two EXEs, exact Cargo.lock, SHA256SUMS.txt and BUILD.txt with commit/run/attempt provenance. This does not grant production admission, certify Authenticode or prove actual owner-history/physical Windows acceptance; all existing OS tests and audit gates remain. No new job, dependency, credentials or deployment. Candidate artifact is not created until the Windows test/build steps succeed. Do not run against owner data until independent gates pass.
