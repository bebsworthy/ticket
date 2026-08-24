# Ticket gate runner — the three gate commands from docs/plan/CONVENTIONS.md,
# plus the golden-contract governance check (TCK-0009).
# Note: `-D warnings` must follow `--` (cargo 1.95 rejects it before);
# see CONVENTIONS "Discovered gotchas".

default: check

# All three gates + golden governance, in order
check: test clippy fmt check-goldens

# Unit + integration tests
test:
	cargo test

# Lint every target; warnings are errors
clippy:
	cargo clippy --all-targets -- -D warnings

# Formatting check
fmt:
	cargo fmt --check

# Golden files changed => MD_FMT_VERSION must change on the same diff
check-goldens:
	scripts/check-goldens.sh
