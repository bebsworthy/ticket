//! Anchored comments (SPEC §4.2): anchor parsing/validation/extraction, the
//! read-time `drifted` state, the re-anchoring engine (TCK-0014), and the
//! `comment` CLI (TCK-0013). The comment SQL lives in [`crate::store`]
//! (`store/comments.rs`); this module owns the domain rules:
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
//!   Since TCK-0014 every content write re-anchors the target document's
//!   comments *inside the write transaction* ([`crate::store`]'s content
//!   path calls [`reanchor`] and persists the outcomes), and the persisted
//!   `drifted` column tracks the read-time state: re-anchored → `drifted=0`
//!   + `target_revision` = the NEW document hash (read-time `false`);
//!     unresolved → `drifted=1` + the OLD `target_revision` kept (read-time
//!     `true` — it names the revision the stale positions belong to, the
//!     spec's decision). A comment whose text reappears in a later edit
//!     un-drifts (drift is not terminal).
//! - The comments on project documents ([`crate::doc_comments`], TCK-2gjd)
//!   look for their quote with the same two phases ([`SearchDoc`]), on read.
//!
//! **Invariance (TCK-0013 spec, MUST hold): comment ops never touch
//! `desc_hash`/`spec_hash`/`report_hash`/`revision`.** Since TCK-0131 every op appends
//! its event to the ticket's `discussion.jsonl` (the one mirror file a
//! comment op writes — the log travels through git; anchors stay local
//! cache, re-anchored off the document hashes). Each core holds the mirror
//! lock, runs the import pass first (a pulled document or discussion event
//! lands before the anchor is validated), writes the database, then
//! appends the line. The ticket's `modified_at` DOES bump (human-relevant
//! activity, strictly monotonic). Pinned by tests.

use std::io::Read;

use serde_json::{json, Value};

use crate::cli::CliContext;
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::hashes::{canonicalize_document, doc_hash};
use crate::mirror;
use crate::model::{Comment, Ticket};
use crate::project::resolution::{resolve, ResolvedProject};
use crate::render;
use crate::server::events;
use crate::store::{CommentFilter, ContentTarget};

// --- re-anchoring engine (TCK-0014, SPEC §4.2) -----------------------------------

/// Minimum normalized-Levenshtein score for the fuzzy phase (the spec's
/// 0.8): a same-line-count window below this is not the old span.
pub const FUZZY_THRESHOLD: f64 = 0.8;

/// What one re-anchor run did — the counts behind the mutation-summary
/// segment `comments: N re-anchored (M fuzzy), K drifted`. `outcomes` is in
/// processing order (old position); the store persists each outcome.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReanchorReport {
    /// One outcome per input comment, ordered by old position.
    pub outcomes: Vec<ReanchorOutcome>,
    /// Comments examined (the target document's visible comments).
    pub considered: usize,
    /// Re-anchored by fuzzy match (a subset of the re-anchored count).
    pub fuzzy: usize,
    /// Not re-anchored (neither exact nor fuzzy matched).
    pub drifted: usize,
}

impl ReanchorReport {
    /// Comments that re-anchored, exact or fuzzy: `considered - drifted`.
    pub fn reanchored(&self) -> usize {
        self.considered - self.drifted
    }

    /// True when no comment was examined (the summary segment is omitted —
    /// zero-comment writes keep the exact pre-TCK-0014 bytes).
    pub fn is_empty(&self) -> bool {
        self.considered == 0
    }
}

/// One comment's re-anchoring outcome: the row values the store persists.
/// `fuzzy` is report-only — the stored `src_text` NEVER changes (it is the
/// human's reference quote); only positions, `target_revision` and the
/// `drifted` flag are written back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReanchorOutcome {
    pub comment_id: String,
    /// New anchor start (`L3-C1`) — the old spelling kept when drifted.
    pub from_lc: String,
    /// New anchor end — the old spelling kept when drifted.
    pub to_lc: String,
    /// The NEW document hash when re-anchored; the OLD hash when drifted
    /// (it names the revision the stale positions belong to — the spec's
    /// decision).
    pub target_revision: String,
    pub drifted: bool,
    /// Matched fuzzily (score ≥ [`FUZZY_THRESHOLD`], not byte-exact).
    pub fuzzy: bool,
}

