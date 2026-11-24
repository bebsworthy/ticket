//! Storage-layer integration tests (TCK-0002 spec "Tests"): idempotent
//! open, migration from an empty file, FK/CHECK enforcement, concurrent ID
//! allocation via `BEGIN IMMEDIATE`, FTS5 availability in the bundled
//! SQLite build, WAL file placement, and typed row mapping.
//!
//! Every test runs against its own tempdir project — no global state, no
//! shared databases (CONVENTIONS). Raw SQL through `Store::conn()` is used
//! deliberately: the FK/CHECK tests must attempt *invalid* writes, which no
//! typed helper will ever expose; product code never bypasses the store.

use std::fs;
use std::thread;

use rusqlite::{params, Connection};
use tempfile::tempdir;

use ticket::consts::STORAGE_SCHEMA_VERSION;
use ticket::error::ErrorKind;
use ticket::model::{
    BlockLink, Comment, Counter, MirrorState, Question, RelatedLink, Suggestion, Theme, Ticket,
};
use ticket::store::{CounterKind, Store};

/// The default themes seeded at schema v1 (docs/tasks/README.md "Themes in
/// use"), paired with their human-readable names.
const EXPECTED_THEMES: &[(&str, &str)] = &[
    ("core", "Core"),
    ("storage", "Storage"),
    ("cli", "CLI"),
    ("mirror-sync", "Mirror sync"),
    ("comments-questions", "Comments & questions"),
    ("search", "Search"),
    ("web-ui", "Web UI"),
    ("agent-integration", "Agent integration"),
    ("quality", "Quality"),
];

// --- helpers ---------------------------------------------------------------

/// Insert a ticket row with `status` and `theme` under test; returns the
/// raw result so callers can assert success or constraint failure.
fn try_insert_ticket(
    store: &Store,
    id: &str,
    theme: Option<&str>,
    status: &str,
) -> rusqlite::Result<usize> {
    let conn = store.conn();
    conn.execute(
        "INSERT INTO tickets (id, num, title, status, theme, release, created_at, \
         modified_at, closed_at, desc_hash, spec_hash, revision, description, spec, deleted_at) \
         VALUES (?1, 1, 'A title', ?2, ?3, NULL, '2026-08-24T00:00:00Z', \
         '2026-08-24T00:00:00Z', NULL, 'dhash', 'shash', 'rev1', 'body', '', NULL)",
        params![id, status, theme],
    )
}

/// Insert a valid ticket (panics on failure — for the success paths).
fn insert_ticket(store: &Store, id: &str, theme: Option<&str>) {
    try_insert_ticket(store, id, theme, "todo")
        .unwrap_or_else(|e| panic!("inserting valid ticket {id} failed: {e}"));
}

fn try_insert_comment(
    store: &Store,
    id: &str,
    ticket: &str,
    target: &str,
    status: &str,
) -> rusqlite::Result<usize> {
    store.conn().execute(
        "INSERT INTO comments (id, ticket, date, target, target_revision, from_lc, to_lc, \
         src_text, text, status) VALUES (?1, ?2, '2026-08-24T00:00:00Z', ?3, 'rev1', 'L1-C1', \
         'L2-C1', 'quoted text', 'comment body', ?4)",
        params![id, ticket, target, status],
    )
}

fn try_insert_question(
    store: &Store,
    id: &str,
    ticket: &str,
    status: &str,
) -> rusqlite::Result<usize> {
    store.conn().execute(
        "INSERT INTO questions (id, ticket, date, status, question) \
         VALUES (?1, ?2, '2026-08-24T00:00:00Z', ?3, 'A or B?')",
        params![id, ticket, status],
    )
}

/// `SELECT count(*)` shorthand.
fn count(store: &Store, table: &str) -> i64 {
    store
        .conn()
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), (), |row| {
            row.get(0)
        })
        .unwrap_or_else(|e| panic!("counting {table}: {e}"))
}

// --- open / migrations / seeds ---------------------------------------------

