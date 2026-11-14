# TCK-xdmr — dark-mode readability of form controls

## Problem

Editing a ticket in dark mode renders the edit-footer buttons (Revert /
Save ⌘S / Done) as outlined boxes with near-invisible dark labels. The same
failure exists on ~9 other surfaces (card ⋮ menu items, board filter
controls, command-palette input, Questions composer, RelationsPanel picker,
NewTicketComposer Cancel, ShortcutHelp, empty-board CTA, Themes create,
ProjectSwitcher select). Light mode is unaffected.

## Root cause

1. Form controls do not inherit the page `color` — the UA gives
   button/input/select/textarea a fixed black default. The dark theme is a
   pure custom-property override, so any rule that sets a background
   without `color:` is black-on-dark. The codebase already fixes this
   per-site (`.toast button`, `.cycle button` both say `color: inherit`);
   ~13 other rules were missed.
2. `color-scheme` is never declared, so UA-drawn internals (native select
   dropdown lists, disabled styling, scrollbars) render light-themed even
   in dark mode.
3. Secondary: accent buttons hardcode `color: #fff` — 5.2:1 on the light
   `--tk-accent` #0969da but only ~2.9:1 on the dark accent #539bf5
   (below WCAG AA).

## Fix (token layer, per the "components never branch on theme" contract)

- tokens.css base layer gains:
  `button, input, select, textarea { color: inherit; }`
  (scoped component rules keep winning by specificity — this only fills
  the gaps, current and future, in both themes);
- `color-scheme: light` on `:root`, `color-scheme: dark` on
  `[data-theme="dark"]` (UA internals follow the theme);
- new semantic pair `--tk-on-accent` (#ffffff light / #12161c dark) and
  the four accent-background rules switch to it;
- ProjectSwitcher `select` gains `background: var(--tk-surface)` (it had
  neither background nor color — a light UA island).

Explicitly out of scope: the ⋮ menu clipping inside cards (TCK-xk2h).

## Tests

- vitest: tokens.css contract tests — the control-color rule exists,
  both color-scheme declarations exist, --tk-on-accent defined in both
  themes, no remaining `color: #fff` in components.
- e2e (dark): computed text color of the edit-footer buttons equals the
  theme text token, not the UA black.

## Rollout

`just spa` (dist is committed), `just check`, playwright suite; reinstall
the binary (release embeds dist) and restart `ticket serve`; verify on the
KITE fixture project in a real browser, dark and light.


## Build journal

- tokens.css: base `button, input, select, textarea { color: inherit }`
  + `color-scheme` light/dark + `--tk-on-accent` (#ffffff / #12161c).
- Four accent-foreground sites switched to the token (App `.new`,
  NewTicketComposer `button.primary`, Detail `.bar .accent`, Board
  `.empty-state button.primary`); ProjectSwitcher select gained a surface
  background.
- Tests: `spa/tests/tokens.test.ts` (4 vitest contract tests — control
  inherit rule, color-scheme pair + ordering, on-accent pair, and no
  component `color: #fff` left); e2e `editor.spec.ts` +1 — dark-mode
  computed colors for the edit footer (rgb(151,161,172) muted, not UA
  black), documentElement colorScheme "dark", and "+ New" foreground
  rgb(18,22,28).
- Gates: vitest 211/211, tsc clean, playwright 44/44, bundle 86.3 KB
  gzip / 300 KB; `just test clippy check-goldens check-spa` exit 0
  (60 suites). fmt: tree is clean under the MSRV toolchain
  (`cargo +1.85 fmt --check` = 0 diffs); the DEFAULT toolchain's newer
  rustfmt (1.95/1.97 style edition) flags 48 pre-existing sites across
  16 committed files — a toolchain-version artifact unrelated to this
  ticket, left untouched (reformatting the world is a separate chore).
- Verified live on the KITE fixture (new binary installed; server
  restarted): dark — edit footer, board filters, palette input, ⋮ menu,
  and the inverted + New accent all readable; light — no regressions.
- `ticket sync` after: 45/45 clean (KITE poking left no data changes).
