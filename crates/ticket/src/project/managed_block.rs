//! The delimited "managed block" technique shared by the files `ticket
//! init` maintains (TCK-0130 `.gitattributes`, TCK-7ev9 `.ticket/.gitignore`):
//!
//! ```text
//! # >>> ticket
//! <entries>
//! # <<< ticket
//! ```
//!
//! - **Only the block is ours.** Every byte outside the `# >>> ticket` …
//!   `# <<< ticket` lines is the user's and is kept verbatim; the block is
//!   appended when absent and rewritten whole when its content differs.
//! - **Idempotent and atomic**: an up-to-date block writes nothing; a
//!   write goes through a temp file (same directory) renamed over the
//!   target.
//! - A begin line without its end line is an `Invalid` error (rewriting
//!   past it could swallow the user's lines) — fix the file by hand and
//!   re-run.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::error::{ErrorKind, TicketError};

/// The managed block's opening line.
pub const BLOCK_BEGIN: &str = "# >>> ticket";
/// The managed block's closing line.
pub const BLOCK_END: &str = "# <<< ticket";

/// What [`ensure`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ensured {
    /// The maintained file's path.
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

/// Ensure the file at `path` carries a managed block holding exactly
/// `lines` (see the module docs). The parent directory must exist.
pub fn ensure(path: PathBuf, lines: &[String]) -> Result<Ensured, TicketError> {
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
    let block = render_block(lines);
    let next = upsert_block(existing.as_deref().unwrap_or(""), &block)
        .map_err(|line| unterminated(&path, line))?;
    if existing.as_deref() == Some(next.as_str()) {
        return Ok(Ensured {
            path,
            updated: false,
        });
    }
    write_atomic(&path, next.as_bytes())?;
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

/// Temp file in the target's directory, persisted over the target.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), TicketError> {
    let io = |what: &str, err: std::io::Error| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot {what} {}: {err}", path.display()),
        )
    };
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let prefix = path
        .file_name()
        .map(|name| format!("{}.", name.to_string_lossy()))
        .unwrap_or_else(|| ".ticket-block.".to_string());
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o644));
    }
    let mut temp = builder
        .prefix(&prefix)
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
    fn render_wraps_the_lines_in_the_markers() {
        assert_eq!(
            render_block(&["*".to_string(), "!config.toml".to_string()]),
            "# >>> ticket\n*\n!config.toml\n# <<< ticket\n"
        );
        assert_eq!(render_block(&[]), "# >>> ticket\n# <<< ticket\n");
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
        // An end line at EOF without a newline is replaced cleanly.
        assert_eq!(
            upsert_block("# >>> ticket\nold\n# <<< ticket", BLOCK).unwrap(),
            BLOCK
        );
    }

    #[test]
    fn ensure_writes_once_then_reports_present() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".gitignore");
        let lines = vec!["*".to_string()];
        let first = ensure(path.clone(), &lines).unwrap();
        assert!(first.updated);
        assert_eq!(first.status(), "updated");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# >>> ticket\n*\n# <<< ticket\n"
        );
        let second = ensure(path.clone(), &lines).unwrap();
        assert!(!second.updated);
        assert_eq!(second.status(), "present");
        // No temp files left behind.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        std::fs::write(&path, "mine\n# >>> ticket\n").unwrap();
        let err = ensure(path.clone(), &lines).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "mine\n# >>> ticket\n"
        );
    }
}
