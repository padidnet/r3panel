#!/bin/sh
# One gate for everything CI enforces. Fails on the first broken rule.
set -eu
cd "$(dirname "$0")/.."

echo "== fmt"
cargo fmt --check

echo "== clippy"
cargo clippy --all-targets -- -D warnings

echo "== test"
cargo test --all --locked

# The control-API milestone adds auth, HTTP, accounts and their tests. The
# per-file cap stays at 800; the whole tree is allowed a little more room.
echo "== budget"
status=0
total=0
for f in src/*.rs src/bin/*.rs src/bin/*/*.rs; do
    [ -e "$f" ] || continue
    n=$(wc -l < "$f")
    total=$((total + n))
    [ "$n" -gt 800 ] && { echo "budget: $f has $n lines (max 800)" >&2; status=1; }
    printf '%6s  %s\n' "$n" "$f"
done
printf '%6s  src/ total (max 7500)\n' "$total"
[ "$total" -gt 7500 ] && status=1

echo "== deps"
direct=$(cargo tree -e normal --depth 1 --prefix none | tail -n +2 | grep -c . || true)
echo "direct dependencies: $direct (max 12)"
[ "$direct" -gt 12 ] && status=1

exit "$status"
