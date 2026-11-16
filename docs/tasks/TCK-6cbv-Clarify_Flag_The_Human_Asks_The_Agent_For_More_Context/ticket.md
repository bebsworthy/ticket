---
id: TCK-6cbv

title: 'Clarify flag — the human asks the agent for more context'

status: done
closed: 2026-11-16T17:59:49Z
status_changed: 2026-11-16T17:59:49Z

theme: comments-questions

release:

created: 2026-11-14T18:43:50Z

blocks: [TCK-1fxx, TCK-7v8m]

related: []

parent: TCK-1hys

rank:
---

# Description

Two human-side controls on an unresolved question: a **clarify flag** ("need more context", optional note) that hands an open question back to the agent, and **changing a decision in place** (switch the approved option, withdraw it, clear the free answer) until the agent resolves. Builds on TCK-97av (`QuestionBody` incl. `multiple`, v2 lines) and TCK-sydn (`question.edit`, whose fold this ticket extends).

A "Need more context" action on an open question sets a `clarify` flag with an optional note ("clarify why this and that"). Not a new status: the question stays `open`.
- Surfaced to the agent: `question list` (a marker + the note), `brief`, and `next`/`ready` output hints.
- The agent responds by editing the question in place (TCK-sydn: reword/expand context, options) — the edit clears the flag; history keeps the note and the revision.
- SSE event + inbox marker ("waiting on agent") so the human sees it's pending on the other side.
Contract: new event in `discussion.jsonl`, JSON field `clarify: {note, by, date} | null`, goldens.

## Also: changing an answer before resolve (found 2026-11-14)
On TCK-sydn the user approved one suggestion, then wanted another and couldn't un-approve the first — the correction ended up in a free-text answer and both suggestions stayed approved. Until a question is resolved, the human must be able to change their decision in place: switch the approved option (single-choice questions replace, not add), edit or clear the free answer. The agent sees the latest decision.

## Problem
(1) The only way to ask for more context today is a free answer, which marks the question `answered` — the opposite of what the human means. (2) `approve` is additive: a second approval on another suggestion is legal multi-select and re-approving is refused (`store/questions.rs:269-330`; the fold sets one slot, `discussion.rs:775-787`); nothing un-approves or clears an answer short of resolve + `reopen` (TCK-tra2, which only works on `resolved`, `store/questions.rs:452`). `answer` already overwrites (`:346`) but cannot be emptied (`answer_with` refuses empty text, `questions.rs:244`).

## Scope
**In:** ops `question.clarify` / `question.unclarify` / `question.unapprove` / `question.unanswer` and the `replace` key on `question.approve`; approve semantics per question — replace on single-choice, add on `multiple` (q-mrbd2rx); fold, cache, JSON, markdown surfaces, CLI verbs, API routes, SSE kinds, `next` hints, the minimal SPA actions in today's Q&A panel and inbox. **Out:** the full-page question view and its "Need more context" button (TCK-7v8m wires it to this API); the `multiple` field itself (TCK-97av model, TCK-vhsa front matter); changing `reopen`.

## Design — clarify

