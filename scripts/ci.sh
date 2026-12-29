#!/bin/sh
# One gate for everything CI enforces. Fails on the first broken rule.
set -eu
cd "$(dirname "$0")/.."
status=0

echo "== shell syntax"
for script in scripts/install.sh scripts/uninstall.sh scripts/update.sh scripts/ci.sh scripts/integration.sh scripts/load-test.sh scripts/harden-host.sh scripts/import-cpanel.sh scripts/php-manage.sh; do
    sh -n "$script"
done

echo "== fmt"
cargo fmt --check

echo "== test"
cargo test --all --locked

echo "== fuzz check"
cargo check --manifest-path fuzz/Cargo.toml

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
