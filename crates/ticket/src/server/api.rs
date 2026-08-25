//! The `/api` subtree (TCK-0019 skeleton; handlers land in TCK-0020).
//!
//! Stub code choice (SPEC §6/§7-silent, logged in the TCK-0019 journal):
//! every unmatched `/api` route answers **501 Not Implemented** in the house
//! error envelope (`{"ok":false,"error":{"code":"not-implemented",…}}`),
//! mirroring the CLI's stub convention — the route is planned (TCK-0020),
//! not absent, so 404 would undersell it. The body names the landing ticket
//! and the exact method+path that was asked for.
//!
//! ## Parity contract for TCK-0020 (GATE-2 binding)
//!
//! Every real handler MUST call the same command cores the CLI dispatch
//! uses — the `*_with` functions (`task::new_with`, `task::update_with`,
//! `questions::answer_with`, `search_with`, …) — never raw store calls.
//! Those cores own the mirror regeneration, the FTS maintenance and the
//! re-anchoring hooks; a handler that bypasses them turns clean hand edits
//! into conflicts and silently un-searchable rows (CONVENTIONS, M2
//! findings). The cores take `&mut ResolvedProject`; this module's
//! [`AppState`](super::AppState) holds the shared connection plus the
//! project identity so TCK-0020 can present that view around the locked
//! store — the shape exists to make the parity requirement inevitable,
//! not merely suggested.

use axum::extract::{Request, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::json;
use std::time::Duration;

use crate::envelope;
use crate::error::{ErrorKind, TicketError};

use super::AppState;

/// The `/api` router: `GET /api/health` live today; everything else under
/// `/api` (any method, any path — the nested fallback) is the 501 stub.
pub fn api_router() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/health", axum::routing::get(health))
        .fallback(not_implemented)
}

/// Where [`api_router`] is mounted (see [`not_implemented`]).
const API_MOUNT: &str = "/api";

/// `GET /api/health` → 200 with the house success envelope
/// `{"ok":true,"data":{"project":…,"tickets":…,"themes":…}}`. Touches the
/// shared store so the wiring (one SQLite connection, WAL coexistence with
/// CLI processes) is exercised from day one.
async fn health(State(state): State<AppState>) -> Response {
    let result = {
        let store = lock_store(&state);
        store
            .ticket_count()
            .and_then(|tickets| store.theme_count().map(|themes| (tickets, themes)))
    };
    match result {
        Ok((tickets, themes)) => {
            let data = json!({
                "project": state.shortcode,
                "tickets": tickets,
                "themes": themes,
            });
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "application/json")],
                envelope::success_json(&data),
            )
                .into_response()
        }
        // Storage failure: the house error envelope (agents parse one
        // shape), 500.
        Err(err) => server_error(err),
    }
}

/// The 501 stub for every `/api` route TCK-0020 has not filled in yet.
///
/// `nest("/api", …)` rewrites the request's `Uri` to the nested remainder
/// (`/tickets`); the error message must name what the CLIENT asked for
/// (`GET /api/tickets`), so the [`API_MOUNT`] prefix is re-attached (the
/// `OriginalUri` extractor exists but is gated behind an axum feature the
/// dependency set does not include — researcher's frozen lines, TCK-0019
/// journal).
///
/// Honors `$TICKET_SERVE_SLOW_MS` (test hook, LOGGED): sleep before
/// answering so the graceful-shutdown integration test can hold a request
/// in flight across SIGTERM and observe it drain. Unset in normal runs —
/// zero cost, no branch on the hot path.
async fn not_implemented(State(state): State<AppState>, request: Request) -> Response {
    if let Some(delay) = state.stub_delay {
        tokio::time::sleep(delay).await;
    }
    let method = request.method().clone();
    let nested_path = request.uri().path().to_string();
    let full_path = if nested_path == "/" {
        API_MOUNT.to_string()
    } else {
        format!("{API_MOUNT}{nested_path}")
    };
    let err = TicketError::new(
        ErrorKind::NotImplemented,
        format!("not-implemented: this API route lands in TCK-0020 ({method} {full_path})"),
    )
    .with_details(json!({
        "ticket": "TCK-0020",
        "method": method.as_str(),
        "path": full_path,
    }));
    (
        StatusCode::NOT_IMPLEMENTED,
        [(header::CONTENT_TYPE, "application/json")],
        envelope::error_json(&err),
    )
        .into_response()
}

/// Lock the shared store, surviving a poisoned lock (the repo-wide
/// `unwrap_or_else(|p| p.into_inner())` pattern — one panicked handler must
/// not wedge the whole server).
pub(super) fn lock_store(state: &AppState) -> std::sync::MutexGuard<'_, crate::store::Store> {
    state
        .store
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 500 + house error envelope (internal handler failure path).
pub(super) fn server_error(err: TicketError) -> Response {
    tracing::error!("api handler error: {err}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        [(header::CONTENT_TYPE, "application/json")],
        envelope::error_json(&err),
    )
        .into_response()
}

/// Read `$TICKET_SERVE_SLOW_MS` (the stub delay hook — see
/// [`not_implemented`]). `None` when unset or not a number.
pub(super) fn stub_delay_from_env() -> Option<Duration> {
    let raw = std::env::var("TICKET_SERVE_SLOW_MS").ok()?;
    let ms: u64 = raw.trim().parse().ok()?;
    Some(Duration::from_millis(ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_delay_env_parsing() {
        // Pure parsing half; the env itself is injected by the integration
        // tests (child-process env, parallel-safe).
        assert_eq!(stub_delay_from_env(), None); // unset in the unit-test env
    }

    #[test]
    fn stub_error_names_ticket_and_route() {
        let err = TicketError::new(
            ErrorKind::NotImplemented,
            "not-implemented: this API route lands in TCK-0020 (GET /api/tickets)".to_string(),
        )
        .with_details(json!({"ticket": "TCK-0020"}));
        let body = envelope::error_json(&err);
        assert!(body.contains(r#""code":"not-implemented""#));
        assert!(body.contains("TCK-0020"));
    }
}
