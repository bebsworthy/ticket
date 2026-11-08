//! TCK-0004 end-to-end tests through the real binary (real exit codes).
//! Hermeticity: `$TICKET_REGISTRY` pointed at a tempdir (child-process env),
//! commands run inside tempdir projects; the real home registry is never
//! touched. Where dependents (comments/questions/links) are needed before
//! their tickets land, they are seeded with raw SQL on the project database
//! — the same convention tests/store.rs uses for constraint probes.

use assert_cmd::Command;
use predicates::str::{contains, is_empty};
use rusqlite::{params, Connection};
use tempfile::{tempdir, TempDir};

use ticket::hashes::{doc_hash, revision};
use ticket::model::Ticket;

fn ticket(registry: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
    cmd.env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        .env_remove("TICKET_PROJECT");
    cmd
}

/// Fresh registry tempdir + initialized project; returns (registry, project).
fn sandbox(shortcode: &str) -> (TempDir, TempDir) {
    let registry = tempdir().unwrap();
    let project = tempdir().unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["init", shortcode])
        .assert()
        .code(0);
    (registry, project)
}

fn db(project: &TempDir) -> Connection {
    Connection::open(project.path().join(".ticket").join("ticket.db")).unwrap()
}

fn create_one(registry: &TempDir, project: &TempDir, title: &str) -> String {
    let out = ticket(registry)
        .current_dir(project.path())
        .args(["task", "new", title])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(out).expect("utf8 stdout");
    text.lines()
        .next()
        .unwrap_or_else(|| panic!("task new printed no ID line: {text:?}"))
        .to_string()
}

