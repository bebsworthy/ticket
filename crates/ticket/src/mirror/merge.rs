//! The field-level git merge driver for `ticket.md` (TCK-0135, SPEC §5.2
//! "Merge driver"): `ticket merge-file <O> <A> <B> [--marker-size N]
//! [--path P]`, registered by `ticket init` as `merge.ticket.driver` and
//! selected by the `.gitattributes` line `<task_dir>/**/ticket.md
//! merge=ticket`.
//!
//! An OPTIONAL convenience: the driver lives in `.git/config`, which is
//! never committed, so a clone without it falls back to git's own text
//! merge and stays correct. With TCK-0129's blank-line groups plain git
//! already merges edits to different fields; the driver earns its keep on
//! same-field cases (concurrent `blocks`/`related` additions, both sides
//! re-ranking a card, a description `git merge-file` can settle once the
//! frontmatter is out of its way).
//!
//! ## Contract with git
//!
//! The driver runs INSIDE `git merge` with the repository root as its
//! working directory. It opens no project and no database, takes no
//! mirror lock, touches no registry, and writes nothing to stdout. It
//! writes the result over `%A` and exits **0** (clean) or **1** (conflict
//! markers left) — never anything else: git reads an exit of 128 or more
//! as a crashed driver and fails the whole merge. Every internal error,
//! and a panic, becomes the fallback.
//!
//! ## Algorithm ([`merge_texts`])
//!
//! 1. Parse each side with [`parse_ticket_md_any`] (the import parser
//!    minus the directory-id check — git hands the driver temp files).
//! 2. **Fall back** to `git merge-file` (a plain line merge, in place)
//!    when: the base is empty (add/add); a side does not parse — which
//!    includes an unknown key, so a file written by a NEWER format falls
//!    back by construction (`deny_unknown_fields`); the ids differ; a side
//!    still carries a legacy `history:` block or lacks `created:` /
//!    `status_changed:` (an older layout the renderer cannot reproduce
//!    without losing data).
//! 3. Per field, three ways. Scalars (`was`, `title`, `theme`, `release`,
//!    `created`, `parent`, `assignee` (TCK-0137), `deleted`): equal sides → that value; one side
//!    equal to the base → the other side; else a **conflict**. The status
//!    group (`status`, `closed`, `status_changed`) merges as ONE tuple (a
//!    merge never yields `status: done` with an empty `closed:`); both
//!    sides moving to the same status at different times take the earlier
//!    stamp (the history fold keeps the earliest of repeated entries).
//!    `rank` never conflicts: both changed → the lower value (TCK-0133's
//!    rule; [`super::import::resolve_rank_markers`] applies it without the
//!    driver), and a closed merged status writes a bare `rank:` like the
//!    renderer. `blocks`/`related`: a 3-way SET merge — keep x when it is
//!    on both sides, or on one side and absent from the base (either
//!    side's addition lands, either side's removal applies; a plain union
//!    would resurrect deletions), sorted byte-wise like `store/links.rs`.
//!    The description goes through `git merge-file -p` (only when all
//!    three differ).
//! 4. Render through the ONE renderer ([`super::render_ticket_md_fields`]):
//!    a clean merge is byte-identical to a regeneration of the merged
//!    values, blank-line groups included, so the next mutation or `ticket
//!    sync` imports it like any hand edit. A conflicted field's GROUP is
//!    replaced by `<<<<<<< ours` / ours' lines / `=======` / theirs' lines
//!    / `>>>>>>> theirs` (marker width `N`); the file then fails to parse
//!    on purpose and `ticket sync` reports it as a conflict until a human
//!    resolves it, like any git conflict.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::Write as _;
use std::path::Path;

use crate::hashes::canonicalize_document;
use crate::mirror::import::{parse_ticket_md_any, ParsedTicketMd};
use crate::mirror::{assemble_ticket_md, FieldGroup, TicketMdFields};
use crate::model::TicketStatus;

/// git's default conflict-marker width.
pub const DEFAULT_MARKER_SIZE: usize = 7;

/// The conflict name a description conflict reports.
pub const DESCRIPTION: &str = "description";

/// A 3-way merge of the description: `(base, ours, theirs, marker_size)`
/// → `Ok((text, conflicted))`, or `Err(reason)` for the whole-file
/// fallback. Injected so tests and the fuzz harness can run without git.
pub type BodyMerge<'a> = dyn FnMut(&str, &str, &str, usize) -> Result<(String, bool), String> + 'a;

/// What [`merge_texts`] decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeOutcome {
    /// The canonical merged bytes; `conflicts` names every conflicted
    /// group ([`FieldGroup::name`]) and [`DESCRIPTION`] — empty when clean.
    Merged {
        text: String,
        conflicts: Vec<String>,
    },
    /// Not mergeable per field; the caller line-merges the whole file.
    Fallback { reason: String },
}

