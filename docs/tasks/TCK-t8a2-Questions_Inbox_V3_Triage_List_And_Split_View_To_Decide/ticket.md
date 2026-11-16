---
id: TCK-t8a2

title: 'Questions inbox v3 — triage list and split view, To decide / Waiting on agent, auto-advance'

status: done
closed: 2026-11-16T22:33:50Z
status_changed: 2026-11-16T22:33:50Z

theme: web-ui

release:

created: 2026-11-16T20:52:19Z

blocks: []

related: []

parent: TCK-3q0b

rank:
---

# Description

## Problem
The v2 inbox (`spa/src/routes/Questions.svelte`, 859 lines) is a list of cards that expand in place. Every expanded card repeats its ticket header (TCK-3q0b problem 4). The Open/Answered split counts a clarify-flagged question as Open even though it waits on the agent (`:355`, `status === "open"`). The Answered tab lingers on closed tickets (problem 6). The full page `QuestionPage.svelte` is a second layout of the same thing.

The agreed design (mockup sections 1, 6, 7 and 8; epic § "Inbox", "Tabs", "Other states") is a **triage list plus one decision panel**:
- the list is grouped by ticket, and `j`/`k` move the panel;
- auto-advance follows a decision;
- the tabs are **To decide** and **Waiting on agent**, with a closed-ticket filter chip and **Close question…**;
- a "Nothing to decide" empty state;
- the panel and list stack under 900px, and the full page is the narrow (phone) view of the same panel.

## Scope
**In:**
- the inbox rebuild on TCK-paa6's `DecisionPanel`;
- `QuestionPage` rebuilt as the panel's full-page or phone host;
- the walk order and tab model (`lib/questionWalk.ts`);
- the inbox keys (`lib/inboxKeys.ts`);
- the empty state;
- Close question;
- the nav badge count;
- URL state;
- SPEC §7 text.

**Out:**
- the panel itself (TCK-paa6);
- the peek drawer and the ticket page (TCK-srfk). Until it lands, "Open ticket" and `o` navigate to the ticket as today (`detailFocusLink`). srfk swaps in the drawer through the panel's `onopenticket`.
- agent attribution (TCK-rcvp).

## Design
### Data
- No new fetch. The inbox and page keep the one cache entry `projectKey(code, "/api/questions?status=open&status=answered")` (`Questions.svelte:62-65`, `QuestionPage.svelte:48-51`).
- Rows carry everything:
  - `status`, `clarify`, `blocking`, the options;
  - `answer`, `decided` and `answered_by` (TCK-y72z);
  - `ticket`, `ticket_title`, `ticket_status`, `ticket_deleted` (`questions/mod.rs:1330-1346`).

### `lib/questionWalk.ts` (pure; extends the existing module)
- `toDecide(row)` is `status === "open" && clarify == null`. This is the existing `inWalk` (`:30-32`), renamed and kept as an alias.
- `waitingOnAgent(row)` is `status === "answered" || (status === "open" && clarify != null)`.
- `onClosedTicket(row)` is `ticket_status === "done" || ticket_status === "canceled"`.
- `triageGroups(rows)` groups by `ticket`, preserving `inboxOrder` (blocking first, then oldest; q-khxrprx, `:22-27`) inside each group. Groups are ordered by their first row's position in `inboxOrder`, so a ticket holding a blocking question leads.
- `triageOrder(rows)` flattens the groups. It is THE order for the list, `j`/`k`, `N of M` and advance. `walk()` and `walkPosition()` switch from `inboxOrder` to `triageOrder`, so the page and the inbox agree (`walkPosition` `:53-88` keeps its shape).
- `advanceTarget` (`:94-103`) is unchanged.

### Inbox layout (`routes/Questions.svelte`, rewritten)
- **Header:** the `To decide N` / `Waiting on agent M` tabs (`role="tablist"`) and the keys strip:
  - "`j` `k` move · `1`–`9` choose · `↵` decide · `a` answer / note · `c` ask for context · `o` open ticket · `u` undo";
  - hidden on a coarse pointer, as today (`:579-583`).
- **The list (left, about 22rem):**
  - Ticket group headers: the id as a link plus the title, with `aria-label="Open ticket <ID>: <title>"`.
  - Rows: one `<button class="row">` per question with `aria-current` on the selected one. Each row shows:
    - the question's `displayQuestion(row).title` (TCK-paa6), clamped to 2 lines;
    - the meta: the age (`ageOf(date)`); `● blocking` only when `blocking`; and `→ <recommended title>`, or `no recommendation`, plus `· no context` when context is null after the legacy split.
  - A row decided in this session stays in place, struck through (`.done`), until the tab is switched or the page left.
    - Implementation: a session `Set` of decided qids. The To decide view is `toDecide` rows ∪ those qids, in `triageOrder` from the pre-decision snapshot.
    - Clicking a struck row shows its decided state.
