# BlackChpok Chain Core — first accounting slice

State: TESTED (standalone CI, evidence below). A standalone std-only Rust library in chain/, separate from the IDE dependency graph. No executable, runtime service, cryptography, wire decoder, genesis, persistence, consensus, network or wallet integration. No real issuance. Do not connect the unsigned execution API to external input. An eventual authenticated admission layer must verify the exact canonical signed fields, network, identity, policy, and applicable consensus context before invoking it.

Implemented deterministic bounded multi-asset accounting with checked u128 arithmetic and explicit caller-supplied precision and local evaluation limits. Native maximum whole tokens = 777,000,000. Native issuance AND burn are locked; native starts empty. Precision is an input for isolated evaluation, not a selected production parameter. Internal issued asset key is a typed (creator, creation nonce) pair scoped to the ledger; not a final public ID, address or hash. Canonical digest-based public identity follows a vetted provider. No fees or reward policy yet. Child fixed/capped supply uses conservative lifetime accounting; burns do not reopen mint capacity. Duplicate child tickers are deliberately not identities; CHPOK reserved, uppercase ASCII symbols 2–12 bytes. These child policy and symbol constraints are implementation candidates subject to protocol acceptance. No native or real economic authorization.

Operations validate network scope, actor shape, exact next nonce, issuer permission, amounts, available balances, asset and resource limits before committing. Stage at most two balance entries and one asset record, no whole-state clone in normal execution. Remove zero entries, preserve nonce records, bound cardinalities independently. Explicit full conservation audit is available for eventual replay/checkpoint use. Rust allocation failure/process loss is outside Result atomicity. No claim of crash safety or authenticated requests. A rejected request does not consume nonce; stale nonces rejected, not idempotent transaction receipts. No public production use until verified crypto and consensus boundaries exist.

## Verification

Authored 15 Rust tests covering cap/precision, invalid configuration, native lock, cap arithmetic after burn, fixed/capped child lifecycle, authorization, independent identities, symbol validation, replay/wrong network, atomic rejects, capacity, overflow/nonce exhaustion, deterministic 10,000-operation replay with conservation, and corrupted-state audit. Not executed: no rustc/cargo installed in current container, DNS to GitHub/toolchain distribution unavailable. No fabricated lockfile or CI pass. Use cargo test --manifest-path chain/Cargo.toml --offline; cargo check --manifest-path Cargo.toml for the independent existing IDE shell (requires resolved eframe dependencies). No new third-party dependency. Generate and review actual lockfiles with the first verified Cargo run. No CI workflow installed in this slice.

Historical reference: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8: transfer_ledger_review.py SQL uniqueness, transaction and conservation (42–75, 291–315); tests/test_transfer_review.py replay/restart/tamper/concurrent conflict (49–89); consensus_rehearsal.py (67–110); rust/blackchpok_public_feed.rs (10–12, 82–120, 1439–1469) checked accounting but incompatible legacy 21m supply, fee/treasury, addresses and projection semantics. Reuse invariants, not old state, identities or economic rules. REVIEW archive generally contains migration drafts; separately reviewed PQ candidate is not adopted automatically. No private code imported.

Next: compile and run actual tests; evaluate canonical bounded encoding and an approved vetted PQ provider; enforce authenticated admission before adding any service, genesis or native mint. Then durable journal/checkpoints and consensus. Keep IDE independent.

## Codec integration

The [BlackChpok Chain Codec](blackchpok_chain_codec.md) supplies bounded canonical review bytes for these request types. It performs syntax validation only and does not authenticate or invoke the ledger. Nine additional tests authored, all 24 Rust tests remain pending execution.

## Automated verification gate

The RUST-only standalone Chain workflow runs standard Windows/Linux checks and tests in debug and release with Rust 1.88.0 and an offline generated lockfile. It does not build the IDE, publish artifacts, approve crypto or start a network. See `.github/workflows/blackchpok_chain_verification.yml`. A workflow definition is not a passing run.

## Verified CI evidence — 2026-12-24

Exact commit a0e4570abe64991cdb57b7506d0a7375a085892e, [run 51640006053](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51640006053), Windows job 159620066470 and Linux job 159620066883. Actual Rust 1.88.0/Cargo 1.88.0 logs show 24 passed, 0 failed, 0 ignored in each debug/release run (96 executions of 24 unique tests). All-target check and dependency tree succeeded; no dependencies in standalone Chain. This establishes TESTED for unchanged accounting/codec behavior, not production acceptance. New admission tests are separate and pending.
