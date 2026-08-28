# Svelte UI framework landscape — research report (as of 2026-08-28)

Scope: is there a Svelte UI framework/component system the `ticket` SPA (Svelte 5 runes + TS + Vite 7, hand-rolled components, `tokens.css` design system, no Tailwind, ≤300 KB gz initial-JS gate) should adopt? This report is **verified facts only** — fit/recommendation is out of scope.

Method: every version, date, star count, license, peer-dependency range, and quote below was fetched on 2026-08-28 from the npm registry API, GitHub API, GitHub READMEs/releases/discussions, and official docs sites. Bundle-gz numbers come from bundlephobia where available (it fails for most Svelte packages); otherwise npm unpacked size + tree-shaking architecture are reported instead. Weekly downloads (dl/wk) from api.npmjs.org, week of 2026-08-28.

---

## 1. shadcn-svelte

- **What**: Svelte port of shadcn/ui — a CLI (`shadcn-svelte`) that copies styled component *source code into your repo*; you own and edit it. Not an npm runtime dependency.
- **Svelte 5**: Yes — v1.0 shipped June 2025 "after 11 months in pre-release (@next)" with full Svelte 5 (runes) + Tailwind v4 support ([v1.0 announcement](https://www.reddit.com/r/sveltejs/comments/1l6l16l/shadcnsvelte_v1_svelte_5_tailwind_v4_charts/)).
- **Maintenance**: Very active. npm CLI `shadcn-svelte` 1.5.1 published **2026-08-27** (yesterday); repo huntabyte/shadcn-svelte 9,063 stars, 126 open issues, last push 2026-08-27; 108.9K dl/wk.
- **License**: MIT.
- **Styling contract**: **Tailwind v4 required** (v3 docs forked to tw3.shadcn-svelte.com; [migration guide](https://shadcn-svelte.com/docs/migration/tailwind-v4)). Theme via CSS variables generated into a Tailwind `@theme` block. Built on **Bits UI** primitives (verified: Command component imports from `bits-ui`); forms via Formsnap, panes via Paneforge, toasts via **svelte-sonner** ([Sonner docs](https://shadcn-svelte.com/docs/components/sonner)).
- **Bundle weight**: No library runtime — only what you copy + `bits-ui` primitives + Tailwind CSS output (purge-based; only used utilities emitted). Bundle is app-shaped, not library-shaped.
- **A11y**: Inherits Bits UI's primitives (WAI-ARIA patterns) plus styled polish.
- **Best fit**: Teams that want pre-styled, editable components and are willing to standardize on Tailwind v4.
- **Red flags**: Hard Tailwind dependency — adopting it means adopting Tailwind v4 and its CSS-var token scheme alongside `tokens.css`. Component count is broad but opinionated (shadcn look); theming away from it is a design exercise. Kernel of the system is one maintainer (huntabyte) who also owns Bits UI — same-person concentration risk, mitigated by copy-paste ownership (code in your repo survives upstream stall).

## 2. Bits UI

- **What**: "The headless components for Svelte" — 41 unstyled, accessible component primitives, component-API style, written for Svelte 5 runes ([docs](https://www.bits-ui.com/docs)).
- **Svelte 5**: Yes — rewritten for Svelte 5 (v1), current line is v2; npm peer dep **`svelte: ^5.33.0`** (verified from registry). v2 announcement: [bits-ui.com](https://www.bits-ui.com/).
- **Maintenance**: Very active. **2.19.0 published 2026-08-20**; repo huntabyte/bits-ui 3,511 stars, 77 open issues, last push 2026-08-20; **1.06M dl/wk** (highest of any Svelte headless lib).
- **License**: MIT.
- **Component coverage (fetched docs list, 41)**: Accordion, Alert Dialog, Aspect Ratio, Avatar, Button, Calendar, Checkbox, Collapsible, Combobox, **Command** (cmdk-style), Context Menu, Date Field/Picker/Range, Dialog, **Dropdown Menu**, Label, Link Preview, Menubar, Meter, Navigation Menu, Pagination, PIN Input, **Popover**, Progress, Radio Group, Range Calendar, Rating Group, Scroll Area, **Select**, Separator, Slider, Switch, Tabs, Time Field/Range, Toggle, Toggle Group, Toolbar, **Tooltip**. **No Toast** — `bits-ui.com/docs/components/toast` returns 404 (use svelte-sonner or similar).
- **Styling contract**: None imposed. Docs: "Most components ship completely unstyled… No CSS resets, no design system assumptions. You bring the styles using standard class props or data-* attributes." Ideal for an existing token system. Dependencies (verified): `runed`, `esm-env`, `tabbable`, `svelte-toolbelt`, `@floating-ui/dom` — no CSS, no Tailwind.
- **Bundle weight**: npm unpacked 1,968 KB / 976 files — but per-component ESM, so you ship only imported primitives (+ ~8 KB gz @floating-ui/dom). No documented per-component gz numbers found.
- **A11y**: Core mission; WAI-ARIA-pattern primitives; date/time accessibility credited to React Spectrum.
- **Best fit**: Bring-your-own-design devtools that need battle-tested behavior (focus traps, portals, keyboard nav) without any style opinion.
- **Red flags**: Bus factor (huntabyte owns Bits, shadcn-svelte, runed, svelte-toolbelt). No Toast primitive. Data-attribute styling means writing every component's CSS yourself (your current situation, not a regression). Fast minor-version cadence — pinned dep needs occasional updates.

## 3. Melt UI (@melt-ui/svelte)

- **What**: Headless *builder/action*-API component library (pre-runes era), ancestor of Bits UI.
- **Status in 2026: effectively dormant.** Last npm release **0.86.6, 2025-03-28** (17 months ago); repo last push 2025-09-30; 4,182 stars; peer dep still `svelte ^3 || ^4 || ^5.0.0-next.118` (Svelte 5 support never stabilized). Maintainer status update ([Discussion #1238](https://github.com/melt-ui/melt-ui/discussions/1238), June 2024): maintainer cited burnout; pivot "all in on Runes" under a **new package**; framework-agnostic niche explicitly ceded: "other projects, such as Zag.js, have it covered!"
- **Successor**: the promised rewrite shipped as **`melt`** (npm, repo melt-ui/next-gen) — "The next generation of Melt UI. Built for Svelte 5", peer `svelte ^5.30.1`. But traction is low: latest 0.44.0 published **2026-01-04**, repo last push 2026-03-04, 328 stars, 9.9K dl/wk.
- **License**: MIT. **Bundle**: unpacked 1,139 KB (old) / 378 KB (next-gen). **A11y**: "Strict adherence to WAI-ARIA guidelines" (README).
- **Red flags**: Old package unmaintained; new `melt` is pre-1.0 with a fading release cadence and a tiny community relative to Bits. BothBits and Melt docs credit Melt as architecture-inspiration only — Bits v1+ does **not** depend on Melt (verified dependency list). Treat Melt as a lineage footnote, not a candidate.

## 4. Ark UI (Svelte) + Zag.js

- **What**: "Unstyled UI components for your design system" — 45+ components across React/Solid/Vue/Svelte, each framework binding a thin wrapper over Zag.js finite-state-machine logic. README (fetched): "Built on top of Zag.js state machines… perfect parity across React, Solid, Vue, and Svelte."
- **Svelte 5**: Yes. `@ark-ui/svelte` 5.24.0 (2026-08-22), peer **`svelte >=5.20.0`**; version train matches the React binding (parity confirmed by the shared version numbers).
- **Maintenance**: Very active. Ark repo (chakra-ui/ark) 5,361 stars, only 7 open issues, pushed 2026-08-25; Zag.js (chakra-ui/zag) 5,197 stars, 22 open issues, pushed **2026-08-28** (today). Corporate backing: "A project by Chakra Systems" (the Chakra UI team).
- **License**: MIT (both).
- **Styling contract**: Fully unstyled; homepage: "Bring your own CSS — Panda, Tailwind, CSS-in-JS, or plain stylesheets." Styling hooks via data-attributes/CSS vars per component docs. Dependencies are many granular `@zag-js/<component>` packages (verified) — tree-shaken per import.
- **Bundle weight**: `@ark-ui/svelte` unpacked 1,410 KB / 1,945 files (per-component imports; no authoritative gz figures published).
- **A11y**: Strongest claim of the field: "WCAG compliant components tested with real assistive technologies out of the box" (README). State machines make keyboard/focus behavior deterministic.
- **Best fit**: Multi-framework teams or design-system builders who want machine-verified interaction logic.
- **Red flags in a Svelte context**: Svelte binding is the smallest community of the four (13.6K dl/wk vs Bits' 1.06M) — fewer Svelte-specific issue reports/examples; abstraction layer (Svelte → Zag) adds indirection for a single-framework app; Zag.js API is ported across frameworks, sometimes feeling non-idiomatic in Svelte.

## 5. Skeleton v3 → v5

- **What**: "Adaptive design system powered by Tailwind CSS" — Tailwind design tokens/utility classes plus a thin framework-specific component layer (`@skeletonlabs/skeleton-svelte` / `-react`) built on **Zag.js** (verified: skeleton-svelte's npm deps are all `@zag-js/*` packages).
- **Svelte 5**: Yes. v3.0 shipped March 2025 (beta Nov 2024) with Svelte 5 + Tailwind v4 ([v3 announcement](https://www.reddit.com/r/sveltejs/comments/1j8zvlj/skeleton_v30_is_here_selfpromo/)); current skeleton-svelte peer deps **`svelte ^5.40.0` + `tailwindcss ^4`** (npm-verified).
- **Version history**: v3 (2025-03) → v4 line through 4.15.2 (2026-04-13) → **v5.0.0 2026-07-17**, 5.0.1 2026-08-19 (5.0 = major-sync release + [migration script](https://github.com/skeletonlabs/skeleton/releases/tags/skeleton@5.0.0)).
- **Maintenance**: Healthy. Repo 6,047 stars, 35 open issues, pushed 2026-08-27; skeleton-svelte 41.2K dl/wk. Maintained by SkeletonLabs team (multiple maintainers).
- **License**: MIT.
- **Styling contract**: **Tailwind v4 required**; design system = Skeleton token classes/themes (CSS-var based) on top of Tailwind. Components are semi-styled (opinionated look, themeable).
- **Bundle weight**: skeleton-svelte unpacked 513 KB; plus the Tailwind CSS package `@skeletonlabs/skeleton` 5.0.1.
- **A11y**: Delegated to Zag.js underneath.
- **Best fit**: Green-field apps happy to outsource both tokens and component look to a Tailwind design system.
- **Red flags**: Two major bumps in ~16 months (v3→v4→v5) — migration churn; design language would fight `tokens.css`; Tailwind required. v5.0.0's release notes are thin ("enter pre release" + migration script), signaling the versioning is package-orchestration, not features.

## 6. Flowbite Svelte

- **What**: Styled Tailwind component library from Themesberg (Flowbite design language).
- **Svelte 5**: Yes — current v1 line peers **`svelte ^5.40.0` + `tailwindcss ^4.1.4`** (npm-verified). v1.33.1 (2026-04-07); **v2.0.0-next** pre-releases exist (v2.0.0-next.14, 2026-04-02).
- **Maintenance**: Moderate. 2,781 stars, 45 open issues, last push 2026-06-27 (2 months before report date); 78.9K dl/wk. Commercial company behind it (Themesberg).
- **License**: MIT.
- **Styling contract**: Tailwind + Flowbite's design system; semi-styled components.
- **Bundle weight**: unpacked 1,318 KB; runtime deps include `flowbite`, `apexcharts`, `tailwind-variants`, `@floating-ui/dom`, `date-fns` (verified) — a heavier tree than headless rivals.
- **A11y**: Reasonable, component-level; not a headline claim with third-party AT testing.
- **Best fit**: Marketing-site/dashboard-style apps wanting a pre-made look fast.
- **Red flags**: Fixed design language (opposite of `tokens.css`); Tailwind required; v2 migration pending; slower cadence in mid-2026.

## 7. Svelte Material UI (SMUI)

- **What**: Material Design (M2-style) component library for Svelte, by hperrin. Independent implementation; v9 removed Google's `@material` package dependencies (README MIGRATING note: "No more '@material' packages").
- **Svelte 5**: Yes — README (fetched from master): "**SMUI v8 and higher requires Svelte 5**" (v7 = last Svelte 4 line). v9.0.3 published 2026-08-04.
- **Maintenance**: Alive but low-velocity. 3,442 stars, 72 open issues, last push 2026-08-04; meta-package just 4.7K dl/wk. Single primary maintainer.
- **License**: Apache-2.0.
- **Styling contract**: Material Design CSS shipped per `@smui/*` package; theming via Material CSS variables. Material's design language is fixed; making it look like `tokens.css` is an uphill fight.
- **Bundle weight**: Meta-package aggregates dozens of `@smui/*` packages; per-component imports, but each carries Material's CSS/JS styling machinery.
- **A11y**: Material's built-in a11y patterns.
- **Best fit**: Apps that specifically want Material Design.
- **Red flags**: Design lock-in; one maintainer; smallest mindshare of the styled options; Material 2 aesthetic is dated.

## 8. daisyUI

- **What**: Tailwind CSS plugin adding semantic component class names (`btn`, `card`) — **pure CSS, zero JavaScript** ("Pure CSS. No JS dependency. Framework agnostic." — daisyui.com).
- **Svelte 5**: Trivially yes (framework-agnostic CSS); current v5 line (5.7.22, 2026-08-24) is built for Tailwind v4 (`@plugin "daisyui"`). v5 released early 2025.
- **Maintenance**: Excellent. 42,223 stars (biggest repo in this report), 34 open issues, pushed 2026-08-24; 988K dl/wk; single extremely consistent maintainer (saadeghi) since 2020.
- **License**: MIT.
- **Styling contract**: Tailwind plugin; themes via CSS variables; you supply all behavior/markup.
- **Bundle weight**: Full CSS is ~50 KB gz / 303 KB min before purge (bundlephobia); purge/tree-shaking cuts it to used components. Zero JS.
- **A11y**: **None provided** — no JS means no focus management, no keyboard handling, no ARIA wiring; dialogs/dropdowns are your problem (native `<dialog>`-style workarounds).
- **Best fit**: Layering a quick consistent look over markup you already control, where interaction logic already exists elsewhere.
- **Red flags**: Solves only the styling half; would impose its token/theme system over `tokens.css`; for `ticket`'s keyboard-first interactions it adds styling but none of the hard parts.

## 9. Svelte Headless UI (port of Tailwind Labs' Headless UI)

- **Status: dead / not viable.** Two unrelated projects share the space:
  - `rgossiaux/svelte-headlessui` — the well-known port (1,793 stars): **last push 2024-03-31** (2.5 years stale), npm peer deps never left `svelte ^3 || ^4` era. Effectively abandoned; upstream Headless UI remains React/Vue only with no official Svelte support.
  - `captaincodeman/svelte-headlessui` — different, dependency-free package owning the bare npm name `svelte-headlessui`: 0.0.46 published **2025-01-26**, repo last push same day, 590 stars, 4.9K dl/wk. Peer supports `svelte ^4 || ^5`, but still 0.0.x and dormant 19 months.
- Neither is a credible dependency for new work in 2026.

## 10. Adjacent specialists (pair-with-any-framework layer)

- **svelte-dnd-action** (kanban DnD): 0.9.79 (2026-08-21), MIT, 2,123 stars, **312.6K dl/wk**, zero deps, unpacked 405 KB. Works with Svelte 5 — issue tracker shows active Svelte 5-era fixes ("Rendering issue in Svelte 5.43.8 and beyond", closed 2026-08-01). README claims: nested dnd-zones (Trello-style), touch + keyboard support, "Fully accessible (beta) — keyboard support, aria attributes and assistive instructions for screen readers". Red flags: README pre-requisites line still says "svelte-3 (>=3.23.0)" (stale wording); single maintainer (isaacHagoel); 0.9.x forever.
- **@neodrag/svelte** (drag action): 2.3.3 (2025-06-18), MIT, 2,450 stars (monorepo pushed 2026-08-10), 11K dl/wk, 33 KB unpacked, zero deps, multi-framework consistent API. Stable/feature-complete — low release cadence is maturity, not neglect.
- **@tanstack/svelte-virtual** (list virtualization): 3.13.36 (2026-08-18), MIT, 80.8K dl/wk. Official TanStack Virtual adapter (repo description lists Svelte alongside React/Solid/Vue); 9 KB unpacked wrapper over `@tanstack/virtual-core`. Headless — pairs with any UI choice.
- **Command palette (cmdk-style)**: **no separate library needed in 2026** — Bits UI v2 ships a first-party `Command` primitive (verified in component list), and shadcn-svelte's `Command` component is a styled wrapper over it (verified: imports `Command as CommandPrimitive` from `bits-ui`, plus a `<Command.Dialog>` palette variant). This is the direct answer to cmdk for Svelte.
- **Floating positioning**: `@floating-ui/dom` 1.8.0 (2026-07-11), MIT, ~8.2 KB gz (bundlephobia) — actively maintained, and already a transitive dep of Bits/Ark/Melt/Flowbite. Standalone Svelte wrapper `svelte-floating-ui` 1.6.2 (2025-03-28, 178 stars, 98.6K dl/wk — long tail of older installs) is low-cadence; if not adopting a headless lib that embeds Floating UI, prefer calling `@floating-ui/dom` directly or via Bits' positioning utilities.
- **Honorable mentions** (footnote-level in 2026 roundups): `svelte-ux` (techniq, 1.0.11, 2026-08-20 — data-driven components/charts, Svelte 3/4/5), SVAR Svelte (enterprise grid/gantt widgets), AgnosUI (framework-agnostic headless), Kampsy-ui (new Tailwind-styled, Vercel-Geist-inspired). None approaches the Bits/shadcn ecosystem's momentum ([2026 roundup](https://cssauthor.com/svelte-5-ui-libraries/)).

---

## Decision factors for `ticket`

(Dense devtool, keyboard-first, custom board/palette/comments, tokens.css design system, strict gz budget, single-binary embed, one maintainer + coding agents.)

1. **Styling contract vs tokens.css**: The repo has a hand-rolled token system and **no Tailwind**. Bits UI and Ark UI impose zero styling (class props + data-attributes) and map 1:1 onto tokens.css. shadcn-svelte, Skeleton, Flowbite, and daisyUI all **require Tailwind v4** — adoption means introducing Tailwind and reconciling its generated CSS-var theme with tokens.css. SMUI requires Material's design language. This is the single biggest architectural fork in the decision.
2. **300 KB gz initial-JS gate** (currently ~89 KB used): headless libraries are pay-per-component (you import only Dialog/Dropdown/Command/Tooltip/etc.); shadcn-svelte adds no library runtime at all (source in repo); daisyUI adds CSS-only weight (~50 KB gz unpurged). None of the candidates structurally threatens the gate; measured per-component gz numbers are simply not published by any of them — a fit study should measure a real import set.
3. **Keyboard-first interaction set**: the app's needs are exactly: command palette (Bits `Command` is a first-party cmdk equivalent — no specialist needed), dropdown menus, dialogs, popovers, tooltips, select/combobox. All of Bits (41 components), Ark (45+), and Zag cover these with WAI-ARIA patterns; Bits/Ark/Skeleton/Zag are under daily-maintenance-grade commit cadence as of this week. daisyUI covers none of the interaction half.
4. **Toast gap**: Bits UI has no Toast primitive (docs 404 verified); the ecosystem convention is svelte-sonner (what shadcn-svelte uses). Whatever is chosen, toasts are a separate small dependency or stay hand-rolled.
5. **Custom board (pointer DnD) and anchored-comment doc**: svelte-dnd-action is the only mature Svelte-native DnD option and is demonstrably Svelte-5-current (Aug 2026 fixes); @neodrag covers drag handles; @tanstack/svelte-virtual is ready if task lists grow. These are orthogonal to the framework choice and can be adopted independently.
6. **Single-binary embed, committed dist, one maintainer + coding agents**: shadcn-svelte's copy-paste model puts component source in-repo (agent-editable, no upstream churn, survives maintainer exit) at the cost of the Tailwind adoption; headless (Bits/Ark) keeps a small pinned runtime dep but leaves all component code as the app's own. Melt's builder API is the least component-like and its ecosystem is winding down.
7. **Maintenance concentration**: Bits + shadcn-svelte + runed + svelte-toolbelt are effectively one person (huntabyte); Ark/Zag have corporate backing (Chakra Systems); Skeleton has a small team; SMUI and svelte-dnd-action are single-maintainer. All copy-paste/own-your-source models reduce the blast radius of upstream stalls.

## Landscape verdict table

| Library | Svelte 5 runes | Maintenance (last release / push) | A11y | Weight | Styling contract | Fit notes for `ticket` |
|---|---|---|---|---|---|---|
| **shadcn-svelte** 1.5.1 | Yes (since v1.0, 2025-06) | 2026-08-27 / 2026-08-27 — excellent | Bits-based + polish | No runtime; purge-based TW CSS | **Tailwind v4 required** | Copy-paste ownership; forces Tailwind adoption; palette via Command |
| **Bits UI** 2.19.0 | Yes (peer ^5.33) | 2026-08-20 / 2026-08-20 — excellent (1.06M dl/wk) | Core mission, WAI-ARIA | Per-component ESM + @floating-ui/dom | None — class props + data-attrs | Full coverage incl. Command; no Toast; zero styling opinions |
| **Melt UI** (@melt-ui/svelte 0.86.6) | Never stabilized (peer: 5.0.0-next) | Dormant: 2025-03-28 release; successor `melt` fading (2026-01) | WAI-ARIA | 1,139 KB unpacked | None (builder API) | Lineage footnote; not a candidate |
| **Ark UI (Svelte)** 5.24.0 | Yes (peer >=5.20) | 2026-08-22 / 2026-08-25 — excellent, corporate | "WCAG tested with real AT" | Per-component via many @zag-js/* pkgs | None — bring your own | Smallest Svelte community (13.6K dl/wk); ported-API feel |
| **Zag.js** 1.43.x | Yes (via Ark) | Pushed 2026-08-28 | Machine-driven a11y | Granular packages | None | Engine under Ark/Skeleton; not used directly |
| **Skeleton** 5.0.1 (svelte 5.0.1) | Yes (peer ^5.40) | 2026-08-19 / 2026-08-27 — healthy | Via Zag | 513 KB unpacked + TW CSS | **Tailwind v4 + Skeleton tokens** | 2 majors in 16 months; design system would fight tokens.css |
| **Flowbite Svelte** 1.33.1 | Yes (peer ^5.40, TW ^4.1) | 2026-04-07 / 2026-06-27 — moderate; v2-next pending | Component-level | 1,318 KB unpacked; heavy deps | Tailwind + Flowbite design | Pre-made look; wrong direction for custom tokens |
| **SMUI** 9.0.3 | Yes (v8+ requires Svelte 5) | 2026-08-04 — alive, slow, 1 maintainer | Material patterns | Per-@smui/* pkg + Material CSS | Material Design | Design lock-in; dated M2 look |
| **daisyUI** 5.7.22 | N/A (CSS) | 2026-08-24 — excellent (42.2K stars) | **None (no JS)** | ~50 KB gz CSS unpurged, 0 JS | Tailwind plugin, CSS vars | Styles only; no interactions; token overlap |
| **svelte-headlessui** (both ports) | captaincodeman: ^4\|\|^5; rgossiaux: no | Dead: 2025-01 / 2024-03 resp. | Upstream-grade | — | None | Not viable |
| **svelte-dnd-action** 0.9.79 | Yes (Aug 2026 Svelte 5 fixes) | 2026-08-21 — active | Keyboard + ARIA (beta) | 405 KB unpacked, 0 deps | None (action) | Kanban-ready (nested zones); README version note stale |
| **@neodrag/svelte** 2.3.3 | Yes (peer 3/4/5) | 2025-06 release; repo push 2026-08 — stable/mature | N/A (pointer) | 33 KB unpacked, 0 deps | None (action) | Fine for drag handles |
| **@tanstack/svelte-virtual** 3.13.36 | Yes (peer 3/4/5) | 2026-08-18 — excellent | N/A | 9 KB wrapper | None | Official adapter; adopt if lists grow |
| **Bits Command / shadcn Command** | Yes | Rides Bits/shadcn cadence | cmdk-equivalent keyboard model | Part of above | None / TW | Solves the palette without a specialist |

### Sources (primary, all fetched 2026-08-28)

- npm registry API: packages `bits-ui`, `shadcn-svelte`, `@melt-ui/svelte`, `melt`, `@ark-ui/svelte`, `@zag-js/svelte`, `@skeletonlabs/skeleton(-svelte)`, `flowbite-svelte`, `svelte-material-ui`, `daisyui`, `svelte-headlessui`, `svelte-dnd-action`, `@neodrag/svelte`, `@tanstack/svelte-virtual`, `svelte-floating-ui`, `@floating-ui/dom`, `svelte-ux` (versions, publish dates, peer deps, dependency lists, unpacked sizes, licenses, repositories)
- api.npmjs.org downloads (last-week), 2026-08-28
- GitHub API: huntabyte/bits-ui, huntabyte/shadcn-svelte, melt-ui/melt-ui, melt-ui/next-gen, chakra-ui/ark, chakra-ui/zag, skeletonlabs/skeleton, themesberg/flowbite-svelte, hperrin/svelte-material-ui, rgossiaux/svelte-headlessui, captaincodeman/svelte-headlessui, isaacHagoel/svelte-dnd-action, PuruVJ/neodrag, TanStack/virtual, saadeghi/daisyui (stars, issues, pushes, releases)
- https://www.bits-ui.com/docs (component list, styling contract, Melt acknowledgment); https://www.bits-ui.com/docs/components/toast (404 — no Toast)
- https://shadcn-svelte.com/docs/components/command ; https://shadcn-svelte.com/docs/components/sonner ; https://shadcn-svelte.com/docs/migration/tailwind-v4 ; https://www.reddit.com/r/sveltejs/comments/1l6l16l/ (v1.0)
- https://github.com/melt-ui/melt-ui/discussions/1238 (status update); raw READMEs: hperrin/svelte-material-ui (Svelte 5 statement), isaacHagoel/svelte-dnd-action, melt-ui/melt-ui, chakra-ui/ark (Zag parity + AT-testing claims)
- https://daisyui.com/ (v5, pure-CSS claims); https://ark-ui.com/ (45+ components, frameworks); https://www.skeleton.dev/ ; Skeleton v5.0.0 release notes; bundlephobia API (@floating-ui/dom, daisyui)
- Roundup context: https://cssauthor.com/svelte-5-ui-libraries/ ; https://sveltekitui.com/blog/bits-ui-vs-melt-ui/
