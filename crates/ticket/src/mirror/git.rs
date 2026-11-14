//! The one way to spawn git (TCK-0136).
//!
//! [`run`] holds the mirror lock ([`super::lock`]) for the whole command,
//! runs git in the project root with `stdin` closed and `LC_ALL=C` (so its
//! stderr is matchable), and treats a failure as **index contention** when
//! stderr names `index.lock` or `<gitdir>/index.lock` exists. Contention
//! retries on a 25 ms → 400 ms backoff for up to [`GIT_INDEX_LOCK_WAIT`] —
//! long enough to ride out a user's own `git commit`/`status` in the
//! checkout, which the mirror lock cannot see — and then fails with a
//! `Conflict` naming the lock file. A leftover `index.lock` is never
//! deleted (git's own guidance: only a human knows no git is running).
//!
//! Directory renames do NOT go through git (TCK-0136: plain atomic
//! renames; git's similarity-based rename detection pairs the paths at
//! `git add -A`/commit time). The callers are the per-repo migration
//! commit (TCK-0128) and `ticket init`'s `git config` registration of the
//! merge driver (TCK-0135, [`run_at_root`]: init has no open store).
//!
//! The one exception to "under the lock, with contention retry" is
//! [`run_plain`], used only by the merge driver (`ticket merge-file`,
//! TCK-0135) for `git merge-file`: it runs INSIDE a git merge — git itself
//! holds `index.lock` for the whole merge, so the contention heuristic
//! would misfire — and it has no project (no store, no mirror lock).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use crate::consts::GIT_INDEX_LOCK_WAIT;
use crate::error::{ErrorKind, TicketError};
use crate::project::resolution::ResolvedProject;
use crate::project::worktree;

const BACKOFF_START: Duration = Duration::from_millis(25);
const BACKOFF_MAX: Duration = Duration::from_millis(400);

/// A finished git command. A non-contention failure is returned as an
/// outcome (the caller decides what a non-zero exit means); only launch
/// failures and exhausted index contention are errors.
#[derive(Debug, Clone)]
pub struct GitOutcome {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

impl GitOutcome {
    pub fn success(&self) -> bool {
        self.status.success()
    }
}

/// Run `git <args>` in `resolved.root` under the mirror lock, retrying
/// index contention (see the module docs).
pub fn run<I, S>(resolved: &ResolvedProject, args: I) -> Result<GitOutcome, TicketError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let args: Vec<OsString> = args
        .into_iter()
        .map(|arg| arg.as_ref().to_os_string())
        .collect();
    let _lock = super::lock::acquire(resolved)?;
    run_in(&resolved.root, &args, GIT_INDEX_LOCK_WAIT)
}

/// [`run`] for a project root without an open store (TCK-0135: `ticket
/// init`). Same lock, same retry policy.
pub fn run_at_root<I, S>(root: &Path, args: I) -> Result<GitOutcome, TicketError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let args: Vec<OsString> = args
        .into_iter()
        .map(|arg| arg.as_ref().to_os_string())
        .collect();
    let _lock = super::lock::acquire_root(root)?;
    run_in(root, &args, GIT_INDEX_LOCK_WAIT)
}

/// Run `git <args>` in `cwd` once: no mirror lock, no contention retry
/// (see the module docs — the merge driver only).
pub fn run_plain<I, S>(cwd: &Path, args: I) -> Result<GitOutcome, TicketError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = Command::new("git")
        .current_dir(cwd)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot launch git in {}: {err}", cwd.display()),
            )
        })?;
    Ok(GitOutcome {
        status: output.status,
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// The lock-free core of [`run`] with an explicit contention budget.
pub(crate) fn run_in(
    root: &Path,
    args: &[OsString],
    wait: Duration,
) -> Result<GitOutcome, TicketError> {
    let index_lock = index_lock_path(root);
    let start = Instant::now();
    let mut backoff = BACKOFF_START;
    loop {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()
            .map_err(|err| {
                TicketError::new(
                    ErrorKind::Io,
                    format!("cannot launch git in {}: {err}", root.display()),
                )
            })?;
        let outcome = GitOutcome {
            status: output.status,
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        };
        if outcome.success() {
            return Ok(outcome);
        }
        let contended = outcome.stderr.contains("index.lock")
            || index_lock.as_ref().is_some_and(|path| path.exists());
        if !contended {
            return Ok(outcome);
        }
        let waited = start.elapsed();
        if waited >= wait {
            let lock = index_lock
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "index.lock".to_string());
            let shown: Vec<String> = args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            return Err(TicketError::new(
                ErrorKind::Conflict,
                format!(
                    "git {} could not take {lock} within {} s — another git process is using \
                     this checkout's index; retry when it finishes (if no git is running, the \
                     file is stale: remove it yourself — ticket never deletes it)",
                    shown.join(" "),
                    wait.as_secs_f32()
                ),
            )
            .with_details(serde_json::json!({
                "index_lock": lock,
                "args": shown,
                "stderr": outcome.stderr.trim(),
            })));
        }
        std::thread::sleep(backoff.min(wait - waited));
        backoff = (backoff * 2).min(BACKOFF_MAX);
    }
}

/// `<gitdir>/index.lock` of the checkout at `root` (`None` outside git).
fn index_lock_path(root: &Path) -> Option<PathBuf> {
    worktree::git_dirs(root).map(|dirs| dirs.gitdir.join("index.lock"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git_available() -> bool {
        Command::new("git")
            .arg("--version")
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false)
    }

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        let out =
            run_in(dir.path(), &["init".into(), "-q".into()], Duration::ZERO).expect("git init");
        assert!(out.success(), "{}", out.stderr);
        std::fs::write(dir.path().join("a.txt"), "a\n").expect("write");
        dir
    }

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn a_plain_failure_is_an_outcome_not_an_error() {
        if !git_available() {
            return;
        }
        let dir = repo();
        let out = run_in(
            dir.path(),
            &os(&["rev-parse", "--verify", "nope"]),
            Duration::ZERO,
        )
        .expect("outcome");
        assert!(!out.success());
    }

    #[test]
    fn index_contention_fails_with_a_conflict_and_keeps_the_lock_file() {
        if !git_available() {
            return;
        }
        let dir = repo();
        let lock = dir.path().join(".git/index.lock");
        std::fs::write(&lock, "").expect("fake index.lock");
        let started = Instant::now();
        let err = run_in(
            dir.path(),
            &os(&["add", "a.txt"]),
            Duration::from_millis(150),
        )
        .expect_err("contention outlasts the budget");
        assert!(started.elapsed() >= Duration::from_millis(150));
        assert_eq!(err.kind, ErrorKind::Conflict);
        assert!(err.message.contains("index.lock"), "{}", err.message);
        assert!(lock.exists(), "a leftover index.lock is never deleted");
    }

    #[test]
    fn index_contention_retries_until_the_lock_clears() {
        if !git_available() {
            return;
        }
        let dir = repo();
        let lock = dir.path().join(".git/index.lock");
        std::fs::write(&lock, "").expect("fake index.lock");
        let remover = {
            let lock = lock.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(120));
                std::fs::remove_file(lock).expect("clear");
            })
        };
        let out =
            run_in(dir.path(), &os(&["add", "a.txt"]), Duration::from_secs(5)).expect("retried");
        remover.join().expect("join");
        assert!(out.success(), "{}", out.stderr);
    }
}
