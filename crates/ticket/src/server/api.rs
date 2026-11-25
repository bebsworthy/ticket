//! The `/api` subtree (TCK-0019 skeleton, routes landed by TCK-0020).
//!
//! ## Parity contract (GATE-2 binding) — how it is held
//!
//! Every handler calls the same command cores the CLI dispatch uses
//! (`task::new_with`, `task::update_with`, `comments::add_with`,
//! `questions::answer_with`, `search_with_limited`, `sync::sync_full`,
//! …) over the shared [`ResolvedProject`] handle that
//! [`AppState`](super::AppState) keeps per project — never raw store
//! calls. Mirror regeneration, FTS maintenance, re-anchoring and the
//! import-first drift guard therefore come free, by construction; the
//! parity harness in `tests/server/parity.rs` proves it end-to-end on twin
//! projects. Cores whose CLI surface needed widening (search's limit,
//! sync's read-only audit) were widened in their own modules — the CLI
//! call sites still compile against the original shapes.
//!
//! ## Conventions (TCK-0020 spec)
//!
//! - Envelope everywhere: `200/409 {"ok":true,"data":…}` and
//!   `{"ok":false,"error":{code,message,details}}` with the HTTP mapping
//!   NotFound→404, Conflict→409, Invalid→422, NotImplemented→501,
//!   Storage/Io→500. Errors reuse the CLI's message table verbatim
//!   wherever a CLI twin exists (the cores produce them); JSON-body-only
//!   surfaces (wrapper shapes the CLI pipes over stdin) have their own
//!   messages here.
//! - Exit-code-2 semantics (drift on a mutation, a sync audit with
//!   conflicts/missing/extra) surface as **409 with `ok:true`** — the
//!   CLI's pinned "committed but needs attention" envelope shape, HTTP
//!   code standing in for exit code 2. `data.warnings` /
//!   `data.conflicts[].commands` carry the byte-pinned resolution
//!   strings (TCK-0018) inside the same body.
//! - Notes (imports) ride `data.notes` on the 200/409 body (exit-neutral
//!   → status-neutral). Hints stay stderr-only, exactly like the CLI's
//!   JSON mode — they never enter the payload.
//! - Strict bodies: unknown fields rejected (CLI parity). Query strings
//!   are strict too (unknown parameters 422 — clap rejects unknown
//!   flags; logged choice).
//! - Routing misses inside `/api`: unknown path → envelope 404, known
//!   path + wrong method → envelope 405 (`method_not_allowed_fallback`)
//!   — the SPA never sees a raw axum error shape. A request refused at the
//!   boundary is the envelope 403 `forbidden` ([`super::guard`], TCK-s46e).

use std::sync::{Arc, Mutex};

use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::activity::{ActivityQuery, ActorFilter, Kind, Position};
use crate::assets as asset_core;
use crate::envelope::{self, Output};
use crate::error::{ErrorKind, TicketError};
use crate::model::{AssetKind, TicketStatus};
use crate::project::commands as project_commands;
use crate::project::registry::Registry;
use crate::project::resolution::ResolvedProject;
use crate::render::{LIST_DEFAULT_LIMIT, MD_FMT_VERSION};
use crate::search::{SearchScope, SEARCH_DEFAULT_LIMIT};
use crate::store::{invalid_link_kind, ContentTarget, LinkKind, NewTheme, ThemePatch};
use crate::sync;
use crate::task::{self, ContentOp, LinkAction, ListQuery};
use crate::templates;
use crate::{brief, comments, questions, theme};

use super::{docs, readiness, AppState};

/// Where [`api_router`] is mounted (routing-error messages read the
/// `OriginalUri`, since `nest` rewrites the request `Uri`).
const API_MOUNT: &str = "/api";

/// Request-body ceiling (16 MiB — content payloads are JSON strings, but
/// they are still just markdown documents; anything larger is a caller
/// mistake, answered with the house envelope, never a raw axum 413).
const MAX_BODY: usize = 16 * 1024 * 1024;

/// The `/api` router (SPEC §7 "Routes and project selection", TCK-nmah):
/// the global routes, and every project-scoped route nested under
/// `/projects/{code}` ([`project_router`]). The global routes only read:
/// the cross-project ones (TCK-st5d, TCK-9hkw) look at the projects through
/// read-only connections of their own, never through a served handle. There
/// is no default project.
pub fn api_router() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/health", axum::routing::get(health))
        .route("/projects", axum::routing::get(projects_list))
        .route("/questions", axum::routing::get(questions_all))
        .route("/lookup", axum::routing::get(lookup))
        .route("/events", axum::routing::get(super::feed::endpoint))
        .nest("/projects/{code}", project_router())
        .fallback(route_not_found)
        .method_not_allowed_fallback(method_not_allowed)
}

/// The project-scoped route table (TCK-0020's, minus the global
/// routes), mounted at `/api/projects/{code}`. Every handler takes the
/// project through [`ProjectPath`]; its own path params follow `code`
/// positionally (the leading `_` in each `Path` tuple).
#[allow(clippy::too_many_lines)]
fn project_router() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/", axum::routing::get(project_info))
        .route("/tasks", axum::routing::get(tasks_list).post(tasks_create))
        .route(
            "/tasks/{id}",
            axum::routing::get(task_show)
                .patch(task_update)
                .delete(task_delete),
        )
        .route("/tasks/{id}/restore", axum::routing::post(task_restore))
        .route("/tasks/{id}/claim", axum::routing::post(task_claim))
        .route("/tasks/{id}/heartbeat", axum::routing::post(task_heartbeat))
        .route("/tasks/{id}/reclaim", axum::routing::post(task_reclaim))
        .route("/tasks/{id}/unclaim", axum::routing::post(task_unclaim))
        .route(
            "/tasks/{id}/desc",
            axum::routing::get(task_desc_get).put(task_desc_set),
        )
        .route(
            "/tasks/{id}/spec",
            axum::routing::get(task_spec_get).put(task_spec_set),
        )
        .route(
            "/tasks/{id}/report",
            axum::routing::get(task_report_get).put(task_report_set),
        )
        .route(
            "/tasks/{id}/desc/append",
            axum::routing::post(task_desc_append),
        )
        .route(
            "/tasks/{id}/spec/append",
            axum::routing::post(task_spec_append),
        )
        .route(
            "/tasks/{id}/report/append",
            axum::routing::post(task_report_append),
        )
        .route(
            "/tasks/{id}/comments",
            axum::routing::get(comments_list).post(comment_add),
        )
        .route(
            "/tasks/{id}/comments/{cid}",
            axum::routing::patch(comment_patch).delete(comment_delete),
        )
        .route(
            "/tasks/{id}/questions",
            axum::routing::get(questions_list).post(question_add),
        )
        .route(
            "/tasks/{id}/questions/{qid}",
            axum::routing::patch(question_edit),
        )
        .route(
            "/tasks/{id}/questions/{qid}/approve",
            axum::routing::post(question_approve).delete(question_unapprove_all),
        )
        .route(
            "/tasks/{id}/questions/{qid}/approve/{n}",
            axum::routing::delete(question_unapprove_one),
        )
        .route(
            "/tasks/{id}/questions/{qid}/answer",
            axum::routing::post(question_answer).delete(question_unanswer),
        )
        .route(
            "/tasks/{id}/questions/{qid}/clarify",
            axum::routing::post(question_clarify).delete(question_unclarify),
        )
        .route(
            "/tasks/{id}/questions/{qid}/resolve",
            axum::routing::post(question_resolve),
        )
        .route(
            "/tasks/{id}/questions/{qid}/reopen",
            axum::routing::post(question_reopen),
        )
        .route("/history", axum::routing::get(history_list))
        .route("/activity", axum::routing::get(activity_list))
        .route("/changes", axum::routing::get(changes_list))
        .route("/changes/seen", axum::routing::post(changes_seen))
        .route("/questions", axum::routing::get(questions_inbox))
        .route(
            "/tasks/{id}/links",
            axum::routing::post(link_add).delete(link_remove),
        )
        .route(
            "/tasks/{id}/assets",
            axum::routing::get(assets_list).post(asset_upload),
        )
        .route(
            "/tasks/{id}/assets/by-name/{file}",
            axum::routing::get(asset_bytes_by_name),
        )
        .route(
            "/tasks/{id}/assets/{aid}",
            axum::routing::get(asset_bytes)
                .put(asset_replace)
                .patch(asset_update)
                .delete(asset_delete),
        )
        .route(
            "/tasks/{id}/assets/{aid}/versions",
            axum::routing::get(asset_versions),
        )
        .route("/tasks/{id}/chain", axum::routing::get(task_chain))
        .route("/tasks/{id}/brief", axum::routing::get(task_brief))
        .route("/tasks/{id}/similar", axum::routing::get(task_similar))
        .route("/refs", axum::routing::get(ticket_refs))
        .route("/docs", axum::routing::get(docs::list))
        .route(
            "/docs/file",
            axum::routing::get(docs::file)
                .put(docs::save)
                .post(docs::create),
        )
        .route("/docs/raw", axum::routing::get(docs::raw))
        .route(
            "/docs/comments",
            axum::routing::get(docs::comments).post(docs::comment_add),
        )
        .route(
            "/docs/comments/{cid}",
            axum::routing::patch(docs::comment_patch).delete(docs::comment_delete),
        )
        .route("/templates", axum::routing::get(templates_list))
        .route("/themes", axum::routing::get(themes_list).post(theme_add))
        .route(
            "/themes/{slug}",
            axum::routing::patch(theme_rename).delete(theme_delete),
        )
        .route(
            "/streams",
            axum::routing::get(streams_get)
                .put(streams_put)
                .delete(streams_delete),
        )
        .route("/streams/{name}/claim", axum::routing::post(stream_claim))
        .route(
            "/streams/{name}/release",
            axum::routing::post(stream_release),
        )
        .route("/streams/{name}/next", axum::routing::get(stream_next))
        .route("/search", axum::routing::get(search))
        .route("/query", axum::routing::get(query))
        .route("/similar", axum::routing::get(similar_to_text))
        .route("/index", axum::routing::get(index_state).post(index_build))
        .route("/sync", axum::routing::get(sync_audit).post(sync_run))
        .route(
            "/events",
            axum::routing::get(super::events::events_endpoint),
        )
        .fallback(route_not_found)
        .method_not_allowed_fallback(method_not_allowed)
}

// --- envelope plumbing -----------------------------------------------------------

