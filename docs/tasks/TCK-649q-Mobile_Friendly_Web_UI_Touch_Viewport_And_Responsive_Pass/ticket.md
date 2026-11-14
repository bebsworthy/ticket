---
id: TCK-649q
was: TCK-0078

title: 'Mobile-friendly web UI — touch, viewport, and responsive pass over the SPA'

status: done
closed: 2026-08-29T13:35:12Z
status_changed: 2026-08-29T13:35:12Z

theme: web-ui

release:

created: 2026-08-29T10:09:43Z

blocks: [TCK-vrm8]

related: []

parent:

rank:
---

# Description

Complete mobile-readiness analysis of the SPA (static audit of every
route/component + a live KITE probe at iPhone 13 viewport, screenshots
in the session log) and the work plan to make the web UI usable on
phones. Headline findings: touch scrolling is captured (and killed) by
the board's drag layer (`touch-action: none` on every card), the shell
header overflows 390px hiding the nav + theme toggle, the command
palette and help sheet are keyboard-only to open, tap targets are
~22px, and `ticket serve` is loopback-only so a phone cannot even reach
the UI without a tunnel. Spec carries the full findings inventory
(F1–F16), requirements, and test plan. All four questions ruled
2026-08-29 (q-000013–16): SPA-only scope verified by desktop emulation,
lanes stay with touch scrolling fixed, kebab Move-to… is the touch
move path, coarse-pointer-only palette/help buttons. Real-device serve
access split to TCK-vrm8 (blocked by this ticket).
