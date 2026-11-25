//! The committed `.gitattributes` block `ticket init` maintains (TCK-0130,
//! SPEC §8): the merge strategies git needs for the mirror's append-only
//! files, written as a delimited managed block at the PROJECT root (its
//! patterns are relative to the project, correct even when the project is
//! a subdirectory of the repository):
//!
//! ```text
//! # >>> ticket
//! docs/tasks/**/history.log merge=union
//! # <<< ticket
//! ```
//!
//! - **Only the block is ours**, idempotent and atomic: the shared
//!   managed-block technique ([`managed_block`], also used for
//!   `.ticket/.gitignore`, TCK-7ev9).
//! - **One block, many entries**: [`managed_lines`] is the single list of
//!   lines the block carries. Later mirror files (TCK-0131's
//!   `discussion.jsonl`, TCK-0132's `_purged.log`, TCK-0135's `ticket.md`
//!   merge driver) add their line THERE, and every `ticket init` re-run brings
//!   an existing project's block up to date.
//! - Written even outside a git repository (harmless; git reads it once
//!   the directory becomes one). `merge=union` is built into git: no
//!   driver, no per-clone configuration.

use std::path::Path;

use crate::error::TicketError;
use crate::project::managed_block;
pub use crate::project::managed_block::{Ensured, BLOCK_BEGIN, BLOCK_END};

/// The file name, at the project root.
pub const GITATTRIBUTES: &str = ".gitattributes";

/// The lines the managed block carries for a project whose task dir is
/// `task_dir` (project-relative, as in `config.toml`), in order. The one
/// place a new merge rule is added.
pub fn managed_lines(task_dir: &str) -> Vec<String> {
    let base = pattern_base(task_dir);
    vec![
        pattern_line(&format!("{base}**/history.log"), "merge=union"),
        // TCK-0131: the discussion event log is a grow-only line set.
        pattern_line(
            &format!("{base}**/{}", crate::discussion::DISCUSSION_LOG),
            "merge=union",
        ),
        // TCK-5yyv: so is the asset event log.
        pattern_line(
            &format!("{base}**/{}", crate::asset_log::ASSET_LOG),
            "merge=union",
        ),
        // TCK-8n07: an asset's bytes are one side's or the other's. A text
        // merge would leave conflict markers inside an SVG or an HTML page.
        pattern_line(
            &format!("{base}**/{}/**", crate::assets::ASSET_DIR),
            "-merge",
        ),
        // TCK-0132: the purge-propagation log is a grow-only line set.
        pattern_line(
            &format!("{base}{}", crate::consts::PURGED_LOG),
            "merge=union",
        ),
        // TCK-2gjd: so is the log of the comments on documents.
        pattern_line(
            &format!(
                "{base}{}/{}",
                crate::consts::DOCS_DIR,
                crate::doc_comment_log::DOC_COMMENT_LOG
            ),
            "merge=union",
        ),
        // TCK-0135: the field-level merge driver. Only the attribute is
        // committed; the driver itself is per-clone `.git/config`
        // (`project::git_driver`) — a clone without it merges as text.
        pattern_line(&format!("{base}**/ticket.md"), "merge=ticket"),
    ]
}

/// Ensure `<root>/.gitattributes` carries the current managed block for
/// `task_dir` (see the module docs). Never touches a line outside the
/// block. A begin line without its end line is an error (rewriting past
/// it could swallow the user's lines) — fix the file by hand and re-run.
pub fn ensure(root: &Path, task_dir: &str) -> Result<Ensured, TicketError> {
    managed_block::ensure(root.join(GITATTRIBUTES), &managed_lines(task_dir))
}

/// The task-dir prefix of a pattern: forward slashes, no leading `./`, a
/// trailing `/` (empty for a task dir at the project root).
pub(crate) fn pattern_base(task_dir: &str) -> String {
    let normalized = task_dir.replace('\\', "/");
    let parts: Vec<&str> = normalized
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!("{}/", parts.join("/"))
    }
}

/// `<pattern> <attribute>`, quoting the pattern git-style when it holds a
/// space, a quote or a backslash (gitattributes reads a leading `"` as a
/// C-style quoted pattern).
fn pattern_line(pattern: &str, attribute: &str) -> String {
    if pattern.contains([' ', '\t', '"', '\\']) {
        let escaped = pattern.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\" {attribute}")
    } else {
        format!("{pattern} {attribute}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_follow_the_task_dir() {
        assert_eq!(
            managed_lines("docs/tasks"),
            vec![
                "docs/tasks/**/history.log merge=union",
                "docs/tasks/**/discussion.jsonl merge=union",
                "docs/tasks/**/assets.jsonl merge=union",
                "docs/tasks/**/assets/** -merge",
                "docs/tasks/_purged.log merge=union",
                "docs/tasks/_docs/comments.jsonl merge=union",
                "docs/tasks/**/ticket.md merge=ticket"
            ]
        );
        assert_eq!(
            managed_lines("./work/"),
            vec![
                "work/**/history.log merge=union",
                "work/**/discussion.jsonl merge=union",
                "work/**/assets.jsonl merge=union",
                "work/**/assets/** -merge",
                "work/_purged.log merge=union",
                "work/_docs/comments.jsonl merge=union",
                "work/**/ticket.md merge=ticket"
            ]
        );
        assert_eq!(
            managed_lines("."),
            vec![
                "**/history.log merge=union",
                "**/discussion.jsonl merge=union",
                "**/assets.jsonl merge=union",
                "**/assets/** -merge",
                "_purged.log merge=union",
                "_docs/comments.jsonl merge=union",
                "**/ticket.md merge=ticket"
            ]
        );
        assert_eq!(
            managed_lines("my tasks"),
            vec![
                "\"my tasks/**/history.log\" merge=union",
                "\"my tasks/**/discussion.jsonl\" merge=union",
                "\"my tasks/**/assets.jsonl\" merge=union",
                "\"my tasks/**/assets/**\" -merge",
                "\"my tasks/_purged.log\" merge=union",
                "\"my tasks/_docs/comments.jsonl\" merge=union",
                "\"my tasks/**/ticket.md\" merge=ticket"
            ]
        );
    }
}
