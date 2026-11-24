//! The files→DB half of the sync engine (TCK-0017, SPEC §5.2.1 steps 1–3,
//! Q-003): the strict parsers for hand-edited mirror files, the
//! import/conflict decision, diff-and-apply through the normal mutation
//! helpers, and the no-row adoption branch.
//!
//! ## Parsers
//!
//! [`parse_ticket_md`] canonicalizes newlines first (TCK-0005 rules — a
//! CRLF file from another editor parses identically), scans the `---`
//! frontmatter strictly (must start with `---\n`, must close with `\n---\n`;
//! EOF before the close is a parse error), parses the frontmatter with
//! serde_yaml under `deny_unknown_fields` — the known keys are exactly the
//! rendered set plus the retired ones (`id, was, title, status, theme,
//! release, priority, created, modified, closed, status_changed, history,
//! revision, blocks, related, parent, rank, deleted`; `status_changed` since
//! TCK-0108, `parent` since TCK-0116, `history` since TCK-0118, `rank`
//! since TCK-0133 — older
//! files lack them; `priority` (TCK-0080) and `modified`/`revision`
//! (TCK-0129) are no longer rendered, tolerated and dropped in old files —
//! never a conflict). Blank lines between fields (TCK-0129's grouped
//! layout) and the old dense layout parse alike; an unknown key
//! is an error naming the line, because silently dropping a human edit is
//! the one failure this engine must never make — and requires the
//! frontmatter `id` to match the directory's id (catches moved files). The
//! body's
//! description is the content after the first exact `# Description` H1, or
//! the whole body when the heading is absent (tolerant read).
//! [`parse_document_md`] canonicalizes and returns the entire bytes as the
//! spec. `questions.md` is never parsed or imported (Q-034).
//!
//! ## Decision (replaces TCK-0011's warn-only skip)
//!
//! The drift guard classifies first (see [`super::classify_mirror_file`]):
//! a file whose bytes match any recorded hash is CLEAN — that check runs
//! before everything else, which is what heals the crash window
//! (`mirror_state.ticket_revision` commits in the same transaction as the
//! DB mutation, *before* the file write; after a crash in between the file
//! still matches the recorded hash and the ordinary regenerate wins). A
//! present file matching no recorded hash is a hand edit:
//!
//! - any recorded `ticket_revision` equals the current ticket revision →
//!   the DB is untouched since generation → **IMPORT**: parse → validate →
//!   apply the field-by-field diff via the normal mutation helpers
//!   ([`Store::update_ticket`], [`Store::set_ticket_content`]) so hashes,
//!   revision, FTS and comment re-anchoring all run; the caller's
//!   regeneration then lands the canonical bytes.
//! - no row matches the current revision → **CONFLICT**: both sides
//!   changed; the record `{path, file_hash, db_rev}` defers to TCK-0018's
//!   resolution flags and the file is never touched.
//! - parse/validation failure → **CONFLICT** with the precise message
//!   (line/column from serde_yaml); the file's bytes are preserved.
//!
//! ## Apply rules
//!
//! Import applies **only diffs** (field-by-field compare parsed vs DB) —
//! unchanged fields are untouched, which also protects against parser
//! normalization noise. TCK-0116's `parent:` imports through the store's
//! parent ops (a bad id is a conflict, validated before any field
//! applies); since TCK-0132 `blocks:`/`related:` import too — a 3-way set
//! merge against the lines last generated into the file
//! ([`link_set_diff`], `mirror_lines`), validated the same way, a
//! tombstoned target accepted, a `related` change regenerating the other
//! endpoint — and `deleted:` soft-deletes or restores against its own
//! generated baseline. The `revision` key is never trusted as data
//! (recomputed). Imported mutations set `modified_at = now` like any other
//! write. `status_changed` (TCK-0108) applies only together with a status
//! change: a file that moved both (a pull of another clone's move) keeps
//! the file's stamp; a status edit that left the stamp alone stamps the
//! import time; a stamp-only edit is ignored (the stamp never moves
//! without the status). `history` (TCK-0118) is validated at parse time —
//! every item a `status@timestamp` token with a known status and a
//! canonical, non-decreasing timestamp — and imports when it differs from
//! the database's: it replaces the history whole (a pull of another
//! clone's moves, or a hand edit of the list) and `status_changed` follows
//! its last entry, which must name the file's `status:` (a conflict
//! otherwise). A list equal to the database's is no edit: a status-only
//! hand edit then appends one entry like any other move. TCK-0130: the
//! history lives in `history.log`, which imports as ONE unit with
//! `ticket.md` ([`decide_ticket_unit`]): the legacy block's items and the
//! log fold together through [`crate::model::fold_status_history`] (skip
//! conflict markers, sort, dedupe, collapse repeats) — an invalid log
//! line is a conflict on the log, a misordered list simply folds.
//! `rank` (TCK-0133) is the board rank as an integer (`0 < v < 10^12`,
//! out of range is a conflict naming the line, checked at parse time). It
//! is an edit only when its key differs from the database's `card_rank`
//! (missing or bare is never an edit — regeneration re-adds it); with a
//! status change in the same file (a pulled move) the file's rank wins, a
//! status edit that left the old rank appends to the column tail, and a
//! closed status ignores it. Applied through
//! [`crate::store::Store::set_card_rank_imported`]: `modified_at` moves,
//! the revision never does. Before parsing, [`resolve_rank_markers`]
//! settles a git conflict whose every hunk is a `rank:` line by taking
//! the lower valid key (the resolved "lower key wins" rule — order data
//! is never worth a human decision).
//!
//! ## Adoption (no-row directories)
//!
//! A task-dir entry with a `ticket.md`, no ticket row and no
//! `mirror_state` rows is **adopted** by `ticket sync` (the plan §8
//! cutover path — it must work when the whole backlog is hand-authored):
//! parse + validate, create the ticket through the normal create pipeline
//! shape ([`Store::adopt_ticket`]) but preserving the file's identity —
//! id from the frontmatter (which must match the directory and the
//! project's shortcode), `created`/`closed`/`status_changed`/`history` from
//! the frontmatter (NOT now), `modified_at` derived from the file as the
//! latest of `created`, `closed`, `status_changed`, the last `history`
//! entry and a legacy `modified:` line (TCK-0129 — never a file mtime,
//! which a checkout sets to now), a fresh local `num` — then a forced full regeneration (the
//! one-time canonicalization diff, possibly a directory rename onto the
//! canonical slug, is expected). A valid `rank:` keeps its key (TCK-0133:
//! a fresh clone restores every column's order from the files alone);
//! without one an open ticket appends to its column tail. Invalid
//! anything → conflict, file preserved. TCK-0128: the id is a hash id, or a legacy id that is not
//! already an alias (a pre-migration directory next to its migrated
//! ticket is a conflict); a `was:` line
//! records its alias in the adoption transaction.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

use serde::Deserialize;

use crate::error::{ErrorKind, TicketError};
use crate::hashes::{canonicalize_document, file_hash};
use crate::model::{MirrorState, StatusEntry, Ticket, TicketStatus};
use crate::project::resolution::ResolvedProject;
use crate::render::canonical_line_count;
use crate::store::{AdoptTicket, ContentTarget, PriorGeneration, TicketPatch};

// --- reports -----------------------------------------------------------------------

/// One successfully imported file (the `RegenReport`/sync report unit).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportNote {
    /// Project-root-relative path of the imported file (final location —
    /// post-rename when the import itself retitled the ticket).
    pub path: String,
    /// Changed FRONTMATTER fields (`title`, `status`, `theme`, `release`);
    /// document changes ride [`ImportNote::desc_lines`] and its siblings.
    pub fields: Vec<String>,
    /// `(old, new)` line counts when the description changed.
    pub desc_lines: Option<(usize, usize)>,
    /// `(old, new)` line counts when the spec changed.
    pub spec_lines: Option<(usize, usize)>,
    /// `(old, new)` line counts when the report changed (TCK-z7vr).
    pub report_lines: Option<(usize, usize)>,
    /// Comments re-anchored by an imported description change (0 = none
    /// considered; the fuzzy subset is `reanchor_fuzzy`).
    pub reanchored: usize,
    pub reanchor_fuzzy: usize,
    /// Comments the imported change could not re-anchor (the same third
    /// count the TCK-0014 content summary reports — GATE-2 hardening: the
    /// import note printed only two of the three counts, hiding drift).
    pub reanchor_drifted: usize,
    /// TCK-0132: the cycle each imported `blocks` edge closed (cycles stay
    /// permitted; the line names the path — `blocks changed (cycle: A → B
    /// → A)`).
    pub cycles: Vec<Vec<String>>,
    /// TCK-0132: informational lines the import produced (a link target
    /// purged by another clone was dropped) — moved to the report's notes
    /// channel by the regeneration that ran the import.
    pub notes: Vec<String>,
    /// TCK-0132: OTHER tickets whose rendered lines the import changed (a
    /// `related` edge renders on both endpoints) — the regeneration that
    /// ran the import regenerates them too. Never rendered.
    pub touched: Vec<String>,
    /// TCK-8n07: the asset rename this note reports; `path` is then the
    /// file the asset had.
    pub renamed: Option<Box<AssetRenamed>>,
}

/// One asset's rename, detected on disk or made to settle a conflict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetRenamed {
    pub from: String,
    pub to: String,
    pub asset: String,
}

impl AssetRenamed {
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({ "from": self.from, "to": self.to, "asset": self.asset })
    }
}

impl ImportNote {
    /// The report line (spec Output section):
    /// `imported: docs/tasks/TCK-0042-…/ticket.md · title, status changed · desc 120→96 lines`
    pub fn markdown_line(&self) -> String {
        let label = match self.renamed {
            Some(_) => "renamed",
            None => "imported",
        };
        format!("{label}: {}", self.line_body())
    }

    /// The same line without its label — the segment the `ticket sync`
    /// report appends after its own `imported: <n>` (or `renamed:  <n>`)
    /// label.
    pub fn line_body(&self) -> String {
        if let Some(renamed) = &self.renamed {
            return format!("{} → {}", self.path, renamed.to);
        }
        let mut line = self.path.clone();
        // TCK-0132: whole-entity verbs (a theme file added or removed, a
        // purged ticket restored) print bare; field names print "changed".
        let (verbs, fields): (Vec<&String>, Vec<&String>) = self
            .fields
            .iter()
            .partition(|field| matches!(field.as_str(), "added" | "removed" | "restored"));
        for verb in verbs {
            line.push_str(&format!(" · {verb}"));
        }
        if !fields.is_empty() {
            let fields: Vec<&str> = fields.iter().map(|field| field.as_str()).collect();
            line.push_str(&format!(" · {} changed", fields.join(", ")));
        }
        for cycle in &self.cycles {
            line.push_str(&format!(" (cycle: {})", cycle.join(" → ")));
        }
        if let Some((old, new)) = self.desc_lines {
            line.push_str(&format!(" · desc {old}→{new} lines"));
        }
        if let Some((old, new)) = self.spec_lines {
            line.push_str(&format!(" · spec {old}→{new} lines"));
        }
        if let Some((old, new)) = self.report_lines {
            line.push_str(&format!(" · report {old}→{new} lines"));
        }
        if self.reanchored > 0 || self.reanchor_drifted > 0 {
            // All three counts when the segment is present — the same shape
            // `render::content_summary` freezes for desc/spec writes.
            line.push_str(&format!(
                " · comments: {} re-anchored ({} fuzzy), {} drifted",
                self.reanchored, self.reanchor_fuzzy, self.reanchor_drifted
            ));
        }
        line
    }

    /// The `--json` object of this note.
    pub fn json(&self) -> serde_json::Value {
        let mut value = serde_json::json!({ "path": self.path, "fields": self.fields });
        if !self.cycles.is_empty() {
            value["cycles"] = serde_json::json!(self.cycles);
        }
        if let Some((old, new)) = self.desc_lines {
            value["desc_old_lines"] = old.into();
            value["desc_new_lines"] = new.into();
        }
        if let Some((old, new)) = self.spec_lines {
            value["spec_old_lines"] = old.into();
            value["spec_new_lines"] = new.into();
        }
        if let Some((old, new)) = self.report_lines {
            value["report_old_lines"] = old.into();
            value["report_new_lines"] = new.into();
        }
        if self.reanchored > 0 || self.reanchor_drifted > 0 {
            value["reanchored"] = self.reanchored.into();
            value["reanchor_fuzzy"] = self.reanchor_fuzzy.into();
            value["reanchor_drifted"] = self.reanchor_drifted.into();
        }
        if let Some(renamed) = &self.renamed {
            value["renamed"] = renamed.json();
        }
        value
    }
}

/// One un-importable drift (the TCK-0018 inbox entry): both sides changed,
/// unparsable/invalid file, a deleted-with-recorded-hash file, or a
/// `questions.md` edit (never imported, Q-034).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictRecord {
    /// Project-root-relative path of the conflicted file (final location).
    pub path: String,
    /// sha256 of the file's current bytes — the RECORDED hash when the file
    /// is absent (the deleted-with-recorded-hash case).
    pub file_hash: String,
    /// The ticket's current `revision` (the DB side of the conflict).
    pub db_rev: String,
    /// Why the file was not imported (self-describing, one line).
    pub reason: String,
    /// TCK-0103: set on a duplicate-id record — `path` is then a whole
    /// directory sharing its id with another, and the resolution is the
    /// manual move to a free id (never `--keep-file`/`--keep-db`).
    pub duplicate: Option<super::duplicates::DuplicateId>,
    /// TCK-0134: set when the file is REGRESSED — an earlier state of the
    /// ticket came back (a checkout, stash or reset), not a hand edit. It
    /// never auto-imports and is never overwritten; `--keep-file` is the
    /// deliberate rollback, `--keep-db` restores the newer state.
    pub regressed: Option<Regressed>,
}

/// Why a drifted file is REGRESSED (TCK-0134, SPEC §5.2.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Regressed {
    /// R1: the bytes are an earlier generation of ours (`mirror_history`),
    /// generated at this time.
    Generation { generated_at: String },
    /// R2: the file's status history is a strict subset of the database's
    /// — these entries are missing and nothing is new.
    History { missing: Vec<String> },
}

impl Regressed {
    /// The additive `--json` object (`regressed: {rule, generated_at|missing}`).
    pub fn json(&self) -> serde_json::Value {
        match self {
            Regressed::Generation { generated_at } => {
                serde_json::json!({ "rule": "generation", "generated_at": generated_at })
            }
            Regressed::History { missing } => {
                serde_json::json!({ "rule": "history", "missing": missing })
            }
        }
    }

    /// The conflict reason (starts `regressed:`, names both flags).
    pub fn reason(&self, path: &str) -> String {
        let what = match self {
            Regressed::Generation { generated_at } => format!(
                "this is an earlier generation of the file (generated {generated_at}) put back \
                 by a checkout, stash or reset"
            ),
            Regressed::History { missing } => format!(
                "the file's status history lacks {} the database has ({}) and adds nothing",
                if missing.len() == 1 {
                    "an entry"
                } else {
                    "entries"
                },
                missing.join(", ")
            ),
        };
        format!(
            "regressed: {what} — the database is newer; `ticket sync --keep-file {path}` rolls \
             back to the file, `ticket sync --keep-db {path}` keeps the database"
        )
    }
}

