# Spec — Drift detection and sync audit (warn-only)

Reference: SPEC §5.2.1 steps 1–2 (M1 subset: detect + refuse), Q-003 decision
(full auto-import is the M2 policy; M1 ships detection only).

## Pre-write guard

`mirror::regenerate` per file:

```
current = sha256(file bytes) if file exists else None
stored  = mirror_state.hash for path
if current != stored:            # hand-edited or deleted externally
    warn: "mirror drift: <path> was modified outside ticket (or deleted);
           not overwritten. Resolve with `ticket sync`."
    register drift record; skip write; mark command exit code 2
else:
    write new content; update mirror_state
```

Drift warnings accumulate across the three files; DB changes are already committed
(they are the truth) — the guard only protects the file side. Never rollback DB on
drift.

## `ticket sync` (M1 = audit)

For each non-deleted ticket (and `--all` for tombstoned):

- dir exists? → no: **missing** (regenerable: `--repair` allowed in M1 — writing a
  *missing* file can't destroy hand edits, so `sync --repair` creates missing
  files/dirs only).
- per file: hash vs `mirror_state` → **clean** / **drifted**; file absent → drifted
  (deleted).
- dir present but ticket purged/absent → **extra**.

Extra-dir detection: list `task_dir` children matching `^[A-Z][A-Z0-9-]*-\d{4}-`
prefix shape; anything else (user files like README.md) is ignored and never
touched. Report:

```
sync audit · TCK
  drifted:  1  docs/tasks/TCK-0042-…/ticket.md
  missing:  0 · extra: 0 · clean: 41
exit 2 (drift present)
```

`--json`: `{tickets:[{id, files:[{path, state}]}], counts:{…}}`.

## Exit codes

`0` clean (or repaired to clean) · `2` drift/missing/extra present · `1` operational
error. Agents branch on 2 → surface to human or wait for M2 import.

## Tests

- Hand-edit then mutate → DB committed, file untouched, exit 2, warning exact text.
- Delete a mirror file → drifted; delete whole dir → missing; `--repair` recreates
  only missing, never touches drifted.
- Extra dir after purge-without-dir-removal simulation; user files ignored.
