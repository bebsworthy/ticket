# Ticket — Specification

- **Version:** 0.3.3 (changelog at the end of this file)
- **Date:** 2026-08-25
- **Status:** All questions resolved and integrated; the question log is empty. Everything unmarked is decided.

---

## 1. Purpose

Ticket is a deliberately simple task tracker for **personal, single-user projects**, optimized as the primary tracking interface for **LLM coding agents**, with a human-friendly web UI as the review/approval surface.

Two tensions drive every design decision:

1. **Trackers are too heavy** for personal projects (users, roles, sprints, epics, workflows).
2. **No tracker is too chaotic** — status lives in chat scrollback and the agent's memory, which does not survive sessions.

Ticket's answer: one binary, one embedded database per project, a git-friendly markdown mirror of everything, a CLI that speaks markdown natively, and a built-in question/answer loop between agent and human.

### Non-goals

- Multi-user / teams / permissions; authorship tracking (the model is author-blind)
- Sprints, epics, subtask hierarchies, roadmap management (the `release` field is a plain targeting number, not a managed entity)
- Notifications, calendars, SLAs
- Importers from other trackers (JSON export only in v1)
- Skill marketplace and binary distribution channels — postponed
- Auth beyond localhost binding

---

## 2. Product shape

```
┌─────────────────────────── one machine ───────────────────────────┐
│                                                                   │
│  agent (ZCode/Claude/…)          human                            │
│     │  skill: how to use CLI        │  browser                    │
│     ▼                               ▼                             │
│  ┌─────────────┐   HTTP    ┌────────────────────────┐             │
│  │ ticket CLI  │──────────▶│ ticket serve (optional)│─▶ Web SPA   │
│  └──────┬──────┘  (JSON)   │  Rust · axum · SSE     │  (embedded) │
│         │ direct SQLite (WAL)                             │       │
│         ▼                                                  │       │
│   <project>/.ticket/ticket.db ─────────────────────────────┘       │
│         │  mirror sync engine (generate ⇄ auto-import)            │
│         ▼                                                          │
│   <project>/docs/tasks/PRJ-0001-…/{ticket.md,spec.md,questions.md}│
│                                                                    │
│  ~/.config/ticket/projects.toml   (multi-project registry)         │
└────────────────────────────────────────────────────────────────────┘
```

**Decided architectural stances:**

1. **Database authoritative; markdown mirror is a synchronized projection** — with hand-edits re-imported automatically when there is no conflict (§5.2.1).
2. **Daemon-less core** — the CLI opens SQLite directly (WAL handles multi-process concurrency); `ticket serve` exists only to host the web UI.
3. **Rust, single binary** — no runtime dependencies on the user's machine.
4. **Web UI is an SPA** embedded in the binary; the JS toolchain is build-time only.

### 2.1 Technology choices

- **Language:** Rust. **CLI:** clap. **Database:** rusqlite with bundled SQLite, FTS5 enabled. **Config/registry:** serde + toml. **Hashing:** sha2. **Server:** axum + tower-http, SPA assets embedded via rust-embed. **Embeddings (M4, optional feature):** a local runner (fastembed-class); downloadable, never a hard dependency.
- **Frontend:** React or Svelte (final call at M3 kickoff); built ahead of time, embedded into the binary.

---

## 3. Concepts & terminology

| Term | Meaning |
|---|---|
| **Project** | One codebase/repository. Identified by a shortcode (e.g. `PRJ`). Independent DB and markdown tree. |
| **Ticket** | The unit of work. Called *task* in the CLI (`ticket task …`), with a `t` alias. |
| **Theme** | A cross-cutting concern a ticket relates to (e.g. "User experience", "Technical debt"). Managed registry (§4.5). |
| **Release** | The target application release a ticket belongs to (`1, 2, 3, …`). Plain per-ticket integer, not a managed entity. |
| **Open / Closed** | Status groups: `Idea, Backlog, Todo, Doing` = Open; `Done, Canceled` = Closed. |
| **Question** | A question raised (typically by the agent), answered/approved by the human through the web UI. Lifecycle: §4.3. |
| **Comment** | A remark anchored to a span of a ticket's description or spec. |

---

## 4. Data model

### 4.1 Ticket

| Field | Type | Notes |
|---|---|---|
| `id` | string | `<SHORTCODE>-<suffix>`, e.g. `PRJ-k3v9` (TCK-0128). The suffix is lowercase Crockford base32 (`0-9a-hjkmnp-tv-z`), random, at least 4 characters and longer as the project grows: the smallest `L ≥ 4` with `n² / (2·32^L) ≤ 0.25`, `n` = the project's rows (tombstones included) + 1 — L=4 up to 724 tickets, 5 up to 4096, 6 up to 23170. An all-digit suffix is never issued: `<SHORTCODE>-NNNN` is reserved for **legacy** ids (the pre-0.8 sequential `PRJ-0042`), so an alias can never shadow a live id. Case: input ids are canonicalized (prefix upper-cased, suffix lower-cased — `prj-K3V9` is `PRJ-k3v9`; no `i/l/o` folding). Ids migrated by `ticket migrate ids` keep their legacy id as a permanent **alias** (`ticket_aliases`, mirrored as `was:`): every surface resolves a legacy id to its ticket and answers with the canonical id. Shortcode charset `[A-Z][A-Z0-9-]{1,9}`. |
| `num` | integer | A **local, non-identity** insertion sequence (per clone, from `counters.ticket`; TCK-0128). Never parsed from or into an id; ordering never depends on it (creation order is `(created_at, id)`). No reader orders by it (TCK-0133 retired the `num`-derived board-rank seed: creation appends to the column tail). Kept in JSON. |
| `was` | string \| null | The legacy id a migrated ticket carried (TCK-0128; null otherwise). Mirrored as `was:`, shown on `task <ID>`; DB-owned, never revision-covered. |
| `title` | string | One line. |
| `status` | enum | `idea` \| `backlog` \| `todo` \| `doing` \| `done` \| `canceled`. Transitions are free-form. |
| `theme` | ref \| null | Slug into the theme registry. |
| `release` | integer \| null | Target application release. Formerly `version` in the concept. |
| `card_rank` | string \| null | Per-column board order key (TCK-0080): a fixed-width lexicographic key meaningful ONLY within the ticket's current Open status — string order IS the column order. Open columns order by it (ties `(created_at, id)` — equal keys are legal, e.g. two clones that appended to one tail; the next insert between them re-spaces the run); Closed columns never get one (they order by `closed_at` desc, q-000019). A creation (or an adoption without a `rank:` line) appends one step past the column tail. Never revision-covered: ordering is workflow state, not content. Mirrored per ticket as the `ticket.md` `rank:` line (TCK-0133, §5.2) — reversing q-000017's dedicated `_board.md` (TCK-0080), which conflicted on nearly every merge. The `priority` field (TCK-0041) was removed with all its surfaces (changelog 0.5); its schema column is orphaned at `none` — append-only rules forbid dropping it.
| `created_at` | datetime | ISO-8601 UTC. Set once. |
| `modified_at` | datetime | Updated on every write — except an imported history-only edit (TCK-0118), a record of past moves rather than an edit of the ticket. Database-only since TCK-0129 (not mirrored): per-checkout activity, like comments. Adoption derives it from the file (§5.2.1), so a fresh clone under-reports description/spec-only edits and never fabricates "just now". |
| `closed_at` | datetime \| null | Auto-set on entering a Closed status; cleared on reopen. |
| `status_changed_at` | datetime | When the ticket entered its current status (TCK-0108): stamped by every status change — creation, move, closed→closed, reopen — and by nothing else (title/description edits and rank-only drags keep it). Coincides with `closed_at` on close. Mirrored (`status_changed:` frontmatter, §5.2) and revision-covered (q-000028). Existing tickets were backfilled from `closed_at`, else `modified_at` (q-000029). Surfaces on JSON rows and the board card's age; the CLI's markdown output does not render it (q-000030). |
| `status_history` | `{status, at}[]` | Every status the ticket entered, oldest first (TCK-0118): creation is the first entry, each status change appends one, and the last entry is always `(status, status_changed_at)`. Same-status writes record nothing. Empty for a **legacy** ticket whose moves predate the field (no backfill — storage schema 11 adds a nullable column); its first status change seeds the history with the status it leaves, at its `status_changed_at`, before appending the new one. Mirrored (`history.log`, §5.2 — TCK-0130; the `history:` frontmatter block before that) and revision-covered. Surfaces on JSON rows and `GET /api/history`; the CLI's markdown output does not render it. |
| `revision` | string | Composite hash (see below). Database-only since TCK-0129 (recomputable from content; `task <ID>` and `--json` still show it). |
| `desc_hash` / `spec_hash` | string | Content hashes of description and spec. Comment anchors reference these. Adding a comment changes neither the document hashes nor `revision` — comments live outside the ticket row (§4.2) and anchors pin the document hash, not the composite revision. |
| `description` | markdown | High-level *what & why*. |
| `spec` | markdown | Technical implementation plan. Owned mostly by the agent. |
| `comments` | Comment[] | §4.2. |
| `questions` | Question[] | §4.3. |
| `links` | Link[] | §4.4. |
| `deleted_at` | datetime \| null | Soft delete; tombstones retained. |

`revision` = hash(`desc_hash`, `spec_hash`, metadata fields) — the metadata
stream covers every mirror-importable field: title, status, theme, release,
closed_at, status_changed_at (TCK-0108), status_history (TCK-0118 — the space-separated `status@at` tokens, `-` when empty), id. The `priority` slot TCK-0041 inserted went away again with
the field (changelog 0.5). `card_rank` is deliberately NOT hashed: ordering
is workflow state, and hashing it would churn every revision (and through
`embedded_revision` re-embed vectors) on each board drag — the SSE watcher
announces rank-only deltas through a board-order fingerprint instead (§7).
Rank writes still bump `modified_at` (strictly monotonic), never the
revision; every rank write regenerates the moved tickets' `ticket.md`
(`rank:`) in the same command, so `mirror_state` stays current. A rank
written to the database in a crash window can be overwritten by a file
rank: last-write-wins on order only.

### 4.2 Comment

```jsonc
{
  "id": "c-7k2m9xq",
  "date": "2026-08-24T12:00:00Z",
  "target": "spec",               // "desc" | "spec"
  "target_revision": "a1b2c3d",   // document hash (desc_hash/spec_hash) at comment time
  "from": "L3-C1",                // line-char start in that revision
  "to":   "L6-C270",              // line-char end in that revision
  "src_text": "The cat jumps on the table",  // quoted anchor text
  "text": "This contradicts the constraint in PRJ-0007.",
  "status": "open"                // "open" | "closed"
}
```