/// HTTP status for one error kind (TCK-0020 spec "Conventions").
fn http_status(kind: ErrorKind) -> StatusCode {
    match kind {
        ErrorKind::NotFound => StatusCode::NOT_FOUND,
        ErrorKind::Conflict => StatusCode::CONFLICT,
        ErrorKind::Invalid => StatusCode::UNPROCESSABLE_ENTITY,
        ErrorKind::NotImplemented => StatusCode::NOT_IMPLEMENTED,
        // CLI-only (clap argv errors); no route builds one.
        ErrorKind::Usage => StatusCode::BAD_REQUEST,
        ErrorKind::Storage | ErrorKind::Io => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

/// A successful (or needs-attention) core output: `ok:true` with the SAME
/// payload the CLI's `--json` mode prints ([`envelope::json_payload`] is
/// the single source) — 200 normally, **409** when the CLI would exit 2
/// (drift warnings, a sync audit with remaining conflicts).
pub(super) fn output_response(out: &Output) -> Response {
    let payload = envelope::json_payload(out);
    let status = if out.needs_attention_code() {
        StatusCode::CONFLICT
    } else {
        StatusCode::OK
    };
    json_response(status, envelope::success_json(&payload))
}

/// An error: house envelope with the kind's HTTP mapping. Server-side
/// failures are traced (the body still carries the envelope). Shared
/// with the SSE endpoint ([`super::events`]).
pub(super) fn error_response(err: TicketError) -> Response {
    let status = http_status(err.kind);
    if status.is_server_error() {
        tracing::error!("api handler error: {err}");
    }
    json_response(status, envelope::error_json(&err))
}

/// A raw-parts error envelope (routing 404/405 and the request boundary's
/// 403, [`super::guard`] — codes with no `ErrorKind` twin).
pub(super) fn raw_error_response(
    status: StatusCode,
    code: &str,
    message: String,
    details: Value,
) -> Response {
    json_response(status, envelope::error_json_raw(code, &message, &details))
}

/// The one JSON response shape. Every `/api` JSON reply carries
/// `Cache-Control: no-store` (TCK-0027 forward note, folded by TCK-0028):
/// without it, Back/Forward replays a cached envelope after a mutation and
/// the SPA shows stale JSON. This function is the single choke point —
/// success, error, and routing 404/405 envelopes all pass through it. The
/// SSE stream (`/api/projects/{code}/events`) sets its own `no-cache` (streams are never
/// replayed), and assets keep their existing headers (hashed names are
/// immutable by content) — only JSON mutability semantics change.
fn json_response(status: StatusCode, body: String) -> Response {
    (
        status,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

/// One project's shared handle — what [`ProjectPath`] resolves.
pub(super) type SharedProject = Arc<Mutex<ResolvedProject>>;

/// The project a project-scoped route names: the `{code}` segment of
/// `/api/projects/{code}/…` (TCK-nmah). The ONLY project selector the API
/// has — no header, no default: a request that names no project never
/// reaches a project route. Shared with the SSE endpoint
/// ([`super::events`]).
pub(super) struct ProjectPath(pub(super) SharedProject);

impl axum::extract::FromRequestParts<AppState> for ProjectPath {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let params = axum::extract::RawPathParams::from_request_parts(parts, state)
            .await
            .map_err(|err| {
                error_response(TicketError::new(
                    ErrorKind::Invalid,
                    format!("invalid project path: {err}"),
                ))
            })?;
        let code = params
            .iter()
            .find(|(key, _)| *key == "code")
            .map(|(_, value)| value.to_string())
            .ok_or_else(|| {
                error_response(TicketError::new(
                    ErrorKind::NotFound,
                    "this route names no project — project routes live under \
                     /api/projects/{CODE}/",
                ))
            })?;
        state
            .project(&code)
            .map(ProjectPath)
            .map_err(error_response)
    }
}

/// Lock the addressed project and run one command core on it. The cores
/// are synchronous (SQLite + mirror filesystem writes), so the work rides
/// [`tokio::task::spawn_blocking`] — the async workers never block on a
/// lock or a disk write. The per-project mutex serializes requests to the
/// same connection (SPEC §7: one connection per project).
pub(super) async fn run_core<T, F>(project: SharedProject, f: F) -> Result<T, TicketError>
where
    F: FnOnce(&mut ResolvedProject) -> Result<T, TicketError> + Send + 'static,
    T: Send + 'static,
{
    let job = tokio::task::spawn_blocking(move || {
        let mut resolved = project
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // TCK-0136: the per-project mutex serializes in-process; the mirror
        // flock adds the cross-process half. A request parked on the flock
        // holds that mutex, so it waits at most SERVER_LOCK_WAIT and then
        // answers 409 `ok:false` code `conflict` naming the holder.
        crate::mirror::lock::with_wait_limit(crate::mirror::lock::server_wait(), || {
            request_scope(&mut resolved, f)
        })
    });
    match job.await {
        Ok(result) => result,
        Err(join) => Err(TicketError::new(
            ErrorKind::Io,
            format!("the request worker failed: {join}"),
        )),
    }
}

/// One request on the cached, long-lived handle (TCK-5cra): the
/// pre-flight's deferred `mirror_meta` queue is request-scoped — empty
/// when the core starts, dropped when it ends (success or error), so a
/// failed request's bookkeeping can never land with a later request's
/// commit or mask a later git move in its overlay.
fn request_scope<T>(
    resolved: &mut ResolvedProject,
    f: impl FnOnce(&mut ResolvedProject) -> Result<T, TicketError>,
) -> Result<T, TicketError> {
    resolved.store.mirror_meta_discard_pending();
    let result = f(resolved);
    resolved.store.mirror_meta_discard_pending();
    result
}

/// [`run_core`] + envelope: the shape every thin handler reduces to.
async fn respond_with<F>(project: SharedProject, f: F) -> Response
where
    F: FnOnce(&mut ResolvedProject) -> Result<Output, TicketError> + Send + 'static,
{
    match run_core(project, f).await {
        Ok(out) => output_response(&out),
        Err(err) => error_response(err),
    }
}

/// Read the request body (bounded by [`MAX_BODY`]); every failure takes
/// the house envelope, never axum's raw rejection shape.
pub(super) async fn read_body(request: Request) -> Result<Vec<u8>, TicketError> {
    axum::body::to_bytes(request.into_body(), MAX_BODY)
        .await
        .map(|bytes| bytes.to_vec())
        .map_err(|err| {
            TicketError::new(
                ErrorKind::Invalid,
                format!("cannot read the request body: {err}"),
            )
        })
}

/// Parse a strict JSON body (`deny_unknown_fields` does the rejecting;
/// the message names what was expected). API-only surfaces — where a CLI
/// twin exists the handler routes the raw body through the core instead,
/// so the CLI's own message table answers.
pub(super) fn strict_json<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    what: &str,
) -> Result<T, TicketError> {
    let text = std::str::from_utf8(bytes).map_err(|err| {
        TicketError::new(
            ErrorKind::Invalid,
            format!("{what} is not valid UTF-8: {err}"),
        )
    })?;
    if text.trim().is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!("empty body — expected {what}"),
        ));
    }
    serde_json::from_str(text)
        .map_err(|err| TicketError::new(ErrorKind::Invalid, format!("{what}: {err}")))
}

/// Bodies that carry no fields at all (restore, question resolve/reopen, plain
/// DELETE): empty or `{}` passes, anything else is refused (strict).
pub(super) fn require_empty_body(bytes: &[u8]) -> Result<(), TicketError> {
    let text = String::from_utf8_lossy(bytes);
    if text.trim().is_empty() || text.trim() == "{}" {
        return Ok(());
    }
    Err(TicketError::new(
        ErrorKind::Invalid,
        "this route takes no body — send an empty request",
    ))
}

// --- query strings -----------------------------------------------------------------

/// A parsed query string (repeatable keys preserved).
pub(super) struct Query(Vec<(String, String)>);

/// Parse `?a=1&b=2` with percent-decoding (`+` is a space). Malformed
/// escapes are Invalid — the house envelope, never a raw axum rejection.
pub(super) fn parse_query(uri: &Uri) -> Result<Query, TicketError> {
    let mut pairs = Vec::new();
    for piece in (uri.query().unwrap_or_default()).split('&') {
        if piece.is_empty() {
            continue;
        }
        let (key, value) = piece.split_once('=').unwrap_or((piece, ""));
        pairs.push((percent_decode(key)?, percent_decode(value)?));
    }
    Ok(Query(pairs))
}

impl Query {
    /// Unknown parameters are rejected (strict, clap parity — logged).
    pub(super) fn known(&self, allowed: &[&str]) -> Result<(), TicketError> {
        let unknown: Vec<&str> = self
            .0
            .iter()
            .map(|(key, _)| key.as_str())
            .filter(|key| !allowed.contains(key))
            .collect();
        if unknown.is_empty() {
            Ok(())
        } else {
            Err(TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "unknown query parameter(s): {} — allowed: {}",
                    unknown.join(", "),
                    allowed.join(", ")
                ),
            )
            .with_details(json!({ "unknown": unknown, "allowed": allowed })))
        }
    }

    /// One optional value; a repeated key is refused (the repeatable
    /// surfaces — status/theme — use [`Query::many`]).
    pub(super) fn one(&self, name: &str) -> Result<Option<String>, TicketError> {
        let mut hits = self
            .0
            .iter()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.clone());
        match (hits.next(), hits.next()) {
            (None, _) => Ok(None),
            (Some(value), None) => Ok(Some(value)),
            (Some(_), Some(_)) => Err(TicketError::new(
                ErrorKind::Invalid,
                format!("query parameter {name:?} may appear at most once"),
            )),
        }
    }

    /// Every value of a repeatable key, in order.
    fn many(&self, name: &str) -> Vec<String> {
        self.0
            .iter()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .collect()
    }
}

/// Percent-decode one component (`+` → space, `%XX` → byte).
fn percent_decode(input: &str) -> Result<String, TicketError> {
    let mut bytes = Vec::with_capacity(input.len());
    let raw = input.as_bytes();
    let mut i = 0usize;
    while i < raw.len() {
        match raw[i] {
            b'+' => {
                bytes.push(b' ');
                i += 1;
            }
            b'%' => {
                let hex = raw.get(i + 1..i + 3).ok_or_else(|| {
                    TicketError::new(
                        ErrorKind::Invalid,
                        format!("malformed percent-escape in the query string near {input:?}"),
                    )
                })?;
                let high = hex_val(hex[0]).ok_or_else(|| bad_escape(input))?;
                let low = hex_val(hex[1]).ok_or_else(|| bad_escape(input))?;
                bytes.push(high * 16 + low);
                i += 3;
            }
            byte => {
                bytes.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(bytes).map_err(|_| {
        TicketError::new(
            ErrorKind::Invalid,
            format!("the query string decodes to non-UTF-8 bytes near {input:?}"),
        )
    })
}

fn bad_escape(input: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!("malformed percent-escape in the query string near {input:?}"),
    )
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// A boolean query value: `1|true` / `0|false` (anything else is Invalid).
fn query_bool(value: &str, name: &str) -> Result<bool, TicketError> {
    match value {
        "1" | "true" => Ok(true),
        "0" | "false" => Ok(false),
        other => Err(TicketError::new(
            ErrorKind::Invalid,
            format!("query parameter {name:?} must be 1 or 0 (got {other:?})"),
        )),
    }
}

/// An unsigned query value with the shared message shape.
fn query_uint(value: &str, name: &str) -> Result<usize, TicketError> {
    value.parse::<usize>().map_err(|_| {
        TicketError::new(
            ErrorKind::Invalid,
            format!("query parameter {name:?} must be a non-negative integer (got {value:?})"),
        )
    })
}

// --- health / projects ---------------------------------------------------------------

/// `GET /api/health` — global (TCK-nmah): the version pair plus
/// `served`, the shortcode `ticket serve` booted in (`null` outside any
/// project, TCK-ej25; the key is always present). `served` is
/// informational only; no route defaults to it. Project identity and
/// counts moved to `GET /api/projects/{code}` ([`project_info`]).
async fn health(State(state): State<AppState>) -> Response {
    let data = json!({
        "served": state.served(),
        "versions": {
            "app": env!("CARGO_PKG_VERSION"),
            "md_fmt": MD_FMT_VERSION,
        },
    });
    json_response(StatusCode::OK, envelope::success_json(&data))
}

/// `GET /api/projects/{code}` — one project's identity and live counts
/// (reads, no side effects): what `/api/health` reported for the selected
/// project before TCK-nmah.
async fn project_info(ProjectPath(project): ProjectPath) -> Response {
    match run_core(project, |resolved| {
        let tickets = resolved.store.ticket_count()?;
        let themes = resolved.store.theme_count()?;
        let schema = resolved.store.schema_version()?;
        Ok(json!({
            "project": resolved.shortcode,
            "root": resolved.root,
            "task_dir": resolved.task_dir,
            "tickets": tickets,
            "themes": themes,
            "schema": schema,
        }))
    })
    .await
    {
        Ok(data) => json_response(StatusCode::OK, envelope::success_json(&data)),
        Err(err) => error_response(err),
    }
}

/// `GET /api/projects` — the registry listing for the SPA switcher, from
/// the very core `ticket project list` uses (counts per project, `null`
/// when a registered database cannot be opened). Global: it resolves no
/// project, so it opens none of the cached connections.
async fn projects_list() -> Response {
    let job = tokio::task::spawn_blocking(|| {
        let registry = Registry::load_default()?;
        project_commands::list_with(&registry)
    });
    match job.await {
        Ok(Ok(out)) => output_response(&out),
        Ok(Err(err)) => error_response(err),
        Err(join) => error_response(TicketError::new(
            ErrorKind::Io,
            format!("the request worker failed: {join}"),
        )),
    }
}

// --- tasks --------------------------------------------------------------------------

/// `GET /api/projects/{code}/tasks?status=&theme=&release=&q=&limit=&parent=&ready=` — `list`'s filter
/// surface (status/theme repeatable like the flags, group words included)
/// plus `q`, an API-only title-substring convenience filter (spec-named,
/// no CLI twin — logged for adjudication), and `limit` (absent → the
/// CLI's default 50; TCK-0117: 0 → unlimited, like `--limit 0`). `q` runs
/// BEFORE the limit window (filter, then
/// paginate): `total` counts every match, not just the ones the window
/// happened to show first. TCK-0092: a Closed-only status scope
/// (`status=closed`, `status=done`, …) orders most recently closed first
/// (`closed_at` DESC, `num` DESC) — the board's closed-column order — so
/// the window keeps the newest closes; every other scope stays `num` ASC
/// like the CLI. TCK-p3gf: `ready=1` keeps what can start now (§4.4
/// *Readiness*; never a closed ticket), and every row says what holds it
/// (`not_ready`). TCK-yj16: `query=` keeps the tickets of a query.
async fn tasks_list(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let parsed = match parse_query(request.uri()) {
        Ok(query) => query,
        Err(err) => return error_response(err),
    };
    if let Err(err) = parsed.known(&[
        "status", "theme", "release", "q", "query", "limit", "parent", "ready",
    ]) {
        return error_response(err);
    }
    let release = match parsed
        .one("release")
        .and_then(|value| value.map(|raw| query_u32(&raw, "release")).transpose())
    {
        Ok(release) => release,
        Err(err) => return error_response(err),
    };
    let limit = match parsed
        .one("limit")
        .and_then(|value| value.map(|raw| query_uint(&raw, "limit")).transpose())
    {
        Ok(limit) => limit,
        Err(err) => return error_response(err),
    };
    let needle = match parsed.one("q") {
        Ok(needle) => needle,
        Err(err) => return error_response(err),
    };
    let filter = match parsed.one("query") {
        Ok(filter) => filter,
        Err(err) => return error_response(err),
    };
    // TCK-0116: direct children of one parent (`ticket list --parent`).
    let parent = match parsed.one("parent") {
        Ok(parent) => parent,
        Err(err) => return error_response(err),
    };
    let ready = match parsed
        .one("ready")
        .and_then(|value| value.map(|raw| query_bool(&raw, "ready")).transpose())
    {
        Ok(ready) => ready.unwrap_or(false),
        Err(err) => return error_response(err),
    };
    let query = ListQuery {
        statuses: parsed.many("status"),
        themes: parsed.many("theme"),
        release,
        open: false,
        closed: false,
        all: false,
        // With `q` the core fetch is unlimited (Some(0)): every row has to
        // pass the title filter before the window is cut — the core's own
        // limit would filter only the first `limit` rows. The window is
        // applied by [`filter_rows_by_text`] instead.
        limit: if needle.is_some() { Some(0) } else { limit },
        recent_closed_first: true,
        board_order: false,
        parent,
        ready,
        query: filter,
    };
    let window = limit.unwrap_or(LIST_DEFAULT_LIMIT);
    respond_with(project, move |resolved| {
        let mut out = task::list_with(resolved, &query)?;
        if let Some(needle) = needle {
            filter_rows_by_text(&mut out.data, &needle, window);
        }
        readiness::annotate_rows(resolved, &mut out.data)?;
        Ok(out)
    })
    .await
}

/// `GET /api/projects/{code}/query?q=&limit=` — `ticket query` (TCK-yj16),
/// with `ids=1` all the ids and no rows. A bad query is a 422 whose details
/// have `position`, `expected` and `reason`.
async fn query(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let (query, limit, ids) = match read_query_request(&request) {
        Ok(read) => read,
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        if ids {
            crate::query::ids_with(resolved, &query)
        } else {
            let mut out = crate::query::query_with(resolved, &query, false, limit)?;
            readiness::annotate_rows(resolved, &mut out.data)?;
            Ok(out)
        }
    })
    .await
}

fn read_query_request(request: &Request) -> Result<(String, Option<usize>, bool), TicketError> {
    let parsed = parse_query(request.uri())?;
    parsed.known(&["q", "limit", "ids"])?;
    let limit = parsed
        .one("limit")?
        .map(|raw| query_uint(&raw, "limit"))
        .transpose()?;
    let ids = parsed
        .one("ids")?
        .map(|raw| query_bool(&raw, "ids"))
        .transpose()?;
    let query = parsed.one("q")?.ok_or_else(|| {
        TicketError::new(
            ErrorKind::Invalid,
            "missing required query parameter: q (the query)",
        )
    })?;
    Ok((query, limit, ids.unwrap_or(false)))
}

/// `GET /api/projects/{code}/changes` — the "Since your last visit" panel
/// (TCK-sscm): `ticket changes --since last` for the web UI's own mark.
async fn changes_list(ProjectPath(project): ProjectPath, request: Request) -> Response {
    if let Err(err) = parse_query(request.uri()).and_then(|query| query.known(&[])) {
        return error_response(err);
    }
    respond_with(project, |resolved| crate::changes::panel_with(resolved)).await
}

/// `POST /api/projects/{code}/changes/seen` `{"token"}` — what the panel
/// showed is seen. 409 `conflict` when that is no longer the state.
async fn changes_seen(ProjectPath(project): ProjectPath, request: Request) -> Response {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Body {
        token: String,
    }
    let body = match read_body(request)
        .await
        .and_then(|bytes| strict_json::<Body>(&bytes, "{\"token\": \"…\"}"))
    {
        Ok(body) => body,
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        crate::changes::seen_with(resolved, &body.token)
    })
    .await
}

/// `GET /api/projects/{code}/activity?ticket=&kind=&actor=&cursor=&limit=`
/// (TCK-9trw) — who did what, newest first
/// ([`crate::activity::activity_with`]). `kind` may repeat.
async fn activity_list(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let query = match parse_query(request.uri()).and_then(|parsed| activity_query(&parsed)) {
        Ok(query) => query,
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        crate::activity::activity_with(resolved, &query)
    })
    .await
}

