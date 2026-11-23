//! TCK-0003 end-to-end tests through the real binary (exit codes are
//! real). Hermeticity: every command runs in a `common::World` (empty
//! env; world HOME, registry and models dir — parallel-safe, the real home
//! registry is never touched) with `current_dir` inside world-local
//! project dirs.

use crate::common;

use std::path::PathBuf;

use assert_cmd::Command;
use predicates::str::{contains, is_empty};
use tempfile::TempDir;

use common::World;
use ticket::consts::STORAGE_SCHEMA_VERSION;

fn ticket(world: &World) -> Command {
    world.cli(world.root()).cmd()
}

/// Fresh world + a project tempdir inside it.
fn cli_sandbox() -> (World, TempDir, PathBuf) {
    let world = World::new();
    let project = tempfile::tempdir_in(world.root()).unwrap();
    let path = project.path().to_path_buf();
    (world, project, path)
}

/// A fresh scratch dir inside `world`.
fn scratch(world: &World) -> TempDir {
    tempfile::tempdir_in(world.root()).unwrap()
}

#[test]
fn init_fresh_then_list_show_unregister_register_roundtrip() {
    let (world, _project, path) = cli_sandbox();

    // Fresh init: exit 0, markdown summary, files on disk.
    ticket(&world)
        .current_dir(&path)
        .args(["init", "TCK"])
        .assert()
        .code(0)
        .stdout(contains("initialized project TCK"))
        .stdout(contains(".ticket/config.toml"))
        .stdout(contains(format!("schema {STORAGE_SCHEMA_VERSION}")));
    assert!(path.join(".ticket").join("config.toml").is_file());
    assert!(path.join(".ticket").join("ticket.db").is_file());
    assert!(path.join("docs").join("tasks").is_dir());

    // Re-run: no-op, exit 0.
    ticket(&world)
        .current_dir(&path)
        .args(["init", "TCK"])
        .assert()
        .code(0)
        .stdout(contains("already initialized"));

    // project list: table row with shortcode, path, 0 tickets; --json row.
    ticket(&world)
        .current_dir(&path)
        .args(["project", "list"])
        .assert()
        .code(0)
        .stdout(contains("| TCK |"))
        .stdout(contains("| 0 |"));
    ticket(&world)
        .current_dir(&path)
        .args(["project", "list", "--json"])
        .assert()
        .code(0)
        .stdout(contains(r#""shortcode":"TCK""#))
        .stdout(contains(r#""tickets":0"#));

    // project show from a NESTED subdirectory (walk-up resolution).
    let deep = path.join("src").join("deep");
    std::fs::create_dir_all(&deep).unwrap();
    ticket(&world)
        .current_dir(&deep)
        .args(["project", "show"])
        .assert()
        .code(0)
        .stdout(contains("# TCK · "))
        .stdout(contains("tickets: 0"))
        .stdout(contains("themes: 9"));

    // unregister: exit 0, registry only — files stay on disk.
    ticket(&world)
        .current_dir(&path)
        .args(["project", "unregister", "TCK"])
        .assert()
        .code(0)
        .stdout(contains("unregistered project TCK"))
        .stdout(contains("untouched"));
    assert!(path.join(".ticket").join("config.toml").is_file());
    assert!(path.join(".ticket").join("ticket.db").is_file());
    ticket(&world)
        .current_dir(&path)
        .args(["project", "list"])
        .assert()
        .code(0)
        .stdout(contains("no projects registered"));

    // register <path>: adopts the existing .ticket; list shows it again.
    ticket(&world)
        .current_dir(&path)
        .args(["project", "register"])
        .assert()
        .code(0)
        .stdout(contains("registered project TCK"));
    ticket(&world)
        .current_dir(&path)
        .args(["project", "register", path.to_str().unwrap()])
        .assert()
        .code(0)
        .stdout(contains("registered project TCK"));
    ticket(&world)
        .current_dir(&path)
        .args(["project", "list"])
        .assert()
        .code(0)
        .stdout(contains("| TCK |"));

    // unregister unknown code: exit 1, NotFound.
    ticket(&world)
        .current_dir(&path)
        .args(["project", "unregister", "NOPE"])
        .assert()
        .code(1)
        .stderr(contains("not registered"));
}

#[test]
fn init_conflicts_exit_1_with_precise_messages_and_json_envelopes() {
    let (world, _project, path) = cli_sandbox();
    ticket(&world)
        .current_dir(&path)
        .args(["init", "TCK"])
        .assert()
        .code(0);

    // Mismatched shortcode → Conflict, markdown mode (stderr).
    ticket(&world)
        .current_dir(&path)
        .args(["init", "OTH"])
        .assert()
        .code(1)
        .stdout(is_empty())
        .stderr(contains("already initialized with shortcode \"TCK\""))
        .stderr(contains("OTH"));

    // Mismatched task-dir → Conflict, JSON envelope on stdout.
    ticket(&world)
        .current_dir(&path)
        .args(["init", "TCK", "--task-dir", "other/tasks", "--json"])
        .assert()
        .code(1)
        .stdout(contains(r#""code":"conflict""#))
        .stdout(contains("docs/tasks"))
        .stderr(is_empty());

    // Registry shortcode bound to another path → Conflict naming both.
    let other = scratch(&world);
    ticket(&world)
        .current_dir(other.path())
        .args(["init", "TCK"])
        .assert()
        .code(1)
        .stderr(contains("already registered to another path"));

    // Invalid shortcode charset → invalid kind, envelope.
    ticket(&world)
        .current_dir(other.path())
        .args(["init", "tck", "--json"])
        .assert()
        .code(1)
        .stdout(contains(r#""code":"invalid""#));
    assert!(!other.path().join(".ticket").exists(), "nothing created");
}

#[test]
fn init_refuses_the_real_home_directory_canary() {
    // Canary against the child's $HOME (TCK-46ek: the world home — the
    // guard reads $HOME, and a hermetic child never sees the real one):
    // refusal happens before any file operation, so nothing is created.
    // The CWD is a temp project dir (TCK-0104 hermeticity: never the
    // crate dir); only `--path` aims at the home.
    let (world, _project, path) = cli_sandbox();
    let home = world.home();

    // Explicit home path string.
    ticket(&world)
        .current_dir(&path)
        .arg("init")
        .arg("TCK")
        .arg("--path")
        .arg(&home)
        .assert()
        .code(1)
        .stderr(contains("refusing"))
        .stderr(contains("home"));

    // Literal "~" and "~/~" (no shell expansion — the binary expands them).
    ticket(&world)
        .current_dir(&path)
        .args(["init", "TCK", "--path", "~"])
        .assert()
        .code(1)
        .stderr(contains("home"));
    ticket(&world)
        .current_dir(&path)
        .args(["init", "TCK", "--path", "~/."])
        .assert()
        .code(1)
        .stderr(contains("home"));

    // Nothing landed in the home or the registry.
    assert!(!PathBuf::from(&home).join(".ticket").exists());
    assert!(!world.registry_path().exists());
}

#[test]
fn resolution_overrides_and_errors_through_the_binary() {
    let (world, _p, a) = cli_sandbox();
    let b = scratch(&world);
    ticket(&world)
        .current_dir(&a)
        .args(["init", "AAA"])
        .assert()
        .code(0);
    ticket(&world)
        .current_dir(b.path())
        .args(["init", "BBB"])
        .assert()
        .code(0);

    // `--project BBB` wins over the CWD (which sits inside project AAA).
    ticket(&world)
        .current_dir(&a)
        .args(["--project", "BBB", "project", "show"])
        .assert()
        .code(0)
        .stdout(contains("# BBB · "))
        .stdout(contains(
            b.path().canonicalize().unwrap().to_string_lossy().as_ref(),
        ));

    // Unknown code → exit 1, error lists registered projects (markdown on
    // stderr, JSON envelope on stdout).
    ticket(&world)
        .current_dir(&a)
        .args(["--project", "ZZZ", "project", "show"])
        .assert()
        .code(1)
        .stderr(contains("unknown project code"))
        .stderr(contains("AAA"))
        .stderr(contains("BBB"));
    ticket(&world)
        .current_dir(&a)
        .args(["--project", "ZZZ", "project", "show", "--json"])
        .assert()
        .code(1)
        .stdout(contains(r#""code":"not-found""#));

    // No project anywhere (bare tempdir, --project unset — the env var is
    // scrubbed so a developer machine cannot leak one in): hint at init.
    let nowhere = scratch(&world);
    ticket(&world)
        .current_dir(nowhere.path())
        .args(["project", "show"])
        .assert()
        .code(1)
        .stderr(contains("no Ticket project found"))
        .stderr(contains("ticket init"));
}

#[test]
fn registry_entry_with_missing_config_points_at_project_register() {
    let (world, _project, path) = cli_sandbox();
    ticket(&world)
        .current_dir(&path)
        .args(["init", "TCK"])
        .assert()
        .code(0);
    std::fs::remove_dir_all(path.join(".ticket")).unwrap();

    ticket(&world)
        .current_dir(&path)
        .args(["--project", "TCK", "project", "show"])
        .assert()
        .code(1)
        .stderr(contains("project register"));

    // `project register` on the now-config-less path points back at init.
    ticket(&world)
        .current_dir(&path)
        .args(["project", "register"])
        .assert()
        .code(1)
        .stderr(contains("ticket init"));
}

#[test]
fn init_task_dir_flag_is_honored_and_validated() {
    let (world, _project, path) = cli_sandbox();
    ticket(&world)
        .current_dir(&path)
        .args(["init", "TCK", "--task-dir", "notes/tickets"])
        .assert()
        .code(0)
        .stdout(contains("notes/tickets"));
    assert!(path.join("notes").join("tickets").is_dir());
    let config = std::fs::read_to_string(path.join(".ticket").join("config.toml")).unwrap();
    assert!(config.contains("task_dir = \"notes/tickets\""));

    // Escaping task_dir → invalid, nothing created.
    let other = scratch(&world);
    ticket(&world)
        .current_dir(other.path())
        .args(["init", "ESC", "--task-dir", "../escape"])
        .assert()
        .code(1)
        .stderr(contains("escapes the project path"));
    assert!(!other.path().join(".ticket").exists());
}

#[test]
fn concurrent_binary_init_of_different_projects_keeps_both_entries() {
    // Verifier Run 2 finding 1, binary level: two `ticket init` processes
    // racing on DIFFERENT projects against one shared registry must BOTH
    // exit 0 and BOTH registrations must survive (the registry save
    // reload-merges under the registry lock).
    let world = World::new();
    let reg_path = world.registry_path();
    let a = scratch(&world);
    let b = scratch(&world);
    let spawn = |dir: &TempDir, code: &'static str| {
        world
            .ticket()
            .args(["init", code])
            .current_dir(dir.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    let mut pa = spawn(&a, "PAA");
    let mut pb = spawn(&b, "PBB");
    let ra = pa.wait().unwrap();
    let rb = pb.wait().unwrap();
    assert!(ra.success(), "process A exited {ra}");
    assert!(rb.success(), "process B exited {rb}");

    let text = std::fs::read_to_string(&reg_path).unwrap();
    assert_eq!(
        text.matches("[[project]]").count(),
        2,
        "both entries survive:\n{text}"
    );
    assert!(text.contains("PAA") && text.contains("PBB"));
}

// --- TCK-0031: killed init can never leave a partial config --------------------

/// The TCK-0008 forward note, closed by TCK-0031: `config.toml` lands via
/// temp + atomic rename, so an init killed between the temp write and the
/// rename leaves NO config at all (never a partial one), and a plain
/// re-run of init recovers cleanly — the poison hook is the documented
/// TCK-0010-style test-only crash point.
#[test]
fn killed_init_leaves_no_partial_config_and_a_rerun_recovers() {
    let (world, _project, path) = cli_sandbox();

    // Killed init: abort after the temp file is written, before the rename.
    let status = world
        .ticket()
        .args(["init", "TCK"])
        .current_dir(&path)
        .env("TICKET_TEST_POISON_CONFIG", "1")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(
        !status.success(),
        "the poisoned init must die, got {status}"
    );
    let config = path.join(".ticket").join("config.toml");
    assert!(
        !config.exists(),
        "no partial config.toml may exist after a killed init"
    );

    // Plain re-run recovers: exit 0, whole config on disk, project usable.
    ticket(&world)
        .current_dir(&path)
        .args(["init", "TCK"])
        .assert()
        .code(0)
        .stdout(contains("initialized project TCK"));
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(
        text.contains("shortcode = \"TCK\""),
        "whole config:\n{text}"
    );
    assert!(text.contains("version = "));
    ticket(&world)
        .current_dir(&path)
        .args(["project", "show"])
        .assert()
        .code(0)
        .stdout(contains("TCK"));
}

// --- project questions (TCK-st5d) -----------------------------------------------

/// A world project `code` in `dir` with one open question; its ticket id.
fn with_question(world: &World, dir: &str, code: &str, question: &str) -> (PathBuf, String) {
    let root = world.dir(dir);
    world.cli(&root).run(["init", code]).ok();
    let out = world.cli(&root).run(["task", "new", "T"]);
    let id = out.ok().stdout.lines().next().expect("id line").to_string();
    world
        .cli(&root)
        .stdin(format!("# {question}\n\n## Yes\n\n## No\n"))
        .run(["task", &id, "question", "add"])
        .ok();
    (root, id)
}

/// From outside any project: a section per project that has questions, in
/// registry order; `--status`; `_None._`; nothing written anywhere.
#[test]
fn project_questions_lists_every_project_from_anywhere() {
    let world = World::new();
    let none = world.cli(world.root()).run(["project", "questions"]);
    assert_eq!(none.ok().stdout, "_None._\n");
    let (kite, kite_id) = with_question(&world, "kite", "KITE", "Ship it?");
    let quiet = world.dir("quiet");
    world.cli(&quiet).run(["init", "QUI"]).ok();
    let (alp, alp_id) = with_question(&world, "alp", "ALP", "Which way?");
    let dumps = || {
        (
            common::api::dump_db_raw(&kite),
            common::api::dump_db_raw(&alp),
        )
    };
    let before = dumps();

    let run = |cwd: &std::path::Path, args: &[&str]| {
        let mut line = vec!["project", "questions"];
        line.extend(args);
        let out = world.cli(cwd).run(line);
        out.ok();
        assert_eq!(out.stderr, "");
        out.stdout
    };
    let listed = run(world.root(), &[]);
    let lines: Vec<&str> = listed.lines().collect();
    assert_eq!(lines[0], "## Open questions · KITE");
    assert_eq!(lines[2], "| Ticket | ID | Question | Suggestions |");
    assert!(
        lines[4].starts_with(&format!("| {kite_id} | q-")),
        "{listed}"
    );
    assert!(
        lines[4].ends_with(" | Ship it? | 2 (0 approved) |"),
        "{listed}"
    );
    assert_eq!(lines[6], "## Open questions · ALP");
    assert!(
        lines[10].starts_with(&format!("| {alp_id} | q-")),
        "{listed}"
    );
    assert_eq!(lines.len(), 11, "{listed}");
    // Inside a project, and whatever `--project` says: the same list.
    assert_eq!(run(&kite, &[]), listed);
    assert_eq!(run(&kite, &["--project", "ALP"]), listed);
    assert_eq!(run(world.root(), &["--status", "open"]), listed);
    assert_eq!(run(world.root(), &["--status", "answered"]), "_None._\n");
    assert_eq!(dumps(), before, "reading wrote nothing");
}

/// `--json` is the endpoint's `data`, an unreadable project its own error;
/// in markdown it is a warning. Exit 0 either way.
#[test]
fn project_questions_reports_an_unreadable_project_and_goes_on() {
    let world = World::new();
    let (gone, _) = with_question(&world, "gone", "GONE", "Lost?");
    let (_, id) = with_question(&world, "kite", "KITE", "Ship it?");
    std::fs::remove_dir_all(&gone).unwrap();

    let out = world.cli(world.root()).run(["project", "questions"]);
    out.ok();
    assert!(
        out.stdout.starts_with("## Open questions · KITE\n"),
        "{}",
        out.stdout
    );
    assert!(
        out.stderr
            .starts_with("warning: GONE: project GONE is registered at "),
        "{}",
        out.stderr
    );
    assert_eq!(out.stderr.lines().count(), 1, "{}", out.stderr);

    let out = world
        .cli(world.root())
        .run(["project", "questions", "--json"]);
    out.ok();
    assert_eq!(out.stderr, "");
    let data = out.json()["data"].clone();
    let keys: Vec<&String> = data.as_object().expect("object").keys().collect();
    assert_eq!(keys, ["projects", "rows", "shown", "total"]);
    let gone = &data["projects"][0];
    assert_eq!(gone["shortcode"], "GONE");
    assert_eq!(gone["open"], serde_json::Value::Null);
    assert_eq!(gone["error"]["code"], "not-found");
    assert_eq!(
        data["projects"][1],
        serde_json::json!({
            "shortcode": "KITE", "open": 1, "doing": 0, "to_decide": 1, "error": null,
        })
    );
    assert_eq!(data["rows"][0]["project"], "KITE");
    assert_eq!(data["rows"][0]["ticket"], serde_json::json!(id));
    assert_eq!(data["rows"][0]["status"], "open");

    // The registry itself is not a project: without it there is no list.
    std::fs::write(world.registry_path(), "not = [toml").unwrap();
    let out = world.cli(world.root()).run(["project", "questions"]);
    out.code(1);
    assert!(out.stderr.contains("projects.toml"), "{}", out.stderr);
    assert_eq!(out.stdout, "");
}
