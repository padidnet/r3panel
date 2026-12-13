#!/bin/sh
# Verify the repository the way CI does.
set -eu
cd "$(dirname "$0")/.."

echo "== fmt"
cargo fmt --check

echo "== clippy"
cargo clippy --all-targets -- -D warnings

echo "== test"
cargo test --all

echo "== budget"
./scripts/budget.sh
