//! TCK-0017 tests through the real binary: the acceptance flow (hand edit
//! of the description in ticket.md → any CLI op → edit imported, reported
//! on stderr as a `note:` line, file regenerated canonically, idempotent
//! second run clean), frontmatter imports with validation (invalid theme →
//! conflict, original file preserved), the both-sides-changed conflict,
//! sync's exit codes (0 imports/adoptions only · 2 any conflict), the JSON
//! arrays, adoption through the binary, and the help-wording fix.

use assert_cmd::Command;
use predicates::str::{contains, is_match};
use rusqlite::Connection;
use tempfile::{tempdir, TempDir};

fn ticket(registry: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
    cmd.env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        // TCK-0137: hermetic actor (no developer git identity).
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("TICKET_ACTOR")
        .env_remove("TICKET_PROJECT")
        .env_remove("TICKET_TEST_POISON_MIRROR");
    cmd
}

/// Fresh registry + initialized project.
fn sandbox() -> (TempDir, TempDir) {
    let registry = tempdir().unwrap();
    let project = tempdir().unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["init", "TCK"])
        .assert()
        .code(0);
    (registry, project)
}

fn new_ticket(registry: &TempDir, project: &TempDir, title: &str) -> String {
    let out = ticket(registry)
        .current_dir(project.path())
        .args(["task", "new", title])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    String::from_utf8(out)
        .expect("utf8")
        .lines()
        .next()
        .expect("id line")
        .to_string()
}

fn task_dir(project: &TempDir) -> std::path::PathBuf {
    project.path().join("docs/tasks")
}

