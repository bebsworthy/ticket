//! TCK-0005 tests: the canonicalization matrix, hash determinism + the
//! frozen byte streams (known vectors recomputed independently in this
//! file), the revision change/invariance matrices, the 10k-distinctness
//! property, `revision_only_refresh`, and the store write paths (real
//! hashes persisted, documents stored canonicalized, DB bytes ==
//! hash-input bytes, pre-TCK-0005 sentinel rows self-healing).
//!
//! Hermeticity: pure-function tests plus one tempdir project per store
//! test; raw SQL only to seed dependents (comments/questions/blocks) that
//! have no CLI yet and to force legacy sentinel rows — the same convention
//! tests/engine/store/open.rs established.

use std::collections::HashSet;

use rusqlite::params;
use sha2::{Digest, Sha256};
use tempfile::tempdir;

use ticket::hashes::{
    canonicalize_document, doc_hash, recompute_hashes, revision, revision_only_refresh,
};
use ticket::model::{Ticket, TicketStatus};
use ticket::store::{NewTicket, Store, TicketPatch};

fn base_ticket() -> Ticket {
    Ticket {
        id: "TCK-0042".to_string(),
        was: None,
        num: 42,
        title: "Implement the smurf in the zorglub".to_string(),
        status: "todo".to_string(),
        theme: Some("storage".to_string()),
        release: Some(2),
        card_rank: None,
        created_at: "2026-08-24T10:00:00Z".to_string(),
        modified_at: "2026-08-24T12:30:00Z".to_string(),
        closed_at: None,
        status_changed_at: "2026-08-24T11:00:00Z".to_string(),
        status_history: Vec::new(),
        desc_hash: "d0c0000000000001".to_string(),
        spec_hash: "5pec000000000002".to_string(),
        report_hash: ticket::hashes::doc_hash(""),
        revision: "rev10000000000003".to_string(),
        description: String::new(),
        spec: String::new(),
        report: String::new(),
        deleted_at: None,
        assignee: None,
        claimed_at: None,
        lease: None,
    }
}

fn new_ticket(title: &str) -> NewTicket {
    NewTicket {
        title: title.to_string(),
        status: TicketStatus::Todo,
        theme: None,
        release: None,
    }
}

/// The revision the write paths would persist for this ticket state
/// (canonicalize + hash content, then revise).
fn revised(ticket: &Ticket) -> String {
    let mut t = ticket.clone();
    recompute_hashes(&mut t);
    t.revision
}

// --- canonicalization ---------------------------------------------------------

/// The canonicalization matrix: (raw input → canonical form), each canonical
/// output also checked as a fixed point (idempotence).
#[test]
fn canonicalization_matrix() {
    let cases: &[(&str, &str)] = &[
        // CRLF and lone CR → LF.
        ("a\r\nb\r\n", "a\nb\n"),
        ("a\rb\n", "a\nb\n"),
        ("a\r\n\r\nb\n", "a\n\nb\n"),
        // BOM stripped at the start only; mid-document it is content.
        ("\u{feff}hello\n", "hello\n"),
        ("a\u{feff}b\n", "a\u{feff}b\n"),
        // TCK-w7ea: every leading BOM (one left behind broke idempotence).
        ("\u{feff}\u{feff}hello\n", "hello\n"),
        // Missing trailing newline → exactly one added.
        ("hello", "hello\n"),
        ("hello\n", "hello\n"),
        // Multiple trailing newlines collapse to exactly one.
        ("hello\n\n\n", "hello\n"),
        // Empty input (and newline-only input) stays empty — no newline.
        ("", ""),
        ("\n", ""),
        ("\r\n", ""),
        ("\u{feff}", ""),
        // Interior blank lines survive.
        ("a\n\nb\n", "a\n\nb\n"),
        // All rules in one input: BOM + CRLF + doubled trailing newlines +
        // missing trailing newline.
        ("\u{feff}a\r\nb\r\n\r\nc", "a\nb\n\nc\n"),
        // Already-canonical input is a fixed point.
        ("already canonical\n", "already canonical\n"),
    ];
    for (raw, canonical) in cases {
        assert_eq!(&canonicalize_document(raw), canonical, "raw {raw:?}");
        assert_eq!(
            &canonicalize_document(canonical),
            canonical,
            "canonical {canonical:?} must be a fixed point"
        );
    }
}

