//! Command implementations for `ticket init` and `ticket project …`
//! (SPEC §8, §5.3, §6; TCK-0003 spec decision table implemented literally).
//!
//! Every handler exists in two forms: a `cmd_*` wrapper resolving the real
//! process environment (home, CWD, default registry) used by the binary,
//! and a `*_with` core with everything injected — the form the tests drive
//! (tempdir "home", tempdir registry, explicit CWD; the real home registry
//! is never touched). Markdown here is the provisional simple formatting;
//! the stable markdown contract is TCK-0009's.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Value};

use crate::cli::{CliContext, ProjectCommand};
use crate::clock::now_utc;
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::project::config::{
    absolutize, config_path, database_path, expand_tilde, read_config, resolve_project_path,
    task_dir_inside_root, validate_shortcode, validate_task_dir_rel, write_config_new,
    ProjectConfig, DEFAULT_TASK_DIR,
};
use crate::project::git_driver::{self, DriverOutcome};
use crate::project::registry::{summarize_entries, Registry, RegistryEntry};
use crate::project::resolution::{resolve, ResolvedProject};
use crate::project::{gitattributes, gitignore};
use crate::store::Store;
use crate::templates::{self, Installed};

// --- init --------------------------------------------------------------------

/// What `ticket init` is asked for.
#[derive(Debug, Clone, Copy)]
pub struct InitRequest<'a> {
    pub shortcode: &'a str,
    pub path: Option<&'a str>,
    pub task_dir: Option<&'a str>,
    pub force_register: bool,
    /// Write the built-in ticket templates into a new project whose task
    /// directory is empty (TCK-e97g); `--no-templates` leaves them out.
    pub templates: bool,
}

impl<'a> InitRequest<'a> {
    /// `ticket init <shortcode>` without flags.
    pub fn new(shortcode: &'a str) -> Self {
        Self {
            shortcode,
            path: None,
            task_dir: None,
            force_register: false,
            templates: true,
        }
    }
}

/// `ticket init <shortcode> [--path] [--task-dir] [--force-register]
/// [--no-templates]` — environment wrapper (home, CWD, default registry)
/// around [`init_with`]. On success it also runs the TCK-0012 skill hint
/// (see [`with_skill_hint`]).
pub fn cmd_init(request: InitRequest) -> Result<Output, TicketError> {
    let (home, cwd) = env_paths()?;
    let mut registry = Registry::load_default()?;
    init_with(request, &home, &cwd, &mut registry)
        .map(|out| with_skill_hint(out, request.path, &home, &cwd))
}

/// TCK-0012: after a successful init, when no instruction block exists at
/// the project root, append the spec hint
/// `hint: agent skill not installed — run \`ticket skill install\`` to
/// stderr. The exit code stays **0** — the coherent low-noise reading
/// (journal pointers): the hint is advice, not an error, so it rides the
/// [`Output::hints`] channel (stderr in both modes, no exit-code effect),
/// NOT the TCK-0011 warnings channel (which forces exit 2). Wired into
/// `init` only; wider wiring would be noise on every command.
fn with_skill_hint(out: Output, path: Option<&str>, home: &Path, cwd: &Path) -> Output {
    // Post-success the path resolved once already; a resolution failure
    // here can only be an environment race — never fail the init over a hint.
    match resolve_project_path(path, home, cwd) {
        Ok(root) if !crate::skill::skill_installed(&root) => {
            out.with_hint("agent skill not installed — run `ticket skill install`")
        }
        _ => out,
    }
}

/// Home + CWD pair (shared by the environment wrappers).
fn env_paths() -> Result<(PathBuf, PathBuf), TicketError> {
    let home = crate::project::home_dir()?;
    let cwd = std::env::current_dir().map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot determine the current directory: {err}"),
        )
    })?;
    Ok((home, cwd))
}

