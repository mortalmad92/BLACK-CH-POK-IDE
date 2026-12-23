# Development handoff

## 2026-12-24 — native historical continuity

- Base: `55c80089a59ed6fa74c78b71fbfa2c2f970c9e40` (STABLE). Current candidate: require the independent native ledger anchor in the complete historical projection; see the final appended entry in [reference evidence](BLACKCHPOK_REFERENCE_EVIDENCE.jsonl) for source identities and tests. Existing Python reference untouched; no dependency or site changes.
- Verification: independent synthetic archive SHA-256 and block hash matched; two Rust tests added, not run. Local Rust toolchain unavailable; exact-candidate CI, native store concurrency/physical verification and role/Guardian checks pending. No readiness or acceptance credit.
- Canonical scope: [project status](PROJECT_STATUS.md), [website policy](PUBLIC_WEBSITE_MAINTENANCE.md), [owner idea OI-007](OWNER_IDEAS.md). The optional Web-node remains a design proposal. No production deployment, real payments, new genesis or key enrollment.
- Next: review exact CI and dependency admission, close native process-lock/receipt parity, then independently scoped publication key custody and durable publisher sequence/reconciliation before HTTPS or archival service activation. Do not request ordinary owner-PC update until pre-PC gates pass.