fn activity_query(parsed: &Query) -> Result<ActivityQuery, TicketError> {
    parsed.known(&["ticket", "kind", "actor", "cursor", "limit"])?;
    let kinds = parsed.many("kind");
    Ok(ActivityQuery {
        ticket: parsed.one("ticket")?,
        kinds: kinds
            .iter()
            .map(|word| Kind::parse(word))
            .collect::<Result<_, _>>()?,
        actor: parsed
            .one("actor")?
            .map(|text| ActorFilter::parse(&text))
            .transpose()?,
        after: parsed
            .one("cursor")?
            .map(|text| Position::parse(&text))
            .transpose()?,
        limit: parsed
            .one("limit")?
            .map(|raw| query_uint(&raw, "limit"))
            .transpose()?,
    })
}

/// `GET /api/projects/{code}/history?status=&theme=&release=&parent=&q=` (TCK-0119) — the
/// history timeline's feed: every live ticket matching the list filters
/// with its status history ([`task::history::history_with`]). Unlike
/// `/api/tasks` there is no window and no status word means EVERY status;
/// `q` is the same title/id match, applied after the core fetch.
async fn history_list(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let parsed = match parse_query(request.uri()) {
        Ok(query) => query,
        Err(err) => return error_response(err),
    };
    if let Err(err) = parsed.known(&["status", "theme", "release", "q", "parent"]) {
        return error_response(err);
    }
    let release = match parsed
        .one("release")
        .and_then(|value| value.map(|raw| query_u32(&raw, "release")).transpose())
    {
        Ok(release) => release,
        Err(err) => return error_response(err),
    };
    let needle = match parsed.one("q") {
        Ok(needle) => needle,
        Err(err) => return error_response(err),
    };
    let parent = match parsed.one("parent") {
        Ok(parent) => parent,
        Err(err) => return error_response(err),
    };
    let query = task::history::HistoryQuery {
        statuses: parsed.many("status"),
        themes: parsed.many("theme"),
        release,
        parent,
    };
    match run_core(project, move |resolved| {
        task::history::history_with(resolved, &query)
    })
    .await
    {
        Ok(mut out) => {
            if let Some(needle) = needle {
                filter_rows_by_text(&mut out.data, &needle, 0);
            }
            output_response(&out)
        }
        Err(err) => error_response(err),
    }
}

/// A u32-bounded query value (release's range — the clap surface).
fn query_u32(value: &str, name: &str) -> Result<u32, TicketError> {
    let parsed = query_uint(value, name)?;
    if parsed <= u32::MAX as usize {
        Ok(parsed as u32)
    } else {
        Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "query parameter {name:?} must be a non-negative integer up to {}",
                u32::MAX
            ),
        ))
    }
}

/// The `q` filter: keep `data.rows` that [`row_matches_text`] across the
/// WHOLE filter result, then cut the limit window — filtering before
/// pagination, so `total` counts every match in the project (not just the
/// ones the limit happened to show first) and `shown`/`truncated`/`limit`
/// describe the window honestly. `limit` 0 = unlimited.
fn filter_rows_by_text(data: &mut Value, needle: &str, limit: usize) {
    let needle = needle.trim().to_lowercase();
    let Value::Object(map) = data else {
        return;
    };
    let rows = match map.get_mut("rows").and_then(Value::as_array_mut) {
        Some(rows) => rows,
        None => return,
    };
    rows.retain(|row| {
        let field = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or("");
        let was = row.get("was").and_then(Value::as_str);
        row_matches_text(field("id"), was, field("title"), &needle)
    });
    let total = rows.len();
    if limit != 0 {
        rows.truncate(limit);
    }
    let shown = rows.len();
    if let Value::Object(map) = data {
        map.insert("total".into(), json!(total));
        map.insert("shown".into(), json!(shown));
        map.insert("truncated".into(), json!(shown < total));
        map.insert("limit".into(), json!(limit));
    }
}

/// The `q` match (`needle` already trimmed + lowercased): a title
/// substring, OR a partial ticket id (TCK-0113, widened by TCK-0128) —
/// `[0-9a-z]` (an optional leading `#`) found inside the id's suffix
/// (`k3v`, `#k3v9` → TCK-k3v9), digits also inside the legacy `was` number
/// (`91`, `#0091` → the ticket migrated from TCK-0091), or `PREFIX-xxx` as
/// a prefix of the id or of `was` (`tck-k3` → TCK-k3v9, `tck-009` → the
/// tickets migrated from TCK-0090..0099). A bare prefix (`tck`) never
/// matches by id: it would match every row. The SPA mirrors this rule for
/// its sub-threshold client-side filter (`spa/src/lib/boardFilters.ts`
/// `textMatches`).
fn row_matches_text(id: &str, was: Option<&str>, title: &str, needle: &str) -> bool {
    if needle.is_empty() || title.to_lowercase().contains(needle) {
        return true;
    }
    let id = id.to_lowercase();
    let was = was.map(str::to_lowercase);
    let fragment = needle.strip_prefix('#').unwrap_or(needle);
    if !fragment.is_empty()
        && fragment
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
    {
        let suffix = id.rsplit('-').next().unwrap_or("");
        if suffix.contains(fragment) {
            return true;
        }
        let digits = fragment.bytes().all(|b| b.is_ascii_digit());
        return digits
            && was
                .as_deref()
                .is_some_and(|was| was.rsplit('-').next().unwrap_or("").contains(fragment));
    }
    let Some((prefix, rest)) = needle.rsplit_once('-') else {
        return false;
    };
    let prefix_ok = prefix
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_lowercase())
        && prefix
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    prefix_ok
        && rest
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
        && (id.starts_with(needle) || was.as_deref().is_some_and(|was| was.starts_with(needle)))
}

/// `POST /api/projects/{code}/tasks {title,status?,theme?,release?,parent?,key?,template?}` —
/// validated by the
/// CLI's own patch parser (`task::parse_patch`: strict whitelist, shared
/// messages) plus the create-only rules: title required and non-empty,
/// release a non-negative u32 (the clap surface's range).
async fn tasks_create(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text.to_string(),
        Err(err) => {
            return error_response(TicketError::new(
                ErrorKind::Invalid,
                format!("the request body is not valid UTF-8: {err}"),
            ))
        }
    };
    let init = match parse_new_ticket(&text) {
        Ok(init) => init,
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        task::create_with(
            resolved,
            &task::NewTask {
                title: &init.title,
                status: init.status,
                theme: init.theme.as_ref().map(Option::as_deref),
                release: init.release,
                parent: init.parent.as_deref(),
                key: init.key.as_deref(),
                template: init.template.as_deref(),
            },
        )
    })
    .await
}

/// The parsed `POST /api/projects/{code}/tasks` body (see [`tasks_create`]).
#[derive(Debug)]
struct NewTicketBody {
    title: String,
    status: Option<TicketStatus>,
    /// `Some(None)`: a `null` in the body, which wins over the template's.
    theme: Option<Option<String>>,
    /// As `theme`.
    release: Option<Option<u32>>,
    /// TCK-0116: the new ticket's parent (`task new --parent`).
    parent: Option<String>,
    /// TCK-218a: the idempotency key (`task new --key`).
    key: Option<String>,
    /// TCK-e97g: the template's name (`task new --template`).
    template: Option<String>,
}

/// The create-only body keys, lifted out before the shared patch parser.
struct CreateOnly {
    parent: Option<String>,
    key: Option<String>,
    template: Option<String>,
}

/// Validate through the shared patch parser, then impose create rules.
/// `parent` (TCK-0116), `key` (TCK-218a) and `template` (TCK-e97g) are
/// create-only — the PATCH whitelist never gains them (parents change
/// through the link endpoints, a key never changes, a template is no field)
/// — so they are lifted out of the object before the shared parser sees the
/// rest.
fn parse_new_ticket(text: &str) -> Result<NewTicketBody, TicketError> {
    let (text, create_only) = take_create_only(text)?;
    let patch = task::parse_patch(&text)?;
    let title = patch
        .title
        .filter(|title| !title.trim().is_empty())
        .ok_or_else(|| {
            TicketError::new(
                ErrorKind::Invalid,
                "title is required (a non-empty string) — POST /api/projects/{CODE}/tasks takes \
             {title,status?,theme?,release?,parent?,key?,template?}",
            )
        })?;
    let release = match patch.release {
        None => None,
        Some(None) => Some(None),
        Some(Some(value)) if (0..=u32::MAX as i64).contains(&value) => Some(Some(value as u32)),
        Some(Some(value)) => {
            return Err(TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "release must be a non-negative integer up to {} (got {value})",
                    u32::MAX
                ),
            ))
        }
    };
    Ok(NewTicketBody {
        title,
        status: patch.status,
        theme: patch.theme,
        release,
        parent: create_only.parent,
        key: create_only.key,
        template: create_only.template,
    })
}

