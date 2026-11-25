---
id: TCK-xm9z

title: New tickets get letters-only ids

status: done
closed: 2026-11-25T10:58:42Z
status_changed: 2026-11-25T10:58:42Z

theme: core

release:

created: 2026-11-25T00:19:01Z

blocks: []

related: [TCK-f8z6]

parent:

rank:
---

# Description

Decided on TCK-f8z6 (q-hs27jn6, option 2; ADR 0005 §3.2).

New suffixes use the 22 letters of the current alphabet (`TCK-mapks`). The generator, `suffix_len`, SPEC §4.1 and tests change; the id shape, parsers, older binaries and existing ids do not, and nothing migrates.

Four letters fit the capacity rule up to 342 tickets, then 5. Old ids and aliases keep working; two forms mix from now on.
