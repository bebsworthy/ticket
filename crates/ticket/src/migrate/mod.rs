//! `ticket migrate ids [--dry-run]` (TCK-0128): the one-shot conversion of
//! every registered project from sequential ids (`TCK-0042`) to hash ids
//! (`TCK-k3v9`). This module is the removable part of TCK-0128 — the id
//! rules ([`crate::ids`]) and the alias table stay forever.
//!
//! One run covers **every** registry project (the global `--project` is
//! refused): mentions are rewritten across projects, so all maps must be
//! known before anything is written. Per project:
//!
//! 1. **Select** — registry order; a missing path is skipped with a note.
//! 2. **Preflight** (nothing written) — already migrated (no legacy id row
//!    and no legacy `<SC>-NNNN-*` directory) → `already`. Refused (skipped
//!    with a reason, overall exit 1): tracked changes anywhere in the repo,
//!    or anything (tracked or untracked) under the task dir; a `ticket
//!    sync` audit that is not clean.
//! 3. **Map** — every selected project's map first. Old ids in local `num`
//!    order; `h = base32(sha256("ticket-id-v1\0{sc}\0{old}"))`; the suffix
//!    is its first `suffix_len(rows)` chars, extended one char at a time
//!    while all digits or already assigned. Deterministic: two clones (or
//!    a re-run) produce the same map.
//! 4. **Back up** — `VACUUM INTO .ticket/ticket.db.pre-ids-<utc>`; a
//!    non-git project also copies the task dir to
//!    `.ticket/tasks.pre-ids-<utc>/`. Then the marker
//!    `.ticket/MIGRATING-IDS` (backup path + map): while it exists every
//!    other command refuses the project.
//! 5. **Database** — ONE transaction ([`crate::store::Store::migrate_ticket_ids`]).
//! 6. **Files** (resumable, driven by `ticket_aliases`) — rename each
//!    `<old>-<slug>` directory to `<new>-<slug>`, force-regenerate every
//!    ticket and retire `_board.md` (TCK-0133), re-audit: clean → the marker goes; otherwise
//!    exit 2 and the marker stays.
//! 7. **Commit** — per repo, through [`crate::mirror::git::run`].
//!
//! A crash after step 5 resumes at step 6 on the next run (the marker is
//! present; the dirty-tree check is waived under the task dir).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::cli::CliContext;
use crate::consts::{MIGRATING_IDS_MARKER, TICKET_DB_FILE, TICKET_DIR_NAME};
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::ids;
use crate::mirror;
use crate::project::config::read_config;
use crate::project::registry::{Registry, RegistryEntry};
use crate::project::resolution::ResolvedProject;
use crate::store::Store;

/// How many `old → new` pairs the dry run prints per project.
const MAP_HEAD: usize = 3;

/// One project's verdict and results.
#[derive(Debug, Clone)]
struct ProjectRun {
    shortcode: String,
    root: PathBuf,
    task_dir: PathBuf,
    /// Git toplevel (None = not in a git repo).
    repo: Option<PathBuf>,
    tickets: usize,
    length: Option<usize>,
    status: Status,
    mentions: usize,
    backup: Option<String>,
    commit: Option<String>,
    map: Vec<(String, String)>,
    /// A crashed run's marker is present: resume at the file step.
    resume: bool,
    notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Status {
    /// Will migrate (dry run) / migrated.
    Migrate,
    Already,
    Skipped(String),
    /// Files did not converge: the marker stays (exit 2).
    Incomplete(String),
}

impl Status {
    fn word(&self, dry_run: bool) -> String {
        match self {
            Status::Migrate if dry_run => "would migrate".to_string(),
            Status::Migrate => "migrated".to_string(),
            Status::Already => "already".to_string(),
            Status::Skipped(reason) => format!("skipped: {reason}"),
            Status::Incomplete(reason) => format!("incomplete: {reason}"),
        }
    }
}

/// `ticket migrate ids` (env wrapper).
pub fn cmd_migrate_ids(dry_run: bool, ctx: &CliContext) -> Result<Output, TicketError> {
    if let Some(code) = &ctx.project {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "`ticket migrate ids` migrates every registered project in one run (mentions \
                 are rewritten across projects) — drop --project / TICKET_PROJECT ({code})"
            ),
        ));
    }
    let registry = Registry::load_default()?;
    migrate_ids_with(&registry, dry_run)
}