/// The pure driver core (see the module docs). Never panics on any bytes
/// (fuzzed in `tests/engine/fuzz.rs`).
pub fn merge_texts(
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
    marker_size: usize,
    body: &mut BodyMerge<'_>,
) -> MergeOutcome {
    match merge_inner(base, ours, theirs, marker_size.max(1), body) {
        Ok(outcome) => outcome,
        Err(reason) => MergeOutcome::Fallback { reason },
    }
}

fn merge_inner(
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
    marker: usize,
    body: &mut BodyMerge<'_>,
) -> Result<MergeOutcome, String> {
    if base.is_empty() {
        return Err("no common ancestor (both sides added the file)".to_string());
    }
    let base = side_fields(base, "base")?;
    let ours = side_fields(ours, "ours")?;
    let theirs = side_fields(theirs, "theirs")?;
    if base.id != ours.id || base.id != theirs.id {
        return Err(format!(
            "the sides name different ids ({} / {} / {})",
            ours.id, base.id, theirs.id
        ));
    }

    let mut conflicts: Vec<FieldGroup> = Vec::new();
    let mut merged = ours.clone();
    let mut scalar = |group: FieldGroup, value: Option<()>| {
        if value.is_none() {
            conflicts.push(group);
        }
    };
    scalar(
        FieldGroup::Identity,
        take(&mut merged.was, &base.was, &ours.was, &theirs.was),
    );
    scalar(
        FieldGroup::Title,
        take(&mut merged.title, &base.title, &ours.title, &theirs.title),
    );
    scalar(
        FieldGroup::Theme,
        take(&mut merged.theme, &base.theme, &ours.theme, &theirs.theme),
    );
    scalar(
        FieldGroup::Release,
        take(
            &mut merged.release,
            &base.release,
            &ours.release,
            &theirs.release,
        ),
    );
    scalar(
        FieldGroup::Created,
        take(
            &mut merged.created,
            &base.created,
            &ours.created,
            &theirs.created,
        ),
    );
    scalar(
        FieldGroup::Parent,
        take(
            &mut merged.parent,
            &base.parent,
            &ours.parent,
            &theirs.parent,
        ),
    );
    // TCK-0137: the assignee is a plain scalar — one side's change
    // applies; two different claims conflict (deliberately: a contested
    // claim must never merge silently).
    scalar(
        FieldGroup::Assignee,
        take(
            &mut merged.assignee,
            &base.assignee,
            &ours.assignee,
            &theirs.assignee,
        ),
    );
    scalar(
        FieldGroup::Deleted,
        take(
            &mut merged.deleted,
            &base.deleted,
            &ours.deleted,
            &theirs.deleted,
        ),
    );
    match merge_status(&status_of(&base), &status_of(&ours), &status_of(&theirs)) {
        Some((status, closed, changed)) => {
            merged.status = status;
            merged.closed = closed;
            merged.status_changed = changed;
        }
        None => conflicts.push(FieldGroup::Status),
    }
    merged.blocks = merge_set(&base.blocks, &ours.blocks, &theirs.blocks);
    merged.related = merge_set(&base.related, &ours.related, &theirs.related);
    merged.rank = merge_rank(base.rank, ours.rank, theirs.rank);
    if !conflicts.contains(&FieldGroup::Status) && is_closed(&merged.status) {
        // The renderer writes a bare `rank:` in a closed status.
        merged.rank = None;
    }

    let mut body_conflict = false;
    merged.description =
        if ours.description == theirs.description || base.description == theirs.description {
            ours.description.clone()
        } else if base.description == ours.description {
            theirs.description.clone()
        } else {
            let (text, conflicted) = body(
                &base.description,
                &ours.description,
                &theirs.description,
                marker,
            )?;
            body_conflict = conflicted;
            canonicalize_document(&text)
        };

    let groups: Vec<String> = FieldGroup::ALL
        .iter()
        .map(|group| {
            if conflicts.contains(group) {
                marker_block(&ours.group(*group), &theirs.group(*group), marker)
            } else {
                merged.group(*group)
            }
        })
        .collect();
    let text = assemble_ticket_md(&groups, &merged.description);

    if conflicts.is_empty() {
        // Self-check: a clean merge must read back as exactly the merged
        // values (the import surface); anything else is a line merge.
        let reread = side_fields(text.as_bytes(), "the merged file")?;
        if reread != merged {
            return Err("the merged file does not read back as the merged fields".to_string());
        }
    }
    let mut names: Vec<String> = conflicts
        .iter()
        .map(|group| group.name().to_string())
        .collect();
    if body_conflict {
        names.push(DESCRIPTION.to_string());
    }
    Ok(MergeOutcome::Merged {
        text,
        conflicts: names,
    })
}

