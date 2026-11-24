---
id: TCK-43rm

title: A debug build must not migrate the live tracker by accident

status: done
closed: 2026-11-24T18:51:25Z
status_changed: 2026-11-24T18:51:25Z

theme: core

release:

created: 2026-11-24T18:47:41Z

blocks: []

related: []

parent:

rank:
---

# Description

## Why

On 2026-11-24 an agent ran `target/debug/ticket task <ID>` from the repo root, a plain read. Opening the database ran the pending migrations, and the live tracker went from schema 22 to 27: the installed binary could no longer open it. Three agents had run that binary there before, against a written rule.

## Wanted

A debug build refuses to migrate the database of the checkout it was built in. `TICKET_DEV_MIGRATE=1` lets it. Release builds, other projects and a new database are not affected.

**Done when:** the refusal writes nothing, a test covers it, and AGENTS.md says so.
