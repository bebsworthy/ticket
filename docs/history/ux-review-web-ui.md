# UX Review — `ticket serve` Web UI

*Review method: a disposable demo project (`KITE`, 14 seeded tickets across all six statuses, themes,
releases, anchored comments, open + answered questions, dependency links) was exercised end-to-end in
a browser at 1440×900 and 820px widths: board, card menus, drag attempts, detail tabs (Description /
Spec / Questions), comment-thread popover, approve/answer flows, Themes admin, Questions inbox,
filters, empty states, keyboard probes, and narrow-viewport behaviour. Observations were cross-checked
against the SPA source. Companion tracking ticket: `TCK-0032`.*

---

## 1 · Executive summary

The web UI is honest, calm, and genuinely functional — SSE live updates work everywhere, the
approve-an-answer loop closes cleanly, the dirty-editor guard is thoughtful, and the whole thing reads
as a coherent GitHub-light tool. But it currently behaves like a **read/move/edit viewer bolted onto a
CLI**, not like the control room for the workflow it tracks.

Three structural gaps keep it out of "best in class":

1. **You cannot create anything from the web.** The single most common action in a tracker —
   "new ticket" — exists only in the CLI (`spa/src/api/tasks.ts` ships `taskCreate()` that no route
   calls). Every loop that starts with an idea ends at a terminal.
2. **There is no fast path.** No global search, no command palette, no keyboard navigation on the
   board, no `/`-to-filter, no `?` shortcut sheet. Power users are forced into pointer-and-select
   workflows; new users get no hints that shortcuts *could* exist.
3. **Machine internals leak into human surfaces.** Sync hashes, revision ids, anchor coordinates
   (`desc L4-C8→L4-C11`), raw numeric releases ("3"), and literal CLI errors ("pass an explicit
   --slug") are shown as first-class UI content while genuinely useful facts (status color, WIP counts,
   relative time) are missing or muted.

