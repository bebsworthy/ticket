# Spec — Mirror auto-import

Reference: SPEC §5.2.1 (engine steps 1–3), Q-003 (auto-import if no conflict),
Q-034 (questions.md never imported).

## Parsers

`parse_ticket_md(bytes) -> Result<ParsedTicketMd>`:

1. Reject BOM-import confusion by canonicalizing newline first (TCK-0005 rules).
2. Frontmatter: must start `---\n`; scan to next `\n---\n` (or EOF → parse error
   "unterminated frontmatter"). Body after it.
3. YAML strict (`serde_yaml`): known keys only (`id, title, status, theme, release,
   created, modified, closed, revision, blocks, related, deleted`); unknown key →
   `Err(line n)` (strictness is the guard against silently dropping human edits).
   `id` must match the directory's ID (mismatch → conflict, catches moved files).
4. Body: optional `# Description` heading (first occurrence, exact H1) — content
   after it; heading absent → whole body is the description (tolerant read).

`parse_spec_md`: canonicalize; entire bytes are the spec. (No markers.)

## Decision logic (replaces TCK-0011's warn-only skip)

```
file_hash == stored.hash          → clean → regenerate normally
file changed:
  ticket.revision == stored.ticket_revision
      → DB untouched since generation → IMPORT:
          parse → validate → apply via standard mutation helpers
          (title→CRUD, status/theme/release→update, description/spec→content set)
          → regenerate files → report "imported: <path> (2 fields, desc)"
  ticket.revision != stored.ticket_revision
      → CONFLICT → record {path, file_hash, db_rev} → defer to TCK-0018
parse error                        → CONFLICT (message with line/col)
```

Crash-ordering subtlety: `stored.ticket_revision` is written in the same
transaction as the DB mutation, *before* the file write lands. A crash between
them ⇒ revision differs while the file is actually clean-hand-editable — the
guard's `file_hash == stored.hash` check runs first, so the normal regenerate
heals it. Covered by a dedicated test.

## Apply rules

- Import applies **only** diffs (field-by-field compare parsed vs DB); unchanged
  fields untouched (protects against parser normalization noise).
- Imported mutations run the full normal pipeline: `modified_at=now`, recompute
  hashes/revision, FTS reindex, comment re-anchoring (TCK-0014) when desc/spec
  changed, mirror regen last (converges to canonical bytes).
- `blocks`/`related` frontmatter arrays: **read-only rendering** in v1 — import
  does not modify links (link edits via CLI/web only; documented in the generated
  frontmatter order comment? no — documented in SPEC §5.2.1 narrow-surface note
  and help). Prevents half-edited link lists from restructuring the graph.
- Same rules for `spec.md` (content-only import).
- Batch: `ticket sync` walks all tickets applying the logic; single-op path
  (any CLI command hitting a drifted file) imports that file first, then
  proceeds — the op's own regen lands after (SPEC §5.2.1 step 2).

## Output

`imported: docs/tasks/TCK-0042-…/ticket.md · title, status changed · desc 120→96 lines`

Exit code: import success = 0; conflicts found anywhere in the invocation → 2
(composable with TCK-0018 flags).

## Tests

- Matrix: clean / hand-edit+db-clean (import) / hand-edit+db-dirty (conflict) /
  unparsable (conflict, byte-preserved) / stale-revision-crash healing.
- Strictness: unknown frontmatter key, wrong types, unterminated frontmatter,
  id/dir mismatch — all conflicts with precise messages.
- Idempotence: import → regen → re-audit = clean; FTS and `questions.md` reflect
  imported desc changes; re-anchoring ran on imported desc change.