// --- doc_hash -------------------------------------------------------------------

#[test]
fn doc_hash_is_deterministic_across_raw_line_endings_and_forms() {
    // Same content in different raw forms → one hash.
    assert_eq!(doc_hash("alpha\r\nbeta\r\n"), doc_hash("alpha\nbeta\n"));
    assert_eq!(doc_hash("alpha\rbeta\n"), doc_hash("alpha\nbeta\n"));
    assert_eq!(doc_hash("\u{feff}alpha\n"), doc_hash("alpha\n"));
    assert_eq!(doc_hash("alpha"), doc_hash("alpha\n"));
    assert_eq!(doc_hash("alpha\n\n\n"), doc_hash("alpha\n"));
    // No hidden state: same call, same value.
    assert_eq!(doc_hash("stable content\n"), doc_hash("stable content\n"));
    // Shape: 16 lowercase hex chars (8 digest bytes).
    for content in ["", "x", "longer content with unicode — …\n"] {
        let hash = doc_hash(content);
        assert_eq!(hash.len(), 16, "{hash:?}");
        assert!(
            hash.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
            "{hash:?}"
        );
    }
}

/// A known-content vector, computed twice: once through `doc_hash` and once
/// by feeding sha256 directly in this test (an independent path through the
/// same primitive), plus the literal cross-checked against `shasum -a 256`.
#[test]
fn doc_hash_matches_an_independently_computed_sha256_vector() {
    let mut hasher = Sha256::new();
    hasher.update(b"The quick brown fox jumps over the lazy dog\n");
    let full_hex: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let expected = &full_hex[..16];
    // shasum -a 256 of the same bytes:
    // c03905fcdab297513a620ec81ed46ca44ddb62d41cbbd83eb4a5a3592be26a69
    assert_eq!(expected, "c03905fcdab29751");
    assert_eq!(
        doc_hash("The quick brown fox jumps over the lazy dog\n"),
        expected
    );
    // …and every non-canonical raw form of that document hashes identically.
    assert_eq!(
        doc_hash("The quick brown fox jumps over the lazy dog"),
        expected
    );
    assert_eq!(
        doc_hash("The quick brown fox jumps over the lazy dog\r\n"),
        expected
    );
    assert_eq!(
        doc_hash("\u{feff}The quick brown fox jumps over the lazy dog\n"),
        expected
    );
    // The empty-document vector (what fresh tickets carry):
    // sha256("") = e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855.
    assert_eq!(doc_hash(""), "e3b0c44298fc1c14");
    assert_eq!(doc_hash("\r\n"), doc_hash(""));
}

// --- revision -------------------------------------------------------------------

/// Acceptance matrix: any of {description, spec, title, status, theme,
/// release, closed_at} changing → a new revision.
#[test]
fn revision_changes_for_each_revised_field() {
    let mut base = base_ticket();
    base.description = "The zorglub needs a smurf.\n".to_string();
    base.spec = "## Plan\n".to_string();
    let baseline = revised(&base);

    let cases: Vec<(&str, Ticket)> = vec![
        (
            "description",
            Ticket {
                description: "The zorglub needs a BIGGER smurf.\n".to_string(),
                ..base.clone()
            },
        ),
        (
            "spec",
            Ticket {
                spec: "## Revised plan\n".to_string(),
                ..base.clone()
            },
        ),
        (
            "title",
            Ticket {
                title: "Rename the zorglub".to_string(),
                ..base.clone()
            },
        ),
        (
            "status",
            Ticket {
                status: "doing".to_string(),
                ..base.clone()
            },
        ),
        (
            "theme set",
            Ticket {
                theme: Some("cli".to_string()),
                ..base.clone()
            },
        ),
        (
            "theme cleared",
            Ticket {
                theme: None,
                ..base.clone()
            },
        ),
        (
            "release changed",
            Ticket {
                release: Some(3),
                card_rank: None,
                ..base.clone()
            },
        ),
        (
            "release cleared",
            Ticket {
                release: None,
                card_rank: None,
                ..base.clone()
            },
        ),
        (
            "closed_at set",
            Ticket {
                closed_at: Some("2026-08-24T13:00:00Z".to_string()),
                ..base.clone()
            },
        ),
    ];
    assert_eq!(cases.len(), 9, "each revised field + both clear directions");
    for (name, variant) in cases {
        let changed = revised(&variant);
        assert_ne!(changed, baseline, "{name} must produce a new revision");
        assert_eq!(changed.len(), 16, "{name}: 16 hex chars");
    }
}