/// The prefix of a conflict reason the git pause produced (TCK-0134).
pub const PAUSED_PREFIX: &str = "paused:";

impl ConflictRecord {
    /// The `--json` object of this record.
    pub fn json(&self) -> serde_json::Value {
        let mut value = serde_json::json!({
            "path": self.path,
            "file_hash": self.file_hash,
            "db_rev": self.db_rev,
            "reason": self.reason,
        });
        if let Some(duplicate) = &self.duplicate {
            value["duplicate"] = duplicate.json();
        }
        if let Some(regressed) = &self.regressed {
            value["regressed"] = regressed.json();
        }
        value
    }

    /// TCK-0134: the record holds its ticket's files as they are — a
    /// regressed file, or drift the git pause kept from auto-importing.
    pub fn holds(&self) -> bool {
        self.regressed.is_some() || self.reason.starts_with(PAUSED_PREFIX)
    }
}

/// The needs-attention warning line for one conflict (rides the same
/// stderr/`data.warnings`/exit-2 channel the TCK-0011 drift warning used).
/// Since TCK-0018 shipped the resolution flags, the pointer names them.
pub fn conflict_warning(record: &ConflictRecord) -> String {
    if let Some(duplicate) = &record.duplicate {
        return format!(
            "mirror conflict: {} · {} · directory preserved, not written — {}",
            record.path,
            record.reason,
            duplicate.hint()
        );
    }
    format!(
        "mirror conflict: {} · {} · file preserved, not imported — resolve with ticket sync \
         --keep-file or --keep-db",
        record.path, record.reason
    )
}

/// One adopted hand-authored directory (the `ticket sync` report unit).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptionNote {
    /// The `ticket.md` that was adopted (its path at adoption time — before
    /// the canonicalization rename, which the report of the same run shows
    /// as ordinary written files).
    pub path: String,
    /// The adopted ticket id.
    pub id: String,
}

// --- parsers -----------------------------------------------------------------------

/// A parsed `ticket.md`: the strict frontmatter plus the description body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTicketMd {
    pub id: String,
    /// TCK-0128: the `was:` line (the legacy id this ticket was migrated
    /// from). DB-owned: a hand edit or removal is ignored on import (the
    /// regeneration restores it); adoption records it as an alias.
    pub was: Option<String>,
    pub title: String,
    pub status: String,
    pub theme: Option<String>,
    pub release: Option<i64>,
    pub created: Option<String>,
    /// The legacy `modified:` line (TCK-0129 retired it from the render).
    /// Never imported; adoption folds it into its `modified_at` derivation
    /// so pre-TCK-0129 files keep their exact activity stamp.
    pub modified: Option<String>,
    pub closed: Option<String>,
    /// TCK-0108: applied only alongside a status change (see Apply rules);
    /// absent in pre-TCK-0108 files.
    pub status_changed: Option<String>,
    /// The status history, folded ([`crate::model::fold_status_history`]).
    /// From [`parse_ticket_md`] alone it is the legacy `history:` block
    /// (TCK-0118; TCK-0130 moved the history to `history.log` and the
    /// render no longer writes the block); the ticket-unit import
    /// ([`decide_ticket_unit`]) folds the block and the log together.
    /// `None` = no history source, or an empty one (legacy tickets).
    pub history: Option<Vec<StatusEntry>>,
    /// The legacy `history:` block's raw items, in file order (empty when
    /// the file has none) — the block half of the TCK-0130 fold input.
    pub history_block: Vec<String>,
    /// TCK-0132: IMPORTED like `parent:` — a set diff against the
    /// generated baseline (`mirror_lines`), validated (an unknown, foreign
    /// or self id is a conflict); legacy ids resolve through the aliases.
    pub blocks: Vec<String>,
    /// TCK-0132: imported like `blocks` (symmetric: one edge, rendered on
    /// both endpoints).
    pub related: Vec<String>,
    /// TCK-0116: the `parent:` line — IMPORTED (unlike `blocks`/`related`):
    /// a hand edit sets, replaces or clears the parent through the store's
    /// parent ops; a bad id (unknown, deleted, foreign, self, a cycle) is a
    /// conflict, never a silent drop. `None` = bare `parent:` or no line
    /// (pre-TCK-0116 files).
    pub parent: Option<String>,
    /// TCK-0133: the `rank:` line — the board rank's numeric value, already
    /// range-checked (`0 < v < 10^12`). `None` = bare `rank:` or no line
    /// (pre-TCK-0133 files); never an edit by itself.
    pub rank: Option<i64>,
    /// TCK-0137: the `assignee:` line — IMPORTED (a changed value sets it,
    /// a removed line clears it), validated by the actor rules (a bad value
    /// is a conflict). `None` = no line (or a bare one).
    pub assignee: Option<String>,
    /// TCK-0132: the tombstone stamp — IMPORTED against the generated
    /// baseline (a `deleted:` the baseline lacks soft-deletes a live row
    /// with the file's stamp; a baseline `deleted:` gone from the file
    /// restores; a stamp-only edit is ignored) and honored on adoption.
    pub deleted: Option<String>,
    /// The description: content after the first exact `# Description` H1,
    /// or the whole body when absent. NOT yet canonicalized.
    pub description: String,
}

/// The serde shape of the frontmatter. `deny_unknown_fields` is the
/// strictness guard: every rendered key is known, anything else a human
/// added must be an explicit error (serde_yaml names the line), never a
/// silent drop. Field order matches the rendered order so the "expected
/// one of …" message reads like the file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFrontmatter {
    id: String,
    was: Option<String>,
    title: String,
    status: String,
    theme: Option<String>,
    release: Option<i64>,
    /// Legacy line (TCK-0041 → removed by TCK-0080): parsed so
    /// pre-removal files still import cleanly — the value is dropped, the
    /// regeneration renders without it. Never a conflict, never imported.
    #[allow(dead_code)]
    priority: Option<String>,
    created: Option<String>,
    /// Legacy line (TCK-0129 removed it from the render): tolerated in
    /// pre-removal files, never imported; adoption reads it as one input
    /// of its `modified_at` derivation.
    modified: Option<String>,
    closed: Option<String>,
    status_changed: Option<String>,
    history: Option<Vec<String>>,
    /// Legacy line (TCK-0129 removed it from the render — the revision is
    /// recomputable from content and lives in the database): parsed so
    /// pre-removal files still import, the value dropped. Never a conflict.
    #[allow(dead_code)]
    revision: Option<String>,
    blocks: Option<Vec<String>>,
    related: Option<Vec<String>>,
    parent: Option<String>,
    rank: Option<i64>,
    assignee: Option<String>,
    deleted: Option<String>,
}

/// Parse `ticket.md` bytes (SPEC §5.2.1 import surface). `dir_id` is the
/// id the directory name carries; the frontmatter `id` must equal it.
pub fn parse_ticket_md(bytes: &[u8], dir_id: &str) -> Result<ParsedTicketMd, TicketError> {
    parse_ticket_md_inner(bytes, Some(dir_id))
}

/// [`parse_ticket_md`] without the directory-id check (TCK-0135): the merge
/// driver gets git's temp files, not the ticket directory. Every other
/// rule is identical.
pub fn parse_ticket_md_any(bytes: &[u8]) -> Result<ParsedTicketMd, TicketError> {
    parse_ticket_md_inner(bytes, None)
}

fn parse_ticket_md_inner(
    bytes: &[u8],
    dir_id: Option<&str>,
) -> Result<ParsedTicketMd, TicketError> {
    let text = utf8_or_conflict(bytes, "ticket.md")?;
    let text = canonicalize_newlines(&text);
    let (frontmatter, body) = split_frontmatter(&text)?;
    // TCK-0133: a git conflict on the `rank:` line alone resolves here.
    // Every hunk in the FILE must be rank-only, but only the frontmatter's
    // are rewritten (TCK-w7ea: resolving the whole text also rewrote
    // rank-shaped hunks inside the description, so a description quoting
    // such a conflict lost its marker lines on import).
    let frontmatter = match (rank_hunks(frontmatter), rank_hunks(body)) {
        (RankHunks::Resolved(front), RankHunks::None | RankHunks::Resolved(_)) => Cow::Owned(front),
        _ => Cow::Borrowed(frontmatter),
    };
    let frontmatter: &str = &frontmatter;
    // A leading newline offsets serde_yaml's line numbers so an error's
    // "at line N" names the line IN THE FILE (the frontmatter begins on
    // file line 2, right after the opening `---`); an empty first line is
    // valid YAML whitespace.
    let raw: RawFrontmatter = serde_yaml::from_str(&format!("\n{frontmatter}")).map_err(|err| {
        TicketError::new(
            ErrorKind::Invalid,
            format!("ticket.md frontmatter is not valid YAML: {err}"),
        )
    })?;
    if let Some(dir_id) = dir_id.filter(|dir_id| raw.id != *dir_id) {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "frontmatter id {} does not match its directory id {dir_id} — a moved or \
                 misnamed file",
                raw.id
            ),
        ));
    }
    if let Some(rank) = raw.rank {
        if !crate::store::rank::valid_value(rank) {
            let line = frontmatter
                .lines()
                .position(|line| line.starts_with("rank:"))
                .map_or(String::new(), |index| format!(" (line {})", index + 2));
            return Err(TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "ticket.md frontmatter rank: {rank}{line} is out of range — a rank is an \
                     integer between 1 and {} (or a bare `rank:`)",
                    crate::store::rank::RANK_LIMIT - 1
                ),
            ));
        }
    }
    let history = parse_history(raw.history.as_deref(), &raw.status)?;
    let assignee = raw
        .assignee
        .map(|assignee| assignee.trim().to_string())
        .filter(|assignee| !assignee.is_empty());
    if let Some(assignee) = &assignee {
        crate::actor::validate("ticket.md frontmatter assignee", assignee)?;
    }
    Ok(ParsedTicketMd {
        id: raw.id,
        was: raw
            .was
            .map(|was| was.trim().to_string())
            .filter(|was| !was.is_empty()),
        title: raw.title,
        status: raw.status,
        theme: raw.theme,
        release: raw.release,
        // raw.priority (the legacy line) is deliberately dropped.
        created: raw.created,
        modified: raw.modified,
        closed: raw.closed,
        status_changed: raw.status_changed,
        history,
        history_block: raw.history.unwrap_or_default(),
        // raw.revision (the legacy line) is deliberately dropped.
        blocks: raw.blocks.unwrap_or_default(),
        related: raw.related.unwrap_or_default(),
        parent: raw
            .parent
            .map(|parent| parent.trim().to_string())
            .filter(|parent| !parent.is_empty()),
        rank: raw.rank,
        assignee,
        deleted: raw
            .deleted
            .map(|deleted| deleted.trim().to_string())
            .filter(|deleted| !deleted.is_empty()),
        description: description_of(body),
    })
}

/// Settle git conflict markers that touch only the `rank:` line
/// (TCK-0133): two clones dragged the same card, and plain git (no
/// TCK-0135 merge driver) left `<<<<<<<` / `=======` / `>>>>>>>` around
/// the two `rank:` lines (plus an optional diff3 `|||||||` base section).
/// When EVERY hunk in the text is such a rank-only hunk — exactly one
/// `rank:` line per side, at most one in the base — each hunk is replaced
/// by the lower valid value (an invalid side yields to the valid one) and
/// the caller parses the result; the import's regeneration then writes
/// the file clean. Any other hunk (or one with no valid side) returns the
/// text unchanged: markers in the frontmatter fail the YAML parse — a
/// conflict, as for any marked file. Text without a `<<<<<<<` line is
/// returned borrowed, untouched. (`parse_ticket_md` applies the same rule
/// with the rewrite confined to the frontmatter — the description is
/// content.)
pub fn resolve_rank_markers(text: &str) -> Cow<'_, str> {
    match rank_hunks(text) {
        RankHunks::Resolved(out) => Cow::Owned(out),
        RankHunks::None | RankHunks::Blocked => Cow::Borrowed(text),
    }
}

/// What [`rank_hunks`] found in a text.
enum RankHunks {
    /// No conflict hunk at all.
    None,
    /// Every hunk was rank-only: the text with each replaced.
    Resolved(String),
    /// Some hunk is not rank-only (or unterminated, or has no valid side).
    Blocked,
}

