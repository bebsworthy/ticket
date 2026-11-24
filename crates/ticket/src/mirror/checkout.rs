//! Branch checkouts and pulls (TCK-0134, SPEC §5.2.1): git changes the
//! mirror under the database, and this module notices — without hooks,
//! knobs or git subprocesses.
//!
//! [`preflight`] runs at the top of every mutation (inside
//! [`super::import_pass`], and explicitly in `task new`). First the
//! bootstrap gate (TCK-gchx, [`bootstrap_state`]): a database never
//! reconciled with its task dir (no `bootstrap.adopted` marker) refuses
//! the mutation while unadopted ticket directories exist. Then it compares the
//! repository's [`fingerprint`] (HEAD + ORIG_HEAD read from files) and the
//! task dir's mtime with what `mirror_meta` recorded:
//!
//! - **unmoved** (the common case): one `mirror_meta` read, the HEAD/ref
//!   reads and one stat;
//! - **the task dir changed** (a directory added, removed or renamed):
//!   new adoption-shaped directories are adopted with the sync rules
//!   ([`crate::sync::adopt_new_dirs`]) — a pull's new tickets appear
//!   without a `ticket sync`;
//! - **HEAD moved** (`git.checked` differs): the CHECK PASS loads every
//!   `mirror_state` row in one read, stats each file and reads only the
//!   candidates (missing, or mtime more than
//!   [`MOVE_MTIME_SLACK_SECS`] past the row's `generated_at` — git writes
//!   mtime = now). Each candidate is clean (same bytes), drifted, or
//!   REGRESSED (R1: an earlier generation of ours; R2: a status history
//!   that lost entries). Auto-import PAUSES when the move was a `switch`
//!   and anything drifted or appeared, when anything regressed, or when
//!   drifted tickets plus new directories exceed [`MOVE_AUTO_IMPORT_MAX`];
//!   otherwise every drifted ticket imports through the guarded
//!   regeneration (R1/R2 still apply per file), new directories adopt, and
//!   the fingerprint is recorded as reconciled.
//!
//! While paused, the import arms of the regeneration hold drifted files as
//! `paused:` conflicts and every mutation exits 2 with ONE warning naming
//! the move. The mutating `ticket sync` is the deliberate import: it runs
//! with the pause off ([`deliberate`]) and records the fingerprint as
//! reconciled at its end ([`record_reconciled`]). Returning to the
//! reconciled fingerprint (`git checkout -` back) re-runs the check, finds
//! nothing drifted and clears the pause. Read commands never call any of
//! this (decided: reads stay silent).

use std::cell::Cell;
use std::collections::{BTreeSet, HashSet};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::clock::{now_utc, TS_FORMAT};
use crate::consts::{MOVE_AUTO_IMPORT_MAX, MOVE_MTIME_SLACK_SECS};
use crate::error::TicketError;
use crate::hashes::file_hash;
use crate::project::git_state::{fingerprint, pulled_since, short_sha, MoveClass};
use crate::project::resolution::ResolvedProject;

use super::{
    dir_ticket_id, eventlog, import, is_event_log, RegenReport, HISTORY_LOG, MIRROR_FILES,
    REPORT_MD,
};

/// The fingerprint when the mirror was last judged consistent.
const META_RECONCILED: &str = "git.reconciled";
/// The fingerprint the last pre-flight checked against.
const META_CHECKED: &str = "git.checked";
/// The active pause (JSON [`Pause`]); absent when auto-import runs.
const META_PAUSE: &str = "git.pause";
/// The task dir's mtime (nanoseconds) when the last pre-flight looked.
const META_DIR_MTIME: &str = "task_dir.mtime_ns";
/// TCK-gchx: the UTC stamp at which this database was first reconciled
/// with the task dir (a mutating `ticket sync`, or a check that found no
/// unadopted directory). Absent = not bootstrapped: mutations refuse
/// while adoption-shaped directories wait outside the database.
const META_BOOTSTRAP: &str = "bootstrap.adopted";

thread_local! {
    /// Set while `ticket sync` runs: the deliberate import ignores the
    /// pause and never runs the pre-flight itself.
    static DELIBERATE: Cell<bool> = const { Cell::new(false) };
}

/// The RAII scope of [`deliberate`].
pub(crate) struct Deliberate(bool);

impl Drop for Deliberate {
    fn drop(&mut self) {
        let previous = self.0;
        let _ = DELIBERATE.try_with(|cell| cell.set(previous));
    }
}