/// Parse one side into its file view, or the fallback reason.
fn side_fields(bytes: &[u8], side: &str) -> Result<TicketMdFields, String> {
    let parsed = parse_ticket_md_any(bytes)
        .map_err(|err| format!("{side} does not parse: {}", err.message))?;
    // Exhaustive on purpose: a new frontmatter field is a compile error
    // here until it gets a merge rule.
    let ParsedTicketMd {
        id,
        was,
        title,
        status,
        theme,
        release,
        created,
        modified: _,
        closed,
        status_changed,
        history: _,
        history_block,
        blocks,
        related,
        parent,
        rank,
        assignee,
        deleted,
        description,
    } = parsed;
    if !history_block.is_empty() {
        return Err(format!(
            "{side} still carries a legacy `history:` block (run `ticket sync` to upgrade it)"
        ));
    }
    let created = created.ok_or_else(|| format!("{side} lacks `created:` (an older layout)"))?;
    let status_changed = status_changed
        .ok_or_else(|| format!("{side} lacks `status_changed:` (an older layout)"))?;
    Ok(TicketMdFields {
        id,
        was,
        title,
        status,
        closed,
        status_changed,
        theme,
        release,
        created,
        blocks: sorted(&blocks),
        related: sorted(&related),
        parent,
        rank,
        assignee,
        deleted,
        description: canonicalize_document(&description),
    })
}

fn sorted(ids: &[String]) -> Vec<String> {
    ids.iter()
        .cloned()
        .collect::<BTreeSet<String>>()
        .into_iter()
        .collect()
}

fn is_closed(status: &str) -> bool {
    TicketStatus::parse(status).is_some_and(TicketStatus::is_closed)
}

/// The 3-way scalar rule: equal sides → that value; one side equal to the
/// base → the other; else `None` (a conflict).
pub fn merge_scalar<T: PartialEq + Clone>(base: &T, ours: &T, theirs: &T) -> Option<T> {
    if ours == theirs || theirs == base {
        Some(ours.clone())
    } else if ours == base {
        Some(theirs.clone())
    } else {
        None
    }
}

/// [`merge_scalar`] into `slot`; `None` leaves `slot` alone (a conflict).
fn take<T: PartialEq + Clone>(slot: &mut T, base: &T, ours: &T, theirs: &T) -> Option<()> {
    merge_scalar(base, ours, theirs).map(|value| *slot = value)
}

type StatusTuple = (String, Option<String>, String);

fn status_of(fields: &TicketMdFields) -> StatusTuple {
    (
        fields.status.clone(),
        fields.closed.clone(),
        fields.status_changed.clone(),
    )
}

/// The status group as one tuple ([`merge_scalar`]); both sides in the
/// same status at different stamps take the earlier entry.
fn merge_status(
    base: &StatusTuple,
    ours: &StatusTuple,
    theirs: &StatusTuple,
) -> Option<StatusTuple> {
    merge_scalar(base, ours, theirs).or_else(|| {
        (ours.0 == theirs.0).then(|| {
            if theirs.2 < ours.2 {
                theirs.clone()
            } else {
                ours.clone()
            }
        })
    })
}

/// The 3-way set merge: keep x when it is on both sides, or on one side
/// and absent from the base. Sorted byte-wise (`ORDER BY` in
/// `store/links.rs`).
pub fn merge_set(base: &[String], ours: &[String], theirs: &[String]) -> Vec<String> {
    let base: BTreeSet<&String> = base.iter().collect();
    let ours: BTreeSet<&String> = ours.iter().collect();
    let theirs: BTreeSet<&String> = theirs.iter().collect();
    ours.union(&theirs)
        .filter(|id| (ours.contains(*id) && theirs.contains(*id)) || !base.contains(*id))
        .map(|id| (*id).clone())
        .collect()
}

/// `rank:` never conflicts: both sides changed it differently → the lower
/// value (a bare side yields to a valued one — TCK-0133).
pub fn merge_rank(base: Option<i64>, ours: Option<i64>, theirs: Option<i64>) -> Option<i64> {
    merge_scalar(&base, &ours, &theirs).unwrap_or_else(|| ours.into_iter().chain(theirs).min())
}

/// A conflicted group: both sides' lines between git-style markers.
fn marker_block(ours: &str, theirs: &str, marker: usize) -> String {
    format!(
        "{} ours\n{ours}{}\n{theirs}{} theirs\n",
        "<".repeat(marker),
        "=".repeat(marker),
        ">".repeat(marker)
    )
}

// --- the git side ---------------------------------------------------------------------

