#!/usr/bin/env bash
# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: explicit interpreter discovery, exit propagation, no stale log dump.
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
export PYTHONUTF8=1
export PYTHONIOENCODING=utf-8

if [ -x ".venv/bin/python" ]; then
    PY_EXE=".venv/bin/python"
elif command -v python3 >/dev/null 2>&1; then
    PY_EXE="python3"
elif command -v python >/dev/null 2>&1; then
    PY_EXE="python"
else
    printf '%s\n' '[!] Python 3.11+ not found.' >&2
    exit 1
fi

if ! "$PY_EXE" -c 'import sys; sys.exit(sys.version_info < (3, 11) or sys.maxsize <= 2**32)'; then
    printf '%s\n' '[!] Python 3.11+ (64-bit) required. Run bash install.sh.' >&2
    exit 1
fi

EXIT_CODE=0
"$PY_EXE" -X utf8 main.py "$@" || EXIT_CODE=$?
if [ "$EXIT_CODE" -ne 0 ]; then
    printf '[!] BlackChpok IDE exited with code %s.\n' "$EXIT_CODE" >&2
fi
exit "$EXIT_CODE"
