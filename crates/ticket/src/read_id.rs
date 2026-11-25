//! The start of a ticket id on the command line (TCK-rzaz, SPEC §6 "Part of
//! an id"; ADR 0005 §3.5): a command that only reads takes it, a command
//! that writes refuses it and names what it may mean.
//!
//! [`read`] is the one way in: the `cmd_*` wrapper of a read runs its core
//! through it, and the core gets a whole id. The cores themselves, which the
//! server shares, resolve whole ids only (`Store::resolve_ticket_id`), so
//! neither a write nor the HTTP API takes a part, and none is ever stored.
//! The query language is its own reader of parts, also over the API
//! (`query/eval.rs`).

use serde_json::{json, Map, Value};

use crate::cli::CliContext;
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::project::resolution::{resolve, resolve_quiet, ResolvedProject};
use crate::store::ReadId;

/// Run a core that only reads on the ticket `raw` names, whole or by its
/// start; a note says which one the start named.
pub fn read(
    raw: &str,
    ctx: &CliContext,
    core: impl FnOnce(&mut ResolvedProject, &str) -> Result<Output, TicketError>,
) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    let ReadId { id, part_of } = resolved.store.resolve_read_id(&resolved.shortcode, raw)?;
    let mut out = core(&mut resolved, &id)?;
    if let Some(title) = part_of {
        out.notes.push(format!("{} is {id} · {title}", raw.trim()));
    }
    Ok(out)
}

/// `err`, the failure of a command that writes, plus what those of the
/// `given` ids that are not whole may mean. `err` as it is when all are
/// whole or name nothing.
pub fn suggest(
    mut err: TicketError,
    resolved: &ResolvedProject,
    given: &[impl AsRef<str>],
) -> TicketError {
    let mut entries: Vec<Value> = Vec::new();
    for raw in given.iter().map(AsRef::as_ref) {
        // The failure stands whatever this look-up does.
        let matches = resolved.store.id_matches(&resolved.shortcode, raw);
        let Some(matches) = matches.ok().filter(|found| !found.tickets.is_empty()) else {
            continue;
        };
        let entry = matches.json(raw);
        if entries.contains(&entry) {
            continue;
        }
        err.message.push_str(&format!(
            "\n{} is not a whole ticket id, and a command that writes needs one. It may mean:{}",
            raw.trim(),
            matches.lines()
        ));
        entries.push(entry);
    }
    if !entries.is_empty() {
        if err.details.is_null() {
            err.details = Value::Object(Map::new());
        }
        if let Value::Object(details) = &mut err.details {
            match details.get_mut("partial_ids").and_then(Value::as_array_mut) {
                Some(list) => list.extend(entries),
                None => {
                    details.insert("partial_ids".into(), json!(entries));
                }
            }
        }
    }
    err
}

/// [`suggest`] in the project of `ctx`.
pub fn suggest_in(err: TicketError, ctx: &CliContext, given: &[String]) -> TicketError {
    // A database that failed is not asked again.
    if given.is_empty() || err.kind == ErrorKind::Storage {
        return err;
    }
    match resolve_quiet(ctx) {
        Ok(resolved) => suggest(err, &resolved, given),
        Err(_) => err,
    }
}
