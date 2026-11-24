//! Document hashing and the composite ticket revision (TCK-0005, SPEC
//! §4.1/§4.2).
//!
//! THE single definition of document canonicalization and ticket hashing
//! (CONVENTIONS: "Newline/hash canonicalization is defined once in TCK-0005
//! and imported from there — no second implementation"). Every consumer —
//! the store write paths, the markdown mirror (TCK-0010/0011), comment
//! anchors (TCK-0013/0014) — imports from here; nothing outside this module
//! invokes sha2 on ticket content.
//!
//! ## Canonicalization
//!
//! Before hashing — and before *storing* — a document (description, spec or
//! report),
//! [`canonicalize_document`] applies three rules:
//!
//! 1. `\r\n` and lone `\r` become `\n` (same content hashes identically on
//!    every platform).
//! 2. Leading UTF-8 BOMs are stripped (a BOM mid-document is content), so
//!    canonicalization is idempotent.
//! 3. Exactly one trailing `\n` is ensured; the empty document stays the
//!    empty string (no newline).
//!
//! Documents are persisted canonicalized, so the database, the hash input,
//! and the future mirror file all hold the same bytes.
//!
//! ## Stability contract (frozen byte streams)
//!
//! The hash inputs below are a contract — the mirror format and
//! anchor-by-revision bookkeeping lean on the exact bytes. Changing them is
//! a spec change requiring a journal entry and a SPEC.md Changelog line:
//!
//! - `doc_hash` = sha256(canonical document bytes), lowercase hex, first
//!   [`HASH_LEN`] chars (8 bytes of digest).
//! - `revision` = sha256(desc_hash ‖ `0x1f` ‖ spec_hash ‖ `0x1f` ‖ meta),
//!   lowercase hex, first [`HASH_LEN`] chars, where
//!   `meta` = title ‖ `0x1f` ‖ status ‖ `0x1f` ‖ theme-or-`-` ‖ `0x1f` ‖
//!   release-or-`-` ‖ `0x1f` ‖ closed_at-or-`-` ‖ `0x1f` ‖
//!   status_changed_at ‖ `0x1f` ‖ status_history-or-`-` ‖ `0x1f` ‖ id
//!   [‖ `0x1f` ‖ assignee, only when assigned]
//!   [‖ `0x1e` ‖ report_hash, only when the report is not empty]
//!   (`status_history` = the space-separated `status@at[@actor]` tokens).
//!
//! TCK-0041 widened `meta` by inserting a `priority` slot between `release`
//! and `closed_at`; TCK-0080 removed that slot again (the field is gone
//! from every surface). Both changes move every stored `revision` value
//! once, on each ticket's next write (the established self-heal pattern —
//! TCK-0005); the doc hashes anchors pin are untouched, so no comment ever
//! drifts from it. `card_rank` (TCK-0080) is deliberately NOT hashed —
//! ordering is workflow state, not content; hashing it would churn the
//! revision (and through it `embedded_revision`, re-embedding vectors) on
//! every board drag. The SSE watcher announces rank-only deltas through
//! its order fingerprint instead (server::events). TCK-0133 mirrors the
//! rank as `ticket.md`'s `rank:` line, still unhashed: every rank write
//! regenerates the file in the same command, so the import guard never
//! needs the revision to see it. TCK-0108 inserted the
//! `status_changed_at` slot after `closed_at`: the stamp is a mirrored,
//! importable field, and every importable field must be revision-covered
//! (sync's both-sides-changed detection leans on it). It moves only with
//! `status`, so it adds no churn — and stored revisions self-heal on each
//! ticket's next write, as before. TCK-0118 inserted the `status_history`
//! slot after it on the same grounds (mirrored, importable; it moves only
//! with `status` or an imported history edit). TCK-0137 appends the
//! `assignee` (mirrored, importable) only when it is set, so no unassigned
//! ticket's revision moves; an actor-stamped history token changes the
//! bytes of new entries only. TCK-z7vr appends the `report_hash` only when
//! the report is not empty, so no ticket without one moves; `0x1e` (record
//! separator) tells it apart from an assignee.
//!
//! `0x1f` (ASCII unit separator) delimits fields, so no concatenation of
//! adjacent values can collide with a single longer value.
//!
//! Deliberately **not** hashed: `modified_at` (not hashing it is the point —
//! otherwise every touch would invalidate anchor bookkeeping), `created_at`,
//! `num`, `deleted_at`, and everything that lives outside the ticket row
//! (links, comments, questions, and theme *names* — tickets reference slugs,
//! and renaming a theme never rewrites tickets). Consequently a comment,
//! question or link addition — each of which touches only its own table —
//! leaves both the document hashes and `revision` unchanged; `revision`
//! moves only when a hashed field does (TCK-0005 spec: "revision changed
//! only if metadata changed").
//!
//! Truncation to 8 bytes keeps hashes short; collision risk is irrelevant at
//! personal-project scale (pinned by the 10k-distinct-revisions test).

use sha2::{Digest, Sha256};

use crate::model::Ticket;

/// Hex characters kept per hash — 8 bytes of sha256 digest.
const HASH_LEN: usize = 16;

