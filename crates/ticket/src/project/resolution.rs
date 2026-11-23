//! Project resolution (SPEC §5.3, TCK-0003 spec "Resolution order").
//!
//! Order: `--project CODE` (the clap value already folds the
//! `TICKET_PROJECT` env — it is the single source, no double lookup) →
//! registry lookup; else walk up from the **canonicalized** CWD to the
//! nearest `.ticket/config.toml`; else fail listing the registered
//! projects and hinting at `ticket init` ([`resolve_optional`], for
//! `ticket serve`, answers `None` instead — TCK-ej25).
//!
//! ## Git worktrees (TCK-0104)
//!
//! The walk-up checks every level for a linked git worktree root `W`
//! ([`crate::project::worktree`] — file reads, no `git` subprocess). When
//! the walk reaches `W` (no `.ticket/config.toml` strictly below it on
//! the way up) and the main checkout `M` has a `.ticket/config.toml`, the
//! project resolves to **`M`** — root, task dir and database — unless
//! `W`'s own config declares a *different* shortcode (then `W` is a
//! genuinely different project and resolves as itself). Without a config
//! in `M`, `W`'s own config (if any) is used. The walk **never climbs
//! past `W`** into enclosing directories. `TICKET_WORKTREE=local` turns
//! the redirect off (the worktree's own `.ticket/`, the pre-TCK-0104
//! per-worktree database); any other non-empty value is an error once a
//! linked worktree is met. `--project`/`TICKET_PROJECT` are untouched.
//! Consequence by design: mirror writes (including title-change directory
//! renames — plain renames since TCK-0136) land in `M`'s working tree, not
//! on the worktree's branch, serialized by `M`'s mirror lock.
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
use crate::project::config::{config_path, database_path, read_config, ProjectConfig};
use crate::project::registry::{summarize_entries, Registry};
use crate::project::worktree::detect_linked_worktree;
use crate::store::{FileId, Store};

/// The environment variable that opts out of the worktree redirect.
pub const WORKTREE_ENV: &str = "TICKET_WORKTREE";

/// How resolution treats a linked git worktree (TCK-0104), from
/// [`WORKTREE_ENV`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeMode {
    /// Unset or empty (the default): resolve to the main checkout's
    /// project.
    Redirect,
    /// `TICKET_WORKTREE=local`: the worktree's own `.ticket/` (a
    /// per-worktree database — the pre-TCK-0104 behavior).
    Local,
    /// Any other value. An error, raised only when a linked worktree is
    /// actually met — outside one the variable has no meaning.
    Invalid(String),
}

impl WorktreeMode {
    /// Read [`WORKTREE_ENV`] from the process environment.
    pub fn from_env() -> Self {
        match std::env::var_os(WORKTREE_ENV) {
            None => WorktreeMode::Redirect,
            Some(value) if value.is_empty() => WorktreeMode::Redirect,
            Some(value) if value == "local" => WorktreeMode::Local,
            Some(value) => WorktreeMode::Invalid(value.to_string_lossy().into_owned()),
        }
    }
}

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
    /// The linked git worktree root the walk-up was redirected from
    /// (TCK-0104) — `None` for every other resolution.
    pub via_worktree: Option<PathBuf>,
    /// Where writes take their actor from (TCK-0137): the process for
    /// [`resolve`], the same without agents for the server; a fixed
    /// `None` for the injectable [`resolve_with`] cores, so in-process
    /// tests never read the developer's git identity.
    pub actor: crate::actor::ActorSource,
}

impl ResolvedProject {
    /// The actor of a write through this project (see [`crate::actor`]).
    pub fn actor(&self) -> Result<Option<String>, TicketError> {
        crate::actor::resolve(self)
    }

    /// Resolve the actor and hand it to the store, so this command's local
    /// writes record it (TCK-0137). Every mutation core that writes a
    /// status entry or a discussion event calls it first; an invalid
    /// `TICKET_ACTOR` or `TICKET_AGENT` fails the command here, before any write.
    pub fn stamp_actor(&self) -> Result<Option<String>, TicketError> {
        let actor = self.actor()?;
        self.store.set_actor(actor.clone());
        Ok(actor)
    }
}

