# Ticket gate runner — the three gate commands from docs/plan/CONVENTIONS.md.
# Note: `-D warnings` must follow `--` (cargo 1.95 rejects it before);
# see CONVENTIONS "Discovered gotchas".

default: check

# All three gates, in order
check: test clippy fmt

# Unit + integration tests
test:
	cargo test

# Lint every target; warnings are errors
clippy:
	cargo clippy --all-targets -- -D warnings

# Formatting check
fmt:
	cargo fmt --check