/// The init decision table (TCK-0003 spec, literally):
///
/// ```text
/// validate shortcode → resolve --path (default '.') → canonicalize
/// if path == home_dir()                     → Err(Invalid, "refusing …")
/// read  <path>/.ticket/config.toml if present
///   ├─ absent:  validate shortcode charset + task_dir inside path
///   │           create .ticket/, write config.toml, Store::open (creates schema),
///   │           create task_dir (mkdir -p), the built-in templates,
///   │           register → ok
///   ├─ present & shortcode+task_dir match   → ensure registered → ok
///   └─ present & mismatch                   → Err(Conflict, existing vs request)
/// registry shortcode bound to another path  → Err(Conflict)
/// ```
///
/// Ordering guarantees: the shortcode charset and the registry conflicts
/// are checked **before** anything is created (acceptance: failures mutate
/// nothing beyond the `--path` directory itself, which must exist to be
/// canonicalized); the config write is create-only; `task_dir` is only
/// compared when `--task-dir` was explicitly passed (an omitted flag means
/// "no opinion", otherwise a plain re-run against a project with a custom
/// task_dir would spuriously conflict).
///
/// Same-directory races converge instead of erroring (verifier Run 2
/// finding 2): when the create-only config write loses to a concurrent
/// init, the winner's config is re-read and judged by the same
/// "config present" rules — a matching request takes the SPEC §8 rule-3
/// no-op so **both** processes exit 0; only a genuine mismatch conflicts
/// (and only that outcome keeps the "delete .ticket/" advice, which would
/// destroy the winner's valid init if followed after a lost race).
pub fn init_with(
    request: InitRequest,
    home: &Path,
    cwd: &Path,
    registry: &mut Registry,
) -> Result<Output, TicketError> {
    let InitRequest {
        shortcode,
        path,
        task_dir,
        force_register,
        templates,
    } = request;
    validate_shortcode(shortcode)?;
    let root = resolve_project_path(path, home, cwd)?;

    match read_config(&root)? {
        // ── absent config: fresh init ────────────────────────────────────
        None => {
            let task_dir_rel = task_dir.unwrap_or(DEFAULT_TASK_DIR);
            validate_task_dir_rel(task_dir_rel)?;
            let abs_task_dir = task_dir_inside_root(&root, task_dir_rel)?;

            // Registry conflicts first — nothing below runs on failure
            // (SPEC §8 rule 4: fail precisely, mutate nothing).
            if let Some(entry) = registry.find(shortcode) {
                if entry.path != root {
                    return Err(shortcode_bound_elsewhere(shortcode, &root, entry));
                }
            }
            if let Some(entry) = registry.find_by_task_dir(&abs_task_dir) {
                if entry.path != root {
                    return Err(task_dir_owned_elsewhere(&abs_task_dir, entry));
                }
            }

            // Create: schema first (Store::open), then the task dir and its
            // templates, then the config, then the registry entry — a
            // failure at any step leaves a state a plain re-run recovers
            // from.
            let store = Store::open(&root)?;
            let schema = store.schema_version()?;
            // TCK-e97g: a task directory that holds something is a backlog
            // this database has not seen; its templates are what its
            // project committed, none included.
            let templates = templates && holds_nothing(&abs_task_dir);
            std::fs::create_dir_all(&abs_task_dir).map_err(|err| {
                TicketError::new(
                    ErrorKind::Io,
                    format!(
                        "cannot create the task directory {}: {err}",
                        abs_task_dir.display()
                    ),
                )
            })?;
            let templates = if templates {
                templates::install(&abs_task_dir)?
            } else {
                Vec::new()
            };
            let config = ProjectConfig::new(shortcode, task_dir_rel, &root);
            if let Err(err) = write_config_new(&root, &config) {
                if err.kind != ErrorKind::Conflict {
                    return Err(err);
                }
                // Lost a same-directory race: a concurrent init wrote its
                // config between our initial read (absent) and this
                // create-only write. Re-read the winner's config and
                // converge on the "config present" rules — match → rule-3
                // no-op (both processes exit 0), real mismatch → Conflict.
                // (`write_config_new`'s Conflict kind is exclusively the
                // AlreadyExists outcome.)
                return match read_config(&root)? {
                    Some(existing) => init_on_existing_config(
                        shortcode,
                        task_dir,
                        force_register,
                        &root,
                        existing,
                        registry,
                    ),
                    None => Err(err),
                };
            }
            registry.upsert(RegistryEntry {
                shortcode: shortcode.to_string(),
                path: root.clone(),
                task_dir: abs_task_dir.clone(),
                registered_at: now_utc(),
            });
            registry.save()?;
            // TCK-0130/0135/7ev9: the committed merge rules for the
            // mirror's files, the `.ticket/.gitignore` block and the
            // per-clone merge driver (SPEC §8 rule 2).
            let setup = ensure_repo_setup(&root, task_dir_rel, &abs_task_dir)?;

            let data = InitData {
                shortcode: shortcode.to_string(),
                config: config_path(&root),
                database: database_path(&root),
                registry: registry.path().to_path_buf(),
                path: root,
                task_dir: abs_task_dir,
                created: true,
                registered: true,
                schema,
                gitattributes: GitattributesData::from(&setup.gitattributes),
                gitignore: GitattributesData::from(&setup.gitignore),
                task_dir_gitignore: GitattributesData::from(&setup.task_dir_gitignore),
                merge_driver: setup.merge_driver.status(),
                templates,
            };
            let template_lines: String = data
                .templates
                .iter()
                .map(|installed| format!("\n{}", installed.line()))
                .collect();
            let out = Output::new(
                format!(
                    "initialized project {} at {}\nconfig: {}\ndatabase: {} (schema \
                     {schema})\ntask_dir: {}\nregistered: {}\n{}{template_lines}",
                    data.shortcode,
                    data.path.display(),
                    data.config.display(),
                    data.database.display(),
                    data.task_dir.display(),
                    data.registry.display(),
                    setup.lines()
                ),
                serde_json::to_value(&data).unwrap_or(Value::Null),
            );
            Ok(setup.with_hints(out))
        }

        // ── present config: match or conflict ───────────────────────────
        Some(config) => {
            init_on_existing_config(shortcode, task_dir, force_register, &root, config, registry)
        }
    }
}

