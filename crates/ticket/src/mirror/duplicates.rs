//! Duplicate-id ticket directories (TCK-0103). The DB is gitignored, so two
//! branches or worktrees allocate the next id independently; git then
//! merges `KITE-0004-FromA/` and `KITE-0004-FromB/` without any conflict.
//! Two directories carrying one id are two tickets the engine cannot tell
//! apart, so it never picks: the sync audit reports a **conflict** per
//! directory (exit 2), and every writer that would locate the id's
//! directory — regeneration, the import pass, asset ops, keep-file/keep-db,
//! purge — refuses to touch either one (no rename, no overwrite, no
//! adoption) until a human moves one directory to a free id.
//!
//! The resolution is manual and copy-pasteable: rename the directory to
//! `<NEXT-ID>-<slug>`, set `id: <NEXT-ID>` in its `ticket.md` frontmatter,
//! then re-run `ticket sync` (which adopts it). `<NEXT-ID>` is the next
//! id nothing can collide with: `max(counter, highest <ID>-* directory
//! number) + 1` — the same floor `task new` allocates from (TCK-0102).

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::error::{ErrorKind, TicketError};
use crate::hashes::file_hash;
use crate::project::resolution::ResolvedProject;
use crate::store::format_ticket_id;

use super::import::ConflictRecord;
use super::{dir_ticket_number, highest_dir_number, relative_task_dir, scan_owned_dirs};

/// One id carried by two or more task-dir directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateId {
    /// The shared id (`KITE-0004`).
    pub id: String,
    /// Every directory carrying it, project-root-relative, sorted.
    pub dirs: Vec<String>,
    /// The directory this checkout's `mirror_state` records for the id
    /// (it is that DB row's mirror) — the one the hint says to keep.
    pub registered: Option<String>,
    /// The next free id: `max(counter, highest directory number) + 1`.
    pub next_free_id: String,
}

impl DuplicateId {
    /// The directory the hint suggests moving: the last one that is not
    /// this checkout's registered mirror of the id (moving the registered
    /// one would hand its DB row — comments, questions — the other
    /// directory's content).
    pub fn movable(&self) -> &str {
        self.dirs
            .iter()
            .rev()
            .find(|dir| Some(dir.as_str()) != self.registered.as_deref())
            .or_else(|| self.dirs.last())
            .map(String::as_str)
            .unwrap_or_default()
    }

    /// Where `dir` lands when it moves to the free id: same parent, same
    /// slug, the id prefix swapped (`…/KITE-0004-FromB` → `…/KITE-0005-FromB`).
    pub fn move_target(&self, dir: &str) -> String {
        let (parent, name) = dir.rsplit_once('/').unwrap_or(("", dir));
        let slug = name.strip_prefix(&format!("{}-", self.id)).unwrap_or(name);
        let moved = format!("{}-{slug}", self.next_free_id);
        if parent.is_empty() {
            moved
        } else {
            format!("{parent}/{moved}")
        }
    }

    /// The copy-pasteable move of `dir` (shell-quoted only when needed).
    pub fn move_command(&self, dir: &str) -> String {
        format!(
            "mv {} {}",
            shell_word(dir),
            shell_word(&self.move_target(dir))
        )
    }

    /// The frontmatter step that must follow the move (adoption checks the
    /// `id:` line against the directory name).
    pub fn set_id_step(&self, dir: &str) -> String {
        format!(
            "set `id: {}` in {}/ticket.md",
            self.next_free_id,
            self.move_target(dir)
        )
    }

    /// The one-line conflict reason (every directory named).
    pub fn reason(&self) -> String {
        format!(
            "duplicate id: {} is carried by {} directories ({}) — neither is synced or written \
             until one moves to a free id",
            self.id,
            self.dirs.len(),
            self.dirs.join(", ")
        )
    }

    /// The whole manual fix in one line (errors, warnings): move the
    /// suggested directory, fix its frontmatter id, re-run sync.
    pub fn hint(&self) -> String {
        let dir = self.movable();
        format!(
            "move one to a free id: {}, {}, then re-run `ticket sync`",
            self.move_command(dir),
            self.set_id_step(dir)
        )
    }

