---
id: TCK-97av

title: 'Rich question model — context, option detail, recommended, default, blocking'

status: done
closed: 2026-11-16T15:05:51Z
status_changed: 2026-11-16T15:05:51Z

theme: comments-questions

release:

created: 2026-11-14T18:43:50Z

blocks: [TCK-6cbv, TCK-7v8m, TCK-sydn, TCK-vhsa]

related: []

parent: TCK-1hys

rank:
---

# Description

Extend the stored question (SPEC §4.3) with what a human needs to decide alone: **context** (markdown), per-option **detail** (free markdown), a **recommended** option (at most one), a **default** option (what the agent does if nobody answers), a **blocking** flag, and a **multiple** flag (the human may approve several options — q-mrbd2rx). This is the data foundation of Questions v2 (TCK-1hys, whose "Decisions (2026-11-14)" are settled: an option is a title + free markdown, no pros/cons structure). Input format (TCK-vhsa), UI (TCK-7v8m), editing (TCK-sydn) and clarify (TCK-6cbv) build on the names fixed here.

## Problem
A question is one string plus `{text}` one-liners (`questions.rs:378-389`, `discussion.rs:84-88`). There is nowhere to put why it is asked, what each option means, or what happens if it goes unanswered.

## Scope
**In:** event fields, fold, SQLite cache, JSONL input keys, JSON view, markdown renders (question block, `questions.md`, `question list`, `task show` counts line), FTS, validation, `LOG_VERSION` 2 and the rollout of the whole-log bump.
**Out:** the markdown heredoc input and missing-context warnings (TCK-vhsa), the SPA (TCK-7v8m — the current SPA ignores the new keys), `question.edit` (TCK-sydn), clarify and approve-replace-vs-add (TCK-6cbv — until it lands `approve` stays additive on every question, so `multiple` is stored and shown but changes no verb), scheduler semantics of `blocking` (q-zhvj5xh: informational only), embeddings (questions are not embedded).

## Design

**Names (frozen by this ticket).** The option title stays **`text`** everywhere it exists today (JSONL input, JSON view, event); "title" is only the prose name of the `##` line in TCK-vhsa. The question text stays `question` in JSONL/JSON and `text` in the event. No renames: `--json` and JSONL are agent-facing, and renaming would need aliases for no gain.

| concept | JSONL input | JSON view (§4.3) | `question.add` event | SQLite (schema 19) |
|---|---|---|---|---|
| context | `context` (string) | `context`: string \| null | `context` (omitted when none) | `questions.context TEXT` |
| option detail | `suggestions[].detail` | `suggestions[].detail`: string \| null | item object `{"text","detail"}` | `suggestions.detail TEXT` |
| recommended | `suggestions[].recommended: true` | `suggestions[].recommended`: bool | `recommended`: 1-based int (omitted when none) | `questions.recommended_option INTEGER` |
| default | `default`: 1-based int | `default`: 1-based int \| null | `default`: 1-based int (omitted) | `questions.default_option INTEGER` |
| blocking | `blocking`: bool | `blocking`: bool | `blocking`: `true` (omitted when false) | `questions.blocking INTEGER NOT NULL DEFAULT 0` |
| multiple choice | `multiple`: bool | `multiple`: bool | `multiple`: `true` (omitted when false) | `questions.multiple INTEGER NOT NULL DEFAULT 0` |

All new JSON view keys are always present (null/false on old questions), unlike the actor keys, so the SPA needs no presence checks. Indexes are 1-based like `approve --suggestion N`. Recommended is a question-level index in the event and the database (at most one is structural); the view derives the per-option bool.

**Event (`discussion.rs`).** `question.add` canonical key order: `text, context?, suggestions, recommended?, default?, blocking?, multiple?, was?`. A `suggestions` item is a plain string when it has no detail, else `{"text":…,"detail":…}` (that key order; an object without `detail` is rejected, so the canonical form is unique). Refactor the payload into a shared `QuestionBody { text, context: Option<String>, suggestions: Vec<OptionBody { text, detail: Option<String> }>, recommended: Option<i64>, default: Option<i64>, blocking: bool, multiple: bool }`; `Op::QuestionAdd { body, was }`. TCK-sydn's `question.edit` carries the same `QuestionBody` (whole-body replace) and TCK-6cbv's clarify event is a separate op; nothing here is add-only by design. The fold copies the body into `FoldQuestion` (new fields `context`, `recommended`, `default`, `blocking`, `multiple`; `suggestions` becomes `Vec<FoldSuggestion { text, detail, approved }>`). The backfill (`question_drafts`, `discussion.rs:960`) writes an empty body extension. `multiple` is only a stored fact here: the approve fold stays as today (additive, `discussion.rs:775-787`); TCK-6cbv makes approve replace on single-choice questions.

