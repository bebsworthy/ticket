//! End-to-end tests through the real binary (exit codes are real): help
//! surface, `version`, stub behavior + envelope, parse-error exits.

use assert_cmd::Command;
use predicates::boolean::PredicateBooleanExt;
use predicates::str::contains;
use ticket::consts::STORAGE_SCHEMA_VERSION;
use ticket::render::MD_FMT_VERSION;

fn ticket() -> Command {
    Command::cargo_bin("ticket").expect("cargo builds the ticket binary")
}

#[test]
fn root_help_lists_every_top_level_command() {
    ticket()
        .arg("--help")
        .assert()
        .success()
        // Every SPEC §6 top-level command appears in the help tree.
        .stdout(contains("init"))
        .stdout(contains("serve"))
        .stdout(contains("project"))
        .stdout(contains("task"))
        .stdout(contains("list"))
        .stdout(contains("search"))
        .stdout(contains("similar"))
        .stdout(contains("theme"))
        .stdout(contains("sync"))
        .stdout(contains("skill"))
        .stdout(contains("version"))
        // Global flags are documented on the root.
        .stdout(contains("--json"))
        .stdout(contains("--project"));
}

#[test]
fn every_named_subcommand_help_succeeds() {
    // Stage-two (`task <ID> …`) help is covered separately below.
    let paths: [&[&str]; 22] = [
        &["init"],
        &["serve"],
        &["project"],
        &["project", "list"],
        &["project", "show"],
        &["project", "register"],
        &["project", "unregister"],
        &["task"],
        &["task", "new"],
        &["list"],
        &["search"],
        &["similar"],
        &["theme"],
        &["theme", "list"],
        &["theme", "add"],
        &["theme", "rename"],
        &["theme", "delete"],
        &["sync"],
        &["skill"],
        &["skill", "install"],
        &["skill", "uninstall"],
        &["version"],
    ];
    for path in paths {
        ticket()
            .args(path)
            .arg("--help")
            .assert()
            .success()
            .stdout(contains("Usage:"));
    }
}

#[test]
fn version_markdown_contains_all_three_versions() {
    let expected = format!(
        "ticket {semver}\nstorage schema: {schema}\nmarkdown format: {md}\n",
        semver = env!("CARGO_PKG_VERSION"),
        schema = STORAGE_SCHEMA_VERSION,
        md = MD_FMT_VERSION,
    );
    ticket()
        .arg("version")
        .assert()
        .success()
        .code(0)
        .stdout(expected);
}

#[test]
fn version_json_envelope_is_exact() {
    // Envelope key order is fixed by the struct; the `data` payload goes
    // through `serde_json::Value`, whose map is alphabetical — both stable.
    // The markdown-format key is `md_fmt` — SPEC §6's contract-governance
    // spelling (TCK-0009's pick over TCK-0001's provisional
    // `markdown_format`).
    let expected = format!(
        "{{\"ok\":true,\"data\":{{\"md_fmt\":{md},\"storage_schema\":{schema},\"version\":\"{semver}\"}}}}\n",
        semver = env!("CARGO_PKG_VERSION"),
        schema = STORAGE_SCHEMA_VERSION,
        md = MD_FMT_VERSION,
    );
    ticket()
        .arg("version")
        .arg("--json")
        .assert()
        .success()
        .code(0)
        .stdout(expected);
}

#[test]
fn stub_command_errors_on_stderr_with_exit_1() {
    // `similar` is the stub example since `serve` went live (TCK-0019).
    ticket()
        .arg("similar")
        .arg("PRJ-0001")
        .assert()
        .code(1)
        .stdout("")
        .stderr(contains(
            "error: not-implemented: this command lands in TCK-0030",
        ));
}

#[test]
fn stub_command_json_envelope_is_exact_with_exit_1() {
    ticket()
        .arg("similar")
        .arg("PRJ-0001")
        .arg("--json")
        .assert()
        .code(1)
        .stdout(concat!(
            "{\"ok\":false,\"error\":{\"code\":\"not-implemented\",",
            "\"message\":\"not-implemented: this command lands in TCK-0030\",",
            "\"details\":{\"ticket\":\"TCK-0030\"}}}\n"
        ))
        .stderr("");
}

#[test]
fn root_json_flag_reaches_the_envelope() {
    // `task <ID>` is live since TCK-0004: outside a project the failure is
    // resolution NotFound — still proof the root `--json` flag shapes the
    // output (stdout envelope, not a markdown stderr line).
    ticket()
        .env_remove("TICKET_PROJECT")
        .arg("--json")
        .arg("task")
        .arg("PRJ-0001")
        .assert()
        .code(1)
        .stdout(contains("\"ok\":false"))
        .stdout(contains("\"code\":\"not-found\""))
        .stderr("");
}

