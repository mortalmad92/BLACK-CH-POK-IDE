#!/bin/sh
set -eu
cd -- "$(dirname -- "$0")"
# No unattended sudo or modification of the OS package manager.
if ! command -v python3 >/dev/null 2>&1; then
    echo "Install Python 3.10+ with venv (and Tk for optional GUI) using your OS package manager." >&2
    exit 2
fi
sh ./start_light_node.sh --setup
echo "Installed. Use sh start_gui.sh or sh start_headless.sh."
