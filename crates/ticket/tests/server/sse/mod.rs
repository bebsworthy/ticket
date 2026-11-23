//! TCK-0021 end-to-end tests for the SSE change feed
//! (`GET /api/projects/{CODE}/events`; `global`: TCK-st5d's cross-project
//! `GET /api/events`) through the real server binary,
//! read by the recorder client in `common/sse.rs`: `hello`, identity
//! events for API (direct) and CLI-subprocess (watcher-synthetic)
//! writes — including comment/question MUTATIONS (the per-ticket child
//! fingerprints) — per-ticket ordering, `Last-Event-ID` replay (and its
//! honest gaps: underflow, a future id, a restart reset), heartbeat
//! comments, idle silence, and clean stream drops on SIGTERM.
//!
//! TCK-96sw: no wall-clock budgets here (they are the perf leg's,
//! `perf_sse_*` in `tests/perf.rs`). Expected frames are awaited for up
//! to [`EXPECT`]; "nothing else arrives" is the two-sentinel
//! [`assert_quiet`] barrier, never a silence window — except
//! `idle_stream_emits_nothing`, where silence IS the contract.
//!
//! One deliberate omission (documented in the module docs of
//! `src/server/events.rs`): forcing a REAL broadcast lag over loopback
//! would need more unread events than the kernel socket buffers absorb;
//! the `ev: gap` mapping is unit-tested instead.

mod contract;
mod dedupe;
mod external;
mod git;
mod global;
mod resume;

pub(crate) use std::path::{Path, PathBuf};
pub(crate) use std::time::{Duration, Instant};

pub(crate) use serde_json::{json, Value};

pub(crate) use crate::common;
pub(crate) use common::learn::{r, request, run_cli};
pub(crate) use common::serve::{Reply, ServeOpts, Server, SHUTDOWN_DEADLINE};
pub(crate) use common::sse::{assert_quiet, settle, Sentinel, SseClient, EXPECT};

/// `ids` sorted — the order of a sorted list of real ids.
fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids
}

/// One CLI command in the served project (subprocess — the
/// cross-process write source).
fn cli(server: &Server, args: &[&str], stdin: Option<&str>) {
    let output = run_cli(&server.world, &server.root, args, stdin);
    assert_eq!(
        output.status.code(),
        Some(0),
        "cli {args:?} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

/// One API write through the served project's HTTP surface.
fn api(server: &Server, method: &str, path: &str, body: Value) -> Reply {
    let reply = request(
        server.port,
        method,
        path,
        &[("content-type", "application/json")],
        Some(&body.to_string()),
    );
    assert!(
        reply.status == 200 || reply.status == 409,
        "{method} {path} -> {} : {}",
        reply.status,
        reply.body_str()
    );
    reply
}

/// Seed one ticket (`TCK-0001`) with a desc line, one comment
/// (`c-000001`) and one two-suggestion question (`q-000001`) via CLI
/// subprocess writes — the agent-in-terminal Q&A substrate the child
/// mutation tests mutate afterwards.
fn seed_child_rows(server: &Server) -> String {
    cli(server, &["task", "new", "Q&A flow"], None);
    cli(
        server,
        &["task", &r("TCK-0001"), "desc", "set"],
        Some("hello line\n"),
    );
    cli(
        server,
        &[
            "task",
            &r("TCK-0001"),
            "comment",
            "add",
            "--target",
            "desc",
            "--from",
            "L1-C1",
            "--to",
            "L1-C5",
        ],
        Some("original note"),
    );
    cli(
        server,
        &["task", &r("TCK-0001"), "question", "add"],
        Some(r#"{"question":"ship it?","suggestions":[{"text":"yes"},{"text":"no"}]}"#),
    );
    r("TCK-0001")
}

/// Wait for one per-ticket synthetic child event (the fingerprint
/// aggregates carry the ticket, never a row id). Its latency budget is
/// the perf leg's (`perf_sse_cli_write_latency`).
fn expect_child_event(client: &mut SseClient, event: &str, kind: &str, ticket: &str) {
    let frame = client
        .next_named(event, EXPECT)
        .unwrap_or_else(|| panic!("no {event} event for kind {kind:?}"));
    let data = frame.data_json();
    assert_eq!(data["kind"], kind, "{event} payload: {data}");
    assert_eq!(data["ticket"], ticket, "{event} payload: {data}");
    assert!(
        data.get("id").is_none(),
        "per-ticket synthetics carry no row id: {data}"
    );
}