/// Run the rest of this scope as the deliberate import (`ticket sync`):
/// the pause gate is off and [`preflight`] is a no-op on this thread.
pub(crate) fn deliberate() -> Deliberate {
    Deliberate(DELIBERATE.with(|cell| cell.replace(true)))
}

fn is_deliberate() -> bool {
    DELIBERATE.with(Cell::get)
}

/// The recorded pause: auto-import stopped because HEAD moved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pause {
    /// The reconciled fingerprint the move started from.
    pub from: String,
    /// The fingerprint that tripped the pause.
    pub to: String,
    /// `switch` / `advance` / `orig`.
    pub class: String,
    /// Changed mirror files the check pass found.
    pub drifted: usize,
    /// Of those, regressed ones.
    pub regressed: usize,
    /// New ticket directories waiting for adoption.
    pub new_dirs: usize,
    /// When the pause was recorded.
    pub at: String,
}

impl Pause {
    /// The mutation warning (rides the conflict channel: exit 2).
    pub fn warning(&self) -> String {
        let mut counts = format!(
            "{} file{} changed, {} regressed",
            self.drifted,
            if self.drifted == 1 { "" } else { "s" },
            self.regressed
        );
        if self.new_dirs > 0 {
            counts.push_str(&format!(
                ", {} new director{}",
                self.new_dirs,
                if self.new_dirs == 1 { "y" } else { "ies" }
            ));
        }
        format!(
            "git HEAD moved since the last `ticket sync` ({}: {} → {}; {counts}) — auto-import \
             is paused; run `ticket sync` to import deliberately, or `git checkout` back to the \
             branch the database matches",
            self.class,
            short_sha(&self.from),
            short_sha(&self.to)
        )
    }

    /// The reason a drifted file held by the pause carries.
    pub fn conflict_reason(&self) -> String {
        format!(
            "{} git HEAD moved since the last `ticket sync` ({}) — not auto-imported; run `ticket \
             sync` to import it deliberately",
            import::PAUSED_PREFIX,
            self.class
        )
    }
}

/// The active pause, `None` when auto-import runs (or inside the
/// deliberate `ticket sync`). One primary-key read.
pub(crate) fn active_pause(resolved: &ResolvedProject) -> Result<Option<Pause>, TicketError> {
    if is_deliberate() {
        return Ok(None);
    }
    Ok(resolved
        .store
        .mirror_meta_get(META_PAUSE)?
        .and_then(|json| serde_json::from_str(&json).ok()))
}

/// Does R1 ("an earlier generation of ours came back") apply right now?
/// Not while git `HEAD` has ADVANCED past the reconciled fingerprint (a
/// pull, merge or commit not yet reconciled): a pulled file equal to one
/// of our earlier generations is another clone's revert (a restore, a
/// field set back), never our own output put back. A switch, an
/// ORIG_HEAD-only move (`reset --hard`, `stash`), an unmoved HEAD and a
/// project outside git keep R1 on. R2 (history) applies regardless.
pub(crate) fn generations_apply(resolved: &ResolvedProject) -> Result<bool, TicketError> {
    let Some(now) = fingerprint(&resolved.root) else {
        return Ok(true);
    };
    let Some(reconciled) = resolved.store.mirror_meta_get(META_RECONCILED)? else {
        return Ok(true);
    };
    Ok(MoveClass::between(&reconciled, &now) != Some(MoveClass::Advance))
}

/// Did a pull, merge or rebase move git `HEAD` since the reconciled
/// fingerprint (TCK-vw7y)? Then another clone may have folded our history
/// entries ([`import::history_verdict`]). Stricter than an advance: after a
/// commit of our own, a changed line is still our own edit.
pub(crate) fn pulled(resolved: &ResolvedProject) -> Result<bool, TicketError> {
    Ok(resolved
        .store
        .mirror_meta_get(META_RECONCILED)?
        .is_some_and(|reconciled| pulled_since(&resolved.root, &reconciled)))
}

/// The task dir's mtime in nanoseconds (`None` when it does not exist).
fn dir_mtime_ns(resolved: &ResolvedProject) -> Option<String> {
    let modified = std::fs::metadata(&resolved.task_dir)
        .ok()?
        .modified()
        .ok()?;
    Some(
        modified
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos()
            .to_string(),
    )
}