/// Invariance matrix: fields deliberately outside the revision (modified_at,
/// created_at, num, deleted_at) never move it — so e.g. a pure
/// `modified_at` bump cannot invalidate anchor bookkeeping.
#[test]
fn revision_ignores_unrevised_fields() {
    let mut base = base_ticket();
    base.description = "pinned by anchors\n".to_string();
    recompute_hashes(&mut base);
    let baseline = base.revision.clone();

    let variants = vec![
        Ticket {
            modified_at: "2030-01-01T00:00:00Z".to_string(),
            ..base.clone()
        },
        Ticket {
            created_at: "2020-01-01T00:00:00Z".to_string(),
            ..base.clone()
        },
        Ticket {
            num: 9999,
            ..base.clone()
        },
        Ticket {
            deleted_at: Some("2026-08-24T14:00:00Z".to_string()),
            ..base.clone()
        },
    ];
    for variant in variants {
        assert_eq!(
            revision(&variant),
            baseline,
            "unrevised field moved the revision"
        );
    }
}

/// TCK-z7vr: the report's hash enters the revision only when there is a
/// report, after the assignee and behind its own separator — no ticket
/// without one moves, and no assignee reads as a report.
#[test]
fn the_report_hash_is_appended_only_when_there_is_a_report() {
    use ticket::hashes::{doc_hash, recompute_hashes, revision};
    let mut plain = base_ticket();
    recompute_hashes(&mut plain);
    assert_eq!(plain.report_hash, doc_hash(""));
    let mut other_hash = plain.clone();
    other_hash.report_hash = "not the hash of nothing".to_string();
    assert_eq!(revision(&other_hash), plain.revision, "empty: not in it");

    let mut reported = plain.clone();
    reported.report = "\u{feff}Done.\r\n\r\n".to_string();
    recompute_hashes(&mut reported);
    assert_eq!(reported.report, "Done.\n", "stored canonical");
    assert_eq!(reported.report_hash, doc_hash("Done.\n"));
    assert_ne!(reported.revision, plain.revision);
    let mut reworded = reported.clone();
    reworded.report = "Done, mostly.\n".to_string();
    recompute_hashes(&mut reworded);
    assert_ne!(reworded.revision, reported.revision);

    // An assignee spelled like the hash is another revision, and the two
    // together are a third.
    let mut assigned = plain.clone();
    assigned.assignee = Some(reported.report_hash.clone());
    assert_ne!(revision(&assigned), reported.revision);
    let mut both = reported.clone();
    both.assignee = assigned.assignee.clone();
    assert_ne!(revision(&both), revision(&assigned));
    assert_ne!(revision(&both), reported.revision);

    // Cleared, the ticket is back at the revision it had before.
    reported.report = String::new();
    recompute_hashes(&mut reported);
    assert_eq!(reported.revision, plain.revision);
}

