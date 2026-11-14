# Conventions — Accumulated Process Knowledge

Curated at milestone gates; appended by agents via journals. **Every implementer
reads this file first and follows it; every discovered convention or gotcha lands
here (through the journal + reviewer curation), never in someone's memory.**

> Promoted from `docs/plan/CONVENTIONS.md` when v1 completed — this is now the
> living engineering-conventions file, and `docs/plan/` is the frozen process
> archive of the build. The Process section below describes that completed
> build; the repository/Rust/test rules and every gotcha remain binding.

## Repository

- Repo `/Users/boyd/wip/ticket`, branch `main`. One commit per ticket:
  `feat(TCK-NNNN): <title>` including plan-state files. WIP commits only per
  AUTONOMOUS-PLAN §3 P6. Never rewrite history.
- Layout (from TCK-0001 spec, evolved through TCK-0003/0005 — update here if it
  evolves): `crates/ticket/src/{cli,task,project,hashes,clock,store,model,render,
  mirror,sync,server,skill,envelope,error,tty,consts}` (`hashes` added by TCK-0005
  as the single canonicalization/hashing source; `task`/`project`/`clock` by
  TCK-0003/0004).

## Rust

- Edition 2021; `clap` derive; errors flow through `TicketError`
  (`error.rs`): kinds `NotFound|Conflict|Invalid|Storage|Io|NotImplemented`.
- Exit codes: 0 ok · 1 operational error · 2 "needs attention"
  (mirror drift on a mutation, `sync` with drift/missing/extra remaining,
  non-TTY `task <ID> edit`). The skill-not-installed **hint** on `init` is
  exit 0 by design (a hint is advice, not a gate — TCK-0012). Clap also
  exits 2 on usage errors (overload documented below).
- JSON envelope: `{"ok":true,"data":…}` / `{"ok":false,"error":{code,message,details}}`.
- No `unwrap`/`expect`/panics on CLI paths (tests may). Indexing audited at review.
- Gates: `cargo test` · `cargo clippy --all-targets -- -D warnings` ·
  `cargo fmt --check` (`just check` = all three + `just check-goldens`)
  before every report; verifiers re-run all of them.
- Timestamps: one helper `now_utc()` → `"%Y-%m-%dT%H:%M:%SZ"`; never ad-hoc.
- SQLite: all SQL lives in `src/store/`; migrations append-only; destructive
  DDL forbidden (SPEC §5.1).
- Newline/hash canonicalization is defined once in TCK-0005 and imported from
  there — no second implementation.

## Tests

- Tempdir projects for anything touching storage; no global state; suite is
  hermetic (no network — mock the one M4 download test locally).
- Golden files under `crates/ticket/tests/golden/` pin the markdown contract
  (TCK-0009); co-change with `MD_FMT_VERSION` is test-enforced.
- Parity harness (TCK-0020) and the e2e loop (TCK-0031) are load-bearing:
  any change that touches shared behavior must keep them green.

## Process

- Sub-agents: self-contained briefs (AUTONOMOUS-PLAN §4), double persistence
  (journal + final message), never commit, never touch STATE.md.
- Deviations logged in STATE `## Deviations`; SPEC.md changes ride in the same
  commit with a Changelog line.
- `docs/QUESTIONS.md` = human-decision inbox; interim choices marked as such.

## Discovered gotchas

(from TCK-0001 research, journal Run 1 — verified on this machine)

- `~/.cargo/bin` is **not** on non-interactive shell PATH — every brief/script
  must `export PATH="$HOME/.cargo/bin:$PATH"` before cargo gates.
- **Clippy gate form:** `cargo clippy -D warnings` fails on cargo 1.95 (`-D`
  rejected before `--`). The correct gate everywhere (justfile, CI, briefs):
  `cargo clippy --all-targets -- -D warnings`.
- `cargo new` defaults to `edition = "2024"` — the workspace must set
  `edition = "2021"` explicitly.
- **Commit `Cargo.lock`** (single-binary workspace): pinning clap exactly is
  what actually freezes `--help` output.
- Toolchain: rustup stable = 1.95.0 (clippy + rustfmt installed); the floor
  IS the dev stable (`rust-version` in Cargo.toml, TCK-0046) — no back-compat
  promise below it; move it up with the toolchain when convenient.
- rustfmt output is per-toolchain-generation (TCK-0047): after a toolchain
  update `cargo fmt --check` may flag dozens of untouched files — that is
  the new rustfmt's call-breaking style, not drift in the code; run
  `cargo fmt` and commit the reflow as its own pure chore.
