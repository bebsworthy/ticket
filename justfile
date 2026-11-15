# Ticket gate runner — the three gate commands from docs/CONVENTIONS.md,
# plus the golden-contract governance check (TCK-0009).
# Note: `-D warnings` must follow `--` (cargo 1.95 rejects it before);
# see CONVENTIONS "Discovered gotchas".

default: check

# All gates + golden governance + SPA gates, in order
check: test clippy fmt check-goldens check-spa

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

# SPA gates (TCK-0023 / GATE-2: SPA checks join the §10 gates): install,
# typecheck (tsc + svelte-check, warnings fail), unit suite, real build into the rust-embed folder
# (crates/ticket/spa/dist — committed, so `cargo build` stays node-free),
# then the bundle budget (initial JS <= 300 KB gzip). node comes from nvm
# (CONVENTIONS: not on the default PATH); installs stay inside spa/.
check-spa:
	cd spa && source "${NVM_DIR:-$HOME/.nvm}/nvm.sh" && nvm use default --silent && npm ci && npm run check && npm test && npm run build && npm run check:bundle

# The SPA alone, gates-free (TCK-0037): npm ci is lockfile-pinned, and
# vite writes STRAIGHT into crates/ticket/spa/dist (the rust-embed
# folder) — so anything that compiles the binary afterwards ships this
# exact UI in release builds (release EMBEDS dist; debug reads the disk).
spa:
	cd spa && source "${NVM_DIR:-$HOME/.nvm}/nvm.sh" && nvm use default --silent && npm ci && npm run build

# Build everything the binary ships: fresh SPA first, then both Rust
# profiles stay honest against it.
build: spa
	cargo build --all-targets

# Install/UPDATE ~/.cargo/bin/ticket from this tree. Order matters:
# `build` already refreshed dist, and the release profile embeds it — an
# install without a prior spa build would ship STALE UI bytes. --force
# guarantees the in-place replacement even at an unchanged version; if
# cargo ever feels skippish, delete the old one first: `cargo uninstall ticket`.
# The install opts INTO the embeddings feature (ADR 0002: `ticket similar`
# / `ticket index`; model self-downloads to ~/.cache/ticket/models on
# first use). Default builds and the CI feature-off leg stay feature-less
# — this flag changes only the personal install, not the shipped contract.
install: build
	cargo install --path crates/ticket --locked --force --features embeddings
	ticket --version

# Hermetic dev world (TCK-mrnc): throwaway HOME + registry under
# target/dev-world with a seeded KITE project, served on :7878. The real
# ~/.config/ticket and the dogfood project are never touched. Shell into
# the same world with `eval "$(just dev-env)"`; wipe it with `just dev-reset`.
dev port="7878":
	cargo build --bin ticket
	scripts/dev-world.sh serve target/dev-world {{port}}

# Print the exports that put a shell inside the dev world
dev-env:
	@scripts/dev-world.sh env target/dev-world

# Delete the dev world (re-seeded on the next `just dev`)
dev-reset:
	scripts/dev-world.sh reset target/dev-world

# Browser e2e (Playwright): fresh binary + SPA, then the suite. The config
# serves its own hermetic world — safe to run from the dogfood checkout.
e2e *args: spa
	cargo build --bin ticket
	cd spa && source "${NVM_DIR:-$HOME/.nvm}/nvm.sh" && nvm use default --silent && npx playwright test {{args}}

# Release-embed e2e (TCK-dfx0): fresh SPA, a --release binary that EMBEDS
# it, then smoke + journey + embedded.spec.ts with no TICKET_SPA_DIR. CI
# (`spa-release`) also moves the dist away first; locally it stays put and
# embedded.spec.ts skips only its absence assertion. Extra args replace
# the spec list (e.g. `just e2e-release embedded.spec.ts`).
e2e-release *args: spa
	cargo build --release --bin ticket
	cd spa && source "${NVM_DIR:-$HOME/.nvm}/nvm.sh" && nvm use default --silent && TICKET_E2E_BIN="{{justfile_directory()}}/target/release/ticket" TICKET_E2E_EMBEDDED=1 npx playwright test --project=desktop {{ if args == "" { "smoke.spec.ts journey.spec.ts embedded.spec.ts" } else { args } }}

# cargo-fuzz (TCK-mkp8): needs a nightly toolchain and `cargo install
# cargo-fuzz` (docs/DEVELOPMENT.md "Fuzzing"). CI builds these on every
# relevant PR and runs them weekly (.github/workflows/fuzz.yml).
# Build every fuzz target
fuzz-build:
	cd fuzz && cargo +nightly fuzz build

# libFuzzer writes new inputs only to the FIRST corpus dir: the gitignored
# corpus/, never the committed seeds/.
# Run one fuzz target for `secs` seconds (writable corpus + committed seeds)
fuzz target secs="60":
	cd fuzz && mkdir -p corpus/{{target}} && cargo +nightly fuzz run {{target}} corpus/{{target}} seeds/{{target}} -- -max_total_time={{secs}}
