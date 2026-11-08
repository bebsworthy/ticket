---
id: TCK-0102
title: 'Fresh-DB ID reuse renames a committed ticket''s directory (worktree corruption)'
status: done
theme: mirror-sync
release:
created: 2026-10-22T19:32:19Z
modified: 2026-10-23T04:31:06Z
closed: 2026-10-23T04:31:06Z
status_changed: 2026-10-23T04:31:06Z
history:
- todo@2026-10-22T19:32:19Z
- done@2026-10-23T04:31:06Z
revision: 85bd4ce6250e561d
blocks: []
related: [TCK-0103, TCK-0104]
parent:
---

# Description

A fresh `.ticket/ticket.db` over an already-populated task dir re-issues existing ids and hijacks their mirror directories. The common trigger is a git worktree: `.ticket/*.db*` is gitignored, so a new worktree has `config.toml` and the full `docs/tasks/` tree but no database; `Store::open` (`store/mod.rs:117`) silently creates an empty one.

## Repro (hermetic, KITE)

1. Main checkout: `ticket init KITE`, create Alpha/Beta/Gamma (KITE-0001..0003), commit.
2. `git worktree add ../wt -b feature && cd ../wt`
3. First command: `ticket task new Delta` → prints **KITE-0001**.
4. `git status`: `R docs/tasks/KITE-0001-Alpha/* -> docs/tasks/KITE-0001-Delta/*` (staged `git mv`); `ticket.md` still holds Alpha's frontmatter and is reported as a conflict ("no recorded generation state").
5. `ticket sync --keep-db KITE-0001:*` would archive Alpha to lost+found and overwrite it with Delta; merging the branch renames Alpha's directory on main.

(`ticket sync` run *first* in the worktree adopts everything and floors the counter correctly — the bug is that nothing forces or performs that bootstrap.)

## Root cause

- `next_id` (`store/tickets.rs:~765-780`) only guards against existing **DB rows**; it never consults the task dir.
- `locate_ticket` (`mirror/mod.rs:154`) falls back to `scan_owned_dirs` when there are no `mirror_state` rows, so a brand-new ticket claims any existing `<ID>-*` directory and `rename_dir` `git mv`s it to the new slug.

## Fix direction

- Allocation floors the counter at the highest `<ID>-*` directory number in the task dir (cheap: one readdir; reuse `sync::ticket_dir_id`).
- A freshly created ticket must never adopt an existing directory through the fs-scan fallback — if `<ID>-*` already exists on disk at creation, that is an error, not a rename.
- Bootstrap: when the DB is newly created (or empty) and the task dir contains adoption-shaped directories, either auto-run the adoption pass before the first command, or refuse mutations with a "run `ticket sync` to adopt N existing tickets" hint. Reads (`ticket list`) on such a DB should also warn rather than silently return 0 rows.

## Tests

Regression in the hermetic suite: init + 3 tickets, copy `config.toml` + task dir into a fresh root (no DB), `task new` → must yield id 0004 (or refuse), and no directory is renamed. Run `scripts/e2e-loop.sh` (touches mirror behavior).

Found during the worktree review (see related tickets for duplicate-id sync and worktree project resolution).