/// Split `parent`, `key` and `template` off a `POST /api/projects/{code}/tasks` body:
/// `null`/absent → none, a (for `parent` non-empty) string → the value,
/// anything else Invalid; the core validates a key and a template's name. Bodies that are
/// not a JSON object pass through untouched (the shared parser owns that
/// error).
fn take_create_only(text: &str) -> Result<(String, CreateOnly), TicketError> {
    let Ok(Value::Object(mut map)) = serde_json::from_str::<Value>(text.trim()) else {
        let none = CreateOnly {
            parent: None,
            key: None,
            template: None,
        };
        return Ok((text.to_string(), none));
    };
    let parent = match map.remove("parent") {
        None | Some(Value::Null) => None,
        Some(Value::String(id)) if !id.trim().is_empty() => Some(id),
        Some(_) => {
            return Err(TicketError::new(
                ErrorKind::Invalid,
                "parent must be a ticket id string or null",
            ))
        }
    };
    let key = match map.remove("key") {
        None | Some(Value::Null) => None,
        Some(Value::String(key)) => Some(key),
        Some(_) => {
            return Err(TicketError::new(
                ErrorKind::Invalid,
                "key must be a string or null",
            ))
        }
    };
    let template = match map.remove("template") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => Some(name),
        Some(_) => {
            return Err(TicketError::new(
                ErrorKind::Invalid,
                "template must be a string or null",
            ))
        }
    };
    let create_only = CreateOnly {
        parent,
        key,
        template,
    };
    Ok((Value::Object(map).to_string(), create_only))
}

/// `GET /api/projects/{code}/tasks/{id}` — the full `task show` payload (meta, desc,
/// spec, links, counts, comments), and why it cannot start now (`not_ready`,
/// TCK-p3gf).
async fn task_show(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
) -> Response {
    respond_with(project, move |resolved| {
        let mut out = task::show_with(resolved, &id)?;
        readiness::annotate_ticket(resolved, &mut out.data)?;
        Ok(out)
    })
    .await
}

/// `PATCH /api/projects/{code}/tasks/{id}` — the raw body IS the merge-patch the CLI
/// pipes over stdin; `update_with` parses it with the shared validator
/// (whitelist, unknown-field and type errors byte-identical to the CLI).
async fn task_update(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        task::update_with(resolved, &id, bytes.as_slice())
    })
    .await
}

/// `DELETE /api/projects/{code}/tasks/{id}` — soft delete by default. `?purge=1` runs
/// the destructive purge behind the same confirmation rule the CLI's
/// typed prompt and `--yes-purge` enforce (LOGGED): the request must
/// carry `{"confirm":"purge <ID>"}` matching EXACTLY (the CLI's
/// `purge_confirmation_matches` is reused, trailing newline tolerated as
/// on a terminal); anything else is 422 and nothing is destroyed.
async fn task_delete(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let parsed = match parse_query(request.uri()) {
        Ok(query) => query,
        Err(err) => return error_response(err),
    };
    if let Err(err) = parsed.known(&["purge"]) {
        return error_response(err);
    }
    let purge = match parsed.one("purge") {
        Ok(Some(raw)) => match query_bool(&raw, "purge") {
            Ok(true) => true,
            Ok(false) => false,
            Err(err) => return error_response(err),
        },
        Ok(None) => false,
        Err(err) => return error_response(err),
    };
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    if purge {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct ConfirmBody {
            confirm: String,
        }
        let body = match strict_json::<ConfirmBody>(&bytes, "the purge confirmation body") {
            Ok(body) => body,
            Err(mut err) => {
                err.message = format!(
                    "{} — ?purge=1 requires {{\"confirm\":\"purge {id}\"}} exactly",
                    err.message
                );
                return error_response(err);
            }
        };
        if !task::purge_confirmation_matches(&body.confirm, &id) {
            return error_response(TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "confirmation did not match — the body must be exactly \
                     {{\"confirm\":\"purge {id}\"}}; purge aborted"
                ),
            ));
        }
    } else if let Err(err) = require_empty_body(&bytes) {
        return error_response(err);
    }
    respond_with(project, move |resolved| {
        // `yes_purge` carries the already-confirmed state; the read_line
        // hook is never reached on this path (purge confirmed above or
        // not requested).
        task::delete_with(
            resolved,
            &id,
            purge,
            purge,
            false,
            &mut || Ok(String::new()),
        )
    })
    .await
}

/// `POST /api/projects/{code}/tasks/{id}/restore` — no body.
async fn task_restore(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    if let Err(err) = require_empty_body(&bytes) {
        return error_response(err);
    }
    respond_with(project, move |resolved| task::restore_with(resolved, &id)).await
}

/// `POST /api/projects/{code}/tasks/{id}/claim` (TCK-0137) — `task <ID> claim`: the
/// server's actor (its `TICKET_ACTOR`, else the project's git
/// `user.name`; never a detected agent) takes the ticket; a held ticket is 409 `ok:false`
/// `conflict`. Empty body, or `{"reason": "…"}` (TCK-s19b) and
/// `{"ttl": "4h"}` (TCK-6whs).
async fn task_claim(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let body = if require_empty_body(&bytes).is_ok() {
        ClaimBody::default()
    } else {
        match strict_json::<ClaimBody>(&bytes, "the claim body") {
            Ok(body) => body,
            Err(err) => return error_response(err),
        }
    };
    respond_with(project, move |resolved| {
        task::claim_with(resolved, &id, body.reason.as_deref(), body.ttl.as_deref())
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaimBody {
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    ttl: Option<String>,
}

/// `POST /api/projects/{code}/tasks/{id}/heartbeat` (TCK-6whs) —
/// `task <ID> heartbeat` as the server's actor. Empty body, or
/// `{"ttl": "4h"}`.
async fn task_heartbeat(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    match lease_body(request).await {
        Ok(ttl) => {
            respond_with(project, move |resolved| {
                task::heartbeat_with(resolved, &id, ttl.as_deref())
            })
            .await
        }
        Err(err) => error_response(err),
    }
}

/// `POST /api/projects/{code}/tasks/{id}/reclaim` (TCK-6whs) —
/// `task <ID> reclaim` as the server's actor. Empty body, or
/// `{"ttl": "4h"}`.
async fn task_reclaim(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    match lease_body(request).await {
        Ok(ttl) => {
            respond_with(project, move |resolved| {
                task::reclaim_with(resolved, &id, ttl.as_deref())
            })
            .await
        }
        Err(err) => error_response(err),
    }
}

/// The optional `{"ttl"}` of the heartbeat and reclaim routes.
async fn lease_body(request: Request) -> Result<Option<String>, TicketError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct LeaseBody {
        #[serde(default)]
        ttl: Option<String>,
    }
    let bytes = read_body(request).await?;
    if require_empty_body(&bytes).is_ok() {
        return Ok(None);
    }
    Ok(strict_json::<LeaseBody>(&bytes, "the lease body")?.ttl)
}

/// `POST /api/projects/{code}/tasks/{id}/unclaim` (TCK-0137) — `task <ID> unclaim`.
async fn task_unclaim(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    if let Err(err) = require_empty_body(&bytes) {
        return error_response(err);
    }
    respond_with(project, move |resolved| task::unclaim_with(resolved, &id)).await
}

// --- content (desc / spec / report) ------------------------------------------------------------

/// `GET /api/projects/{code}/tasks/{id}/desc|spec|report` — `{target,hash,content}` (the `get`
/// payload: stored canonical bytes inside `content`).
async fn task_desc_get(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
) -> Response {
    content_run(project, id, ContentTarget::Desc, ContentOp::Get, None).await
}

async fn task_spec_get(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
) -> Response {
    content_run(project, id, ContentTarget::Spec, ContentOp::Get, None).await
}

async fn task_report_get(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
) -> Response {
    content_run(project, id, ContentTarget::Report, ContentOp::Get, None).await
}

/// `PUT /api/projects/{code}/tasks/{id}/desc|spec|report {content}` — the set op. The empty
/// guard stays on (the API has no `--allow-empty`; LOGGED).
async fn task_desc_set(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    content_run(
        project,
        id,
        ContentTarget::Desc,
        ContentOp::Set,
        Some(request),
    )
    .await
}

async fn task_spec_set(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    content_run(
        project,
        id,
        ContentTarget::Spec,
        ContentOp::Set,
        Some(request),
    )
    .await
}

async fn task_report_set(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    content_run(
        project,
        id,
        ContentTarget::Report,
        ContentOp::Set,
        Some(request),
    )
    .await
}

async fn task_desc_append(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    content_run(
        project,
        id,
        ContentTarget::Desc,
        ContentOp::Append,
        Some(request),
    )
    .await
}

async fn task_spec_append(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    content_run(
        project,
        id,
        ContentTarget::Spec,
        ContentOp::Append,
        Some(request),
    )
    .await
}

async fn task_report_append(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    content_run(
        project,
        id,
        ContentTarget::Report,
        ContentOp::Append,
        Some(request),
    )
    .await
}

/// The shared content handler: `request` present for set/append (the
/// `{content}` wrapper), absent for get.
async fn content_run(
    project: SharedProject,
    id: String,
    target: ContentTarget,
    op: ContentOp,
    request: Option<Request>,
) -> Response {
    let (content, expect_revision) = match request {
        None => (String::new(), None),
        Some(request) => match read_body(request).await {
            Ok(bytes) => match strict_json::<ContentBody>(&bytes, "the content body") {
                Ok(body) => (body.content, body.expect_revision),
                Err(err) => return error_response(err),
            },
            Err(err) => return error_response(err),
        },
    };
    respond_with(project, move |resolved| {
        task::content_expecting_with(
            resolved,
            &id,
            target,
            op,
            content.as_bytes(),
            false,
            expect_revision.as_deref(),
        )
    })
    .await
}

/// `PUT`/`POST append` body: `{content}` (markdown as one JSON string),
/// plus TCK-0137's optional `expect_revision` (the revision the editor
/// loaded — a stale one is 409 `ok:false` `conflict`, nothing written).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContentBody {
    content: String,
    #[serde(default)]
    expect_revision: Option<String>,
}

// --- comments -----------------------------------------------------------------------

/// `GET /api/projects/{code}/tasks/{id}/comments?status=&target=` — the `comment list`
/// filter surface (`all` omitted: removed comments stay hidden, like the
/// CLI default — logged).
async fn comments_list(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let parsed = match parse_query(request.uri()) {
        Ok(query) => query,
        Err(err) => return error_response(err),
    };
    if let Err(err) = parsed.known(&["status", "target"]) {
        return error_response(err);
    }
    let (status, target) = match (parsed.one("status"), parsed.one("target")) {
        (Ok(status), Ok(target)) => (status, target),
        (Err(err), _) | (_, Err(err)) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        comments::list_with(resolved, &id, target.as_deref(), status.as_deref(), false)
    })
    .await
}

/// `POST /api/projects/{code}/tasks/{id}/comments {target,from,to,text[,src_text]}` —
/// anchors validated against the current document inside the core
/// (shared messages); `src_text` mismatch is extraction-wins, like the
/// CLI hint.
async fn comment_add(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let body = match strict_json::<CommentAddBody>(&bytes, "the comment body") {
        Ok(body) => body,
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        comments::add_with(
            resolved,
            &id,
            &body.target,
            &body.from,
            &body.to,
            body.src_text.as_deref(),
            &body.text,
        )
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommentAddBody {
    target: String,
    from: String,
    to: String,
    text: String,
    src_text: Option<String>,
}

/// `PATCH /api/projects/{code}/tasks/{id}/comments/{cid}` — `{text}` (edit) XOR
/// `{status:"open"|"closed"}` (reopen/close); exactly one, or 422.
async fn comment_patch(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, cid)): axum::extract::Path<(String, String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let asked = match CommentChange::parse(&bytes) {
        Ok(asked) => asked,
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| match asked {
        CommentChange::Text(text) => comments::edit_with(resolved, &id, &cid, &text),
        CommentChange::Close => comments::set_status_with(resolved, &id, &cid, false),
        CommentChange::Reopen => comments::set_status_with(resolved, &id, &cid, true),
    })
    .await
}

/// What a PATCH asks of a comment, on a ticket or a document: exactly one
/// of `{text}` and `{status}`.
pub(super) enum CommentChange {
    Text(String),
    Close,
    Reopen,
}

impl CommentChange {
    pub(super) fn parse(bytes: &[u8]) -> Result<CommentChange, TicketError> {
        let body = strict_json::<CommentPatchBody>(bytes, "the comment patch body")?;
        match (body.text, body.status.as_deref()) {
            (Some(text), None) => Ok(CommentChange::Text(text)),
            (None, Some("open")) => Ok(CommentChange::Reopen),
            (None, Some("closed")) => Ok(CommentChange::Close),
            (None, Some(other)) => Err(TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "invalid status {other:?}: must be one of open|closed (status is the \
                     comment's open/closed toggle)"
                ),
            )
            .with_details(json!({ "status": other, "valid": ["open", "closed"] }))),
            _ => Err(TicketError::new(
                ErrorKind::Invalid,
                "provide exactly one of {text,status} — {text} edits the comment, \
                 {status:\"open\"|\"closed\"} reopens or closes it",
            )),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommentPatchBody {
    text: Option<String>,
    status: Option<String>,
}

/// `DELETE /api/projects/{code}/tasks/{id}/comments/{cid}` — soft, no body.
async fn comment_delete(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, cid)): axum::extract::Path<(String, String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    if let Err(err) = require_empty_body(&bytes) {
        return error_response(err);
    }
    respond_with(project, move |resolved| {
        comments::remove_with(resolved, &id, &cid)
    })
    .await
}

// --- questions ----------------------------------------------------------------------

/// `GET /api/projects/{code}/tasks/{id}/questions?status=open|answered|resolved` (open is
/// the default, like the CLI).
async fn questions_list(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let parsed = match parse_query(request.uri()) {
        Ok(query) => query,
        Err(err) => return error_response(err),
    };
    if let Err(err) = parsed.known(&["status"]) {
        return error_response(err);
    }
    let status = match parsed.one("status") {
        Ok(status) => status,
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        questions::list_with(resolved, &id, status.as_deref())
    })
    .await
}

