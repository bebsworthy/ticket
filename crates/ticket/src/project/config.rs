//! Per-project configuration: `<root>/.ticket/config.toml` (SPEC §5.1),
//! plus the path-level validation rules init applies (SPEC §8 / TCK-0003
//! spec "Edge cases").
//!
//! `config.toml` stores `task_dir` **relative** to the project root (SPEC
//! §5.1: `task_dir = "docs/tasks"`); the registry (SPEC §5.3) stores the
//! **absolute canonical** form. The write path here is create-only: init
//! never rewrites an existing config (SPEC §8 rule 4).

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::clock::now_utc;
use crate::consts::STORAGE_SCHEMA_VERSION;
use crate::consts::{TICKET_DB_FILE, TICKET_DIR_NAME};
use crate::error::{ErrorKind, TicketError};

/// File name of the project config inside `.ticket/` (SPEC §5.1).
pub const CONFIG_FILE: &str = "config.toml";

/// Default task directory (SPEC §6: `--task-dir ./docs/tasks`).
pub const DEFAULT_TASK_DIR: &str = "docs/tasks";

/// A project's `config.toml` (SPEC §5.1), field-for-field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectConfig {
    /// Project shortcode, `[A-Z][A-Z0-9-]{1,9}` (SPEC §4.1).
    pub shortcode: String,
    /// Human-readable project name.
    pub name: String,
    /// Task directory **relative** to the project root; must resolve
    /// inside it (SPEC §5.1/Q-032).
    pub task_dir: String,
    /// Storage schema version the database was created with.
    pub version: u32,
    /// When the project was initialized (canonical timestamp format).
    pub created_at: String,
    /// The lease of an agent's claim that names none (TCK-6whs: `"4h"`);
    /// absent = no lease. Written by hand, checked when a claim needs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_ttl: Option<String>,
    /// The `[docs]` table (TCK-k59a): the project documents in the web UI.
    /// Written by hand. A table, so it stays the last field (TOML).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs: Option<DocsConfig>,
}

/// `[docs]` of `config.toml` (SPEC §5.1).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocsConfig {
    /// Git glob pathspecs of documents the tree leaves out
    /// ([`crate::docs`]). Not access control.
    #[serde(default)]
    pub exclude: Vec<String>,
}

impl ProjectConfig {
    /// Build a fresh config for a newly initialized project. `name`
    /// defaults to the project directory's basename (init has no `--name`
    /// flag; the SPEC §5.1 example value is cosmetic).
    pub fn new(shortcode: &str, task_dir: &str, root: &Path) -> Self {
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| shortcode.to_string());
        Self {
            shortcode: shortcode.to_string(),
            name,
            task_dir: task_dir.to_string(),
            version: STORAGE_SCHEMA_VERSION,
            created_at: now_utc(),
            claim_ttl: None,
            docs: None,
        }
    }

    /// Absolute task directory (canonicalized when possible; the joined
    /// form when the directory does not exist on disk).
    pub fn absolute_task_dir(&self, root: &Path) -> PathBuf {
        let joined = root.join(&self.task_dir);
        joined.canonicalize().unwrap_or(joined)
    }
}

/// `<root>/.ticket/config.toml` (single definition of the layout).
pub fn config_path(root: &Path) -> PathBuf {
    root.join(TICKET_DIR_NAME).join(CONFIG_FILE)
}

/// `<root>/.ticket/ticket.db` (layout constants live in `consts`).
pub fn database_path(root: &Path) -> PathBuf {
    root.join(TICKET_DIR_NAME).join(TICKET_DB_FILE)
}

/// Read the project config. `Ok(None)` when the file does not exist (the
/// "fresh directory" branch of the init decision table). A present but
/// unparseable file is a hard error: init must never guess past a config
/// it cannot read (SPEC §8 rule 4: fail, never mutate).
pub fn read_config(root: &Path) -> Result<Option<ProjectConfig>, TicketError> {
    let path = config_path(root);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(TicketError::new(
                ErrorKind::Io,
                format!("cannot read {}: {err}", path.display()),
            ))
        }
    };
    let config: ProjectConfig = toml::from_str(&text).map_err(|err| {
        TicketError::new(
            ErrorKind::Storage,
            format!(
                "cannot parse {}: {err} — fix the file manually or remove .ticket/ and \
                 re-run ticket init",
                path.display()
            ),
        )
    })?;
    Ok(Some(config))
}

