# BlackChpok Chain Admission — isolated signed review

State: TESTED for the original fixture-based admission; guarded ingress extension pending CI. The std-only module owns a private in-memory ledger and immutable network-scoped actor-to-public-key pins. A caller supplies a trusted verifier conforming to pure ML-DSA-65 (empty context); there is no default implementation or production service. The test-only fixture oracle is NOT cryptography. No externally reachable admission is authorized. Production provider, key identity derivation/provisioning/rotation, canonical consensus envelope, durability, expiry, resource admission and finality still require acceptance.

Review envelope: literal domain `BLACKCHPOK:CHAIN:ML-DSA-65:SIGNED-REVIEW:v1\0`, two-byte big-endian unsigned review body length, existing canonical review bytes, then exactly 3309 signature bytes. Signature message is the complete prefix including length and body; public key is independently provisioned (1952 raw bytes), never supplied by the packet. Reject oversized/truncated/trailing data, unknown actor, wrong network, nonce mismatch, invalid signature or backend failure before mutating ledger. Core economic checks still apply after verification. Pins reject duplicate identities/shared keys and zero values. Nonzero shape is not cryptographic key validation; actual verifier must validate. No key or real funds generated. No fallback to legacy Ed25519. No unapproved dependency introduced.

References: NIST FIPS 204 https://csrc.nist.gov/pubs/fips/204/final ; AWS-LC Rust signature documentation https://docs.rs/aws-lc-rs/latest/aws_lc_rs/signature/index.html ; upstream advisories https://github.com/aws/aws-lc-rs/security/advisories . AWS-LC is a candidate only; upstream advisories include unrelated cipher/PKCS7 issues, so exact version/transitive graph, vulnerability and licensing review, interoperability vectors, target support and explicit dependency approval are required. Do not infer FIPS module certification from algorithm support. Historical STABLE transfer_review.py and review_wire.py and Rust public feed verified in preceding slices; reuse scope, independent authority and bounds, not legacy keys or algorithms. No private code imported.

Eight authored Rust tests cover fixture success/replay, payload/signature tampering, wrong network/actor, unavailable verifier, native mint lock, all truncations/trailing bytes, outer domain/length, bad pins. Not yet run. 24 prior tests passed on Windows/Linux in debug/release at exact commit a0e4570abe64991cdb57b7506d0a7375a085892e, CI https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51640006053. Lockfile recovered verbatim from successful Cargo log, now used without regeneration. Next: inspect 32-test CI, approve and integrate vetted provider with real known-answer, tampering and failure tests. Until then no claim of actual signature security.

## Prior evidence and guarded ingress

Exact prior commit 10e87cbab6be3867ce0ebc490229caf14bf13480: [CI run 51640929750](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51640929750), Windows job 159623152944 and Linux job 159623153302, all 32 passed in each debug/release run (128 executions, no failed or ignored tests). This covers the existing fixture admission, not real ML-DSA or the newly added guard.
The new guarded adapter is documented in [Adaptive Shield](blackchpok_adaptive_shield.md). It does not implement a real crypto provider.

## Independent cryptographic oracle

Exact commit 017bc1b8b0b6a1fca5b0cd4a53a3ae061b9d9071: [CI run 51643893331](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51643893331), Ubuntu job 159633009800 and Windows job 159633010249. 39 passed, 0 failed, 0 ignored in each of four debug/release runs, including the 100,000 unknown-session loop and guarded admission recovery. 156 executions, 39 unique tests. Not a live network flood or real Rust PQ verification.
Actual synthetic ML-DSA-65 message verified using local OpenSSL, 15/15 checks. [Provider evaluation](blackchpok_mldsa_oracle.md) records the exact bytes, limitations and pending explicit provider exception. New byte compatibility test not yet executed in Rust.

## Shared provider adapter

Owner-approved [BlackChpok Crypto](blackchpok_crypto.md) now implements the review verifier trait as an isolated optional adapter. Upstream opaque rejection fails closed as RejectedOrUnavailable; no false peer-fault classification. Actual real-provider tests pending CI. Existing 40 Chain tests passed prior Windows/Linux runs; no live admission.