#[test]
fn open_is_idempotent_and_seeds_exactly_once() {
    let tmp = tempdir().unwrap();
    // Two simultaneously live connections (CLI + server shape, SPEC §10).
    let first = Store::open(tmp.path()).unwrap();
    assert_eq!(first.schema_version().unwrap(), STORAGE_SCHEMA_VERSION);
    {
        let second = Store::open(tmp.path()).unwrap();
        assert_eq!(second.schema_version().unwrap(), STORAGE_SCHEMA_VERSION);
    }
    // Seeds ran once, not per open: exactly 4 counters at 0, 9 themes
    // (v1 seeds ticket/comment/question; the v6 step adds asset).
    let counters = first.list_counters().unwrap();
    assert_eq!(counters.len(), 4, "duplicate counter seeds: {counters:?}");
    assert!(counters.iter().all(|c| c.value == 0), "{counters:?}");
    assert_eq!(counters[0].name, "asset");
    assert_eq!(counters[1].name, "comment");
    assert_eq!(counters[2].name, "question");
    assert_eq!(counters[3].name, "ticket");
    assert_eq!(count(&first, "themes"), 9);
}

#[test]
fn open_migrates_an_empty_database_file_and_bumps_user_version() {
    let tmp = tempdir().unwrap();
    let ticket_dir = tmp.path().join(".ticket");
    fs::create_dir_all(&ticket_dir).unwrap();
    let db_path = ticket_dir.join("ticket.db");
    // A 0-byte file is a valid, brand-new SQLite database.
    fs::write(&db_path, b"").unwrap();
    {
        let raw = Connection::open(&db_path).unwrap();
        let before: i64 = raw
            .query_row("PRAGMA user_version", (), |row| row.get(0))
            .unwrap();
        assert_eq!(before, 0, "empty database must start at user_version 0");
    }
    let store = Store::open(tmp.path()).unwrap();
    assert_eq!(
        store.schema_version().unwrap(),
        STORAGE_SCHEMA_VERSION,
        "version must bump from 0 through the whole chain"
    );
    // Migration ran to completion (schema + seeds), not just the bump.
    assert_eq!(count(&store, "tickets") + count(&store, "themes"), 9);
    assert!(store.get_theme("core").unwrap().is_some());
}

#[test]
fn migration_target_matches_the_storage_schema_version_constant() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    assert_eq!(
        store.schema_version().unwrap(),
        STORAGE_SCHEMA_VERSION,
        "runner target drifted from consts::STORAGE_SCHEMA_VERSION"
    );
}

/// A database written by a newer build (`user_version` past this build's
/// chain) is refused on open, before any DDL runs (TCK-zx2w).
#[test]
fn open_refuses_a_database_from_a_newer_build() {
    let tmp = tempdir().unwrap();
    let ticket_dir = tmp.path().join(".ticket");
    fs::create_dir_all(&ticket_dir).unwrap();
    let newer = STORAGE_SCHEMA_VERSION + 1;
    {
        let raw = Connection::open(ticket_dir.join("ticket.db")).unwrap();
        raw.pragma_update(None, "user_version", i64::from(newer))
            .unwrap();
    }
    let Err(err) = Store::open(tmp.path()) else {
        panic!("a newer database must be refused");
    };
    assert_eq!(err.kind, ErrorKind::Storage);
    let expected = format!(
        "database schema version ({newer}) does not match this build's storage schema \
         version ({STORAGE_SCHEMA_VERSION})"
    );
    assert!(err.message.contains(&expected), "{}", err.message);
    let raw = Connection::open(ticket_dir.join("ticket.db")).unwrap();
    let tables: i64 = raw
        .query_row("SELECT COUNT(*) FROM sqlite_master", (), |row| row.get(0))
        .unwrap();
    assert_eq!(tables, 0, "no DDL may run on a refused database");
}

#[test]
fn seeds_default_themes_with_human_readable_names() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    assert_eq!(count(&store, "themes"), EXPECTED_THEMES.len() as i64);
    for (slug, name) in EXPECTED_THEMES {
        let theme = store
            .get_theme(slug)
            .unwrap_or_else(|e| panic!("get_theme({slug}): {e}"))
            .unwrap_or_else(|| panic!("theme {slug} not seeded"));
        assert_eq!(
            theme,
            Theme {
                slug: slug.to_string(),
                name: name.to_string(),
                description: None,
                color: None
            }
        );
        assert!(!theme.name.is_empty());
    }
    assert!(store.get_theme("no-such-theme").unwrap().is_none());
}

