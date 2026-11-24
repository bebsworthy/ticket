//! TCK-0131: comments and questions travel through git as each ticket's
//! union-merged `discussion.jsonl` event log.
//!
//! - two real git clones over one origin: A comments while B answers a
//!   question; both merge with zero git conflicts (`merge=union`), each
//!   imports the other's events, the folds are identical, and a re-sync is
//!   a no-op on both (no ping-pong, clean trees);
//! - the re-anchor-on-replay paths: a comment pulled together with the
//!   description edit it anchors to lands verbatim; a comment written
//!   against an older description re-anchors with its positions as hints;
//! - the concurrent resolve-vs-answer rule surfaces as a sync note;
//! - a merge without the attribute leaves conflict markers — the fold
//!   skips them and imports both sides, and the file is rewritten clean;
//! - duplicate and shuffled lines are clean (no rewrite); a deleted log is
//!   regenerated; a malformed line is a conflict that `--keep-db` (archive
//!   + rewrite) and a fixed `--keep-file` both resolve;
//! - legacy `c-000123`/`q-000045` ids resolve through the aliases on the
//!   CLI cores; the catch-up writes the logs of an upgraded project once,
//!   quietly.

use crate::common;
use common::{
    commit_all, copy_tree, git, new_ticket, pull, rebuild_at_version, Sandbox, TwoClones, World,
};

use std::path::{Path, PathBuf};

use ticket::project::resolution::ResolvedProject;
use ticket::store::{CommentFilter, QuestionFilter};
use ticket::sync::{audit_with, sync_full, sync_with};

// --- harness -----------------------------------------------------------------------

fn desc_set(
    resolved: &mut ResolvedProject,
    id: &str,
    text: &str,
) -> Result<(), ticket::error::TicketError> {
    ticket::task::content_with(
        resolved,
        id,
        ticket::store::ContentTarget::Desc,
        ticket::task::ContentOp::Set,
        text.as_bytes(),
        false,
    )
    .map(|_| ())
}

/// [`TwoClones`] around one shared ticket, plus its id and mirror dir.
struct Clones {
    _world: World,
    a_path: PathBuf,
    b_path: PathBuf,
    a: ResolvedProject,
    b: ResolvedProject,
    id: String,
    rel_dir: String,
}

/// Two clones of one project with one ticket (`desc` as its description
/// and one open question with two suggestions, both created on A before
/// the clone): B adopts the directory — its discussion arrives through
/// the log. Each clone has the other as `origin`.
fn shared_clones(desc: &str, attributes: bool) -> Clones {
    let clones = TwoClones::builder()
        .titles(&["Shared"])
        .attributes(attributes)
        .seed(|a, ids| {
            desc_set(a, &ids[0], desc).expect("desc");
            ticket::questions::add_with(
                a,
                &ids[0],
                "{\"question\":\"Which way?\",\"suggestions\":[{\"text\":\"left\"},{\"text\":\"right\"}]}\n", ticket::questions::LocalFiles::Disabled,
            )
            .expect("question");
        })
        .build();
    let TwoClones {
        world,
        a_path,
        b_path,
        a,
        b,
        ids,
    } = clones;
    let rel_dir = log_dir(&a, &ids[0]);
    Clones {
        _world: world,
        a_path,
        b_path,
        a,
        b,
        id: ids[0].clone(),
        rel_dir,
    }
}

fn log_dir(resolved: &ResolvedProject, id: &str) -> String {
    ticket::mirror::locate_ticket(resolved, id)
        .unwrap()
        .rel_dir
        .expect("dir")
}

fn log_path(root: &Path, rel_dir: &str) -> PathBuf {
    root.join(rel_dir).join("discussion.jsonl")
}

fn read_log(root: &Path, rel_dir: &str) -> String {
    std::fs::read_to_string(log_path(root, rel_dir)).unwrap()
}

/// The comparable discussion state of one clone (ids, texts, statuses,
/// dates — everything the fold owns).
fn state(resolved: &ResolvedProject, id: &str) -> String {
    let comments = resolved
        .store
        .list_comments(
            id,
            &CommentFilter {
                include_deleted: true,
                ..CommentFilter::default()
            },
        )
        .unwrap();
    let questions = resolved
        .store
        .list_questions(id, &QuestionFilter::default())
        .unwrap();
    let mut out = String::new();
    for c in comments {
        out.push_str(&format!(
            "{} {} {} {} {:?}\n",
            c.id, c.date, c.status, c.text, c.deleted_at
        ));
    }
    for q in questions {
        out.push_str(&format!(
            "{} {} {} {:?} {:?} {:?} {:?}\n",
            q.question.id,
            q.question.date,
            q.question.status,
            q.question.answer_text,
            q.question.answer_date,
            q.question.revised_at,
            q.suggestions.iter().map(|s| s.approved).collect::<Vec<_>>()
        ));
    }
    out
}

fn question_id(resolved: &ResolvedProject, id: &str) -> String {
    resolved
        .store
        .list_questions(id, &QuestionFilter::default())
        .unwrap()[0]
        .question
        .id
        .clone()
}

fn comment(resolved: &mut ResolvedProject, id: &str, from: &str, to: &str, text: &str) -> String {
    let out = ticket::comments::add_with(resolved, id, "desc", from, to, None, text)
        .expect("comment add");
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    out.data["id"].as_str().unwrap().to_string()
}

/// Distinct stamps for the two sides (two seconds: a write right after
/// another can be stamped a second ahead by the monotonic floors).
///
/// TCK-9zgt: the in-process test clock moves instead of the wall clock
/// (both clones run on this test's thread).
fn next_second() {
    ticket::clock::advance_for_tests(2);
}

// --- two clones, real git ------------------------------------------------------------