/// Seed dependents for <id> (their CLIs land in TCK-0007/0013/0015; the
/// purge cascade needs real rows).
fn seed_dependents(project: &TempDir, id: &str, other: &str) {
    let conn = db(project);
    conn.execute(
        "INSERT INTO comments (id, ticket, date, target, target_revision, from_lc, to_lc, \
         src_text, text, status) VALUES ('c-000001', ?1, '2026-08-24T00:00:00Z', 'desc', 'r', \
         'L1-C1', 'L2-C1', 'quoted', 'comment body', 'open')",
        params![id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO questions (id, ticket, date, status, question) VALUES ('q-000001', ?1, \
         '2026-08-24T00:00:00Z', 'open', 'A or B?')",
        params![id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO suggestions (question, idx, text, approved) VALUES ('q-000001', 0, 'A', 0)",
        (),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO blocks (blocker, blocked) VALUES (?1, ?2)",
        params![other, id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO related (a, b) VALUES (?1, ?2)",
        params![id, other],
    )
    .unwrap();
}

fn table_count(project: &TempDir, table: &str) -> i64 {
    let conn = db(project);
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), (), |r| r.get(0))
        .unwrap()
}

// --- new ------------------------------------------------------------------------

#[test]
fn new_prints_the_bare_id_alone_on_stdout_line_1() {
    let (registry, project) = sandbox("TCK");
    let out = ticket(&registry)
        .current_dir(project.path())
        .args(["task", "new", "Implement the smurf"])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(out).unwrap();
    let mut lines = text.split('\n');
    assert_eq!(
        lines.next(),
        Some("TCK-0001"),
        "line 1 is the bare ID: {text:?}"
    );
    assert!(text.contains("# TCK-0001 · Implement the smurf      [TODO]"));
    assert!(text.contains("theme: - · release: -"));

    // Sequential ids from 0001 per project.
    assert_eq!(create_one(&registry, &project, "Second"), "TCK-0002");
    assert_eq!(create_one(&registry, &project, "Third"), "TCK-0003");
}

#[test]
fn new_json_envelope_carries_id_and_ticket() {
    let (registry, project) = sandbox("TCK");
    ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "task", "new", "Json born"])
        .assert()
        .code(0)
        .stdout(contains(r#"{"ok":true,"data":{"id":"TCK-0001""#))
        .stdout(contains(r#""ticket":{"#))
        .stdout(contains(r#""title":"Json born""#))
        .stdout(contains(r#""status":"todo""#))
        // Real hashes (TCK-0005): a fresh ticket's documents are empty.
        .stdout(contains(format!(r#""desc_hash":"{}""#, doc_hash(""))));
}

#[test]
fn binary_write_paths_persist_hashes_matching_recomputation() {
    // `task new` + `move` through the real binary, then the DB row is
    // re-checked against independently recomputed values (the public
    // functions). The edit/description write path is the same store
    // function, covered store-level in tests/hashes.rs.
    let (registry, project) = sandbox("TCK");
    create_one(&registry, &project, "Hash me");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "move", "doing"])
        .assert()
        .code(0);

    let conn = db(&project);
    let row = conn
        .query_row(
            "SELECT id, num, title, status, theme, release, created_at, modified_at, closed_at, \
             desc_hash, spec_hash, revision, description, spec, deleted_at, card_rank, \
             status_changed_at, status_history FROM tickets WHERE id = 'TCK-0001'",
            (),
            |r| {
                Ok(Ticket {
                    id: r.get(0)?,
                    num: r.get(1)?,
                    title: r.get(2)?,
                    status: r.get(3)?,
                    theme: r.get(4)?,
                    release: r.get(5)?,
                    card_rank: r.get(15)?,
                    created_at: r.get(6)?,
                    modified_at: r.get(7)?,
                    closed_at: r.get(8)?,
                    status_changed_at: r.get(16)?,
                    status_history: ticket::model::decode_status_history(
                        r.get::<_, Option<String>>(17)?.as_deref(),
                    ),
                    desc_hash: r.get(9)?,
                    spec_hash: r.get(10)?,
                    revision: r.get(11)?,
                    description: r.get(12)?,
                    spec: r.get(13)?,
                    deleted_at: r.get(14)?,
                })
            },
        )
        .unwrap();
    // The sentinel is gone; each column equals the recomputation.
    assert_ne!(row.desc_hash, "pending:tck-0005");
    assert_eq!(row.desc_hash, doc_hash(&row.description));
    assert_eq!(row.spec_hash, doc_hash(&row.spec));
    assert_eq!(row.revision, revision(&row));
}

#[test]
fn new_honors_flags_and_rejects_unknown_status_or_theme() {
    let (registry, project) = sandbox("TCK");
    ticket(&registry)
        .current_dir(project.path())
        .args([
            "task",
            "new",
            "Flagged",
            "--status",
            "backlog",
            "--theme",
            "cli",
            "--release",
            "2",
        ])
        .assert()
        .code(0)
        .stdout(contains("# TCK-0001 · Flagged      [BACKLOG]"))
        .stdout(contains("theme: cli · release: 2"));

    // Invalid status → Invalid, exit 1, nothing written.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "new", "Bad status", "--status", "Doing"])
        .assert()
        .code(1)
        .stdout(is_empty())
        .stderr(contains("invalid status \"Doing\""))
        .stderr(contains("idea|backlog|todo|doing|done|canceled"));
    // Unknown theme likewise.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "new", "Bad theme", "--theme", "no-such"])
        .assert()
        .code(1)
        .stderr(contains("unknown theme"));
    assert_eq!(
        table_count(&project, "tickets"),
        1,
        "failed creates wrote nothing"
    );
    // JSON envelope on the error path.
    ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "task", "new", "Bad status", "--status", "bogus"])
        .assert()
        .code(1)
        .stdout(contains(r#""code":"invalid""#))
        .stderr(is_empty());
}

// --- update / move ----------------------------------------------------------------

#[test]
fn update_reads_a_merge_patch_from_stdin_and_prints_changed_lines() {
    let (registry, project) = sandbox("TCK");
    ticket(&registry)
        .current_dir(project.path())
        .args([
            "task",
            "new",
            "Original",
            "--theme",
            "cli",
            "--release",
            "1",
        ])
        .assert()
        .code(0);

    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "update"])
        .write_stdin(r#"{"title":"Renamed","status":"done","release":4}"#)
        .assert()
        .code(0)
        .stdout(contains("changed: title: Original -> Renamed"))
        .stdout(contains("changed: status: todo -> done"))
        .stdout(contains("changed: release: 1 -> 4"))
        .stdout(contains("changed: closed: (none) -> "))
        .stdout(contains("# TCK-0001 · Renamed      [DONE]"));

    // null clears the optional fields.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "update"])
        .write_stdin(r#"{"theme":null,"release":null}"#)
        .assert()
        .code(0)
        .stdout(contains("changed: release: 4 -> (none)"));

    // JSON envelope: ticket + changed array.
    ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "task", "TCK-0001", "move", "todo"])
        .assert()
        .code(0)
        .stdout(contains(r#""changed":["status: done -> todo","#))
        .stdout(contains(r#""changed":["status: done -> todo","closed: "#))
        .stdout(contains(r#""ticket":{"#));
}

#[test]
fn update_rejects_unknown_keys_wrong_types_and_empty_stdin() {
    let (registry, project) = sandbox("TCK");
    create_one(&registry, &project, "Guarded");

    // Unknown keys name themselves and point content at desc/spec.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "update"])
        .write_stdin(r#"{"desc":"x","spec":"y"}"#)
        .assert()
        .code(1)
        .stdout(is_empty())
        .stderr(contains("unknown field(s): desc, spec"))
        .stderr(contains("content fields belong to desc/spec commands"));

    // Wrong types.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "update"])
        .write_stdin(r#"{"title":5}"#)
        .assert()
        .code(1)
        .stderr(contains("field \"title\" must be a string, got an integer"));
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "update"])
        .write_stdin(r#"{"release":"2"}"#)
        .assert()
        .code(1)
        .stderr(contains("must be an integer or null"));
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "update"])
        .write_stdin(r#"{"title":null}"#)
        .assert()
        .code(1)
        .stderr(contains("title cannot be null"));

    // Empty stdin is an explicit error, not a no-op.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "update"])
        .write_stdin("")
        .assert()
        .code(1)
        .stderr(contains("empty patch"));

    // Nothing above wrote anything.
    let conn = db(&project);
    let title: String = conn
        .query_row("SELECT title FROM tickets WHERE id = 'TCK-0001'", (), |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(title, "Guarded");
}

#[test]
fn move_rejects_unknown_status_and_updates() {
    let (registry, project) = sandbox("TCK");
    create_one(&registry, &project, "Mover");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "move", "bogus"])
        .assert()
        .code(1)
        .stderr(contains("invalid status \"bogus\""));
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "move", "doing"])
        .assert()
        .code(0)
        .stdout(contains("changed: status: todo -> doing"))
        .stdout(contains("[DOING]"));
}

// --- show / edit --------------------------------------------------------------------

#[test]
fn bare_task_id_shows_and_post_id_json_flag_reaches_the_envelope() {
    let (registry, project) = sandbox("TCK");
    create_one(&registry, &project, "Show me");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001"])
        .assert()
        .code(0)
        .stdout(contains("# TCK-0001 · Show me      [TODO]"))
        .stdout(contains("## Description"))
        .stdout(contains("(no description)"))
        .stdout(contains("open questions: 0 · open comments: 0"));
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "--json"])
        .assert()
        .code(0)
        .stdout(contains(r#"{"ok":true,"data":{"#))
        .stdout(contains(r#""deleted":false"#));

    // Unknown ticket.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-9999"])
        .assert()
        .code(1)
        .stderr(contains("ticket TCK-9999 not found"));
}

#[test]
fn edit_outside_a_tty_exits_2_with_a_desc_set_hint() {
    let (registry, project) = sandbox("TCK");
    create_one(&registry, &project, "Editable");
    // assert_cmd runs the child with stdin not a TTY.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "edit"])
        .assert()
        .code(2)
        .stdout(is_empty())
        .stderr(contains("needs an interactive terminal"))
        .stderr(contains("desc set"));
    // JSON envelope on the error path still carries the invalid code.
    ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "task", "TCK-0001", "edit"])
        .assert()
        .code(2)
        .stdout(contains(r#""code":"invalid""#))
        .stdout(contains("desc set"));
}

// --- delete / restore / purge ---------------------------------------------------------

#[test]
fn delete_restore_roundtrip_returns_the_exact_prior_output() {
    let (registry, project) = sandbox("TCK");
    create_one(&registry, &project, "Keep me");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "move", "doing"])
        .assert()
        .code(0);

    let show = |extra: &[&str]| {
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", "TCK-0001"])
            .args(extra)
            .assert()
            .code(0)
            .get_output()
            .stdout
            .clone()
    };
    let before = show(&[]);

    // Soft delete: tombstone summary.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "delete"])
        .assert()
        .code(0)
        .stdout(contains("deleted TCK-0001 · Keep me"))
        .stdout(contains("deleted: "))
        .stdout(contains("changed: deleted: (none) -> "));

    // Deleted tickets show with a DELETED banner.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001"])
        .assert()
        .code(0)
        .stdout(contains("[DELETED]"));

    // Double delete errors.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "delete"])
        .assert()
        .code(1)
        .stderr(contains("already deleted"));

    // Restore → show output byte-identical to before the delete.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "restore"])
        .assert()
        .code(0)
        .stdout(contains("changed: deleted: "))
        .stdout(contains(" -> (none)"));
    let after = show(&[]);
    assert_eq!(
        String::from_utf8(before).unwrap(),
        String::from_utf8(after).unwrap(),
        "restore must return the exact prior state"
    );

    // Restore of a live ticket errors (idempotent-error semantics).
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-0001", "restore"])
        .assert()
        .code(1)
        .stderr(contains("not deleted"));
}

#[test]
fn purge_requires_tty_confirmation_or_yes_purge_and_cascades() {
    let (registry, project) = sandbox("TCK");
    let id = create_one(&registry, &project, "Doomed");
    let other = create_one(&registry, &project, "Survivor");
    seed_dependents(&project, &id, &other);

    // Non-TTY without --yes-purge: never prompts; exit 1 with the hint.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "delete", "--purge"])
        .assert()
        .code(1)
        .stdout(is_empty())
        .stderr(contains("--yes-purge"));
    assert_eq!(table_count(&project, "tickets"), 2, "nothing purged yet");

    // --yes-purge skips the confirmation for scripts and cascades.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "delete", "--purge", "--yes-purge"])
        .assert()
        .code(0)
        .stdout(contains(format!("purged {id}")))
        .stdout(contains(
            "removed 1 comments, 1 questions, 1 suggestions, 2 links",
        ));
    assert_eq!(table_count(&project, "tickets"), 1);
    assert_eq!(table_count(&project, "comments"), 0);
    assert_eq!(table_count(&project, "questions"), 0);
    assert_eq!(table_count(&project, "suggestions"), 0);
    assert_eq!(table_count(&project, "blocks"), 0);
    assert_eq!(table_count(&project, "related"), 0);
    // The purged ticket is gone; the number is never reused.
    let next = create_one(&registry, &project, "After purge");
    assert_eq!(next, "TCK-0003");
    // Purging again: not found.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "delete", "--purge", "--yes-purge"])
        .assert()
        .code(1)
        .stderr(contains("not found"));
    // --yes-purge without --purge is a clap usage error (exit 2).
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &other, "delete", "--yes-purge"])
        .assert()
        .code(2)
        .stderr(contains("--purge"));
}

// --- concurrency ------------------------------------------------------------------------

#[test]
fn concurrent_task_new_processes_allocate_unique_ids() {
    let (registry, project) = sandbox("TCK");
    let bin = env!("CARGO_BIN_EXE_ticket");
    let reg = registry.path().join("projects.toml");
    let spawn = |prefix: &'static str| {
        let dir = project.path().to_path_buf();
        let reg = reg.clone();
        std::thread::spawn(move || {
            let output = std::process::Command::new(bin)
                .args(["task", "new", prefix])
                .current_dir(&dir)
                .env("TICKET_REGISTRY", &reg)
                .env_remove("TICKET_PROJECT")
                .output()
                .expect("spawn ticket task new");
            assert!(output.status.success(), "process failed: {prefix}");
            String::from_utf8(output.stdout)
                .unwrap()
                .lines()
                .next()
                .unwrap()
                .to_string()
        })
    };
    let mut ids = Vec::new();
    for _ in 0..2 {
        // Interleave: two rounds of two racing processes each.
        let a = spawn("from-a");
        let b = spawn("from-b");
        ids.push(a.join().unwrap());
        ids.push(b.join().unwrap());
    }
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 4, "duplicate ids under concurrency: {ids:?}");
    assert_eq!(
        ids,
        vec!["TCK-0001", "TCK-0002", "TCK-0003", "TCK-0004"],
        "allocation must be exactly sequential under concurrency"
    );
}
