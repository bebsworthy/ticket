## Goal

Comments and questions travel between clones. Each ticket's `<ID>-<slug>/discussion.jsonl` is an append-only event log, union-merged by git. It is the source of truth for the discussion, and the `comments` / `questions` / `suggestions` rows become a cache rebuilt by replaying it. `questions.md` stays a generated, never-imported view (Q-034). Comment and question ids become collision-free random ids, and the old ids stay resolvable through aliases. Anchoring keeps working off the document hashes (ADR-0001, `comments::reanchor`).

## Design

**Event line** (one compact JSON object per line, keys in this fixed order, `\n`-terminated, UTF-8, never pretty-printed):

```jsonc
{"v":1,"eid":"9f3a…(16 hex)","at":"2026-11-13T10:00:00Z","n":0,"op":"comment.add","id":"c-7k2m9xq","by":null, …payload}
```

- `v`: the format version. A line with a higher `v` than this build knows makes the file a conflict ("written by a newer ticket"). Unknown keys are also a conflict: the rule is never a silent drop (same as `deny_unknown_fields` in `parse_ticket_md`).
- `eid`: the first 16 hex characters of sha256 over the canonical line with `"eid":""`. The id is content-addressed, so union duplicates collapse, a backfill re-run reproduces the same eids, and a mangled line fails verification (that is a conflict).
- `at` and `n`: the ordering key is `(at, n, eid)`, a hybrid logical clock. The writer sets `at = max(now_utc(), domain rule)`. The domain rules are the existing `monotonic_after` ones, such as an answer date strictly after the question's dates. `n` is `1 + max n` among the log's events that share the same `at`, and 0 when there are none. Every event written after seeing an event E therefore sorts after E: causal order holds without vector clocks. Concurrent events (neither side saw the other) are ordered arbitrarily but deterministically by `eid`.
- `by`: the **TCK-0137 actor slot**. It is optional, `null` or omitted in v1, parsed and stored with the event, and ignored by the fold. TCK-0137 fills it without a format bump; the key name `by` is fixed.
- Ops and their payloads:
  - `comment.add {target, rev, from, to, src, text, was?}`: `rev` = the `target_revision` document hash.
  - `comment.edit {text}`
  - `comment.close {}`, `comment.reopen {}`, `comment.remove {}`
  - `question.add {text, suggestions:[…], was?}`
  - `question.answer {text}`
  - `question.approve {suggestion}`: 1-based, the CLI spelling.
  - `question.resolve {basis}`
  - `question.reopen {}`

  `was` carries the legacy id on backfilled `add` events only.
- A `question add` batch writes N `question.add` lines with one `at` and consecutive `n` values. The batch order is preserved, and the question dates are not pushed into the future.

**Fold** (a pure function, `discussion::fold(events) -> FoldState`; replaying it twice gives the same state):

1. Parse every line, verify each eid, dedupe by eid, then sort by `(at, n, eid)`.
2. Apply each event to its entity. An event on an unknown entity id is kept but has no effect: its add may arrive in a later pull.
3. Comment lifecycle:
   - `add` creates the comment: `created_at = date = at`, status open.
   - `edit` sets `text` and `date = at`.
   - `close` / `reopen` set the status. A same-status toggle is a no-op.
   - `remove` sets `deleted_at = at` and is terminal: later events on a removed comment are no-ops (local ops already refuse them as NotFound).
4. Question lifecycle (SPEC §4.3 and TCK-0106), with two fold-only rules for concurrent writers:
   - `add` creates the question: `date = at`, status open.
   - `answer` sets `answer_date = at` and `answer_text`. `approve` sets the flag. Both set status to answered.
   - **Concurrent reversal rule:** if an `answer` or `approve` lands on a resolved question in fold order, it was legal where it was written (that clone had not seen the resolve). It applies normally, and the question also becomes `answered` with `revised_at = at`. Approvals are not cleared. The result is the TCK-0106 "decision changed after the agent acted" state, so the agent re-resolves.
   - **Stale resolve rule:** a `resolve` event carries `basis` = the eid of the last decision event (`add`/`answer`/`approve`/`reopen`) its writer folded. It applies only if `basis` equals the current last decision eid at its position in the fold. Otherwise it is a no-op: the agent resolved an answer it never saw, so the question stays answered.
   - `resolve` on an open question is a no-op.
   - `reopen` follows the existing `reopen_question` rules: on resolved it clears every approval, sets status to answered if there is answer text and open otherwise, and sets `revised_at = at`. On a non-resolved question it is a no-op.
   - Example, answer on A and resolve on B: whichever order the fold picks, the result is "answered" with A's text, plus `revised` when A's answer sorts later. This is pinned by a test both ways.
5. Local verbs keep their strict CLI errors (resolved refuses answer, and so on). Only the fold is lenient. Property test: for every reachable state, a local op's direct row write equals `fold(log + new event)`.

