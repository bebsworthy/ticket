//! `ticket task …` command implementations (TCK-0004): `new`, show (bare
//! `task <ID>`), `update` (stdin JSON merge-patch), `move`, `edit`
//! (TTY-gated `$EDITOR`), `delete` (soft / `--purge` behind typed
//! confirmation) and `restore`.
//!
//! Every handler exists as a `cmd_*` wrapper resolving the real process
//! environment and a `*_with` core with everything injected (the form tests
//! drive). Markdown is the provisional render from `ticket::render`
//! (formalized in TCK-0009); every mutation prints the updated ticket plus
//! `changed: field: old -> new` lines. Mirror regeneration is a no-op seam
//! until TCK-0010.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::cli::CliContext;
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::mirror;
use crate::model::{Ticket, TicketStatus};
use crate::project::resolution::{resolve, ResolvedProject};
use crate::render;
use crate::store::{invalid_status, NewTicket, TicketLinks, TicketPatch};

/// The `update` whitelist (merge-patch surface; content fields are owned by
/// the desc/spec commands, TCK-0006).
const PATCH_FIELDS: [&str; 4] = ["title", "status", "theme", "release"];

// --- new -----------------------------------------------------------------------

/// `task new <title> [--status] [--theme] [--release]` (env wrapper).
pub fn cmd_new(
    title: &str,
    status: Option<&str>,
    theme: Option<&str>,
    release: Option<u32>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let status = parse_status_arg(status)?;
    let mut resolved = resolve(ctx)?;
    new_with(&mut resolved, title, status, theme, release)
}

/// Create a ticket and print `TCK-0043` alone on stdout line 1 (agents grep
/// it), followed by the full ticket render. Default status `todo` (SPEC §6
/// does not fix one — journal deviation note).
pub fn new_with(
    resolved: &mut ResolvedProject,
    title: &str,
    status: TicketStatus,
    theme: Option<&str>,
    release: Option<u32>,
) -> Result<Output, TicketError> {
    let input = NewTicket {
        title: title.to_string(),
        status,
        theme: theme.map(str::to_string),
        release: release.map(i64::from),
    };
    let ticket = resolved.store.create_ticket(&resolved.shortcode, input)?;
    mirror::regenerate_ticket(resolved, &ticket.id)?;
    let links = resolved.store.ticket_links(&ticket.id)?;
    let counts = resolved.store.ticket_counts(&ticket.id)?;
    Ok(Output::new(
        format!(
            "{}\n\n{}",
            ticket.id,
            render::ticket_show(&ticket, &links, &counts)
        ),
        json!({ "id": ticket.id, "ticket": ticket }),
    ))
}

// --- show ----------------------------------------------------------------------

/// Bare `task <ID>` (env wrapper).
pub fn cmd_show(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    show_with(&mut resolved, id)
}

/// Metadata + description + links + open comment/question counts. Deleted
/// tickets show normally, under a `DELETED` banner.
pub fn show_with(resolved: &mut ResolvedProject, id: &str) -> Result<Output, TicketError> {
    let ticket = require(resolved, id)?;
    let links = resolved.store.ticket_links(id)?;
    let counts = resolved.store.ticket_counts(id)?;
    let banner = if ticket.deleted_at.is_some() {
        format!("{}\n\n", render::deleted_banner(&ticket))
    } else {
        String::new()
    };
    Ok(Output::new(
        format!("{banner}{}", render::ticket_show(&ticket, &links, &counts)),
        json!({
            "ticket": ticket,
            "links": links_json(&links),
            "open_comments": counts.open_comments,
            "open_questions": counts.open_questions,
            "deleted": ticket.deleted_at.is_some(),
        }),
    ))
}

// --- update / move -------------------------------------------------------------

/// `task <ID> update` (env wrapper): merge JSON patch from stdin.
pub fn cmd_update(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let patch_input = read_stdin()?;
    let mut resolved = resolve(ctx)?;
    update_with(&mut resolved, id, patch_input.as_bytes())
}

/// Read stdin fully (the update patch — SPEC §6: bulky payloads travel via
/// stdin so shell quoting never fights the payload).
fn read_stdin() -> Result<String, TicketError> {
    let mut buf = String::new();
    std::io::stdin().read_to_string(&mut buf).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot read the patch from stdin: {err}"),
        )
    })?;
    Ok(buf)
}

