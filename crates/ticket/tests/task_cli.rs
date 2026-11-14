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
    let id = lines.next().unwrap();
    assert!(
        ticket::ids::is_hash_id("TCK", id),
        "line 1 is the bare hash ID: {text:?}"
    );
    assert!(text.contains(&format!("# {id} · Implement the smurf      [TODO]")));
    assert!(text.contains("theme: - · release: -"));

    // TCK-0128: random hash ids, distinct per ticket.
    let second = create_one(&registry, &project, "Second");
    let third = create_one(&registry, &project, "Third");
    assert!(ticket::ids::is_hash_id("TCK", &second) && ticket::ids::is_hash_id("TCK", &third));
    assert!(second != id && third != id && second != third);
}

#[test]
fn new_json_envelope_carries_id_and_ticket() {
    let (registry, project) = sandbox("TCK");
    ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "task", "new", "Json born"])
        .assert()
        .code(0)
        .stdout(contains(r#"{"ok":true,"data":{"id":"TCK-"#))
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
    let id = create_one(&registry, &project, "Hash me");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "move", "doing"])
        .assert()
        .code(0);

    let conn = db(&project);
    let row = conn
        .query_row(
            "SELECT id, num, title, status, theme, release, created_at, modified_at, closed_at, \
             desc_hash, spec_hash, revision, description, spec, deleted_at, card_rank, \
             status_changed_at, status_history FROM tickets WHERE id = ?1",
            [&id],
            |r| {
                Ok(Ticket {
                    id: r.get(0)?,
                    was: None,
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
                    assignee: None,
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
        .stdout(contains(" · Flagged      [BACKLOG]"))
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
    let created = ticket(&registry)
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
    let id = String::from_utf8_lossy(&created.get_output().stdout)
        .lines()
        .next()
        .unwrap()
        .to_string();

    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "update"])
        .write_stdin(r#"{"title":"Renamed","status":"done","release":4}"#)
        .assert()
        .code(0)
        .stdout(contains("changed: title: Original -> Renamed"))
        .stdout(contains("changed: status: todo -> done"))
        .stdout(contains("changed: release: 1 -> 4"))
        .stdout(contains("changed: closed: (none) -> "))
        .stdout(contains(format!("# {id} · Renamed      [DONE]")));

    // null clears the optional fields.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "update"])
        .write_stdin(r#"{"theme":null,"release":null}"#)
        .assert()
        .code(0)
        .stdout(contains("changed: release: 4 -> (none)"));

    // JSON envelope: ticket + changed array.
    ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "task", &id, "move", "todo"])
        .assert()
        .code(0)
        .stdout(contains(r#""changed":["status: done -> todo","#))
        .stdout(contains(r#""changed":["status: done -> todo","closed: "#))
        .stdout(contains(r#""ticket":{"#));
}

#[test]
fn update_rejects_unknown_keys_wrong_types_and_empty_stdin() {
    let (registry, project) = sandbox("TCK");
    let id = create_one(&registry, &project, "Guarded");

    // Unknown keys name themselves and point content at desc/spec.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "update"])
        .write_stdin(r#"{"desc":"x","spec":"y"}"#)
        .assert()
        .code(1)
        .stdout(is_empty())
        .stderr(contains("unknown field(s): desc, spec"))
        .stderr(contains("content fields belong to desc/spec commands"));

    // Wrong types.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "update"])
        .write_stdin(r#"{"title":5}"#)
        .assert()
        .code(1)
        .stderr(contains("field \"title\" must be a string, got an integer"));
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "update"])
        .write_stdin(r#"{"release":"2"}"#)
        .assert()
        .code(1)
        .stderr(contains("must be an integer or null"));
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "update"])
        .write_stdin(r#"{"title":null}"#)
        .assert()
        .code(1)
        .stderr(contains("title cannot be null"));

    // Empty stdin is an explicit error, not a no-op.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "update"])
        .write_stdin("")
        .assert()
        .code(1)
        .stderr(contains("empty patch"));

    // Nothing above wrote anything.
    let conn = db(&project);
    let title: String = conn
        .query_row(
            &format!("SELECT title FROM tickets WHERE id = '{id}'"),
            (),
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(title, "Guarded");
}

#[test]
fn move_rejects_unknown_status_and_updates() {
    let (registry, project) = sandbox("TCK");
    let id = create_one(&registry, &project, "Mover");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "move", "bogus"])
        .assert()
        .code(1)
        .stderr(contains("invalid status \"bogus\""));
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "move", "doing"])
        .assert()
        .code(0)
        .stdout(contains("changed: status: todo -> doing"))
        .stdout(contains("[DOING]"));
}

// --- show / edit --------------------------------------------------------------------

#[test]
fn bare_task_id_shows_and_post_id_json_flag_reaches_the_envelope() {
    let (registry, project) = sandbox("TCK");
    let id = create_one(&registry, &project, "Show me");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id])
        .assert()
        .code(0)
        .stdout(contains(format!("# {id} · Show me      [TODO]")))
        .stdout(contains("## Description"))
        .stdout(contains("(no description)"))
        .stdout(contains("open questions: 0 · open comments: 0"));
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "--json"])
        .assert()
        .code(0)
        .stdout(contains(r#"{"ok":true,"data":{"#))
        .stdout(contains(r#""deleted":false"#));

    // Unknown ticket.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "TCK-zzzz"])
        .assert()
        .code(1)
        .stderr(contains("ticket TCK-zzzz not found"));
}

#[test]
fn edit_outside_a_tty_exits_2_with_a_desc_set_hint() {
    let (registry, project) = sandbox("TCK");
    let id = create_one(&registry, &project, "Editable");
    // assert_cmd runs the child with stdin not a TTY.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "edit"])
        .assert()
        .code(2)
        .stdout(is_empty())
        .stderr(contains("needs an interactive terminal"))
        .stderr(contains("desc set"));
    // JSON envelope on the error path still carries the invalid code.
    ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "task", &id, "edit"])
        .assert()
        .code(2)
        .stdout(contains(r#""code":"invalid""#))
        .stdout(contains("desc set"));
}

// --- delete / restore / purge ---------------------------------------------------------

#[test]
fn delete_restore_roundtrip_returns_the_exact_prior_output() {
    let (registry, project) = sandbox("TCK");
    let id = create_one(&registry, &project, "Keep me");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "move", "doing"])
        .assert()
        .code(0);

    let show = |extra: &[&str]| {
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", &id])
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
        .args(["task", &id, "delete"])
        .assert()
        .code(0)
        .stdout(contains(format!("deleted {id} · Keep me")))
        .stdout(contains("deleted: "))
        .stdout(contains("changed: deleted: (none) -> "));

    // Deleted tickets show with a DELETED banner.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id])
        .assert()
        .code(0)
        .stdout(contains("[DELETED]"));

    // Double delete errors.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "delete"])
        .assert()
        .code(1)
        .stderr(contains("already deleted"));

    // Restore → show output byte-identical to before the delete.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "restore"])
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
        .args(["task", &id, "restore"])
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
    // The purged ticket is gone; its id is never reissued.
    let next = create_one(&registry, &project, "After purge");
    assert!(next != id && next != other);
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
    assert!(
        ids.iter().all(|id| ticket::ids::is_hash_id("TCK", id)),
        "{ids:?}"
    );
    // The local sequence is still exactly 1..=4 under concurrency.
    let conn = db(&project);
    let nums: Vec<i64> = conn
        .prepare("SELECT num FROM tickets ORDER BY num")
        .unwrap()
        .query_map((), |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        nums,
        vec![1, 2, 3, 4],
        "local num sequence under concurrency"
    );
}

// --- TCK-0128: the legacy-id alias matrix ------------------------------------------------

/// A hermetic world holding a MIGRATED project: legacy `TST-0001..0003`
/// directories adopted by `sync`, committed, then `ticket migrate ids`.
/// Returns the world plus the `old → new` map from the migration's JSON.
struct Migrated {
    home: TempDir,
    registry: TempDir,
    project: TempDir,
    map: std::collections::HashMap<String, String>,
}

impl Migrated {
    fn cmd(&self) -> Command {
        let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
        cmd.current_dir(self.project.path())
            .env("HOME", self.home.path())
            .env(
                "TICKET_REGISTRY",
                self.registry.path().join("projects.toml"),
            )
            .env("TICKET_EMBED_MODELS_DIR", self.home.path().join("models"))
            .env_remove("TICKET_PROJECT")
            .env_remove("TICKET_WORKTREE");
        cmd
    }

    /// Run with argv, exit `code`, return (stdout, stderr).
    fn run(&self, args: &[&str], stdin: Option<&str>, code: i32) -> (String, String) {
        let mut cmd = self.cmd();
        cmd.args(args);
        if let Some(stdin) = stdin {
            cmd.write_stdin(stdin);
        }
        let out = cmd.assert().code(code).get_output().clone();
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    fn new_id(&self, old: &str) -> &str {
        &self.map[old]
    }
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn migrated_world() -> Migrated {
    let home = tempdir().unwrap();
    let registry = tempdir().unwrap();
    let project = tempdir().unwrap();
    let root = project.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "test@example.invalid"]);
    git(root, &["config", "user.name", "Test"]);
    std::fs::write(root.join(".gitignore"), "/.ticket/*.db*\n").unwrap();
    let mut world = Migrated {
        home,
        registry,
        project,
        map: Default::default(),
    };
    world.run(&["init", "TST"], None, 0);
    for (n, title, status) in [
        (1, "Alpha", "todo"),
        (2, "Beta", "todo"),
        (3, "Gamma", "backlog"),
    ] {
        let dir = world
            .project
            .path()
            .join(format!("docs/tasks/TST-000{n}-{title}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("ticket.md"),
            format!(
                "---\nid: TST-000{n}\ntitle: {title}\nstatus: {status}\ntheme:\nrelease:\n\
                 created: 2026-01-0{n}T00:00:00Z\nmodified: 2026-01-0{n}T00:00:00Z\nclosed:\n\
                 revision: x\nblocks: []\nrelated: []\n---\n\n# Description\n\nSee TST-0001.\n"
            ),
        )
        .unwrap();
    }
    world.run(&["sync"], None, 0);
    git(world.project.path(), &["add", "-A"]);
    git(world.project.path(), &["commit", "-qm", "legacy"]);
    let (stdout, stderr) = world.run(&["--json", "migrate", "ids"], None, 0);
    let body: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|err| {
        panic!("migrate json: {err}\n{stdout}\n{stderr}");
    });
    for pair in body["data"]["projects"][0]["map"].as_array().expect("map") {
        world.map.insert(
            pair["old"].as_str().unwrap().to_string(),
            pair["new"].as_str().unwrap().to_string(),
        );
    }
    assert_eq!(world.map.len(), 3, "{stdout}");
    world
}

/// Every per-ticket surface accepts the legacy id (any case) and answers
/// with the canonical hash id.
#[test]
fn legacy_ids_resolve_on_every_cli_surface() {
    let w = migrated_world();
    let n1 = w.new_id("TST-0001").to_string();
    let n2 = w.new_id("TST-0002").to_string();
    let n3 = w.new_id("TST-0003").to_string();
    for id in [&n1, &n2, &n3] {
        assert!(ticket::ids::is_hash_id("TST", id), "{id}");
    }

    // show: canonical header + the `was` segment; JSON carries `was`.
    let (out, _) = w.run(&["task", "TST-0001"], None, 0);
    assert!(out.starts_with(&format!("# {n1} · Alpha")), "{out}");
    assert!(out.contains(" · was TST-0001\n"), "{out}");
    assert!(
        out.contains(&format!("See {n1}.")),
        "mention rewritten: {out}"
    );
    let (out, _) = w.run(&["--json", "task", "tst-0001"], None, 0);
    let body: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(body["data"]["ticket"]["id"], n1.as_str());
    assert_eq!(body["data"]["ticket"]["was"], "TST-0001");
    // The hash id in any case, too.
    let (out, _) = w.run(&["task", &n1.to_ascii_uppercase()], None, 0);
    assert!(out.starts_with(&format!("# {n1} ·")), "{out}");

    // update (incl. a legacy position target) and move.
    let (out, _) = w.run(
        &["task", "TST-0001", "update"],
        Some(r#"{"title":"Alpha two","position":{"after":"TST-0002"}}"#),
        0,
    );
    assert!(out.contains(&format!("# {n1} · Alpha two")), "{out}");
    let (out, _) = w.run(&["order", "todo"], None, 0);
    let p2 = out.find(&n2).expect("n2 listed");
    let p1 = out.find(&n1).expect("n1 listed");
    assert!(p2 < p1, "positioned after TST-0002: {out}");
    let (out, _) = w.run(&["task", "TST-0001", "move", "doing"], None, 0);
    assert!(
        out.contains(&format!("# {n1} · Alpha two      [DOING]")),
        "{out}"
    );
    w.run(&["task", "TST-0001", "move", "todo"], None, 0);

    // edit outside a TTY: exit 2, the hint names the canonical id.
    let (_, err) = w.run(&["task", "TST-0001", "edit"], None, 2);
    assert!(err.contains(&format!("ticket task {n1} desc set")), "{err}");

    // desc / spec get|set|append.
    w.run(&["task", "TST-0001", "desc", "set"], Some("Body one.\n"), 0);
    w.run(
        &["task", "TST-0001", "desc", "append"],
        Some("Body two.\n"),
        0,
    );
    let (out, _) = w.run(&["task", "TST-0001", "desc", "get"], None, 0);
    assert_eq!(out, "Body one.\n\nBody two.\n");
    w.run(&["task", "TST-0001", "spec", "set"], Some("Spec.\n"), 0);
    w.run(&["task", "TST-0001", "spec", "append"], Some("More.\n"), 0);
    let (out, _) = w.run(&["task", "tst-0001", "spec"], None, 0);
    assert_eq!(out, "Spec.\n\nMore.\n");

    // comments + questions.
    let (added, _) = w.run(
        &[
            "task", "TST-0001", "comment", "add", "--target", "desc", "--from", "L1-C1", "--to",
            "L1-C4",
        ],
        Some("a note"),
        0,
    );
    // TCK-0131: the random comment id leads the add output.
    let cid = added.lines().next().unwrap().to_string();
    assert!(ticket::discussion::is_hash_id(&cid), "{added}");
    let (out, _) = w.run(&["task", "TST-0001", "comment", "list"], None, 0);
    assert!(out.contains(&cid), "{out}");
    let (out, _) = w.run(
        &["task", "TST-0001", "question", "add"],
        Some("{\"question\":\"A or B?\"}\n"),
        0,
    );
    assert!(out.contains(&n1), "{out}");
    let (out, _) = w.run(&["task", "TST-0001", "question", "list"], None, 0);
    assert!(out.contains("A or B?"), "{out}");

    // links with a legacy OTHER-ID; the links view by legacy id.
    w.run(
        &["task", "TST-0001", "link", "add", "blocks", "TST-0002"],
        None,
        0,
    );
    let (out, _) = w.run(&["task", "TST-0002", "links"], None, 0);
    assert!(out.contains(&format!("blocked-by:  {n1}")), "{out}");

    // assets.
    w.run(
        &[
            "task", "TST-0001", "asset", "add", "-", "--name", "note.txt",
        ],
        Some("bytes"),
        0,
    );
    let (out, _) = w.run(&["task", "TST-0001", "asset", "list"], None, 0);
    assert!(out.contains("note.txt"), "{out}");

    // brief.
    let (out, _) = w.run(&["task", "TST-0001", "brief"], None, 0);
    assert!(out.starts_with(&format!("# Brief · {n1}")), "{out}");

    // --parent on new and list.
    let (out, _) = w.run(&["task", "new", "Child", "--parent", "TST-0003"], None, 0);
    let child = out.lines().next().unwrap().to_string();
    let (out, _) = w.run(&["list", "--parent", "tst-0003"], None, 0);
    assert!(out.contains(&child), "{out}");
    let (out, _) = w.run(&["--json", "task", &child], None, 0);
    let body: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(body["data"]["parent"]["id"], n3.as_str());

    // order set with legacy ids, then next.
    let (out, _) = w.run(&["order", "todo", "set"], Some("TST-0002\n- tst-0001\n"), 0);
    let p2 = out.find(&n2).expect("n2");
    let p1 = out.find(&n1).expect("n1");
    assert!(p2 < p1, "{out}");
    // TST-0002 is blocked by TST-0001 (open): next skips it.
    let (out, err) = w.run(&["next"], None, 0);
    assert!(out.starts_with(&format!("# {n1} ·")), "{out}");
    assert!(
        err.contains(&format!("skipped {n2}: blocked by {n1}")),
        "{err}"
    );

    // delete / restore.
    let (out, _) = w.run(&["task", "TST-0002", "delete"], None, 0);
    assert!(out.contains(&format!("deleted {n2}")), "{out}");
    w.run(&["task", "TST-0002", "restore"], None, 0);

    // sync's `<ID>:` form resolves too (no conflict here: the error names
    // the canonical spec it looked for).
    let (_, err) = w.run(&["sync", "--keep-db", "TST-0001:*"], None, 1);
    assert!(err.contains(&format!("'{n1}:*'")), "{err}");

    // An unknown legacy id stays NotFound under its own name.
    let (_, err) = w.run(&["task", "TST-0099"], None, 1);
    assert!(err.contains("ticket TST-0099 not found"), "{err}");

    // `similar` resolves the alias too (feature builds only).
    if cfg!(feature = "embeddings") {
        let (_, err) = w.run(&["similar", "TST-0001"], None, 1);
        assert!(!err.contains("TST-0001 not found"), "{err}");
    }
}

/// `list --sort created` orders by (created_at, id); the pre-TCK-0128
/// `--sort num` spelling stays accepted (hidden alias).
#[test]
fn list_sort_created_orders_by_creation_and_num_is_an_alias() {
    let w = migrated_world();
    let (created, _) = w.run(&["list", "--all", "--sort", "created"], None, 0);
    let (num, _) = w.run(&["list", "--all", "--sort", "num"], None, 0);
    assert_eq!(created, num, "num is an alias of created");
    let positions: Vec<usize> = ["TST-0001", "TST-0002", "TST-0003"]
        .iter()
        .map(|old| created.find(w.new_id(old)).expect("listed"))
        .collect();
    assert!(
        positions[0] < positions[1] && positions[1] < positions[2],
        "created_at order: {created}"
    );
    let (help, _) = w.run(&["list", "--help"], None, 0);
    assert!(help.contains("created (creation order)"), "{help}");
    assert!(
        !help.contains("[possible values: board, created, num]"),
        "{help}"
    );
}