/// The [`resolve_rank_markers`] scan.
fn rank_hunks(text: &str) -> RankHunks {
    if !text.contains("<<<<<<<") {
        return RankHunks::None;
    }
    let mut out = String::with_capacity(text.len());
    let mut lines = text.split_inclusive('\n');
    let mut resolved_any = false;
    while let Some(line) = lines.next() {
        if !is_conflict_marker(line, '<') {
            out.push_str(line);
            continue;
        }
        // ours (0) · base (1) · theirs (2)
        let mut sections: [Vec<&str>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        let mut part = 0usize;
        let mut closed = false;
        for inner in lines.by_ref() {
            if part == 0 && is_conflict_marker(inner, '|') {
                part = 1;
            } else if part <= 1 && is_conflict_marker(inner, '=') {
                part = 2;
            } else if part == 2 && is_conflict_marker(inner, '>') {
                closed = true;
                break;
            } else if is_conflict_marker(inner, '<') {
                return RankHunks::Blocked;
            } else {
                sections[part].push(inner);
            }
        }
        if !closed || sections[1].len() > 1 {
            return RankHunks::Blocked;
        }
        let side = |lines: &[&str]| -> Option<Option<i64>> {
            match lines {
                [line] => {
                    let value = line.trim_end().strip_prefix("rank:")?.trim();
                    Some(
                        value
                            .parse::<i64>()
                            .ok()
                            .filter(|value| crate::store::rank::valid_value(*value)),
                    )
                }
                _ => None,
            }
        };
        let base_is_rank = sections[1].is_empty() || side(&sections[1]).is_some();
        let (Some(ours), Some(theirs), true) =
            (side(&sections[0]), side(&sections[2]), base_is_rank)
        else {
            return RankHunks::Blocked;
        };
        let Some(lower) = [ours, theirs].into_iter().flatten().min() else {
            return RankHunks::Blocked;
        };
        out.push_str(&format!("rank: {lower}\n"));
        resolved_any = true;
    }
    if resolved_any {
        RankHunks::Resolved(out)
    } else {
        RankHunks::None
    }
}

/// A git conflict-marker line: seven or more `ch` (git's default marker
/// size is 7; `conflict-marker-size` can raise it), then the end of the
/// line or a space and a label.
fn is_conflict_marker(line: &str, ch: char) -> bool {
    let line = line.trim_end_matches('\n');
    let run = line.chars().take_while(|c| *c == ch).count();
    run >= 7 && {
        let rest = &line[run..];
        rest.is_empty() || rest.starts_with(' ')
    }
}

/// Validate and fold the raw legacy `history:` items (TCK-0118): each a
/// `status@timestamp` token naming a known status with a canonical
/// timestamp. TCK-0130: delegates to [`crate::model::fold_status_history`]
/// — the block is sorted and deduplicated like `history.log`, so a
/// misordered hand edit folds instead of failing. An empty list reads as
/// no line.
fn parse_history(
    raw: Option<&[String]>,
    status: &str,
) -> Result<Option<Vec<StatusEntry>>, TicketError> {
    let Some(items) = raw.filter(|items| !items.is_empty()) else {
        return Ok(None);
    };
    let folded = crate::model::fold_status_history(&items.join("\n"), status)
        .map_err(|message| TicketError::new(ErrorKind::Invalid, message))?;
    Ok((!folded.is_empty()).then_some(folded))
}

/// The `history:` consistency rule shared by import and adoption
/// (TCK-0118): the list's last entry is the ticket's current status.
fn history_mismatch(history: &[StatusEntry], status: &str) -> Option<String> {
    let last = history.last()?;
    (last.status != status).then(|| {
        format!(
            "history's last entry ({}) does not match status: {status} — the list must end \
             with the ticket's current status (set status: {} in ticket.md, or append \
             {status}@<now> to history.log)",
            last.token(),
            last.status,
        )
    })
}

/// The `parent:` value of a GENERATED ticket.md (TCK-0116 bookkeeping):
/// the frontmatter's `parent:` line, `None` when bare or absent. Generated
/// bytes are canonical (`parent: <ID>` or `parent:`), so a line scan
/// suffices.
pub(crate) fn generated_parent_line(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let front = text.strip_prefix("---\n")?;
    let front = &front[..front.find("\n---\n").unwrap_or(front.len())];
    front
        .lines()
        .find_map(|line| line.strip_prefix("parent:"))
        .map(|value| value.trim().trim_matches('\'').to_string())
        .filter(|value| !value.is_empty())
}

/// The `blocks:`/`related:`/`deleted:` values of a GENERATED ticket.md
/// (TCK-0132 bookkeeping, the [`generated_parent_line`] siblings):
/// canonical flow lists and a bare-or-stamped `deleted:` line, so a line
/// scan suffices. Non-generated shapes read as empty.
pub(crate) fn generated_lines(bytes: &[u8]) -> crate::store::GeneratedLines {
    let mut out = crate::store::GeneratedLines::default();
    let Some(front) = frontmatter_text(bytes) else {
        return out;
    };
    let list = |value: &str| -> Vec<String> {
        value
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .split(',')
            .map(|id| id.trim().trim_matches('\'').to_string())
            .filter(|id| !id.is_empty())
            .collect()
    };
    for line in front.lines() {
        if let Some(value) = line.strip_prefix("blocks:") {
            out.blocks = list(value);
        } else if let Some(value) = line.strip_prefix("related:") {
            out.related = list(value);
        } else if let Some(value) = line.strip_prefix("deleted:") {
            let value = value.trim().trim_matches('\'');
            out.deleted = (!value.is_empty()).then(|| value.to_string());
        }
    }
    out
}

/// Frontmatter keys the renderer no longer writes (TCK-0129 catch-up
/// regeneration): `priority` (TCK-0080), `modified` and `revision`
/// (TCK-0129), `history` (TCK-0130 — the catch-up writes the block's
/// entries to `history.log`). Later format retirements extend this list.
pub const RETIRED_FRONTMATTER_KEYS: [&str; 4] = ["priority", "modified", "revision", "history"];

/// The retired frontmatter keys (see [`RETIRED_FRONTMATTER_KEYS`]) a
/// `ticket.md` still carries, in file order — a line scan of the
/// frontmatter, no YAML parse (the audit calls it on every clean file it
/// already read). Non-UTF-8 or frontmatter-less bytes carry none.
pub fn legacy_frontmatter_keys(bytes: &[u8]) -> Vec<&'static str> {
    let Some(front) = frontmatter_text(bytes) else {
        return Vec::new();
    };
    front
        .lines()
        .filter_map(|line| {
            let key = line.split_once(':')?.0;
            RETIRED_FRONTMATTER_KEYS
                .iter()
                .find(|retired| **retired == key)
                .copied()
        })
        .collect()
}

/// Does this `ticket.md` predate the current mirror layout, so one
/// regeneration would rewrite it (TCK-0129's catch-up)? True when it
/// carries a retired key ([`legacy_frontmatter_keys`]) or uses the dense
/// pre-TCK-0129 layout: every current render separates the `id` group
/// from `title:` with a blank line, so a `title:` line directly under a
/// non-blank line is the old shape. Only meaningful for CLEAN files (bytes
/// the engine generated) — a hand edit is the import decision's business.
pub fn frontmatter_outdated(bytes: &[u8]) -> bool {
    if !legacy_frontmatter_keys(bytes).is_empty() {
        return true;
    }
    let Some(front) = frontmatter_text(bytes) else {
        return false;
    };
    let mut previous: Option<&str> = None;
    for line in front.lines() {
        if line.starts_with("title:") {
            return previous.is_some_and(|prev| !prev.trim().is_empty());
        }
        previous = Some(line);
    }
    false
}

/// Does this CLEAN `ticket.md` lack the database's `rank:` line (TCK-0133)?
/// True for a file generated before the line existed (the upgrade: one
/// catch-up rewrite adds it — open tickets a number, closed ones a bare
/// line) and for a file whose rank trails the database (a re-space whose
/// neighbours were never regenerated, or a crash window) — the next sync
/// rewrites it so the committed order matches. Bytes without a
/// frontmatter are never outdated here.
pub fn rank_outdated(bytes: &[u8], ticket: &Ticket) -> bool {
    let Some(front) = frontmatter_text(bytes) else {
        return false;
    };
    let expected = super::rank_line(ticket);
    match front.lines().find(|line| line.starts_with("rank:")) {
        Some(line) => line != expected.trim_end_matches('\n'),
        None => true,
    }
}

/// The frontmatter text between the opening `---\n` and the closing
/// `\n---\n` (or the rest of the file when unterminated); `None` when the
/// bytes are not UTF-8 or do not open with the delimiter.
fn frontmatter_text(bytes: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(bytes).ok()?;
    let front = text.strip_prefix("---\n")?;
    Some(&front[..front.find("\n---\n").unwrap_or(front.len())])
}

/// Parse the bytes of a whole-document file (`name` is `spec.md` or
/// `report.md`): the entire file is the document, canonicalized (the same
/// normalization every store write applies, so only real content differences
/// ever diff).
pub fn parse_document_md(bytes: &[u8], name: &str) -> Result<String, TicketError> {
    let text = utf8_or_conflict(bytes, name)?;
    Ok(canonicalize_document(&text))
}

/// Decode file bytes as UTF-8 or produce the precise conflict error.
fn utf8_or_conflict(bytes: &[u8], name: &str) -> Result<String, TicketError> {
    String::from_utf8(bytes.to_vec()).map_err(|err| {
        TicketError::new(
            ErrorKind::Invalid,
            format!(
                "{name} is not valid UTF-8 (first invalid byte at offset {}) — markdown \
                 files are text; check what wrote the file",
                err.utf8_error().valid_up_to()
            ),
        )
    })
}

/// Newline canonicalization for whole-file parsing (TCK-0005 rules, minus
/// the document trailing-newline rule — the scanner must see the file's
/// real end): `\r\n` and lone `\r` become `\n`, a leading BOM is stripped.
fn canonicalize_newlines(text: &str) -> String {
    let unified = if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text.to_string()
    };
    unified
        .strip_prefix('\u{feff}')
        .unwrap_or(&unified)
        .to_string()
}

/// Split `---\n … \n---\n <body>` strictly: the file must start with the
/// opening delimiter and contain the closing `\n---\n`; EOF before the
/// close is the "unterminated frontmatter" parse error.
fn split_frontmatter(text: &str) -> Result<(&str, &str), TicketError> {
    let after_open = text.strip_prefix("---\n").ok_or_else(|| {
        TicketError::new(
            ErrorKind::Invalid,
            "ticket.md frontmatter must start with a '---' line (strict scan)",
        )
    })?;
    match after_open.find("\n---\n") {
        Some(end) => {
            let frontmatter = &after_open[..end];
            Ok((frontmatter, &after_open[end + "\n---\n".len()..]))
        }
        None => Err(TicketError::new(
            ErrorKind::Invalid,
            "ticket.md frontmatter is unterminated: no closing '---' line before end of file",
        )),
    }
}

/// The description of a post-frontmatter body: the content after the first
/// line that is exactly `# Description` (exact H1, first occurrence), with
/// the renderer's single blank separator line skipped — `---\n\n#
/// Description\n\n<desc>` therefore round-trips byte-exactly, while a
/// desc that itself starts with a blank line survives too (only ONE
/// newline is stripped). Absent heading → the whole body (tolerant read).
fn description_of(body: &str) -> String {
    let mut rest = body;
    loop {
        if rest.is_empty() {
            return String::new();
        }
        let (line, remainder) = match rest.split_once('\n') {
            Some((line, remainder)) => (line, remainder),
            None => (rest, ""),
        };
        if line == "# Description" {
            return remainder
                .strip_prefix('\n')
                .unwrap_or(remainder)
                .to_string();
        }
        if remainder.is_empty() {
            return rest.to_string();
        }
        rest = remainder;
    }
}

// --- decision + apply (the guard's import arm) -------------------------------------

/// What attempting one drifted file produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ImportOutcome {
    /// The hand edit was imported; the caller's regeneration lands the
    /// canonical bytes.
    Imported(ImportNote),
    /// Not imported; recorded for TCK-0018. The file was not touched.
    Conflict(ConflictRecord),
}

/// What [`decide_drifted_file`] concluded about one PRESENT, hash-changed
/// document file: the edit is cleared to apply, or the conflict the mutating
/// pass would record for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DriftDecision {
    /// Steps 1-3 passed; the document and its canonicalized content.
    ImportDocument(ContentTarget, String),
    /// Not importable; the exact record the mutating pass produces on the
    /// same world (recorded for TCK-0018).
    Conflict(ConflictRecord),
}

/// The shared decision for one PRESENT, hash-changed `spec.md` or `report.md`
/// (the caller has already classified it Drifted and confirmed it exists;
/// `ticket.md` and `history.log` import together through
/// [`decide_ticket_unit`], `questions.md` never reaches here) — steps 1-3
/// of the order below, with NO store access and no writes, so the
/// read-only audit (`GET /api/sync`, TCK-0020) can run the exact same
/// decision the mutating pass would and report the SAME conflict reasons.
/// Order of the decision (each step's failure mode is its conflict
/// reason):
///
/// 1. parse + validate FIRST — an unparsable or invalid file reports its
///    precise error no matter what the bookkeeping says, because it can
///    never import until a human fixes it (this also makes single-op
///    output stable: the pre-op import pass and the post-op regeneration
///    report the same reason for the same broken file);
/// 2. no row naming the file → conflict (nothing to compare against) — but
///    the first `report.md` of a ticket whose report is empty imports
///    (TCK-z7vr): a pull brings the file before this clone ever wrote one,
///    and there is no report it could replace;
/// 3. DB moved since any recorded generation → conflict ("both sides
///    changed") — a parseable edit is still not imported on a stale basis.
///    `base_revision` is the ticket's revision at the START of the
///    regeneration pass: a row recording it also authorizes the import,
///    because the only movement since then was this pass's own imports of
///    sibling files (importing `ticket.md` bumps the revision; without
///    this, a joint hand edit of `ticket.md` + `spec.md` would permanently
///    conflict the second file — it can never re-record state while
///    blocked). A single-shot caller (the audit) passes the ticket's
///    current revision.
#[allow(clippy::too_many_arguments)]
pub(crate) fn decide_drifted_file(
    ticket: &Ticket,
    states: &[MirrorState],
    rel_dir: &str,
    name: &str,
    bytes: &[u8],
    base_revision: &str,
    prior: &[PriorGeneration],
) -> Result<DriftDecision, TicketError> {
    let rel_path = format!("{rel_dir}/{name}");
    let hash_now = file_hash(bytes);
    let record = |reason: String| {
        DriftDecision::Conflict(ConflictRecord {
            path: rel_path.clone(),
            file_hash: hash_now.clone(),
            db_rev: ticket.revision.clone(),
            reason,
            duplicate: None,
            regressed: None,
        })
    };
    let Some(target) = super::document_target(name) else {
        // The caller routes; anything else is a programming slip.
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!("{name} is not importable on its own (ticket.md and history.log import as one unit)"),
        ));
    };
    let rows: Vec<&MirrorState> = states
        .iter()
        .filter(|state| super::is_ticket_file(&state.path, name))
        .collect();
    let document = match parse_document_md(bytes, name) {
        Ok(document) => document,
        Err(err) => return Ok(record(err.message)),
    };
    // TCK-0134 R1: our own earlier output came back — regressed.
    if let Some(regressed) = regressed_generation(&rows, prior, &hash_now) {
        return Ok(DriftDecision::Conflict(ConflictRecord {
            path: rel_path.clone(),
            file_hash: hash_now.clone(),
            db_rev: ticket.revision.clone(),
            reason: regressed.reason(&rel_path),
            duplicate: None,
            regressed: Some(regressed),
        }));
    }
    if rows.is_empty() {
        if target == ContentTarget::Report && ticket.report.is_empty() {
            return Ok(DriftDecision::ImportDocument(target, document));
        }
        return Ok(record(
            "no recorded generation state for this file — nothing to compare against".to_string(),
        ));
    }
    if !db_side_is_clean(&rows, ticket, base_revision) {
        return Ok(record(format!(
            "both sides changed since the last generation (database revision {})",
            ticket.revision
        )));
    }
    Ok(DriftDecision::ImportDocument(target, document))
}

/// R1 (TCK-0134): `hash` is one of the file's recorded earlier
/// generations and none of its current rows — a checkout, stash or reset
/// put our own older output back.
pub(crate) fn regressed_generation(
    rows: &[&MirrorState],
    prior: &[PriorGeneration],
    hash: &str,
) -> Option<Regressed> {
    if rows.iter().any(|row| row.hash == hash) {
        return None;
    }
    prior
        .iter()
        .find(|generation| generation.hash == hash)
        .map(|generation| Regressed::Generation {
            generated_at: generation.generated_at.clone(),
        })
}

/// R2 (TCK-0134): compare a file's status history with the database's.
pub(crate) enum HistoryVerdict {
    /// Equal, or the file only adds entries (news — the import rules
    /// apply); entries the fold collapsed do not count as missing.
    Fine,
    /// A strict subset: these database entries are missing.
    Regressed(Vec<String>),
    /// Entries both missing and new — a checkout of a branch where the
    /// ticket moved differently (a union-merged log only ever grows).
    Diverged {
        missing: Vec<String>,
        new: Vec<String>,
    },
}