#[test]
fn open_reports_an_actionable_error_when_the_directory_cannot_be_created() {
    let tmp = tempdir().unwrap();
    // A regular file where a directory is needed makes create_dir_all fail.
    let blocker = tmp.path().join("blocker");
    fs::write(&blocker, b"").unwrap();
    let err = Store::open(&blocker).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Storage);
    assert!(
        err.message.contains("cannot create ticket directory"),
        "message not actionable: {}",
        err.message
    );
}

// --- constraint enforcement ------------------------------------------------
//
// Raw SQL on purpose (the documented exception to "all SQL in store/"):
// these rows test the schema itself. Every row names the constraint it
// expects, so an unrelated failure (a typo in a column name, a missing
// table) cannot pass for enforcement.

/// What a constraint row must produce.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Expect {
    /// Rejected by a foreign key (`SQLITE_CONSTRAINT_FOREIGNKEY`).
    ForeignKey,
    /// Rejected by a CHECK (`SQLITE_CONSTRAINT_CHECK`).
    Check,
    /// Accepted (a positive control).
    Ok,
}

/// Assert each `(label, result, expected)` row, in order.
fn assert_constraints(rows: Vec<(&str, rusqlite::Result<usize>, Expect)>) {
    use rusqlite::ffi::{SQLITE_CONSTRAINT_CHECK, SQLITE_CONSTRAINT_FOREIGNKEY};
    for (label, result, expected) in rows {
        let code = match expected {
            Expect::Ok => {
                if let Err(e) = result {
                    panic!("{label}: expected the insert to succeed, got {e}");
                }
                continue;
            }
            Expect::ForeignKey => SQLITE_CONSTRAINT_FOREIGNKEY,
            Expect::Check => SQLITE_CONSTRAINT_CHECK,
        };
        match result {
            Err(rusqlite::Error::SqliteFailure(e, _)) if e.extended_code == code => {}
            other => panic!("{label}: expected {expected:?} (extended code {code}), got {other:?}"),
        }
    }
}

#[test]
fn foreign_keys_reject_rows_referencing_missing_entities() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let exec = |sql: &str| store.conn().execute(sql, ());
    use Expect::{ForeignKey, Ok};
    // `storage` is a seeded theme; TCK-0001 exists from the second row on,
    // TCK-0002 only for the positive controls at the end.
    assert_constraints(vec![
        (
            "ticket with unknown theme slug",
            try_insert_ticket(&store, "TCK-0001", Some("no-such-theme"), "todo"),
            ForeignKey,
        ),
        (
            "ticket with a seeded theme",
            try_insert_ticket(&store, "TCK-0001", Some("storage"), "todo"),
            Ok,
        ),
        // Comments / questions must reference an existing ticket.
        (
            "comment on a missing ticket",
            try_insert_comment(&store, "c-000001", "TCK-9999", "desc", "open"),
            ForeignKey,
        ),
        (
            "question on a missing ticket",
            try_insert_question(&store, "q-000001", "TCK-9999", "open"),
            ForeignKey,
        ),
        // Link edges: a missing endpoint fails in either position.
        (
            "blocks: missing blocked",
            exec("INSERT INTO blocks (blocker, blocked) VALUES ('TCK-0001', 'TCK-9999')"),
            ForeignKey,
        ),
        (
            "blocks: missing blocker",
            exec("INSERT INTO blocks (blocker, blocked) VALUES ('TCK-9999', 'TCK-0001')"),
            ForeignKey,
        ),
        (
            "related: missing endpoint",
            exec("INSERT INTO related (a, b) VALUES ('TCK-0001', 'TCK-9999')"),
            ForeignKey,
        ),
        // Positive controls: everything valid goes through.
        (
            "comment on an existing ticket",
            try_insert_comment(&store, "c-000001", "TCK-0001", "desc", "open"),
            Ok,
        ),
        (
            "question on an existing ticket",
            try_insert_question(&store, "q-000001", "TCK-0001", "open"),
            Ok,
        ),
        (
            "second ticket",
            try_insert_ticket(&store, "TCK-0002", None, "todo"),
            Ok,
        ),
        (
            "blocks between existing tickets",
            exec("INSERT INTO blocks (blocker, blocked) VALUES ('TCK-0001', 'TCK-0002')"),
            Ok,
        ),
        (
            "related between existing tickets",
            exec("INSERT INTO related (a, b) VALUES ('TCK-0001', 'TCK-0002')"),
            Ok,
        ),
    ]);
}