The bones are excellent: token-driven CSS, live cache invalidation, anchored comments (a feature
Linear doesn't even have), and a questions inbox purpose-built for the human↔agent loop. The
recommendations below are mostly re-composition, not re-build.

### Scorecard

| Dimension | Grade | Headline |
| --- | --- | --- |
| Fluid & efficient | **C−** | No creation, no keyboard layer, menu-two-step moves, no undo/toast |
| Clear & legible | **B** | Good contrast & hierarchy basics; leaks of machine jargon undermine it |
| Information structure | **C+** | Duplicated status select ×2, hashes as metadata, zero-use filter options |
| Minimal affordance | **B−** | Mostly restrained; some dead text where actions should be |
| Density without clutter | **C+** | Airy cards + huge dead zones, yet narrow columns truncate |
| Look & feel | **B** | Clean GitHub-light base; flat palette underuses its own status tokens |

---

## 2 · What already earns its place (keep)

- **Live everything.** Approving a question updated the nav badge (Q 3→Q 2), the tab label, the card
  badge, and the sidebar, all via SSE within a beat. This is the app's best-in-class spine.
- **Question-loop UX.** Suggestion rows with one-click *Approve*, answered questions collapsing below
  open ones with a green highlight, `Resolve · agent action — force close`, and the inbox's teaching
  line ("the agent's decisions land here") — this is the product's soul; it works.
- **Editor dirty-state affordances.** Amber border, `•` on the tab, `unsaved` counter label, disabled
  Save until change, ⌘S, beforeunload guard, inline explanation when highlights detach
  ("save (or revert) to comment — highlights return once the preview matches the stored document").
- **Anchored comments.** Selection-to-highlight commenting on desc/spec is differentiated and well-built
  (drift detection, `show removed`, per-comment close/reopen/edit/remove).
- **Restrained visual language.** One accent, semantic status tokens defined, mono only for IDs/code,
  no decoration-for-decoration anywhere.
- **Honest empty states where they exist** (Questions inbox quotes the exact CLI command).

---

## 3 · Findings & recommendations

Priority: **P0** breaks the core loop · **P1** daily friction · **P2** polish/delight.
Each finding lists evidence, then the fix.

### Global shell

**G1 (P0) — Create from anywhere.**
No "+" affordance exists on any screen. Fix: a persistent `+ New` button next to the view switcher that
opens a minimal inline composer (title + optional theme/status), creating via the existing
`taskCreate()` API and landing on the board. Linear's "T" then first-keystroke-typing sets the standard:
in this product, the composer should also accept `#theme` and `@release` trailing tokens, parsed client-side.

**G2 (P0) — Command palette (⌘K) + real keyboard layer.**
Probes showed `/`, `j`, `?` do nothing anywhere. Implement one small shortcut engine:
⌘K palette (actions: go to board/themes/questions, create, jump to ticket by ID fuzzy match),
`/` focus find, `j/k` move card selection, `Enter` open, `1..6` or `m` move status, `Esc` back to board,
`?` overlay listing them. The CardMenu already has arrow-key plumbing to copy patterns from.
Every action the palette exposes should print its own shortcut in its tooltip — self-teaching, still minimal.

**G3 (P1) — Navigation grammar.**
Nav buttons are lowercase text pills ("board / themes / questions"), the project switcher is a bare
native `<select>`. Give each view a name + count structure (`Inbox 2`, `Board`) with monospaced ID-like
typography for counts, and make the project switcher a button-with-menu showing project code + ticket
count; also add a visible **back/close affordance on detail pages** (currently only the "board" nav item
or browser Back returns). Escape should close detail → board.

**G4 (P1) — Toasts with Undo for destructive/fast mutations.**
Status changes commit instantly with zero feedback channel. Add a bottom toast: *"KITE-0004 → doing ·
Undo"*. Revert is trivially available (previous status). Without it, accidental kebab-moves feel unsafe;
this is why Linear always shows move feedback.

**G5 (P2) — Loading states.**
Views render raw text ("loading questions…", "loading…"). Use two skeleton shapes (card skeleton on
board, row skeletons elsewhere) rather than prose; keeps perceived speed high and is consistent with
the flat aesthetic.

### Board

**B1 (P1) — Status color must exist somewhere outside column order.**
Cards carry ID, theme chip, title — but status is encoded *only* by which column the card sits in.
Scroll right (or use narrow viewports) and cards become context-free. Fix: a small colored status dot
before the ticket ID using the existing six tokens (`--tk-status-*`). One dot = the entire status legend,
zero added noise, huge scanability gain when columns are off-screen. Also tint the column heading dot
to bind card ↔ column.

**B2 (P1) — Columns should fill the viewport height.**
At 1440×900 the board occupies ~560px and leaves a third of the window as blank canvas; dragging
downward has no natural target zone. Make `.columns` fill remaining viewport height (columns scroll
internally). Same fix kills the awkward stretch of the expanded done/canceled group, whose full-width
~700px cards break the kanban rhythm — closed-group rows should reuse the same column width as open ones.

**B3 (P1) — Empty state conflation.** `spa/src/routes/Board.svelte:399` renders `no tickets match` for
both "project empty" and "filters too strict" cases, while zombie closed-column shells (`done 0`,
`canceled 0` boxes) remain. Fix: three distinct states — (a) brand-new project: centered starter panel
with the *create-first-ticket* composer (see G1) and the two CLI commands; (b) filtered-empty: message
naming the active filters + one-click "clear"; (c) hide zero-count closed sub-columns behind the group
count only.

**B4 (P2) — Filter bar should be one control.**
Three naked labeled selects float loosely above the board. Recompose into a single bordered control row:
`[Theme ▾][Release ▾][Find…]` inside one container with visible chips once active (removable `× ux`),
plus the placeholder promised by G2's `/`. Rename the release options from raw `3/2/1` to `Release 3`
(and consider honoring the CLI's spirit: v-prefixed display).

**B5 (P2) — Badge copy legibility.**
`1Q` and `⛓ blocked` compress meaning past the point of instant reading. Keep compact forms but add
color semantics consistently (questions amber = same as Q badge in nav) and prefer an icon-only 🔗blocked
chip with tooltip; "question(s)" pluralization bug lives at `TicketCard.svelte:182`.

**B6 (P2) — Drag & drop discoverability.**
Pointer DnD exists but synthetic pointer sweeps failed to trigger it in testing, and there is no grab
handle or hover cursor hinting cards are draggable; the only obvious path today is the kebab → Move to…
two-step menu. Keep both, but surface drop placeholders between cards during drag and allow moving via
selected-card shortcuts (see G2). Verify DnD against touch input separately.

### Detail page

**D1 (P1) — De-duplicate the metadata rails.**
Status appears twice on screen (header `<select>` beside the ID *and* sidebar "metadata"). Pick one
home — Linear puts status front-and-center in the header as a colored dropdown-button; do exactly that
with the six-token colors — and let the sidebar own theme/release/dates. Saves a control and removes
the strongest duplication on the page.

**D2 (P1) — Demote machine internals, promote humane facts.**
Sidebar shows created/modified dates, `revision 902bf73d`, `desc hash ed4a3a52`, `spec hash e3b0c442`,
sync section with "check sync". Hashes serve mirror-debugging, not task work. Fold revision/hashes/sync
behind one quiet "sync state ✓ clean" disclosure; the conflict commands component already handles the
abnormal case loudly when needed. In their place surface what humans need at a glance: relative times
("modified 3h ago"), open-question/comment links (clickable anchors, not plain text), and linked-ticket
rows carrying status dots.

**D3 (P1) — Make the meta line actionable.**
"1 open comments 2 open questions" is inert gray text (pluralization bug at `Detail.svelte:531`). These
are the page's most urgent items; render them as clickable badges that jump to the Questions tab /
comment thread, styled with the same tokens as their sources.

**D4 (P1) — Editor-as-mode, not permanent split.**
The markdown source + preview split consumes the full main column always, halving reading width even
when nobody is editing, and doc headings (~16px bold) visually compete with the page title. Adopt
render-by-default with a visible Edit (pencil) affordance; on edit, either keep the split (it's good)
or toggle preview with ⌘E. Reduce rendered-doc h2 size so hierarchy stays `title > section`.
*Default view = read; editing stays one keystroke away.*

**D5 (P2) — Comment thread popover header is machine-speak.**
`c-000002 · 2026-08-27T10:48:47Z · desc L4-C8→L4-C11` should be "today 10:48 · description ¶4".
Coordinates/hash can live in a tooltip for round-tripping to CLI.

**D6 (P2) — Highlights need presence.**
The anchored-comment mark + tiny 💬 superscript is nearly invisible at body sizes. A soft yellow
highlight band (like review tools) with the count of threads would make existing discussions findable
at a glance — crucial since comments don't appear in any list view.

### Themes admin

**T1 (P0) — Never show a CLI error before first input.**
On load, the new-theme form displays red: *cannot derive a slug from name "" (no [a-z0-9] characters
after folding) — pass an explicit --slug*. A GUI quoting a CLI flag at rest is the clearest possible
signal that validation runs server-side verbatim. Validate client-side on submit (not idle): inline
helper "slug will be derived from name" with live slug preview; error only after a real attempt.

**T2 (P1) — Registry hygiene.**
Eight of thirteen rows show `in use 0`, including project-default themes seeded by init
(Agent integration, CLI, Mirror sync… — taxonomy of the ticket project itself, irrelevant to arbitrary
projects). Sort used-first, collapse unused under a subtle "unused (8)" group, link `in use N` to
`board?theme=slug`, and reconsider default seeding per project type. Drop the perpetually-empty
description column from the table (keep description editable in the edit dialog); merge name+slug into
one cell ("Search · search").

**T3 (P2) — Color selection.**
Default swatch `#7aa2f7` is hardcoded in three places. Provide a preset swatch row drawn from an
accessible-categorical ramp (tailored to stay readable as chip text/borders at 12px) plus custom hex;
live-preview the chip as-it-will-appear on a card while choosing.

### Questions inbox

**Q1 (P1) — Close the loop in place.**
The page invites you to "approve, answer, and the loop closes itself," yet rows are pure links; every
action requires opening the ticket. Render rows expandable (or hover-actionable): suggestion radio +
Approve, answer box, Resolve — the components already exist from the detail page. Separate tabs/filters
for Open (default) vs Answered, badge-consistent colors, and sort opens oldest-first or by ticket recency.

**Q2 (P2) — First-run experience.**
Root `/` silently redirects to the newest/primary project; the picker screen is only reachable when no
projects exist. Make the redirect explicit-but-teachable: one-time welcome panel listing projects with
counts and a "serve another project → `ticket init CODE`" hint. Cheap, and it gives the product a face.

---

## 4 · Typography & color system

Current tokens are a solid GitHub-light base (`tokens.css`). The gaps are range and role definition,
not taste:

- **Type scale.** Three sizes (12/14/16) force the big empty look — large canvas filled with one size.
  Define a purposeful scale and use it semantically:
  `11` (metadata, timestamps, badge counters, mono IDs), `13` (dense surfaces: board cards, tables,
  sidebar labels), `14` (body/default), `16 semibold` (page titles → then demote doc-render h2 to 14/600
  so reading panes never outrank the page), `20/24` reserved for genuine page headers.
  Line-height ≥1.5 for prose, 1.35 for chrome. Tabular numerals for counts/dates.
- **Fonts.** System stack is correct for this tool; resist importing a display font. Consider SF Mono /
  JetBrains Mono as opt-in mono polish later; consistency matters more than identity here.
- **Color roles.** The six status tokens exist but appear almost nowhere (no card dots, no colored
  column headers, header select unstyled). Introduce a fixed slot for them: status dot on every card +
  header status button on detail. Theme chips are the second chroma voice — cap saturation by rendering
  chips as tinted-background/border at 12px with darkened text (current outline style close; unify via
  `color-mix(in srgb, var(--chip) 12%, white)` equivalents so user-picked hues always pass contrast).
- **Backgrounds.** `#f7f7f5` page vs `#fff` surface works; add one elevation step (`--tk-surface-raised`,
  e.g. `#ffffff` + subtle shadow 0 1px 2px rgba(31,35,40,.06)) reserved exclusively for overlays:
  menus, popovers, palette. Menus currently float borderless-white and blend into cards.
- **Focus & motion.** Focus rings exist (good) — standardize 2px `--tk-accent` offset ring. Add
  `prefers-reduced-motion` handling for planned transitions (150ms ease-out for menus/popovers only).
- **Dark mode.** Defer until light tokens are role-clean (the token file makes a `[data-theme="dark"]`
  override cheap afterwards). Not a vanity feature for a long-session dev tool — but sequence it after
  density/keyboard work.

## 5 · Information architecture — duplication map

| Fact | Board card | Detail header | Detail sidebar | Questions | Verdict |
| --- | --- | --- | --- | --- | --- |
| status | column position only | select #1 | select #2 | — | two selects + zero color → **one** colored control |
| ticket id | shown | shown | — | shown | fine (mono, compact) |
| question count | badge `1Q` | gray text | — | badge in nav | keep badge forms, make text-version clickable |
| comment count | implicit only | gray text | — | — | add to card badges; make header version clickable |
| hashes/revision | — | — | always-on | — | fold behind sync disclosure |
| theme | chip | — | select | — | correct division |
| release | absent | — | spinbutton "3" | — | add to card meta when set; display as `R3` |

Principle applied throughout: **each fact owns one home; other mentions are links to it.**

## 6 · Onboarding affordances for new users (without patronizing experts)

1. Empty-project starter panel (B3c) with create-composer + CLI equivalence shown verbatim
   (`ticket task new "…"` sits beside the composer — teaches the duality in five seconds).
2. `?` shortcut sheet (G2) — the single cheapest expert-affordance that doubles as documentation.
3. Tooltips on compressed idioms: `1Q`, `⛓ blocked`, hash rows, `--slug`-style messages replaced entirely.
4. The `filter titles — 3+ chars goes server-side` placeholder is engineer-facing; replace with
   `Filter titles…` and show "press / to filter" as a kbd-hint suffix.
5. Question inbox teaching line is exemplary — replicate that voice ("what lands here, what you do")
   on Themes and the Root welcome panel.

## 7 · Suggested phasing

| Phase | Contents | Why first |
| --- | --- | --- |
| 1 — Close loops (P0s) | G1 create UI, T1 form-error fix, D1 dedupe status | removes broken/embarrassing paths |
| 2 — Speed layer | G2 palette+shortcuts, G4 undo toasts, B5/B6 badge+dnd polish | daily-efficiency multiplier |
| 3 — Structure | B1–B3 board layout/states, D2–D4 detail recomposition, Q1 inbox actions, T2 registry hygiene | information architecture pays rent forever |
| 4 — Delight | type/color system §4, skeletons G5, T3 color picker, D5/D6, Q2 welcome, dark mode | polish lands last, on stable structure |

## 8 · Quick-wins (small diffs, immediate feel)

1. Pluralization fixes (`Detail.svelte:531`, `TicketCard.svelte:182`).
2. Column height: fill viewport; closed rows reuse card width (B2).
3. Status dot on cards (B1) — ~20 lines using existing tokens.
4. Hide zero-use themes from board/theme selects (or mark them with "(0)").
5. Replace Themes-page idle CLI error with submit-time validation (T1).
6. Clickable question/comment chips in detail header jumping to their tab/thread (D3).
7. Clear-filters action *inside* the empty state (B3).
8. `kbd` styling + document Esc = back-to-board on detail (G3 subset).

---

*Everything observed is reproducible against `demo project KITE` (seed script preserved at
`~/wip/ticket-ux-demo/seed.sh`; server was run as `ticket serve --project KITE`). Screenshots cited in
the companion session were captured at 1440×900.*