/// `lines` are the file's entries before the fold, `status` its `status:`
/// line. TCK-vw7y: beside new entries, a database entry the fold collapsed
/// (step 6: both clones made the same move, the earliest stays) is not
/// missing. Its line is still in the file — or, when the file was `pulled`
/// ([`super::checkout::pulled`]), another clone folded it away already:
/// putting the database's entries back beside the file's folds it away
/// again. Without a pull a line that is gone was removed or rewritten here.
pub(crate) fn history_verdict(
    lines: &[StatusEntry],
    status: &str,
    db: &[StatusEntry],
    pulled: bool,
) -> HistoryVerdict {
    // Keyed by the move (`status@at`): an actor-only difference (TCK-0137)
    // is neither a lost nor a new entry.
    let keys = |entries: &[StatusEntry]| -> BTreeSet<String> {
        entries
            .iter()
            .map(|entry| format!("{}@{}", entry.status, entry.at))
            .collect()
    };
    let fold = |entries: Vec<StatusEntry>| crate::model::fold_history_entries(entries, status);
    let file = keys(&fold(lines.to_vec()));
    let known = keys(db);
    let mut missing: Vec<String> = known.difference(&file).cloned().collect();
    let new: Vec<String> = file.difference(&known).cloned().collect();
    if missing.is_empty() {
        return HistoryVerdict::Fine;
    }
    if new.is_empty() {
        return HistoryVerdict::Regressed(missing);
    }
    let written = keys(lines);
    missing.retain(|key| !written.contains(key));
    if pulled {
        let union = keys(&fold([lines, db].concat()));
        missing.retain(|key| union.contains(key));
    }
    if missing.is_empty() {
        HistoryVerdict::Fine
    } else {
        HistoryVerdict::Diverged { missing, new }
    }
}

/// The recorded earlier generations of a ticket unit's DRIFTED files, and
/// whether a pull may have put them there (TCK-0134; loaded only for
/// drifted files — a clean pass pays nothing).
#[derive(Debug, Clone, Default)]
pub(crate) struct UnitPriors {
    pub ticket_md: Vec<PriorGeneration>,
    pub log: Vec<PriorGeneration>,
    /// A pull since the reconciled state ([`history_verdict`]); read only
    /// for a drifted log.
    pub pulled: bool,
}

impl UnitPriors {
    /// Load the priors `unit` needs from the store.
    pub(crate) fn load(
        resolved: &ResolvedProject,
        ticket: &Ticket,
        unit: &TicketUnit,
    ) -> Result<UnitPriors, TicketError> {
        let mut priors = UnitPriors::default();
        if unit.ticket_md_drifted {
            priors.ticket_md = prior_generations(resolved, ticket, "ticket.md")?;
        }
        if unit.log_drifted.is_some() {
            priors.log = prior_generations(resolved, ticket, super::HISTORY_LOG)?;
            priors.pulled = super::checkout::pulled(resolved)?;
        }
        Ok(priors)
    }
}

/// The recorded earlier generations of `ticket`'s `name` that describe a
/// state OTHER than the database's current one: a generation whose bytes
/// equal today's render is the same content (another clone's identical
/// output, a layout catch-up undone by git) — never a regression. Empty
/// while git `HEAD` has advanced un-reconciled (a pull: see
/// [`super::checkout::generations_apply`]).
pub(crate) fn prior_generations(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    name: &str,
) -> Result<Vec<PriorGeneration>, TicketError> {
    let mut prior = resolved.store.mirror_history_prior(&ticket.id, name)?;
    if prior.is_empty() || !super::checkout::generations_apply(resolved)? {
        return Ok(Vec::new());
    }
    if let Some(current) = super::current_render(resolved, ticket, name)? {
        let current = file_hash(current.as_bytes());
        prior.retain(|generation| generation.hash != current);
    }
    Ok(prior)
}

/// One ticket's `ticket.md` + `history.log` as the import sees them
/// (TCK-0130: the two files are ONE import unit — a `status:` edit
/// imported before the pulled log would append its own entry, which then
/// collides with the log). Each side is the file's DISK bytes when it
/// drifted and the database side otherwise: a clean file is, by
/// definition, what the database last generated, and reading the database
/// instead keeps a clean-but-stale file (a crash window) from reverting
/// anything.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TicketUnit<'a> {
    /// The ticket's mirror directory (project-root relative).
    pub rel_dir: &'a str,
    /// `ticket.md`: its disk bytes when drifted, else the canonical render
    /// of the database ticket.
    pub ticket_md: &'a [u8],
    /// `ticket.md` is a present hand edit.
    pub ticket_md_drifted: bool,
    /// `history.log`'s disk bytes when it is a present hand edit.
    pub log_drifted: Option<&'a [u8]>,
    /// `history.log` exists on disk and is clean (its content is the
    /// database's history).
    pub log_clean: bool,
}

impl TicketUnit<'_> {
    /// The conflict records for `reason`: one per drifted file of the unit
    /// (a clean side has nothing to preserve), `ticket.md` first.
    fn records(&self, ticket: &Ticket, reason: &str) -> Vec<ConflictRecord> {
        let mut out = Vec::new();
        if self.ticket_md_drifted || self.log_drifted.is_none() {
            out.push(ConflictRecord {
                path: format!("{}/ticket.md", self.rel_dir),
                file_hash: file_hash(self.ticket_md),
                db_rev: ticket.revision.clone(),
                reason: reason.to_string(),
                duplicate: None,
                regressed: None,
            });
        }
        if let Some(bytes) = self.log_drifted {
            out.push(self.log_record(ticket, bytes, reason));
        }
        out
    }

    fn log_record(&self, ticket: &Ticket, bytes: &[u8], reason: &str) -> ConflictRecord {
        ConflictRecord {
            path: format!("{}/{}", self.rel_dir, super::HISTORY_LOG),
            file_hash: file_hash(bytes),
            db_rev: ticket.revision.clone(),
            reason: reason.to_string(),
            duplicate: None,
            regressed: None,
        }
    }

    /// The path an import note names: `ticket.md` when it was edited,
    /// else the log.
    fn note_path(&self) -> String {
        if self.ticket_md_drifted || self.log_drifted.is_none() {
            format!("{}/ticket.md", self.rel_dir)
        } else {
            format!("{}/{}", self.rel_dir, super::HISTORY_LOG)
        }
    }
}

/// What [`decide_ticket_unit`] concluded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UnitDecision {
    /// Cleared: the parsed `ticket.md` with the unit's folded history.
    Import(Box<ParsedTicketMd>),
    /// Not importable: one record per drifted file of the unit.
    Conflict(Vec<ConflictRecord>),
}

/// Why a unit could not be parsed: the record goes on the file at fault.
enum UnitParseError {
    TicketMd(String),
    Log(String),
}

/// Parse a unit (no store access): `ticket.md` strictly, then the folded
/// history — the legacy block's items followed by the log
/// ([`crate::model::fold_status_history`]) — and, second, its entries before
/// the fold. The log joins the fold when it was edited, or (as the
/// database's history) when the file still carries a legacy block — an
/// old-binary branch merged into the new layout folds the union of both.
/// Neither → no history source (a status-only edit then appends one entry,
/// as any move does).
fn parse_unit(
    ticket: &Ticket,
    unit: &TicketUnit,
) -> Result<(ParsedTicketMd, Vec<StatusEntry>), UnitParseError> {
    let mut parsed = parse_ticket_md(unit.ticket_md, &ticket.id)
        .map_err(|err| UnitParseError::TicketMd(err.message))?;
    let log_text = match unit.log_drifted {
        Some(bytes) => Some(
            utf8_or_conflict(bytes, super::HISTORY_LOG)
                .map_err(|err| UnitParseError::Log(err.message))?,
        ),
        None if unit.log_clean && !parsed.history_block.is_empty() => Some(
            ticket
                .status_history
                .iter()
                .map(StatusEntry::token)
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        None => None,
    };
    let mut raw = parsed.history_block.join("\n");
    if let Some(log_text) = log_text {
        raw.push('\n');
        raw.push_str(&log_text);
    }
    let lines = crate::model::parse_history_lines(&raw)
        .map_err(|message| UnitParseError::Log(format!("{}: {message}", super::HISTORY_LOG)))?;
    let folded = crate::model::fold_history_entries(lines.clone(), &parsed.status);
    parsed.history = (!folded.is_empty()).then_some(folded);
    Ok((parsed, lines))
}

/// The shared decision for one ticket's `ticket.md` + `history.log` unit
/// (TCK-0130) when either file is a present hand edit — the
/// [`decide_drifted_file`] order applied to the unit, with NO store access
/// so the read-only audit runs it too: (1) parse + fold first (a broken
/// `ticket.md` conflicts on itself, a malformed log line on the log),
/// (2) no row naming either file → conflict, (3) the database moved since
/// the recorded generation → conflict. The last-entry rule runs in
/// [`apply_ticket_md`] (only a CHANGED history must end with `status:`).
pub(crate) fn decide_ticket_unit(
    ticket: &Ticket,
    states: &[MirrorState],
    unit: &TicketUnit,
    base_revision: &str,
    priors: &UnitPriors,
) -> Result<UnitDecision, TicketError> {
    let (parsed, lines) = match parse_unit(ticket, unit) {
        Ok(read) => read,
        Err(UnitParseError::TicketMd(reason)) => {
            let mut records = unit.records(ticket, &reason);
            records.truncate(1); // ticket.md is the file at fault
            return Ok(UnitDecision::Conflict(records));
        }
        Err(UnitParseError::Log(reason)) => {
            let record = match unit.log_drifted {
                Some(bytes) => unit.log_record(ticket, bytes, &reason),
                None => unit.records(ticket, &reason).remove(0),
            };
            return Ok(UnitDecision::Conflict(vec![record]));
        }
    };
    if TicketStatus::parse(&parsed.status).is_none() {
        let err = crate::store::invalid_status(&parsed.status);
        return Ok(UnitDecision::Conflict(unit.records(ticket, &err.message)));
    }
    // Each drifted file answers for itself against its OWN rows (a
    // sibling's fresh row — the clean side this pass rewrote — must never
    // authorize a stale edit). A log with no row yet (the first log a
    // legacy ticket receives) leans on `ticket.md`'s rows.
    let rows_of = |name: &str| -> Vec<&MirrorState> {
        states
            .iter()
            .filter(|state| super::is_ticket_file(&state.path, name))
            .collect()
    };
    let md_rows = rows_of("ticket.md");
    let log_rows = rows_of(super::HISTORY_LOG);
    // No history source at all is no verdict (a status-only edit).
    let verdict = if parsed.history.is_some() {
        history_verdict(
            &lines,
            &parsed.status,
            &ticket.status_history,
            priors.pulled,
        )
    } else {
        HistoryVerdict::Fine
    };
    // TCK-0134 R1: either drifted file is an earlier generation of ours.
    let md_hash = file_hash(unit.ticket_md);
    let regressed = if unit.ticket_md_drifted {
        regressed_generation(&md_rows, &priors.ticket_md, &md_hash)
    } else {
        None
    }
    .or_else(|| {
        unit.log_drifted
            .and_then(|bytes| regressed_generation(&log_rows, &priors.log, &file_hash(bytes)))
    })
    // TCK-0134 R2: the file's history is a strict subset of the database's.
    .or_else(|| match &verdict {
        HistoryVerdict::Regressed(missing) => Some(Regressed::History {
            missing: missing.clone(),
        }),
        _ => None,
    });
    if let Some(regressed) = regressed {
        let records = unit
            .records(ticket, "")
            .into_iter()
            .map(|mut record| {
                record.reason = regressed.reason(&record.path);
                record.regressed = Some(regressed.clone());
                record
            })
            .collect();
        return Ok(UnitDecision::Conflict(records));
    }
    if let HistoryVerdict::Diverged { missing, new } = verdict {
        return Ok(UnitDecision::Conflict(unit.records(
            ticket,
            &format!(
                "history diverged from the database (missing {}; new {}) — a checkout of a \
                 branch where the ticket moved differently",
                missing.join(", "),
                new.join(", ")
            ),
        )));
    }
    let mut checks: Vec<&Vec<&MirrorState>> = Vec::new();
    if unit.ticket_md_drifted || unit.log_drifted.is_none() {
        checks.push(&md_rows);
    }
    if unit.log_drifted.is_some() {
        if !log_rows.is_empty() {
            checks.push(&log_rows);
        } else if !unit.ticket_md_drifted {
            checks.push(&md_rows);
        }
    }
    for rows in checks {
        if rows.is_empty() {
            return Ok(UnitDecision::Conflict(unit.records(
                ticket,
                "no recorded generation state for this file — nothing to compare against",
            )));
        }
        if !db_side_is_clean(rows, ticket, base_revision) {
            return Ok(UnitDecision::Conflict(unit.records(
                ticket,
                &format!(
                    "both sides changed since the last generation (database revision {})",
                    ticket.revision
                ),
            )));
        }
    }
    Ok(UnitDecision::Import(Box::new(parsed)))
}

/// What importing one ticket unit produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UnitOutcome {
    Imported(ImportNote),
    Conflict(Vec<ConflictRecord>),
}

/// Attempt the import of a ticket unit (see [`decide_ticket_unit`]) and,
/// when cleared, apply it through [`apply_ticket_md`].
pub(crate) fn import_ticket_unit(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    states: &[MirrorState],
    unit: &TicketUnit,
    base_revision: &str,
    hold: Option<&str>,
) -> Result<UnitOutcome, TicketError> {
    let priors = UnitPriors::load(resolved, ticket, unit)?;
    match decide_ticket_unit(ticket, states, unit, base_revision, &priors)? {
        UnitDecision::Conflict(records) => Ok(UnitOutcome::Conflict(records)),
        // TCK-0134: the git pause holds an importable edit as a conflict.
        UnitDecision::Import(_) if hold.is_some() => Ok(UnitOutcome::Conflict(
            unit.records(ticket, hold.unwrap_or("paused")),
        )),
        UnitDecision::Import(parsed) => {
            let path = unit.note_path();
            match apply_ticket_md(resolved, ticket, *parsed, &path, String::new(), false)? {
                ImportOutcome::Imported(note) => Ok(UnitOutcome::Imported(note)),
                ImportOutcome::Conflict(record) => {
                    Ok(UnitOutcome::Conflict(unit.records(ticket, &record.reason)))
                }
            }
        }
    }
}

/// Attempt the import of one PRESENT, hash-changed document file (the caller
/// has already classified it Drifted and confirmed it exists): run the
/// shared decision ([`decide_drifted_file`], steps 1-3 above) and, when it
/// clears the edit, apply the diff through the normal mutation helpers
/// (step 4).
#[allow(clippy::too_many_arguments)]
pub(crate) fn import_drifted_file(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    states: &[MirrorState],
    rel_dir: &str,
    name: &str,
    base_revision: &str,
    hold: Option<&str>,
) -> Result<ImportOutcome, TicketError> {
    let rel_path = format!("{rel_dir}/{name}");
    let bytes = std::fs::read(resolved.root.join(&rel_path)).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot read the mirror file {rel_path}: {err}"),
        )
    })?;
    let hash_now = file_hash(&bytes);
    let prior = prior_generations(resolved, ticket, name)?;
    match decide_drifted_file(ticket, states, rel_dir, name, &bytes, base_revision, &prior)? {
        DriftDecision::Conflict(record) => Ok(ImportOutcome::Conflict(record)),
        // TCK-0134: the git pause holds an importable edit as a conflict.
        DriftDecision::ImportDocument(..) if hold.is_some() => {
            Ok(ImportOutcome::Conflict(ConflictRecord {
                path: rel_path,
                file_hash: hash_now,
                db_rev: ticket.revision.clone(),
                reason: hold.unwrap_or("paused").to_string(),
                duplicate: None,
                regressed: None,
            }))
        }
        DriftDecision::ImportDocument(target, document) => apply_document_md(
            resolved, ticket, target, document, &rel_path, hash_now, false,
        ),
    }
}

