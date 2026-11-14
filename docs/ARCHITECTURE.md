# Architecture

The map of the system for anyone (human or agent) who needs to work on it
without reading 31 build journals. Layered: read §0 for the mental model,
§2 to find where something lives, §7 when you need the deep primary source.

Maintenance rule: this file is a **map plus the load-bearing invariants**.
Facts that have a source of truth in code (CLI tree, schema DDL, perf
numbers, route list) are referenced, never restated — update the pointer,
not the copy. History lives in `docs/plan/` and `docs/HISTORY.md`; this
file links to it, it does not retell it.

Behavioral contract: [SPEC.md](SPEC.md) · conventions & gotchas:
[CONVENTIONS.md](CONVENTIONS.md) · build choreography: [build.md](build.md).

## 0. The system in one page

`ticket` is a single-binary Rust task tracker for personal, single-user
projects, designed as the primary tracking interface for LLM coding agents:
one embedded SQLite database per project, a git-friendly markdown mirror
agents can read and hand-edit, and a web UI served from the same binary.
Everything is local; the only optional network is the one-time embedding
model download behind `--features embeddings`.

```
┌─ interfaces ──────────────────────────────────────────────────────────┐
│  cli/      clap tree — FROZEN contract (SPEC §6); payloads via stdin  │
│  server/   axum on 127.0.0.1 (loopback only): JSON API + SSE + SPA    │
│  skill/    `ticket skill install` → agent SKILL.md + AGENTS.md block  │
└───────────────────────────┬───────────────────────────────────────────┘
                            ▼   CLI and server call the SAME `*_with` cores
┌─ cores ───────────────────────────────────────────────────────────────┐
│  task/  theme/  comments.rs  questions.rs  search.rs  project/        │
└───────────────────────────┬───────────────────────────────────────────┘
                            ▼
┌─ persistence ─────────────────────────────────────────────────────────┐
│  store/    SQLite (WAL) + FTS5 + mirror_state — ALL SQL lives here    │
│  mirror/   DB → docs/tasks/<ID>-<Slug>/{ticket,spec}.md, atomic write │
│  sync/     files → DB: auto-import, conflict resolution, lost+found   │
│  embed/    optional `--features embeddings`: index build + `similar`  │
└───────────────────────────────────────────────────────────────────────┘
```

Invariants that constrain every change:

1. **SQLite is authoritative; markdown is a projection.** Every mutation
   imports drifted files *first*, writes the DB, then regenerates the
   mirror atomically (temp file + rename). Hand edits are never silently
   destroyed (SPEC §5.2.1).
2. **The surfaces are frozen contracts**: the CLI tree/help (pinned by the
   committed `Cargo.lock`), the markdown output format (`MD_FMT_VERSION` +
   golden files, `scripts/check-goldens.sh`), the JSON envelope
   `{"ok":bool,…}`, and exit codes — 0 ok · 1 error · 2 needs-attention
   (clap also exits 2 on usage errors; documented overload).
3. **Migrations are append-only**; destructive DDL forbidden. Version =
   `STORAGE_SCHEMA_VERSION` in `crates/ticket/src/consts.rs`, enforced at
   runtime by `store::migrate`.
4. **All SQL lives in `src/store/`** — FTS and mirror correctness ride the
   store helpers; a raw SQL write silently goes unindexed.
5. **CLI and server are the same engine**: HTTP handlers call the same
   `*_with` cores on `spawn_blocking` (parity by construction; the parity
   harness in `tests/` proves it).
6. **The binary ships the SPA from committed bytes**: `spa/` builds into
   `crates/ticket/spa/dist/` (rust-embed folder, committed, rebuilt
   byte-deterministically via `just spa`); release embeds it, debug reads
   disk — `cargo build` needs no node. Initial-JS budget ≤ 300 KB gzip.
7. **Testing is hermetic**: temp-dir projects, no network, env exports
   (`HOME`, `TICKET_REGISTRY`, `TICKET_EMBED_MODELS_DIR`) before the first
   binary invocation. The repo root itself is the live dogfood project —
   read-only for tests and probes.
8. **Toolchain floor = dev stable** (workspace `rust-version`, TCK-0046;
   currently 1.95). No back-compat promise below it; dependency pins respect
   it. `fastembed` stays `=5.7.0` as the re-probed known-good (ADR-0002's
   MSRV blocker is gone; bumping is now unblocked, not yet done).
9. **No `unwrap`/`expect`/panics on CLI paths**; errors flow through
   `TicketError` (`error.rs`: NotFound | Conflict | Invalid | Storage |
   Io | NotImplemented).
