//! Actor identity (TCK-0137, TCK-rcvp, SPEC §4.1): who made a write.
//!
//! **Resolution order** ([`ActorSource::Process`], the CLI):
//! 1. `TICKET_ACTOR` (trimmed; empty = unset), verbatim.
//! 2. The **agent**: `TICKET_AGENT` (trimmed; set but empty = no agent, no
//!    detection), else the first [`AGENT_MARKERS`] entry in the environment.
//! 3. The **principal**, the human: `git config --get user.name` run in the
//!    project root (through [`crate::mirror::git`], the one way to
//!    spawn git). Inside a linked git worktree the git name is suffixed with
//!    the worktree directory's name — `Ada (wt-auth)` — so agents in sibling
//!    worktrees of one repository read as different actors.
//! 4. Both: `agent:<agent> for <principal>`. An agent alone:
//!    `agent:<agent>`. No agent: the principal. Neither: none.
//!
//! **Agents are plain text.** `agent:<agent>` with an optional
//! ` for <principal>` is the whole grammar, in discussion events, the status
//! history and assignees alike; any other string is a human. `<agent>` is
//! [`agent_name_ok`]; a composed form over [`ACTOR_MAX_CHARS`] drops the
//! principal.
//!
//! **The server never detects** ([`ActorSource::Server`]): whatever shell
//! started it, a click in the web UI is the human. It keeps 1 and 3.
//!
//! **Never an error to be unknown:** a missing git, no repository, no
//! `user.name` all resolve to `None` (recorded as null). Only an INVALID
//! `TICKET_ACTOR` or `TICKET_AGENT` fails the mutation that needs it
//! ([`ErrorKind::Invalid`], exit 1); `claim`/`unclaim` additionally require an identity
//! ([`require`]).
//!
//! **Cost:** the git lookup is a subprocess, so it runs only on mutation
//! paths and where the reader matters (`ticket changes`, its route), takes
//! no lock and is cached per project root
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

/// Names the agent making the writes; set but empty turns detection off.
pub const AGENT_ENV: &str = "TICKET_AGENT";

/// The prefix that makes an actor an agent.
pub const AGENT_PREFIX: &str = "agent:";

/// The longest accepted agent name, in characters.
pub const AGENT_MAX_CHARS: usize = 32;

/// What tells that an agent harness spawned this process: `(variable, value,
/// agent)`, the first match wins. Only variables a harness documents.
const AGENT_MARKERS: &[(&str, &str, &str)] = &[
    // Claude Code sets it in every subprocess it spawns, and its IDE
    // extensions in their integrated terminals
    // (code.claude.com/docs/en/env-vars, read 2026-11-23).
    ("CLAUDECODE", "1", "claude"),
];

/// The longest accepted actor / assignee, in characters.
pub const ACTOR_MAX_CHARS: usize = 100;

/// Where a [`ResolvedProject`] takes its actor from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActorSource {
    /// The process: `TICKET_ACTOR`, else the agent and git (the CLI).
    Process,
    /// The server: `TICKET_ACTOR`, else git — never an agent.
    Server,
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
            Ok(match env_agent()? {
                Some(agent) => Some(compose(&agent, git_actor(resolved).as_deref())),
                None => git_actor(resolved),
            })
        }
        ActorSource::Server => {
            if let Some(value) = env_actor()? {
                return Ok(Some(value));
            }
            Ok(git_actor(resolved))
        }
    }
}

/// `true` when `TICKET_ACTOR` names an agent — the one way an agent reaches
/// a server's writes.
pub fn env_actor_is_agent() -> bool {
    matches!(env_actor(), Ok(Some(value)) if is_agent(&value))
}

/// Whether an actor is an agent (any other text is a human).
pub fn is_agent(actor: &str) -> bool {
    actor.starts_with(AGENT_PREFIX)
}

/// `[a-z0-9][a-z0-9._-]{0,31}`.
pub fn agent_name_ok(name: &str) -> bool {
    let plain = |ch: char| ch.is_ascii_lowercase() || ch.is_ascii_digit();
    name.starts_with(plain)
        && name.len() <= AGENT_MAX_CHARS
        && name
            .chars()
            .all(|ch| plain(ch) || matches!(ch, '.' | '_' | '-'))
}

/// The text form of `agent` acting for `principal`.
fn compose(agent: &str, principal: Option<&str>) -> String {
    let alone = format!("{AGENT_PREFIX}{agent}");
    let Some(principal) = principal else {
        return alone;
    };
    let full = format!("{alone} for {principal}");
    if validate("actor", &full).is_ok() {
        full
    } else {
        alone
    }
}

/// The agent this process runs under, if any.
fn env_agent() -> Result<Option<String>, TicketError> {
    match std::env::var_os(AGENT_ENV) {
        Some(raw) => {
            let raw = raw.to_string_lossy();
            let name = raw.trim();
            if name.is_empty() {
                return Ok(None);
            }
            if !agent_name_ok(name) {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "{AGENT_ENV} {name:?} is not an agent name — lowercase letters, digits, \
                         '.', '_' and '-', starting with a letter or digit, at most \
                         {AGENT_MAX_CHARS} characters"
                    ),
                ));
            }
            Ok(Some(name.to_string()))
        }
        None => Ok(AGENT_MARKERS
            .iter()
            .find(|(key, value, _)| std::env::var_os(key).is_some_and(|got| got == *value))
            .map(|(_, _, agent)| (*agent).to_string())),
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
    let outcome =
        crate::mirror::git::run_plain(&resolved.root, ["config", "--get", "user.name"]).ok()?;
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
    use super::{agent_name_ok, compose, validate, ACTOR_MAX_CHARS, AGENT_MARKERS};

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

    #[test]
    fn agent_names() {
        for ok in [
            "a",
            "0",
            "claude",
            "agent-auth",
            "gpt-5.2_x",
            &"a".repeat(32),
        ] {
            assert!(agent_name_ok(ok), "{ok}");
        }
        for bad in [
            "",
            "-a",
            ".a",
            "_a",
            "Claude",
            "a b",
            "a:b",
            "é",
            "a\n",
            &"a".repeat(33),
        ] {
            assert!(!agent_name_ok(bad), "{bad:?}");
        }
        for (key, _, agent) in AGENT_MARKERS {
            assert!(agent_name_ok(agent), "{key}");
        }
    }

    #[test]
    fn composition_and_the_cap_fallback() {
        assert_eq!(compose("claude", None), "agent:claude");
        assert_eq!(compose("claude", Some("Ada")), "agent:claude for Ada");
        assert_eq!(
            compose("claude", Some("Ada (wt-auth)")),
            "agent:claude for Ada (wt-auth)"
        );
        // "agent:claude for " is 17 characters: 83 more fit exactly.
        let room = ACTOR_MAX_CHARS - 17;
        let fits = "é".repeat(room);
        assert_eq!(
            compose("claude", Some(&fits)),
            format!("agent:claude for {fits}")
        );
        assert_eq!(
            compose("claude", Some(&"é".repeat(room + 1))),
            "agent:claude"
        );
    }
}