/// The cheap probe the SSE watcher compares tick to tick: the repository
/// fingerprint and the task dir mtime.
pub(crate) type Probe = (Option<String>, Option<String>);

/// Read the [`Probe`] now.
pub(crate) fn probe(resolved: &ResolvedProject) -> Probe {
    (fingerprint(&resolved.root), dir_mtime_ns(resolved))
}

/// Has this database been reconciled with its task dir (TCK-gchx)?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootstrapState {
    /// The `bootstrap.adopted` marker is set — or no directory waits.
    Bootstrapped,
    /// Never reconciled, and this many adoption-shaped directories hold
    /// tickets the database does not know (a fresh clone or worktree).
    Unadopted(usize),
}

/// The bootstrap gate's state (TCK-gchx). With the marker set: no I/O
/// beyond the one `mirror_meta` read (none when `meta` is passed). Without
/// it: one readdir plus the id set ([`new_ticket_dirs`]). Never writes —
/// a successful mutation's pre-flight records the marker lazily; reads
/// stay side-effect free.
pub fn bootstrap_state(resolved: &ResolvedProject) -> Result<BootstrapState, TicketError> {
    if resolved.store.mirror_meta_get(META_BOOTSTRAP)?.is_some() {
        return Ok(BootstrapState::Bootstrapped);
    }
    unmarked_state(resolved)
}

/// [`bootstrap_state`] once the marker is known to be absent.
fn unmarked_state(resolved: &ResolvedProject) -> Result<BootstrapState, TicketError> {
    let count = new_ticket_dirs(resolved)?.len();
    Ok(if count == 0 {
        BootstrapState::Bootstrapped
    } else {
        BootstrapState::Unadopted(count)
    })
}

/// `N ticket directories in <task_dir> are not in the database` — the
/// shared head of the refusal and of the read-side hint.
pub(crate) fn unadopted_phrase(resolved: &ResolvedProject, count: usize) -> String {
    let task_dir = super::relative_task_dir(resolved)
        .unwrap_or_else(|_| resolved.task_dir.display().to_string());
    let (noun, verb) = if count == 1 {
        ("directory", "is")
    } else {
        ("directories", "are")
    };
    format!("{count} ticket {noun} in {task_dir} {verb} not in the database")
}

/// The mutation refusal while the backlog is unadopted (TCK-gchx):
/// `conflict`, needs attention (exit 2 / HTTP 409), nothing written.
fn unadopted_refusal(resolved: &ResolvedProject, count: usize) -> TicketError {
    let pronoun = if count == 1 { "it" } else { "them" };
    TicketError::new(
        crate::error::ErrorKind::Conflict,
        format!(
            "{} — run `ticket sync` to adopt {pronoun} before writing",
            unadopted_phrase(resolved, count)
        ),
    )
    .with_details(serde_json::json!({
        "unadopted": count,
        "task_dir": super::relative_task_dir(resolved)
            .unwrap_or_else(|_| resolved.task_dir.display().to_string()),
        "commands": ["ticket sync"],
    }))
    .needs_attention()
}

/// The mutation pre-flight (see the module docs). Returns what it did as
/// a report for the command's notes/warnings channels: imports, adoption
/// notes, conflicts, and the pause warning while paused.
///
/// TCK-gchx: first the bootstrap gate — a database never reconciled with
/// a task dir that holds unadopted ticket directories refuses the
/// mutation (exit 2, nothing written) until `ticket sync` adopts them.
///
/// TCK-5cra: the pre-flight's own `mirror_meta` bookkeeping (the marker,
/// the fingerprint, the task-dir mtime, the pause) is deferred
/// ([`crate::store::Store::mirror_meta_defer`]): it lands with the
/// command's first committing write transaction, so a command that fails
/// before writing records none of it and the next pre-flight redoes the
/// cheap check. Imports it runs commit on their own (and carry the queue
/// so far with them).
pub(crate) fn preflight(resolved: &ResolvedProject) -> Result<RegenReport, TicketError> {
    preflight_gated(resolved, true).map(|(report, _)| report)
}