/// No directory there, or an empty one.
fn holds_nothing(dir: &Path) -> bool {
    std::fs::read_dir(dir).map_or(true, |mut entries| entries.next().is_none())
}

/// The "config present" half of the init decision table (SPEC §8 rules
/// 3–4): a request matching the config's shortcode (+ the explicitly
/// passed `--task-dir`, if any) is a no-op that ensures the registry entry
/// exists — the fresh-machine re-register path; a real mismatch is a
/// Conflict with the existing-vs-requested details. This is also the
/// convergence point for a lost same-directory init race (see
/// [`init_with`]): the loser re-reads the winner's config and lands here,
/// so matching racers both exit 0.
fn init_on_existing_config(
    shortcode: &str,
    task_dir: Option<&str>,
    force_register: bool,
    root: &Path,
    config: ProjectConfig,
    registry: &mut Registry,
) -> Result<Output, TicketError> {
    if config.shortcode != shortcode {
        return Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "{} is already initialized with shortcode {:?}; refusing to \
                         reinitialize as {:?} — delete .ticket/ manually if that is \
                         really intended",
                config_path(root).display(),
                config.shortcode,
                shortcode
            ),
        )
        .with_details(json!({
            "path": root,
            "existing_shortcode": config.shortcode,
            "requested_shortcode": shortcode,
        })));
    }
    if let Some(requested) = task_dir {
        if requested != config.task_dir {
            return Err(TicketError::new(
                ErrorKind::Conflict,
                format!(
                    "project {} at {} uses task_dir {:?}; refusing to change it \
                             to {:?}",
                    config.shortcode,
                    root.display(),
                    config.task_dir,
                    requested
                ),
            )
            .with_details(json!({
                "path": root,
                "existing_task_dir": config.task_dir,
                "requested_task_dir": requested,
            })));
        }
    }
    // The config's own task_dir must still resolve inside the root
    // (a hand-edited escape is invalid, SPEC §5.3/Q-032).
    let abs_task_dir = task_dir_inside_root(root, &config.task_dir)?;

    // Match: ensure the registry entry exists (the fresh-machine
    // re-register path); a bound-elsewhere entry still conflicts.
    let (registered, refreshed) = match registry.find(shortcode) {
        Some(entry) if entry.path == root => {
            if force_register {
                registry.upsert(RegistryEntry {
                    shortcode: shortcode.to_string(),
                    path: root.to_path_buf(),
                    task_dir: abs_task_dir.clone(),
                    registered_at: now_utc(),
                });
                registry.save()?;
                (false, true)
            } else {
                (false, false)
            }
        }
        Some(entry) => return Err(shortcode_bound_elsewhere(shortcode, root, entry)),
        None => {
            registry.upsert(RegistryEntry {
                shortcode: shortcode.to_string(),
                path: root.to_path_buf(),
                task_dir: abs_task_dir.clone(),
                registered_at: now_utc(),
            });
            registry.save()?;
            (true, false)
        }
    };

    // TCK-0130/0135/7ev9: re-running init is how an existing project (or
    // a fresh clone) gets the current `.gitattributes` block, the
    // `.ticket/.gitignore` block and the merge driver (SPEC §8 rule 3).
    let setup = ensure_repo_setup(root, &config.task_dir, &abs_task_dir)?;

    let data = InitData {
        shortcode: shortcode.to_string(),
        config: config_path(root),
        database: database_path(root),
        registry: registry.path().to_path_buf(),
        path: root.to_path_buf(),
        task_dir: abs_task_dir,
        created: false,
        registered,
        schema: config.version,
        gitattributes: GitattributesData::from(&setup.gitattributes),
        gitignore: GitattributesData::from(&setup.gitignore),
        task_dir_gitignore: GitattributesData::from(&setup.task_dir_gitignore),
        merge_driver: setup.merge_driver.status(),
        templates: Vec::new(),
    };
    let registry_line = if registered {
        format!("registered: {}", data.registry.display())
    } else if refreshed {
        format!("registry entry refreshed: {}", data.registry.display())
    } else {
        format!("registry entry present: {}", data.registry.display())
    };
    let out = Output::new(
        format!(
            "project {} already initialized at {} (config unchanged)\ntask_dir: \
                     {}\n{registry_line}\n{}",
            data.shortcode,
            data.path.display(),
            data.task_dir.display(),
            setup.lines()
        ),
        serde_json::to_value(&data).unwrap_or(Value::Null),
    );
    Ok(setup.with_hints(out))
}

