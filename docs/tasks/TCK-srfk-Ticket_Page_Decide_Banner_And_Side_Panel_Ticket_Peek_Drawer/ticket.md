---
id: TCK-srfk

title: 'Ticket page decide banner and side panel; ticket peek drawer from a question'

status: done
closed: 2026-11-16T22:58:18Z
status_changed: 2026-11-16T22:58:18Z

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
Two problems from the TCK-3q0b review:
- **On the ticket page, questions hide behind a tab** (problem 5). The only cue is the `N open questions` fact button (`spa/src/routes/Detail.svelte:1218-1228`), which switches to the Questions tab (`:1259-1265`). That is not an action.
- **From a question, the ticket is a full navigation away.** "Open in <ID>", `o` and the ticket link all `router.go` to the detail page (`Questions.svelte:193-195`, `QuestionPage.svelte:124-126`), so the human loses the question to read the ticket.

The agreed design has two parts:
- **The banner plus side panel** (mockup section 5): a banner above the tabs ("N open questions · <first question> · Decide") opens the same decision panel as a side column, with nothing dimmed. The page narrows, and the Questions tab stays as the history.
- **The ticket drawer** (mockup sections 1b and 8): "Open ticket", the ticket id or `o` opens the board's existing peek drawer over the right side, with nothing dimmed, an "opened from q-…" note, and Esc back to the question. On a phone it is full screen.

## Scope
**In:**
- `components/PeekDrawer.svelte` and `lib/peek.svelte.ts`, extracted from the two inline copies, with Board and History migrated;
- the drawer on the inbox, the question page and the phone layout;
- Detail's `fromQuestion` embedded mode;
- the ticket-page banner and side column (`?decide=<qid>`);
- the SPEC §7 text.

**Out:**
- the panel (TCK-paa6);
- the inbox list, tabs and walk (TCK-t8a2);
- any API change. `GET …/tasks/{id}/questions?status=open` already feeds Detail (`Detail.svelte:220-223`).

