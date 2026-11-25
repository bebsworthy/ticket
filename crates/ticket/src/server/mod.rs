//! `ticket serve` — the axum server hosting the JSON API and the embedded
//! SPA (SPEC §7, TCK-0019; M3). Binds **127.0.0.1 only** (loopback, no
//! auth in v1), serves `spa/dist` assets with SPA history fallback, and
//! shares one SQLite connection with the same write semantics the CLI
//! uses. The JSON API is [`api`]: global `/api/health` and `/api/projects`,
//! everything else under `/api/projects/{CODE}/` (TCK-nmah); the SSE
//! change feed is [`events`] (`/api/projects/{CODE}/events`). Loopback is
//! the boundary, so every request first passes [`guard`]'s `Host` and
//! `Origin` checks (TCK-s46e).
//!
//! Process shape (spec):
//!
//! ```text
//! Router::new().nest("/api", api_router()).fallback(static_handler)
//!              .with_state(AppState { store: Arc<Mutex<Store>>, … })
//!              .layer(guard).layer(unread)
//! ```
//!
//! Started outside any project it still runs (TCK-ej25): nothing is
//! `served`, every registered project is reachable, `/` is the picker.
//!
//! Lifecycle: startup log (`ticket serve · TCK · http://127.0.0.1:7878`,
//! or `… · all · …` without a boot project, + a registry summary line) on
//! **stderr** — stdout stays clean for the `--json` envelope; browser open
//! via a plain `Command` (`open` /
//! `xdg-open`, `$TICKET_BROWSER` override), suppressed by `--no-open` or
//! an absent session, and a failure is a warning, never fatal; graceful
//! shutdown on ctrl_c/SIGTERM with a hard 2 s deadline, then clean exit 0.
//!
//! `--port 0` binds an OS-assigned ephemeral port; the startup log always
//! prints the *actual* bound address (parallel-safe tests + friendly).

mod allowed_hosts;
mod api;
pub use api::{
    asset_response_headers, ASSET_CSP_DOCUMENT, ASSET_CSP_DOCUMENT_REMOTE, ASSET_CSP_INERT,
    ASSET_CSP_PDF,
};
mod assets;
mod docs;
/// The SSE change feed (TCK-0021). `pub(crate)` so the command cores
/// (`task`, `comments`, `questions`, `theme`, `sync`) can call the
/// post-commit [`events::emit`] hook — the server-side no-op-that-wakes
/// the same cores the CLI runs headless.
pub(crate) mod events;
mod feed;
mod guard;
mod inbox;
mod lookup;
mod readiness;
mod similarity;
mod unread;

