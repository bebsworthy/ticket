---
id: TCK-y72z

title: Answered questions hide the answer and show the asked date

status: done
closed: 2026-11-16T21:30:22Z
status_changed: 2026-11-16T21:30:22Z

theme: web-ui

release:

created: 2026-11-16T20:06:49Z

blocks: [TCK-3q0b, TCK-paa6]

related: []

parent:

rank:
---

# Description

## From the report

**Bug, seen 2026-11-16** on `/BRL/q` → Answered tab, question q-p57x828 (BRL-zj53).

- **The answer is never shown.** The card lists the three options, but the answer (`answer.text` = "User (2026-11-13): Only the owner's own phone for now.") appears nowhere, and no option is marked approved (all `approved: false`).
- **The wrong date.** The card reads "answered 2026-10-23". That is the question's asked date; `answer.date` is 2026-11-13.

Original fix notes: an answered card shows the outcome under the question (the approved option(s), or the free-text answer quoted, plus a note if one exists); the date shown is `answer.date`; the age column for answered questions counts from the answer; the same applies to the full page and the ticket's Questions tab. TCK-3q0b redesigns this tab as "Waiting on agent"; this fix lands first and 3q0b keeps the behaviour.

## Problem (verified 2026-11-16)
- **Inbox, collapsed answered card** (`spa/src/routes/Questions.svelte`):
  - The header prints the status word next to the ASKED age: `<span class="status">{row.status}</span>` then `ageOf(row.date)` (`:458-459`). That is the "answered 2026-10-23" the report saw; `ageOf` falls back to the date after 7 days (`lib/questions.ts:143-154`).
  - The answer renders only inside the expanded body (`:516-531`). The collapsed card (`:474-504`) shows the options and never the answer.
