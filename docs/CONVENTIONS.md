# Conventions

Engineering rules for working on `ticket`, and the gotchas that have bitten
before. Read [ARCHITECTURE.md](ARCHITECTURE.md) first for the system map;
[DEVELOPMENT.md](DEVELOPMENT.md) covers the dev world and gates. When you
discover a new gotcha, add it here under its area.

## Repository and commits

- Work is tracked in the repo's own tracker (the root is the live `TCK`
  project). One commit per ticket: `feat(TCK-xxxx): <title>`. Never rewrite
  pushed history.
- **The repo root is live data.** `.ticket/` and `docs/tasks/` belong to the
  dogfood project. Tests and probes never run the binary against it; see
  [Hermetic runs](#hermetic-runs).
- A change to `docs/SPEC.md` rides in the same commit as a `CHANGELOG.md`
  line (and a SPEC changelog entry).
- `Cargo.lock` is committed: pinning clap is what freezes `--help` bytes.
- `crates/ticket/spa/dist/` is a gitignored build artifact (`just spa`);
  pure-cargo builds serve a placeholder; release/CI build it first
  (`TICKET_REQUIRE_SPA=1`); byte-deterministic. Never hand-edit it.

## Rust

- Edition 2021 (set explicitly; `cargo new` defaults to 2024). The
  toolchain floor is current stable (`rust-version` in `Cargo.toml`); there
  is no promise below it and dependency pins must respect it.
- Errors flow through `TicketError` (`error.rs`). No `unwrap`/`expect`/panics
  on CLI paths (tests may).
- Exit codes: 0 ok · 1 error · 2 needs attention. Advice (the
  skill-not-installed `hint:` on `init`, the `hint:` on done without a report,
  parent-status notes, `note:` lines) never changes an exit code.
- Timestamps come from `clock::now_utc()` (`%Y-%m-%dT%H:%M:%SZ`), never
  ad hoc. Hashing and newline canonicalization live once in `hashes.rs`.
- All SQL lives in `src/store/`. Migrations are append-only; bump
  `STORAGE_SCHEMA_VERSION` (`consts.rs`). No destructive DDL — an obsolete
  column stays orphaned.
- A new migration bumps the one literal pin in `store/schema.rs`'s tests;
  the prefix matrix there migrates every earlier level to it and needs a
  line in `step_promises` only when the step backfills data. Upgrade tests
  never fake an old database with `DROP`s over a current one: they build a
  genuine one with `store::testing::create_at_version`, or
  `common::rebuild_at_version` to keep rows written by the current paths.
- The CLI tree, help text and markdown output are frozen contracts. A
  change to a golden file must move `MD_FMT_VERSION` in the same diff
  (`scripts/check-goldens.sh`). Every `--help` page is a golden: the
  root in `root-help.txt` (`root-help-embeddings.txt` for the feature
  leg), every other page, stage-two `task <ID> …` included, in
  `help-tree.txt`. So any command, flag or help-text change re-pins with
  `BLESS=1 cargo test` (and again with `--features embeddings`) — plain
  `cargo test`, because two targets honour `BLESS`: `contract`
  (`render_golden`) and `engine` (`commands::content`, and
  `mirror::core`'s `golden_` tests for the mirror file bytes —
  `ticket.md`, `history.log`, `questions.md` — under `golden/mirror/`).
  A golden change whose value stays (an additive pin) pairs with a marker paragraph on the
  `MD_FMT_VERSION` doc comment instead of a bump. New JSON keys are additive; keys that are
  only sometimes known (actors) are added only when known, so existing
  payloads keep their exact shape.
- New mutation cores: take `mirror::lock::acquire` at the top, run the
  import pass (or `mirror::checkout::preflight` explicitly, as `task new`
  does), call `resolved.stamp_actor()?` if the core writes a status entry
  or discussion event, and write through store helpers. Spawn git only via
  `mirror::git::run`; plumbing that only reads objects, refs or the config
  goes through `run_plain` (`run_plain_bytes` for file names) / `read_blobs`, which take no lock (SPEC §10:
  reads take nothing).
- A failing command writes nothing (SPEC §10, TCK-5cra): validate
  arguments, and answer refusals the database alone decides, before the
  import or theme pass; pre-flight bookkeeping goes through
  `Store::mirror_meta_defer` (it lands in the next `Store::finish_tx`
  commit; a rollback keeps it), never a direct `mirror_meta` write. The
  queue lives one command: the server's long-lived handle discards it
  around every request (`server::api::request_scope`) and watcher tick.
  `tests/cli/errors.rs`
  snapshots every row with the unmasked `common::api::dump_db_raw`.

## Hermetic runs

- Export `HOME`, `TICKET_REGISTRY` and `TICKET_EMBED_MODELS_DIR` (and
  `mkdir -p "$HOME"`) **before the first binary invocation** in any script.
  Without them the CWD walk-up resolves the dogfood project or the real
  registry, and embeddings touch the real `~/.cache/ticket`. The easy way:
  `eval "$(just dev-env)"`.
- Never run the binary with any directory inside the repo as CWD: the
  walk-up finds the dogfood project, and a linked worktree of this repo
  redirects to the main checkout's live database.
- Binary-level tests spawn only through `tests/common/` (`world.rs`,
  `cli.rs`): `World::new()` owns a temp root with its own `home/`,
  `registry/projects.toml` and `models/`; `world.cli(cwd)` (cwd must be
  inside the world) runs `ticket`, `world.command(prog)` any other child
  (`sh`, `script`, git). The child env is `env_clear()` plus an allowlist
  (`PATH`, `TMPDIR`, `HOME`, `TICKET_REGISTRY`, `TICKET_EMBED_MODELS_DIR`,
  `GIT_CONFIG_GLOBAL=<root>/gitconfig`, `GIT_CONFIG_NOSYSTEM=1`,
  `LC_ALL=C`), so no actor, git identity, `TICKET_*` or `XDG_*` leaks in.
  Anything else is an explicit opt-in (`.actor()`, `.env()`: poison hooks,
  `TICKET_WORKTREE`, `TICKET_PROJECT`); never widen the allowlist. Guards in
  `tests/cli/exec.rs` pin the env and forbid naming the binary or starting
  git outside `common/`. In-process tests resolve through `resolve_with`,
  which has no actor.
- Git runs a detached `git maintenance run --auto` after `commit`, `fetch`,
  `merge` and a received push. Its repack races whatever the test does next
  (a `git clone` of the repository dies with "failed to copy file"). Every
  world's `gitconfig` turns it off; new git settings for tests go there, not
  into a helper's `-c` flags, which a push's `receive-pack` never sees
  (TCK-y2h2, TCK-59dk).
- No network in tests. The embedding download is mocked locally.

## Tests

- Temp-dir projects for anything that touches storage; no global state.
  The integration suites share six binaries (ARCHITECTURE §6), so a test
  never mutates the env or the cwd — `std::env::{set_var, remove_var,
  set_current_dir}` are `clippy.toml` `disallowed-methods`. A new suite is
  a module in its target (`tests/<target>/…` + a `mod` line), not a new
  `tests/*.rs`; run one area with `cargo test --test <target> <area>::`
  (e.g. `cargo test --test engine sync::core::`). A self re-exec by test
  name (`crash::kill_points`) builds the name from `module_path!()`.
- `tests/server/parity.rs` (CLI vs API) and `scripts/e2e-loop.sh` (the
  whole agent loop) are load-bearing for shared behavior.
- The perf leg must run serially (`--test-threads=1`): its tests share one
  fixture world.
- **Ids are random.** Never hard-code the id a create returns. Capture it,
  seed the store (`Store::with_id_seed` — there is deliberately no env hook,
  so the binary is always random), or use the `tests/common/ids.rs`
  placeholders (`TST-0001` = the first ticket created; `Ids::real` /
  `Ids::fake` translate). Anything sorted by id follows hash order: compare
  as sets or use `Ids::sorted`. Replace placeholders token-wise with a
  `[0-9a-z]` right boundary, never by plain substring (`TST-1634k` begins
  with a placeholder). Comment and question ids are random too
  (`Ids::learn_new_ids`, `learn_discussion`). The golden fixture is seeded
  (`FIXTURE_ID_SEED`). The SPA e2e helpers are in `spa/e2e/ids.ts`.
- Hand-written legacy ids (`TST-0001-*` directories, aliases) are real data:
  spell them literally.
- **Both-sides conflicts cannot come from sequential CLI use** (every
  mutation imports first). Produce one with a database write outside the
  import pass: a direct `sqlite3 UPDATE`, as `conflicted()` in
  `tests/cli/resolve.rs` does.
- Test fixtures that seed raw SQL write legacy discussion rows and then call
  `Store::backfill_discussion()`.
- Pty tests: BSD `script(1)` forwards `^D` when its own stdin closes and
  eats the first prompt answer. Spawn it with piped stdin held open until
  the child exits (`run_under_pty` in `tests/cli/skill.rs`).
- zsh does not word-split unquoted `$var`: probe loops must pass explicit
  argv.

## Mirror and sync

- `ticket.md` has no `modified:` or `revision:` line and its frontmatter is
  blank-line separated groups. Tests that line-edit a rendered file must
  count the blank lines. A new frontmatter field is one more group in
  `render_ticket_md_with_parent`; retiring one adds it to
  `mirror::import::RETIRED_FRONTMATTER_KEYS`.
- A test simulating an upgraded checkout writes the old layout **and**
  records its hash (`Store::mirror_record`); an unrecorded old file is a
  hand edit (`plant_legacy` in `tests/engine/mirror/layout.rs`).
- `history.log` is optional per ticket: absent with no history is normal
  (`history_log_expected`). Look sync verdicts up by file name, never by a
  fixed count. Every new ticket has a one-entry history, so file counts
  include the log.
- `modified_at` is strictly monotonic: two-clone tests that move one ticket
  on both sides need distinct second-precision stamps — they call
  `ticket::clock::advance_for_tests(2)` (a thread-local offset on
  `now_utc()`, in-process only), never sleep.
- Every discussion event keeps the `v` it was written with (TCK-97av):
  `v` is part of the eid preimage, so re-serialize only through
  `Event::line()` and never restamp an old event. New events get
  the lowest version that holds their op (`LogOp::min_version`, TCK-s19b: 3
  for `status.note` and for a comment on the report, 2 for the rest) via
  `Event::new`, so an older build keeps reading tickets that do not use the
  new op; `LOG_VERSION` (3) is the highest read. A new op, key or value
  raises both. The backfill stamps
  `BACKFILL_LOG_VERSION` (1) so its lines reproduce on every release.
- `discussion.jsonl` is set-based, not hash-guarded, and is not in
  `MIRROR_FILES`. Never write `comments`/`questions`/`suggestions` rows
  directly: append an event (`store::discussion::append_local_tx`) or replay
  (`Store::replay_discussion`). Anchors are local cache, never logged.
- A comment's document is `COALESCE(doc, target)` (TCK-5mw7,
  `store/comments.rs`): a `WHERE target = 'spec'` would also match the
  comments on the report.
