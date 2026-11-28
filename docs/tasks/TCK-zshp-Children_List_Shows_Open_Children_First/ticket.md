---
id: TCK-zshp

title: Children list shows open children first

status: doing
closed:
status_changed: 2026-11-28T05:46:21Z

theme:

release:

created: 2026-11-28T05:45:34Z

blocks: []

related: []

parent:

rank: 131072
---

# Description

On a parent's detail page and peek, the Children group lists open children first, then done/canceled ones; each part keeps the wire's `(created_at, id)` order. With many children (e.g. 116/124 done) the fold after five otherwise shows only finished work.

UI-only: `openChildrenFirst` in `spa/src/lib/parents.ts`, used by `RelationsPanel.svelte`. API/CLI order unchanged.