/// The migration core over an explicit registry (tests drive this).
pub fn migrate_ids_with(registry: &Registry, dry_run: bool) -> Result<Output, TicketError> {
    let mut runs: Vec<ProjectRun> = Vec::new();
    let mut handles: Vec<Option<ResolvedProject>> = Vec::new();
    for entry in registry.entries() {
        let (run, resolved) = select(entry)?;
        runs.push(run);
        handles.push(resolved);
    }

    // Step 2: preflight (read-only).
    for (run, resolved) in runs.iter_mut().zip(&handles) {
        if let Some(resolved) = resolved {
            preflight(run, resolved)?;
        }
    }

    // Step 3: every map first (cross-project mentions need all of them).
    for (run, resolved) in runs.iter_mut().zip(&handles) {
        if let (Some(resolved), Status::Migrate) = (resolved, &run.status) {
            if !run.resume {
                build_map(run, resolved)?;
            }
        }
    }
    let mentions_map = global_map(&runs, &handles)?;
    let shortcodes: Vec<String> = registry
        .entries()
        .iter()
        .map(|entry| entry.shortcode.clone())
        .collect();
    let rewrite = |text: &str| rewrite_mentions(text, &shortcodes, &mentions_map);

    if dry_run {
        for (run, resolved) in runs.iter_mut().zip(&handles) {
            if let (Some(resolved), Status::Migrate) = (resolved, &run.status) {
                if !run.resume {
                    let rel_task = mirror::relative_task_dir(resolved)?;
                    let report = resolved
                        .store
                        .migrate_ticket_ids(&run.map, &rel_task, &rewrite, true)?;
                    run.mentions = report.mentions;
                } else {
                    run.notes
                        .push("resume: the database is migrated; files pending".into());
                }
            }
        }
        return render(&runs, true);
    }

    // Steps 4–6 per project.
    for (run, resolved) in runs.iter_mut().zip(&handles) {
        let Some(resolved) = resolved else { continue };
        if run.status != Status::Migrate {
            continue;
        }
        if !run.resume {
            backup_and_mark(run, resolved)?;
            let rel_task = mirror::relative_task_dir(resolved)?;
            let report = {
                let _lock = mirror::lock::acquire(resolved)?;
                resolved
                    .store
                    .migrate_ticket_ids(&run.map, &rel_task, &rewrite, false)?
            };
            run.mentions = report.mentions;
            poison("after-db");
        } else {
            run.notes
                .push("resumed an interrupted run at the file step".to_string());
            run.map = resolved
                .store
                .list_aliases()?
                .into_iter()
                .filter(|(old, _)| ids::is_legacy_id(&run.shortcode, old))
                .collect();
        }
        files(run, resolved)?;
    }

    // Step 7: one commit per repo.
    commit_per_repo(&mut runs, &handles)?;
    render(&runs, false)
}

/// Step 1: open the project behind one registry entry (bypassing the
/// marker check — this command is what finishes a marked run).
fn select(entry: &RegistryEntry) -> Result<(ProjectRun, Option<ResolvedProject>), TicketError> {
    let mut run = ProjectRun {
        shortcode: entry.shortcode.clone(),
        root: entry.path.clone(),
        task_dir: entry.task_dir.clone(),
        repo: None,
        tickets: 0,
        length: None,
        status: Status::Migrate,
        mentions: 0,
        backup: None,
        commit: None,
        map: Vec::new(),
        resume: false,
        notes: Vec::new(),
    };
    if !entry.path.is_dir() {
        run.status = Status::Skipped(format!("path {} is missing", entry.path.display()));
        return Ok((run, None));
    }
    let config = match read_config(&entry.path) {
        Ok(Some(config)) => config,
        Ok(None) => {
            run.status = Status::Skipped("no .ticket/config.toml".to_string());
            return Ok((run, None));
        }
        Err(err) => {
            run.status = Status::Skipped(err.message);
            return Ok((run, None));
        }
    };
    if config.shortcode != entry.shortcode {
        run.status = Status::Skipped(format!(
            "the config declares shortcode {} — fix the registry first",
            config.shortcode
        ));
        return Ok((run, None));
    }
    run.task_dir = config.absolute_task_dir(&entry.path);
    let store = Store::open(&entry.path)?;
    let resolved = ResolvedProject {
        shortcode: entry.shortcode.clone(),
        root: entry.path.clone(),
        task_dir: run.task_dir.clone(),
        store,
        via_worktree: None,
        actor: crate::actor::ActorSource::Fixed(None),
    };
    run.repo = git_toplevel(&resolved)?;
    run.resume = marker_path(&resolved.root).exists();
    Ok((run, Some(resolved)))
}