/// `git merge-file -p` over three description texts (temp files), in
/// `cwd`. Exit 0 → clean, 1..=127 → conflicts (markers kept), anything
/// else → `Err` (the whole-file fallback).
pub fn git_body_merge(
    cwd: &Path,
    base: &str,
    ours: &str,
    theirs: &str,
    marker: usize,
) -> Result<(String, bool), String> {
    let temp = |text: &str| -> Result<tempfile::NamedTempFile, String> {
        let mut file = tempfile::NamedTempFile::new()
            .map_err(|err| format!("cannot create a temp file: {err}"))?;
        file.write_all(text.as_bytes())
            .and_then(|()| file.flush())
            .map_err(|err| format!("cannot write a temp file: {err}"))?;
        Ok(file)
    };
    let (base_file, ours_file, theirs_file) = (temp(base)?, temp(ours)?, temp(theirs)?);
    let mut args: Vec<OsString> = vec![
        "merge-file".into(),
        "-p".into(),
        format!("--marker-size={marker}").into(),
    ];
    args.extend(labels());
    args.extend([
        ours_file.path().as_os_str().to_os_string(),
        base_file.path().as_os_str().to_os_string(),
        theirs_file.path().as_os_str().to_os_string(),
    ]);
    let out = super::git::run_plain(cwd, &args).map_err(|err| err.message)?;
    match out.status.code() {
        Some(0) => Ok((out.stdout, false)),
        Some(code) if (1..=127).contains(&code) => Ok((out.stdout, true)),
        _ => Err(format!(
            "git merge-file failed on the description: {}",
            out.stderr.trim()
        )),
    }
}

fn labels() -> [OsString; 6] {
    [
        "-L".into(),
        "ours".into(),
        "-L".into(),
        "base".into(),
        "-L".into(),
        "theirs".into(),
    ]
}

/// The whole-file line merge (`git merge-file` in place over `ours`).
/// Returns the driver exit code: 0 clean, 1 otherwise (conflicts, or git
/// itself failed — `%A` then still holds ours, which git reports as a
/// conflict).
pub fn fallback_line_merge(
    cwd: &Path,
    base: &Path,
    ours: &Path,
    theirs: &Path,
    marker: usize,
) -> u8 {
    let mut args: Vec<OsString> = vec![
        "merge-file".into(),
        format!("--marker-size={marker}").into(),
    ];
    args.extend(labels());
    args.extend([
        ours.as_os_str().to_os_string(),
        base.as_os_str().to_os_string(),
        theirs.as_os_str().to_os_string(),
    ]);
    match super::git::run_plain(cwd, &args) {
        Ok(out) if out.status.code() == Some(0) => 0,
        Ok(out) => {
            if !matches!(out.status.code(), Some(1..=127)) {
                eprintln!(
                    "ticket merge-file: git merge-file failed: {}",
                    out.stderr.trim()
                );
            }
            1
        }
        Err(err) => {
            eprintln!("ticket merge-file: {}", err.message);
            1
        }
    }
}