/// `POST /api/projects/{code}/tasks/{id}/questions` — one object
/// `{question,suggestions?:[{text}]}` or an array of them (batch). The
/// body is re-serialized as the CLI's JSONL and fed to the SAME batch
/// parser, so validation and error strings (`line N: …`) are identical.
/// TCK-vhsa: JSON only, and `LocalFiles::Disabled` — a local image path is
/// never read on the server (the link stays verbatim, with a warning).
async fn question_add(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let jsonl = match question_jsonl(&bytes) {
        Ok(jsonl) => jsonl,
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        questions::add_with(resolved, &id, &jsonl, questions::LocalFiles::Disabled)
    })
    .await
}

/// Object-or-array body → the JSONL batch the core parses.
fn question_jsonl(bytes: &[u8]) -> Result<String, TicketError> {
    let value: Value = serde_json::from_slice(bytes).map_err(|err| {
        TicketError::new(
            ErrorKind::Invalid,
            format!("the question body is not valid JSON: {err}"),
        )
    })?;
    match value {
        Value::Array(items) => Ok(items
            .iter()
            .map(|item| item.to_string())
            .collect::<Vec<_>>()
            .join("\n")),
        Value::Object(_) => Ok(value.to_string()),
        _ => Err(TicketError::new(
            ErrorKind::Invalid,
            "the question body must be a JSON object (one question) or an array of them — \
             each {question,suggestions?}",
        )),
    }
}

/// `PATCH /api/projects/{code}/tasks/{id}/questions/{qid}` (TCK-sydn) —
/// one question object in the POST add shape, the whole new body; fed to
/// `question edit`'s core as one JSONL line (`LocalFiles::Disabled`, like
/// the add). Response: the CLI's JSON view of the edited question.
async fn question_edit(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, qid)): axum::extract::Path<(String, String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let jsonl = match question_edit_jsonl(&bytes) {
        Ok(jsonl) => jsonl,
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        questions::edit_with(resolved, &id, &qid, &jsonl, questions::LocalFiles::Disabled)
    })
    .await
}

/// The edit body: exactly one question object → its JSONL line.
fn question_edit_jsonl(bytes: &[u8]) -> Result<String, TicketError> {
    let value: Value = serde_json::from_slice(bytes).map_err(|err| {
        TicketError::new(
            ErrorKind::Invalid,
            format!("the question body is not valid JSON: {err}"),
        )
    })?;
    match value {
        Value::Object(_) => Ok(value.to_string()),
        _ => Err(TicketError::new(
            ErrorKind::Invalid,
            "the edit body must be one JSON question object {question,context?,suggestions?,…} \
             — the whole new question",
        )),
    }
}

/// `POST …/questions/{qid}/approve {suggestion}` — 1-based, like the CLI
/// flag (LOGGED).
async fn question_approve(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, qid)): axum::extract::Path<(String, String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let body = match strict_json::<ApproveBody>(&bytes, "the approve body") {
        Ok(body) => body,
        Err(err) => return error_response(err),
    };
    let suggestion = body.suggestion;
    respond_with(project, move |resolved| {
        questions::approve_with(resolved, &id, &qid, suggestion)
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApproveBody {
    suggestion: usize,
}

/// `DELETE …/questions/{qid}/approve` (TCK-6cbv) — no body: withdraw
/// every approval (`question unapprove <qid>`).
async fn question_unapprove_all(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, qid)): axum::extract::Path<(String, String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    if let Err(err) = require_empty_body(&bytes) {
        return error_response(err);
    }
    respond_with(project, move |resolved| {
        questions::unapprove_with(resolved, &id, &qid, None)
    })
    .await
}

/// `DELETE …/questions/{qid}/approve/{n}` (TCK-6cbv) — no body: withdraw
/// approval N (1-based, `question unapprove <qid> N`).
async fn question_unapprove_one(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, qid, n)): axum::extract::Path<(String, String, String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    if let Err(err) = require_empty_body(&bytes) {
        return error_response(err);
    }
    let suggestion = match n.parse::<usize>() {
        Ok(n) => n,
        Err(_) => {
            return error_response(TicketError::new(
                ErrorKind::Invalid,
                format!("{n:?} is not an option number (1-based)"),
            ))
        }
    };
    respond_with(project, move |resolved| {
        questions::unapprove_with(resolved, &id, &qid, Some(suggestion))
    })
    .await
}

/// `DELETE …/questions/{qid}/answer` (TCK-6cbv) — no body: clear the free
/// answer (`question unanswer <qid>`).
async fn question_unanswer(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, qid)): axum::extract::Path<(String, String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    if let Err(err) = require_empty_body(&bytes) {
        return error_response(err);
    }
    respond_with(project, move |resolved| {
        questions::unanswer_with(resolved, &id, &qid)
    })
    .await
}

/// `POST …/questions/{qid}/clarify {note?}` (TCK-6cbv) — an empty body or
/// `{}` asks without a note.
async fn question_clarify(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, qid)): axum::extract::Path<(String, String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let note = if require_empty_body(&bytes).is_ok() {
        None
    } else {
        match strict_json::<ClarifyBody>(&bytes, "the clarify body") {
            Ok(body) => body.note,
            Err(err) => return error_response(err),
        }
    };
    respond_with(project, move |resolved| {
        questions::clarify_with(resolved, &id, &qid, note.as_deref())
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClarifyBody {
    #[serde(default)]
    note: Option<String>,
}

/// `DELETE …/questions/{qid}/clarify` (TCK-6cbv) — no body: withdraw the
/// clarify flag (`question unclarify <qid>`).
async fn question_unclarify(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, qid)): axum::extract::Path<(String, String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    if let Err(err) = require_empty_body(&bytes) {
        return error_response(err);
    }
    respond_with(project, move |resolved| {
        questions::unclarify_with(resolved, &id, &qid)
    })
    .await
}

/// `POST …/questions/{qid}/answer {text}`.
async fn question_answer(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, qid)): axum::extract::Path<(String, String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let body = match strict_json::<AnswerBody>(&bytes, "the answer body") {
        Ok(body) => body,
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        questions::answer_with(resolved, &id, &qid, &body.text)
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerBody {
    text: String,
}

/// `POST …/questions/{qid}/resolve` — no body.
async fn question_resolve(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, qid)): axum::extract::Path<(String, String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    if let Err(err) = require_empty_body(&bytes) {
        return error_response(err);
    }
    respond_with(project, move |resolved| {
        questions::resolve_with(resolved, &id, &qid)
    })
    .await
}

/// `POST …/questions/{qid}/reopen` — no body (TCK-0106).
async fn question_reopen(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, qid)): axum::extract::Path<(String, String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    if let Err(err) = require_empty_body(&bytes) {
        return error_response(err);
    }
    respond_with(project, move |resolved| {
        questions::reopen_with(resolved, &id, &qid)
    })
    .await
}

/// `GET /api/projects/{code}/questions?status=open|answered|resolved` (TCK-0027) — the
/// PROJECT-WIDE inbox join: every ticket's questions (server-side join
/// with the ticket id + title), oldest first, one call for the inbox.
/// `status` is repeatable like the flags (`?status=open&status=answered`
/// is the inbox's pair); absent = the CLI default `open`. Strict query,
/// shared invalid-status error, house `{rows,total,shown}` envelope.
async fn questions_inbox(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let parsed = match parse_query(request.uri()) {
        Ok(query) => query,
        Err(err) => return error_response(err),
    };
    if let Err(err) = parsed.known(&["status"]) {
        return error_response(err);
    }
    let statuses = parsed.many("status");
    respond_with(project, move |resolved| {
        let raw: Vec<&str> = statuses.iter().map(String::as_str).collect();
        questions::list_project_with(resolved, &raw)
    })
    .await
}

/// `GET /api/questions?status=open|answered|resolved` — global (TCK-st5d):
/// the questions and the counts of every project in one answer, a project
/// that cannot be read as its own `error` ([`super::inbox`]). Same query as
/// [`questions_inbox`], checked before any project is looked at.
async fn questions_all(State(state): State<AppState>, request: Request) -> Response {
    let statuses = parse_query(request.uri()).and_then(|query| {
        query.known(&["status"])?;
        let raw = query.many("status");
        let raw: Vec<&str> = raw.iter().map(String::as_str).collect();
        questions::inbox::statuses(&raw)
    });
    let read = match statuses {
        Ok(statuses) => super::inbox::read(&state, statuses).await,
        Err(err) => Err(err),
    };
    match read {
        Ok(inbox) => json_response(StatusCode::OK, envelope::success_json(&inbox.data())),
        Err(err) => error_response(err),
    }
}

/// `GET /api/lookup?q=<text>&project=<CODE>` — global (TCK-9hkw): the
/// tickets and questions whose ids are in the text ([`super::lookup`]);
/// `project` is the one the reader is in.
async fn lookup(State(state): State<AppState>, request: Request) -> Response {
    let query = parse_query(request.uri()).and_then(|query| {
        query.known(&["q", "project"])?;
        let text = query.one("q")?.ok_or_else(|| {
            TicketError::new(
                ErrorKind::Invalid,
                "missing required query parameter: q (a text with ids)",
            )
        })?;
        Ok((text, query.one("project")?))
    });
    let read = match query {
        Ok((text, project)) => super::lookup::read(&state, &text, project).await,
        Err(err) => Err(err),
    };
    match read {
        Ok(data) => json_response(StatusCode::OK, envelope::success_json(&data)),
        Err(err) => error_response(err),
    }
}

// --- links --------------------------------------------------------------------------

/// `POST /api/projects/{code}/tasks/{id}/links {kind,other}` — `link add` (shared
/// invalid-kind error, shared cycle warning semantics).
async fn link_add(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    link_run(project, id, request, LinkAction::Add).await
}

/// `DELETE /api/projects/{code}/tasks/{id}/links {kind,other}` — `link remove`.
async fn link_remove(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    link_run(project, id, request, LinkAction::Remove).await
}

async fn link_run(
    project: SharedProject,
    id: String,
    request: Request,
    action: LinkAction,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let body = match strict_json::<LinkBody>(&bytes, "the link body") {
        Ok(body) => body,
        Err(err) => return error_response(err),
    };
    let kind = match LinkKind::parse(&body.kind) {
        Some(kind) => kind,
        None => return error_response(invalid_link_kind(&body.kind)),
    };
    respond_with(project, move |resolved| {
        task::link_with(resolved, &id, action, kind, &body.other)
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkBody {
    kind: String,
    other: String,
}

/// `GET /api/projects/{code}/tasks/{id}/chain` (TCK-0028) — the transitive blocked-by path
/// for the sidebar's chain line: `data.chain` is the blocker ids from the
/// direct blocker to the terminal root (first-found DFS, ascending id
/// order, cycle-safe; empty when unblocked).
async fn task_chain(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
) -> Response {
    respond_with(project, move |resolved| task::chain_with(resolved, &id)).await
}

/// `GET /api/projects/{code}/tasks/{id}/brief` (TCK-0064) — the paste-ready agent briefing:
/// `data = {id, revision, brief}` where `brief` is the exact markdown the
/// CLI's `task <ID> brief --json` prints (one Rust core, byte parity by
/// construction). Unknown or soft-deleted ids answer the shared 404
/// envelope (`require_live`).
async fn task_brief(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
) -> Response {
    respond_with(project, move |resolved| brief::brief_with(resolved, &id)).await
}

/// `GET /api/projects/{code}/refs?id=&id=…` (TCK-ag4w) — what the ids
/// written in a text name: `data = {rows: [{ref, id, title, status,
/// deleted}]}`, `ref` as asked; an id that names no ticket has no row.
async fn ticket_refs(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let parsed = match parse_query(request.uri()) {
        Ok(query) => query,
        Err(err) => return error_response(err),
    };
    if let Err(err) = parsed.known(&["id"]) {
        return error_response(err);
    }
    let ids = parsed.many("id");
    respond_with(project, move |resolved| {
        let found = resolved.store.ticket_refs(&ids)?;
        let rows: Vec<Value> = ids
            .iter()
            .zip(found)
            .filter_map(|(raw, row)| {
                row.map(|row| {
                    json!({
                        "ref": raw,
                        "id": row.id,
                        "title": row.title,
                        "status": row.status,
                        "deleted": row.deleted,
                    })
                })
            })
            .collect();
        Ok(Output::new("", json!({ "rows": rows })))
    })
    .await
}

// --- similar (TCK-0030 core, TCK-0060 fallback + panel feed) --------------------------

/// `GET /api/projects/{code}/tasks/{id}/similar?limit=` — the similar panel's feed: the
/// `ticket similar` embeddings core on `spawn_blocking` where available
/// (`data.engine: "embeddings"`, cosine-ranked rows with the CLI's Shares
/// cell), with a fallback to title matches (`data.engine: "fts"`, scoreless
/// title-snippet rows) whenever that core answers the no-index / no-model /
/// no-chunks `Invalid` class, or this build has none; `data.reason` then says
/// which (TCK-1qaa). A NotFound (unknown/deleted id) NEVER falls back — an
/// unknown ticket is unknown regardless of any index — and the stale-index
/// 409 `ok:true` shape is the embeddings answer unchanged. `limit` follows
/// the CLI: absent → the engine's default (10 cosine / 5 fts), `0` →
/// unlimited.
async fn task_similar(
    State(state): State<AppState>,
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let limit = match parse_query(request.uri()).and_then(|query| {
        query.known(&["limit"])?;
        optional_limit(&query)
    }) {
        Ok(limit) => limit,
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        state.similarity.of_ticket(resolved, &id, limit)
    })
    .await
}

fn optional_limit(query: &Query) -> Result<Option<usize>, TicketError> {
    query
        .one("limit")?
        .map(|raw| query_uint(&raw, "limit"))
        .transpose()
}

/// `GET /api/projects/{code}/similar?q=&limit=` (TCK-1qaa): the tickets
/// closest to a text in meaning, or, with `data.reason` saying why, those
/// holding any of its words. Read-only, and never a download.
async fn similar_to_text(
    State(state): State<AppState>,
    ProjectPath(project): ProjectPath,
    request: Request,
) -> Response {
    let asked = parse_query(request.uri()).and_then(|query| {
        query.known(&["q", "limit"])?;
        let text = query
            .one("q")?
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| {
                TicketError::new(
                    ErrorKind::Invalid,
                    "missing required query parameter: q (the text to compare with)",
                )
            })?;
        Ok((text, optional_limit(&query)?))
    });
    let (text, limit) = match asked {
        Ok(asked) => asked,
        Err(err) => return error_response(err),
    };
    match state.similarity.query(project, &text, limit).await {
        Ok(data) => json_response(StatusCode::OK, envelope::success_json(&data)),
        Err(err) => error_response(err),
    }
}

/// `GET /api/projects/{code}/index` (TCK-1qaa): whether this build has the
/// similarity engine, the model and this project's index, and what is being
/// done about it.
async fn index_state(
    State(state): State<AppState>,
    ProjectPath(project): ProjectPath,
    request: Request,
) -> Response {
    if let Err(err) = parse_query(request.uri()).and_then(|query| query.known(&[])) {
        return error_response(err);
    }
    respond_with(project, move |resolved| {
        Ok(Output::new("", state.similarity.state(resolved)?))
    })
    .await
}

/// `POST /api/projects/{code}/index` (TCK-1qaa): fetch the model if it is
/// missing and build this project's index, in the background. The only
/// request that downloads. Answers like [`index_state`].
async fn index_build(
    State(state): State<AppState>,
    ProjectPath(project): ProjectPath,
    request: Request,
) -> Response {
    if let Err(err) = read_body(request)
        .await
        .and_then(|bytes| require_empty_body(&bytes))
    {
        return error_response(err);
    }
    respond_with(project, move |resolved| {
        state.similarity.request_build(resolved)?;
        Ok(Output::new("", state.similarity.state(resolved)?))
    })
    .await
}

// --- themes -------------------------------------------------------------------------

// --- assets (TCK-0087, SPEC §4.6) --------------------------------------------------

/// `GET /api/projects/{code}/tasks/{id}/assets` — the metadata list (no bytes); the CLI
/// `asset list` core renders it.
async fn assets_list(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
) -> Response {
    respond_with(project, move |resolved| {
        asset_core::list_with(resolved, &id)
    })
    .await
}

/// `POST /api/projects/{code}/tasks/{id}/assets?filename=<name>` — the body IS the bytes
/// (no multipart; the raw-body pattern). `filename` is required (the API
/// has no source path to derive one from — it is `--name`'s twin) and
/// `caption` optional; both ride the same sanitization/type detection the CLI
/// core applies. `MAX_BODY` is the 16 MiB cap, matching the CLI's — parity
/// by construction. Oversize answers 422 (`Invalid`), the house envelope.
async fn asset_upload(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let parsed = match parse_query(request.uri()) {
        Ok(query) => query,
        Err(err) => return error_response(err),
    };
    if let Err(err) = parsed.known(&["filename", "caption"]) {
        return error_response(err);
    }
    let filename = match parsed.one("filename") {
        Ok(Some(name)) => name,
        Ok(None) => {
            return error_response(TicketError::new(
                ErrorKind::Invalid,
                "the filename query parameter is required — POST the raw bytes to \
                 /api/projects/{CODE}/tasks/{id}/assets?filename=<name> (the body is the file; no multipart)",
            ))
        }
        Err(err) => return error_response(err),
    };
    let caption = parsed.one("caption").unwrap_or(None);
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        asset_core::add_with(
            resolved,
            &id,
            bytes.as_slice(),
            &filename,
            caption.as_deref(),
        )
    })
    .await
}