/// Apply a merge-patch (`{title,status,theme,release}` only; `null` clears
/// the optional fields) in one transaction; prints the updated ticket plus
/// `changed:` lines. Last-write-wins (SPEC §10).
pub fn update_with(
    resolved: &mut ResolvedProject,
    id: &str,
    mut stdin: impl Read,
) -> Result<Output, TicketError> {
    let mut raw = String::new();
    stdin
        .read_to_string(&mut raw)
        .map_err(|err| TicketError::new(ErrorKind::Io, format!("cannot read the patch: {err}")))?;
    let patch = parse_patch(&raw)?;
    let (old, new) = resolved.store.update_ticket(id, &patch)?;
    mirror::regenerate_ticket(resolved, id)?;
    mutation_output(resolved, &old, &new)
}

/// `task <ID> move <status>` (env wrapper) = `update {"status": …}`.
pub fn cmd_move(id: &str, status: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let status = parse_status_arg(Some(status))?;
    let mut resolved = resolve(ctx)?;
    move_with(&mut resolved, id, status)
}

/// Move with the status already parsed (same output shape as `update`).
pub fn move_with(
    resolved: &mut ResolvedProject,
    id: &str,
    status: TicketStatus,
) -> Result<Output, TicketError> {
    let patch = TicketPatch {
        status: Some(status),
        ..TicketPatch::default()
    };
    let (old, new) = resolved.store.update_ticket(id, &patch)?;
    mirror::regenerate_ticket(resolved, id)?;
    mutation_output(resolved, &old, &new)
}

// --- edit ----------------------------------------------------------------------

/// `task <ID> edit` (env wrapper).
pub fn cmd_edit(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let editor = std::env::var("EDITOR")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let mut resolved = resolve(ctx)?;
    edit_with(&mut resolved, id, crate::tty::stdin_is_tty(), editor)
}

/// TTY-gated `$EDITOR` on a temp file seeded with the current description.
/// Non-TTY → exit 2 ("needs attention", SPEC §8) with a hint at `desc set`.
pub fn edit_with(
    resolved: &mut ResolvedProject,
    id: &str,
    stdin_tty: bool,
    editor: Option<String>,
) -> Result<Output, TicketError> {
    if !stdin_tty {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "edit needs an interactive terminal for $EDITOR — non-interactive callers: \
                 `ticket task {id} desc set` reads the new description from stdin"
            ),
        )
        .needs_attention());
    }
    let editor = editor.ok_or_else(|| {
        TicketError::new(
            ErrorKind::Invalid,
            format!(
                "EDITOR is not set — set $EDITOR, or use `ticket task {id} desc set` \
                 (description from stdin)"
            ),
        )
    })?;
    let old = require(resolved, id)?;

    let path = edit_temp_path(id);
    if let Err(err) = std::fs::write(&path, &old.description) {
        return Err(TicketError::new(
            ErrorKind::Io,
            format!("cannot write the edit buffer {}: {err}", path.display()),
        ));
    }
    let result = run_editor(&editor, &path).and_then(|()| {
        std::fs::read_to_string(&path).map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot read the edit buffer {}: {err}", path.display()),
            )
        })
    });
    let _ = std::fs::remove_file(&path);
    let new_description = result?;

    if new_description == old.description {
        return mutation_output(resolved, &old, &old).map(|out| {
            Output::new(
                format!("{}\n\ndescription unchanged", out.markdown),
                out.data,
            )
        });
    }
    let (old, new) = resolved
        .store
        .set_ticket_description(id, &new_description)?;
    mirror::regenerate_ticket(resolved, id)?;
    mutation_output(resolved, &old, &new)
}

/// Invoke `$EDITOR` (which may carry arguments, e.g. `code -w`) on `file`
/// via `sh -c "$EDITOR \"$@\""`; non-zero exit → the description is
/// unchanged and the error says so. Unit-tested with a fake `$EDITOR`
/// script (journal: TTY path verified at the function level).
pub fn run_editor(editor: &str, file: &Path) -> Result<(), TicketError> {
    let status = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("{editor} \"$@\""))
        .arg("ticket-edit")
        .arg(file)
        .status()
        .map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot launch $EDITOR ({editor:?}): {err}"),
            )
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(TicketError::new(
            ErrorKind::Io,
            format!("$EDITOR ({editor}) exited with {status} — description unchanged"),
        ))
    }
}

/// A unique-enough temp buffer path for one edit session.
fn edit_temp_path(id: &str) -> PathBuf {
    let safe_id: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    std::env::temp_dir().join(format!("ticket-{safe_id}-{nanos}.md"))
}

