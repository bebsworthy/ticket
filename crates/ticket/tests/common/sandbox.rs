//! TCK-bwvx: the one in-process engine sandbox. A [`Sandbox`] is a
//! project initialized with the injectable `init_with` inside its own
//! [`World`] (home, registry, project dir), resolved fresh per
//! [`Sandbox::resolved`] call:
//!
//! ```ignore
//! let sb = Sandbox::new();                              // TCK at <world>/p
//! let sb = Sandbox::builder().code("KITE").git().build();
//! let mut resolved = sb.resolved();
//! let id = new_ticket(&mut resolved, "First");
//! ```
//!
//! The free helpers return ids only: a suite that keeps an
//! [`Ids`](super::ids::Ids) placeholder map calls `ids.learn(&id)` itself.

use std::path::{Path, PathBuf};

use ticket::model::TicketStatus;
use ticket::project::commands::{init_with, InitRequest};
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::task::new_with;

use super::git::git;
use super::world::World;

/// The default project directory name inside the world.
const DEFAULT_DIR: &str = "p";

/// [`Sandbox::builder`]'s options (see the methods).
pub struct SandboxBuilder {
    world: Option<World>,
    code: String,
    task_dir: Option<String>,
    at: Option<PathBuf>,
    git: bool,
    id_seed: Option<u64>,
}

impl SandboxBuilder {
    /// The project shortcode (default `TCK`).
    pub fn code(mut self, code: &str) -> Self {
        self.code = code.to_string();
        self
    }

    /// The task directory, relative to the root (default `docs/tasks`).
    pub fn task_dir(mut self, rel: &str) -> Self {
        self.task_dir = Some(rel.to_string());
        self
    }

    /// The project root: a name relative to the world root, or an
    /// absolute path inside the world (default `world.dir("p")`).
    pub fn at(mut self, path: impl Into<PathBuf>) -> Self {
        self.at = Some(path.into());
        self
    }

    /// Build inside an existing world — for a root prepared before init
    /// (a copied task dir, a cloned repository).
    pub fn in_world(mut self, world: World) -> Self {
        self.world = Some(world);
        self
    }

    /// `git init -b main` with `/.ticket/` in `.gitignore`, before init.
    pub fn git(mut self) -> Self {
        self.git = true;
        self
    }

    /// Seed every [`Sandbox::resolved`] handle's id allocation
    /// (`Store::set_id_seed`): each handle draws the same id stream.
    pub fn id_seed(mut self, seed: u64) -> Self {
        self.id_seed = Some(seed);
        self
    }

    /// Create the world (unless given), the root and the project.
    pub fn build(self) -> Sandbox {
        let world = self.world.unwrap_or_default();
        let root = match self.at {
            None => world.dir(DEFAULT_DIR),
            Some(path) if path.is_relative() => world.dir(path.to_str().expect("utf8 sandbox dir")),
            Some(path) => {
                assert!(
                    world.contains(&path),
                    "sandbox root {} is outside its world",
                    path.display()
                );
                std::fs::create_dir_all(&path).expect("sandbox root");
                path
            }
        };
        if self.git {
            git(&root, &["init", "-q", "-b", "main"]);
            std::fs::write(root.join(".gitignore"), "/.ticket/\n").expect(".gitignore");
        }
        init_project(
            &world,
            &mut world.registry(),
            &self.code,
            &root,
            self.task_dir.as_deref(),
        );
        let task_dir = root.join(self.task_dir.as_deref().unwrap_or("docs/tasks"));
        Sandbox {
            world,
            root,
            task_dir,
            id_seed: self.id_seed,
        }
    }
}

/// An initialized in-process project inside its own [`World`] (see the
/// module docs). Dropping it removes everything.
pub struct Sandbox {
    world: World,
    root: PathBuf,
    task_dir: PathBuf,
    id_seed: Option<u64>,
}