/// What [`ensure_repo_setup`] did: the three managed blocks, the merge
/// driver, and what git still tracks that it should not.
struct RepoSetup {
    gitattributes: gitattributes::Ensured,
    gitignore: gitattributes::Ensured,
    /// TCK-h33c: the `<task_dir>/.gitignore` block (the question view).
    task_dir_gitignore: gitattributes::Ensured,
    merge_driver: DriverOutcome,
    /// TCK-7ev9: `.ticket/ticket.db` is in the git index — an ignore rule
    /// cannot untrack it, so init prints a `git rm --cached` hint.
    db_tracked: bool,
    /// TCK-h33c: the project-relative task dir (for the untrack hint) and
    /// how many `questions.md` files under it git still tracks.
    task_dir_rel: String,
    tracked_views: usize,
}

impl RepoSetup {
    /// The trailing init output lines (`gitattributes:`, `gitignore:`,
    /// `task-dir gitignore:`, `merge driver:`), no final newline.
    fn lines(&self) -> String {
        format!(
            "gitattributes: {} ({})\ngitignore: {} ({})\ntask-dir gitignore: {} ({})\n{}",
            self.gitattributes.path.display(),
            self.gitattributes.status(),
            self.gitignore.path.display(),
            self.gitignore.status(),
            self.task_dir_gitignore.path.display(),
            self.task_dir_gitignore.status(),
            self.merge_driver.line()
        )
    }

