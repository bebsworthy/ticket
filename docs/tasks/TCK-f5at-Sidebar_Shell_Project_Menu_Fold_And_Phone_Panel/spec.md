# Sidebar shell

Mockup: [sidebar-navigation.html](assets/sidebar-navigation.html).

## Sidebar (`components/Sidebar.svelte`, replaces the `App.svelte` header)

Top to bottom: project button, New ticket, Search (⌘K), Questions + count, "Tickets" group (Board, List, Timeline, Plan), then at the bottom Themes, `?`, color theme. Links are real `href`s from `viewHref` with `aria-current`; ⌘-click opens a tab. Keep the `nav-*` ids. `/q` and a 404 without a project show the project button, search, help and theme only.

208 px open, 52 px folded. The document keeps scrolling (scroll restoration and the sticky columns depend on it): the sidebar is `position: sticky; top: 0; height: 100dvh`, banners and `main` are the second column. Keep the safe-area insets (TCK-0078).

## Project menu (`ProjectSwitcher.svelte`, native select → Bits menu)

- Trigger: `TicketMark` + code (rail: mark over code). Rows are links: code, `N open` from `GET /api/projects`, questions to decide from `to_decide` in `GET /api/questions?status=open`; then All questions with the total.
- No global feed runs on project pages: re-read the questions on open. Closed, the menu fetches nothing for them.
- Keep: `(unavailable)` rows; the route project always listed even when unregistered (TCK-0100); the open count live (TCK-590a). No project registered: the `ticket init` hint. A questions fetch failure hides the counts only.
- `nav-home` goes away. `goToPicker` stays for the 404's "Pick a project".

## Fold

- Button and `[`. Stored as `ticket.spa.sidebar` = `open`/`folded`; with nothing stored, folded below 1200 px and following the width live.
- **Key:** accept `event.key === "["` with alt or shift held (AZERTY types it as ⌥⇧5, others as AltGr, which is ctrl+alt): refuse only ctrl or meta without alt. Not in typing targets, `[data-own-keys]` or under a menu. New row in `lib/shortcuts.ts` plus its driver in `shortcuts.test.ts`.
- Rail: icons with `aria-label` and `title`; the question count as a badge; the fold transition off under reduced motion.

## Phone (≤ 48rem)

A slim row: menu button, current page name, New ticket. The sidebar is a modal panel from the left (Bits Dialog: focus trap, Esc consumed, outside press), closed by any navigation. The fold choice does not apply.

## Layout fallout

- Title rows go: "LEG board", "History", "LEG plan". Keep a visually hidden `h1` per view. Plan's chips and Timeline's summary stay as a thin line.
- Fixed arithmetic against the old header: `Board.svelte:1909` (100dvh − 7rem), `History.svelte:786` (100vh − 15rem), `QuestionsInbox.svelte:842` (100vh − 8rem). Replace with a flex chain where the view fills the space.
- Viewport queries that now lie next to a sidebar: `QuestionsInbox` 1083, 1168, 1179, 1192; `QuestionPage` 454, 502 (and its `MediaQuery` at 165); `Plan` 599; `Detail` 2241, 2280, 2559, 2928; `Board` 1988 (list split); `Themes` 773; `History` 1020; `PeekDrawer` 111 with the inset its hosts reserve. Leave the ones about touch or true phone width.
- **Pitfall (CONVENTIONS):** a size container makes `position: fixed` inside it relative to it, so `<main>` must not be one: the peek drawer, composer, menus and toasts are fixed. Put containers on inner layout elements.
- The peek drawer stays fixed to the window's right edge. `.board.split` reserves its width only when the content column is wide enough.

## Tests and done when

- `ProjectSwitcher` is driven as a `<select>` in shell, smoke, all-questions, board, resilience and mobile e2e and in `routes`/`allQuestions` unit tests; `header.top` and `shell-menu` in shell, mobile and `questionPage`. Rewrite those.
- New Playwright: menu by mouse and keyboard, counts, All questions; fold by button and `[`, default per width, remembered after reload; phone panel focus and Esc; a 1100 px window with the sidebar open on Board, Questions and a ticket without sideways page scroll; light and dark screenshots compared with the mockup.
- Initial JS ≤ 300 KB gzip. `just check`, `just e2e`, `just e2e-release` green.
- SPEC §7 App shell and Project switcher (reverses part of TCK-r08t), version bump, CHANGELOG, ARCHITECTURE.


## Already done in part 1 (TCK-jg75)

- The Board and History title rows are gone; `TicketViews.svelte` has the hidden `h1`. Only Plan's is left.
- The fixed heights of `Board.svelte` and `History.svelte` are gone; one `100dvh - 5rem` remains, in `TicketViews.svelte`. `QuestionsInbox.svelte` is untouched.
- The view links, `currentSection()`, `projectPath()` and `newTicketIn()` the sidebar needs are in `lib/ticketViews.svelte.ts` (the spec's `viewHref` is `views.href(view, code)`).
- `App.svelte` has a tighter header under 60rem so six tabs fit; it goes with the header.
