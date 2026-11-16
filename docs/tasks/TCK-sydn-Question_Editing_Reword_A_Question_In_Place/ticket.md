---
id: TCK-sydn
was: TCK-0091

title: 'Question editing — reword a question in place'

status: done
closed: 2026-11-16T17:31:43Z
status_changed: 2026-11-16T17:31:43Z

theme:

release:

created: 2026-09-14T17:42:10Z

blocks: [TCK-1fxx, TCK-6cbv]

related: [TCK-tra2]

parent: TCK-1hys

rank:
---

# Description

Edit an open or answered question in place: replace its whole body (question line, context, options, recommended, default, blocking, multiple) without a new qid. This is primarily the agent's answer to a **clarify flag** (TCK-6cbv): the human asks for more context, the agent edits, the flag clears. Builds on the names TCK-97av fixes (`QuestionBody`); must land after TCK-97av and before TCK-6cbv.

## Decision 2026-11-14 (Questions v2, TCK-1hys)
Question editing is primarily the agent's response to a **clarify flag** (TCK-6cbv): the human asks for more context with an optional note, the agent edits the question in place, the edit clears the flag. Re-check this ticket's spec and open questions against that before implementing.

## Answered questions on this ticket — precedence
The newest answer wins where answers conflict. **q-5eq4p1a** (2026-11-16): editing is allowed on `open` and `answered`; if the options change, the approvals are cleared and the question goes back to open, the answer text is kept; `resolved` stays refused. It supersedes q-c4n3qcr (2026-11-14, "any state, including resolved") and q-rm12gmv (2026-09-14). **q-3gpz5rt** (2026-11-14): show an `edited <date>` marker; earlier wording stays in `discussion.jsonl` only — supersedes q-dcrd61q (2026-09-14, silent edit). **q-rq5s5ca**: text and suggestions are replaced wholesale, like add — matches the design. q-k2sn27x (wait for the redesign) is done: this spec is the re-spec.

## Problem
Questions have no edit verb (`add`/`list`/`answer`/`approve`/`resolve`/`reopen`, `cli/mod.rs:798-835`). A poorly worded question can only be fixed by `resolve` plus a fresh `add`, which leaves a dead qid in the log and splits the discussion across two ids. Comments already have `edit` (`store/comments.rs:221`). With Questions v2 the fix is the main loop: the human flags "need more context", and the agent must be able to rewrite the context and options of the same question.

## Scope
**In:** `question.edit` event + fold, store path with FTS reindex, the suggestion-row shrink fix, `question edit` CLI verb, `PATCH` API route, SSE kind, `edited` stamp in JSON and markdown, SPEC/goldens/CHANGELOG/SKILL.md.
**Out:** the clarify flag itself and clearing it (TCK-6cbv — this ticket only stamps `edited`; 6cbv's fold rule clears the flag on an edit); the markdown input parser (TCK-vhsa — `edit` reuses it when it lands); an SPA edit affordance (editing is the agent's verb; the human asks via clarify — not built here).

## Design

**Event (`discussion.rs`).** New op `question.edit`, payload = the shared `QuestionBody` of TCK-97av, whole-body replace, canonical key order `text, context?, suggestions, recommended?, default?, blocking?, multiple?` (the `question.add` order without `was`; suggestion items string-or-object exactly as in add). `Op::QuestionEdit { body: QuestionBody }`; the parser reuses 97av's body decoder and range checks. The line is v2 like every new line (TCK-97av, q-h1bes6t: this build writes every event as v2 and reads v1 and v2; there is no per-op version logic). The whole Questions v2 epic ships in one release with `LOG_VERSION` 2, so a v2 reader always knows `question.edit`; an older binary already meets the "written by a newer ticket — upgrade" conflict on any ticket touched after the upgrade. Fallback if this ticket misses the release that ships 97av: the op needs a v3 (`LOG_VERSION` 3), because a v2 reader rejects the unknown op.