**Events (`discussion.rs`; v2 like every new line, TCK-97av).** `question.clarify {note?}` (`note` omitted when none; same normalization as an answer: trailing newline trimmed, whitespace-only = none) and `question.unclarify {}`. Fold: `clarify` on an `open` question sets `clarify = {note, by, at}` (a second clarify replaces it); on `answered`/`resolved` it is a no-op. The flag clears on `unclarify`, on `question.edit` (TCK-sydn's fold), and on any decision (`answer`, `approve`) — the human decided anyway, so nothing waits on the agent. `last_decision` is untouched (clarify is not a decision).

**Guards (local verbs).** `clarify` only on `open` (else Invalid `question q-… is answered — clarify asks before a decision; unapprove/unanswer first`); the same note again → Invalid `already flagged`; a different note replaces. `unclarify` on an unflagged question → Invalid. Anyone may `unclarify` (the agent too, e.g. "the context is already there — see the comment").

**Store.** Migration 21 (`STORAGE_SCHEMA_VERSION` 20 → 21): `questions.clarify_at TEXT, clarify_note TEXT, clarify_by TEXT`. Cache apply compares them. `clarify_note` is **not** indexed (a request, not content). `latest_question_date` includes `clarify_at` (floor for the next edit).

**JSON view (§4.3).** `"clarify": {"note": string|null, "by": string|null, "date": "…"} | null`, always present. The inbox rows (`inbox_row_json`) inherit it.

**Markdown (the prefix slot 97av reserves).**
- `question list` Question cell: `**clarify** · ` after `**blocking** · ` (order: blocking, clarify), and the note, truncated, after the question preview: `… — clarify: <note>`.
- `question_block` heading: ` · clarify` right after ` · blocking`; after the options/answer, `> **Clarify** (<YYYY-MM-DD HH:MM> · by <by>): <note>` (`: <note>` omitted when none; multi-line note quoted line by line like the answer).
- `task show` counts line: `q-… clarify` inside the parenthesis (`q-… blocking clarify` when both).
- `brief`: inherits the block; its footer gains `- clarify requested: edit the question (\`question edit <qid>\`, same format as add) — the edit clears the flag`, only when a flagged question exists.
- `next` (`task/order.rs:281`, also `--claim`/`--stream`): one notes-channel line per flagged open question in the project, before the pick, capped at 5 + `… and N more (ticket questions inbox)`: `clarify requested: TCK-x q-… — edit it (question edit)`; JSON `data.clarify: [{ticket, qid}]`. Rationale: flagged questions block a human, so they are the agent's first job. `plan ready` is stream-level and unchanged.

## Design — changing a decision before resolve

- **Approve: replace on single-choice, add on multiple (q-mrbd2rx, decided 2026-11-16).** The agent marks a question `multiple` (TCK-97av; front matter `multiple: true` in TCK-vhsa).
  - On a **single-choice** question (`multiple` false — the default, and every existing question) `approve N` writes `question.approve {suggestion, replace: true}` (key after `suggestion`). Fold: clear every slot, then set N. Approving another option switches; re-approving the approved one → Invalid `already approved`.
  - On a **multiple** question `approve N` writes `question.approve {suggestion}` — no `replace`, i.e. today's additive op. Fold unchanged: set N. Re-approving an approved option → Invalid `option N is already approved (unapprove N removes it)`.
  - The writer decides from the question's `multiple` at write time and the line records the intent, so the fold never consults `multiple` and the **legacy fold keeps working**: old approve lines carry no `replace` and stay additive, so historical multi-approvals (e.g. q-rm12gmv's two) render as before. A concurrent sydn edit that flips `multiple` clears approvals (TCK-sydn's rule), so a stale additive approve can at worst re-add one option after it.
  - The idempotent message no longer says "multi-select is legal"; it names the question's mode.
- **`question.unapprove {suggestion?}`**: with `suggestion` N, clears that one approval; without it, clears every approval. CLI `question unapprove <qid> [N]`: on a multiple question it removes one pick (`unapprove q-… 2`); on a single-choice question `N` is optional (the one approved). Guards: N out of range → Invalid (`approve`'s message); N given but not approved → Invalid `option N is not approved`; nothing approved → Invalid `nothing to unapprove`. **`question.unanswer {}`**: clears answer text and date. After either, the status is recomputed (`answered` if an approval or answer text remains, else `open`); `last_decision` moves to the event (a resolve that missed it is stale). Local guards: on `resolved` → Invalid pointing at `reopen` (the TCK-tra2 rule stays the one way out of resolved); nothing to clear → Invalid. Fold on a resolved question at its position: the concurrent-reversal rule of `answer`/`approve` (`discussion.rs:765`): applied, `revised` stamped.
- `answer` keeps overwriting (unchanged op); `answered_by` follows the latest decision event.
- `reopen` (§4.3 Revision) is unchanged: resolved → answered/open with approvals cleared.

## CLI (frozen tree — cli_tree + help goldens move)
`question clarify <qid> [--note TEXT]` · `question unclarify <qid>` · `question unapprove <qid> [N]` (help `Withdraw approval N, or every approval; the question is open again when nothing remains`) · `question unanswer <qid>`; `approve`'s help becomes `Approve suggestion N (replaces the earlier approval; adds to it on a multiple-choice question; marks the question answered)`. All print the updated block. Long-help lists (`cli/mod.rs:112, :520`) and SPEC §6 lines updated.

## API (§7) + SSE
`POST …/questions/{qid}/clarify {note?}` · `DELETE …/questions/{qid}/clarify` (unclarify) · `DELETE …/questions/{qid}/approve` (unapprove all) · `DELETE …/questions/{qid}/approve/{n}` (unapprove one; new route) · `DELETE …/questions/{qid}/answer` (unanswer) — on the existing routes (`server/api.rs:136-151`), each a thin call into the CLI core; responses = the JSON view; strict bodies (`strict_json`). SSE kinds on `type: "question"`: `clarified`, `unclarified`, `unapproved`, `unanswered` (approve keeps `approved`).

## SPA (minimal; TCK-7v8m builds the full page)
Today's Q&A panel and inbox: a "Need more context" action with an optional note on open questions; a "waiting on agent" marker on flagged rows; on a single-choice question clicking another option switches the approval and an "undo" on the approved one unapproves; on a multiple question each option's button toggles (approve N / unapprove N) and a "multiple choice — pick any" hint shows; the answer box can be cleared. `inboxKeys.ts:14` (digits only pick because "approving is irreversible") keeps its two-step pick; update the comment. Rebuild `spa/dist` (`just spa`).

## Contract impact
SPEC §4.3 (lifecycle, clarify, decision changes, single vs multiple approve, JSON), §5.2.1 (new ops, `replace`, `unapprove.suggestion?`, fold rules), §6, §7; CHANGELOG (approve now replaces on single-choice questions; mark a question `multiple` to keep multi-select). Goldens: `help-tree.txt`, cli_tree, new `question-clarify.md`, `question-list-clarify.md`, `show-clarify.md`, `brief-clarify.md`; `MD_FMT_VERSION` +1. `STORAGE_SCHEMA_VERSION` 21. SKILL.md: check `next` notes / `question list` for clarify and answer with `question edit`. Rollout: every line is v2 (TCK-97av writes all new lines as v2); the new ops and keys must ship in the same release as 97av, else they need v3.

## Acceptance criteria
- clarify → `question list`, show, brief, `next` notes, JSON and inbox show it; `question edit` clears it; `answer`/`approve` clear it; `unclarify` clears it.
- Single-choice: approve 1 then approve 2 → only 2 approved; unapprove → open. Multiple: approve 1 and 3 → both approved; `unapprove q-… 1` → only 3; `unapprove q-…` → open; re-approve 3 → Invalid. A question whose `multiple` is false writes `replace: true`, a multiple one writes no `replace`; answer + unanswer → open; resolve after a change is not stale; a resolve that missed an unapprove from another clone is stale.
- Old logs with two v1 approvals still fold to two approvals.
- Every guard exits 1 and writes nothing.

## Test plan
`discussion.rs` units (codec/eid for each op, `replace`, `unapprove` with and without `suggestion`; fold incl. concurrent orders and a legacy two-approval log); store migration v21; CLI goldens; sync two-clone (clarify travels, edit clears it on the other clone); `parity.rs`, `sse` kinds; Playwright: clarify, switch, undo, multiple toggle.

## Gates
`just check`, `cargo test --features embeddings`, Playwright (SPA touched), `scripts/e2e-loop.sh`. Commit `feat(TCK-6cbv): …`.

## Risks / open points
- Multi-choice: settled by q-mrbd2rx (per-question `multiple`). Existing questions are single-choice, so after the upgrade a second approve on an old question replaces instead of adding (CHANGELOG).
- `next` noise in big projects: the cap of 5.