- `assets.jsonl` is the same machinery (TCK-5yyv): write asset rows only
  through `Store` (`append_tx` logs the event and re-applies the fold), and
  never log a mime. A raw-SQL asset row in a test has no event until
  `Store::backfill_assets` (or the next write on its ticket) gives it one.
  Asset ids are random: take them from the output, or seed
  `Store::set_id_seed` where a golden prints one. An adopted file's id is
  `asset_log::derive_id`.
- An asset's file moves before its row (TCK-33rh): a step that fails after
  the file moved puts the file back. Renaming onto an existing path needs
  `refuse_taken_path`: `rename(2)` overwrites, and on macOS `a.png` exists
  when only `a.PNG` does.
- Two live assets on one name is a state no rows can hold (a partial UNIQUE
  index): what settles it is appended to the log *file* (`eventlog::append`)
  and replayed with it, never written to the rows first (TCK-8n07).
- The comments on documents have no rows (TCK-2gjd): `_docs/comments.jsonl`
  is the only store, so nothing may regenerate, truncate or "repair" it. A
  path in it is data anyone can edit: open it through `docs::read` only.
  Placing comments runs git: never under a project's mutex (copy
  `doc_comments::Places`, then read).
- A project document is the human's file (TCK-pk5y): write it with
  `docs::write` only, never with the canonical text (it has lost the file's
  line endings, BOM and end; `doc_text::replace` puts them back) and never
  over a hash the caller did not load. Make one with `docs::create` only
  (TCK-xrwq): `docs::read`'s rule cannot judge a path git does not know yet.
  To git a path is a pattern: `ls-files` for what is there
  (`--literal-pathspecs`), `check-ignore --no-index -- ./path` for what is not.