    fn with_hints(&self, out: Output) -> Output {
        let mut out = out;
        if self.db_tracked {
            out = out.with_hint(TRACKED_DB_HINT);
        }
        if self.tracked_views > 0 {
            out = out.with_hint(tracked_views_hint(self.tracked_views, &self.task_dir_rel));
        }
        out
    }
}

/// TCK-h33c: the advice when `questions.md` views are still committed —
/// an ignore rule cannot untrack them, and ticket never touches the git
/// index itself (TCK-0136), so the one-time untrack is the user's commit.
pub fn tracked_views_hint(count: usize, task_dir_rel: &str) -> String {
    let files = if count == 1 { "file is" } else { "files are" };
    format!(
        "{count} questions.md {files} still tracked — run `git rm --cached -r --quiet -- \
         '{}'` and commit",
        views_pathspec(task_dir_rel)
    )
}

/// `<task_dir>/**/questions.md` as a git pathspec relative to the project
/// root (no leading `./`; `**/questions.md` for a task dir at the root).
fn views_pathspec(task_dir_rel: &str) -> String {
    format!(
        "{}**/{}",
        gitattributes::pattern_base(task_dir_rel),
        crate::consts::QUESTIONS_MD
    )
}

/// TCK-7ev9: the advice when the database is already committed.
pub const TRACKED_DB_HINT: &str =
    ".ticket/ticket.db is tracked by git — run git rm --cached .ticket/ticket.db*";

/// Both init arms end here (TCK-0130/0135/7ev9/h33c): the managed
/// `.gitattributes`, `.ticket/.gitignore` and `<task_dir>/.gitignore`
/// blocks (all written even outside git) and, inside a git work tree, the
/// `ticket.md` merge driver in the local git config plus the
/// tracked-database and tracked-view checks.
fn ensure_repo_setup(
    root: &Path,
    task_dir_rel: &str,
    abs_task_dir: &Path,
) -> Result<RepoSetup, TicketError> {
    let gitattributes = gitattributes::ensure(root, task_dir_rel)?;
    let gitignore = gitignore::ensure(root)?;
    let task_dir_gitignore = gitignore::ensure_task_dir(abs_task_dir)?;
    let merge_driver = git_driver::register_merge_driver(root)?;
    Ok(RepoSetup {
        gitattributes,
        gitignore,
        task_dir_gitignore,
        merge_driver,
        db_tracked: database_tracked(root),
        task_dir_rel: task_dir_rel.to_string(),
        tracked_views: tracked_views(root, task_dir_rel),
    })
}

/// How many `questions.md` files under the task dir the git index of the
/// repository holding `root` still tracks (TCK-h33c). `0` outside a work
/// tree, without git, or on any git error — an advisory hint never fails
/// init.
fn tracked_views(root: &Path, task_dir_rel: &str) -> usize {
    let pathspec = views_pathspec(task_dir_rel);
    match crate::mirror::git::run_at_root(root, ["ls-files", "-z", "--", pathspec.as_str()]) {
        Ok(out) if out.success() => out.stdout.split('\0').filter(|p| !p.is_empty()).count(),
        _ => 0,
    }
}

/// Is `.ticket/ticket.db` in the git index of the repository holding
/// `root`? `false` outside a work tree, without git, or on any git error —
/// an advisory hint never fails init.
fn database_tracked(root: &Path) -> bool {
    let db = format!(
        "{}/{}",
        crate::consts::TICKET_DIR_NAME,
        crate::consts::TICKET_DB_FILE
    );
    matches!(
        crate::mirror::git::run_at_root(root, ["ls-files", "--error-unmatch", "--", db.as_str()]),
        Ok(out) if out.success()
    )
}

