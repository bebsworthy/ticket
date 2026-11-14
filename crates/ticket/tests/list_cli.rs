//! TCK-0009 end-to-end `ticket list` tests through the real binary (real
//! exit codes): table output, filters, the truncation hint, `--json`
//! envelope, and the invalid-status error on stderr. Hermeticity follows
//! the task_cli.rs convention: `$TICKET_REGISTRY` pointed at a tempdir,
//! commands run inside tempdir projects.

use assert_cmd::Command;
use predicates::boolean::PredicateBooleanExt;
use predicates::str::{contains, is_empty};
use tempfile::{tempdir, TempDir};

#[path = "common/ids.rs"]
mod ids;

fn ticket(registry: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
    cmd.env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        // TCK-0137: hermetic actor (no developer git identity).
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("TICKET_ACTOR")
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

/// Run a create; returns stdout (line 1 is the new id for `task new`).
fn create(registry: &TempDir, project: &TempDir, args: &[&str]) -> String {
    let out = ticket(registry)
        .current_dir(project.path())
        .args(args)
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    String::from_utf8(out).unwrap()
}

fn stdout(assert: assert_cmd::assert::Assert) -> String {
    String::from_utf8(assert.get_output().stdout.clone()).unwrap()
}

#[test]
fn list_renders_the_table_in_board_order() {
    let (registry, project) = sandbox("TCK");
    let ids = ids::Ids::new();
    for title in ["Third", "First", "Second"] {
        ids.learn_output(&create(
            &registry,
            &project,
            &["task", "new", title, "--theme", "core", "--release", "1"],
        ));
    }
    let out = ids.fake(&stdout(
        ticket(&registry)
            .current_dir(project.path())
            .arg("list")
            .assert()
            .code(0),
    ));
    assert!(
        out.contains("| # | ID | Status | Title | Theme | Rel |"),
        "{out}"
    );
    assert!(out.contains("|---|---|---|---|---|---|"), "{out}");
    assert!(
        out.contains("| 1 | TCK-0001 | todo | Third | core | 0 |"),
        "{out}"
    );
    assert!(
        out.contains("| 2 | TCK-0002 | todo | First | core | 0 |"),
        "{out}"
    );
    // No hint when everything fits the default limit.
    assert!(
        out.ends_with("| 3 | TCK-0003 | todo | Second | core | 0 |\n"),
        "{out}"
    );
    // TCK-0122: reorder the column; the default list follows the board,
    // `--sort created` keeps creation order (positions still shown).
    ticket(&registry)
        .current_dir(project.path())
        .args(["order", "todo", "set"])
        .write_stdin(ids.real("TCK-0003\n"))
        .assert()
        .code(0)
        .stdout(contains("order · todo · 3 moved"));
    let out = ids.fake(&stdout(
        ticket(&registry)
            .current_dir(project.path())
            .arg("list")
            .assert()
            .code(0),
    ));
    assert!(
        out.ends_with(
            "| 1 | TCK-0003 | todo | Second | core | 0 |\n\
             | 2 | TCK-0001 | todo | Third | core | 0 |\n\
             | 3 | TCK-0002 | todo | First | core | 0 |\n"
        ),
        "{out}"
    );
    // TCK-0128: creation order is `(created_at, id)` — tickets created in
    // the same second follow the hash order, so the expectation is built
    // from the rows' stamps. `num` stays a hidden alias of `created`.
    let json: serde_json::Value = serde_json::from_str(&stdout(
        ticket(&registry)
            .current_dir(project.path())
            .args(["list", "--json"])
            .assert()
            .code(0),
    ))
    .unwrap();
    let mut by_created: Vec<(String, String)> = json["data"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["created_at"].as_str().unwrap().to_string(),
                row["id"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    by_created.sort();
    let created = stdout(
        ticket(&registry)
            .current_dir(project.path())
            .args(["list", "--sort", "created"])
            .assert()
            .code(0),
    );
    let order: Vec<String> = created
        .lines()
        .filter(|line| line.starts_with("| ") && !line.starts_with("| #"))
        .map(|line| line.split(" | ").nth(1).unwrap().to_string())
        .collect();
    let expected: Vec<String> = by_created.into_iter().map(|(_, id)| id).collect();
    assert_eq!(order, expected, "{created}");
    let fake = ids.fake(&created);
    for row in [
        "| 2 | TCK-0001 | todo | Third | core | 0 |",
        "| 3 | TCK-0002 | todo | First | core | 0 |",
        "| 1 | TCK-0003 | todo | Second | core | 0 |",
    ] {
        assert!(fake.contains(row), "{fake}");
    }
    let alias = stdout(
        ticket(&registry)
            .current_dir(project.path())
            .args(["list", "--sort", "num"])
            .assert()
            .code(0),
    );
    assert_eq!(alias, created, "num is a hidden alias of created");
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
            r#"{"ok":true,"data":{"limit":50,"rows":[{"assignee":null,"board_position":1,"card_rank":"000000065536","children_open":0,"children_total":0,"closed_at":null,"#,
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
