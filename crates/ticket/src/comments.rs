//! Anchored comments (SPEC §4.2): anchor parsing/validation/extraction, the
//! read-time `drifted` state, and the `comment` CLI (TCK-0013). The comment
//! SQL lives in [`crate::store`] (`store/comments.rs`); this module owns the
//! domain rules:
//!
//! - **Anchors** are 1-based `L<line>-C<char>` cursor positions where C counts
//!   **chars, not bytes** (positions defined on `char_indices` — multibyte
//!   documents anchor by character). Validation runs against the CURRENT
//!   stored canonical document, inside the write transaction, and errors name
//!   the document's real bounds.
//! - **Extraction is truth** (SPEC §4.2 in reverse): `src_text` is extracted
//!   from the stored document at add time; a user-supplied `--src-text` that
//!   mismatches extraction only produces a warning — the extracted value is
//!   stored.
//! - **Drifted is read-time state**: `target_revision != current doc hash`.
//!   Re-anchoring after a document change is TCK-0014's job — the
//!   [`re_anchor`] seam stays a no-op here, and the stored `drifted` column
//!   stays 0 until TCK-0014 writes it.
//!
//! **Invariance (TCK-0013 spec, MUST hold): comment ops never touch
//! `desc_hash`/`spec_hash`/`revision` and never write mirror files** —
//! comments live in the DB only (Q-034) and render at read time. The
//! ticket's `modified_at` DOES bump (human-relevant activity, strictly
//! monotonic); the mirror's `modified:` frontmatter catches up on the next
//! real mutation. Pinned by tests.

use std::io::Read;

use serde_json::{json, Value};

use crate::cli::CliContext;
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::model::{Comment, Ticket};
use crate::project::resolution::{resolve, ResolvedProject};
use crate::render;
use crate::store::{CommentFilter, ContentTarget};

/// Re-anchor comments pinned to `target`'s previous document hash after a
/// content write (exact-then-fuzzy `src_text` match, SPEC §4.2; TCK-0014
/// implements). No-op until then.
pub fn re_anchor(
    _resolved: &ResolvedProject,
    _id: &str,
    _target: ContentTarget,
) -> Result<(), TicketError> {
    Ok(())
}

// --- anchors --------------------------------------------------------------------

/// One 1-based line/char cursor position (`L3-C1`). C counts **chars** in the
/// line (never bytes) and may sit one past the line's last char (`line_len +
/// 1`, the end-of-line cursor).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Anchor {
    /// 1-based line number.
    pub line: usize,
    /// 1-based char position within the line (`1..=line_len + 1`).
    pub char: usize,
}

impl std::fmt::Display for Anchor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "L{}-C{}", self.line, self.char)
    }
}

impl Anchor {
    /// Parse `L(\d+)-C(\d+)` (1-based both). Anything else — lowercase
    /// spellings, missing halves, extra segments, garbage — is Invalid.
    pub fn parse(raw: &str) -> Result<Anchor, TicketError> {
        let invalid = || {
            TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "{raw:?} is not a line-char position — expected the form L3-C1 \
                     (1-based line and char, e.g. L3-C1)"
                ),
            )
        };
        let (line_part, char_part) = raw.split_once('-').ok_or_else(invalid)?;
        let line_digits = line_part.strip_prefix('L').ok_or_else(invalid)?;
        let char_digits = char_part.strip_prefix('C').ok_or_else(invalid)?;
        if line_digits.is_empty()
            || char_digits.is_empty()
            || !line_digits.bytes().all(|b| b.is_ascii_digit())
            || !char_digits.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(invalid());
        }
        // Digit strings this long cannot be real positions; parse them as
        // out-of-range rather than usize overflow panics.
        if line_digits.len() > 18 || char_digits.len() > 18 {
            return Err(TicketError::new(
                ErrorKind::Invalid,
                format!("{raw:?}: the line or char number is absurdly large"),
            ));
        }
        Ok(Anchor {
            line: line_digits.parse().unwrap_or(usize::MAX),
            char: char_digits.parse().unwrap_or(usize::MAX),
        })
    }
}

/// The lines of a canonical document as `(start_char_offset, line_text)`
/// pairs (the trailing `\n` excluded from the text; a canonical doc is empty
/// or ends in exactly one newline, so splitting after stripping it yields the
/// real lines).
fn anchored_lines(doc: &str) -> Vec<(usize, &str)> {
    let body = doc.strip_suffix('\n').unwrap_or(doc);
    let mut offset = 0usize;
    body.split('\n')
        .map(|line| {
            let at = offset;
            offset += line.chars().count() + 1; // + the newline char
            (at, line)
        })
        .collect()
}