    /// The two `ticket sync` report lines under one directory's conflict
    /// entry (the `resolve:` shape of the keep-file/keep-db listing).
    pub fn resolve_lines(&self, dir: &str) -> [String; 2] {
        if self.registered.as_deref() == Some(dir) {
            let others = if self.dirs.len() > 2 {
                "the other directories"
            } else {
                "the other directory"
            };
            return [
                format!(
                    "      resolve: keep — this checkout's database registers {} here",
                    self.id
                ),
                format!("            and move {others}"),
            ];
        }
        [
            format!("      resolve: {}", self.move_command(dir)),
            format!(
                "            then {} and re-run ticket sync",
                self.set_id_step(dir)
            ),
        ]
    }

    /// The `--json` `commands` object of one directory's record.
    pub fn commands_json(&self, dir: &str) -> Value {
        if self.registered.as_deref() == Some(dir) {
            return json!({ "keep": dir });
        }
        json!({
            "move": self.move_command(dir),
            "set_id": format!("id: {}", self.next_free_id),
            "in": format!("{}/ticket.md", self.move_target(dir)),
            "then": "ticket sync",
        })
    }

    /// The additive `duplicate` object on a record's `--json`.
    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "dirs": self.dirs,
            "registered": self.registered,
            "next_free_id": self.next_free_id,
        })
    }

    /// One conflict record per directory (path = the directory itself;
    /// `file_hash` = its `ticket.md` bytes when readable).
    pub fn records(&self, resolved: &ResolvedProject, db_rev: &str) -> Vec<ConflictRecord> {
        self.dirs
            .iter()
            .map(|dir| ConflictRecord {
                path: dir.clone(),
                file_hash: std::fs::read(resolved.root.join(format!("{dir}/ticket.md")))
                    .map(|bytes| file_hash(&bytes))
                    .unwrap_or_default(),
                db_rev: db_rev.to_string(),
                reason: self.reason(),
                duplicate: Some(self.clone()),
            })
            .collect()
    }

    /// The refusal a writer returns instead of picking a directory.
    pub fn error(&self) -> TicketError {
        TicketError::new(
            ErrorKind::Conflict,
            format!(
                "{} is carried by {} directories ({}) — refusing to pick one; {}",
                self.id,
                self.dirs.len(),
                self.dirs.join(", "),
                self.hint()
            ),
        )
        .with_details(self.json())
    }
}

/// Every id of this project carried by two or more task-dir directories,
/// sorted by id — the sync audit's view. One readdir; the stats run only
/// for names whose id already repeats.
pub fn duplicate_ids(resolved: &ResolvedProject) -> Result<Vec<DuplicateId>, TicketError> {
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    match std::fs::read_dir(&resolved.task_dir) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let Some(num) = dir_ticket_number(&name, &resolved.shortcode) else {
                    continue;
                };
                let id = format_ticket_id(&resolved.shortcode, num);
                // The exact `<ID>-` prefix regeneration's scan matches.
                if name.starts_with(&format!("{id}-")) {
                    groups.entry(id).or_default().push(name);
                }
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(TicketError::new(
                ErrorKind::Io,
                format!(
                    "cannot list the task directory {}: {err}",
                    resolved.task_dir.display()
                ),
            ));
        }
    }
    groups.retain(|_, names| names.len() >= 2);
    if groups.is_empty() {
        return Ok(Vec::new());
    }
    let rel_task = relative_task_dir(resolved)?;
    let mut next_free: Option<String> = None;
    let mut out = Vec::new();
    for (id, names) in groups {
        let names: Vec<String> = names
            .into_iter()
            .filter(|name| resolved.task_dir.join(name).is_dir())
            .collect();
        if let Some(duplicate) = carriers(resolved, &rel_task, &id, names, &mut next_free)? {
            out.push(duplicate);
        }
    }
    Ok(out)
}