## Design
### Drawer extraction (no behavior change for Board and History)
The two copies are identical: Board (`routes/Board.svelte:780-830` logic, `:1887-1914` markup, `:1940-1972` CSS) and History (`routes/History.svelte:94-131`, `:623-650`, `:1041-1110`).
- `lib/peek.svelte.ts` exports `createPeek({ param = "peek", url: (peekId) => string })` and returns `{ id, show(id), close(), onPopState(), onEscape(event) }`:
  - opening from closed pushes one history entry, and swapping replaces it;
  - `close` steps back over its own push;
  - every move asks `router.canLeave()` first (the embedded Detail's leave guard);
  - `onEscape` skips typing targets and `defaultPrevented`.
- `components/PeekDrawer.svelte` takes the props `code`, `id`, `feed`, `onclose`, `from?: string` (a qid), `testid = "peek"` and `label?`. It renders today's `<aside class="peek">`:
  - the sticky bar with `Open full page ↗` and `✕ Close (Esc)`;
  - when `from` is set, a leading `Ticket · opened from <qid>` span;
  - `{#key id}<Detail {code} {id} {feed} embedded fromQuestion={from} />{/key}`.
  - The CSS moves into the component, and the widths stay: `min(44rem, 92vw)`, `100vw` at ≤48rem.
- Board and History switch to it with testids unchanged (`peek`, `peek-full`, `peek-close`; History passes `testid="history-peek"`). Their e2e specs (`board.spec.ts`, `history.spec.ts`) must pass untouched.

### Feed wiring
`App.svelte:262-265` passes `{feed}` to `<Questions>` and `<QuestionPage>`. Both gain the `feed: ProjectFeed` prop, which Detail needs (`Detail.svelte:114-126`).

### The drawer from a question (inbox, full page, phone)
- In each host, a `createPeek({ url: id => current path + ?q=…&peek=<id> })`. The inbox keeps t8a2's `q`/`tab`/`closed` params beside `peek`.
- `DecisionPanel`'s `onopenticket(ticket, from)` calls `peek.show(ticket)` and stores `from`. This covers "Open ticket", the ticket-line id, `o`, and linkified ids in the context (another ticket opens in the same drawer; `from` stays the qid).
- Esc order on question surfaces:
  1. an open panel box (paa6);
  2. the drawer (`peek.onEscape`), with focus returned to the control that opened it;
  3. the host's own Esc (the page: back to the inbox).
- The panel stays mounted and live under the drawer, and nothing is dimmed (no backdrop, as on the board). Panel keys are suspended while focus is inside the drawer: the panel's window handler ignores events whose target is inside `.peek`.
- On a phone (≤48rem) the drawer is full screen (the existing CSS). The panel's top-row `Ticket` button (paa6 `layout="phone"`) is the entry, and ✕ returns to the question.

### Detail `fromQuestion` (embedded only)
- New prop `fromQuestion?: string` on `routes/Detail.svelte` (beside `embedded`, `:114-126`).
- When set, the header shows the line `N open question(s) · you are deciding <qid>` in place of the banner below (mockup 1b), and no Decide button.
- The drawer's own bar carries "opened from", so Detail adds nothing else.

### Ticket page: banner and side column
- **Banner**, in `Detail.svelte` between the header (`:1100-1233`) and the tabs (`:1236`). It renders when not `embedded`, not deleted, and `toDecide` (from the `qOpen` rows: open and no `clarify`) is non-empty:
  - `<p class="decide-banner" role="status">`: `<b>N open question(s)</b> · <first question's displayQuestion title>` (paa6; within one ticket the order is `inboxOrder`, `lib/questionWalk.ts:22-27`: blocking first, then oldest — no dependency on t8a2) and a `Decide` button;
  - while the side column is open, the button reads `Deciding ▸` and is pressed.
- The `open-questions-count` fact (`:1218-1228`) now opens the side column on the first To decide question. With none, it still switches to the tab.
- **Side column:**
  - The `?decide=<qid>` URL param. Opening pushes one history entry (the peek rule, via `createPeek({ param: "decide" })`), and Back closes it.
  - Layout: when set, `.detail` gains `class:deciding`. The grid (`:1100`, CSS `.grid` 18rem sidebar at `:1890-1894`) wraps in an outer two-column grid `minmax(0, 1fr) minmax(22rem, 30rem)`: the page narrows, and the description and sidebar stay readable.
  - The column holds `<DecisionPanel view={{...q, ticket: ticketId, ticket_title}} code actions ticketLine={false} onclose={closeDecide} nav={{pos: "N of M" over this ticket's To decide}} ondecided keys layout="panel">`, sticky and scrolling on its own.
  - It has no backdrop and no dimming.
  - Under 900px the column stacks below the page content (one column).
- **After a decision:** `undo.offer`, then after about 600 ms the column moves to the next To decide question of this ticket. With none left, it closes, and `UndoToast` (mounted in Detail when not embedded) stays.
- **Esc:** Detail's Esc handler (`:609-620`, today "back to the board") first closes the side column when it is open, and only then falls through to the board.
- **Actions:** the same writes as the Questions tab, `questionActions(view)` (`:870-879`), extended to paa6's `DecisionActions`.
- The **Questions tab** stays the full history: open, answered and resolved cards, Reopen and Clear (paa6 already renders `DecisionPanel` in its cards).

## Contract impact
SPEC §7:
- *Kanban* and *History timeline* bullets: the peek drawer is one shared component. Wording only.
- *Questions inbox* and *Question page* bullets: "Open ticket", the ticket id, linkified ids and `o` open the ticket in the peek drawer (`?peek=<ID>`; it pushes one entry, Esc/Back/✕ close, `Open full page` routes to the detail, "opened from <qid>"). It is full screen at ≤48rem.
- *Ticket editor* (or a new *Decide banner* bullet): the banner above the tabs, `?decide=<qid>`, the side column at ≥900px (stacked below), advance within the ticket, and Esc closing the column before leaving. In the embedded drawer: "N open questions · you are deciding <qid>".
- Bump the SPEC version to the next free patch and add a CHANGELOG line.
- No API, storage, event, golden or CLI change. `just spa` rebuild, with the bundle within budget (the extraction removes duplicated markup).

## Acceptance criteria
1. Board and History peeks behave exactly as before, and their e2e passes unchanged.
2. On `/:code/q` and `/:code/q/<qid>`, "Open ticket", the ticket-line id, `o` and a linkified id in the context open the drawer with "opened from q-…". The panel stays visible to its left and nothing is dimmed.
3. Esc closes the drawer and returns focus to the opener. A second Esc does the page's own thing. Back closes the drawer.
4. At 390px the drawer is full screen from the panel's `Ticket` button, and ✕ returns to the question.
5. Inside the drawer, the embedded ticket shows "N open questions · you are deciding <qid>".
6. The ticket page shows the banner when it has To decide questions. `Decide` opens the side column with the page narrowed. A decision advances to this ticket's next question and closes the column after the last. Esc closes the column before leaving for the board. Under 900px the column stacks.
7. `?decide=` deep-links and survives a reload. Back closes the column.
8. The Questions tab still lists every question with Reopen and Clear.

## Test plan
- **vitest:**
  - `tests/peek.test.ts`: `createPeek` (push on open, replace on swap, back on close, a `canLeave` veto, popstate).
  - `PeekDrawer`: the `from` note and testid passthrough.
  - `tests/detail.test.ts`:
    - the banner shows only with To decide questions, and not with only clarify-flagged ones, a deleted ticket or `embedded`;
    - `Decide` sets `?decide=`;
    - the side column renders `DecisionPanel` without the ticket line;
    - Esc closes it first;
    - advance within the ticket, then close;
    - the `fromQuestion` line.
  - `tests/questions.test.ts` and `tests/questionPage.test.ts`: `o` and the id open the drawer (`?peek=`), Esc order, and panel keys ignored inside the drawer.
- **Playwright** (hermetic `useProject`; one ticket with two open questions, one blocked-by link so the drawer shows links):
  - `questions.spec.ts`: `o` opens the drawer with "opened from"; a linkified id in the context swaps the drawer; Esc returns; Back closes.
  - `question-page.spec.ts`: the same from the full page.
  - A new `ticket-decide.spec.ts`: banner, then Decide, then a card plus Decide (the CLI sees `answered`), then advance to the second question, then decide; the column closes; the Questions tab shows both answered; `?decide=` cold load.
  - `mobile.spec.ts`: a 390px full-screen drawer from `Ticket`, and the stacked side column at 800px.
  - `board.spec.ts` and `history.spec.ts` unchanged and green.

## Gates
- `just check`.
- `cargo test --features embeddings`.
- `just e2e`.
- `just e2e-release` is not required (no build or embedding change).
- One commit `feat(TCK-srfk): ticket-page decide banner and side panel; ticket drawer from a question`, with SPEC, CHANGELOG and dist.

## Risks
- **Two embedded Details** (the drawer over a ticket page with the side column open) are not possible. The drawer exists only on the question surfaces, and the ticket page uses the side column.
- **The leave guard:** a dirty embedded editor in the drawer must veto closing, which `createPeek` keeps (`router.canLeave()`).
- **Keyboard overlap:** the drawer's Detail has its own `e` (edit) key. The panel must ignore events from inside the drawer, and Detail ignores Esc when `embedded` (`:611`, unchanged).
- **Edit conflicts with TCK-t8a2:** both touch `Questions.svelte` and `QuestionPage.svelte`. Land after t8a2 if both are in flight. Otherwise wire through `onopenticket` only, and rebase.