/// Canonicalize a document for hashing and storage (see the module docs for
/// the three rules). Idempotent: already-canonical input maps to itself.
pub fn canonicalize_document(content: &str) -> String {
    // 1. CRLF and lone CR → LF.
    let unified = if content.contains('\r') {
        content.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        content.to_string()
    };
    // 2. Strip leading UTF-8 BOMs (`\u{feff}` mid-document stays). ALL
    // of them (TCK-w7ea): stripping one left a doc that opened with two
    // non-canonical — the mirror's re-read stripped the second, a
    // spurious edit.
    let debommed = unified.trim_start_matches('\u{feff}');
    // 3. Exactly one trailing LF; the empty document stays empty.
    let body = debommed.trim_end_matches('\n');
    if body.is_empty() {
        String::new()
    } else {
        format!("{body}\n")
    }
}

/// Content hash of one document (description, spec or report): sha256 of the
/// canonicalized bytes, lowercase hex, truncated to [`HASH_LEN`] chars.
/// Comment anchors reference this value (SPEC §4.2 `target_revision` =
/// `anchor.target_doc_hash`).
pub fn doc_hash(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(canonicalize_document(content).as_bytes());
    hex(&hasher.finalize())[..HASH_LEN].to_string()
}

/// The composite ticket revision (SPEC §4.1) over the document hashes plus
/// the identity/state metadata. The exact byte stream is a frozen contract —
/// see the module docs (TCK-0041 inserted a `priority` slot; TCK-0080
/// removed it again; TCK-0108 added `status_changed_at` — each change
/// self-heals stored revisions on next write; TCK-0137 appends
/// `\x1f<assignee>` only when assigned; TCK-z7vr `\x1e<report_hash>` only when
/// there is a report).
pub fn revision(ticket: &Ticket) -> String {
    let mut meta = format!(
        "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
        ticket.title,
        ticket.status,
        ticket.theme.as_deref().unwrap_or("-"),
        ticket
            .release
            .map(|release| release.to_string())
            .unwrap_or_else(|| "-".to_string()),
        ticket.closed_at.as_deref().unwrap_or("-"),
        ticket.status_changed_at,
        crate::model::encode_status_history(&ticket.status_history)
            .unwrap_or_else(|| "-".to_string()),
        ticket.id,
    );
    // TCK-0137: the assignee is mirror-importable, so revision-covered —
    // appended ONLY when set, so every unassigned ticket keeps its exact
    // pre-TCK-0137 revision (the TCK-0085 "empty = identical bytes" rule).
    if let Some(assignee) = &ticket.assignee {
        meta.push('\u{1f}');
        meta.push_str(assignee);
    }
    // TCK-z7vr: the same rule for the report. A different separator, so an
    // assignee that looks like a hash never collides with it.
    if !ticket.report.is_empty() {
        meta.push('\u{1e}');
        meta.push_str(&ticket.report_hash);
    }
    let mut hasher = Sha256::new();
    hasher.update(ticket.desc_hash.as_bytes());
    hasher.update(b"\x1f"); // 0x1f unit separator
    hasher.update(ticket.spec_hash.as_bytes());
    hasher.update(b"\x1f");
    hasher.update(meta.as_bytes());
    hex(&hasher.finalize())[..HASH_LEN].to_string()
}

/// Recompute all four hash columns of `ticket` from its current state —
/// the single write-path helper (TCK-0005): every ticket mutation calls this
/// before persisting. Documents are canonicalized *in place* first, so the
/// struct, the database and the hash input hold the same bytes; then
/// `desc_hash`/`spec_hash`/`report_hash` are recomputed from them, and `revision` from the
/// hashes plus metadata. Deterministic: unchanged inputs reproduce the
/// previous values (which is also how pre-TCK-0005 sentinel rows self-heal
/// on their next write — no migration ships).
pub fn recompute_hashes(ticket: &mut Ticket) {
    ticket.description = canonicalize_document(&ticket.description);
    ticket.spec = canonicalize_document(&ticket.spec);
    ticket.report = canonicalize_document(&ticket.report);
    ticket.desc_hash = doc_hash(&ticket.description);
    ticket.spec_hash = doc_hash(&ticket.spec);
    ticket.report_hash = doc_hash(&ticket.report);
    let revision = revision(ticket);
    ticket.revision = revision;
}

/// Recompute **only** [`Ticket::revision`], from the ticket's *current*
/// document hash fields and metadata — those fields are left
/// byte-identical. The seam for comment (TCK-0013) and question (TCK-0015)
/// flows: after touching a ticket row without changing its documents, the
/// content hashes — which anchors pin — must never move, while `modified_at`
/// (deliberately not hashed) may.
pub fn revision_only_refresh(ticket: &mut Ticket) {
    let revision = revision(ticket);
    ticket.revision = revision;
}

/// Integrity fingerprint of the exact bytes of one **mirror file** (SPEC
/// §5.2.1 step 1, TCK-0010): sha256 of the raw file bytes, lowercase hex,
/// all 64 chars. Deliberately a different value from [`doc_hash`]:
/// `doc_hash` hashes *canonicalized document content* and truncates to 16
/// chars (anchor bookkeeping); `file_hash` fingerprints the *whole file*
/// (frontmatter + body) at full width so drift detection (TCK-0011)
/// compares disk bytes against what was generated, with no collision
/// budget shared with the anchor namespace.
pub fn file_hash(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex(&hasher.finalize())
}

/// The short form of a sha256 that output prints. Total: a sha that came
/// from a log line may be shorter than 64 digits.
pub fn sha8(sha256: &str) -> &str {
    sha256.get(..8).unwrap_or(sha256)
}

/// Lowercase hex of a digest.
fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