**Rollout: the whole log moves to v2 (q-h1bes6t, decided 2026-11-16).** The parser rejects unknown keys (`discussion.rs:546-550`) and any `v` above `LOG_VERSION` (`:409-417`), and `v` is part of the eid preimage — today hard-coded: `canonical` formats `"v":{LOG_VERSION}` (`:198`) and `compute_eid` hashes `canonical("")` (`:209-211`). Rules:
- `LOG_VERSION` becomes **2**. This build **writes every new line as v2** — comments, question events and every later op alike, rich or not — and **reads v1 and v2**.
- **Existing v1 lines are never rewritten.** `Event` gains `v: u64`; `canonical` writes `self.v`, not the constant. `parse_line` keeps the file's `v` on the event and verifies the eid over it (`:571`); `Event::new` (`:178`) stamps `LOG_VERSION`. Without this, bumping the constant would change every old line's eid preimage and fail verification of every existing log. All re-serialization goes through `Event::line()` — the noncanonical rewrite and append in `mirror/discussion.rs:363,384`, `render_log`, and the cached `line` column (`store/discussion.rs:211`) — so v1 events re-render byte-identical with their original eids.
- **Backfill stays v1.** `seal` (`:1107`) builds events with an explicit `v: 1` (e.g. `Event::with_version(1, …)`): the module contract is that "a backfill re-run reproduces" the eids (`:11`), so a legacy ticket backfilled by an old clone and by this build must give the same lines, or the union would hold two `question.add` for one id. Backfill payloads never use the new keys.
- **Parser:** accepts `1 ≤ v ≤ LOG_VERSION`; `v` 0 → `unknown event format v0`; `v` > 2 keeps the `written by a newer ticket (event format vN; this build reads v2) — upgrade ticket` error. There is **no per-version key check** and no `Event::version()`: v1 and v2 share one key set and one op set. A v1 line carrying a new key or op is accepted (no binary writes one; its eid verifies only if it was computed over exactly that line). The other strictness rules are unchanged.
- **Effect:** an older binary reads a ticket's `discussion.jsonl` until that ticket gets its first event from an upgraded binary (any comment or question verb, on any clone); from then on the old binary gets the upgrade conflict on that ticket. Relaxing the parser instead does not help: binaries already shipped stay strict. Ops added by TCK-sydn and TCK-6cbv are v2 too (same release); if the epic splits across releases, later ops become v3 (`LOG_VERSION` 3).
- **CHANGELOG upgrade note:** after upgrading, any ticket that gets a new comment or question event becomes unreadable to older `ticket` binaries (conflict "written by a newer ticket — upgrade ticket"); upgrade every clone, agent and CI image together; never `--keep-db` that conflict on an old binary (it archives the newer events and that clone loses them).

**Input (`questions.rs:378-430`).** `QuestionInput` gains `context: Option<String>`, `default: Option<i64>`, `blocking: bool`, `multiple: bool` (both default false); `SuggestionInput` gains `detail: Option<String>`, `recommended: bool`. `deny_unknown_fields` stays. `NewQuestion` carries a `QuestionBody`. Normalization: context/detail have leading blank lines and trailing whitespace stripped; empty after that = none. Validation (`line N: …`, before any write): at most one `recommended` (`at most one suggestion may be recommended (2 are)`); `default` within `1..=len` (`default 3 is out of range — the question has 2 suggestions`; with no suggestions, `default needs suggestions`); `multiple` needs at least two suggestions (`multiple needs at least 2 suggestions (1 given)`). `recommended` and `default` stay single indexes on a multiple question. The event parser enforces the same ranges on the line (a violation is a malformed line, i.e. a conflict). The API (`server/api.rs:1422`) reuses the parser unchanged.

**Store.** Migration 19 (append-only; `STORAGE_SCHEMA_VERSION` 18 → 19):
```sql
ALTER TABLE questions ADD COLUMN context TEXT;
ALTER TABLE questions ADD COLUMN recommended_option INTEGER;
ALTER TABLE questions ADD COLUMN default_option INTEGER;
ALTER TABLE questions ADD COLUMN blocking INTEGER NOT NULL DEFAULT 0;
ALTER TABLE questions ADD COLUMN multiple INTEGER NOT NULL DEFAULT 0;
ALTER TABLE suggestions ADD COLUMN detail TEXT;
```
No backfill: no existing event carries the new keys, so NULL/0 is its fold. `default` is a SQL keyword, hence `_option`. Touch points: `apply_question` compare/UPDATE/INSERT and the suggestion upsert (`store/discussion.rs:505-628`), every question SELECT and row mapper in `store/questions.rs` (`:167, :179, :219, :516, :534, :556, :574-620`), `model::Question` (`context`, `recommended_option`, `default_option`, `blocking`, `multiple`) and `model::Suggestion` (`detail`). Note for TCK-sydn: the suggestion upsert never deletes rows beyond a shorter list.