/// Re-anchor `comments` from `old_doc` to `new_doc` (SPEC §4.2, TCK-0014):
/// a **pure** function, no I/O — the store calls it inside the content-write
/// transaction and persists the outcomes. Both documents are canonicalized
/// first (TCK-0005's single canonicalizer), so positions live in the same
/// space as the stored bytes and the hashes.
///
/// Phases, per comment (ordered by old position): **exact** — occurrences of
/// `src_text` in the new document, the one nearest the old position wins
/// (ties → the lower position); **fuzzy** (still unresolved) — char windows
/// of the `src_text` length spanning exactly as many lines as the old span,
/// scored by normalized Levenshtein, the best window ≥ [`FUZZY_THRESHOLD`]
/// wins (ties → nearest old position, then lower). Unresolved → `drifted`
/// with positions and `target_revision` kept. A pure append (old document a
/// strict prefix of the new one) passes every non-drifted anchor through
/// with identical positions without scanning — [`reanchor_slow_path`] is the
/// equivalence twin that test pins.
pub fn reanchor(old_doc: &str, new_doc: &str, comments: &[Comment]) -> ReanchorReport {
    reanchor_impl(old_doc, new_doc, comments, true)
}

/// [`reanchor`] with the append fast path disabled — the spec's test list
/// asks for "prefix-append fast path equivalence with slow path", so the
/// slow twin is the observable half of that comparison.
pub fn reanchor_slow_path(old_doc: &str, new_doc: &str, comments: &[Comment]) -> ReanchorReport {
    reanchor_impl(old_doc, new_doc, comments, false)
}

fn reanchor_impl(
    old_doc: &str,
    new_doc: &str,
    comments: &[Comment],
    fast_path: bool,
) -> ReanchorReport {
    if comments.is_empty() {
        return ReanchorReport::default();
    }
    let old_doc = canonicalize_document(old_doc);
    let new_doc = canonicalize_document(new_doc);
    let new_hash = doc_hash(&new_doc);
    let old_map = DocMap::new(&old_doc);
    // Fast path: a strict prefix means every byte of the old document is at
    // the same offset in the new one, so every still-anchored `src_text` is
    // exactly where it was. Drifted comments still scan — their text may
    // have reappeared in the appended tail (un-drift on reappearance).
    let pure_append = fast_path && new_doc.len() > old_doc.len() && new_doc.starts_with(&old_doc);
    let new_doc = SearchDoc::of_canonical(new_doc);

    // Processing order: by old position (from, then to), then id — the spec
    // orders the exact phase "per comment ordered by old position".
    let mut ordered: Vec<&Comment> = comments.iter().collect();
    ordered.sort_by_key(|comment| {
        (
            anchor_or_origin(&comment.from_lc),
            anchor_or_origin(&comment.to_lc),
            comment.id.clone(),
        )
    });

    let mut report = ReanchorReport {
        considered: ordered.len(),
        ..ReanchorReport::default()
    };
    for comment in ordered {
        let outcome = if pure_append && !comment.drifted {
            pass_through(comment, &new_hash)
        } else {
            resolve_anchor(comment, &old_map, &new_doc, &new_hash)
        };
        if outcome.drifted {
            report.drifted += 1;
        } else if outcome.fuzzy {
            report.fuzzy += 1;
        }
        report.outcomes.push(outcome);
    }
    report
}

/// The append fast path's outcome: same positions (the old document is a
/// prefix — offsets are unchanged), the new hash, not drifted.
fn pass_through(comment: &Comment, new_hash: &str) -> ReanchorOutcome {
    ReanchorOutcome {
        comment_id: comment.id.clone(),
        from_lc: comment.from_lc.clone(),
        to_lc: comment.to_lc.clone(),
        target_revision: new_hash.to_string(),
        drifted: false,
        fuzzy: false,
    }
}

/// The full exact-then-fuzzy resolution of one comment.
fn resolve_anchor(
    comment: &Comment,
    old_map: &DocMap,
    new_doc: &SearchDoc,
    new_hash: &str,
) -> ReanchorOutcome {
    let from = anchor_or_origin(&comment.from_lc);
    let to = anchor_or_origin(&comment.to_lc);
    let near = old_map.char_offset_of(from);
    match new_doc.find(&comment.src_text, from, to, near) {
        Some(found) => ReanchorOutcome {
            comment_id: comment.id.clone(),
            from_lc: found.from.to_string(),
            to_lc: found.to.to_string(),
            target_revision: new_hash.to_string(),
            drifted: false,
            fuzzy: found.fuzzy,
        },
        None => ReanchorOutcome {
            comment_id: comment.id.clone(),
            from_lc: comment.from_lc.clone(),
            to_lc: comment.to_lc.clone(),
            target_revision: comment.target_revision.clone(),
            drifted: true,
            fuzzy: false,
        },
    }
}