/// "registry shortcode bound to another path" (last line of the decision
/// table) as a standalone error with both paths in the details.
fn shortcode_bound_elsewhere(
    shortcode: &str,
    requested: &Path,
    entry: &RegistryEntry,
) -> TicketError {
    TicketError::new(
        ErrorKind::Conflict,
        format!(
            "shortcode {shortcode:?} is already registered to another path: {} \
             (requested {})",
            entry.path.display(),
            requested.display()
        ),
    )
    .with_details(json!({
        "shortcode": shortcode,
        "registered_path": entry.path,
        "requested_path": requested,
    }))
}

fn task_dir_owned_elsewhere(abs_task_dir: &Path, entry: &RegistryEntry) -> TicketError {
    TicketError::new(
        ErrorKind::Conflict,
        format!(
            "task_dir {} is already registered to project {} ({})",
            abs_task_dir.display(),
            entry.shortcode,
            entry.path.display()
        ),
    )
}

/// Field order fixes the JSON key order (same pattern as `version`).
#[derive(Serialize)]
struct InitData {
    shortcode: String,
    path: PathBuf,
    task_dir: PathBuf,
    config: PathBuf,
    database: PathBuf,
    registry: PathBuf,
    created: bool,
    registered: bool,
    schema: u32,
    /// TCK-0130: the managed `.gitattributes` block (additive field).
    gitattributes: GitattributesData,
    /// TCK-7ev9: the managed `.ticket/.gitignore` block (additive field).
    gitignore: GitattributesData,
    /// TCK-h33c: the managed `<task_dir>/.gitignore` block (additive).
    task_dir_gitignore: GitattributesData,
    /// TCK-0135: `registered`|`updated`|`present`|`skipped` (additive).
    merge_driver: &'static str,
    /// TCK-e97g: the built-in ticket templates (additive; empty when none
    /// were to be written).
    templates: Vec<Installed>,
}

/// `{"path": …, "status": "updated"|"present"}` — the shape of every
/// managed-block field (`gitattributes`, `gitignore`,
/// `task_dir_gitignore`).
#[derive(Serialize)]
struct GitattributesData {
    path: PathBuf,
    status: &'static str,
}

impl From<&gitattributes::Ensured> for GitattributesData {
    fn from(ensured: &gitattributes::Ensured) -> Self {
        GitattributesData {
            path: ensured.path.clone(),
            status: ensured.status(),
        }
    }
}

// --- project subcommands ------------------------------------------------------

/// `ticket project list|show|register|unregister` dispatch. `ctx` carries
/// the `--project`/`TICKET_PROJECT` override used by `show`.
pub fn cmd_project(command: &ProjectCommand, ctx: &CliContext) -> Result<Output, TicketError> {
    match command {
        ProjectCommand::List => list_with(&Registry::load_default()?),
        ProjectCommand::Show => {
            let resolved = resolve(ctx)?;
            show_resolved(&resolved)
        }
        ProjectCommand::Register { path } => {
            let (home, cwd) = env_paths()?;
            let mut registry = Registry::load_default()?;
            register_with(path.as_deref(), &home, &cwd, &mut registry)
        }
        ProjectCommand::Unregister { shortcode } => {
            let mut registry = Registry::load_default()?;
            unregister_with(shortcode, &mut registry)
        }
        ProjectCommand::Questions { status } => {
            let registry = Registry::load_default()?;
            crate::questions::inbox::list_with(&registry, status.as_deref(), ctx.json)
        }
    }
}

/// One row of `project list` output.
struct ListRow {
    json: Value,
    shortcode: String,
    path: String,
    tickets: Option<i64>,
}

