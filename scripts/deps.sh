#!/bin/sh
# Keep the dependency surface small and explicit.
set -eu
cd "$(dirname "$0")/.."

MAX_DIRECT=12

direct=$(cargo tree -e normal --depth 1 --prefix none 2>/dev/null | tail -n +2 | grep -c . || true)

echo "direct dependencies: $direct (max $MAX_DIRECT)"
cargo tree -e normal --depth 1 --prefix none

if [ "$direct" -gt "$MAX_DIRECT" ]; then
    echo "deps: too many direct dependencies" >&2
    exit 1
fi
