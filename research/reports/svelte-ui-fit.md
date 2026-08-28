# Svelte UI framework — fit analysis for the `ticket` SPA

**Scope:** front-end FIT analysis (landscape coverage lives elsewhere). Sources: the repo
(`spa/src`), shallow clones under `research/clones/` (bits-ui, shadcn-svelte, ark
[sparse: packages/svelte], skeleton), and a measured Vite 7 + Svelte 5 build sandbox in
`/tmp` (deleted after measuring; nothing in the repo or `spa/` was modified or built).

---

## 1 · What the app hand-rolls today (inventory)

All paths relative to `spa/src/`. ~7.1k lines of Svelte (5.28k markup+script / ~2.47k inside
`<style>`) + 3.36k lines TS (`wc -l` over `spa/src`, measured).

| Surface | Where | Hand-rolled quality (a11y) | Would a primitives lib replace it? |
|---|---|---|---|
| **Modal sheets** — `?` help | `components/ShortcutHelp.svelte` | `role="dialog"` + `aria-label` (L38), Esc via `svelte:window` (L22–24), overlay-click close (L34–36). **No focus trap, no focus-restore, focus is never moved into the sheet on open.** | Yes — Dialog does all of this. |
| **Modal dialogs** — theme edit/delete | `routes/Themes.svelte` L395, L468 (overlays), Esc closes both (L218–226) | Same class as ShortcutHelp: role=presentation overlay, click-outside + Esc, **no trap/restore/initial focus**. | Yes. |
| **Command palette** | `components/CommandPalette.svelte` | Focus input on open (L29–36), arrows/Enter/Esc (L149–163), `role="listbox"`/`option` + `aria-selected` (L165–196). **No `aria-activedescendant`, no focus trap, no focus-restore on close.** Async debounced search + static command half. | Partially: bits-ui `Command` covers list semantics/typeahead, but the async `/api/search` merge with static commands stays custom wiring either way. |
| **Dropdown menu** — card kebab | `components/CardMenu.svelte` | The best one: `role="menu"`/`menuitem`, `aria-haspopup`/`aria-expanded` (L138–150), arrows+Esc (L116–129), focus restore to kebab (`close(true)`), outside-pointerdown close (L105–114), scroll-closes (L96–101), inline fixed anchoring with flip + the whole TCK-0045 clipping saga (L64–101). **No Home/End/typeahead; two pages instead of a submenu (documented choice).** | Yes — DropdownMenu/Menu replaces ~130 lines and the anchoring edge cases. |
| **Popovers** — comment composer + thread | `components/CommentableDoc.svelte` L330–452 | `role="dialog"` + `aria-label`, fixed + viewport-clamped (clampX/clampY L274–296), labeled ✕ (L389–397). **No Esc, no focus trap/restore, no outside-click close; the doc host is pointer-only by design (svelte-ignore comments L314–315); highlight `mark`s are not focusable.** | Popover replaces positioning + dismissal + focus; the anchor/overlay model stays custom. |
| **Selects** | Native `<select>` ×11: `Board.svelte` ×3 (L513, 526, 558), `Detail.svelte` ×4 (L569 header status, L933 theme, L964 priority; +2 date `title` tooltips), `NewTicketComposer.svelte` ×3, `ProjectSwitcher.svelte` L31, `RelationsPanel.svelte` L379 | Native = free a11y/keyboard; styled via tokens + `color-scheme` (TCK-0043, `design/tokens.css` L26–28). Status select is a tinted pill (Detail L1103–1110). | A lib Select buys styling freedom (native popup can't be themed) at the cost of re-implementing what native gives free. Optional, not a win by default. |
| **Combobox** — relations link picker | `components/RelationsPanel.svelte` | Debounced async search + id-probe (L259–302), arrows/Enter/Esc on the input (L232–249), disabled rows with reasons (L220–229). **Results list is a bare `<ul>` — no `listbox`/`option` roles, no `aria-activedescendant`** (L395–410). | Combobox covers semantics; the search flight/stale-generation logic stays. |
| **Toasts** | `routes/Board.svelte` L169–183, 674–683; `routes/Detail.svelte` L187–196, 1051–1055 | `aria-live="polite"` stack, 5–6 s timeout, Board's carries an Undo action. No dismiss button, no hover-pause, duplicated in two routes. | Keep or replace with svelte-sonner; trivial either way. |
| **Tooltips** | None custom — `title` attributes only (Detail dates L984–989, `TicketCard.svelte` badges L202–214, Themes) | Native = free, but not keyboard-visible. | Tooltip is cheap to adopt when needed. |
| **Pointer DnD** — board | `routes/Board.svelte` L316–375 + `components/TicketCard.svelte` L90–168 | Window-level pointer listeners, 5 px threshold, Esc cancels (L333–335), ghost = the card element pinned inline-fixed (TCK-0039 note, TicketCard L226–234), `elementFromPoint` column targeting, click-suppression after drop. **No keyboard drag — by design, the kebab menu is the AT move path** (TicketCard header note). | **No.** dnd-kit-style libs would fight the fixed-ghost + nested-scroller model that cost TCK-0039/TCK-0045 to get right. Keep. |
| **Keyboard triage layer** | `routes/Board.svelte` L377–458 | j/k cursor, 1–6 move, Enter open, `/` find, Esc clear; typing-target guard `typingInto()` (L411–414); scroll-into-view on selection. | **No.** Nothing to replace it with. |
| **Anchored comments** — selection→range, floating 💬, overlay marks | `components/CommentableDoc.svelte` + `lib/commentDoc.ts`, `lib/markdown/*` | Position-tracking renderer, anchor validation server-authoritative, overlap-cycling (L199–226), lock-suspension while dirty (L141–146). | **No.** The app's differentiating feature; no library knows this model. |
| **Form controls** — composer, sidebar, leave guards | `NewTicketComposer.svelte`, `Detail.svelte` | Esc cancels composer (L97–99), focus on mount (L48–50), native `confirm()` for dirty-tab/route-leave/resolve guards (Detail L178, L319–325, L487). | confirm() → AlertDialog is the one cheap a11y upgrade here. |

**The known Esc bug, precisely:** `ShortcutHelp.svelte` L19 advertises `esc (detail)` →
"back to the board", but `Detail.svelte`'s only window-level handler is ⌘S (L251–256); Esc
exists solely inside the source textarea to blur it (L265–271). Nothing navigates
detail→board on Esc. A primitive with Esc-layering wouldn't have *caused* this (it's a
missing feature), but an audited dialog/menu layer with a consistent dismiss contract is
what would have caught it.