/// [`preflight`] with the gate's outcome chosen: `refuse` = the mutation
/// error; otherwise (the SSE watcher) an unadopted project is left alone.
///
/// TCK-se8t: also returns the [`Probe`] the pass acted on — the
/// fingerprint and task-dir mtime it read before looking — or `None` when
/// it never read one (a deliberate command, an unadopted backlog). A
/// change landing after those reads differs from it, so a watcher that
/// records it (not a fresh probe) runs the pass again next tick.
fn preflight_gated(
    resolved: &ResolvedProject,
    refuse: bool,
) -> Result<(RegenReport, Option<Probe>), TicketError> {
    let mut report = RegenReport::default();
    if is_deliberate() {
        return Ok((report, None));
    }
    let meta = resolved.store.mirror_meta_all()?;
    if !meta.contains_key(META_BOOTSTRAP) {
        match unmarked_state(resolved)? {
            BootstrapState::Unadopted(count) if refuse => {
                return Err(unadopted_refusal(resolved, count));
            }
            BootstrapState::Unadopted(_) => return Ok((report, None)),
            BootstrapState::Bootstrapped => {
                let stamp = now_utc();
                resolved
                    .store
                    .mirror_meta_defer(&[(META_BOOTSTRAP, Some(&stamp))]);
            }
        }
    }
    let fp_now = fingerprint(&resolved.root);
    let mtime_now = dir_mtime_ns(resolved);
    let mut pause: Option<Pause> = meta
        .get(META_PAUSE)
        .and_then(|json| serde_json::from_str(json).ok());
    let reconciled = meta.get(META_RECONCILED);
    let checked = meta.get(META_CHECKED).or(reconciled);

    match (&fp_now, reconciled) {
        // First sight (an upgrade, a new database): record, never check —
        // the bootstrap gate above already vouched for the task dir.
        (Some(now), None) => {
            resolved.store.mirror_meta_defer(&[
                (META_RECONCILED, Some(now)),
                (META_CHECKED, Some(now)),
                (META_DIR_MTIME, mtime_now.as_deref()),
            ]);
        }
        // HEAD moved since the last check — or a pause stands (a `stash
        // pop` restores the files without moving HEAD back, so a paused
        // project re-checks on every mutation until the files agree).
        (Some(now), Some(reconciled)) if checked != Some(now) || pause.is_some() => {
            let class = MoveClass::between(reconciled, now);
            let check = check_pass(resolved, class != Some(MoveClass::Advance))?;
            let new_dirs = new_ticket_dirs(resolved)?;
            let paused = (class == Some(MoveClass::Switch)
                && (!check.tickets.is_empty() || !new_dirs.is_empty()))
                || check.regressed > 0
                || check.tickets.len() + new_dirs.len() > MOVE_AUTO_IMPORT_MAX;
            if paused {
                let record = Pause {
                    from: reconciled.clone(),
                    to: now.clone(),
                    class: class.unwrap_or(MoveClass::Switch).as_str().to_string(),
                    drifted: check.files,
                    regressed: check.regressed,
                    new_dirs: new_dirs.len(),
                    at: now_utc(),
                };
                let json = serde_json::to_string(&record).unwrap_or_default();
                resolved.store.mirror_meta_defer(&[
                    (META_PAUSE, Some(&json)),
                    (META_CHECKED, Some(now)),
                    (META_DIR_MTIME, mtime_now.as_deref()),
                ]);
                pause = Some(record);
            } else {
                // The pause (if any) lifts first, so the guarded imports
                // below run; a crash before the record below re-runs the
                // check on the next mutation, which then finds the
                // imported files clean.
                if pause.take().is_some() {
                    resolved.store.mirror_meta_defer(&[(META_PAUSE, None)]);
                }
                for id in &check.tickets {
                    if resolved.store.get_ticket(id)?.is_some() {
                        report.merge(&super::regenerate_ticket_impl(resolved, id, true, None)?);
                    }
                }
                adopt(resolved, &new_dirs, &mut report)?;
                // Test-only crash hook (kill-point row 8): the imports
                // landed, the fingerprint is not recorded yet.
                if std::env::var("TICKET_TEST_POISON_PREFLIGHT").is_ok() {
                    std::process::abort();
                }
                resolved.store.mirror_meta_defer(&[
                    (META_RECONCILED, Some(now)),
                    (META_CHECKED, Some(now)),
                    (META_DIR_MTIME, mtime_now.as_deref()),
                ]);
            }
        }
        // HEAD unmoved (or no git): directory changes only.
        _ => {
            if mtime_now.is_some() && meta.get(META_DIR_MTIME) != mtime_now.as_ref() {
                if meta.contains_key(META_DIR_MTIME) && pause.is_none() {
                    let new_dirs = new_ticket_dirs(resolved)?;
                    if new_dirs.len() > MOVE_AUTO_IMPORT_MAX {
                        // Past the cap the bulk is `ticket sync`'s; keep the
                        // mtime unrecorded so every mutation says so.
                        report.warnings.push(format!(
                            "{} new ticket directories in {} are not in the database — too \
                             many to adopt during a mutation; run `ticket sync`",
                            new_dirs.len(),
                            super::relative_task_dir(resolved)?
                        ));
                        return Ok((report, Some((fp_now, mtime_now))));
                    }
                    adopt(resolved, &new_dirs, &mut report)?;
                }
                resolved
                    .store
                    .mirror_meta_defer(&[(META_DIR_MTIME, mtime_now.as_deref())]);
            }
        }
    }
    if let Some(pause) = pause {
        report.warnings.push(pause.warning());
    }
    Ok((report, Some((fp_now, mtime_now))))
}

