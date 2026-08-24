//! The global project registry (SPEC §5.3): `~/.config/ticket/projects.toml`
//! — a single documented location, also on macOS.
//!
//! Design (TCK-0003): the registry path is **injectable** — [`Registry::at`]
//! takes an explicit path (tests point it at a tempdir and never touch the
//! real home), while [`Registry::default`] resolves the real location via
//! [`Registry::default_path`] (`$TICKET_REGISTRY` override — child-process
//! env for binary-level tests — else `~/.config/ticket/projects.toml`).
//! Serialization uses the plain `toml` crate (v1 form accepted by the spec:
//! comments-preservation via `toml_edit` is a later option).
//!
//! Enforced invariants: shortcodes are globally unique ([`Registry::upsert`]
//! is keyed on shortcode — callers pre-check conflicts to produce precise
//! error messages); `path` and `task_dir` are stored absolute and canonical.
//!
//! Concurrency (TCK-0003 Run 3): several agent shells can init/register/
//! unregister projects at the same time. A handle is loaded once, mutated
//! through [`Registry::upsert`]/[`Registry::remove`] (each mutation is
//! recorded), and [`Registry::save`] takes an exclusive `flock` on a
//! `<registry>.lock` sidecar, **reloads the latest on-disk state, and
//! replays this handle's recorded mutations onto it** — so concurrent
//! writers merge instead of clobbering each other's entries (verifier Run 2
//! finding 1: whole-snapshot saves silently dropped concurrently registered
//! projects). The file write itself stays atomic (temp + rename), and the
//! advisory lock is released by the kernel on process death, so a crashed
//! writer cannot wedge the registry.

use std::fs::File;
use std::path::{Path, PathBuf};

use fs2::FileExt;
use serde::{Deserialize, Serialize};

use crate::error::{ErrorKind, TicketError};

/// One `[[project]]` entry (SPEC §5.3), field-for-field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryEntry {
    /// Project shortcode (globally unique in the registry).
    pub shortcode: String,
    /// Absolute canonical path of the project root.
    pub path: PathBuf,
    /// Absolute canonical path of the task directory (always inside `path`).
    pub task_dir: PathBuf,
    /// When the entry was (last) registered, canonical timestamp format.
    pub registered_at: String,
}

/// On-disk shape: a file of `[[project]]` array-of-table entries.
#[derive(Debug, Default, Serialize, Deserialize)]
struct RegistryFile {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    project: Vec<RegistryEntry>,
}

/// One registry mutation recorded when [`Registry::upsert`] /
/// [`Registry::remove`] runs, and replayed onto the **latest on-disk
/// state** inside [`Registry::save`] — the half of the concurrency fix
/// that keeps concurrently registered projects from clobbering each other
/// (TCK-0003 Run 3, verifier Run 2 finding 1).
#[derive(Debug, Clone)]
enum Mutation {
    /// Insert/replace the entry for its shortcode. On a same-shortcode
    /// collision with the on-disk state this caller's entry wins — callers
    /// pre-check the cross-path conflict rules before upserting, so a
    /// collision here means a benign re-register or `--force-register`
    /// refresh of the same project.
    Upsert(RegistryEntry),
    /// Drop the entry for a shortcode (`unregister`'s intent must survive
    /// a concurrent writer re-saving the old snapshot).
    Remove(String),
}

/// The loaded registry. Owned copy of the entries; [`Registry::save`]
/// merges this handle's recorded mutations into the latest on-disk state
/// under the registry lock and writes the result atomically (temp file +
/// rename, so a crash mid-save never leaves a half-written registry).
#[derive(Debug, Clone)]
pub struct Registry {
    path: PathBuf,
    entries: Vec<RegistryEntry>,
    /// Mutations since load, replayed onto the reloaded on-disk state by
    /// the next [`Registry::save`].
    mutations: Vec<Mutation>,
}