10. **Embeddings are optional**: the default build gains zero dependencies;
    feature-off hides `index`/`similar` and answers invocation with a
    build-feature hint (exit 1); the similar API route has no feature gate —
    it degrades to FTS-ranked results (`data.engine: "fts"`, TCK-0060).

## 1. Concepts and data model

- **Ticket** — `PRJ-k3v9`: a random hash id (TCK-0128, `ids.rs`:
  lowercase Crockford base32, ≥ 4 chars growing by the birthday bound,
  never all digits) drawn inside the insert transaction. Legacy
  sequential ids (`PRJ-0042`) live on as permanent aliases
  (`ticket_aliases`, mirrored as `was:`) that every core resolves first
  (`Store::resolve_ticket_id`); `num` is a local, non-identity sequence
  and creation order is `(created_at, id)`.
  Fields: title, status (`backlog|idea|todo|doing|done`…), theme, release,
  timestamps, `closed`, and a 16-hex **revision** — a composite content
  hash over everything that matters (defined once in `hashes.rs`; the
  staleness currency for sync, SSE, and embeddings).
- **Links** — `blocks` (stored once on the lower ID; cycle-checked, with
  iterative/`reaches`-style traversal that survives deep chains),
  `related`, and `parent` (TCK-0116: one per ticket, stored on the child
  in `parents`, cycles refused; `children` derived; the advisory
  suggested-status rule lives in `task/parent.rs`). The transitive blocked-by path is `GET /api/tasks/{id}/chain` (`task::chain_with`; API-only, no CLI twin).
- **Comments** — anchored to a byte/line span of the description or spec;
  re-anchored heuristically when the text shifts (ADR-0001). Since
  TCK-0131 comments and questions travel through git as each ticket's
  `discussion.jsonl` — an append-only, union-merged event log
  (`discussion.rs`: codec, content-addressed `eid`, hybrid-clock `(at, n)`,
  the pure fold) whose fold the `comments`/`questions` rows cache
  (`store/discussion.rs`); anchors stay local cache, never logged. Ids are
  random (`c-7k2m9xq`), legacy `c-000123` resolves via `discussion_aliases`.
- **Questions** — the agent↔human dialogue: `question add` (JSONL stdin) →
  `answer` → `resolve`; `reopen` (TCK-0106) is the way back when a
  decision is reversed. Open questions are a human-attention state shown
  by counts (`task <ID>`, the board badge, the Questions inbox) — they never
  change an exit code or HTTP status (exit 2 / 409 `ok:true` are reserved
  for mirror drift and sync).
- **Themes** — a managed registry (`ticket theme add`); ticket themes are
  registry-guarded, slugged, colored.
- **Plan** (TCK-0138, SPEC §4.7) — one per project, DATABASE ONLY (never
  mirrored, never in git): streams (name, ordered tickets, `after`
  streams) for orchestrating parallel implementers. Advisory: it never
  touches a ticket, a link or the board order, and `after` is never a
  `blocks` edge. Every state (`done`/`active`/`ready`/`waiting`, the
  current ticket, the waves) is computed on read in `plan.rs`; the strict
  stream claim and its compare-and-set release are guarded UPDATEs in
  `store/plan.rs` (the `claim_ticket` shape).
- **Project** — a root containing `.ticket/{config.toml,ticket.db}` plus
  the task dir (default `docs/tasks/`). Resolution: `--project` /
  `TICKET_PROJECT`, else walk up from CWD to the nearest `.ticket/` —
  except that a linked git worktree resolves to its **main checkout's**
  project (same shortcode or no worktree config; never climbing past the
  worktree root; `TICKET_WORKTREE=local` opts out — TCK-0104,
  `project/worktree.rs`, SPEC §5.3), so mirror writes from a worktree
  land in the main checkout's working tree.
  The global registry `~/.config/ticket/projects.toml` lists them
  (shortcodes are globally unique).

Direction contract: **DB → files on every write; files → DB on detected
hand-edits.** Auto-import when only the file changed; conflict when both
changed or the file fails to parse; never auto-decide a conflict.

## 2. Component map

Rust (`crates/ticket/src/`) — each module's `//!` header restates its
purpose and ticket provenance:

| Module | Purpose |
|---|---|
| `main.rs` · `lib.rs` | entry point: parse → dispatch → envelope → exit code |
| `cli/mod.rs` | clap derive tree mirroring SPEC §6 — the frozen CLI contract |
| `envelope.rs` | markdown/JSON dual rendering of results |
| `error.rs` · `tty.rs` · `clock.rs` · `consts.rs` | error model · TTY detection · the one `now_utc()` helper · versions & `.ticket/` layout names |
| `hashes.rs` | document hashing + the composite ticket revision |
| `discussion.rs` | the discussion event log, pure (TCK-0131): line codec + eid, strict parser (markers skipped), the order-independent fold (concurrent-reversal / stale-resolve rules), the hybrid-clock stamp, id shapes + derivation, the legacy-row backfill synthesis |
| `actor.rs` | actor identity (TCK-0137): resolution order, validation (shared with `assignee`), the per-root git cache, the `ActorSource` test seam |
| `ids.rs` | the ticket-id rules (TCK-0128, permanent and pure): suffix length, hash/legacy shapes, canonical case, dir-name parsing, the migration derivation |
| `migrate/` | `ticket migrate ids` (TCK-0128 — the removable one-shot): preflight, deterministic maps, backup + marker, the DB step (`store/aliases.rs`), the resumable file step, one commit per repo |
| `model/mod.rs` | typed entities — one struct per table row |
| `task/mod.rs` | `ticket task …` commands (CRUD, desc/spec, lifecycle, links, board position) and `ticket list`; `task/order.rs` is `ticket order` / `ticket next` (board order on the CLI, TCK-0122); `task/history.rs` is the `GET /api/history` read core (TCK-0119, no CLI twin) |
| `theme/mod.rs` | `ticket theme …` commands |
| `comments.rs` · `questions.rs` | anchored-comment engine · the agent↔human question CLI |
| `search.rs` | FTS5 search command |
| `plan.rs` | the parallel work plan (TCK-0138): the markdown parser (`## <name> [after …]`, `- <ID>` items), `plan set` validation (errors refuse, warnings save), the computed view (states, current ticket, waves, unplanned), the renders, the `plan …` cores and `next --stream` (never skips ahead) |
| `project/` | `init` (SPEC §8 guards), `config.toml`, the registry, resolution order (+ `worktree.rs`: file-based linked-worktree detection, TCK-0104, and `git_dirs` (gitdir/commondir); `git_state.rs`: the HEAD/ORIG_HEAD fingerprint from files + move classes, TCK-0134; `gitattributes.rs`: the managed `.gitattributes` block, TCK-0130 — later merge rules add their line to `managed_lines`; `git_driver.rs`: init's per-clone `merge.ticket.*` registration through `git config`, TCK-0135 — only the binary `main()` declared registers itself) |
| `render/mod.rs` | the markdown output contract (stable section order; goldens) |
| `mirror/mod.rs` · `mirror/import.rs` | DB → markdown projection (atomic writes, plain atomic dir renames) · files → DB import (incl. the `rank:` conflict-marker pre-pass, TCK-0133) |
| `mirror/discussion.rs` | `discussion.jsonl` on disk (TCK-0131): the set-based verdict (`LogState`), replay of file-only events, the grow-only append, `--keep-db`/`--keep-file` landings |
| `mirror/board.rs` | the one-time retirement of the TCK-0080 `_board.md` (TCK-0133; the order lives in each `ticket.md` `rank:`) |
| `mirror/themes.rs` | the theme registry mirror `_themes/<slug>.toml` (TCK-0132): render/strict parse, the per-slug plan (per-field 3-way against `mirror_themes`, the deletion policy), the two-phase pass, theme-op landings, `--keep-file`/`--keep-db` |
| `mirror/purged.rs` | `_purged.log` (TCK-0132): the order-independent fold (latest wins, restore wins ties), the append; the sync purge pass and the shared purge core (`task::purge_core`) consume it |
| `mirror/merge.rs` | the `ticket.md` git merge driver (TCK-0135, hidden `ticket merge-file`, run by git before any project resolution): parse three sides (`import::parse_ticket_md_any`), merge per field (scalars, the status tuple, rank lower-wins, `blocks`/`related` 3-way sets, the body via `git merge-file`), render through `render_ticket_md_fields` (the one renderer, `TicketMdFields`), markers per conflicted group, a whole-file `git merge-file` fallback; exit 0/1 only |
| `mirror/checkout.rs` | branch checkouts and pulls (TCK-0134): the mutation pre-flight (fingerprint vs `mirror_meta`, the check pass, the pause, pre-mutation adoption via `sync::adopt_new_dirs`), the deliberate-sync scope, the SSE watcher's tick |
| `mirror/lock.rs` · `mirror/git.rs` | the cross-process mirror lock (TCK-0136: reentrant flock guard, wait policy, holder info) · the one way to spawn git (under the lock, `index.lock` retry) |
| `sync/mod.rs` · `sync/resolve.rs` | the convergence engine (audit + heal) · conflict resolution (`--keep-file`/`--keep-db`, lost+found) |
| `store/` | ALL SQL: `tickets` `comments` `questions` `discussion` (TCK-0131: the event set, fold persistence, aliases, backfill) `links` (TCK-0132: + the idempotent import ops) `themes` `fts` `mirror_state` `mirror_lines` (TCK-0132: the link/tombstone/theme generation baselines) `aliases` (TCK-0128: id resolution + the id-migration transaction) `plan` (TCK-0138: the plan tables, the one-transaction replace, the guarded stream claim/release) `embeddings` `seeds` `schema` (+ `mod.rs` connection/migration management) |
| `server/mod.rs` | `ticket serve` — axum, 127.0.0.1 only, `--port` (`0` = ephemeral) |
| `server/api.rs` | the `/api` subtree — REST twin of the CLI + `/api/events` SSE |
| `server/events.rs` | per-project EventHub + reconcile fingerprints + `synthetic_seq` |
| `server/assets.rs` | SPA asset source (rust-embed) + static-file semantics |
| `skill/` | local skill install for coding agents (SKILL.md + AGENTS.md/CLAUDE.md blocks) |
| `embed/` | optional embeddings: `model` (pinned sha256, self-managed cache), `chunk`, `runner` (fastembed user-defined model, batch size 1), `commands` (`index status/build`), `similar` |

SPA (`spa/`, Svelte 5 runes + TypeScript + Vite):

| Area | Purpose |
|---|---|
| `src/api/` | typed fetch clients + the envelope unwrapper |
| `src/state/queries.svelte.ts` | the query cache — **every project-scoped key goes through `projectKey(code, path)`** (`"CODE|path"`); warm project switch must never show another project's rows |
| `src/events/feed.svelte.ts` | SSE subscription → cache invalidation |
| `src/routes/` | `Root` (layout/router) · `Board` (kanban) · `Detail` (editor) · `Themes` · `Questions` · `History` (status timeline, TCK-0119; forecast row, TCK-0120 — model in `lib/history.ts`) · `Plan` (the read-only work plan in waves, TCK-0138 — helpers in `lib/plan.ts`) |
| `src/lib/` | domain logic: board model/filters, editor, command palette, comment doc model, relations picker, questions (+ the inbox keyboard reducer `inboxKeys`), markdown, theme slug + preset colors (`themeColors`), status color, color scheme (`theme`: system/light/dark), router (routes, the `/:code/:id` alias, `navSection`) |
| `src/components/` | cards, composer, `CommandPalette`, `CommentableDoc`, `RelationsPanel`, `QuestionsBadge`, … |
| `src/design/tokens.css` | the visual system (TCK-0101): color/space/type tokens with a pure-override dark theme, plus the shared global classes — buttons `.tk-btn` + one of `-primary`/`-secondary`/`-ghost`/`-danger` (`-sm` modifier), headings `.tk-page-title` / `.tk-section-label` / `.tk-field-label`, skeletons `.tk-skel-*`. Copy is authored in sentence case; `tests/tokens.test.ts` pins the contrast math and the call-site rules |
| `e2e/` | Playwright specs (shared server = hermetic seeded world from `scripts/dev-world.sh`; mutating specs spawn their own — see the smoke spec's header) |

## 3. Key flows

**Write path (CLI).** clap parse → command impl → `*_with` core → store
transaction (FTS maintained by the store helpers) → mirror regeneration
(temp + rename) → `mirror_state` hash update → result rendered by
`envelope.rs` (markdown default, `--json`) → exit code.

**Sync / import.** Before any mutation (and in `ticket sync`): hash each
mirror file, compare against `mirror_state` and the DB. Clean → regenerate
freely. File changed, DB unchanged since last generation → **auto-import**
(frontmatter + description from `ticket.md`, body from `spec.md`) then
regenerate. Both changed / unparseable → **conflict**: `sync --keep-file`
(refuses, with pointer) or `--keep-db` (archives the file to
`.ticket/lost+found/<id>-<stem>-<utc>.md`, regenerates). `sync` exits 2
while drift/conflicts remain. `ticket.md` mirrors only shareable
content (TCK-0129): `modified_at` and `revision` stay in the DB, and the
frontmatter is blank-line separated field groups so plain git merges
edits to different fields; `sync` rewrites clean files left in an older
layout once (`mirror::import::frontmatter_outdated` — the hook later
format changes extend; TCK-0130 retired `history:` into it). The status
history is `history.log`, a fourth per-ticket mirror file that git
merges with `merge=union` (init's `.gitattributes` block,
`project/gitattributes.rs`); it imports as ONE unit with `ticket.md`
(`import::decide_ticket_unit`) through the shared fold
(`model::fold_status_history`: skip markers, sort, dedupe, collapse).
`discussion.jsonl` (TCK-0131) is the fifth file but NOT in
`MIRROR_FILES`: it is judged by its event SET against
`discussion_events` (`mirror::discussion::LogState` — equal sets are
clean in any line order; file-only events replay inside the guard after
the `ticket.md`/`spec.md` imports and before `questions.md` renders;
database-only events are appended; an unreadable log is a conflict), and
the sync audit carries its verdict beside the per-file ones. A
`questions.md` equal to the current render is clean whoever wrote it.
TCK-0132 completes the shareable state: `blocks:`/`related:`/`deleted:`
import as a 3-way merge against the values last GENERATED into the file
(`mirror_lines` — link and tombstone ops never move the revision, the
`mirror_parents` model), a `related` change regenerates the other
endpoint; the theme registry mirrors to `_themes/<slug>.toml` (per-field
3-way against `mirror_themes`); purges propagate through the union-merged
`_purged.log`. A sync pass runs purge log → theme adds/updates → tickets
(imports, adoptions) → theme removals, over tombstones too (`--all` only
scopes the report). Git moving the mirror (TCK-0134,
`mirror/checkout.rs`): every mutation's import pass starts with a
pre-flight that compares the repository fingerprint (HEAD/ORIG_HEAD read
from `.git` files) and the task-dir mtime with `mirror_meta`; a HEAD move
runs the check pass (stat every recorded file, hash only the touched
ones) and either auto-imports the drift and adopts new directories, or
PAUSES (a branch switch with drift, a regressed file, > 25 tickets) — the
guarded regeneration then holds drift as `paused:` conflicts and every
mutation exits 2 until `ticket sync` (the deliberate import) reconciles.
A REGRESSED file (R1: one of our earlier generations, `mirror_history`;
R2: a status history that lost entries) is never imported or overwritten,
and its ticket's mirror is left untouched. The optional merge driver
(TCK-0135, `mirror/merge.rs`) runs inside `git merge` with no project at
all: its output is the renderer's canonical bytes for the merged values,
so after a pull the merged `ticket.md` is just a hand edit the next
import applies (never an earlier generation, never a lost history entry).
Kill-point tests (`tests/kill_points.rs`,
real SIGKILL via poison hooks + a foreign-process crasher) prove every
interruption window lands in a state the next `sync` heals.

**Serve.** `ticket serve` binds loopback only. Routes call the same cores
on `spawn_blocking`. Every write publishes to the per-project EventHub; a
watcher additionally reconciles cheap fingerprints (per-ticket revision;
theme count + FNV mass over slug/name/description/color; per-ticket link
count + max rowid; TCK-0138: a whole-plan hash) and emits id-less
`theme`/`link`/`plan` synthetic events, so
external CLI writes reach already-open browsers. Since TCK-0134 each
tick also probes the mirror (fingerprint + task-dir mtime) and, on a
change, runs the mutation pre-flight with the project mutex and the
mirror lock try-acquired, so a `git pull` reaches open browsers too. Events carry `delta_kinds`
and a monotonically floored `synthetic_seq` for ordering. The SPA turns
events into cache invalidations by kind.

**Embeddings (feature-gated).** `--features embeddings` pulls fastembed +
ureq and nothing else. The model (all-MiniLM-L6-v2, revision-pinned,
sha256-verified per file — ADR-0002) self-manages into
`~/.cache/ticket/models/<name>-<rev>/` (`TICKET_EMBED_MODELS_DIR`
overrides), downloaded on first `index build` — the only sanctioned
runtime network use. The `embeddings` table is created lazily, not by
migration. Chunks: title always alone; desc/spec split on ATX headings,
with each heading glued to its section's first body paragraph
(heading-only sections produce no chunk — TCK-0074), then paragraphs,
1500-char cap. `index build` is incremental by
`(embedded_revision, pipeline identity)` — the pipeline identity is
sha256 over the model sha and `CHUNK_RULES_VERSION`, so a chunk-rule
change re-embeds every vector on the next plain build; deletes cascade.
`similar <ID>` embeds the target (**batch size 1, always** — padding
changes vectors), brute-force cosines every other ticket's chunks, ranks
by per-ticket max, drops candidates below the `SIMILAR_SCORE_FLOOR`
(0.35 — one shared constant for the CLI and the API twin) before
ranking, warns when revisions are stale. Non-finite vector components
score as 0.

## 4. Storage

```
<project>/.ticket/config.toml      shortcode, name, task_dir, schema version
<project>/.ticket/ticket.db        SQLite WAL: the authority
<project>/.ticket/ticket.db-mirror.lock   cross-process mirror lock (flock; never deleted)
<task_dir>/<ID>-<Title_slug>/      ticket.md (frontmatter + description)
                                   spec.md · questions.md (generated view)
                                   history.log (status history, merge=union;
                                   imported with ticket.md — TCK-0130)
                                   discussion.jsonl (comment/question event
                                   log, merge=union, replayed — TCK-0131)
<task_dir>/_themes/<slug>.toml     theme registry mirror, one file per theme
                                   (imported, 3-way per field — TCK-0132)
<task_dir>/_purged.log             purge propagation log, merge=union (TCK-0132)
<project>/.gitattributes           managed `# >>> ticket` block (init, TCK-0130;
                                   + `ticket.md merge=ticket`, TCK-0135)
.git/config [merge "ticket"]       per-clone merge driver (init, TCK-0135; optional)
.ticket/lost+found/                --keep-db archives, never pruned
~/.config/ticket/projects.toml     the global project registry
~/.cache/ticket/models/…           optional embedding model cache
```

Schema history (append-only; truth in `store/schema.rs` + `consts.rs`):
v1 base · v2 FTS5 table + backfill (TCK-0016) · v3 `idx_tickets_num`
(TCK-0031 perf) · v4 `priority` (TCK-0041; orphaned since v5 — its
column stays at `none`, destructive DDL is forbidden) · v5 `card_rank`
+ partial index, the per-column board order (TCK-0080) · v6 `assets`
(TCK-0086) · v7 `questions.revised_at`, the reopen stamp (TCK-0106) · v8
`tickets.status_changed_at`, time in status (TCK-0108) · v9
`parents` (child PK → parent, + parent index), parent tickets
(TCK-0116) · v10 `mirror_parents` (the `parent:` value last generated
per ticket.md, TCK-0116) · v11 `tickets.status_history`, every status
entered (TCK-0118; mirrored as `history:`, since TCK-0130 as `history.log`; no backfill) · v12
`ticket_aliases` (old → new, no FK; mirrored as `was:`) + the
`(created_at, id)` index (TCK-0128; `idx_tickets_num` orphaned) · v13
`discussion_events` (per-ticket event set, the canonical line kept) +
`discussion_aliases` (legacy comment/question id → random id) +
`comments.created_at`/`created_n`, `questions.created_n`, with the
backfill of every legacy row (TCK-0131) · v14 `mirror_lines` (the
`blocks`/`related`/`deleted` lines last generated per ticket.md) +
`mirror_themes` (the fields last generated per theme file), no backfill
(TCK-0132) · v15 `mirror_meta` (key/value: the git fingerprint
reconciled/checked, the pause, the task-dir mtime) + `mirror_history`
(the newest 32 generations per ticket × `ticket.md`/`spec.md`/
`history.log`), no backfill (TCK-0134) · v16 `tickets.assignee` + `comments.actor` + the question
actor columns (`asked_by`/`answered_by`/`resolved_by`/`revised_by` — the
fold of the discussion events' `by`), no backfill (TCK-0137) · v17
`plan_streams` + `plan_stream_after` + `plan_items` (the work plan;
`plan_items.ticket_id` cascades on purge and is re-keyed by `migrate ids`;
never mirrored — TCK-0138). Mirror
directory names follow title changes via a plain atomic rename (no
`git mv` since TCK-0136 — git detects the rename at commit time); the
ID is the stable identity.
`questions.md` is generated, never imported; comments and questions
travel as `discussion.jsonl` (TCK-0131); the
board order is each ticket's `ticket.md` `rank:` line (TCK-0133: not
revision-covered; a conflict on that line alone resolves to the lower
key, `import::resolve_rank_markers`; the TCK-0080 `_board.md` is retired
by `ticket sync` — `mirror/board.rs`).

## 5. Contracts and conventions

- **Exit codes**: 0 ok · 1 operational error · 2 needs-attention (mirror
  drift on a mutation; `sync` with drift/missing/extra remaining; non-TTY
  `task <ID> edit`; clap usage errors overload 2 — documented, accepted).
- **JSON envelope**: `{"ok":true,"data":…}` /
  `{"ok":false,"error":{code,message,details}}`. Needs-attention over HTTP
  is **409 with `ok:true`** — same philosophy as exit 2.
- **Markdown output** is a versioned contract (`MD_FMT_VERSION`); golden
  files under `crates/ticket/tests/golden/` pin it, and
  `scripts/check-goldens.sh` enforces that golden changes and
  `MD_FMT_VERSION` move in the same diff.
- **Feature gates**: `index`/`similar` hidden from help when built without
  `embeddings`; invoking anything in their namespace prints the
  build-feature hint (exit 1). `GET /api/tasks/{id}/similar` is served in
  every build: embeddings builds answer cosine-ranked, default builds
  (and no-index cases) answer FTS-ranked (`data.engine` says which).
- **Perf budgets** (10k-ticket fixture, ±3× CI ceilings; truth in
  `crates/ticket/tests/perf.rs`): `show` 50 ms · `list` 100 ms ·
  `search` 150 ms · clean-`sync` 2 s. Regressions are filed, not tuned
  around.
- **Concurrency**: last-write-wins by default; WAL mode. TCK-0137 adds
  three coordination primitives (SPEC §10): the **actor** (`actor.rs`:
  `TICKET_ACTOR`, else `git config user.name` through `mirror::git::run`,
  cached per root, worktree-suffixed; `ResolvedProject::stamp_actor` hands
  it to the store, whose local writes stamp status entries and the
  discussion events' `by` — imports never do; `resolve_with` injects
  `ActorSource::Fixed(None)` so in-process tests never read the
  developer's git identity), the **stale-write check** (`expect_revision`
  in `TicketPatch` and the content write, checked inside the write
  transaction → `stale_revision_error`, HTTP 409 `ok:false`), and the
  **claim** (`Store::claim_ticket`: the final UPDATE carries `AND assignee
  IS ?` and its rows-affected count is the verdict; `is_lost_claim` is
  what `next --claim` retries on). TCK-0138's stream claim reuses the shape
(`Store::plan_claim_stream`: `AND claimed_by IS NULL`, rows-affected; the
release guards on `claimed_by = ?`); plan writes are database-only and
take no mirror lock. Mirror work is serialized across processes by the **mirror
  lock** (`mirror/lock.rs`, TCK-0136, SPEC §10): an advisory flock on
  `.ticket/ticket.db-mirror.lock`, held by every mutation core for its
  whole import → DB write → regeneration batch (`sync_full` for its
  whole run) and defensively by every mirror write entry point and git
  subprocess (`mirror/git.rs`). Reentrant per thread (depth map; the
  guard is `!Send`); reads take nothing. CLI waiters wait indefinitely
  with a 5 s holder notice; the server's `run_core` bounds the wait to
  10 s (`with_wait_limit`) and answers 409 `ok:false` `conflict`. Taken
  before any SQLite write transaction (debug-asserted), released around
  human prompts (`$EDITOR`, the sync picker). The kernel frees it on
  process death. The server's per-project mutex is the in-process half.

## 6. Testing map

All hermetic; the full battery is what CI runs (`.github/workflows/ci.yml`).

| Suite | Guards | Command |
|---|---|---|
| Rust tests (~690 at v1) | everything: CRUD, mirror, sync, kill-points, e2e loop, deterministic 10⁶-iteration parser fuzz; ids are random, so tests capture them or use `tests/common/ids.rs` placeholders (TCK-0128) | `cargo test` |
| Feature-on leg (~720) | the embeddings surface | `cargo test --features embeddings` |
| Lint / format | zero warnings | `cargo clippy --all-targets -- -D warnings` · `cargo fmt --check` |
| Golden governance | markdown contract co-change | `scripts/check-goldens.sh` |
| SPA gates | types, ~203 vitest units, real build, ≤300 KB gz | `just check-spa` |
| Browser e2e (~39) | the served UI against hermetic seeded worlds | `just e2e` |
| Perf budgets | hot-path ceilings on a 10k fixture | `cargo test --release perf_ -- --ignored --test-threads=1` — **serial is load-bearing** (shared fixture world) |
| E2E loop | the whole agent loop in one shell walk (macOS + Linux) | `scripts/e2e-loop.sh` |
| cargo-fuzz targets | `parse_ticket_md`, `parse_spec_md`, `frontmatter_yaml` | `fuzz/` (libFuzzer; the committed deterministic harness runs in `cargo test`) |

Environment gotchas that bite (full list in
[CONVENTIONS.md](CONVENTIONS.md)): `~/.cargo/bin` is not on non-interactive
PATH; node comes from nvm (`source ~/.nvm/nvm.sh && nvm use default
--silent`); **env exports before the first binary invocation in any
script**; zsh does not word-split unquoted variables.

## 7. Deep-dive index and traceability

Where the truth lives:

| Question | Source |
|---|---|
| Exact CLI surface / flags | `ticket --help` (every subcommand) · SPEC §6 |
| Behavior semantics | [SPEC.md](SPEC.md) (§4 data model, §5 storage/mirror, §6 CLI, §7 server, §8 init, §10 integrity) |
| Schema DDL, migrations | `crates/ticket/src/store/schema.rs`, `consts.rs` |
| Markdown format | `render/mod.rs` + `tests/golden/` |
| SPA ↔ binary ↔ CI choreography | [build.md](build.md) |
| Decisions of record | `docs/adr/0001-anchored-comment-editor.md` · `docs/adr/0002-embedding-model.md` · `docs/adr/0003-per-worktree-database.md` |
| Conventions, gotchas, test patterns | [CONVENTIONS.md](CONVENTIONS.md) |
| Why it was built this way (history) | [HISTORY.md](HISTORY.md) · `docs/plan/` (frozen process archive: plan, STATE ledger, 31 run journals) |
| Open decisions | `docs/QUESTIONS.md` · the tracker itself (`ticket list`) |
| Release notes | `CHANGELOG.md` |

v1 build traceability (what each ticket delivered; run details in
`docs/plan/journal/TCK-*.md`):

| Ticket | Delivered | Where |
|---|---|---|
| TCK-0001 | workspace + CLI scaffold, frozen help tree, exit codes | `cli/`, `main.rs` |
| TCK-0002 | SQLite storage layer, schema v1, append-only migrations | `store/` |
| TCK-0003 | `init`, project registry, resolution order | `project/` |
| TCK-0004 | task CRUD, ID allocation, lifecycle | `task/`, `store/tickets.rs` |
| TCK-0005 | document hashes + composite revision | `hashes.rs` |
| TCK-0006 | description & spec commands | `task/mod.rs` |
| TCK-0007 | links (`blocks`/`related`), cycle checks | `store/links.rs` |
| TCK-0008 | theme registry | `theme/`, `store/themes.rs` |
| TCK-0009 | markdown output contract + goldens + `list` | `render/` |
| TCK-0010 | one-way mirror generation | `mirror/mod.rs` |
| TCK-0011 | drift detection, sync audit (warn-only) | `store/mirror_state.rs`, `sync/` |
| TCK-0012 | local skill install (+ drift test vs `--help`) | `skill/` |
| TCK-0013 | comments model & CLI | `comments.rs`, `store/comments.rs` |
| TCK-0014 | anchor re-anchoring engine | `comments.rs` (spike: ADR-0001) |
| TCK-0015 | questions lifecycle, needs-attention semantics | `questions.rs`, `store/questions.rs` |
| TCK-0016 | FTS5 search, schema v2 | `search.rs`, `store/fts.rs` |
| TCK-0017 | mirror auto-import (import-before-write) | `mirror/import.rs` |
| TCK-0018 | conflict resolution + full `ticket sync`, lost+found | `sync/resolve.rs` |
| TCK-0019 | `serve` + rust-embed assets, dist determinism | `server/mod.rs`, `server/assets.rs` |
| TCK-0020 | JSON API + parity harness | `server/api.rs` |
| TCK-0021 | SSE change feed | `server/events.rs` |
| TCK-0022 | anchored-comment-editor spike | ADR-0001 |
| TCK-0023 | SPA foundation, query cache, dist pipeline, `check-spa` | `spa/` |
| TCK-0024–0027 | board · editor · anchored commenting UI · Q&A panel | `spa/src/routes/`, `components/` |
| TCK-0028 | themes & links UI; deep-graph `chain`/`reaches` hardening | `Themes.svelte`, `store/links.rs` |
| TCK-0029 | embedding runner behind `--features embeddings` | `embed/`, ADR-0002 |
| TCK-0030 | `ticket similar` ranking | `embed/similar.rs` |
| TCK-0031 | v1 hardening: kill-points, e2e loop, fuzz, perf budgets (schema v3), staleness fingerprints, docs | `tests/`, `server/events.rs` |

Post-v1, the tracker dogfoods itself: TCK-0032–0039 (UX review + web-UI
polish passes, justfile recipes, drag-ghost fix) landed after v1; later
tickets are open backlog — `ticket list` is the live truth, not this file.