/// The single-id form: `Some` when two or more directories carry `id`
/// (one readdir — the writers' guard).
pub fn duplicate_of(
    resolved: &ResolvedProject,
    id: &str,
) -> Result<Option<DuplicateId>, TicketError> {
    let rel_task = relative_task_dir(resolved)?;
    let names = scan_owned_dirs(resolved, &rel_task, id)?;
    from_owned_dirs(resolved, &rel_task, id, names)
}

/// [`duplicate_of`] over an already-scanned owned-directory list
/// (regeneration scans once and reuses it).
pub(crate) fn from_owned_dirs(
    resolved: &ResolvedProject,
    rel_task: &str,
    id: &str,
    names: Vec<String>,
) -> Result<Option<DuplicateId>, TicketError> {
    carriers(resolved, rel_task, id, names, &mut None)
}

/// Writers' guard: a Conflict error (with the manual fix) when `id` is
/// duplicated — for operations that cannot report "file side preserved"
/// (asset bytes, conflict resolution, purge).
pub fn ensure_unique_dir(resolved: &ResolvedProject, id: &str) -> Result<(), TicketError> {
    match duplicate_of(resolved, id)? {
        Some(duplicate) => Err(duplicate.error()),
        None => Ok(()),
    }
}

/// Whether a directory under the task dir holds a `ticket.md` — what
/// makes an `<ID>-*` directory a ticket (adoption's shape), as opposed to
/// a stray or emptied directory (a bare `<ID>-Other/` next to a ticket's
/// directory stays the rename path's foreign occupant, `-2` suffix).
pub(crate) fn has_ticket_md(resolved: &ResolvedProject, rel_dir: &str) -> bool {
    resolved.root.join(rel_dir).join("ticket.md").is_file()
}

/// The duplicate among `names` (owned `<ID>-*` directories, on disk):
/// the directories that CARRY the id — those holding a `ticket.md`, plus
/// the one this checkout's `mirror_state` registers for the id (a ticket's
/// directory even with its `ticket.md` deleted). Two or more → `Some`.
/// `next_free` memoizes the free id across a batch.
fn carriers(
    resolved: &ResolvedProject,
    rel_task: &str,
    id: &str,
    names: Vec<String>,
    next_free: &mut Option<String>,
) -> Result<Option<DuplicateId>, TicketError> {
    if names.len() < 2 {
        return Ok(None);
    }
    let states = resolved
        .store
        .mirror_states_with_prefix(&format!("{rel_task}/{id}-"))?;
    let registered = super::state_dir_of(&states).map(|dir| dir.to_string_lossy().into_owned());
    let mut dirs: Vec<String> = names
        .iter()
        .map(|name| format!("{rel_task}/{name}"))
        .filter(|dir| registered.as_deref() == Some(dir.as_str()) || has_ticket_md(resolved, dir))
        .collect();
    if dirs.len() < 2 {
        return Ok(None);
    }
    dirs.sort();
    let next_free_id = match next_free {
        Some(id) => id.clone(),
        None => {
            let id = next_free_id(resolved)?;
            *next_free = Some(id.clone());
            id
        }
    };
    Ok(Some(DuplicateId {
        id: id.to_string(),
        registered: registered.filter(|dir| dirs.contains(dir)),
        dirs,
        next_free_id,
    }))
}

/// `max(ticket counter, highest <ID>-* directory number) + 1`, formatted.
fn next_free_id(resolved: &ResolvedProject) -> Result<String, TicketError> {
    let counter = resolved
        .store
        .list_counters()?
        .into_iter()
        .find(|counter| counter.name == "ticket")
        .map(|counter| counter.value)
        .unwrap_or(0);
    let floor = highest_dir_number(resolved)?;
    Ok(format_ticket_id(
        &resolved.shortcode,
        counter.max(floor) + 1,
    ))
}

/// A path as one shell word: bare when it is plainly safe, single-quoted
/// otherwise (task dirs are configurable and may hold spaces).
fn shell_word(path: &str) -> String {
    if !path.is_empty()
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-./+@%,:".contains(&b))
    {
        path.to_string()
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}