/// Where [`SearchDoc::find`] found a quote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    pub from: Anchor,
    pub to: Anchor,
    /// Not the quote itself, but a span that is enough like it.
    pub fuzzy: bool,
}

/// A document quotes are looked for in: its canonical text and the tables
/// for it, built once.
pub struct SearchDoc {
    doc: String,
    map: DocMap,
    chars: Vec<char>,
}

impl SearchDoc {
    pub fn new(doc: &str) -> SearchDoc {
        SearchDoc::of_canonical(canonicalize_document(doc))
    }

    fn of_canonical(doc: String) -> SearchDoc {
        SearchDoc {
            map: DocMap::new(&doc),
            chars: doc.chars().collect(),
            doc,
        }
    }

    /// Where the recorded span `from`..`to` with the text `quote` is in this
    /// document (the phases of [`reanchor`]). Among equal matches the one
    /// nearest the char offset `near` wins.
    fn find(&self, quote: &str, from: Anchor, to: Anchor, near: usize) -> Option<Found> {
        // An empty quote or a corrupt/reversed stored span gives the phases
        // nothing to work with (an empty pattern would "match" everywhere).
        if quote.is_empty() || from > to || self.chars.is_empty() {
            return None;
        }
        let found = |(start, end): (usize, usize), fuzzy| Found {
            from: self.map.anchor_at(start),
            to: self.map.anchor_at(end),
            fuzzy,
        };
        match self.find_exact(quote, near) {
            Some(span) => Some(found(span, false)),
            None => self
                .find_similar(quote, to.line - from.line + 1, near)
                .map(|span| found(span, true)),
        }
    }

    /// [`SearchDoc::find`] without the document the span was recorded in
    /// (TCK-2gjd): nearest is nearest the recorded position in this one.
    pub fn find_recorded(&self, quote: &str, from: Anchor, to: Anchor) -> Option<Found> {
        self.find(quote, from, to, self.map.char_offset_of(from))
    }

    /// Exact phase: nearest occurrence of the quote, ties → lower position
    /// (match_indices ascends, so a strict improvement keeps the first).
    fn find_exact(&self, quote: &str, near: usize) -> Option<(usize, usize)> {
        let mut best_dist = usize::MAX;
        let mut best: Option<(usize, usize)> = None;
        for (byte_start, matched) in self.doc.match_indices(quote) {
            let start = self.map.byte_to_char(&self.doc, byte_start);
            let end = start + matched.chars().count();
            let dist = start.abs_diff(near);
            if dist < best_dist {
                best_dist = dist;
                best = Some((start, end));
            }
        }
        best
    }

    /// Fuzzy phase: windows of the quote's char length spanning exactly
    /// `lines` lines; best normalized-Levenshtein score wins, ties →
    /// nearest `near`, then the lower position. A quote LONGER than the
    /// document has no window to score.
    ///
    /// Scoring one window costs the square of the quote's length, so only
    /// the windows that [`near_matches`] cannot rule out are scored, the
    /// most promising first (TCK-2gjd: document comments are placed on every
    /// read).
    fn find_similar(&self, quote: &str, lines: usize, near: usize) -> Option<(usize, usize)> {
        let pattern: Vec<char> = quote.chars().collect();
        let len = pattern.len();
        // More edits than this score below the threshold; one to spare, so
        // that no rounding of the score is decided here.
        let most = len / 5 + 1;
        let mut windows = near_matches(&pattern, &self.chars, most);
        windows.sort_by_key(|(edits, _)| *edits);
        let mut best: Option<(f64, usize, usize)> = None; // (score, dist, start)
        for (edits, end) in windows {
            // The window is a substring that ends there: it takes at least
            // as many edits.
            let at_best = 1.0 - edits as f64 / len as f64;
            if best.is_some_and(|(score, ..)| at_best < score) {
                break;
            }
            let Some(start) = end.checked_sub(len) else {
                continue;
            };
            let spanned = self
                .map
                .line_at(end)
                .saturating_sub(self.map.line_at(start))
                + 1;
            if spanned != lines {
                continue;
            }
            let window: String = self.chars[start..end].iter().collect();
            let score = strsim::normalized_levenshtein(quote, &window);
            let dist = start.abs_diff(near);
            let better = best.is_none_or(|(best_score, best_dist, best_start)| {
                score > best_score
                    || (score == best_score && (dist, start) < (best_dist, best_start))
            });
            if better && score >= FUZZY_THRESHOLD {
                best = Some((score, dist, start));
            }
        }
        best.map(|(_, _, start)| (start, start + len))
    }
}