/// Step 2.
fn preflight(run: &mut ProjectRun, resolved: &ResolvedProject) -> Result<(), TicketError> {
    let all_ids = resolved.store.ticket_ids_by_num()?;
    run.tickets = all_ids.len();
    if !run.resume {
        let legacy_rows = all_ids
            .iter()
            .any(|id| ids::is_legacy_id(&run.shortcode, id));
        if !legacy_rows && !has_legacy_dir(resolved)? {
            run.status = Status::Already;
            return Ok(());
        }
    }
    if let Some(reason) = dirty_tree(resolved, run.resume)? {
        run.status = Status::Skipped(reason);
        return Ok(());
    }
    if !run.resume {
        if let Some(reason) = crate::sync::audit_attention(resolved)? {
            run.status = Status::Skipped(format!("sync audit not clean: {reason}"));
        }
    }
    Ok(())
}

/// Whether the task dir still holds a legacy `<SC>-NNNN-*` directory.
fn has_legacy_dir(resolved: &ResolvedProject) -> Result<bool, TicketError> {
    let Ok(entries) = std::fs::read_dir(&resolved.task_dir) else {
        return Ok(false);
    };
    Ok(entries.flatten().any(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        mirror::dir_ticket_id(&name, &resolved.shortcode)
            .is_some_and(|id| ids::is_legacy_id(&resolved.shortcode, id))
            && entry.path().is_dir()
    }))
}

/// The dirty-tree rule (resolved 2026-11-13): refuse on tracked changes
/// anywhere in the repo, and on anything (tracked or untracked) under the
/// task dir; untracked files elsewhere are ignored. A resume waives the
/// task dir (the crashed run's renames live there). Not a git repo →
/// nothing to check.
fn dirty_tree(resolved: &ResolvedProject, resume: bool) -> Result<Option<String>, TicketError> {
    let Some(toplevel) = git_toplevel(resolved)? else {
        return Ok(None);
    };
    let out = mirror::git::run(
        resolved,
        ["status", "--porcelain", "--untracked-files=all", "-z"],
    )?;
    if !out.success() {
        return Ok(Some(format!("git status failed: {}", out.stderr.trim())));
    }
    let task_rel = resolved
        .task_dir
        .strip_prefix(&toplevel)
        .ok()
        .map(|rel| rel.to_string_lossy().replace('\\', "/"));
    let mut entries = out.stdout.split('\0').filter(|entry| entry.len() > 3);
    let mut offending: Vec<String> = Vec::new();
    while let Some(entry) = entries.next() {
        let code = &entry[..2];
        let path = &entry[3..];
        if code.starts_with('R') || code.starts_with('C') {
            let _ = entries.next(); // the rename's source path
        }
        let under_task = task_rel
            .as_deref()
            .is_some_and(|task| path == task || path.starts_with(&format!("{task}/")));
        if resume && under_task {
            continue;
        }
        if code != "??" || under_task {
            offending.push(path.to_string());
        }
    }
    if offending.is_empty() {
        return Ok(None);
    }
    let shown: Vec<&str> = offending.iter().take(3).map(String::as_str).collect();
    let more = if offending.len() > 3 {
        format!(" (+{} more)", offending.len() - 3)
    } else {
        String::new()
    };
    Ok(Some(format!(
        "dirty working tree: {}{more} — commit or stash first",
        shown.join(", ")
    )))
}

