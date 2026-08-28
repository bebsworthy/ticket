# Current web-UI audit — `ticket serve` (working tree, 2026-08-28)

*Method: hands-on browser walkthrough of the KITE fixture project at 1440×900 (light + dark),
cross-checked against the SPA source in the current working tree (includes the in-flight
TCK-0042/0045 changes). Server: `target/debug/ticket serve --project KITE --port 7891` (debug
reads `crates/ticket/spa/dist` from disk). Preceded by docs/ux-review-web-ui.md (TCK-0032), whose
P0/P1 items have largely **already landed** — this audit judges the current state and looks past
it toward "best in class" (Linear et al.). KITE pokes were undone; the fixture is shared with
another active session (TCK-0045 repro), which also explains question-count changes observed live.*

---

## 1 · What has already landed since the TCK-0032 review (verified working)

| Old finding | Status now |
| --- | --- |
| G1 no creation from web | ✅ `+ New` in the shell opens an inline composer (title/status/theme/release/priority); toast "created KITE-0016"; board reveals the card even under filters |
| G2 keyboard layer | ✅ ⌘K palette (fuzzy ticket jump with «match» highlighting, go-to commands, help link), `/` focuses find, `j/k` card cursor with visible ring, `1…6` moves status, `Enter` opens, `?` shortcut sheet |
| G4 undo | ✅ toast with **Undo** after a card move ("KITE-0016 → doing · Undo") |
| B1 status color | ✅ status dot on every card *and* column header |
| B2 column height | ✅ columns fill the viewport; done/canceled collapsed into a `closed (3) ▸` group |
| B3 empty-state conflation | ✅ distinct empty states (board-empty-new with create CTA) + `clear` filter chip |
| B4 filter bar | ◑ still four loose controls; placeholder is still engineer-facing ("filter titles — 3+ char…") |
| D1 status duplication | ✅ one colored status select in the detail header; sidebar owns theme/release/priority |
| D2 machine internals | ✅ sync/revision folded behind a `▸ sync 902bf73d` disclosure; relative times ("22h") |
| D4 editor-as-mode | ✅ read-by-default rendering with a visible `Edit` button; ⌘S saves; beforeunload guard |
| Q1 inbox actions | ✅ open/answered tabs, rows expandable to an inline answer box + `Answer`; "open in KITE-0003 ↗" |
| T1/T2/T3 themes admin | ✅ no idle CLI error ("slug derives from the name as you type"), used-first sort + `unused (8)` collapsed, color preset swatches + hex, name+slug merged cell |
| Dark mode | ✅ token-driven dark theme, chips/badges stay readable (TCK-0043) |
| Priority (new, TCK-0041) | ✅ in composer, sidebar select, and board sort (priority/created) |
| Drag & drop | ✅ real pointer DnD works (drag ghost fix, TCK-0039); drop lands with undo toast |

The bones are now genuinely good: SSE live updates everywhere, a calm token system, a real
keyboard layer, and the questions loop closing in place. What follows is what still separates it
from best-in-class.

---

## 2 · Findings (current tree)

Severity: **P0** breaks a promised path or the core loop · **P1** daily friction · **P2** polish ·
**P3** strategic gap (covered in SYNTHESIS.md).

### F1 (P1) — `?` sheet advertises `esc (detail) → back to the board`; nothing implements it
`ShortcutHelp.svelte` lists `esc (detail) — back to the board`, but `Detail.svelte`'s only window
handler is ⌘S (`spa/src/routes/Detail.svelte:251`); Escape merely blurs the editor textarea
(`:268`). The only ways back are the `board` nav pill or browser back. Trivial fix, but it is a
documented binding that does not exist — the fastest way to lose trust in a keyboard-first tool.

### F2 (P1) — Composer "Enter to create" relies on implicit form submission
The composer is a `<form onsubmit>` with a `type=submit` button (`NewTicketComposer.svelte:80`),
and the placeholder promises "Enter to create". In two independent automated Enter paths (locator
press with the field focused/filled, and a raw CDP key sweep) nothing happened — no submit, no
error. This may be an automation artifact (synthetic key events lack implicit-submission
semantics), but the fix is one line: an explicit `onkeydown Enter → submit()` on the title input.
A first-run user's very first flow should not depend on implicit-submission edge cases.

### F3 (P1) — Priority is invisible where it matters: the card face
Priority landed in the composer, the detail sidebar, and as the board's **default sort** — yet a
card shows no priority marker at all. The board sorts by urgency and then hides it: an `urgent`
card looks identical to `none`. Linear marks priority with a colored bar/icon on every card; one
small token-colored glyph (or left edge bar) using the existing `--tk-priority-*` tokens is the
whole fix. Related: `TicketCard` also has no relative age, no release chip, and "⛓ blocked" does
not say *by whom* (hover the link on detail to find out).

### F4 (P1) — Filters are not URL state
`router.svelte.ts` carries only the path (`/KITE`, `/KITE/t/KITE-0003`, `/KITE/q`); theme/release/
find/sort live in component state. A filtered board can't be bookmarked, shared, or restored after
a reload — table stakes in every tracker worth the name, and the foundation for future "saved
views".