- **Approvals carry no date at all.** The fold sets `answer_date` only on `question.answer` (`crates/ticket/src/discussion.rs:1149`); `question.approve` sets `answered_by` and the status but no date (`:1156-1184`). `question_json` (`crates/ticket/src/questions/mod.rs:1264-1320`) emits `answer: {date,text}` only for a free answer. So an approve-only question (the main v3 path: TCK-3q0b's option cards) has no "answered" date to show, and "waiting N days" (3q0b) cannot be computed. The fix needs one derived field.
- **The ticket's Questions tab** (`spa/src/routes/Detail.svelte:1538-1548`): the collapsed answered toggle reads `q-… · ANSWERED (<answer age>)` and shows the date only for a free answer; the outcome is again visible only when expanded (`:1586-1603`).
- **The question page** (`spa/src/routes/QuestionPage.svelte:384-399, 425-430`) already shows the answer block, but its meta line has no answered date for an approval.

## Scope
**In:**
- the derived API field `decided` on every question JSON view;
- one shared outcome line (component plus pure helpers) on the inbox answered card (collapsed and expanded), the ticket Questions tab's answered card, and the question page;
- the answered row's age counting from `decided`.

**Out:**
- the "Waiting on agent" redesign (TCK-t8a2);
- the decision panel (TCK-paa6);
- any change to the event log, storage schema or markdown.

## Design
**API: `decided` (string | null), derived on read, no migration.**
- Definition: when the status is `answered` or `resolved`, it is the `at` of the question's latest decision event (`question.answer`, `question.approve`, `question.unapprove`, `question.unanswer`); `null` while `open`.
  - It reads as "the decision as it stands was last changed then".
  - A reopen is not a decision event. If the question lands `open`, `decided` is null; otherwise it is the latest decision event's `at`. An edit that clears approvals works the same way: null when open, the latest decision event's `at` when a free answer keeps it answered.
- `crates/ticket/src/store/questions.rs`: one shared SQL fragment `DECIDED_AT_SQL`, a correlated subquery in the existing `was` pattern:
  - `CASE WHEN <q>.status = 'open' THEN NULL ELSE (SELECT MAX(e.at) FROM discussion_events e WHERE e.ticket = <q>.ticket AND e.entity = <q>.id AND e.op IN ('question.answer','question.approve','question.unapprove','question.unanswer')) END AS decided_at`
  - It covers `entity` (`idx_discussion_events_entity`, `store/schema.rs:322`) and goes into all four question SELECTs: `:316`, `:329`, `:370` (alias `q`) and `require_question` `:865`.
  - All SQL stays in `store/` (AGENTS.md).
- `model/mod.rs:397 Question` gains `decided_at: Option<String>`, and `map_question` (`store/questions.rs:925`) reads it. Every `Question { … }` literal gains the field: the fold projection in `store/discussion.rs`, `tests/contract/render_golden.rs:366,418,813,987`, and others found by grep.
- `question_json` (`questions/mod.rs:1264`) emits `"decided": view.question.decided_at` beside `answer`, always present (null when open). Inbox rows inherit it (`inbox_row_json :1330`).
- Markdown output is unchanged: no golden moves and no `MD_FMT_VERSION` bump. The CLI `--json` views gain the key; this is additive.
- Cost: one indexed subquery per row on the list paths. Run the perf leg (it is a hot path).

**SPA types** (`spa/src/api/types.ts:229-261`): `QuestionView` gains `decided?: string | null` and the actors the server already sends but the type lacks: `answered_by?`, `resolved_by?`, `revised_by?` (`questions/mod.rs:1308-1313`).

**Pure helpers** (`spa/src/lib/questions.ts`), unit-tested:
- `decisionDate(view): string | null` returns `view.decided ?? view.answer?.date ?? null`. The fallback covers an older server.
- `outcomeOf(view): { approved: Array<{ n: number; text: string }>; answer: string | null; kind: "options" | "free" | "both" | "none" }`. It gives the approved options (1-based, in order) and the free answer text. With both, the answer reads as a note on the choice.

**`components/QuestionOutcome.svelte`** (props `view`, `assetUrls?`, `compact?`; `data-testid="q-outcome"`):
- One block under the question:
  - approved options: "✓ Option 2 · <text inline md>", with several joined;
  - or the free answer quoted: `“…”` plus `free-text answer`;
  - with both, the options plus "note: <answer>".
- Then a meta line: `answered <ageAgo(decisionDate)>` (tooltip `absoluteStamp`) and `· by <answered_by>` when known. A resolved view says `resolved` instead of `answered`.
- `kind: "none"` (answered with nothing, which should be impossible) renders nothing.

**Call sites:**
- Inbox (`Questions.svelte`):
  - The collapsed card renders `<QuestionOutcome>` for `status === "answered"` right after the question link (`:476-487`).
  - The header age (`:459`) shows `ageOf(decisionDate(row) ?? row.date)` with the tooltip on the same stamp, and the status word reads `answered` beside it. An open row keeps the asked age.
  - The expanded answered body (`:516-531`) keeps its Clear and Resolve controls. Its `Answer (<age>)` quote now uses `decisionDate`.
- Ticket Questions tab (`Detail.svelte`):
  - The collapsed toggle (`:1538-1548`) keeps its text but takes the age from `decisionDate(view)`, so approvals get a date too.
  - A collapsed answered or resolved card shows `<QuestionOutcome compact>` under its header without expanding.
- Question page (`QuestionPage.svelte:384-399`): the meta line gains `· answered <age>` from `decisionDate` when answered or resolved. The existing answer block (`:425-430`) is replaced by `<QuestionOutcome>`.

## Contract impact
- SPEC §4.3 JSON block (`docs/SPEC.md` around line 172) gains `"decided": null, // TCK-y72z: when the standing decision was last changed (answered/resolved), else null`. One sentence goes after the Actors paragraph: "`decided` is derived on read from the latest answer/approve/unapprove/unanswer event; no event or column records it."
- SPEC §7 *Questions inbox* bullet: an answered card shows its outcome (approved options or the quoted free answer, a note when both) and `answered <age>` from `decided`. The same line goes on the ticket's Questions tab and the question page.
- Bump the SPEC version to the next free patch (0.9.27 if TCK-payc's 0.9.26 has landed) and add a CHANGELOG line in the same commit.
- No storage-schema, event-format, `MD_FMT_VERSION`, golden or CLI-tree change.

## Acceptance criteria
1. Every question JSON view (`GET …/questions`, `GET …/tasks/{id}/questions`, a mutation response, `question list --json`) carries `decided`:
   - null on an open question;
   - the approve's `at` after an approve-only decision;
   - the later of answer and approve when both;
   - recomputed after unapprove and unanswer;
   - unchanged by a resolve;
   - after a reopen, null when the question lands `open`, otherwise the latest decision event's `at`.
2. On `/:code/q` → Answered, a collapsed card shows the free answer quoted (q-p57x828's case) or the approved option titles, plus `answered <age>` counted from `decided`, never from the ask.
3. The ticket's Questions tab shows the same outcome on a collapsed answered card, with a date for approvals.
4. The question page's meta shows `answered <age>`, and its outcome block matches.
5. Nothing changes for open questions.

## Test plan
- **Rust:**
  - Engine (`tests/engine/…` questions area): `decided` across add (null), approve, answer, approve then answer, unapprove (one of two, all), unanswer, resolve and reopen.
  - Legacy v1 backfilled events still yield a date, from the synthesized answer event.
  - `tests/server/api/discussion.rs::questions_inbox_project_wide_join` (`:117`) asserts the key on inbox rows. A ticket-scoped list and a mutation response carry it.
  - `tests/server/parity.rs` (CLI vs API) stays green with the new key.
- **vitest:**
  - `tests/questions.test.ts`: `decisionDate` and `outcomeOf` (options, free, both, none, an older server without `decided`).
  - The inbox: a free-text-answered and an approved-option row each render `q-outcome` and `answered <age>` from `decided`, and not from `date`.
  - The detail tab's collapsed answered card shows the outcome.
  - `tests/questionPage.test.ts`: the meta date.
- **Playwright** (`spa/e2e/questions.spec.ts`, `useProject` hermetic world): seed one question answered by the CLI with `--text` and one approved with `--suggestion 2`. On `/:code/q` Answered, both cards show their outcome without expanding, plus `answered just now`.

## Gates
- `just check` (SPA gates, tests, clippy, fmt, goldens).
- `cargo test --features embeddings`.
- The perf leg (`cargo test --release --test perf perf_ -- --ignored --test-threads=1`), because the list SELECTs change.
- `just e2e`.
- One commit `fix(TCK-y72z): answered questions show their answer and its date`, with the SPEC and CHANGELOG.

## Risks
- The `MAX(at)` over a union-merged log is the latest decision in log order, which is the fold's own order (`(at, n, eid)`). No drift is possible, because both read the same event set.
- `Question` literals in tests must all gain the field; the compiler finds them.
- TCK-3q0b's children build on `decided`, `outcomeOf` and `QuestionOutcome`. Keep those names.