// --- delete / restore ----------------------------------------------------------

/// `task <ID> delete [--purge] [--yes-purge]` (env wrapper).
pub fn cmd_delete(
    id: &str,
    purge: bool,
    yes_purge: bool,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let stdin_tty = crate::tty::stdin_is_tty();
    let mut resolved = resolve(ctx)?;
    delete_with(
        &mut resolved,
        id,
        purge,
        yes_purge,
        stdin_tty,
        &mut read_line_stdin,
    )
}

/// Soft delete prints the tombstone summary (id, title, dates); `--purge`
/// requires typed confirmation `purge <ID>` exactly (`--yes-purge` skips it
/// for scripts; non-TTY without it never prompts — SPEC §8 prompt policy).
pub fn delete_with(
    resolved: &mut ResolvedProject,
    id: &str,
    purge: bool,
    yes_purge: bool,
    stdin_tty: bool,
    read_line: &mut dyn FnMut() -> std::io::Result<String>,
) -> Result<Output, TicketError> {
    if purge {
        if !yes_purge {
            if !stdin_tty {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "--purge requires typed confirmation on a terminal — pass \
                         --yes-purge to skip it in scripts (`purge {id}` is what a TTY \
                         would ask for)"
                    ),
                ));
            }
            eprint!(
                "purging is permanent (comments, questions and links go with it)\n\
                 type `purge {id}` to confirm: "
            );
            let _ = std::io::stderr().flush();
            let line = read_line().map_err(|err| {
                TicketError::new(
                    ErrorKind::Io,
                    format!("cannot read the confirmation from stdin: {err}"),
                )
            })?;
            if !purge_confirmation_matches(&line, id) {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "confirmation did not match — type exactly `purge {id}`; purge aborted"
                    ),
                ));
            }
        }
        let report = resolved.store.purge_ticket(id)?;
        mirror::purge_ticket(resolved, id)?;
        return Ok(Output::new(
            format!(
                "purged {} (removed {} comments, {} questions, {} suggestions, {} links)",
                report.id, report.comments, report.questions, report.suggestions, report.links
            ),
            json!({
                "purged": report.id,
                "removed": {
                    "comments": report.comments,
                    "questions": report.questions,
                    "suggestions": report.suggestions,
                    "links": report.links,
                },
            }),
        ));
    }

    let before = require(resolved, id)?;
    let ticket = resolved.store.soft_delete_ticket(id)?;
    mirror::regenerate_ticket(resolved, id)?;
    let changed = render::changed_entries(&before, &ticket);
    debug_assert!(
        !changed.is_empty(),
        "a soft delete always changes deleted_at"
    );
    Ok(Output::new(
        format!(
            "{}\n\n{}",
            render::tombstone(&ticket),
            render::changed_markdown(&changed)
        ),
        json!({ "ticket": ticket, "changed": changed }),
    ))
}

/// Confirmation must equal `purge <ID>` exactly (a trailing newline/CR from
/// the readline is tolerated; nothing else is).
pub fn purge_confirmation_matches(input: &str, id: &str) -> bool {
    input.trim_end_matches(['\r', '\n']) == format!("purge {id}")
}

/// One line from real stdin (the purge confirmation path).
fn read_line_stdin() -> std::io::Result<String> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line)
}

/// `task <ID> restore` (env wrapper).
pub fn cmd_restore(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    restore_with(&mut resolved, id)
}

/// Clear the tombstone; errors when the ticket is not deleted (idempotent
/// error semantics). Restore returns the ticket to its exact prior state —
/// delete/restore never touch other columns.
pub fn restore_with(resolved: &mut ResolvedProject, id: &str) -> Result<Output, TicketError> {
    let before = require(resolved, id)?;
    let ticket = resolved.store.restore_ticket(id)?;
    mirror::regenerate_ticket(resolved, id)?;
    mutation_output(resolved, &before, &ticket)
}

// --- shared helpers ------------------------------------------------------------

/// Fetch a ticket or produce the NotFound error.
fn require(resolved: &ResolvedProject, id: &str) -> Result<Ticket, TicketError> {
    resolved.store.get_ticket(id)?.ok_or_else(|| {
        TicketError::new(
            ErrorKind::NotFound,
            format!(
                "ticket {id} not found in project {} — check the id, or run `ticket list`",
                resolved.shortcode
            ),
        )
    })
}

