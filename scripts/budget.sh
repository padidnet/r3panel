#!/bin/sh
# Enforce the flat-architecture budget.
#
# Rules:
#   - no source file may exceed MAX_FILE lines
#   - total core (src/) must stay under MAX_CORE
#   - tests are counted separately and never shrink the core budget
set -eu
cd "$(dirname "$0")/.."

MAX_FILE=800
MAX_CORE=6000
status=0

total=0
for f in src/*.rs; do
    [ -e "$f" ] || continue
    n=$(wc -l < "$f")
    total=$((total + n))
    if [ "$n" -gt "$MAX_FILE" ]; then
        echo "budget: $f has $n lines (max $MAX_FILE)" >&2
        status=1
    fi
    printf '%6s  %s\n' "$n" "$f"
done

printf '%6s  %s\n' "$total" "src/ total"
if [ "$total" -gt "$MAX_CORE" ]; then
    echo "budget: core is $total lines (max $MAX_CORE)" >&2
    status=1
fi

exit "$status"
