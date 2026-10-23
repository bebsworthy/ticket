//! `ticket index …` in the DEFAULT build (TCK-0029): the command exists
//! and parses, but is HIDDEN from help (Q-021 — the frozen TCK-0001 help
//! bytes must never change) and answers with the shared
//! "built without the embeddings feature" error, exit 1. The feature-on
//! behavior lives in tests/embed.rs (`#![cfg(feature = "embeddings")]`)
//! — including its own binary-level parse checks — so this whole file
//! compiles away under the feature.

#![cfg(not(feature = "embeddings"))]

use assert_cmd::Command;
use clap::Parser;
use predicates::boolean::PredicateBooleanExt;
use predicates::str::contains;
use ticket::cli::{Cli, Commands, IndexCommand};

/// Hermetic world for every invocation (TCK-0104): a temp CWD, `HOME`,
/// registry and models dir. From the crate dir the walk-up would resolve
/// the repo's own dogfood project — and inside a linked git worktree of
/// the repo, redirect to the MAIN checkout's live project. One world per
/// test process (never mutated by these parse/help/feature-gate probes).
fn world() -> &'static std::path::Path {
    static WORLD: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    WORLD
        .get_or_init(|| tempfile::tempdir().expect("tempdir"))
        .path()
}

fn ticket() -> Command {
    let world = world();
    let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
    cmd.current_dir(world)
        .env("HOME", world)
        .env("TICKET_REGISTRY", world.join("projects.toml"))
        .env("TICKET_EMBED_MODELS_DIR", world.join("models"))
        .env_remove("TICKET_PROJECT")
        .env_remove("TICKET_WORKTREE");
    cmd
}

#[test]
fn index_subcommands_parse() {
    let cli = Cli::try_parse_from(["ticket", "index", "status"]).expect("index status parses");
    assert!(matches!(
        &cli.command,
        Commands::Index {
            command: IndexCommand::Status
        }
    ));
    let cli = Cli::try_parse_from(["ticket", "index", "build"]).expect("index build parses");
    assert!(matches!(
        &cli.command,
        Commands::Index {
            command: IndexCommand::Build { force: false }
        }
    ));
    let cli = Cli::try_parse_from(["ticket", "index", "build", "--force"]).expect("--force parses");
    assert!(matches!(
        &cli.command,
        Commands::Index {
            command: IndexCommand::Build { force: true }
        }
    ));
}

#[test]
fn index_is_hidden_from_default_help() {
    // The default build's help must stay byte-identical (TCK-0001 froze
    // the surface): `index` renders NOWHERE — not the command list, not
    // a usage line.
    ticket()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicates::str::contains("\n  index").not());
    // Same for the compact `ticket -h` form.
    ticket()
        .arg("-h")
        .assert()
        .success()
        .stdout(predicates::str::contains("index").not());
}

#[test]
fn index_status_without_feature_errors_with_pointer() {
    ticket()
        .arg("index")
        .arg("status")
        .assert()
        .code(1)
        .stdout("")
        .stderr(contains(
            "error: built without the embeddings feature — rebuild the binary with \
             `--features embeddings` to use this command (see \
             docs/adr/0002-embedding-model.md)",
        ));
}

#[test]
fn index_build_without_feature_errors_too() {
    ticket()
        .arg("index")
        .arg("build")
        .arg("--force")
        .assert()
        .code(1)
        .stdout("")
        .stderr(contains("built without the embeddings feature"));
}

#[test]
fn index_feature_missing_json_envelope_is_exact() {
    // The envelope shape every error uses (code/message/details), pinned
    // byte-exact for the shared helper — TCK-0030's `similar` reuses it.
    ticket()
        .arg("--json")
        .arg("index")
        .arg("status")
        .assert()
        .code(1)
        .stdout(
            "{\"ok\":false,\"error\":{\"code\":\"not-implemented\",\"message\":\"built \
             without the embeddings feature — rebuild the binary with `--features \
             embeddings` to use this command (see docs/adr/0002-embedding-model.md)\",\
             \"details\":{\"docs\":\"docs/adr/0002-embedding-model.md\",\"feature\":\
             \"embeddings\",\"ticket\":\"TCK-0029\"}}}\n",
        )
        .stderr("");
}