#[test]
fn comment_and_answer_from_two_clones_merge_and_converge() {
    let mut c = shared_clones("alpha\nbeta\ngamma\n", true);
    let qid = question_id(&c.b, &c.id);
    assert_eq!(
        qid,
        question_id(&c.a, &c.id),
        "the adopted question keeps its id"
    );
    assert!(ticket::discussion::is_hash_id(&qid), "{qid}");

    // A comments; B answers — the same ticket, the same log file.
    let before = read_log(&c.a_path, &c.rel_dir);
    let cid = comment(&mut c.a, &c.id, "L2-C1", "L2-C5", "why beta?");
    let after = read_log(&c.a_path, &c.rel_dir);
    assert!(after.starts_with(&before), "a local write appends");
    assert_eq!(
        after.lines().count(),
        before.lines().count() + 1,
        "exactly one line"
    );
    commit_all(&c.a_path, "a: comment");
    ticket::questions::answer_with(&mut c.b, &c.id, &qid, "left it is").expect("answer");
    commit_all(&c.b_path, "b: answer");

    // B merges A: the union attribute merges the log; nothing conflicts.
    assert!(!pull(&c.b_path), "union merge, no git conflict");
    let merged = read_log(&c.b_path, &c.rel_dir);
    assert!(!merged.contains("<<<<<<<"), "{merged}");
    let out = sync_with(&c.b, false, false, false).expect("b imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(
        out.data["imports"].as_array().unwrap().len(),
        1,
        "{}",
        out.markdown
    );
    let imported =
        c.b.store
            .list_comments(&c.id, &CommentFilter::default())
            .unwrap();
    assert_eq!(imported.len(), 1);
    assert_eq!(imported[0].id, cid, "the comment keeps its id");
    assert!(!imported[0].drifted, "anchored to the same document");
    assert_eq!(
        git(&c.b_path, &["status", "--porcelain"]),
        "",
        "replay re-emits nothing: the merged file already holds every event"
    );

    // A takes B's merge and imports the answer.
    assert!(!pull(&c.a_path));
    let out = sync_with(&c.a, false, false, false).expect("a imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(state(&c.a, &c.id), state(&c.b, &c.id), "identical folds");
    assert_eq!(
        git(&c.a_path, &["status", "--porcelain"]),
        "",
        "questions.md agrees too"
    );

    // Re-syncing is a no-op on both sides.
    for (resolved, path) in [(&c.a, &c.a_path), (&c.b, &c.b_path)] {
        let out = sync_with(resolved, false, false, false).expect("resync");
        assert_eq!(
            out.data["imports"].as_array().unwrap().len(),
            0,
            "{}",
            out.markdown
        );
        assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
        assert!(out.data.get("reformatted").is_none(), "{}", out.markdown);
        assert_eq!(git(path, &["status", "--porcelain"]), "");
    }
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&c.b.store);
}

#[test]
fn a_comment_pulled_with_its_document_edit_lands_verbatim() {
    let mut c = shared_clones("alpha\nbeta\n", true);
    desc_set(&mut c.a, &c.id, "intro\n\nalpha\nbeta\n").expect("edit");
    comment(&mut c.a, &c.id, "L4-C1", "L4-C5", "on the new beta");
    commit_all(&c.a_path, "a: edit + comment");
    assert!(!pull(&c.b_path));
    let out = sync_with(&c.b, false, false, false).expect("import");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let comments =
        c.b.store
            .list_comments(&c.id, &CommentFilter::default())
            .unwrap();
    assert_eq!(comments.len(), 1);
    assert_eq!(
        (comments[0].from_lc.as_str(), comments[0].to_lc.as_str()),
        ("L4-C1", "L4-C5")
    );
    assert!(!comments[0].drifted);
    let ticket = c.b.store.get_ticket(&c.id).unwrap().unwrap();
    assert_eq!(comments[0].target_revision, ticket.desc_hash);
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&c.b.store);
}

#[test]
fn a_comment_on_an_older_description_re_anchors_with_its_hints() {
    let mut c = shared_clones("alpha\nbeta\ngamma\n", true);
    // A comments on the base document; B moved the text down meanwhile.
    comment(&mut c.a, &c.id, "L3-C1", "L3-C6", "gamma?");
    commit_all(&c.a_path, "a: comment");
    desc_set(&mut c.b, &c.id, "intro\n\nalpha\nbeta\ngamma\n").expect("edit");
    commit_all(&c.b_path, "b: edit");
    assert!(!pull(&c.b_path), "different files: no conflict");
    let out = sync_with(&c.b, false, false, false).expect("import");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let comments =
        c.b.store
            .list_comments(&c.id, &CommentFilter::default())
            .unwrap();
    assert_eq!(
        (comments[0].from_lc.as_str(), comments[0].to_lc.as_str()),
        ("L5-C1", "L5-C6")
    );
    assert!(!comments[0].drifted, "the exact phase found the quote");
    let ticket = c.b.store.get_ticket(&c.id).unwrap().unwrap();
    assert_eq!(comments[0].target_revision, ticket.desc_hash);
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&c.b.store);
}

#[test]
fn a_resolve_that_missed_an_answer_is_a_sync_note() {
    let mut c = shared_clones("alpha\n", true);
    let qid = question_id(&c.a, &c.id);
    // Both clones see the first answer.
    ticket::questions::answer_with(&mut c.a, &c.id, &qid, "first").expect("answer");
    commit_all(&c.a_path, "a: answer");
    assert!(!pull(&c.b_path));
    sync_with(&c.b, false, false, false).expect("b imports");
    // A re-answers; B (not having seen it) resolves a moment later.
    next_second();
    ticket::questions::answer_with(&mut c.a, &c.id, &qid, "second thoughts").expect("re-answer");
    commit_all(&c.a_path, "a: re-answer");
    next_second();
    ticket::questions::resolve_with(&mut c.b, &c.id, &qid).expect("resolve");
    commit_all(&c.b_path, "b: resolve");

    // Both sides re-rendered questions.md, but the view is local and
    // git-ignored (TCK-h33c): only the union-merged log travels, so the
    // merge is clean.
    assert!(!pull(&c.b_path), "no git conflict on the view");
    let out = sync_with(&c.b, false, false, false).expect("b imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let notes = out.data["notes"].as_array().expect("notes").clone();
    assert!(
        notes.iter().any(|n| {
            let n = n.as_str().unwrap();
            n.contains(&qid) && n.contains("resolve")
        }),
        "{notes:?}"
    );
    assert!(
        !notes
            .iter()
            .any(|n| n.as_str().unwrap().contains("lost+found")),
        "nothing to archive: no other clone's view arrived {notes:?}"
    );
    assert!(out.markdown.contains("note:"), "{}", out.markdown);
    let view =
        &c.b.store
            .list_questions(&c.id, &QuestionFilter::default())
            .unwrap()[0];
    assert_eq!(
        view.question.status, "answered",
        "the stale resolve is ignored"
    );
    assert_eq!(
        view.question.answer_text.as_deref(),
        Some("second thoughts")
    );
    // Nothing tracked changed (the view is local): A takes the merge.
    assert_eq!(git(&c.b_path, &["status", "--porcelain"]), "");
    assert!(!pull(&c.a_path));
    sync_with(&c.a, false, false, false).expect("a imports");
    assert_eq!(state(&c.a, &c.id), state(&c.b, &c.id));
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&c.b.store);
}

