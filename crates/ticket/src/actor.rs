//! Actor identity (TCK-0137, SPEC §4.1): who made a write.
//!
//! **Resolution order:** `TICKET_ACTOR` (trimmed; empty = unset), else
//! `git config --get user.name` run in the project root (through
//! [`crate::mirror::git::run`], the one way to spawn git), else none. Inside
//! a linked git worktree with no `TICKET_ACTOR`, the git name is suffixed
//! with the worktree directory's name — `Ada (wt-auth)` — so agents in
//! sibling worktrees of one repository read as different actors.
//!
//! **Never an error to be unknown:** a missing git, no repository, no
//! `user.name` all resolve to `None` (recorded as null). Only an INVALID
//! `TICKET_ACTOR` fails the mutation that needs it ([`ErrorKind::Invalid`],
//! exit 1); `claim`/`unclaim` additionally require an identity
//! ([`require`]).
//!
//! **Cost:** the git lookup is a subprocess, so it runs only on mutation
//! paths (no read path resolves an actor) and is cached per project root
//! for the life of the process — the server pays once per project. A
//! subprocess rather than a config-file reader because `user.name` can come
//! from system, XDG, `~/.gitconfig`, `GIT_CONFIG_GLOBAL`, `include` /
//! `includeIf "gitdir:"` and the repository's own config; a hand parser
//! would get `includeIf` wrong.
//!
//! **Validation** ([`validate`]): one line, no control characters, at most
//! [`ACTOR_MAX_CHARS`] characters, not blank. The assignee field shares it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use crate::error::{ErrorKind, TicketError};
use crate::project::resolution::ResolvedProject;

/// The environment override.
pub const ACTOR_ENV: &str = "TICKET_ACTOR";

/// The longest accepted actor / assignee, in characters.
pub const ACTOR_MAX_CHARS: usize = 100;

/// Where a [`ResolvedProject`] takes its actor from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActorSource {
    /// The process: `TICKET_ACTOR`, else git (the CLI and the server).
    Process,
    /// A fixed identity — the in-process test seam (`resolve_with`
    /// injects `Fixed(None)`: no environment, no git).
    Fixed(Option<String>),
}

/// Check one actor / assignee value: non-blank, one line, no control
/// characters, at most [`ACTOR_MAX_CHARS`] characters. `what` names the
/// value in the message (`TICKET_ACTOR`, `assignee`).
pub fn validate(what: &str, value: &str) -> Result<(), TicketError> {
    if value.trim().is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!("{what} cannot be blank"),
        ));
    }
    if value.trim() != value {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!("{what} {value:?} has leading or trailing whitespace"),
        ));
    }
    if let Some(ch) = value.chars().find(|ch| ch.is_control()) {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "{what} {value:?} contains a control character (U+{:04X}) — one line of \
                 printable text",
                u32::from(ch)
            ),
        ));
    }
    let chars = value.chars().count();
    if chars > ACTOR_MAX_CHARS {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!("{what} is {chars} characters long — at most {ACTOR_MAX_CHARS}"),
        ));
    }
    Ok(())
}

/// Resolve the actor for `resolved` (see the module docs).
pub fn resolve(resolved: &ResolvedProject) -> Result<Option<String>, TicketError> {
    match &resolved.actor {
        ActorSource::Fixed(actor) => Ok(actor.clone()),
        ActorSource::Process => {
            if let Some(value) = env_actor()? {
                return Ok(Some(value));
            }
            Ok(git_actor(resolved))
        }
    }
}

/// [`resolve`] for the ops that need an identity (`claim`, `unclaim`).
pub fn require(resolved: &ResolvedProject) -> Result<String, TicketError> {
    resolve(resolved)?.ok_or_else(|| {
        TicketError::new(
            ErrorKind::Invalid,
            format!(
                "no actor identity — claiming needs one: set {ACTOR_ENV} or git config \
                 user.name"
            ),
        )
    })
}

/// `TICKET_ACTOR`, trimmed and validated; `None` when unset or blank.
fn env_actor() -> Result<Option<String>, TicketError> {
    let Ok(raw) = std::env::var(ACTOR_ENV) else {
        return Ok(None);
    };
    let value = raw.trim();
    if value.is_empty() {
        return Ok(None);
    }
    validate(ACTOR_ENV, value)?;
    Ok(Some(value.to_string()))
}

/// The per-root cache of the git half.
static GIT_CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<String>>>> = OnceLock::new();

/// `git config --get user.name` (worktree-suffixed), cached per root.
/// Every failure is `None`.
fn git_actor(resolved: &ResolvedProject) -> Option<String> {
    let cache = GIT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = resolved
        .via_worktree
        .clone()
        .unwrap_or_else(|| resolved.root.clone());
    if let Some(hit) = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&key)
    {
        return hit.clone();
    }
    let computed = lookup_git(resolved);
    cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(key, computed.clone());
    computed
}

fn lookup_git(resolved: &ResolvedProject) -> Option<String> {
    let outcome = crate::mirror::git::run(resolved, ["config", "--get", "user.name"]).ok()?;
    if !outcome.success() {
        return None;
    }
    let name = outcome.stdout.trim().to_string();
    validate("git user.name", &name).ok()?;
    let worktree = resolved.via_worktree.clone().or_else(|| {
        crate::project::worktree::detect_linked_worktree(&resolved.root).map(|wt| wt.root)
    });
    let Some(dir) = worktree
        .as_deref()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
    else {
        return Some(name);
    };
    let suffixed = format!("{name} ({dir})");
    Some(if validate("actor", &suffixed).is_ok() {
        suffixed
    } else {
        name
    })
}

#[cfg(test)]
mod tests {
    use super::validate;

    #[test]
    fn validation_rules() {
        assert!(validate("x", "alice").is_ok());
        assert!(validate("x", "Ada Lovelace (wt-1)").is_ok());
        assert!(validate("x", &"a".repeat(100)).is_ok());
        assert!(validate("x", &"a".repeat(101)).is_err());
        assert!(validate("x", "").is_err());
        assert!(validate("x", "  ").is_err());
        assert!(validate("x", " a").is_err());
        assert!(validate("x", "a\nb").is_err());
        assert!(validate("x", "a\u{7}").is_err());
    }
}