impl Registry {
    /// Load the registry from an explicit (injected) path. A missing file
    /// is an empty registry; a present but unparseable file is a hard
    /// error naming the path.
    pub fn at(path: impl Into<PathBuf>) -> Result<Self, TicketError> {
        let path = path.into();
        let entries = read_entries(&path)?;
        Ok(Self {
            path,
            entries,
            mutations: Vec::new(),
        })
    }

    /// The registry file location (pure form, injectable for tests):
    /// `override` (the `$TICKET_REGISTRY` automation/testing hook) when
    /// set, else `<home>/.config/ticket/projects.toml` (SPEC §5.3).
    pub fn path_with(home: &Path, override_path: Option<&Path>) -> PathBuf {
        match override_path {
            Some(path) => path.to_path_buf(),
            None => home.join(".config").join("ticket").join("projects.toml"),
        }
    }

    /// The real registry file location for this process.
    pub fn default_path() -> Result<PathBuf, TicketError> {
        let home = crate::project::home_dir()?;
        let override_path = std::env::var_os("TICKET_REGISTRY").map(PathBuf::from);
        Ok(Self::path_with(&home, override_path.as_deref()))
    }

    /// Load the registry from its default location (see [`Self::at`] for
    /// the injection point used by tests).
    pub fn load_default() -> Result<Self, TicketError> {
        Self::at(Self::default_path()?)
    }

    /// The file this registry was loaded from / will be saved to.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// All entries, in file order.
    pub fn entries(&self) -> &[RegistryEntry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Find the entry for a shortcode.
    pub fn find(&self, shortcode: &str) -> Option<&RegistryEntry> {
        self.entries.iter().find(|e| e.shortcode == shortcode)
    }

    /// Find the entry registered for a project path (canonical compare).
    pub fn find_by_path(&self, path: &Path) -> Option<&RegistryEntry> {
        self.entries.iter().find(|e| e.path == path)
    }

    /// Find the entry owning a task directory (canonical compare) — this
    /// is what catches two projects aliasing one task directory.
    pub fn find_by_task_dir(&self, task_dir: &Path) -> Option<&RegistryEntry> {
        self.entries.iter().find(|e| e.task_dir == task_dir)
    }

    /// Insert or replace the entry for `entry.shortcode` (unique-key
    /// upsert; callers pre-check cross-path conflicts for precise errors).
    /// The mutation is recorded and replayed onto the latest on-disk state
    /// by the next [`Registry::save`].
    pub fn upsert(&mut self, entry: RegistryEntry) {
        self.mutations.push(Mutation::Upsert(entry.clone()));
        match self
            .entries
            .iter_mut()
            .find(|e| e.shortcode == entry.shortcode)
        {
            Some(slot) => *slot = entry,
            None => self.entries.push(entry),
        }
    }

    /// Remove the entry for `shortcode`; `false` when it was not there.
    /// The removal is recorded and replayed onto the latest on-disk state
    /// by the next [`Registry::save`].
    pub fn remove(&mut self, shortcode: &str) -> bool {
        self.mutations.push(Mutation::Remove(shortcode.to_string()));
        let before = self.entries.len();
        self.entries.retain(|e| e.shortcode != shortcode);
        before != self.entries.len()
    }

    /// Persist this handle's changes, **merging** with anything other
    /// processes wrote since it was loaded (TCK-0003 Run 3, verifier Run 2
    /// finding 1: the previous whole-snapshot save made two concurrent
    /// `init`s of *different* projects both report success while only one
    /// registration survived).
    ///
    /// Serialized by an exclusive advisory `flock` on `<registry>.lock`:
    /// reload the latest on-disk entries, replay this handle's recorded
    /// mutations onto them (different shortcodes all survive; a
    /// same-shortcode collision applies this caller's intent — the
    /// conflict rules were pre-checked by the caller), then replace the
    /// file atomically (temp + rename) — all inside the lock, so the next
    /// writer's reload always observes this save. The lock is released on
    /// process death by the kernel; no stale-lock cleanup exists or is
    /// needed.
    pub fn save(&mut self) -> Result<(), TicketError> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| {
                TicketError::new(
                    ErrorKind::Storage,
                    format!(
                        "cannot create registry directory {}: {err}",
                        parent.display()
                    ),
                )
            })?;
        }
        let lock_path = lock_path(&self.path);
        let lock = File::create(&lock_path).map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!(
                    "cannot open the registry lock {}: {err}",
                    lock_path.display()
                ),
            )
        })?;
        lock.lock_exclusive().map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!(
                    "cannot lock the project registry {}: {err}",
                    self.path.display()
                ),
            )
        })?;
        // Merge and write while holding the lock; dropping the file handle
        // releases the flock (the write must happen inside the lock so the
        // next writer's reload observes it).
        let merged = self.save_locked();
        drop(lock);
        merged
    }

    /// Reload-merge-write, run under the registry lock (see [`Self::save`]).
    fn save_locked(&mut self) -> Result<(), TicketError> {
        let mut entries = read_entries(&self.path)?;
        for mutation in &self.mutations {
            match mutation {
                Mutation::Upsert(entry) => {
                    match entries.iter_mut().find(|e| e.shortcode == entry.shortcode) {
                        Some(slot) => *slot = entry.clone(),
                        None => entries.push(entry.clone()),
                    }
                }
                Mutation::Remove(shortcode) => {
                    entries.retain(|e| &e.shortcode != shortcode);
                }
            }
        }
        write_registry_file(&self.path, &entries)?;
        self.entries = entries;
        self.mutations.clear();
        Ok(())
    }
}