/// The single `<id>-*` mirror directory.
fn owned_dir(project: &TempDir, id: &str) -> std::path::PathBuf {
    let prefix = format!("{id}-");
    let mut names: Vec<String> = std::fs::read_dir(task_dir(project))
        .expect("read task dir")
        .flatten()
        .filter(|entry| {
            entry.file_name().to_string_lossy().starts_with(&prefix) && entry.path().is_dir()
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 1, "one dir for {id}: {names:?}");
    task_dir(project).join(&names[0])
}

fn db(project: &TempDir) -> Connection {
    Connection::open(project.path().join(".ticket").join("ticket.db")).unwrap()
}

fn ticket_column(project: &TempDir, id: &str, column: &str) -> String {
    db(project)
        .query_row(
            &format!("SELECT COALESCE(CAST({column} AS TEXT), '') FROM tickets WHERE id = ?1"),
            [id],
            |row| row.get(0),
        )
        .unwrap()
}

/// Replace the description block of a rendered ticket.md.
fn edit_description(project: &TempDir, id: &str, description: &str) {
    let dir = owned_dir(project, id);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    let (front, _) = text
        .split_once("\n# Description\n")
        .expect("description heading");
    std::fs::write(
        dir.join("ticket.md"),
        format!("{front}\n# Description\n\n{description}"),
    )
    .unwrap();
}

/// Rewrite one frontmatter scalar of a rendered ticket.md.
fn edit_field(project: &TempDir, id: &str, field: &str, value: &str) {
    let dir = owned_dir(project, id);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    let edited = text
        .lines()
        .map(|line| {
            if line.starts_with(&format!("{field}:")) {
                format!("{field}: {value}")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(dir.join("ticket.md"), format!("{edited}\n")).unwrap();
}

// --- the acceptance flow -------------------------------------------------------------

/// Hand edit of description in ticket.md, then any CLI op → edit imported
/// (reported in output), file regenerated canonically, idempotent second
/// run clean. Exit 0 — an import is a success.
#[test]
fn hand_edited_description_imports_on_the_next_cli_op() {
    let (registry, project) = sandbox();
    let id = new_ticket(&registry, &project, "Acceptance carrier");
    edit_description(&project, &id, "Hand-written description.\nSecond line.\n");

    let dir = owned_dir(&project, &id);
    let mut cmd = ticket(&registry);
    cmd.current_dir(project.path())
        .args(["task", &id, "move", "doing"])
        .assert()
        .code(0)
        .stderr(contains(format!(
            "note: imported: docs/tasks/{id}-Acceptance_Carrier/ticket.md · desc 0→2 lines"
        )))
        .stdout(contains("doing")); // the move's own output is untouched

    // The DB absorbed the edit; the file is canonical again.
    let desc: String = db(&project)
        .query_row(
            "SELECT description FROM tickets WHERE id = ?1",
            [&id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(desc, "Hand-written description.\nSecond line.\n");
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(text.contains("Hand-written description."));
    assert!(text.contains("status: doing"));

    // Idempotence: the second run is clean and silent.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "move", "todo"])
        .assert()
        .code(0);
    ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0)
        .stdout("sync audit · TCK\n  conflicts: 0 · missing: 0 · extra: 0 · clean: 1\n");
}

/// JSON mode on the single-op path: ok:true, `data.notes` carries the
/// import line, no `warnings`, exit 0.
#[test]
fn json_single_op_import_rides_data_notes_exit_0() {
    let (registry, project) = sandbox();
    let id = new_ticket(&registry, &project, "Json import");
    edit_description(&project, &id, "Json-visible description.\n");

    let output = ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "task", &id, "move", "doing"])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let envelope: serde_json::Value = serde_json::from_slice(&output).expect("envelope");
    assert_eq!(envelope["ok"], serde_json::Value::Bool(true));
    let data = &envelope["data"];
    assert_eq!(data["ticket"]["status"], "doing");
    assert_eq!(
        data["ticket"]["description"],
        serde_json::json!("Json-visible description.\n")
    );
    let notes = data["notes"].as_array().expect("notes array");
    assert_eq!(notes.len(), 1);
    assert_eq!(
        notes[0],
        serde_json::json!(format!(
            "imported: docs/tasks/{id}-Json_Import/ticket.md · desc 0→1 lines"
        ))
    );
    assert!(data.get("warnings").is_none(), "no conflict happened");
}

// --- frontmatter imports -------------------------------------------------------------

/// Frontmatter edits (status/theme/release/title) import with full
/// validation.
#[test]
fn frontmatter_edits_import_with_validation() {
    let (registry, project) = sandbox();
    // `mirror-sync` is a seeded theme (the dogfood registry).
    let id = new_ticket(&registry, &project, "Frontmatter target");
    edit_field(&project, &id, "status", "backlog");
    edit_field(&project, &id, "theme", "mirror-sync");
    edit_field(&project, &id, "release", "4");
    edit_field(&project, &id, "title", "Frontmatter retitled");

    let mut cmd = ticket(&registry);
    cmd.current_dir(project.path())
        .args(["task", &id, "desc", "set"])
        .write_stdin("imported under new metadata\n")
        .assert()
        .code(0)
        .stderr(contains(format!(
            "note: imported: docs/tasks/{id}-Frontmatter_Retitled/ticket.md · title, status, \
             theme, release changed"
        )))
        .stderr(contains("note: imported: docs/tasks"));
    // The import note lands under the RENAMED directory (the title import
    // renamed it); every field is in the DB.
    assert_eq!(ticket_column(&project, &id, "status"), "backlog");
    assert_eq!(ticket_column(&project, &id, "theme"), "mirror-sync");
    assert_eq!(ticket_column(&project, &id, "release"), "4");
    assert_eq!(
        ticket_column(&project, &id, "title"),
        "Frontmatter retitled"
    );
    // `closed` is lifecycle-managed, never imported: a status import to a
    // Closed status sets it through the normal pipeline.
    edit_field(&project, &id, "status", "done");
    ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0);
    assert_ne!(ticket_column(&project, &id, "closed_at"), "", "closed set");
}

/// Invalid theme → import fails as a conflict, original file preserved,
/// exit 2, `ticket sync` reports it.
#[test]
fn invalid_theme_import_fails_as_conflict_file_preserved() {
    let (registry, project) = sandbox();
    let id = new_ticket(&registry, &project, "Theme invalid");
    edit_field(&project, &id, "theme", "no-such-theme");
    let dir = owned_dir(&project, &id);
    let before = std::fs::read(dir.join("ticket.md")).unwrap();

    ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2)
        .stdout(contains(&*format!(
            "  conflict: 1  docs/tasks/{id}-Theme_Invalid/ticket.md · unknown theme \
             \"no-such-theme\""
        )));
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        before,
        "original file preserved"
    );
    assert_eq!(ticket_column(&project, &id, "theme"), "");
}