/// The mutating `ticket sync`'s end (TCK-0134): the deliberate import ran,
/// so the current fingerprint and task dir are reconciled — whatever
/// conflicts remain are explicit records now. Clears the pause. Returns
/// the pause that was active, for the sync's note.
pub(crate) fn record_reconciled(resolved: &ResolvedProject) -> Result<Option<Pause>, TicketError> {
    // Written directly: whatever a pre-flight queued is superseded here.
    resolved.store.mirror_meta_discard_pending();
    let meta = resolved.store.mirror_meta_all()?;
    let previous: Option<Pause> = meta
        .get(META_PAUSE)
        .and_then(|json| serde_json::from_str(json).ok());
    let fp_now = fingerprint(&resolved.root);
    let mtime_now = dir_mtime_ns(resolved);
    // TCK-gchx: the deliberate import bootstraps the database (the first
    // stamp is kept).
    let stamp = meta.get(META_BOOTSTRAP).cloned().unwrap_or_else(now_utc);
    let wanted = [
        (META_RECONCILED, fp_now.as_deref()),
        (META_CHECKED, fp_now.as_deref()),
        (META_PAUSE, None),
        (META_DIR_MTIME, mtime_now.as_deref()),
        (META_BOOTSTRAP, Some(stamp.as_str())),
    ];
    // Write only what changed: an idempotent sync commits nothing (the SSE
    // watcher would announce a bookkeeping-only commit as a gap).
    if wanted
        .iter()
        .any(|(key, value)| meta.get(*key).map(String::as_str) != *value)
    {
        resolved.store.mirror_meta_set_many(&wanted)?;
    }
    Ok(previous)
}

/// The SSE watcher's entry (TCK-0134): take the mirror lock (the caller
/// bounds the wait — a busy lock is an `Err` the next tick retries) and
/// run the pre-flight. An unadopted backlog (TCK-gchx) is not the
/// watcher's to refuse: the tick does nothing and the next mutation says so.
/// Returns the pre-flight's report and the [`Probe`] it acted on (see
/// [`preflight_gated`]).
pub(crate) fn watch_tick(
    resolved: &ResolvedProject,
) -> Result<(RegenReport, Option<Probe>), TicketError> {
    let _lock = super::lock::acquire(resolved)?;
    // TCK-5cra: the tick is its own scope on the server's shared handle —
    // it starts from an empty queue and, as no command follows its
    // pre-flight, writes what it queued (or drops it on an error).
    resolved.store.mirror_meta_discard_pending();
    let result = preflight_gated(resolved, false).and_then(|outcome| {
        resolved.store.mirror_meta_flush()?;
        Ok(outcome)
    });
    resolved.store.mirror_meta_discard_pending();
    result
}

/// Adopt `names` into `report` (notes for adoptions, conflicts as usual).
fn adopt(
    resolved: &ResolvedProject,
    names: &[String],
    report: &mut RegenReport,
) -> Result<(), TicketError> {
    if names.is_empty() {
        return Ok(());
    }
    let adoptions = crate::sync::adopt_new_dirs(resolved, names)?;
    for note in &adoptions.adopted {
        report
            .notes
            .push(format!("adopted: {} as {}", note.path, note.id));
    }
    report.conflicts.extend(adoptions.conflicts);
    Ok(())
}

/// What the check pass found.
#[derive(Debug, Default)]
struct Check {
    /// Tickets with at least one changed (or missing) mirror file.
    tickets: BTreeSet<String>,
    /// Changed mirror files.
    files: usize,
    /// Of those, regressed (R1/R2).
    regressed: usize,
}

