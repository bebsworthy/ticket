//! End-to-end tests through the real binary (exit codes are real): help
//! surface, `version`, stub behavior + envelope, parse-error exits.

mod common;

use assert_cmd::Command;
use predicates::boolean::PredicateBooleanExt;
use predicates::str::contains;
use ticket::consts::STORAGE_SCHEMA_VERSION;
use ticket::render::MD_FMT_VERSION;

/// Hermetic world for every invocation (TCK-0104, TCK-46ek): the shared
/// [`common::World`] — empty env plus its own `HOME`, registry and models
/// dir, cwd at the world root. From the crate dir the walk-up would
/// resolve the repo's own dogfood project — and inside a linked git
/// worktree of the repo, redirect to the MAIN checkout's live project. One
/// world per test process (never mutated by these parse/help/feature-gate
/// probes).
fn world() -> &'static common::World {
    static WORLD: std::sync::OnceLock<common::World> = std::sync::OnceLock::new();
    WORLD.get_or_init(common::World::new)
}

fn ticket() -> Command {
    let world = world();
    world.cli(world.root()).cmd()
}

/// TCK-5akk: the real binary prints the pinned help bytes. The goldens
/// are rendered in-process (`render_golden.rs`); this proves the binary
/// path matches them — the root page, and a stage-two page, which shows
/// stage one's external capture hands `--help` to the `task <ID>` parser.
#[test]
fn binary_help_matches_the_goldens() {
    let root = if cfg!(feature = "embeddings") {
        "root-help-embeddings.txt"
    } else {
        "root-help.txt"
    };
    let out = ticket()
        .arg("--help")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(
        String::from_utf8(out).expect("utf-8 help"),
        common::read_golden(root)
    );

    let tree = common::read_golden("help-tree.txt");
    let header = "===== ticket task <ID> comment add --help =====\n";
    let start = tree.find(header).expect("comment add section") + header.len();
    let section = tree[start..]
        .split("\n===== ")
        .next()
        .expect("section body")
        .trim_end();
    let out = ticket()
        .args(["task", "TST-0001", "comment", "add", "--help"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(
        String::from_utf8(out).expect("utf-8 help"),
        format!("{section}\n")
    );
}

/// TCK-47ms: the one-shot `ticket migrate ids` (TCK-0128) is gone — a
/// clap usage error (exit 1 since TCK-pcmt), and the root help no longer
/// names it.
#[test]
fn migrate_command_is_removed() {
    ticket()
        .args(["migrate", "ids"])
        .assert()
        .code(1)
        .stderr(contains("unrecognized subcommand 'migrate'"));
    ticket()
        .arg("--help")
        .assert()
        .success()
        .stdout(contains("migrate").not());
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

// The `similar` stub tests moved to tests/similar_cli.rs with TCK-0030:
// the command is feature-gated (hidden + pointer error in default
// builds, live under `--features embeddings`), so its error-contract
// tests are `#![cfg(not(feature = "embeddings"))]`-gated there — the
// same split TCK-0029 used for `index` (tests/index_cli.rs).

#[test]
fn root_json_flag_reaches_the_envelope() {
    // `task <ID>` is live since TCK-0004: outside a project the failure is
    // resolution NotFound — still proof the root `--json` flag shapes the
    // output (stdout envelope, not a markdown stderr line). Hermetic
    // (TCK-0102): run from a temp dir with a temp HOME/registry — from the
    // crate dir the walk-up resolved the repo's own dogfood project (and,
    // in a git worktree, silently created an empty DB there).
    let world = common::World::new();
    world
        .cli(world.root())
        .cmd()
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
    let world = common::World::new();
    world
        .cli(&world.dir("nowhere"))
        .cmd()
        .args(["t", "PRJ-0001"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(contains("no Ticket project found"));
}

// TCK-pcmt (SPEC §6): clap usage errors exit 1 — never clap's own 2,
// which means only needs-attention. Markdown mode keeps clap's text on
// stderr with an empty stdout; `--json` anywhere in argv puts the `usage`
// envelope on stdout with an empty stderr.

#[test]
fn unknown_command_exits_1() {
    ticket()
        .arg("bogus")
        .assert()
        .code(1)
        .stdout("")
        .stderr(contains("error: unrecognized subcommand 'bogus'"));
}

#[test]
fn unknown_flag_exits_1() {
    ticket()
        .arg("--nope")
        .assert()
        .code(1)
        .stdout("")
        .stderr(contains("error:"));
    ticket()
        .args(["task", "PRJ-0001", "--nope"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(contains("error:"));
}

#[test]
fn task_without_arguments_prints_help_and_exits_1() {
    // No subcommand and no ID: clap's missing-subcommand error prints the
    // `task` help to stderr — a usage error, exit 1.
    ticket()
        .arg("task")
        .assert()
        .code(1)
        .stdout("")
        .stderr(contains("Usage: ticket task [OPTIONS] <COMMAND>"))
        .stderr(contains("Create tickets"));
}

#[test]
fn project_flag_without_value_exits_1() {
    ticket().arg("--project").assert().code(1).stderr(contains(
        "a value is required for '--project <CODE>' but none was supplied",
    ));
}

#[test]
fn list_open_conflicts_with_closed_exits_1() {
    ticket()
        .args(["list", "--open", "--closed"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(contains("cannot be used with '--closed'"));
}

#[test]
fn move_top_conflicts_with_bottom_exits_1() {
    // A stage-two (`task <ID> …`) usage error takes the same path.
    ticket()
        .args(["task", "PRJ-0001", "move", "todo", "--top", "--bottom"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(contains(
            "error: the argument '--top' cannot be used with '--bottom'",
        ));
}

/// Run `args`, expect exit 1 with an empty stderr and one `usage` error
/// envelope on stdout; returns the parsed envelope.
fn usage_envelope(args: &[&str]) -> serde_json::Value {
    let out = ticket()
        .args(args)
        .assert()
        .code(1)
        .stderr("")
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(out).expect("utf-8 stdout");
    assert_eq!(text.lines().count(), 1, "one envelope line: {text:?}");
    let env: serde_json::Value = serde_json::from_str(&text).expect("JSON envelope");
    assert_eq!(env["ok"], false, "{env}");
    assert_eq!(env["error"]["code"], "usage", "{env}");
    env
}

#[test]
fn usage_errors_under_json_emit_the_usage_envelope() {
    // `--json` before the subcommand, after it, and after a stage-two
    // `task <ID>` (the stage-one capture swallows it — argv is scanned).
    let env = usage_envelope(&["--json", "bogus"]);
    assert_eq!(env["error"]["message"], "unrecognized subcommand 'bogus'");
    assert_eq!(env["error"]["details"]["clap_kind"], "invalid-subcommand");
    let text = env["error"]["details"]["text"].as_str().expect("text");
    assert!(
        text.starts_with("error: unrecognized subcommand 'bogus'"),
        "{text}"
    );
    assert!(text.contains("Usage: ticket"), "{text}");
    assert!(!text.contains('\u{1b}'), "no ANSI colour in JSON: {text:?}");

    let env = usage_envelope(&["list", "--open", "--closed", "--json"]);
    assert_eq!(
        env["error"]["message"],
        "the argument '--open' cannot be used with '--closed'"
    );
    assert_eq!(env["error"]["details"]["clap_kind"], "argument-conflict");

    let env = usage_envelope(&[
        "task", "PRJ-0001", "move", "todo", "--top", "--bottom", "--json",
    ]);
    assert_eq!(
        env["error"]["message"],
        "the argument '--top' cannot be used with '--bottom'"
    );
    assert_eq!(env["error"]["details"]["clap_kind"], "argument-conflict");

    let env = usage_envelope(&["task", "PRJ-0001", "--json", "--nope"]);
    assert_eq!(env["error"]["details"]["clap_kind"], "unknown-argument");

    // A missing subcommand renders as help, so the message falls back.
    let env = usage_envelope(&["--json", "task"]);
    assert_eq!(
        env["error"]["message"],
        "a required subcommand or argument is missing"
    );
}

#[test]
fn json_after_a_double_dash_is_a_value_not_the_flag() {
    // Past `--`, `--json` is positional: the usage error stays markdown.
    ticket()
        .args(["bogus", "--", "--json"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(contains("error: unrecognized subcommand 'bogus'"));
}

#[test]
fn help_and_version_still_exit_0_under_json() {
    // DisplayHelp / DisplayVersion keep clap's stdout output and exit 0,
    // `--json` or not — help is never an envelope.
    for args in [
        vec!["--help", "--json"],
        vec!["list", "--json", "--help"],
        vec!["task", "PRJ-0001", "--json", "--help"],
    ] {
        ticket()
            .args(&args)
            .assert()
            .success()
            .stderr("")
            .stdout(contains("Usage: ticket"));
    }
    ticket()
        .args(["--json", "--version"])
        .assert()
        .success()
        .stderr("")
        .stdout(format!("ticket {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn ticket_project_env_folds_into_the_binary() {
    // Moved from tests/cli_tree.rs (TCK-0003 forward note: set_var was a
    // parallel-test race; assert_cmd `.env()` injects a child-process env).
    // With `task <ID>` live (TCK-0004), resolution makes the folded value
    // observable: an unregistered code fails by code, and an explicit
    // --project wins over the environment.
    let world = common::World::new();
    world
        .cli(world.root())
        .env("TICKET_PROJECT", "FROM_ENV")
        .cmd()
        .arg("--json")
        .arg("task")
        .arg("PRJ-0001")
        .assert()
        .code(1)
        .stdout(contains("\"code\":\"not-found\""))
        .stdout(contains("FROM_ENV"));
    // Explicit --project beats the environment value.
    world
        .cli(world.root())
        .env("TICKET_PROJECT", "FROM_ENV")
        .cmd()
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
    // The world env never carries RUST_LOG (TCK-46ek allowlist).
    ticket().arg("version").assert().success().stderr("");
}

// --- TCK-46ek: harness guards --------------------------------------------------------
// They live here (not in `common/`) so they run once, not in every suite
// that declares `mod common;`.

/// `World::command` hands a child exactly the allowlist — nothing of the
/// developer's shell — with `HOME` inside the world root.
#[test]
fn world_command_env_is_exactly_the_allowlist() {
    let world = common::World::new();
    let out = world
        .command("/usr/bin/env")
        .output()
        .expect("spawn /usr/bin/env");
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).expect("utf8 env");
    let mut got: Vec<(&str, &str)> = text
        .lines()
        .map(|line| line.split_once('=').unwrap_or((line, "")))
        .collect();
    got.sort();
    let mut keys: Vec<&str> = got.iter().map(|(key, _)| *key).collect();
    keys.dedup();
    let mut want: Vec<&str> = common::world::ALLOWLIST
        .iter()
        .copied()
        .filter(|key| !matches!(*key, "PATH" | "TMPDIR") || std::env::var_os(key).is_some())
        .collect();
    want.sort();
    assert_eq!(keys, want, "child env:\n{text}");
    let home = got
        .iter()
        .find(|(key, _)| *key == "HOME")
        .map(|(_, value)| std::path::PathBuf::from(value))
        .expect("HOME set");
    assert!(
        world.contains(&home),
        "HOME {} outside the world",
        home.display()
    );
    assert_eq!(home, world.home());
}

/// No `.actor()` means no actor: neither the developer's `TICKET_ACTOR`
/// nor their git `user.name` reaches the child, so a claim refuses.
#[test]
fn cli_without_actor_has_no_identity() {
    let world = common::World::new();
    let project = world.dir("project");
    world.cli(&project).run(["init", "TCK"]).ok();
    let id = world.cli(&project).run(["task", "new", "Claim me"]);
    id.ok();
    let id = id.stdout.lines().next().expect("id line").to_string();
    let out = world.cli(&project).run(["--json", "task", &id, "claim"]);
    out.code(1);
    let envelope = out.json();
    assert_eq!(envelope["ok"], false, "{}", out.stdout);
    let message = envelope["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("no actor identity"), "{}", out.stdout);
    // And the opt-in works: the same claim as an explicit actor succeeds.
    world
        .cli(&project)
        .actor("agent-a")
        .run(["task", &id, "claim"])
        .ok();
}

/// Every binary spawn goes through `tests/common/` (World + Cli): outside
/// it no suite names the binary directly.
#[test]
fn no_suite_spawns_the_binary_outside_common() {
    // Built by concatenation so this file does not match itself.
    let needles = [
        concat!("cargo", "_bin("),
        concat!("CARGO_BIN", "_EXE_ticket"),
    ];
    let tests = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut stack = vec![tests.clone()];
    let mut offenders = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read tests dir").flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path != tests.join("common") && path != tests.join("fixtures") {
                    stack.push(path);
                }
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).expect("read suite");
                for needle in needles {
                    if text.contains(needle) {
                        offenders.push(format!("{} ({needle})", path.display()));
                    }
                }
            }
        }
    }
    offenders.sort();
    assert!(
        offenders.is_empty(),
        "spawn the binary through common::World / common::cli instead:\n{}",
        offenders.join("\n")
    );
}