/// `project list` — markdown table (shortcode, path, #tickets) / JSON rows.
/// Ticket counts read each project's database when present; `null`/`-`
/// when the database is missing or unopenable (e.g. a stale entry). The
/// JSON rows also carry `open_tickets`, the count without closed tickets
/// that the web UI shows (TCK-590a); the table is a frozen contract.
pub fn list_with(registry: &Registry) -> Result<Output, TicketError> {
    let rows: Vec<ListRow> = registry
        .entries()
        .iter()
        .map(|entry| {
            let store = if database_path(&entry.path).exists() {
                Store::open(&entry.path).ok()
            } else {
                None
            };
            let tickets = store.as_ref().and_then(|s| s.ticket_count().ok());
            let open_tickets = store.as_ref().and_then(|s| s.open_ticket_count().ok());
            ListRow {
                json: json!({
                    "shortcode": entry.shortcode,
                    "path": entry.path,
                    "task_dir": entry.task_dir,
                    "registered_at": entry.registered_at,
                    "tickets": tickets,
                    "open_tickets": open_tickets,
                }),
                shortcode: entry.shortcode.clone(),
                path: entry.path.display().to_string(),
                tickets,
            }
        })
        .collect();

    let markdown = if rows.is_empty() {
        "no projects registered — run `ticket init <shortcode>` in a project directory".to_string()
    } else {
        let mut table = String::from("| shortcode | path | tickets |\n| --- | --- | --- |");
        for row in &rows {
            let count = row
                .tickets
                .map(|c| c.to_string())
                .unwrap_or_else(|| "-".to_string());
            table.push_str(&format!("\n| {} | {} | {count} |", row.shortcode, row.path));
        }
        table
    };
    let data: Vec<Value> = rows.into_iter().map(|row| row.json).collect();
    Ok(Output::new(markdown, Value::Array(data)))
}

/// `project show` — the resolved project: config + counts (SPEC §6).
fn show_resolved(resolved: &ResolvedProject) -> Result<Output, TicketError> {
    let config = match read_config(&resolved.root)? {
        Some(config) => config,
        None => {
            return Err(TicketError::new(
                ErrorKind::NotFound,
                format!(
                    "the project at {} lost its {} while it was being shown",
                    resolved.root.display(),
                    config_path(&resolved.root).display()
                ),
            ))
        }
    };
    let registry = Registry::load_default()?;
    let registered_at = registry
        .find(&resolved.shortcode)
        .map(|entry| entry.registered_at.clone());
    let tickets = resolved.store.ticket_count()?;
    let themes = resolved.store.theme_count()?;
    let schema = resolved.store.schema_version()?;

    #[derive(Serialize)]
    struct ShowData {
        shortcode: String,
        name: String,
        path: PathBuf,
        task_dir: PathBuf,
        schema: u32,
        tickets: i64,
        themes: i64,
        registered_at: Option<String>,
        /// Additive (TCK-0104): the linked git worktree this resolution
        /// was redirected from — absent otherwise (the markdown view is
        /// a frozen contract and stays unchanged).
        #[serde(skip_serializing_if = "Option::is_none")]
        resolved_from_worktree: Option<PathBuf>,
    }
    let data = ShowData {
        shortcode: resolved.shortcode.clone(),
        name: config.name,
        path: resolved.root.clone(),
        task_dir: resolved.task_dir.clone(),
        schema,
        tickets,
        themes,
        registered_at: registered_at.clone(),
        resolved_from_worktree: resolved.via_worktree.clone(),
    };
    let registered_line = registered_at
        .map(|at| format!("registered: {at}"))
        .unwrap_or_else(|| "registered: no (run `ticket project register <path>`)".to_string());
    let markdown = format!(
        "# {} · {}\nname: {}\ntask_dir: {}\nschema: {schema}\ntickets: {tickets}\nthemes: \
         {themes}\n{registered_line}",
        data.shortcode,
        data.path.display(),
        data.name,
        data.task_dir.display()
    );
    Ok(Output::new(
        markdown,
        serde_json::to_value(&data).unwrap_or(Value::Null),
    ))
}

