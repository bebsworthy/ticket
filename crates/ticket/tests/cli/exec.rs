//! End-to-end tests through the real binary (exit codes are real): help
//! surface, `version`, stub behavior + envelope, parse-error exits.

use crate::common;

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

// The `similar` stub tests moved to tests/cli/similar_stub.rs with TCK-0030:
// the command is feature-gated (hidden + pointer error in default
// builds, live under `--features embeddings`), so its error-contract
// tests are `#[cfg(not(feature = "embeddings"))]`-gated in `cli/main.rs` — the
// same split TCK-0029 used for `index` (tests/cli/index.rs).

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

// TCK-pcmt (SPEC §6): clap usage errors exit 1 with the `usage` envelope
// under `--json` — swept over every command path, with the conflict /
// missing-value / missing-subcommand shapes, in `tests/cli/errors.rs`
// (TCK-qhck). What stays here are the edges that sweep does not take.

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
    // Moved from tests/contract/cli_tree.rs (TCK-0003 forward note: set_var was a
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

/// No git below a world child leaves background maintenance behind
/// (TCK-59dk): not the command itself, not the `receive-pack` of a local
/// push (which drops `-c` settings). `GIT_TRACE` names every child git runs.
#[test]
fn world_git_never_spawns_background_maintenance() {
    if !common::require_git() {
        return;
    }
    let world = common::World::new();
    let origin = world.dir("origin.git");
    let repo = world.dir("repo");
    let trace = world.root().join("trace");
    let git = |cwd: &std::path::Path, args: &[&str]| {
        let out = world
            .command("git")
            .current_dir(cwd)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .env("GIT_TRACE", &trace)
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {args:?}: {out:?}");
    };
    git(&origin, &["init", "-q", "--bare"]);
    git(&repo, &["init", "-q"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
    let url = origin.to_str().expect("utf8 path");
    git(&repo, &["push", "-q", url, "HEAD:refs/heads/main"]);
    git(&repo, &["fetch", "-q", url, "main"]);
    git(&repo, &["merge", "-q", "FETCH_HEAD"]);
    let trace = std::fs::read_to_string(&trace).expect("trace");
    assert!(
        trace.contains("receive-pack"),
        "the push is traced:\n{trace}"
    );
    for word in ["maintenance", "git gc", "repack"] {
        assert!(!trace.contains(word), "git ran `{word}`:\n{trace}");
    }
}

/// Every binary spawn and every git goes through `tests/common/` (World +
/// Cli): outside it no suite names the binary or starts its own git.
#[test]
fn no_suite_spawns_the_binary_or_git_outside_common() {
    // Built by concatenation so this file does not match itself.
    let needles = [
        concat!("cargo", "_bin("),
        concat!("CARGO_BIN", "_EXE_ticket"),
        // TCK-59dk: a git spawned outside a World runs with the developer's
        // config and background maintenance.
        concat!("Command::new(", "\"git\")"),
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
        "spawn the binary and git through common::World / common::cli instead:\n{}",
        offenders.join("\n")
    );
}
