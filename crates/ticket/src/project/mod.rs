//! Project lifecycle (TCK-0003): `ticket init` with the SPEC §8
//! idempotency rules, the global registry at
//! `~/.config/ticket/projects.toml` (SPEC §5.3), and the project
//! resolution every other command builds on (`--project` /
//! `TICKET_PROJECT` → registry; CWD walk-up to the nearest
//! `.ticket/config.toml`, redirected from a linked git worktree to the
//! main checkout's project — TCK-0104, [`worktree`]), and the managed
//! `.gitattributes` block init maintains (TCK-0130, [`gitattributes`]),
//! the `.ticket/.gitignore` block that keeps the database out of git
//! (TCK-7ev9, [`gitignore`]; both on [`managed_block`]) plus the per-clone
//! `ticket.md` merge-driver registration (TCK-0135, [`git_driver`]).
//!
//! Testability rules (journal pointers): the registry path, home
//! directory, and working directory are **injected** everywhere below the
//! thin `cmd_*` wrappers — tests never touch the real home registry and
//! never mutate process-global state. Binary-level tests inject the
//! registry through the `$TICKET_REGISTRY` override (child-process env,
//! parallel-safe).

pub mod commands;
pub mod config;
pub mod git_driver;
pub mod git_state;
pub mod gitattributes;
pub mod gitignore;
pub mod managed_block;
pub mod registry;
pub mod resolution;
pub mod worktree;

use std::path::PathBuf;

use crate::error::{ErrorKind, TicketError};

/// The user's home directory (`$HOME` on unix). An error when unresolvable
/// — the init home-refusal guard (SPEC §8 rule 1) cannot run without it,
/// and silently skipping the guard would be worse than failing.
pub fn home_dir() -> Result<PathBuf, TicketError> {
    match std::env::var_os("HOME").filter(|home| !home.is_empty()) {
        Some(home) => Ok(PathBuf::from(home)),
        None => Err(TicketError::new(
            ErrorKind::Invalid,
            "cannot determine the home directory ($HOME is unset) — pass an explicit \
             --path",
        )),
    }
}