/// The CSP for every renderable document kind — SVG, HTML and the
/// text-like kinds (TCK-4wqq, SPEC §7): `sandbox` without `allow-scripts`
/// or `allow-same-origin` (scripts never run; the document has an opaque
/// origin, even opened directly in a tab), no remote loads, inline styles
/// and `data:` images/fonts only, framable by the SPA alone. Byte-exact:
/// TCK-97s7 and the tests assert it.
pub const ASSET_CSP_DOCUMENT: &str = "sandbox; default-src 'none'; style-src 'unsafe-inline'; \
                                      img-src data:; font-src data:; frame-ancestors 'self'";
/// The HTML and SVG policy under `?remote=1` (TCK-a077): `https:`
/// stylesheets, fonts and images as well, and nothing else — no scripts,
/// frames, media or connections, and the same `sandbox`, so a tab that
/// opens the URL directly runs nothing either. `base-uri` and `form-action`
/// do not fall back to `default-src`: they are closed by name.
pub const ASSET_CSP_DOCUMENT_REMOTE: &str =
    "sandbox; default-src 'none'; style-src 'unsafe-inline' https:; img-src data: https:; \
     font-src data: https:; base-uri 'none'; form-action 'none'; frame-ancestors 'self'";
/// The CSP for raster images and `other` (nothing in them should load or
/// run anything).
pub const ASSET_CSP_INERT: &str = "sandbox; default-src 'none'";
/// The CSP for PDF: framable by the SPA, no `sandbox` (Chromium refuses to
/// render a PDF in a sandboxed document).
pub const ASSET_CSP_PDF: &str = "frame-ancestors 'self'";