**What must stay custom regardless of choice:** board pointer DnD + ghost model, the j/k
triage layer, palette's async search merge, CommentableDoc/anchored comments, the markdown
pipeline, all data/SSE/optimistic-move machinery. A UI framework touches maybe 15% of the
app's interaction code; the other 85% is the product.

---

## 2 · Shortlist deep-dive (verified from cloned source)

Clones: `research/clones/{bits-ui,shadcn-svelte,ark,skeleton}` (shallow, HEAD 2026-08-28).

### Bits UI — `research/clones/bits-ui` (npm `bits-ui@2.19.0`; sandbox resolved 2.18.1)

- **Svelte 5 runes:** yes — `packages/bits-ui/package.json` peer `"svelte": "^5.33.0"`;
  codebase is `.svelte.ts` runes modules (`src/lib/bits/dialog/dialog.svelte.ts`).
- **Component list** (`packages/bits-ui/src/lib/bits/`, 44 entries): dialog, **dropdown-menu**,
  **popover**, **tooltip**, **select**, **combobox**, **command**, context-menu, menubar,
  alert-dialog, tabs, switch, scroll-area, toolbar, date-picker family, … — covers this app's
  needs except **toast: there is no `toast` bit** (directory listing verified). Toast would
  stay hand-rolled or come from svelte-sonner.
- **Styling contract:** none — headless. The sandbox build emitted **zero CSS** from bits-ui.
  Works with plain CSS via data-attributes (`data-state="open"` etc.) over the existing
  tokens.
- **Runtime deps** (package.json): `@floating-ui/dom` (positioning), `tabbable` (focus),
  `svelte-toolbelt`, `runed`, `esm-env`. Small, focused.
- **A11y in source:** `bits/dialog/components/dialog-content.svelte` — `trapFocus = true`
  default (L24), `EscapeLayer` (L6, L51), plus `internal/` has `tabbable.ts`, `focus.ts`,
  `body-scroll-lock.svelte.ts`, roving-focus group. This is exactly the layer the SPA
  hand-rolls unevenly.

### shadcn-svelte — `research/clones/shadcn-svelte` (npm CLI `shadcn-svelte@1.5.1`; components ship via registry)