/// TCK-h33c's required two-clone test: both clones add and answer
/// questions on the same ticket; the merge has no git conflict (in-process
/// init registers no `ticket.md` driver, so this is plain git plus the
/// committed `.gitattributes`/`.gitignore` blocks), `ticket sync` replays
/// the events, and each clone's `questions.md` equals the render of the
/// merged log, with a clean `git status`.
#[test]
fn questions_on_both_clones_merge_without_a_view_conflict() {
    {
        let attributes = true;
        let mut c = shared_clones("alpha\n", attributes);
        let qid = question_id(&c.a, &c.id);
        let view_path = |root: &Path| root.join(&c.rel_dir).join("questions.md");
        // A fresh clone's view is generated locally, never committed.
        assert!(view_path(&c.b_path).is_file(), "adoption rendered B's view");
        assert_eq!(
            git(&c.b_path, &["ls-files", "--", "docs/tasks/**/questions.md"]),
            "",
            "the view is never committed"
        );
        ticket::questions::add_with(
            &mut c.a,
            &c.id,
            "{\"question\":\"From A?\"}\n",
            ticket::questions::LocalFiles::Disabled,
        )
        .expect("a asks");
        ticket::questions::answer_with(&mut c.a, &c.id, &qid, "left").expect("a answers");
        commit_all(&c.a_path, "a: questions");
        ticket::questions::add_with(
            &mut c.b,
            &c.id,
            "{\"question\":\"From B?\"}\n",
            ticket::questions::LocalFiles::Disabled,
        )
        .expect("b asks");
        commit_all(&c.b_path, "b: question");

        assert!(
            !pull(&c.b_path),
            "no git conflict (attributes: {attributes})"
        );
        let out = sync_with(&c.b, false, false, false).expect("b imports");
        assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
        assert_eq!(out.data["counts"]["missing"], 0, "{}", out.markdown);
        // The sync wrote nothing tracked (the view is local); A takes the
        // merge commit as it is.
        assert!(!git(&c.b_path, &["status", "--porcelain"]).contains("questions.md"));
        assert!(!pull(&c.a_path), "no git conflict back on A");
        let out = sync_with(&c.a, false, false, false).expect("a imports");
        assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
        assert_eq!(state(&c.a, &c.id), state(&c.b, &c.id), "identical folds");
        for (resolved, root) in [(&c.a, &c.a_path), (&c.b, &c.b_path)] {
            let questions = resolved
                .store
                .list_questions(&c.id, &QuestionFilter::default())
                .unwrap();
            assert_eq!(questions.len(), 3);
            assert_eq!(
                std::fs::read_to_string(view_path(root)).unwrap(),
                ticket::mirror::render_questions_md(&c.id, &questions),
                "the view is the render of the merged log"
            );
            let status = git(root, &["status", "--porcelain"]);
            assert!(!status.contains("questions.md"), "{status}");
            if attributes {
                assert_eq!(status, "", "clean tree");
            }
        }
        common::assert_fts_consistent(&c.a.store);
        common::assert_fts_consistent(&c.b.store);
    }
}

/// TCK-h33c: an absent view is normal — recorded row or not, it is never
/// `missing` or a deleted-file conflict; the audit does not list it, and
/// the mutating sync writes it back quietly (no report line).
#[test]
fn an_absent_view_is_regenerated_quietly_never_missing() {
    let c = shared_clones("alpha\n", true);
    let path = c.b_path.join(&c.rel_dir).join("questions.md");
    let original = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let audit = audit_with(&c.b, false).expect("audit");
    assert_eq!(audit.data["counts"]["conflicts"], 0, "{}", audit.markdown);
    assert_eq!(audit.data["counts"]["missing"], 0, "{}", audit.markdown);
    assert!(
        !audit.markdown.contains("questions.md"),
        "{}",
        audit.markdown
    );
    assert!(!audit.markdown.contains("outdated"), "{}", audit.markdown);
    let out = sync_with(&c.b, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(out.data["counts"]["missing"], 0, "{}", out.markdown);
    assert!(!out.markdown.contains("questions.md"), "{}", out.markdown);
    assert!(out.data.get("reformatted").is_none(), "{}", out.markdown);
    assert!(!out.needs_attention_code(), "{}", out.markdown);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    assert_eq!(git(&c.b_path, &["status", "--porcelain"]), "");

    // A question op on an absent view writes it too (no conflict).
    std::fs::remove_file(&path).unwrap();
    let mut b = c.b;
    let out = ticket::questions::add_with(
        &mut b,
        &c.id,
        "{\"question\":\"Again?\"}\n",
        ticket::questions::LocalFiles::Disabled,
    )
    .expect("question");
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(std::fs::read_to_string(&path).unwrap().contains("Again?"));
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&b.store);
}

/// TCK-h33c: git moves only tracked files, so a rename pulled from the
/// other clone leaves this clone's git-ignored view behind in the old
/// directory. That husk is never a second directory for the id; the next
/// sync sweeps it (archiving bytes ticket never generated) and renders the
/// view in the new directory.
#[test]
fn a_pulled_rename_leaves_no_view_husk_behind() {
    let mut c = shared_clones("alpha\n", true);
    ticket::task::update_with(&mut c.a, &c.id, br#"{"title":"Moved"}"#.as_ref()).expect("rename");
    commit_all(&c.a_path, "a: rename");
    let old_view = c.b_path.join(&c.rel_dir).join("questions.md");
    std::fs::write(&old_view, "a local scribble\n").unwrap();
    assert!(!pull(&c.b_path), "plain rename, no conflict");
    let old_dir = c.b_path.join(&c.rel_dir);
    assert!(
        ticket::mirror::is_view_husk(&old_dir),
        "git left the view behind"
    );

    let out = sync_with(&c.b, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert!(!old_dir.exists(), "the husk is swept");
    let notes = out.data["notes"].as_array().cloned().unwrap_or_default();
    assert!(
        notes
            .iter()
            .any(|n| n.as_str().unwrap().contains("lost+found")),
        "the scribble is archived, never silently lost: {notes:?}"
    );
    let new_dir = log_dir(&c.b, &c.id);
    assert!(new_dir.ends_with("-Moved"), "{new_dir}");
    assert!(c.b_path.join(&new_dir).join("questions.md").is_file());
    assert_eq!(git(&c.b_path, &["status", "--porcelain"]), "");
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&c.b.store);
}

#[test]
fn conflict_markers_without_the_attribute_fold_both_sides() {
    let mut c = shared_clones("alpha\nbeta\n", false);
    comment(&mut c.a, &c.id, "L1-C1", "L1-C6", "from a");
    commit_all(&c.a_path, "a");
    comment(&mut c.b, &c.id, "L2-C1", "L2-C5", "from b");
    commit_all(&c.b_path, "b");
    assert!(pull(&c.b_path), "both appended at EOF: a git conflict");
    let log = read_log(&c.b_path, &c.rel_dir);
    assert!(log.contains("<<<<<<<"), "{log}");
    commit_all(&c.b_path, "merge with markers");
    let out = sync_with(&c.b, false, false, false).expect("import");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let comments =
        c.b.store
            .list_comments(&c.id, &CommentFilter::default())
            .unwrap();
    assert_eq!(comments.len(), 2);
    let log = read_log(&c.b_path, &c.rel_dir);
    assert!(
        !log.contains("<<<<<<<") && !log.contains("======="),
        "{log}"
    );
    ticket::discussion::parse_log(log.as_bytes()).expect("a clean log again");
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&c.b.store);
}