### F5 (P2) — Fresh-ticket detail has no invitation
A newly created ticket's description pane is an empty bordered box with "0 lines", the meta line
reads "0 open comments 0 open questions" (noise at zero), and a `Questions (0)` tab is shown.
Empty states elsewhere in the app are exemplary (questions inbox teaches in one line) — the
description's empty state should do the same: "What does done look like? Paste the spec, or run
`ticket task <ID> spec set`" with a prominent Edit CTA. Hide zero-count meta and merge/soften the
zero tab.

### F6 (P2) — Palette is a navigator, not a command surface
The palette (⌘K) offers five destinations + ticket jump. Linear's palette creates, edits, assigns,
sets status/priority, copies links, switches teams/projects, runs filters. Cheap additions that
match existing APIs: "Copy ID / copy URL" (the CLI has Copy ID on cards already), "Switch project
→ …", "Filter by theme …", "Set status of selected card …", "New question on <current ticket>".

### F7 (P2) — Questions inbox row body is not clickable; only the tiny `▸` toggles
Expansion works (inline answer + Approve where suggestions exist) but the hit target is a ~14px
arrow at the far left; the natural click (anywhere on the row) does nothing. Also the answered
question header shows an absolute timestamp (`2026-08-27 10:49`) where every other surface now
speaks relative time.

### F8 (P2) — Anchored comments are almost undiscoverable
On the detail read view, an anchored thread renders as a faint text highlight plus a ~10px
superscript bubble. Linear/GitHub make review threads findable at a glance. A soft persistent
highlight band + thread count chip in the pane header ("2 threads") would surface the app's most
differentiated feature. (Comments appear in *no* list surface today.)

### F9 (P2) — Stale counts at the edges
After creating KITE-0016, the project switcher kept reading "KITE · 15" while the board said 16.
The SSE invalidation covers project-scoped queries; the registry/health query (which feeds the
switcher counts) isn't invalidated on task create. Same class: nav "questions Q n" badge updates
fine — the switcher is the odd one out.

### F10 (P3) — No view for "what can start now" although the data model knows
`blocks` links + cycle-checked traversal exist in the store, and the CLI can walk `chain`, but the
web has only the per-ticket links list. There is no ready-queue view (unblocked + open), no
"blocked by whom" tooltip on the card, no dependency mini-graph on detail (the RelationsPanel is a
flat list of chips). Beads' `bd ready --explain`, Task Master's `next`, and PlanDB's readiness
views are all the same bet: for agent-driven work the *queue* is the product.

### F11 (P3) — The agent has no live presence
The app's stated purpose is being "the primary tracking interface for LLM coding agents", yet the
UI cannot show *an agent is working on this right now*. No activity feed (who moved what, when),
no agent-claimed/in-progress marker, no event log beyond SSE-driven cache bumps. Every
agent-kanban competitor treats the activity stream as the board's heartbeat.

### F12 (P3) — Single-select world
One card cursor, one selection; no `x` multi-select, no shift-click ranges, no bulk move/priority.
Fine at 15 tickets, painful at 300. Linear's multi-select + bulk edit is the reference.

### Misc nits (fix in passing)
- Filter placeholder truncates to "filter titles — 3+ char:" and remains engineer-speak; the
  promised `/` hint from the old review never appeared.
- Card menu (⋮) is only `Move to… / Open / Copy ID` — no copy URL, no link-to, no priority setter,
  and the menu can overflow the viewport's right edge (TCK-0045 in flight addresses placement).
- Release displays as raw `3` (sidebar input + board filter options) — display as `R3`/`v3`.
- `sync 902bf73d`, `q-000002`, `c-000002` IDs are fine as mono identity but could carry
  human tooltips (`question 2 of 2 · opened yesterday`).
- Project switcher is a bare native `<select>` — the palette should fuzzy-switch projects too.
- The board's column set is fixed to the six statuses; closed-group expansion has no keyboard path
  (`Enter` on it does nothing; only pointer toggle).

---

## 3 · Scorecard (current tree, same axes as TCK-0032)

| Dimension | TCK-0032 | Now | Headline |
| --- | --- | --- | --- |
| Fluid & efficient | C− | **B+** | Keyboard layer + composer + undo landed; palette/filter depth and multi-select remain |
| Clear & legible | B | **A−** | Machine leaks mostly folded away; priority invisible on cards, `R3`/sync-hash remnants |
| Information structure | C+ | **B+** | Dedup done, sync folded; no URL state, no grouping alternatives |
| Minimal affordance | B− | **B+** | Good empty states in main flows; fresh-detail + questions-row targets lag |
| Density without clutter | C+ | **B** | Full-height columns help; cards still carry no age/priority/release signals |
| Look & feel | B | **A−** | Dark mode + tokens hold together; anchored comments under-sold |

**Bottom line:** the TCK-0032 fix list is ~90% landed and the app is now a solid, calm, keyboard-
respecting tracker. The remaining distance to "delightful" is (a) finishing the job on cards
(priority/age/blocked-by), URL-state and palette depth — small diffs; and (b) the strategic layer
where every agent-native competitor is investing: readiness views, agent presence/activity,
acceptance gates, and making the machine a first-class citizen of the board. SYNTHESIS.md turns
that into a prioritized roadmap.
