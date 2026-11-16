---
id: TCK-7v8m

title: 'Questions UI v2 — context-first inbox and a full-page question view'

status: done
closed: 2026-11-16T18:38:24Z
status_changed: 2026-11-16T18:38:24Z

theme: web-ui

release:

created: 2026-11-14T18:43:50Z

blocks: []

related: [TCK-3q0b, TCK-5kha]

parent: TCK-1hys

rank:
---

# Description

## Layout decided 2026-11-14 (with the user)
The full-page single-question view reads like a short design doc, top to bottom, with the decision **inline** — never in a side rail (the user must not memorize options and look elsewhere):
1. Header: ← Questions · prev/next with "N of M open" (j/k). Ticket id + title, `blocking`, asker, age.
2. Question (one line, h2).
3. **Context** — full width, unlimited length: paragraphs, mermaid diagrams, images, code.
4. **Each option as a full-width section**: heading with `recommended` / `default if unanswered` badges, then the option's free markdown body rendered as-is (no special pros/cons layout — if the agent wrote a list or a table, it renders as a list or a table), and its own **Approve option N** button at the end of the section (key `1`–`9`).
5. **"None of these, or not sure"** at the bottom: free answer textarea, `Send answer`, `Need more context` (the clarify flag, TCK-6cbv; the textarea is the optional note).
After any decision, advance to the next open question. Rejected designs: side-by-side option cards with one-line pros/cons (too terse); pros/cons as columns or any structure the UI imposes on an option body; a sticky decision rail beside the document (forces memorizing options).


**Agreed mockup:** [question-page-mockup.html](assets/question-page-mockup.html) (asset a-000002) — layout only; its example content is illustrative.

## Problem
The inbox (`spa/src/routes/Questions.svelte`) and the detail Q&A panel (`Detail.svelte:1540-1660`) show only the question string and one-line suggestions, with nothing about the ticket. TCK-97av adds context, option detail, recommended, default and blocking, and nothing in the SPA renders them. There is no page for one question, so there is no deep link to a question and no prev/next walk.

## Scope
**In:** the route `/:code/q/:qid`, the shared `QuestionDecision` component (full page, inbox expanded row, detail panel), inbox cards, the walk/advance model, page keys, the inbox API field `ticket_excerpt`, SSE behaviour, mobile.
**Out:** the model (TCK-97av), mermaid and asset rendering (TCK-hg07, consumed as is), the clarify event/API and approve-replace (TCK-6cbv, consumed generically), question editing (TCK-sydn).

## Dependencies (assumed shapes)
- TCK-97av JSON: `context` string|null, `suggestions[].detail` string|null, `suggestions[].recommended` bool, `default` 1-based|null, `blocking` bool, `multiple` bool. All are always present.
- TCK-hg07: `MarkdownView` runs `hydrateDiagrams`; `assetUrlMap(ticketId, code, assets)`; `useTicketAssets(id)`, called only when the markdown contains `assets/`.
- TCK-6cbv: JSON `clarify: {note, by, date} | null`; `POST …/questions/{qid}/clarify {note?}`; approve REPLACES the prior approval on a single-choice question and ADDS on a `multiple` one (q-mrbd2rx); `DELETE …/approve/{n}` withdraws one approval, `DELETE …/approve` all. Wiring is generic. `QuestionDecision` takes `actions: {approve(n), unapprove?(n), answer(text), clarify?(note)}`, and `Need more context` renders only when `clarify` is passed **and** the row has a `clarify` key. Until 6cbv lands, the page ships without the button.

## Design
**Route** (`lib/router.svelte.ts`): `{ name: "question"; code; qid }` for `/:code/q/:qid`, with `qid` decoded. `navSection` returns `"questions"`, and App renders `<QuestionPage>`. Qids are project-unique (`questions.id` PRIMARY KEY, `store/schema.rs:75`), so the URL needs no ticket. A legacy `q-000045` resolves through `was` (`resolveFocusQid`), and the URL is replaced with the live id. App's `{#key route}` remounts on each qid. That is acceptable: the page reads the **same cache entry as the inbox** (`projectKey(code, "/api/questions?status=open&status=answered")`), so prev/next needs no fetch, and drafts live in a module-level `lib/questionDrafts.svelte.ts` map keyed by qid, so they survive navigation. Prev/next and advance use `router.replace`, so Back returns to wherever you came from. A qid that is not in the list triggers one lazy `questionsInbox(["resolved"])`. If found, the question is read-only with a link to the ticket. If not, the page shows "No question q-… in CODE" with ← Questions.