/// The substrings of `text` that at most `most` edits turn into `pattern`,
/// as `(fewest edits, end)` per end, ascending — the column-wise edit
/// distance whose first row is all zeros (Sellers), keeping only the rows
/// that can still be within `most` (Ukkonen).
fn near_matches(pattern: &[char], text: &[char], most: usize) -> Vec<(usize, usize)> {
    let len = pattern.len();
    let mut column: Vec<usize> = (0..=len).collect();
    // The last row of the column that is within `most`.
    let mut last = most.min(len);
    let mut matches = Vec::new();
    for (index, ch) in text.iter().enumerate() {
        let until = (last + 1).min(len);
        if until > last {
            column[until] = most + 1; // out of reach; the value is an earlier column's
        }
        let mut diagonal = column[0];
        for row in 1..=until {
            let here = if pattern[row - 1] == *ch {
                diagonal
            } else {
                1 + diagonal.min(column[row]).min(column[row - 1])
            };
            diagonal = std::mem::replace(&mut column[row], here);
        }
        last = until;
        while column[last] > most {
            last -= 1; // row 0 is 0
        }
        if last == len {
            matches.push((column[len], index + 1));
        }
    }
    matches
}

/// The stored anchor spelling, parsed — a corrupt row (hand-edited
/// database) falls back to the document origin instead of failing the
/// whole run; drift catches whatever the phases cannot place.
fn anchor_or_origin(raw: &str) -> Anchor {
    Anchor::parse(raw).unwrap_or(Anchor { line: 1, char: 1 })
}

// --- line/char geometry ----------------------------------------------------------

/// One line of a document: the byte and char offsets of its first char, and
/// its length in chars. The terminating `\n` belongs to no line — it is the
/// previous line's end-cursor position (the same geometry
/// [`extract_anchor_text`] walks).
struct LineSpan {
    byte_start: usize,
    char_start: usize,
    char_len: usize,
}

/// The line-offset table of one document (built once per run, shared by all
/// comments — the spec's precomputed table): char↔anchor conversion for the
/// whole document in one structure.
struct DocMap {
    spans: Vec<LineSpan>,
    total_chars: usize,
}

impl DocMap {
    /// Build the table. A canonical document is empty or ends in exactly one
    /// `\n`; non-canonical input still decomposes consistently (the final
    /// line without its newline).
    fn new(doc: &str) -> DocMap {
        let mut spans = Vec::new();
        let (mut byte_start, mut char_start, mut char_len) = (0usize, 0usize, 0usize);
        for (byte, ch) in doc.char_indices() {
            if ch == '\n' {
                spans.push(LineSpan {
                    byte_start,
                    char_start,
                    char_len,
                });
                byte_start = byte + 1;
                char_start += char_len + 1;
                char_len = 0;
            } else {
                char_len += 1;
            }
        }
        if char_len > 0 {
            spans.push(LineSpan {
                byte_start,
                char_start,
                char_len,
            });
        }
        DocMap {
            total_chars: doc.chars().count(),
            spans,
        }
    }

    /// The anchor for a char offset (inverse of [`extract_anchor_text`]'s
    /// offset walk): the line whose `[char_start, char_start + char_len]`
    /// contains the offset — an offset on a line boundary is the FOLLOWING
    /// line's `C1`, the newline itself is the PREVIOUS line's end cursor.
    /// Offsets past EOF clamp to the last line's end cursor.
    fn anchor_at(&self, char_offset: usize) -> Anchor {
        let line = self.line_at(char_offset);
        match self.spans.get(line) {
            Some(span) => Anchor {
                line: line + 1,
                char: char_offset
                    .saturating_sub(span.char_start)
                    .min(span.char_len)
                    + 1,
            },
            None => Anchor { line: 1, char: 1 }, // empty document; never reached with a window
        }
    }