/// Where a project and its database are right now: what tells a handle
/// opened earlier from the project a path names today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// The canonical root; as given when it cannot be resolved.
    root: PathBuf,
    /// `None` when there is no database file.
    database: Option<FileId>,
}

impl Location {
    pub fn of(root: &std::path::Path) -> Location {
        Location {
            root: root.canonicalize().unwrap_or_else(|_| root.to_path_buf()),
            database: FileId::of(&database_path(root)),
        }
    }
}

/// Cached identity half of [`ResolvedProject`].
#[derive(Debug, Clone)]
struct ProjectIdentity {
    shortcode: String,
    root: PathBuf,
    task_dir: PathBuf,
    /// Provenance only (see [`ResolvedProject::via_worktree`]): the
    /// identity itself is the main checkout's, byte-for-byte what a
    /// walk-up from the main checkout produces.
    via_worktree: Option<PathBuf>,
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
/// Also prints the TCK-0102 bootstrap hint (stderr, once per process) while
/// the database was never reconciled with a task dir that holds unadopted
/// ticket directories (TCK-gchx) — see [`crate::sync::adoption_hint`]. CLI-side only: the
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
            let cwd = current_dir()?;
            let registry = Registry::load_default()?;
            let computed = Arc::new(resolve_identity(
                ctx.project.as_deref(),
                &cwd,
                &registry,
                &WorktreeMode::from_env(),
            )?);
            if let Some(worktree) = &computed.via_worktree {
                if let Some(note) = bypassed_worktree_db_note(worktree, &computed.root) {
                    static NOTED: AtomicBool = AtomicBool::new(false);
                    if !NOTED.swap(true, Ordering::Relaxed) {
                        eprintln!("{note}");
                    }
                }
            }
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
        via_worktree: identity.via_worktree.clone(),
        actor: crate::actor::ActorSource::Process,
    })
}

/// [`resolve`], with `None` when no project was named and the walk-up from
/// the working directory simply finds none (TCK-ej25: `ticket serve` starts
/// anyway). Deliberately narrow — every other failure stays an error: an
/// unknown code, an unreadable working directory, a project that is there
/// but cannot be opened, an invalid [`WORKTREE_ENV`]. The registry plays no
/// part in the walk-up, so an unreadable one does not turn "none here" into
/// an error.
pub fn resolve_optional(ctx: &CliContext) -> Result<Option<ResolvedProject>, TicketError> {
    if ctx.project.is_none() {
        if let WalkUp::NoProject(none) = walk_up(&current_dir()?, &WorktreeMode::from_env())? {
            return match none.denied {
                // Not "none here": a project may be behind it.
                Some(config) => Err(TicketError::new(
                    ErrorKind::Io,
                    format!("cannot read {}: permission denied", config.display()),
                )),
                None => Ok(None),
            };
        }
    }
    resolve(ctx).map(Some)
}

/// The process working directory.
fn current_dir() -> Result<PathBuf, TicketError> {
    std::env::current_dir().map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot determine the current directory: {err}"),
        )
    })
}

/// The one-time stderr note (TCK-0104) for a worktree whose own
/// `.ticket/ticket.db` holds tickets that the redirect now bypasses —
/// `None` when there is no such database or it holds no ticket row.
fn bypassed_worktree_db_note(worktree: &std::path::Path, main: &std::path::Path) -> Option<String> {
    let rows = crate::store::peek_ticket_rows(worktree)?;
    if rows == 0 {
        return None;
    }
    let noun = if rows == 1 { "ticket" } else { "tickets" };
    Some(format!(
        "note: ignoring this git worktree's own database {} ({rows} {noun}) — tickets \
         resolve to the main checkout's project at {}; set {WORKTREE_ENV}=local to use the \
         worktree's database instead, or move it aside to silence this note",
        database_path(worktree).display(),
        main.display()
    ))
}

/// The injectable resolution core used by tests (no process environment,
/// no cache): `project_arg` is the `--project`/`TICKET_PROJECT` override,
/// `start_dir` the directory resolution walks up from. Linked git
/// worktrees take the default [`WorktreeMode::Redirect`] — see
/// [`resolve_with_mode`] to inject another.
pub fn resolve_with(
    project_arg: Option<&str>,
    start_dir: &std::path::Path,
    registry: &Registry,
) -> Result<ResolvedProject, TicketError> {
    resolve_with_mode(project_arg, start_dir, registry, &WorktreeMode::Redirect)
}