#[test]
fn check_constraints_reject_invalid_enum_values() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    insert_ticket(&store, "TCK-0001", None);
    use Expect::{Check, Ok};
    assert_constraints(vec![
        // Ticket status outside the six allowed values (case-sensitive).
        (
            "ticket status bogus",
            try_insert_ticket(&store, "TCK-0002", None, "bogus"),
            Check,
        ),
        (
            "ticket status is case-sensitive",
            try_insert_ticket(&store, "TCK-0002", None, "Doing"),
            Check,
        ),
        (
            "ticket status todo",
            try_insert_ticket(&store, "TCK-0002", None, "todo"),
            Ok,
        ),
        // Comment target outside {desc, spec}, and bad comment status.
        (
            "comment target title",
            try_insert_comment(&store, "c-000001", "TCK-0001", "title", "open"),
            Check,
        ),
        (
            "comment status bogus",
            try_insert_comment(&store, "c-000001", "TCK-0001", "desc", "bogus"),
            Check,
        ),
        (
            "comment on spec, open",
            try_insert_comment(&store, "c-000001", "TCK-0001", "spec", "open"),
            Ok,
        ),
        // Question status outside {open, answered, resolved}.
        (
            "question status closed",
            try_insert_question(&store, "q-000001", "TCK-0001", "closed"),
            Check,
        ),
        (
            "question status answered",
            try_insert_question(&store, "q-000001", "TCK-0001", "answered"),
            Ok,
        ),
    ]);
}

// --- concurrency -----------------------------------------------------------

#[test]
fn concurrent_id_allocation_produces_no_duplicates() {
    let tmp = tempdir().unwrap();
    Store::open(tmp.path()).unwrap(); // create + seed before racing
    let root_a = tmp.path().to_path_buf();
    let root_b = tmp.path().to_path_buf();

    let allocate = |root: std::path::PathBuf| {
        thread::spawn(move || {
            // Separate connection, as a second process would have.
            let store = Store::open(&root).unwrap();
            let mut ids = Vec::with_capacity(50);
            for _ in 0..50 {
                ids.push(store.next_id(CounterKind::Ticket).unwrap());
            }
            ids
        })
    };
    let (a, b) = (allocate(root_a), allocate(root_b));
    let mut ids = a.join().unwrap();
    ids.extend(b.join().unwrap());

    assert_eq!(ids.len(), 100);
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 100, "duplicate IDs allocated: {ids:?}");
    // SPEC §4.1: counter is monotonic from 1 — the 100 allocations are
    // exactly 1..=100, proving both no-duplicates and no-lost updates.
    assert_eq!(ids, (1..=100).collect::<Vec<_>>());
}

/// TCK-0002 verifier Run 2 finding 1 (fixed in TCK-0003): two processes
/// racing the FIRST open of a not-yet-migrated database must both succeed.
/// The barrier aligns both threads on the pre-migration window; several
/// rounds over fresh roots keep the race actually exercised, not incidental.
#[test]
fn concurrent_first_open_both_succeed() {
    use std::sync::{Arc, Barrier};

    for round in 0..3 {
        let tmp = tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let barrier = Arc::new(Barrier::new(2));
        let mut handles = Vec::new();
        for _ in 0..2 {
            let barrier = Arc::clone(&barrier);
            let root = root.clone();
            handles.push(thread::spawn(move || {
                barrier.wait(); // both hit Store::open on an unmigrated DB
                Store::open(&root)
            }));
        }
        for (i, handle) in handles.into_iter().enumerate() {
            handle
                .join()
                .unwrap_or_else(|_| panic!("round {round}: opener {i} panicked"))
                .unwrap_or_else(|err| panic!("round {round}: racing opener {i} failed: {err}"));
        }
        // Exactly one migration ran: version 1, seeds present exactly once.
        let store = Store::open(&root).unwrap();
        assert_eq!(
            store.schema_version().unwrap(),
            STORAGE_SCHEMA_VERSION,
            "round {round}"
        );
        assert_eq!(store.list_counters().unwrap().len(), 4, "round {round}");
    }
}

