# Ticket

A deliberately simple task tracker for personal, single-user projects, optimized
as the primary tracking interface for LLM coding agents: one binary, one embedded
SQLite database per project, and a git-friendly markdown mirror.
Full specification: [docs/SPEC.md](docs/SPEC.md). Status: **M1 shipped** (core
CLI + storage + one-way mirror + local skill install; M2 adds questions,
comments, search, and mirror auto-import).

## Build / install (from source, MSRV Rust 1.85)

```sh
cargo build --release        # binary: target/release/ticket
cargo install --path crates/ticket
```

## Quickstart

```sh
cd my-project && git init    # a git repo gets `git mv` mirror renames
ticket init PRJ              # .ticket/{config.toml,ticket.db} + registry
ticket skill install         # agent skill + AGENTS.md usage block (idempotent)

ticket task new "Ship the emitter" --theme cli --release 1   # prints PRJ-0001
ticket task PRJ-0001 desc set  <<< 'Why this matters…'        # stdin = payload
ticket task PRJ-0001 spec set  <<< '# Plan…'
ticket task PRJ-0001 move doing
ticket task PRJ-0001 link add blocks PRJ-0002                # links + cycle check
ticket list --status open        # filters: --status/--theme/--release/--all
ticket task PRJ-0001             # full show: meta + desc + links + spec summary
ticket theme add "Tech debt"                                  # registry-guarded
```

Every mutation prints the updated ticket (or a `field: old -> new` diff), so
agents verify writes from the output alone. Exit codes: `0` ok · `1` error ·
`2` needs attention (e.g. mirror drift). Every command takes `--json`
(envelope `{"ok":true,"data":…}` / `{"ok":false,"error":…}`) — the escape
hatch when markdown does not parse cleanly for you.

## The markdown mirror

Every write projects to `docs/tasks/PRJ-0001-Ship_the_emitter/` as
`ticket.md` + `spec.md` (+ generated `questions.md` view). Read them freely —
commit them — but **hand-edits are detected, never destroyed**: a write that
would overwrite a hand-edited file skips it, warns, and exits 2; the database
still commits.

Drift workflow (M1: warn-only):

```sh
ticket sync            # audit: clean / drifted / missing / extra (exit 2 if any)
ticket sync --repair   # recreate ONLY missing files/dirs — never touches drift
# resolve drift by hand: restore the file's canonical bytes (git checkout if
# you committed after the last regeneration); auto-import lands in M2
```

## Skill install

`ticket skill install` writes an agent-facing SKILL.md (zcode
`~/.agents/skills/`, claude `.claude/skills/`, cursor `.cursor/skills/`) and
appends a delimited usage block to `AGENTS.md`/`CLAUDE.md`. TTY prompts,
non-TTY detection defaults, `--agent/--instructions/--yes` for scripts,
`ticket skill uninstall` strips the block.

- Gates: `just check` — `cargo test` · `cargo clippy --all-targets -- -D warnings`
  · `cargo fmt --check` (+ `just check-goldens`; same commands in
  `.github/workflows/ci.yml`).
