//! TCK-0pk8: the route × error-status table, and the guard that keeps it
//! honest. One server (projects TCK + ALP, one seeded ticket each) runs
//! [`ERROR_ROWS`] — unknown project, cross-project ids, nested 405s,
//! unknown sub-ids, an unknown work stream — and proves none of them
//! wrote anything (a `dump_db` diff of both projects).
//! [`every_router_route_has_success_and_error_rows`] scans the router in
//! `src/server/api.rs` and fails until every `(method, template)` it
//! declares has an error row here and a named 200 test in
//! [`SUCCESS_ROUTES`].
//!
//! Also here: the body-cap boundary (16 MiB is the cap and there is no
//! 413 — an over-cap body is the house 422 `invalid`), the asset caption
//! and delete shapes, and a release of another actor's stream.

use std::collections::BTreeSet;
use std::path::Path;

use crate::common;
use common::api::{assert_error_envelopes_equal, dump_db, request_bytes};
use common::learn::{create, create_in, error_code, ok, r, request, status};
use common::serve::{ServeOpts, Server};
use serde_json::{json, Value};

/// The server's actor in this module (claims need one).
const ACTOR: &str = "agent-s";

/// One error row: a request, the status and `error.code` it must answer.
/// Paths and bodies use placeholder ids (`common::learn`).
struct Row {
    method: &'static str,
    path: &'static str,
    body: Option<&'static str>,
    status: u16,
    code: &'static str,
}

const fn row(
    method: &'static str,
    path: &'static str,
    body: Option<&'static str>,
    status: u16,
    code: &'static str,
) -> Row {
    Row {
        method,
        path,
        body,
        status,
        code,
    }
}

const NF: &str = "not-found";
const NA: &str = "method-not-allowed";

const DOC_CREATE: &str = r#"{"path":"a.md","content":"x"}"#;
const DOC_SAVE: &str = r#"{"path":"a.md","hash":"0","content":"x"}"#;
const DOC_COMMENT: &str = r#"{"path":"a.md","hash":"0","from":"L1-C1","to":"L1-C2","text":"x"}"#;