/// The check pass: every `mirror_state` row in one read, one stat each;
/// only candidates (missing, or touched well after their generation) are
/// read and hashed.
fn check_pass(resolved: &ResolvedProject, generations: bool) -> Result<Check, TicketError> {
    let mut check = Check::default();
    let rows = resolved.store.mirror_states()?;
    let with_report: HashSet<&str> = rows
        .iter()
        .filter_map(|row| row.path.rsplit_once('/'))
        .filter(|(_, name)| *name == REPORT_MD)
        .map(|(dir, _)| dir)
        .collect();
    for row in &rows {
        let Some((dir, name)) = row.path.rsplit_once('/') else {
            continue;
        };
        if !MIRROR_FILES.contains(&name) && !is_event_log(name) {
            continue; // asset rows: the per-ticket reconcile owns them
        }
        let dir_name = dir.rsplit('/').next().unwrap_or(dir);
        let Some(id) = dir_ticket_id(dir_name, &resolved.shortcode) else {
            continue;
        };
        // TCK-z7vr: a report.md we never wrote has no row to stat, so it is
        // looked for beside the ticket's other files.
        if name == "ticket.md" && !with_report.contains(dir) {
            if let Ok(bytes) = std::fs::read(resolved.root.join(dir).join(REPORT_MD)) {
                check.files += 1;
                check.tickets.insert(id.to_string());
                let hash = file_hash(&bytes);
                if regressed(resolved, id, REPORT_MD, &hash, &bytes, generations)? {
                    check.regressed += 1;
                }
            }
        }
        let abs = resolved.root.join(&row.path);
        let meta = match std::fs::metadata(&abs) {
            Ok(meta) => meta,
            // TCK-h33c: the question view is local and git-ignored — a
            // pull of the untrack commit removes it, and absent is always
            // regenerable (never drift, never a pause).
            Err(_) if name == super::QUESTIONS_MD => continue,
            Err(_) => {
                // Gone (a checkout of a branch without it, or a renamed
                // directory): drift the guarded import judges per file.
                check.files += 1;
                check.tickets.insert(id.to_string());
                continue;
            }
        };
        if !touched_after(&meta, &row.generated_at) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&abs) else {
            continue;
        };
        let hash = file_hash(&bytes);
        if hash == row.hash {
            continue; // rewritten with the same bytes
        }
        // Judged by its event SET: the ops append without recording, and a
        // union merge reorders — equal sets are clean.
        if is_event_log(name)
            && eventlog::classify_named(resolved, id, name, &bytes, &[row.hash.as_str()])?
                .is_clean()
        {
            continue;
        }
        check.files += 1;
        check.tickets.insert(id.to_string());
        if regressed(resolved, id, name, &hash, &bytes, generations)? {
            check.regressed += 1;
        }
    }
    Ok(check)
}

/// Is `meta`'s mtime more than the slack past `generated_at`?
fn touched_after(meta: &std::fs::Metadata, generated_at: &str) -> bool {
    let Ok(generated) = chrono::NaiveDateTime::parse_from_str(generated_at, TS_FORMAT) else {
        return true; // unparsable bookkeeping: look at the bytes
    };
    let Some(mtime) = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
    else {
        return true;
    };
    let generated = generated.and_utc().timestamp();
    i64::try_from(mtime.as_secs()).unwrap_or(i64::MAX) > generated + MOVE_MTIME_SLACK_SECS
}

/// R1 (an earlier generation of ours) or, for `history.log`, R2 (the
/// history lost entries and gained none).
fn regressed(
    resolved: &ResolvedProject,
    id: &str,
    name: &str,
    hash: &str,
    bytes: &[u8],
    generations: bool,
) -> Result<bool, TicketError> {
    if !super::REGRESSION_TRACKED.contains(&name) {
        return Ok(false);
    }
    let Some(ticket) = resolved.store.get_ticket(id)? else {
        return Ok(false);
    };
    if generations
        && resolved
            .store
            .mirror_history_find(id, name, hash)?
            .is_some()
    {
        // An earlier generation — unless it is the same content the
        // database renders today (see `import::prior_generations`).
        let current = super::current_render(resolved, &ticket, name)?;
        return Ok(current.is_none_or(|text| file_hash(text.as_bytes()) != hash));
    }
    if name == HISTORY_LOG {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return Ok(false);
        };
        if let Ok(lines) = crate::model::parse_history_lines(text) {
            return Ok(matches!(
                import::history_verdict(
                    &lines,
                    &ticket.status,
                    &ticket.status_history,
                    false, // a pull never changes which subsets are strict
                ),
                import::HistoryVerdict::Regressed(_)
            ));
        }
    }
    Ok(false)
}