/// Validate one anchor against the CURRENT stored document, with errors
/// naming the document's real bounds. `flag` names the CLI flag the anchor
/// came from (`--from`/`--to`) so the message points at the right argument.
pub fn validate_anchor(
    flag: &str,
    doc_name: &str,
    doc: &str,
    anchor: Anchor,
) -> Result<(), TicketError> {
    if doc.is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "cannot anchor a comment: the {doc_name} of this ticket is empty — write \
                 content first (`ticket task <ID> {doc} set` reads it from stdin)"
            ),
        ));
    }
    let lines = anchored_lines(doc);
    let line_count = lines.len();
    if anchor.line < 1 || anchor.line > line_count {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "{flag} {}: line {} is out of range — the {doc_name} has {} line{} \
                 (valid lines: 1..={})",
                anchor,
                anchor.line,
                line_count,
                if line_count == 1 { "" } else { "s" },
                line_count
            ),
        ));
    }
    let line_len = lines[anchor.line - 1].1.chars().count();
    if anchor.char < 1 || anchor.char > line_len + 1 {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "{flag} {}: char {} is out of range on line {} — that line has {} char{} \
                 (valid chars: 1..={})",
                anchor,
                anchor.char,
                anchor.line,
                line_len,
                if line_len == 1 { "" } else { "s" },
                line_len + 1
            ),
        ));
    }
    Ok(())
}

/// Validate that the span is ordered: `from` must precede (or equal) `to`
/// lexicographically on `(line, char)` — SPEC §4.2's "reversed" rejection.
pub fn validate_order(doc_name: &str, from: Anchor, to: Anchor) -> Result<(), TicketError> {
    if from > to {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "the anchor end {to} precedes its start {from} — from must be ≤ to on the \
                 {doc_name} (line first, then char)"
            ),
        ));
    }
    Ok(())
}

/// Extract the anchor text between `from` (inclusive) and `to` (exclusive)
/// from `doc`, by **char** positions — the truth stored as `src_text`
/// (mid-range newlines are part of the span; an empty span is allowed and
/// extracts ""). Callers validate first; a stray out-of-bounds anchor clamps
/// defensively instead of panicking.
pub fn extract_anchor_text(doc: &str, from: Anchor, to: Anchor) -> String {
    let lines = anchored_lines(doc);
    let offset = |anchor: Anchor| -> usize {
        lines
            .get(anchor.line - 1)
            .map(|(start, line)| start + (anchor.char - 1).min(line.chars().count()))
            .unwrap_or_else(|| doc.chars().count())
    };
    let start = offset(from);
    let end = offset(to).max(start);
    doc.chars().skip(start).take(end - start).collect()
}

/// Read-time drift (SPEC §4.2): the comment's pinned `target_revision` no
/// longer equals the ticket's current hash for that document. Never an error
/// — a visible state (TCK-0014 will re-anchor and clear it).
pub fn is_drifted(comment: &Comment, ticket: &Ticket) -> bool {
    let current = match comment.target.as_str() {
        "spec" => &ticket.spec_hash,
        _ => &ticket.desc_hash,
    };
    comment.target_revision != *current
}

// --- CLI ------------------------------------------------------------------------

/// `comment add --target desc|spec --from L3-C1 --to L6-C270` (text on
/// stdin; env wrapper).
pub fn cmd_comment_add(
    id: &str,
    target: &str,
    from: &str,
    to: &str,
    src_hint: Option<&str>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let text = read_stdin_text("the comment text")?;
    let mut resolved = resolve(ctx)?;
    add_with(&mut resolved, id, target, from, to, src_hint, &text)
}

/// `comment list [--target] [--status] [--all]` (env wrapper).
pub fn cmd_comment_list(
    id: &str,
    target: Option<&str>,
    status: Option<&str>,
    all: bool,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    list_with(&mut resolved, id, target, status, all)
}

/// `comment close <cid>` (env wrapper).
pub fn cmd_comment_close(id: &str, cid: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    set_status_with(&mut resolved, id, cid, false)
}

/// `comment reopen <cid>` (env wrapper).
pub fn cmd_comment_reopen(id: &str, cid: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    set_status_with(&mut resolved, id, cid, true)
}

