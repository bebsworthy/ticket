#!/usr/bin/env bash
# Hermetic dev world (TCK-mrnc): a throwaway HOME + registry + models dir
# with one seeded project, KITE, for poking at `ticket serve` / the CLI /
# the SPA without ever touching the real ~/.config/ticket, ~/.cache/ticket
# or the repo-root dogfood project. Also the fixture Playwright's shared
# server serves (spa/playwright.config.ts calls `seed`).
#
#   scripts/dev-world.sh env   [DIR]         print the exports (eval them;
#                                            `ticket` then runs this build)
#   scripts/dev-world.sh seed  [DIR]         create + seed once (idempotent)
#   scripts/dev-world.sh serve [DIR] [PORT]  seed, then serve KITE (:7878)
#   scripts/dev-world.sh reset [DIR]         delete the world
#
# DIR defaults to target/dev-world (gitignored). TICKET_BIN overrides the
# binary (default: target/debug/ticket).
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
cmd="${1:-serve}"
world="${2:-$repo/target/dev-world}"
mkdir -p "$world"
world="$(cd "$world" && pwd)"
bin="${TICKET_BIN:-$repo/target/debug/ticket}"
project="$world/kite"

exports() {
  # The binary never reads these, but the toolchain derives them from HOME:
  # pin the REAL rustup/cargo/nvm/Playwright/npm dirs before HOME moves, or
  # cargo, `just spa` and `just e2e` break in the dev shell (TCK-7eqw).
  local real_home="$HOME" pw_default v
  if [ "$HOME" = "$world/home" ]; then
    # Re-eval inside the dev shell: HOME is already the world's, so deriving
    # defaults from it would pin <world>/home/.rustup. Keep what is set.
    for v in RUSTUP_HOME CARGO_HOME NVM_DIR PLAYWRIGHT_BROWSERS_PATH npm_config_cache; do
      if [ -n "${!v:-}" ]; then printf 'export %s=%q\n' "$v" "${!v}"; fi
    done
  else
    case "$(uname -s)" in
      Darwin) pw_default="$real_home/Library/Caches/ms-playwright" ;;
      *) pw_default="${XDG_CACHE_HOME:-$real_home/.cache}/ms-playwright" ;;
    esac
    printf 'export RUSTUP_HOME=%q\n' "${RUSTUP_HOME:-$real_home/.rustup}"
    printf 'export CARGO_HOME=%q\n' "${CARGO_HOME:-$real_home/.cargo}"
    printf 'export NVM_DIR=%q\n' "${NVM_DIR:-$real_home/.nvm}"
    printf 'export PLAYWRIGHT_BROWSERS_PATH=%q\n' "${PLAYWRIGHT_BROWSERS_PATH:-$pw_default}"
    printf 'export npm_config_cache=%q\n' "${npm_config_cache:-$real_home/.npm}"
  fi
  printf 'export HOME=%q\n' "$world/home"
  printf 'export TICKET_REGISTRY=%q\n' "$world/registry"
  printf 'export TICKET_EMBED_MODELS_DIR=%q\n' "$world/models"
  printf 'export PATH=%q:"$PATH"\n' "$(dirname "$bin")"  # `ticket` = this build
  printf 'unset TICKET_PROJECT TICKET_WORKTREE\n'
  # Set but empty: no agent detection, the same world whoever runs it.
  printf 'export TICKET_AGENT=\n'
  printf 'cd %q\n' "$project"
}

hermetic() {
  # Exported BEFORE the first binary call: the cwd walk-up and the
  # registry would otherwise resolve the real config / dogfood project.
  export HOME="$world/home" TICKET_REGISTRY="$world/registry" TICKET_EMBED_MODELS_DIR="$world/models"
  unset TICKET_PROJECT TICKET_WORKTREE
  export TICKET_AGENT=  # no agent detection
  mkdir -p "$HOME"
}

# Seed calls drop the CLI's advice (`hint:`/`note:` lines, the todo without a
# spec); errors still show.
t() { (cd "$project" && "$bin" "$@" 2> >(grep -Ev '^(hint|note):|todo without a spec|^  (Write it now|Or park it):' >&2)); }
new() { t task new "$@" | head -1; }

seed() {
  [ -x "$bin" ] || { echo "dev-world: no binary at $bin — run \`cargo build\` first" >&2; exit 1; }
  hermetic
  if [ -f "$project/.ticket/config.toml" ]; then return 0; fi
  mkdir -p "$project"
  t init KITE --path "$project" >/dev/null
  t theme add "Onboarding" >/dev/null
  t theme add "Billing" >/dev/null

  local epic b c d e
  epic=$(new "Self-serve onboarding flow" --status doing --theme onboarding)
  t task "$epic" desc set >/dev/null <<'EOF'
## Goal
A new user goes from sign-up to a first invoice without talking to us.

## Notes
- Email verification must not block exploring the app.
- Keep the wizard to three steps.
EOF
  new "Email verification link" --status done --parent "$epic" --theme onboarding >/dev/null
  b=$(new "Three-step setup wizard" --status doing --parent "$epic" --theme onboarding)
  c=$(new "Sample data for first login" --status todo --parent "$epic" --theme onboarding)
  d=$(new "Invoice PDF export" --status todo --theme billing)
  e=$(new "Proration on mid-cycle plan changes" --status backlog --theme billing)
  new "Dark mode for the dashboard" --status idea >/dev/null
  new "Fix flaky login redirect" --status canceled >/dev/null
  t task "$c" link add blocked-by "$b" >/dev/null
  t task "$d" link add related "$e" >/dev/null
  t task "$b" question add >/dev/null <<'EOF'
{"question":"Should the wizard be skippable?","suggestions":[{"text":"Yes, with a reminder banner"},{"text":"No, all three steps are required"}]}
EOF
}

case "$cmd" in
  env) exports ;;
  seed) seed ;;
  serve)
    seed
    port="${3:-7878}"
    echo "dev-world: $world — KITE on http://127.0.0.1:$port/KITE" >&2
    echo "dev-world: shell into it with: eval \"\$(scripts/dev-world.sh env)\"" >&2
    cd "$project" && exec "$bin" serve --port "$port" --no-open
    ;;
  reset) rm -rf "$world"; echo "dev-world: removed $world" >&2 ;;
  *) echo "usage: $0 {env|seed|serve|reset} [DIR] [PORT]" >&2; exit 1 ;;
esac