/// The table. Every row is an error, so none of them may write.
#[rustfmt::skip]
const ERROR_ROWS: &[Row] = &[
    // --- unknown project: every project-scoped route → 404 naming NOPE ---
    row("GET", "/api/projects/NOPE", None, 404, NF),
    row("GET", "/api/projects/NOPE/tasks", None, 404, NF),
    row("POST", "/api/projects/NOPE/tasks", Some(r#"{"title":"x"}"#), 404, NF),
    row("GET", "/api/projects/NOPE/tasks/TCK-0001", None, 404, NF),
    row("PATCH", "/api/projects/NOPE/tasks/TCK-0001", Some(r#"{"title":"x"}"#), 404, NF),
    row("DELETE", "/api/projects/NOPE/tasks/TCK-0001", None, 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/restore", None, 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/claim", None, 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/heartbeat", None, 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/reclaim", None, 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/unclaim", None, 404, NF),
    row("GET", "/api/projects/NOPE/tasks/TCK-0001/desc", None, 404, NF),
    row("PUT", "/api/projects/NOPE/tasks/TCK-0001/desc", Some(r#"{"content":"x\n"}"#), 404, NF),
    row("GET", "/api/projects/NOPE/tasks/TCK-0001/spec", None, 404, NF),
    row("PUT", "/api/projects/NOPE/tasks/TCK-0001/spec", Some(r#"{"content":"x\n"}"#), 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/desc/append", Some(r#"{"content":"x\n"}"#), 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/spec/append", Some(r#"{"content":"x\n"}"#), 404, NF),
    row("GET", "/api/projects/NOPE/tasks/TCK-0001/report", None, 404, NF),
    row("PUT", "/api/projects/NOPE/tasks/TCK-0001/report", Some(r#"{"content":"x\n"}"#), 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/report/append", Some(r#"{"content":"x\n"}"#), 404, NF),
    row("GET", "/api/projects/NOPE/tasks/TCK-0001/comments", None, 404, NF),
    row(
        "POST",
        "/api/projects/NOPE/tasks/TCK-0001/comments",
        Some(r#"{"target":"desc","from":"L1-C1","to":"L1-C4","text":"x"}"#),
        404,
        NF,
    ),
    row("PATCH", "/api/projects/NOPE/tasks/TCK-0001/comments/c-000001", Some(r#"{"status":"closed"}"#), 404, NF),
    row("DELETE", "/api/projects/NOPE/tasks/TCK-0001/comments/c-000001", None, 404, NF),
    row("GET", "/api/projects/NOPE/tasks/TCK-0001/questions", None, 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/questions", Some(r#"{"question":"x?"}"#), 404, NF),
    row("PATCH", "/api/projects/NOPE/tasks/TCK-0001/questions/q-000001", Some(r#"{"question":"x?"}"#), 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/questions/q-000001/approve", Some(r#"{"suggestion":1}"#), 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/questions/q-000001/answer", Some(r#"{"text":"x"}"#), 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/questions/q-000001/resolve", None, 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/questions/q-000001/reopen", None, 404, NF),
    row("DELETE", "/api/projects/NOPE/tasks/TCK-0001/questions/q-000001/approve", None, 404, NF),
    row("DELETE", "/api/projects/NOPE/tasks/TCK-0001/questions/q-000001/approve/1", None, 404, NF),
    row("DELETE", "/api/projects/NOPE/tasks/TCK-0001/questions/q-000001/answer", None, 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/questions/q-000001/clarify", Some(r#"{"note":"x"}"#), 404, NF),
    row("DELETE", "/api/projects/NOPE/tasks/TCK-0001/questions/q-000001/clarify", None, 404, NF),
    row("GET", "/api/projects/NOPE/history", None, 404, NF),
    row("GET", "/api/projects/NOPE/questions", None, 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/links", Some(r#"{"kind":"blocks","other":"TCK-0002"}"#), 404, NF),
    row("DELETE", "/api/projects/NOPE/tasks/TCK-0001/links", Some(r#"{"kind":"blocks","other":"TCK-0002"}"#), 404, NF),
    row("GET", "/api/projects/NOPE/tasks/TCK-0001/assets", None, 404, NF),
    row("POST", "/api/projects/NOPE/tasks/TCK-0001/assets?filename=x.txt", Some("x"), 404, NF),
    row("GET", "/api/projects/NOPE/tasks/TCK-0001/assets/a-000001", None, 404, NF),
    row("PUT", "/api/projects/NOPE/tasks/TCK-0001/assets/a-000001", Some("x"), 404, NF),
    row("PATCH", "/api/projects/NOPE/tasks/TCK-0001/assets/a-000001", Some(r#"{"caption":"x"}"#), 404, NF),
    row("DELETE", "/api/projects/NOPE/tasks/TCK-0001/assets/a-000001", None, 404, NF),
    row("GET", "/api/projects/NOPE/tasks/TCK-0001/assets/a-000001/versions", None, 404, NF),
    row("GET", "/api/projects/NOPE/tasks/TCK-0001/assets/by-name/seed.txt", None, 404, NF),
    row("GET", "/api/projects/NOPE/tasks/TCK-0001/chain", None, 404, NF),
    row("GET", "/api/projects/NOPE/tasks/TCK-0001/brief", None, 404, NF),
    row("GET", "/api/projects/NOPE/tasks/TCK-0001/similar", None, 404, NF),
    row("GET", "/api/projects/NOPE/refs?id=TCK-0001", None, 404, NF),
    row("GET", "/api/projects/NOPE/docs", None, 404, NF),
    row("GET", "/api/projects/NOPE/docs/file?path=README.md", None, 404, NF),
    row("PUT", "/api/projects/NOPE/docs/file", Some(DOC_SAVE), 404, NF),
    row("POST", "/api/projects/NOPE/docs/file", Some(DOC_CREATE), 404, NF),
    row("GET", "/api/projects/NOPE/docs/raw?path=README.md", None, 404, NF),
    row("GET", "/api/projects/NOPE/docs/comments", None, 404, NF),
    row("POST", "/api/projects/NOPE/docs/comments", Some(DOC_COMMENT), 404, NF),
    row("PATCH", "/api/projects/NOPE/docs/comments/c-000001", Some(r#"{"status":"closed"}"#), 404, NF),
    row("DELETE", "/api/projects/NOPE/docs/comments/c-000001", None, 404, NF),
    row("GET", "/api/projects/NOPE/activity", None, 404, NF),
    row("GET", "/api/projects/NOPE/changes", None, 404, NF),
    row("POST", "/api/projects/NOPE/changes/seen", Some(r#"{"token":"x"}"#), 404, NF),
    row("GET", "/api/projects/NOPE/templates", None, 404, NF),
    row("GET", "/api/projects/NOPE/themes", None, 404, NF),
    row("POST", "/api/projects/NOPE/themes", Some(r#"{"name":"X"}"#), 404, NF),
    row("PATCH", "/api/projects/NOPE/themes/ops", Some(r#"{"name":"X"}"#), 404, NF),
    row("DELETE", "/api/projects/NOPE/themes/ops", None, 404, NF),
    row("GET", "/api/projects/NOPE/streams", None, 404, NF),
    row("PUT", "/api/projects/NOPE/streams", Some("## A\n- TCK-0001\n"), 404, NF),
    row("DELETE", "/api/projects/NOPE/streams", None, 404, NF),
    row("POST", "/api/projects/NOPE/streams/A/claim", None, 404, NF),
    row("POST", "/api/projects/NOPE/streams/A/release", None, 404, NF),
    row("GET", "/api/projects/NOPE/streams/A/next", None, 404, NF),
    row("GET", "/api/projects/NOPE/search?q=x", None, 404, NF),
    row("GET", "/api/projects/NOPE/query?q=x", None, 404, NF),
    row("GET", "/api/projects/NOPE/similar?q=x", None, 404, NF),
    row("GET", "/api/projects/NOPE/index", None, 404, NF),
    row("POST", "/api/projects/NOPE/index", None, 404, NF),
    row("GET", "/api/projects/NOPE/sync", None, 404, NF),
    row("POST", "/api/projects/NOPE/sync", None, 404, NF),
    row("GET", "/api/projects/NOPE/events", None, 404, NF),
    // --- cross project: ALP's id under TCK's path → 404, no side effect ---
    row("PATCH", "/api/projects/TCK/tasks/ALP-0001", Some(r#"{"title":"x"}"#), 404, NF),
    row("DELETE", "/api/projects/TCK/tasks/ALP-0001", None, 404, NF),
    row("PUT", "/api/projects/TCK/tasks/ALP-0001/desc", Some(r#"{"content":"x\n"}"#), 404, NF),
    row(
        "POST",
        "/api/projects/TCK/tasks/ALP-0001/comments",
        Some(r#"{"target":"desc","from":"L1-C1","to":"L1-C4","text":"x"}"#),
        404,
        NF,
    ),
    row("POST", "/api/projects/TCK/tasks/ALP-0001/claim", None, 404, NF),
    // --- nested 405s: a method miss on a known route ---
    row("POST", "/api/health", None, 405, NA),
    row("POST", "/api/projects", None, 405, NA),
    row("POST", "/api/questions", None, 405, NA),
    row("POST", "/api/lookup?q=x", None, 405, NA),
    row("POST", "/api/events", None, 405, NA),
    row("PUT", "/api/projects/TCK/tasks/TCK-0001/comments/c-000001", Some(r#"{"status":"closed"}"#), 405, NA),
    row("GET", "/api/projects/TCK/tasks/TCK-0001/questions/q-000001/answer", None, 405, NA),
    row("GET", "/api/projects/TCK/streams/A/claim", None, 405, NA),
    row("POST", "/api/projects/TCK/themes/ops", Some(r#"{"name":"X"}"#), 405, NA),
    row("POST", "/api/projects/TCK/tasks/TCK-0001/assets/a-000001", Some("x"), 405, NA),
    row("PUT", "/api/projects/TCK/tasks/TCK-0001/assets/by-name/seed.txt", Some("x"), 405, NA),
    row("GET", "/api/projects/TCK/tasks/TCK-0001/restore", None, 405, NA),
    row("POST", "/api/projects/TCK/similar?q=x", None, 405, NA),
    row("PUT", "/api/projects/TCK/index", None, 405, NA),
    // --- documents: strict queries, and nothing without a git repository ---
    row("POST", "/api/projects/TCK/docs", None, 405, NA),
    row("GET", "/api/projects/TCK/docs?path=x", None, 422, "invalid"),
    row("GET", "/api/projects/TCK/docs/file", None, 422, "invalid"),
    row("GET", "/api/projects/TCK/docs/file?path=a&path=b", None, 422, "invalid"),
    row("GET", "/api/projects/TCK/docs/file?path=a.md&download=1", None, 422, "invalid"),
    row("PUT", "/api/projects/TCK/docs/file", Some(DOC_SAVE), 404, NF),
    row("PUT", "/api/projects/TCK/docs/file", Some(r#"{"path":"a.md","content":"x"}"#), 422, "invalid"),
    row("PUT", "/api/projects/TCK/docs/file", Some(r#"{"path":"a.md","hash":"0","content":"x","force":true}"#), 422, "invalid"),
    row("POST", "/api/projects/TCK/docs/file", Some(DOC_CREATE), 422, "invalid"),
    row("POST", "/api/projects/TCK/docs/file", Some(DOC_SAVE), 422, "invalid"),
    row("POST", "/api/projects/TCK/docs/file", Some(r#"{"path":"a.md"}"#), 422, "invalid"),
    row("DELETE", "/api/projects/TCK/docs/file", None, 405, NA),
    row("GET", "/api/projects/TCK/docs/raw", None, 422, "invalid"),
    row("GET", "/api/projects/TCK/docs/raw?path=a.md&x=1", None, 422, "invalid"),
    row("GET", "/api/projects/TCK/docs/raw?path=a.md", None, 404, NF),
    row("GET", "/api/projects/TCK/docs/comments?status=open", None, 422, "invalid"),
    row("GET", "/api/projects/TCK/docs/comments?path=a.md", None, 404, NF),
    row("POST", "/api/projects/TCK/docs/comments", Some(DOC_COMMENT), 404, NF),
    row("POST", "/api/projects/TCK/docs/comments", Some(r#"{"path":"a.md"}"#), 422, "invalid"),
    row("PATCH", "/api/projects/TCK/docs/comments/c-000001", Some(r#"{"text":"x","status":"open"}"#), 422, "invalid"),
    row("PATCH", "/api/projects/TCK/docs/comments/c-000001", Some(r#"{"status":"done"}"#), 422, "invalid"),
    row("PATCH", "/api/projects/TCK/docs/comments/c-000001", Some(r#"{"text":"x"}"#), 404, NF),
    row("DELETE", "/api/projects/TCK/docs/comments/c-000001", Some("x"), 422, "invalid"),
    row("DELETE", "/api/projects/TCK/docs/comments/c-000001", None, 404, NF),
    row("GET", "/api/projects/TCK/docs/comments/c-000001", None, 405, NA),
    // --- similarity: strict queries, and a body-less build ---
    row("GET", "/api/projects/TCK/similar", None, 422, "invalid"),
    row("GET", "/api/projects/TCK/similar?q=%20", None, 422, "invalid"),
    row("GET", "/api/projects/TCK/similar?q=x&limit=y", None, 422, "invalid"),
    row("GET", "/api/projects/TCK/similar?q=x&scope=title", None, 422, "invalid"),
    row("GET", "/api/projects/TCK/index?x=1", None, 422, "invalid"),
    row("POST", "/api/projects/TCK/index", Some(r#"{"force":true}"#), 422, "invalid"),
    // --- unknown sub-ids under a real ticket → 404 ---
    row("PATCH", "/api/projects/TCK/tasks/TCK-0001/comments/c-zzzzzz", Some(r#"{"status":"closed"}"#), 404, NF),
    row("POST", "/api/projects/TCK/tasks/TCK-0001/questions/q-zzzzzz/answer", Some(r#"{"text":"x"}"#), 404, NF),
    row("PATCH", "/api/projects/TCK/tasks/TCK-0001/assets/a-zzzzzz", Some(r#"{"caption":"x"}"#), 404, NF),
    row("PUT", "/api/projects/TCK/tasks/TCK-0001/assets/a-zzzzzz", Some("x"), 404, NF),
    row("GET", "/api/projects/TCK/tasks/TCK-0001/assets/a-zzzzzz/versions", None, 404, NF),
    row("GET", "/api/projects/TCK/tasks/TCK-0001/assets/by-name/nope.txt", None, 404, NF),
    row("GET", "/api/projects/TCK/tasks/TCK-0001/assets/by-name/..%2fseed.txt", None, 400, "invalid"),
    // --- asset edits: both halves of a PATCH are checked before either lands ---
    row("PATCH", "/api/projects/TCK/tasks/TCK-0001/assets/a-000001", Some(r#"{"caption":"x","filename":".."}"#), 422, "invalid"),
    row("PATCH", "/api/projects/TCK/tasks/TCK-0001/assets/a-000001", Some(r#"{"caption":"x","filename":null}"#), 422, "invalid"),
    row("PATCH", "/api/projects/TCK/tasks/TCK-0001/assets/a-000001", Some(r#"{"capton":"x"}"#), 422, "invalid"),
    row("PUT", "/api/projects/TCK/tasks/TCK-0001/assets/a-000001", Some(""), 422, "invalid"),
    row("PATCH", "/api/projects/TCK/themes/nope", Some(r#"{"name":"X"}"#), 404, NF),
    // --- the cross-project inbox: a strict query ---
    row("GET", "/api/projects/TCK/activity?since=HEAD", None, 422, "invalid"),
    row("GET", "/api/projects/TCK/changes?since=HEAD", None, 422, "invalid"),
    row("POST", "/api/projects/TCK/changes/seen", Some(r#"{"token":"stale"}"#), 409, "conflict"),
    row("GET", "/api/questions?status=bogus", None, 422, "invalid"),
    row("GET", "/api/questions?status=open&status=bogus", None, 422, "invalid"),
    row("GET", "/api/questions?project=TCK", None, 422, "invalid"),
    row("GET", "/api/lookup", None, 422, "invalid"),
    row("GET", "/api/lookup?q=x&limit=3", None, 422, "invalid"),
    // --- streams: release of a stream that is not there ---
    row("POST", "/api/projects/TCK/streams/Z/release", None, 404, NF),
];

/// Router pairs with no reachable error on their own method (no project,
/// no input): their template's error coverage is its 405 row instead.
const NO_ERROR_PATH: &[(&str, &str)] = &[
    ("GET", "/api/health"),
    ("GET", "/api/projects"),
    ("GET", "/api/events"),
];

/// `(method, template, test)`: the test that pins each route's 200.
/// Templates are [`Route::key`]s: a project route's as the router spells it
/// (relative to `/projects/{code}`), a global one's in full; the guard
/// checks that each named test exists under `tests/`.
#[rustfmt::skip]
const SUCCESS_ROUTES: &[(&str, &str, &str)] = &[
    ("GET", "/api/health", "the_path_selects_the_project_with_no_header_and_no_default"),
    ("GET", "/api/projects", "the_path_selects_the_project_with_no_header_and_no_default"),
    ("GET", "/api/questions", "rows_and_counts_of_every_project"),
    ("GET", "/api/lookup", "ids_whole_and_partial_in_every_project"),
    ("GET", "/api/events", "writes_in_either_project_announce_it"),
    ("GET", "/", "the_path_selects_the_project_with_no_header_and_no_default"),
    ("GET", "/tasks", "links_themes_list_and_search"),
    ("POST", "/tasks", "task_crud_and_content_routes"),
    ("GET", "/tasks/{id}", "task_crud_and_content_routes"),
    ("PATCH", "/tasks/{id}", "task_crud_and_content_routes"),
    ("DELETE", "/tasks/{id}", "task_crud_and_content_routes"),
    ("POST", "/tasks/{id}/restore", "task_crud_and_content_routes"),
    ("POST", "/tasks/{id}/claim", "claim_routes_answer_200_409_and_unclaim"),
    ("POST", "/tasks/{id}/heartbeat", "lease_routes_claim_renew_and_reclaim"),
    ("POST", "/tasks/{id}/reclaim", "lease_routes_claim_renew_and_reclaim"),
    ("POST", "/tasks/{id}/unclaim", "claim_routes_answer_200_409_and_unclaim"),
    ("GET", "/tasks/{id}/desc", "task_crud_and_content_routes"),
    ("PUT", "/tasks/{id}/desc", "task_crud_and_content_routes"),
    ("GET", "/tasks/{id}/spec", "task_crud_and_content_routes"),
    ("PUT", "/tasks/{id}/spec", "comments_and_questions_lifecycles"),
    ("POST", "/tasks/{id}/desc/append", "task_crud_and_content_routes"),
    ("POST", "/tasks/{id}/spec/append", "cli_and_api_produce_identical_worlds"),
    ("GET", "/tasks/{id}/report", "task_crud_and_content_routes"),
    ("PUT", "/tasks/{id}/report", "task_crud_and_content_routes"),
    ("POST", "/tasks/{id}/report/append", "task_crud_and_content_routes"),
    ("GET", "/tasks/{id}/comments", "comments_and_questions_lifecycles"),
    ("POST", "/tasks/{id}/comments", "comments_and_questions_lifecycles"),
    ("PATCH", "/tasks/{id}/comments/{cid}", "comments_and_questions_lifecycles"),
    ("DELETE", "/tasks/{id}/comments/{cid}", "comments_and_questions_lifecycles"),
    ("GET", "/tasks/{id}/questions", "comments_and_questions_lifecycles"),
    ("POST", "/tasks/{id}/questions", "comments_and_questions_lifecycles"),
    ("PATCH", "/tasks/{id}/questions/{qid}", "cli_and_api_produce_identical_worlds"),
    ("POST", "/tasks/{id}/questions/{qid}/approve", "comments_and_questions_lifecycles"),
    ("POST", "/tasks/{id}/questions/{qid}/answer", "comments_and_questions_lifecycles"),
    ("POST", "/tasks/{id}/questions/{qid}/resolve", "comments_and_questions_lifecycles"),
    ("POST", "/tasks/{id}/questions/{qid}/reopen", "cli_and_api_produce_identical_worlds"),
    ("DELETE", "/tasks/{id}/questions/{qid}/approve", "cli_and_api_produce_identical_worlds"),
    ("DELETE", "/tasks/{id}/questions/{qid}/approve/{n}", "decision_change_and_clarify_routes"),
    ("DELETE", "/tasks/{id}/questions/{qid}/answer", "cli_and_api_produce_identical_worlds"),
    ("POST", "/tasks/{id}/questions/{qid}/clarify", "cli_and_api_produce_identical_worlds"),
    ("DELETE", "/tasks/{id}/questions/{qid}/clarify", "decision_change_and_clarify_routes"),
    ("GET", "/history", "history_route_lists_every_status_with_the_history"),
    ("GET", "/questions", "questions_inbox_project_wide_join"),
    ("POST", "/tasks/{id}/links", "links_themes_list_and_search"),
    ("DELETE", "/tasks/{id}/links", "links_themes_list_and_search"),
    ("GET", "/tasks/{id}/assets", "asset_caption_and_delete_shapes"),
    ("POST", "/tasks/{id}/assets", "asset_byte_route_serves_per_kind_headers_and_etag"),
    ("GET", "/tasks/{id}/assets/{aid}", "asset_byte_route_serves_per_kind_headers_and_etag"),
    ("PATCH", "/tasks/{id}/assets/{aid}", "asset_caption_and_delete_shapes"),
    ("PUT", "/tasks/{id}/assets/{aid}", "put_replaces_the_bytes_the_caller_saw"),
    ("DELETE", "/tasks/{id}/assets/{aid}", "asset_caption_and_delete_shapes"),
    ("GET", "/tasks/{id}/assets/{aid}/versions", "put_replaces_the_bytes_the_caller_saw"),
    ("GET", "/tasks/{id}/assets/by-name/{file}", "the_by_name_route_serves_what_the_id_route_does"),
    ("GET", "/tasks/{id}/chain", "chain_route_walks_the_blocked_path_and_usage_counts_live_refs"),
    ("GET", "/tasks/{id}/brief", "brief_route_returns_the_rendered_brief"),
    ("GET", "/tasks/{id}/similar", "api_twin_answers_200_on_a_fresh_index"),
    ("GET", "/activity", "the_activity_lists_pages_and_filters_what_was_done"),
    ("GET", "/changes", "the_panel_shows_what_changed_until_it_is_marked_as_seen"),
    (
        "POST",
        "/changes/seen",
        "the_panel_shows_what_changed_until_it_is_marked_as_seen",
    ),
    ("GET", "/refs", "refs_name_canonical_legacy_and_deleted_tickets"),
    ("GET", "/docs", "the_documents_routes_list_describe_and_serve"),
    ("GET", "/docs/file", "the_documents_routes_list_describe_and_serve"),
    ("PUT", "/docs/file", "a_document_is_saved_over_http"),
    ("POST", "/docs/file", "a_document_is_created_over_http"),
    ("GET", "/docs/raw", "the_documents_routes_list_describe_and_serve"),
    ("GET", "/docs/comments", "comments_are_added_changed_and_removed_over_http"),
    ("POST", "/docs/comments", "comments_are_added_changed_and_removed_over_http"),
    ("PATCH", "/docs/comments/{cid}", "comments_are_added_changed_and_removed_over_http"),
    ("DELETE", "/docs/comments/{cid}", "comments_are_added_changed_and_removed_over_http"),
    ("GET", "/templates", "templates_list_and_create"),
    ("GET", "/themes", "links_themes_list_and_search"),
    ("POST", "/themes", "links_themes_list_and_search"),
    ("PATCH", "/themes/{slug}", "links_themes_list_and_search"),
    ("DELETE", "/themes/{slug}", "links_themes_list_and_search"),
    ("GET", "/streams", "stream_routes_match_the_cli"),
    ("PUT", "/streams", "stream_routes_match_the_cli"),
    ("DELETE", "/streams", "stream_routes_match_the_cli"),
    ("POST", "/streams/{name}/claim", "stream_routes_match_the_cli"),
    ("POST", "/streams/{name}/release", "stream_routes_match_the_cli"),
    ("GET", "/streams/{name}/next", "stream_routes_match_the_cli"),
    ("GET", "/search", "links_themes_list_and_search"),
    ("GET", "/query", "a_query_over_http_is_the_core"),
    ("GET", "/similar", "a_query_without_an_engine_answers_words_and_why"),
    ("GET", "/index", "the_index_state_says_what_this_build_has"),
    ("POST", "/index", "nothing_is_fetched_until_a_build_is_asked_for"),
    ("GET", "/sync", "sync_get_is_pure_and_reports_conflicts_with_resolve_commands"),
    ("POST", "/sync", "sync_post_resolves_both_sides_conflicts_by_path"),
    ("GET", "/events", "hello_contract_and_api_write_events"),
];

/// The TCK + ALP server, as `ACTOR`.
fn two_project_server() -> Server {
    Server::spawn(
        ServeOpts::new("TCK")
            .project("ALP", "second")
            .env("TICKET_ACTOR", ACTOR),
    )
}

/// Both projects' database dumps (the no-side-effect witness).
fn dumps(server: &Server) -> (String, String) {
    (dump_db(&server.root), dump_db(&server.extra_roots[0]))
}

#[test]
fn route_error_statuses() {
    let server = two_project_server();
    let port = server.port;

    // Seed: TCK-0001 (desc, comment, question, asset, theme, stream) and
    // TCK-0002; ALP-0001 with a description.
    ok(
        port,
        "POST",
        "/api/projects/TCK/themes",
        Some(r#"{"name":"Ops"}"#),
    );
    create(port, "Error table");
    create(port, "Link target");
    create_in(port, "ALP", "Other project");
    for code in ["TCK", "ALP"] {
        ok(
            port,
            "PUT",
            &format!("/api/projects/{code}/tasks/{code}-0001/desc"),
            Some(r#"{"content":"seeded description\n"}"#),
        );
    }
    ok(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/comments",
        Some(r#"{"target":"desc","from":"L1-C1","to":"L1-C6","text":"seed"}"#),
    );
    ok(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/questions",
        Some(r#"{"question":"seed?"}"#),
    );
    let upload = request_bytes(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/assets?filename=seed.txt"),
        &[],
        Some(b"seed bytes\n"),
    );
    assert_eq!(upload.status, 200, "{}", upload.body_str());
    ok(
        port,
        "PUT",
        "/api/projects/TCK/streams",
        Some("## A\n- TCK-0001\n"),
    );
    let alp_revision =
        ok(port, "GET", "/api/projects/ALP/tasks/ALP-0001", None)["ticket"]["revision"].clone();
    assert!(alp_revision.is_string(), "{alp_revision}");

    let before = dumps(&server);
    for entry in ERROR_ROWS {
        let what = format!("{} {}", entry.method, entry.path);
        let reply = request(port, entry.method, entry.path, &[], entry.body);
        assert_eq!(
            reply.status,
            entry.status,
            "{what} -> {}\n{}",
            reply.status,
            reply.body_str()
        );
        let body: Value = serde_json::from_slice(&reply.body)
            .unwrap_or_else(|err| panic!("{what}: not an envelope ({err}): {}", reply.body_str()));
        assert_eq!(body["ok"], json!(false), "{what}: {body}");
        assert_eq!(error_code(&body), entry.code, "{what}: {body}");
        let message = body["error"]["message"].as_str().expect("message");
        if entry.path.starts_with("/api/projects/NOPE") {
            assert!(message.contains("NOPE"), "{what}: {message}");
        }
        if entry.status == 405 {
            let real_path = r(entry.path.split('?').next().unwrap_or(entry.path));
            assert!(
                message.contains(entry.method) && message.contains(&real_path),
                "{what}: {message}"
            );
        }
    }

    // Not one row wrote anything: both databases are byte-equal, and
    // ALP's ticket kept its revision.
    let after = dumps(&server);
    assert_eq!(before.0, after.0, "an error row changed TCK's database");
    assert_eq!(before.1, after.1, "an error row changed ALP's database");
    let alp_after = ok(port, "GET", "/api/projects/ALP/tasks/ALP-0001", None);
    assert_eq!(alp_after["ticket"]["revision"], alp_revision);
}

/// TCK-rzaz: the API takes whole ids only. Every route below
/// `/tasks/{id}` answers the start of an id, and an id without its
/// project's code, as it answers one that names nothing; so do the ids in
/// queries and bodies. Nothing is suggested, and nothing is written.
#[test]
fn the_api_takes_whole_ids_only() {
    let server = two_project_server();
    let port = server.port;
    for title in ["Target", "Other"] {
        create(port, title);
    }
    ok(
        port,
        "PUT",
        "/api/projects/TCK/tasks/TCK-0001/desc",
        Some(r#"{"content":"seeded description\n"}"#),
    );
    let id = r("TCK-0001");
    let suffix = id.strip_prefix("TCK-").expect("id");
    let parts = [&id[..id.len() - 1], &suffix[..3], suffix];
    let nested = "/api/projects/NOPE/tasks/TCK-0001";
    let before = dumps(&server);
    let mut asked = 0;
    for part in parts {
        let mut requests: Vec<(&str, String, Option<String>)> = ERROR_ROWS
            .iter()
            .filter_map(|row| {
                let rest = row.path.strip_prefix(nested)?;
                let path = format!("/api/projects/TCK/tasks/{part}{rest}");
                Some((row.method, path, row.body.map(str::to_string)))
            })
            .collect();
        let task = "/api/projects/TCK/tasks";
        for (method, path, body) in [
            ("GET", format!("{task}?parent={part}"), None),
            (
                "GET",
                format!("/api/projects/TCK/history?parent={part}"),
                None,
            ),
            (
                "POST",
                "/api/projects/TCK/sync".to_string(),
                Some(json!({ "keep_file": format!("{part}:ticket.md") })),
            ),
            (
                "POST",
                task.to_string(),
                Some(json!({ "title": "x", "parent": part })),
            ),
            (
                "PATCH",
                format!("{task}/TCK-0002"),
                Some(json!({ "position": { "after": part } })),
            ),
            (
                "POST",
                format!("{task}/TCK-0002/links"),
                Some(json!({ "kind": "related", "other": part })),
            ),
        ] {
            requests.push((method, path, body.map(|body| body.to_string())));
        }
        requests.push((
            "PUT",
            "/api/projects/TCK/streams".into(),
            Some(format!("## A\n- {part}\n")),
        ));
        for (method, path, body) in &requests {
            let what = format!("{method} {path}");
            let reply = request(port, method, path, &[], body.as_deref());
            let envelope: Value = serde_json::from_slice(&reply.body)
                .unwrap_or_else(|err| panic!("{what}: {err}: {}", reply.body_str()));
            assert_eq!(envelope["ok"], json!(false), "{what}: {envelope}");
            assert!(
                (400..500).contains(&reply.status),
                "{what}: {}",
                reply.status
            );
            if path.starts_with(&format!("{task}/{part}")) && !path.ends_with("/similar") {
                assert_eq!(error_code(&envelope), NF, "{what}: {envelope}");
            }
            assert!(!reply.body_str().contains("whole ticket id"), "{envelope}");
            assert!(!reply.body_str().contains("partial_ids"), "{envelope}");
            asked += 1;
        }
        let refs = ok(
            port,
            "GET",
            &format!("/api/projects/TCK/refs?id={part}"),
            None,
        );
        assert!(!refs.to_string().contains("Target"), "{refs}");
    }
    assert!(asked > 3 * 40, "{asked}");
    assert_eq!(dumps(&server), before, "a part wrote something");
}

// --- the coverage guard ----------------------------------------------------------

/// A router route: `scope` is `"/api"` or `"/api/projects/{code}"`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Route {
    scope: &'static str,
    method: String,
    template: String,
}

impl Route {
    /// How the tables name the route: `/questions` is in both routers.
    fn key(&self) -> String {
        if self.scope == "/api" {
            self.full()
        } else {
            self.template.clone()
        }
    }

    /// The full path template the route answers on.
    fn full(&self) -> String {
        if self.template == "/" {
            self.scope.to_string()
        } else {
            format!("{}{}", self.scope, self.template)
        }
    }
}

/// Every `.route("…", get(…).post(…)…)` in `src`, split by router: the
/// routes of `fn api_router` are global (`/api`), those of
/// `fn project_router` are nested under `/api/projects/{code}`.
fn scan_router(src: &str) -> Vec<Route> {
    let project_at = src.find("fn project_router").unwrap_or(src.len());
    let global_at = src.find("fn api_router").unwrap_or(project_at);
    let mut routes = scan_routes(&src[global_at..project_at], "/api");
    routes.extend(scan_routes(&src[project_at..], "/api/projects/{code}"));
    routes
}

fn scan_routes(section: &str, scope: &'static str) -> Vec<Route> {
    // The project router's table ends at its fallbacks; anything later in
    // the file is handlers.
    let section = match section.find(".fallback(") {
        Some(end) => &section[..end],
        None => section,
    };
    let mut routes = Vec::new();
    for (start, _) in section.match_indices(".route(") {
        let call = &section[start + ".route(".len()..];
        // The call's extent: up to its balancing `)`.
        let mut depth = 1usize;
        let mut end = call.len();
        for (index, ch) in call.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = index;
                        break;
                    }
                }
                _ => {}
            }
        }
        let call = &call[..end];
        let Some(open) = call.find('"') else { continue };
        let Some(len) = call[open + 1..].find('"') else {
            continue;
        };
        let template = call[open + 1..open + 1 + len].to_string();
        let rest = &call[open + 1 + len..];
        for method in ["get", "post", "put", "patch", "delete"] {
            let needle = format!("{method}(");
            let hit = rest.match_indices(&needle).any(|(at, _)| {
                at > 0 && matches!(rest.as_bytes()[at - 1], b'.' | b':' | b' ' | b'\n')
            });
            if hit {
                routes.push(Route {
                    scope,
                    method: method.to_ascii_uppercase(),
                    template: template.clone(),
                });
            }
        }
    }
    routes
}

/// Does the request `path` (query stripped) match the `template`?
fn path_matches(template: &str, path: &str) -> bool {
    let path = path.split('?').next().unwrap_or(path);
    let want: Vec<&str> = template.split('/').collect();
    let have: Vec<&str> = path.split('/').collect();
    want.len() == have.len()
        && want.iter().zip(&have).all(|(w, h)| {
            if w.starts_with('{') && w.ends_with('}') {
                !h.is_empty()
            } else {
                w == h
            }
        })
}

/// What the guard reports: one line per gap, empty when covered.
fn coverage_gaps(
    routes: &[Route],
    rows: &[(&str, &str)],
    success: &[(&str, &str, &str)],
    exempt: &[(&str, &str)],
) -> Vec<String> {
    let mut gaps = Vec::new();
    if routes.is_empty() {
        gaps.push(
            "parsed zero routes from src/server/api.rs — has the router's shape changed?".into(),
        );
    }
    for route in routes {
        let full = route.full();
        let key = route.key();
        let pair = (route.method.as_str(), key.as_str());
        if exempt.contains(&pair) {
            if !rows.iter().any(|(_, path)| path_matches(&full, path)) {
                gaps.push(format!(
                    "{} {full}: exempt from a same-method error row, but no row hits the template",
                    route.method
                ));
            }
        } else if !rows
            .iter()
            .any(|(method, path)| *method == route.method && path_matches(&full, path))
        {
            gaps.push(format!("{} {full}: no ERROR_ROWS row", route.method));
        }
        if !success
            .iter()
            .any(|(method, template, _)| (*method, *template) == pair)
        {
            gaps.push(format!("{} {full}: no SUCCESS_ROUTES entry", route.method));
        }
    }
    for (method, template, _) in success {
        if !routes
            .iter()
            .any(|route| route.method == *method && route.key() == *template)
        {
            gaps.push(format!(
                "SUCCESS_ROUTES names {method} {template}, which the router lacks"
            ));
        }
    }
    gaps
}

/// Every `fn name(` across `tests/` (the SUCCESS_ROUTES name check).
fn test_fn_names(dir: &Path, out: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).expect("read tests dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            test_fn_names(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let text = std::fs::read_to_string(&path).expect("read test source");
            for (at, _) in text.match_indices("fn ") {
                let name: String = text[at + 3..]
                    .chars()
                    .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                    .collect();
                if !name.is_empty() {
                    out.insert(name);
                }
            }
        }
    }
}

fn table_pairs() -> Vec<(&'static str, &'static str)> {
    ERROR_ROWS
        .iter()
        .map(|row| (row.method, row.path))
        .collect()
}

#[test]
fn every_router_route_has_success_and_error_rows() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = std::fs::read_to_string(manifest.join("src/server/api.rs")).expect("read api.rs");
    let routes = scan_router(&src);
    // The router's known size (the global ones + the project table), as a floor:
    // a scan that silently drops routes must not pass.
    assert!(
        routes.len() >= 50,
        "parsed only {} routes: {routes:#?}",
        routes.len()
    );
    let gaps = coverage_gaps(&routes, &table_pairs(), SUCCESS_ROUTES, NO_ERROR_PATH);
    assert!(
        gaps.is_empty(),
        "router coverage gaps:\n{}",
        gaps.join("\n")
    );

    let mut names = BTreeSet::new();
    test_fn_names(&manifest.join("tests"), &mut names);
    let missing: Vec<&str> = SUCCESS_ROUTES
        .iter()
        .map(|(_, _, test)| *test)
        .filter(|test| !names.contains(*test))
        .collect();
    assert!(
        missing.is_empty(),
        "SUCCESS_ROUTES names unknown tests: {missing:?}"
    );
}

/// The guard bites: a dummy `.route` added to the router is reported
/// until both tables carry it.
#[test]
fn the_coverage_guard_reports_a_new_route() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = std::fs::read_to_string(manifest.join("src/server/api.rs")).expect("read api.rs");
    let at = src.find("fn project_router").expect("project_router");
    let insert = at + src[at..].find(".route(").expect("a project route");
    let mut patched = src.clone();
    patched.insert_str(
        insert,
        ".route(\"/tasks/{id}/dummy\", axum::routing::get(task_show).post(task_show))\n        ",
    );
    let gaps = |src: &str| -> BTreeSet<String> {
        coverage_gaps(
            &scan_router(src),
            &table_pairs(),
            SUCCESS_ROUTES,
            NO_ERROR_PATH,
        )
        .into_iter()
        .collect()
    };
    // Only the dummy's gaps are new (the real table's own state is the
    // other test's business).
    let new: Vec<String> = gaps(&patched).difference(&gaps(&src)).cloned().collect();
    assert_eq!(
        new,
        [
            "GET /api/projects/{code}/tasks/{id}/dummy: no ERROR_ROWS row",
            "GET /api/projects/{code}/tasks/{id}/dummy: no SUCCESS_ROUTES entry",
            "POST /api/projects/{code}/tasks/{id}/dummy: no ERROR_ROWS row",
            "POST /api/projects/{code}/tasks/{id}/dummy: no SUCCESS_ROUTES entry",
        ]
    );
    // And a scan of nothing is a loud failure, not a vacuous pass.
    let empty = coverage_gaps(&[], &table_pairs(), &[], NO_ERROR_PATH);
    assert!(empty[0].contains("parsed zero routes"), "{empty:?}");
}

// --- body cap, assets, streams --------------------------------------------------------

/// SPEC §5/§7: the request-body cap is 16 MiB (= the asset cap), axum's
/// 2 MiB `DefaultBodyLimit` is NOT in force, and an over-cap body is the
/// house 422 `invalid` — there is no 413.
#[test]
fn body_cap_is_16_mib_and_answers_422() {
    const CAP: usize = 16 * 1024 * 1024;
    let server = two_project_server();
    let port = server.port;
    create(port, "Body cap");

    // Exactly the cap, as an asset: accepted.
    let bytes = vec![b'a'; CAP];
    let upload = request_bytes(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/assets?filename=cap.bin"),
        &[],
        Some(&bytes),
    );
    assert_eq!(upload.status, 200, "{}", upload.body_str());
    assert_eq!(
        upload.json()["data"]["asset"]["size"],
        json!(CAP),
        "{}",
        upload.body_str()
    );

    // A 3 MiB JSON body: past axum's 2 MiB default, under the cap.
    let line = "x".repeat(1023) + "\n";
    let content = line.repeat(3 * 1024);
    let body = serde_json::to_string(&json!({ "content": content })).expect("json");
    assert!(body.len() > 3 * 1024 * 1024);
    ok(
        port,
        "PUT",
        "/api/projects/TCK/tasks/TCK-0001/desc",
        Some(&body),
    );

    // One byte over the cap: 422 invalid, and the description is unchanged.
    let mut over = br#"{"content":""#.to_vec();
    over.resize(CAP + 1 - 2, b'y');
    over.extend_from_slice(br#""}"#);
    assert_eq!(over.len(), CAP + 1);
    let reply = request_bytes(
        port,
        "PUT",
        &r("/api/projects/TCK/tasks/TCK-0001/desc"),
        &[],
        Some(&over),
    );
    assert_eq!(reply.status, 422, "{}", reply.body_str());
    let envelope = reply.json();
    assert_eq!(error_code(&envelope), "invalid", "{envelope}");
    assert!(
        envelope["error"]["message"]
            .as_str()
            .expect("message")
            .starts_with("cannot read the request body"),
        "{envelope}"
    );
    let desc = ok(port, "GET", "/api/projects/TCK/tasks/TCK-0001/desc", None);
    assert_eq!(desc["content"], json!(content), "the over-cap PUT wrote");
}

/// The caption PATCH and the DELETE answer their documented shapes; the
/// caption is asset metadata, so the ticket revision does not move.
#[test]
fn asset_caption_and_delete_shapes() {
    let server = two_project_server();
    let port = server.port;
    create(port, "Asset shapes");
    let upload = request_bytes(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/assets?filename=shape.txt"),
        &[],
        Some(b"shape bytes\n"),
    );
    assert_eq!(upload.status, 200, "{}", upload.body_str());
    let aid = upload.json()["data"]["asset"]["id"]
        .as_str()
        .expect("asset id")
        .to_string();
    let base = "/api/projects/TCK/tasks/TCK-0001";
    let revision = ok(port, "GET", base, None)["ticket"]["revision"].clone();

    let captioned = ok(
        port,
        "PATCH",
        &format!("{base}/assets/{aid}"),
        Some(r#"{"caption":"a caption"}"#),
    );
    assert_eq!(captioned["asset"]["id"], json!(aid), "{captioned}");
    assert_eq!(
        captioned["asset"]["caption"],
        json!("a caption"),
        "{captioned}"
    );
    assert_eq!(ok(port, "GET", base, None)["ticket"]["revision"], revision);
    let listed = ok(port, "GET", &format!("{base}/assets"), None);
    assert_eq!(
        listed["assets"][0]["caption"],
        json!("a caption"),
        "{listed}"
    );

    let deleted = ok(port, "DELETE", &format!("{base}/assets/{aid}"), None);
    assert_eq!(deleted["asset"]["id"], json!(aid), "{deleted}");
    let (code, body) = status(port, "GET", &format!("{base}/assets/{aid}"), None);
    assert_eq!((code, error_code(&body)), (404, "not-found"), "{body}");
    let listed = ok(port, "GET", &format!("{base}/assets"), None);
    assert_eq!(listed["assets"], json!([]), "{listed}");
    let (code, body) = status(port, "DELETE", &format!("{base}/assets/{aid}"), None);
    assert_eq!((code, error_code(&body)), (404, "not-found"), "{body}");
}

/// SPEC §4.7: releasing someone else's stream claim is a Conflict — the
/// API answers 409 with the envelope `ticket stream release` prints as the
/// same actor, and the claim stays put.
#[test]
fn releasing_another_actors_stream_is_409_like_the_cli() {
    let server = two_project_server();
    let port = server.port;
    create(port, "Stream ticket");
    ok(
        port,
        "PUT",
        "/api/projects/TCK/streams",
        Some("## A\n- TCK-0001\n"),
    );
    server
        .world
        .cli(&server.root)
        .actor("other")
        .run(["stream", "claim", "A"])
        .ok();

    let reply = request(
        port,
        "POST",
        "/api/projects/TCK/streams/A/release",
        &[],
        None,
    );
    assert_eq!(reply.status, 409, "{}", reply.body_str());
    let cli = server
        .world
        .cli(&server.root)
        .actor(ACTOR)
        .run(["--json", "stream", "release", "A"]);
    assert_eq!(cli.code, 1, "{}", cli.stdout);
    assert_error_envelopes_equal(&cli.stdout, &reply.body_str(), "release another's stream");
    let streams = ok(port, "GET", "/api/projects/TCK/streams", None);
    assert_eq!(
        streams["streams"][0]["claimed_by"],
        json!("other"),
        "{streams}"
    );
}