/// The `--keep-file` seam (TCK-0018): import one PRESENT conflicted file
/// **ignoring the DB-unchanged guard** — the human explicitly said the file
/// side wins, so "both sides changed" is the expected state, not a blocker.
/// Everything else about the import is unchanged: parse + validate FIRST,
/// then apply the diff through the normal mutation helpers (hashes,
/// revision, FTS and comment re-anchoring all run).
///
/// Failure semantics are the flag's contract: a parse or validation failure
/// is a **hard error** that leaves nothing applied — the strict parsers run
/// before any store call, and `update_ticket` validates title/theme before
/// its transaction, so the error paths below can only fire before the first
/// write (spec-silent corner: a `set_ticket_content` failure after a
/// frontmatter import applied would leave the metadata half in — not
/// reachable through validation, and the file keeps its bytes either way).
/// The caller lands the canonical bytes afterwards via
/// [`super::regenerate_file_forced`] (a full ticket regeneration could not
/// be used: its guard would re-classify the just-imported file as
/// conflicted, and forcing it would clobber unresolved sibling conflicts).
pub(crate) fn force_import_file(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    rel_dir: &str,
    name: &str,
) -> Result<ImportNote, TicketError> {
    let rel_path = format!("{rel_dir}/{name}");
    let bytes = std::fs::read(resolved.root.join(&rel_path)).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot read the mirror file {rel_path}: {err}"),
        )
    })?;
    let hard = |err: TicketError| {
        err.with_details(serde_json::json!({
            "path": rel_path,
            "applied": false,
        }))
    };
    if let Some(target) = super::document_target(name) {
        let document = parse_document_md(&bytes, name).map_err(hard)?;
        return match apply_document_md(
            resolved,
            ticket,
            target,
            document,
            &rel_path,
            crate::hashes::file_hash(&bytes),
            true,
        )? {
            ImportOutcome::Imported(note) => Ok(note),
            ImportOutcome::Conflict(record) => Err(TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "{} cannot be force-imported: {}",
                    record.path, record.reason
                ),
            )),
        };
    }
    match name {
        "ticket.md" | super::HISTORY_LOG => {
            // TCK-0130: the unit imports whole — whichever file was named,
            // the other's hand edit (if any) rides along.
            let unit = super::load_ticket_unit(resolved, ticket, rel_dir)?;
            let view = unit.view(rel_dir);
            let parsed = match parse_unit(ticket, &view) {
                Ok((parsed, _)) => parsed,
                Err(UnitParseError::TicketMd(message)) | Err(UnitParseError::Log(message)) => {
                    return Err(hard(TicketError::new(ErrorKind::Invalid, message)))
                }
            };
            let path = view.note_path();
            match apply_ticket_md(resolved, ticket, parsed, &path, String::new(), true)? {
                ImportOutcome::Imported(note) => Ok(note),
                // Force mode converts every would-be conflict into an Err
                // before returning; reaching here is a programming slip.
                ImportOutcome::Conflict(record) => Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "{} cannot be force-imported: {}",
                        record.path, record.reason
                    ),
                )),
            }
        }
        // questions.md is never imported (Q-034) — not even by force.
        other => Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "{other} is never imported (questions.md is a generated read-only view, \
                 Q-034) — resolve its conflict with ticket sync --keep-db instead"
            ),
        )),
    }
}

/// The DB side of the import decision: has the ticket moved since this
/// file was last generated? A row whose `ticket_revision` is the ticket's
/// CURRENT revision means the DB is untouched since that generation;
/// `base_revision` (the pass-start revision) is accepted too, because the
/// only movement it can hide is an import of a SIBLING file earlier in
/// the same pass — the DB change the file itself asked for, which must
/// not strand a joint hand edit (see the decision order note above).
fn db_side_is_clean(rows: &[&MirrorState], ticket: &Ticket, base_revision: &str) -> bool {
    rows.iter()
        .any(|row| row.ticket_revision == ticket.revision || row.ticket_revision == base_revision)
}

/// Apply a parsed `ticket.md`: field-by-field frontmatter diff through
/// [`Store::update_ticket`], then the description through
/// [`Store::set_ticket_content`] (hashes/revision/FTS/re-anchoring all run
/// inside those). `status` is parsed here (the patch speaks the enum);
/// title/theme validation is the store's (mapped to a conflict when
/// `!force`, a hard error when `force` — see [`force_import_file`]).
fn apply_ticket_md(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    parsed: ParsedTicketMd,
    rel_path: &str,
    hash_now: String,
    force: bool,
) -> Result<ImportOutcome, TicketError> {
    let conflict = |reason: String| {
        ImportOutcome::Conflict(ConflictRecord {
            path: rel_path.to_string(),
            file_hash: hash_now.clone(),
            db_rev: ticket.revision.clone(),
            reason,
            duplicate: None,
            regressed: None,
        })
    };

    let status = match TicketStatus::parse(&parsed.status) {
        Some(status) => status,
        None => {
            let err = crate::store::invalid_status(&parsed.status);
            if force {
                return Err(err);
            }
            return Ok(conflict(err.message));
        }
    };

    let mut fields: Vec<&str> = Vec::new();
    let mut patch = TicketPatch::default();
    if parsed.title != ticket.title {
        patch.title = Some(parsed.title.clone());
        fields.push("title");
    }
    // TCK-0108: the file's stamp rides a status change only when the file
    // moved it too (the edit came from a clone that made the move); a stamp
    // left at the DB's value means a hand edit of `status:` alone → now.
    let mut status_stamp: Option<String> = None;
    if status.as_str() != ticket.status {
        patch.status = Some(status);
        fields.push("status");
        if let Some(stamp) = &parsed.status_changed {
            if *stamp != ticket.status_changed_at {
                if !is_canonical_timestamp(stamp) {
                    let err = TicketError::new(
                        ErrorKind::Invalid,
                        format!(
                            "status_changed timestamp {stamp:?} is not in the canonical \
                             format 2026-08-24T18:00:00Z"
                        ),
                    );
                    if force {
                        return Err(err);
                    }
                    return Ok(conflict(err.message));
                }
                status_stamp = Some(stamp.clone());
            }
        }
    }
    // TCK-0118: a list that differs from the database's replaces it whole
    // (the store makes `status_changed_at` follow its last entry); it must
    // end with the file's status. An unchanged list is no edit.
    let history_edit: Option<Vec<StatusEntry>> = parsed
        .history
        .clone()
        .filter(|history| *history != ticket.status_history);
    if let Some(history) = &history_edit {
        if let Some(reason) = history_mismatch(history, status.as_str()) {
            if force {
                return Err(TicketError::new(ErrorKind::Invalid, reason));
            }
            return Ok(conflict(reason));
        }
        fields.push("history");
    }
    if parsed.theme != ticket.theme {
        patch.theme = Some(parsed.theme.clone());
        fields.push("theme");
    }
    if parsed.release != ticket.release {
        patch.release = Some(parsed.release);
        fields.push("release");
    }
    // TCK-0137: the assignee — a changed value sets it, a removed line
    // clears it (revision-covered, so the import decision already saw it).
    if parsed.assignee != ticket.assignee {
        patch.assignee = Some(parsed.assignee.clone());
        fields.push("assignee");
    }
    // TCK-0116: the parent diff is validated BEFORE any write (a bad id
    // conflicts with nothing applied) and applied last. A hand edit of the
    // line is a difference from the value last GENERATED into the file
    // (`mirror_parents`) — parent ops never move the revision, so a
    // DB-side change (a purge, a replace) the file has not caught up with
    // must not read as the human re-asserting the old value. Without a
    // record (pre-v10 generation, keep-file on an adopted file) the DB's
    // current parent is the baseline.
    // TCK-0128: a hand-written legacy parent id resolves through its alias.
    // TCK-0132: an id another clone purged (`_purged.log`) is dropped with
    // a note — the purge propagated; it is never a conflict.
    let purged = super::purged::purged_ids(resolved)?;
    let mut notes: Vec<String> = Vec::new();
    let mut parsed_parent = match &parsed.parent {
        Some(parent) => Some(resolved.store.resolve_ticket_id(parent)?),
        None => None,
    };
    if let Some(parent) = parsed_parent.as_ref().filter(|p| purged.contains_key(*p)) {
        notes.push(format!(
            "{rel_path}: parent: {parent} was purged by another clone — dropped"
        ));
        parsed_parent = None;
    }
    let current_parent = resolved.store.parent_of(&ticket.id)?;
    let baseline = match resolved.store.mirror_parent_generated(&ticket.id)? {
        Some(generated) => generated,
        None => current_parent.clone(),
    };
    let parent_change = parsed_parent != baseline && parsed_parent != current_parent;
    if parent_change {
        if let Some(parent) = &parsed_parent {
            // TCK-0132: a tombstoned parent is accepted on import.
            if let Err(err) = resolved.store.parent_check_imported(&ticket.id, parent) {
                let err = TicketError::new(
                    err.kind,
                    format!("parent: {parent} cannot be imported: {}", err.message),
                );
                if force {
                    return Err(err);
                }
                return map_store_error(err, conflict);
            }
        }
        fields.push("parent");
    }
    // TCK-0132: `blocks:`/`related:` — the 3-way set merge against the
    // value last GENERATED into the file (link ops never move the
    // revision): adds = (F − B) − D, removes = (B − F) ∩ D. No baseline
    // (a pre-v14 generation, adoption) or `--keep-file` → B := D, so the
    // file wins on every difference. Adds are validated here, before any
    // field applies (unknown, foreign or self → conflict; a tombstoned
    // target is accepted). `related` is symmetric: both endpoints render
    // the edge, so a changed edge regenerates the other side too.
    let links_now = resolved.store.ticket_links(&ticket.id)?;
    let generated = if force {
        None
    } else {
        resolved.store.mirror_lines_generated(&ticket.id)?
    };
    let resolve_set = |ids: &[String]| -> Result<BTreeSet<String>, TicketError> {
        ids.iter()
            .map(|id| resolved.store.resolve_ticket_id(id.trim()))
            .collect()
    };
    let mut link_ops: Vec<(crate::store::LinkKind, Vec<String>, Vec<String>)> = Vec::new();
    for (kind, file_ids, base_ids, db_ids) in [
        (
            crate::store::LinkKind::Blocks,
            &parsed.blocks,
            generated.as_ref().map(|g| &g.blocks),
            &links_now.blocks,
        ),
        (
            crate::store::LinkKind::Related,
            &parsed.related,
            generated.as_ref().map(|g| &g.related),
            &links_now.related,
        ),
    ] {
        let mut file_set = resolve_set(file_ids)?;
        file_set.retain(|id| {
            let gone = purged.contains_key(id);
            if gone {
                notes.push(format!(
                    "{rel_path}: {}: {id} was purged by another clone — dropped",
                    kind.as_str()
                ));
            }
            !gone
        });
        let db_set: BTreeSet<String> = db_ids.iter().cloned().collect();
        let base_set = match base_ids {
            Some(ids) => resolve_set(ids)?,
            None => db_set.clone(),
        };
        let (adds, removes) = link_set_diff(&file_set, &base_set, &db_set);
        for other in &adds {
            if let Err(err) = resolved.store.link_import_check(&ticket.id, other) {
                let err = TicketError::new(
                    err.kind,
                    format!(
                        "{}: {other} cannot be imported: {}",
                        kind.as_str(),
                        err.message
                    ),
                );
                if force {
                    return Err(err);
                }
                return map_store_error(err, conflict);
            }
        }
        if !adds.is_empty() || !removes.is_empty() {
            fields.push(kind.as_str());
            link_ops.push((kind, adds, removes));
        }
    }
    // TCK-0132: `deleted:` against its generated baseline (soft delete
    // never moves the revision — the parent-style rule): deleted in the
    // file, not in the baseline, live in the database → soft delete with
    // the file's stamp; deleted in the baseline, gone from the file,
    // tombstoned in the database → restore; a stamp-only edit is ignored.
    if let Some(stamp) = &parsed.deleted {
        if !is_canonical_timestamp(stamp) {
            let err = TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "deleted timestamp {stamp:?} is not in the canonical format \
                     2026-08-24T18:00:00Z"
                ),
            );
            if force {
                return Err(err);
            }
            return Ok(conflict(err.message));
        }
    }
    let db_deleted = ticket.deleted_at.is_some();
    let base_deleted = match &generated {
        Some(lines) => lines.deleted.is_some(),
        None => db_deleted,
    };
    let delete_stamp = parsed
        .deleted
        .clone()
        .filter(|_| !base_deleted && !db_deleted);
    let restore = parsed.deleted.is_none() && base_deleted && db_deleted;
    if delete_stamp.is_some() || restore {
        fields.push("deleted");
    }
    if restore {
        // Before the field patch: the store refuses to patch a tombstone.
        if let Err(err) = resolved.store.restore_ticket(&ticket.id) {
            if force {
                return Err(err);
            }
            return map_store_error(err, conflict);
        }
    }
    // TCK-0133: the board rank (range-checked by the parser). An edit only
    // when its key differs from the database's: a status edit that kept
    // the old rank appends to the target column's tail (the store's move
    // rule), a pulled move carrying its new rank keeps that place, and a
    // closed status carries no order.
    let rank_edit: Option<String> = parsed
        .rank
        .filter(|_| !status.is_closed())
        .map(crate::store::rank::key)
        .filter(|key| ticket.card_rank.as_deref() != Some(key.as_str()));
    if rank_edit.is_some() {
        fields.push("rank");
    }
    if !patch.is_empty() || history_edit.is_some() {
        // A re-space here would only follow a malformed tail key; the
        // neighbours it re-keys are healed by the sync catch-up (their
        // clean `rank:` lines trail the database).
        if let Err(err) = resolved.store.update_ticket_imported(
            &ticket.id,
            &patch,
            status_stamp.as_deref(),
            history_edit.as_deref(),
        ) {
            if force {
                return Err(err);
            }
            return map_store_error(err, conflict);
        }
    }
    if let Some(key) = &rank_edit {
        if let Err(err) = resolved.store.set_card_rank_imported(&ticket.id, Some(key)) {
            if force {
                return Err(err);
            }
            return map_store_error(err, conflict);
        }
    }

    let mut note = ImportNote {
        path: rel_path.to_string(),
        fields: fields.into_iter().map(str::to_string).collect(),
        desc_lines: None,
        spec_lines: None,
        reanchored: 0,
        reanchor_fuzzy: 0,
        reanchor_drifted: 0,
        ..ImportNote::default()
    };
    let new_desc = canonicalize_document(&parsed.description);
    if new_desc != ticket.description {
        match resolved
            .store
            .set_ticket_content(&ticket.id, ContentTarget::Desc, &new_desc)
        {
            Ok(write) => {
                note.desc_lines = Some((
                    canonical_line_count(&ticket.description),
                    canonical_line_count(&write.new.description),
                ));
                note.reanchored = write.reanchor.reanchored();
                note.reanchor_fuzzy = write.reanchor.fuzzy;
                note.reanchor_drifted = write.reanchor.drifted;
            }
            Err(err) => {
                if force {
                    return Err(err);
                }
                return map_store_error(err, conflict);
            }
        }
    }
    if parent_change {
        let applied = match (&parsed_parent, &current_parent) {
            (Some(parent), _) => resolved.store.parent_set_imported(&ticket.id, parent),
            (None, Some(_)) => resolved.store.parent_clear_imported(&ticket.id),
            (None, None) => Ok(()),
        };
        if let Err(err) = applied {
            if force {
                return Err(err);
            }
            return map_store_error(err, conflict);
        }
    }
    for (kind, adds, removes) in link_ops {
        for other in &adds {
            let cycle = resolved.store.link_import(&ticket.id, kind, other)?;
            if let Some(cycle) = cycle {
                note.cycles.push(cycle);
            }
            if kind == crate::store::LinkKind::Related {
                note.touched.push(other.clone());
            }
        }
        for other in &removes {
            resolved.store.link_unimport(&ticket.id, kind, other)?;
            if kind == crate::store::LinkKind::Related {
                note.touched.push(other.clone());
            }
        }
    }
    if let Some(stamp) = &delete_stamp {
        // After every field: the store refuses to patch a tombstone.
        if let Err(err) = resolved.store.soft_delete_ticket_at(&ticket.id, stamp) {
            if force {
                return Err(err);
            }
            return map_store_error(err, conflict);
        }
    }
    note.touched.sort();
    note.touched.dedup();
    note.notes = notes;
    Ok(ImportOutcome::Imported(note))
}

