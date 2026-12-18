#!/bin/sh
# Independent Linux/macOS launcher. No IDE environment or elevated privileges.
set -eu
cd -- "$(dirname -- "$0")"
ROOT=$(pwd -P)
unset PYTHONPATH PYTHONHOME
PY="$ROOT/.venv/bin/python"
MODE=${1:-}
case "$MODE" in ""|--setup|--check|--status|--wallet|--gui|--headless) ;; *) echo "Usage: sh start_light_node.sh [--setup | --check | --status | --wallet | --gui | --headless]" >&2; exit 2;; esac
[ "$#" -le 1 ] || exit 2

consent() {
    if [ "$MODE" = "--setup" ]; then return 0; fi
    printf '%s [y/N] ' "$1"
    IFS= read -r answer || return 1
    case "$answer" in y|Y|yes|YES) return 0;; *) return 1;; esac
}

if [ ! -x "$PY" ]; then
    if [ -e "$ROOT/.venv" ] || [ -L "$ROOT/.venv" ]; then
        echo "Incomplete or incompatible .venv. Rename it manually and run --setup." >&2
        exit 2
    fi
    case "$MODE" in --check|--status) echo "Run --setup first." >&2; exit 2;; esac
    if ! command -v python3 >/dev/null 2>&1 || ! python3 -I -c 'import sys; sys.exit(0 if sys.version_info >= (3,10) else 1)'; then
        echo "Supported Python 3.10+ and its venv module are required." >&2
        exit 2
    fi
    consent "Create a private environment and install the standalone dependency?" || exit 1
    python3 -I -m venv "$ROOT/.venv"
    NEED_INSTALL=1
else
    "$PY" -I -c 'import sys; sys.exit(0 if sys.version_info >= (3,10) else 1)' || exit 2
    NEED_INSTALL=0
fi
if [ "$MODE" = "--setup" ]; then
    NEED_INSTALL=1
elif [ "$NEED_INSTALL" = 0 ] && ! "$PY" -I "$ROOT/launch_light_node.py" --check >/dev/null 2>&1; then
    case "$MODE" in --check|--status) echo "Dependency check failed. Run --setup." >&2; exit 2;; esac
    consent "Install the standalone dependency?" || exit 1
    NEED_INSTALL=1
fi
if [ "$NEED_INSTALL" = 1 ]; then
    "$PY" -I -m pip --isolated --disable-pip-version-check install --only-binary=:all: --index-url https://pypi.org/simple -r "$ROOT/requirements.txt"
    "$PY" -I "$ROOT/launch_light_node.py" --check
fi
case "$MODE" in
    --setup) exit 0;;
    --check) exec "$PY" -I "$ROOT/launch_light_node.py" --check;;
    --status) exec "$PY" -I "$ROOT/launch_light_node.py" status --check-lease;;
    --gui) exec "$PY" -I "$ROOT/launch_light_node.py" gui;;
    --wallet) exec "$PY" -I "$ROOT/launch_light_node.py" wallet;;
    *) echo "BlackChpok Light Node - CPU-only local prototype. Ctrl+C to stop."
       exec "$PY" -I "$ROOT/launch_light_node.py" start;;
esac