/// [`resolve_with`] with an explicit [`WorktreeMode`] (what
/// `$TICKET_WORKTREE` selects for the CLI).
pub fn resolve_with_mode(
    project_arg: Option<&str>,
    start_dir: &std::path::Path,
    registry: &Registry,
    mode: &WorktreeMode,
) -> Result<ResolvedProject, TicketError> {
    open_unattributed(resolve_identity(project_arg, start_dir, registry, mode)?)
}

/// Resolve a registered project by its code alone (the server: a request
/// names its project, the working directory never matters). Same rules as
/// `--project CODE`.
pub fn resolve_code(code: &str, registry: &Registry) -> Result<ResolvedProject, TicketError> {
    open_unattributed(resolve_by_code(code, registry)?)
}

/// Open the store of a resolved identity, with no actor (see
/// [`ResolvedProject::actor`]).
fn open_unattributed(identity: ProjectIdentity) -> Result<ResolvedProject, TicketError> {
    let store = Store::open(&identity.root)?;
    Ok(ResolvedProject {
        shortcode: identity.shortcode,
        root: identity.root,
        task_dir: identity.task_dir,
        store,
        via_worktree: identity.via_worktree,
        actor: crate::actor::ActorSource::Fixed(None),
    })
}

fn resolve_identity(
    project_arg: Option<&str>,
    start_dir: &std::path::Path,
    registry: &Registry,
    mode: &WorktreeMode,
) -> Result<ProjectIdentity, TicketError> {
    match project_arg {
        Some(code) => resolve_by_code(code, registry),
        None => match walk_up(start_dir, mode)? {
            WalkUp::Found(identity) => Ok(identity),
            WalkUp::NoProject(none) => Err(none.into_error(registry)),
        },
    }
}

/// What the walk-up answers when nothing went wrong.
enum WalkUp {
    Found(ProjectIdentity),
    NoProject(NoProject),
}

/// The walk-up found no project (resolution order 4).
struct NoProject {
    /// The canonical directory the walk started from.
    start: PathBuf,
    /// The linked git worktree root the walk refused to climb past
    /// (TCK-0104).
    stopped_at: Option<PathBuf>,
    /// The first config path the walk was not permitted to look at, so it
    /// read as absent.
    denied: Option<PathBuf>,
}

