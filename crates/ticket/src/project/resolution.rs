//! Project resolution (SPEC §5.3, TCK-0003 spec "Resolution order").
//!
//! Order: `--project CODE` (the clap value already folds the
//! `TICKET_PROJECT` env — it is the single source, no double lookup) →
//! registry lookup; else walk up from the **canonicalized** CWD to the
//! nearest `.ticket/config.toml`; else fail listing the registered
//! projects and hinting at `ticket init`.
//!
//! [`resolve_with`] is the injectable core (explicit start directory and
//! registry — what the tests use); [`resolve`] wraps it with the process
//! environment and a per-process cache. The cache holds the resolved
//! *identity* (shortcode/root/task_dir): [`crate::store::Store`] owns a
//! SQLite connection that is `Send` but not `Sync`, so handles are opened
//! per caller while the expensive filesystem resolution happens once.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::json;

use crate::cli::CliContext;
use crate::error::{ErrorKind, TicketError};
use crate::project::config::{config_path, read_config};
use crate::project::registry::{summarize_entries, Registry};
use crate::store::Store;

/// A resolved project: identity plus an open store handle.
#[derive(Debug)]
pub struct ResolvedProject {
    /// Project shortcode (from the project's `config.toml`).
    pub shortcode: String,
    /// Absolute canonical project root.
    pub root: PathBuf,
    /// Absolute task directory (canonical when it exists on disk).
    pub task_dir: PathBuf,
    /// Open store for `<root>/.ticket/ticket.db`.
    pub store: Store,
}

/// Cached identity half of [`ResolvedProject`].
#[derive(Debug, Clone)]
struct ProjectIdentity {
    shortcode: String,
    root: PathBuf,
    task_dir: PathBuf,
}

impl ProjectIdentity {
    fn cache_key(project_arg: Option<&str>) -> String {
        match project_arg {
            Some(code) => format!("code:{code}"),
            None => "walk-up".to_string(),
        }
    }
}

/// Per-process resolution cache (identity only — see the module docs).
static CACHE: OnceLock<Mutex<HashMap<String, Arc<ProjectIdentity>>>> = OnceLock::new();

fn cache() -> &'static Mutex<HashMap<String, Arc<ProjectIdentity>>> {
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Resolve a project against the process environment (CWD, default
/// registry), caching the identity per selector for the process lifetime.
/// Also prints the TCK-0102 bootstrap hint (stderr, once per process) when
/// the database is empty but the task dir holds adoption-shaped ticket
/// directories — see [`crate::sync::adoption_hint`]. CLI-side only: the
/// server's per-request resolution (`resolve_with`) never runs it.
pub fn resolve(ctx: &CliContext) -> Result<ResolvedProject, TicketError> {
    let resolved = resolve_quiet(ctx)?;
    if let Some(hint) = crate::sync::adoption_hint(&resolved)? {
        static WARNED: AtomicBool = AtomicBool::new(false);
        if !WARNED.swap(true, Ordering::Relaxed) {
            eprintln!("{hint}");
        }
    }
    Ok(resolved)
}

/// [`resolve`] without the bootstrap hint — for `ticket sync`, the command
/// the hint points at (it adopts the directories itself).
pub fn resolve_quiet(ctx: &CliContext) -> Result<ResolvedProject, TicketError> {
    let key = ProjectIdentity::cache_key(ctx.project.as_deref());
    let cached = {
        let lock = cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        lock.get(&key).cloned()
    };
    let identity = match cached {
        Some(hit) => hit,
        None => {
            let cwd = std::env::current_dir().map_err(|err| {
                TicketError::new(
                    ErrorKind::Io,
                    format!("cannot determine the current directory: {err}"),
                )
            })?;
            let registry = Registry::load_default()?;
            let computed = Arc::new(resolve_identity(ctx.project.as_deref(), &cwd, &registry)?);
            let mut lock = cache()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            lock.insert(key, Arc::clone(&computed));
            computed
        }
    };
    let store = Store::open(&identity.root)?;
    Ok(ResolvedProject {
        shortcode: identity.shortcode.clone(),
        root: identity.root.clone(),
        task_dir: identity.task_dir.clone(),
        store,
    })
}

/// The injectable resolution core used by tests (no process environment,
/// no cache): `project_arg` is the `--project`/`TICKET_PROJECT` override,
/// `start_dir` the directory resolution walks up from.
pub fn resolve_with(
    project_arg: Option<&str>,
    start_dir: &std::path::Path,
    registry: &Registry,
) -> Result<ResolvedProject, TicketError> {
    let identity = resolve_identity(project_arg, start_dir, registry)?;
    let store = Store::open(&identity.root)?;
    Ok(ResolvedProject {
        shortcode: identity.shortcode,
        root: identity.root,
        task_dir: identity.task_dir,
        store,
    })
}

fn resolve_identity(
    project_arg: Option<&str>,
    start_dir: &std::path::Path,
    registry: &Registry,
) -> Result<ProjectIdentity, TicketError> {
    match project_arg {
        Some(code) => resolve_by_code(code, registry),
        None => walk_up(start_dir, registry),
    }
}

/// Resolution order 1–2: `--project CODE` / `TICKET_PROJECT` → registry.
fn resolve_by_code(code: &str, registry: &Registry) -> Result<ProjectIdentity, TicketError> {
    let entry = registry.find(code).ok_or_else(|| {
        TicketError::new(
            ErrorKind::NotFound,
            format!(
                "unknown project code {code:?}; registered projects: {} — run \
                 `ticket project list` to inspect the registry",
                summarize_entries(registry.entries())
            ),
        )
        .with_details(json!({
            "requested": code,
            "registered": registry.entries(),
        }))
    })?;
    // Registry says the project lives here — the config must back that up
    // (fresh-machine / moved-project guard: the error points at the
    // registry repair commands rather than a generic "not found").
    let config = match read_config(&entry.path) {
        Ok(Some(config)) => config,
        Ok(None) => return Err(not_registered_config_error(entry)),
        Err(err) => return Err(err),
    };
    if config.shortcode != entry.shortcode {
        return Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "registry entry for {} says the project is at {}, but that project's \
                 config declares shortcode {:?} — run `ticket project register {}` to \
                 fix the registry",
                entry.shortcode,
                entry.path.display(),
                config.shortcode,
                entry.path.display()
            ),
        ));
    }
    Ok(ProjectIdentity {
        shortcode: entry.shortcode.clone(),
        root: entry.path.clone(),
        task_dir: config.absolute_task_dir(&entry.path),
    })
}

