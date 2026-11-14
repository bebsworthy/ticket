//! `ticket init`'s registration of the `ticket.md` merge driver (TCK-0135,
//! SPEC §8): `merge.ticket.name` and `merge.ticket.driver` in the LOCAL git
//! config of the repository containing the project. `.git/config` is never
//! committed, so every clone runs `ticket init` once (the same re-run that
//! installs the `.gitattributes` block); without it git's own text merge
//! applies and stays correct.
//!
//! - Only inside a git work tree (`git rev-parse --is-inside-work-tree`);
//!   anywhere else the step is skipped with a note, never an error.
//! - Through `git config` (spawned by [`crate::mirror::git::run_at_root`]),
//!   not a hand-written config writer: quoting, includes and linked
//!   worktrees (`--local` writes the common config) are git's business.
//! - The `merge.ticket` namespace is ours: a value that differs from the
//!   current one is overwritten (re-running init after the binary moved
//!   repoints it).
//! - The driver command names the ABSOLUTE path of the running binary
//!   (`~/.cargo/bin` is not on the PATH of non-interactive shells), guarded
//!   by `[ -x … ]`: a binary that disappeared degrades to `git merge-file`
//!   instead of exit 127, which git would read as a conflict with OURS
//!   silently kept.

//! - Only the real binary registers itself: `main()` calls
//!   [`declare_binary`] before dispatch. An in-process caller (the
//!   `init_with` core driven by tests) has no binary to name — its
//!   `current_exe` is a test harness, which git would run as the driver
//!   and which would "merge" by keeping OURS — so it skips.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::mirror::git::run_at_root;

/// The running `ticket` binary, declared by `main()` ([`declare_binary`]).
static BINARY: OnceLock<PathBuf> = OnceLock::new();

/// Declare the running process as the `ticket` binary (called once by
/// `main()`): the path `ticket init` registers as the merge driver.
pub fn declare_binary() {
    if let Ok(exe) = std::env::current_exe().and_then(|exe| exe.canonicalize()) {
        let _ = BINARY.set(exe);
    }
}

/// `merge.ticket.name`.
pub const DRIVER_NAME: &str = "ticket field-level merge (TCK-0135)";

/// What [`register_merge_driver`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverOutcome {
    /// Neither key existed; both written.
    Registered,
    /// At least one key differed and was rewritten.
    Updated,
    /// Both keys already carried the current values.
    Present,
    /// Not inside a git work tree (or git is not installed).
    Skipped,
    /// Not running as the `ticket` binary (an in-process caller).
    NoBinary,
}

impl DriverOutcome {
    /// The init output word.
    pub fn status(self) -> &'static str {
        match self {
            DriverOutcome::Registered => "registered",
            DriverOutcome::Updated => "updated",
            DriverOutcome::Present => "present",
            DriverOutcome::Skipped | DriverOutcome::NoBinary => "skipped",
        }
    }

    /// The init markdown line.
    pub fn line(self) -> String {
        match self {
            DriverOutcome::Skipped => "merge driver: skipped (not a git repository)".to_string(),
            DriverOutcome::NoBinary => {
                "merge driver: skipped (not running as the ticket binary)".to_string()
            }
            other => format!("merge driver: {}", other.status()),
        }
    }
}

/// The `merge.ticket.driver` value for the binary at `exe` (see the module
/// docs). git expands `%O %A %B %L %P` (shell-quoted) and runs the value
/// through `sh`.
pub fn driver_command(exe: &Path) -> String {
    let exe = exe.to_string_lossy().replace('\'', r"'\''");
    format!(
        "exe='{exe}'; if [ -x \"$exe\" ]; then \"$exe\" merge-file %O %A %B --marker-size %L \
         --path %P; else git merge-file --marker-size=%L %A %O %B; fi"
    )
}

/// Register the driver for the repository containing `root` (see the
/// module docs). Failures of git itself are reported as an error only
/// when the repository exists but `git config` refuses the write.
pub fn register_merge_driver(root: &Path) -> Result<DriverOutcome, crate::error::TicketError> {
    match BINARY.get() {
        Some(exe) => register_with(root, &driver_command(exe)),
        None => Ok(DriverOutcome::NoBinary),
    }
}

/// [`register_merge_driver`] with an explicit driver value (tests).
pub fn register_with(
    root: &Path,
    driver: &str,
) -> Result<DriverOutcome, crate::error::TicketError> {
    match run_at_root(root, ["rev-parse", "--is-inside-work-tree"]) {
        Ok(out) if out.success() && out.stdout.trim() == "true" => {}
        // Not a repository, a bare one, or no git at all: skip.
        _ => return Ok(DriverOutcome::Skipped),
    }
    let wanted = [
        ("merge.ticket.name", DRIVER_NAME),
        ("merge.ticket.driver", driver),
    ];
    let mut existing = 0;
    let mut changed = 0;
    for (key, value) in wanted {
        let current = run_at_root(root, ["config", "--local", "--get", key])?;
        let current = current
            .success()
            .then(|| current.stdout.trim_end_matches('\n').to_string());
        if current.is_some() {
            existing += 1;
        }
        if current.as_deref() == Some(value) {
            continue;
        }
        let out = run_at_root(root, ["config", "--local", key, value])?;
        if !out.success() {
            return Err(crate::error::TicketError::new(
                crate::error::ErrorKind::Io,
                format!(
                    "git config --local {key} failed in {}: {}",
                    root.display(),
                    out.stderr.trim()
                ),
            ));
        }
        changed += 1;
    }
    Ok(match (existing, changed) {
        (_, 0) => DriverOutcome::Present,
        (0, _) => DriverOutcome::Registered,
        _ => DriverOutcome::Updated,
    })
}