use std::collections::HashMap;
use std::future::{Future, IntoFuture};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::{header, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::cli::CliContext;
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::project::registry::Registry;
use crate::project::resolution::{self, Location, ResolvedProject};

use allowed_hosts::AllowedHosts;

pub use assets::{cache_control_for, Asset, Assets};

/// Hard deadline for graceful shutdown after ctrl_c/SIGTERM (spec
/// "Lifecycle"): in-flight requests drain, but the process must not hang.
const SHUTDOWN_DEADLINE: Duration = Duration::from_secs(2);

/// Shared server state (spec: `AppState { store: Arc<Mutex<Store>>, … }`).
///
/// ## CLI/server parity contract (GATE-2, binding since TCK-0019)
///
/// Each project is served through exactly ONE SQLite connection (SPEC
/// §7/§10) — WAL plus the busy timeout lets CLI processes coexist with
/// it. TCK-0020 lands the bridge as **the handle itself**: every project
/// lives here as a shared [`ResolvedProject`] (`Arc<Mutex<…>>`), the very
/// type the command cores (`task::new_with`, `questions::answer_with`,
/// `sync::sync_full`, …) consume. API handlers lock it and call THOSE
/// cores, so mirror regeneration, FTS maintenance, re-anchoring and the
/// import-first drift guard are identical by construction — the same
/// functions the CLI dispatch runs, not a parallel implementation (raw
/// store calls bypass those hooks and drift; CONVENTIONS, M2 findings).
///
/// ## Multi-project (SPEC §7 "Routes and project selection", TCK-nmah)
///
/// Every project-scoped route names its project in the path,
/// `/api/projects/{CODE}/…` ([`api`]'s `ProjectPath` extractor →
/// [`AppState::project`]). The boot project (CWD-resolved), when there is
/// one, is inserted into the cache at startup — what makes an unregistered
/// project servable — but is **not a default**: no route answers from it
/// unless the URL names it. Other registry projects open on demand through
/// the normal resolution rules (`resolution::resolve_code` — registry
/// entry must be backed by a matching config) and are cached per
/// shortcode. Cross-project writes are allowed (single human, local).
/// Opening a project reads the registry the way every reader does
/// (lock-free; only registry writers flock).
#[derive(Debug, Clone)]
pub struct AppState {
    /// Per-shortcode cache of open projects, each with its one connection.
    projects: Arc<Mutex<HashMap<String, OpenProject>>>,
    /// The boot project (CWD-resolved); `None` when serve started outside
    /// any project (TCK-ej25). Never a default selection: it only names
    /// itself (`GET /api/health` `served`) and joins the cross-project
    /// routes when it is not registered.
    boot: Option<Boot>,
    /// SPA asset source (embedded folder or `$TICKET_SPA_DIR`).
    pub assets: Assets,
    /// `$TICKET_SERVE_SLOW_MS` graceful-drain test hook (see
    /// [`api`]); `None` in normal runs.
    pub(crate) stub_delay: Option<Duration>,
    /// The SSE shutdown signal (TCK-0021): `true` once ctrl_c/SIGTERM
    /// arrives, so `/api/events` event streams end cleanly and the graceful
    /// drain never waits out its deadline on a live connection.
    shutdown: tokio::sync::watch::Receiver<bool>,
    /// The cross-project inbox's readers (TCK-st5d).
    inbox: inbox::Readers,
    /// The cross-project change feed (TCK-st5d).
    feed: feed::GlobalFeed,
    /// Similarity search and the index behind it (TCK-1qaa).
    similarity: similarity::Engine,
    /// The host names [`guard`] accepts beside the loopback ones.
    allowed_hosts: AllowedHosts,
}

/// One cached project.
#[derive(Debug)]
struct OpenProject {
    handle: Arc<Mutex<ResolvedProject>>,
    /// Where the project was when the handle opened. Requests naming it
    /// keep going there, whatever the registry or the path later say.
    location: Location,
}

impl OpenProject {
    fn new(project: ResolvedProject) -> OpenProject {
        OpenProject {
            location: Location::of(&project.root),
            handle: Arc::new(Mutex::new(project)),
        }
    }
}

/// The boot project's identity.
#[derive(Debug, Clone)]
pub(crate) struct Boot {
    pub(crate) shortcode: String,
    pub(crate) root: PathBuf,
}

impl AppState {
    /// Build the state around the boot-resolved primary project, if any.
    fn new(
        primary: Option<ResolvedProject>,
        assets: Assets,
        stub_delay: Option<Duration>,
        shutdown: tokio::sync::watch::Receiver<bool>,
        similarity: similarity::Engine,
        allowed_hosts: AllowedHosts,
    ) -> Self {
        let boot = primary.as_ref().map(|project| Boot {
            shortcode: project.shortcode.clone(),
            root: project.root.clone(),
        });
        let cache: HashMap<_, _> = primary
            .into_iter()
            .map(|project| (project.shortcode.clone(), OpenProject::new(project)))
            .collect();
        Self {
            projects: Arc::new(Mutex::new(cache)),
            boot,
            assets,
            stub_delay,
            shutdown,
            inbox: inbox::Readers::default(),
            feed: feed::GlobalFeed::default(),
            similarity,
            allowed_hosts,
        }
    }

    /// A clone of the SSE shutdown signal (see [`events`]).
    pub(crate) fn shutdown_signal(&self) -> tokio::sync::watch::Receiver<bool> {
        self.shutdown.clone()
    }

    /// The boot project's shortcode (`GET /api/health` `served`), if any.
    pub(crate) fn served(&self) -> Option<&str> {
        self.boot.as_ref().map(|boot| boot.shortcode.as_str())
    }

    /// The boot project, if any.
    pub(crate) fn boot(&self) -> Option<&Boot> {
        self.boot.as_ref()
    }

    /// Where the cached handle of `code` was opened, if it is cached.
    fn opened_at(&self, code: &str) -> Option<Location> {
        self.projects
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(code)
            .map(|open| open.location.clone())
    }

    /// The project a request names: `code` from the
    /// `/api/projects/{code}/…` path. Required — there is no fallback.
    /// Matched case-insensitively (shortcodes are upper case, SPEC §4.1).
    /// Unknown codes surface resolution's own NotFound (the shared message
    /// naming the code and listing registered projects). The store handle
    /// is cached per shortcode after the first open; a poisoned lock
    /// recovers the same way every shared lock in this codebase does.
    pub(crate) fn project(&self, code: &str) -> Result<Arc<Mutex<ResolvedProject>>, TicketError> {
        let canonical = code.to_ascii_uppercase();
        let code = canonical.as_str();
        let cached = {
            let cache = self
                .projects
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cache.get(code).map(|open| Arc::clone(&open.handle))
        };
        if let Some(hit) = cached {
            return Ok(hit);
        }
        // Open through the normal resolution rules: registry lookup +
        // config backing + Store::open (WAL, busy timeout, migrations).
        let registry = Registry::load_default()?;
        let mut resolved = resolution::resolve_code(code, &registry)?;
        // TCK-0137: served writes take the process's actor, agents aside
        // (TCK-rcvp).
        resolved.actor = crate::actor::ActorSource::Server;
        let open = OpenProject::new(resolved);
        let mut cache = self
            .projects
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // First writer wins; later ones drop their duplicate connection.
        Ok(Arc::clone(
            &cache.entry(code.to_string()).or_insert(open).handle,
        ))
    }
}

/// Assemble the application router (spec "Process shape"). The [`guard`]
/// layer wraps every route and fallback. Around it, [`unread`] only reads
/// out what an answer left unread of its request (TCK-s15v).
pub fn router(state: AppState) -> axum::Router {
    let guard = axum::middleware::from_fn_with_state(state.clone(), guard::guard);
    axum::Router::new()
        .nest("/api", api::api_router())
        .fallback(static_handler)
        .with_state(state)
        .layer(guard)
        .layer(axum::middleware::from_fn(unread::read_out))
}

/// The static+SPA fallback handler (spec "Process shape"):
///
/// - exact asset hit → bytes + `mime_guess` Content-Type + `Cache-Control`
///   ([`cache_control_for`]: hashed names `max-age=31536000, immutable`,
///   everything else `public, max-age=300`);
/// - miss + path without an extension, or a document's page
///   ([`is_document_page`]) → `index.html` (SPA history-API fallback) served
///   with `no-cache` — spec-silent, the journal Run 1 probe choice: clients
///   must pick up a fresh SPA shell after a deploy;
/// - miss + extension → 404.
async fn static_handler(State(state): State<AppState>, uri: Uri) -> Response {
    let path = uri.path();
    if let Some(asset) = state.assets.get(path) {
        return asset_response(asset.data, &asset.mime, cache_control_for(path));
    }
    if std::path::Path::new(path).extension().is_none() || is_document_page(path) {
        if let Some(asset) = state.assets.get("index.html") {
            return asset_response(asset.data, &asset.mime, "no-cache");
        }
    }
    (StatusCode::NOT_FOUND, "not found").into_response()
}

/// `/<segment>/docs/…` (TCK-k59a): the page of a project document or file,
/// whose name has an extension as a rule.
fn is_document_page(path: &str) -> bool {
    let mut segments = path.trim_start_matches('/').splitn(3, '/');
    segments.next().is_some_and(|code| !code.is_empty())
        && segments.next() == Some("docs")
        && segments.next().is_some_and(|rest| !rest.is_empty())
}

/// A 200 asset response with Content-Type and Cache-Control headers.
fn asset_response(body: Vec<u8>, mime: &str, cache: &'static str) -> Response {
    let mut response = (
        StatusCode::OK,
        [(header::CONTENT_TYPE, mime.to_string())],
        axum::body::Body::from(body),
    )
        .into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static(cache),
    );
    response
}