- **Svelte 5:** yes — CLI preflight (`packages/cli/src/commands/init/preflight.ts` L53–69)
  **hard-gates init to "Tailwind CSS v4 and Svelte v5"**; Tailwind 3 + Svelte 5 throws.
- **Components** (`docs/static/registry/*.json`, 150+ items): everything the app needs —
  dialog, dropdown-menu, popover, tooltip, select, **command**, **sonner (toast)**, alert-dialog,
  tabs, form, table, sidebar, charts, plus blocks.
- **Styling contract:** components are source copies into `src/lib/components/ui/`, styled
  with Tailwind utility classes (`tailwind-variants` for button — button.svelte L5), `cn()` =
  `clsx` + `tailwind-merge` (utils.json devDeps), icons via `@lucide/svelte`, toasts via
  `svelte-sonner` + `mode-watcher` (sonner.json devDeps). **Tailwind is structural, not
  cosmetic** — every copied component is utility-classed.
- **Under the hood:** registry items carry `devDependencies: bits-ui@^2.14.4` (dialog.json) —
  shadcn-svelte v2 components ARE Bits UI + Tailwind classes. So its behavior ceiling equals
  Bits; the delta is styling system + pre-styled sources.

### Ark UI Svelte — `research/clones/ark/packages/svelte` (npm `@ark-ui/svelte@5.24.0`; sandbox resolved 5.23.1)

- **Svelte 5:** yes — peer `"svelte": ">=5.20.0"`; Svelte-5-idiomatic wrappers over **Zag.js**
  state machines (deps are ~70 `@zag-js/*` packages in package.json, ESM tree-shaken per
  machine at build).
- **Components:** superset incl. **toast** (createToaster + Toaster with a children snippet,
  verified in dist .d.ts), combobox, menu, select, dialog, tooltip, popover, plus trees,
  carousels, color-picker, etc.
- **Styling contract:** headless (sandbox emitted zero CSS); anatomy/data-attribute styling.
- **Ergonomics cost:** every surface is `Root/Trigger/Positioner/Content` + explicit
  `<Portal>` (sandbox App had to write these), Select/Combobox need `createListCollection`,
  toasts need a snippet-template Toaster. Verbose and machine-flavored compared to Bits.

### Skeleton v3+ — `research/clones/skeleton` (npm `@skeletonlabs/skeleton@5.0.1`)

- Core package **peer `"tailwindcss": "^4.0.0"`** (packages/skeleton/package.json) — Tailwind
  v4 is structural. `@skeletonlabs/skeleton-svelte@5.0.1` peer `svelte ^5.40.0` and its deps
  are `@zag-js/*` — **Skeleton = Ark/Zag underneath + Tailwind utility theme**, with design
  tokens expressed as Tailwind theme extensions. For this app it's strictly "Ark + Tailwind
  + their design language"; it competes with tokens.css rather than consuming it.

---

## 3 · Measured bundle (real `vite build`, sandboxed in /tmp, deleted after)