/// Adoption-shaped directories of THIS project (`<SHORTCODE>-<id>-slug`
/// with a `ticket.md`) whose id has no ticket row and no alias — the
/// candidates [`crate::sync::adopt_new_dirs`] then filters exactly as
/// sync does.
fn new_ticket_dirs(resolved: &ResolvedProject) -> Result<Vec<String>, TicketError> {
    let Ok(entries) = std::fs::read_dir(&resolved.task_dir) else {
        return Ok(Vec::new());
    };
    let known = resolved.store.ticket_id_set()?;
    let mut names = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(id) = dir_ticket_id(&name, &resolved.shortcode) else {
            continue;
        };
        if known.contains(id) || !entry.path().join("ticket.md").is_file() {
            continue;
        }
        if resolved.store.alias_target(id)?.is_some() {
            continue; // a pre-migration directory: `ticket sync` reports it
        }
        names.push(name);
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    //! TCK-r5p0: [`touched_after`]'s slack boundary and fallbacks.
    use std::time::{Duration, SystemTime};

    use super::*;

    const GENERATED: &str = "2026-01-01T00:00:00Z";

    fn touched_at(mtime: SystemTime, generated_at: &str) -> bool {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("ticket.md");
        let file = std::fs::File::create(&path).unwrap();
        file.set_modified(mtime).unwrap();
        drop(file);
        touched_after(&std::fs::metadata(&path).unwrap(), generated_at)
    }

    /// TCK-5cra: a watcher tick on the server's shared handle starts from
    /// an empty deferred queue (a failed request's leftovers never land)
    /// and writes what its own pre-flight queued.
    #[test]
    fn watch_tick_is_its_own_meta_scope() {
        let tmp = tempfile::tempdir().unwrap();
        let resolved = ResolvedProject {
            shortcode: "TCK".into(),
            root: tmp.path().to_path_buf(),
            task_dir: tmp.path().join("docs/tasks"),
            store: crate::store::Store::open(tmp.path()).unwrap(),
            via_worktree: None,
            actor: crate::actor::ActorSource::Fixed(None),
        };
        resolved
            .store
            .mirror_meta_defer(&[(META_RECONCILED, Some("stale"))]);
        watch_tick(&resolved).unwrap();
        resolved.store.mirror_meta_discard_pending();
        let meta = resolved.store.mirror_meta_all().unwrap();
        assert!(!meta.contains_key(META_RECONCILED), "{meta:?}");
        assert!(meta.contains_key(META_BOOTSTRAP), "{meta:?}");
    }

    #[test]
    fn touched_after_matrix() {
        let generated = chrono::NaiveDateTime::parse_from_str(GENERATED, TS_FORMAT)
            .unwrap()
            .and_utc()
            .timestamp() as u64;
        let at = |secs: u64, millis: u64| {
            UNIX_EPOCH + Duration::from_secs(secs) + Duration::from_millis(millis)
        };
        let slack = MOVE_MTIME_SLACK_SECS as u64;
        let cases = [
            ("well before", at(generated - 100, 0), GENERATED, false),
            ("at generation", at(generated, 0), GENERATED, false),
            (
                "at the slack edge",
                at(generated + slack, 0),
                GENERATED,
                false,
            ),
            (
                "sub-second past the edge truncates to it",
                at(generated + slack, 900),
                GENERATED,
                false,
            ),
            (
                "one second past the slack",
                at(generated + slack + 1, 0),
                GENERATED,
                true,
            ),
            (
                "unparsable generated_at",
                at(generated, 0),
                "yesterday",
                true,
            ),
            (
                "fractional generated_at is not TS_FORMAT",
                at(generated, 0),
                "2026-01-01T00:00:00.5Z",
                true,
            ),
            (
                "pre-epoch mtime",
                UNIX_EPOCH - Duration::from_secs(10),
                GENERATED,
                true,
            ),
        ];
        for (name, mtime, generated_at, expected) in cases {
            assert_eq!(touched_at(mtime, generated_at), expected, "{name}");
        }
    }
}
