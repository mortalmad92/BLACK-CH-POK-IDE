#!/bin/sh
set -eu
root=$(CDPATH='' cd -P "$(dirname "$0")" && pwd)
app="$root/rust/native_menu/target/release/blackchpok-menu"
workspace=${1:-"$root"}
if [ ! -x "$app" ]; then
    printf 'Native IDE missing. Build it with:\ncargo build --release --locked --manifest-path "%s/rust/native_menu/Cargo.toml"\n' "$root" >&2
    exit 1
fi
if [ ! -d "$workspace" ]; then
    printf 'Workspace folder not found: %s\n' "$workspace" >&2
    exit 1
fi
exec "$app" --native-workspace "$workspace"