- What the page of a document shows as a link decides which ignored files are
  served (TCK-tgxb). `doc_links.rs` (pulldown-cmark) must not see a link where
  the page (remark, `render.ts`, `docLinks.ts`) shows none: a change of either
  side or a new version of a parser gets a row in
  `spa/tests/fixtures/doc-links.json`. Known and accepted: pulldown-cmark reads
  an indented line or an HTML tag right under a table as a row of it, and a
  definition right under an empty task item as one.
- A conflict record is one counted conflict: a pass reports a file once
  (`sync::conflict_count`). Take a conflict path apart with
  `sync::resolve::conflict_place`; an asset's file is one directory deeper.
- An asset's bytes are served by one core (`serve_asset` in `server/api.rs`);
  a new route to them goes through it, or its headers drift.
- A ticket's first comment can trip git's `CONFLICT (file location)` when
  the other clone renamed the directory: git already moved the file; `git
  add` and commit is the fix.
- The first mutating `ticket sync` (or theme op) writes `_themes/` (one file
  per theme). Tests listing the task dir filter `_themes` out; two-clone
  harnesses run a `sync` before the seed commit.
- `ticket init` writes `_templates/` into an empty task dir (TCK-e97g): tests
  counting or listing the task dir filter it out too. And a spec of headings
  alone is no spec: a fixture that needs one writes a sentence.
