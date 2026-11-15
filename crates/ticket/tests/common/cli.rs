//! TCK-46ek: the one CLI spawner. Every binary-level suite runs `ticket`
//! through a [`World`] — `world.cli(cwd).run(args)` for new code,
//! `world.cli(cwd).cmd()` for `assert_cmd` assertion chains, and
//! `world.command(BIN)` for raw spawns (servers, kill points). The env is
//! [`World::command`]'s allowlist plus what the call opts into
//! (`.actor()`, `.env()`). `cli_exec.rs` holds the guard tests (they live
//! there, not here, so they run once rather than in every suite that
//! declares `mod common;`).

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde_json::Value;

use super::world::World;

/// The binary under test (built by cargo for integration tests). The only
/// `CARGO_BIN_EXE_ticket` outside `common/` would fail the source scan.
pub const BIN: &str = env!("CARGO_BIN_EXE_ticket");

impl World {
    /// A `ticket` invocation in `cwd`, which must be inside the world.
    pub fn cli(&self, cwd: &Path) -> Cli<'_> {
        assert!(
            self.contains(cwd),
            "cli cwd {} is outside the world {}",
            cwd.display(),
            self.root().display()
        );
        Cli {
            world: self,
            cwd: cwd.to_path_buf(),
            env: Vec::new(),
            stdin: None,
        }
    }

    /// `world.command(BIN)`: a raw hermetic `ticket` spawn (cwd = root).
    pub fn ticket(&self) -> std::process::Command {
        self.command(BIN)
    }

    /// Whether `path` is inside the world root (raw or canonical forms —
    /// macOS tempdirs live behind the `/var` → `/private/var` symlink).
    pub fn contains(&self, path: &Path) -> bool {
        if path.starts_with(self.root()) {
            return true;
        }
        match (path.canonicalize(), self.root().canonicalize()) {
            (Ok(path), Ok(root)) => path.starts_with(root),
            _ => false,
        }
    }
}

/// A pending `ticket` run (see [`World::cli`]).
pub struct Cli<'w> {
    world: &'w World,
    cwd: PathBuf,
    env: Vec<(OsString, OsString)>,
    stdin: Option<Vec<u8>>,
}

impl Cli<'_> {
    /// Run as `name` (`TICKET_ACTOR`); without it the child has no actor.
    pub fn actor(self, name: &str) -> Self {
        self.env("TICKET_ACTOR", name)
    }

    /// Explicit opt-in variable (poison hooks, `TICKET_PROJECT`, …).
    pub fn env(mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Self {
        self.env
            .push((key.as_ref().to_owned(), value.as_ref().to_owned()));
        self
    }

    /// Bytes piped to the child's stdin (default: `/dev/null`).
    pub fn stdin(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        self.stdin = Some(bytes.into());
        self
    }

    fn std_command(&self) -> std::process::Command {
        let mut cmd = self.world.command(BIN);
        cmd.current_dir(&self.cwd);
        for (key, value) in &self.env {
            cmd.env(key, value);
        }
        cmd
    }

    /// Spawn, wait, capture. Never asserts the exit code — see [`Out`].
    pub fn run<I, S>(self, args: I) -> Out
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut cmd = self.std_command();
        cmd.args(args)
            .stdin(if self.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().expect("spawn ticket");
        if let Some(bytes) = &self.stdin {
            if let Some(mut handle) = child.stdin.take() {
                // A child that exits without reading closes the pipe; the
                // exit code tells the story, not the write error.
                let _ = handle.write_all(bytes);
            }
        }
        let output = child.wait_with_output().expect("ticket run finished");
        Out {
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }

    /// The same hermetic invocation as an `assert_cmd::Command`, for
    /// suites written as `.args(..).assert().code(..).stdout(..)` chains.
    pub fn cmd(self) -> assert_cmd::Command {
        let mut cmd = assert_cmd::Command::from_std(self.std_command());
        if let Some(bytes) = self.stdin {
            cmd.write_stdin(bytes);
        }
        cmd
    }
}

/// A finished run: exit code (-1 when killed by a signal) and both
/// streams, lossily decoded.
#[derive(Debug, Clone)]
pub struct Out {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Out {
    /// Assert exit 0.
    pub fn ok(&self) -> &Self {
        self.code(0)
    }

    /// Assert exit `code`, printing both streams on mismatch.
    pub fn code(&self, code: i32) -> &Self {
        assert_eq!(
            self.code, code,
            "exit code\nstdout: {}\nstderr: {}",
            self.stdout, self.stderr
        );
        self
    }

    /// Stdout parsed as JSON (the `--json` envelope).
    pub fn json(&self) -> Value {
        serde_json::from_str(self.stdout.trim())
            .unwrap_or_else(|err| panic!("stdout is not json ({err}):\n{}", self.stdout))
    }
}