/// Write `config.toml` **create-only**: succeeds only when the file did not
/// exist before (init never rewrites an existing config — SPEC §8). The
/// `.ticket/` parent is created if missing.
///
/// The bytes land via **temp file + atomic rename** (TCK-0031 hardening of
/// the TCK-0008 forward note): a killed init can never leave a partial
/// `config.toml` behind — readers observe no-config or whole-config, and a
/// re-run of init succeeds because the destination never came into
/// existence. The destination's pre-existence is checked (not raced with
/// `O_EXCL`): a concurrent double-init on one project is outside the
/// single-user tool's world, and the create-only *contract* (never rewrite,
/// friendly conflict error) is preserved for every sequential caller. A
/// crash before the rename strands only a `.tmp` sibling (harmless; the
/// `.ticket/` dir is runtime data).
pub fn write_config_new(root: &Path, config: &ProjectConfig) -> Result<(), TicketError> {
    let dir = root.join(TICKET_DIR_NAME);
    std::fs::create_dir_all(&dir).map_err(|err| {
        TicketError::new(
            ErrorKind::Storage,
            format!(
                "cannot create ticket directory {}: {err} — check that the path exists \
                 and is writable",
                dir.display(),
            ),
        )
    })?;
    let path = config_path(root);
    if path.exists() {
        return Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "{} already exists — init never rewrites an existing config (delete \
                 .ticket/ manually if you really want to reinitialize)",
                path.display(),
            ),
        ));
    }
    let text = toml::to_string(config).map_err(|err| {
        TicketError::new(
            ErrorKind::Storage,
            format!("cannot serialize config for {}: {err}", path.display()),
        )
    })?;
    // Same discipline as the mirror writer (SPEC §5.2): a NamedTempFile in
    // the destination directory (same filesystem) at 0644, persisted over
    // the destination — old-or-new, never partial.
    let mut builder = tempfile::Builder::new();
    builder.prefix(".tmp");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o644));
    }
    let mut temp = builder.tempfile_in(&dir).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot create a temp file in {}: {err}", dir.display()),
        )
    })?;
    use std::io::Write;
    temp.write_all(text.as_bytes()).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot write the temp file for {}: {err}", path.display()),
        )
    })?;
    // Test-only crash hook (the TCK-0010 `TICKET_TEST_POISON_MIRROR`
    // pattern, folded here by TCK-0031): with `TICKET_TEST_POISON_CONFIG`
    // set, the process aborts after the temp file is written but before
    // the rename — the exact killed-init window this rewrite exists for.
    // The abandoned `.tmp` sibling is the only artifact; the destination
    // was never created, so a re-run of init succeeds cleanly.
    if std::env::var("TICKET_TEST_POISON_CONFIG").is_ok() {
        std::process::abort();
    }
    temp.persist(&path).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot move the temp file onto {}: {err}", path.display()),
        )
    })?;
    Ok(())
}

// --- shortcode / task_dir validation ----------------------------------------

/// Enforce the shortcode charset (SPEC §4.1): `[A-Z][A-Z0-9-]{1,9}` — an
/// uppercase letter followed by 1–9 uppercase letters, digits, or hyphens
/// (total length 2–10).
pub fn validate_shortcode(code: &str) -> Result<(), TicketError> {
    let valid = {
        let mut chars = code.chars();
        matches!(chars.next(), Some('A'..='Z'))
            && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-')
            && code.len() >= 2
            && code.len() <= 10
    };
    if valid {
        Ok(())
    } else {
        Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "invalid shortcode {code:?}: must match [A-Z][A-Z0-9-]{{1,9}} \
                 (2-10 chars, starts uppercase)"
            ),
        ))
    }
}

/// Lexical validation of a **relative** `task_dir` (SPEC §5.1: "relative to
/// project path"): non-empty, not absolute, and no `..` components. Symlink
/// escapes are caught separately by [`task_dir_inside_root`], which sees
/// the real filesystem.
pub fn validate_task_dir_rel(task_dir: &str) -> Result<(), TicketError> {
    if task_dir.is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "task_dir must not be empty",
        ));
    }
    let path = Path::new(task_dir);
    if path.is_absolute() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!("task_dir must be relative to the project path, got {task_dir:?}"),
        ));
    }
    if path.components().any(|c| c == Component::ParentDir) {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "task_dir {task_dir:?} escapes the project path ('..' components are \
                 not allowed)"
            ),
        ));
    }
    Ok(())
}

