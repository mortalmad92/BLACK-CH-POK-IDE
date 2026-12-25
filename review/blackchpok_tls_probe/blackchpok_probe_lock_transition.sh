#!/usr/bin/env bash
# First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
# BLACKCHPOK_AI: MODULE=BLACKCHPOK-TLS-PROBE-LOCK-TRANSITION; STATE=IMPLEMENTED_UNVERIFIED
# PURPOSE: enforce the retained Cargo-generated graph after the completed transition.
# INVARIANT: no resolution fallback or changes to the committed lock.
# BOUNDARY: isolated CI only, no product manifest or lock mutation.
# HANDOFF: docs/blackchpok_handoff.md
set -euo pipefail
toolchain="$1"
test -f Cargo.lock
test "$(grep -c '^\[\[package\]\]' Cargo.lock)" -eq 36
grep -qx 'name = "blackchpok-crypto"' Cargo.lock
grep -qx 'name = "blackchpok-chain-core"' Cargo.lock
cargo "$toolchain" metadata --locked --format-version 1
git diff --exit-code -- Cargo.lock