/// Property: 10k distinct tickets (varying title and id, plus assorted
/// metadata) → 10k distinct revisions.
#[test]
fn ten_thousand_distinct_tickets_yield_distinct_revisions() {
    fn distinct_ticket(i: i64) -> Ticket {
        let status = if i % 3 == 0 { "doing" } else { "todo" };
        Ticket {
            id: format!("TCK-{:0>4}", i),
            was: None,
            num: i,
            title: format!("Distinct ticket {i}"),
            status: status.to_string(),
            theme: (i % 2 == 0).then(|| "storage".to_string()),
            release: Some(i / 7),
            card_rank: None,
            created_at: "2026-08-24T00:00:00Z".to_string(),
            modified_at: "2026-08-24T00:00:00Z".to_string(),
            closed_at: (i % 5 == 0).then(|| "2026-08-24T01:00:00Z".to_string()),
            status_changed_at: "2026-08-24T00:00:00Z".to_string(),
            status_history: Vec::new(),
            desc_hash: String::new(),
            spec_hash: String::new(),
            report_hash: ticket::hashes::doc_hash(""),
            revision: String::new(),
            description: format!("body {i}\r\n"),
            spec: String::new(),
            report: String::new(),
            deleted_at: None,
            assignee: None,
            claimed_at: None,
            lease: None,
        }
    }

    let mut seen: HashSet<String> = HashSet::with_capacity(10_000);
    for i in 0..10_000i64 {
        let mut ticket = distinct_ticket(i);
        recompute_hashes(&mut ticket);
        assert!(seen.insert(ticket.revision), "revision collision at {i}");
    }
    assert_eq!(seen.len(), 10_000);
}

// --- helpers ---------------------------------------------------------------------

#[test]
fn recompute_hashes_canonicalizes_documents_and_recomputes_all_three() {
    let mut ticket = base_ticket();
    ticket.description = "win\r\nows\r\n".to_string();
    ticket.spec = "\u{feff}plan".to_string();
    recompute_hashes(&mut ticket);
    assert_eq!(
        ticket.description, "win\nows\n",
        "documents canonicalized in place"
    );
    assert_eq!(ticket.spec, "plan\n");
    assert_eq!(ticket.desc_hash, doc_hash(&ticket.description));
    assert_eq!(ticket.spec_hash, doc_hash(&ticket.spec));
    assert_eq!(ticket.revision, revision(&ticket));
    // The hash input is exactly the stored bytes.
    assert_eq!(ticket.desc_hash, doc_hash("win\nows\n"));
    // Idempotent: recomputing again reproduces every column.
    let again = ticket.clone();
    recompute_hashes(&mut ticket);
    assert_eq!(ticket, again);
}

#[test]
fn revision_only_refresh_keeps_doc_hashes_byte_identical() {
    // The seam TCK-0013/0015 call: revision from the CURRENT doc hashes +
    // meta, never touching the hashes themselves (anchors pin them).
    let mut ticket = base_ticket();
    ticket.desc_hash = "aaaabbbbccccdddd".to_string();
    ticket.spec_hash = "eeeeffff00001111".to_string();
    ticket.revision = "stale0000000000f".to_string();
    let expected = revision(&ticket);
    assert_ne!(expected, ticket.revision, "the stored revision was stale");
    revision_only_refresh(&mut ticket);
    assert_eq!(ticket.revision, expected);
    assert_eq!(ticket.desc_hash, "aaaabbbbccccdddd");
    assert_eq!(ticket.spec_hash, "eeeeffff00001111");
    // Even content that no longer matches the hash columns does not pull
    // them along — refresh trusts the columns, by design.
    ticket.description = "totally different content\n".to_string();
    revision_only_refresh(&mut ticket);
    assert_eq!(ticket.desc_hash, "aaaabbbbccccdddd");
    assert_eq!(ticket.spec_hash, "eeeeffff00001111");
    assert_eq!(ticket.revision, expected, "meta unchanged → same revision");
}

// --- store write paths ---------------------------------------------------------

