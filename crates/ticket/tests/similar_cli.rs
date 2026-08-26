//! `ticket similar …` in the DEFAULT build (TCK-0030): the command
//! exists and parses (with `--limit`), but is HIDDEN from help (Q-021 —
//! the spec-mandated tree change this ticket owns) and answers with the
//! shared "built without the embeddings feature" error, exit 1 — the
//! exact contract `index` rides (tests/index_cli.rs). The feature-on
//! behavior lives in tests/similar.rs (`#![cfg(feature = "embeddings")]`)
//! — including its own binary-level checks — so this whole file compiles
//! away under the feature.
//!
//! Hermeticity: the three pointer invocations run WITHOUT env injection
//! and are safe BY CONSTRUCTION — the feature-off dispatch returns
//! `embeddings_feature_missing()` before any `resolve()` (the TCK-0029
//! index pattern, code-read + neutral-cwd proven). The API-twin test
//! spawns a DEFAULT-build server inside tempdirs with an injected
//! registry and SPA dir (tests/common/api.rs) — nothing resolves the
//! repo dogfood or the real model cache, and the 501 handler answers
//! before touching the models root.

#![cfg(not(feature = "embeddings"))]

mod common;

use assert_cmd::Command;
use clap::Parser;
use predicates::boolean::PredicateBooleanExt;
use predicates::str::contains;
use ticket::cli::{Cli, Commands};

use common::api::{api_server, request};

fn ticket() -> Command {
    Command::cargo_bin("ticket").expect("cargo builds the ticket binary")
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
fn api_similar_route_on_default_build_answers_501_with_the_hint() {
    // The API twin exists in EVERY build (a 404 would hide it); a
    // DEFAULT-build server answers 501 with the envelope carrying the
    // build-feature hint (TCK-0019's planned-but-unbuilt precedent).
    let server = api_server("SIM");
    let reply = request(server.port, "GET", "/api/tasks/SIM-0001/similar", &[], None);
    assert_eq!(reply.status, 501, "body: {}", reply.body_str());
    assert_eq!(reply.header("content-type"), "application/json");
    let body = reply.json();
    assert_eq!(body["ok"], serde_json::json!(false));
    assert_eq!(body["error"]["code"], serde_json::json!("not-implemented"));
    assert!(
        body["error"]["message"]
            .as_str()
            .expect("message")
            .contains("built without the embeddings feature"),
        "hint in the message: {}",
        body["error"]["message"]
    );
    assert_eq!(
        body["error"]["details"]["feature"],
        serde_json::json!("embeddings")
    );
    assert_eq!(
        body["error"]["details"]["docs"],
        serde_json::json!("docs/adr/0002-embedding-model.md")
    );
    // A stale-index answer could never be confused with it: 501, never
    // 200/409 (the route is inert without the feature).
    assert_ne!(reply.header("cache-control"), "");

    // Wrong method on the known path → the house 405 (the route is
    // registered in the router, not a 404 wildcard).
    let reply = request(
        server.port,
        "POST",
        "/api/tasks/SIM-0001/similar",
        &[],
        None,
    );
    assert_eq!(reply.status, 405);
}
