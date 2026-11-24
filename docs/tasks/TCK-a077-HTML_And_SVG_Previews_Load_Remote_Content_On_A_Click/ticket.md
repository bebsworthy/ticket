---
id: TCK-a077

title: HTML and SVG previews load remote content on a click

status: done
closed: 2026-11-24T13:28:58Z
status_changed: 2026-11-24T13:28:58Z

theme: web-ui

release:

created: 2026-11-24T04:57:12Z

blocks: []

related: [TCK-4wqq, TCK-97s7]

parent:

rank:
---

# Description

## Problem
TCK-4wqq and TCK-97s7 shipped with the default of their open questions: an HTML or SVG asset never loads anything remote. A mockup that links a CDN stylesheet, a web font or a remote image shows unstyled.

## Decided (2026-11-24)
Click to load, like remote images in markdown (q-9tnevh7 on TCK-4wqq, q-xe88nre on TCK-97s7). The preview stays blocked until the human clicks "Load remote content"; scripts never run either way. The choice lasts for that page session.