- **The panel (right):** `<DecisionPanel view={selected} code actions nav={{pos: "N of M", prev, next}} onopenticket={openTicket} ondecided={onDecided} keys layout="panel">`.
  - `onDecided` calls `undo.offer(record)`, adds the qid to the struck set, invalidates `/api/questions`, and after 600 ms selects `advanceTarget(snapshot, qid, toDecide ids)`. When nothing is left, it shows the empty state. A pointer or key move inside the 600 ms cancels the advance.
  - `UndoToast` is mounted once. `u` calls `undo.run()` and reselects that question.
- **URL state** (replaceState, never a push):
  - `?q=<qid>` is the selected question. Reload keeps it, and a legacy qid resolves through `resolveFocusQid` (`lib/questions.ts:244`).
  - `?tab=waiting` is the Waiting tab; `?closed=1` is the chip.
  - The default (To decide, first row) has no params.
- **Waiting on agent tab:**
  - The rows show the outcome with `outcomeOf` and `QuestionOutcome` (TCK-y72z): the approved titles, or the quoted free answer, with `free-text answer` · `answered <decided date>` · `waiting <ageOf(decided)>`. A clarify row shows `asked for more context · <age>` and the note.
  - The selected row's panel shows paa6's decided or clarify state (Change, Withdraw).
  - The **`N on a closed ticket` filter chip** shows when N > 0. It is a toggle that filters to `onClosedTicket` rows. Each such row also shows `<ID> · <title> · done|canceled`.
  - **Close question…** sits on every answered Waiting row. On a closed ticket it is prefixed by "The ticket is done but the question was never resolved."
    - It opens an inline confirm: "Close q-… without the agent resolving it? Your answer stays on the ticket, but no agent will be asked to act on it." · `Close question` · `Cancel`.
    - Confirming sends `questionResolve` (existing POST `…/questions/{qid}/resolve`, `api/questions.ts:67-73`, `server/api.rs:1674-1690`). No new route.
    - It replaces the v2 confirm()-guarded "Resolve — agent action — force close" (`Questions.svelte:319-331, 532-537`).
    - Not offered on clarify rows: the server refuses resolve on an open question (`store/questions.rs:733-740`). Those rows keep `Withdraw`.
- **Empty states:**
  - To decide empty (`toDecide` count 0, after load): "✓ Nothing to decide in <CODE>". When M > 0, add "<M> question(s) waiting on the agent." and a `Show waiting on agent` button. Then "New questions appear here as agents ask them."
  - With no questions at all, the existing loop-teaching sentence (`:382-390`) follows. Keep it verbatim; a test pins it.
- **Responsive:**
  - At 900px and wider: the list and panel side by side.
  - From 48rem to 900px: stacked, list above the panel, with selection scrolling the panel into view.
  - At 48rem and below (phone): the list only. A tap navigates to `/:code/q/<qid>` (the full page), which is the phone layout.

