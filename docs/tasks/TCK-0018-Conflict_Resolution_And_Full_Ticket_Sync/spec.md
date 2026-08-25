# Spec — Conflict resolution and full `ticket sync`

Reference: SPEC §5.2.1 step 2c/3–4, Q-003 ("ask resolve if conflict").

## Conflict model

Recomputed, not stored: a conflict is any mirror file where
`file_hash != stored.hash` **and** `ticket.revision != stored.ticket_revision`.
The audit pass builds `Vec<Conflict { path, ticket, file_hash, db_revision }>`.

## Resolution commands

```
ticket sync --keep-file docs/tasks/TCK-0042-…/ticket.md   # import file over DB
ticket sync --keep-db  TCK-0042:*                        # regenerate those files
ticket sync --keep-file TCK-0042:spec.md                 # id-prefixed path form
```

- `--keep-file`: force path = TCK-0017's import without the DB-unchanged guard;
  parse failure → hard error (nothing applied). Transactional per file.
- `--keep-db`: guarded discard — write the canonical render **only after** the
  picker/flag explicitly said so; the discarded hand-edit content is preserved
  in `.ticket/lost+found/<id>-<basename>-<timestamp>.md` before overwrite
  (never-delete ethos; cleaned manually, `ticket sync` never prunes it).
- Path forms: exact relative path, or `<ID>:<basename>` / `<ID>:*` globs resolved
  against current conflicts. Unknown path → error listing candidates.
- Multiple flags compose; each names its side per path.

## TTY picker

For each conflict (no resolution flags given, stdout is a TTY):

```
⚠ conflict: docs/tasks/TCK-0042-…/ticket.md   (file edited + DB changed since)
--- file (hand edit)                       | --- ticket (DB)
+++ regenerate                             | +++ current
<unified diff, side by side pager if long>
keep [f]ile · keep [d]b · [s]kip
```

`dialoguer`-style prompt; diff via `similar` crate; long diffs paged (`less -R`
fallback plain). Non-TTY without flags for some conflict → after processing the
flagged ones, exit 2 printing, per remaining conflict, the exact two commands
(`--keep-file <path>` / `--keep-db <path>`).

## Full `ticket sync` flow

1. Audit all tickets (+`--all` incl. tombstoned): classify clean/drifted/missing/
   extra (TCK-0011 machinery).
2. Missing → repair (write; safe — nothing to lose).
3. Drifted → TCK-0017 logic: import or conflict-record.
4. Conflicts → flags applied / picker / listing.
5. Report summary + exit: `0` consistent · `2` conflicts remain · `1` error.

```
sync · TCK · 41 tickets
  imported: 2 · repaired: 1 · conflicts remaining: 1
  ⚠ docs/tasks/TCK-0042-…/ticket.md
      resolve: ticket sync --keep-file docs/tasks/TCK-0042-…/ticket.md
            or ticket sync --keep-db  TCK-0042:ticket.md
exit 2
```

`--json`: full classification arrays + suggested commands (machine-actionable —
the skill teaches agents to relay these to the human verbatim).

## Tests

- Three-way scenario matrix × both resolution sides, incl. parse-failure during
  `--keep-file` (nothing applied) and lost+found capture during `--keep-db`.
- Globs: exact, `:basename`, `:*`, unknown-path error text.
- End-to-end: hand-edit → CLI write → sync → resolve → sync = clean exit 0.
- Non-TTY listing exact command strings (golden).
