//! Purge propagation (TCK-0132): `<task_dir>/_purged.log`, an append-only
//! event log git merges with `merge=union` (init's `.gitattributes`
//! block). A purge removes a ticket's directory and rows; without the log
//! another clone would only see the directory vanish and report the
//! ticket `missing` forever.
//!
//! - One line per event: `purge <ID> <timestamp>`, or `restore <ID>
//!   <timestamp>` when `--keep-file` resurrects a purged ticket. An
//!   optional fourth field is reserved for TCK-0137's actor and ignored.
//! - The fold is order-independent: the latest entry per id wins, and on
//!   an equal timestamp `restore` wins (the non-destructive side). Blank
//!   lines, git conflict markers and malformed lines are skipped — a union
//!   merge of two valid logs is again a valid log.
//! - `ticket task <ID> delete --purge` appends a `purge` line in the same
//!   pass as [`super::purge_ticket`]; the sync import pass reads the log
//!   first and purges every listed id that still has a row (a conflict
//!   when its directory still carries local files), and adoption refuses
//!   a directory whose id is listed (a stale branch reintroducing it).
//! - The file is not `mirror_state` tracked: it is never regenerated, only
//!   appended to.

use std::collections::{BTreeMap, HashMap};

use crate::clock::now_utc;
use crate::error::{ErrorKind, TicketError};
use crate::project::resolution::ResolvedProject;

/// The log's file name inside the task dir.
pub use crate::consts::PURGED_LOG;

/// One event kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PurgeKind {
    Purge,
    Restore,
}

impl PurgeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PurgeKind::Purge => "purge",
            PurgeKind::Restore => "restore",
        }
    }
}

/// One parsed log line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurgeEntry {
    pub kind: PurgeKind,
    pub id: String,
    pub at: String,
}

/// Parse one line (`None` for blank, marker or malformed lines).
pub fn parse_line(line: &str) -> Option<PurgeEntry> {
    let mut fields = line.split_whitespace();
    let kind = match fields.next()? {
        "purge" => PurgeKind::Purge,
        "restore" => PurgeKind::Restore,
        _ => return None,
    };
    let id = fields.next()?.to_string();
    let at = fields.next()?.to_string();
    // A fourth field (TCK-0137's actor) is tolerated; a fifth is not.
    let _actor = fields.next();
    if fields.next().is_some() || crate::ids::split(&id).is_none() {
        return None;
    }
    if chrono::NaiveDateTime::parse_from_str(&at, crate::clock::TS_FORMAT).is_err() {
        return None;
    }
    Some(PurgeEntry { kind, id, at })
}

/// Fold a log's text: the winning entry per id (latest timestamp; on a
/// tie `restore` beats `purge`), keyed by id.
pub fn fold(text: &str) -> BTreeMap<String, PurgeEntry> {
    let mut out: BTreeMap<String, PurgeEntry> = BTreeMap::new();
    for entry in text.lines().filter_map(parse_line) {
        let wins = match out.get(&entry.id) {
            None => true,
            Some(current) => (&entry.at, entry.kind) > (&current.at, current.kind),
        };
        if wins {
            out.insert(entry.id.clone(), entry);
        }
    }
    out
}

/// The project-root-relative path of the log.
pub fn rel_path(resolved: &ResolvedProject) -> Result<String, TicketError> {
    Ok(format!(
        "{}/{PURGED_LOG}",
        super::relative_task_dir(resolved)?
    ))
}

/// The log's text (empty when the file does not exist).
pub fn read(resolved: &ResolvedProject) -> Result<String, TicketError> {
    let path = resolved.task_dir.join(PURGED_LOG);
    match std::fs::read(&path) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(TicketError::new(
            ErrorKind::Io,
            format!("cannot read {}: {err}", path.display()),
        )),
    }
}

/// Ids whose latest log entry is a purge, with the purge timestamp.
pub fn purged_ids(resolved: &ResolvedProject) -> Result<HashMap<String, String>, TicketError> {
    Ok(fold(&read(resolved)?)
        .into_values()
        .filter(|entry| entry.kind == PurgeKind::Purge)
        .map(|entry| (entry.id, entry.at))
        .collect())
}

/// Append one event (atomic rewrite of the whole log through the mirror's
/// temp-file path; the caller holds the mirror lock).
pub fn append(resolved: &ResolvedProject, kind: PurgeKind, id: &str) -> Result<(), TicketError> {
    let _lock = super::lock::acquire(resolved)?;
    let mut text = read(resolved)?;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("{} {id} {}\n", kind.as_str(), now_utc()));
    std::fs::create_dir_all(&resolved.task_dir).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!(
                "cannot create the task directory {}: {err}",
                resolved.task_dir.display()
            ),
        )
    })?;
    let rel_task = super::relative_task_dir(resolved)?;
    super::write_mirror_file_unrecorded(resolved, &rel_task, PURGED_LOG, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_takes_the_latest_entry_and_restore_wins_ties() {
        let text = "purge TST-k3v9 2026-08-24T10:00:00Z\n\
                    restore TST-k3v9 2026-08-24T09:00:00Z\n\
                    purge TST-k3v9 2026-08-24T10:00:00Z\n\
                    <<<<<<< ours\n\
                    =======\n\
                    garbage line\n\
                    purge TST-m4x2 2026-08-24T11:00:00Z alice\n\
                    purge TST-m4x2 2026-08-24T11:00:00Z\n\
                    restore TST-m4x2 2026-08-24T11:00:00Z\n\
                    purge TST-p7q8 not-a-time\n";
        let folded = fold(text);
        assert_eq!(folded["TST-k3v9"].kind, PurgeKind::Purge);
        assert_eq!(
            folded["TST-m4x2"].kind,
            PurgeKind::Restore,
            "tie: restore wins"
        );
        assert!(!folded.contains_key("TST-p7q8"));
        // order independence
        let mut lines: Vec<&str> = text.lines().collect();
        lines.reverse();
        assert_eq!(fold(&lines.join("\n")), folded);
    }

    #[test]
    fn a_later_restore_beats_an_earlier_purge() {
        let folded =
            fold("purge TST-k3v9 2026-08-24T10:00:00Z\nrestore TST-k3v9 2026-08-24T10:00:01Z\n");
        assert_eq!(folded["TST-k3v9"].kind, PurgeKind::Restore);
    }
}
