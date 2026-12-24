# BlackChpok Chain Codec — unsigned review format v1

State: TESTED (standalone CI, evidence below). The new std-only codec serializes and parses the existing in-memory execution request. Not a signed transaction, network protocol, final public asset/address identity, or approval of issuance. No external service consumes it. A future authenticated envelope must use a separate versioned domain and bind identity, network and all signed fields using an approved vetted provider. Do not use this review domain to sign production transactions.

## Canonical layout

All fields in order, no padding, extensions or trailing bytes. Integers unsigned, fixed-width big-endian. Domain is 37 literal bytes `BLACKCHPOK:CHAIN:EXECUTION:REVIEW:v1\0` (terminal NUL); network 32, actor 32, nonce 8, operation tag 1. Asset encoding: 0 native, or 1 followed by creator 32 and creation nonce 8. Operation payload:
- 1 create: symbol length u8, 2–12 ASCII uppercase/digit symbol bytes with initial uppercase letter and CHPOK reserved, decimals u8, initial u128, supply policy tag 0 fixed or 1 capped followed by maximum u128.
- 2 transfer / 3 mint: asset, recipient 32, amount u128.
- 4 burn: asset, amount u128.

Maximum encoded length 199 bytes for transfer/mint of issued asset. Decoder bounds total input before parsing, checks every read and rejects unknown tags/domain, invalid symbols, trailing bytes, and truncation. No arbitrary input-size allocation. Encoder reuses core symbol validator. Syntax is distinct from ledger authorization and economic validity: nonzero actor, network match, exact nonce, numeric range, issuer authority, balance and native lock remain ledger checks. In-memory unsigned API remains explicitly trusted-only. Unknown versions fail closed. No cryptographic implementation added.

## Evidence and tests

Nine authored Rust tests: independent fixed byte vectors (generated using JavaScript integer big-endian arithmetic: capped create 149 bytes, native burn 127, issued transfer 199), eight variant round trips, every truncated prefix, trailing/oversized input, malformed domain/tags, symbols, field binding, rejection of decoded native mint by ledger, and canonical round trip of accepted single-byte mutations. These tests have not been executed. Rust/Cargo not available in the current container; GitHub DNS unavailable there. Three independent JavaScript golden encodings computed; no claim that Rust results match until actual execution. Run `cargo test --manifest-path chain/Cargo.toml --offline`. Existing 15 tests preserved, 24 total authored. No dependencies added.

Historical source reference: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8. Read light_node/blackchpok_light/transfer_review.py (1–65, domain/scope/field binding, legacy Ed25519), review_wire.py (1–70, bounded framing and canonical JSON), light_node/tests/test_review_wire.py (canonical rejection and frame bounds), rust/blackchpok_public_feed.rs (375–412, historical signature preimage and distinction between attestation and authorization). Preserve exact schema, bounded lengths, canonicality and explicit scope; do not carry over old JSON format, legacy signatures, keys, address format or fee/expiry policy. No private REVIEW code imported.

Next: compile and run all actual Rust tests; evaluate approved vetted PQ provider, establish canonical authenticated envelope and account/key binding with explicit network and consensus context before any external admission. No real genesis, issuance, networking or production action.

## Verified CI evidence — 2026-12-24

Exact commit a0e4570abe64991cdb57b7506d0a7375a085892e, [run 51640006053](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51640006053), Windows job 159620066470 and Linux job 159620066883. Actual Rust 1.88.0/Cargo 1.88.0 logs show 24 passed, 0 failed, 0 ignored in each debug/release run (96 executions of 24 unique tests). All-target check and dependency tree succeeded; no dependencies in standalone Chain. This establishes TESTED for unchanged accounting/codec behavior, not production acceptance. New admission tests are separate and pending.