**Replay into the DB** (`store::discussion::replay_ticket_in_tx`, one `BEGIN IMMEDIATE`):

- Insert unknown eids into `discussion_events`.
- If any eid was new, fold all of the ticket's events and **upsert rows in place**. Never delete and reinsert: the SSE watcher's rowid sweeps and `CommentPrint` fingerprints (`server/events.rs`) must see real deltas, not churn.
- Reindex FTS in the same transaction when any text changed.
- Raise `tickets.modified_at` to the newest imported event `at` when that is later. It is never lowered and never stamped with "now", so it is deterministic across clones. `desc_hash`, `spec_hash` and `revision` are untouched, as before.

**Anchors are cache, never logged:**

- Replay never touches `from_lc`, `to_lc`, `target_revision` or `drifted` of an existing row: the local re-anchoring history is better than the original anchor.
- A newly replayed comment whose `rev` equals the current document hash lands verbatim.
- Otherwise it is re-anchored once against the current document with the event's positions as hints: `reanchor(doc, doc, &[comment])` reads the old position from the new map. The phases are exact match, then fuzzy, then `drifted = 1` with the event's `rev` kept.
- The pass order puts `ticket.md`/`spec.md` imports **before** discussion replay, so comments anchored to a pulled document land exactly.
- Later content writes re-anchor through `reanchor_in_tx` unchanged.

**Mirror file policy** (the log is a grow-only set):

- A file whose event set equals the DB's set is clean, whatever its line order. Its hash is recorded and it is not rewritten: no re-sort churn after a merge.
- File events not in the DB are replayed. DB events missing from the file are appended to the existing bytes (atomic temp + rename) in fold order.
- An absent file is clean when the ticket has no events. With events, it is regenerated: a deletion cannot remove events.
- Unparseable bytes (for example conflict markers when `.gitattributes` is missing) or a bad eid make the file a **conflict**, preserved byte for byte. `--keep-db` archives it to lost+found and rewrites it from the DB. `--keep-file` re-imports it once it has been fixed.
- Discussion drift never makes `ticket.md` conflict, and vice versa.

**IDs:** `c-` / `q-` plus Crockford base32, drawn by TCK-0128's generator. The minimum length is 7 characters, grown by its birthday rule over the project's comment and question counts. Draws that are all digits are rejected, so the new ids can never collide with the legacy `c-%06d` shape. A local collision is checked and redrawn inside the insert transaction. A cross-clone collision (the same id with a different `add` payload) is a conflict on the log, never a silent merge.

## Files & functions to change (verified)