**Fold.** On an unknown entity: waits (like every op). On `resolved` at its position: no-op, recorded in `FoldState.stale_edits` (sibling of `stale_resolves`, `discussion.rs:648`) and surfaced as an import note like the stale resolve (`mirror/discussion.rs:240`): `TCK-x q-…: an edit from another clone was ignored — the question was already resolved`. On `open`/`answered`: the body replaces `text`, `context`, `suggestions`, `recommended`, `default`, `blocking`, `multiple`; `edited_at = at`, `edited_by = by`. Approvals are positional, so if the new option list (text and detail) differs from the old one, **or `multiple` changes** (a multiple question's several approvals are illegal on a single-choice one), every approval is cleared and the status recomputed by the reopen rule (`discussion.rs:806`): `open` when no free answer exists, `answered` when one does — the kept answer text still stands as the human's decision, and the status invariant (answered ⇔ an approval or answer text) holds; identical options keep their flags and the status. Editing only the question line, context, recommended, default or blocking never touches approvals. The answer text is never touched. `last_decision` moves to the edit's eid only when approvals were cleared (a resolve written before it is then stale). TCK-6cbv adds: an edit clears the clarify flag.

**Guard (local verb, strict; q-5eq4p1a).** `question edit` is legal on `open` and `answered` questions. `resolved` → Invalid: `question q-… is resolved — reopen it first (question reopen)`. On an answered question whose approvals the edit clears (options or `multiple` changed), the verb succeeds and prints an advisory: `note: q-… approvals cleared — the options changed; the question is open again` ("…; the free answer is kept" when there is one, and then it reads `answered`). The local verb and the fold apply the same rule, so a concurrent clone gets the same result. An edit whose body equals the current one → Invalid `question q-… unchanged`, nothing written. Soft-deleted ticket → the usual `deleted_mutation_error`.

**Input.** `ticket task <ID> question edit <qid>` reads stdin in the **same formats as `question add`**, restricted to exactly one question: today one JSONL object with the add keys (`question` required, `context`, `suggestions[{text, detail?, recommended?}]`, `default`, `blocking`; `deny_unknown_fields`); once TCK-vhsa lands, markdown with exactly one `#` (its parser, its leading-`{` detection, its missing-context warnings). Zero or several questions → exit 1 `question edit takes exactly one question (got N)`. Parsing and validation reuse `questions::parse_batch` and 97av's normalization unchanged, so add and edit can never drift. Omitted optional keys mean "none" (whole replace, not a patch) — the agent re-sends the full question, which is what it pipes anyway.

**Core and store.** `questions::edit_with(resolved, id, qid, stdin)` — the shape of `answer_with` (`questions.rs:233`): parse first, mirror lock, `stamp_actor`, `import_pass`, `store.edit_question(id, qid, &body)`, `file_side`, emit `events::Change::question("edited", …)`, `mutation_output`. `Store::edit_question` (`store/questions.rs`, modelled on `answer_question` `:350`): `BEGIN IMMEDIATE`, ticket/deleted check, `backfill_ticket_tx`, `resolve_id_tx`, guard, floor = `monotonic_after(latest_question_date)` (extend `latest_question_date` `:496` with `edited_at`), `append_local_tx(Op::QuestionEdit)`, `bump_modified_at`. Invariance holds: ticket `modified_at` only, only `questions.md` + `discussion.jsonl` written.
- **Cache apply (`store/discussion.rs:505-628`)**: compare and UPDATE the 97av body columns plus `edited_at`, `edited_by`; the suggestion upsert gains `DELETE FROM suggestions WHERE question = ?1 AND idx >= ?2` (today it never deletes rows past a shorter list — an edit from 3 options to 2 would keep a ghost row). `reindex` becomes true when text, context, any option text/detail, or the answer changed, so the FTS row (97av body: question + context + options + answer, `store/fts.rs:162`) is rewritten through the store helper — never raw SQL.
- **Migration 20** (append-only; `STORAGE_SCHEMA_VERSION` 19 → 20): `ALTER TABLE questions ADD COLUMN edited_at TEXT; ALTER TABLE questions ADD COLUMN edited_by TEXT;`. No backfill (no existing edit events). `model::Question` gains both; every question SELECT/mapper in `store/questions.rs` (`:167, :179, :219, :516, :575`).

**JSON view (§4.3).** `"edited": "<date>" | null` always present (like `revised`); `edited_by` only when known (the actor rule).

**Markdown.** `render::question_block` heading gains ` · edited <YYYY-MM-DD HH:MM>` after ` · revised …` and before ` · by …`. Never-edited questions keep their bytes. `question list` and the show counts line are unchanged. History: the log keeps every body; no view lists old wordings.

**API (§7).** `PATCH /api/projects/{code}/tasks/{id}/questions/{qid}` (new route `/tasks/{id}/questions/{qid}` in `server/api.rs:133-151`), body = one question object, the POST add shape (`question_jsonl`, `api.rs:1422`, restricted to one object), response = the CLI's JSON view; errors map like the other question routes. SSE: `{"type":"question","id":"q-…","ticket":"…","kind":"edited"}`.

**CLI tree.** `QuestionCommand::Edit { qid }`, help `Edit an unresolved question in place (whole question from stdin, the add format; changed options clear approvals)`; the `task` long help lists (`cli/mod.rs:112, :520`) gain `edit`. SPEC §6 line: `ticket task <ID> question edit <qid>   # one question on stdin (the add format); open or answered`.

## Contract impact
SPEC §4.3 (edit verb, guard: open + answered, approvals cleared on changed options, `edited`), §5.2.1 (`question.edit {text, context?, suggestions, recommended?, default?, blocking?, multiple?}`, fold rule, stale edits), §6 (tree line), §7 (route). Goldens: `help-tree.txt` and the cli_tree contract re-pinned; new `question-edited.md`; existing goldens byte-identical; `MD_FMT_VERSION` +1 (11 → 12 if 97av took 11). `STORAGE_SCHEMA_VERSION` 20. SKILL.md: the verb plus one line "answer a clarify request with `question edit`". CHANGELOG.

## Acceptance criteria
- `question edit` on an open or answered question replaces the body; `--json`, `question list`, `/api/…/questions`, `questions.md` and a second clone replaying `discussion.jsonl` show the new body and `edited`.
- 3 options edited to 2 leaves exactly 2 suggestion rows; `search --scope questions` finds new words and no longer finds removed ones.
- Edit of an answered question with an approval: unchanged options keep the approval and `answered`; changed options (or a `multiple` flip) clear it — the status is `open`, or `answered` if a free answer exists (its text unchanged) — and print the advisory.
- Edit on resolved, an unchanged body, 0 or 2 questions on stdin, or an invalid body exit 1 and write nothing.
- Concurrent clones: edit vs approve (option text changed) → approvals cleared, deterministic in both orders of import; edit vs resolve → the edit is a stale no-op with an import note.
- A v1-only reader (old binary) gets the upgrade conflict on an edited ticket's log.

## Test plan
`discussion.rs` units: codec round-trip + eid stability of `question.edit`, the line is v2, fold: replace, approvals kept/cleared (options changed, `multiple` flipped, context-only edit keeps them; status with and without a free answer), stale on resolved, unknown entity waits. Store: migration-prefix test v20, suggestion shrink, FTS rebuild ≡ incremental. CLI (`tests/engine/commands/questions.rs`, `tests/cli`): guard errors, JSON shape, golden. Sync (`tests/engine/sync/discussion.rs`): edit travels; concurrent edit/approve and edit/resolve. Server: `parity.rs` (CLI vs PATCH), `sse` one `edited` frame per edit, `api/discussion.rs` errors.

## Gates
`just check` (goldens, cli_tree, SPA gates), `cargo test --features embeddings`, `scripts/e2e-loop.sh` (the log travels). No SPA change → Playwright not required. SPEC + CHANGELOG in the commit `feat(TCK-sydn): …`.

## Risks / open points
- Guard: settled by q-5eq4p1a (open + answered). The human accepted that an agent edit may undo their approval; the advisory, the `edited` marker and the SSE `edited` event make it visible (TCK-7v8m shows it).
- "Goes back to open (answer text kept)" is implemented through the status invariant: with a free answer the question reads `answered`. If the human wants `open` even then, that is a status-model change (open with an answer), not in scope.
- If TCK-vhsa lands later, `edit` accepts only JSONL until then; vhsa must wire its parser into both `add` and `edit`.
- Ordering: needs TCK-97av (`QuestionBody`, migration 19) first.
