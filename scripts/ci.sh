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
# Count every Rust source file, including nested library modules. The per-file
# cap includes tests; the aggregate cap counts production code only (inline
# `#[cfg(test)]` blocks and `tests.rs` files are excluded). The full tree is
# reported so the test/source split stays visible.
status=0
total=0
production=0
for f in $(find src -name '*.rs' | sort); do
    n=$(wc -l < "$f")
    total=$((total + n))
    case "$f" in
        */tests.rs) prod=0 ;;
        *) prod=$(awk '/^#\[cfg\(test\)\]/{exit} { count++ } END { print count + 0 }' "$f") ;;
    esac
    production=$((production + prod))
    [ "$n" -gt 800 ] && { echo "budget: $f has $n lines (max 800)" >&2; status=1; }
    printf '%6s  %s\n' "$n" "$f"
done
printf '%6s  src/ total (report only)\n' "$total"
printf '%6s  src/ production (max 6500)\n' "$production"
[ "$production" -gt 6500 ] && status=1

echo "== deps"
direct=$(cargo tree -e normal --depth 1 --prefix none | tail -n +2 | grep -c . || true)
echo "direct dependencies: $direct (max 12)"
[ "$direct" -gt 12 ] && status=1

exit "$status"
