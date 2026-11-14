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
//! - **Only the block is ours.** Every byte outside the `# >>> ticket` …
//!   `# <<< ticket` lines is the user's and is kept verbatim (the
//!   delimited-block technique `skill/` uses for AGENTS.md); the block is
//!   appended when absent and rewritten whole when its content differs.
//! - **Idempotent and atomic**: an up-to-date block writes nothing; a
//!   write goes through a temp file renamed over the target.
//! - **One block, many entries**: [`managed_lines`] is the single list of
//!   lines the block carries. Later mirror files (TCK-0131's
//!   `discussion.jsonl`, TCK-0132's `_purged.log`, TCK-0135's `ticket.md`
//!   merge driver) add their line THERE, and every `ticket init` re-run brings
//!   an existing project's block up to date.
//! - Written even outside a git repository (harmless; git reads it once
//!   the directory becomes one). `merge=union` is built into git: no
//!   driver, no per-clone configuration.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::error::{ErrorKind, TicketError};

/// The file name, at the project root.
pub const GITATTRIBUTES: &str = ".gitattributes";
/// The managed block's opening line.
pub const BLOCK_BEGIN: &str = "# >>> ticket";
/// The managed block's closing line.
pub const BLOCK_END: &str = "# <<< ticket";

/// What [`ensure`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ensured {
    /// The `.gitattributes` path.
    pub path: PathBuf,
    /// `true` when the file was created or its block written/rewritten;
    /// `false` when the block was already current (nothing written).
    pub updated: bool,
}

impl Ensured {
    /// The init output word: `updated` or `present`.
    pub fn status(&self) -> &'static str {
        if self.updated {
            "updated"
        } else {
            "present"
        }
    }
}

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
        // TCK-0132: the purge-propagation log is a grow-only line set.
        pattern_line(
            &format!("{base}{}", crate::consts::PURGED_LOG),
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
    let path = root.join(GITATTRIBUTES);
    let existing = match std::fs::read(&path) {
        Ok(bytes) => Some(String::from_utf8(bytes).map_err(|_| {
            TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "{} is not valid UTF-8 — cannot maintain the ticket block in it",
                    path.display()
                ),
            )
        })?),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            return Err(TicketError::new(
                ErrorKind::Io,
                format!("cannot read {}: {err}", path.display()),
            ))
        }
    };
    let block = render_block(&managed_lines(task_dir));
    let next = upsert_block(existing.as_deref().unwrap_or(""), &block)
        .map_err(|line| unterminated(&path, line))?;
    if existing.as_deref() == Some(next.as_str()) {
        return Ok(Ensured {
            path,
            updated: false,
        });
    }
    write_atomic(root, &path, next.as_bytes())?;
    Ok(Ensured {
        path,
        updated: true,
    })
}

/// The block text (begin line, entries, end line, each `\n`-terminated).
fn render_block(lines: &[String]) -> String {
    let mut out = format!("{BLOCK_BEGIN}\n");
    for line in lines {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(BLOCK_END);
    out.push('\n');
    out
}

/// `text` with its managed block replaced by `block`, or `block` appended
/// (after a separating newline when the file does not end in one). The
/// `Err` is the 1-based line of an unterminated begin marker. CRLF files
/// keep their other lines byte-for-byte; the block itself is LF.
fn upsert_block(text: &str, block: &str) -> Result<String, usize> {
    let mut begin: Option<(usize, usize)> = None; // (byte offset, line number)
    let mut offset = 0usize;
    for (index, line) in text.split_inclusive('\n').enumerate() {
        let bare = line.trim_end_matches(['\n', '\r']).trim_end();
        match begin {
            None if bare == BLOCK_BEGIN => begin = Some((offset, index + 1)),
            Some((start, _)) if bare == BLOCK_END => {
                let end = offset + line.len();
                let mut out = String::with_capacity(text.len() + block.len());
                out.push_str(&text[..start]);
                out.push_str(block);
                // An end line without a newline at EOF: the block's own
                // terminator replaced it; nothing else to keep.
                out.push_str(&text[end..]);
                return Ok(out);
            }
            _ => {}
        }
        offset += line.len();
    }
    if let Some((_, line)) = begin {
        return Err(line);
    }
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(block);
    Ok(out)
}

/// The task-dir prefix of a pattern: forward slashes, no leading `./`, a
/// trailing `/` (empty for a task dir at the project root).
fn pattern_base(task_dir: &str) -> String {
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

fn unterminated(path: &Path, line: usize) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "{}: the `{BLOCK_BEGIN}` line {line} has no `{BLOCK_END}` line — fix or remove the \
             marker by hand and re-run `ticket init`",
            path.display()
        ),
    )
    .with_details(serde_json::json!({ "path": path, "line": line }))
}

/// Temp file in the same directory, persisted over the target.
fn write_atomic(dir: &Path, path: &Path, bytes: &[u8]) -> Result<(), TicketError> {
    let io = |what: &str, err: std::io::Error| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot {what} {}: {err}", path.display()),
        )
    };
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o644));
    }
    let mut temp = builder
        .prefix(".gitattributes.")
        .tempfile_in(dir)
        .map_err(|err| io("create a temp file for", err))?;
    temp.write_all(bytes).map_err(|err| io("write", err))?;
    temp.persist(path).map_err(|err| io("replace", err.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: &str = "# >>> ticket\ndocs/tasks/**/history.log merge=union\n# <<< ticket\n";

    #[test]
    fn lines_follow_the_task_dir() {
        assert_eq!(
            managed_lines("docs/tasks"),
            vec![
                "docs/tasks/**/history.log merge=union",
                "docs/tasks/**/discussion.jsonl merge=union",
                "docs/tasks/_purged.log merge=union",
                "docs/tasks/**/ticket.md merge=ticket"
            ]
        );
        assert_eq!(
            managed_lines("./work/"),
            vec![
                "work/**/history.log merge=union",
                "work/**/discussion.jsonl merge=union",
                "work/_purged.log merge=union",
                "work/**/ticket.md merge=ticket"
            ]
        );
        assert_eq!(
            managed_lines("."),
            vec![
                "**/history.log merge=union",
                "**/discussion.jsonl merge=union",
                "_purged.log merge=union",
                "**/ticket.md merge=ticket"
            ]
        );
        assert_eq!(
            managed_lines("my tasks"),
            vec![
                "\"my tasks/**/history.log\" merge=union",
                "\"my tasks/**/discussion.jsonl\" merge=union",
                "\"my tasks/_purged.log\" merge=union",
                "\"my tasks/**/ticket.md\" merge=ticket"
            ]
        );
    }

    #[test]
    fn upsert_appends_replaces_and_keeps_foreign_lines() {
        assert_eq!(upsert_block("", BLOCK).unwrap(), BLOCK);
        assert_eq!(
            upsert_block("*.png binary", BLOCK).unwrap(),
            format!("*.png binary\n{BLOCK}")
        );
        let stale = "a\n# >>> ticket\nold line\n# <<< ticket\nb\r\n";
        assert_eq!(
            upsert_block(stale, BLOCK).unwrap(),
            format!("a\n{BLOCK}b\r\n")
        );
        let current = format!("a\n{BLOCK}b\n");
        assert_eq!(upsert_block(&current, BLOCK).unwrap(), current);
        assert_eq!(upsert_block("x\n# >>> ticket\ny\n", BLOCK), Err(2));
    }
}