/// `git rev-parse --show-toplevel`, or None outside a repo / without git.
fn git_toplevel(resolved: &ResolvedProject) -> Result<Option<PathBuf>, TicketError> {
    let out = match mirror::git::run(resolved, ["rev-parse", "--show-toplevel"]) {
        Ok(out) => out,
        Err(err) if err.kind == ErrorKind::Io => return Ok(None), // no git binary
        Err(err) => return Err(err),
    };
    if !out.success() {
        return Ok(None);
    }
    let top = PathBuf::from(out.stdout.trim());
    Ok(Some(top.canonicalize().unwrap_or(top)))
}

/// Step 3: one project's deterministic map.
fn build_map(run: &mut ProjectRun, resolved: &ResolvedProject) -> Result<(), TicketError> {
    let all_ids = resolved.store.ticket_ids_by_num()?;
    let sc = &run.shortcode;
    let length = ids::suffix_len(all_ids.len().max(1) as u64);
    let mut assigned: HashSet<String> = all_ids
        .iter()
        .filter(|id| ids::is_hash_id(sc, id))
        .cloned()
        .collect();
    let mut map = Vec::new();
    for old in all_ids.iter().filter(|id| ids::is_legacy_id(sc, id)) {
        let new = derive_id(sc, old, length, &assigned);
        assigned.insert(new.clone());
        map.push((old.clone(), new));
    }
    run.length = Some(length);
    run.map = map;
    Ok(())
}

/// The migrated id of `old`: the derivation stream's first `length`
/// chars, extended while all digits or taken.
pub fn derive_id(shortcode: &str, old: &str, length: usize, taken: &HashSet<String>) -> String {
    let stream = ids::migration_stream(shortcode, old);
    let mut len = length.min(stream.len());
    loop {
        let suffix = &stream[..len];
        let id = format!("{shortcode}-{suffix}");
        if (ids::is_hash_suffix(suffix) && !taken.contains(&id)) || len >= stream.len() {
            return id;
        }
        len += 1;
    }
}

/// Every old → new pair a mention may name: this run's maps plus the
/// aliases of projects migrated earlier.
fn global_map(
    runs: &[ProjectRun],
    handles: &[Option<ResolvedProject>],
) -> Result<HashMap<String, String>, TicketError> {
    let mut out = HashMap::new();
    for (run, resolved) in runs.iter().zip(handles) {
        if let Some(resolved) = resolved {
            for (old, new) in resolved.store.list_aliases()? {
                out.insert(old, new);
            }
        }
        for (old, new) in &run.map {
            out.insert(old.clone(), new.clone());
        }
    }
    Ok(out)
}

/// The mention rule (TCK-0128): a token `<SC>-<D>` is rewritten only when
/// `<SC>` is a registered shortcode (exact case), `D` a maximal digit run,
/// the char before `<SC>` absent or not `[A-Za-z0-9-]`, the char after `D`
/// absent or not `[A-Za-z0-9]` (`-` allowed: `TCK-0042-Slug/` becomes the
/// new directory name), and `<SC>-<D>` a key of the map. Code spans are
/// included; `tck-0042`, `TCK-42`, bare numbers and unknown shortcodes are
/// left alone. Returns the rewritten text and the number of mentions.
pub fn rewrite_mentions(
    text: &str,
    shortcodes: &[String],
    map: &HashMap<String, String>,
) -> (String, usize) {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut count = 0usize;
    let mut copied = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        // A maximal digit run starting at i, preceded by '-'.
        if !(bytes[i].is_ascii_digit() && i > 0 && bytes[i - 1] == b'-')
            || (i > 0 && bytes[i - 1].is_ascii_digit())
        {
            i += 1;
            continue;
        }
        let start = i;
        let mut end = i;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        let after_ok = bytes.get(end).is_none_or(|b| !b.is_ascii_alphanumeric());
        let dash = start - 1;
        let mut hit: Option<(usize, &String)> = None;
        if after_ok {
            for sc in shortcodes {
                let Some(sc_start) = dash.checked_sub(sc.len()) else {
                    continue;
                };
                if text.get(sc_start..dash) != Some(sc.as_str()) {
                    continue;
                }
                let before_ok = sc_start == 0
                    || !(bytes[sc_start - 1].is_ascii_alphanumeric()
                        || bytes[sc_start - 1] == b'-');
                if !before_ok {
                    continue;
                }
                if let Some(new) = map.get(&text[sc_start..end]) {
                    if hit.is_none_or(|(prev, _)| sc_start < prev) {
                        hit = Some((sc_start, new));
                    }
                }
            }
        }
        if let Some((sc_start, new)) = hit {
            if sc_start >= copied {
                out.push_str(&text[copied..sc_start]);
                out.push_str(new);
                copied = end;
                count += 1;
            }
        }
        i = end;
    }
    out.push_str(&text[copied..]);
    (out, count)
}