impl Default for Sandbox {
    fn default() -> Self {
        Sandbox::new()
    }
}

impl Sandbox {
    pub fn builder() -> SandboxBuilder {
        SandboxBuilder {
            world: None,
            code: "TCK".to_string(),
            task_dir: None,
            at: None,
            git: false,
            id_seed: None,
        }
    }

    /// `Sandbox::builder().build()`: a `TCK` project at `<world>/p`.
    pub fn new() -> Sandbox {
        Sandbox::builder().build()
    }

    /// A fresh resolved handle (a new SQLite connection).
    pub fn resolved(&self) -> ResolvedProject {
        let resolved = resolve_at(&self.world.registry_path(), &self.root);
        if let Some(seed) = self.id_seed {
            resolved.store.set_id_seed(seed);
        }
        resolved
    }

    /// The project root as built (not canonicalized).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `<root>/<task_dir>` (not canonicalized).
    pub fn task_dir(&self) -> &Path {
        &self.task_dir
    }

    pub fn world(&self) -> &World {
        &self.world
    }
}

/// `init_with(code, root, task_dir)` with the world's home and the given
/// registry (a second clone of one project needs its own registry: the
/// shortcode is bound to one path per registry).
pub fn init_project(
    world: &World,
    registry: &mut Registry,
    code: &str,
    root: &Path,
    task_dir: Option<&str>,
) {
    init_with(
        InitRequest {
            path: Some(root.to_str().expect("utf8 project path")),
            task_dir,
            ..InitRequest::new(code)
        },
        &world.home(),
        &std::env::temp_dir(),
        registry,
    )
    .expect("init");
}

/// Resolve the project at `root` through the registry at `registry_path`.
pub fn resolve_at(registry_path: &Path, root: &Path) -> ResolvedProject {
    let registry = Registry::at(registry_path).expect("registry load");
    resolve_with(None, root, &registry).expect("resolve")
}

/// `task new <title> --status todo`; returns the id.
pub fn new_ticket(resolved: &mut ResolvedProject, title: &str) -> String {
    new_ticket_as(resolved, title, TicketStatus::Todo)
}

/// `task new <title>` in `status`; returns the id.
pub fn new_ticket_as(resolved: &mut ResolvedProject, title: &str, status: TicketStatus) -> String {
    let out = new_with(resolved, title, status, None, None).expect("task new");
    out.data["id"].as_str().expect("id").to_string()
}

/// The single `<id>-*` directory under the task dir (asserts exactly one;
/// a view husk is not the ticket's).
pub fn owned_dir(resolved: &ResolvedProject, id: &str) -> PathBuf {
    owned_dir_in(&resolved.task_dir, id)
}

/// [`owned_dir`] for a task dir given as a path (binary-driven suites).
pub fn owned_dir_in(task_dir: &Path, id: &str) -> PathBuf {
    let prefix = format!("{id}-");
    let mut names: Vec<String> = std::fs::read_dir(task_dir)
        .expect("read task dir")
        .flatten()
        .filter(|entry| {
            entry.file_name().to_string_lossy().starts_with(&prefix) && entry.path().is_dir()
        })
        // TCK-h33c: a directory git emptied keeps the git-ignored view
        // until the next regeneration sweeps it — not the ticket's.
        .filter(|entry| !ticket::mirror::is_view_husk(&entry.path()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 1, "one dir for {id}: {names:?}");
    task_dir.join(&names[0])
}

/// Recursive copy of `from` into `to` (created).
pub fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("copy_tree target");
    for entry in std::fs::read_dir(from).expect("copy_tree source").flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            // Read + write, like a git checkout — NOT `fs::copy`, which on
            // APFS clones the file and leaves its data out of the page
            // cache: perf's adopt-all would time cold disk reads (4-5x).
            let bytes = std::fs::read(entry.path()).expect("copy_tree read");
            std::fs::write(&target, bytes).expect("copy_tree write");
        }
    }
}
