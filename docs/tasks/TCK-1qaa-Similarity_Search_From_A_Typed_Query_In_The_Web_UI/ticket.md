---
id: TCK-1qaa

title: Similarity search from a typed query in the web UI

status: done
closed: 2026-11-24T14:58:53Z
status_changed: 2026-11-24T14:58:53Z

theme: search

release:

created: 2026-11-24T05:51:18Z

blocks: []

related: [TCK-9hkw, TCK-a22h]

parent:

rank:
---

# Description

## Why

There is no way for the human to search by meaning. `ticket similar` and the similar panel only start from an existing ticket; ⌘K and `ticket search` are word matches. `how do I jump to a ticket quickly` in ⌘K finds nothing, although TCK-jvaf is about that.

## Found

- The embedding engine ranks from a target ticket's stored vectors and never embeds a query (`crates/ticket/src/embed/similar.rs`). Query text has to be embedded at request time, or approximated with FTS (words joined by OR, ranked).
- The index is not in use on this machine: in TCK, BRL, AF and LEG `ticket index status` says the model is MISSING and 0 tickets are embedded. The similar panel is therefore running on its FTS fallback. Nothing in the UI offers to build the index, and writes never update it (GATE-3).

## Expected

- ⌘K (or a search page) takes a phrase and lists the closest tickets by meaning, marked as such, after the exact matches.
- Without an index it falls back to ranked word matches and says how to enable similarity.
- The index gets built and stays fresh without the human remembering to run `ticket index build`.

Default builds without the `embeddings` feature keep working (ADR 0002).


## Why the index is unused (2026-11-24)

- `just install` compiles the engine in (TCK-nym7), but building the index is a separate manual `ticket index build`, per project. Only TCK and BRL ever had one; the other projects have no embeddings tables.
- TCK's last build was 2026-08-29 (74 tickets) and BRL's 2026-08-31 (105). Every one of those rows is stale now: no ticket's revision matches its embedded revision.
- The model is gone from `~/.cache/ticket/models`. The home directory and `~/.cache` on this machine date from 2026-11-06, so it was most likely lost in a move to a new home (inferred, no log). Without the model, the API's similar falls back to FTS and the panel shows no notice of it (its index hint is only for a stale index).
- So: the fallback should be visible, a missing model should be one action to repair, and building should not be manual.