- Link and tombstone imports diff against the last *generated* lines
  (`mirror_lines`). To simulate a database-side change the file has not
  caught up with, write through the store (`Store::link_add`); rewriting a
  file to older generated bytes reads as a removal.
- A purged id coming back (a stale branch) is a conflict until
  `--keep-file` or `--keep-db`.
- Byte-identical reverts to an earlier generation are *regressed*, not
  imported: change a second field or resolve with `--keep-file`. A history
  log that drops an entry is regressed too, or diverged when it also adds
  one. An entry the fold collapsed does not count (`history_verdict`): its
  line is still in the file, or a pull brought another clone's fold
  (`git_state::pulled_since`, from the reflog).
- FTS correctness rides the store helpers; `sync --reindex` repairs a
  stale index.
- A `mirror_state` path that ends in a mirror file's name may be an asset
  of that name (`…/assets/report.md`): match rows with
  `mirror::is_ticket_file`, never `ends_with` (TCK-z7vr).
- `mirror_state` prefix queries lead with a primary-key range
  (`path >= ?1 AND path < ?2`, `prefix_upper_bound`) and keep `substr` as
  the exactness check. `substr` alone scans the table, `LIKE` mis-matches
  `_`. A per-ticket loop over the task dir uses one `DirIndex`
  (`mirror/mod.rs`) for the pass, never `scan_owned_dirs` per ticket
  (TCK-stcf: adopt-all was quadratic).
- `questions.md` is local and git-ignored (TCK-h33c): absent is normal
  (never `missing`), and git leaves it behind when it moves or deletes a
  ticket directory. A directory holding only `questions.md` is a husk
  (`mirror::is_view_husk`): locators, the duplicate check and the purge
  pass skip it, the next regeneration sweeps it. Test helpers that find
  "the" `<ID>-*` directory right after a `git merge` must skip husks.
  Tests counting task-dir entries must allow init's `<task_dir>/.gitignore`.
- `--keep-db` archive names contain `:` (fine on unix, hostile on
  Windows). Nothing prunes `lost+found/`.

## Git integration

- Read HEAD from `.git` files only (`project/git_state.rs`,
  `worktree::git_dirs`); never a git subprocess on a hot path.
- `ticket sync` runs inside `checkout::deliberate()` and ends with
  `record_reconciled`. Write `mirror_meta` only when a value changed, or the
  SSE watcher announces a bookkeeping-only commit as a `gap`.
- The check pass only reads files whose mtime is more than 2 s past their
  generation, and git stamps what it rewrites with the wall clock. Real-git
  tests call `common::mtime::forward(<task dir>)` right after a checkout,
  merge, pull, stash or reset (unchanged bytes are skipped by hash, so
  counts hold); `scripts/e2e-loop.sh` uses `touch -t`. Never sleep it out.
- A test needing git or python3 calls `common::require_tool` (git:
  `require_git`): a missing tool panics, `TICKET_TEST_SKIP_<TOOL>=1` skips
  with a `skipping:` line. Never a silent early return.