/// Whether `dir` holds a `.ticket/config.toml`; a path the process may not
/// look at counts as absent and is noted in `denied`.
fn has_config(dir: &std::path::Path, denied: &mut Option<PathBuf>) -> bool {
    let path = config_path(dir);
    match std::fs::metadata(&path) {
        Ok(meta) => meta.is_file(),
        Err(err) => {
            if err.kind() == std::io::ErrorKind::PermissionDenied {
                denied.get_or_insert(path);
            }
            false
        }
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
    let config = backing_config(entry)?;
    Ok(ProjectIdentity {
        shortcode: entry.shortcode.clone(),
        root: entry.path.clone(),
        task_dir: config.absolute_task_dir(&entry.path),
        via_worktree: None,
    })
}

/// The project config behind a registry entry: the registry says the
/// project lives there, and its own config must back that up
/// (fresh-machine / moved-project guard: the error points at the registry
/// repair commands rather than a generic "not found").
pub(crate) fn backing_config(
    entry: &crate::project::registry::RegistryEntry,
) -> Result<ProjectConfig, TicketError> {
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
    Ok(config)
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
/// the nearest `.ticket/config.toml` — stopping at a linked git worktree
/// root, where [`worktree_identity`] applies the TCK-0104 redirect.
///
/// Per level: one stat for the config and one for `.git`; a `.git` FILE
/// adds a small read plus one `commondir` read (see
/// [`crate::project::worktree`]).
fn walk_up(start_dir: &std::path::Path, mode: &WorktreeMode) -> Result<WalkUp, TicketError> {
    let canonical_start = start_dir.canonicalize().map_err(|err| {
        TicketError::new(
            ErrorKind::Invalid,
            format!(
                "cannot resolve the working directory {}: {err}",
                start_dir.display()
            ),
        )
    })?;
    let mut denied = None;
    let mut dir = canonical_start.as_path();
    let mut stopped_at = None;
    loop {
        let has_config = has_config(dir, &mut denied);
        if let Some(worktree) = detect_linked_worktree(dir) {
            let found = worktree_identity(
                &worktree.root,
                has_config,
                &worktree.main_root,
                mode,
                &mut denied,
            )?;
            if let Some(identity) = found {
                return Ok(WalkUp::Found(identity));
            }
            stopped_at = Some(worktree.root);
            break;
        }
        if has_config {
            return Ok(WalkUp::Found(identity_at(dir)?));
        }
        match dir.parent() {
            Some(parent) => dir = parent,
            None => break,
        }
    }
    Ok(WalkUp::NoProject(NoProject {
        start: canonical_start,
        stopped_at,
        denied,
    }))
}

/// The walk reached the linked worktree root `worktree` of the main
/// checkout `main` (TCK-0104 redirect rules, module docs). Never walks
/// further up: with no project here, the answer is "no project" (`None`).
fn worktree_identity(
    worktree: &std::path::Path,
    local_config: bool,
    main: &std::path::Path,
    mode: &WorktreeMode,
    denied: &mut Option<PathBuf>,
) -> Result<Option<ProjectIdentity>, TicketError> {
    let local = if local_config {
        Some(identity_at(worktree)?)
    } else {
        None
    };
    match mode {
        WorktreeMode::Redirect => {}
        WorktreeMode::Local => return Ok(local),
        WorktreeMode::Invalid(value) => {
            return Err(TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "{WORKTREE_ENV}={value:?} is not a recognized value — set \
                     {WORKTREE_ENV}=local to use this git worktree's own .ticket/, or unset \
                     it to resolve to the main checkout's project"
                ),
            )
            .with_details(json!({ "variable": WORKTREE_ENV, "value": value })));
        }
    }
    if !has_config(main, denied) {
        return Ok(local);
    }
    let canonical = identity_at(main)?;
    Ok(Some(match local {
        // A different shortcode: a genuinely different project that
        // happens to live in a worktree — resolve it as itself.
        Some(local) if local.shortcode != canonical.shortcode => local,
        _ => ProjectIdentity {
            via_worktree: Some(worktree.to_path_buf()),
            ..canonical
        },
    }))
}

/// The identity of the project whose `.ticket/config.toml` is at `dir`.
fn identity_at(dir: &std::path::Path) -> Result<ProjectIdentity, TicketError> {
    let config_file = config_path(dir);
    let config = read_config(dir)?.ok_or_else(|| {
        TicketError::new(
            ErrorKind::Storage,
            format!(
                "cannot read {} — remove .ticket/ and re-run ticket init if it is beyond \
                 repair",
                config_file.display()
            ),
        )
    })?;
    Ok(ProjectIdentity {
        task_dir: config.absolute_task_dir(dir),
        shortcode: config.shortcode,
        root: dir.to_path_buf(),
        via_worktree: None,
    })
}

impl NoProject {
    /// The resolution-order-4 failure: list registered projects, hint at
    /// init.
    fn into_error(self, registry: &Registry) -> TicketError {
        let boundary = self
            .stopped_at
            .as_ref()
            .map(|root| {
                format!(
                    " (stopped at the git worktree root {} — the walk never climbs past it)",
                    root.display()
                )
            })
            .unwrap_or_default();
        let mut details = json!({
            "walked_up_from": self.start,
            "registered": registry.entries(),
        });
        if let (Some(root), Some(map)) = (&self.stopped_at, details.as_object_mut()) {
            map.insert("stopped_at_worktree".to_string(), json!(root));
        }
        TicketError::new(
            ErrorKind::NotFound,
            format!(
                "no Ticket project found: walked up from {} without finding a \
                 .ticket/config.toml{boundary}; registered projects: {} — run `ticket init \
                 <shortcode>` inside a project directory, or `ticket project register <path>`",
                self.start.display(),
                summarize_entries(registry.entries())
            ),
        )
        .with_details(details)
    }
}