/// The 3-way set merge of one link list (TCK-0132): `file` (F) against the
/// generated `base` (B) and the database's current `db` (D). Only what the
/// file changed applies — `adds = (F − B) − D`, `removes = (B − F) ∩ D` —
/// so a DB-side change since the generation survives, and the result is
/// idempotent (adding a present edge or removing an absent one is no op).
pub fn link_set_diff(
    file: &BTreeSet<String>,
    base: &BTreeSet<String>,
    db: &BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    let adds = file
        .difference(base)
        .filter(|id| !db.contains(*id))
        .cloned()
        .collect();
    let removes = base
        .difference(file)
        .filter(|id| db.contains(*id))
        .cloned()
        .collect();
    (adds, removes)
}

/// Apply a parsed document file (content-only import).
fn apply_document_md(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    target: ContentTarget,
    document: String,
    rel_path: &str,
    hash_now: String,
    force: bool,
) -> Result<ImportOutcome, TicketError> {
    let conflict = |reason: String| {
        ImportOutcome::Conflict(ConflictRecord {
            path: rel_path.to_string(),
            file_hash: hash_now.clone(),
            db_rev: ticket.revision.clone(),
            reason,
            duplicate: None,
            regressed: None,
        })
    };
    let mut note = ImportNote {
        path: rel_path.to_string(),
        ..ImportNote::default()
    };
    if document != target.document(ticket) {
        match resolved
            .store
            .set_ticket_content(&ticket.id, target, &document)
        {
            Ok(write) => {
                let lines = Some((
                    canonical_line_count(target.document(ticket)),
                    canonical_line_count(target.document(&write.new)),
                ));
                match target {
                    ContentTarget::Desc => note.desc_lines = lines,
                    ContentTarget::Spec => note.spec_lines = lines,
                    ContentTarget::Report => note.report_lines = lines,
                }
                note.reanchored = write.reanchor.reanchored();
                note.reanchor_fuzzy = write.reanchor.fuzzy;
                note.reanchor_drifted = write.reanchor.drifted;
            }
            Err(err) => {
                if force {
                    return Err(err);
                }
                return map_store_error(err, conflict);
            }
        }
    }
    Ok(ImportOutcome::Imported(note))
}

/// Store rejections while importing are conflicts (invalid theme, a
/// control-character title, mutating a tombstone, …) — the file is
/// preserved and TCK-0018 resolves. Operational failures propagate.
fn map_store_error(
    err: TicketError,
    conflict: impl FnOnce(String) -> ImportOutcome,
) -> Result<ImportOutcome, TicketError> {
    match err.kind {
        ErrorKind::Invalid | ErrorKind::Conflict | ErrorKind::NotFound => Ok(conflict(err.message)),
        ErrorKind::Storage | ErrorKind::Io | ErrorKind::NotImplemented | ErrorKind::Usage => {
            Err(err)
        }
    }
}

// --- static conflicts (sync path) --------------------------------------------------

/// The conflict reasons for drifted files that no import attempt covers —
/// the `ticket sync` walk calls this for tickets it does NOT regenerate
/// (no present drifted importable file): a hand-edited
/// `questions.md` (never imported, Q-034) and files deleted while their
/// hash is recorded (never resurrected — TCK-0018 owns resolution). A
/// PRESENT drifted importable file never reaches here: the mutating
/// pass attempts its import ([`import_drifted_file`]) and the read-only
/// audit previews the same decision ([`decide_drifted_file`]).
pub(crate) fn static_conflicts(
    root: &std::path::Path,
    mirror: &super::TicketMirror,
    ticket: &Ticket,
    verdicts: [super::FileAudit; super::MIRROR_FILES.len()],
) -> Result<Vec<ConflictRecord>, TicketError> {
    let Some(rel_dir) = &mirror.rel_dir else {
        return Ok(Vec::new());
    };
    let mut records = Vec::new();
    for (index, name) in super::MIRROR_FILES.iter().enumerate() {
        if verdicts[index] != super::FileAudit::Drifted {
            continue;
        }
        let rel_path = format!("{rel_dir}/{name}");
        let abs = root.join(&rel_path);
        if !abs.exists() {
            records.push(ConflictRecord {
                path: rel_path,
                file_hash: recorded_hash(mirror, name),
                db_rev: ticket.revision.clone(),
                reason: "deleted while its generated hash is recorded — never resurrected; \
                         --keep-db regenerates it"
                    .to_string(),
                duplicate: None,
                regressed: None,
            });
            continue;
        }
        if *name != "questions.md" {
            // A present drifted importable file: the import
            // decision owns these (see the doc comment) — nothing to
            // record here.
            continue;
        }
        let hash_now = file_hash(&std::fs::read(&abs).map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot read the mirror file {rel_path}: {err}"),
            )
        })?);
        records.push(ConflictRecord {
            path: rel_path,
            file_hash: hash_now,
            db_rev: ticket.revision.clone(),
            reason: "questions.md is a generated read-only view — edits are never imported (Q-034)"
                .to_string(),
            duplicate: None,
            regressed: None,
        });
    }
    Ok(records)
}

/// The recorded hash of one file name (any row — they describe the same
/// generated bytes), or the empty string when none exists.
pub(crate) fn recorded_hash(mirror: &super::TicketMirror, name: &str) -> String {
    mirror
        .states
        .iter()
        .find(|state| super::is_ticket_file(&state.path, name))
        .map(|state| state.hash.clone())
        .unwrap_or_default()
}

// --- adoption (no-row directories) --------------------------------------------------

/// What attempting one no-row directory produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AdoptOutcome {
    /// Adopted; the records are the forced regeneration's conflicts
    /// (TCK-0131: a `discussion.jsonl` that does not parse).
    Adopted(AdoptionNote, Vec<ConflictRecord>),
    /// TCK-0116/TCK-0132: adopted, but the file names a `parent:` or
    /// `blocks:`/`related:` targets — they may be other directories of the
    /// same adoption run, so the edges, the forced regeneration and the
    /// asset reconcile wait for [`finish_adoption`] after every directory
    /// has adopted.
    AdoptedPending(AdoptionNote, PendingLinks),
    Conflict(ConflictRecord),
}

/// The link lines an adopted `ticket.md` names (TCK-0132 generalizes
/// TCK-0116's pending parent), set once every directory of the run exists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PendingLinks {
    pub parent: Option<String>,
    pub blocks: Vec<String>,
    pub related: Vec<String>,
}

impl PendingLinks {
    fn is_empty(&self) -> bool {
        self.parent.is_none() && self.blocks.is_empty() && self.related.is_empty()
    }
}

/// The per-pass reads of one adoption batch (TCK-stcf): taken once by
/// [`crate::sync::adopt_new_dirs`] under the mirror lock and shared by
/// every [`adopt_dir`] / [`finish_adoption`] of the batch — one task-dir
/// listing and one `_purged.log` fold instead of one per directory.
#[derive(Debug)]
pub(crate) struct AdoptionPass {
    /// The task dir's directory names, kept current by the pass's own
    /// renames and creations.
    pub dirs: super::DirIndex,
    /// [`super::purged::purged_ids`] at the start of the pass (adoption
    /// never appends to `_purged.log`).
    pub purged: HashMap<String, String>,
}

impl AdoptionPass {
    pub(crate) fn new(resolved: &ResolvedProject, rel_task: &str) -> Result<Self, TicketError> {
        Ok(AdoptionPass {
            dirs: super::DirIndex::build(resolved, rel_task)?,
            purged: super::purged::purged_ids(resolved)?,
        })
    }
}

/// The adoption conflict for a directory whose id another clone purged
/// (TCK-0132, `_purged.log`): a stale branch reintroduced it. Never
/// adopted silently.
pub(crate) fn purged_reason(at: &str) -> String {
    format!(
        "purged on {at} by another clone — --keep-db purges it here too, --keep-file \
         restores it"
    )
}