/// Parse a `--status` / `move` argument (fails fast, before resolution).
fn parse_status_arg(status: Option<&str>) -> Result<TicketStatus, TicketError> {
    match status {
        None => Ok(TicketStatus::Todo),
        Some(raw) => TicketStatus::parse(raw).ok_or_else(|| invalid_status(raw)),
    }
}

/// The shared mutation output: full ticket render + `changed:` lines
/// (markdown), ticket + bare changed entries (JSON).
fn mutation_output(
    resolved: &mut ResolvedProject,
    old: &Ticket,
    new: &Ticket,
) -> Result<Output, TicketError> {
    let links = resolved.store.ticket_links(&new.id)?;
    let counts = resolved.store.ticket_counts(&new.id)?;
    let changed = render::changed_entries(old, new);
    let markdown = if changed.is_empty() {
        render::ticket_show(new, &links, &counts)
    } else {
        format!(
            "{}\n\n{}",
            render::ticket_show(new, &links, &counts),
            render::changed_markdown(&changed)
        )
    };
    Ok(Output::new(
        markdown,
        json!({ "ticket": new, "changed": changed }),
    ))
}

fn links_json(links: &TicketLinks) -> Value {
    json!({
        "blocks": links.blocks,
        "blocked_by": links.blocked_by,
        "related": links.related,
    })
}

/// Parse and validate the stdin merge-patch (TCK-0004 spec "update"):
/// non-object JSON, unknown keys, wrong types, and empty stdin are all
/// `Invalid`; `null` clears the optional fields (theme, release).
pub fn parse_patch(raw: &str) -> Result<TicketPatch, TicketError> {
    if raw.trim().is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "empty patch on stdin — pass a JSON object over {title,status,theme,release} \
             (null clears the optional fields); refusing to treat it as a no-op to catch \
             piping mistakes",
        ));
    }
    let value: Value = serde_json::from_str(raw.trim()).map_err(|err| {
        TicketError::new(
            ErrorKind::Invalid,
            format!("patch is not valid JSON: {err}"),
        )
    })?;
    let map: &Map<String, Value> = match value.as_object() {
        Some(map) => map,
        None => {
            return Err(TicketError::new(
                ErrorKind::Invalid,
                "patch must be a JSON object over {title,status,theme,release}",
            ))
        }
    };

    let unknown: Vec<&str> = map
        .keys()
        .filter(|key| !PATCH_FIELDS.contains(&key.as_str()))
        .map(String::as_str)
        .collect();
    if !unknown.is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "unknown field(s): {}; content fields belong to desc/spec commands \
                 (`ticket task <ID> desc set` / `spec set`)",
                unknown.join(", ")
            ),
        )
        .with_details(json!({ "unknown": unknown })));
    }

    let mut patch = TicketPatch::default();
    if let Some(value) = map.get("title") {
        patch.title = Some(expect_string(value, "title")?);
    }
    if let Some(value) = map.get("status") {
        let status = expect_string(value, "status")?;
        patch.status = Some(TicketStatus::parse(&status).ok_or_else(|| invalid_status(&status))?);
    }
    if let Some(value) = map.get("theme") {
        patch.theme = match value {
            Value::Null => Some(None), // JSON null clears the field
            Value::String(slug) => Some(Some(slug.clone())),
            other => {
                return Err(type_error(other, "theme", "a theme slug string or null"));
            }
        };
    }
    if let Some(value) = map.get("release") {
        patch.release = match value {
            Value::Null => Some(None), // JSON null clears the field
            Value::Number(number) => match number.as_i64() {
                Some(release) => Some(Some(release)),
                None => {
                    return Err(TicketError::new(
                        ErrorKind::Invalid,
                        "release must be an integer or null (no floating point)",
                    ));
                }
            },
            other => {
                return Err(type_error(other, "release", "an integer or null"));
            }
        };
    }
    Ok(patch)
}

/// A required-string field: null and non-strings are `Invalid` (title and
/// status cannot be cleared, only changed or omitted).
fn expect_string(value: &Value, field: &str) -> Result<String, TicketError> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Null => Err(TicketError::new(
            ErrorKind::Invalid,
            format!("{field} cannot be null — omit the key to keep the current value"),
        )),
        other => Err(type_error(other, field, "a string")),
    }
}

fn type_error(value: &Value, field: &str, expected: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!("field {field:?} must be {expected}, got {}", kind_of(value)),
    )
    .with_details(json!({ "field": field, "got": kind_of(value), "expected": expected }))
}

fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "an integer",
        Value::Number(_) => "a float",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}
