//! TCK-0009 end-to-end `ticket list` tests through the real binary (real
//! exit codes): table output, filters, the truncation hint, `--json`
//! envelope, and the invalid-status error on stderr. Hermeticity follows
//! the task_cli.rs convention: `$TICKET_REGISTRY` pointed at a tempdir,
//! commands run inside tempdir projects.

use assert_cmd::Command;
use predicates::boolean::PredicateBooleanExt;
use predicates::str::{contains, is_empty};
use tempfile::{tempdir, TempDir};

fn ticket(registry: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
    cmd.env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        .env_remove("TICKET_PROJECT");
    cmd
}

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

fn create(registry: &TempDir, project: &TempDir, args: &[&str]) {
    ticket(registry)
        .current_dir(project.path())
        .args(args)
        .assert()
        .code(0);
}

#[test]
fn list_renders_the_table_in_board_order() {
    let (registry, project) = sandbox("TCK");
    for title in ["Third", "First", "Second"] {
        create(
            &registry,
            &project,
            &["task", "new", title, "--theme", "core", "--release", "1"],
        );
    }
    ticket(&registry)
        .current_dir(project.path())
        .arg("list")
        .assert()
        .code(0)
        .stdout(contains("| # | ID | Status | Title | Theme | Rel |"))
        .stdout(contains("|---|---|---|---|---|---|"))
        .stdout(contains("| 1 | TCK-0001 | todo | Third | core | 0 |"))
        .stdout(contains("| 2 | TCK-0002 | todo | First | core | 0 |"))
        // No hint when everything fits the default limit.
        .stdout(predicates::str::ends_with(
            "| 3 | TCK-0003 | todo | Second | core | 0 |\n",
        ));
    // TCK-0122: reorder the column; the default list follows the board,
    // `--sort num` keeps creation order (positions still shown).
    ticket(&registry)
        .current_dir(project.path())
        .args(["order", "todo", "set"])
        .write_stdin("TCK-0003\n")
        .assert()
        .code(0)
        .stdout(contains("order · todo · 3 moved"));
    ticket(&registry)
        .current_dir(project.path())
        .arg("list")
        .assert()
        .code(0)
        .stdout(predicates::str::ends_with(
            "| 1 | TCK-0003 | todo | Second | core | 0 |\n\
             | 2 | TCK-0001 | todo | Third | core | 0 |\n\
             | 3 | TCK-0002 | todo | First | core | 0 |\n",
        ));
    ticket(&registry)
        .current_dir(project.path())
        .args(["list", "--sort", "num"])
        .assert()
        .code(0)
        .stdout(predicates::str::ends_with(
            "| 2 | TCK-0001 | todo | Third | core | 0 |\n\
             | 3 | TCK-0002 | todo | First | core | 0 |\n\
             | 1 | TCK-0003 | todo | Second | core | 0 |\n",
        ));
}

#[test]
fn list_filters_and_all_compose_through_the_binary() {
    let (registry, project) = sandbox("TCK");
    create(
        &registry,
        &project,
        &["task", "new", "Open one", "--theme", "cli"],
    );
    create(
        &registry,
        &project,
        &[
            "task",
            "new",
            "Closed one",
            "--status",
            "done",
            "--theme",
            "cli",
        ],
    );
    create(&registry, &project, &["task", "new", "Doomed one"]);

    // Default scope hides the closed ticket.
    ticket(&registry)
        .current_dir(project.path())
        .arg("list")
        .assert()
        .code(0)
        .stdout(contains("Open one"))
        .stdout(contains("Doomed one"))
        .stdout(contains("Closed one").not());

    // --status closed selects it; --all shows everything.
    ticket(&registry)
        .current_dir(project.path())
        .args(["list", "--status", "closed"])
        .assert()
        .code(0)
        .stdout(contains("Closed one"))
        .stdout(contains("Open one").not());

    ticket(&registry)
        .current_dir(project.path())
        .args(["list", "--all"])
        .assert()
        .code(0)
        .stdout(contains("Closed one"));

    // --theme composes with the default scope.
    ticket(&registry)
        .current_dir(project.path())
        .args(["list", "--theme", "cli"])
        .assert()
        .code(0)
        .stdout(contains("Open one"))
        .stdout(contains("Doomed one").not());
}

#[test]
fn list_prints_the_truncation_hint_when_the_limit_cuts() {
    let (registry, project) = sandbox("TCK");
    for n in 1..=3 {
        create(
            &registry,
            &project,
            &["task", "new", &format!("Ticket {n}")],
        );
    }
    ticket(&registry)
        .current_dir(project.path())
        .args(["list", "--limit", "2"])
        .assert()
        .code(0)
        .stdout(contains("…(2 of 3 — use --limit/--status to narrow)"));
    // 0 = unlimited → no hint.
    ticket(&registry)
        .current_dir(project.path())
        .args(["list", "--limit", "0"])
        .assert()
        .code(0)
        .stdout(contains("…(").not());
}

#[test]
fn list_json_envelope_and_invalid_status_error() {
    let (registry, project) = sandbox("TCK");
    create(&registry, &project, &["task", "new", "One"]);
    ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "list"])
        .assert()
        .code(0)
        .stdout(contains(
            r#"{"ok":true,"data":{"limit":50,"rows":[{"board_position":1,"card_rank":"000000131072","children_open":0,"children_total":0,"closed_at":null,"#,
        ))
        .stdout(contains(r#""shown":1,"total":1,"truncated":false}"#));

    ticket(&registry)
        .current_dir(project.path())
        .args(["list", "--status", "bogus"])
        .assert()
        .code(1)
        .stdout(is_empty())
        .stderr(contains(
            "error: invalid status \"bogus\": must be one of idea|backlog|todo|doing|done|canceled, \
             or one of the group words open|closed",
        ));
}

#[test]
fn list_open_closed_conflict_is_a_clap_usage_error() {
    let (registry, project) = sandbox("TCK");
    ticket(&registry)
        .current_dir(project.path())
        .args(["list", "--open", "--closed"])
        .assert()
        .code(2);
}