/// "registry exists, config missing" — points at `project register`
/// (TCK-0003 spec Tests).
fn not_registered_config_error(entry: &crate::project::registry::RegistryEntry) -> TicketError {
    TicketError::new(
        ErrorKind::NotFound,
        format!(
            "project {} is registered at {}, but {} is missing — restore the project \
             files and re-run `ticket project register {}`, or `ticket project \
             unregister {}` to drop the stale entry",
            entry.shortcode,
            entry.path.display(),
            config_path(&entry.path).display(),
            entry.path.display(),
            entry.shortcode
        ),
    )
    .with_details(json!({
        "shortcode": entry.shortcode,
        "path": entry.path,
    }))
}

/// Resolution order 3–4: canonicalize the start directory first (symlinked
/// CWD — avoids resolving/registering through an alias), then walk up to
/// the nearest `.ticket/config.toml`.
fn walk_up(
    start_dir: &std::path::Path,
    registry: &Registry,
) -> Result<ProjectIdentity, TicketError> {
    let canonical_start = start_dir.canonicalize().map_err(|err| {
        TicketError::new(
            ErrorKind::Invalid,
            format!(
                "cannot resolve the working directory {}: {err}",
                start_dir.display()
            ),
        )
    })?;
    let mut dir = canonical_start.as_path();
    loop {
        let config_file = config_path(dir);
        if config_file.is_file() {
            let config = read_config(dir)?;
            let config = config.ok_or_else(|| {
                TicketError::new(
                    ErrorKind::Storage,
                    format!(
                        "cannot read {} — remove .ticket/ and re-run ticket init if it \
                         is beyond repair",
                        config_file.display()
                    ),
                )
            })?;
            return Ok(ProjectIdentity {
                task_dir: config.absolute_task_dir(dir),
                shortcode: config.shortcode,
                root: dir.to_path_buf(),
            });
        }
        match dir.parent() {
            Some(parent) => dir = parent,
            None => break,
        }
    }
    Err(no_project_error(&canonical_start, registry))
}

/// Resolution-order-4 failure: list registered projects, hint at init.
fn no_project_error(cwd: &std::path::Path, registry: &Registry) -> TicketError {
    TicketError::new(
        ErrorKind::NotFound,
        format!(
            "no Ticket project found: walked up from {} without finding a \
             .ticket/config.toml; registered projects: {} — run `ticket init <shortcode>` \
             inside a project directory, or `ticket project register <path>`",
            cwd.display(),
            summarize_entries(registry.entries())
        ),
    )
    .with_details(json!({
        "walked_up_from": cwd,
        "registered": registry.entries(),
    }))
}
