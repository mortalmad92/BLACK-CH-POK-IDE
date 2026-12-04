#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
export PYTHONUTF8=1
export PYTHONIOENCODING=utf-8

if [ -x ".venv/bin/python" ]; then
    PY_EXE=".venv/bin/python"
elif command -v python3 >/dev/null 2>&1; then
    PY_EXE="python3"
else
    PY_EXE="python"
fi

set +e
"$PY_EXE" -X utf8 main.py "$@"
EXIT_CODE=$?
set -e

if [ $EXIT_CODE -ne 0 ]; then
    echo ""
    echo "[!] BlackChpok IDE exited with code $EXIT_CODE."
    if [ -f "diagnostic_report.log" ]; then
        cat "diagnostic_report.log"
    fi
    exit $EXIT_CODE
fi
