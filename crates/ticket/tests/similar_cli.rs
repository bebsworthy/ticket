//! `ticket similar …` in the DEFAULT build (TCK-0030): the command
//! exists and parses (with `--limit`), but is HIDDEN from help (Q-021 —
//! the spec-mandated tree change this ticket owns) and answers with the
//! shared "built without the embeddings feature" error, exit 1 — the
//! exact contract `index` rides (tests/index_cli.rs). The feature-on
//! behavior lives in tests/similar.rs (`#![cfg(feature = "embeddings")]`)
//! — including its own binary-level checks — so this whole file compiles
//! away under the feature.
//!
//! TCK-0060 (contract change, human-approved via q-000005): the API twin
//! is no longer a byte-pinned 501 — the route falls back to the
//! title-match FTS core (`data.engine: "fts"`) in EVERY build, so the
//! detail page's similar panel works without embeddings. The CLI surface
//! is unchanged (the command stays embeddings-gated).
//!
//! Hermeticity: the three pointer invocations run WITHOUT env injection
//! and are safe BY CONSTRUCTION — the feature-off dispatch returns
//! `embeddings_feature_missing()` before any `resolve()` (the TCK-0029
//! index pattern, code-read + neutral-cwd proven). The API-twin tests
//! spawn a DEFAULT-build server inside tempdirs with an injected
//! registry and SPA dir (tests/common/api.rs) and seed their tickets
//! through the SAME registry with the CLI binary — nothing resolves the
//! repo dogfood or the real model cache.

#![cfg(not(feature = "embeddings"))]

mod common;

use assert_cmd::Command;
use clap::Parser;
use predicates::boolean::PredicateBooleanExt;
use predicates::str::contains;
use serde_json::Value;
use ticket::cli::{Cli, Commands};

use common::api::{api_server, request, run_cli};
use common::ids::Ids;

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
fn similar_parses_with_and_without_limit() {
    let cli = Cli::try_parse_from(["ticket", "similar", "PRJ-0042"]).expect("similar parses");
    assert!(matches!(
        &cli.command,
        Commands::Similar { id, limit }
        if id == "PRJ-0042" && limit.is_none()
    ));
    let cli = Cli::try_parse_from(["ticket", "similar", "PRJ-0042", "--limit", "5"])
        .expect("similar --limit parses");
    assert!(matches!(
        &cli.command,
        Commands::Similar { id, limit } if id == "PRJ-0042" && *limit == Some(5)
    ));
}

#[test]
fn similar_is_hidden_from_default_help() {
    // Q-021 / TCK-0030: `similar` renders NOWHERE in the default build's
    // help — not the command list, not a usage line, `--help` and `-h`
    // both (the spec's own acceptance: "hidden from help when built
    // without the feature"; this ticket owns the tree change).
    ticket()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicates::str::contains("similar").not());
    ticket()
        .arg("-h")
        .assert()
        .success()
        .stdout(predicates::str::contains("similar").not());
    // The command still exists: explicitly asking for ITS help answers
    // (hidden ≠ gone — a user who finds the name gets usage + the flag).
    ticket()
        .arg("similar")
        .arg("--help")
        .assert()
        .success()
        .stdout(contains("--limit"))
        .stdout(contains("Usage:"));
}

#[test]
fn similar_without_feature_errors_with_pointer() {
    ticket()
        .arg("similar")
        .arg("PRJ-0001")
        .assert()
        .code(1)
        .stdout("")
        .stderr(contains(
            "error: built without the embeddings feature — rebuild the binary with \
             `--features embeddings` to use this command (see \
             docs/adr/0002-embedding-model.md)",
        ));
    // The pointer fires for the --limit form too (the flag parses first,
    // then the feature gate answers).
    ticket()
        .arg("similar")
        .arg("PRJ-0001")
        .arg("--limit")
        .arg("3")
        .assert()
        .code(1)
        .stderr(contains("built without the embeddings feature"));
}