- `.gitattributes`: only the `# >>> ticket` … `# <<< ticket` block is
  ours. A new mirror file that git merges its own way adds its line in
  `managed_lines`; re-running
  `ticket init` installs it.
- The merge driver registers only from the real binary
  (`project::git_driver::declare_binary` in `main()`); in-process
  `init_with` reports `skipped`. Binary-level tests that `init` in a git
  repo therefore merge with the driver. To get plain git's conflict, remove
  the whole section (`git config --local --remove-section merge.ticket`):
  a `merge.ticket.name` without its `driver` line is fatal to git.
- The driver's own subprocess is `git merge-file` via
  `mirror::git::run_plain` (no lock, no retry). Two different titles rename
  the directory on both sides — a git rename/rename conflict before the
  driver runs — so same-field conflict tests use a scalar like `release`.

## Mirror lock

1. Never unlink `.ticket/ticket.db-mirror.lock`.
2. Take it before any SQLite write transaction, never inside one
   (debug-asserted).
3. Never hold it across a human prompt: use `MirrorLock::released`
   (`$EDITOR`, the sync picker) and re-check after reacquiring.
4. Release with an explicit `unlock`, not just `close`: a child forked by
   another thread may hold a duplicate descriptor.
   For the same reason a SIGKILLed holder's lock can outlive it by a few
   milliseconds when it dies while spawning git: the child has the
   descriptor until its exec (close-on-exec). A test that kills a holder
   waits for it to be parked first (`spawn_parked_holder`).

## Streams

- The `plan_*` tables (they keep the old name) are never mirrored: stream
  writes take no mirror lock, run no import pass and regenerate nothing. Never
  derive a `blocks` link or a rank from a stream's `after`.
- States are computed on read (`streams::streams_view`); never store one.
- Any code that re-keys ticket ids must re-key `plan_items.ticket_id` too.

## Claim leases

- `tickets.claimed_at`, `lease_ttl` and `lease_expires_at` are database-only
  and outside the revision. Only `update_ticket_tx`, the claim core and
  `store/leases.rs` write them; anything else that changes an assignee goes
  through `update_ticket_tx`, so that the lease ends with its holder.
- A heartbeat moves nothing a revision covers: code that detects changes by
  revision (the SSE watcher) must compare the lease too.
- A test ages a lease with `clock::advance_for_tests` in process, and with an
  UPDATE of `lease_expires_at` for spawned binaries. It never sleeps.

## Server and SPA

- Project-scoped API paths are written project-relative (`/api/tasks/…`)
  in `spa/src/api/*` and prefixed by `projectApiPath` alone; a URL the
  browser loads itself (`<img src>`, `<a href>`) must be built through it
  too (`assetBytesUrl`), never spelled by hand. Rust tests spell the full
  `/api/projects/<CODE>/…` path; vitest mocks match on `apiUrl(input)`
  (`tests/helpers.ts`), Playwright mocks on `**/api/projects/*/…`.
- Every project-scoped SPA query key goes through `projectKey(code, path)`
  (`spa/src/state/queries.svelte.ts`); a key that bypasses it passes
  cold-load tests and shows another project's rows after a warm switch.
- The global routes `/api/questions`, `/api/lookup` and `/api/events` are
  spelled like project-relative paths: fetch them with `globalRequest`, and never key
  them with `projectKey`.
- A qid names a question only inside its project (legacy ids repeat across
  projects). Anything that outlives one project's page (drafts, seen stamps,
  undo, selection, `data-qid` lookups) is keyed by `questionKey(project,
  qid)` (`lib/questionKey.ts`) and writes with an explicit project code,
  never with the active route's.
- A hand-written HTTP client must send `Host: 127.0.0.1` (`server/guard.rs`
  refuses a request without one). Vite's string proxy shorthand
  (`'/api': 'http://…'`) implies `changeOrigin: true`, which rewrites `Host`
  but not `Origin`, so every write through it is a 403: keep the object form.
- The SPA also runs under a listed host name over plain http (SPEC §7
  `allowed_hosts`), which is not a secure context: no `navigator.clipboard`,
  `crypto.randomUUID`, `crypto.subtle`, service worker and the like. Copy with
  `copyText` (`lib/clipboard.ts`), inside the gesture; an API of that kind
  needs a fallback. `e2e/allowed-host.mobile.spec.ts` runs there.
