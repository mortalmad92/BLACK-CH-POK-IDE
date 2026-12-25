#!/usr/bin/env bash
# First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
# BLACKCHPOK_AI: MODULE=BLACKCHPOK-TLS-PROBE-LOCK-TRANSITION; STATE=IMPLEMENTED_UNVERIFIED
# PURPOSE: one-time Cargo-generated addition of two local test dependencies.
# INVARIANT: every third-party lock record remains byte-identical.
# BOUNDARY: isolated CI only, no product manifest or lock mutation.
# HANDOFF: docs/blackchpok_handoff.md
set -euo pipefail
toolchain="$1"
if grep -qx 'name = "blackchpok-crypto"' Cargo.lock; then
    cargo "$toolchain" metadata --locked --format-version 1
    git diff --exit-code -- Cargo.lock
    exit 0
fi
test "$(git hash-object Cargo.lock)" = "d1a64ee2c5c07d749e28b51a767d0f796e286dab"
scratch="$(mktemp -d)"
trap 'rm -f "$scratch/before" "$scratch/after" "$scratch/metadata"; rmdir "$scratch"' EXIT
blackchpok_external_records() {
    tr -d '\r' < Cargo.lock | awk 'BEGIN { RS=""; ORS="\n\n" } /\[\[package\]\]/ { if ($0 !~ /name = "blackchpok-(tls-probe|crypto|chain-core)"\n/ || $0 ~ /\nsource = /) print }'
}
blackchpok_external_records > "$scratch/before"
# Cargo alone writes the new lock. Existing registry versions are retained,
# or the transition fails; never accept newly resolved third-party records.
cargo "$toolchain" metadata --format-version 1 > "$scratch/metadata"
blackchpok_external_records > "$scratch/after"
cmp "$scratch/before" "$scratch/after"
test "$(grep -c '^\[\[package\]\]' Cargo.lock)" -eq 36
grep -qx 'name = "blackchpok-crypto"' Cargo.lock
grep -qx 'name = "blackchpok-chain-core"' Cargo.lock
cat "$scratch/metadata"
cat Cargo.lock
git diff -- Cargo.lock
cargo "$toolchain" metadata --locked --format-version 1 > /dev/null