    /// Index of the line containing `char_offset` (the last line whose
    /// `char_start` is ≤ the offset).
    fn line_at(&self, char_offset: usize) -> usize {
        self.spans
            .partition_point(|span| span.char_start <= char_offset)
            .saturating_sub(1)
    }

    /// The char offset of an anchor — the same clamping walk
    /// [`extract_anchor_text`] uses; an out-of-range line maps to EOF.
    fn char_offset_of(&self, anchor: Anchor) -> usize {
        match self.spans.get(anchor.line.saturating_sub(1)) {
            Some(span) => span.char_start + anchor.char.saturating_sub(1).min(span.char_len),
            None => self.total_chars,
        }
    }

    /// A byte offset (always on a char boundary — `match_indices` yields
    /// them) to its char offset.
    fn byte_to_char(&self, doc: &str, byte_offset: usize) -> usize {
        if self.spans.is_empty() || byte_offset >= doc.len() {
            return self.total_chars;
        }
        let line = self
            .spans
            .partition_point(|span| span.byte_start <= byte_offset)
            .saturating_sub(1);
        let span = &self.spans[line];
        span.char_start + doc[span.byte_start..byte_offset].chars().count()
    }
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
    let target = ContentTarget::parse(&comment.target).unwrap_or(ContentTarget::Desc);
    comment.target_revision != target.hash(ticket)
}

// --- CLI ------------------------------------------------------------------------