// --- conflicts -----------------------------------------------------------------------

/// DB changed too → no import; conflict recorded; the file keeps its bytes.
#[test]
fn both_sides_changed_conflicts_with_file_untouched() {
    let (registry, project) = sandbox();
    let id = new_ticket(&registry, &project, "Both changed");
    edit_description(&project, &id, "The hand side.\n");
    edit_field(&project, &id, "title", "Hand title");
    // DB-side change whose regeneration never lands (the foreign-tool
    // shape): commit the store write directly.
    db(&project)
        .execute(
            "UPDATE tickets SET title = 'DB title', modified_at = '2026-08-24T10:00:00Z', \
             revision = 'ffffffffffffffff' WHERE id = ?1",
            [&id],
        )
        .unwrap();
    let dir = owned_dir(&project, &id);
    let before = std::fs::read(dir.join("ticket.md")).unwrap();

    let output = ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "sync"])
        .assert()
        .code(2)
        .get_output()
        .stdout
        .clone();
    let envelope: serde_json::Value = serde_json::from_slice(&output).expect("envelope");
    let conflicts = envelope["data"]["conflicts"].as_array().unwrap().clone();
    assert_eq!(conflicts.len(), 1);
    // The file moved along the rename-under-conflict decision (the DB
    // title renamed its directory); the record names the final path.
    assert_eq!(
        conflicts[0]["path"],
        format!("docs/tasks/{id}-DB_Title/ticket.md")
    );
    assert!(conflicts[0]["reason"]
        .as_str()
        .unwrap()
        .starts_with("both sides changed since the last generation"));
    assert_eq!(
        std::fs::read(owned_dir(&project, &id).join("ticket.md")).unwrap(),
        before,
        "file untouched (it moved with its renamed directory)"
    );
}

/// Unparsable file → conflict, never overwritten, the message names the
/// line (serde_yaml's location suffix).
#[test]
fn unparsable_file_conflicts_naming_the_line() {
    let (registry, project) = sandbox();
    let id = new_ticket(&registry, &project, "Broken yaml");
    let dir = owned_dir(&project, &id);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    // An unknown key on file line 7 (`---`, id, blank, title, blank,
    // status — the TCK-0129 grouped layout).
    let edited = text.replace("status: todo\n", "status: todo\nurgency: high\n");
    std::fs::write(dir.join("ticket.md"), edited).unwrap();
    let before = std::fs::read(dir.join("ticket.md")).unwrap();

    ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2)
        .stdout(contains(&*format!(
            "conflict: 1  docs/tasks/{id}-Broken_Yaml/ticket.md · ticket.md frontmatter \
             is not valid YAML: unknown field `urgency`"
        )))
        .stdout(contains("at line 7"))
        .stdout(contains("conflicts: 1 · missing: 0 · extra: 0 · clean: 0"));
    assert_eq!(std::fs::read(dir.join("ticket.md")).unwrap(), before);
}

/// A control-character title is a conflict with the precise error, and no
/// run of the tool ever writes invalid YAML out.
#[test]
fn control_char_title_conflicts_never_invalid_yaml() {
    let (registry, project) = sandbox();
    let id = new_ticket(&registry, &project, "Ctrl boundary");
    let dir = owned_dir(&project, &id);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    let edited = text.replace("title: Ctrl boundary\n", "title: \"bad \\x01 title\"\n");
    std::fs::write(dir.join("ticket.md"), edited).unwrap();
    let before = std::fs::read(dir.join("ticket.md")).unwrap();

    ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2)
        .stdout(contains("control character (U+0001 at char 4)"));
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        before,
        "never overwritten — we never emit the invalid YAML"
    );
    // And the CREATE boundary refuses it outright.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", "new", "also \u{1} bad"])
        .assert()
        .code(1)
        .stderr(contains("control character"));
}

