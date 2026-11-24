Slice of TCK-1re7. Written 2026-11-24 from a read of the code at 458251f. Paths are under `crates/ticket/src/` unless they start with `spa/`. Line numbers move.

## Storage and hashes
- Next schema version (23 today): `ALTER TABLE tickets ADD COLUMN report TEXT NOT NULL DEFAULT ''` and `report_hash TEXT NOT NULL DEFAULT '<doc_hash of "">'`. A test pins the default to `doc_hash("")`.
- `model::Ticket` gains `report` and `report_hash`; every ticket `SELECT`/`INSERT`/`UPDATE` in `store/` carries them (`store/mod.rs:355`, `store/tickets.rs`, the adoption insert).
- `hashes::recompute_hashes` canonicalizes the report too. `hashes::revision` appends `0x1e` + `report_hash` **only when the report is non-empty** (the `assignee` rule), so no stored revision moves. `0x1e`, not `0x1f`: it cannot be confused with the assignee part.
- `ContentTarget::Report` (`store/tickets.rs:333`): `as_str` and `parse` `report`, `document` → `ticket.report`. `set_ticket_content_expecting` gains its arm and all three update `report_hash`.

## Commands
- `ticket task <ID> report [get|set|append] [--allow-empty]`: `content_with`, unchanged semantics (empty-input guard, re-anchor, one-line summary, artifact hint). `report patch` comes with TCK-0acv or, if that lands first, here.
- `ticket task <ID> report template`: read-only like `question template`. Prints raw `ticket task <ID> report set <<'EOF'` … `EOF` around the agreed template (TCK-1re7, `assets/report-template.md`, byte for byte). `--json`: `{ticket, template}`.
- `task <ID>`: a `## Report summary` section (`<n> lines · hash <8>`) after the spec summary, only when the report is non-empty. `--json` always carries `report` and `report_hash`.
- `task <ID> edit` is unchanged (description only).
- API: `GET|PUT /tasks/{id}/report`, `POST …/report/append`, mirroring `spec` (`server/api.rs:118`).

## Search
- FTS source and scope `report` (`search.rs`, `store/fts.rs`), ordered after `spec`. `fts` has no CHECK, so no migration. Column filter `report:` in queries.
- **Not embedded:** `embeddings.source` has a CHECK, and reports would pull `similar` away from what a ticket is about. A report change still re-embeds the ticket, because the revision moves.

## Mirror
- File `report.md`, rendered verbatim like `spec.md`. `MIRROR_FILES` becomes 5 entries with `report.md` **last** (positions are indices: the `[FileAudit; 4]` arrays in `sync/` and `import::static_conflicts` become 5). Also in `REGRESSION_TRACKED`.
- **Presence:** written when the report is non-empty, or when the file or a `mirror_state` row exists. Ticket never deletes it: a cleared report leaves an empty file. Otherwise clearing a report here would reach another clone as a deleted file, which is a conflict. Absent with an empty report and no row is normal: not `missing` in the audit, not created by `repair_missing_files`.
- **First import (the trap):** today a present file with no recorded row is a conflict (`no recorded generation state`, `import.rs:1058`). Every clone meets this the first time it pulls a report. Rule: for `report.md` with no row and an **empty** database report, import. With a non-empty database report, the conflict stays.
- Adoption reads `report.md` when present (`import.rs:2415` pattern).
- `checkout::check_pass` walks recorded rows only, so a pulled first report would stay invisible until that ticket's next mutation. It also stats `report.md` beside each `ticket.md` row when no report row exists, and counts a present one as drift.
- Missing with a recorded row: the existing `deleted while its generated hash is recorded` conflict. While imports are paused (an older branch), hold it like other drift, so nothing on that branch is rewritten.
- Generalize rather than copy: `decide_drifted_file`, `apply_spec_md` and `DriftDecision::ImportSpecMd` take a `ContentTarget`; `ImportNote` gains `report_lines`. Every other list that names `spec.md` takes `report.md`:
  - `mirror/mod.rs` 256, 1234, 1324, 1555–1620, 1782, 2104
  - `sync/mod.rs` 401; `sync/resolve.rs` 524 and 676
- Git: plain text merge, no driver, no `.gitattributes` change.
- **Older binaries:** tried with the installed binary (schema 22): `sync` ignores an unknown `report.md`, a rename moves it with the directory, a purge removes it.

## Tests
- Engine: revision unchanged for an empty report, changed for a non-empty one; the column default equals `doc_hash("")`.
- CLI: get/set/append/template, the empty guard, a legacy id, a deleted ticket, search scope.
- Mirror: no file until written; emptied keeps the file; first pull imports; both sides changed conflicts; deleted conflicts; R1 regression; adoption; rename; purge and `--keep-file` restore; branch switch and back leaves every file clean.
- Two clones: `scripts/e2e-loop.sh` gains a report written in one clone and read in the other.
- Crash: the kill points cover `report.md` between the database commit and the file write.
- Contract: `help-tree`, `root-help` if it lists it, new `show-report.md`, `report-template.md` and `mirror/report.md` goldens; bump `MD_FMT_VERSION`. Server parity for the routes. Perf leg (the ticket row grows).