/// `ticket merge-file <O> <A> <B> [--marker-size N] [--path P]` — the
/// driver entry point `main()` calls before any project resolution.
/// Returns the process exit code: exactly 0 or 1.
pub fn merge_file(
    base: &Path,
    ours: &Path,
    theirs: &Path,
    marker_size: Option<usize>,
    path: Option<&str>,
) -> u8 {
    let marker = marker_size
        .filter(|size| *size > 0)
        .unwrap_or(DEFAULT_MARKER_SIZE);
    let shown = path
        .map(str::to_string)
        .unwrap_or_else(|| ours.display().to_string());
    let cwd = std::env::current_dir().unwrap_or_else(|_| Path::new(".").to_path_buf());
    let fallback = |reason: &str| -> u8 {
        eprintln!("ticket merge-file: {shown}: falling back to a line merge ({reason})");
        fallback_line_merge(&cwd, base, ours, theirs, marker)
    };
    let read = |file: &Path| {
        std::fs::read(file).map_err(|err| format!("cannot read {}: {err}", file.display()))
    };
    let (base_bytes, ours_bytes, theirs_bytes) = match (read(base), read(ours), read(theirs)) {
        (Ok(b), Ok(o), Ok(t)) => (b, o, t),
        (Err(err), _, _) | (_, Err(err), _) | (_, _, Err(err)) => return fallback(&err),
    };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        merge_texts(
            &base_bytes,
            &ours_bytes,
            &theirs_bytes,
            marker,
            &mut |b: &str, o: &str, t: &str, m: usize| git_body_merge(&cwd, b, o, t, m),
        )
    }));
    match outcome {
        Ok(MergeOutcome::Merged { text, conflicts }) => {
            if let Err(err) = std::fs::write(ours, text.as_bytes()) {
                return fallback(&format!("cannot write {}: {err}", ours.display()));
            }
            for name in &conflicts {
                eprintln!("ticket merge-file: {shown}: conflict in {name}");
            }
            u8::from(!conflicts.is_empty())
        }
        Ok(MergeOutcome::Fallback { reason }) => fallback(&reason),
        Err(_) => fallback("internal error"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mirror::render_ticket_md_fields;

    fn fields() -> TicketMdFields {
        TicketMdFields {
            id: "TST-k3v9".to_string(),
            was: None,
            title: "Base title".to_string(),
            status: "todo".to_string(),
            closed: None,
            status_changed: "2026-11-01T10:00:00Z".to_string(),
            theme: Some("core".to_string()),
            release: None,
            created: "2026-11-01T10:00:00Z".to_string(),
            blocks: vec![],
            related: vec![],
            parent: None,
            rank: Some(65536),
            assignee: None,
            deleted: None,
            description: "Line one.\nLine two.\nLine three.\n".to_string(),
        }
    }

    fn no_body(_: &str, _: &str, _: &str, _: usize) -> Result<(String, bool), String> {
        Err("body merge not expected".to_string())
    }

    fn git_available() -> bool {
        std::process::Command::new("git")
            .arg("--version")
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false)
    }

    fn real_body(b: &str, o: &str, t: &str, m: usize) -> Result<(String, bool), String> {
        git_body_merge(Path::new("."), b, o, t, m)
    }

    fn merge(
        base: &TicketMdFields,
        ours: &TicketMdFields,
        theirs: &TicketMdFields,
    ) -> MergeOutcome {
        merge_texts(
            render_ticket_md_fields(base).as_bytes(),
            render_ticket_md_fields(ours).as_bytes(),
            render_ticket_md_fields(theirs).as_bytes(),
            DEFAULT_MARKER_SIZE,
            &mut no_body,
        )
    }

    fn clean(outcome: MergeOutcome) -> String {
        match outcome {
            MergeOutcome::Merged { text, conflicts } if conflicts.is_empty() => text,
            other => panic!("expected a clean merge, got {other:?}"),
        }
    }

    fn conflicted(outcome: MergeOutcome) -> (String, Vec<String>) {
        match outcome {
            MergeOutcome::Merged { text, conflicts } if !conflicts.is_empty() => (text, conflicts),
            other => panic!("expected a conflicted merge, got {other:?}"),
        }
    }

    fn fallback(outcome: MergeOutcome) -> String {
        match outcome {
            MergeOutcome::Fallback { reason } => reason,
            other => panic!("expected a fallback, got {other:?}"),
        }
    }

    #[test]
    fn assignee_merges_one_sided_and_conflicts_when_both_claim() {
        let base = fields();
        // One side claims (status group + assignee), the other edits the
        // title: both land.
        let mut ours = base.clone();
        ours.status = "doing".to_string();
        ours.assignee = Some("alice".to_string());
        let mut theirs = base.clone();
        theirs.title = "Other title".to_string();
        let text = clean(merge(&base, &ours, &theirs));
        let mut expected = ours.clone();
        expected.title = theirs.title.clone();
        assert_eq!(text, render_ticket_md_fields(&expected));
        assert!(text.contains("\nassignee: alice\n"), "{text}");
        // An unclaim on one side applies.
        let mut held = base.clone();
        held.assignee = Some("alice".to_string());
        let mut cleared = held.clone();
        cleared.assignee = None;
        let text = clean(merge(&held, &cleared, &held));
        assert!(!text.contains("assignee:"), "{text}");
        // Two different claims conflict on the assignee group.
        let mut bob = base.clone();
        bob.status = "doing".to_string();
        bob.assignee = Some("bob".to_string());
        let (text, names) = conflicted(merge(&base, &ours, &bob));
        assert_eq!(names, ["assignee"]);
        assert!(
            text.contains(
                "<<<<<<< ours\nassignee: alice\n=======\nassignee: bob\n>>>>>>> theirs\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn scalar_matrix() {
        assert_eq!(merge_scalar(&1, &1, &1), Some(1));
        assert_eq!(merge_scalar(&1, &2, &1), Some(2), "ours changed");
        assert_eq!(merge_scalar(&1, &1, &3), Some(3), "theirs changed");
        assert_eq!(merge_scalar(&1, &4, &4), Some(4), "both the same");
        assert_eq!(merge_scalar(&1, &2, &3), None, "both different");
    }

    #[test]
    fn one_sided_edits_on_both_sides_merge_and_render_canonically() {
        let base = fields();
        let mut ours = base.clone();
        ours.title = "Renamed: with a colon".to_string();
        let mut theirs = base.clone();
        theirs.status = "doing".to_string();
        theirs.status_changed = "2026-11-02T10:00:00Z".to_string();
        theirs.release = Some(3);
        let mut expected = base.clone();
        expected.title = ours.title.clone();
        expected.status = "doing".to_string();
        expected.status_changed = theirs.status_changed.clone();
        expected.release = Some(3);
        assert_eq!(
            clean(merge(&base, &ours, &theirs)),
            render_ticket_md_fields(&expected)
        );
    }

    #[test]
    fn a_same_field_conflict_wraps_only_that_group() {
        let base = fields();
        let mut ours = base.clone();
        ours.title = "Ours".to_string();
        ours.release = Some(2);
        let mut theirs = base.clone();
        theirs.title = "Theirs".to_string();
        let (text, names) = conflicted(merge(&base, &ours, &theirs));
        assert_eq!(names, vec!["title".to_string()]);
        assert!(
            text.contains("\n<<<<<<< ours\ntitle: Ours\n=======\ntitle: Theirs\n>>>>>>> theirs\n"),
            "{text}"
        );
        assert!(
            text.contains("\nrelease: 2\n"),
            "other fields merge: {text}"
        );
        assert!(text.ends_with("# Description\n\nLine one.\nLine two.\nLine three.\n"));
        assert!(
            parse_ticket_md_any(text.as_bytes()).is_err(),
            "markers fail the parse on purpose"
        );
        assert_eq!(text.matches("<<<<<<<").count(), 1);
    }

    #[test]
    fn marker_size_is_honoured() {
        let base = fields();
        let mut ours = base.clone();
        ours.theme = None;
        let mut theirs = base.clone();
        theirs.theme = Some("ui".to_string());
        let (text, names) = conflicted(merge_texts(
            render_ticket_md_fields(&base).as_bytes(),
            render_ticket_md_fields(&ours).as_bytes(),
            render_ticket_md_fields(&theirs).as_bytes(),
            9,
            &mut no_body,
        ));
        assert_eq!(names, vec!["theme".to_string()]);
        assert!(
            text.contains("<<<<<<<<< ours\ntheme:\n=========\ntheme: ui\n>>>>>>>>> theirs\n"),
            "{text}"
        );
    }

    #[test]
    fn the_status_group_moves_as_one_tuple() {
        let base = fields();
        let mut ours = base.clone();
        ours.status = "done".to_string();
        ours.closed = Some("2026-11-03T10:00:00Z".to_string());
        ours.status_changed = "2026-11-03T10:00:00Z".to_string();
        ours.rank = None;
        let mut theirs = base.clone();
        theirs.title = "Theirs".to_string();
        let text = clean(merge(&base, &ours, &theirs));
        assert!(
            text.contains(
                "status: done\nclosed: 2026-11-03T10:00:00Z\nstatus_changed: 2026-11-03T10:00:00Z\n"
            ),
            "{text}"
        );

        // Both moved, to different statuses: the whole group conflicts.
        let mut theirs = base.clone();
        theirs.status = "doing".to_string();
        theirs.status_changed = "2026-11-04T10:00:00Z".to_string();
        let (text, names) = conflicted(merge(&base, &ours, &theirs));
        assert_eq!(names, vec!["status".to_string()]);
        assert!(
            text.contains(
                "<<<<<<< ours\nstatus: done\nclosed: 2026-11-03T10:00:00Z\nstatus_changed: \
                 2026-11-03T10:00:00Z\n=======\nstatus: doing\nclosed:\nstatus_changed: \
                 2026-11-04T10:00:00Z\n>>>>>>> theirs\n"
            ),
            "{text}"
        );

        // Both moved to the same status at different times: the earlier.
        let mut theirs = ours.clone();
        theirs.closed = Some("2026-11-02T09:00:00Z".to_string());
        theirs.status_changed = "2026-11-02T09:00:00Z".to_string();
        let text = clean(merge(&base, &ours, &theirs));
        assert!(text.contains("closed: 2026-11-02T09:00:00Z\n"), "{text}");
    }

    #[test]
    fn set_merge_applies_additions_and_removals_without_resurrection() {
        let ids = |list: &[&str]| list.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        // Both added different ids.
        assert_eq!(
            merge_set(&ids(&["a"]), &ids(&["a", "b"]), &ids(&["a", "c"])),
            ids(&["a", "b", "c"])
        );
        // One added, the other removed.
        assert_eq!(
            merge_set(&ids(&["a", "b"]), &ids(&["a", "b", "c"]), &ids(&["b"])),
            ids(&["b", "c"])
        );
        // Concurrent removals of different ids.
        assert_eq!(
            merge_set(&ids(&["a", "b", "c"]), &ids(&["b", "c"]), &ids(&["a", "c"])),
            ids(&["c"])
        );
        // No resurrection: removed on one side, untouched on the other.
        assert_eq!(merge_set(&ids(&["a"]), &ids(&[]), &ids(&["a"])), ids(&[]));
        // Byte-wise order.
        assert_eq!(
            merge_set(&ids(&[]), &ids(&["b", "B"]), &ids(&["a"])),
            ids(&["B", "a", "b"])
        );
    }

    #[test]
    fn both_sides_adding_blocks_and_related_merge() {
        let base = fields();
        let mut ours = base.clone();
        ours.blocks = vec!["TST-aaaa".to_string()];
        ours.related = vec!["TST-rrr1".to_string()];
        let mut theirs = base.clone();
        theirs.blocks = vec!["TST-bbbb".to_string()];
        theirs.related = vec!["TST-rrr2".to_string()];
        let text = clean(merge(&base, &ours, &theirs));
        assert!(text.contains("\nblocks: [TST-aaaa, TST-bbbb]\n"), "{text}");
        assert!(text.contains("\nrelated: [TST-rrr1, TST-rrr2]\n"), "{text}");
    }

    #[test]
    fn rank_takes_the_lower_value_and_is_bare_when_closed() {
        assert_eq!(merge_rank(Some(5), Some(9), Some(3)), Some(3));
        assert_eq!(merge_rank(Some(5), Some(2), Some(3)), Some(2));
        assert_eq!(merge_rank(Some(5), None, Some(3)), Some(3), "bare yields");
        assert_eq!(merge_rank(Some(5), Some(5), Some(3)), Some(3), "one-sided");
        let base = fields();
        let mut ours = base.clone();
        ours.rank = Some(131072);
        let mut theirs = base.clone();
        theirs.rank = Some(32768);
        let text = clean(merge(&base, &ours, &theirs));
        assert!(text.contains("\nrank: 32768\n"), "{text}");

        // Theirs closed the ticket, ours re-ranked it: closed wins the
        // status, and a closed ticket renders a bare rank.
        let mut theirs = base.clone();
        theirs.status = "canceled".to_string();
        theirs.closed = Some("2026-11-05T10:00:00Z".to_string());
        theirs.status_changed = "2026-11-05T10:00:00Z".to_string();
        theirs.rank = None;
        let text = clean(merge(&base, &ours, &theirs));
        assert!(text.contains("\nrank:\n"), "{text}");
    }

    #[test]
    fn body_conflict_with_a_clean_frontmatter() {
        if !git_available() {
            return;
        }
        let base = fields();
        let mut ours = base.clone();
        ours.description = "Line one.\nOurs two.\nLine three.\n".to_string();
        ours.release = Some(1);
        let mut theirs = base.clone();
        theirs.description = "Line one.\nTheirs two.\nLine three.\n".to_string();
        theirs.title = "Theirs".to_string();
        let outcome = merge_texts(
            render_ticket_md_fields(&base).as_bytes(),
            render_ticket_md_fields(&ours).as_bytes(),
            render_ticket_md_fields(&theirs).as_bytes(),
            DEFAULT_MARKER_SIZE,
            &mut real_body,
        );
        let (text, names) = conflicted(outcome);
        assert_eq!(names, vec![DESCRIPTION.to_string()]);
        assert!(text.contains("\ntitle: Theirs\n") && text.contains("\nrelease: 1\n"));
        assert!(
            text.ends_with(
                "Line one.\n<<<<<<< ours\nOurs two.\n=======\nTheirs two.\n>>>>>>> theirs\nLine \
                 three.\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn body_edits_on_different_lines_merge_cleanly() {
        if !git_available() {
            return;
        }
        let base = fields();
        let mut ours = base.clone();
        ours.description = "Line ONE.\nLine two.\nLine three.\n".to_string();
        let mut theirs = base.clone();
        theirs.description = "Line one.\nLine two.\nLine THREE.\n".to_string();
        let text = clean(merge_texts(
            render_ticket_md_fields(&base).as_bytes(),
            render_ticket_md_fields(&ours).as_bytes(),
            render_ticket_md_fields(&theirs).as_bytes(),
            DEFAULT_MARKER_SIZE,
            &mut real_body,
        ));
        assert!(
            text.ends_with("Line ONE.\nLine two.\nLine THREE.\n"),
            "{text}"
        );
    }

    #[test]
    fn a_field_conflict_leaves_the_body_alone() {
        let base = fields();
        let mut ours = base.clone();
        ours.parent = Some("TST-p001".to_string());
        let mut theirs = base.clone();
        theirs.parent = Some("TST-p002".to_string());
        theirs.description = "Changed on theirs only.\n".to_string();
        let (text, names) = conflicted(merge(&base, &ours, &theirs));
        assert_eq!(names, vec!["parent".to_string()]);
        assert!(
            text.ends_with("# Description\n\nChanged on theirs only.\n"),
            "{text}"
        );
    }

    #[test]
    fn every_fallback_trigger() {
        let base = render_ticket_md_fields(&fields());
        let mut other = fields();
        other.title = "Other".to_string();
        let other = render_ticket_md_fields(&other);
        let run = |b: &str, o: &str, t: &str| {
            merge_texts(
                b.as_bytes(),
                o.as_bytes(),
                t.as_bytes(),
                DEFAULT_MARKER_SIZE,
                &mut no_body,
            )
        };
        assert!(fallback(run("", &base, &other)).contains("no common ancestor"));
        assert!(fallback(run(&base, "not a ticket", &other)).contains("ours does not parse"));
        let unknown = base.replace("title:", "reviewer: me\ntitle:");
        assert!(fallback(run(&base, &base, &unknown)).contains("theirs does not parse"));
        let foreign = other.replace("id: TST-k3v9", "id: TST-zzzz");
        assert!(fallback(run(&base, &base, &foreign)).contains("different ids"));
        let legacy = base.replace("rank:", "history:\n- todo@2026-11-01T10:00:00Z\n\nrank:");
        assert!(fallback(run(&legacy, &base, &other)).contains("legacy `history:`"));
        let no_stamp = base.replace("status_changed: 2026-11-01T10:00:00Z\n", "");
        assert!(fallback(run(&base, &no_stamp, &other)).contains("status_changed"));
        let mut failing = |_: &str, _: &str, _: &str, _: usize| Err("boom".to_string());
        let mut a = fields();
        a.description = "a\n".to_string();
        let mut b = fields();
        b.description = "b\n".to_string();
        let reason = fallback(merge_texts(
            base.as_bytes(),
            render_ticket_md_fields(&a).as_bytes(),
            render_ticket_md_fields(&b).as_bytes(),
            DEFAULT_MARKER_SIZE,
            &mut failing,
        ));
        assert_eq!(reason, "boom");
    }

    #[test]
    fn retired_keys_are_dropped_not_a_fallback() {
        let base = render_ticket_md_fields(&fields());
        let old = base.replace(
            "created: 2026-11-01T10:00:00Z\n",
            "created: 2026-11-01T10:00:00Z\nmodified: 2026-11-01T11:00:00Z\nrevision: 0123456789abcdef\n",
        );
        let mut theirs = fields();
        theirs.title = "Theirs".to_string();
        let text = clean(merge_texts(
            old.as_bytes(),
            old.as_bytes(),
            render_ticket_md_fields(&theirs).as_bytes(),
            DEFAULT_MARKER_SIZE,
            &mut no_body,
        ));
        assert_eq!(text, render_ticket_md_fields(&theirs));
    }

    fn variants() -> Vec<TicketMdFields> {
        let mut out = vec![fields()];
        let mut f = fields();
        f.was = Some("TST-0042".to_string());
        f.title = "true".to_string();
        f.status = "done".to_string();
        f.closed = Some("2026-11-02T10:00:00Z".to_string());
        f.rank = None;
        f.theme = None;
        f.release = Some(4);
        f.blocks = vec!["TST-aaaa".to_string(), "TST-bbbb".to_string()];
        f.related = vec!["TST-cccc".to_string()];
        f.parent = Some("TST-dddd".to_string());
        f.deleted = Some("2026-11-03T10:00:00Z".to_string());
        f.description = String::new();
        out.push(f);
        let mut f = fields();
        f.title = "It's: 'quoted' — ünïcode".to_string();
        f.description = "# Heading\n\n---\n\nbody\n".to_string();
        out.push(f);
        out
    }

    #[test]
    fn merging_a_file_with_itself_is_the_identity_and_render_round_trips() {
        for fields in variants() {
            let text = render_ticket_md_fields(&fields);
            assert_eq!(side_fields(text.as_bytes(), "x").unwrap(), fields);
            assert_eq!(
                clean(merge_texts(
                    text.as_bytes(),
                    text.as_bytes(),
                    text.as_bytes(),
                    DEFAULT_MARKER_SIZE,
                    &mut no_body
                )),
                text
            );
        }
    }

    #[test]
    fn the_renderer_refactor_is_byte_identical() {
        // The pre-TCK-0135 render of a fully populated ticket, verbatim.
        let ticket = crate::model::Ticket {
            id: "TST-k3v9".to_string(),
            was: Some("TST-0001".to_string()),
            num: 1,
            title: "Fix: bug".to_string(),
            status: "doing".to_string(),
            theme: Some("core".to_string()),
            release: Some(2),
            card_rank: Some(crate::store::rank::key(65536)),
            created_at: "2026-08-24T10:00:00Z".to_string(),
            modified_at: "2026-08-24T11:00:00Z".to_string(),
            closed_at: None,
            status_changed_at: "2026-08-24T10:30:00Z".to_string(),
            status_history: Vec::new(),
            desc_hash: String::new(),
            spec_hash: String::new(),
            report_hash: String::new(),
            revision: String::new(),
            description: "Body.\n".to_string(),
            spec: String::new(),
            report: String::new(),
            deleted_at: Some("2026-08-25T10:00:00Z".to_string()),
            assignee: None,
            claimed_at: None,
            lease: None,
        };
        let text = crate::mirror::render_ticket_md_with_parent(
            &ticket,
            &["TST-aaaa".to_string()],
            &[],
            Some("TST-pppp"),
        );
        assert_eq!(
            text,
            "---\nid: TST-k3v9\nwas: TST-0001\n\ntitle: 'Fix: bug'\n\nstatus: doing\nclosed:\n\
             status_changed: 2026-08-24T10:30:00Z\n\ntheme: core\n\nrelease: 2\n\ncreated: \
             2026-08-24T10:00:00Z\n\nblocks: [TST-aaaa]\n\nrelated: []\n\nparent: TST-pppp\n\n\
             rank: 65536\n\ndeleted: 2026-08-25T10:00:00Z\n---\n\n# Description\n\nBody.\n"
        );
    }
}