/// Attempt to adopt one hand-authored directory (no ticket row, no
/// `mirror_state` rows, contains `ticket.md`): parse + validate, create
/// the row preserving the file's identity, then force a full regeneration
/// (the caller passes the force flag; the canonicalization diff — and
/// possibly a directory rename onto the canonical slug — is expected).
/// Invalid anything → conflict, every file preserved.
pub(crate) fn adopt_dir(
    resolved: &ResolvedProject,
    rel_task: &str,
    dir_name: &str,
    dir_id: &str,
    pass: &mut AdoptionPass,
) -> Result<AdoptOutcome, TicketError> {
    let _lock = super::lock::acquire(resolved)?;
    let rel_dir = format!("{rel_task}/{dir_name}");
    let rel_path = format!("{rel_dir}/ticket.md");
    let abs_dir = resolved.root.join(&rel_dir);
    let bytes = std::fs::read(abs_dir.join("ticket.md"))
        .map_err(|err| TicketError::new(ErrorKind::Io, format!("cannot read {rel_path}: {err}")))?;
    let hash_now = file_hash(&bytes);
    let conflict = |reason: String| {
        AdoptOutcome::Conflict(ConflictRecord {
            path: rel_path.clone(),
            file_hash: hash_now.clone(),
            db_rev: String::new(),
            reason,
            duplicate: None,
            regressed: None,
        })
    };

    let parsed = match parse_ticket_md(&bytes, dir_id) {
        Ok(parsed) => parsed,
        Err(err) => return Ok(conflict(err.message)),
    };
    // TCK-0132: an id another clone purged is never adopted silently.
    if let Some(at) = pass.purged.get(dir_id) {
        return Ok(conflict(purged_reason(at)));
    }
    // TCK-0132: a tombstone adopts tombstoned (no resurrection).
    let deleted_at = match &parsed.deleted {
        Some(stamp) if !is_canonical_timestamp(stamp) => {
            return Ok(conflict(format!(
                "deleted timestamp {stamp:?} is not in the canonical format \
                 2026-08-24T18:00:00Z"
            )))
        }
        other => other.clone(),
    };

    // Identity (TCK-0128): the id must belong to THIS project — a hash id
    // (`<SC>-k3v9`), or a legacy id (`<SC>-0042`) that is not already an
    // alias — so adoption can never plant a foreign or malformed id, nor
    // resurrect a pre-migration directory next to its migrated ticket.
    let sc = &resolved.shortcode;
    if crate::ids::is_legacy_id(sc, dir_id) {
        if let Some(new) = resolved.store.alias_target(dir_id)? {
            return Ok(conflict(format!(
                "{dir_id} was migrated to {new}; this directory predates the id migration (a \
                 branch from before it was merged) — copy any edits worth keeping into {new}, \
                 then delete this directory"
            )));
        }
        if parsed.was.is_some() {
            return Ok(conflict(format!(
                "was: is only valid on a hash id, not on the legacy id {dir_id}"
            )));
        }
    } else if !crate::ids::is_hash_id(sc, dir_id) {
        return Ok(conflict(format!(
            "id {dir_id} does not belong to project {sc} — expected the {sc}-<id> shape \
             (e.g. {sc}-k3v9)"
        )));
    }
    if let Some(was) = &parsed.was {
        if !crate::ids::is_legacy_id(sc, was) {
            return Ok(conflict(format!(
                "was: {was} is not a legacy {sc} id (expected the {sc}-NNNN shape)"
            )));
        }
        if let Some(target) = resolved.store.alias_target(was)? {
            if target != dir_id {
                return Ok(conflict(format!(
                    "was: {was} is already the alias of {target}, not {dir_id}"
                )));
            }
        }
    }
    let status = match TicketStatus::parse(&parsed.status) {
        Some(status) => status,
        None => {
            let err = crate::store::invalid_status(&parsed.status);
            return Ok(conflict(err.message));
        }
    };

    // Timestamps: preserved verbatim from the frontmatter, so they must be
    // well-formed (the canonical second-precision UTC format — everything
    // downstream, `monotonic_after` included, leans on it).
    let timestamp = |field: &str, value: &Option<String>| -> Result<String, String> {
        match value {
            Some(value) => {
                if is_canonical_timestamp(value) {
                    Ok(value.clone())
                } else {
                    Err(format!(
                        "{field} timestamp {value:?} is not in the canonical format \
                         2026-08-24T18:00:00Z"
                    ))
                }
            }
            None => Err(format!(
                "{field} is required for adoption (the file's identity is \
                                 preserved, not re-stamped)"
            )),
        }
    };
    let created_at = match timestamp("created", &parsed.created) {
        Ok(value) => value,
        Err(reason) => return Ok(conflict(reason)),
    };
    // TCK-0129: `modified:` is a legacy line — optional, but a present
    // value must still be well-formed (a malformed one conflicts).
    let legacy_modified = match &parsed.modified {
        Some(_) => match timestamp("modified", &parsed.modified) {
            Ok(value) => Some(value),
            Err(reason) => return Ok(conflict(reason)),
        },
        None => None,
    };
    let closed_at = match &parsed.closed {
        Some(value) => match timestamp("closed", &parsed.closed) {
            Ok(_) => Some(value.clone()),
            Err(reason) => return Ok(conflict(reason)),
        },
        None => None,
    };
    // TCK-0108: optional — pre-TCK-0108 files lack the line and default
    // like the v8 backfill (`closed`, else `modified`; q-000029), else
    // `created` (TCK-0129: a file may carry neither line).
    let mut status_changed_at = match &parsed.status_changed {
        Some(_) => match timestamp("status_changed", &parsed.status_changed) {
            Ok(value) => value,
            Err(reason) => return Ok(conflict(reason)),
        },
        None => closed_at
            .clone()
            .or_else(|| legacy_modified.clone())
            .unwrap_or_else(|| created_at.clone()),
    };
    // TCK-0118: an adopted history (a fresh clone) is the record of every
    // move; it must end with the file's status, and the stamp follows it.
    // TCK-0130: the history lives in `history.log` — folded together with
    // a legacy `history:` block when the file still carries one (an
    // invalid log line conflicts on the log, every file preserved).
    let log_path = format!("{rel_dir}/{}", super::HISTORY_LOG);
    let status_history = match std::fs::read(abs_dir.join(super::HISTORY_LOG)) {
        Ok(log_bytes) => {
            let log_conflict = |reason: String| {
                AdoptOutcome::Conflict(ConflictRecord {
                    path: log_path.clone(),
                    file_hash: file_hash(&log_bytes),
                    db_rev: String::new(),
                    reason,
                    duplicate: None,
                    regressed: None,
                })
            };
            let log_text = match utf8_or_conflict(&log_bytes, super::HISTORY_LOG) {
                Ok(text) => text,
                Err(err) => return Ok(log_conflict(err.message)),
            };
            let mut raw = parsed.history_block.join("\n");
            raw.push('\n');
            raw.push_str(&log_text);
            match crate::model::fold_status_history(&raw, &parsed.status) {
                Ok(folded) => folded,
                Err(message) => {
                    return Ok(log_conflict(format!("{}: {message}", super::HISTORY_LOG)))
                }
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            parsed.history.clone().unwrap_or_default()
        }
        Err(err) => {
            return Err(TicketError::new(
                ErrorKind::Io,
                format!("cannot read {log_path}: {err}"),
            ))
        }
    };
    if let Some(reason) = history_mismatch(&status_history, status.as_str()) {
        return Ok(conflict(reason));
    }
    if let Some(last) = status_history.last() {
        status_changed_at = last.at.clone();
    }
    // TCK-0129: the file no longer carries `modified:` — derive the latest
    // activity the file itself proves. Deterministic (two clones adopting
    // one commit agree) and never "now" or a file mtime (a checkout stamps
    // every mtime with the checkout time). String max is the time max:
    // every input is a validated canonical timestamp. A legacy `modified:`
    // keeps its exact value whenever it is the latest.
    let modified_at = adopted_modified_at(
        &created_at,
        closed_at.as_deref(),
        &status_changed_at,
        status_history.last().map(|entry| entry.at.as_str()),
        legacy_modified.as_deref(),
    );

    // The spec and the report ride along when the directory carries them.
    let (mut spec, mut report) = (String::new(), String::new());
    for (name, document) in [("spec.md", &mut spec), (super::REPORT_MD, &mut report)] {
        match std::fs::read(abs_dir.join(name)) {
            Ok(bytes) => match parse_document_md(&bytes, name) {
                Ok(parsed) => *document = parsed,
                Err(err) => return Ok(conflict(err.message)),
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(TicketError::new(
                    ErrorKind::Io,
                    format!("cannot read {rel_dir}/{name}: {err}"),
                ))
            }
        }
    }

    // Create through the normal pipeline shape (validation, hashes, FTS in
    // one transaction) preserving the file's identity.
    let input = AdoptTicket {
        id: dir_id.to_string(),
        was: parsed.was.clone(),
        title: parsed.title,
        status,
        theme: parsed.theme,
        release: parsed.release,
        created_at,
        modified_at,
        closed_at,
        status_changed_at,
        status_history,
        report,
        // TCK-0133: the file's rank (range-checked by the parser) — the
        // column order a fresh clone restores from the files alone.
        card_rank: parsed.rank.map(crate::store::rank::key),
        description: canonicalize_document(&parsed.description),
        spec,
        deleted_at,
        // TCK-0137: the file's assignee (validated by the parser).
        assignee: parsed.assignee,
    };
    let adopted = match resolved.store.adopt_ticket(input) {
        Ok(ticket) => ticket,
        Err(err) => match err.kind {
            ErrorKind::Invalid | ErrorKind::Conflict => return Ok(conflict(err.message)),
            _ => return Err(err),
        },
    };
    let pending = PendingLinks {
        parent: parsed.parent,
        blocks: parsed.blocks,
        related: parsed.related,
    };
    if !pending.is_empty() {
        return Ok(AdoptOutcome::AdoptedPending(
            AdoptionNote {
                path: rel_path,
                id: adopted.id,
            },
            pending,
        ));
    }
    // Full canonical regeneration (forced — the guard has no recorded
    // state to consult for a just-adopted directory; overwriting the hand
    // bytes with the render of the just-adopted content IS the expected
    // one-time canonicalization).
    let regen = super::regenerate_ticket_forced_in(resolved, &adopted.id, &mut pass.dirs)?;
    // TCK-0086: an adopted directory's `assets/` children (a fresh clone,
    // a hand-authored media dir) adopt as asset rows in the same pass —
    // the audit ran before this directory existed as a row, so nothing
    // else would pick them up this run.
    let assets = super::assets::reconcile_ticket_in(resolved, &adopted.id, Some(&pass.dirs))?;
    let mut conflicts = regen.conflicts;
    conflicts.extend(assets.conflicts);
    Ok(AdoptOutcome::Adopted(
        AdoptionNote {
            path: rel_path,
            id: adopted.id,
        },
        conflicts,
    ))
}

/// Finish an [`AdoptOutcome::AdoptedPending`] (TCK-0116, TCK-0132), once
/// every directory of the run has adopted: set the parent edge and the
/// `blocks`/`related` edges, then the forced regeneration and asset
/// reconcile [`adopt_dir`] deferred. A target that cannot be linked
/// (unknown id, foreign, self, a parent cycle) is a CONFLICT on the adopted
/// `ticket.md` — the file keeps its bytes (never a silent drop of the
/// line): `--keep-file` re-imports it once the id is fixed, `--keep-db`
/// regenerates without it. A target another clone purged is dropped. A
/// tombstoned target is accepted (the import relaxation).
pub(crate) fn finish_adoption(
    resolved: &ResolvedProject,
    note: &AdoptionNote,
    pending: &PendingLinks,
    pass: &mut AdoptionPass,
) -> Result<Vec<ConflictRecord>, TicketError> {
    let _lock = super::lock::acquire(resolved)?;
    let purged = &pass.purged;
    let result = (|| -> Result<(), TicketError> {
        // Validate everything first (nothing applies on a bad id).
        // TCK-0128: legacy ids resolve through their aliases.
        let mut parent = None;
        if let Some(raw) = &pending.parent {
            let id = resolved.store.resolve_ticket_id(raw)?;
            if !purged.contains_key(&id) {
                resolved
                    .store
                    .parent_check_imported(&note.id, &id)
                    .map_err(|err| {
                        TicketError::new(
                            err.kind,
                            format!("parent: {id} cannot be imported: {}", err.message),
                        )
                    })?;
                parent = Some(id);
            }
        }
        let mut edges = Vec::new();
        for (kind, ids) in [
            (crate::store::LinkKind::Blocks, &pending.blocks),
            (crate::store::LinkKind::Related, &pending.related),
        ] {
            for raw in ids {
                let other = resolved.store.resolve_ticket_id(raw.trim())?;
                if purged.contains_key(&other) {
                    continue;
                }
                resolved
                    .store
                    .link_import_check(&note.id, &other)
                    .map_err(|err| {
                        TicketError::new(
                            err.kind,
                            format!(
                                "{}: {other} cannot be imported: {}",
                                kind.as_str(),
                                err.message
                            ),
                        )
                    })?;
                edges.push((kind, other));
            }
        }
        if let Some(parent) = parent {
            resolved.store.parent_set_imported(&note.id, &parent)?;
        }
        for (kind, other) in edges {
            resolved.store.link_import(&note.id, kind, &other)?;
        }
        Ok(())
    })();
    if let Err(err) = result {
        return match err.kind {
            ErrorKind::Invalid | ErrorKind::Conflict | ErrorKind::NotFound => {
                let bytes = std::fs::read(resolved.root.join(&note.path)).unwrap_or_default();
                let db_rev = resolved
                    .store
                    .get_ticket(&note.id)?
                    .map(|ticket| ticket.revision)
                    .unwrap_or_default();
                // Only ticket.md is in doubt: spec.md/questions.md (and
                // history.log, TCK-0130) land
                // (and record) exactly as on a clean adoption, so they
                // never surface as unattributed drift.
                for name in ["spec.md", "questions.md", super::HISTORY_LOG] {
                    super::regenerate_file_forced(resolved, &note.id, name)?;
                }
                let dir = note.path.rsplit_once('/').map_or("", |(dir, _)| dir);
                if resolved.root.join(dir).join(super::REPORT_MD).exists() {
                    super::regenerate_file_forced(resolved, &note.id, super::REPORT_MD)?;
                }
                // TCK-0131/5yyv: the adopted logs replay and land like on a
                // clean adoption.
                let mut records = super::regenerate_discussion(resolved, &note.id)?.conflicts;
                records.extend(super::regenerate_assets(resolved, &note.id)?.conflicts);
                records.extend(super::assets::reconcile_ticket(resolved, &note.id)?.conflicts);
                records.insert(
                    0,
                    ConflictRecord {
                        path: note.path.clone(),
                        file_hash: file_hash(&bytes),
                        db_rev,
                        reason: err.message,
                        duplicate: None,
                        regressed: None,
                    },
                );
                Ok(records)
            }
            _ => Err(err),
        };
    }
    let regen = super::regenerate_ticket_forced_in(resolved, &note.id, &mut pass.dirs)?;
    let assets = super::assets::reconcile_ticket_in(resolved, &note.id, Some(&pass.dirs))?;
    let mut conflicts = regen.conflicts;
    conflicts.extend(assets.conflicts);
    Ok(conflicts)
}

/// The adoption `modified_at` rule (TCK-0129, SPEC §5.2.1): the latest of
/// `created`, `closed`, `status_changed`, the last history entry and a
/// legacy `modified:` line. All inputs are canonical timestamps, so the
/// lexicographic max is the chronological max.
fn adopted_modified_at(
    created: &str,
    closed: Option<&str>,
    status_changed: &str,
    last_history: Option<&str>,
    legacy_modified: Option<&str>,
) -> String {
    [
        Some(created),
        closed,
        Some(status_changed),
        last_history,
        legacy_modified,
    ]
    .into_iter()
    .flatten()
    .max()
    .unwrap_or(created)
    .to_string()
}

/// The canonical second-precision UTC timestamp shape
/// (`2026-08-24T18:00:00Z`, [`crate::clock::TS_FORMAT`]) every
/// frontmatter-preserved stamp must carry — `monotonic_after` and the
/// sorts downstream lean on it.
fn is_canonical_timestamp(value: &str) -> bool {
    chrono::NaiveDateTime::parse_from_str(value, crate::clock::TS_FORMAT).is_ok()
}

#[cfg(test)]
mod tests {
    //! TCK-0134: the R1/R2 regression rules of the store-free decisions.
    use super::*;
    use crate::store::{NewTicket, Store};

    fn ticket() -> (tempfile::TempDir, Ticket) {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path()).unwrap();
        let ticket = store
            .create_ticket(
                "TCK",
                NewTicket {
                    title: "Regressions".into(),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .unwrap();
        (tmp, ticket)
    }

    fn row(ticket: &Ticket, name: &str, bytes: &[u8]) -> MirrorState {
        MirrorState {
            path: format!("docs/tasks/{}-Regressions/{name}", ticket.id),
            hash: file_hash(bytes),
            generated_at: "2026-11-14T00:00:00Z".into(),
            ticket_revision: ticket.revision.clone(),
        }
    }

    fn prior(bytes: &[u8], at: &str) -> PriorGeneration {
        PriorGeneration {
            hash: file_hash(bytes),
            generated_at: at.into(),
        }
    }

    #[test]
    fn r1_an_earlier_spec_generation_is_regressed() {
        let (_tmp, ticket) = ticket();
        let current = b"current spec\n";
        let older = b"older spec\n";
        let states = vec![row(&ticket, "spec.md", current)];
        let rel_dir = format!("docs/tasks/{}-Regressions", ticket.id);
        let decision = decide_drifted_file(
            &ticket,
            &states,
            &rel_dir,
            "spec.md",
            older,
            &ticket.revision,
            &[
                prior(current, "2026-11-14T00:00:02Z"),
                prior(older, "2026-11-13T00:00:00Z"),
            ],
        )
        .unwrap();
        let DriftDecision::Conflict(record) = decision else {
            panic!("expected a regressed conflict");
        };
        assert_eq!(
            record.regressed,
            Some(Regressed::Generation {
                generated_at: "2026-11-13T00:00:00Z".into()
            })
        );
        assert!(record.reason.starts_with("regressed:"), "{}", record.reason);
        assert!(record.reason.contains("--keep-file"), "{}", record.reason);
        assert!(record.reason.contains("--keep-db"), "{}", record.reason);
        assert_eq!(record.json()["regressed"]["rule"], "generation");

        // A hand edit (bytes we never generated) imports as before.
        let decision = decide_drifted_file(
            &ticket,
            &states,
            &rel_dir,
            "spec.md",
            b"a hand edit\n",
            &ticket.revision,
            &[prior(older, "2026-11-13T00:00:00Z")],
        )
        .unwrap();
        assert!(matches!(decision, DriftDecision::ImportDocument(..)));
    }

    #[test]
    fn r1_never_counts_a_current_row_hash() {
        let (_tmp, ticket) = ticket();
        let current = b"current\n";
        let states = [row(&ticket, "spec.md", current)];
        let rows: Vec<&MirrorState> = states.iter().collect();
        let prior = [prior(current, "2026-11-14T00:00:00Z")];
        assert_eq!(
            regressed_generation(&rows, &prior, &file_hash(current)),
            None
        );
        assert!(regressed_generation(&[], &prior, &file_hash(current)).is_some());
    }

    fn unit_decision(ticket: &Ticket, log: &str) -> UnitDecision {
        let md = super::super::render_ticket_md(ticket, &[], &[]);
        let states = vec![
            row(ticket, "ticket.md", md.as_bytes()),
            row(ticket, super::super::HISTORY_LOG, b"unused\n"),
        ];
        let rel_dir = format!("docs/tasks/{}-Regressions", ticket.id);
        let unit = TicketUnit {
            rel_dir: &rel_dir,
            ticket_md: md.as_bytes(),
            ticket_md_drifted: false,
            log_drifted: Some(log.as_bytes()),
            log_clean: false,
        };
        decide_ticket_unit(
            ticket,
            &states,
            &unit,
            &ticket.revision,
            &UnitPriors::default(),
        )
        .unwrap()
    }

    fn with_history(mut ticket: Ticket, tokens: &[&str]) -> Ticket {
        ticket.status_history = tokens
            .iter()
            .map(|token| {
                let (status, at) = token.split_once('@').unwrap();
                StatusEntry {
                    status: status.into(),
                    at: at.into(),
                    actor: None,
                }
            })
            .collect();
        ticket.status = ticket.status_history.last().unwrap().status.clone();
        ticket
    }

    #[test]
    fn r2_a_history_subset_is_regressed_a_divergence_conflicts_a_superset_imports() {
        let (_tmp, ticket) = ticket();
        let ticket = with_history(
            ticket,
            &["backlog@2026-08-01T09:00:00Z", "todo@2026-08-02T09:00:00Z"],
        );
        // Subset: the newer move is missing, nothing is new.
        let UnitDecision::Conflict(records) =
            unit_decision(&ticket, "backlog@2026-08-01T09:00:00Z\n")
        else {
            panic!("expected a regressed conflict");
        };
        assert_eq!(
            records[0].regressed,
            Some(Regressed::History {
                missing: vec!["todo@2026-08-02T09:00:00Z".into()]
            })
        );
        assert_eq!(records[0].json()["regressed"]["rule"], "history");
        // Diverged: missing AND new entries.
        let UnitDecision::Conflict(records) = unit_decision(
            &ticket,
            "backlog@2026-08-01T09:00:00Z\ntodo@2026-08-03T09:00:00Z\n",
        ) else {
            panic!("expected a divergence conflict");
        };
        assert_eq!(records[0].regressed, None);
        assert!(
            records[0].reason.contains("history diverged"),
            "{}",
            records[0].reason
        );
        // Superset: news — imports.
        assert!(matches!(
            unit_decision(
                &ticket,
                "backlog@2026-08-01T09:00:00Z\ntodo@2026-08-02T09:00:00Z\n\
                 doing@2026-08-04T09:00:00Z\ntodo@2026-08-05T09:00:00Z\n",
            ),
            UnitDecision::Import(_)
        ));
    }

    #[test]
    fn r1_on_the_unit_names_both_drifted_files() {
        let (_tmp, ticket) = ticket();
        let md = super::super::render_ticket_md(&ticket, &[], &[]);
        let older = md.replace("title: Regressions", "title: Older title");
        let states = vec![row(&ticket, "ticket.md", md.as_bytes())];
        let rel_dir = format!("docs/tasks/{}-Regressions", ticket.id);
        let unit = TicketUnit {
            rel_dir: &rel_dir,
            ticket_md: older.as_bytes(),
            ticket_md_drifted: true,
            log_drifted: None,
            log_clean: true,
        };
        let priors = UnitPriors {
            ticket_md: vec![prior(older.as_bytes(), "2026-11-01T00:00:00Z")],
            ..UnitPriors::default()
        };
        let UnitDecision::Conflict(records) =
            decide_ticket_unit(&ticket, &states, &unit, &ticket.revision, &priors).unwrap()
        else {
            panic!("expected a regressed conflict");
        };
        assert_eq!(records.len(), 1);
        assert!(records[0].path.ends_with("/ticket.md"));
        assert!(records[0].holds());
    }

    /// TCK-z7vr: a pull brings the first report.md before this clone wrote
    /// one. With an empty report there is nothing it could replace; with a
    /// report there is, and so it stays a conflict.
    #[test]
    fn the_first_report_imports_only_into_an_empty_one() {
        let (_tmp, mut ticket) = ticket();
        let rel_dir = format!("docs/tasks/{}-Regressions", ticket.id);
        // Other rows of the ticket, an asset named report.md among them, are
        // not the report's.
        let states = [
            row(&ticket, "ticket.md", b"generated\n"),
            row(&ticket, "assets/report.md", b"an asset\n"),
        ];
        let decide = |ticket: &Ticket, prior: &[PriorGeneration]| {
            decide_drifted_file(
                ticket,
                &states,
                &rel_dir,
                "report.md",
                b"## Result\r\nDone",
                "any revision",
                prior,
            )
            .unwrap()
        };
        assert_eq!(
            decide(&ticket, &[]),
            DriftDecision::ImportDocument(ContentTarget::Report, "## Result\nDone\n".into())
        );
        // Our own earlier bytes stay a regression.
        let DriftDecision::Conflict(record) = decide(
            &ticket,
            &[prior(b"## Result\r\nDone", "2026-11-13T00:00:00Z")],
        ) else {
            panic!("expected a regressed conflict");
        };
        assert!(record.regressed.is_some());

        ticket.report = "Ours.\n".into();
        let DriftDecision::Conflict(record) = decide(&ticket, &[]) else {
            panic!("expected a conflict");
        };
        assert!(
            record.reason.contains("no recorded generation state"),
            "{}",
            record.reason
        );
        assert!(record.path.ends_with("/report.md"));
    }

    #[test]
    fn an_asset_of_the_same_name_is_not_the_ticket_file() {
        for (path, name, want) in [
            ("docs/tasks/PRJ-k3v9-A/report.md", "report.md", true),
            ("docs/tasks/PRJ-k3v9-A/assets/report.md", "report.md", false),
            ("docs/tasks/PRJ-k3v9-A/my-report.md", "report.md", false),
            ("docs/tasks/PRJ-k3v9-A/report.md", "spec.md", false),
            ("docs/assets/PRJ-k3v9-A/spec.md", "spec.md", true),
        ] {
            assert_eq!(super::super::is_ticket_file(path, name), want, "{path}");
        }
    }

    /// TCK-r5p0: steps 1-3 of [`decide_drifted_file`] (R1 is above).
    #[test]
    fn steps_1_to_3_matrix() {
        let (_tmp, ticket) = ticket();
        let rel_dir = format!("docs/tasks/{}-Regressions", ticket.id);
        let fresh = |name: &str| row(&ticket, name, b"generated\n");
        let stale = |name: &str| MirrorState {
            ticket_revision: "an-older-revision".into(),
            ..row(&ticket, name, b"generated\n")
        };
        let base = |name: &str| MirrorState {
            ticket_revision: "the-pass-start-revision".into(),
            ..row(&ticket, name, b"generated\n")
        };
        enum Want {
            Conflict(&'static str),
            Import(&'static str),
        }
        /// (name, rows, file bytes, base_revision, expected)
        type Case<'a> = (&'a str, Vec<MirrorState>, &'a [u8], &'a str, Want);
        let cases: Vec<Case> = vec![
            (
                "1: a parse error wins with no row",
                vec![],
                b"\xff\xfe spec",
                &ticket.revision,
                Want::Conflict("spec.md is not valid UTF-8"),
            ),
            (
                "1: a parse error wins over a stale row",
                vec![stale("spec.md")],
                b"\xff\xfe spec",
                &ticket.revision,
                Want::Conflict("spec.md is not valid UTF-8"),
            ),
            (
                "2: no row at all",
                vec![],
                b"edit\n",
                &ticket.revision,
                Want::Conflict("no recorded generation state"),
            ),
            (
                "2: only a sibling file's row",
                vec![fresh("ticket.md")],
                b"edit\n",
                &ticket.revision,
                Want::Conflict("no recorded generation state"),
            ),
            (
                "3: the database moved since every recorded row",
                vec![stale("spec.md")],
                b"edit\n",
                &ticket.revision,
                Want::Conflict("both sides changed"),
            ),
            (
                "3: a row at base_revision authorises",
                vec![stale("spec.md"), base("spec.md")],
                b"edit\n",
                "the-pass-start-revision",
                Want::Import("edit\n"),
            ),
            (
                "3: a row at the current revision authorises",
                vec![stale("spec.md"), fresh("spec.md")],
                b"edit\n",
                "the-pass-start-revision",
                Want::Import("edit\n"),
            ),
            (
                "clean edit imports the canonicalised text",
                vec![fresh("spec.md")],
                b"\xef\xbb\xbfline one\r\nline two",
                &ticket.revision,
                Want::Import("line one\nline two\n"),
            ),
        ];
        for (name, states, bytes, base_revision, want) in cases {
            let decision = decide_drifted_file(
                &ticket,
                &states,
                &rel_dir,
                "spec.md",
                bytes,
                base_revision,
                &[],
            )
            .unwrap();
            match (decision, want) {
                (DriftDecision::Conflict(record), Want::Conflict(reason)) => {
                    assert!(record.reason.contains(reason), "{name}: {}", record.reason);
                    assert_eq!(record.path, format!("{rel_dir}/spec.md"), "{name}");
                    assert_eq!(record.file_hash, file_hash(bytes), "{name}");
                    assert_eq!(record.db_rev, ticket.revision, "{name}");
                    assert_eq!(record.regressed, None, "{name}");
                }
                (DriftDecision::ImportDocument(_, text), Want::Import(expected)) => {
                    assert_eq!(text, expected, "{name}");
                }
                (decision, _) => panic!("{name}: unexpected {decision:?}"),
            }
        }
        // The caller routes: ticket.md / history.log never come here alone.
        let err = decide_drifted_file(
            &ticket,
            &[],
            &rel_dir,
            "ticket.md",
            b"x",
            &ticket.revision,
            &[],
        )
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid);
    }

    /// TCK-r5p0: a `ticket.md` parse error blames `ticket.md` alone, even
    /// when `history.log` drifted with it.
    #[test]
    fn a_ticket_md_parse_error_names_only_ticket_md() {
        let (_tmp, ticket) = ticket();
        let rel_dir = format!("docs/tasks/{}-Regressions", ticket.id);
        let states = vec![
            row(&ticket, "ticket.md", b"generated\n"),
            row(&ticket, super::super::HISTORY_LOG, b"generated\n"),
        ];
        let unit = TicketUnit {
            rel_dir: &rel_dir,
            ticket_md: b"no frontmatter here\n",
            ticket_md_drifted: true,
            log_drifted: Some(b"todo@2026-08-02T09:00:00Z\n"),
            log_clean: false,
        };
        let UnitDecision::Conflict(records) = decide_ticket_unit(
            &ticket,
            &states,
            &unit,
            &ticket.revision,
            &UnitPriors::default(),
        )
        .unwrap() else {
            panic!("expected a parse conflict");
        };
        assert_eq!(records.len(), 1, "{records:?}");
        assert_eq!(records[0].path, format!("{rel_dir}/ticket.md"));
        assert!(!records[0].reason.is_empty());
        assert_eq!(records[0].file_hash, file_hash(unit.ticket_md));
    }

    /// TCK-r5p0 (TCK-0137): the same moves under different actors are
    /// neither lost nor new.
    #[test]
    fn an_actor_only_history_difference_is_fine() {
        let entry = |status: &str, at: &str, actor: Option<&str>| StatusEntry {
            status: status.into(),
            at: at.into(),
            actor: actor.map(str::to_string),
        };
        let db = [
            entry("backlog", "2026-08-01T09:00:00Z", Some("alice")),
            entry("todo", "2026-08-02T09:00:00Z", None),
        ];
        let file = [
            entry("backlog", "2026-08-01T09:00:00Z", None),
            entry("todo", "2026-08-02T09:00:00Z", Some("bob")),
        ];
        assert!(matches!(
            history_verdict(&file, "todo", &db, false),
            HistoryVerdict::Fine
        ));
        assert!(matches!(
            history_verdict(&db, "todo", &file, false),
            HistoryVerdict::Fine
        ));
    }

    /// TCK-vw7y: an entry the fold collapsed (SPEC §5.2.1 step 6) is not
    /// missing; an entry that was removed or rewritten still is.
    #[test]
    fn a_collapsed_entry_is_not_missing() {
        // One letter a status (Todo, doinG, Done, Canceled), one digit the day.
        let entries = |text: &str| -> Vec<StatusEntry> {
            text.split_whitespace()
                .map(|token| {
                    let (status, day) = token.split_at(1);
                    let status = match status {
                        "t" => "todo",
                        "g" => "doing",
                        "d" => "done",
                        _ => "canceled",
                    };
                    StatusEntry::new(status, &format!("2026-08-0{day}T09:00:00Z"))
                })
                .collect()
        };
        // (the file's lines, the database's entries) -> missing / new of a
        // divergence, else "fine" / "regressed".
        let verdict = |lines: &str, db: &str, pulled: bool| -> String {
            let lines = entries(lines);
            let status = lines.last().unwrap().status.clone();
            match history_verdict(&lines, &status, &entries(db), pulled) {
                HistoryVerdict::Fine => "fine".into(),
                HistoryVerdict::Regressed(_) => "regressed".into(),
                HistoryVerdict::Diverged { missing, .. } => missing
                    .iter()
                    .map(|key| key.replace("2026-08-0", "").replace("T09:00:00Z", ""))
                    .collect::<Vec<_>>()
                    .join(" "),
            }
        };
        // Our own line is still in the (union-merged) file: no pull needed.
        for pulled in [false, true] {
            for (lines, db) in [
                ("t1 d3 d5", "t1 d5"),
                ("t1 d5 d3", "t1 d5"),
                ("t1 c3 c5", "t1 c5"),
                // Reopened (and closed again) after the fold, on either side.
                ("t1 d3 d5 t6 d8", "t1 d5 t6 d8"),
                ("t1 d3 t7 d9 d5", "t1 d5"),
                // Reopened before our close: ours is the earlier one now.
                ("t1 d3 t4 d6 d5", "t1 d3 t4 d6"),
                // Two of ours collapsed.
                ("t1 d3 d5 t6 d7 d8", "t1 d5 t6 d8"),
            ] {
                assert_eq!(verdict(lines, db, pulled), "fine", "{lines} / {db}");
            }
            // Removed, rewritten to a later time or to another status.
            for (lines, db, missing) in [
                ("t1 d7", "t1 d5", "done@5"),
                ("t1 c3", "t1 d5", "done@5"),
                ("t1 g3 d5 c6", "t1 d5 t7", "todo@7"),
                ("t1 d3 d5", "t1 g4 d5", "doing@4"),
                ("t1 d3", "t1 g4 d5", "doing@4 done@5"),
                ("t1 d3 t4", "t1 d5", "done@5"),
            ] {
                assert_eq!(verdict(lines, db, pulled), missing, "{lines} / {db}");
            }
            // Nothing new: a strict subset, as before.
            for (lines, db) in [
                ("t1", "t1 d5"),
                ("t1 d5", "t1 d5 t6"),
                ("d3 d5", "d3 g4 d5"),
            ] {
                assert_eq!(verdict(lines, db, pulled), "regressed", "{lines} / {db}");
            }
        }
        // Only the entry the fold dropped is excused.
        let (lines, db) = ("t1 d3 t6", "t1 d5 t6 c7");
        assert_eq!(verdict(lines, db, true), "canceled@7");
        assert_eq!(verdict(lines, db, false), "canceled@7 done@5");
        // The line is gone: another clone's fold when a pull brought the
        // file, our own rewrite otherwise.
        for (lines, db, missing) in [
            ("t1 d3", "t1 d5", "done@5"),
            ("t1 d3 t7 d9", "t1 d5", "done@5"),
            ("t1 d3 t6 d8", "t1 d5 t6 d8", "done@5"),
            ("t1 d3 t4 d5", "t1 d3 t4 d6", "done@6"),
        ] {
            assert_eq!(verdict(lines, db, true), "fine", "{lines} / {db}");
            assert_eq!(verdict(lines, db, false), missing, "{lines} / {db}");
        }
    }
}
