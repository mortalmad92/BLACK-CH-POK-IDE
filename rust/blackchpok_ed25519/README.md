# Native Ed25519 verification candidate — not admitted

A single local Rust verifier for the existing CHPOK signature adapter.
No custom cryptographic arithmetic, secrets, signing keys, signing service,
network or production authority. The root IDE, menu and bridge dependency
graphs are unchanged; the candidate is a separate one-way consumer.

Proposed security exception: exact ed25519-dalek 3.0.0 and curve25519-dalek
5.1.0 (BSD-3-Clause upstream; exact artifact and transitive notices pending).
The latter is the patched release identified by RustSec/OSV RUSTSEC-2026-0620
(2026-11-29). CI additionally selects the serial backend for the candidate.
Default features disabled. Strict verification plus canonical encoding and
prime-order subgroup checks intentionally reject ambiguous/weak keys and
signatures; this is a conservative candidate, not a claim of full historical
compatibility. The previous Python validator remains read-only reference.

The dedicated read-only CI workflow resolves a candidate lock once with
Rust 1.85.1 and uploads that lock, then tests its exact graph on Windows,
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
