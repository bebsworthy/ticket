# Command palette: actions beyond navigation

## Goal

Turn the ⌘K palette from a navigation list into an actor: it should run
commands (project switch, dark mode, copy link, board filter/sort/clear)
and jump on full-text (body) hits, not only titles — using existing APIs
only, SPA-side. Zero Rust/server/wire changes.

## Design

- **Command registry** (`spa/src/lib/paletteCommands.svelte.ts`):
  `PaletteCommand { id, label, hint?, scope: "global"|"board"|"detail", run }`.
  `buildPaletteCommands(code, {projects, themes})` re-homes the five
  legacy nav commands verbatim (scope global) and adds: one
  "switch project → <code>" row per registry project (the switcher's
  `router.go('/<code>')`), "copy link to this ticket" (detail scope,
  clipboard), "toggle dark mode" (shared state lifted into
  `spa/src/lib/theme.svelte.ts` — ThemeToggle and the palette drive ONE
  switch). Board scope (only when `router.route.name === "board"`):
  "clear filters", "sort priority|created", one "theme filter: <slug>"
  per row of the shared `/api/themes` cache entry — no extra fetches and
  no dead commands (rows derive from real data). The component keeps its
  substring filter, commands-before-results ordering, execute(), and
  debounced jump exactly as they behaved.
- **Board command channel** (`spa/src/lib/boardCommands.svelte.ts`): the
  newTicket singleton generalized to a queue —
  `requestBoardCommand`/`drainBoardCommands` over
  `boardCommands.pending`, plus a `selectedId` mirror the Board writes
  (cleared on unmount) for v1.5's selection commands. Board drains in an
  `$effect` next to the new-ticket consume, applying each command via the
  same functions its controls call; the sort select's onchange body was
  extracted into `setSort(mode)` shared by both paths. v1 ships only
  filter/sort/clear/toggle-closed; move-selected / set-priority-selected
  / copy-selected-id are v1.5 (the channel shape already documents them).
- **Full-text jump fallback**: in the palette's runSearch, a title miss
  at ≥ `SERVER_Q_MIN` (3) chars re-issues `search(q, "all", 8)`; those
  rows are labelled "body match" (muted hint). Silent-degrade catch kept.
- **a11y**: the palette input is `role="combobox"` with
  `aria-expanded`, `aria-controls` → the listbox id, and
  `aria-activedescendant` → the active row's id (li rows carry explicit
  ids); the list keeps listbox/option/aria-selected.
- **Feedback**: minimal by design — filter/sort are visible in place (no
  toasts); dynamic rows derive from real data so dead commands cannot
  exist; clipboard failure is a silent no-op.

## Acceptance criteria

- Registry globals present with legacy ids/labels; substring filter
  behavior unchanged; board rows mount-gated (absent on themes route,
  present on board); one theme command per cached theme row; dark-mode
  command flips the shared theme state (button icon follows).
- Channel drains FIFO, empties, empty-drain writes nothing; a command
  issued while Board is unmounted is consumed exactly once on mount;
  set-filter/set-sort/clear update selects + URL (+localStorage for
  sort) identically to the pointer path; sort never refetches.
- Palette: title hit → one search call; ≥3-char title miss → second
  "all"-scope call whose rows say "body match"; <3-char miss → no
  fallback.
- a11y attributes present and point at real ids.
- e2e (hermetic, READ-ONLY fixture): ⌘K/ctrl+k open; "clear" on a seeded
  ?theme= URL strips the param; "sort created" lands ?sort=created;
  "shortcuts" opens the help sheet; a CLI-seeded body-only word jumps to
  the ticket.
- Gates: `just check`, `cargo test --features embeddings`, Playwright
  suite green; SPEC.md untouched (no behavioral contract change outside
  the SPA).
