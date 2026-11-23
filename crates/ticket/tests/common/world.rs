//! TCK-46ek / TCK-bwvx: the one hermetic test world. Every binary spawn
//! (CLI, `ticket serve`, `sh`, `script(1)`, git) and every in-process
//! engine sandbox lives inside a [`World`]:
//!
//! ```text
//! <root>/home/                    $HOME (created eagerly)
//! <root>/registry/projects.toml   $TICKET_REGISTRY
//! <root>/models/                  $TICKET_EMBED_MODELS_DIR (not created)
//! <root>/gitconfig                $GIT_CONFIG_GLOBAL ([`GIT_CONFIG`])
//! <root>/<name>/                  World::dir(name): projects, clones, scratch
//! <root>/.ticket-test-world       marker: path-only helpers find the world
//! ```
//!
//! [`World::command`] starts from an EMPTY environment and sets only the
//! allowlist ([`ALLOWLIST`]): nothing of the developer's shell reaches a
//! child — no `TICKET_*` (actor, project, worktree, poison hooks), no
//! `XDG_*`, no git identity, no `RUST_LOG`/`EDITOR`. A suite that needs a
//! variable opts in with an explicit `.env()`; the allowlist never widens.
//!
//! TCK-59dk: the git settings of a world live in its global config file
//! ([`GIT_CONFIG`]), so every git below a world child has them, whoever
//! spawned it: a suite's own helper, a shell script, the `ticket` binary,
//! or the `receive-pack` of a local push (git strips `-c` settings and
//! `GIT_CONFIG_COUNT` from that one, but keeps `GIT_CONFIG_GLOBAL`).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

use ticket::project::registry::Registry;

/// Every variable a [`World::command`] child sees (PATH and TMPDIR only
/// when the test process has them). The `cli_exec.rs` guard pins this.
pub const ALLOWLIST: &[&str] = &[
    "PATH",
    "TMPDIR",
    "HOME",
    "TICKET_REGISTRY",
    "TICKET_EMBED_MODELS_DIR",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_NOSYSTEM",
    "LC_ALL",
];

/// A world's global git config. No background maintenance (TCK-y2h2,
/// TCK-59dk): otherwise `git commit`, `fetch`, `merge` and a receiving
/// `push` end by spawning a detached `git maintenance run --auto`, which
/// can outlive the command and repack the repository while the test goes
/// on. Its temp files then show up in a snapshot of the repository, and a
/// `git clone` of it dies on a loose object removed under the copy.
pub const GIT_CONFIG: &str = "[maintenance]\n\tauto = false\n[gc]\n\tauto = 0\n";

/// Names [`World::dir`] refuses: they are the world's own plumbing.
const RESERVED: &[&str] = &["home", "registry", "models", "gitconfig"];

/// The marker file at every world root (TCK-bwvx): helpers that only get
/// a path (`common::git`) walk up to it to spawn inside that world.
const MARKER: &str = ".ticket-test-world";

/// A tempdir-backed hermetic world (see the module docs). Dropping it
/// removes everything under the root.
pub struct World {
    root: TempDir,
}

impl Default for World {
    fn default() -> Self {
        World::new()
    }
}

impl World {
    pub fn new() -> World {
        let root = tempfile::tempdir().expect("world tempdir");
        std::fs::create_dir_all(root.path().join("home")).expect("world home");
        std::fs::create_dir_all(root.path().join("registry")).expect("world registry dir");
        std::fs::write(root.path().join(MARKER), "").expect("world marker");
        std::fs::write(root.path().join("gitconfig"), GIT_CONFIG).expect("world gitconfig");
        World { root }
    }

    /// The world root. A spawn's default cwd; never inside a project.
    pub fn root(&self) -> &Path {
        self.root.path()
    }

    /// `$HOME` for every child (exists).
    pub fn home(&self) -> PathBuf {
        self.root.path().join("home")
    }

    /// `$TICKET_REGISTRY` for every child (the file may not exist yet).
    pub fn registry_path(&self) -> PathBuf {
        self.root.path().join("registry").join("projects.toml")
    }

    /// `$TICKET_EMBED_MODELS_DIR` for every child (not created: a suite
    /// that wants an installed model plants it).
    pub fn models_dir(&self) -> PathBuf {
        self.root.path().join("models")
    }

    /// `<root>/<name>`, created. Never under [`World::home`] (init's
    /// home-refusal guard) and never one of the reserved names.
    pub fn dir(&self, name: &str) -> PathBuf {
        assert!(
            !RESERVED.contains(&name.split('/').next().unwrap_or(name)),
            "World::dir({name:?}) collides with the world's own plumbing"
        );
        let path = self.root.path().join(name);
        std::fs::create_dir_all(&path).expect("world dir");
        path
    }

    /// The world registry, loaded (or created) in-process.
    pub fn registry(&self) -> Registry {
        Registry::at(self.registry_path()).expect("world registry")
    }

    /// A hermetic `Command` for `program`: `env_clear()` then only the
    /// [`ALLOWLIST`], cwd defaulting to the world root (so the project
    /// walk-up can never reach the dogfood checkout).
    pub fn command(&self, program: impl AsRef<OsStr>) -> Command {
        command_at(self.root.path(), program)
    }
}

/// The root of the [`World`] containing `path` (the nearest ancestor
/// holding the world marker), `None` outside every world.
pub fn world_root_of(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|dir| dir.join(MARKER).is_file())
        .map(Path::to_path_buf)
}

/// [`World::command`] for the world rooted at `root` (see
/// [`world_root_of`]): the same cleared env and allowlist.
pub fn command_at(root: &Path, program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    cmd.env_clear();
    for key in ["PATH", "TMPDIR"] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    cmd.env("HOME", root.join("home"))
        .env(
            "TICKET_REGISTRY",
            root.join("registry").join("projects.toml"),
        )
        .env("TICKET_EMBED_MODELS_DIR", root.join("models"))
        .env("GIT_CONFIG_GLOBAL", root.join("gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("LC_ALL", "C")
        .current_dir(root);
    cmd
}