#[test]
fn similar_feature_missing_json_envelope_is_exact() {
    // The shared helper's envelope, pinned byte-exact (the same shape
    // tests/index_cli.rs pins for `index`).
    ticket()
        .arg("--json")
        .arg("similar")
        .arg("PRJ-0001")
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

#[test]
fn api_similar_route_on_default_build_falls_back_to_fts() {
    // TCK-0060 contract change (q-000005): the route exists in EVERY
    // build and answers 200 with the FTS engine's rows — the byte-pinned
    // 501 of TCK-0029/0030 is gone. Seed the served project through the
    // SAME registry with the CLI binary (tempdirs; the server reads the
    // committed SQLite bytes on its next query).
    let server = api_server("SIM");
    let tids = Ids::new();
    for title in [
        "Import drops hand edits",
        "Import drops hand edits quietly",
        "Unrelated cookbook recipe",
    ] {
        let out = run_cli(
            &server.registry_file,
            &server.root,
            ["task", "new", title],
            None,
        );
        assert!(
            out.status.success(),
            "task new failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        tids.learn_output(&String::from_utf8_lossy(&out.stdout));
    }

    let reply = request(
        server.port,
        "GET",
        &tids.real("/api/projects/SIM/tasks/SIM-0001/similar"),
        &[],
        None,
    );
    assert_eq!(reply.status, 200, "body: {}", reply.body_str());
    assert_eq!(reply.header("content-type"), "application/json");
    let body = reply.json();
    assert_eq!(body["ok"], serde_json::json!(true));
    assert_eq!(body["data"]["engine"], serde_json::json!("fts"));
    let rows = body["data"]["rows"].as_array().expect("rows");
    let ids: Vec<&str> = rows
        .iter()
        .map(|row| row["id"].as_str().expect("id"))
        .collect();
    assert_eq!(
        ids,
        vec![tids.id("SIM-0002").as_str()],
        "the title-overlap sibling only — the target NEVER matches itself"
    );
    assert_eq!(
        rows[0]["title"],
        serde_json::json!("Import drops hand edits quietly")
    );
    let snippet = rows[0]["snippet"].as_str().expect("snippet");
    assert!(snippet.contains("«"), "snippet marks the match: {snippet}");
    // FTS row shape: exactly {id, title, snippet} — no cosine, never.
    let mut keys: Vec<&str> = rows[0]
        .as_object()
        .expect("row object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, vec!["id", "snippet", "title"]);
    assert_eq!(body["data"]["shown"], serde_json::json!(1));
    assert_eq!(body["data"]["total"], serde_json::json!(1));
    assert!(
        body["data"].get("warnings").is_none(),
        "the FTS engine never warns: {}",
        reply.body_str()
    );

    // A title nobody shares → 200 with ZERO rows (an empty result is a
    // payload, never an error, and never a fallback classified as one).
    let reply = request(
        server.port,
        "GET",
        &tids.real("/api/projects/SIM/tasks/SIM-0003/similar"),
        &[],
        None,
    );
    assert_eq!(reply.status, 200);
    let body = reply.json();
    assert_eq!(body["data"]["engine"], serde_json::json!("fts"));
    assert_eq!(body["data"]["rows"].as_array().expect("rows").len(), 0);
    assert_eq!(body["data"]["shown"], serde_json::json!(0));

    // Unknown id → the shared 404 envelope; a 404 NEVER falls back.
    let reply = request(
        server.port,
        "GET",
        "/api/projects/SIM/tasks/SIM-zzzz/similar",
        &[],
        None,
    );
    assert_eq!(reply.status, 404);
    assert_eq!(
        reply.json()["error"]["code"],
        serde_json::json!("not-found")
    );

    // Strict query: unknown parameters are 422.
    let reply = request(
        server.port,
        "GET",
        &tids.real("/api/projects/SIM/tasks/SIM-0001/similar?bogus=1"),
        &[],
        None,
    );
    assert_eq!(reply.status, 422);
    assert_eq!(reply.json()["error"]["code"], serde_json::json!("invalid"));

    // Wrong method on the known path → the house 405 (the route is
    // registered in the router, not a 404 wildcard).
    let reply = request(
        server.port,
        "POST",
        &tids.real("/api/projects/SIM/tasks/SIM-0001/similar"),
        &[],
        None,
    );
    assert_eq!(reply.status, 405);
}

#[test]
fn api_similar_fts_default_limit_is_five() {
    // The panel cap (the design's FTS-noise answer): six title-sharing
    // candidates → the default window shows 5 of 6; `?limit=` cuts or
    // opens it (`0` = unlimited, the list convention).
    let server = api_server("LIM");
    let tids = Ids::new();
    let titles: Vec<String> = std::iter::once("Echo probe".to_string())
        .chain(
            ["one", "two", "three", "four", "five", "six"].map(|word| format!("Echo probe {word}")),
        )
        .collect();
    for title in &titles {
        let out = run_cli(
            &server.registry_file,
            &server.root,
            ["task", "new", title.as_str()],
            None,
        );
        assert!(
            out.status.success(),
            "task new failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        tids.learn_output(&String::from_utf8_lossy(&out.stdout));
    }

    let fetch = |suffix: &str| {
        let reply = request(
            server.port,
            "GET",
            &format!(
                "/api/projects/LIM/tasks/{}/similar{suffix}",
                tids.id("LIM-0001")
            ),
            &[],
            None,
        );
        assert_eq!(reply.status, 200, "{}", reply.body_str());
        let body = reply.json();
        assert_eq!(body["data"]["engine"], Value::from("fts"));
        body["data"].clone()
    };

    let data = fetch("");
    assert_eq!(
        data["total"],
        serde_json::json!(6),
        "every Echo-probe sibling scores"
    );
    assert_eq!(
        data["shown"],
        serde_json::json!(5),
        "the default window is SIMILAR_FTS_DEFAULT_LIMIT"
    );
    assert_eq!(data["rows"].as_array().expect("rows").len(), 5);

    assert_eq!(fetch("?limit=2")["shown"], serde_json::json!(2));
    assert_eq!(fetch("?limit=0")["shown"], serde_json::json!(6));
    let reply = request(
        server.port,
        "GET",
        &tids.real("/api/projects/LIM/tasks/LIM-0001/similar?limit=x"),
        &[],
        None,
    );
    assert_eq!(reply.status, 422, "non-numeric limit stays invalid");
}
