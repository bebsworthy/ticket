# Architecture

How `ticket` is built: the mental model, where code lives, the flows that
cross modules, and the invariants every change must keep. The behavioral
contract is [SPEC.md](SPEC.md); engineering rules and gotchas are in
[CONVENTIONS.md](CONVENTIONS.md); build and test workflow is in
[DEVELOPMENT.md](DEVELOPMENT.md) and [build.md](build.md).

Facts with a source of truth in code (CLI tree, schema DDL, routes, perf
numbers) are pointed at, not copied. Each Rust module's `//!` header
describes it in detail.

## 0. The system in one page

`ticket` is one Rust binary. Each project has a SQLite database in
`.ticket/` and a markdown mirror (default `docs/tasks/`) that is committed
to git. The CLI and the web server are two front ends over the same cores.
Everything is local; the only network use is the optional one-time
download of the embedding model, by `ticket index build` or a button in
the web UI.

```
┌─ interfaces ──────────────────────────────────────────────────────────┐
│  cli/      clap tree — frozen contract (SPEC §6); payloads via stdin  │
│  server/   axum on 127.0.0.1: JSON API + SSE + the embedded SPA       │
│  skill/    `ticket skill install` → SKILL.md + AGENTS.md/CLAUDE.md    │
│  mirror/merge.rs  git's ticket.md merge driver (hidden `merge-file`)  │
└───────────────────────────┬───────────────────────────────────────────┘
                            ▼   both front ends call the SAME `*_with` cores
┌─ cores ───────────────────────────────────────────────────────────────┐
│  task/  theme/  comments  questions  assets  brief  search  streams   │
│  project/  embed/ (feature `embeddings`)                              │
└───────────────────────────┬───────────────────────────────────────────┘
                            ▼
┌─ persistence ─────────────────────────────────────────────────────────┐
│  store/    SQLite (WAL) + FTS5 + mirror bookkeeping — ALL SQL here    │
│  mirror/   DB → files (atomic writes), files → DB import, git moves,  │
│            the cross-process mirror lock                              │
│  sync/     `ticket sync`: audit, heal, conflict resolution            │
└───────────────────────────────────────────────────────────────────────┘
```

Invariants:

1. **SQLite is authoritative; the mirror is a projection.** Every mutation
   first imports files that changed on disk, then writes the database, then
   regenerates the affected files atomically (temp file + rename). A hand
   edit is never silently destroyed: it imports, or it is a conflict.
   The project's documents (SPEC §7 "Documents") are the opposite: the files
   on disk are the authority, and neither the database nor the mirror holds
   anything of them. What may be read of them is decided in one place,
   `docs::read_from` (the path rule in `docs.rs`), and what may be written in
   `docs::write`, which is built on it, and `docs::create` (the rules of a
   path that is not there yet); no route and no command opens a project file
   around them. The comments on them (SPEC §4.8) are in one
   committed log, `<task_dir>/_docs/comments.jsonl`, which is the authority
   too: folded on read, with no rows and no import, so nothing brings a lost
   log back.
2. **Frozen surfaces.** The CLI tree and help text, the markdown output
   (`MD_FMT_VERSION` + golden files), the JSON envelope `{"ok":bool,…}`
   and the exit codes (0 ok · 1 error · 2 needs attention). Changing any of
   them is a contract change.
3. **Migrations are append-only.** No destructive DDL; the version is
   `STORAGE_SCHEMA_VERSION` in `consts.rs`, applied by `store::migrate`.
4. **All SQL lives in `src/store/`.** The FTS index and mirror bookkeeping
   ride the store helpers; a raw SQL write goes unindexed.
5. **CLI and server are one engine.** HTTP handlers call the CLI's `*_with`
   cores on `spawn_blocking`; `tests/server/parity.rs` checks they agree.
6. **The SPA is a build artifact** in the gitignored
   `crates/ticket/spa/dist/` (ADR 0004; `just spa`). Release embeds it
   (`build.rs`'s stamp keeps the embed fresh), debug reads it from disk.
   `cargo build` never needs node: without the dist the binary serves a
   compiled-in placeholder page; release and CI build the SPA first and
   assert it with `TICKET_REQUIRE_SPA=1`.
7. **No panics on CLI paths.** Errors flow through `TicketError`
   (`error.rs`: NotFound · Conflict · Invalid · Storage · Io ·
   NotImplemented).
8. **Embeddings are optional.** The default build has none of their
   dependencies; `index`/`similar` are hidden and answer with a rebuild
   hint (exit 1). The similarity routes exist in every build and fall
   back to FTS ranking (`data.engine: "fts"`), with the reason
   (`data.reason`). The index is a derived cache (GATE-3): writing it
   touches no ticket row, mirror file or project event.

## 1. Concepts

- **Project** — a root with `.ticket/{config.toml,ticket.db}` and a task
  dir. Resolved from `--project` / `TICKET_PROJECT`, else by walking up from
  the CWD. A linked git worktree resolves to its main checkout's project,
  so all worktrees share one database and the mirror is written in the main
  checkout (`project/worktree.rs`; `TICKET_WORKTREE=local` opts out). The
  global registry `~/.config/ticket/projects.toml` (`TICKET_REGISTRY`
  overrides) lists projects; shortcodes are unique in it.
- **Ticket** — id `PRJ-mapk`: a random suffix of the 22 letters of lowercase
  Crockford base32, at least 4, growing with the project (`ids.rs`). Ids from
  before TCK-xm9z mix letters and digits (`PRJ-k3v9`), never all digits. Old sequential ids (`PRJ-0042`) survive as aliases that every
  core resolves first (`Store::resolve_ticket_id`, whole ids only: the `cmd_*`
  wrapper of a read turns the start of an id into the id before its core runs,
  `read_id.rs`). Fields: title, status
  (`idea|backlog|todo|doing|done|canceled`), theme, release, assignee,
  description, spec, status history, board rank, timestamps and a
  **revision**: a composite content hash over everything importable
  (`hashes.rs`), used to detect stale writes and stale embeddings.
- **Links** — `blocks` (cycles allowed, warned), `related` (symmetric),
  `parent` (one per ticket, cycles refused; `children` derived). The
  advisory parent-status rule lives in `task/parent.rs`.
- **Readiness** — can this ticket start now: no open blocker (its own or
  an ancestor's), no open `blocking` question, no assignee (an expired
  lease is none). One rule
  (`store/readiness.rs`, SPEC §4.4) for `next`, `next --stream`, `stream`,
  `ready` and the web UI's Ready filter and marks; advisory, it never refuses a write (starting a blocked
  ticket warns: `open_blockers`). A todo ticket without
  a spec is ready and flagged (`Ticket::todo_without_spec`; a skeleton, `skeleton.rs`, is no spec).