/// `ticket serve` entry point: run the server to completion on a fresh
/// multi-thread tokio runtime (the CLI itself stays sync). Returns the
/// stopped-confirmation output on a clean shutdown; errors (unknown
/// `--project`, port in use, …) take the standard `TicketError` exit paths.
pub fn cmd_serve(port: u16, no_open: bool, ctx: &CliContext) -> Result<Output, TicketError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot start the async runtime: {err}"),
            )
        })?;
    runtime.block_on(serve(port, no_open, ctx))
}

/// Resolve the project (same rules as every other command: `--project` /
/// `TICKET_PROJECT` → registry, else walk-up), except that a walk-up which
/// finds none serves without a boot project instead of failing (TCK-ej25);
/// then bind loopback, log, open the browser, serve until ctrl_c/SIGTERM.
async fn serve(port: u16, no_open: bool, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolution::resolve_optional(ctx)?;
    if let Some(project) = &mut resolved {
        project.actor = crate::actor::ActorSource::Server;
    }
    let similarity = similarity::Engine::from_env()?;
    let allowed_hosts = AllowedHosts::load_default()?;
    let listener = bind_listener(port).await?;
    let addr = listener.local_addr().map_err(|err| {
        TicketError::new(ErrorKind::Io, format!("bound socket has no address: {err}"))
    })?;
    let url = format!("http://{addr}");

    // TCK-0019 LOW early-signal race, hardened here (LOGGED): installing
    // the shutdown handlers BEFORE the startup log means a signal arriving
    // during startup is captured (clean drain + exit 0) instead of hitting
    // the process default disposition. `tokio::signal::unix::Signal`
    // registers its OS handler at construction; the waiter futures below
    // own the registered sources. Two independent installs — axum's
    // stopper and the drain watchdog each get one; tokio broadcasts every
    // delivered signal to all registered handles.
    let stopper = shutdown_signal();
    let watchdog = shutdown_signal();
    // TCK-0021: the third registered instance flips the SSE shutdown
    // watch so `/api/events` event streams end on the signal — otherwise a
    // live connection would hold the graceful drain until the 2 s
    // deadline forces the exit (still bounded, but never clean).
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let stream_stopper = shutdown_signal();
    tokio::spawn(async move {
        stream_stopper.await;
        let _ = shutdown_tx.send(true);
    });
    // The event-hub registry (TCK-0021): installed at boot so the
    // `*_with` cores' emit hook is live before the first request; the
    // hubs themselves appear lazily (see `events`).
    events::install_registry();

    // Startup log (stderr — stdout stays clean for the `--json` envelope;
    // logged in the TCK-0019 journal). Line 2 lists the OTHER known
    // projects: the SPA switcher needs them (TCK-0020 exposes them via
    // API). Registry unreadability is warn-only — resolution already
    // validated what serve needs. `all` (no boot project, line 2 then lists
    // every project) is one lowercase word: it cannot be a shortcode, and
    // the test harnesses parse this line.
    let served = resolved.as_ref().map(|project| project.shortcode.as_str());
    logln(&format!(
        "ticket serve · {} · {url}",
        served.unwrap_or("all")
    ));
    logln(&format!("registry: {}", registry_summary(served)));
    if !allowed_hosts.names().is_empty() {
        warnln(&format!(
            "also answering to `{}` ({}) — there is no login: anyone who can reach these names \
             can read and change every registered project, and the markdown files in it that \
             agents follow (AGENTS.md, CLAUDE.md)",
            allowed_hosts.names().join("`, `"),
            allowed_hosts::SETTING,
        ));
    }
    // TCK-n1kg: a binary built without the SPA serves a placeholder page —
    // say so once, on stderr (stdout stays the envelope's).
    let assets = Assets::from_env();
    if assets.is_placeholder() {
        warnln(
            "web UI not built into this binary — serving a placeholder (run `just spa`, then rebuild)",
        );
    }

    if crate::actor::env_actor_is_agent() {
        warnln("TICKET_ACTOR names an agent; web UI writes will be recorded as it");
    }

    let state = AppState::new(
        resolved,
        assets,
        api::stub_delay_from_env(),
        shutdown_rx,
        similarity.clone(),
        allowed_hosts,
    );
    similarity.start(state.boot().cloned());
    let app = router(state);

    if !no_open {
        open_browser(&url);
    }

    // Graceful shutdown (spec "Lifecycle"): when the signal future
    // resolves, axum stops accepting and drains in-flight requests; the
    // 2 s hard deadline bounds ONLY that drain, counted from signal
    // arrival — never uptime (V1, Run 3: a deadline started at server
    // start silently killed every idle serve after 2 s).
    let server = axum::serve(listener, app).with_graceful_shutdown(stopper);
    let outcome = serve_with_drain_deadline(server, watchdog, SHUTDOWN_DEADLINE).await;
    similarity.stop();
    match outcome {
        Ok(ShutdownOutcome::Completed) => {}
        Ok(ShutdownOutcome::DeadlineExceeded) => {
            warnln("graceful shutdown exceeded the 2s deadline — forcing exit");
        }
        Err(err) => {
            return Err(TicketError::new(
                ErrorKind::Io,
                format!("server error: {err}"),
            ))
        }
    }
    Ok(Output::new(
        "ticket serve stopped",
        json!({ "stopped": true }),
    ))
}