/// Resolve `<root>/<task_dir>` to its absolute form, canonicalizing every
/// component that already exists on disk, and verify the result stays
/// inside the (already canonical) `root` (SPEC §5.3/Q-032: canonicalized
/// task_dir must start with canonicalized root + separator). This is what
/// catches symlink aliases pointing outside the project: an existing
/// symlink component canonicalizes to its target, and the prefix check
/// fails before anything is created. Non-existent trailing components
/// cannot be symlinks, so they are appended lexically.
pub fn task_dir_inside_root(root: &Path, task_dir: &str) -> Result<PathBuf, TicketError> {
    let mut resolved = root.to_path_buf();
    for comp in Path::new(task_dir).components() {
        match comp {
            Component::Normal(part) => {
                resolved = resolved.join(part);
                // Canonicalize existing components so symlink aliases are
                // resolved to their real targets as far as they exist.
                if let Ok(canon) = resolved.canonicalize() {
                    resolved = canon;
                }
            }
            Component::CurDir => {}
            // `..` is rejected lexically by validate_task_dir_rel; reaching
            // one here means a config file carried it — same treatment.
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "task_dir {task_dir:?} escapes the project path {}",
                        root.display()
                    ),
                ));
            }
        }
    }
    if !starts_with_component(&resolved, root) {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "task_dir {task_dir:?} resolves to {}, which is outside the project \
                 path {}",
                resolved.display(),
                root.display()
            ),
        ));
    }
    Ok(resolved)
}

/// Component-wise prefix test (`child` starts with `parent` + a separator);
/// `Path::starts_with` is already component-wise, kept explicit for the
/// "+ separator" rule in SPEC §5.3.
fn starts_with_component(child: &Path, parent: &Path) -> bool {
    child.starts_with(parent)
}

// --- path resolution helpers -------------------------------------------------

/// Expand a leading `~` (alone, or `~/…`) to `home`. Everything else is
/// returned unchanged (relative stays relative — the caller absolutizes).
/// `~user` forms are left alone deliberately (single-user tool, SPEC §8
/// only guards `~`).
pub fn expand_tilde(input: &str, home: &Path) -> PathBuf {
    if input == "~" {
        home.to_path_buf()
    } else if let Some(rest) = input.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(input)
    }
}

/// Absolutize `path` against `cwd` when relative (pure — `cwd` is injected
/// so tests never depend on the process working directory).
pub fn absolutize(path: PathBuf, cwd: &Path) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    }
}

/// Home-directory refusal (SPEC §8 rule 1): `candidate` may be the
/// pre-canonical absolute form or the canonicalized path; `home` likewise.
/// Comparing both forms catches plain `--path ~`, `~/.`, explicit home
/// strings, and symlink aliases of the home directory.
pub fn ensure_not_home(candidate: &Path, home: &Path) -> Result<(), TicketError> {
    if candidate == home {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "refusing to use the home directory {} as a Ticket project — pick a \
                 project subdirectory",
                home.display()
            ),
        ));
    }
    Ok(())
}

/// Resolve the `--path` argument (default `.`) to a canonical project root:
/// expand `~`, absolutize, refuse the home directory **before creating
/// anything**, create the directory when missing (init must be able to
/// target `--path some/new/dir`), canonicalize, and refuse again on the
/// canonical form (catches symlink aliases of the home directory).
pub fn resolve_project_path(
    input: Option<&str>,
    home: &Path,
    cwd: &Path,
) -> Result<PathBuf, TicketError> {
    let raw = input.unwrap_or(".");
    let expanded = expand_tilde(raw, home);
    let absolute = absolutize(expanded, cwd);
    ensure_not_home(&absolute, home)?;
    if !absolute.exists() {
        std::fs::create_dir_all(&absolute).map_err(|err| {
            TicketError::new(
                ErrorKind::Storage,
                format!(
                    "cannot create project directory {}: {err} — check that the parent \
                     path exists and is writable",
                    absolute.display()
                ),
            )
        })?;
    }
    let canonical = absolute.canonicalize().map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot resolve {}: {err}", absolute.display()),
        )
    })?;
    let canonical_home = home.canonicalize().map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!(
                "cannot resolve the home directory {}: {err}",
                home.display()
            ),
        )
    })?;
    ensure_not_home(&canonical, &canonical_home)?;
    Ok(canonical)
}