#[test]
fn next_id_starts_at_one_and_counters_are_independent() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    assert_eq!(store.next_id(CounterKind::Ticket).unwrap(), 1);
    assert_eq!(store.next_id(CounterKind::Ticket).unwrap(), 2);
    assert_eq!(store.next_id(CounterKind::Comment).unwrap(), 1);
    assert_eq!(store.next_id(CounterKind::Question).unwrap(), 1);
    assert_eq!(store.next_id(CounterKind::Ticket).unwrap(), 3);
}

// --- SQLite build capabilities ---------------------------------------------

#[test]
fn bundled_sqlite_build_has_fts5() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    store
        .conn()
        .execute_batch(
            "CREATE VIRTUAL TABLE fts_probe USING fts5(content); \
             INSERT INTO fts_probe (content) VALUES ('hello searchable world'); \
             INSERT INTO fts_probe (content) VALUES ('unrelated');",
        )
        .unwrap_or_else(|e| panic!("FTS5 unavailable in the bundled build: {e}"));
    let hits: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM fts_probe WHERE fts_probe MATCH 'searchable'",
            (),
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hits, 1);
}

#[test]
fn wal_sidecars_live_beside_the_db_and_journals_never_leak() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    {
        let store = Store::open(&root).unwrap();
        store.next_id(CounterKind::Ticket).unwrap(); // force a write
        let mode: String = store
            .conn()
            .query_row("PRAGMA journal_mode", (), |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        let ticket_dir = root.join(".ticket");
        assert!(ticket_dir.join("ticket.db").exists());
        assert!(
            ticket_dir.join("ticket.db-wal").exists(),
            "WAL sidecar must sit next to the DB while connected"
        );
    } // dropping the last connection checkpoints and removes the -wal file

    // Project root holds nothing but `.ticket/`; no db artifact lands
    // outside it and no rollback-journal file exists anywhere.
    let mut root_entries: Vec<String> = fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    root_entries.sort();
    assert_eq!(root_entries, vec![".ticket".to_string()]);
    for entry in fs::read_dir(root.join(".ticket")).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(
            name.starts_with("ticket.db"),
            "unexpected file in .ticket/: {name}"
        );
        assert!(!name.contains("-journal"), "leaked journal file: {name}");
    }
}

// --- typed row mapping / serialization --------------------------------------

#[test]
fn ticket_rows_map_fully_onto_the_typed_struct() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    store
        .conn()
        .execute(
            "INSERT INTO tickets (id, num, title, status, theme, release, created_at, \
             modified_at, closed_at, desc_hash, spec_hash, revision, description, spec, \
             deleted_at) VALUES ('TCK-0042', 42, 'Implement the smurf', 'doing', 'storage', 1, \
             '2026-08-24T10:00:00Z', '2026-08-24T12:30:00Z', NULL, 'd1', 's1', 'r9', \
             'The zorglub needs a smurf because…', '## Plan', NULL)",
            (),
        )
        .unwrap();
    let t = store.get_ticket("TCK-0042").unwrap().expect("row exists");
    assert_eq!(
        t,
        Ticket {
            id: "TCK-0042".to_string(),
            was: None,
            num: 42,
            title: "Implement the smurf".to_string(),
            status: "doing".to_string(),
            theme: Some("storage".to_string()),
            release: Some(1),
            card_rank: None,
            created_at: "2026-08-24T10:00:00Z".to_string(),
            modified_at: "2026-08-24T12:30:00Z".to_string(),
            closed_at: None,
            // TCK-0108: a raw insert leaves the stamp NULL → read as modified_at.
            status_changed_at: "2026-08-24T12:30:00Z".to_string(),
            // TCK-0118: a raw insert leaves the history NULL → empty (legacy).
            status_history: Vec::new(),
            desc_hash: "d1".to_string(),
            spec_hash: "s1".to_string(),
            report_hash: ticket::hashes::doc_hash(""),
            revision: "r9".to_string(),
            description: "The zorglub needs a smurf because…".to_string(),
            spec: "## Plan".to_string(),
            report: String::new(),
            deleted_at: None,
            assignee: None,
            claimed_at: None,
            lease: None,
        }
    );
    // Serialize (the later `--json` payloads ride on this).
    let json = serde_json::to_value(&t).unwrap();
    assert_eq!(json["id"], "TCK-0042");
    assert_eq!(json["num"], 42);
    assert_eq!(json["theme"], "storage");
    assert_eq!(json["closed_at"], serde_json::Value::Null);
    assert!(store.get_ticket("TCK-9999").unwrap().is_none());
}

