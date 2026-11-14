//! TCK-0003 end-to-end tests through the real binary (exit codes are
//! real). Hermeticity: every command gets `$TICKET_REGISTRY` pointed at a
//! tempdir (child-process env — parallel-safe, the real home registry is
//! never touched) and runs with `current_dir` inside tempdir projects.

use std::path::PathBuf;

use assert_cmd::Command;
use predicates::str::{contains, is_empty};
use tempfile::{tempdir, TempDir};

fn ticket(registry: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
    cmd.env("TICKET_REGISTRY", registry.path().join("projects.toml"));
    cmd
}

/// Fresh registry tempdir + project tempdir.
fn sandbox() -> (TempDir, TempDir, PathBuf) {
    let registry = tempdir().unwrap();
    let project = tempdir().unwrap();
    let path = project.path().to_path_buf();
    (registry, project, path)
}

#[test]
fn init_fresh_then_list_show_unregister_register_roundtrip() {
    let (registry, _project, path) = sandbox();

    // Fresh init: exit 0, markdown summary, files on disk.
    ticket(&registry)
        .current_dir(&path)
        .args(["init", "TCK"])
        .assert()
        .code(0)
        .stdout(contains("initialized project TCK"))
        .stdout(contains(".ticket/config.toml"))
        .stdout(contains("schema 17"));
    assert!(path.join(".ticket").join("config.toml").is_file());
    assert!(path.join(".ticket").join("ticket.db").is_file());
    assert!(path.join("docs").join("tasks").is_dir());

    // Re-run: no-op, exit 0.
    ticket(&registry)
        .current_dir(&path)
        .args(["init", "TCK"])
        .assert()
        .code(0)
        .stdout(contains("already initialized"));

    // project list: table row with shortcode, path, 0 tickets; --json row.
    ticket(&registry)
        .current_dir(&path)
        .args(["project", "list"])
        .assert()
        .code(0)
        .stdout(contains("| TCK |"))
        .stdout(contains("| 0 |"));
    ticket(&registry)
        .current_dir(&path)
        .args(["project", "list", "--json"])
        .assert()
        .code(0)
        .stdout(contains(r#""shortcode":"TCK""#))
        .stdout(contains(r#""tickets":0"#));

    // project show from a NESTED subdirectory (walk-up resolution).
    let deep = path.join("src").join("deep");
    std::fs::create_dir_all(&deep).unwrap();
    ticket(&registry)
        .current_dir(&deep)
        .args(["project", "show"])
        .assert()
        .code(0)
        .stdout(contains("# TCK · "))
        .stdout(contains("tickets: 0"))
        .stdout(contains("themes: 9"));

    // unregister: exit 0, registry only — files stay on disk.
    ticket(&registry)
        .current_dir(&path)
        .args(["project", "unregister", "TCK"])
        .assert()
        .code(0)
        .stdout(contains("unregistered project TCK"))
        .stdout(contains("untouched"));
    assert!(path.join(".ticket").join("config.toml").is_file());
    assert!(path.join(".ticket").join("ticket.db").is_file());
    ticket(&registry)
        .current_dir(&path)
        .args(["project", "list"])
        .assert()
        .code(0)
        .stdout(contains("no projects registered"));

    // register <path>: adopts the existing .ticket; list shows it again.
    ticket(&registry)
        .current_dir(&path)
        .args(["project", "register"])
        .assert()
        .code(0)
        .stdout(contains("registered project TCK"));
    ticket(&registry)
        .current_dir(&path)
        .args(["project", "register", path.to_str().unwrap()])
        .assert()
        .code(0)
        .stdout(contains("registered project TCK"));
    ticket(&registry)
        .current_dir(&path)
        .args(["project", "list"])
        .assert()
        .code(0)
        .stdout(contains("| TCK |"));

    // unregister unknown code: exit 1, NotFound.
    ticket(&registry)
        .current_dir(&path)
        .args(["project", "unregister", "NOPE"])
        .assert()
        .code(1)
        .stderr(contains("not registered"));
}

#[test]
fn init_conflicts_exit_1_with_precise_messages_and_json_envelopes() {
    let (registry, _project, path) = sandbox();
    ticket(&registry)
        .current_dir(&path)
        .args(["init", "TCK"])
        .assert()
        .code(0);

    // Mismatched shortcode → Conflict, markdown mode (stderr).
    ticket(&registry)
        .current_dir(&path)
        .args(["init", "OTH"])
        .assert()
        .code(1)
        .stdout(is_empty())
        .stderr(contains("already initialized with shortcode \"TCK\""))
        .stderr(contains("OTH"));

    // Mismatched task-dir → Conflict, JSON envelope on stdout.
    ticket(&registry)
        .current_dir(&path)
        .args(["init", "TCK", "--task-dir", "other/tasks", "--json"])
        .assert()
        .code(1)
        .stdout(contains(r#""code":"conflict""#))
        .stdout(contains("docs/tasks"))
        .stderr(is_empty());

    // Registry shortcode bound to another path → Conflict naming both.
    let other = tempdir().unwrap();
    ticket(&registry)
        .current_dir(other.path())
        .args(["init", "TCK"])
        .assert()
        .code(1)
        .stderr(contains("already registered to another path"));

    // Invalid shortcode charset → invalid kind, envelope.
    ticket(&registry)
        .current_dir(other.path())
        .args(["init", "tck", "--json"])
        .assert()
        .code(1)
        .stdout(contains(r#""code":"invalid""#));
    assert!(!other.path().join(".ticket").exists(), "nothing created");
}

#[test]
fn init_refuses_the_real_home_directory_canary() {
    // Canary against the actual $HOME of the machine running the tests:
    // refusal happens before any file operation, so nothing is created.
    // The CWD is a temp project dir (TCK-0104 hermeticity: never the
    // crate dir); only `--path` aims at the real home.
    let (registry, _project, path) = sandbox();
    let home = std::env::var("HOME").expect("tests run with $HOME set");

    // Explicit home path string.
    ticket(&registry)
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
    ticket(&registry)
        .current_dir(&path)
        .args(["init", "TCK", "--path", "~"])
        .assert()
        .code(1)
        .stderr(contains("home"));
    ticket(&registry)
        .current_dir(&path)
        .args(["init", "TCK", "--path", "~/."])
        .assert()
        .code(1)
        .stderr(contains("home"));

    // Nothing landed in the real home or the registry.
    assert!(!PathBuf::from(&home).join(".ticket").exists());
    assert!(!registry.path().join("projects.toml").exists());
}

#[test]
fn resolution_overrides_and_errors_through_the_binary() {
    let (registry, _p, a) = sandbox();
    let b = tempdir().unwrap();
    ticket(&registry)
        .current_dir(&a)
        .args(["init", "AAA"])
        .assert()
        .code(0);
    ticket(&registry)
        .current_dir(b.path())
        .args(["init", "BBB"])
        .assert()
        .code(0);

    // `--project BBB` wins over the CWD (which sits inside project AAA).
    ticket(&registry)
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
    ticket(&registry)
        .current_dir(&a)
        .args(["--project", "ZZZ", "project", "show"])
        .assert()
        .code(1)
        .stderr(contains("unknown project code"))
        .stderr(contains("AAA"))
        .stderr(contains("BBB"));
    ticket(&registry)
        .current_dir(&a)
        .args(["--project", "ZZZ", "project", "show", "--json"])
        .assert()
        .code(1)
        .stdout(contains(r#""code":"not-found""#));

    // No project anywhere (bare tempdir, --project unset — the env var is
    // scrubbed so a developer machine cannot leak one in): hint at init.
    let nowhere = tempdir().unwrap();
    ticket(&registry)
        .env_remove("TICKET_PROJECT")
        .current_dir(nowhere.path())
        .args(["project", "show"])
        .assert()
        .code(1)
        .stderr(contains("no Ticket project found"))
        .stderr(contains("ticket init"));
}

#[test]
fn registry_entry_with_missing_config_points_at_project_register() {
    let (registry, _project, path) = sandbox();
    ticket(&registry)
        .current_dir(&path)
        .args(["init", "TCK"])
        .assert()
        .code(0);
    std::fs::remove_dir_all(path.join(".ticket")).unwrap();

    ticket(&registry)
        .current_dir(&path)
        .args(["--project", "TCK", "project", "show"])
        .assert()
        .code(1)
        .stderr(contains("project register"));

    // `project register` on the now-config-less path points back at init.
    ticket(&registry)
        .current_dir(&path)
        .args(["project", "register"])
        .assert()
        .code(1)
        .stderr(contains("ticket init"));
}

#[test]
fn init_task_dir_flag_is_honored_and_validated() {
    let (registry, _project, path) = sandbox();
    ticket(&registry)
        .current_dir(&path)
        .args(["init", "TCK", "--task-dir", "notes/tickets"])
        .assert()
        .code(0)
        .stdout(contains("notes/tickets"));
    assert!(path.join("notes").join("tickets").is_dir());
    let config = std::fs::read_to_string(path.join(".ticket").join("config.toml")).unwrap();
    assert!(config.contains("task_dir = \"notes/tickets\""));

    // Escaping task_dir → invalid, nothing created.
    let other = tempdir().unwrap();
    ticket(&registry)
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
    let registry = tempdir().unwrap();
    let reg_path = registry.path().join("projects.toml");
    let a = tempdir().unwrap();
    let b = tempdir().unwrap();
    let bin = env!("CARGO_BIN_EXE_ticket");
    let spawn = |dir: &TempDir, code: &'static str| {
        std::process::Command::new(bin)
            .args(["init", code])
            .current_dir(dir.path())
            .env("TICKET_REGISTRY", &reg_path)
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
    let (registry, _project, path) = sandbox();
    let bin = env!("CARGO_BIN_EXE_ticket");

    // Killed init: abort after the temp file is written, before the rename.
    let status = std::process::Command::new(bin)
        .args(["init", "TCK"])
        .current_dir(&path)
        .env("TICKET_REGISTRY", registry.path().join("projects.toml"))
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
    ticket(&registry)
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
    ticket(&registry)
        .current_dir(&path)
        .args(["project", "show"])
        .assert()
        .code(0)
        .stdout(contains("TCK"));
}