- Never open a project's database file outside SQLite in a process that
  has it open (`File::open`, `fs::copy`): closing any descriptor on it drops
  all of the process's POSIX locks on it. `fs::metadata` is fine.
- When a view is stale because the server announced nothing, extend the
  server's watcher fingerprints rather than adding client polling.
- A surface with single-key shortcuts of its own carries `data-own-keys` and
  `onkeydown={ownKeys}` (`lib/ownKeys.ts`); a page-wide capture handler must
  skip `[data-own-keys]`.
- A menu, popover or sheet opened from the detail sidebar is portalled: the
  sidebar is a sticky scroller (it clips and stacks), and `.decide-page` is a
  size container, which makes `position: fixed` relative to it.
- A layout breakpoint asks `lib/layout.svelte.ts` (`layout.under(px)`), not a
  `@media (max-width)`: the sidebar takes 52 or 208 px of the window. Media
  queries stay for touch and the phone (48rem). Don't import
  `svelte/reactivity/window`: it calls `matchMedia` at import, which jsdom lacks.
- A Bits menu's focus scope mounts again a frame after the menu opens, and
  whenever its content's props change: the open auto-focus runs again and
  undoes a key pressed in between, and the close one takes the focus out of
  an open menu. Let the first open through, and the close only when the menu
  is closing (`ProjectSwitcher.svelte`).
  A popover's does too: a prop of its content that reads a fetched row takes
  the focus from whoever types in it, at every refetch. Read such a prop from
  a `$derived` string (`CommentableDoc.svelte`).
- A Bits dialog misses the first tap outside on a touch screen: its overlay
  closes it on `click` too (`Sidebar.svelte`).
- A Bits menu trigger opens on a touch's `pointerup`; the tap's `click` then
  hits whatever opened under the finger. A bottom sheet opens on the `click`
  (`AssetMenu.svelte`). Only Playwright's `tap()` shows it, never `click()`.
- A post-render markdown pass (`mermaid.ts`, `embeds.ts`) adds no text nodes:
  labels are attributes drawn by CSS (`content: attr(…)`). The leaf map and
  the comment anchors count every text node.
- A pass that SPLITS text nodes (`ticketRefs.ts`, the overlays) returns the
  leaves with each piece registered again, and the next one works on those.
- The documents' render effect replaces the whole document, and with it the
  reader's selection. A refetch brings equal answers in new objects (arrays,
  Maps): what that effect reads goes through `lib/steady.ts`.
- Change a textarea's text through `lib/textInsert.ts` (`execCommand`):
  assigning `value` drops the native undo stack.
- An `InsertSurface` names a draft, never a textarea: an upload may finish
  after the tab changed, and its `read()` is null once the draft is gone.
- A Bits dialog closed within a frame or two of its opening leaves its
  outside-press listener on the document for good. The press that opens the
  next dialog, at any later time, then runs the old one's `onOpenChange` some
  10 ms after it: a closed dialog must ignore it (`AssetViewerDialog.svelte`).
- A query entry's `mounted` is one flag per key: only the view that owns the
  entry sets it. A popover over the same data fetches for itself.
- `history.back()` is asynchronous: a `pushState` before its `popstate` is
  undone by it. A step that can follow a close waits (`lib/peek.svelte.ts`).
- What goes into `history.pushState`/`replaceState` is cloned, and a `$state`
  proxy cannot be: the call throws. Keep it in `$state.raw` (`router.from`).
  jsdom does not clone, so a unit test proves it with `structuredClone`.
- A navigation may have to ask first (`router.leave`), so it has not happened
  when the call returns: what must follow it goes in as `then`
  (`router.go(path, then)`), never on the next line.
- A deferred write (an undo window) lives at module level, keyed
  `projectKey` + id, hides by that key, and is sent with `keepalive` on
  `pagehide` and when its owner goes.
- Copy is sentence case; buttons use `.tk-btn` plus one variant
  (`tokens.test.ts` pins the rules).
- Playwright serves its own hermetic world on port 7879 and never reuses a
  server already there; a busy port fails the run.
- Fixture specs use `useProject` (`spa/e2e/fixture.ts`: port 0, scrubbed
  env — every inherited `TICKET_*` dropped, HOME / registry / models in a
  temp world). Never spawn `ticket serve` or pass `process.env` from a spec.