**FTS (`store/fts.rs:162-180`).** The single `question` row body becomes the question, then the context, then each option's text and detail, then the answer, joined by blank lines. Searchable through `--scope questions`; no new source. Existing databases pick up old option texts on the ticket's next reindex or `ticket sync --reindex` (CHANGELOG note). The frozen `v2` backfill path is untouched.

**Markdown.** Everything is additive; a question with none of the new fields renders byte-identically.
- `render::question_block` (`render/mod.rs:585`): the heading gains ` · blocking` and then ` · multiple choice` right after the status (`## q-… · open · blocking · multiple choice · revised … · by …`). The context follows the question text after a blank line, verbatim. Option lines gain ` *(recommended)*`, ` *(default if unanswered)*` or ` *(recommended · default if unanswered)*`. An option with detail is followed by a blank line and the detail indented two spaces (list continuation; blank lines stay empty), and when any option has detail the items are separated by blank lines. `questions.md` and `brief` inherit it.
- `question list` table: the Question cell gets a `**blocking** · ` prefix before the truncated text, and the Suggestions cell gets ` · multiple` and ` · default N` (that order). TCK-6cbv adds its marker in the same prefix slot.
- `task show` counts line: a blocking id reads `q-… blocking` inside the existing parenthesis (`render/mod.rs:251-262`).

## Contract impact
SPEC §4.3 (example JSON, fields, validation), §5.2.1 (`v` 2: every new line v2, v1 still read, each event keeps its own `v`, backfill v1; the `question.add` payload; the line at SPEC:352 shows `"v":2`), §6 (the JSONL shape example at line 622), changelog. `MD_FMT_VERSION` 10 → 11 with new goldens `question-block-rich.md`, `questions-md-rich.md`, `question-list-rich.md` and `show-blocking.md`; every existing golden stays byte-identical. Help text unchanged (cli_tree untouched). `STORAGE_SCHEMA_VERSION` 19. SKILL.md: one line naming the JSONL keys (the full writing guide is TCK-1fxx). CHANGELOG with the upgrade note.

## Acceptance criteria
- A JSONL add with every new key round-trips: `--json` view, `question list --json`, `/api/…/questions`, and the `discussion.jsonl` line (v2) replayed into a fresh clone give the same view.
- Every new line is v2, including `comment.add` and a plain `question.add` (whose payload is otherwise byte-identical to today's apart from `v`). A plain question renders byte-identically; all existing goldens are unchanged.
- An existing log of v1 lines parses, verifies and folds unchanged; after this build appends a v2 line (and after a noncanonical rewrite), every v1 line in the file is byte-identical to before and keeps its eid. Backfilling the same legacy `questions.md` gives the same v1 lines and eids as the previous release.
- Two recommended options, an out-of-range `default`, `default` without suggestions, or `multiple` with fewer than two suggestions exit 1 with `line N: …` and write nothing.
- A v1 binary's parse of a v2 line gives the "newer ticket — upgrade" error. With this build, `v` 0 or 3, or an object item without `detail`, are rejected.
- `ticket search --scope questions <word from context or detail>` finds the ticket.

## Test plan
`discussion.rs` units: codec round-trip and eid stability for v1 and v2 (a v1 line parsed and re-rendered with `LOG_VERSION` 2 is byte-identical), `Event::new` stamps 2, backfill stamps 1 and reproduces a pinned v1 eid, the rejections above, fold of the new fields; update `strict_parse_rejects_…` (`:1184`) to use `v` 3. Extend `parse_batch` fuzz props (`questions.rs` `fuzz_props`) with the new keys. Store: a migration-prefix test for v19, cache upsert. CLI (`tests/cli/questions*`): validation errors, JSON shape, renders, new goldens. Sync: a two-clone rich question through `discussion.jsonl` (`tests/engine/sync/discussion.rs`). FTS consistency still holds after rebuild ≡ incremental. API parity for POST with new keys.

## Gates
`just check` (goldens + SPA gates), `cargo test --features embeddings`, `scripts/e2e-loop.sh` (the discussion log travels), Playwright is not needed (no SPA change). SPEC + CHANGELOG in the same commit: `feat(TCK-97av): …`.

## Risks / open points
- Mixed-version teams: see Rollout. The human chose the whole-log bump (q-h1bes6t) knowing that older binaries break on every ticket touched after the upgrade; the CHANGELOG note is the mitigation.
- `blocking` is informational only (q-zhvj5xh): markers and JSON, no scheduler change.
- `multiple` changes no verb until TCK-6cbv; between the two commits approve stays additive on every question (today's behaviour).
- Headings inside context or detail are kept verbatim; only `###`+ is legal there per TCK-vhsa, so they nest under the `##` block heading.
- Until TCK-7v8m ships, the SPA shows only the question text and option titles.
