---
id: TCK-paa6

title: 'Decision panel — option cards, keys, note/answer/clarify, decided states and undo'

status: done
closed: 2026-11-16T22:07:05Z
status_changed: 2026-11-16T22:07:05Z

theme: web-ui

release:

created: 2026-11-16T20:52:19Z

blocks: [TCK-srfk, TCK-t8a2]

related: []

parent: TCK-3q0b

rank:
---

# Description

## Problem
The v2 decision layout (`spa/src/components/QuestionDecision.svelte`, 368 lines) is the part of the questions UI that TCK-3q0b's review rejected (problems 2 and 3):
- Options are sections, each with its own `✓ Approve option N` button that commits in one click (`:152-163`). The question has no selection, no Decide step and no undo.
- The free-answer textarea is always open (`:195-202`), so three answer paths look equally important.
- A legacy "(recommended)" suffix in the option text never shows as the badge, and a one-paragraph question renders as a heading.
- Ticket ids in the text are not links.

This ticket builds the agreed **decision panel** (mockup `docs/tasks/TCK-3q0b-*/assets/decision-queue-mockup.html`, sections 1-5 and 8; the epic's Design § "Decision panel" through "After Decide") as one component. It replaces `QuestionDecision` in its three current hosts, which keep their layout. TCK-t8a2 (inbox and full page) and TCK-srfk (ticket page and drawer) then build their surfaces on it.

## Scope
**In:**
- `components/DecisionPanel.svelte` and its pure modules `lib/decisionModel.ts`, `lib/decisionKeys.ts`, `lib/questionLegacy.ts`, `lib/questionSeen.ts`, `lib/undo.svelte.ts`;
- `components/UndoToast.svelte`;
- the opt-in ticket-id linkify in `MarkdownView`;
- swapping the panel into the inbox's expanded card, `QuestionPage` and the ticket Questions tab with today's wiring, then deleting `QuestionDecision.svelte`, `lib/questionKeys.ts` and the `isApprovable`/`isUndoable` helpers once they are unused;
- the small fixes on those surfaces: one status vocabulary, and named links.

**Out:**
- The triage list, split view, tabs, auto-advance and empty state (TCK-t8a2).
- The ticket banner and side column, and the peek drawer (TCK-srfk). The panel only exposes `onopenticket`.
- Agent attribution (TCK-rcvp). "asked by" shows `asked_by` as recorded.
- Any server change. Every write the panel needs already exists (below).

## Design
### Inputs the panel relies on (all verified in the code)
- Question JSON (`crates/ticket/src/questions/mod.rs:1264-1320`, SPA type `api/types.ts:229-261`):
  - `context`, `suggestions[].{text,detail,recommended,approved}`, `default` (1-based), `blocking`, `multiple`, `answer {date,text}|null`, `revised`, `edited`, `clarify {note,by,date}|null`;
  - the actors `asked_by`, `answered_by`, `resolved_by`, `revised_by` and `edited_by`, each present only when known.
  - TCK-y72z adds `decided`, plus the TS fields `answered_by`/`resolved_by`/`revised_by`, `decisionDate()`, `outcomeOf()` and `QuestionOutcome`.
- Writes (`spa/src/api/questions.ts`):
  - `questionApprove` (POST `…/approve {suggestion}`: replaces the approval on single choice, adds on multiple; SPEC §4.3 TCK-6cbv);
  - `questionUnapprove(id, qid, n?)` (DELETE one or all);
  - `questionAnswer` (overwrites), `questionUnanswer`;
  - `questionClarify(note?)` (open questions only; refused when answered), `questionUnclarify`.
- There is no batch approve. A multiple-choice Decide is several POSTs. See the write plan below, which needs no new route.

### `lib/questionLegacy.ts`: the display model (pure)
`displayQuestion(view): DisplayQuestion` returns `{ title, context, contextNote, options: Array<{ title, detail, recommended }>, recommendedNote }`:
- **First-sentence split** (only when `context` is null or blank):
  - Split `question` after the first `?` that is followed by whitespace and more text. Failing that, split after the first `. ` or `! ` followed by an uppercase letter, outside code spans, with the remainder at least 20 chars.
  - The head becomes `title` and the rest becomes `context`. `contextNote = "split"` renders "The original question was one paragraph, so everything after its first sentence is shown here as context."
  - With no break, the whole text is the title and the context is null (the thin state).
  - The mockup's q-wr6gc13 ("…there is only Riff. Where should it come from? Choose one, and I'll file…") splits at the `?`, which matches the mockup.
- **Legacy "(recommended)":** when no suggestion has `recommended: true`, an option whose text ends in `(recommended)` (ASCII case-insensitive, optional surrounding `*`/`_`) gets the flag and the suffix stripped. `recommendedNote = true` renders "The \"Recommended\" badge is read from the old \"(recommended)\" text in the option." This mirrors the markdown input rule (SPEC §4.3 TCK-vhsa) on old rows. Only the first match counts (at most one recommended).
- **Legacy option detail** (the mockup's cards show legacy one-liners as title plus detail): when `detail` is null and the text contains ` — ` (em dash) or ` – `, the part before the first one is the title and the rest is the detail. It has no note. This is a mockup inference; see Risks.
- Nothing is written back. The CLI and markdown keep the stored text.

### `lib/decisionModel.ts`: selection and the write plan (pure)
- `type Snapshot = { approved: number[]; answer: string | null }` (1-based option numbers) and `snapshotOf(view)`.
- `type Target = Snapshot`. The panel builds it from the selection plus the note or answer box:
  - selection plus an optional note gives `{approved: sel, answer: note || keep?}`;
  - "Answer in my own words" gives `{approved: [], answer: text}`.
- `planWrites(before, target, multiple): Write[]`, the minimal ordered writes, approvals first:
  - Single choice: approve target `[n]` when it differs (the server replaces); `unapprove all` when the target has none and `before` had some.
  - Multiple: `approve n` for each n in target∖before, ascending; `unapprove n` for each n in before∖target.
  - Then the answer: `answer(text)` when the target text is non-empty and differs, and `unanswer` when the target is null and `before.answer` was not.
  - A note left empty on Change keeps the existing answer text. The panel passes the existing text as the target.
- `runPlan(plan, actions): Promise<{ done: number; error?: Error }>` runs the writes in order and stops at the first failure. A `ConflictError` counts as landed (the house rule, `Questions.svelte:295-303`).
- **Undo** is `planWrites(afterSnapshot, beforeSnapshot)`, the same function the other way.
- `decideLabel(display, sel, multiple)` returns `"Choose an option"`, `"Choose one or more"`, `"Decide: <title>"` or `"Decide: N chosen"`.

### `lib/decisionKeys.ts`: the panel's keys (pure reducer, replaces `lib/questionKeys.ts`)
`decisionKey(key, state) → action`, where the state is `{ optionCount, multiple, phase, selection, box, focusOnCard, focusOnControl }`:
- `1`–`9` choose option N (toggle on multiple; replace on single). Only while `phase === "deciding"` and no box is open.
- `Enter` decides when the selection is non-empty, focus is on neither a card nor a button or link, and no box is open. Inside the note box, ⌘/ctrl-Enter sends.
- `a` opens the answer box, or the note box when something is selected. `c` opens the clarify box (open questions only). Both are ignored while typing.
- `Escape` closes an open box. Otherwise it returns `"none"`, and the host owns it (drawer, panel close, back).
- On a card (a handler on the card itself, which calls `preventDefault` so window handlers skip it):
  - Enter and Space select it.
  - Arrows move focus. On single choice they also select, like a native radio group (roving `tabindex`, mockup script `wire()`).
- Host keys (`j`/`k`, `o`, `u`) are NOT in the panel. The hosts route them; `u` goes to the undo store.

### `lib/questionSeen.ts`: "edited after you saw it" (per browser)
- A `localStorage` map, `qid → the edited stamp (or "")` as of the panel's last render of that question. Every read and write is wrapped in try/catch, and the panel renders correctly without storage.
- `editedSinceSeen(view)` is true when `view.edited` is set, a record exists for the qid, and the record differs from `view.edited`.
- The panel records the current stamp after its first render. The marker shows until the question is next opened.
- No API has a per-human "seen" notion. This is a viewer convenience, and the epic's main case works: you ask for context here, the agent edits, and the question returns marked.

### `lib/undo.svelte.ts`: the undo store (module level, so it survives `{#key route}` remounts on the full page)
- `undo.offer({ qid, ticket, multiple, before, after, label })` replaces any standing offer and starts an 8 s timer. `undo.run()` executes `planWrites(after, before)` through the question API.
- `undo.pending` and `undo.error` drive the toast. Undo of a question that was resolved meanwhile surfaces the server's message verbatim in the toast.
- `components/UndoToast.svelte`: `Decided “<label>” on <ticket>` · `Undo u` · a draining bar (CSS animation; static under `prefers-reduced-motion`, `tokens.css:272`) · role `status`. The host mounts it (one per screen). The `u` key is the host's; while an offer stands it calls `undo.run()`.

### `components/DecisionPanel.svelte`
**Props:**

| prop | type | purpose |
|---|---|---|
| `view` | `QuestionView & { ticket: string; ticket_title?: string }` | the question (inbox rows already carry `ticket`/`ticket_title`; the ticket tab passes its ticket) |
| `code` | `string` | project, for links |
| `actions` | `DecisionActions` \| undefined | the writes; absent = read-only (resolved, deleted ticket) |
| `assetUrls` | `Map<string,string>`? | as today |
| `nav` | `{ pos: string \| null; prev?(): void; next?(): void }`? | top-row prev/next and "N of M" (inbox, page); absent hides them |
| `ticketLine` | `boolean` (default true) | the small id + title line above the title; false in the ticket page's side column |
| `onopenticket` | `(ticket: string, from: string) => void`? | "Open ticket" (`o` is routed by the host to the same callback), the ticket-line id, and linkified ids in question/context/options |
| `onclose` | `() => void`? | a top-row "Close esc" (the ticket page's side column) |
| `ondecided` | `(record: DecisionRecord) => void`? | after a Decide, an own-words answer or a clarify landed; the host advances and offers undo |
| `keys` | `boolean` (default false) | install the panel's window keydown handler (exactly one panel per screen sets it) |
| `layout` | `"panel" \| "phone"` | `phone` = the sticky bottom Decide bar instead of the inline Decide row |
| `headingLevel` | `number` (default 2) | the title's heading level |

`DecisionActions` replaces `QuestionActions` (`lib/questions.ts:271-278`). It is `{ approve(n), unapprove(n?), answer(text), unanswer(), clarify(note), unclarify() }`, each returning `Promise<QuestionView | unknown>`. `DecisionRecord` is `{ qid, ticket, kind: "decide" | "answer" | "clarify", before: Snapshot, after: Snapshot, label }`.

**Layout, top to bottom (mockup section 1):**
- The top row: `qid` (mono) · `nav` (`‹ N of M ›`) · `Open ticket o` when `onopenticket` is set · `Close esc` when `onclose` is set.
- The ticket line: the id as a button (`aria-label="Open ticket <ID>: <title>"`) calls `onopenticket`, followed by the title in small type.
- The title: `display.title` in an `h{headingLevel}` with inline markdown, linkified.
- The asked line:
  - `asked by <asked_by> · <ageAgo(date)>`;
  - `● blocking` only when `blocking`;
  - `● edited <age>, after you saw it` when `editedSinceSeen`;
  - `● revised <age>` when `revised`.
- The status block, in the decided or clarify phase:
  - Decided: `✓ Decided: <titles joined " + ">` or `✓ Answered in your words` · `by <answered_by>, <ageAgo(decisionDate)>` · `waiting for the agent` · `Change`. `Change` shows only while `status === "answered"` and `actions` exist. The note (`answer.text`, when options are also approved) shows beneath. A resolved question reads `· resolved` and has no Change.
  - Clarify: `Asked for more context` · `<age> · waiting for the agent to revise the question` · `Withdraw` (`unclarify`). The note shows beneath.
- The context: a block `MarkdownView` with mermaid and images per TCK-hg07, plus the split note.
  - The thin state (null context, `deciding` phase only) is a dashed notice: **The agent gave no context for this question.** "You can decide anyway, or ask what's missing; that sets the clarify flag and sends your note." It carries an `Ask for more context` button.
- The option cards, in a `role="radiogroup"` (single) or `role="group"` with `role="checkbox"` cards (multiple). Each card is a `<button>` with `aria-checked`. Inside:
  - the number, or a checkbox glyph;
  - the title, inline markdown, linkified;
  - a `Recommended` badge;
  - a `Default if unanswered` badge;
  - the detail as block markdown.
- **Nothing is pre-selected** on an open question. The Recommended badge informs and never selects. In Change mode the selection starts from the current approvals (the human's own decision, not a default).
- The hints under the cards:
  - the legacy-recommended note;
  - `If nobody answers, the agent proceeds with option N.` when `default` is set;
  - `No default: the agent waits for you.` on a multiple question without a default.
- The decide row:
  - The primary `Decide: …` button (`decideLabel`) with `kbd ↵`, inactive until something is selected.
  - The secondary actions: `Answer in my own words a`, or `Add a note a` when something is selected, and `Ask for more context c`. The second is offered only when `status === "open"`, because clarify is refused on answered questions (SPEC §4.3).
  - In `layout="phone"` the Decide button moves to a sticky bottom bar (`position: sticky; bottom: 0`), and the inline one is hidden.
- The boxes (only one open at a time; Esc closes; the draft persists in `questionDrafts`, `lib/questionDrafts.svelte.ts`, keyed by qid and box):
  - The answer box: label "Answer in your own words: this replaces choosing an option" · `Send answer`. Target `{approved: [], answer}`.
  - The note box: "Add a note to your choice (optional): the agent reads both". The note is sent with Decide.
  - The clarify box: "What's missing? The agent revises the question; it comes back to \"To decide\"." · `Ask`. It sends `clarify(note)`.
- The errors: a failed write shows under the decide row, and the panel stays in the deciding phase. A partial plan (approvals landed, the answer failed) shows the error, the host refetches, and the panel re-renders from the server's view.

**Phases** (derived, `phase(view, changing)`):
- `resolved`;
- `clarify` (open with `clarify`);
- `decided` (answered, not changing);
- `deciding` (open without clarify, or answered while changing).

The panel never advances on its own. It calls `ondecided`, and hosts that walk (TCK-t8a2) move to the next question about 600 ms later.

**Linkify** (`components/MarkdownView.svelte`, new prop `linkifyIds?: { code: string; onopen?: (id: string) => void }`):
- A post-render DOM pass over text nodes, outside `code`, `pre` and `a`. It wraps `<CODE>-<suffix>` ids in `<a class="tid" href="/<code>/t/<ID>">`, using the router's id shape (`lib/router.svelte.ts`, the `/:code/<CODE>-<suffix>` alias rule) for the CURRENT project's code only.
- A plain click calls `onopen(id)` (the panel passes `onopenticket`). ⌘/ctrl-click opens a new tab natively.
- Opt-in, so the comment-anchored document renderer (`CommentableDoc`) is untouched.

**Host swaps in this ticket** (minimal, so every surface keeps working until t8a2 and srfk land):
- Inbox expanded card (`routes/Questions.svelte:505-540`): `<DecisionPanel view={row} code actions ticketLine={false} ondecided={refresh} …>`. The inbox's own Clear, Resolve and links stay.
  - `inboxKeys.ts` loses digit pick and Enter approve (the panel owns `1`–`9` and Enter on the expanded focused card through `keys` on the focused row only). `j`/`k`/`o`/Esc stay.
- Question page (`routes/QuestionPage.svelte:423`): `<DecisionPanel … nav={…} keys layout={coarse ? "phone" : "panel"} ondecided={record => advance(...)}>`. It replaces the page's `questionKey` handling (`:268-316`); the page keeps `j`/`k`/←/→ and `o`. The page mounts `UndoToast` and routes `u`.
- Ticket Questions tab (`routes/Detail.svelte:1577-1584`): `<DecisionPanel view={{...view, ticket: ticketId}} ticketLine={false} …>`. Answer, Clear, Resolve and Reopen stay in the card.
- Small fixes there:
  - The status reads lowercase everywhere ("open", "answered", "resolved"): `Detail.svelte:1548` and `:1554` drop `.toUpperCase()`.
  - The inbox `qid` span (`Questions.svelte:428`) becomes a link with `aria-label="Open question <qid>"`.
  - The ticket links get `aria-label="Open ticket <ID>: <title>"`.
- Delete `QuestionDecision.svelte`, `lib/questionKeys.ts` and its test. Remove the `isApprovable`/`isUndoable` exports from `lib/questions.ts` when they are unused.
- Update the `lib/shortcuts.ts` rows: `question-pick` becomes "1 … 9 choose an option", `question-enter` becomes "↵ decide", and add `a`, `c` and `u` rows for scopes `question` and `questions` (`shortcuts.test.ts` requires a driver per row).

## Contract impact
- SPEC §7:
  - Rewrite the *Q&A panel*, *Decision changes and clarify* (its SPA sentence) and *Question page* bullets for the decision panel: option cards with no preselect; Decide after a choice; `1`–`9`/Enter/`a`/`c`/`u`/Esc; note, answer and clarify boxes on demand; the decided and clarify states with Change and Withdraw; the 8 s undo; the thin-context notice; the legacy split and "(recommended)" reading with their notes; ticket-id links; "edited after you saw it" (per browser).
  - The inbox bullet's keyboard sentence changes for the expanded card.
- Bump the SPEC version to the next free patch and add a CHANGELOG line.
- No API, storage, event, golden or CLI change.
- `just spa` rebuild. Initial JS ≤ 300 KB gzip: the panel replaces an equal-sized component, and the expected net growth is under 6 KB.

## Acceptance criteria
1. An open question renders the cards with nothing selected. Decide stays inactive until a pick, then reads `Decide: <title>` or `Decide: N chosen`.
2. Keys:
   - `1`–`9` choose;
   - on a card, Enter or Space selects and the arrows move (single choice also selects);
   - Enter decides only with a selection and focus off cards and buttons;
   - `a` and `c` open their boxes, and Esc closes them;
   - none of these fire while typing, with a modifier, or under the help or palette overlay.
3. Decide on single choice sends one approve. On multiple it sends one approve per new choice and unapprove for removed ones. A note sends `answer` after the approvals. "Answer in my own words" with nothing selected sends `answer` and clears any approvals.
4. After a decision, `ondecided` fires with before/after snapshots. `UndoToast` shows for 8 s, and `u` or the button restores the before snapshot (verified via the CLI in e2e).
5. A decided question shows `✓ Decided …` with the note and Change (until resolved). Change re-opens the cards with the current choice, and Decide applies only the difference.
6. Clarify shows `Asked for more context`, the note and Withdraw. After an agent edit, the question shows `● edited …, after you saw it` in the browser that saw it.
7. Legacy behavior:
   - a context-less multi-sentence question splits, with the note;
   - an option ending in "(recommended)" shows the badge, with the note;
   - a null-context question with no break shows the thin notice and `Ask for more context`.
8. Ticket ids of the project in the question, context and options are links. A plain click calls `onopenticket`.
9. The inbox expanded card, the question page and the ticket Questions tab all render `DecisionPanel`. `QuestionDecision` is gone.
10. Status words are lowercase on every questions surface, and every link has an accessible name.

## Test plan
- **vitest:**
  - `tests/questionLegacy.test.ts`: the split (`?`, `.` with uppercase, code spans, abbreviations, no break), the recommended suffix (case, emphasis, an existing flag wins, first only), and the dash split.
  - `tests/decisionModel.test.ts`: `planWrites` for single and multiple, from open and from answered (Change), note keep/replace/clear, own-words answer clearing approvals, undo symmetry (`planWrites(a,b)` then `planWrites(b,a)` round-trips), and `decideLabel`.
  - `tests/decisionKeys.test.ts`: the matrix above, including typing, modifiers, box open, and focus on a card or button.
  - `tests/questionSeen.test.ts`: with storage throwing, and the marker lifecycle.
  - `tests/decisionPanel.test.ts`:
    - no preselect and the inactive Decide;
    - badges, the default hint and the multiple hint;
    - the thin notice; clarify hidden on answered questions;
    - the decided and clarify phases; Change; Withdraw;
    - the phone sticky bar;
    - read-only without actions;
    - linkify click and modifier-click;
    - a partial-plan error.
  - Update `tests/questions.test.ts`, `tests/detail.test.ts` and `tests/questionPage.test.ts`: the old `q-option-approve` and `q-answer-text` flows move to cards plus Decide. `shortcuts.test.ts` gets drivers for the new rows.
- **Playwright** (`spa/e2e/question-page.spec.ts`, `questions.spec.ts`; hermetic `useProject`, seeded through CLI JSONL):
  - a single choice: click a card, then Decide; the CLI sees `answered`, approved 2;
  - a multiple question: choose 1 and 3, then Decide; the CLI sees both;
  - Decide with a note; the CLI sees the approval plus the answer text;
  - an own-words answer; Undo within 8 s; the CLI sees `open`, nothing approved;
  - `1` then Enter; arrows on cards;
  - clarify with a note; the CLI sees the flag; Withdraw;
  - a legacy question seeded as one paragraph with `(recommended)` in an option shows both notes;
  - a CLI `question edit` after a clarify shows the edited marker;
  - a `mobile.spec.ts` case: the sticky Decide bar at 390px, with no horizontal scroll.

## Gates
- `just check`.
- `cargo test --features embeddings` (unchanged Rust; run it as the DoD requires).
- `just e2e`.
- One commit `feat(TCK-paa6): decision panel — option cards, Decide, undo`, with SPEC, CHANGELOG and the dist rebuild.

## Risks
- **A multiple-choice Decide is several writes.** A failure midway leaves a partial decision. The plan stops, shows the error and refetches. Undo uses the same planner. If this proves noisy, a later ticket may add a batch approve body (`{suggestions:[…]}`); it is not needed now.
- **Undo of an overwritten free answer** re-sends the old text. The answer date becomes now, and `answered_by` becomes the server's actor. That is acceptable, and the log keeps both.
- **The legacy option dash split** is inferred from the mockup's cards (legacy one-liners shown as title plus detail). The epic text names only the first-sentence and "(recommended)" fallbacks. Keep it conservative (em or en dash only), or drop it if review prefers.
- **"After you saw it" is per browser.** A second browser shows no marker. This is accepted; the API has no seen notion.
- **Esc ownership:** the panel returns "none" for Esc with no box open. Hosts must keep their order (box, then drawer, then panel, then back). `App.svelte`'s menu-Esc branch already calls `preventDefault` (TCK-7v8m).
- TCK-t8a2 and TCK-srfk depend on these names: `DecisionPanel` props, `DecisionActions`, `DecisionRecord`, `planWrites`, `undo`/`UndoToast`, `displayQuestion` and `linkifyIds`.
