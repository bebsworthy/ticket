//! The committed `.ticket/.gitignore` block `ticket init` maintains
//! (TCK-7ev9, SPEC §8): everything under `.ticket/` is per-checkout state
//! (the database, its WAL/SHM, the mirror lock, the old `migrate ids` backups,
//! `lost+found/`) except the config and this file, so the block is an
//! allowlist:
//!
//! ```text
//! # >>> ticket
//! *
//! !.gitignore
//! !config.toml
//! # <<< ticket
//! ```
//!
//! The file lives inside `.ticket/`, so its patterns are correct whether
//! the project is at the repository root or in a subdirectory, and no root
//! `.gitignore` edit is needed. Same managed-block guarantees as
//! `.gitattributes` ([`super::managed_block`]): only the block is ours,
//! idempotent, atomic; written even outside a git repository.
//!
//! TCK-h33c adds a second block, in `<task_dir>/.gitignore`: the
//! generated `questions.md` view is per-clone (each clone renders it from
//! the union-merged `discussion.jsonl`), so it is never committed and two
//! renders can never collide in a git merge:
//!
//! ```text
//! # >>> ticket
//! questions.md
//! # <<< ticket
//! ```

use std::path::Path;

use crate::consts::TICKET_DIR_NAME;
use crate::error::{ErrorKind, TicketError};
use crate::project::managed_block::{self, Ensured};

/// The file name, inside `.ticket/`.
pub const GITIGNORE: &str = ".gitignore";

/// The lines the managed block carries, in order.
pub fn managed_lines() -> Vec<String> {
    vec![
        "*".to_string(),
        format!("!{GITIGNORE}"),
        format!("!{}", crate::project::config::CONFIG_FILE),
    ]
}

/// Ensure `<root>/.ticket/.gitignore` carries the current managed block.
/// `.ticket/` must already exist (init creates it with the database).
pub fn ensure(root: &Path) -> Result<Ensured, TicketError> {
    managed_block::ensure(root.join(TICKET_DIR_NAME).join(GITIGNORE), &managed_lines())
}

/// The lines the task-dir block carries (TCK-h33c): the generated
/// question view, matched at any depth below the task dir.
pub fn task_dir_lines() -> Vec<String> {
    vec![crate::consts::QUESTIONS_MD.to_string()]
}

/// Ensure `<task_dir>/.gitignore` (`abs_task_dir` absolute) carries the
/// current task-dir block (TCK-h33c). A missing task dir is created first
/// (a re-run of init on a checkout whose task dir was removed).
pub fn ensure_task_dir(abs_task_dir: &Path) -> Result<Ensured, TicketError> {
    std::fs::create_dir_all(abs_task_dir).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!(
                "cannot create the task directory {}: {err}",
                abs_task_dir.display()
            ),
        )
    })?;
    managed_block::ensure(abs_task_dir.join(GITIGNORE), &task_dir_lines())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_allowlist_keeps_only_the_config_and_itself() {
        assert_eq!(managed_lines(), vec!["*", "!.gitignore", "!config.toml"]);
    }

    #[test]
    fn the_task_dir_block_ignores_the_question_view() {
        assert_eq!(task_dir_lines(), vec!["questions.md"]);
    }
}
