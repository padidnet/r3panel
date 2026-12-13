.PHONY: check fmt clippy test budget deps

check: fmt clippy test budget
	@echo "check: ok"

fmt:
	cargo fmt --check

clippy:
	cargo clippy --all-targets -- -D warnings

test:
	cargo test --all

budget:
	./scripts/budget.sh

deps:
	./scripts/deps.sh