- clap 4: global flags need `global = true` on the root; `task <ID> …` needs
  `external_subcommand` capture + two-stage re-parse (post-ID flags are
  swallowed otherwise); do NOT set `args_conflicts_with_subcommands`; keep
  `wrap_help` disabled for byte-stable help; clap exits **2** on unknown
  command/flag (overloads our "needs attention" 2 — documented, accepted).
- `tracing-subscriber` needs `default-features = false, features =
  ["env-filter", "fmt"]` (env-filter alone lacks `fmt()`); init via
  `EnvFilter::from_default_env()` → silent unless `RUST_LOG` set.
- No `rustfmt.toml` — `cargo fmt --check` is clean by default with edition 2021.
- Test hygiene: **zsh does not word-split unquoted `$var`** — probe loops must
  pass explicit argv (`ticket task $tokens` sends `"desc get"` as ONE token and
  can fake a parse result).

(from TCK-0012 + GATE-1, verified on this machine)

- **BSD `script(1)` forwards `^D` into the pty when its own stdin closes** —
  it silently consumed the first prompt answer when observed live. Pty tests
  must spawn `script` with piped stdin and **hold the pipe open until the
  child exits** (take the handle, don't drop it): see `run_under_pty` in
  `crates/ticket/tests/skill_cli.rs` (handles both BSD and util-linux argv
  forms). Under the ZCode harness, `script` fed from a plain shell fifo can
  also die with `tcgetattr/ioctl: Operation not supported on socket` —
  the piped-stdin Python/`Stdio::piped()` spawn is the reliable shape.
- **Skill install target paths** (conventions-checked 2026-08-24, TCK-0012):
  zcode → `~/.agents/skills/ticket/SKILL.md` + `AGENTS.md` at the project
  root; claude → `<project>/.claude/skills/ticket/SKILL.md` + `CLAUDE.md`;
  cursor → `<project>/.cursor/skills/ticket/SKILL.md` + `AGENTS.md`. The
  table lives in `Agent::skill_path`/`Instructions::files` (one-place fix on
  a convention shift). GATE-1 hardening: `skill install` refuses a project
  root that equals `$HOME` (canonicalized both sides) unless
  `--instructions none` — mirrors `init`'s SPEC §8 guard.
- **M1 mirror-drift trap (E2E finding, resolved as designed in M2):** a
  mirror file deleted while its hash is recorded in `mirror_state` audits as
  **drifted**, not missing — `sync --repair` will not recreate it (never
  destroy / never resurrect), and there is no force-regenerate in M1, so
  every later mutation exits 2 with the drift warning. The only M1
  resolutions: restore the exact canonical bytes (possible when they were
  committed after the last regeneration — `git checkout -- <file>`; the
  clean check is content-based against the recorded hash), or wait for
  TCK-0018's `--keep-db`. Briefs for TCK-0017/0018 should treat
  "deleted-with-recorded-hash" as a first-class conflict case.
  *(GATE-2: verified resolved — it is a conflict; `--keep-db` regenerates,
  `--keep-file` refuses with a pointer.)*

(from M2 + GATE-2, verified on this machine)

- **Both-sides conflicts cannot be produced by sequential CLI use** — every
  mutating command imports drifted files FIRST, then writes (TCK-0017), so a
  clean hand edit always converges. A real both-sides conflict needs a DB
  write outside the import pass: a crash window (DB committed, file write
  lost — the TCK-0018 poison-hook shape) or a foreign tool touching the DB
  (tests use a direct `sqlite3 UPDATE` — see `conflicted()` in
  `tests/resolve_cli.rs`). E2E probes must do the same.
- **FTS index correctness rides the store helpers** — raw SQL writes bypass
  the index (the TCK-0016 fixture lesson; `sync --reindex` repairs). Any new
  mutation path (M3 serve/API included) must land through `src/store/`
  helpers or reindex in the same transaction, or rows are silently
  unsearchable.
- `--keep-db` archives to `.ticket/lost+found/<id>-<stem>-<utc>.md`; the
  filename contains `:` (unix-legal, Windows-hostile — on record, TCK-0018).
  Never pruned by anything.

- **node/npm are NOT on the default PATH** — nvm is installed with
  v22.22.2 / v24.13.1 / v24.19.0 (default alias → v24.19.0). Every
  sub-agent brief that builds or probes the SPA (TCK-0022+ / any
  `npm`/`node` work) must start shells with:
  `source ~/.nvm/nvm.sh && nvm use default --silent`
  (verify with `node --version`). npm installs stay inside the spike/ or
  spa/ project dirs — never global.

- **SPA query-cache keys are project-scoped** (GATE-3): every
  project-scoped `useQuery` key goes through `projectKey(code, path)`
  (`"CODE|path"`) in `spa/src/state/queries.svelte.ts` — a warm
  project switch must never render another project's cached rows.
  `invalidate()` takes the unscoped path and strips the scope itself.
  New project-scoped queries that bypass this will pass cold-load tests
  and bleed cross-project on warm switch — the GATE-3 blind-spot class.
- **Connected-SPA staleness blind spot** (GATE-3 finding → fixed in
  TCK-0031): external CLI writes to themes/links used to emit no SSE
  event, and the fallback poll only runs while a view is paused — a
  *connected* view (theme manager) stayed stale until reload. TCK-0031
  closed it SERVER-side: the watcher's reconcile fingerprints the theme
  registry (count + FNV mass) and the link tables (per-ticket count +
  max rowid), synthesizing id-less `theme`/`link` events that ride the
  existing client invalidation map — no SPA change. LESSON: when a
  display-freshness gap is caused by a missing server announcement,
  prefer extending the announce side over adding client polls; the
  invalidation map already knew what to do with the event. Residual
  (documented in `server/events.rs`): aggregates cannot name the row;
  same-tick net-zero changes wait for the paused-only fallback poll.

- **Env exports come BEFORE the first binary invocation in ANY script**
  (TCK-0029 lesson, twice-bitten: implementer INCIDENT + verifier F8): a
  probe/test script that runs `ticket` (even a "read-only" status) without
  first exporting `HOME`/`TICKET_REGISTRY`/`TICKET_EMBED_MODELS_DIR` can
  resolve the repo's live dogfood project via cwd walk-up or touch the real
  `~/.cache/ticket`. Hermetic wrapper first line: set exports, then run.

- **Never run the binary with the crate dir (or anywhere in the repo) as
  CWD** (TCK-0102/0104): from the crate dir the walk-up resolves the
  repo's own dogfood project, and since TCK-0104 a linked git worktree of
  the repo **redirects to the main checkout's live project** — a test or
  probe run from a worktree would mutate the real dogfood DB. Every
  binary-level test sets `current_dir` to a tempdir (help/parse probes
  included — `cli_exec.rs`'s `ticket()` helper is the pattern), and
  `TICKET_WORKTREE` is removed from the child env in tests that resolve.

- **The mirror lock (TCK-0136) rules.** (1) Never unlink
  `.ticket/ticket.db-mirror.lock` — a waiter blocked on the old inode
  would acquire a lock nobody else sees. (2) Take it before any SQLite
  write transaction, never inside one (`debug_assert!(is_autocommit)` at
  acquire): holding a SQLite write lock while waiting on the flock is the
  only deadlock shape. (3) Never hold it across a human prompt — use
  `MirrorLock::released` (`$EDITOR`, the sync picker) and re-check what
  changed after reacquiring. (4) A new mutation core takes
  `mirror::lock::acquire` at its top so its import → write → regenerate
  batch is atomic; the entry-point guards only serialize file batches.
  (5) Spawn git only through `mirror::git::run`. (6) Release with an
  explicit `unlock`, not just `close`: a child forked by another thread
  between our open and its exec holds a duplicate descriptor, and a bare
  close leaves the lock held until it execs (seen as a flaky unit test).
- **Dogfood-state test assumptions break at pipeline completion**
  (GATE-4 F5 lesson): e2e specs that assume ">=1 open ticket" go red the
  day the backlog empties. Specs against the live dogfood must be
  state-agnostic (fall back to done tickets; expand the Closed group) —
  the smoke spec's header comment documents the contract. Same class as
  the perf leg's shared-fixture serial requirement: document the
  precondition where the test lives.
- **Ticket ids are random in tests (TCK-0128).** Never hard-code the id a
  create returns. Capture it, seed the store (`Store::with_id_seed` /
  `set_id_seed` — there is deliberately no env hook, so the binary is
  always random), or use `tests/common/ids.rs` placeholders (`TST-0001` =
  the first ticket created in `TST`; `Ids::real` rewrites placeholders in
  args/stdin/expectations, `Ids::fake` maps an output back; a 4-char hash
  is exactly as wide as a 4-digit placeholder, so tables keep their
  alignment). Anything the engine sorts BY ID — link lists, `related`
  pairs, cycle rotation, same-second creations under `(created_at, id)` —
  follows hash order now: compare as sets or use `Ids::sorted`. A
  placeholder followed by a lowercase letter is the head of a REAL id
  (`TST-1634k`): token-replace with a `[0-9a-z]` right boundary, never a
  plain substring replace over many ids (it made the 2000-ticket chain
  test flaky). The golden fixture is seeded (`FIXTURE_ID_SEED`), so the
  goldens pin hash ids. Deliberately legacy ids (hand-written
  `TST-0001-*` directories, aliases) are real data — spell them
  literally. The SPA e2e specs have the same helper (`spa/e2e/ids.ts`).
- **Playwright's webServer serves its own hermetic world** (TCK-mrnc):
  the config seeds a temp HOME + registry via `scripts/dev-world.sh` and
  never reuses a server already on 7879 (it may be serving real data) —
  a busy port fails the run; stop the stray server. The runner itself
  keeps the real HOME (browser cache); only the server gets the world.
- **`ticket.md` carries no `modified:`/`revision:` (TCK-0129)** and its
  frontmatter is blank-line separated groups. Tests that line-edit a
  rendered file must expect the blank lines (serde_yaml line numbers
  count them); a test simulating an upgraded checkout writes the old
  layout AND records its hash (`Store::mirror_record`) — an unrecorded
  old file is a hand edit, not a clean file (`tests/mirror_layout.rs`
  `plant_legacy`). A new frontmatter field is one more group in
  `render_ticket_md_with_parent`; retiring one adds its key to
  `mirror::import::RETIRED_FRONTMATTER_KEYS` (and `RawFrontmatter`
  keeps tolerating it).
- **`history.log` is optional per ticket (TCK-0130).** `MIRROR_FILES`
  has four names, but a ticket with an empty history has no log —
  absent-without-row is normal, not "missing" (`history_log_expected`);
  iterate with that rule, and look verdicts up by name (`file_verdicts`
  in `sync/mod.rs`), never by a fixed count. `ticket.md` + `history.log`
  import as one unit: a sibling's fresh `mirror_state` row must never
  authorize a stale edit (each drifted file checks its own rows).
  Mirror-file counts in tests include the log (every new ticket has a
  one-entry history). Two-clone tests that move tickets sleep two
  seconds between the
  sides' moves — `modified_at` is strictly monotonic, so back-to-back
  writes can share a stamp.
- **`.gitattributes` is init's managed block** (`project/gitattributes.rs`):
  only the `# >>> ticket` … `# <<< ticket` lines are ours. A new
  union-merged mirror file adds its line to `managed_lines`; re-running
  `ticket init` installs it in existing projects.
- **Comment/question ids are random (TCK-0131).** `c-`/`q-` + ≥ 7
  Crockford characters, drawn from their own seeded stream under
  `Store::with_id_seed` (so a test's ticket ids do not shift with its
  comments). Tests learn them: `tests/common/ids.rs` maps them to the old
  six-digit spellings as placeholders (`c-000001` = the first comment
  learned — `Ids::learn_new_ids` over a `comment add`/`question add`
  output, `learn_discussion` over a JSON payload); the SPA e2e helper has
  `learnDiscussion`. Raw-SQL fixtures seed LEGACY rows and call
  `Store::backfill_discussion()` (the v13 migration body) — their ids
  become deterministic content-derived ids and the legacy spellings
  resolve as aliases. Lists order by the add stamp, never by id.
- **`discussion.jsonl` is set-based, not hash-guarded.** It is not in
  `MIRROR_FILES`; its verdict is `mirror::discussion::LogState`. Rows are
  a cache of the fold: never write `comments`/`questions`/`suggestions`
  directly — append an event (`store::discussion::append_local_tx`) or
  replay (`Store::replay_discussion`), both re-apply the fold in place.
  Anchors (`from_lc`, `to_lc`, `target_revision`, `drifted`, `src_text`)
  are the exception: local cache, never logged. The comment/question ops'
  post-commit append records no `mirror_state` hash (a bookkeeping-only
  commit after the emit would surface as an SSE `gap`); the audit parses
  an unrecorded log and the next mutating sync records it.
- **A ticket's first comment can hit git's `CONFLICT (file location)`**:
  `discussion.jsonl` appears lazily, so a clone that renamed the
  directory meanwhile makes git report the new file inside the old
  directory — git already moved it into the renamed one; `git add` +
  commit is the whole fix (`tests/mirror_layout.rs`).
- **The first sync writes `_themes/` (TCK-0132).** Every project's first
  mutating `ticket sync` (or first theme op) writes one
  `<task_dir>/_themes/<slug>.toml` per theme — nine for a fresh project.
  Tests that list the task dir filter `_themes` out (it is not a ticket
  directory); two-clone git harnesses run a `sync` on A before the seed
  commit, or B's adoption leaves `?? docs/tasks/_themes/`. Theme ops
  (`theme/mod.rs`) DO call the mirror now; project ops still never do.
- **Link/tombstone imports diff against the generated baseline.** A test
  simulating a DB-side link change "the file has not caught up with"
  writes through the store (`Store::link_add`, no regeneration) — the
  `mirror_lines` row still holds the old lines, so the import keeps the
  DB-side edge. Rewriting a file to OLDER generated bytes is not that
  case: the baseline already moved, so the older list reads as a removal.
- **A purged id is never re-adopted silently.** `delete --purge` appends
  to `_purged.log`; a directory of that id coming back (a stash-and-return
  test, a stale branch) is a conflict until `--keep-file` (restore line +
  adoption) or `--keep-db` (archive + remove).
- **Git moves the mirror under the database (TCK-0134).** Read HEAD from
  files only (`project/git_state.rs`, `worktree::git_dirs`) — never a git
  subprocess on a hot path. The mutation pre-flight
  (`mirror::checkout::preflight`) runs inside `import_pass`; a new
  mutation core that skips `import_pass` calls it explicitly (as `task
  new` does). `ticket sync` runs inside `checkout::deliberate()` (the
  pause never holds it) and ends with `record_reconciled` — write
  `mirror_meta` only when a value changed, or the SSE watcher announces a
  bookkeeping-only commit as a `gap`. Real-git tests must SLEEP ~3 s
  between generating a file and git rewriting it: the check pass only
  reads files whose mtime is more than 2 s past their `generated_at`
  (`tests/checkout.rs` `settle()`); fabricated-HEAD tests set the mtime
  forward instead (`File::set_modified`). Two-clone tests that expect a
  pull to stay invisible until `sync` no longer hold: the next mutation
  imports and adopts it.
- **Byte-identical reverts are regressed (TCK-0134 R1).** A test that
  hand-edits a file back to bytes the engine generated earlier (clearing
  a field it set, removing a link it added) gets a `regressed:` conflict,
  not an import — change a second field, or resolve with `--keep-file`.
  Pulled reverts are exempt while HEAD has advanced un-reconciled. A
  history log that drops an entry is regressed or diverged (R2): tests
  that backdate history must keep the database's entries.
- **Actors are ambient per command (TCK-0137).** A mutation core that
  writes a status entry or a discussion event calls
  `resolved.stamp_actor()?` right after taking the mirror lock (claim
  cores use `actor::require`); the store reads `Store::actor()` on local
  writes only. In-process tests resolve through `resolve_with` and get no
  actor; binary-level tests must not inherit the developer's git identity
  or `TICKET_ACTOR` — every spawn helper sets `GIT_CONFIG_GLOBAL=/dev/null`,
  `GIT_CONFIG_NOSYSTEM=1` and removes `TICKET_ACTOR` (a test that sets a
  repo-local `user.name` gets that actor in its history tokens). New
  JSON actor keys are added only when known, so actor-less payloads keep
  their exact shape. A schema-regression fixture (`PRAGMA user_version =
  N` over a newer database) must drop the v16 columns too — `ALTER TABLE
  … ADD COLUMN` is not idempotent.
- **`ticket init` registers the merge driver (TCK-0135)** — but only from
  the real binary: `main()` calls `project::git_driver::declare_binary`,
  and an in-process `init_with` (every library-level test) reports
  `skipped` (its `current_exe` is a test harness; git would run it as the
  driver and it would "merge" by keeping ours). Binary-level tests that
  `init` inside a git repo therefore merge `ticket.md` with the driver; a
  test that needs plain git's conflict removes the whole section (`git
  config --local --remove-section merge.ticket`) — a `merge.ticket.name`
  without its `driver` line is FATAL to git ("custom merge driver ticket
  lacks command line"). The driver's subprocess is `git merge-file`
  through `mirror::git::run_plain` (no lock, no retry: git holds
  `index.lock` for the whole merge). Two different titles also rename the
  directory on both sides — git's rename/rename conflict, before and
  independent of the driver; same-field conflict tests use a scalar such
  as `release`.
- **The work plan is database-only (TCK-0138).** `plan_*` tables are
  never mirrored and never imported: a plan write takes no mirror lock,
  runs no import pass, and regenerates nothing — never add the plan to a
  mirror path, and never derive a `blocks` link (or a rank) from a
  stream's `after`. Its tables reference `tickets(id)`, so any code that
  re-keys ticket ids (the `migrate ids` transaction) must re-key
  `plan_items.ticket_id` too, and a schema-regression fixture that drops
  back below v17 must drop the three plan tables (the v17 DDL is
  `IF NOT EXISTS`, so a re-run over existing tables is harmless). States
  are computed on read (`plan::plan_view`) — never store one. Tests that
  claim streams set `TICKET_ACTOR` explicitly (no actor = exit 1).