/// `comment edit <cid> [--text …]` (stdin by default; env wrapper).
pub fn cmd_comment_edit(
    id: &str,
    cid: &str,
    text: Option<&str>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let text = match text {
        Some(text) => text.to_string(),
        None => read_stdin_text("the new comment text")?,
    };
    let mut resolved = resolve(ctx)?;
    edit_with(&mut resolved, id, cid, &text)
}

/// `comment remove <cid>` (env wrapper).
pub fn cmd_comment_remove(id: &str, cid: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    remove_with(&mut resolved, id, cid)
}

/// The `comment add` core: parse + validate the anchors against the current
/// document, store the comment with the EXTRACTED `src_text` and the current
/// document hash as `target_revision`, and print the rendered comment block
/// (the same partial `task show` uses). A `--src-text` mismatch only warns
/// (extraction wins) — a hint, not a needs-attention warning, because
/// nothing needs a human: the stored comment is exactly right (exit 0;
/// JSON callers get the message as a payload field).
pub fn add_with(
    resolved: &mut ResolvedProject,
    id: &str,
    target: &str,
    from: &str,
    to: &str,
    src_hint: Option<&str>,
    text: &str,
) -> Result<Output, TicketError> {
    let target = parse_target(target)?;
    let from = Anchor::parse(from)?;
    let to = Anchor::parse(to)?;
    // Whitespace-only text is empty (a piping mistake); otherwise the
    // stored text keeps interior newlines and loses only the trailing
    // newline echo/heredoc piping appends.
    if text.trim().is_empty() {
        return Err(empty_text_error());
    }
    let text = trim_trailing_newlines(text);
    let (comment, mismatch) = resolved
        .store
        .add_comment(id, target, from, to, src_hint, text)?;
    let ticket = require_ticket(resolved, id)?;
    let mut out = Output::new(
        render::comment_block(&comment, &ticket),
        comment_json(&comment, &ticket),
    );
    if mismatch {
        let hint = format!(
            "--src-text does not match the extracted anchor text — extraction wins \
             (stored src_text {:?})",
            comment.src_text
        );
        out = out.with_hint(hint.clone());
        // The hint rides stderr in markdown mode (exit 0); JSON callers get
        // it as a payload field so both channels carry it.
        out.data["warning"] = json!(hint);
    }
    Ok(out)
}

/// `comment list [--target] [--status open|closed|all] [--all]`: the compact
/// table (id, target, range, status, first 50 chars of the text). Removed
/// comments are hidden unless `--all` (the ticket-list visibility rule).
pub fn list_with(
    resolved: &mut ResolvedProject,
    id: &str,
    target: Option<&str>,
    status: Option<&str>,
    all: bool,
) -> Result<Output, TicketError> {
    let ticket = require_ticket(resolved, id)?;
    let target = target.map(parse_target).transpose()?;
    let status = match status {
        None => None,
        Some(word) => match word {
            "all" => None,
            "open" => Some("open"),
            "closed" => Some("closed"),
            other => {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "invalid status {other:?}: must be one of open|closed|all \
                         (all is the default)"
                    ),
                )
                .with_details(json!({ "status": other, "valid": ["open", "closed", "all"] })))
            }
        },
    };
    let filter = CommentFilter {
        target,
        status,
        include_deleted: all,
    };
    let comments = resolved.store.list_comments(id, &filter)?;
    let rows: Vec<Value> = comments
        .iter()
        .map(|comment| comment_json(comment, &ticket))
        .collect();
    Ok(Output::new(
        render::comment_list_table(&comments),
        json!({
            "rows": rows,
            "total": comments.len(),
            "shown": comments.len(),
        }),
    ))
}

/// `comment close|reopen <cid>`: toggle the status; one-line output
/// `c-000123 closed (spec @L3-C1→L6-C270)`.
pub fn set_status_with(
    resolved: &mut ResolvedProject,
    id: &str,
    cid: &str,
    reopen: bool,
) -> Result<Output, TicketError> {
    let comment = resolved.store.set_comment_status(id, cid, reopen)?;
    let ticket = require_ticket(resolved, id)?;
    let verb = if reopen { "reopened" } else { "closed" };
    Ok(Output::new(
        format!(
            "{} {verb} ({} @{}→{})",
            comment.id, comment.target, comment.from_lc, comment.to_lc
        ),
        comment_json(&comment, &ticket),
    ))
}

