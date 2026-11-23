## Decisions (agent, 2026-11-23; the human asked to implement the menubar chain, nothing here was ruled on)
- One global inbox at `/q`. Shortcodes have at least 2 characters (`validate_shortcode`), so `/q` never shadows a project.
- One aggregated endpoint and one aggregated feed. A client never opens one feed per project: each project hub polls every 250 ms and lives until the process exits.
- A project that cannot be read never hides the others.
- No schema change.

## Wire
### `GET /api/questions?status=open|answered|resolved` (repeatable, default `open`)
Global; reads only.
```jsonc
{
  "projects": [
    {"shortcode": "TCK", "open": 57, "doing": 1, "to_decide": 2, "error": null},
    {"shortcode": "OLD", "open": null, "doing": null, "to_decide": null, "error": {"code": "storage", "message": "…"}}
  ],
  "rows": [ /* the per-project inbox row, plus "project": "TCK" */ ],
  "total": 2, "shown": 2
}
```
- `projects` covers every registry entry in registry order, plus the boot project when it is unregistered. `open` counts live tickets in an open status, `doing` those in `doing`, `to_decide` open questions not flagged for clarification, whatever `status` was asked.
- Rows: oldest first across projects (the per-project order, then shortcode and id as tie-breaks). Same row core as `GET /api/projects/{CODE}/questions`.
- Each project is read through `AppState::project` (one connection per project) on the blocking pool, in parallel. The wait for a busy project is a `try_lock` loop with a 2 s deadline, then an `error`: a plain `lock()` behind a timeout would leave one blocked pool thread per request. `AppState` caches a project forever, so first check that its database is still the one the registry names; a vanished or moved root is an `error`, not rows from a deleted file. An unreadable registry is the usual error envelope.
- Strict query like the sibling routes: an unknown parameter or status is 422.

### `GET /api/events` (SSE, global)
- `hello` on connect: `{"fallback": {"poll_ms": 10000}}`. Then id-less `project` frames, `{"type":"project","project":"TCK","kind":"changed"}`, and `{"type":"projects","kind":"changed"}` when the registry changes. Identity only: clients refetch. No replay and no `Last-Event-ID`: a reconnect refetches.
- One watcher task for the whole server: started by the first subscriber, **stopped when the last one leaves**. Once a second it stats the registry file and compares `PRAGMA data_version` on one read-only connection per project (its own, so it also sees the server's in-process writes). No diffing. Never creates a project hub, never writes, never runs a migration; a missing or unopenable database is retried on later ticks, not fatal. Also compare the file's device and inode: after a database is replaced, the old connection stays silent for good (probed: a write to the new file was not seen; a CLI write to the open one was, and CLI reads were quiet).
- Blind spot, documented: files changed on disk with no database write (a `git pull` bringing a question) show up once something imports them, as the CLI and a project's own feed do. Several commits inside one tick are one frame per project. Heartbeats, shutdown and `Cache-Control` as on the project feed. A lagging subscriber gets a `gap` frame and refetches.

## CLI
`ticket project questions [--status open|answered|resolved]`: the same list from the registry, outside any project too. Markdown: one `## Open questions · <CODE>` section per project that has any, its table as in `question list`; `_None._` when there are none; a project that cannot be read is a stderr `warning:` line and the exit code stays 0. `--json`: the endpoint's `data` shape, from the same core. Frozen contract: help goldens, `cli_tree` pins, `MD_FMT_VERSION`, SPEC §6, the skill's command list.

## SPA
- Route `/q` (`{name: "inbox"}`): the questions inbox (TCK-t8a2 layout, the same `DecisionPanel`) over every project. Two tabs, triage order, `j`/`k`, decide, auto-advance and 8 s undo behave as in a project's inbox. Groups are labelled `CODE · <ID> <title>`; a project filter (`All` plus one chip per project with a count) rides `?project=`. `?tab=` and `?q=` as today; qids are unique per project only (legacy `q-000045` ids repeat across projects), so every module-level store keyed by qid must take the project too: the selection, the kept/struck rows, `questionDrafts`, `questionSeen` (keep reading today's keys or drop them quietly: it is a convenience), and `data-qid` lookups. The undo offer must carry its project: it can outlive a navigation, and it writes through the active route today.
- Writes go to the row's own project. The resource functions and `projectApiPath` already take the project from the active route: give them an explicit `code`, never a mutable global. Asset URLs, ticket links and query keys use the row's project too.
- "Open ticket" and ticket links go to `/:code/t/:id` (the peek drawer stays a per-project feature). At phone width a row opens the project's question page.
- A project with an `error` shows as one line above the list, naming it.
- Live: the global feed (reconnect and fallback poll like `ProjectFeed`) refetches the list; it never moves the selection. The project shell's feed is not running on `/q`.
- Ways in: the project picker (`N to decide across all projects`), an `All questions` entry in the project switcher, and a palette command. The badge on a project's Questions tab stays per project.
- Reuse over copy: make the existing inbox take its rows and scope as inputs. Two inboxes drifting apart is the failure to avoid.

## Tests
- Server: two projects; aggregated rows and counts; a project whose root vanished and one with a corrupt database; a held project lock answers within the bound; an unregistered boot project; no boot project (TCK-ej25); the feed sees an API write and a CLI write in either project, and a registry change; the watcher stops with its last subscriber; an idle feed emits nothing. `Host`/`Origin` checks (TCK-s46e) cover both routes.
- CLI: goldens; outside a project; an unreadable project.
- SPA unit tests: selection key, filter, per-row project routing. e2e: answer questions of two projects from `/q` and see both land; an undo; a CLI write appears live.

## Contract
SPEC §6, §7 with a version bump, CHANGELOG, ARCHITECTURE, goldens and `MD_FMT_VERSION` in the same commit.

## Done
`just check`, `cargo test --features embeddings` and `just e2e` green; the perf leg if a hot path moves.


## As built (2026-11-23)
- **Reads:** each project is read through its own short-lived read-only connection (`store/reader.rs`), not `AppState::project` + `try_lock`, so a busy project still answers with its rows. Blocking work runs on detached threads, at most one per project, under one 2 s deadline per request.
- **Older schema:** reading migrates an older database, as any command does (confirmed by the human 2026-11-23). The feed's watcher never migrates.
- A cached project that moved, or whose database was replaced, is an `error` (`conflict`) asking to restart `ticket serve`.
- `hello` carries `type` and waits for the watcher's baseline (up to 2 s). CLI table has a leading `Ticket` column. Under `--json`, unreadable projects are `projects[].error` only.
- **`/q`:** `?q=CODE.qid`; an unreadable project keeps its last-read rows on screen and shows one line that opens on the message; the palette is commands only there.
- Shared fixes that also reach the project inbox: a decision landing after you moved to another question no longer shows or advances there; an older query response never overwrites a newer one.
- Known limits: a read-only connection can leave `-wal`/`-shm` beside an existing database; a lower-case project URL keeps separate drafts. Not tried in Safari, Firefox or on a phone.
- Verified: `just check` (839 SPA tests, all Rust suites), embeddings leg, `just e2e` (196 passed, 4 skipped), perf leg (11).