/// The byte route's per-kind response headers (TCK-4wqq, SPEC §7) — the one
/// place they are decided (the `{aid}` and the by-name route share it).
/// `Content-Type`, `Content-Disposition` and `Content-Security-Policy` per
/// kind, plus the headers every 200 carries (`nosniff`, `no-store`,
/// `no-referrer`, same-origin CORP). The caller adds the `ETag`.
/// `download` forces `attachment` for any kind (`?download=1`); `remote`
/// (`?remote=1`) picks [`ASSET_CSP_DOCUMENT_REMOTE`] for HTML and SVG and
/// changes nothing for any other kind.
pub fn asset_response_headers(
    kind: AssetKind,
    mime: &str,
    filename: &str,
    download: bool,
    remote: bool,
) -> HeaderMap {
    let rich_document = if remote {
        ASSET_CSP_DOCUMENT_REMOTE
    } else {
        ASSET_CSP_DOCUMENT
    };
    let (content_type, inline, csp) = match kind {
        // `from_mime` maps only the four raster mimes to Image, so the
        // stored value is a known-safe type.
        AssetKind::Image => (mime, true, ASSET_CSP_INERT),
        AssetKind::Svg => ("image/svg+xml", true, rich_document),
        AssetKind::Html => ("text/html; charset=utf-8", true, rich_document),
        AssetKind::Markdown | AssetKind::Mermaid | AssetKind::Json | AssetKind::Text => {
            ("text/plain; charset=utf-8", true, ASSET_CSP_DOCUMENT)
        }
        AssetKind::Pdf => ("application/pdf", true, ASSET_CSP_PDF),
        AssetKind::Other => ("application/octet-stream", false, ASSET_CSP_INERT),
    };
    let disposition = format!(
        "{}; {}",
        if inline && !download {
            "inline"
        } else {
            "attachment"
        },
        disposition_filename(filename)
    );
    let mut headers = HeaderMap::new();
    let mut set = |name: header::HeaderName, value: &str| {
        if let Ok(value) = HeaderValue::from_str(value) {
            headers.insert(name, value);
        }
    };
    set(header::CONTENT_TYPE, content_type);
    set(header::CONTENT_DISPOSITION, &disposition);
    set(header::CONTENT_SECURITY_POLICY, csp);
    set(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(header::CACHE_CONTROL, "no-store");
    set(header::REFERRER_POLICY, "no-referrer");
    set(
        header::HeaderName::from_static("cross-origin-resource-policy"),
        "same-origin",
    );
    headers
}

/// The disposition's filename parameters: a quote-stripped ASCII
/// `filename="…"` (non-ASCII and control characters become `_`), then the
/// exact name as RFC 8187 `filename*=UTF-8''<pct-encoded>`.
fn disposition_filename(filename: &str) -> String {
    let ascii: String = filename
        .chars()
        .filter(|ch| *ch != '"')
        .map(|ch| {
            if ch.is_ascii() && !ch.is_ascii_control() {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let mut encoded = String::with_capacity(filename.len());
    for byte in filename.bytes() {
        if byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    format!("filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

/// `GET /api/projects/{code}/tasks/{id}/assets/{aid}` — the bytes, streamed from the
/// mirror file after the row's sha256 verifies them. `ETag: <sha256>` with
/// `If-None-Match` → 304; the per-kind type, disposition and CSP from
/// [`asset_response_headers`]; `?download=1` forces `attachment`, `?remote=1`
/// lets an HTML or SVG document load `https:` styles, fonts and images.
/// NOT the envelope — a raw-byte channel (the `desc get` philosophy).
async fn asset_bytes(
    ProjectPath(project): ProjectPath,
    headers: HeaderMap,
    uri: Uri,
    axum::extract::Path((_, id, aid)): axum::extract::Path<(String, String, String)>,
) -> Response {
    serve_asset(project, &headers, &uri, id, AssetPick::Id(aid)).await
}

/// `GET /api/projects/{code}/tasks/{id}/assets/by-name/{file}` — [`asset_bytes`]
/// of the asset a reference `assets/<file>` means ([`crate::store::Store::asset_by_name`]:
/// a current name, else a former one). `file` is one percent-decoded
/// segment; what could not be an asset's name is 400.
async fn asset_bytes_by_name(
    ProjectPath(project): ProjectPath,
    headers: HeaderMap,
    uri: Uri,
    axum::extract::Path((_, id, file)): axum::extract::Path<(String, String, String)>,
) -> Response {
    if !crate::asset_log::is_safe_name(&file) || file.contains('\\') {
        return raw_error_response(
            StatusCode::BAD_REQUEST,
            ErrorKind::Invalid.code(),
            "not an asset's file name — one path segment, no `/`, `\\` or leading dot".to_string(),
            json!({}),
        );
    }
    serve_asset(project, &headers, &uri, id, AssetPick::Name(file)).await
}

/// How a byte route names its asset.
enum AssetPick {
    Id(String),
    Name(String),
}

/// The byte routes' one core.
async fn serve_asset(
    project: SharedProject,
    headers: &HeaderMap,
    uri: &Uri,
    id: String,
    pick: AssetPick,
) -> Response {
    let flags = parse_query(uri).and_then(|query| {
        let on = |value: Option<String>| value.as_deref() == Some("1");
        Ok((on(query.one("download")?), on(query.one("remote")?)))
    });
    let (download, remote) = match flags {
        Ok(flags) => flags,
        Err(err) => return error_response(err),
    };
    let loaded = run_core(project, move |resolved| {
        asset_core::list_with(resolved, &id)?; // ticket liveness + 404 shape
        let id = resolved.store.resolve_ticket_id(&id)?; // TCK-0128 alias
        let asset = match pick {
            AssetPick::Id(aid) => resolved.store.get_asset(&id, &aid)?,
            AssetPick::Name(file) => resolved.store.asset_by_name(&id, &file)?,
        };
        crate::mirror::ensure_unique_dir(resolved, &id)?; // TCK-0103: no silent pick
        let mirror = crate::mirror::locate_ticket(resolved, &id)?;
        let rel_dir = mirror.rel_dir.ok_or_else(|| {
            TicketError::new(
                ErrorKind::Conflict,
                format!(
                    "asset {} has no mirror directory — run `ticket sync`",
                    asset.id
                ),
            )
        })?;
        let rel_path = format!("{rel_dir}/{}/{}", asset_core::ASSET_DIR, asset.filename);
        let bytes = std::fs::read(resolved.root.join(&rel_path)).map_err(|err| {
            TicketError::new(
                ErrorKind::Conflict,
                format!(
                    "asset file {rel_path} is unreadable ({err}) — run `ticket sync` to \
                     reconcile"
                ),
            )
        })?;
        if crate::hashes::file_hash(&bytes) != asset.sha256 {
            return Err(TicketError::new(
                ErrorKind::Conflict,
                format!(
                    "asset file {rel_path} does not match its recorded sha256 — run \
                     `ticket sync` to reconcile before reading it"
                ),
            ));
        }
        Ok(FileBytes {
            bytes,
            kind: asset.kind,
            mime: asset.mime,
            filename: asset.filename,
            sha256: asset.sha256,
        })
    })
    .await;
    match loaded {
        Ok(asset) => bytes_response(headers, asset, download, remote),
        Err(err) => error_response(err),
    }
}

/// What a byte route serves: an asset's, or a project file's
/// ([`super::docs`]).
#[derive(Debug)]
pub(super) struct FileBytes {
    pub(super) bytes: Vec<u8>,
    pub(super) kind: AssetKind,
    pub(super) mime: String,
    pub(super) filename: String,
    /// Of `bytes`: the ETag.
    pub(super) sha256: String,
}

/// The one answer of the byte routes: [`asset_response_headers`] and the
/// ETag, or a 304.
pub(super) fn bytes_response(
    headers: &HeaderMap,
    file: FileBytes,
    download: bool,
    remote: bool,
) -> Response {
    // ETag revalidation BEFORE the body: a match is a header-only 304.
    let etag = format!("\"{}\"", file.sha256);
    if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|candidate| candidate.split(',').any(|tag| tag.trim() == etag))
    {
        return (
            StatusCode::NOT_MODIFIED,
            [
                (header::ETAG, etag.as_str()),
                (header::CACHE_CONTROL, "no-store"),
            ],
        )
            .into_response();
    }
    let mut response_headers =
        asset_response_headers(file.kind, &file.mime, &file.filename, download, remote);
    if let Ok(value) = HeaderValue::from_str(&etag) {
        response_headers.insert(header::ETAG, value);
    }
    (StatusCode::OK, response_headers, file.bytes).into_response()
}

/// `PUT /api/projects/{code}/tasks/{id}/assets/{aid}` — the CLI `asset replace` core: the
/// body IS the new bytes. With `If-Match: "<sha256>"` a write over other
/// bytes than those is refused: 412 with `current_sha256` in the details,
/// nothing written.
async fn asset_replace(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, aid)): axum::extract::Path<(String, String, String)>,
    request: Request,
) -> Response {
    let expected = if_match(request.headers());
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let replaced = run_core(project, move |resolved| {
        asset_core::replace_with(resolved, &id, &aid, bytes.as_slice(), expected.as_deref())
    })
    .await;
    match replaced {
        Ok(out) => output_response(&out),
        Err(err) if err.details.get("current_sha256").is_some() => raw_error_response(
            StatusCode::PRECONDITION_FAILED,
            err.kind.code(),
            err.message,
            err.details,
        ),
        Err(err) => error_response(err),
    }
}

/// The sha256s `If-Match` allows; `None` when it allows any bytes (absent,
/// or `*`). A tag no asset can have — weak, unquoted, not a sha256 — is left
/// out, so a header of only those matches nothing.
fn if_match(headers: &HeaderMap) -> Option<Vec<String>> {
    let tags: Vec<&str> = headers
        .get_all(header::IF_MATCH)
        .iter()
        .flat_map(|value| value.to_str().unwrap_or_default().split(','))
        .map(str::trim)
        .collect();
    if tags.is_empty() || tags.contains(&"*") {
        return None;
    }
    let sha256s = tags
        .iter()
        .filter_map(|tag| tag.strip_prefix('"')?.strip_suffix('"'))
        .filter(|sha| sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
        .collect();
    Some(sha256s)
}

/// `GET /api/projects/{code}/tasks/{id}/assets/{aid}/versions` — the CLI `asset versions`
/// core (metadata only: the old bytes are in git history).
async fn asset_versions(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, aid)): axum::extract::Path<(String, String, String)>,
) -> Response {
    respond_with(project, move |resolved| {
        asset_core::versions_with(resolved, &id, &aid)
    })
    .await
}

/// A PATCH field that is there, `null` included (an absent one is the
/// `default` `None`).
fn present<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// `PATCH /api/projects/{code}/tasks/{id}/assets/{aid}` — strict JSON
/// `{caption?, filename?}` through the CLI `asset update` core: a `null`
/// caption clears it, an absent field stays as it is (`{}` changes nothing).
async fn asset_update(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, aid)): axum::extract::Path<(String, String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct AssetPatch {
        #[serde(default, deserialize_with = "present")]
        caption: Option<Option<String>>,
        #[serde(default, deserialize_with = "present")]
        filename: Option<String>,
    }
    let patch: AssetPatch = match strict_json(&bytes, "the asset patch") {
        Ok(patch) => patch,
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        asset_core::update_with(
            resolved,
            &id,
            &aid,
            patch.caption.as_ref().map(Option::as_deref),
            patch.filename.as_deref(),
        )
    })
    .await
}

/// `DELETE /api/projects/{code}/tasks/{id}/assets/{aid}` — the CLI `asset remove` core
/// (soft delete + mirror-file removal, byte-identical errors).
async fn asset_delete(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, id, aid)): axum::extract::Path<(String, String, String)>,
) -> Response {
    respond_with(project, move |resolved| {
        asset_core::remove_with(resolved, &id, &aid)
    })
    .await
}

/// `GET /api/projects/{code}/templates` — the `template list` rows, what
/// each one holds included (TCK-e97g).
async fn templates_list(ProjectPath(project): ProjectPath) -> Response {
    respond_with(project, |resolved| templates::list_with(resolved)).await
}

/// `GET /api/projects/{code}/themes` — the registry table rows for the manager (TCK-0028):
/// the `theme list` rows plus `usage` (non-deleted referrer count); the
/// CLI-pinned `tickets` (live + tombstoned, the delete-guard number)
/// stays alongside it.
async fn themes_list(ProjectPath(project): ProjectPath) -> Response {
    respond_with(project, |resolved| theme::list_usage_with(resolved)).await
}

/// `POST /api/projects/{code}/themes {name,slug?,description?,color?}` — the `theme add`
/// surface (empty strings mean "not set", like the flags).
async fn theme_add(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let body = match strict_json::<ThemeAddBody>(&bytes, "the theme body") {
        Ok(body) => body,
        Err(err) => return error_response(err),
    };
    let input = NewTheme {
        name: body.name,
        slug: body.slug,
        description: optional_text(body.description),
        color: optional_text(body.color),
    };
    respond_with(project, move |resolved| theme::add_with(resolved, input)).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeAddBody {
    name: String,
    slug: Option<String>,
    description: Option<String>,
    color: Option<String>,
}

/// `PATCH /api/projects/{code}/themes/{slug} {name?,description?,color?}` — `theme
/// rename`'s clearable fields: JSON `null` or `""` clears, a string
/// sets, an absent key keeps (the CLI's `--description ""` rule).
async fn theme_rename(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, slug)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let body = match strict_json::<ThemePatchBody>(&bytes, "the theme patch body") {
        Ok(body) => body,
        Err(err) => return error_response(err),
    };
    let name = match body.name {
        None => None,
        Some(name) if name.trim().is_empty() => {
            return error_response(TicketError::new(
                ErrorKind::Invalid,
                "name cannot be empty — a theme always carries a display name",
            ))
        }
        Some(name) => Some(name),
    };
    let patch = ThemePatch {
        name,
        description: clearable_text(body.description),
        color: clearable_text(body.color),
    };
    respond_with(project, move |resolved| {
        theme::rename_with(resolved, &slug, patch)
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemePatchBody {
    name: Option<String>,
    description: Option<Value>,
    color: Option<Value>,
}

/// `DELETE /api/projects/{code}/themes/{slug}` — the delete guard (referrer count) lives
/// in the store core, shared.
async fn theme_delete(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, slug)): axum::extract::Path<(String, String)>,
) -> Response {
    respond_with(project, move |resolved| theme::delete_with(resolved, &slug)).await
}

/// Flag normalization shared with `theme add`'s CLI wrapper: an empty
/// string means "not set".
fn optional_text(value: Option<String>) -> Option<String> {
    match value.as_deref() {
        None | Some("") => None,
        Some(text) => Some(text.to_string()),
    }
}

/// The rename rule: `null`/`""` clears (`Some(None)`), a string sets.
fn clearable_text(value: Option<Value>) -> Option<Option<String>> {
    match value {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(text)) if text.is_empty() => Some(None),
        Some(Value::String(text)) => Some(Some(text)),
        Some(other) => Some(Some(other.to_string())),
    }
}

// --- search -------------------------------------------------------------------------

/// `GET /api/projects/{code}/search?q=&scope=&limit=` — the search core (translation,
/// grouping, term cap) with an explicit limit (0 = unlimited; default
/// the CLI's fixed 10). Term-cap and scope errors are the shared ones.
async fn search(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let parsed = match parse_query(request.uri()) {
        Ok(query) => query,
        Err(err) => return error_response(err),
    };
    if let Err(err) = parsed.known(&["q", "scope", "limit"]) {
        return error_response(err);
    }
    let query = match parsed.one("q") {
        Ok(Some(query)) => query,
        Ok(None) => {
            return error_response(TicketError::new(
                ErrorKind::Invalid,
                "missing required query parameter: q (the FTS5 expression)",
            ))
        }
        Err(err) => return error_response(err),
    };
    let scope = match parsed.one("scope") {
        Ok(Some(raw)) => match SearchScope::parse(&raw) {
            Ok(scope) => scope,
            Err(err) => return error_response(err),
        },
        Ok(None) => SearchScope::All,
        Err(err) => return error_response(err),
    };
    let limit = match parsed
        .one("limit")
        .and_then(|value| value.map(|raw| query_uint(&raw, "limit")).transpose())
    {
        Ok(limit) => limit.unwrap_or(SEARCH_DEFAULT_LIMIT),
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        crate::search::search_with_limited(resolved, &query, scope, limit)
    })
    .await
}

// --- streams (TCK-0138) ----------------------------------------------------------------

/// `GET /api/projects/{code}/streams` — `ticket stream --json`'s data: every stream with its
/// computed state, the waves, the todo tickets in no stream; each ticket with
/// `ready` (TCK-p3gf).
async fn streams_get(ProjectPath(project): ProjectPath) -> Response {
    respond_with(project, |resolved| {
        let mut out = crate::streams::stream_show_with(resolved)?;
        readiness::annotate_streams(resolved, &mut out.data)?;
        Ok(out)
    })
    .await
}

/// `PUT /api/projects/{code}/streams` — `ticket stream set`: the body IS the text (the
/// markdown `stream set` reads on stdin). Warnings ride `data.warnings`
/// (status-neutral, as on the CLI).
async fn streams_put(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(err) => {
            return error_response(TicketError::new(
                ErrorKind::Invalid,
                format!("the streams body is not valid UTF-8: {err}"),
            ))
        }
    };
    respond_with(project, move |resolved| {
        crate::streams::stream_set_with(resolved, &text)
    })
    .await
}

/// `DELETE /api/projects/{code}/streams` — `ticket stream clear`. Empty body.
async fn streams_delete(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    if let Err(err) = require_empty_body(&bytes) {
        return error_response(err);
    }
    respond_with(project, |resolved| {
        crate::streams::stream_clear_with(resolved)
    })
    .await
}

/// `POST /api/projects/{code}/streams/{name}/claim` — `ticket stream claim <name>` as
/// the server's actor; a claimed stream is 409 `ok:false` `conflict`.
async fn stream_claim(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, name)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    if let Err(err) = require_empty_body(&bytes) {
        return error_response(err);
    }
    respond_with(project, move |resolved| {
        crate::streams::stream_claim_with(resolved, &name)
    })
    .await
}

