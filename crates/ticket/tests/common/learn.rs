//! TCK-96sw: the id-learning request/CLI wrappers (TCK-0128: ids are
//! random hash ids). Each test — its own thread — keeps the legacy-looking
//! ids it always wrote as PLACEHOLDERS (`TCK-0001` = the first ticket
//! created in TCK, `c-000001` the first comment, …): [`request`] and
//! [`run_cli`] translate every request path/body and CLI argv/stdin
//! through the thread's [`Ids`] map, and learn each id a successful
//! create returns — in ANY project (`POST /api/projects/<CODE>/tasks`,
//! `task new` in whichever project the cwd selects).
//!
//! Two-world suites (`parity.rs`, `plan_api.rs`) keep one map per twin and
//! do not use this module.

use std::path::Path;
use std::process::Output;

use serde_json::{json, Value};

use super::ids::Ids;
use super::serve::Reply;
use super::world::World;

thread_local! {
    static IDS: Ids = Ids::new();
}

/// Placeholders → real ids.
pub fn r(text: &str) -> String {
    IDS.with(|ids| ids.real(text))
}

/// Real ids → placeholders.
pub fn fake(text: &str) -> String {
    IDS.with(|ids| ids.fake(text))
}

/// Record a created id under its project's next placeholder.
pub fn learn(id: &str) {
    IDS.with(|ids| {
        ids.learn(id);
    });
}

/// [`super::serve::request`] with placeholder translation; a successful
/// `POST /api/projects/<CODE>/tasks` learns the created id, a successful
/// comment/question add learns the new child ids.
pub fn request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Reply {
    let body = body.map(r);
    let reply = super::serve::request(port, method, &r(path), headers, body.as_deref());
    let path_only = path.split('?').next().unwrap_or(path);
    let creates = path_only
        .strip_prefix("/api/projects/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(_, tail)| tail == "tasks");
    if method == "POST" && creates && reply.status == 200 {
        if let Some(id) = reply.json()["data"]["ticket"]["id"].as_str() {
            learn(id);
        }
    }
    // TCK-0131/TCK-5yyv: comment, question and asset ids are random — a
    // successful add learns them as `c-00000N`/`q-00000N`/`a-00000N`
    // placeholders.
    if method == "POST"
        && ["/comments", "/questions", "/assets"]
            .iter()
            .any(|tail| path_only.ends_with(tail))
        && reply.status == 200
    {
        IDS.with(|ids| ids.learn_new_ids(&reply.body_str()));
    }
    reply
}

/// [`super::api::run_cli`] with placeholder translation; a successful
/// `task new` learns the created id, a comment/question/asset add its child id.
pub fn run_cli<I, S>(world: &World, cwd: &Path, args: I, stdin: Option<&str>) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<String> = args.into_iter().map(|arg| r(arg.as_ref())).collect();
    let stdin = stdin.map(r);
    let out = super::api::run_cli(world, cwd, &args, stdin.as_deref());
    let creates = args
        .windows(2)
        .any(|pair| pair[0] == "task" && pair[1] == "new");
    if creates && out.status.success() {
        IDS.with(|ids| {
            ids.learn_output(&String::from_utf8_lossy(&out.stdout));
        });
    }
    let adds = args.windows(2).any(|pair| {
        ["comment", "question", "asset"].contains(&pair[0].as_str()) && pair[1] == "add"
    });
    if adds && out.status.success() {
        IDS.with(|ids| ids.learn_new_ids(&String::from_utf8_lossy(&out.stdout)));
    }
    out
}

/// A [`request`] that must answer 200 + `ok:true`; returns `data`.
pub fn ok(port: u16, method: &str, path: &str, body: Option<&str>) -> Value {
    let reply = request(port, method, path, &[], body);
    assert_eq!(
        reply.status,
        200,
        "{method} {path} -> {}\n{}",
        reply.status,
        reply.body_str()
    );
    let parsed = reply.json();
    assert_eq!(parsed["ok"], json!(true), "{method} {path}");
    parsed["data"].clone()
}

/// A [`request`]'s status and JSON body.
pub fn status(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
    let reply = request(port, method, path, &[], body);
    (reply.status, reply.json())
}

/// The `error.code` of an error envelope.
pub fn error_code(body: &Value) -> &str {
    body["error"]["code"].as_str().expect("error code")
}

/// Create a ticket in TCK over the API (learned); returns `data`.
pub fn create(port: u16, title: &str) -> Value {
    create_in(port, "TCK", title)
}

/// [`create`] in project `code` (`POST /api/projects/{code}/tasks`).
pub fn create_in(port: u16, code: &str, title: &str) -> Value {
    ok(
        port,
        "POST",
        &format!("/api/projects/{code}/tasks"),
        Some(&format!(r#"{{"title":"{title}"}}"#)),
    )
}