/// How [`serve_with_drain_deadline`] ended a server run.
#[derive(Debug, PartialEq, Eq)]
enum ShutdownOutcome {
    /// The serve future completed — a clean stop (drained after the
    /// signal, or finished on its own before one).
    Completed,
    /// Drain still in flight [`SHUTDOWN_DEADLINE`] after the signal —
    /// forced exit (the caller prints the deadline warning).
    DeadlineExceeded,
}

/// Drive the server to completion with the two-phase lifecycle the spec's
/// "in-flight requests drain, but the process must not hang" demands —
/// and ONLY that (V1 regression, unit-tested):
///
/// 1. **Steady state** — run until the shutdown `signal` resolves, with
///    **no deadline**: an idle server serves indefinitely. (V1 wrapped
///    this phase in the deadline too: the clock started at first poll —
///    server start — so every idle `serve` self-terminated at 2 s of
///    uptime, exit 0, with a misleading deadline warning.)
/// 2. **Drain** — from signal arrival, the server races `deadline`.
///
/// The deadline is a parameter so the unit tests can shrink it. `server`
/// is [`IntoFuture`] (not [`Future`]) because that is what axum's
/// `with_graceful_shutdown` value implements; the output is normalized
/// here.
async fn serve_with_drain_deadline<S, G>(
    server: S,
    signal: G,
    deadline: Duration,
) -> std::io::Result<ShutdownOutcome>
where
    S: IntoFuture<Output = std::io::Result<()>>,
    G: Future,
{
    let server = server.into_future();
    tokio::pin!(server);
    tokio::pin!(signal);

    // Phase 1 — steady state: uptime is unbounded; the signal (or the
    // server ending on its own) is the only way out.
    let before_signal = tokio::select! {
        result = &mut server => Some(result),
        _ = &mut signal => None,
    };

    match before_signal {
        // Completed without a signal (accept-loop error, …): propagate.
        Some(result) => result.map(|()| ShutdownOutcome::Completed),
        // Phase 2 — the signal arrived: drain, under a deadline that
        // started counting NOW, not at server start.
        None => match tokio::time::timeout(deadline, &mut server).await {
            Ok(result) => result.map(|()| ShutdownOutcome::Completed),
            Err(_exceeded) => Ok(ShutdownOutcome::DeadlineExceeded),
        },
    }
}