### `routes/QuestionPage.svelte` (rebuilt as the panel's single-question host)
- The same cache and resolved-qid lookup and the legacy redirect (`:59-86`), with the same walk now in `triageOrder`.
- `<DecisionPanel … nav={pos, prev, next} keys layout={phone ? "phone" : "panel"} ondecided>`. The advance after a decision reuses `advanceTarget` with `router.replace` (`:114-135`), after the same 600 ms delay. `UndoToast` lives on the module-level `undo` store (TCK-paa6), so the toast survives the per-qid remount.
- Phone (≤48rem, mockup section 8):
  - The top row shows `qid · N of M · Ticket`.
  - Prev and next appear only in the bottom bar (`‹ Decide: … ›` with the panel's sticky Decide).
  - The existing bottom `nav.bottom` (`:433-436`) becomes this bar.
- Live banners (`:137-192`) are kept as they are. A banner "Answered in another session · Next →" still never moves the reader.
- All caught up (`:365-371`) uses the inbox's empty-state copy.

### Keys
- `lib/inboxKeys.ts` is rewritten as a reducer over `{ rows (triageOrder of the visible tab), selected }`:
  - `j`/`k` select the next or previous row, clamped. This replaces focus/pick.
  - `o` triggers `onopenticket`.
  - `Escape` is a no-op at the inbox level (the panel's boxes and srfk's drawer own Esc first).
- Digits, Enter, `a` and `c` belong to the panel (`keys`). `u` belongs to the host.
- The page keeps `j`/`k`/`→`/`←` and `o` (`lib/questionKeys.ts` is gone with paa6; the page's small reducer moves into `inboxKeys.ts` as `pageKey`).
- Update the `lib/shortcuts.ts` rows (`questions-*`, `question-*`): j/k "move the panel", 1–9 "choose", ↵ "decide", a, c, o, u. Every row needs a driver (`shortcuts.test.ts`).

### Badge and feed
- The nav badge (`components/QuestionsBadge.svelte:24,33`) counts **To decide** (open, not clarify), matching the tab. Today it counts every open question (`openQuestionCount`, `lib/questions.ts:85-87`). Rename it to `toDecideCount`.
- SSE: unchanged. Question and task events already invalidate `/api/questions` (`events/feed.svelte.ts:339-364`).

## Contract impact
SPEC §7:
- Rewrite the *Questions inbox* bullet: the triage list grouped by ticket; the decision panel; `j`/`k`; auto-advance with undo; To decide and Waiting on agent; the closed-ticket chip; Close question (a resolve) with its warning; the empty state; `?q=`/`?tab=`/`?closed=`; the 900px and 48rem layouts.
- Rewrite the *Question page* bullet: the same panel, triage order and the phone layout.
- App shell: "The Questions tab's badge is the To decide count (open questions not flagged for clarification)."
- Bump the SPEC version to the next free patch and add a CHANGELOG line.
- No API, storage, event, golden or CLI change. `just spa` rebuild, with the bundle within budget.

## Acceptance criteria
1. Grouping and order:
   - the list is grouped by ticket, and a group holding a blocking question comes first;
   - rows show the 2-line question, the age, `● blocking` only when blocking, and `→ recommended` or `no recommendation`;
   - `N of M` on the panel and the page match the list order.
2. `j`/`k` move the panel. There is no inline expansion.
3. After a decision:
   - the row is struck through;
   - Undo shows for 8 s;
   - the panel moves to the next To decide question after about 600 ms;
   - `u` undoes and returns to it;
   - the last decision shows "Nothing to decide".
4. To decide contains exactly the open, unflagged questions. Waiting on agent contains the answered and the flagged ones, with the outcome, its own date and the waiting time.
5. The closed-ticket chip counts and filters the Waiting rows whose ticket is done or canceled. Close question confirms first and then resolves; the CLI sees `resolved`.
6. The empty state shows the waiting count and its button. A project with no questions still shows the loop sentence.
7. Layout:
   - at 1024px the list and panel are side by side;
   - at 800px they stack;
   - at 390px a tap opens the full page with the sticky Decide bar and bottom prev/next;
   - no horizontal scroll at 360px.
8. The nav badge equals the To decide count.
9. `?q=`, `?tab=` and `?closed=` survive a reload. Back is never polluted (replaceState only).

## Test plan
- **vitest:**
  - `tests/questionWalk` (in `questionPage.test.ts` or new): `toDecide`/`waitingOnAgent`/`onClosedTicket`, `triageGroups` order with blocking across groups, and `walkPosition` on `triageOrder`.
  - `tests/inboxKeys.test.ts` rewritten (j/k clamp, o, nothing else).
  - `tests/questions.test.ts` inbox:
    - the group headers and row meta;
    - the struck row after a mocked decide, and the advance with `vi.useFakeTimers()` at 600 ms;
    - `u` undo calling the inverse plan;
    - the tabs and counts with a clarify row;
    - the chip filter;
    - the Close question confirm, then the POST `…/resolve`;
    - the empty state with and without waiting rows;
    - `?q=` restore.
  - `tests/questionPage.test.ts`: the phone bar, the advance after the delay, and the toast surviving a remount.
  - `QuestionsBadge`: the To decide count.
- **Playwright** (hermetic `useProject`, seeded with CLI JSONL across 3 tickets, one blocking, one clarify-flagged, one answered on a ticket moved to `done`):
  - `questions.spec.ts`: the grouping and order; j/k; Decide via card and Enter, with the CLI seeing `answered`; auto-advance; `u` undo, with the CLI seeing `open`; the tab counts; the chip; Close question, with the CLI seeing `resolved`; the empty state after the last decision; SSE (a CLI `question add` appears in To decide without moving the selection).
  - `question-page.spec.ts`: deep link, N of M in triage order, advance.
  - `mobile.spec.ts`: 390px tap to the full page, the sticky bar, no horizontal scroll.
  - Rewrite the old v2 cases that assumed expansion and per-option Approve (`questions.spec.ts:426-511, 589-665`) to the panel flow.

## Gates
- `just check`.
- `cargo test --features embeddings`.
- `just e2e`.
- One commit `feat(TCK-t8a2): questions inbox v3 — triage list, decision panel, To decide / Waiting on agent`, with SPEC, CHANGELOG and dist.

## Risks
- **The struck-through rows** are session-local. A refetch drops a decided row from `toDecide` while the session set keeps it visible. Clear the set on a tab switch so the list never grows stale.
- **Auto-advance against SSE:** an SSE refetch must not move the selection (the v2 rule, `QuestionPage.svelte:137-192`). Only `onDecided` advances.
- **The badge change** alters a pinned contract line (SPEC §7 App shell) and `tests/shortcuts`-style badge tests. Update both in this commit.
- **Edit conflicts with TCK-srfk:** both touch `Questions.svelte` and `QuestionPage.svelte`. srfk only swaps `openTicket` for the drawer and mounts it, and whichever lands second rebases.
- **An open question on a closed ticket** stays in To decide (marked `· done` in its group header). Closing it needs a decision first, because resolve refuses open questions. No new route is specced; file one if the user wants "dismiss without answering".