Toolchain matched to the repo: `svelte@5.56.9`, `@sveltejs/vite-plugin-svelte@6.2.4`,
`vite@7.3.6`, target esnext, single chunk. Each sandbox renders a realistic set for THIS app:
dialog, dropdown-menu (with move-to items), popover (thread), tooltip, select ×2,
combobox (relations), command (⌘K palette); B uses the real extracted shadcn-svelte registry
sources (`docs/static/registry/*.json` → 90 files) and C adds toast (Ark has one, Bits
doesn't). gzip = `gzip -c | wc -c`.

| Stack | JS raw | **JS gzip** | CSS gzip | Notes |
|---|---|---|---|---|
| Svelte 5 floor (hello world) | 26.9 KB | **10.55 KB** | — | runtime baseline |
| **A: bits-ui 2.18.1** (7 primitives, plain CSS) | 256.6 KB | **72.79 KB** | **0** | headless confirmed: no CSS emitted |
| A′: bits-ui + svelte-sonner 1.2.1 (toast) | 284.4 KB | **82.19 KB** | 0 | toast gap costs +9.4 KB gz |
| **B: shadcn-svelte registry** + Tailwind v4.3.3 + svelte-sonner + mode-watcher + @lucide/svelte + tailwind-variants | 387.1 KB | **112.57 KB** | **9.09 KB** (47.4 KB raw) | wrapper stack = +39.8 KB gz JS over A′ |
| **C: @ark-ui/svelte 5.23.1** (same set + toast) | 289.7 KB | **85.60 KB** | **0** | headless confirmed |
| Current app (committed embed `crates/ticket/spa/dist/assets/`) | 279.8 KB | **89.34 KB** | 7.30 KB | parent-established ~89 KB confirmed from the committed bytes |

Budget gate: `spa/scripts/check-bundle-budget.mjs` L14 `BUDGET_BYTES = 300 * 1024`.

**Projections (add the A/B/C increment over the floor to the current app, which already
includes the Svelte runtime + remark/unified):**

- bits-ui path: 89 + (82.19 − 10.55) ≈ **161 KB gz** — 54% of budget
- shadcn+Tailwind path: 89 + (112.57 − 10.55) ≈ **191 KB gz JS, ~16 KB CSS** — 64% of budget
- ark path: 89 + (85.60 − 10.55) ≈ **164 KB gz**

All fit. Bundle is **not** the deciding constraint; a partial adoption costs proportionally
less (bits-ui tree-shakes per bit — the A build imports exactly what it uses).

---

## 4 · The Tailwind question

**How close is Tailwind v4 `@theme` to `design/tokens.css`?** Structurally identical: the
shadcn v4 sheet is `:root { --background: … }` + `.dark { … }` + `@theme inline {
--color-background: var(--background); … }` (verified: `packages/cli/src/utils/css.ts`,
`packages/cli/src/tailwind.css` preset). `tokens.css` is the same shape — `--tk-*` roles,
light + `[data-theme="dark"]` override (tokens.css L9–61, L144–170), `color-scheme`,
base layer, focus ring, reduced-motion (L63–108). Porting is mechanical: rename roles into
the shadcn/Tailwind variable names (bg/surface→background/card/popover, text-muted→
muted-foreground, accent→primary, danger→destructive, status/priority tokens → extended
`@theme` colors) and the dark theme maps 1:1 since components read variables.

**The real cost is not the mapping — it's the second styling system.** The SPA has ~2.47k
lines of SFC-scoped CSS speaking fluent `var(--tk-*)`, plus global utility classes
(`.tk-skel-*`). Adopting shadcn/skeleton means ~90 new files of utility-classed components
living beside scoped-CSS components; every future surface is written in whichever system the
author (human or agent) reached for first, and token changes must be verified in both. The
TCK-0039/TCK-0043/TCK-0045 notes show this codebase already needs specificity care — adding
a second cascade vocabulary (utilities vs scoped) raises that tax permanently.

Tailwind also brings: `tw-animate-css`, the `@custom-variant data-open` machinery, and
utility-class review burden in PRs. For a keyboard-dense tool whose visual language is
already settled and tokenized, none of that buys design capability the app lacks.

**Recommendation: keep tokens.css, no Tailwind.** Headless-only (Bits or Ark) + hand-written
CSS against `--tk-*` preserves a single source of design truth at the smallest measured
bundle. shadcn-svelte remains viable later for a greenfield admin/charts surface, but as a
whole-app direction it's a styling-system migration, not a component adoption.

---

## 5 · Options matrix + recommendation

Scores 1–5 (5 best). Bundle = measured projection vs the 300 KB gate.

| Criterion | (a) status quo | (b) Bits/Ark + tokens.css | (c) shadcn + Tailwind v4 | (d) Skeleton | (e) hybrid: Bits for new surfaces |
|---|---|---|---|---|---|
| A11y correctness gained | 1 (gaps accrue: no trap/restore anywhere; Esc bug ships) | **5** (trap/Esc/aria/roving-focus in source) | 5 (it IS Bits) | 4 (Zag) | 4 (wins arrive only as surfaces are rewritten) |
| Migration risk | 5 | 4 (per-component swap, tests keyed on data-testid survive) | 2 (styling system swap + CLI init rewrites app.css) | 2 | 5 (additive only) |
| Bundle (measured) | 5 (0 KB) | 4 (≈161 KB total) | 3 (≈191 KB + CSS 7→16 KB) | 3 (Ark+Tailwind ≥ c's floor) | 5 → 4 (pays only for what's adopted) |
| Design control (tokens.css stays canonical) | 5 | **5** | 2 (Tailwind theme becomes co-canonical) | 1 (their design language) | 5 |
| Maintenance for agent-driven work | 2 (agents re-derive focus/Esc correctness each time; today's unevenness is the evidence) | 4 (one dependency, docs + typed props; behavior owned upstream) | 4 (copy-paste sources suit agents — but two styling systems confuse generation) | 3 | 4 |
| Lock-in | 5 | 4 (headless: unstyled, exit = keep the rendered DOM) | 3 (component sources are yours, but utility classes bind you to Tailwind) | 2 (Tailwind + their theme + Zag) | 5 |
| **Total** | **23** | **26** | **19** | **15** | **27** |

### Recommendation: (e), converging on (b) — adopt **Bits UI** as the primitive layer, keep tokens.css, no Tailwind

Why Bits over Ark: same a11y guarantees (Zag vs hand-rolled internals), **−12.8 KB gz
measured** for the equivalent set, smaller/focused dep tree (`@floating-ui` + `tabbable` vs
~70 `@zag-js/*`), Svelte-native runes modules rather than machine wrappers, and
unverifiable-by-me but repeatedly reported lighter docs-to-code distance. Why not shadcn:
it's Bits + Tailwind + 40 KB of wrapper stack; its entire value-add is the part this app
already has (a coherent tokenized design system).

**Adoption path (concrete):**

1. **Add `bits-ui` to `spa/package.json`.** First target: **Theme edit/delete modals
   (`Themes.svelte`) + ShortcutHelp → `Dialog`/`AlertDialog`** — these are the weakest
   surfaces (no trap, no restore, no initial focus) and the lowest-risk swaps; keep every
   `data-testid` and the `{#if open}` render shape so vitest/Playwright keep passing.
2. **Second: `CardMenu` → `DropdownMenu`** — deletes the highest-effort hand-rolled code
   (TCK-0045 anchoring) in exchange for upstream-maintained positioning/focus; verify the
   two-page→submenu change doesn't break the menu tests' escape hatches.
3. **Third: comment composer/thread panels → `Popover`** — keep `clampX/clampY` semantics as
   `collisionPadding`/`avoidCollisions` config; keep the anchor-click model.
4. **Fix the Esc bug while there:** either implement detail-Esc→board or re-word
   `ShortcutHelp.svelte` L19 — do this in step 1's diff, not later.
5. **Leave alone, indefinitely:** board pointer DnD + ghost, j/k triage layer,
   `CommandPalette` (its async merge is the product; a `Command` rewrite is test churn for
   zero user gain — revisit only if typeahead/multi-group needs grow), `CommentableDoc` +
   anchored comments, the markdown pipeline.
6. **Migrate only when touched:** native selects (native a11y is fine; Bits `Select` only if
   the tinted-pill design needs a themeable popup), `title` tooltips → `Tooltip` when
   keyboard visibility matters, `confirm()` guards → `AlertDialog`, RelationsPanel's bare
   `<ul>` → `Combobox` (gets listbox/activedescendant for free).
7. **Toasts:** keep the hand-rolled `aria-live` stack; if duplication across Board/Detail
   annoys, extract to a store — svelte-sonner (+9.4 KB gz, measured) is the fallback, not
   the default.

**Projected end state:** primitives layer fully adopted ≈ **161 KB gz JS (54% of budget),
CSS still tokens.css-only**, ~700 lines of the riskiest hand-rolled interaction code
deleted, and every overlay gains the trap/Esc/restore correctness the app currently applies
inconsistently.

### Source index

- App: all `spa/src` paths in §1; budget gate `spa/scripts/check-bundle-budget.mjs`; tokens
  `spa/src/design/tokens.css`; embedded dist `crates/ticket/spa/dist/assets/` (measured).
- Clones: `research/clones/bits-ui` (pkg `packages/bits-ui/package.json`; dialog source
  `packages/bits-ui/src/lib/bits/dialog/components/dialog-content.svelte`; bit list
  `packages/bits-ui/src/lib/bits/`), `research/clones/shadcn-svelte` (preflight
  `packages/cli/src/commands/init/preflight.ts`; registry `docs/static/registry/`; css
  template `packages/cli/src/utils/css.ts`), `research/clones/ark/packages/svelte`
  (package.json deps), `research/clones/skeleton/packages/{skeleton,skeleton-svelte}/package.json`.
- Versions: npm registry `npm view` 2026-08-28 (bits-ui 2.19.0, @ark-ui/svelte 5.24.0,
  @skeletonlabs/skeleton 5.0.1, svelte 5.56.10, tailwindcss 4.3.3); sandbox-resolved
  versions as listed in §3.