- No `waitForTimeout` in e2e: await a positive condition, or prove "nothing
  happened" with `trackWrites` + `settle`; `page.clock` for debounces. A
  wait that cannot be converted carries `// wait-ok: <reason>`.
- CDP's `encodedDataLength` runs late and a cancelled request never reports
  its last chunks; bytes a page got are the sum of `dataLength`.
- A release build compiled before `just spa` embeds the placeholder;
  `build.rs`'s `TICKET_SPA_STAMP` fixes rebuilds (a changed dist recompiles
  the crate), `TICKET_REQUIRE_SPA=1` catches it.

- **The index is written behind the watchers' backs** (TCK-1qaa, ADR 0006):
  the indexer's commits move `data_version` like any other. A new
  fingerprint in `events.rs` has to keep an index-only commit silent
  (`IndexPrint`), or every indexing pass makes every page refetch.
- A debug server takes its embedding model from the JSON file
  `TICKET_TEST_EMBED_MODEL` names (`tests/common/model.rs`); release builds
  ignore it. Tests index the committed fixture and never reach the network.

## macOS menubar app

- **launchctl's exit codes say little.** `bootstrap` fails with 5 for "already
  loaded", a bad plist and a missing one alike, and succeeds for a missing
  *program* (which then fails with exit code 78); `bootout` of what is not
  loaded is 3, `print` of it 113. Ask `print` what is so, and read an
  unknown answer as unknown.
- **`bootout` returns before the process is gone.** Stopped means: not loaded
  *and* the pid is dead. Until then the old server still answers on the port
  and looks like a foreign one.
- **Whose server it is** is a fact about sockets (libproc: does the job's pid
  hold the listener?), never an inference from timing.
- **`last exit code` disappears after a signal:** `print` then has `last
  terminating signal` instead. `runs` counts launches, so it also shows those
  between two looks.
- **`SuccessfulExit` implies `RunAtLoad`**; the plist's directory is the login
  switch. The running job does not care where the file went.
- **launchd's environment has no shell exports** and PATH
  `/usr/bin:/bin:/usr/sbin:/sbin`; its soft limit of open files is 256.
  `TICKET_PROJECT=""` is an error in `ticket`, so a variable set with
  `launchctl setenv` is removed with `/usr/bin/env -u`, not blanked.
- **launchd opens the log with `O_APPEND`**, so truncating it in place is
  safe; renaming it is only safe while the agent is not loaded.
- **Staleness by inode:** `cargo install` replaces the file, whose mtime can be
  older than the server's start. `PROC_PIDREGIONPATHINFO` names the file a
  process runs even after that.
- **`MenuBarExtra`** drops its label's accessibility modifiers and has no
  tooltip: both go on the `NSStatusBarButton` (the label on its *cell*).
  Menu `Section`s draw a separator on each side, two in a row draw two.
- **`.terminateLater` waits in a nested run loop**, which serves no main-queue
  block (so no main-actor task) when it was entered from one: terminate from
  `RunLoop.main.perform`.
- **Do not judge an `.icns` by `iconutil -c iconset`:** that direction gets the
  colour of half-transparent pixels wrong at 16 and 32 px (a bright rim). Draw
  it with AppKit instead.
- **`URLSession.shared` writes caches** under the real `~/Library` even from a
  test: ephemeral sessions only.

## Environment

- `~/.cargo/bin` is not on the non-interactive PATH:
  `export PATH="$HOME/.cargo/bin:$PATH"`.
- node comes from nvm: `source ~/.nvm/nvm.sh && nvm use default --silent`.
  npm installs stay inside `spa/`.
- Clippy gate form: `cargo clippy --all-targets -- -D warnings` (`-D` must
  follow `--`).
- After a toolchain update `cargo fmt --check` may flag untouched files:
  run `cargo fmt` and commit the reflow as its own chore.
- clap: global flags need `global = true`; `task <ID> …` uses an
  `external_subcommand` capture plus a second parse; keep `wrap_help` off
  for byte-stable help. Parse with `try_parse`, never `parse()`/`.exit()`:
  clap's own exit 2 would overlap needs-attention, so every parse failure
  goes through `cli::exit_on_parse_error` (usage → exit 1, `usage`
  envelope under `--json`; help/version untouched, TCK-pcmt).
- `tracing-subscriber` needs `default-features = false, features =
  ["env-filter", "fmt"]`; logging is silent unless `RUST_LOG` is set.