#[test]
fn duplicate_and_shuffled_lines_are_clean_and_never_rewritten() {
    let mut c = shared_clones("alpha\n", true);
    comment(&mut c.a, &c.id, "L1-C1", "L1-C6", "one");
    comment(&mut c.a, &c.id, "L1-C1", "L1-C3", "two");
    let path = log_path(&c.a_path, &c.rel_dir);
    let text = std::fs::read_to_string(&path).unwrap();
    let mut lines: Vec<&str> = text.lines().collect();
    lines.reverse();
    lines.push(lines[0]);
    let shuffled = format!("{}\n", lines.join("\n"));
    std::fs::write(&path, &shuffled).unwrap();
    let before = state(&c.a, &c.id);
    let audit = audit_with(&c.a, false).expect("audit");
    assert_eq!(audit.data["counts"]["conflicts"], 0, "{}", audit.markdown);
    let out = sync_with(&c.a, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(out.data["imports"].as_array().unwrap().len(), 0);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        shuffled,
        "not rewritten"
    );
    assert_eq!(state(&c.a, &c.id), before);
    // Recorded now: the next audit takes the fast path and stays clean.
    let audit = audit_with(&c.a, false).expect("audit");
    assert_eq!(audit.data["counts"]["conflicts"], 0);
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&c.b.store);
}

#[test]
fn a_deleted_log_is_regenerated_quietly() {
    let c = shared_clones("alpha\n", true);
    let path = log_path(&c.b_path, &c.rel_dir);
    let original = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let audit = audit_with(&c.b, false).expect("audit");
    assert_eq!(audit.data["counts"]["conflicts"], 0, "{}", audit.markdown);
    assert_eq!(audit.data["outdated"], 1, "{}", audit.markdown);
    let out = sync_with(&c.b, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&c.b.store);
}

