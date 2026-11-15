//! TCK-bwvx: the one git runner for test repositories. Every call spawns
//! through the [`World`](super::world::World) that contains `dir`
//! ([`command_at`]: cleared env, `GIT_CONFIG_GLOBAL=/dev/null`,
//! `GIT_CONFIG_NOSYSTEM=1`, the world's `HOME`/`TICKET_*`) plus a fixed
//! author and committer — nothing of the developer's git config or
//! identity reaches the repository. A `dir` outside every world panics.

use std::path::Path;
use std::process::Output;
use std::sync::OnceLock;

use super::world::{command_at, world_root_of, World};

/// Opt-out for a machine without git: [`require_git`] then skips instead
/// of failing.
pub const SKIP_GIT_ENV: &str = "TICKET_TEST_SKIP_GIT";

/// `git <args>` in `dir`, whatever the exit status.
pub fn git_raw(dir: &Path, args: &[&str]) -> Output {
    let root = world_root_of(dir)
        .unwrap_or_else(|| panic!("git in {} — outside every test World", dir.display()));
    command_at(&root, "git")
        .current_dir(dir)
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

/// Whether the calling test may use git. A missing git is a broken test
/// environment (CI always has it), so this panics — unless
/// `TICKET_TEST_SKIP_GIT=1`, when it returns `false` and the caller
/// returns early.
pub fn require_git() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    let available = *AVAILABLE.get_or_init(|| {
        World::new()
            .command("git")
            .arg("--version")
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false)
    });
    if available {
        return true;
    }
    if std::env::var(SKIP_GIT_ENV).as_deref() == Ok("1") {
        eprintln!("skipping: `git` not found on PATH ({SKIP_GIT_ENV}=1)");
        return false;
    }
    panic!("`git` not found on PATH — install it, or set {SKIP_GIT_ENV}=1 to skip git tests");
}