#[test]
fn write_paths_persist_canonical_documents_and_recomputed_hashes() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();

    // create: empty documents, revision from the initial metadata.
    let created = store.create_ticket("TCK", new_ticket("Hashed")).unwrap();
    assert_eq!(created.desc_hash, doc_hash(""));
    assert_eq!(created.spec_hash, doc_hash(""));
    assert_eq!(created.revision, revision(&created));
    assert_ne!(created.desc_hash, "pending:tck-0005", "sentinel replaced");

    // set_ticket_description (edit's write path): canonical storage, hash of
    // exactly the stored bytes, revision refresh, spec_hash untouched.
    let write = store
        .set_ticket_description(&created.id, "hello\r\nworld")
        .unwrap();
    let (old, new) = (&write.old, &write.new);
    assert_eq!(new.description, "hello\nworld\n");
    assert_eq!(new.desc_hash, doc_hash("hello\nworld\n"));
    assert_ne!(new.desc_hash, old.desc_hash);
    assert_eq!(new.spec_hash, old.spec_hash);
    assert_ne!(new.revision, old.revision);
    let (stored_desc, stored_desc_hash, stored_revision): (String, String, String) = store
        .conn()
        .query_row(
            "SELECT description, desc_hash, revision FROM tickets WHERE id = ?1",
            params![created.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(stored_desc, "hello\nworld\n");
    assert_eq!(
        stored_desc_hash,
        doc_hash(&stored_desc),
        "DB bytes == hash-input bytes"
    );
    let reloaded = store.get_ticket(&created.id).unwrap().unwrap();
    assert_eq!(stored_revision, revision(&reloaded));

    // update/move (metadata): revision changes, doc hashes do not.
    let (old, new) = store
        .update_ticket(
            &created.id,
            &TicketPatch {
                position: None,
                title: Some("Renamed".to_string()),
                status: Some(TicketStatus::Doing),
                theme: Some(Some("cli".to_string())),
                release: Some(Some(3)),
                assignee: None,
                expect_assignee: Default::default(),
                expect_revision: Default::default(),
                reason: None,
            },
        )
        .unwrap();
    assert_eq!(new.desc_hash, old.desc_hash);
    assert_eq!(new.spec_hash, old.spec_hash);
    assert_ne!(new.revision, old.revision);
    assert_eq!(new.revision, revision(&new));

    // A canonically-identical description write is a no-write no-op
    // (modified_at must not move).
    let before = store.get_ticket(&created.id).unwrap().unwrap();
    let write = store
        .set_ticket_description(&created.id, "hello\nworld\n")
        .unwrap();
    let (old, new) = (&write.old, &write.new);
    assert_eq!((old, new), (&before.clone(), &before));
}

/// Pre-TCK-0005 rows carry the `pending:tck-0005` sentinel in test data
/// only; no migration ships — the next write self-heals all three columns.
#[test]
fn pre_tck0005_sentinel_rows_self_heal_on_the_next_write() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = store.create_ticket("TCK", new_ticket("Legacy")).unwrap();
    let reset = || {
        store
            .conn()
            .execute(
                "UPDATE tickets SET desc_hash = 'pending:tck-0005', spec_hash = \
                 'pending:tck-0005', revision = 'pending:tck-0005' WHERE id = ?1",
                params![ticket.id],
            )
            .unwrap();
    };

    // A content write heals.
    reset();
    let write = store
        .set_ticket_description(&ticket.id, "healed\r\ncontent\n\n")
        .unwrap();
    let (old, new) = (&write.old, &write.new);
    assert_eq!(old.desc_hash, "pending:tck-0005");
    assert_eq!(new.desc_hash, doc_hash("healed\ncontent\n"));
    assert_eq!(new.spec_hash, doc_hash(""));
    assert_eq!(new.revision, revision(new));

    // A metadata write heals too.
    reset();
    let (_, new) = store
        .update_ticket(
            &ticket.id,
            &TicketPatch {
                title: Some("Healed".to_string()),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    assert_eq!(new.desc_hash, doc_hash(&new.description));
    assert_eq!(new.spec_hash, doc_hash(&new.spec));
    assert_eq!(new.revision, revision(&new));
}

/// Acceptance invariance: comment add, question add, link add (raw SQL into
/// their tables — the CLIs land in TCK-0007/0013/0015) and a theme rename
/// (raw UPDATE on the registry) never touch the ticket row: document hashes,
/// revision, and even `modified_at` stay byte-identical. Links, comments,
/// questions and theme names are outside revision scope by construction —
/// nothing about them feeds the hash.
#[test]
fn dependents_and_theme_renames_never_touch_the_ticket_row() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let mut themed = new_ticket("Anchored");
    themed.theme = Some("cli".to_string());
    let one = store.create_ticket("TCK", themed).unwrap();
    let two = store.create_ticket("TCK", new_ticket("Other")).unwrap();
    store
        .set_ticket_description(&one.id, "anchored text\n")
        .unwrap();
    let snapshot = store.get_ticket(&one.id).unwrap().unwrap();

    let conn = store.conn();
    // A comment anchored at the current desc_hash — the TCK-0013 shape.
    conn.execute(
        "INSERT INTO comments (id, ticket, date, target, target_revision, from_lc, to_lc, \
         src_text, text, status) VALUES ('c-000001', ?1, '2026-08-24T00:00:00Z', 'desc', ?2, \
         'L1-C1', 'L1-C13', 'anchored text', 'a comment', 'open')",
        params![one.id, snapshot.desc_hash],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO questions (id, ticket, date, status, question) VALUES ('q-000001', ?1, \
         '2026-08-24T00:00:00Z', 'open', 'Ship it?')",
        params![one.id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO blocks (blocker, blocked) VALUES (?1, ?2)",
        params![two.id, one.id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO related (a, b) VALUES (?1, ?2)",
        params![one.id, two.id],
    )
    .unwrap();
    // Theme rename: the registry's display name changes; the slug tickets
    // reference (and thus the revision) does not.
    conn.execute(
        "UPDATE themes SET name = 'Renamed CLI' WHERE slug = 'cli'",
        (),
    )
    .unwrap();

    let after = store.get_ticket(&one.id).unwrap().unwrap();
    assert_eq!(
        after, snapshot,
        "comments/questions/links/theme renames must leave the ticket row byte-identical"
    );
}

/// TCK-0137: the revision byte stream of an UNASSIGNED ticket is exactly
/// the pre-TCK-0137 one (no stored revision moves); an assignee appends
/// `\x1f<name>`; an actor-stamped history token changes the bytes of that
/// entry only.
#[test]
fn assignee_is_appended_only_when_set_and_actor_tokens_extend_history() {
    use ticket::hashes::revision;
    use ticket::model::StatusEntry;
    fn independent(ticket: &Ticket, history: &str, tail: &str) -> String {
        let meta = format!(
            "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}{tail}",
            ticket.title,
            ticket.status,
            ticket.theme.as_deref().unwrap_or("-"),
            ticket.release.map(|r| r.to_string()).unwrap_or("-".into()),
            ticket.closed_at.as_deref().unwrap_or("-"),
            ticket.status_changed_at,
            history,
            ticket.id,
        );
        let mut hasher = Sha256::new();
        hasher.update(ticket.desc_hash.as_bytes());
        hasher.update(b"\x1f");
        hasher.update(ticket.spec_hash.as_bytes());
        hasher.update(b"\x1f");
        hasher.update(meta.as_bytes());
        hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()[..16]
            .to_string()
    }
    let mut ticket = base_ticket();
    ticket.status_history = vec![StatusEntry::new("todo", "2026-08-24T11:00:00Z")];
    assert_eq!(
        revision(&ticket),
        independent(&ticket, "todo@2026-08-24T11:00:00Z", "")
    );
    let mut assigned = ticket.clone();
    assigned.assignee = Some("alice".to_string());
    assert_eq!(
        revision(&assigned),
        independent(&ticket, "todo@2026-08-24T11:00:00Z", "\u{1f}alice")
    );
    assert_ne!(revision(&assigned), revision(&ticket));
    let mut stamped = ticket.clone();
    stamped.status_history[0].actor = Some("Ada L".to_string());
    assert_eq!(
        revision(&stamped),
        independent(&ticket, "todo@2026-08-24T11:00:00Z@Ada%20L", "")
    );
    // TCK-z7vr: the report's hash, last and behind a separator of its own.
    for (assignee, tail) in [
        (None, "\u{1e}4e90472000000000"),
        (
            Some("alice".to_string()),
            "\u{1f}alice\u{1e}4e90472000000000",
        ),
    ] {
        let mut reported = ticket.clone();
        reported.assignee = assignee;
        reported.report = "Done.\n".to_string();
        reported.report_hash = "4e90472000000000".to_string();
        assert_eq!(
            revision(&reported),
            independent(&ticket, "todo@2026-08-24T11:00:00Z", tail)
        );
    }
}
