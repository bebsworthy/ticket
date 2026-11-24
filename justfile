# Ticket gate runner — the three gate commands from docs/CONVENTIONS.md,
# plus the golden-contract governance check (TCK-0009).
# Note: `-D warnings` must follow `--` (cargo 1.95 rejects it before);
# see CONVENTIONS "Discovered gotchas".

default: check

# All gates + golden governance + SPA gates. SPA first: it builds the
# gitignored dist, so the Rust suite sees a real build (TCK-n1kg).
check: check-spa test clippy fmt check-goldens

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
# (crates/ticket/spa/dist — a gitignored build artifact; pure-cargo builds
# serve a placeholder without it), then the bundle budget (initial JS <= 300 KB gzip). node comes from nvm
# (CONVENTIONS: not on the default PATH); installs stay inside spa/.
check-spa:
	cd spa && source "${NVM_DIR:-$HOME/.nvm}/nvm.sh" && nvm use default --silent && npm ci && npm run check && npm test && npm run build && npm run check:bundle

# The SPA alone, gates-free (TCK-0037): npm ci is lockfile-pinned, and
# vite writes STRAIGHT into crates/ticket/spa/dist (the rust-embed
# folder) — so anything that compiles the binary afterwards ships this
# exact UI in release builds (release EMBEDS dist; debug reads the disk).
spa:
	cd spa && source "${NVM_DIR:-$HOME/.nvm}/nvm.sh" && nvm use default --silent && npm ci && npm run build

# Redraw the committed raster icons from their SVG sources (docs/build.md;
# macOS, needs Playwright's chromium)
icons:
	cd spa && source "${NVM_DIR:-$HOME/.nvm}/nvm.sh" && nvm use default --silent && node scripts/render-icons.mjs

# `just spa` only when the dist was never built (a fresh clone) — keeps
# `just dev` restarts fast.
spa-ensure:
	@test -f crates/ticket/spa/dist/index.html || just spa

# Build everything the binary ships: fresh SPA first, then both Rust
# profiles stay honest against it.
build: spa
	cargo build --all-targets

# Install/UPDATE ~/.cargo/bin/ticket from this tree. Order matters:
# `build` already refreshed dist, and the release profile embeds it;
# TICKET_REQUIRE_SPA=1 makes build.rs refuse a missing or placeholder
# dist instead of installing a UI-less binary. --force
# guarantees the in-place replacement even at an unchanged version; if
# cargo ever feels skippish, delete the old one first: `cargo uninstall ticket`.
# The install opts INTO the embeddings feature (ADR 0002: `ticket similar`
# / `ticket index`; model self-downloads to ~/.cache/ticket/models on
# first use). Default builds and the CI feature-off leg stay feature-less
# — this flag changes only the personal install, not the shipped contract.
install: build
	TICKET_REQUIRE_SPA=1 cargo install --path crates/ticket --locked --force --features embeddings
	ticket --version

# Hermetic dev world (TCK-mrnc): throwaway HOME + registry under
# target/dev-world with a seeded KITE project, served on :7878. The real
# ~/.config/ticket and the dogfood project are never touched. Shell into
# the same world with `eval "$(just dev-env)"`; wipe it with `just dev-reset`.
dev port="7878": spa-ensure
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
# embedded.spec.ts skips only its absence assertion. TICKET_REQUIRE_SPA=1:
# the build refuses to embed the placeholder. Extra args replace
# the spec list (e.g. `just e2e-release embedded.spec.ts`).
e2e-release *args: spa
	TICKET_REQUIRE_SPA=1 cargo build --release --bin ticket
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

# macOS menubar app (TCK-s5yr, docs/build.md): a SwiftPM package in macos/,
# apart from `check` and `cargo build`. Needs only the Command Line Tools.
# Its tests; `just menubar-test integration` drives a real launchd agent
# under a throwaway label (about a minute)
menubar-test *args:
	@scripts/menubar.sh test {{args}}

# Build macos/build/Ticket.app, ad-hoc signed
menubar:
	@scripts/menubar.sh build

# Build and install to ~/Applications; a running copy is replaced, the server left alone
install-menubar:
	@scripts/menubar.sh install

# Remove the app and its launchd agent (stops the server it runs); logs stay
uninstall-menubar:
	@scripts/menubar.sh uninstall

# Claude Code mod (mods/ticket-links, its README), apart from `check`: needs a
# recent `claude`; `CLAUDE=<path>` picks another binary
mod-check:
	"${CLAUDE:-claude}" plugin validate mods/ticket-links
	"${CLAUDE:-claude}" plugin test mods/ticket-links