- **Author-blind by design** (single-user assumption) — there is no author field on comments or questions.
- **Anchoring:** `from/to` + `src_text` are recorded against the document hash at comment time. When the document changes, positions are re-anchored by exact-then-fuzzy match of `src_text`; line/char offsets are hints, not truth. If re-anchoring fails, the comment is flagged `drifted` (still readable, no highlight). Date-based anchoring is rejected.
- **Ids (TCK-0131):** `c-` + a random lowercase Crockford base32 suffix (TCK-0128's generator, drawn inside the insert transaction): at least 7 characters, longer by the birthday rule over the project's comment + question count, never all digits — so a new id never collides with a legacy sequential `c-000123`, which lives on as an alias (`discussion_aliases`, per ticket) that every `<cid>` argument and API route resolves (case-insensitive). `comment add` prints the new id alone on line 1, then the rendered block. Lists order by creation stamp (`created_at, created_n, id`), not by id.
- **Comments travel through git (TCK-0131):** every op appends one event to the ticket's `discussion.jsonl` (§5.2) — the source of truth; the DB rows are a cache rebuilt by replaying it. Anchors (`from`/`to`/`target_revision`/`drifted`, and `src_text` once stored) are local cache, never logged: a replayed comment whose `rev` is the current document hash lands verbatim; otherwise it re-anchors once against the current document with its logged positions as hints. `comment edit` sets `date` (the add stamp stays `created_at`); `remove` is terminal. The CLI (`task show`) and the web UI render them; no other mirror file carries them.

### 4.3 Question

```jsonc
{
  "id": "q-7k2m9xq",
  "date": "2026-08-24T12:00:00Z",
  "status": "open",               // "open" | "answered" | "resolved"
  "question": "Should the markdown mirror be regenerated on every write or debounced?",
  "suggestions": [
    { "text": "Every write — simpler, always consistent", "approved": true  },
    { "text": "Debounced 500ms",                              "approved": false }
  ],
  "answer": {                     // free-form human answer
    "date": "2026-08-24T14:10:00Z",
    "text": "Every write. Consistency beats performance here."
  },
  "revised": null,                // last reopen date (TCK-0106), null until reopened
  "was": "q-000045"               // TCK-0131: the legacy id, only on a migrated question
}
```

Ids and storage (TCK-0131) follow §4.2: `q-` + a random suffix (≥ 7, never all digits), a legacy `q-000045` resolving as an alias (the JSON view names it as `was`, so a pre-migration `focus=` link still lands); every op appends its event to the ticket's `discussion.jsonl` and `questions.md` stays a generated, never-imported view of the fold. A `question add` batch shares one stamp with consecutive `n`, so the batch order survives; questions list oldest first (`date, created_n, id`; the project inbox breaks same-second ties by local insertion order). `resolve` records the eid of the last decision it saw (`basis`, §5.2.1).

Lifecycle: `open` → (human approves ≥1 suggestion **or** writes `answer`) → `answered` → (agent confirms it acted on it) → `resolved`.

Revision (TCK-0106): `resolved` refuses `answer`/`approve`; `reopen` is the one way back, for a decision the owner reverses after the agent acted on it. `reopen` moves `resolved` → `answered`, clears every approval, keeps the answer text (overwritten by the next `answer` — no answer history), and stamps `revised` (strictly after every date the question carries; it stays set after the next resolve). A question left with neither an approval nor answer text lands in `open` instead, so the status is always derivable. `reopen` on `open`/`answered` is Invalid. Then the decision changes through the ordinary verbs and the agent resolves again after acting on it. Sibling invariance holds (ticket `modified_at` only; no reindex — no searchable text changes). Markdown: a reopened question's block heading reads `## <qid> · <status> · revised <YYYY-MM-DD HH:MM>` (additive; never-reopened questions keep their bytes; collapsed resolved id lines are unchanged).

### 4.4 Links

| Kind | Semantics | Storage |
|---|---|---|
| `blocks` | This ticket blocks the other. | Stored once, on the *blocking* ticket; the inverse is derived. |
| `blocked_by` | Inverse of `blocks`. | Derived on read. |
| `related` | Loose association. | Symmetric; stored once under the lower id. |
| `parent` | The other ticket is this ticket's parent (TCK-0116: a feature split into implementation tickets). | Stored once, on the *child* (`parents` table, `child` primary key — schema v9); mirrored as `parent:` on the child. |
| `children` | Inverse of `parent`. | Derived on read; never stored, never mirrored. |

Cycles in `blocks` are permitted but produce a warning in output.

**Links on import (TCK-0132).** `blocks:` and `related:` in `ticket.md` are imported like `parent:` (§5.2.1): a hand edit or a pull adds and removes edges with set semantics, validated before any field applies (an unknown id, another project's id or the ticket itself is a conflict); `related` is one symmetric edge rendered on both endpoints, so a one-sided edit applies and the other endpoint's file is regenerated. An imported edge that closes a `blocks` cycle applies, and the import line names the cycle (`· blocks changed (cycle: A → B → A)`) — never a conflict. On import (only), a **tombstoned target is accepted** for `blocks`, `related` and `parent` alike — soft delete keeps edges, and a pull may land the target's `deleted:` before the edge, so pull order never matters; `link add` stays strict.

**Parent tickets (TCK-0116).** A feature is a parent *ticket*, not a separate epic object.

- At most one parent per ticket. `link add parent <OTHER>` on a ticket that already has one **replaces** it; the output says `replaced parent <OLD>` (markdown line; `--json` `replaced`). Adding the current parent again is the shared duplicate Conflict; `link remove parent <OTHER>` when OTHER is not the parent is the shared "no such link" NotFound.
- Validation runs the `blocks` order — ticket exists and is live, not itself, same project, OTHER exists and is live — then the **cycle refusal**: walking up from OTHER through stored parents must not reach the ticket (Invalid, exit 1, the path in the message: `… parent cycle C → P → G → C`). Unlike `blocks`, a parent cycle is never stored. Nesting is allowed (a parent can itself have a parent); views show direct children only.
- Like every link op, parent ops never touch either ticket row (no `modified_at` bump, no revision change). Soft delete keeps the edge; purge removes it on both sides.
- "Closed" = `done` | `canceled`. Counts and the rule below take **live children only** (tombstoned children keep their edge but never count — the TCK-0093 blocker rule). The `children` views (show, links, detail, brief) list live children only, in `(created_at, id)` order; a ticket's `parent` is shown even when that parent is tombstoned (links keep their targets).
- **Suggested status:** `null` without live children; otherwise the most advanced status among the open live children, in board lane order `idea < backlog < todo < doing`; with no open child, `done` when any child is done, else `canceled`. A status outside the six never counts. **Mismatch** = the parent has live children and `status != suggested_status`.
- **Parent status stays manual: the rule warns, never blocks, never moves anything.** Four messages (exit code untouched — 0 stays 0; 2 stays reserved for drift/sync):
  1. The parent itself moved into a closed status while it has open children (`kind: "open_children"`):
     ```
     warning: P closed with N open children: C1, C2.
       Reopen it if the feature is incomplete: ticket task P move <suggested>
       Or make a child a plain relation:       ticket task C1 link remove parent P
                                               ticket task C1 link add related P
     ```
     (`1 open child` in the singular.)
  2. A child-side change leaves an OPEN parent with no open children (`kind: "close"`, suggesting `done` or `canceled`): `note: C closed — P has no open children left (k/n closed). Close it if the feature is complete: ticket task P move done`. Like every child-side message it fires whenever the suggestion CHANGED — including a shift between the closed suggestions (an open parent whose only child is canceled gets the note again, suggesting `done`, when a done child is linked). A CLOSED parent never gets message 2: a done ↔ canceled shift under it is quiet (message 4 covers a child that opens).
  3. A child-side change moves the suggestion to an open status that differs from an OPEN parent's status (`kind: "match"`), in either direction: `note: C moved to S — its parent P is in PS. Move it to match: ticket task P move S`. When the child's own status is not the suggestion (it closed, left, or was deleted), the line names what drives it: `…its parent P is in PS, and its most advanced open child is now S. Move it to match: …`.
  4. A child opens under a CLOSED parent — reopened, created open, linked or restored while open (`kind: "reopen"`): `warning: C is open but its parent P is PS. Reopen it: ticket task P move S`. Only when this very child became open (another open child moving under a closed parent is quiet).

  The subject phrase follows the change: `C moved to S` / `C closed` (status move), `C created as S` (`task new --parent`), `C linked as a S child` / `C unlinked` (parent link add / remove or replace — an unlinked child's line reads `its former parent`), `C deleted`, `C restored` / `C restored as S`.
- **What fires:** child-side changes only — a status move (`move`, an `update`/PATCH carrying a status change), `task new --parent`, `link add|remove parent` (both the old and the new parent are evaluated on a replace), child soft delete, purge and restore. A child-side message fires only when that parent's suggestion **changed** and no longer matches the parent's status — a move that does not change the suggestion prints nothing. **Moving the parent itself** fires only message 1 (a ticket that is both a parent and a child also gets the child-side rule for its own parent). Tombstoned parents never message. Mirror imports (hand edits) never message — the board's lasting mismatch badge covers them.
- **Channels:** markdown mode prints each message to stderr verbatim (it carries its own `warning:` / `note:` prefix; message 1 is multi-line). `--json` and the API append the same strings to `data.warnings` (after any drift warnings) and add the structured twin `data.parent_hint` = `{parent, parent_status, suggested_status, kind, open_children}` for the first fired message plus `data.parent_hints` = every fired one in order (a parent close and a child-side rule can both fire on one move; a replace can fire for both parents). Both keys are absent when nothing fired. Advisory lines never turn an exit 0 into 2 nor an HTTP 200 into 409.
- **Bulk moves** are a UI concern (the server has no batch endpoint): the SPA collects at most one hint per parent from the individual responses, and drops a parent's hint when the batch closed that parent and all its children together (§7).

### 4.5 Theme

Registry per project: `{ slug, name, description?, color? }`. Tickets reference by slug (rename-safe). Deleting a theme is blocked while tickets reference it.

**Registry file (TCK-0132).** Every theme is mirrored as `<task_dir>/_themes/<slug>.toml` (the seeded defaults included), written or removed by every theme op and by the sync import pass:

```toml
# generated by ticket; theme mirror-sync — hand edits import (SPEC §4.5)
name = "Mirror sync"
description = "Import, export and merge of the markdown mirror"
color = "#3b82f6"
```

The file name is the slug; only `name`, `description` and `color` are allowed (unknown keys, an invalid slug or color — the `theme add` rules — or unparseable bytes are a conflict on the file). One file per theme: two clones adding different themes add different files and never conflict; a deletion is a removed file, which git merges as a delete. Hand edits import (§5.2.1, "Themes on import"); theme ops import pending theme-file changes first and never overwrite a hand-edited file (a conflict warning, exit 2).

### 4.6 Asset

Media attached to a ticket (TCK-0086): `{ id (a-NNNNNN), ticket, filename, mime, size, sha256, caption?, created_at, deleted_at }` (schema v6).

- **File-authoritative:** the bytes live ONLY in the mirror file `<task_dir>/<ID>-<slug>/assets/<filename>` — committed to git like every mirror artifact. The database row is metadata; it never holds a copy. A fresh clone + `ticket sync` rebuilds every row by hashing and sniffing the files (self-sufficient mirror).
- `filename` is sanitized at add time (basename only, control characters stripped, no leading dots, ≤ 80 bytes) and unique among the ticket's live assets (a `-2` suffix disambiguates); the (ticket, filename) pair carries a partial UNIQUE index.
- `mime` is sniffed from magic bytes at add/import time — never a client-claimed value. Raster images (png/jpeg/gif/webp) and PDF are recognized; everything else (SVG explicitly included: scriptable, so never renderable inline) is `application/octet-stream`.
- Per-file cap: **16 MiB** — equal to the server body cap so the CLI and the API accept exactly the same files.
- Sibling invariance: asset ops bump only the ticket's `modified_at` (never the hashes/revision — the comment/question rule). The sync engine's reconcile writes (adoption, byte-drift import) are bookkeeping and bump nothing.
- `asset remove` is a soft delete: the row tombstones and the mirror file is deleted; git history retains the bytes.
- Searchable: filename + caption enter the FTS index as `asset` rows (§6 `--scope assets`).

---

## 5. Storage

### 5.1 `.ticket/` (authoritative)

```
<project>/.ticket/
  config.toml      # shortcode, project name, task_dir, schema version, created_at
  ticket.db        # SQLite (WAL mode): tickets, comments, questions, links,
                   # themes, counters, FTS index, mirror file hashes,
                   # assets (metadata only — §4.6), (optional, M4) embeddings
  ticket.db-mirror.lock  # the cross-process mirror lock (§10, TCK-0136):
                   # advisory flock; contents informational (holder pid,
                   # command, since); never deleted; covered by the same
                   # ignore rule as the DB's -wal/-shm sidecars
```

`config.toml`:

```toml
shortcode  = "PRJ"
name       = "Ticket"
task_dir   = "docs/tasks"     # relative to project path; must resolve inside it
version    = 1                # storage schema version
created_at = "2026-08-24T16:30:00Z"
```

### 5.2 Markdown mirror (projection)

```
<task_dir>/
  PRJ-k3v9-Implement_the_smurf_in_the_zorglub/
    ticket.md       # metadata (frontmatter) + description     — hand-editable, imported
    spec.md         # spec                                       — hand-editable, imported
    assets/         # attached media files (§4.6) — file-authoritative: the
                    #   bytes live HERE; the DB rows are metadata. Orphan
                    #   files adopt; hand-replaced bytes import (file wins);
                    #   a missing file with a live row is a conflict — never
                    #   fabricated
    questions.md    # generated Q&A view, not imported
    history.log     # status history, one status@timestamp per line — merge=union,
                    #   imported with ticket.md (TCK-0130); absent while empty
    discussion.jsonl  # comment + question event log, one JSON event per line —
                    #   merge=union, append-only, replayed on import (TCK-0131);
                    #   absent while the ticket has no comments/questions
  _themes/<slug>.toml  # one per theme (§4.5) — hand-editable, imported (TCK-0132)
  _purged.log       # purge propagation, `purge|restore <ID> <ts>` lines —
                    #   merge=union, append-only (TCK-0132); created by the
                    #   first purge
```

- **Purges propagate as `_purged.log` (TCK-0132).** One line per event, `purge <ID> <timestamp>` (appended by `task <ID> delete --purge` in the same pass that removes the directory) or `restore <ID> <timestamp>` (appended when `--keep-file` resurrects a purged ticket); an optional fourth field is reserved for TCK-0137's actor. The latest entry per id wins (on an equal timestamp `restore` wins); blank lines, git conflict markers and malformed lines are skipped, so a union merge is again a valid log. Never regenerated, never `mirror_state` tracked.

- **Comments and questions travel as `discussion.jsonl` (TCK-0131).** One compact JSON object per line, keys in this fixed order, `\n`-terminated, never pretty-printed:
  `{"v":1,"eid":"<16 hex>","at":"<UTC>","n":0,"op":"comment.add","id":"c-7k2m9xq","by":null, …payload}`.
  `v` is the format version (a higher one than this build reads is a conflict: "written by a newer ticket"); `eid` = the first 16 hex of sha256 over the canonical line with `"eid":""` (content-addressed — union duplicates collapse, a mangled line fails verification); `at`/`n` are a hybrid logical clock — the writer stamps `at = max(now, the op's floor, the newest at in the log)` (floors: an edit/answer/reopen strictly after the entity's last date) and `n = 1 +` the highest `n` at that `at` (0 when none), so an event written after seeing another sorts after it; `by` is the actor slot (TCK-0137 fills it; `null` in v1, ignored by the fold). Ops: `comment.add {target, rev, from, to, src, text, was?}` (`rev` = the document hash), `comment.edit {text}`, `comment.close`/`reopen`/`remove {}`, `question.add {text, suggestions, was?}` (a batch shares one `at` with consecutive `n`), `question.answer {text}`, `question.approve {suggestion}` (1-based), `question.resolve {basis}` (the eid of the last decision its writer folded), `question.reopen {}`; `was` (the legacy id) appears only on backfilled adds. An unknown key, unknown op, mistyped field or missing trailing newline is a conflict — never a silent drop.
- The comment/question rows are a cache of the log's fold (§5.2.1); anchors stay local (never logged). The file holds only what the log holds: no document positions are ever rewritten into it.
- **Board order is per ticket (TCK-0133).** Each `ticket.md` carries its
  `card_rank` as `rank:` (below); restoring a project from markdown
  alone restores every column's order. The project-level `<task_dir>/_board.md`
  TCK-0080 generated is **retired** — not generated, not read, not
  imported, not even as a read-only view (any committed aggregate of
  every ticket conflicts on concurrent drags). The next mutating
  `ticket sync` (and `ticket migrate ids`) retires an existing one once:
  bytes matching its recorded generation or the canonical render of the
  current order → the file and its `mirror_state` row are deleted
  (`retired: <path> deleted …`; `--json` `retired_board: {path,
  deleted: true}`) and the user commits the deletion; a drifted or
  unparseable file is left in place, its row dropped, with the stderr
  warning `_board.md is no longer read (order lives in each ticket.md
  rank:) — its unimported edits were not applied; delete it`
  (`deleted: false`; never a conflict). Upgrade precondition: run
  `ticket sync` with the old binary first, so a pending `_board.md` hand
  edit imports before the file retires. The board lives in the SPA,
  `ticket list` and `ticket order <status>`.
- Directory name = `<ID>-<title_slug>`; **the directory is renamed when the title changes** — a plain atomic rename, in a git repo or not (TCK-0136: no `git mv`, so a rename never touches a git index or stages anything; git's similarity-based rename detection records the move as a rename at `git add -A`/commit time — a near-empty `ticket.md` whose title line is most of its bytes may pair as delete+add for that one file). The ID remains the stable identity for all references and links.
- `ticket.md` layout:

```markdown
---
id: PRJ-k3v9
was: PRJ-0042

title: Implement the smurf in the zorglub

status: doing
closed:
status_changed: 2026-08-24T11:00:00Z

theme: user-experience

release: 2

created: 2026-08-24T10:00:00Z

blocks: [PRJ-m2x7]

related: [PRJ-q8r4]

parent: PRJ-d4p2

rank: 131072
---

# Description

The zorglub needs a smurf because …
```

- **Field groups (TCK-0129).** The frontmatter is a fixed sequence of groups separated by exactly one blank line: `id, was` · `title` · `status, closed, status_changed` · `theme` · `release` · `created` · `blocks` · `related` · `parent` · `rank` (TCK-0133) · `deleted` (present only on a tombstone). git merges touching hunks as one conflict, so fields that change independently sit in separate groups — two clones editing different groups (say `title:` and `status:`) merge with plain git; fields a status change always moves together share one group. Same-field edits on both sides (including concurrent additions to one flow list) still conflict. Later fields join as their own group in order (`assignee`).
- **No volatile lines (TCK-0129).** `ticket.md` carries no `modified:` and no `revision:` line — both are database state (`task <ID>` and `--json` show them) — so a write that changes nothing shareable (a comment, a question, an asset) leaves the file's bytes alone; a board drag rewrites only the moved tickets' `rank:` lines (TCK-0133). Files written before 0.8.1 (the dense layout with both lines, or a `priority:` line) still import and adopt; the lines are tolerated and dropped, never a conflict. Such a file that is clean (bytes as generated) is rewritten once by the next mutating `ticket sync` (reported as `reformatted: N`; the read-only audit, `GET /api/sync`, reports the pending count as `outdated: N`, `--json` keys `reformatted`/`outdated`, informational, never attention); any other write of the ticket lands the new layout too. A drifted old file imports as usual (or stays a conflict) and loses the lines on its next regeneration.
- `was:` (TCK-0128) follows `id:` only on a migrated ticket: its legacy id (the `ticket_aliases` row). Not revision-covered and DB-owned: a hand edit or removal is ignored on import and the regeneration restores it. On adoption (a fresh clone) the alias is recorded; a value that is not a legacy id of this project, or that is already the alias of a different id, is a conflict.
- `history.log` (TCK-0130; TCK-0118's `history:` frontmatter block until then) is the status history beside `ticket.md`: one `status@timestamp` line per entry, oldest first, each ending in a newline — no header, no comments, written in the folded form (§5.2.1). Both clones appending a move to one ticket used to conflict in the `history:` block; the log is merged by git's built-in `merge=union` (the committed `.gitattributes` block `ticket init` writes, §8 — no driver, no per-clone configuration). The file is absent while the history is empty (a legacy ticket), never "missing". It is a mirror file in its own right (`mirror_state` row, drift classification, directory rename, purge, `--keep-file`/`--keep-db` as `<ID>:history.log`; deleted while its hash is recorded → conflict) but imports **together with `ticket.md`** (§5.2.1). A move writes `ticket.md` then the log: a crash between the two leaves the log clean but behind the database, which the next `ticket sync` rewrites (counted under `reformatted`). The TCK-0137 token form `status@timestamp@actor` is accepted already (the actor is ignored).
- **Legacy `history:` blocks** still parse (old files and old-binary branches). A clean file carrying one is rewritten by the next mutating `ticket sync` into `ticket.md` without the block plus `history.log` — the TCK-0129 catch-up (`reformatted`/`outdated`), quietly: no import, no conflict, `modified_at` unchanged. Upgrade path per repo: `ticket init <CODE>` (installs the `.gitattributes` block), `ticket sync`, commit both.
- `rank:` (TCK-0133) is the ticket's board rank: the numeric value of its `card_rank` key (key `000000131072` is written `rank: 131072` — an integer hand-edits easily and needs no YAML quoting), or a bare `rank:` when the ticket has none (a closed status, q-000019, or a malformed database key). Its own group after `parent:`, so a drag never shares a hunk with another field: drags of different cards on two clones touch different files and merge clean; both sides moving the same card conflict on the `rank:` line alone, which the import settles (§5.2.1). Not revision-covered (§4.1). Files written before 0.8.3 lack the line: a clean one is rewritten once by the next mutating `ticket sync` (the TCK-0129 catch-up, `reformatted`/`outdated`, quietly — no import, `modified_at` unchanged); the same catch-up rewrites a clean file whose `rank:` trails the database (a crash window).
- `parent:` (TCK-0116) is the ticket's stored parent id, or a bare `parent:` when it has none (the `closed:` convention); it follows `related:`. Children are derived and never written to the parent's file. Files written before 0.6.21 lack the line and read as "no parent"; each file gains it on its next regeneration.
- `ticket.md` ends on the canonical description bytes — exactly one terminating newline. When the description is **empty** the file ends at the `# Description` heading plus that single newline: the heading's separator blank line only ever precedes content, so a lone separator would read as a blank line at EOF and fail `git diff --check` (TCK-0040). The import path strips at most one newline after the heading, so both shapes round-trip to the same stored description.
- Mirror writes are atomic (temp file + rename) so git never observes partial states.

### 5.2.1 Mirror sync engine

Direction: **DB → files** on every write; **files → DB** on detected hand-edits. Policy: *auto-import if no conflict; ask to resolve if conflict.*

1. The DB stores the content hash of every generated file (`mirror_state`).
2. Before regenerating a file (and on `ticket sync`):
   - file hash == stored hash → no hand edit; regenerate freely.
   - file hash != stored hash → hand edit detected:
     - **DB unchanged** since that file was last generated → **auto-import**: parse `ticket.md` (frontmatter + description) or `spec.md` (spec body), apply to DB, regenerate.
     - **DB also changed** → **conflict**: never auto-decide. Report both versions; resolve with `ticket sync --keep-file <path>` / `--keep-db <path>` (non-interactive) or an interactive picker when on a TTY.
3. A file that fails to parse is treated as a conflict, never silently overwritten.
4. `ticket sync` with no arguments: audit all projects/tickets — perform safe auto-imports, list conflicts. Exit code is non-zero while conflicts remain (agents can detect); `--json` supported.

Importable surface is deliberately narrow: `ticket.md` frontmatter fields (TCK-0132: `blocks`, `related` and `deleted` included) + description, `history.log` (with `ticket.md`, TCK-0130), `spec.md` body, the `discussion.jsonl` event log (TCK-0131, below), the theme files `_themes/<slug>.toml` and the purge log `_purged.log` (TCK-0132, below). Everything else (ids, `was`, counters, comment anchors) is DB-owned; `questions.md` stays a generated, never-imported view. A hand-written `parent:`, `blocks:` or `related:` id may be a legacy id: it resolves through the alias table (TCK-0128).

**Pass order (TCK-0132).** Every `ticket sync` (and `POST /api/sync`) import pass runs: (1) the purge log, (2) theme adds and updates, (3) tickets — imports, then adoptions, (4) theme removals. The import scope always includes tombstoned tickets (a pulled restore or link edit of a tombstone must be seen); `--all` governs only the report scope — without it the report lists live tickets plus any tombstone that is in conflict.

**`blocks:`/`related:`/`deleted:` on import (TCK-0132).** Link and tombstone ops never move the revision, so — like `parent:` — each line is diffed against the value last GENERATED into that file (`mirror_lines`, schema v14: the `blocks`/`related` lists and the `deleted` stamp per ticket) as a 3-way merge with the database: for each list, with F the file's set, B the generated baseline and D the database's, `adds = (F − B) − D` and `removes = (B − F) ∩ D` — database-side changes since the generation survive, only what the file changed applies, and the result is idempotent (adding a present edge or removing an absent one is a no-op, never the duplicate Conflict or "no such link"). Without a baseline (a file generated before 0.9.1, an adoption, `--keep-file`) B := D, so the file wins on every difference. Adds are validated before any field applies: an unknown id, another project's id or the ticket itself is a **conflict** (`blocks: <ID> cannot be imported: …`); a legacy id resolves through the aliases; a tombstoned target is accepted (§4.4); an id the purge log lists is dropped with a `note:` (the purge propagated). `related` changes regenerate the other endpoint's file (guard on: a pulled endpoint imports its own file first; a clean one is rewritten) — a pull carrying both endpoints changed the same way converges with no ping-pong. A new `blocks` edge that closes a cycle applies; the import line names it (`· blocks changed (cycle: A → B → A)`, `--json` `cycles`). `deleted:`: deleted in the file but neither in the baseline nor the database → soft delete with the file's stamp (after every other field); deleted in the baseline and the database but gone from the file → restore (before the field patch); a stamp-only edit is ignored, like `closed:`; a malformed stamp is a conflict. The import note lists `blocks`, `related`, `deleted`. **Adoption** reads `deleted:` (a canonical stamp adopts the row tombstoned — never resurrected; malformed → conflict) and sets `blocks`/`related` (with `parent:`) after every directory of the run has adopted, with the same validation (a bad id conflicts on that `ticket.md`, nothing linked).

**Themes on import (TCK-0132).** Each `_themes/<slug>.toml` is `mirror_state` tracked; `mirror_themes` (schema v14) holds the fields last generated per slug. Per slug:
- *file and baseline:* per field, a change only in the file applies, a change only in the database regenerates the file, different changes on both sides are a **conflict** on the file (`--keep-file` applies the file's fields, `--keep-db` archives the file to `.ticket/lost+found/` and rewrites it);
- *file, no baseline:* an add from another clone — created; when the database already has the slug (both sides added it) the file wins on every difference;
- *baseline, no file:* deleted elsewhere — when the database still equals the baseline the theme is removed (in step 4; still referenced, live or tombstoned → a conflict naming the referrers), otherwise a conflict (`--keep-db` rewrites the file, `--keep-file` removes the theme). Absent files are **never** regenerated here — that would undo the other clone's deletion;
- *database only:* a crash window — the file is written. With no `_themes/` directory at all (the first sync after the upgrade) every theme is written and nothing removed, quietly; beside an existing directory a seeded default with neither a file nor a baseline (a fresh database seeded it; the directory never had it) is removed while unreferenced — the directory wins;
- unparseable bytes, an unknown key, a file name that is not a valid slug, an invalid color → conflict.
Imported themes report as `imported: <task_dir>/_themes/<slug>.toml · name, color changed` (or `· added` / `· removed`).

**Purge propagation (TCK-0132).** The import pass reads `_purged.log` first: each id whose latest entry is a purge and that still has a row is purged locally through the same core as `task <ID> delete --purge` (store cascade, directory removal, survivor regeneration) and reported as `purged:   <n>  <ID> · purged on <ts> by another clone` (`--json` `purged: [{id, at}]`) — never as `missing`, exit 0. When the ticket's directory still holds files (local work the pull did not delete: a modify/delete merge, an uncommitted file) each one is a **conflict** (`purged on <ts> by another clone — --keep-db purges it here too, --keep-file restores it`), never a silent loss: `--keep-db` archives every remaining file to `lost+found` and purges; `--keep-file` appends a `restore` line (which propagates the same way) and lands the ticket from its files. **Adoption** of a directory whose id the log lists (a stale branch reintroducing it) is the same conflict: `--keep-db` archives and removes the directory, `--keep-file` restores it (a `restore` line, then the ordinary adoption). A missing directory whose id is not in the log stays `missing`. Survivors' discussion logs, history logs and ranks are untouched (the purged ticket's own rows go with the cascade).

**`discussion.jsonl` (TCK-0131) — a grow-only event set, not the revision guard.**
- *Fold* (pure, order-independent): parse every line (conflict-marker lines skipped like `history.log`'s, so a merge without the attribute keeps both sides), verify each eid, dedupe by eid, sort by `(at, n, eid)`, apply. An event on an unknown id waits for its `add`. Comments: `add` sets `created_at = date = at`, open; `edit` sets text and `date`; `close`/`reopen` set the status (same-status no-op); `remove` sets `deleted_at` and is terminal. Questions: `add` sets `date = at`, open; `answer` sets `answer_text`/`answer_date`, `approve` its flag, both → answered. **Concurrent reversal:** an `answer`/`approve` landing on a resolved question applies and makes it answered with `revised = at` (approvals kept) — the TCK-0106 "decision changed after the agent acted" state. **Stale resolve:** a `resolve` applies only when its `basis` is the question's last decision eid at its position; otherwise it is a no-op (the question stays answered) and the importing `ticket sync` prints a `note:` line (`data.notes`; exit code unchanged). `resolve` on open is a no-op; `reopen` follows TCK-0106 on resolved and is a no-op otherwise. Local verbs keep their strict errors; only the fold is lenient. The same id added twice with different content (a cross-clone id collision) is a **conflict** on the log.
- *Replay* (one transaction): unknown eids are inserted, then the fold is upserted in place (never delete + reinsert, so the SSE sweeps see real deltas) and FTS reindexed when text changed; `modified_at` rises to the newest imported `at` (never lowered, never "now"). A new comment whose `rev` is the current document hash lands verbatim; otherwise it re-anchors once (exact, fuzzy, else drifted with its `rev` kept). Replay runs after `ticket.md`/`spec.md` imports and before `questions.md` renders; legacy aliases arrive with the `was` of backfilled adds.
- *File policy:* a file whose event set equals the database's is clean in any line order (its hash is recorded; it is not rewritten); file events the database lacks are replayed (every mutation's import pass and `ticket sync`); database events the file lacks are appended to its bytes in fold order (atomic) — a local op appends exactly its own line, and a replayed event is never re-emitted. An absent file is fine while the ticket has no events and is (re)written whole otherwise — a deletion cannot remove events; a file behind the database is caught up quietly by the next mutating `ticket sync` (`reformatted`/`outdated`, never attention), which is also how an upgraded project gets its logs. Unparseable bytes, a bad eid or a collision are a **conflict**, preserved byte for byte: `--keep-db` archives the file to `.ticket/lost+found/` and rewrites it from the database; `--keep-file` replays it once it parses (a still-broken file is a hard error). Discussion drift never makes `ticket.md` conflict, and vice versa.
- *`questions.md` beside it:* a `questions.md` whose bytes equal the current render is clean whoever generated it (another clone's view of the same log); with pulled events pending, a changed `questions.md` is that clone's view — regenerated from the replayed log, its previous bytes archived to `lost+found` (with a note) when they differ from the new view (a git conflict on the view, or a hand edit riding the pull). A hand edit with nothing pending stays the Q-034 conflict.
- *Backfill (schema 13):* every pre-existing comment/question row gets a content-derived id (base32 of sha256 over kind, ticket, legacy id, date and text; ≥ 7 chars, never all digits — deterministic, so two clones holding the same legacy number get different ids), an alias, and the minimal event sequence whose fold reproduces it exactly (comment add stamps clamped so the legacy order survives); the files appear on the next `ticket sync`. `ticket migrate ids` re-keys the log's ticket column but never rewrites discussion text (legacy mentions keep resolving through the ticket alias); a comment's `src_text` (anchor cache) is rewritten as before.

**`rank:` on import (TCK-0133).** Valid values are `0 < v < 10^12`; anything else (out of range, not an integer) is a conflict naming the line, checked before any field applies. It is an edit only when its key differs from the database's `card_rank`; a missing or bare line is never an edit (the regeneration re-adds it). With a status change in the same file (a pulled move) the file's rank wins — the card keeps its moved-to place, as with `status_changed:`; a status edit whose rank still equals the old key appends to the target column's tail, as any move does; in a Closed status the line is ignored. Applied like a board write: `modified_at` moves (strictly monotonic), never the revision; the import note lists `rank`. **Conflict-marked rank:** before parsing, `ticket.md` text whose every git conflict hunk holds only `rank:` lines (one per side, plus an optional diff3 base) has each hunk replaced by the **lower** valid key (an invalid side yields to the valid one) — two clones that both moved one card never need a human; the file is regenerated clean after the import. Any other hunk leaves the file unparseable: a conflict, as for any marked file. **Adoption** keeps a valid file rank; without one an open ticket appends to its column tail. Two clones appending to one tail produce equal keys: legal, ordered by `(created_at, id)` on every clone with no write, and healed lazily — an insert between equal keys re-spaces only the colliding run and the gap it needs (each re-keyed ticket's `ticket.md` regenerates in the same command).

**Adoption and ids (TCK-0128).** A directory adopts when its id is this project's hash id, or a legacy id (`<SC>-NNNN`) that is not already an alias. A legacy-shaped directory whose id IS an alias is a conflict: `` <SC>-0042 was migrated to <SC>-k3v9; this directory predates the migration — run `ticket migrate ids` `` (an unmigrated branch merged after the migration). Two branches that independently allocated the same legacy id map to the same hash id and surface as a duplicate id (below) — detected, never silent.

**`parent:` on import (TCK-0116).** A hand-edited `parent:` line IS imported (since TCK-0132 so are `blocks:`/`related:`, above): a changed id sets or replaces the parent, a bare `parent:` (or a removed line) clears it — through the same store ops and validation as `link add|remove parent`. A bad id (unknown, another project's, the ticket itself, or one that would close a cycle) is a **conflict** (TCK-0132: a tombstoned parent is accepted on import and adoption, §4.4) (`parent: <ID> cannot be imported: …`), checked before any field applies, never a silent drop. **Baseline:** the line counts as hand-edited only when it differs from the value last GENERATED into that file (recorded per ticket in `mirror_parents`, schema v10) and from the database's current parent — parent ops never move the revision, so a database-side parent change the file has not caught up with (a purge, a replace, a remove, an out-of-band writer or crash window) is never mistaken for the human re-asserting the old value; the regeneration simply rewrites the line. Files generated before 0.6.21 have no record and diff against the database's current parent. Mutations that change a parent edge from the other side (purge) import the affected tickets' drifted files first, like link ops. The read-only audit (`GET /api/sync`, which has no store access to its decision) cannot validate a `parent:` id: it previews such an edit as an import, and the mutating `ticket sync` / `POST /api/sync` may then report the conflict. The import note lists `parent` among the changed fields. Imports never print the parent-status messages (§4.4). **Adoption** (fresh clone, hand-authored directory) applies `parent:` after every directory of the run has adopted, so a child may sort before its parent; a parent that still cannot be set leaves that `ticket.md` unregenerated and reports the same conflict (later runs report it as a `ticket.md` with no recorded generation state) — `--keep-file` re-imports it once the id is fixed, `--keep-db` drops the line. Its `spec.md` and `questions.md` land and record exactly as on a clean adoption: only `ticket.md` conflicts.

**`status_changed:` on import (TCK-0108).** The stamp applies only together with a status change. When the file changed both `status:` and `status_changed:` (a pull of a move another clone made), the file's stamp wins — the move keeps the time it happened, not the time it arrived. A `status:` edit that leaves the stamp at the database's value stamps the import time. A stamp-only edit is ignored (the stamp never moves without the status), like `closed:`. A malformed stamp on a status change is a conflict. Files without the line (pre-TCK-0108) import cleanly; adoption takes the line when present, else `closed`, else a legacy `modified:` line, else `created`.

**`modified_at` on adoption (TCK-0129).** The file carries no `modified:` line, so adoption derives `modified_at` = the latest of `created`, `closed`, `status_changed`, the last history entry and a legacy `modified:` line when present (every value is a validated canonical timestamp, so the string max is the time max). Deterministic — two clones adopting one commit agree — and never a file mtime (a checkout stamps every file with the checkout time) nor `git log`. A present but malformed legacy `modified:` is a conflict; `created` stays required. Import never reads either legacy line.

**`history.log` on import (TCK-0130; TCK-0118's `history:` before).** `ticket.md` and `history.log` are ONE import unit: when either is a present hand edit, one decision reads `ticket.md` (its bytes when edited, else the database's render) plus the history — the legacy `history:` block's items followed by the log — and folds it:
1. newlines canonicalized and a BOM stripped;
2. blank lines and git conflict-marker lines (`<<<<<<<`, `|||||||`, `=======`, `>>>>>>>`) skipped — a merge done without the attribute leaves markers around two appends, and skipping them yields the union;
3. every remaining line must be a `status@timestamp` token (an optional third `@actor` field is ignored) with a known status and a canonical timestamp — any invalid line makes the file a **conflict**, preserved byte-for-byte (the read-only audit previews it);
4. stable sort by timestamp (ties keep file order, except that in the final run of equal timestamps the entry naming `status:` sorts last) — a misordered list is folded, not refused;
5. exact duplicates dropped; 6. consecutive same-status entries collapsed, keeping the earliest.
The log joins the fold when it was edited, or as the database's history when the file still carries a legacy block (an old-binary branch merged into the new layout folds the union of both). A folded history that differs from the database's **replaces it whole** (a pull of another clone's moves, or a hand edit) and `status_changed_at` follows its last entry; that entry must name `ticket.md`'s `status:`, else **conflict** ("history's last entry … does not match status: … — set status: … in ticket.md, or append …@<now> to history.log") recorded on every edited file of the unit. A history equal to the database's is no edit, so a hand edit of `status:` alone appends one entry under the `status_changed:` rules above. Each edited file is checked against its own recorded generation (a first log with no record leans on `ticket.md`'s). The import note (on `ticket.md`, or on the log when only the log changed) lists `history` among the changed fields. An import that changes the history and nothing else keeps `modified_at`. `--keep-file` on either file imports the unit and lands both files; `--keep-db` regenerates the named file only. Adoption reads the log (folded with a legacy block when both exist; the same last-entry rule, an invalid log line conflicts on the log), else adopts a legacy ticket. A one-off `scripts/seed-history-from-git.py` rebuilds legacy tickets' histories from the mirror's own git log (`--follow` across directory renames, paths resolved to git's own case) and writes each as the directory's `history.log` for `ticket sync` to import; it skips a directory that already holds a log (or a legacy block), and a ticket git only ever saw in one status (its timeline already shows that, and a one-entry history would claim a 0 cycle time).

**Fresh database over a populated task dir (TCK-0102).** `.ticket/ticket.db` is not committed, so a git worktree or a fresh clone starts with an empty DB beside a full task dir. Nothing adopts automatically: while the DB holds no ticket row at all and the task dir contains adoption-shaped directories (`<SHORTCODE>-<NNNN>-<slug>/` with a `ticket.md`), every CLI command except `ticket sync` prints one stderr line — `` warning: N ticket directories in <task_dir> are not in the database — run `ticket sync` to adopt them `` — and stdout, `--json` and the exit code are unchanged (adoption-shaped = `<SHORTCODE>-<id>-<slug>/`, either id shape). `ticket sync` adopts them. Independently, `task new` (CLI and API) never claims an existing directory: a drawn id whose `<ID>-*` directory exists is rejected inside the allocation transaction and redrawn (after 32 draws the create fails with a Conflict, exit 1, rolled back) — it never renames that directory. (TCK-0128 retired the number floor: random ids need none.)

**Duplicate ids (TCK-0103).** Two branches can carry the same id independently (pre-0.8 per-checkout counters; since TCK-0128 an unmigrated branch's legacy id, or a 1-in-a-birthday-bound hash collision), and git merges `<ID>-SlugA/` and `<ID>-SlugB/` without a conflict. Two or more task-dir directories carrying one id (a `<ID>-*` directory carries its id when it holds a `ticket.md`, or when it is the one this checkout's `mirror_state` registers for the id; a bare same-id directory stays the rename path's foreign occupant) are a **conflict** — never a pick: the audit (`ticket sync`, `GET`/`POST /api/sync`) reports one record per directory (`path` = the directory, the reason naming every directory, an additive `duplicate: {id, dirs, registered, next_free_id}` object in `--json`) and counts one conflict per id whether or not the id has a ticket row (exit 2). While it stands, neither directory is classified, imported, adopted, repaired, reconciled, renamed or overwritten for that id; other tickets proceed normally. A mutation on the id (update, move, desc/spec set, title change, link ops, questions) commits its DB write and reports each directory on the mutation-conflict channel (`mirror conflict: …` stderr warning / `data.warnings`, exit 2) with nothing written; operations that need one concrete directory — asset add/get/remove, `delete --purge`, and `--keep-file`/`--keep-db` aimed at a duplicate directory, a path inside one, or `<ID>:…` — fail with a Conflict (exit 1). Resolution is manual and printed copy-pasteable: move one directory to the next free id — `mv <task_dir>/<ID>-<slug> <task_dir>/<NEXT>-<slug>`, set `id: <NEXT>` in its `ticket.md` frontmatter, re-run `ticket sync` (which adopts it). `<NEXT>` is a freshly drawn hash id (TCK-0128: drawn by `task new`'s rules — no row, no alias, no `<ID>-*` directory; not reserved, so each report draws its own). Both id shapes are scanned. When this checkout's `mirror_state` registers one of the directories for the id, that entry reads `resolve: keep` and the others carry the move (moving the registered one would hand its DB row — comments, questions — the other directory's content). No CLI flag is added.

**Assets (§4.6) ride the same engine with file-authoritative rules** — every pass (mutation pre-write and `ticket sync`) reconciles each ticket's `assets/` directory: an orphan file (no row — a hand drop, a fresh clone, or `asset add`'s file-before-row crash window) **adopts** as a new row; a file whose bytes differ from its live row's `sha256` **imports** (the file wins; filename and caption are kept — the edits touch disjoint fields); a live row whose file is MISSING is a **conflict** (the engine never fabricates bytes — restore from git history or `asset remove`); a tombstoned row whose file remains untouched finishes its removal, while a REPLACED file behind a tombstone is a genuine conflict (`--keep-file` lifts the tombstone and imports the new bytes; `--keep-db` archives the file and stays removed).

### 5.3 Project registry

`~/.config/ticket/projects.toml`:

```toml
[[project]]
shortcode = "PRJ"
path      = "/Users/boyd/wip/ticket"
task_dir  = "/Users/boyd/wip/ticket/docs/tasks"
registered_at = "2026-08-24T16:30:00Z"
```

- Shortcodes are globally unique in the registry.
- `task_dir` must resolve inside `<path>`.
- **Project resolution** (in order):
  1. `--project <code>` or the `TICKET_PROJECT` env → the registry entry (unchanged by everything below — a worktree never affects it).
  2. Otherwise walk up from the canonicalized CWD to the nearest `.ticket/config.toml`.
  3. **Git worktrees (TCK-0104).** At every walk-up level the CLI checks for a linked git worktree root `W` — a `.git` *file* holding `gitdir: <path>` (relative to `W`) whose gitdir contains a `commondir` file (relative to the gitdir); the main checkout `M` is the parent of that common dir when it is a non-bare `…/.git`. Detection reads files only (no `git` subprocess). A `.git` file without `commondir` (a submodule) and a bare common dir are not linked worktrees — resolution is unchanged for them. When the walk reaches `W` (no config strictly below `W` on the way up):
     - `M` has `.ticket/config.toml` and `W` has none, or `W`'s declares the **same shortcode** → the project is **`M`'s**: root, task dir and database. Tickets, comments, questions and assets are shared with the main checkout; ids come from one counter.
     - `W`'s config declares a **different** shortcode → `W` is its own project (resolved as itself).
     - `M` has no config → `W`'s own config if present.
     - The walk **never climbs past `W`** (in `local` mode too): with no project at `W` and no redirect target, resolution fails with the step-4 error, naming `W` (`details.stopped_at_worktree`) — it never adopts an enclosing directory's `.ticket/`.
     - **Mirror writes land in `M`'s working tree** — `ticket.md`/`spec.md`/assets and title-change directory renames (plain renames, TCK-0136 — nothing is staged into `M`'s index) run against `M`, never on the worktree's branch (by design: ticket state is committed from the main checkout). Writes from several worktrees share `M`'s `.ticket/`, so they are serialized by its mirror lock (§10).
     - Escape hatch: `TICKET_WORKTREE=local` disables the redirect (the worktree's own `.ticket/` and per-worktree database — the pre-TCK-0104 behavior, with the TCK-0102/0103 protections). An empty value means unset; any other value fails with an `invalid` error (exit 1) when a linked worktree is met. No CLI flag.
     - Visibility: no per-command output. `project show --json` gains an additive `resolved_from_worktree: <W>` field on a redirected resolution (absent otherwise; the markdown view is unchanged). When `W` has its own `.ticket/ticket.db` holding ticket rows that the redirect now bypasses, the CLI prints one stderr `note:` per process naming it and `TICKET_WORKTREE=local` (stdout, `--json` and the exit code unchanged). `ticket serve` started in a worktree serves `M`'s project.
  4. Nothing found → error listing the registered projects and hinting at `ticket init`.

### 5.4 Embedding index (optional, M4 — TCK-0029/0074)

The optional `embeddings` feature adds a per-project derived index (created lazily, never by a migration; a pure cache that never touches ticket rows, the mirror, or the SSE feed).

- **Chunking rules** (deterministic — rebuild ≡ incremental): the title is always its own chunk. Description and spec split on ATX markdown headings first; a section that **starts with a heading glues the heading to its first body paragraph** (`heading` + blank line + first paragraph) as the section's first chunk, later body paragraphs stay their own chunks, and a **heading-only section produces no chunk** — a bare template heading must never embed alone (TCK-0074). Sections without a leading heading split on blank-line paragraphs. Any chunk over 1500 chars splits at sentence boundaries (greedy packing; a glued heading rides the first piece). The rules are versioned (`CHUNK_RULES_VERSION`).
- **Pipeline identity & staleness:** each embedded ticket stores `embedded_revision` and a **pipeline identity** in `embeddings_state.model_sha` — sha256 over the pinned model sha and the chunk-rules version. `index build` re-embeds a live ticket when it has no state row, its revision moved, **or the stored pipeline identity differs from the current one** — so a model pin bump OR a chunking-rule change re-embeds every vector on the next plain build (no `--force` needed). After upgrading past a chunk-rule change, run `ticket index build` once per project.
- **Similar scoring:** `ticket similar <ID>` ranks every other live ticket by the max cosine over the chunk pairs with the target (non-finite components score 0). Candidates whose best score falls below the **score floor (0.35)** are dropped before ranking; `total` counts only post-floor candidates (§7). Stale revisions warn, never refuse.

---

## 6. CLI

General rules:

- Output: **markdown by default**, JSON with `--json` (envelope `{"ok":bool,"data":…,"error":…}`).
- The markdown format is a **versioned contract**: stable section order, always-visible ID, lean tables; agents may parse it, so it must not churn between releases.
- Every subcommand has full `--help`. Bulky payloads (JSON patches, markdown bodies, JSONL batches) go through stdin so shell-quoting never fights the payload.
- Mutations print the updated entity (or a diff summary) so an agent can verify.
- Writes are last-write-wins in v1 (single-user, low contention); no optimistic locking.

Command tree (ratified):

```
ticket init <shortcode> [--path DIR] [--task-dir DIR] [--force-register]
ticket serve [--port N] [--no-open]

ticket project list|show|register|unregister

ticket task new <title> [--status S] [--theme T] [--release N] [--parent ID] [--json]   # prints new ID
ticket task <ID>                                              # show (desc+meta+links+comments)
ticket task <ID> update              # merge JSON patch from stdin → {title,status,theme,release,position} (TCK-0080: position = "top" | "bottom" | {"after"|"before": "<ID>"})
ticket task <ID> edit                # $EDITOR on description (humans)
ticket task <ID> move <status> [--top|--bottom]   # convenience for update {"status": …} — appends to the target column (TCK-0080); --top/--bottom place it (TCK-0122; the current status reorders in place; refused for closed statuses)
ticket task <ID> delete [--purge]    # soft delete; --purge behind typed confirmation

ticket task <ID> desc [get]          # raw description markdown
ticket task <ID> desc set            # replace from stdin
ticket task <ID> desc append         # append from stdin
ticket task <ID> spec [get]
ticket task <ID> spec set            # replace from stdin
ticket task <ID> spec append         # append from stdin

ticket task <ID> comment add --target desc|spec --from L3-C1 --to L6-C270 [--src-text <TEXT>]   # body on stdin
ticket task <ID> comment list [--target …] [--status open|closed]
ticket task <ID> comment close|reopen|edit|remove <cid>

ticket task <ID> question add            # JSONL from stdin (batch)
ticket task <ID> question list [--status open]
ticket task <ID> question answer <qid> --text …
ticket task <ID> question approve <qid> --suggestion N
ticket task <ID> question resolve <qid>
ticket task <ID> question reopen <qid>   # resolved → answered, approvals cleared (TCK-0106)

ticket task <ID> link add|remove <blocks|blocked-by|related|parent> <OTHER-ID>   # parent: OTHER is this ticket's parent (TCK-0116)
ticket task <ID> links
ticket task <ID> asset add <PATH>|- [--name FILE] [--caption TEXT]   # bytes land in <dir>/assets/ (TCK-0086)
ticket task <ID> asset list
ticket task <ID> asset get <aid> -o FILE     # bytes to a file; never a terminal
ticket task <ID> asset remove <aid>          # soft delete; mirror file deleted
ticket task <ID> brief                # paste-ready agent briefing (TCK-0064)

ticket list [--status …] [--theme …] [--release N] [--open|--closed] [--limit N] [--parent ID] [--sort board|created]
ticket order <status> [get|set]          # TCK-0122: read / declaratively set one open column's order (IDs on stdin)
ticket next [--status S] [--brief]       # TCK-0122: first unblocked ticket of the todo (or S) column
ticket search <query> [--scope title|desc|spec|comments|questions|assets|all]   # FTS
ticket similar <ID>                      # M4, embedding similarity

ticket theme list|add|rename|delete <…>

ticket sync [--keep-file PATH] [--keep-db PATH]     # §5.2.1
ticket migrate ids [--dry-run]                       # TCK-0128: one-shot, every registered project → hash ids
ticket skill install [--agent zcode|claude|cursor|all] [--instructions agents|claude|both|none]
ticket version
```

Agent loop example (concept, mapped):

```
ticket task PRJ-k3v9
ticket task PRJ-k3v9 update            <<< {"status":"doing"}
ticket task PRJ-k3v9 spec set          <<< <markdown>
ticket task PRJ-k3v9 question add      <<< {"question":"You want A or B?","suggestions":[{"text":"A"},{"text":"B"}]}
ticket task PRJ-k3v9 question list --status open
ticket task PRJ-k3v9 question resolve q-7k2m9xq
```

Board order (TCK-0122 — reverses q-000020's "board-only ordering in v1"; board order is the priority order):

- `list` sorts by board order by default (`--sort board`): the open lanes most active first — `doing`, `todo`, `backlog`, `idea` (the SPA list view's section order) — each by `card_rank` (`(created_at, id)` breaking ties), then `done` and `canceled`, each `closed_at` DESC, `(created_at, id)` DESC on ties (a closed row's leftover rank is ignored). `--sort created` is creation order, `(created_at, id)` (TCK-0128; the pre-0.8 spelling `--sort num` is a hidden alias). The `--limit` window keeps the head of the chosen order. The table gains a leading `#` column: the ticket's 1-based position in its board column, counted over the whole column whatever the filters (`-` for closed and soft-deleted rows); `--json` rows gain `board_position` (int|null). The API (`GET /api/tasks`) keeps its order — creation order (`created_at` ASC, `id` breaking ties — TCK-0128), closed-only scopes `closed_at` DESC (TCK-0092) — and gains `board_position` on its rows (one core).
- `order <status> [get]` prints one open column top to bottom (the `list --status <status> --limit 0` render). `order <status> set` reads ticket IDs from stdin, one per non-blank line — a leading `-`/`*` bullet or `N.` numbering is allowed, the rest of the line after the ID is ignored, IDs match case-insensitively (canonicalized: code upper, suffix lower) and a legacy id resolves through its alias. The listed tickets move to the top of the column in listed order; every unlisted ticket keeps its relative order after them (one store path, one `BEGIN IMMEDIATE`). Refused with nothing written: a closed or unknown status, an empty listing, a line whose first token is not an ID, a duplicate, an unknown or deleted ticket (NotFound), a ticket of another column. Prints `order · <status> · N moved` (N = tickets whose position changed) over the column table; `--json` is the list payload plus `status` and `moved` (ids). TCK-0133: the apply re-keys as few tickets as it can — unlisted tickets keep their keys, listed tickets whose keys already run in listed order above the first unlisted ticket keep theirs, the rest take keys between their neighbours (the whole column re-spaces only when a gap cannot fit). Re-keyed rows bump `modified_at` (never the revision); their `ticket.md` files (`rank:`) regenerate, and no other file changes.
- `move <status> --top|--bottom` is `update {"status": …, "position": "top"|"bottom"}`.
- `next [--status S]` (default `todo`, open statuses only) prints the show view of the first ticket of the column, in board order, with no Open blocker (`open_blockers == 0` — a done, canceled or deleted blocker no longer blocks); `--brief` prints its briefing instead. Each skipped blocked ticket rides the notes channel (`note: skipped <ID>: blocked by <IDs>`). Nothing eligible is not an error: exit 0, one line `next: nothing — the <S> column is empty` / `… every ticket in the <S> column is blocked`. `--json`: `{id (null when nothing), status, skipped: [{id, open_blockers}], view}` where `view` is the show (or brief) payload.

Parent tickets (TCK-0116, §4.4):

- `task new --parent <ID>` pre-checks the parent (exists, live, this project), then commits the ticket and its parent edge in ONE transaction — a refused parent creates nothing; the parent-status rule runs as for any child-side change.
- `link add parent <OTHER>` prints `link added: <ID> parent <OTHER>` (the stored edge: child, kind, parent) plus `replaced parent <OLD>` on a replace; `--json` gains `replaced`.
- `list --parent <ID>` keeps direct children only, composing with every other filter (the default open scope included; an unknown id is NotFound). The `Rel` column counts the parent edge and every child edge too. `--json` rows gain `parent` (id or null), `children_open`, `children_total` (live children) and `suggested_status` (§4.4 rule, null without live children) — the TCK-0097 badge-field approach, one core with the API.
- `task show`: one additive relations line after `related:` — `parent: P (Title…)` and `children: C1, C2 (k/n done)` joined by ` · `, each omitted when empty (children ids only; `k/n` counts closed = done|canceled live children). `--json` gains `parent: {id,title,status}|null` and `children: [{id,title,status}]` (live, `(created_at, id)` order), and `links` gains `parent` (id|null) and `children` (ids).
- `task <ID> links`: two more lines, `parent:` and `children:` (`-` when empty; `ID (Title…) [status]` items, children closed by `(k/n done)`); `--json` gains `parent`, `children`, `children_done`, `children_total`.
- `brief`: a child's brief gains a `## Parent` section before `## Links` — `<ID> · <title> · status: <status>`, `### Parent description` and `### Parent spec` (each capped at 4,000 chars, cut with a `… (truncated)` line; empty ones omitted), and `### Sibling children` (`- <ID> · <Title…> · <status>`, live, `(created_at, id)` order). A tombstoned parent adds no section. The briefed ticket's own parent/children ride its `## Links` section (the show line).
- Mutations print the four §4.4 messages on stderr (exit unchanged); `--json` carries them in `data.warnings` plus `data.parent_hint` / `data.parent_hints`.

Hash ids and `migrate ids` (TCK-0128):

- Every per-ticket command (`task <ID> …`, `link … <OTHER-ID>`, `--parent`, `order set`, `update`'s `position` target, `brief`, `similar`, `sync --keep-*` `<ID>:` forms) accepts a legacy id or any case of an id and resolves it first (canonical spelling → a ticket row → an alias → else NotFound naming the canonical spelling); output always carries the canonical id. `task <ID>` shows a migrated ticket's legacy id at the end of the meta line (` · was PRJ-0042`); `--json` rows and show gain `was` (string|null). `num` stays in JSON (a local sequence, unread).
- `migrate ids [--dry-run]` converts **every registered project** in one run (the global `--project` / `TICKET_PROJECT` is refused — mentions are rewritten across projects, so every map must be known first). Per project, in registry order: a missing path is skipped with a note; a project with no legacy id row and no legacy `<SC>-NNNN-*` directory is `already`; it is **refused** (skipped with a reason, overall exit 1) on tracked changes anywhere in its repo, on anything (tracked or untracked) under its task dir (untracked files elsewhere are ignored), or on a `ticket sync` audit that is not clean. The map is deterministic — old ids in local `num` order, `base32(sha256("ticket-id-v1\0<SC>\0<old>"))`, the first `suffix_len` chars extended one at a time while all digits or taken — so a re-run or another clone yields the same ids. Then: a backup (`VACUUM INTO .ticket/ticket.db.pre-ids-<utc>`; a non-git project also copies its task dir to `.ticket/tasks.pre-ids-<utc>/`), the marker `.ticket/MIGRATING-IDS` (backup + map; while it exists every other command refuses the project — Conflict, exit 1, `ID migration in progress — run `ticket migrate ids``), ONE database transaction (every id-keyed table re-keyed, `ticket_aliases` recorded, mentions rewritten in titles, descriptions, specs, comments, questions, answers, suggestions and asset captions — tombstones included — comments re-anchored, hashes recomputed with `modified_at` kept, FTS reindexed), the file step (`<old>-<slug>` directories renamed to `<new>-<slug>`, every ticket force-regenerated and `_board.md` retired (TCK-0133), the audit re-run: clean → the marker goes; otherwise exit 2 and the marker stays), and one commit per repository (`git add -A -- <task dirs>`; `chore: migrate ticket ids to hash ids (<codes>)`, per-project counts in the body; a failed commit is reported, exit 1 — the migration stands). A mention `<SC>-<digits>` is rewritten only when `<SC>` is a registered shortcode (exact case), the digit run is maximal, the char before is absent or not `[A-Za-z0-9-]`, the char after is absent or not `[A-Za-z0-9]` (so a `<SC>-0042-Slug/` path becomes the new directory name), and it is a key of the map; code spans included; `prj-0042`, `PRJ-42`, bare numbers and unknown shortcodes are left alone (they stay decodable through the alias table). Commit messages, CHANGELOG and `docs/` are never rewritten. A crash after the database step resumes at the file step on the next run (the dirty-tree check is waived under the task dir). `--dry-run` prints the verdicts, lengths, the first mappings and the mention counts and writes nothing. Output: a table `Project · Tickets · Length · Status (migrated|already|skipped: reason) · Mentions · Backup · Commit`; `--json`: `{dry_run, projects: [{project, root, tickets, length, status, mentions, backup, commit, map: [{old, new}]}]}`. A running `ticket serve` cannot be detected — stop it first. The command is removable in a later release; the alias table and the id rules are permanent.

### Markdown output sketch

```
# PRJ-k3v9 · Implement the smurf in the zorglub      [DOING]

theme: user-experience · release: 2 · created 2026-08-24 · modified 2026-08-24 12:30 · was PRJ-0042
blocks: PRJ-m2x7 · related: PRJ-q8r4
open questions: 2 (q-7k2m9xq, q-h3m8kfz) · open comments: 1

## Description
…
```

---

## 7. Server & web UI

`ticket serve`: Rust (axum) serving the embedded SPA and a JSON API over the same SQLite DB. Binds `127.0.0.1` only (default port 7878, `--port` to change); no auth in v1. Live updates via SSE with auto-refresh fallback.

- **App shell** (TCK-0100) — one header on every project page: the project switcher, the view tabs (Board · Themes · Questions · History — one tab style, links with `aria-current` on the active view; Board stays active on a ticket detail), a visible `Search ⌘K` control that opens the command palette, the `?` shortcut sheet, a System / Light / Dark theme choice (persisted; System follows `prefers-color-scheme` live; the palette's `Toggle dark mode` flips the applied scheme into an explicit mode and `Appearance: …` commands pick one), and `+ New` as the single primary button. The Questions tab's badge is the open count alone. At phone width (≤ 48rem) the header is one row — switcher · `+ New` · a menu button whose panel holds the tabs, search, help, and theme choice (navigation, Escape, or an outside press closes it).
- **Project switcher** (from registry). TCK-0100: the served/route project is always an option, so a project served from outside the registry (an empty or moved registry) never renders a blank select; the visible "Project" label is gone (the accessible name stays).
- **Routes** (TCK-0100) — `/` picker · `/:code` board · `/:code/t/:id` detail · `/:code/themes` · `/:code/q` inbox · `/:code/history` timeline (TCK-0119). `/:code/<CODE>-<suffix>` (an id-shaped second segment for that project's code — a hash id in any case, `TCK-k3v9`, or a legacy number with any zero padding, `TCK-91`; another project's code or a bare number does not qualify) is an alias: the SPA replaces the URL with the canonical `/:code/t/<CODE>-<k3v9>` (a legacy number becomes `<CODE>-<nnnn>`); `themes`/`q` always win. TCK-0128: every `/api/tasks/{id}…` route resolves a legacy id (an alias) or any case of an id through the same core as the CLI and answers with the canonical id; the detail view reached by a non-canonical id replaces its URL with the canonical `/:code/t/<id>`. Any other path renders `Page not found` INSIDE the shell (under the path's first segment as the project when it is shortcode-shaped) with a link back to that board, or to the picker when there is no project.
- **Kanban** — drag-and-drop between the six statuses AND within a column (TCK-0080: drop position is meaningful — append on a column drop, midpoint between cards otherwise; ordering is the ticket's per-status `card_rank`, closed columns by `closed_at` desc), grouped Open/Closed; cards show ID + title + theme + open-question badge + blocked indicator (TCK-0093: only while at least one blocker is still Open — `open_blockers > 0`; a ticket whose blockers are all done/canceled or tombstoned shows none). No WIP limits. The grouping lens is theme-only (the release lens went with the version-sort features). The PATCH accepts `position` alongside `status`; a same-column reorder patches `position` alone. The SSE watcher announces a rank-only drag through a dedicated board-order `gap` frame (reason: "external commit moved the board order"). The board fetches each group through `GET /api/tasks` (`status=open` / `status=closed`); TCK-0092: a Closed-only status scope (`status=closed`, `status=done`, `status=canceled`) is ordered most recently closed first — `closed_at` DESC, `(created_at, id)` DESC on ties — so the window keeps the newest closes (every other API scope is creation order, `created_at` ASC then `id` — TCK-0128; the CLI's `ticket list` sorts by board order since TCK-0122, §6). TCK-0117: the open group is never windowed — the board fetches it with `limit=0` (unlimited, like the CLI's `--limit 0`; absent stays the 50-row default), so every open ticket is on the board in both views. A truncated closed group shows `Showing N of M closed` (TCK-0098: a footnote row under the lanes) with a `show K more` control, offered while the group is expanded, that refetches with `limit` widened by 50; the narrower window keeps rendering until the wider one lands. TCK-0097: every `GET /api/tasks` row (and every `ticket list --json` row — one core) carries the board-badge inputs beside the ticket fields — `open_questions` (open questions), `total_blockers` (every blocked-by edge), and `open_blockers` (blockers in an Open status, tombstones excluded) — so cards render their badges from the row and a board load costs the two group fetches regardless of card count (no per-card `task show`). Badge freshness rides the lists: SSE `question`, `link`, and `task` events refetch the mounted list windows. TCK-0098 (board UX pass): lanes cap at ~420px (TCK-0109; was ~320px) and an empty lane shrinks to a narrow drop lane (an `Empty` / `Drop here` well — still a drop target); done/canceled render as columns to the RIGHT of the open lanes behind a collapsible `Closed (N)` rail (collapsed by default, remembered per project in localStorage) — collapsed, the rail itself is a drop target that closes the card as done. Cards are links (`<a href="/:code/t/:id">`): a plain click opens the peek (TCK-0111, below), ⌘/ctrl- and middle-click open a new tab natively, a drag never navigates; bulk selection is shift-click (range) and alt/⌥-click (toggle — TCK-0058's ⌘/ctrl toggle moved off the browser's new-tab gesture). Card anatomy: status dot + id on one unwrapped line; theme chip in the footer with the badges (hidden while grouped by theme); the age is always relative (`m/h/d/w/mo/y`) — TCK-0108: it is the time in the current status (since `status_changed_at`: how long a card has waited in its column, how long ago a closed card closed), not the age since creation — with `<Status> since … · created … · updated …` absolute stamps (viewer-local, TCK-0107) in its tooltip. The card menu offers Move to…, Move to top / bottom (open statuses only — PATCH `position: "top"|"bottom"`), Set theme…, Open, Copy ID, Copy brief (`GET /api/tasks/{id}/brief`), and Delete… (confirm, then soft `DELETE`; the toast's Undo is `POST /api/tasks/{id}/restore`). The filter bar is one toolbar row — find · theme · release · group — with an `N filters` count and Clear (the group lens is not a filter and survives Clear); still URL-serialized. TCK-0113 (widened by TCK-0128): the find text matches a title substring (case-insensitive) OR a partial ticket id — `[0-9a-z]`, with an optional leading `#`, found inside the id's suffix (`k3v`, `#k3v9` → `TCK-k3v9`), digits also inside a migrated ticket's legacy `was` number (`91`, `#0091` → the ticket migrated from `TCK-0091`), or `PREFIX-xxx` as a prefix of the id or of `was` (`tck-k3`, `tck-009`); a bare prefix (`tck`) never matches by id. 1–2 chars filter client-side; 3+ ride `GET /api/tasks?q=`, whose `q` applies the same rule server-side (before the window is cut). Each open lane's header carries a `+` that opens the composer preset to that status; the composer (also `c`, preset to the cursor's open lane) inherits the active theme filter and is a popover over the board (no layout shift); a create clears the filters only when the new ticket would not match them. Keys: `h`/`l` step the cursor across non-empty lanes (same row, clamped); `c` = new ticket (never while typing or with a modifier). Theme swimlanes (one row per theme across all lanes) are not built — the theme lens stays in-column sections. TCK-0109: the card's kebab floats in its top-right corner (revealed on hover/focus and on the cursor card; always shown on touch), so the title and footer run the card's full width; titles break inside long unbroken tokens so the two-line clamp shows its ellipsis, and the full title is the title's tooltip. TCK-0110: any open lane folds into a narrow `<status> (N)` rail from its header (remembered per project in localStorage); a folded rail is still that status's drop target, and `h`/`l` skip it. TCK-0111: the peek — a plain card click, or `Space` on the cursor card, opens the ticket's detail view in a floating right-hand drawer over the board (full screen on phones; no backdrop, the board stays live); the cursor (`j`/`k`/`h`/`l`) keeps moving and the peek follows it; `Esc`, the close button, or Back closes it; `Open full page` (and `Enter`, as before) routes to `/:code/t/:id`. The peeked id rides the URL as `?peek=<ID>` (a deep link opens it): opening pushes one history entry, following the cursor replaces it. Swapping or closing a peek with unsaved description/spec edits asks first (the detail page's leave guard). TCK-0112: a `Board | List` switch in the toolbar (remembered per project in localStorage) renders the same model, filters and grouping lens as a list: one section per status — the open statuses most active first (`doing`, `todo`, `backlog`, `idea`: the lanes' order reversed), the unknown-status bucket, then done/canceled — with a collapsible header (`<status> N`, plus the lane's `+` on open statuses; done/canceled start folded; folds remembered per project) over one-line rows (status dot · id · title, ellipsized · theme chip · badges · age · kebab). Grouped by theme, each section lists its themes as sub-labels. The list has no pointer drag; status changes ride the row menu and the digit keys. `j`/`k` walk the unfolded rows top to bottom (`h`/`l` do nothing there), and the peek opens beside the list: on wide screens the board yields the drawer's width (split view).
- **Ticket editor** — description & spec markdown editing with live preview. TCK-0099 (detail page UX pass): the header leads with a `<CODE> / <status> / <ID>` breadcrumb (the project segment links to the board; the status is plain text) and the shell's Board nav stays active on detail routes. The doc pane's actions live in ONE toolbar at the TOP of the pane, sticky while a long document scrolls — read view: Edit · Copy brief · the threads chip; edit session: Save · Revert · Done — with the comments filter at its right edge; at ≤45rem the edit toolbar drops below the split as the sticky Save bar. `e` starts an edit session on the active document (never while typing, with a modifier, or under an overlay; caret lands in the source); ⌘S / Esc unchanged. The `N lines` counter is gone; an empty document keeps its invitation copy but no second Edit button (the toolbar's Edit is the one CTA). The source textarea soft-wraps (`pre-wrap`); scroll sync with the preview is not built. The sidebar is sticky on desktop (scrolling internally when taller than the viewport); the revision/hashes/`Check sync` probe sit behind a quiet `Details` disclosure at its foot.
- **Anchored comments** — select text on the *rendered* markdown to comment; the selection maps back to a source span + `src_text` and is stored as a Comment (§4.2). TCK-0099: a NEW selection snaps to word boundaries before it is stored (edge whitespace trims; a boundary inside a word widens to the word's edge — letters, digits, combining marks, an apostrophe between letters; markup is never a word char), so the stored span is still a plain `[from, to)` the Rust extraction agrees with; stored anchors never re-snap. The marker's tooltip is the comment's first line (with a `resolved`/`drifted`/`removed` suffix), never the anchor coordinates, and the new-comment composer shows only the quoted text (its `L3-C1→L6-C270` source range rides the quote's tooltip); the floating Comment action is a themed button. The thread popover's resolve action reads `Resolve` (status `closed` displays as "resolved"; `Reopen` reverses it) and ✕ only dismisses; there is no author — comments are author-blind (§4.2). One comments filter replaces the old show-removed checkbox, with cumulative levels — open (default: resolved threads leave the reading view) → open + resolved → all incl. this session's removed tombstones (`?all=1` deep-links the top level) — and it drives the doc overlays, the threads chip, and a `Comments (n)` tab beside Questions (`?tab=comments`) that lists every visible thread on both documents (document, status, relative age, the quoted anchor, the rendered body); a row's anchor opens its thread on the document's tab. **Mechanism is provisional: an R&D spike at the start of M3 must evaluate leveraging an existing markdown editor with comment/anchor support** (e.g. Tiptap, Milkdown, BlockNote, Vditor / ProseMirror-family) before custom-building. Spike deliverable: a short ADR in `docs/`.
- **Q&A panel** — read questions, approve suggestions, write free answers (§4.3 lifecycle). TCK-0099: question text and suggestion text render inline markdown (code spans, emphasis, links) through the tracked by-construction renderer — raw HTML stays text; each approvable suggestion row carries its own one-click `Approve` (the detail panel's TCK-0042 select-then-submit radios are gone; the suggestion text itself never commits; the Questions inbox keeps select-then-submit — until TCK-0100, below); the redundant `Questions · <ID>` heading is gone. TCK-0106: each resolved chip carries a confirm-guarded `Reopen` (§4.3 revision); a reopened card shows `revised <age>` (absolute date in the tooltip).
- **Link management** (TCK-0081, TCK-0083) — the detail sidebar's blocks/blocked-by/related lists: chips are navigation (a click opens the target ticket palette-style, carrying the resolved title and a status-colored dot), a list longer than five chips folds behind a `Show all N` / `Show less` toggle (the heading count always reports the full length; TCK-0099: the transitive chain line renders only when the chain is longer than one hop — a one-hop chain is the chip itself), the remove `×` is a ~24px target with a per-id accessible name, and the `+ Add` button reflects the picker's open state (`aria-expanded`, label flips to `Close`). TCK-0083: empty lists render nothing (the old `none` filler is gone, zero-count headings included); a blocked-by group with no direct chips still renders for the transitive chain line, and an all-empty panel shows one invitation line instead of three `none`s. TCK-0093: a blocked-by chip whose blocker is closed (done/canceled) or tombstoned renders as satisfied — dimmed and struck through, its tooltip naming the status ("no longer blocking"), still navigable and removable — and when every direct blocker is satisfied the transitive chain line dims too (its text is unchanged: the path is topology, not a live block). The sidebar's `release` input never lets a typo impersonate saved state: a non-empty value that doesn't parse PATCHes nothing AND snaps the field back to the wire value (its placeholder reads `— none —`, matching the theme select).
- **Assets (TCK-0086/0087, §4.6)** — the REST twin of the CLI's `asset` group: `GET/POST /api/tasks/{id}/assets` (POST body IS the raw bytes; `?filename=` required, `?caption=` optional; the 16 MiB body cap is the per-file cap) and `GET/PATCH/DELETE /api/tasks/{id}/assets/{aid}`. The byte route verifies the file against the row's sha256, answers `ETag: <sha256>` + `If-None-Match` → 304, sets `X-Content-Type-Options: nosniff`, and serves `Content-Type` from the SNIFFED mime inline ONLY for the allowlist (raster images + PDF) — everything else, SVG explicitly, is `application/octet-stream` + `Content-Disposition: attachment`. The SSE feed carries an `asset` event type: in-process ops announce `created|updated|deleted` with the asset id, and the watcher's per-ticket asset fingerprint surfaces external CLI writes as id-less `changed` synthetics within one tick (the theme/link aggregate precedent).
- **Assets panel** (TCK-0088, §4.6) — the detail sidebar's asset grid: thumbnails for the inline-allowlist mimes (click = hand-rolled lightbox, Esc/outer-click close, open-in-new-tab), icon rows + download links otherwise; upload via button, drag-and-drop onto the panel, or clipboard paste in the detail pane (screenshots are the primary case; unnamed clipboard images get a timestamped name). Per asset: copy-markdown (the canonical relative `![caption](assets/<file>)` reference, which the markdown renderer rewrites to the byte route — a dangling reference renders nothing and warns, never a silent broken image), inline caption editing (null clears), and two-step removal. Mutations invalidate the ticket family; SSE `asset` events (in-process and watcher synthetics) do the same for CLI writes. No new front-end dependency — the bundle budget holds.
- **Questions inbox** (`/:code/q`; TCK-0027, TCK-0035, TCK-0100) — the project-wide answering surface over `GET /api/questions` (open + answered, oldest first). TCK-0100: open questions start expanded (answered ones folded), with inline-markdown question/suggestion text and the TCK-0099 one-click `Approve` per approvable suggestion (the text itself never commits) beside the free-answer box; each row shows its ticket's status and theme chip — the inbox row JSON gains `ticket_status` and `ticket_theme` (slug or null), additive. Keyboard: `j`/`k` move the focused question, `1`–`9` PICK that suggestion (nothing is sent), `Enter` approves the pick — or, with no pick, opens the ticket — `o` opens it, `Esc` drops the pick then the focus. A digit alone never commits because an approve is irreversible.
- **Theme CRUD**. TCK-0100: the create form sits beside the table on wide screens (stacked under 64rem); color is one preset swatch row plus `Custom…` (hex field + native picker); a create with no chosen color is sent with the least-used preset (ties → ramp order; client-side — the API is unchanged); uncolored themes get an explicit one-click `Assign colors` (each uncolored theme PATCHed to the least-used preset in turn — never on load); `In use` counts link to the board filtered by the theme (`/:code?theme=<slug>`).
- **Command palette** (⌘K; TCK-0034, TCK-0055, TCK-0094) — jump to a ticket or run a command. Jump rows come from `GET /api/search` over titles in every status, falling back to a full-text pass (labelled "body match") on a 3+-char title miss. TCK-0094: an id-shaped query — `<CODE>-<digits>` for the current project's code (case-insensitive, any zero padding) or a bare number — is resolved exactly through `GET /api/tasks/{id}` (canonical `CODE-NNNN`), also below the search's 2-char threshold; a live hit (open or closed) is the first row, ahead of commands, with its title and status, and Enter jumps. A 404 or a tombstone simply yields no id row — never an error surface.
- **Similar tickets panel** (TCK-0060, TCK-0082, TCK-0084, TCK-0099: an empty result is one muted `No similar tickets` line — no CLI hint) — the detail sidebar's related-work list, fed by `GET /api/tasks/{id}/similar`: embeddings builds answer cosine-ranked rows tagged `data.engine: "embeddings"` (each row carrying the CLI's `Shares` markers and, TCK-0084, the numeric cosine beside the score bar), and every build falls back to title-match FTS rows tagged `data.engine: "fts"` (scoreless `{id, title, snippet}` rows — bm25 magnitudes never render beside cosines; an unknown id answers 404 and never falls back, a stale index keeps the 409 `ok:true` warnings shape). Embeddings rows scoring below the shared score floor (0.35, §5.4) are dropped server-side before ranking — CLI and API honor the same floor, and an all-below-floor query answers an honest empty list (TCK-0074). TCK-0082: the heading counts the visible rows, and a row the host already links (any kind) dims and carries an `already <kind>` marker — marked, never hidden, still navigable. TCK-0084: an unlinked row carries a `+ Related` affordance that POSTs the link directly (the host refetch flips it into its marked state); server errors surface inline. TCK-0095: FTS snippets keep their `«…»` hit markers on the wire (the CLI's markdown output prints them; unchanged) — the SPA renders each hit as highlighted `<mark>` text and never shows the raw delimiters, on every snippet surface (these FTS rows and the command palette's jump rows).
- **Agent briefing** (TCK-0064) — `GET /api/tasks/{id}/brief` serves the paste-ready markdown brief the CLI's `ticket task <ID> brief` prints: `data = {id, revision, brief}` with the brief string verbatim, through the one shared Rust core (route/CLI byte parity by construction). Unknown or soft-deleted ids answer the shared 404 envelope. The detail page's Copy brief button writes the brief to the clipboard.
- **Copy the id line** (TCK-0076) — the detail page's ticket id is a click-to-copy control: the clipboard gets the one-line `<ID> — <title>` agent-prompt header, and a denied clipboard falls back to a toast carrying the same bytes. Copy brief stays the whole-briefing option. UI-only; no wire change.
- **Editable title** (TCK-0077) — the detail page's title is a rename affordance (a pencil button beside it, or clicking the title): a single-line editor with the composer's keyboard contract (Enter saves, Escape cancels, blur saves) PATCHing `title` through the shared merge-patch path; board cards re-render via the SSE refetch. UI-only — CLI title semantics (non-blank single line, revision bump, mirror regen) unchanged.
- **Parent tickets** (TCK-0116, §4.4) — wire: every `GET /api/tasks` row (one core with `ticket list --json`) gains `parent` (id|null), `children_open`, `children_total` (live children) and `suggested_status` (string|null) beside the TCK-0097 badge fields, from two pre-grouped aggregates (no per-row query) — a board load stays the two group fetches. `GET /api/tasks?parent=<ID>` keeps that parent's direct children (composes with `status`/`theme`/`release`/`q`/`limit`; unknown id → 404). `GET /api/tasks/{id}` gains `parent: {id,title,status}|null` and `children: [{id,title,status}]` (live, `(created_at, id)` order) and `links.parent`/`links.children` ids. `POST /api/tasks` accepts `parent` (id string or null; create-only — PATCH never takes it); `POST|DELETE /api/tasks/{id}/links` accept `kind: "parent"` (`{kind:"parent", other:<parent id>}` on the CHILD's route; the response's `from` is the child, `to` the parent, plus `replaced` on a replace). Mutation responses — PATCH with a status change, create, link add/remove, DELETE (soft and purge), restore — carry the §4.4 messages in `data.warnings` and the structured `data.parent_hint` (+ `data.parent_hints`); they stay HTTP 200 (only drift makes a 409). SSE: parent link ops publish `link` events for the child, the new parent and a replaced parent; the watcher's link fingerprint covers the `parents` table (a content mass over each `(child, parent)` pair, so a replace — an in-place row update — still moves all three prints), so CLI parent writes reach open browsers as id-less `link` events; no new event kind. UI (the SPA leg): **cards and list rows** — a child shows a parent chip (the parent's id; its title in the tooltip), a parent shows a progress line (`k/n` closed + a thin bar over `children_total`), and a parent whose `status != suggested_status` (with children) shows a lasting mismatch badge — it covers CLI changes and markdown hand edits, which never toast; the crowded footer gets a design pass. **Toasts** (Board, Detail) gain a second action slot: after a child move the toast renders the `data.warnings` parent text with Undo plus one action built from `parent_hint` (`kind` `match` → "Move P to S", `close` → "Close P" (moves to `suggested_status`), `reopen` / `open_children` → "Reopen P" (moves to `suggested_status`)); a bulk move appends at most one suggestion per parent to its summary toast, and none for a parent closed together with all its children in that batch. **RelationsPanel** (detail page and peek): a single Parent row (set / change / remove through the relations picker — a change is a replace), a Children group with status dots, an `n/m done` heading, the existing fold after five items and `+ New child`; a one-line mismatch banner on the parent with a one-click fix. **NewTicketComposer** gains a parent field; `+ New child` opens it with the parent filled. **CardMenu + command palette**: Set parent…, New child, Open parent. **Filter**: `parent=<ID>` in the URL (rides `?parent=`; offered as a "show children" link on the parent rather than another toolbar dropdown). Grouping the board by parent is later. Unchanged: questions page, themes, assets, SSE kinds (link/task events already refetch the lists), the bundle budget (no new dependency).

Cross-process staleness (closed in M4 hardening, TCK-0031): SSE
announcements cover ticket/comment/question mutations directly, and the
server's reconcile sweep additionally fingerprints the **theme registry
and the link tables** — external CLI writes to themes and links surface
as id-less `theme`/`link` events within one watcher tick (~250 ms), so a
connected view (e.g. the theme manager) converges without reload. The
fingerprints are aggregates: they cannot name the changed slug or the
other endpoint (clients refetch). A cross-process commit the sweep cannot
attribute at all (TCK-0073: a status round trip completed inside one tick
— e.g. a board drag followed by a CLI move back — returns the ticket to
its byte-identical baselined revision, netting to zero nameable delta)
announces a `gap` frame (same shape as the replay/lag gaps, with a
`reason`), whose client remedy is refetch-everything-visible. Server data
is always correct on fetch.

Hidden tabs (TCK-0114): browsers cap HTTP/1.1 connections per host
across tabs, so the SPA releases its stream while the tab is hidden (no
fallback polling either) and reconnects with `Last-Event-ID` when it is
shown again; a tab opened in the background connects on first show and
refetches everything visible on that `hello`.

---

- **History timeline** (TCK-0119) — `GET /api/history?status=&theme=&release=&parent=&q=` answers every live ticket matching the list filters with its status history in one pass: rows `{id, num, title, status, theme, release, parent, created_at, closed_at, status_changed_at, history, recorded}` in creation order (`created_at`, then `id` — TCK-0128), no documents, no window (`total` = `shown`). Unlike `/api/tasks`, no status word means EVERY status (explicit words resolve like `list`'s); tombstones are excluded; `q` is the same title/id match. A legacy ticket answers `recorded: false` with one synthesized entry (its current status since `status_changed_at`). SSE `task` and `link` events invalidate it. The page (`/:code/history`, a nav tab and a `Go to history` palette command) draws one row per ticket on a shared time axis, each status a bar in its status color: the main span starts at the first entry into a work status (todo or later) — `idea`/`backlog` stretches before it are drawn faded; the FINAL `done`/`canceled` draws no bar, only an end marker, while a done that was reopened is an ordinary bar; time before the first recorded entry is a hatched "unknown" bar, never a guessed status; an open status runs to now with a fading edge. Native tooltips give each bar's status, local-time span and duration, and each row's cycle time (first work entry → final close, counted only when work time was observed — none for an open or legacy ticket, nor for a history that jumps from idea/backlog straight to the close or spans zero time, so unknowns never drag the summary toward 0) and reopen count. A summary line counts the shown tickets and closes and gives the median and p85 cycle time. Filters — find (title/id), a status checkbox menu (the tickets' CURRENT status, `?status=` repeated; default todo, doing, done, canceled, so idea/backlog-only tickets appear only once picked; a lone empty `status=` means none), theme, release, parent (the `?parent=` chip), a time range (7/30/90 days, a year, all time; default 90 days) and its mode (active in range: anything drawn after the range start; closed in range) — are client-side over the one fetch, URL-serialized with defaults omitted, counted and cleared like the board's; the view options (sort by close — the default, most recent first, open tickets last — / start / ID, group by theme / parent, Hour · Day · Week · Month zoom) ride the URL too but are not filters. The timeline runs about one visible width past now and opens with now two-thirds across (re-anchored when the zoom or range changes, never on a live refetch); its label column and axis stay pinned while it scrolls, and one gridline layer serves every row. A plain row click opens the ticket in the board's peek drawer (TCK-0111: `?peek=<ID>`, opening pushes one history entry, another row swaps it, Esc/Back/✕ close, `Open full page` routes to the detail); ⌘/ctrl/middle-click open the detail page in a new tab. A **Forecast** toggle (TCK-0120; a view option, ON by default — `?forecast=0` hides it — never counted or cleared as a filter) pins a row under the axis projecting when the open queue clears: the queue is the todo + doing tickets passing the scope filters (find, theme, release, parent — not the status pick or range); the pace is the WHOLE project's done closes per trailing 24-hour day over its last 30 ACTIVE days — days with any recorded status change anywhere in the project, reaching back up to a year — so idle stretches (a pause, a holiday) are skipped rather than counted as zero, while an active day with no close still counts as zero (TCK-0123); a seeded Monte Carlo (2000 trials, days sampled with replacement, the last day counted fractionally) gives p50 and p85 dates, drawn as one bar from now — solid to p50, faded to p85 — with the row label carrying `N to go · rate` (`/day`, or `/wk` under one a day) and p50, the summary line adding both dates, and the track extended to keep p85 in view. Cancels are not throughput, and a ticket with live children counts on neither side (it closes with its children). An empty queue reads `clear`; no done close in the sampled active days reads "Not enough history". It never sums doing time, which assumes serial, gap-free work. Plain DOM, no charting dependency, no row virtualization (fine at hundreds of tickets).

## 8. Init & idempotency

`ticket init <shortcode> [--path ./] [--task-dir ./docs/tasks]`

1. If `<path>` resolves to the user's home directory → **fail** (guards against accidental `ticket init ~`).
2. If `<path>/.ticket` does not exist → create `.ticket/{config.toml,ticket.db}`, create `task_dir` if missing, register in the global registry, and ensure the `.gitattributes` block (below).
3. If `<path>/.ticket` exists **and** its `shortcode` + `task_dir` match the request → no-op (ensure the registry entry exists — the "re-register on a fresh machine" path — and the `.gitattributes` block). Exit 0.
4. If `<path>/.ticket` exists with a **different** shortcode, or the requested `task_dir` differs from the configured one, or the shortcode is already registered to another path → **fail** with a precise explanation. Never mutate, never delete.

**`.gitattributes` (TCK-0130).** Rules 2 and 3 maintain a managed block in `<path>/.gitattributes` (the project root, so patterns are project-relative):

```
# >>> ticket
docs/tasks/**/history.log merge=union
docs/tasks/**/discussion.jsonl merge=union
docs/tasks/_purged.log merge=union
# <<< ticket
```

The pattern follows the configured `task_dir`. Only the lines between `# >>> ticket` and `# <<< ticket` are ticket's: the block is appended when absent and rewritten whole (atomically) when it differs; every other line is kept verbatim, and an up-to-date block writes nothing (re-running is byte-stable). A begin line without its end line is an error (fix the file by hand). Written even outside a git repository. Later mirror files add their lines to the same block. The init output gains `gitattributes: <path> (updated|present)`; `--json` gains `gitattributes: {path, status}`. Re-running `ticket init` is how an existing project or a fresh clone gets the current block (TCK-0131 added the `discussion.jsonl` line; a repository without it merges two appends to one log with conflict markers, which the fold skips — §5.2.1; TCK-0132 the `_purged.log` line, whose fold skips markers the same way).

`ticket skill install`: writes a self-contained SKILL.md into the detected agent's skill directory and appends a delimited usage block to `AGENTS.md` and/or `CLAUDE.md` (idempotent). Marketplace distribution is postponed; this is a local install only. Prompts appear only when stdout is a TTY; full flag coverage (`--skill`, `--instructions`, `--yes`) for non-interactive use; a hint exit code surfaces "skill not installed".

---

## 9. Skill / agent integration

The shipped skill teaches the agent: the command tree, the markdown-first output convention, the question loop etiquette (ask via `question add`, don't stall waiting; resolve after acting), the sync/conflict semantics of hand-edited mirrors, and the `--json` escape hatch for programmatic use.

---

## 10. Concurrency & integrity

- SQLite WAL; database writes from every writer (CLI processes, server) coordinate through the DB.
- **The mirror lock (TCK-0136).** Mirror work is serialized across processes by one advisory exclusive lock on `<root>/.ticket/ticket.db-mirror.lock` (§5.1; with the worktree redirect, `root` is the main checkout, so every agent worktree shares it). A mutating command holds it for its whole import → database write → regeneration batch (and `ticket sync` for its whole run), so no process ever observes another's half-finished batch; every git subprocess runs under it too. Reads (`show`, `list`, `search`, `GET /api/sync`, audit-only `sync`) take nothing.
  - The kernel releases it when the holder dies (SIGKILL included): there is never a stale lock to clean up. The holder writes `pid <n>` / `command <ticket subcommand>` / `since <utc>` into the file after acquiring (best effort; informational only).
  - **CLI:** a contended command waits **indefinitely**, printing `waiting for mirror lock held by pid N (<command>, since <utc>)` to stderr every 5 s; Ctrl-C is the way out, and nothing has been written while it waits.
  - **Server:** an API request waits at most **10 s** (it holds the per-project mutex while it waits), then answers **409 `ok:false`** code `conflict` naming the holder (`details.holder`, `details.lock`) — retryable.
  - Human prompts never hold it: `task <ID> edit` releases it while `$EDITOR` runs (and re-imports before writing), the `sync` picker releases it around each prompt (a path that changed meanwhile is skipped with a note), and `delete --purge` takes it after the typed confirmation.
  - It is always taken before any SQLite write transaction, never inside one (the only deadlock shape). Reentrant within one process thread.
  - A filesystem that cannot lock (ENOLCK/ENOTSUP on some network mounts) proceeds unlocked with one stderr `warning:` per process — the lock never bricks the tool.
  - Git subprocesses retry index contention (`index.lock` — e.g. the user's own `git commit` in the checkout, which the mirror lock cannot see) for up to 5 s, then fail as a conflict naming `<gitdir>/index.lock`; a leftover `index.lock` is never deleted.
- **Last-write-wins** in v1; optimistic locking (`expect_revision`) is a documented v2 candidate if multi-agent contention proves real.
- Ticket ids are drawn inside the insert transaction (TCK-0128: `SELECT randomblob(8)`, Crockford base32, `suffix_len(rows + 1)` chars); a draw that is all digits, already a row or alias, or whose `<ID>-*` directory exists is redrawn (one char longer every 8 rejects; Conflict after 32), so independent clones and branches no longer collide and an empty DB over a committed mirror never claims a committed directory (§5.2.1). The local `num` sequence and the comment/question/asset counters are allocated in the same transactions (no reuse even on crash).
- Mirror integrity: per-file hashes in `mirror_state`, atomic writes, the sync engine (§5.2.1); `ticket sync` repairs a mirror interrupted by a crash.
- Asset integrity (§4.6): every row carries the file's full sha256; `asset get` verifies bytes against it before handing them out, and the sync engine's reconcile is what heals every asset crash window (adoption for file-before-row, removal-finish for row-before-file) — a missing asset file is attention (exit 2), never a fabricated file.

---

## 11. Milestones (ratified M1→M4)

1. **M1 — Core:** Rust skeleton (clap + rusqlite + serde), `init` (+registry, home-dir refusal), task CRUD (all fields incl. `release`), desc/spec, links, themes, ID allocation, markdown/JSON output contract, soft delete, **one-way mirror generation + drift detection (warn-only)**, local `skill install`.
2. **M2 — Dialogue & sync:** comments with anchoring + re-anchoring, questions (full §4.3 lifecycle), FTS search, **mirror auto-import + conflict resolution** (completes the §5.2.1 policy).
3. **M3 — Web UI:** `serve` (axum, embedded SPA, SSE), kanban DnD, ticket editors, **anchored-comment R&D spike first**, Q&A panel, themes, links.
4. **M4 — Smarts:** similarity via optional local embeddings, polish. (Marketplace and distribution postponed.)

---

## 12. Risks

- **Round-trip is on the critical path:** auto-import of hand-edits (the chosen policy) means the frontmatter/desc/spec parser must be robust. Mitigations: narrow importable surface, per-file hashes, parse-failure = conflict, explicit conflict flow.
- **Anchor drift:** re-anchoring is best-effort; `drifted` must be a first-class, visible state, not an error.
- **SPA toolchain** adds a build pipeline (accepted decision) — kept dev-time only; users get one binary.

---

## Changelog

- **0.9.1 (2026-11-14, TCK-0132):** Links, themes and tombstones round-trip through the mirror. §4.4: `blocks:`/`related:` import (set semantics, validated, the cycle note); a tombstoned target — and parent — is accepted on import only. §4.5: the registry file `<task_dir>/_themes/<slug>.toml` (one per theme, defaults included; theme ops write/remove it, import first, never overwrite a hand edit). §5.2: the layout adds `_themes/` and `_purged.log` (`purge|restore <ID> <ts>`, latest wins, restore wins ties, union-merged). §5.2.1: the importable surface gains `blocks`/`related`/`deleted`, the theme files and the purge log; the pass order (purge log → theme adds/updates → tickets → theme removals); the import scope includes tombstones (`--all` governs the report only); the 3-way set merge against the `mirror_lines` baseline; `deleted:` on import (delete / restore / stamp edits ignored) and adoption (tombstones never resurrect); the per-field theme 3-way against `mirror_themes` with its deletion policy (absent files never regenerated; a fresh database's unreferenced seeded defaults without a file removed; the upgrade writes the directory quietly); purge propagation (`purged:` report line, `--json` `purged`; local files left → a conflict, `--keep-db` purges, `--keep-file` restores; adopting a purged id is that conflict). The "parsed for strictness, never applied" rule and "a hand-added `deleted:` line is ignored" are replaced. Storage schema 14: `mirror_lines`, `mirror_themes`. §8: init's `.gitattributes` block gains `<task_dir>/_purged.log merge=union`. `MD_FMT_VERSION` → 7 (the `purged:` line kind, golden sync-purged.md; import lines may carry ` (cycle: …)` and bare `· added`/`· removed`). The CLI tree is unchanged.

- **0.9 (2026-11-14, TCK-0131):** Comments and questions travel through git. §4.2 / §4.3: comment and question ids are random (`c-`/`q-` + ≥ 7 Crockford base32 chars, TCK-0128's generator, never all digits); legacy `c-000123`/`q-000045` resolve through per-ticket aliases on every `<cid>`/`<qid>` argument and API route (case-insensitive); the question JSON view gains `was` on a migrated question; lists order by creation stamp; `comment add` prints the new id alone on line 1 (`MD_FMT_VERSION` → 6, id-printing goldens re-pinned). §5.2: each ticket gains `discussion.jsonl`, an append-only, union-merged event log (format, ops, hybrid clock, `by` actor slot). §5.2.1: the log joins the importable surface with its fold (concurrent-reversal and stale-resolve rules — a stale resolve is a `ticket sync` note, `data.notes`), replay, grow-only file policy, conflicts and `--keep-file`/`--keep-db`; a render-equal or pulled `questions.md` is no conflict. Storage schema 13: `discussion_events`, `discussion_aliases`, `comments.created_at`/`created_n`, `questions.created_n`, and the backfill of every legacy row. `migrate ids` no longer rewrites discussion text. §8: init's `.gitattributes` block gains `<task_dir>/**/discussion.jsonl merge=union`. The CLI tree is unchanged.

- **0.8.3 (2026-11-14, TCK-0133):** §4.1 / §5.2 / §5.2.1 / §6 / §7: the board order moves from the shared `_board.md` into each `ticket.md` as a `rank:` line (its own frontmatter group after `parent:`; the key's integer value, bare when the ticket has none), reversing q-000017. Not revision-covered; a drag rewrites only the moved tickets' rank lines. Import: range-checked (`0 < v < 10^12`, else a conflict), an edit only when the key differs, the file's rank wins on a pulled move, ignored on a closed status, applied with `modified_at` (never the revision); a git conflict whose every hunk is a `rank:` line resolves to the lower key before parsing. Adoption keeps the file rank (a fresh clone restores column order from the files); creation and rank-less adoption append to the column tail (the `num`-derived seed is retired). Equal keys are legal (ties `(created_at, id)`); exhausted gaps re-space narrowly and regenerate every re-keyed ticket; `order set` re-keys the fewest tickets. `_board.md` is retired: never generated or imported; `ticket sync` deletes a clean one (and `migrate ids` likewise) and keeps a drifted one with a warning; `ticket sync --json` loses its `board` object and gains `retired_board` when it acts; the markdown report gains a `retired:` line. Clean files without `rank:` (or with a stale one) are rewritten once by the sync catch-up (`reformatted`/`outdated`). §7: the board-order SSE gap also announces a rank-only import. No schema change; CLI markdown unchanged: no golden or `MD_FMT_VERSION` move.

- **0.8.2 (2026-11-13, TCK-0130):** §4.1 / §5.2 / §5.2.1 / §8: the status history moves from the `history:` frontmatter block to a per-ticket `history.log` (one `status@timestamp` line per entry, absent while empty) that git merges with the built-in `merge=union`. It is a fourth mirror file with its own `mirror_state` row, imported as one unit with `ticket.md`: the fold canonicalizes newlines, skips conflict markers, sorts (a misordered list no longer conflicts), dedupes and collapses repeats; an invalid line or a last entry that disagrees with `status:` is a conflict. Legacy blocks still import (folded with a log beside them); `ticket sync` rewrites clean block-carrying files once (`reformatted`). `ticket init` (fresh and re-run) maintains a `# >>> ticket` … `# <<< ticket` block in the project's `.gitattributes`; init output gains a `gitattributes:` line and `--json` a `gitattributes` field. No schema change; CLI markdown unchanged: no golden or `MD_FMT_VERSION` move.

- **0.8.1 (2026-11-13, TCK-0129):** §4.1 / §5.2 / §5.2.1: `ticket.md` drops the volatile `modified:` and `revision:` lines (both stay database columns, shown by `task <ID>` and `--json`), so comment, question, asset and rank writes no longer touch the file, and the frontmatter is laid out in blank-line separated field groups (`id, was` · `title` · `status, closed, status_changed, history` · `theme` · `release` · `created` · `blocks` · `related` · `parent` · `deleted`) so edits to different groups merge with plain git. Old files (both lines, the dense layout) import and adopt indefinitely; adoption derives `modified_at` as the latest of created/closed/status_changed/last history entry/legacy `modified:`, and `status_changed`'s adoption fallback gains `created`. `ticket sync` rewrites clean old-layout files once (`reformatted: N`); the read-only audit reports `outdated: N` (additive `--json` keys). CLI markdown unchanged: no golden or `MD_FMT_VERSION` move; no schema change.

- **0.8 (2026-11-13, TCK-0128):** Hash ticket ids. §4.1: ids are `<SHORTCODE>-` + random lowercase Crockford base32 (≥ 4 chars, longer by the birthday bound as the project grows, never all digits — that shape is reserved for legacy ids); input ids are canonicalized (code upper, suffix lower); `num` is demoted to a local, non-identity sequence and every `num` ordering moves to `(created_at, id)`; `was` (the legacy id of a migrated ticket). Storage schema 12: the permanent `ticket_aliases` table (old → new, no FK) + an `(created_at, id)` index (`idx_tickets_num` orphaned). Every surface resolves a legacy id through its alias. §5.2: the layout example's ids and the `was:` frontmatter line (after `id:`, only on migrated tickets; DB-owned, not revision-covered; adoption records it). §5.2.1: TCK-0102 loses the number floor (a drawn id whose directory exists is redrawn) and the bootstrap shape takes both id shapes; TCK-0103's `<NEXT>` is a freshly drawn id; adoption takes hash ids and unaliased legacy ids, and refuses a pre-migration legacy directory with a `ticket migrate ids` hint. §6: new `ticket migrate ids [--dry-run]` (one-shot, every registered project: deterministic map, cross-project mention rewrite, backup, marker, one commit per repo, resumable); `list --sort board|created` (`num` a hidden alias); the show meta line gains ` · was <legacy id>` and `--json` rows/show gain `was` (`MD_FMT_VERSION` → 5, every golden re-pinned — fixture ids are hash ids, so every revision moves). §7: API list order is `(created_at, id)`; id routes resolve aliases; the `q` id match covers hash suffixes and `was` numbers; the SPA alias route takes hash ids. §10: the id-allocation bullet.

- **0.7.1 (2026-11-13, TCK-0136):** §5.1/§10: the cross-process mirror lock — `.ticket/ticket.db-mirror.lock`, an advisory flock serializing every mutation's import → write → regeneration batch and every git subprocess across processes (CLI waits indefinitely with a 5 s `waiting for mirror lock held by pid N (…)` notice; API requests wait ≤ 10 s, then 409 `ok:false` `conflict`; never held across a human prompt; unlocked with one warning where flock is unsupported). Removes the spurious "both sides changed" conflict from interleaved concurrent writers. §5.2/§5.3: title-change directory renames are plain atomic renames — no `git mv`, so concurrent agents never contend on (or stage into) the main checkout's index; git records the rename at commit time. No CLI, output-format or schema change.

- **0.7.1 (2026-11-12, TCK-0123):** §7 History timeline: the forecast's pace samples the last 30 active days (any recorded status change, within a year) instead of the last 30 calendar days — idle days no longer drag the projection out after a pause.

- **0.7.1 (2026-11-12, TCK-0124):** §6: the agent-loop example's patch uses the lowercase status (`{"status":"doing"}` — statuses are case-sensitive). `task <ID> update --help` names the patch fields with an example, and the unknown-field error appends `accepted fields: title, status, theme, release, position.` (plus `details.accepted`), and a board-order pointer when the unknown key is `card_rank`/`rank`/`order`/`priority`/`board_position`. The per-ticket command summary lists `desc [get|set|append]`. Help/error text only: no tree, output-format or schema change.

- **0.7 (2026-11-12, TCK-0122):** §6 board order on the CLI, reversing q-000020: `list` sorts by board order by default (`--sort board|num`) and its table gains a leading `#` column (position in the board column; `MD_FMT_VERSION` → 4 with re-pinned list goldens); list rows (CLI and API) gain `board_position`. New commands `order <status> [get|set]` (declarative column reorder from stdin, the `_board.md` import rule) and `next [--status S] [--brief]` (first unblocked ticket of a column); `move <status>` gains `--top|--bottom`. The API's list order is unchanged. No schema change.

- **0.6.25 (2026-11-08, TCK-0120):** §7 History timeline: the forecast row shows by default; `?forecast=0` hides it (was opt-in via `?forecast=1`).

- **0.6.24 (2026-11-08, TCK-0120):** §7 History timeline: the Forecast toggle — a pinned row projecting the in-scope todo + doing queue's p50/p85 clear dates by Monte Carlo over the whole project's last-30-day daily done throughput (`?forecast=1`, a view option). Client-side only: no API, storage or CLI change.

- **0.6.23 (2026-11-08, TCK-0118 / TCK-0119):** §4.1 / §5.1 / §5.2 / §5.2.1 / §7: status history — new ticket field `status_history` (storage schema 11: a nullable `tickets.status_history` column, no backfill; NULL = legacy, seeded with the status it leaves on its first move), appended by every status change, revision-covered (golden `revision:` values re-pinned; `MD_FMT_VERSION` stays 3 — values, not shape). Mirror: the `history:` frontmatter block list after `status_changed:`, omitted while empty; import validates it at parse time, replaces the database's list when it differs (the stamp follows its last entry, which must match `status:`), and a status-only edit appends; adoption takes it. JSON rows gain the field; the CLI's markdown output is unchanged; no CLI-tree change (the git seed is a `scripts/` one-off). §7: `GET /api/history` and the `/:code/history` timeline page (nav tab, palette command, SSE invalidation).

- **0.6.22 (2026-11-03, TCK-0117):** §7 Kanban: `GET /api/tasks?limit=0` now means unlimited (it meant the 50-row default), matching `ticket list --limit 0` and the search and similar endpoints. The board fetches the open group with it, so every open ticket shows and `Showing N of M` / `show K more` remain on the closed group only. No CLI-tree, `MD_FMT_VERSION` or schema change.

- **0.6.21 (2026-11-03, TCK-0116):** §4.4 / §5.2 / §5.2.1 / §6 / §7: parent tickets — new link kind `parent` (one parent per ticket, stored on the child in the `parents` table, storage schema 9, plus the `mirror_parents` bookkeeping table in schema 10; `children` derived; replace-on-set reporting `replaced parent <OLD>`; cycles refused with the path; soft delete keeps the edge, purge removes it). `task new --parent`, `list --parent`; the suggested-status rule (most advanced open live child, else done/canceled) and its four exit-neutral messages on stderr / `data.warnings` with the structured `data.parent_hint`(`s`). Mirror: `parent:` frontmatter on the child (bare when none), imported on hand edits — diffed against the last-generated value (`mirror_parents`), so a database-side parent change is never read as an edit; bad id → conflict — and applied after adoption. Markdown: show gains a `parent: … · children: … (k/n done)` line, the links view gains `parent:`/`children:` lines, the brief a `## Parent` section; `Rel` counts parent/child edges — `MD_FMT_VERSION` 3. JSON/API: list rows gain `parent`/`children_open`/`children_total`/`suggested_status`, `?parent=`, detail `parent`/`children`, create `parent`, link kind `parent`; the SSE link fingerprint covers the new table. The SPA behaviour is specified in §7 (built in the same change).

- **0.6.20 (2026-10-31, TCK-0114):** §7 live updates: a hidden tab releases its `/api/events` stream (no fallback polling while hidden) and resumes with `Last-Event-ID` when shown — about 6 open tabs no longer use up the browser's per-host HTTP/1.1 connections and stall every other request. A tab opened in the background connects on first show and refetches what is visible. Client-only: no wire, CLI, markdown, or storage change.
- **0.6.19 (2026-10-30, TCK-0113):** §7: `GET /api/tasks?q=` (and the board/list find field below 3 chars) also matches a partial ticket number — digits (optional leading `#`) in the id's number, or a `PREFIX-digits` id prefix; a bare prefix never matches by id. Rows matched only by title are unchanged. API-only parameter; no CLI, markdown, or storage change.

- **0.6.18 (2026-10-29, TCK-0112):** §7 Kanban: the list view — a `Board | List` toolbar switch (per project, localStorage) renders the board's model as collapsible status sections of one-line rows (open statuses most active first — doing → idea —, then done/canceled, folded by default; folds remembered), same filters/grouping/keys minus drag and `h`/`l`; the peek opens beside it as a split view on wide screens. UI-only: no wire, CLI, markdown, or storage change.

- **0.6.17 (2026-10-29, TCK-0109 / TCK-0110 / TCK-0111):** §7 Kanban: board polish, collapsible lanes, and the peek — lanes cap at ~420px; the card kebab floats in the corner (hover/focus reveal, always on touch) and long titles wrap inside unbroken tokens with a full-title tooltip; any open lane folds into a rail that stays a drop target (localStorage per project, skipped by `h`/`l`); a plain card click (or `Space`) opens the ticket in a right-hand peek drawer synced to `?peek=<ID>` that follows the cursor and closes on `Esc` / Back — plain click no longer routes (use `Open full page`, `Enter`, or ⌘/ctrl/middle-click). UI-only: no wire, CLI, markdown, or storage change.

- **0.6.16 (2026-10-24, TCK-0108):** §4.1 / §5.2 / §5.2.1 / §7: time in status — new ticket field `status_changed_at`, stamped by every status change (creation, move, closed→closed, reopen) and by nothing else; storage schema 8 (one column, backfilled from `closed_at`, else `modified_at`). Mirrored as the `status_changed:` frontmatter line between `closed:` and `revision:`, and revision-covered (the metadata stream gains a slot after `closed_at` — stored revisions self-heal on each ticket's next write; golden `revision:` values re-pinned, shape unchanged, `MD_FMT_VERSION` stays 2). Import applies the file's stamp only alongside a status change (another clone's move keeps its time; a `status:`-only hand edit stamps import time; a stamp-only edit is ignored; malformed → conflict); pre-0.6.16 files import without the line. JSON ticket rows (`ticket list --json`, `task show --json`, `GET /api/tasks`) gain the additive field; markdown output is unchanged. The board card's age is the time in the current status. A status round trip no longer hashes back to its starting revision, so the SSE watcher announces it as a named task delta instead of the unattributed `gap`.

- **0.6.15 (2026-10-23, TCK-0106):** §4.3 / §6 / §7 / §5.1: question revision — `ticket task <ID> question reopen <qid>` (new §6 leaf; `POST /api/tasks/{id}/questions/{qid}/reopen`, empty body) moves a resolved question back to `answered` (or `open` when no answer text is left), clears its approvals, keeps the answer text, and stamps `revised`; `answer`/`approve` on a resolved question still refuse, now pointing at `reopen`. JSON question views gain the additive `revised` field (date or null); the markdown question block's heading gains an additive ` · revised <date>` suffix on reopened questions only (new golden question-revised.md; every existing golden byte-identical, `MD_FMT_VERSION` stays 2). SSE question events gain the `reopened` kind (direct, and synthesized by the watcher for CLI reopens). The Q&A panel's resolved chips carry a `Reopen` action (confirm-guarded) and reopened cards show `revised`. Storage schema 7 (`questions.revised_at`, one nullable column). The agent skill teaches reopen → re-answer → resolve when an owner reverses a decision.

- **0.6.14 (2026-10-23, TCK-0104):** §5.3: project resolution gains the git-worktree step — inside a linked git worktree (detected from the `.git` file + `commondir`, no `git` subprocess) the walk-up resolves to the main checkout's project (root, task dir, database) when the main checkout has a `.ticket/config.toml` and the worktree's config is absent or declares the same shortcode; a different shortcode keeps the worktree as its own project; the walk never climbs past a linked worktree root; submodules and bare-repo worktrees are unchanged. Mirror writes (including `git mv` renames) therefore land in the main checkout's working tree. `TICKET_WORKTREE=local` restores the per-worktree database (other non-empty values are an `invalid` error inside a worktree). `project show --json` gains the additive `resolved_from_worktree` field; a bypassed per-worktree database that holds tickets prints one stderr `note:` per process. `--project`/`TICKET_PROJECT` unchanged. No CLI tree, markdown or schema change.

- **0.6.13 (2026-10-23, TCK-0103):** §5.2.1: duplicate-id ticket directories (two `<ID>-*` directories for one id, e.g. after merging two branches that each allocated it) are a sync conflict (exit 2) naming every directory, with or without a ticket row — no longer a stderr warning plus a silent pick of the first directory with exit 0. Neither directory is adopted, imported, renamed or overwritten; mutations on the id warn on the mirror-conflict channel (exit 2) and write nothing; asset ops, purge and keep-file/keep-db on a duplicate refuse (Conflict, exit 1). The report prints the manual fix (move to the next free id + set the frontmatter `id:`). Additive `--json` (`duplicate` object; `commands.move/set_id/in/then` or `commands.keep` on these records). No CLI-tree, golden, markdown-format or storage change.

- **0.6.12 (2026-10-23, TCK-0102):** §5.2.1 / §10: fresh-DB safety — `task new` allocates `max(counter, highest <ID>-* directory number in the task dir) + 1` and fails with a Conflict (rolled back) instead of adopting/renaming an existing `<ID>-*` directory; an empty DB over adoption-shaped ticket directories prints a one-line stderr hint pointing at `ticket sync` on every CLI command except `sync` (no auto-adoption). No stdout, JSON, golden, CLI-tree, or storage change.

- **0.6.11 (2026-10-22, TCK-0100):** §7 app shell / project switcher / routes / Questions inbox / theme CRUD: the shell & navigation UX pass — one tab style with a single active view, a visible `Search ⌘K` palette entry and `?` on desktop, System / Light / Dark theme (System follows the OS live; palette `Toggle dark mode` kept, `Appearance: …` commands added), the badge as a bare count, a one-row phone header with a menu panel; the switcher always lists the served project; `/:code/<CODE>-<n>` aliases (URL replaced with) `/:code/t/<id>`, and the 404 renders in the shell with a way back; the inbox expands open questions, approves per suggestion in one click (replacing its select-then-submit), adds `j/k · 1–9 · Enter · o · Esc`, and shows ticket status + theme (inbox rows gain additive `ticket_status` / `ticket_theme`); the themes page gets swatches + `Custom…`, auto least-used color on create, an explicit `Assign colors`, in-use links to the filtered board, and a side-by-side layout. Additive JSON on an API-only route; no CLI, markdown, golden, or storage change.

- **0.6.10 (2026-10-22, TCK-0099):** §7 ticket editor / anchored comments / Q&A panel / similar / link management: the detail page UX pass — `CODE / status / ID` breadcrumb + Board nav active on detail; one sticky top toolbar for the doc pane (Edit · Copy brief · threads chip, or Save · Revert · Done) with the comments filter, `e` to edit, no lines counter, no duplicate empty-state Edit, soft-wrapping source, sticky desktop sidebar, sync internals behind a `Details` disclosure; new selections snap to word boundaries (stored spans unchanged in kind), marker tooltip = the comment's first line, the composer's source range moved to a tooltip, themed Comment action, `Resolve` replaces the popover's `close`, a three-level comments filter (open default → + resolved → + removed; replaces "show removed") and a `Comments (n)` tab; inline markdown in question/suggestion text and one-click approve per suggestion row in the detail Q&A panel; `No similar tickets` empty line; the chain line only for transitive (> 1 hop) chains. UI-only — no wire, CLI, or storage change.

- **0.6.9 (2026-10-22, TCK-0098):** §7 Kanban: the board UX pass — capped lanes with shrinking empty drop lanes; done/canceled as right-hand columns behind a collapsible `Closed (N)` rail (a drop target for done while collapsed); cards as `<a href>` links (plain click routes, ⌘/ctrl/middle-click open a tab, bulk toggle moves from ⌘/ctrl-click to alt/⌥-click); footer theme chip (hidden when grouped), always-relative age; card menu Move to top/bottom, Set theme…, Copy brief, Delete… (soft, Undo = restore); one-row filter toolbar with a filter count; per-lane `+` and the `c` key into a popover composer inheriting the theme filter; `h`/`l` column cursor. Theme swimlanes deferred. UI-only over existing routes (PATCH `position`/`theme`, `GET …/brief`, `DELETE`, `POST …/restore`): no wire, schema, or CLI-tree change.

- **0.6.8 (2026-10-22, TCK-0101):** §7: the web UI's copy is sentence case — the quoted control labels move with it (`Showing N of M`, `Show all N` / `Show less`, `+ Add` / `Close`, `+ Related`; the inline `show K more` and the `already <kind>` marker stay lowercase mid-sentence, and status names render as stored data). Visual-system pass only (shared button variants, heading levels, the doing amber's text ink): no wire, schema, or CLI-tree change.

- **0.6.7 (2026-10-22, TCK-0094):** §7: command palette bullet added; an id-shaped palette query (`KITE-0003`, `kite-3`, `0003`, `3`) resolves the current project's ticket through the existing `GET /api/tasks/{id}` as the first row (closed tickets included, tombstones and 404s silently excluded). UI-only — no new route, no wire, schema, or CLI-tree change.

- **0.6.6 (2026-10-22, TCK-0095):** §7: the SPA renders search snippets' `«…»` hit markers as highlighted `<mark>` text (command palette jump rows, the similar panel's FTS rows) instead of printing the delimiters. The wire format and the CLI's markdown snippets are unchanged — UI-only, no wire, schema, or CLI-tree change.

- **0.6.5 (2026-10-22, TCK-0093):** §7: the board's blocked indicator renders only while an Open blocker remains (the TCK-0097 row's `open_blockers > 0`), instead of whenever any blocked-by edge exists — a ticket whose blockers are all done/canceled/tombstoned is no longer flagged. The detail sidebar's blocked-by list marks satisfied blockers (dimmed + struck, same closed/tombstoned rule) and dims the chain line when every direct blocker is satisfied. UI-only on top of 0.6.4's wire fields — no wire, schema, or CLI-tree change.

- **0.6.4 (2026-10-22, TCK-0097):** §7: `GET /api/tasks` rows gain three additive counts beside the ticket fields — `open_questions`, `total_blockers`, `open_blockers` (blocker in idea|backlog|todo|doing and not soft-deleted) — and the board renders card badges from them instead of one `task show` per card (the N+1 is gone; the old per-card `/api/badges/<id>` cache keys are retired, question events now refetch the list windows). `ticket list --json` rows carry the same fields (shared core; additive JSON). The markdown table, goldens, CLI tree, and `MD_FMT_VERSION` are unchanged.

- **0.6.3 (2026-10-22, TCK-0092):** §7: `GET /api/tasks` orders a Closed-only status scope by `closed_at` DESC (`num` DESC on ties) instead of `num` ASC, so the 50-row default window — and the board's closed group — keeps the most recently closed tickets rather than the oldest. Open scopes and the CLI (`ticket list`, markdown and `--json`) are unchanged: no `MD_FMT_VERSION` or CLI-tree change. The board's truncation hints replace "narrow the filters" with a `show K more` control that widens the group's `limit` by 50.

- **0.6.2 (2026-09-09, TCK-0088):** §7: the assets panel (upload via button/drag/paste, thumbnails + lightbox, copy-markdown of the canonical relative reference, inline caption edit, two-step removal) and the markdown renderer's asset rewrite — `![…](assets/<name>)` image refs render through the byte route when the map has the file; a dangling reference renders nothing with a warning, never a silent broken image. No new front-end dependency; initial-JS 134.7 KB gzip (budget 300).

- **0.6.1 (2026-09-09, TCK-0087):** §7: the asset REST twin + SSE. Routes `GET/POST /api/tasks/{id}/assets` (POST = raw bytes, `?filename=` required / `?caption=` optional, 16 MiB cap) and `GET/PATCH/DELETE /api/tasks/{id}/assets/{aid}` (byte route: sha256-verified, `ETag` + 304, `nosniff`, sniffed-mime inline allowlist with SVG forced attachment-only; PATCH = caption only). The task payload's additive `assets` array (TCK-0086) is the SPA's read model. SSE: new `asset` event type — in-process ops announce `created|updated|deleted` with the asset id; the watcher gains a per-ticket asset fingerprint (count + FNV mass, the theme/link aggregate shape) so external CLI writes surface as id-less `changed` synthetics within one watcher tick.

- **0.6 (2026-09-09, TCK-0086):** §4.6 Asset added — media attached to a ticket, **file-authoritative** (human decision, q-000022): the bytes live only in the committed mirror file `<task_dir>/<ID>-<slug>/assets/<filename>`; the DB row (schema v6: `assets` + two partial indexes) is metadata with the full sha256 as the integrity anchor, so a fresh clone + `ticket sync` rebuilds every row by hashing/sniffing. Reconcile rules join §5.2.1: orphans adopt, byte drift imports (file wins; filename/caption merge), a missing file is a conflict — never fabricated; `asset add` writes file-first (crash window = adoption), `asset remove` tombstones then deletes the file. Sanitization (basename, control chars stripped, ≤80 B, `-2` suffix, partial UNIQUE index), magic-byte mime sniffing (SVG never inline-eligible), and a 16 MiB per-file cap equal to the server body cap (q-000023). §6 tree grows `task <ID> asset add|list|get|remove` (get requires `-o`; binary never prints) and `search --scope` gains `assets` (help bytes move deliberately; `MD_FMT_VERSION` stays 2 — the `## Assets` show section is additive and asset-free output is byte-identical, per the paired-marker paragraph). Asset ops bump only `modified_at` (the sibling rule); the revision stream is untouched.

- **0.4.11 (2026-08-31, TCK-0084):** §7: the similar panel's unlinked rows carry a `+ related` affordance (POSTs the link directly; the host refetch flips the row into its `already related` marked state; inline error surface), and embeddings rows show the numeric cosine beside the score bar. UI-only — no wire, schema, or CLI-tree change.
- **0.4.10 (2026-08-31, TCK-0083):** §7: the sidebar's relation lists drop the zero-information `none` filler (empty groups render nothing; an all-empty panel shows one invitation line; a chain-only blocked-by group still renders for the transitive line), and the `release` input snaps back to the wire value on unparseable input instead of letting the typo linger (placeholder `— none —`, matching the theme select). UI-only — no wire, schema, or CLI-tree change.
- **0.4.9 (2026-08-31, TCK-0082):** §7: the similar-tickets panel marks rows the ticket already links — a row found in any link list dims with an `already <kind>` marker (naming blocks/blocked-by/related, not always "related"), stays navigable, and the heading counts the visible rows. UI-only — no wire, schema, or CLI-tree change.
- **0.4.8 (2026-08-31, TCK-0081):** §7: the detail sidebar's relation chips navigate to their target ticket (palette-style, with the resolved title and a status dot), lists longer than five chips fold behind a show-all toggle, the remove control carries a per-id accessible name on a ~24px target, and the `+ add` button exposes the picker state. UI-only — no wire, schema, or CLI-tree change.

- **0.5 (2026-08-30, TCK-0080):** Per-status board ordering replaces the intrinsic-sort features; the `priority` field is REMOVED (human decisions q-000017…q-000021). §4.1: `priority` row replaced by `card_rank` (schema v5 — `ADD COLUMN card_rank TEXT` + a partial index; the orphaned `priority` column stays at its `none` default, append-only rules forbid destructive DDL). The revision stream drops the priority slot — every stored revision self-heals on its next write (TCK-0005 pattern); `card_rank` is deliberately not hashed (a drag must not churn revisions → embeddings). Ordering semantics: open columns order by `card_rank` (`num` breaks ties), a move into a column appends to its bottom (q-000017), a positioned drop takes a midpoint between neighbors (fixed-width decimal keys, spacing 65536; a whole-column re-space on exhaustion), closed columns carry no rank and order by `closed_at` desc (q-000019), reopen appends. §5.2: frontmatter loses `priority:` (pre-0.5 files import with the line tolerated and dropped, never a conflict) and gains the project-level `_board.md` ordering file (generate + import + regenerate under the pure-projection drift policy; unparseable bytes conflict; membership mismatches reject the import; hand edits import when the DB order has not moved since generation and renumber the listed columns). §6 tree shrinks: `task <ID> priority`, `--priority` on `new`/`list`, and `--sort created|priority` are gone (`MD_FMT_VERSION` → 2 with re-pinned goldens; the show meta line loses the `· priority:` segment; `changed:` loses the priority entry). §7: PATCH accepts `position` (`"top" | "bottom" | {"after"|"before": "<ID>"}`, board-only in v1 per q-000020); `?priority=` and the priority JSON field are gone; the grouping lens is theme-only (the release lens is removed, q-000021); the SSE watcher gains a board-order fingerprint and announces rank-only drags as a dedicated `gap` frame.

- **0.4.7 (2026-08-29, TCK-0077):** §7: the detail page's title is editable — pencil button or click-the-title opens a single-line editor (Enter saves, Escape cancels, blur saves) that PATCHes `title` through the shared merge-patch path; validation, revision bump, mirror regen, and the SSE-driven board refresh are the existing CLI semantics. Additive UI surface — no wire, schema, or CLI-tree change.
- **0.4.6 (2026-08-29, TCK-0076):** §7: the detail page's ticket id became a click-to-copy control putting the one-line `<ID> — <title>` agent-prompt header on the clipboard (clipboard-denied falls back to a toast with the same bytes); Copy brief unchanged. Additive UI surface — no wire, schema, or CLI-tree change.
- **0.4.5 (2026-08-29, TCK-0073):** §7: the SSE watcher now announces an unattributed `gap` frame when a `data_version` bump's reconcile finds no nameable delta — previously a cross-process status round trip completing inside one watcher window (board drag + CLI move back; the ticket revision is a content hash, so returning to the baselined status nets to zero diff) was silently absorbed and connected boards stayed stale until the next write. The gap rides the existing `{"type":"gap","reason":…}` shape; clients already refetch on `gap`. No schema, CLI-tree, or SPA changes.
- **0.4.4 (2026-08-29, TCK-0074):** §5.4 (new) + §7: the embedding chunker glues each ATX heading to its section's first body paragraph and drops heading-only sections (bare template headings no longer plant byte-identical chunks across tickets and saturate `similar` at cosine 1.0); `embeddings_state.model_sha` now stores a pipeline identity — sha256 over the model sha and the chunk-rules version — so existing indexes re-embed on the next plain `index build` (run it once per project after upgrading); `ticket similar` and the similar API drop candidates scoring below the 0.35 floor before ranking (`total` counts post-floor candidates; the FTS fallback is unchanged). Values-only contract addition: no schema migration, no CLI-tree change.
- **0.4.3 (2026-08-28, TCK-0064):** §6 tree + §7: the agent briefing. `ticket task <ID> brief` compiles meta, description, spec, questions (open + answered blocks verbatim, resolved collapsed to an id line), links, and open comments into one paste-ready markdown prompt closed by a fixed report-back footer — a NEW frozen markdown surface pinned by brief-full.md / brief-minimal.md (MD_FMT_VERSION stays `1`: additive). §7: `GET /api/tasks/{id}/brief` reuses the same core (`data = {id, revision, brief}`); the SPA detail page grows a Copy brief button.
- **0.4.2 (2026-08-28, TCK-0060):** §7: similar-tickets panel added. `GET /api/tasks/{id}/similar` no longer answers 501 on default builds — the route serves the embeddings cosine core where available (`data.engine: "embeddings"`, rows gain the CLI's `Shares` cell) and falls back to the title-match FTS core (`data.engine: "fts"`, scoreless `{id, title, snippet}` rows) whenever the index/model/chunks are missing; 404 (unknown id) never falls back and the stale-index 409 shape is unchanged. Human-approved contract change (q-000005): the TCK-0029/0030 byte-pinned 501 is superseded.
- **0.4.1 (2026-08-27, TCK-0040):** §5.2: the empty-description EOF rule — `ticket.md` for an empty description ends at the `# Description` heading plus the single terminating newline instead of keeping the separator blank line (which `git diff --check` reports as a new blank line at EOF). Values-only churn: no schema, hash or revision change; affected mirrors heal on their next regeneration, and pre-fix files import unchanged (both shapes parse to the same stored description).
- **0.4 (2026-08-27, TCK-0041):** §4.1 `priority` added (`urgent|high|medium|low|none`, default `none`; schema v4 — one appended column with a CHECK). The revision formula's metadata stream gained a `priority` slot between `release` and `closed_at`: priority is a mirror-importable frontmatter field, and every importable field must be revision-covered (the sync engine's both-sides-changed detection leans on it) — stored revision values change once, on each ticket's next write, and self-heal (the established TCK-0005 pattern). §5.2's `ticket.md` example gains `priority:` after `release:` — always the word (`none` included); pre-0.4 files simply lack the line and import as `none`, never a conflict. §6 tree: `task <ID> priority <level>`, `--priority` on `new`/`list`, `list --sort created|priority`. The API gains the field on POST/PATCH (via the shared patch parser) and a `?priority=` list filter. Markdown show output gains `· priority: <word>` on the meta line ONLY when set (unprioritized tickets render byte-identically); `changed: priority: old -> new` joins the mutation lines; the list table is unchanged.
- **0.3.5 (2026-08-27, TCK-0031):**
- **0.3.5 (2026-08-27, TCK-0031):** §7: the external theme/link staleness limitation (0.3.4) closed — the SSE watcher's reconcile now fingerprints the theme registry and the link tables, so external CLI theme/link writes announce like every other cross-process write. Wording updated in place.
- **0.3.4 (2026-08-26, GATE-3):** §7: known v1 limitation recorded — external CLI theme/link writes emit no SSE event and the fallback poll only runs while paused, so a connected view can stay stale until reload (fix scheduled in M4 hardening). No behavior change.
- **0.3.3 (2026-08-25, TCK-0013):** §6 tree: `comment add` takes its body on stdin with an optional `--src-text` cross-check (ticket-spec-wins over the `--stdin-text` sketch, GATE-1 adjudication); anchor positions are `L-C` char-based.
- **0.3.2 (2026-08-24, TCK-0006):** §6 tree: `desc append` added (symmetric with `spec append`; both bodies are stdin channels). `--allow-empty` documented for set/append.
- **0.3.1 (2026-08-24, TCK-0005):** §4.1 prose aligned with the byte-exact revision formula: adding a comment changes neither the document hashes nor `revision` (comments live outside the ticket row; anchors pin the document hash). Formula unchanged.
- **0.3 (2026-08-24):** Round-2 answers folded in; question log emptied. Question lifecycle ratified (§4.3: `open → answered → resolved`, free-form answers, agent-side resolution). Mirror interpretation confirmed: comments never appear in mirror files; `questions.md` is a generated read-only view.
- **0.2 (2026-08-24):** Round-1 answers folded in. Rust stack; DB-authoritative with auto-importing mirror; daemon-less CLI; `version` → `release` (target app release); author-blind model; free-form status transitions; last-write-wins v1; directory auto-rename on title change (`git mv` in repos); `ticket.md` rename with comments kept out of the mirror (pending [Q-034]); SPA web UI with R&D spike for anchored commenting; marketplace & distribution postponed; init refuses the home directory; milestones ratified.
- **0.1 (2026-08-24):** Initial draft from the concept.