/// Step 4: the backup + the marker.
fn backup_and_mark(run: &mut ProjectRun, resolved: &ResolvedProject) -> Result<(), TicketError> {
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let ticket_dir = resolved.root.join(TICKET_DIR_NAME);
    let db_backup = ticket_dir.join(format!("{TICKET_DB_FILE}.pre-ids-{stamp}"));
    resolved.store.backup_into(&db_backup)?;
    let mut backup = rel_to(&resolved.root, &db_backup);
    if run.repo.is_none() && resolved.task_dir.is_dir() {
        let tasks_backup = ticket_dir.join(format!("tasks.pre-ids-{stamp}"));
        copy_tree(&resolved.task_dir, &tasks_backup)?;
        backup = format!("{backup} + {}", rel_to(&resolved.root, &tasks_backup));
    }
    let marker = json!({
        "backup": backup,
        "map": run.map.iter().map(|(old, new)| json!([old, new])).collect::<Vec<_>>(),
    });
    let text = serde_json::to_string_pretty(&marker).map_err(|err| {
        TicketError::new(ErrorKind::Io, format!("cannot encode the marker: {err}"))
    })?;
    std::fs::write(marker_path(&resolved.root), format!("{text}\n"))?;
    run.backup = Some(backup);
    Ok(())
}

fn marker_path(root: &Path) -> PathBuf {
    root.join(TICKET_DIR_NAME).join(MIGRATING_IDS_MARKER)
}

