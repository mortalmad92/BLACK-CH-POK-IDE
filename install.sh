#!/usr/bin/env bash
# Linux/macOS source installer. No sudo or system package changes.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
if [ -x ".venv/bin/python" ]; then
    exec .venv/bin/python tools/install_ide.py "$@"
fi
for candidate in python3 python; do
    if command -v "$candidate" >/dev/null 2>&1 &&
       "$candidate" -c 'import sys; sys.exit(sys.version_info < (3, 11) or sys.maxsize <= 2**32)' >/dev/null 2>&1; then
        exec "$candidate" tools/install_ide.py "$@"
    fi
done
printf '%s\n' '[!] Python 3.11+ (64-bit) with Tcl/Tk and venv is required.' >&2
exit 1