// --- sync batch: imports + adoptions + exit codes -------------------------------------

#[test]
fn sync_batch_imports_and_reports_then_exits_0() {
    let (registry, project) = sandbox();
    let a = new_ticket(&registry, &project, "Batch one");
    let b = new_ticket(&registry, &project, "Batch two");
    edit_description(&project, &a, "Batch description one.\n");
    edit_field(&project, &b, "status", "doing");

    // Phase A: both edits live at once — the markdown report numbers the
    // imports and exits 0. TCK-0128: the audit walks `(created_at, id)`
    // order — the two creations may land in different seconds, or tie on
    // the random id — so the numbers are 1 and 2 in either order.
    ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0)
        .stdout(
            is_match(format!(
                r"  imported: [12]  docs/tasks/{a}-Batch_One/ticket\.md · desc 0→1 lines"
            ))
            .expect("regex"),
        )
        .stdout(
            is_match(format!(
                r"  imported: [12]  docs/tasks/{b}-Batch_Two/ticket\.md · status changed"
            ))
            .expect("regex"),
        )
        .stdout(contains("conflicts: 0 · missing: 0 · extra: 0 · clean: 2"));
    // Phase B: a fresh edit composes with --json — the arrays ride the
    // envelope with the line counts.
    edit_field(&project, &b, "release", "7");
    let output = ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "sync"])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let envelope: serde_json::Value = serde_json::from_slice(&output).expect("envelope");
    let imports = envelope["data"]["imports"].as_array().unwrap().clone();
    assert_eq!(imports.len(), 1);
    assert_eq!(imports[0]["fields"], serde_json::json!(["release"]));
    assert_eq!(
        imports[0]["path"],
        format!("docs/tasks/{b}-Batch_Two/ticket.md")
    );
    assert_eq!(envelope["data"]["adoptions"].as_array().unwrap().len(), 0);
    assert_eq!(
        envelope["data"]["counts"],
        serde_json::json!({"conflicts": 0, "missing": 0, "extra": 0, "clean": 2})
    );
}

/// A hand-authored, no-row backlog adopts through the binary: rows with
/// the file's identity (timestamps preserved, counter floored), canonical
/// rename, `adopted:` lines, exit 0.
#[test]
fn sync_adopts_a_hand_authored_backlog() {
    let (registry, project) = sandbox();
    let mk = |dir_name: &str, id: &str, title: &str, desc: &str| {
        let dir = task_dir(&project).join(dir_name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("ticket.md"),
            format!(
                "---\nid: {id}\ntitle: {title}\nstatus: backlog\ntheme:\nrelease: 2\ncreated: \
                 2026-08-20T10:00:00Z\nmodified: 2026-08-21T11:30:00Z\nclosed:\nrevision: \
                 whatever\nblocks: []\nrelated: []\n---\n\n# Description\n\n{desc}"
            ),
        )
        .unwrap();
        std::fs::write(dir.join("spec.md"), "# Hand spec\n").unwrap();
    };
    mk(
        "TCK-0007-seventh",
        "TCK-0007",
        "Seventh hand ticket",
        "desc seven\n",
    );
    mk(
        "TCK-0031-thirty_first",
        "TCK-0031",
        "Thirty first",
        "desc thirty one\n",
    );

    ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0)
        .stdout(contains(
            "  adopted:  1  docs/tasks/TCK-0007-seventh/ticket.md",
        ))
        .stdout(contains(
            "  adopted:  2  docs/tasks/TCK-0031-thirty_first/ticket.md",
        ))
        .stdout(contains("conflicts: 0 · missing: 0 · extra: 0 · clean: 2"));

    let created: String = db(&project)
        .query_row(
            "SELECT created_at FROM tickets WHERE id = 'TCK-0007'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(created, "2026-08-20T10:00:00Z", "the FILE's timestamps");
    let modified: String = db(&project)
        .query_row(
            "SELECT modified_at FROM tickets WHERE id = 'TCK-0007'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(modified, "2026-08-21T11:30:00Z");
    // Canonical rename landed (one-time canonicalization diff).
    assert!(task_dir(&project)
        .join("TCK-0007-Seventh_Hand_Ticket")
        .is_dir());
    assert!(!task_dir(&project).join("TCK-0007-seventh").exists());
    let out = ticket(&registry)
        .current_dir(project.path())
        .args(["task", "new", "After adoption"])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    // TCK-0128: no counter floor any more — the next id is a fresh hash id
    // that collides with nothing adopted.
    let next = String::from_utf8(out).unwrap();
    let next = next.lines().next().unwrap();
    assert!(ticket::ids::is_hash_id("TCK", next), "{next}");
    assert_ne!(next, "TCK-0007");
    assert_ne!(next, "TCK-0031");
    // Adopted content is searchable immediately (FTS through the normal
    // create pipeline).
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "thirty"])
        .assert()
        .code(0)
        .stdout(contains("1 match"));
}