fn rel_to(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

/// Recursive copy (the non-git task-dir backup).
fn copy_tree(from: &Path, to: &Path) -> Result<(), TicketError> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Step 6 (resumable): rename every aliased `<old>-<slug>` directory, then
/// force-regenerate every ticket and the board file, then re-audit.
fn files(run: &mut ProjectRun, resolved: &ResolvedProject) -> Result<(), TicketError> {
    let _lock = mirror::lock::acquire(resolved)?;
    let rel_task = mirror::relative_task_dir(resolved)?;
    let aliases: BTreeMap<String, String> = resolved
        .store
        .list_aliases()?
        .into_iter()
        .filter(|(old, _)| ids::is_legacy_id(&run.shortcode, old))
        .collect();
    let mut dirs: Vec<String> = match std::fs::read_dir(&resolved.task_dir) {
        Ok(entries) => entries
            .flatten()
            .filter(|entry| entry.path().is_dir())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => Vec::new(),
    };
    dirs.sort();
    let present: HashSet<String> = dirs
        .iter()
        .filter_map(|name| mirror::dir_ticket_id(name, &run.shortcode).map(str::to_string))
        .collect();
    for name in &dirs {
        let Some(old) = mirror::dir_ticket_id(name, &run.shortcode) else {
            continue;
        };
        let Some(new) = aliases.get(old) else {
            continue;
        };
        if present.contains(new) {
            continue; // already renamed (or a foreign dir — the audit reports it)
        }
        let slug = &name[old.len()..]; // "-<slug>…"
        let from = PathBuf::from(&rel_task).join(name);
        let to = PathBuf::from(&rel_task).join(format!("{new}{slug}"));
        mirror::rename_dir(resolved, &from, &to)?;
    }
    for id in resolved.store.ticket_ids_by_num()? {
        mirror::regenerate_ticket_forced(resolved, &id)?;
    }
    // TCK-0133: the board order lives in each ticket.md `rank:` line now;
    // the TCK-0080 `_board.md` (old ids) retires with this commit.
    mirror::board::retire_board_file(resolved)?;
    match crate::sync::audit_attention(resolved)? {
        None => {
            let marker = marker_path(&resolved.root);
            if marker.exists() {
                std::fs::remove_file(&marker)?;
            }
        }
        Some(reason) => run.status = Status::Incomplete(reason),
    }
    Ok(())
}

/// Step 7: `git add -A -- <task dirs>` + one commit per repo.
fn commit_per_repo(
    runs: &mut [ProjectRun],
    handles: &[Option<ResolvedProject>],
) -> Result<(), TicketError> {
    let mut repos: BTreeMap<PathBuf, Vec<usize>> = BTreeMap::new();
    for (index, run) in runs.iter().enumerate() {
        if run.status == Status::Migrate && handles[index].is_some() {
            if let Some(repo) = &run.repo {
                repos.entry(repo.clone()).or_default().push(index);
            }
        }
    }
    for (_, members) in repos {
        let Some(first) = members.first().copied() else {
            continue;
        };
        let Some(resolved) = handles[first].as_ref() else {
            continue;
        };
        let mut add: Vec<String> = vec!["add".into(), "-A".into(), "--".into()];
        for index in &members {
            add.push(runs[*index].task_dir.to_string_lossy().into_owned());
        }
        let staged = mirror::git::run(resolved, &add)?;
        let failure = |runs: &mut [ProjectRun], message: String| {
            for index in &members {
                runs[*index].commit = Some(format!("failed: {message}"));
            }
        };
        if !staged.success() {
            failure(runs, staged.stderr.trim().to_string());
            continue;
        }
        let codes: Vec<String> = members
            .iter()
            .map(|index| runs[*index].shortcode.clone())
            .collect();
        let subject = format!(
            "chore: migrate ticket ids to hash ids ({})",
            codes.join(", ")
        );
        let body: Vec<String> = members
            .iter()
            .map(|index| {
                let run = &runs[*index];
                format!(
                    "{}: {} tickets, {} mentions rewritten",
                    run.shortcode,
                    run.map.len(),
                    run.mentions
                )
            })
            .collect();
        let diff = mirror::git::run(resolved, ["diff", "--cached", "--quiet"])?;
        if diff.success() {
            for index in &members {
                runs[*index].commit = Some("nothing to commit".to_string());
            }
            continue;
        }
        let commit = mirror::git::run(
            resolved,
            [
                "commit".to_string(),
                "-q".to_string(),
                "-m".to_string(),
                subject,
                "-m".to_string(),
                body.join("\n"),
            ],
        )?;
        if !commit.success() {
            failure(runs, commit.stderr.trim().to_string());
            continue;
        }
        let head = mirror::git::run(resolved, ["rev-parse", "--short", "HEAD"])?;
        for index in &members {
            runs[*index].commit = Some(head.stdout.trim().to_string());
        }
    }
    Ok(())
}

/// Test-only crash hook (the `TICKET_TEST_POISON_*` pattern):
/// `TICKET_TEST_POISON_MIGRATE=after-db` aborts right after the database
/// transaction commits, before any file moves.
fn poison(point: &str) {
    if std::env::var("TICKET_TEST_POISON_MIGRATE").as_deref() == Ok(point) {
        std::process::abort();
    }
}

/// The table + JSON. Exit: 1 when any project was skipped for a reason or
/// a commit failed (an error carrying the same table and JSON — the
/// migrated projects stand), 2 when one did not converge (marker kept),
/// else 0.
fn render(runs: &[ProjectRun], dry_run: bool) -> Result<Output, TicketError> {
    let mut lines = vec![
        format!(
            "migrate ids{}",
            if dry_run {
                " · dry run (nothing written) — stop `ticket serve` before the real run"
            } else {
                ""
            }
        ),
        String::new(),
        "| Project | Tickets | Length | Status | Mentions | Backup | Commit |".to_string(),
        "|---|---|---|---|---|---|---|".to_string(),
    ];
    let mut rows: Vec<Value> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    for run in runs {
        let status = run.status.word(dry_run);
        lines.push(format!(
            "| {} | {} | {} | {} | {} | {} | {} |",
            run.shortcode,
            run.tickets,
            run.length
                .map(|len| len.to_string())
                .unwrap_or_else(|| "-".to_string()),
            status,
            run.mentions,
            run.backup.as_deref().unwrap_or("-"),
            run.commit.as_deref().unwrap_or("-"),
        ));
        if dry_run && run.status == Status::Migrate && !run.map.is_empty() {
            let head: Vec<String> = run
                .map
                .iter()
                .take(MAP_HEAD)
                .map(|(old, new)| format!("{old} → {new}"))
                .collect();
            let more = run.map.len().saturating_sub(MAP_HEAD);
            notes.push(format!(
                "{}: {}{}",
                run.shortcode,
                head.join(", "),
                if more > 0 {
                    format!(" (+{more} more)")
                } else {
                    String::new()
                }
            ));
        }
        for note in &run.notes {
            notes.push(format!("{}: {note}", run.shortcode));
        }
        rows.push(json!({
            "project": run.shortcode,
            "root": run.root,
            "tickets": run.tickets,
            "length": run.length,
            "status": status,
            "mentions": run.mentions,
            "backup": run.backup,
            "commit": run.commit,
            "map": run.map.iter().map(|(old, new)| json!({"old": old, "new": new})).collect::<Vec<_>>(),
        }));
    }
    let mut markdown = lines.join("\n");
    if !notes.is_empty() {
        markdown.push_str("\n\n");
        markdown.push_str(&notes.join("\n"));
    }
    let data = json!({ "dry_run": dry_run, "projects": rows });
    let failed = runs.iter().any(|run| {
        matches!(run.status, Status::Skipped(ref reason) if !reason.starts_with("path "))
            || run
                .commit
                .as_deref()
                .is_some_and(|commit| commit.starts_with("failed:"))
    });
    let incomplete = runs
        .iter()
        .any(|run| matches!(run.status, Status::Incomplete(_)));
    if failed && !incomplete {
        return Err(TicketError::new(ErrorKind::Conflict, markdown).with_details(data));
    }
    let output = Output::new(markdown, data);
    Ok(if incomplete {
        output.needs_attention()
    } else {
        output
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn mention_rule() {
        let codes = vec!["TCK".to_string(), "AB-CD".to_string(), "CD".to_string()];
        let m = map(&[
            ("TCK-0042", "TCK-k3v9"),
            ("AB-CD-0001", "AB-CD-m2x7"),
            ("CD-0001", "CD-q8r4"),
        ]);
        let rw = |text: &str| rewrite_mentions(text, &codes, &m);
        assert_eq!(rw("see TCK-0042."), ("see TCK-k3v9.".to_string(), 1));
        assert_eq!(rw("`TCK-0042`"), ("`TCK-k3v9`".to_string(), 1));
        assert_eq!(
            rw("docs/tasks/TCK-0042-Slug/x"),
            ("docs/tasks/TCK-k3v9-Slug/x".to_string(), 1)
        );
        assert_eq!(rw("tck-0042 TCK-42 0042").1, 0);
        assert_eq!(rw("XTCK-0042 TCK-00421 TCK-0042a").1, 0);
        assert_eq!(rw("TCK-0043").1, 0); // not a key
        assert_eq!(rw("AB-CD-0001"), ("AB-CD-m2x7".to_string(), 1));
        assert_eq!(rw("CD-0001 x"), ("CD-q8r4 x".to_string(), 1));
        assert_eq!(
            rw("é TCK-0042/TCK-0042"),
            ("é TCK-k3v9/TCK-k3v9".to_string(), 2)
        );
    }

    #[test]
    fn derived_ids_are_stable_and_never_digits() {
        let taken = HashSet::new();
        let a = derive_id("TCK", "TCK-0042", 4, &taken);
        assert_eq!(a, derive_id("TCK", "TCK-0042", 4, &taken));
        assert!(ids::is_hash_id("TCK", &a));
        let mut taken = HashSet::new();
        taken.insert(a.clone());
        let b = derive_id("TCK", "TCK-0042", 4, &taken);
        assert_eq!(b.len(), a.len() + 1);
        assert!(b.starts_with(&a));
    }
}