/// `POST /api/projects/{code}/streams/{name}/release` — `ticket stream release <name>`.
async fn stream_release(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, name)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    if let Err(err) = require_empty_body(&bytes) {
        return error_response(err);
    }
    respond_with(project, move |resolved| {
        crate::streams::stream_release_with(resolved, &name)
    })
    .await
}

/// `GET /api/projects/{code}/streams/{name}/next?brief=` — `ticket next --stream
/// <name> [--brief]` (read-only: claiming is a write, so the API has no
/// `claim` here — `POST /api/projects/{code}/tasks/{id}/claim` the answer's id).
async fn stream_next(
    ProjectPath(project): ProjectPath,
    axum::extract::Path((_, name)): axum::extract::Path<(String, String)>,
    request: Request,
) -> Response {
    let parsed = match parse_query(request.uri()) {
        Ok(query) => query,
        Err(err) => return error_response(err),
    };
    if let Err(err) = parsed.known(&["brief"]) {
        return error_response(err);
    }
    let brief = match parsed
        .one("brief")
        .and_then(|value| value.map(|raw| query_bool(&raw, "brief")).transpose())
    {
        Ok(brief) => brief.unwrap_or(false),
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| {
        crate::streams::next_stream_with(resolved, &name, brief, false, None)
    })
    .await
}

// --- sync ---------------------------------------------------------------------------

/// `GET /api/projects/{code}/sync?all=` — the READ-ONLY audit ([`sync::audit_with`]):
/// classification, conflict records with the byte-pinned resolve
/// commands, counts — a GET never imports, adopts, repairs, reindexes or
/// resolves. Remaining conflicts/missing/extra surface as 409 (`ok:true`
/// data envelope).
async fn sync_audit(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let parsed = match parse_query(request.uri()) {
        Ok(query) => query,
        Err(err) => return error_response(err),
    };
    if let Err(err) = parsed.known(&["all"]) {
        return error_response(err);
    }
    let all = match parsed
        .one("all")
        .and_then(|value| value.map(|raw| query_bool(&raw, "all")).transpose())
    {
        Ok(all) => all.unwrap_or(false),
        Err(err) => return error_response(err),
    };
    respond_with(project, move |resolved| sync::audit_with(resolved, all)).await
}

/// `POST /api/projects/{code}/sync` — the mutating half (LOGGED shape):
/// `{keep_file?: <spec>|[<specs>], keep_db?: <spec>|[<specs>], repair?,
/// reindex?, all?}`; an empty body is the plain auto-import/adopt pass.
/// Spec forms are TCK-0018's (exact path, `<ID>:<file>`, `<ID>:*`).
/// Runs execute as sequential `ticket sync` invocations, pairing
/// keep_file/keep_db index-wise (each run applies at most one of each —
/// the CLI's one-flag-per-run semantics, including the same-path
/// overlap refusal); the LAST report answers. Resolution-path errors
/// (unknown spec → NotFound, both-flags-same-path → Invalid) keep the
/// CLI messages.
async fn sync_run(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let bytes = match read_body(request).await {
        Ok(bytes) => bytes,
        Err(err) => return error_response(err),
    };
    let body = if bytes.iter().all(|byte| byte.is_ascii_whitespace()) {
        SyncBody::default()
    } else {
        match strict_json::<SyncBody>(&bytes, "the sync body") {
            Ok(body) => body,
            Err(err) => return error_response(err),
        }
    };
    let keep_file = body.keep_file.map(Specs::into_vec).unwrap_or_default();
    let keep_db = body.keep_db.map(Specs::into_vec).unwrap_or_default();
    let (repair, reindex, all) = (
        body.repair.unwrap_or(false),
        body.reindex.unwrap_or(false),
        body.all.unwrap_or(false),
    );
    respond_with(project, move |resolved| {
        let mut runs: Vec<(Option<String>, Option<String>)> = Vec::new();
        for index in 0..keep_file.len().max(keep_db.len()) {
            runs.push((keep_file.get(index).cloned(), keep_db.get(index).cloned()));
        }
        let run = |keep_file: Option<String>, keep_db: Option<String>| {
            sync::sync_full(
                resolved,
                keep_file.as_deref(),
                keep_db.as_deref(),
                all,
                repair,
                reindex,
                /* interactive: never — the API has no TTY picker */
                false,
            )
        };
        // At least one run is always made: no keep flags is one plain sync.
        let mut runs = runs.into_iter();
        let (keep_file, keep_db) = runs.next().unwrap_or((None, None));
        let mut last = run(keep_file, keep_db)?;
        for (keep_file, keep_db) in runs {
            last = run(keep_file, keep_db)?;
        }
        Ok(last)
    })
    .await
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct SyncBody {
    keep_file: Option<Specs>,
    keep_db: Option<Specs>,
    repair: Option<bool>,
    reindex: Option<bool>,
    all: Option<bool>,
}

/// One spec or a list of them (both spellings accepted).
#[derive(Deserialize)]
#[serde(untagged)]
enum Specs {
    One(String),
    Many(Vec<String>),
}

impl Specs {
    fn into_vec(self) -> Vec<String> {
        match self {
            Specs::One(spec) => vec![spec],
            Specs::Many(specs) => specs,
        }
    }
}

// --- routing misses -----------------------------------------------------------------

/// Where the project-scoped routes live — the hint a routing miss
/// outside that prefix carries (old unprefixed paths like `/api/tasks`).
const PROJECT_ROUTES_HINT: &str = "project routes live under /api/projects/{CODE}/";

/// Unknown `/api` path → envelope 404 (SPA never sees raw axum errors).
/// A miss outside `/api/projects/` adds [`PROJECT_ROUTES_HINT`]: an old
/// unprefixed project route is never answered from any project.
/// Honors `$TICKET_SERVE_SLOW_MS` like the TCK-0019 stub did (the drain
/// test hook survives on whatever route is asked for).
async fn route_not_found(
    State(state): State<AppState>,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    request: Request,
) -> Response {
    if let Some(delay) = state.stub_delay {
        tokio::time::sleep(delay).await;
    }
    let method = request.method().clone();
    let path = uri.path().to_string();
    let message = if path.starts_with(&format!("{API_MOUNT}/projects/")) {
        format!("no such API route: {method} {path}")
    } else {
        format!("no such API route: {method} {path} — {PROJECT_ROUTES_HINT}")
    };
    raw_error_response(
        StatusCode::NOT_FOUND,
        "not-found",
        message,
        json!({ "method": method.as_str(), "path": path }),
    )
}

/// Known `/api` path, unsupported method → envelope 405 (axum's
/// `method_not_allowed_fallback`; the allowed-method set is not exposed
/// to the handler, so no `Allow` header — logged).
async fn method_not_allowed(
    State(state): State<AppState>,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    request: Request,
) -> Response {
    if let Some(delay) = state.stub_delay {
        tokio::time::sleep(delay).await;
    }
    let method = request.method().clone();
    let path = uri.path().to_string();
    raw_error_response(
        StatusCode::METHOD_NOT_ALLOWED,
        "method-not-allowed",
        format!("method not allowed: {method} {path}"),
        json!({ "method": method.as_str(), "path": path }),
    )
}

/// Read `$TICKET_SERVE_SLOW_MS` (the stub delay hook — see
/// [`route_not_found`]). `None` when unset or not a number.
pub(super) fn stub_delay_from_env() -> Option<std::time::Duration> {
    let raw = std::env::var("TICKET_SERVE_SLOW_MS").ok()?;
    let ms: u64 = raw.trim().parse().ok()?;
    Some(std::time::Duration::from_millis(ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn q_matches_titles_and_partial_ticket_numbers() {
        let hit = |needle: &str| {
            row_matches_text("TCK-k3v9", Some("TCK-0091"), "Question editing", needle)
        };
        assert!(hit("question edit")); // title substring
        assert!(hit("k3v") && hit("#k3v9") && hit("3v9")); // inside the hash suffix
        assert!(hit("91") && hit("0091") && hit("#0091") && hit("009")); // the was number
        assert!(hit("tck-k3") && hit("tck-009") && hit("tck-0091") && hit("tck-")); // prefixes
        assert!(!hit("tck")); // a bare prefix would match every row
        assert!(!hit("92") && !hit("tck-1") && !hit("abc-0091") && !hit("#") && !hit("zz"));
        assert!(!row_matches_text("TCK-0010", None, "x", "0091"));
        assert!(!row_matches_text("TCK-m2x7", None, "x", "0091")); // no was, no digits hit
    }

    /// TCK-5cra: a failed request's deferred `mirror_meta` queue does not
    /// outlive the request on the shared handle (it would land with the
    /// next request's commit, or mask a git move in the overlay).
    #[test]
    fn request_scope_drops_the_deferred_meta_queue() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut resolved = ResolvedProject {
            shortcode: "TCK".into(),
            root: dir.path().to_path_buf(),
            task_dir: dir.path().join("docs/tasks"),
            store: crate::store::Store::open(dir.path()).expect("store"),
            via_worktree: None,
            actor: crate::actor::ActorSource::Fixed(None),
        };
        // A stale queue left by anything before this request is dropped.
        resolved
            .store
            .mirror_meta_defer(&[("git.checked", Some("stale"))]);
        let err = request_scope(&mut resolved, |resolved| -> Result<(), TicketError> {
            assert_eq!(resolved.store.mirror_meta_get("git.checked").unwrap(), None);
            resolved
                .store
                .mirror_meta_defer(&[("git.checked", Some("h2"))]);
            Err(TicketError::new(ErrorKind::Conflict, "refused"))
        })
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Conflict);
        assert_eq!(resolved.store.mirror_meta_get("git.checked").unwrap(), None);
        // The next request's commit carries nothing of it.
        request_scope(&mut resolved, |resolved| {
            resolved.store.mirror_meta_flush()?;
            Ok(())
        })
        .unwrap();
        assert!(resolved.store.mirror_meta_all().unwrap().is_empty());
    }

    #[test]
    fn stub_delay_env_parsing() {
        // Pure parsing half; the env itself is injected by the integration
        // tests (child-process env, parallel-safe).
        assert_eq!(stub_delay_from_env(), None); // unset in the unit-test env
    }

    #[test]
    fn percent_decoding_and_query_parsing() {
        let uri: Uri = "/search?q=hello%20world+again&scope=desc"
            .parse()
            .expect("uri");
        let query = parse_query(&uri).expect("query");
        assert_eq!(query.one("q").expect("q"), Some("hello world again".into()));
        assert_eq!(query.one("scope").expect("scope"), Some("desc".into()));
        // Repeated single-value key refused; repeatable key collects.
        let uri: Uri = "/tasks?status=todo&status=open".parse().expect("uri");
        let query = parse_query(&uri).expect("query");
        assert_eq!(query.many("status").len(), 2);
        let uri: Uri = "/tasks?limit=1&limit=2".parse().expect("uri");
        let query = parse_query(&uri).expect("query");
        assert!(query.one("limit").is_err());
        // Unknown keys are rejected by the known() check.
        let uri: Uri = "/search?q=x&bogus=1".parse().expect("uri");
        let query = parse_query(&uri).expect("query");
        assert!(query.known(&["q", "scope", "limit"]).is_err());
        // Malformed escape.
        let uri: Uri = "/search?q=%zz".parse().expect("uri");
        assert!(parse_query(&uri).is_err());
    }

    #[test]
    fn question_jsonl_object_and_array() {
        let object = question_jsonl(br#"{"question":"ship?","suggestions":[{"text":"yes"}]}"#)
            .expect("object");
        assert_eq!(
            object,
            r#"{"question":"ship?","suggestions":[{"text":"yes"}]}"#
        );
        let array = question_jsonl(br#"[{"question":"a"},{"question":"b"}]"#).expect("array");
        assert_eq!(array.lines().count(), 2);
        assert!(question_jsonl(br#""nope""#).is_err());
    }

    #[test]
    fn new_ticket_body_validation_uses_the_shared_patch_messages() {
        // Unknown field → the CLI's own parse_patch message.
        let err = parse_new_ticket(r#"{"title":"t","bogus":1}"#).expect_err("unknown field");
        assert!(
            err.message.contains("unknown field(s): bogus"),
            "{}",
            err.message
        );
        // Bad status → the shared invalid-status wording.
        let err = parse_new_ticket(r#"{"title":"t","status":"nope"}"#).expect_err("bad status");
        assert!(err.message.contains("invalid status"), "{}", err.message);
        // Title required.
        let err = parse_new_ticket(r#"{"status":"todo"}"#).expect_err("no title");
        assert!(err.message.contains("title is required"));
        // Negative release refused before the u32 cast.
        let err = parse_new_ticket(r#"{"title":"t","release":-1}"#).expect_err("bad release");
        assert!(err
            .message
            .contains("release must be a non-negative integer"));
    }

    #[test]
    fn theme_clearable_text_rules() {
        assert_eq!(clearable_text(None), None);
        assert_eq!(clearable_text(Some(Value::Null)), Some(None));
        assert_eq!(clearable_text(Some(json!(""))), Some(None));
        assert_eq!(clearable_text(Some(json!("New"))), Some(Some("New".into())));
    }
}