/// Bind `127.0.0.1:port` (loopback ONLY — SPEC §7 acceptance). `AddrInUse`
/// becomes the friendly port-conflict error naming the port, `--port`, and
/// the `lsof` hint (spec "Lifecycle"); exit 1 through the error kind.
pub(crate) async fn bind_listener(port: u16) -> Result<tokio::net::TcpListener, TicketError> {
    match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
        Ok(listener) => Ok(listener),
        Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "port {port} is already in use on 127.0.0.1 — pass `--port <N>` to pick \
                 another port, or run `lsof -i :{port}` to find the current owner"
            ),
        )),
        Err(err) => Err(TicketError::new(
            ErrorKind::Io,
            format!("cannot bind 127.0.0.1:{port}: {err}"),
        )),
    }
}

/// The registry summary line: other known projects (`SHORTCODE (path), …`;
/// every one without a current project), `none`, or `unavailable (…)` when
/// the registry cannot be read (warn-only — see [`serve`]).
fn registry_summary(current_shortcode: Option<&str>) -> String {
    match Registry::load_default() {
        Ok(registry) => registry_summary_with(current_shortcode, &registry),
        Err(err) => format!("unavailable ({err})"),
    }
}

/// The injectable summary core (unit-tested): everything EXCEPT the
/// current project, if any — the SPA switcher's raw material (TCK-0020).
fn registry_summary_with(current_shortcode: Option<&str>, registry: &Registry) -> String {
    let others: Vec<String> = registry
        .entries()
        .iter()
        .filter(|entry| Some(entry.shortcode.as_str()) != current_shortcode)
        .map(|entry| format!("{} ({})", entry.shortcode, entry.path.display()))
        .collect();
    if others.is_empty() {
        "none".to_string()
    } else {
        others.join(", ")
    }
}