**Walk** (pure `lib/questionWalk.ts`): `walk(rows)` = status `open` and `clarify == null` ("waiting on you"), in inbox order. Default order per q-khxrprx: blocking first, then the server's oldest-first. The inbox's Open view uses the same sort, so the numbers match. The header shows `N of M open`. A question outside the walk (answered, flagged, resolved) shows `answered` / `waiting on agent` / `resolved` instead of N, and prev/next go to the nearest walk member by that order.
- `advanceTarget(snapshot, currentQid, liveIds)` runs after a successful approve (on a multiple question: after `Done → next`), answer or clarify. A `ConflictError` counts as success, since the write committed. It returns the next walk member after the current one in the pre-action snapshot, else wraps to the first remaining, else null. The page navigates at once without waiting for the refetch. Null shows **All caught up**: the summary of the decision just recorded and ← Questions. A failed action never advances, and its error shows under the section.
- SSE (feed `question` → `invalidate("/api/questions")`, `feed.svelte.ts:351-362`): the refetch updates in place and **never moves you**. If the current question was answered or flagged elsewhere, a banner appears ("answered in another session · Next →"). New questions only change M. A pick is dropped when the current question's suggestions changed. An agent edit (TCK-sydn, SSE kind `edited`; allowed on answered questions per q-5eq4p1a) updates the page in place with a banner "edited by <by> just now"; if it cleared your approval, the banner says so and the question re-enters the walk.
- **Correction:** `task` events do not invalidate `/api/questions` (`feed.svelte.ts:332`), so the inbox title is already stale after a rename. Add `invalidate("/api/questions")` there. The refetch is mounted-only.

**`components/QuestionDecision.svelte`** (props `view, ticket, code, assetUrls, actions, pick, headingLevel, disabled, compact`) renders the layout's items 2 to 5:
- Context is a block `MarkdownView`.
- Each option is a `<section data-testid="q-option" data-idx>` headed `Option N · <text inline>`, with `recommended` and `default if unanswered` badges. Below it come the `detail` (block `MarkdownView`) and `Approve option N` (`data-testid="q-option-approve"`), or an `approved` tag. After a 6cbv approve-replace, the other options keep their Approve on an answered question.
- **Multiple-choice questions** (`multiple: true`; recommended design, the simplest that keeps the agreed layout): the per-option inline button stays and **toggles** — `Approve option N` adds it, an approved option shows `approved` plus `Remove` (`unapprove(n)`). A badge `multiple choice — pick any` sits under the question line. Approving on a multiple question does **not** advance; the "None of these, or not sure" section gains a primary `Done → next` button (shown once at least one option is approved) that runs the advance. No checkbox list or separate submit step: each click is already a committed decision, exactly as on single-choice questions. Single-choice questions keep approve-and-advance, and the approved option shows `approved` plus `Undo`.
- Then the "None of these, or not sure" section.
- The header (item 1) belongs to the page.

The detail panel's `questionCard` snippet (`Detail.svelte:1575-1655`) and the inbox expanded body (`Questions.svelte:395-460`) both render it with `headingLevel=3`. The answer, Resolve and Reopen blocks stay where they are. The detail card gains an `Open full page` link. Asset maps: the detail panel already has `assets` in `task show`; the page and inbox call `useTicketAssets(row.ticket)` only when the question, context or a detail contains `assets/`.

**Inbox cards** (default per q-9xhjqkz): every row collapsed, showing:
- ticket id + title and a 2-line `ticket_excerpt`
- a 3-line context excerpt (`contextExcerpt`: the first paragraph, CSS line-clamp)
- `blocking` and `multiple choice` badges, asker (`asked_by`), age
- the option titles with badges

The question text links to `/:code/q/<qid>`. `Enter` without a pick opens the page and `o` still opens the ticket (shortcut rows updated). j/k and 1–9 + Enter keep working on the focused card (`inboxKeys.ts`, unchanged). Add `asked_by?`, the TCK-97av fields, `clarify?` and `ticket_excerpt?` to `api/types.ts:229-263`.

**Page keys** (pure `questionKey()` reducer; `ShortcutScope` gains `"question"`, with rows in `lib/shortcuts.ts`):
- `j` / `→` next, `k` / `←` prev (clamped)
- `1`–`9` pick option N: scroll to it, focus its button, hint `↵ to approve · esc to cancel`. Default per q-ed20vt9.
- `Enter` approves the pick; on a multiple question, Enter on an already-approved pick removes it, and the page does not advance (`j` or `Done → next` moves on)
- `o` opens the ticket
- `Esc` drops the pick, then goes back to the inbox

