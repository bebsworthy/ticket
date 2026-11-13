# AI Use Transparency

This paragraph is the only thing written by a human; this project secondary purpose was to test long horizon development with GLM5.3 and ZCode. [You can read about the process here](./docs/HISTORY.md).

# Ticket

A deliberately simple task tracker for personal, single-user projects, optimized
as the primary tracking interface for LLM coding agents: one binary, one embedded
SQLite database per project, and a git-friendly markdown mirror.
Full specification: [docs/SPEC.md](docs/SPEC.md). Architecture map (modules,
flows, contracts, tests): [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).
Status: **v1 shipped**
(all four milestones — core CLI + storage + mirror sync engine, comments,
questions, full-text search, the web UI served from the single binary, and the
optional local-embedding `similar` search behind `--features embeddings`).
Build notes (SPA ↔ binary choreography): [docs/build.md](docs/build.md).

## Build / install (from source, Rust 1.95+)

```sh
cargo build --release        # binary: target/release/ticket
cargo install --path crates/ticket
```

## Quickstart

```sh
cd my-project && git init    # optional: commit the markdown mirror with git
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

ticket task PRJ-0001 comment add --target desc --from L2-C1 --to L2-C10 \
                                                <<< 'Anchored remark (stdin)'
ticket task PRJ-0001 question add <<< '{"question":"A or B?","suggestions":[{"text":"A"},{"text":"B"}]}'

# the question loop (agents ask, humans answer in `ticket serve` or the CLI):
ticket task PRJ-0001 question approve q-000001 --suggestion 1   # or a free answer:
ticket task PRJ-0001 question answer  q-000001 --text "Do A first."
ticket task PRJ-0001 question list --status answered            # the agent's inbox
ticket task PRJ-0001 question resolve q-000001                  # acted on it — loop closed

ticket search emitter             # FTS5: title/desc/spec/comments/questions
```

Every mutation prints the updated ticket (or a `field: old -> new` diff), so
agents verify writes from the output alone. Exit codes: `0` ok · `1` error ·
`2` needs attention (e.g. mirror drift). Every command takes `--json`
(envelope `{"ok":true,"data":…}` / `{"ok":false,"error":…}`) — the escape
hatch when markdown does not parse cleanly for you.

## The markdown mirror

Every write projects to `docs/tasks/PRJ-0001-Ship_the_emitter/` as
`ticket.md` + `spec.md` (+ generated `questions.md` view). Read them freely —
commit them — hand-edits are detected and **never destroyed**:

- **Only the file changed** → the next mutating command (or `ticket sync`)
  auto-imports the edit into the database (`imported: <path>`), then proceeds.
- **Both sides changed — or the file will not parse** → a conflict:
  `ticket sync` exits 2 and prints the two resolution commands.

```sh
ticket sync                                            # audit + auto-import + conflict list
ticket sync --keep-file docs/tasks/PRJ-0001-…/ticket.md  # the hand edit wins
ticket sync --keep-db  PRJ-0001:ticket.md                # the database wins (hand edit
                                                          #  archived to .ticket/lost+found/)
ticket sync --repair    # recreate ONLY missing files/dirs
```

## Web UI

```sh
ticket serve                  # http://localhost:7878 (embedded SPA, no node needed)
```

One binary serves everything: a Kanban board (drag or keyboard-move between
columns), a detail/editor view with live canonical preview, anchored
commenting on the rendered document, the Q&A panel (approve agent questions,
answer, and the agent reads the answer from the CLI), and the theme manager
(rename-safe slugs, reference-guarded deletes). All views update live across
tabs via SSE. The same HTTP surface is a JSON API under `/api/*` — the SPA
and any script share it; responses use the same `{"ok":…}` envelope as
`--json` (needs-attention conflicts arrive as 409 with the resolution
commands in the payload). `ticket serve` is read-only for the repo: it
mutates only the project's own database.

## Skill install

`ticket skill install` writes an agent-facing SKILL.md (zcode
`~/.agents/skills/`, claude `.claude/skills/`, cursor `.cursor/skills/`) and
appends a delimited usage block to `AGENTS.md`/`CLAUDE.md`. TTY prompts,
non-TTY detection defaults, `--agent/--instructions/--yes` for scripts,
`ticket skill uninstall` strips the block.

- Gates: `just check` — `cargo test` · `cargo clippy --all-targets -- -D warnings`
  · `cargo fmt --check` · `just check-goldens` **+ `just check-spa`** (tsc,
  vitest, the real SPA build, bundle budget; Playwright e2e in CI — the full §10
  gate list, same commands in `.github/workflows/ci.yml`). Optional feature:
  `cargo build --features embeddings` for `ticket index build` / `ticket similar`
  (local embedding model, ~24 MB, downloaded on first build).
