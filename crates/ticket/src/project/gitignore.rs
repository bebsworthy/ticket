//! The committed `.ticket/.gitignore` block `ticket init` maintains
//! (TCK-7ev9, SPEC §8): everything under `.ticket/` is per-checkout state
//! (the database, its WAL/SHM, the mirror lock, `migrate ids` backups,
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

use std::path::Path;

use crate::consts::TICKET_DIR_NAME;
use crate::error::TicketError;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_allowlist_keeps_only_the_config_and_itself() {
        assert_eq!(managed_lines(), vec!["*", "!.gitignore", "!config.toml"]);
    }
}