/// Parse the registry at `path`: a missing file is an empty registry; a
/// present but unparseable file is a hard error naming the path.
fn read_entries(path: &Path) -> Result<Vec<RegistryEntry>, TicketError> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let file: RegistryFile = toml::from_str(&text).map_err(|err| {
                TicketError::new(
                    ErrorKind::Storage,
                    format!(
                        "cannot parse the project registry {}: {err} — fix or remove \
                         the file",
                        path.display()
                    ),
                )
            })?;
            Ok(file.project)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(TicketError::new(
            ErrorKind::Io,
            format!("cannot read the project registry {}: {err}", path.display()),
        )),
    }
}

/// Serialize `entries` and atomically replace the registry at `path`
/// (sibling temp file + rename in the same directory).
fn write_registry_file(path: &Path, entries: &[RegistryEntry]) -> Result<(), TicketError> {
    let text = toml::to_string(&RegistryFile {
        project: entries.to_vec(),
    })
    .map_err(|err| {
        TicketError::new(
            ErrorKind::Storage,
            format!("cannot serialize the project registry: {err}"),
        )
    })?;
    let tmp = path.with_extension(format!("toml.tmp{}", std::process::id()));
    std::fs::write(&tmp, text).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot write {}: {err}", tmp.display()),
        )
    })?;
    std::fs::rename(&tmp, path).map_err(|err| {
        let _ = std::fs::remove_file(&tmp);
        TicketError::new(
            ErrorKind::Io,
            format!("cannot replace the registry at {}: {err}", path.display()),
        )
    })
}

/// The exclusive-lock sidecar: `<registry>.lock` (e.g.
/// `projects.toml.lock`). Created empty on first use and left in place —
/// flock semantics drop it automatically when the owning process dies.
fn lock_path(registry: &Path) -> PathBuf {
    let mut name = registry.as_os_str().to_os_string();
    name.push(".lock");
    PathBuf::from(name)
}

/// Compact "registered projects" listing for error messages:
/// `TCK (/a/path), PRJ (/b/path)` — appended to resolution failures so the
/// agent sees the candidates without a second command (SPEC §5.3).
pub fn summarize_entries(entries: &[RegistryEntry]) -> String {
    if entries.is_empty() {
        "none".to_string()
    } else {
        entries
            .iter()
            .map(|e| format!("{} ({})", e.shortcode, e.path.display()))
            .collect::<Vec<_>>()
            .join(", ")
    }
}