/// The shutdown waiter: ctrl_c, or SIGTERM on unix (spec "Lifecycle").
///
/// **Handlers are installed eagerly** (TCK-0020 hardening of the
/// TCK-0019 LOW early-signal race, LOGGED): on unix, `Signal::new`
/// registers the OS handler the moment it is constructed — so the two
/// calls in [`serve`] happen BEFORE the startup log, and a signal
/// arriving mid-startup is captured (drain + clean exit 0) rather than
/// killing the process via the default disposition. Registration failure
/// degrades to a never-firing waiter (the TCK-0019 stance), never kills
/// serve. Non-unix builds register lazily inside the future (no eager
/// `Signal` API there; the race is accepted and documented on that
/// platform).
fn shutdown_signal() -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        // ctrl_c() is SIGINT under the hood; both kinds are registered
        // here, eagerly and independently.
        match (
            signal(SignalKind::interrupt()),
            signal(SignalKind::terminate()),
        ) {
            (Ok(mut interrupt), Ok(mut terminate)) => Box::pin(async move {
                tokio::select! {
                    _ = interrupt.recv() => {}
                    _ = terminate.recv() => {}
                }
            }),
            _ => Box::pin(std::future::pending()),
        }
    }
    #[cfg(not(unix))]
    Box::pin(async {
        let _ = tokio::signal::ctrl_c().await;
    })
}

/// The pure half of the browser-opener choice (unit-tested):
///
/// - `$TICKET_BROWSER` always wins — the injection/testing hook (LOGGED in
///   the TCK-0019 journal: integration tests point it at a recorder
///   script instead of a real browser);
/// - else `open` on macOS (GUI session implied);
/// - else `xdg-open` when a graphical session exists (`$DISPLAY` or
///   `$WAYLAND_DISPLAY`);
/// - else `None` (headless: suppressed with a warning).
fn opener_program_with(
    browser_override: Option<&str>,
    macos: bool,
    has_session: bool,
) -> Option<String> {
    if let Some(program) = browser_override {
        return Some(program.to_string());
    }
    if macos {
        return Some("open".to_string());
    }
    if has_session {
        return Some("xdg-open".to_string());
    }
    None
}

/// The process-environment half of the opener choice.
fn opener_program() -> Option<String> {
    let browser = std::env::var("TICKET_BROWSER").ok();
    let has_session =
        std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();
    opener_program_with(browser.as_deref(), cfg!(target_os = "macos"), has_session)
}

/// Open the browser at `url` (spec "Lifecycle"): plain non-blocking spawn,
/// warn-only on every failure — a missing opener must never kill serve.
fn open_browser(url: &str) {
    match opener_program() {
        None => {
            warnln(&format!(
                "no graphical session detected — not opening a browser; the UI is at {url}"
            ));
        }
        Some(program) => match std::process::Command::new(&program).arg(url).spawn() {
            Ok(_child) => {}
            Err(err) => {
                warnln(&format!(
                    "could not open the browser via `{program}` ({err}) — open {url} manually"
                ));
            }
        },
    }
}

/// One stderr log line (write errors ignored — the EPIPE discipline from
/// `envelope`; a closed stderr must not panic the server).
fn logln(line: &str) {
    use std::io::Write;
    let stderr = std::io::stderr();
    let mut lock = stderr.lock();
    let _ = writeln!(lock, "{line}");
    let _ = lock.flush();
}

