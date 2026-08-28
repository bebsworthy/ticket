# Web UI nit sweep — questions row, relative times, release labels, find placeholder

## Goal

Four audit items in one pass (audit F7 + nits): make the questions inbox rows
and Detail Questions headers human-scanned (bigger toggle target, relative
times), render releases the way humans read them ("R3"), and stop the board's
find placeholder from talking like an engineer.

## Items

1. **Questions inbox row-body toggle** — the whole row header (`.line`)
   toggles expansion, not just the ~14px arrow: click on the header toggles
   unless the target is an `a`/`button` (the deep link navigates; the arrow
   keeps its keyboard a11y and gains `aria-label="toggle question"`). No
   role/tabindex on the header — the button owns keyboard.
2. **Relative times** — the three absolute `shortDateTime` stamps on the
   Detail Questions tab (open-card header date, collapsed-card toggle's
   answer date, answered blockquote) become `ageOf(...)` with the absolute
   ISO riding the `title` tooltip (house rule; the inbox already did this).
   `shortDateTime` had no other callers and is deleted from
   `spa/src/lib/questions.ts`.
3. **Release "R3"** — new `spa/src/lib/release.ts` (`formatRelease`,
   `parseRelease` — bare or R-prefixed integers, trimmed; else undefined).
   Board filter options keep numeric `value`s but display `R<n>`; the
   filtered-empty chip says `release R2`; Detail's `meta-release` and the
   composer's `composer-release` become `type="text" inputmode="numeric"`
   accepting `3`/`R3`. Sidebar edit semantics: empty clears (PATCH
   `release: null` — every sidebar field resets from the UI), a non-empty
   parse miss leaves the value unchanged; the composer omits the field on
   empty (creation, not editing). Wire format stays `number | null` —
   display/parse only. The composer's local parser is replaced by the
   shared twin.
4. **Find placeholder** — `filter titles — 3+ chars goes server-side` →
   `Filter titles…`, with a `<kbd class="findhint">/</kbd>` in the field
   while it's empty (the `/` focus shortcut is real and documented in
   ShortcutHelp); the server-side rule moves to the input's `title`.

Already in place before this ticket: the inbox's `ageOf` row ages; the `/`
shortcut itself.

## Acceptance criteria

- Clicking an inbox row's title/status/age toggles expansion; clicking the
  ticket link never toggles; `button.expand` toggles exactly once (bubbled
  header click guards on `closest("a, button")`).
- No `shortDateTime` remains; Questions-tab headers render `3h`-style ages
  with absolutes in tooltips only.
- Release numbers render `R<n>` on the board filter, filtered-empty chip,
  Detail sidebar, and composer; `R3`/`r3`/`3` all parse back to `3`;
  emptying `meta-release` PATCHes `release: null`.
- The find field shows `Filter titles…` and the `/` kbd hint (hint hides
  once text is present); the testid set is unchanged.
- vitest: new `release.test.ts`; board/detail/questions additions pin all
  of the above. `just spa`, `just check`, Playwright green.
