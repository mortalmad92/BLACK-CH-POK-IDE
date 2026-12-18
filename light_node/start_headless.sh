#!/bin/sh
set -eu
exec sh "$(dirname -- "$0")/start_light_node.sh" --headless