#[test]
fn a_malformed_line_is_a_conflict_until_keep_db_or_a_fixed_keep_file() {
    let mut c = shared_clones("alpha\n", true);
    let path = log_path(&c.a_path, &c.rel_dir);
    let good = std::fs::read_to_string(&path).unwrap();
    let broken = format!("{good}{{\"v\":1,\"eid\":\"0000000000000000\"\n");
    std::fs::write(&path, &broken).unwrap();
    let out = sync_with(&c.a, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    let conflict = &out.data["conflicts"][0];
    assert!(conflict["path"]
        .as_str()
        .unwrap()
        .ends_with("/discussion.jsonl"));
    assert!(
        conflict["reason"].as_str().unwrap().contains("line"),
        "{conflict}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken, "preserved");

    // A comment op still commits; the append is blocked (exit-2 warning).
    let out = ticket::comments::add_with(&mut c.a, &c.id, "desc", "L1-C1", "L1-C6", None, "x")
        .expect("comment add");
    assert!(
        out.warnings.iter().any(|w| w.contains("discussion.jsonl")),
        "{:?}",
        out.warnings
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);

    // --keep-db: archived, rewritten from the database (the new comment too).
    let spec = format!("{}:discussion.jsonl", c.id);
    let out = sync_full(&c.a, None, Some(&spec), false, false, false, false).expect("keep-db");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let archived = out.data["resolutions"]["kept_db"][0]["archived_to"]
        .as_str()
        .expect("archived")
        .to_string();
    assert_eq!(
        std::fs::read_to_string(c.a_path.join(archived)).unwrap(),
        broken
    );
    let rewritten = std::fs::read_to_string(&path).unwrap();
    let parsed = ticket::discussion::parse_log(rewritten.as_bytes()).unwrap();
    assert_eq!(parsed.events.len(), 2, "the question add + the new comment");

    // --keep-file on a still-broken log is a hard error (nothing applied);
    // once the bad line is fixed the log is no conflict at all — the next
    // sync replays whatever it carries.
    std::fs::write(&path, format!("{rewritten}garbage\n")).unwrap();
    let out = sync_with(&c.a, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1);
    let err = sync_full(&c.a, Some(&spec), None, false, false, false, false)
        .expect_err("still broken: keep-file refuses");
    assert_eq!(
        err.kind,
        ticket::error::ErrorKind::Invalid,
        "{}",
        err.message
    );
    let cid =
        c.a.store
            .list_comments(&c.id, &CommentFilter::default())
            .unwrap()[0]
            .id
            .clone();
    let pulled = ticket::discussion::Event::new(
        "2031-01-01T00:00:00Z",
        0,
        &cid,
        None,
        ticket::discussion::Op::CommentClose,
    );
    std::fs::write(&path, format!("{rewritten}{}", pulled.line())).unwrap();
    let out = sync_with(&c.a, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let comments =
        c.a.store
            .list_comments(&c.id, &CommentFilter::default())
            .unwrap();
    assert_eq!(
        comments[0].status, "closed",
        "the fixed file's event replayed"
    );
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&c.b.store);
}

#[test]
fn a_cross_clone_id_collision_is_a_conflict() {
    let mut c = shared_clones("alpha\n", true);
    let cid = comment(&mut c.a, &c.id, "L1-C1", "L1-C6", "mine");
    let path = log_path(&c.a_path, &c.rel_dir);
    // Another clone "drew" the same id for a different comment.
    let other = ticket::discussion::Event::new(
        "2030-01-01T00:00:00Z",
        0,
        &cid,
        None,
        ticket::discussion::Op::CommentAdd {
            target: "desc".into(),
            rev: "x".into(),
            from: "L1-C1".into(),
            to: "L1-C2".into(),
            src: "a".into(),
            text: "theirs".into(),
            was: None,
        },
    );
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str(&other.line());
    std::fs::write(&path, &text).unwrap();
    let out = sync_with(&c.a, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    assert!(
        out.data["conflicts"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("collision"),
        "{}",
        out.markdown
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "preserved");
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&c.b.store);
}

// --- legacy ids and the upgrade ----------------------------------------------------

/// A pre-v13 project: the ticket's comment and question rows carry legacy
/// ids and no log exists; the v13 migration backfills on the next open.
/// The rows and the mirror come from the current write paths; the database
/// is then rebuilt as a genuine schema-12 one.
fn upgraded_project() -> (Sandbox, String) {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Legacy");
    desc_set(&mut resolved, &id, "alpha\nbeta\n").expect("desc");
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    let conn = resolved.store.conn();
    conn.execute(
        "INSERT INTO comments (id, ticket, date, target, target_revision, from_lc, to_lc, \
         src_text, text, status) VALUES ('c-000007', ?1, '2026-08-22T10:00:00Z', 'desc', ?2, \
         'L2-C1', 'L2-C5', 'beta', 'legacy note', 'open')",
        rusqlite::params![id, ticket.desc_hash],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO questions (id, ticket, date, status, question) VALUES \
         ('q-000003', ?1, '2026-08-22T09:00:00Z', 'open', 'Legacy question?')",
        rusqlite::params![id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO suggestions (question, idx, text, approved) VALUES ('q-000003', 0, 'yes', 0)",
        (),
    )
    .unwrap();
    // The pre-upgrade binary indexed those rows (raw SQL bypasses FTS).
    resolved.store.rebuild_fts().unwrap();
    // The pre-upgrade binary's questions.md (legacy ids), recorded clean.
    ticket::mirror::regenerate_ticket(&resolved, &id).unwrap();
    drop(resolved);
    // A genuine v12 database holding those rows (TCK-zx2w).
    rebuild_at_version(sb.root(), 12);
    (sb, id)
}

#[test]
fn the_v13_migration_backfills_and_the_catch_up_writes_the_log_once() {
    let (sb, id) = upgraded_project();
    let mut resolved = sb.resolved(); // migrates
    assert_eq!(
        resolved.store.schema_version().unwrap(),
        ticket::consts::STORAGE_SCHEMA_VERSION
    );
    let comments = resolved
        .store
        .list_comments(&id, &CommentFilter::default())
        .unwrap();
    assert!(
        ticket::discussion::is_hash_id(&comments[0].id),
        "{}",
        comments[0].id
    );
    let qid = question_id(&resolved, &id);
    assert!(ticket::discussion::is_hash_id(&qid), "{qid}");

    // The read-only audit: pending, never attention.
    let audit = audit_with(&resolved, false).expect("audit");
    assert_eq!(audit.data["counts"]["conflicts"], 0, "{}", audit.markdown);
    assert_eq!(audit.data["outdated"], 1, "{}", audit.markdown);
    // The catch-up: one quiet rewrite (log written, questions.md re-rendered).
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(out.data["imports"].as_array().unwrap().len(), 0);
    assert_eq!(out.data["reformatted"], 1, "{}", out.markdown);
    let rel_dir = log_dir(&resolved, &id);
    let log = read_log(sb.root(), &rel_dir);
    assert!(
        log.contains("\"was\":\"c-000007\"") && log.contains("\"was\":\"q-000003\""),
        "{log}"
    );
    // TCK-97av: the backfill writes v1, reproducible on every release.
    assert!(
        log.lines().all(|line| line.starts_with("{\"v\":1,")),
        "{log}"
    );
    let questions_md =
        std::fs::read_to_string(sb.root().join(&rel_dir).join("questions.md")).unwrap();
    assert!(questions_md.contains(&qid), "{questions_md}");
    let again = sync_with(&resolved, false, false, false).expect("resync");
    assert!(
        again.data.get("reformatted").is_none(),
        "{}",
        again.markdown
    );

    // Legacy ids resolve on every core.
    let out = ticket::comments::set_status_with(&mut resolved, &id, "c-000007", false)
        .expect("close by legacy id");
    assert_eq!(out.data["id"], comments[0].id);
    assert_eq!(out.data["status"], "closed");
    let out = ticket::questions::approve_with(&mut resolved, &id, "Q-000003", 1)
        .expect("approve by legacy id (any case)");
    assert_eq!(out.data["id"], qid);
    assert_eq!(out.data["was"], "q-000003");
    // New events append as v2; the backfilled v1 lines stay byte-identical.
    let grown = read_log(sb.root(), &rel_dir);
    assert!(grown.starts_with(&log), "{grown}");
    let appended: Vec<&str> = grown[log.len()..].lines().collect();
    assert_eq!(appended.len(), 2, "{grown}");
    assert!(appended.iter().all(|line| line.starts_with("{\"v\":2,")));
    let err = ticket::comments::set_status_with(&mut resolved, &id, "c-000008", false)
        .expect_err("unknown legacy id");
    assert_eq!(err.kind, ticket::error::ErrorKind::NotFound);
    sb.assert_fts_consistent();
}

/// TCK-y72z: a legacy answered row's synthesized answer event dates the
/// decision, so `decided` survives the v13 backfill.
#[test]
fn a_backfilled_answer_still_dates_the_decision() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Legacy answered");
    resolved
        .store
        .conn()
        .execute(
            "INSERT INTO questions (id, ticket, date, status, question, answer_date, answer_text) \
             VALUES ('q-000004', ?1, '2026-08-22T09:00:00Z', 'answered', 'Legacy?', \
             '2026-08-23T10:00:00Z', 'yes')",
            rusqlite::params![id],
        )
        .unwrap();
    resolved.store.rebuild_fts().unwrap();
    drop(resolved);
    rebuild_at_version(sb.root(), 12);
    let resolved = sb.resolved(); // migrates and backfills
    let questions = resolved
        .store
        .list_questions(&id, &QuestionFilter::default())
        .unwrap();
    assert_eq!(questions.len(), 1);
    assert_eq!(questions[0].question.status, "answered");
    assert_eq!(
        questions[0].question.decided_at.as_deref(),
        Some("2026-08-23T10:00:00Z")
    );
}

#[test]
fn a_fresh_clone_restores_aliases_from_the_log() {
    let (sb, id) = upgraded_project();
    let resolved = sb.resolved();
    sync_with(&resolved, false, false, false).expect("catch-up");
    let rel_dir = log_dir(&resolved, &id);
    let qid = question_id(&resolved, &id);
    // A second project adopting the same directory (a fresh clone).
    let osb = Sandbox::new();
    let other = osb.root();
    let dir_name = rel_dir.rsplit('/').next().unwrap();
    copy_tree(
        &sb.root().join(&rel_dir),
        &other.join("docs/tasks").join(dir_name),
    );
    let mut fresh = osb.resolved();
    let out = sync_with(&fresh, false, false, false).expect("adopt");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(state(&fresh, &id), state(&resolved, &id));
    let out = ticket::questions::answer_with(&mut fresh, &id, "q-000003", "yes").expect("alias");
    assert_eq!(out.data["id"], qid);
    sb.assert_fts_consistent();
    osb.assert_fts_consistent();
}

// --- TCK-97av: the v2 format ---------------------------------------------------------

/// Lines an earlier release wrote (v1): a backfilled question's add, answer
/// and resolve, and a plain add with an actor.
const V1_LOG: [&str; 4] = [
    r#"{"v":1,"eid":"e8b3f3f8c88b47c9","at":"2026-08-29T09:18:51Z","n":0,"op":"question.add","id":"q-0k21ykk","by":null,"text":"probe","suggestions":["a"],"was":"q-000008"}"#,
    r#"{"v":1,"eid":"14371c8c20bae975","at":"2026-08-29T09:19:08Z","n":0,"op":"question.answer","id":"q-0k21ykk","by":null,"text":"Format probe while learning the suggestions shape — not a real question; resolving."}"#,
    r#"{"v":1,"eid":"69b33b6cf01911ff","at":"2026-08-29T09:19:08Z","n":1,"op":"question.resolve","id":"q-0k21ykk","by":null,"basis":"14371c8c20bae975"}"#,
    r#"{"v":1,"eid":"889000c300be45d1","at":"2026-11-14T18:15:56Z","n":2,"op":"question.add","id":"q-rq5s5ca","by":"Boyd","text":"May an edit change the suggestions, or only the question text?","suggestions":["Text and suggestions (suggestions replaced wholesale, like add)","Text only; suggestions stay as asked"]}"#,
];

#[test]
fn v1_lines_stay_byte_identical_through_a_clean_rewrite_and_a_v2_append() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Old log");
    let rel_dir = log_dir(&resolved, &id);
    let path = log_path(sb.root(), &rel_dir);
    // A union merge made without the attribute: markers, a blank line and
    // a duplicate around the v1 lines.
    let marked = format!(
        "<<<<<<< HEAD\n{}\n{}\n=======\n\n{}\n{}\n{}\n>>>>>>> theirs\n",
        V1_LOG[0], V1_LOG[1], V1_LOG[2], V1_LOG[3], V1_LOG[0]
    );
    std::fs::write(&path, &marked).unwrap();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let clean: String = V1_LOG.iter().map(|line| format!("{line}\n")).collect();
    assert_eq!(
        read_log(sb.root(), &rel_dir),
        clean,
        "rewritten clean, bytes kept"
    );
    let questions = resolved
        .store
        .list_questions(&id, &QuestionFilter::default())
        .unwrap();
    assert_eq!(questions.len(), 2);
    assert_eq!(questions[0].question.status, "resolved");
    assert_eq!(questions[1].question.asked_by.as_deref(), Some("Boyd"));
    // TCK-y72z: a v1 answer line dates the decision; an open one has none.
    assert_eq!(
        questions[0].question.decided_at.as_deref(),
        Some("2026-08-29T09:19:08Z")
    );
    assert_eq!(questions[1].question.decided_at, None);
    // The cached lines re-render the same bytes too.
    let cached: String = resolved
        .store
        .discussion_events(&id)
        .unwrap()
        .iter()
        .map(ticket::discussion::Event::line)
        .collect();
    assert_eq!(cached, clean);

    // This build appends v2 — a comment and a plain question alike.
    desc_set(&mut resolved, &id, "alpha\n").expect("desc");
    comment(&mut resolved, &id, "L1-C1", "L1-C5", "new note");
    ticket::questions::add_with(
        &mut resolved,
        &id,
        "{\"question\":\"New?\"}\n",
        ticket::questions::LocalFiles::Disabled,
    )
    .expect("add");
    let log = read_log(sb.root(), &rel_dir);
    assert!(log.starts_with(&clean), "{log}");
    let appended: Vec<&str> = log[clean.len()..].lines().collect();
    assert_eq!(appended.len(), 2, "{log}");
    assert!(appended[0].starts_with("{\"v\":2,") && appended[0].contains("\"op\":\"comment.add\""));
    assert!(
        appended[1].starts_with("{\"v\":2,") && appended[1].contains("\"op\":\"question.add\"")
    );
    // Every line still parses and verifies; the next sync is a no-op.
    ticket::discussion::parse_log(log.as_bytes()).expect("valid log");
    let again = sync_with(&resolved, false, false, false).expect("resync");
    assert_eq!(again.data["counts"]["conflicts"], 0, "{}", again.markdown);
    assert_eq!(read_log(sb.root(), &rel_dir), log);
    sb.assert_fts_consistent();
}

/// The JSON views of a clone's questions (the rich keys included).
fn question_views(resolved: &mut ResolvedProject, id: &str) -> Vec<serde_json::Value> {
    let out = ticket::questions::list_with(resolved, id, Some("open")).unwrap();
    out.data["rows"].as_array().unwrap().clone()
}

#[test]
fn a_rich_question_travels_to_the_other_clone() {
    let mut c = shared_clones("alpha\n", true);
    ticket::questions::add_with(
        &mut c.a,
        &c.id,
        concat!(
            r#"{"question":"Rich?","context":"Because.\n\n| a | b |","suggestions":"#,
            r#"[{"text":"one","detail":"Detail *one*.","recommended":true},{"text":"two"}],"#,
            r#""default":2,"blocking":true,"multiple":true}"#,
            "\n"
        ),
        ticket::questions::LocalFiles::Disabled,
    )
    .expect("rich add");
    commit_all(&c.a_path, "a: rich question");
    assert!(!pull(&c.b_path), "union merge, no git conflict");
    let out = sync_with(&c.b, false, false, false).expect("b imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let on_b = question_views(&mut c.b, &c.id);
    assert_eq!(on_b, question_views(&mut c.a, &c.id), "the same view");
    let rich = on_b
        .iter()
        .find(|row| row["question"] == "Rich?")
        .expect("replayed");
    assert_eq!(rich["context"], "Because.\n\n| a | b |");
    assert_eq!(rich["blocking"], true);
    assert_eq!(rich["multiple"], true);
    assert_eq!(rich["default"], 2);
    assert_eq!(rich["suggestions"][0]["detail"], "Detail *one*.");
    assert_eq!(rich["suggestions"][0]["recommended"], true);
    let view = std::fs::read_to_string(c.b_path.join(&c.rel_dir).join("questions.md")).unwrap();
    assert!(
        view.contains(" · open · blocking · multiple choice"),
        "{view}"
    );
    assert_eq!(git(&c.b_path, &["status", "--porcelain"]), "");
    let out = sync_with(&c.b, false, false, false).expect("resync");
    assert_eq!(out.data["imports"].as_array().unwrap().len(), 0);
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&c.b.store);
}

// --- question edit (TCK-sydn) ------------------------------------------------------

/// A whole-question edit body (JSONL, the add format).
fn edit_body(question: &str, options: &[&str]) -> String {
    let options: Vec<String> = options
        .iter()
        .map(|text| format!("{{\"text\":\"{text}\"}}"))
        .collect();
    format!(
        "{{\"question\":\"{question}\",\"context\":\"Why.\",\"suggestions\":[{}]}}\n",
        options.join(",")
    )
}

#[test]
fn an_edit_travels_and_clears_a_concurrent_approval_on_both_clones() {
    let mut c = shared_clones("alpha\n", true);
    let qid = question_id(&c.a, &c.id);
    // B approves; A, not having seen it, rewords the options a moment
    // later — the edit sorts after the approval on both clones.
    ticket::questions::approve_with(&mut c.b, &c.id, &qid, 1).expect("approve");
    commit_all(&c.b_path, "b: approve");
    next_second();
    ticket::questions::edit_with(
        &mut c.a,
        &c.id,
        &qid,
        &edit_body("Which way, given the hill?", &["left, uphill", "right"]),
        ticket::questions::LocalFiles::Disabled,
    )
    .expect("edit");
    commit_all(&c.a_path, "a: edit");

    // B imports A's edit, then A imports B's approval: one result.
    assert!(!pull(&c.b_path), "union merge, no git conflict");
    let out = sync_with(&c.b, false, false, false).expect("b imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    commit_all(&c.b_path, "b: merge");
    assert!(!pull(&c.a_path));
    sync_with(&c.a, false, false, false).expect("a imports");
    assert_eq!(state(&c.a, &c.id), state(&c.b, &c.id));
    let on_b = question_views(&mut c.b, &c.id);
    assert_eq!(on_b, question_views(&mut c.a, &c.id), "the same view");
    let row = on_b.iter().find(|row| row["id"] == qid.as_str()).unwrap();
    assert_eq!(row["question"], "Which way, given the hill?");
    assert_eq!(row["status"], "open", "the approval met changed options");
    assert_eq!(row["suggestions"][0]["approved"], false);
    assert!(row["edited"].is_string());
    let view = std::fs::read_to_string(c.b_path.join(&c.rel_dir).join("questions.md")).unwrap();
    assert!(
        view.contains(&format!("## {qid} · open · edited ")),
        "{view}"
    );
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&c.b.store);
}

#[test]
fn an_edit_that_meets_a_resolve_is_a_sync_note() {
    let mut c = shared_clones("alpha\n", true);
    let qid = question_id(&c.a, &c.id);
    ticket::questions::answer_with(&mut c.a, &c.id, &qid, "left").expect("answer");
    commit_all(&c.a_path, "a: answer");
    assert!(!pull(&c.b_path));
    sync_with(&c.b, false, false, false).expect("b imports");
    // B resolves; A, not having seen it, rewords the question later.
    next_second();
    ticket::questions::resolve_with(&mut c.b, &c.id, &qid).expect("resolve");
    commit_all(&c.b_path, "b: resolve");
    next_second();
    ticket::questions::edit_with(
        &mut c.a,
        &c.id,
        &qid,
        &edit_body("Which way, really?", &["left", "right"]),
        ticket::questions::LocalFiles::Disabled,
    )
    .expect("edit");
    commit_all(&c.a_path, "a: edit");

    assert!(!pull(&c.b_path));
    let out = sync_with(&c.b, false, false, false).expect("b imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let notes = out.data["notes"].as_array().expect("notes").clone();
    let want = format!(
        "{} {qid}: an edit from another clone was ignored — the question was already resolved",
        c.id
    );
    assert!(
        notes.iter().any(|n| n.as_str() == Some(want.as_str())),
        "{notes:?}"
    );
    let view =
        &c.b.store
            .list_questions(&c.id, &QuestionFilter::default())
            .unwrap()[0];
    assert_eq!(view.question.status, "resolved");
    assert_eq!(view.question.question, "Which way?", "the edit is a no-op");
    assert_eq!(view.question.edited_at, None);
    commit_all(&c.b_path, "b: merge");
    assert!(!pull(&c.a_path));
    let out = sync_with(&c.a, false, false, false).expect("a imports");
    assert!(
        out.data["notes"]
            .as_array()
            .is_some_and(|notes| notes.iter().any(|n| n.as_str() == Some(want.as_str()))),
        "{}",
        out.markdown
    );
    assert_eq!(state(&c.a, &c.id), state(&c.b, &c.id));
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&c.b.store);
}

// --- clarify and decision changes (TCK-6cbv) ----------------------------------------

#[test]
fn a_clarify_travels_and_the_other_clones_edit_clears_it() {
    let mut c = shared_clones("alpha\n", true);
    let qid = question_id(&c.a, &c.id);
    // B (the human) asks for more context.
    ticket::questions::clarify_with(&mut c.b, &c.id, &qid, Some("Which hill?")).expect("clarify");
    commit_all(&c.b_path, "b: clarify");
    assert!(!pull(&c.a_path), "union merge, no git conflict");
    let out = sync_with(&c.a, false, false, false).expect("a imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let on_a = question_views(&mut c.a, &c.id);
    let row = on_a.iter().find(|row| row["id"] == qid.as_str()).unwrap();
    assert_eq!(row["clarify"]["note"], "Which hill?");
    assert_eq!(row["status"], "open");
    // A (the agent) answers by editing; B imports: the flag is gone on
    // both, the log keeps the request.
    next_second();
    ticket::questions::edit_with(
        &mut c.a,
        &c.id,
        &qid,
        &edit_body("Which way, given the north hill?", &["left", "right"]),
        ticket::questions::LocalFiles::Disabled,
    )
    .expect("edit");
    commit_all(&c.a_path, "a: edit");
    assert!(!pull(&c.b_path));
    sync_with(&c.b, false, false, false).expect("b imports");
    let on_b = question_views(&mut c.b, &c.id);
    assert_eq!(on_b, question_views(&mut c.a, &c.id), "the same view");
    let row = on_b.iter().find(|row| row["id"] == qid.as_str()).unwrap();
    assert_eq!(row["clarify"], serde_json::Value::Null);
    assert_eq!(row["question"], "Which way, given the north hill?");
    assert!(read_log(&c.b_path, &c.rel_dir).contains("\"op\":\"question.clarify\""));
}

#[test]
fn a_resolve_that_missed_an_unapprove_is_a_sync_note() {
    let mut c = shared_clones("alpha\n", true);
    let qid = question_id(&c.a, &c.id);
    // Both clones see an answer and an approval.
    ticket::questions::answer_with(&mut c.a, &c.id, &qid, "left, mostly").expect("answer");
    ticket::questions::approve_with(&mut c.a, &c.id, &qid, 1).expect("approve");
    commit_all(&c.a_path, "a: decide");
    assert!(!pull(&c.b_path));
    sync_with(&c.b, false, false, false).expect("b imports");
    // B withdraws the approval; A, not having seen it, resolves later.
    next_second();
    ticket::questions::unapprove_with(&mut c.b, &c.id, &qid, None).expect("unapprove");
    commit_all(&c.b_path, "b: unapprove");
    next_second();
    ticket::questions::resolve_with(&mut c.a, &c.id, &qid).expect("resolve");
    commit_all(&c.a_path, "a: resolve");

    assert!(!pull(&c.a_path));
    let out = sync_with(&c.a, false, false, false).expect("a imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let notes = out.data["notes"].as_array().expect("notes").clone();
    assert!(
        notes.iter().any(|n| {
            let n = n.as_str().unwrap();
            n.contains(&qid) && n.contains("resolve")
        }),
        "{notes:?}"
    );
    let view =
        &c.a.store
            .list_questions(&c.id, &QuestionFilter::default())
            .unwrap()[0];
    assert_eq!(
        view.question.status, "answered",
        "the stale resolve is ignored"
    );
    assert!(view.suggestions.iter().all(|s| !s.approved));
    commit_all(&c.a_path, "a: merge");
    assert!(!pull(&c.b_path));
    sync_with(&c.b, false, false, false).expect("b imports");
    assert_eq!(state(&c.a, &c.id), state(&c.b, &c.id));
}

// --- comments on the report (TCK-5mw7) ------------------------------------------------

fn report_set(resolved: &mut ResolvedProject, id: &str, text: &str) {
    ticket::task::content_with(
        resolved,
        id,
        ticket::store::ContentTarget::Report,
        ticket::task::ContentOp::Set,
        text.as_bytes(),
        true,
    )
    .expect("report set");
}

fn comments_of(resolved: &ResolvedProject, id: &str) -> Vec<ticket::model::Comment> {
    resolved
        .store
        .list_comments(id, &CommentFilter::default())
        .unwrap()
}

fn synced(resolved: &ResolvedProject) {
    let out = sync_with(resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
}

#[test]
fn a_report_comment_travels_and_follows_the_report_of_the_other_clone() {
    let mut c = shared_clones("alpha\n", true);
    comment(&mut c.a, &c.id, "L1-C1", "L1-C6", "on the description");
    report_set(&mut c.a, &c.id, "## Result\nalpha\n");
    let out = ticket::comments::add_with(
        &mut c.a,
        &c.id,
        "report",
        "L2-C1",
        "L2-C6",
        None,
        "on the report",
    )
    .expect("comment add");
    let cid = out.data["id"].as_str().unwrap().to_string();

    // Only its own line is v3.
    let log = read_log(&c.a_path, &c.rel_dir);
    let versions: Vec<(u64, &str)> = ticket::discussion::parse_log(log.as_bytes())
        .unwrap()
        .events
        .iter()
        .map(|event| (event.v, if event.id == cid { "report" } else { "other" }))
        .collect();
    assert_eq!(versions, [(2, "other"), (2, "other"), (3, "report")]);

    // Pulled together with the report it is on: verbatim.
    commit_all(&c.a_path, "a: report + comment");
    assert!(!pull(&c.b_path));
    synced(&c.b);
    assert_eq!(state(&c.a, &c.id), state(&c.b, &c.id));
    let rows = comments_of(&c.b, &c.id);
    let ticket = c.b.store.get_ticket(&c.id).unwrap().unwrap();
    assert_eq!(rows[1].id, cid);
    assert_eq!(rows[1].target, "report");
    assert_eq!(rows[1].from_lc, "L2-C1");
    assert_eq!(rows[1].target_revision, ticket.report_hash);
    assert!(!rows[1].drifted);

    // An edit of the report alone travels as report.md and re-anchors it.
    report_set(&mut c.b, &c.id, "## Result\nFirst.\nalpha\n");
    commit_all(&c.b_path, "b: report");
    assert!(!pull(&c.a_path));
    synced(&c.a);
    let rows = comments_of(&c.a, &c.id);
    assert_eq!(rows[0].from_lc, "L1-C1", "the description's stays");
    assert_eq!(rows[1].from_lc, "L3-C1");
    assert!(!rows[1].drifted);

    // Closed there, closed here.
    ticket::comments::set_status_with(&mut c.b, &c.id, &cid, false).expect("close");
    commit_all(&c.b_path, "b: close");
    assert!(!pull(&c.a_path));
    synced(&c.a);
    assert_eq!(comments_of(&c.a, &c.id)[1].status, "closed");
    assert_eq!(state(&c.a, &c.id), state(&c.b, &c.id));
    common::assert_fts_consistent(&c.a.store);
    common::assert_fts_consistent(&c.b.store);
}

#[test]
fn a_comment_on_an_older_report_re_anchors_with_its_hints() {
    let mut c = shared_clones("alpha\n", true);
    report_set(&mut c.a, &c.id, "alpha\nbeta\n");
    commit_all(&c.a_path, "a: report");
    assert!(!pull(&c.b_path));
    synced(&c.b);
    ticket::comments::add_with(&mut c.a, &c.id, "report", "L2-C1", "L2-C5", None, "beta?")
        .expect("comment add");
    commit_all(&c.a_path, "a: comment");
    report_set(&mut c.b, &c.id, "intro\n\nalpha\nbeta\n");
    commit_all(&c.b_path, "b: report");
    assert!(!pull(&c.b_path), "different files: no conflict");
    synced(&c.b);
    let rows = comments_of(&c.b, &c.id);
    assert_eq!(
        (rows[0].target.as_str(), rows[0].from_lc.as_str()),
        ("report", "L4-C1")
    );
    assert!(!rows[0].drifted);
}

/// The line a v2 build would have had to write is malformed, so the log is a
/// conflict and nothing of it is imported.
#[test]
fn a_v2_line_on_the_report_is_a_conflict() {
    let c = shared_clones("alpha\n", true);
    let path = log_path(&c.a_path, &c.rel_dir);
    let good = std::fs::read_to_string(&path).unwrap();
    let line = ticket::discussion::Event::with_version(
        2,
        "2031-01-01T00:00:00Z",
        0,
        "c-7k2m9xq",
        None,
        ticket::discussion::Op::CommentAdd {
            target: "report".into(),
            rev: ticket::hashes::doc_hash(""),
            from: "L1-C1".into(),
            to: "L1-C1".into(),
            src: String::new(),
            text: "x".into(),
            was: None,
        },
    )
    .line();
    std::fs::write(&path, format!("{good}{line}")).unwrap();
    let out = sync_with(&c.a, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    let reason = out.data["conflicts"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("needs event format v3"), "{reason}");
    assert!(comments_of(&c.a, &c.id).is_empty());
}