#[test]
fn every_model_struct_serializes_with_its_spec_fields() {
    // The remaining entities have no query helpers yet (their tickets own
    // CRUD); pin that each serializes under its SPEC §4 field names so the
    // `--json` surface can build on them unchanged.
    let comment = Comment {
        id: "c-000123".into(),
        ticket: "TCK-0042".into(),
        date: "2026-08-24T12:00:00Z".into(),
        target: "spec".into(),
        target_revision: "a1b2c3d".into(),
        from_lc: "L3-C1".into(),
        to_lc: "L6-C270".into(),
        src_text: "The cat jumps on the table".into(),
        text: "This contradicts TCK-0007.".into(),
        status: "open".into(),
        drifted: false,
        deleted_at: None,
        actor: None,
    };
    let question = Question {
        id: "q-000045".into(),
        ticket: "TCK-0042".into(),
        date: "2026-08-24T12:00:00Z".into(),
        status: "open".into(),
        question: "Regenerate on every write?".into(),
        answer_date: None,
        answer_text: None,
        revised_at: None,
        was: None,
        asked_by: None,
        answered_by: None,
        resolved_by: None,
        revised_by: None,
        context: None,
        recommended_option: None,
        default_option: None,
        blocking: false,
        multiple: false,
        edited_at: None,
        edited_by: None,
        clarify_at: None,
        clarify_note: None,
        clarify_by: None,
        decided_at: None,
    };
    let suggestion = Suggestion {
        question: "q-000045".into(),
        idx: 0,
        text: "Every write".into(),
        detail: None,
        approved: true,
    };
    let block = BlockLink {
        blocker: "TCK-0031".into(),
        blocked: "TCK-0042".into(),
    };
    let related = RelatedLink {
        a: "TCK-0007".into(),
        b: "TCK-0042".into(),
    };
    let mirror = MirrorState {
        path: "docs/tasks/TCK-0042-Implement_the_smurf/ticket.md".into(),
        hash: "deadbeef".into(),
        generated_at: "2026-08-24T12:30:00Z".into(),
        ticket_revision: "r9".into(),
    };
    let counter = Counter {
        name: "ticket".into(),
        value: 42,
    };

    let v = serde_json::to_value(&comment).unwrap();
    assert_eq!(v["target_revision"], "a1b2c3d");
    assert_eq!(v["from_lc"], "L3-C1");
    assert_eq!(v["drifted"], false);
    let v = serde_json::to_value(&question).unwrap();
    assert_eq!(v["answer_date"], serde_json::Value::Null);
    let v = serde_json::to_value(&suggestion).unwrap();
    assert_eq!(v["approved"], true);
    let v = serde_json::to_value(&block).unwrap();
    assert_eq!(v["blocker"], "TCK-0031");
    let v = serde_json::to_value(&related).unwrap();
    assert_eq!(v["b"], "TCK-0042");
    let v = serde_json::to_value(&mirror).unwrap();
    assert_eq!(v["ticket_revision"], "r9");
    let v = serde_json::to_value(&counter).unwrap();
    assert_eq!(v["value"], 42);
    // Theme serialization is covered by get_theme round-trips above.
}

