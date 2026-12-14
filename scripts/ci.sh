#!/bin/sh
# One gate for everything CI enforces. Fails on the first broken rule.
set -eu
cd "$(dirname "$0")/.."
status=0

echo "== fmt"
cargo fmt --check

echo "== test"
cargo test --all --locked

echo "== architecture"
python3 -B scripts/architecture.py

echo "== public-api"
python3 -B scripts/public_api.py --self-test
python3 -B scripts/public_api.py --check

echo "== clippy"
cargo clippy --all-targets -- \
    -D warnings \
    -D clippy::cognitive_complexity \
    -D clippy::todo \
    -D clippy::unimplemented \
    -D clippy::dbg_macro

echo "== deps"
direct=$(cargo tree -e normal --depth 1 --prefix none | tail -n +2 | grep -c . || true)
echo "direct dependencies: $direct (max 12)"
[ "$direct" -gt 12 ] && status=1

exit "$status"