/// `project register [path]` — adopt an existing `.ticket` after validating
/// its config (SPEC §5.3). Never creates project files; a missing config
/// points at `ticket init`.
pub fn register_with(
    path: Option<&str>,
    home: &Path,
    cwd: &Path,
    registry: &mut Registry,
) -> Result<Output, TicketError> {
    let root = resolve_existing_path(path, home, cwd)?;
    let config = read_config(&root)?.ok_or_else(|| {
        TicketError::new(
            ErrorKind::NotFound,
            format!(
                "no {} found — run `ticket init <shortcode> --path {}` first",
                config_path(&root).display(),
                root.display()
            ),
        )
    })?;
    validate_shortcode(&config.shortcode)?;
    validate_task_dir_rel(&config.task_dir)?;
    let abs_task_dir = task_dir_inside_root(&root, &config.task_dir)?;

    if let Some(entry) = registry.find(&config.shortcode) {
        if entry.path != root {
            return Err(shortcode_bound_elsewhere(&config.shortcode, &root, entry));
        }
    }
    if let Some(entry) = registry.find_by_task_dir(&abs_task_dir) {
        if entry.path != root {
            return Err(task_dir_owned_elsewhere(&abs_task_dir, entry));
        }
    }

    let shortcode = config.shortcode.clone();
    registry.upsert(RegistryEntry {
        shortcode: shortcode.clone(),
        path: root.clone(),
        task_dir: abs_task_dir.clone(),
        registered_at: now_utc(),
    });
    registry.save()?;
    Ok(Output::new(
        format!(
            "registered project {shortcode} → {}\ntask_dir: {}\nregistry: {}",
            root.display(),
            abs_task_dir.display(),
            registry.path().display()
        ),
        json!({
            "shortcode": shortcode,
            "path": root,
            "task_dir": abs_task_dir,
            "registry": registry.path(),
        }),
    ))
}

/// Like [`resolve_project_path`] but for adopting an existing project:
/// the path must already exist (register never creates directories);
/// `~` is still expanded and the result canonicalized.
fn resolve_existing_path(
    path: Option<&str>,
    home: &Path,
    cwd: &Path,
) -> Result<PathBuf, TicketError> {
    let raw = path.unwrap_or(".");
    let absolute = absolutize(expand_tilde(raw, home), cwd);
    if !absolute.exists() {
        return Err(TicketError::new(
            ErrorKind::NotFound,
            format!(
                "no such directory: {} — register adopts an existing .ticket; run \
                 `ticket init <shortcode> --path {}` to create one",
                absolute.display(),
                absolute.display()
            ),
        ));
    }
    absolute.canonicalize().map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot resolve {}: {err}", absolute.display()),
        )
    })
}

/// `project unregister <TCK>` — removes the registry entry only; project
/// files on disk are never touched (SPEC §5.3).
pub fn unregister_with(shortcode: &str, registry: &mut Registry) -> Result<Output, TicketError> {
    let entry = registry
        .find(shortcode)
        .ok_or_else(|| {
            TicketError::new(
                ErrorKind::NotFound,
                format!(
                    "project {shortcode:?} is not registered; registered projects: {}",
                    summarize_entries(registry.entries())
                ),
            )
            .with_details(json!({
                "requested": shortcode,
                "registered": registry.entries(),
            }))
        })?
        .clone();
    registry.remove(shortcode);
    registry.save()?;
    Ok(Output::new(
        format!(
            "unregistered project {} (files at {} untouched)",
            entry.shortcode,
            entry.path.display()
        ),
        json!({
            "shortcode": entry.shortcode,
            "path": entry.path,
            "task_dir": entry.task_dir,
            "registry": registry.path(),
        }),
    ))
}
