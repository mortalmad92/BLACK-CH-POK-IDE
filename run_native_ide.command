#!/bin/sh
set -eu
exec /bin/sh "$(dirname "$0")/run_native_ide.sh" "$@"
