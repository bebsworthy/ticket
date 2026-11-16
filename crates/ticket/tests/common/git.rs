//! TCK-bwvx: the one git runner for test repositories. Every call spawns
//! through the [`World`](super::world::World) that contains `dir`
//! ([`command_at`]: cleared env, `GIT_CONFIG_GLOBAL=/dev/null`,
//! `GIT_CONFIG_NOSYSTEM=1`, the world's `HOME`/`TICKET_*`) plus a fixed
//! author and committer — nothing of the developer's git config or
//! identity reaches the repository. A `dir` outside every world panics.
//!
//! TCK-y2h2: every call also runs with `maintenance.auto=false` and
//! `gc.auto=0`. Otherwise `git commit` (and fetch/merge) ends by spawning
//! a detached `git maintenance run --auto` that can outlive the command
//! and repack in the background — its `pack/.tmp-*`, `pack/tmp_*` and
//! `objects/bitmap-ref-tips_*` temp files then show up in a test's
//! later snapshot of the repository as writes nobody under test made.

use std::collections::HashMap;
use std::path::Path;
use std::process::Output;
use std::sync::{Mutex, OnceLock, PoisonError};

use super::world::{command_at, world_root_of, World};

/// `git <args>` in `dir`, whatever the exit status.
pub fn git_raw(dir: &Path, args: &[&str]) -> Output {
    let root = world_root_of(dir)
        .unwrap_or_else(|| panic!("git in {} — outside every test World", dir.display()));
    command_at(&root, "git")
        .current_dir(dir)
        .args(["-c", "maintenance.auto=false", "-c", "gc.auto=0"])
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .expect("git")
}

/// `git <args>` in `dir`, asserting success; returns stdout.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_raw(dir, args);
    assert!(
        out.status.success(),
        "git {args:?}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf8 git output")
}

/// Stage everything and commit (an empty tree change still commits).
pub fn commit_all(dir: &Path, message: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "--allow-empty", "-m", message]);
}

/// Fetch `origin` and merge its `main`; returns whether git reported a
/// conflict.
pub fn pull(dir: &Path) -> bool {
    git(dir, &["fetch", "-q", "origin"]);
    !git_raw(dir, &["merge", "-q", "--no-edit", "origin/main"])
        .status
        .success()
}

/// Whether the calling test may use git ([`require_tool`]`("git")`).
pub fn require_git() -> bool {
    require_tool("git")
}

/// Whether the calling test may use the external `tool` (probed once per
/// binary with `tool --version` on the World's PATH). A missing tool is a
/// broken test environment (CI always has git and python3), so this
/// panics — unless `TICKET_TEST_SKIP_<TOOL>=1` (e.g.
/// `TICKET_TEST_SKIP_GIT=1`), when it prints `skipping: …` to stderr and
/// returns `false`; the caller then returns early. Never a silent pass.
pub fn require_tool(tool: &str) -> bool {
    static AVAILABLE: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let available = *AVAILABLE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(tool.to_string())
        .or_insert_with(|| {
            World::new()
                .command(tool)
                .arg("--version")
                .output()
                .is_ok_and(|out| out.status.success())
        });
    if available {
        return true;
    }
    let skip_env = format!("TICKET_TEST_SKIP_{}", tool.to_ascii_uppercase());
    if std::env::var(&skip_env).as_deref() == Ok("1") {
        eprintln!("skipping: this test needs `{tool}`, not found on PATH ({skip_env}=1)");
        return false;
    }
    panic!("`{tool}` not found on PATH — install it, or set {skip_env}=1 to skip the tests that need it");
}