/// A warning stderr line, house spelling (`warning: …`).
fn warnln(message: &str) {
    logln(&format!("warning: {message}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Loopback-only binding is ACCEPTANCE (ticket): the listener's own
    /// address must be 127.0.0.1, never another interface. Port 0 binds an
    /// OS-assigned ephemeral port (parallel-safe).
    #[tokio::test]
    async fn bind_listener_is_loopback_only() {
        let listener = bind_listener(0).await.expect("ephemeral loopback bind");
        let addr = listener.local_addr().expect("local addr");
        assert!(addr.ip().is_loopback());
        assert_eq!(addr.ip().to_string(), "127.0.0.1");
    }

    #[test]
    fn opener_program_injection_and_session_gating() {
        // $TICKET_BROWSER always wins — even headless (explicit override).
        assert_eq!(
            opener_program_with(Some("recorder.sh"), true, true).as_deref(),
            Some("recorder.sh")
        );
        assert_eq!(
            opener_program_with(Some("recorder.sh"), false, false).as_deref(),
            Some("recorder.sh")
        );
        // macOS implies a session; elsewhere xdg-open needs one.
        assert_eq!(
            opener_program_with(None, true, false).as_deref(),
            Some("open")
        );
        assert_eq!(
            opener_program_with(None, false, true).as_deref(),
            Some("xdg-open")
        );
        assert_eq!(opener_program_with(None, false, false), None);
    }

    /// V1 regression: the shutdown deadline must never bound UPTIME. The
    /// signal arrives at 400 ms — 250 ms past where a
    /// deadline-counts-from-start implementation (150 ms) would have
    /// killed the server — and the run still completes cleanly, having
    /// outlived the deadline.
    #[tokio::test]
    async fn drain_deadline_does_not_bound_uptime() {
        let server = async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            Ok(())
        };
        let signal = async {
            tokio::time::sleep(Duration::from_millis(400)).await;
        };
        let started = std::time::Instant::now();
        let outcome = serve_with_drain_deadline(server, signal, Duration::from_millis(150))
            .await
            .expect("server future");
        assert_eq!(outcome, ShutdownOutcome::Completed);
        assert!(
            started.elapsed() >= Duration::from_millis(390),
            "the run must outlive the 150 ms deadline, took {:?}",
            started.elapsed()
        );
    }

    /// The deadline counts from SIGNAL arrival, not from server start: a
    /// drain finishing 200 ms after a 100 ms signal completes under a
    /// 150 ms deadline — a from-start clock would have killed it at
    /// 150 ms, mid-drain.
    #[tokio::test]
    async fn drain_deadline_counts_from_the_signal_not_the_start() {
        let server = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            Ok(())
        };
        let signal = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let outcome = serve_with_drain_deadline(server, signal, Duration::from_millis(150))
            .await
            .expect("server future");
        assert_eq!(outcome, ShutdownOutcome::Completed);
    }

    /// A drain that genuinely exceeds the deadline is forced out exactly
    /// deadline-after-signal (the one honest case for the caller's
    /// warning): here ~250 ms in, never the from-start 150 ms.
    #[tokio::test]
    async fn drain_past_the_deadline_is_forced_after_the_signal() {
        let server = std::future::pending::<std::io::Result<()>>();
        let signal = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let started = std::time::Instant::now();
        let outcome = serve_with_drain_deadline(server, signal, Duration::from_millis(150))
            .await
            .expect("forced exit is an outcome, not an error");
        assert_eq!(outcome, ShutdownOutcome::DeadlineExceeded);
        assert!(
            started.elapsed() >= Duration::from_millis(240),
            "forced exit came before signal + deadline: {:?}",
            started.elapsed()
        );
    }

    /// A server that errors out before any signal propagates the error.
    #[tokio::test]
    async fn server_error_before_the_signal_propagates() {
        let server = async { Err(std::io::Error::other("boom")) };
        let signal = std::future::pending::<()>();
        let err = serve_with_drain_deadline(server, signal, Duration::from_secs(1))
            .await
            .expect_err("errors propagate");
        assert_eq!(err.to_string(), "boom");
    }

    #[test]
    fn registry_summary_lists_only_other_projects() {
        let dir = tempfile::tempdir().expect("tempdir");
        let registry = Registry::at(dir.path().join("projects.toml")).expect("empty registry");
        assert_eq!(registry_summary_with(Some("TCK"), &registry), "none");
        assert_eq!(registry_summary_with(None, &registry), "none");

        // Two entries (TCK + ALP): the served project is filtered out.
        let mut registry = registry;
        registry.upsert(crate::project::registry::RegistryEntry {
            shortcode: "TCK".to_string(),
            path: dir.path().join("tck"),
            task_dir: dir.path().join("tck").join("docs").join("tasks"),
            registered_at: "2026-08-24T00:00:00Z".to_string(),
        });
        registry.upsert(crate::project::registry::RegistryEntry {
            shortcode: "ALP".to_string(),
            path: dir.path().join("alp"),
            task_dir: dir.path().join("alp").join("docs").join("tasks"),
            registered_at: "2026-08-24T00:00:00Z".to_string(),
        });
        let summary = registry_summary_with(Some("TCK"), &registry);
        let alp = format!("ALP ({})", dir.path().join("alp").display());
        assert_eq!(summary, alp);

        // TCK-ej25: without a boot project, every entry is listed.
        assert_eq!(
            registry_summary_with(None, &registry),
            format!("TCK ({}), {alp}", dir.path().join("tck").display())
        );
    }
}