/// --repair stays missing-only and composes with the new engine.
#[test]
fn repair_composes_with_imports_and_conflicts() {
    let (registry, project) = sandbox();
    let importee = new_ticket(&registry, &project, "Import me");
    let conflicted = new_ticket(&registry, &project, "Conflict me");
    let missing = new_ticket(&registry, &project, "Missing dir");
    edit_description(&project, &importee, "Repair composition.\n");
    edit_field(&project, &conflicted, "theme", "nope");
    std::fs::remove_dir_all(owned_dir(&project, &missing)).unwrap();

    ticket(&registry)
        .current_dir(project.path())
        .args(["sync", "--repair"])
        .assert()
        .code(2) // the conflict keeps attention
        .stdout(contains(&*format!(
            "  imported: 1  docs/tasks/{importee}-Import_Me/ticket.md"
        )))
        .stdout(contains(&*format!(
            "  conflict: 1  docs/tasks/{conflicted}-Conflict_Me/ticket.md"
        )))
        .stdout(contains(
            "  repaired: 4 (missing files/directories created)",
        ))
        .stdout(contains("conflicts: 1 · missing: 0 · extra: 0 · clean: 2"));
    assert!(owned_dir(&project, &missing).join("ticket.md").is_file());
}

// --- help wording (GATE-1 finding 3, folded here) --------------------------------------

/// `ticket sync --help`: auto-import and adoption land NOW; the conflict
/// RESOLUTION flags describe their real behavior (TCK-0018).
#[test]
fn sync_help_names_import_and_adoption_and_the_resolution_flags() {
    // Hermetic CWD (TCK-0104): never the crate dir (see cli_exec.rs).
    let nowhere = tempdir().unwrap();
    let out = ticket(&registry_unused())
        .current_dir(nowhere.path())
        .arg("sync")
        .arg("--help")
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("auto-imported"), "{text}");
    assert!(text.contains("adopted"), "{text}");
    assert!(
        text.contains("interactive picker"),
        "the TTY picker is advertised: {text}"
    );
    assert!(
        text.contains("force-import the hand"),
        "--keep-file describes the file side: {text}"
    );
    assert!(
        text.contains("lost+found"),
        "--keep-db describes the archive: {text}"
    );
    assert!(
        !text.contains("(TCK-0018)"),
        "the stub parenthetical is gone: {text}"
    );
    assert!(
        !text.contains("warn-only"),
        "the TCK-0011 wording is gone: {text}"
    );
    assert!(
        !text.contains("auto-import and conflict flags land with TCK-0018"),
        "auto-import is NOT deferred anymore: {text}"
    );
}

/// A registry tempdir for the help probe (init is not needed for --help).
fn registry_unused() -> TempDir {
    tempdir().unwrap()
}