#[test]
fn post_id_flags_are_not_swallowed() {
    // `--json`/`--project` after the ID only survive via the two-stage
    // re-parse (journal Run 1); they must reach the envelope. TCK-0015 made
    // `question add` live, so the failure here is project resolution — the
    // point is the JSON envelope on stdout, not a stub error.
    ticket()
        .args([
            "task",
            "PRJ-0001",
            "question",
            "add",
            "--json",
            "--project",
            "PRJ",
        ])
        .assert()
        .code(1)
        .stdout(contains("\"ok\":false"))
        .stdout(contains("unknown project code \\\"PRJ\\\""))
        .stderr("");
}

#[test]
fn task_alias_t_reports_missing_project_not_stub() {
    // `t PRJ-0001` resolves a project first (TCK-0004 made show live): from
    // a directory without a project the error is the resolution NotFound.
    // Hermetic since the dogfood cutover (the repo root itself is a live
    // `.ticket/` project — the bare walk-up probe would resolve it): an
    // empty temp registry plus a temp CWD leaves nothing to find.
    let registry = tempfile::tempdir().unwrap();
    let nowhere = tempfile::tempdir().unwrap();
    ticket()
        .env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        .env_remove("TICKET_PROJECT")
        .current_dir(nowhere.path())
        .args(["t", "PRJ-0001"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(contains("no Ticket project found"));
}

#[test]
fn unknown_command_exits_2() {
    ticket()
        .arg("bogus")
        .assert()
        .code(2)
        .stderr(contains("error:"));
}

#[test]
fn unknown_flag_exits_2() {
    ticket()
        .arg("--nope")
        .assert()
        .code(2)
        .stderr(contains("error:"));
    ticket()
        .args(["task", "PRJ-0001", "--nope"])
        .assert()
        .code(2)
        .stderr(contains("error:"));
}

#[test]
fn task_without_arguments_prints_help_and_exits_2() {
    // No subcommand and no ID: clap's missing-subcommand error prints the
    // `task` help to stderr and exits 2.
    ticket()
        .arg("task")
        .assert()
        .code(2)
        .stdout("")
        .stderr(contains("Usage: ticket task [OPTIONS] <COMMAND>"))
        .stderr(contains("Create tickets"));
}

#[test]
fn project_flag_without_value_exits_2() {
    ticket().arg("--project").assert().code(2).stderr(contains(
        "a value is required for '--project <CODE>' but none was supplied",
    ));
}

#[test]
fn list_open_conflicts_with_closed_exits_2() {
    ticket()
        .args(["list", "--open", "--closed"])
        .assert()
        .code(2)
        .stderr(contains("cannot be used with '--closed'"));
}

#[test]
fn ticket_project_env_does_not_break_parsing() {
    ticket()
        .env("TICKET_PROJECT", "PRJ")
        .args(["task", "PRJ-0001", "--json"])
        .assert()
        .code(1)
        .stdout(contains("\"ok\":false"));
}

#[test]
fn ticket_project_env_folds_into_the_binary() {
    // Moved from tests/cli_tree.rs (TCK-0003 forward note: set_var was a
    // parallel-test race; assert_cmd `.env()` injects a child-process env).
    // With `task <ID>` live (TCK-0004), resolution makes the folded value
    // observable: an unregistered code fails by code, and an explicit
    // --project wins over the environment.
    let registry = tempfile::tempdir().unwrap();
    ticket()
        .env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        .env("TICKET_PROJECT", "FROM_ENV")
        .env_remove("RUST_LOG")
        .arg("--json")
        .arg("task")
        .arg("PRJ-0001")
        .assert()
        .code(1)
        .stdout(contains("\"code\":\"not-found\""))
        .stdout(contains("FROM_ENV"));
    // Explicit --project beats the environment value.
    ticket()
        .env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        .env("TICKET_PROJECT", "FROM_ENV")
        .arg("--json")
        .arg("--project")
        .arg("EXPLICIT")
        .arg("task")
        .arg("PRJ-0001")
        .assert()
        .code(1)
        .stdout(contains("\"code\":\"not-found\""))
        .stdout(contains("EXPLICIT"))
        .stdout(predicates::str::contains("FROM_ENV").not());
}

#[test]
fn no_rust_log_means_silent_stderr() {
    ticket()
        .env_remove("RUST_LOG")
        .arg("version")
        .assert()
        .success()
        .stderr("");
}