- **Templates** — the files of `<task_dir>/_templates/` a new ticket can start
  from (SPEC §4.9), read when used; the ticket keeps no tie to one.
- **Board order** — `card_rank`, a lexicographic key per open column
  (`store/rank.rs`). It is the priority order (`list`, `next`, `order`) and
  is deliberately not part of the revision.
- **Comments and questions** — comments anchor to a span of the
  description, spec or report and re-anchor when the text moves (ADR 0001).
  Questions run `open → answered → resolved` (`reopen` goes back; `edit`
  rewords an unresolved one in place; until resolve the human can
  `unapprove`/`unanswer`, or flag an open one `clarify` for the agent).
  Both are
  stored as an append-only event log per ticket (`discussion.rs`); the
  database rows are a cache of the log's fold. Ids are random (`c-…`,
  `q-…`).
- **Reason notes** — why a status changed: `status.note` events of the same
  log, joined to `status_history` on read (`status_notes.rs`), in no table of
  their own and not part of the revision.
- **Themes** — a managed registry of slugs; tickets reference them.
- **Assets** — files attached to a ticket. The bytes live only in the
  mirror (`<dir>/assets/`); the metadata (id, name, caption, sha256 of every
  version) is an event log like the discussion's (`asset_log.rs`), and the
  database row a cache of its fold. The mime is local, detected from the bytes.
  A replace or a rename keeps the id; `assets/<name>` resolves current names,
  then former ones (`FoldState::resolve_name`).
- **Actor** — who made a write (`actor.rs`): `TICKET_ACTOR`, else `git
  config user.name` (suffixed with the worktree name in a linked worktree).
  An agent's write reads `agent:<name> for <that human>`: the name comes
  from `TICKET_AGENT` or a marker its harness sets; the server never looks.
  Recorded on status-history entries, discussion events and assignees.
- **Leases** — an optional time limit on a claim (SPEC §4.1): three
  `tickets` columns that are database-only and outside the revision, so a
  heartbeat moves no file. `update_ticket_tx` (`store/tickets.rs`) ends one
  with the holder or with doing; the claim core and `store/leases.rs` set
  it; `store/readiness.rs` and `Lease::expired` judge it on read.
- **Changes and marks** — `ticket changes` and the web UI's "Since your last
  visit" compare the tickets with a baseline (`changes.rs`): the mirror files
  of a commit, what is stamped before a date, or the state a reader saved
  (`change_marks`, database only). Nothing is recorded per change: the facts
  are the status entries, the discussion events and the rows themselves.
- **Activity** — who did what, newest first (`activity.rs`): the same facts,
  read per request and never stored. A page finds every fact of the project
  without its payload, orders them, and reads only its own in full.
- **Streams** (work streams) — one set per project, database only: named,
  ordered lists of tickets with `after` dependencies, for parallel
  implementers. Advisory: they never change a ticket, link or rank. All
  states are computed on read (`streams.rs`). The tables keep the older
  `plan_*` names; an SSE connection is an "event stream".

## 2. Component map

Rust, `crates/ticket/src/`:

| Module | Purpose |
|---|---|
| `main.rs` · `lib.rs` | parse → dispatch → render → exit code |
| `cli/mod.rs` | the clap derive tree (SPEC §6) |
| `envelope.rs` · `render/` | JSON envelope; `Advice` is the one shape for advice with a kind (`data.warnings[]` objects, SPEC §4.4) · the markdown output contract |
| `error.rs` · `tty.rs` · `clock.rs` · `consts.rs` | error model · TTY detection · `now_utc()` · versions and layout names |
| `ids.rs` | ticket-id rules: suffix length, shapes, parts, case, directory names |
| `read_id.rs` | the start of a ticket id (SPEC §6 "Part of an id"): `read` resolves it for the `cmd_*` wrappers of reads, the only caller of `Store::resolve_read_id`; `suggest` says what one may mean when a write refused it |
| `status_notes.rs` | reason notes on status changes: the text rule, and which history entry a note is shown on (worked out on read) |
| `hashes.rs` | document hashes and the composite revision |
| `actor.rs` · `lease.rs` | actor resolution and validation · how long a claim's lease runs (`--ttl`, `claim_ttl`) |
| `eventlog.rs` | the event-log core all logs share: line codec, content-addressed `eid`, hybrid clock, derived ids |
| `discussion.rs` · `asset_log.rs` · `doc_comment_log.rs` | the comment/question log · the asset log · the log of the comments on documents: their ops and folds, pure |
| `model/` | typed entities, the status-history fold |
| `task/` | `task …` commands and `list`; `order.rs` (`order`, `next`, `ready`); `parent.rs` (parent-status rule); `history.rs` (`GET /api/projects/{CODE}/history`); `patch.rs` (`desc\|spec\|report patch`: parses blocks or a diff, applies them to a text) |
| `comments.rs` · `questions/` · `assets.rs` · `brief.rs` | comment engine and re-anchoring · question loop (`markdown.rs`: the markdown input parser; `images.rs`: local-image upload; `inbox.rs`: the cross-project list behind `GET /api/questions` and `project questions`) · asset commands · agent briefing |
| `search.rs` · `lookup.rs` | FTS5 search · tickets and questions by the ids in a text (the rules behind `GET /api/lookup`) |
| `query/` | the query language (SPEC §6 "Query"; read only): `keys.rs` the one list of keys behind the parser, the help, the errors and the web table · `parse.rs` a text to typed terms with their places, pure, no recursion · `eval.rs` what each term keeps, over sets of ids · `tree.rs` the matches by parent |
| `activity.rs` | the project's activity (read only): the status histories and the three logs as entries, one total order, cursors |
| `changes.rs` | what changed since a point: the baselines, the one `diff`, the marks, the web panel's two calls |
| `doc_comments.rs` | comments on documents: the log file (read, locked append), the cores, where each is now (`Places::locate`), `doc comment …` |
| `docs.rs` | the project's documents: the list git sees, `[docs] exclude`, `read_from`, the one path rule (`read` without its exception for ignored files a document links to, `ignored_links` what that opens), `write`, the one place that changes one (compare-and-swap on the hash, temp file and rename), and `create`, the one place that makes one (its own path rule, asked twice; a rename that replaces nothing) (no store, no project lock) |
| `doc_links.rs` | where a document's links and images lead, for that exception: what the page shows as a link (`pulldown-cmark`, pinned to the web UI's renderer and `docLinks.ts` by `spa/tests/fixtures/doc-links.json`); pure |
| `doc_text.rs` | the bytes of an edited document: what the canonical text does not show (BOM, line endings, the end of the file) kept line by line; pure |
| `streams.rs` | the work streams: parser, validation, computed view, commands, `next --stream` |
| `theme/` | `theme …` commands |
| `templates/` | ticket templates: reads `<task_dir>/_templates/` (no table, no mirror), their problems, `template …` commands, `install`; `builtin/` the three shipped ones |
| `skeleton.rs` | is this text only comments, headings and empty list items? — and the HTML-comment scan the chunker shares; pure |
| `project/` | `init`, `config.toml`, registry, resolution; `worktree.rs` (linked-worktree detection); `git_state.rs` (HEAD fingerprint read from `.git` files); `managed_block.rs` (the shared `# >>> ticket` block upsert); `gitattributes.rs` (the managed `.gitattributes` block); `gitignore.rs` (the managed `.ticket/.gitignore` and `<task_dir>/.gitignore` blocks); `git_driver.rs` (merge-driver registration) |
| `mirror/mod.rs` | DB → files: render and atomic write, directory renames |
| `mirror/import.rs` | files → DB: parse `ticket.md`/`spec.md`/`report.md`, decide import vs conflict |
| `mirror/eventlog.rs` | `discussion.jsonl` and `assets.jsonl` on disk (one generic over the op type): set comparison, replay, append |
| `mirror/themes.rs` · `mirror/purged.rs` · `mirror/assets.rs` | `_themes/<slug>.toml` · `_purged.log` · asset reconcile (`plan` reads, `reconcile_one` applies; `settle_names`: two live assets on one name) |
| `mirror/checkout.rs` | branch switches and pulls: the pre-mutation check, the pause |
| `mirror/merge.rs` | the `ticket.md` git merge driver |
| `mirror/lock.rs` · `mirror/git.rs` | cross-process mirror lock · the one way to spawn git (`run` under the lock; `run_plain`, `run_plain_bytes` and `read_blobs` without, for reads) |
| `mirror/duplicates.rs` · `mirror/board.rs` | two directories with one id · retiring the old `_board.md` |
| `sync/` | `ticket sync`: audit + heal (`mod.rs`), `--keep-file`/`--keep-db` (`resolve.rs`; an asset's file: `asset_conflicts.rs`) |
| `store/` | all SQL, one file per table family; `schema.rs` holds the migrations; `readiness.rs` the one rule for what can start; `leases.rs` the claim leases; `changes.rs` the tickets in one snapshot and the marks; `activity.rs` what the activity reads; `query.rs` what a query reads; `lookup.rs` tickets and questions by a whole id or its start; `reader.rs` the read-only handle and the change probe of the cross-project routes; `dev_guard.rs` keeps a debug build from migrating its own checkout's tracker |
| `server/` | `mod.rs` (serve, port, browser open) · `guard.rs` (the `Host`/`Origin` check in front of every route) · `unread.rs` (reads out a body the answer did not wait for) · `allowed_hosts.rs` (the user's extra host names, `~/.config/ticket/serve.toml`) · `api.rs` (`/api/*`: the route table, the `ProjectPath` extractor) · `events.rs` (a project's SSE hub and watcher) · `readiness.rs` (what holds a ticket back, added to the board's, ticket's and streams' answers) · `inbox.rs` (`GET /api/questions`, and reading every project at once) · `lookup.rs` (`GET /api/lookup`) · `docs.rs` (the document and document-comment routes; the project mutex is held to copy where things are and to append to the log, never for git or a document, read or written) · `feed.rs` (`GET /api/events`, the cross-project feed and its one watcher) · `similarity/` (typed queries, the index job, and the background indexing; `engine.rs` with the `embeddings` feature, `none.rs` without) · `assets.rs` (SPA files, the no-SPA placeholder; `crates/ticket/build.rs` stamps the release embed) |
| `skill/` | `skill install|uninstall`; the shipped `SKILL.md` |
| `embed/` | feature `embeddings`: model download and pin, chunking, runner, `index`, `similar` |

SPA, `spa/` (Svelte 5 + TypeScript + Vite):

| Area | Purpose |
|---|---|
| `src/api/` | typed fetch clients, envelope unwrapping; `projectApiPath` (`envelope.ts`) is the one place that prefixes `/api/projects/<CODE>`, `globalRequest` the one way around it (`/api/questions`, `/api/lookup`) |
| `src/state/queries.svelte.ts` | the query cache; every project-scoped key goes through `projectKey(code, path)` |
| `src/events/` | SSE subscription → cache invalidation: `ProjectFeed`, and `GlobalFeed` (every project, open on `/q` only; never both) over one connection lifecycle |
| `src/routes/` | `Root` (shell, router) · `TicketViews` (the host of `Board` — board and list —, `History` — the timeline — and `Streams`: one filter row, mounted once per project) · `Detail` · `Questions` and `AllQuestions` (one project's rows, every project's: both hand them to `components/QuestionsInbox.svelte`) · `Activity` · `Themes` |
| `src/lib/` | domain logic: board model and filters, editor, palette, comment doc model, relations, questions, router, themes |
| shell | `App.svelte` (the sidebar beside a `.column` of banners and `main`, on every route but the picker), `components/Sidebar.svelte` (sidebar, rail, phone row and panel), `ProjectSwitcher.svelte` (the project menu), `ThemeToggle.svelte`, `Icon.svelte`; `lib/layout.svelte.ts` (the fold choice, phone or not, and the room a page has: `layout.under`, `underRem`, `docks`) |
| list drag | `lib/listDrag.ts` (where a dropped row lands, and the edge scroll; pure). `routes/Board.svelte` owns every drag, the lanes' and the list's, and says what is under the pointer |
| ticket views | `lib/ticketViews.svelte.ts` (the shared filters and each view's options: the URL landed on wins, links are built from here; `originOf`, `projectPath`, `newTicketIn`), `lib/sharedFilters.ts` (their URL form), `lib/findText.svelte.ts` (what the find field filters by: words in the page, or a query and the server's last good answer), `lib/query.ts` (is a text a query, and what is sent), `lib/lastView.ts` (the remembered view), `components/FilterBar.svelte`, `QueryHelp.svelte` (the table of keys, `lib/queryKeys.json`) and `TimelineOptions.svelte`. `router.onRoute` runs before anything renders or handles the navigation; `router.from` is a ticket page's origin, so whatever writes a history entry keeps `history.state` |
| leaving unsaved text | `Detail` and `ProjectDocs` give `router.setLeaveGuard` the question to ask (or null; it is told the path a move goes to); `router.leave(run)` runs the move or parks it in `router.leaving`, which `components/LeaveDialog.svelte` (one, in `App`) asks about and `router.answer` settles; `router.ask` is the question of a page about itself (the ticket's document tabs, Edit and Done of a project document) |
| `src/lib/markdown/` | the tracked by-construction markdown renderer (`render.ts`, no innerHTML) and the post-render mermaid pass (`mermaid.ts`, a lazy chunk graph; see docs/build.md; `renderDiagram` renders one diagram for the asset viewer and the embeds) and asset-embed pass (`embeds.ts`: `render.ts` marks what resolves to an asset, the pass adds images, diagrams, cards and chips, no text nodes) |
| changes | `routes/TicketViews.svelte` owns the one `/api/changes` query and the button; `components/ChangesPanel.svelte` the list and "Mark as seen"; `lib/changes.ts` the lines and what is the reader's own; `lib/changesPanel.svelte.ts` whether it is open, kept over a visit to a ticket |
| activity | `routes/Activity.svelte` (the filters, how much is shown), `lib/activity.ts` (entries as rows: the sentences, one write as one row, the reader's days; pure), `api/activity.ts` (the newest N entries, over the pages) |
| ticket references | `lib/markdown/ticketRefs.ts` (which ids count; the pass that turns them into chips on the renderer's leaves, before the comment overlays), `lib/ticketRefs.svelte.ts` (`useTicketRefs`, called by `MarkdownView` and `CommentableDoc`: what the mounted texts name, one `/api/refs` query per project), `components/TicketRefMenu.svelte` (the link menu, one in `App`, opened through `lib/refMenu.svelte.ts`). Hosts pass `refs` down; a text without it has none |
| palette | `components/CommandPalette.svelte`: one keyed list of rows in `sections` (a new kind of result is a section of its own); `lib/paletteCommands.svelte.ts` the commands, `api/lookup.ts` the ids, `lib/paletteLookup.ts` which queries may hold one |
| documents | `lib/documents.ts`: the description, the spec and the report, in order, with their names. `Detail` makes everything it needs per document from that list (`perDocument`: the content query, the `EditorPane`, the insert surface, the tab), so a fourth is an entry there |
| project documents | `routes/ProjectDocs.svelte` (one page per project for all of `/:code/docs…`), `components/projectDocs/` (tree, document, folder, file, empty), `lib/projectDocs.ts` (tree, folder pages, filter; pure), `lib/projectDocs.svelte.ts` (the list query and its polling, the open folders), `lib/docLinks.ts` (where a link or image of a document leads; pure), `lib/docPage.ts` (those hooks for a page), `lib/docScroll.ts` (fragments). Editing: `ProjectDocsFile` has the pane (`lib/editor.svelte.ts`, the ticket editor's, which keeps the text a draft was made from), the save and the refresh; `ProjectDocsEditor` is its page. A new one (`?new`, no part of the route): `ProjectDocsNew` around the same editor, `lib/newDoc.ts` (the path folder and name make, and what speaks against it; pure). `components/SourceEditor`, `EditorActions` and `StaleNotice` are shared with `Detail`. Comments: `CommentableDoc` serves both a ticket's document and a project's; `lib/commentSubject.ts` says whose text it is and where its comments go, `lib/markdown/source.ts` renders a dense document as source, and `CommentRows`, `CommentFilterSelect`, `ThreadsChip`, `CloseNote` are shared. `CommentableDoc` gets the file's `hash` as `revision`: a span is added to that text only, and `sameSpan` says when a newer text still has it. `lib/markdown/`: `RenderDocumentOptions.page` turns on what only documents have (`slugs.ts`, `rawHtml.ts`, front matter, the link hooks); ticket texts never set it |
| advice | `lib/advice.ts`: the objects of `data.warnings`, read by `Board` and `Detail` for their toasts; the card's `no spec` rule. `lib/reason.ts` and `components/ToastReason.svelte`: those toasts' Add reason |
| asset viewer | `lib/assetKind.ts` (the one owner of per-kind helpers), `lib/assetText.ts` (streamed, limited text fetch), `components/AssetViewer.svelte` (the preview body by kind; also a document page's file) and `AssetViewerDialog.svelte` (the modal, a lazy chunk Detail opens from `?asset=`; read-only, with `actions` and `caption` slots the host fills) |
| assets panel | `components/assets/`: `AssetsPanel` (list, drop, paste, keyboard; `act()` is the one entry of every action, the viewer's header included), `AssetRow`, `AssetMenu`, `AssetVersions`, `UploadQueue`, `AssetTextEditor` (a lazy chunk). State that outlives a panel is at module level, keyed per project + ticket: `lib/assetUpload.svelte.ts` (the upload queue; `add(…).result` is the uploaded row) and `lib/assetRemoval.svelte.ts` (the 8 s undo, the deferred DELETE). `lib/ownKeys.ts` keeps a surface's keys from the page's shortcuts |
| assets in editors | `lib/textInsert.ts` (`InsertSurface`: one draft and its ticket; insert at the caret, paste and drop uploads with their placeholders), `components/AssetPicker.svelte` (the Asset button of every markdown textarea), `lib/assetRefs.ts` (`referenceWithLabel`, the twin of the server's `asset_reference`), `lib/assetUrls.ts` (`assetIndex`: name or former name → row), `components/AssetViewerHost.svelte` (the viewer for the question page and the inbox) |
| answers | `components/AnswerText.svelte` (a free answer, a note on a choice or a clarify note as markdown, laid out as plain text; `QuestionOutcome`, `DecisionPanel`, the ticket tab and the inbox rows use it) |
| `src/components/` | cards, composer, palette, commentable document, panels |
| `src/design/tokens.css` | design tokens (light/dark) and shared classes (`.tk-btn-*`, headings, skeletons) |
| `src/design/markdown-media.css` | markdown images, remote-image placeholders and diagrams, shared by every markdown host |
| `e2e/` | Playwright specs (served from a hermetic seeded world) |

Claude Code mod, `mods/ticket-links` (TCK-kzns; optional, its own gate). A
plugin of hooks that links ids in replies; it reads the JSON API only.

macOS menubar app, `macos/` (SwiftPM, TCK-s5yr; optional, its own gate). It
runs the installed `ticket` and talks to it over HTTP only:

| Target | Purpose |
|---|---|
| `Core` | everything that decides, without AppKit or SwiftUI: `Machine` (the server state machine, a pure reducer over `Observation`s; its effects are a bootstrap or a bootout of its own label, nothing else) · `Engine` (the actor that looks, performs effects one at a time, follows the feed and publishes `Snapshot`s) · `Launchctl`, `LaunchAgent`, `ProcessRunner` (the plist and `launchctl`) · `SystemProbe` (libproc: who holds the port, which file a process runs) · `ServerClient`, `ServerSentEvents`, `Inbox` (HTTP, tolerant decoding) · `MenuModel`, `Appearance` (what the menu and the icon say) · `AppConfig`, `Settings`, `Binary`, `LogFile`, `InstanceLock` |
| `MenubarUI` | `AppModel` (snapshots and settings for the views), menu, status label, settings window, login item |
| `TicketMenubar` | the app: startup, quit, wake |
| `menubar-tests` | the test runner: unit suites on a stub HTTP server, and `integration` on a real launchd agent |
| `menubar-render` | draws icons, menu and settings to PNGs |

The rules that keep it safe: a server is ours only when the launchd job's
process holds the listening socket; a foreign one is never stopped; only Start
and Restart lead to a bootstrap; a look that began before the last command is
discarded (`Machine.epoch`).

## 3. Key flows

**Write path.** clap parse → command → `*_with` core → take the mirror
lock → import pass (pre-flight for git moves, then drifted files) → store
transaction (FTS maintained by the store helpers) → regenerate the touched
mirror files → record their hashes in `mirror_state` → render the result
(markdown or `--json`) → exit code.

**Import and conflicts.** Each mirror file's hash is recorded when it is
generated. A file whose hash moved while its database side did not is a
hand edit and imports. If both moved, or the file does not parse, it is a
conflict: mutations exit 2 and `ticket sync --keep-file` / `--keep-db`
resolves it (`--keep-db` archives the file to `.ticket/lost+found/`).
`ticket.md` and `history.log` import as one unit. `blocks:`, `related:`
and `deleted:` import as a three-way merge against the values last
generated (`mirror_lines`). `discussion.jsonl` and `assets.jsonl` are judged
by their set of events: events only in the file are replayed, events only in
the database are appended. They replay in that order after `ticket.md`,
`spec.md` and `report.md`, and the asset byte reconcile runs last: it pairs `assets/` files
with rows (a hand rename by version history), never invents bytes, and waits
while `assets.jsonl` holds events it could not replay. `questions.md` is generated, never imported and local to
each clone (git-ignored, never committed: absent is normal and regenerated
quietly; only the logs travel). Theme files
merge per field; purges propagate through the union-merged `_purged.log`.

**Git moves the mirror.** Each mutation's import pass starts with a
pre-flight (`mirror/checkout.rs`) comparing HEAD (read from `.git` files)
and the task dir's mtime with what was last reconciled. After a checkout
or pull it auto-imports drift and adopts new ticket directories, or it
**pauses** (a branch switch with drift, a regressed file, a very large
change): every mutation then exits 2 until `ticket sync` reconciles. A
file that went back to one of our earlier generations is never imported
over newer state. Before all of that sits the bootstrap gate: a database
never reconciled with its task dir (no `bootstrap.adopted` in
`mirror_meta` — a fresh clone or a local worktree) refuses every mutation
(exit 2, nothing written) while ticket directories it does not know exist;
`ticket sync` sets the marker, and a write that finds nothing unadopted
sets it lazily. The pre-flight's `mirror_meta` writes are deferred
(`Store::mirror_meta_defer`) into the command's first committing
transaction (`Store::finish_tx`), so a failing command records none of
them (TCK-5cra, SPEC §10). Adoption (`sync::adopt_new_dirs` →
`mirror::import::adopt_dir`) is linear in the number of tickets: one `AdoptionPass` per batch holds a
single task-dir listing (`mirror::DirIndex`, kept current by the pass's
own renames) and one `_purged.log` read, the `mirror_state` prefix
lookups are primary-key range searches, and a file already holding its
canonical render is recorded, not rewritten.

**Merge driver.** `ticket init` registers `merge.ticket.driver` in the
clone's git config and a `merge=ticket` line in `.gitattributes`. git runs
the hidden `ticket merge-file` with no project and no database: it merges
`ticket.md` field by field and renders canonical bytes, so the merged file
is just a hand edit the next import applies. `history.log`,
`discussion.jsonl`, `assets.jsonl` and `_purged.log` use git's built-in `merge=union`;
`assets/**` has `-merge`, so git never writes conflict markers into an asset.

**Serve and live updates.** `ticket serve` binds 127.0.0.1, and
`server/guard.rs` refuses a foreign `Host` or a foreign `Origin` on a
write before any handler runs (403, SPEC §7 "Request boundary"); names listed
in the user's `serve.toml` are its own too (`server/allowed_hosts.rs`,
TCK-vrm8). Around it, `server/unread.rs` reads out a request body that was
dropped before its end, within bounds, so closing the connection does not
reset it under the answer (TCK-s15v). The project
is in the URL: every project-scoped route, SSE included, is
`/api/projects/{CODE}/…`, resolved once by the `ProjectPath` extractor
(`server/api.rs`) into `AppState::project`'s per-shortcode cache. Global
are only `/api/health`, `/api/projects` and the cross-project three,
`/api/questions`, `/api/events` (TCK-st5d) and `/api/lookup` (TCK-9hkw).
Those never go through the cache: each project is read through a read-only
connection of its own (`store/reader.rs`), on a thread of its own rather than
the blocking pool (which is finite, and which the runtime waits for at exit),
so a project that is busy, hung or broken costs the others nothing. There is
no project header and no default project — the boot project is just the first cache entry,
and outside any project there is none (`resolution::resolve_optional`;
`/` is then the picker) — so browser-loaded URLs (`<img src>`, links, new tabs) reach the right
project like every `fetch`. Handlers run
the cores on `spawn_blocking` under a per-project mutex. In-process writes
publish to the project's event hub; a watcher also reconciles cheap
fingerprints (ticket revisions, board order, themes, links, assets, the
streams, the document comments' log file) so CLI writes in other processes reach open browsers, and probes the
mirror so a `git pull` does too. Events carry a sequence number; clients
reconnect with `Last-Event-ID` and refetch on a `gap`.

**Embeddings** (feature `embeddings`, ADR 0002). The pinned model
(all-MiniLM-L6-v2, sha256-verified) downloads on first `index build` into
`~/.cache/ticket/models/` (`TICKET_EMBED_MODELS_DIR` overrides). Tickets
are chunked by heading and paragraph, embedded incrementally by revision
and pipeline identity, and `similar <ID>` ranks other tickets by best
chunk cosine above a fixed floor. The server (`server/similarity/engine.rs`,
ADR 0006) keeps one loaded model for typed queries and the background
indexing: one thread, one project at a time, after its writes rest, nothing
embedded inside a transaction, rows of a ticket that moved meanwhile
skipped (`Store::refresh_embeddings`). Its commits move `data_version`;
`events.rs` recognizes one that changed only the index (`IndexPrint`) and
sends no `gap`. Nothing but `POST …/index` reaches the downloader.

## 4. On disk

```
<root>/.ticket/config.toml            shortcode, name, task_dir, schema version  (commit)
<root>/.ticket/.gitignore             managed allowlist block: ignore all but config (commit)
<root>/.ticket/ticket.db              SQLite WAL — the authority                 (ignore)
<root>/.ticket/ticket.db-mirror.lock  cross-process mirror lock; never deleted   (ignore)
<root>/.ticket/lost+found/            files archived by --keep-db
<task_dir>/<ID>-<Title_slug>/         ticket.md · spec.md · history.log ·
                                      report.md (once there is a report) ·
                                      discussion.jsonl · assets.jsonl · assets/  (commit)
                                      questions.md — generated, local view       (ignore)
<task_dir>/.gitignore                 managed block: ignore `questions.md`       (commit)
<task_dir>/_themes/<slug>.toml        theme registry, one file per theme
<task_dir>/_templates/<name>.md       ticket templates (+ <name>.spec.md) — the
                                      authority; the mirror never touches them   (commit)
<task_dir>/_purged.log                purge propagation log
<task_dir>/_docs/comments.jsonl       comments on documents — the authority      (commit)
<root>/.gitattributes                 managed `# >>> ticket` block
.git/config [merge "ticket"]          per-clone merge driver
~/.config/ticket/projects.toml        project registry
~/.cache/ticket/models/               embedding model cache (optional)
```

The schema and its history are `store/schema.rs`; the current version is
`STORAGE_SCHEMA_VERSION` (`consts.rs`). The `plan_*` tables (the streams), the `task new`
keys (`ticket_keys`), the change marks (`change_marks`) and `modified_at` are database-only; everything else that is shareable is in the mirror.
The search index (`fts`, FTS5) is rebuildable cache; its side table
`fts_rows` maps each index row to its ticket so a re-index deletes by
rowid (`store/fts.rs` writes both — never write `fts` directly).

## 5. Contracts

- **Exit codes:** 0 ok · 1 error · 2 needs attention (mirror drift on a
  mutation, a mutation refused over an unadopted backlog, `sync` with
  conflicts/missing/extra, non-TTY `task <ID> edit`). clap usage
  errors exit 1 (code `usage`; `cli::exit_on_parse_error`, TCK-pcmt).
- **JSON:** `{"ok":true,"data":…}` / `{"ok":false,"error":{code,message,details}}`.
  Over HTTP, needs-attention is 409 with `ok:true`; a stale revision, a lost
  claim, a busy mirror lock or the unadopted-backlog refusal (nothing
  written) is 409 with `ok:false`.
- **Markdown output** is versioned (`MD_FMT_VERSION`) and pinned by
  `crates/ticket/tests/golden/`; `scripts/check-goldens.sh` requires both to
  move together. Every `--help` page is pinned there too (`root-help.txt`,
  `root-help-embeddings.txt`; TCK-47ms; every other page in
  `help-tree.txt`, TCK-5akk), and so are the mirror file bytes
  (`golden/mirror/`, TCK-5akk).
- **Concurrency:** WAL and last-write-wins by default. Preconditions:
  `expect_revision` on writes; `claim` (one guarded UPDATE, strict),
  `reclaim` (an expired lease, compare-and-set on its holder);
  stream claims. Mirror work is serialized across processes by
  the mirror lock (`mirror/lock.rs`, SPEC §10).
- **Perf budgets:** `crates/ticket/tests/perf.rs` (10k-ticket fixture):
  show, list, search, queries, clean sync, a page of the activity, the HEAD-move check
  and a fresh-database adopt-all (`perf_adopt_all_under_budget`, 10 s).

## 6. Tests

| Suite | Command |
|---|---|
| Rust unit + integration (hermetic temp projects) | `cargo test` |
| Feature-on leg | `cargo test --features embeddings` |
| Lint, format | `cargo clippy --all-targets -- -D warnings` · `cargo fmt --check` |
| Golden governance | `scripts/check-goldens.sh` |
| SPA: types, vitest, build, bundle budget | `just check-spa` |
| Browser e2e | `just e2e` |
| Perf budgets | `cargo test --release perf_ -- --ignored --test-threads=1` |
| macOS menubar app (Swift; not in `just check`) | `just menubar-test` · `just menubar-test integration` |
| Whole agent loop in a shell | `scripts/e2e-loop.sh` |
| Fuzz targets (7: `ticket.md`, frontmatter, merge, history fold, update patch, streams, query; nightly, built per PR and run weekly by `fuzz.yml`) | `just fuzz <target> [secs]` · `just fuzz-build` (stable twin: `cargo test --test engine fuzz::` — one parallel property per parser, `TICKET_FUZZ_ITERS` per property (default 100 000), plus the `fuzz/regressions` + `fuzz/seeds` replay; private parsers: `cargo test --lib fuzz_props`) |

Shared test helpers live in `crates/ticket/tests/common/`: `world.rs`
(the hermetic `World` and its env-scrubbed `command`), `cli.rs` (`BIN`,
`Cli`, `Out` — the only way a suite spawns the binary), `serve.rs` (the
one `ticket serve` spawner `Server`/`ServeOpts` and the HTTP client
`Reply`/`request`), `sse.rs` (the recorder `SseClient` and the
two-sentinel `assert_quiet` barrier that replaces timed absence windows),
`learn.rs` (the thread-local id-learning `r`/`request`/`run_cli`
wrappers), `api.rs` (twin builders, parity dumps and asserts), `ids.rs`
(placeholder ids),
`old_db.rs` (genuine old-schema databases), `golden.rs`
(`check_or_bless`, the `BLESS=1` re-pin) and the golden `Fixture`
(`mod.rs`). The schema migration matrix is in-source
(`store/schema.rs`, `cargo test --lib store::schema`).

Integration suites in `crates/ticket/tests/` are six test targets
(TCK-q9f7): each is `tests/<target>/main.rs` declaring
`#[path = "../common/mod.rs"] mod common;` (the only `#[path]` uses) and
one module per area, so test names are `<area>::<file>::<test>`:

| Target | What runs there | Filter example |
|---|---|---|
| `engine` | in-process library suites: `store::*` (one per entity), `commands::*`, `mirror::*`, `sync::*`, `project::*`, plus `parents`, `search`, `assets`, `reanchor`, `skill`, `fuzz` | `cargo test --test engine sync::core::` |
| `cli` | every suite that spawns the binary, one module per command (`task`, `sync`, …) plus `exec`, `errors`, `checkout`, `merge_driver`, `e2e_loop`, …; `embed`/`similar` vs `index`/`similar_stub` are `#[cfg]`-gated on `embeddings` | `cargo test --test cli merge_driver::` |
| `server` | spawned `ticket serve`: `api::*` (route matrix, `api::errors` coverage guard), `sse::*`, `parity` (CLI vs API), `streams`, `serve`, `spa`, `guard` (the request boundary), `unread` (a body behind its answer), `similarity` (fallbacks in every build; with `embeddings`, the fixture model and a loopback download) | `cargo test --test server sse::dedupe::` |
| `contract` | frozen contracts: `render_golden`, `cli_tree`, `envelope` (data in `tests/golden/`) | `cargo test --test contract cli_tree::` |
| `crash` | `kill_points` (SIGKILL in every crash window, healed by `sync`), `mirror_lock` — kept apart from the CPU-heavy targets | `cargo test --test crash kill_points::` |
| `perf` | `tests/perf.rs`, the `#[ignore]`d budgets (incl. `perf_sse_*`) | `cargo test --release perf_ -- --ignored --test-threads=1` |

A new suite is a new module file plus a `mod` line in its target (or
area `mod.rs`); never a new top-level `tests/*.rs`. Suites share a
process, so no test may mutate the env or the cwd (`clippy.toml`
`disallowed-methods` enforces it) and a module's helpers cannot add
inherent methods to a `common` type that another module also defines.

Playwright (`spa/e2e/`): `fixture.ts` (`useProject` — one hermetic
spawned server per describe, `restart()`, the `settle`/`trackWrites`
sync points), `helpers.ts` (the data-attribute locators, `selectInPreview`,
`dragTo`, the node-side `sseProbe`), one spec per surface, plus
`journey.spec.ts` (the golden path end to end in one serial test, < 60 s)
and `resilience.spec.ts` (server restart → resume, failed write →
recovery, live project switch, unknown-id deep link, bulk theme/release).

**Tier rule** — one scenario, one tier; a twin at another tier asserts only
what its own tier can show:

- store tests (`*_store.rs`) own SQL and invariants;
- `*_commands.rs` (the in-process `*_with` cores) own output bytes and
  behavior;
- `*_cli.rs` (the spawned binary) own wiring only: argv parsing, stdin, exit
  code, which stream, the `--json` envelope, and TTY/env behavior only a
  process shows.

Markdown byte asserts belong on the `_commands` side. Pure functions (id
shapes, suffix lengths) are unit tests beside their module.

## 7. Where the truth lives

| Question | Source |
|---|---|
| CLI surface and flags | `ticket --help` (every subcommand) · SPEC §6 |
| Behavior | [SPEC.md](SPEC.md) |
| Schema | `store/schema.rs` · `consts.rs` |
| Markdown format | `render/` · `tests/golden/` |
| HTTP routes | `server/api.rs` · SPEC §7 |
| Decisions of record | [`docs/adr/`](adr/) |
| What changed | [CHANGELOG.md](../CHANGELOG.md) · SPEC changelog |
| How v1 was built (history) | [HISTORY.md](HISTORY.md) · [`docs/plan/`](plan/) |
| Open work | the tracker itself: `ticket list` |