/// `comment edit <cid> [--text …]` (stdin by default): rewrite the text and
/// set `date` to now. v1 semantics (this ticket's spec): the schema has one
/// `date` column, so an edit makes it the last-touch time — documented here;
/// a v2 migration can add `edited_date` if rounding shows need. Prints the
/// updated comment block (mutations print the updated entity).
pub fn edit_with(
    resolved: &mut ResolvedProject,
    id: &str,
    cid: &str,
    text: &str,
) -> Result<Output, TicketError> {
    if text.trim().is_empty() {
        return Err(empty_text_error());
    }
    let text = trim_trailing_newlines(text);
    let comment = resolved.store.edit_comment(id, cid, text)?;
    let ticket = require_ticket(resolved, id)?;
    Ok(Output::new(
        render::comment_block(&comment, &ticket),
        comment_json(&comment, &ticket),
    ))
}

/// `comment remove <cid>`: soft delete (`deleted_at`) — hidden everywhere
/// except `comment list --all`, per the ticket-delete ethos.
pub fn remove_with(
    resolved: &mut ResolvedProject,
    id: &str,
    cid: &str,
) -> Result<Output, TicketError> {
    let comment = resolved.store.remove_comment(id, cid)?;
    let ticket = require_ticket(resolved, id)?;
    Ok(Output::new(
        format!(
            "{} removed ({} @{}→{})",
            comment.id, comment.target, comment.from_lc, comment.to_lc
        ),
        comment_json(&comment, &ticket),
    ))
}

// --- helpers --------------------------------------------------------------------

/// The SPEC §4.2 JSON view of a comment (the machine channel): `from`/`to`
/// (not the storage spellings `from_lc`/`to_lc`), plus the read-time
/// `drifted` flag. `deleted_at` appears only on removed rows (`--all`).
pub fn comment_json(comment: &Comment, ticket: &Ticket) -> Value {
    let mut value = json!({
        "id": comment.id,
        "date": comment.date,
        "target": comment.target,
        "target_revision": comment.target_revision,
        "from": comment.from_lc,
        "to": comment.to_lc,
        "src_text": comment.src_text,
        "text": comment.text,
        "status": comment.status,
        "drifted": is_drifted(comment, ticket),
    });
    if let Some(deleted_at) = &comment.deleted_at {
        value["deleted_at"] = json!(deleted_at);
    }
    value
}

/// `--target desc|spec` (shared parsing + error).
fn parse_target(raw: &str) -> Result<ContentTarget, TicketError> {
    ContentTarget::parse(raw).ok_or_else(|| {
        TicketError::new(
            ErrorKind::Invalid,
            format!("invalid target {raw:?}: must be one of desc|spec"),
        )
        .with_details(json!({ "target": raw, "valid": ["desc", "spec"] }))
    })
}

/// Empty/whitespace-only comment text: refused (the same stance as the
/// content commands' empty-input guard — almost certainly a piping mistake).
fn empty_text_error() -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        "empty comment text — pipe the comment body over stdin \
         (`ticket task <ID> comment add --target desc --from L1-C1 --to L1-C8 \
         < comment.txt`), or pass --text on `comment edit`",
    )
}

/// Strip trailing newline characters from stdin-fed text (the piping
/// artifact `echo`/heredocs add), keeping interior newlines, surrounding
/// spaces, and everything else verbatim — the stored text then equals the
/// rendered body. Whitespace-only input is rejected before this runs.
fn trim_trailing_newlines(text: &str) -> &str {
    text.trim_end_matches(['\n', '\r'])
}

/// Read the comment text from stdin (shared by `add` and flag-less `edit`).
fn read_stdin_text(what: &str) -> Result<String, TicketError> {
    let mut buf = String::new();
    std::io::stdin().read_to_string(&mut buf).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot read {what} from stdin: {err}"),
        )
    })?;
    Ok(buf)
}

/// The ticket (or its NotFound error) — the command-layer twin of the store
/// helper, naming the project like `task`'s does.
fn require_ticket(resolved: &ResolvedProject, id: &str) -> Result<Ticket, TicketError> {
    resolved.store.get_ticket(id)?.ok_or_else(|| {
        TicketError::new(
            ErrorKind::NotFound,
            format!(
                "ticket {id} not found in project {} — check the id, or run `ticket list`",
                resolved.shortcode
            ),
        )
    })
}