- `store/schema.rs`: one migration at the next free version after TCK-0128. It adds:
  - `discussion_events(eid PK, ticket, at, n, op, line)` with an index on `(ticket, at, n, eid)`
  - `comments.created_at` (backfilled from `date`)
  - alias rows: a new `discussion_aliases(ticket, old, new, PK(ticket, old))` (TCK-0128's `ticket_aliases` has no kind column)

  It also bumps `consts.rs STORAGE_SCHEMA_VERSION`. The post_fn performs the backfill (see below).
- New `store/discussion.rs`: append, list, replay, fold persistence, and alias lookup. New pure `discussion.rs` (crate root, beside `comments.rs`): the line codec, eid, and fold.
- `store/comments.rs`: `add_comment`, `set_comment_status`, `edit_comment`, `remove_comment` append their event in the same transaction; the counter block in `add_comment` is replaced by the id generator; `require_comment` / `comment_row_where` resolve aliases first; `list_comments` and `target_comments_in_tx` sort by `created_at, id` instead of `ORDER BY id`; `format_comment_id` is retired.
- `store/questions.rs`: `add_questions` (the counter range allocation goes), `approve_suggestion`, `answer_question`, `resolve_question` (writes `basis`) and `reopen_question` append events; `require_question` resolves aliases; every `ORDER BY id` / `ORDER BY q.id` becomes `date, id`.
- `store/tickets.rs purge_ticket`: also deletes the ticket's `discussion_events` and alias rows.
- `comments.rs` `*_with` cores (`add_with`, `set_status_with`, `edit_with`, `remove_with`): run `mirror::import_pass` first, so the anchor is validated against a pulled document, and write `discussion.jsonl` after commit. Update the module docs: "comment ops never write mirror files" no longer holds, though the revision invariance still does.
- `questions.rs` cores: append the log write beside `mirror::regenerate_questions`.
- `mirror/mod.rs`: `MIRROR_FILES` gains `discussion.jsonl` (so the `[FileAudit; 3]` arrays in `sync/mod.rs` and `import::static_conflicts` widen); new `regenerate_discussion`; `repair_missing_files` and `regenerate_file_forced` gain an arm; `import_pass` gains the replay step after ticket.md/spec.md.
- `mirror/import.rs`: `decide_drifted_file` gains the `discussion.jsonl` arm, which is never "both sides changed". `force_import_file` gains its keep-file arm.
- `sync/mod.rs`: `run_imports_and_adoptions` adds replay per ticket, and `adopt_dir` replays the adopted directory's log after creating the row.
- `sync/resolve.rs`: `apply_keep_file` / `apply_keep_db` and `conflict_diff` for the log.
- `project/commands.rs`: `init_with` / `init_on_existing_config` ensure `<task_dir>/**/discussion.jsonl merge=union` in `.gitattributes` through TCK-0130's `project::gitattributes::ensure` block (build it as TCK-0130 specifies if this lands first).
- `render/`: goldens that print ids (`show-comments.md`, `questions-md.md`, `question-list-open.md`, `question-revised.md`, `content-summary-comments.txt`) need a deterministic id seam: reuse TCK-0128's test RNG seed.
- SPA: ids are opaque, so there are no format assumptions. `lib/questions.ts` `focus=` deep links with a legacy qid should resolve through the API's alias lookup (the detail payload carries the new id). Add one vitest for it.

## Migration / backfill

Backfill runs in the migration post_fn and is DB-only and atomic:

1. Every existing comment and question gets a content-derived id: base32 of sha256(kind | ticket | legacy id | date | text), with the TCK-0128 length and no all-digit draws. This is deterministic, so re-runs agree, and comments from two clones that both hold `c-000001` get different ids.
2. Write the alias rows. Rewrite the PK, `suggestions.question` and the FTS rows.
3. Synthesize the **minimal event sequence whose fold reproduces each row exactly**:
   - comments: `add` (with current anchors and `was`), then `close`, then `remove`
   - questions: `add`, `answer`, approvals, then `resolve` / `reopen` as `revised_at` and the status require, ordered by `n` within equal timestamps
4. Comment `add.at` is clamped so the legacy number order survives: `at(c_k) = min(date_k, at(c_{k+1}))`.
5. The files appear on the next `ticket sync`, through the grow-only "DB events missing from the file are appended" rule. Commit them per repo. The dogfood steps: `ticket sync`, review, commit.

Property test: `fold(backfill(row)) == row` for every row shape reachable through the TCK-0015 and TCK-0106 verbs.

## Contract changes

- SPEC §4.2, §4.3: the id format, the alias resolution, and "comments live in `discussion.jsonl`". The DB-only line goes.
- SPEC §5.2: the layout gains `discussion.jsonl`. §5.2.1: the importable surface gains the log, plus the fold rules above.
- SPEC §8: init writes the `.gitattributes` line.
- `MD_FMT_VERSION` plus the goldens (new ids). The CLI tree is unchanged: `<cid>`/`<qid>` arguments accept legacy ids.
- CHANGELOG line.

## Test plan

- `discussion.rs` units: codec round-trip; eid verification; unknown key, `v` > 1 and a missing trailing newline are conflicts; sort, dedupe, interleaved union output; concurrent cases (answer∥resolve both orders, approve∥reopen, close∥reopen, remove∥edit, a stale `basis`); the backfill property; local op ≡ fold.
- `tests/discussion_sync.rs` (two hermetic clones over one bare git repo, with `.gitattributes`): A adds a comment while B answers a question, both pull → union merge, zero conflicts, identical folds; the re-anchor-on-replay hint path against a pulled description edit; a deleted log is regenerated; conflict markers without `.gitattributes` → conflict → `--keep-db` round-trip.
- Extend `comments_store.rs`, `questions_store.rs`, `reanchor.rs`, `sse.rs` (a replay emits created/flip events, with no churn on idempotent replay), `kill_points.rs` (DB commit vs log write), and `e2e_loop.rs`.
- Perf: a clean `sync` on the 10k fixture must stay under 2 s. Use one batched `discussion_events` read per pass, not per ticket (the TCK-0086 lesson).

## Step order

(1) pure codec + fold with property tests → (2) schema, store module, event append inside the existing ops (DB only) → (3) id generator + aliases (after TCK-0128) → (4) backfill post_fn → (5) mirror write, classification, replay, import ordering → (6) sync/resolve/adoption → (7) `.gitattributes` in init → (8) SSE + SPA alias check → (9) SPEC, CHANGELOG, goldens, `MD_FMT_VERSION`.

## Risks

- Hybrid-clock skew: a clone with a fast clock pushes every later `at` forward. This is acceptable, because order stays causal, but the displayed dates can lead real time. Do not cap `at`.
- A branch checkout that lacks a log gets it regenerated by the grow-only rule, which dirties the old branch. TCK-0134's checkout guard must suppress this, as it does for stale imports.
- Union merge needs the committed `.gitattributes`. Clones made before it existed produce markers, which become a conflict that `--keep-db` heals.
- Every comment op now writes a file, so the git noise grows. This is intended.

## Resolved questions (2026-11-13)

Decided by the owner; where the text above says otherwise, these win.

- **Stale resolve:** reported as a note line in the `ticket sync` report (and `data.notes` in `--json`); the exit code is unchanged.