/// TCK-0134: `mirror_history` keeps the newest generations per file (a
/// repeated hash becomes the newest) and `mirror_meta` round-trips.
#[test]
fn mirror_history_prunes_and_mirror_meta_round_trips() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let keep = ticket::consts::MIRROR_HISTORY_KEEP;
    for n in 0..keep + 5 {
        store
            .mirror_history_record(
                "TCK-ab12",
                "ticket.md",
                &format!("h{n}"),
                "2026-11-14T00:00:00Z",
            )
            .unwrap();
    }
    store
        .mirror_history_record("TCK-ab12", "spec.md", "s0", "2026-11-14T00:00:00Z")
        .unwrap();
    let prior = store.mirror_history_prior("TCK-ab12", "ticket.md").unwrap();
    assert_eq!(prior.len(), keep);
    assert_eq!(prior[0].hash, format!("h{}", keep + 4), "newest first");
    assert!(store
        .mirror_history_find("TCK-ab12", "ticket.md", "h0")
        .unwrap()
        .is_none());
    assert!(store
        .mirror_history_find("TCK-ab12", "ticket.md", "h10")
        .unwrap()
        .is_some());
    // Re-recording an old hash makes it the newest (and keeps it).
    store
        .mirror_history_record("TCK-ab12", "ticket.md", "h10", "2026-11-15T00:00:00Z")
        .unwrap();
    let prior = store.mirror_history_prior("TCK-ab12", "ticket.md").unwrap();
    assert_eq!(prior.len(), keep);
    assert_eq!(prior[0].hash, "h10");
    assert_eq!(prior[0].generated_at, "2026-11-15T00:00:00Z");
    assert_eq!(
        store
            .mirror_history_prior("TCK-ab12", "spec.md")
            .unwrap()
            .len(),
        1
    );
    store.mirror_history_delete_ticket("TCK-ab12").unwrap();
    assert!(store
        .mirror_history_prior("TCK-ab12", "ticket.md")
        .unwrap()
        .is_empty());

    assert_eq!(store.mirror_meta_get("git.reconciled").unwrap(), None);
    store.mirror_meta_set("git.reconciled", "fp-1").unwrap();
    store
        .mirror_meta_set_many(&[
            ("git.checked", Some("fp-2")),
            ("task_dir.mtime_ns", Some("7")),
        ])
        .unwrap();
    assert_eq!(
        store.mirror_meta_get("git.reconciled").unwrap().as_deref(),
        Some("fp-1")
    );
    let all = store.mirror_meta_all().unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all["git.checked"], "fp-2");
    store.mirror_meta_delete("git.checked").unwrap();
    store
        .mirror_meta_set_many(&[("task_dir.mtime_ns", None)])
        .unwrap();
    assert_eq!(store.mirror_meta_all().unwrap().len(), 1);
}

/// The `mirror_meta` rows as stored (no deferred overlay).
fn stored_meta(root: &std::path::Path) -> Vec<(String, String)> {
    let conn = Connection::open(root.join(".ticket/ticket.db")).unwrap();
    let mut stmt = conn
        .prepare("SELECT key, value FROM mirror_meta ORDER BY key")
        .unwrap();
    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
}

/// TCK-5cra: deferred `mirror_meta` writes land with the next COMMIT only.
/// A transaction that rolls back (an import that fails on purpose and
/// becomes a conflict) keeps the queue — a lifted pause must not come
/// back for the rest of the command — and a read transaction
/// (`fts_consistency`) never carries it.
#[test]
fn deferred_mirror_meta_survives_a_rollback_and_lands_with_the_next_commit() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    store.mirror_meta_set("git.pause", "{\"held\":1}").unwrap();
    store.mirror_meta_defer(&[("git.pause", None), ("git.reconciled", Some("h2"))]);

    // A failing write transaction: the collision rolls back.
    let err = store
        .theme_add(ticket::store::NewTheme {
            name: "Core".to_string(),
            slug: Some("core".to_string()),
            description: None,
            color: None,
        })
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert_eq!(
        store.mirror_meta_get("git.pause").unwrap(),
        None,
        "still lifted"
    );
    assert_eq!(
        store.mirror_meta_get("git.reconciled").unwrap().as_deref(),
        Some("h2")
    );
    // A read transaction neither writes nor drops it.
    store.fts_consistency().unwrap();
    assert_eq!(
        stored_meta(tmp.path()),
        vec![("git.pause".to_string(), "{\"held\":1}".to_string())]
    );

    // The next committing write carries it.
    store
        .theme_add(ticket::store::NewTheme {
            name: "Fresh".to_string(),
            slug: None,
            description: None,
            color: None,
        })
        .unwrap();
    assert_eq!(
        stored_meta(tmp.path()),
        vec![("git.reconciled".to_string(), "h2".to_string())]
    );
    // ... once: the queue is empty after the COMMIT.
    store.mirror_meta_set("git.reconciled", "h3").unwrap();
    store
        .theme_add(ticket::store::NewTheme {
            name: "Fresher".to_string(),
            slug: None,
            description: None,
            color: None,
        })
        .unwrap();
    assert_eq!(
        store.mirror_meta_get("git.reconciled").unwrap().as_deref(),
        Some("h3")
    );
}
