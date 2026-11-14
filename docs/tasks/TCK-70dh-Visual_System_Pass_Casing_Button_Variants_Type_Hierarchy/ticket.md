---
id: TCK-70dh
was: TCK-0101

title: 'Visual system pass — casing, button variants, type hierarchy, color, dead tokens'

status: done
closed: 2026-10-22T21:12:46Z
status_changed: 2026-10-22T21:12:46Z

theme: web-ui

release:

created: 2026-10-22T19:21:58Z

blocks: []

related: [TCK-0xng, TCK-8et9, TCK-bxn7]

parent:

rank:
---

# Description

UX/UI review findings for the SPA's visual system (2026-10-22 review): the cross-cutting pieces every screen draws from (`spa/src/design/tokens.css` and shared components).

## Casing
- Copy mixes lowercase (`metadata`, `find`, `group`, `close`, `create`) with Title Case (`Description`, `Copy brief`, `Cancel`, `Create`). Pick sentence case for buttons, headings and labels, everywhere.

## Buttons
- At least four ad-hoc styles (filled blue, outline, ghost text, filled gray `+ add`). Define primary / secondary / ghost / danger as shared classes or a component and migrate call sites.

## Type & hierarchy
- The 11/12/14/16px scale is tight and section headings are hard to tell from field labels. Introduce a distinct section-label style (e.g. small uppercase, muted, letter-spaced) and one page-title size.

## Color
- `--tk-status-doing` amber reads brown in light mode; re-tune for both themes (it's also the `--tk-comment` alias).
- Theme chips: colored vs uncolored themes look like two different components. Ensure every chip has a color (pairs with the themes-page auto-color item).

## Cleanup
- `--tk-priority-*` tokens are still in `tokens.css` although priority was removed in 0.5 (TCK-4ra7). Delete them.