The handler skips typing targets, modifier chords, `help.open`/`palette.open` and `event.defaultPrevented`. That last check covers ThemeToggle's arrows (`ThemeToggle.svelte:17-20`). App's menu-Esc branch (`App.svelte:102`) must call `preventDefault`. There are no collisions: the Board/Detail handlers are not mounted, and the shell owns only ⌘K and `?`.

**Mobile** (coarse pointer): the header prev/next is repeated as a bottom bar after section 5. Buttons follow the `tokens.css:143` floor. Tables and code scroll inside their block, and the page itself has no horizontal scroll at 360px.

**API addition — `ticket_excerpt`**: the inbox row JSON (`questions.rs:488 inbox_row_json`) gains `ticket_excerpt: string | null`. `store::list_questions_project` (`store/questions.rs:219`) selects `t.description`, and `ProjectQuestion` gains `description`. The new `render::description_excerpt(desc, 200)` takes the first paragraph that is not a heading, fence, table, image or HTML comment. It strips list markers (items joined with ` · `), flattens whitespace and cuts at 200 chars (char-safe, `…`). It returns null when nothing qualifies. This is a named derived field; full text stays on `task show`.

## Contract impact
- SPEC §7: the Routes line gains `/:code/q/:qid`. The Questions inbox bullet is rewritten (cards, `ticket_excerpt`, Enter opens the page). New "Question page" bullet. The Q&A panel bullet names the shared component.
- A SPEC version entry and a CHANGELOG line.
- `just spa` dist rebuild, committed and deterministic.
- No CLI, golden, `MD_FMT_VERSION`, storage or cli_tree change: the inbox route is API-only, and the field is additive.

## Acceptance criteria
1. `/:code/q/<qid>` deep-links and cold-loads, and the legacy id redirects. Unknown and resolved qids show their own states.
2. The page renders the layout top to bottom: context and option bodies (lists, tables, mermaid, asset images), badges, one Approve per option, and the free-answer section.
3. `N of M open` matches the inbox Open order. j/k/←/→ walk it.
4. Approve, answer and clarify each advance as specified. The last one shows All caught up. A failed action does not move. On a multiple question approve toggles per option without advancing, and `Done → next` advances.
5. SSE updates never move the reader. M updates live.
6. The inbox cards show `ticket_excerpt` and the context excerpt. The detail panel and the inbox use `QuestionDecision`.
7. Mobile: no horizontal scroll, and the bottom nav works by tap.
8. Initial JS ≤ 300 KB gzip (166 KB today; expected growth under 10 KB).

## Test plan
- **Rust:**
  - `description_excerpt` unit tests (headings, fences, lists, empty, multibyte cut).
  - Extend `tests/server/api/discussion.rs::questions_inbox_project_wide_join` (`:117`) to assert `ticket_excerpt` and the TCK-97av keys on inbox rows.
  - An `errors.rs` case still rejects an unknown query key.
- **vitest:**
  - `questionWalk` (order, position, advance incl. wrap/end/empty, outside-walk positions).
  - `questionKey`, router parse/navSection, `contextExcerpt`.
  - `QuestionDecision`: badges, detail markdown, 1-based approve, clarify hidden without key/action, multiple-choice toggle and `Done → next`.
  - `shortcuts.test.ts` drivers for the new rows.
  - The existing `questions.test.ts`/`detail.test.ts` stay green.
- **Playwright:**
  - New `e2e/question-page.spec.ts` (`useProject("QPG", …)`, seeded through JSONL with TCK-97av keys): deep link, header, walk keys, click and digit+Enter approve with the CLI seeing `answered`, a multiple question approving two options then `Done → next` (CLI sees both approved), answer and clarify advance, All caught up, an SSE add/answer from the CLI while open, unknown/resolved qid, the detail `Open full page` link.
  - Update `questions.spec.ts` (`:454` Enter now opens the page, and cards are collapsed).
  - A `mobile.spec.ts` case with a wide table: no horizontal scroll, and the bottom-nav tap works.

## Gates
- `just check`, incl. SPA gates and the bundle gate.
- `cargo test --features embeddings`.
- `just e2e` (Playwright) green.
- Commit `feat(TCK-7v8m): …` with SPEC and CHANGELOG.

## Risks / open points
- Lands after TCK-97av and TCK-hg07. Clarify needs TCK-6cbv, and the button is hidden until then.
- Settled: q-khxrprx (order), q-ed20vt9 (digit semantics), q-9xhjqkz (inbox collapse) — the defaults above were approved. Multiple-choice UI follows q-mrbd2rx (TCK-6cbv); the toggle + `Done → next` design is a recommendation within the agreed layout, not a layout change.
- A stale cached `/` after a rebuild can miss the new route's chunk only if the page is lazy-loaded. Keep it in the main bundle (small).