/// `comment add --target desc|spec|report --from L3-C1 --to L6-C270` (text on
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
    crate::read_id::read(id, ctx, |resolved, id| {
        list_with(resolved, id, target, status, all)
    })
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
/// document hash as `target_revision`, and print the new id alone on line 1
/// (TCK-0131) followed by the rendered comment block (the same partial
/// `task show` uses). A `--src-text` mismatch only warns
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
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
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
    // TCK-0131/0136: lock → import pass → DB write → log append, one batch.
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-0137: the event records its actor (`by`).
    resolved.stamp_actor()?;
    let pre = mirror::import_pass(resolved, id)?;
    let (comment, mismatch) = resolved
        .store
        .add_comment(id, target, from, to, src_hint, text)?;
    // The log append lands BEFORE the emit: the SSE watcher's commit↦emit
    // grace then covers the whole batch, and no later file-side write can
    // surface as an unattributed gap.
    let post = mirror::regenerate_discussion(resolved, id)?;
    events::emit(
        resolved,
        events::Change::comment("created", &comment.id, &comment.ticket),
    );
    let ticket = require_ticket(resolved, id)?;
    // TCK-0131: ids are random, so the new id leads alone on line 1 (the
    // `task new` convention — agents grep it), then the rendered block.
    let mut out = file_side(
        Output::new(
            format!(
                "{}
{}",
                comment.id,
                render::comment_block(&comment, &ticket)
            ),
            comment_json(&comment, &ticket),
        ),
        pre,
        post,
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
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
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
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-0137: the event records its actor (`by`).
    resolved.stamp_actor()?;
    let pre = mirror::import_pass(resolved, id)?;
    let comment = resolved.store.set_comment_status(id, cid, reopen)?;
    let post = mirror::regenerate_discussion(resolved, id)?;
    events::emit(
        resolved,
        events::Change::comment(
            if reopen { "reopened" } else { "closed" },
            &comment.id,
            &comment.ticket,
        ),
    );
    let ticket = require_ticket(resolved, id)?;
    let verb = if reopen { "reopened" } else { "closed" };
    Ok(file_side(
        Output::new(
            format!(
                "{} {verb} ({} @{}→{})",
                comment.id, comment.target, comment.from_lc, comment.to_lc
            ),
            comment_json(&comment, &ticket),
        ),
        pre,
        post,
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
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    if text.trim().is_empty() {
        return Err(empty_text_error());
    }
    let text = trim_trailing_newlines(text);
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-0137: the event records its actor (`by`).
    resolved.stamp_actor()?;
    let pre = mirror::import_pass(resolved, id)?;
    let comment = resolved.store.edit_comment(id, cid, text)?;
    let post = mirror::regenerate_discussion(resolved, id)?;
    events::emit(
        resolved,
        events::Change::comment("updated", &comment.id, &comment.ticket),
    );
    let ticket = require_ticket(resolved, id)?;
    Ok(file_side(
        Output::new(
            render::comment_block(&comment, &ticket),
            comment_json(&comment, &ticket),
        ),
        pre,
        post,
    ))
}

/// `comment remove <cid>`: soft delete (`deleted_at`) — hidden everywhere
/// except `comment list --all`, per the ticket-delete ethos.
pub fn remove_with(
    resolved: &mut ResolvedProject,
    id: &str,
    cid: &str,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-0137: the event records its actor (`by`).
    resolved.stamp_actor()?;
    let pre = mirror::import_pass(resolved, id)?;
    let comment = resolved.store.remove_comment(id, cid)?;
    let post = mirror::regenerate_discussion(resolved, id)?;
    events::emit(
        resolved,
        events::Change::comment("deleted", &comment.id, &comment.ticket),
    );
    let ticket = require_ticket(resolved, id)?;
    Ok(file_side(
        Output::new(
            format!(
                "{} removed ({} @{}→{})",
                comment.id, comment.target, comment.from_lc, comment.to_lc
            ),
            comment_json(&comment, &ticket),
        ),
        pre,
        post,
    ))
}

/// The file side of a comment op (TCK-0131): the pre-op import pass and the
/// post-op log append — conflicts on the warnings channel (exit 2; the
/// database write is committed either way), imports and replay notes on
/// the notes channel.
fn file_side(out: Output, pre: mirror::RegenReport, post: mirror::RegenReport) -> Output {
    let reports = [pre, post];
    out.with_warnings(crate::task::drift_warnings(&reports))
        .with_notes(crate::task::import_notes(&reports))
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
    // TCK-0137: the author, only when known (additive).
    if let Some(actor) = &comment.actor {
        value["actor"] = json!(actor);
    }
    value
}

/// `--target desc|spec|report` (shared parsing + error).
fn parse_target(raw: &str) -> Result<ContentTarget, TicketError> {
    ContentTarget::parse(raw).ok_or_else(|| {
        TicketError::new(
            ErrorKind::Invalid,
            format!("invalid target {raw:?}: must be one of desc|spec|report"),
        )
        .with_details(json!({ "target": raw, "valid": ["desc", "spec", "report"] }))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_rng::Rng;

    /// The fuzzy phase as the spec words it: every window, scored.
    fn naive(doc: &SearchDoc, quote: &str, lines: usize, near: usize) -> Option<(usize, usize)> {
        let len = quote.chars().count();
        let mut best: Option<(f64, usize, usize)> = None;
        for start in 0..=doc.chars.len().checked_sub(len)? {
            let end = start + len;
            if doc.map.line_at(end) - doc.map.line_at(start) + 1 != lines {
                continue;
            }
            let window: String = doc.chars[start..end].iter().collect();
            let score = strsim::normalized_levenshtein(quote, &window);
            let dist = start.abs_diff(near);
            let better = match best {
                None => true,
                Some((s, d, _)) => score > s || (score == s && dist < d),
            };
            if better && score >= FUZZY_THRESHOLD {
                best = Some((score, dist, start));
            }
        }
        best.map(|(_, _, start)| (start, start + len))
    }

    /// TCK-2gjd: ruling windows out changes no result.
    #[test]
    fn the_similar_span_is_the_one_every_window_would_give() {
        let mut rng = Rng::new(0x2E_7D);
        let words = ["ab", "ba ", "é", " ", "c\n", "abc", "\n", "x", "ab ab"];
        let mut found = 0;
        for _ in 0..3_000 {
            let text: String = (0..4 + rng.below(40)).map(|_| rng.pick(&words)).collect();
            let doc = SearchDoc::new(&text);
            let from = rng.below(doc.chars.len());
            let to = (from + 1 + rng.below(24)).min(doc.chars.len());
            let span: String = doc.chars[from..to].iter().collect();
            let quote = rng.mutate(&span, &words);
            if quote.is_empty() {
                continue;
            }
            let lines = 1 + span.matches('\n').count() + rng.below(2);
            let near = rng.below(doc.chars.len() + 1);
            let expected = naive(&doc, &quote, lines, near);
            assert_eq!(
                doc.find_similar(&quote, lines, near),
                expected,
                "{quote:?} in {text:?}, {lines} lines, near {near}"
            );
            found += usize::from(expected.is_some());
        }
        assert!(found > 300, "the cases must find something: {found}");
    }
}
