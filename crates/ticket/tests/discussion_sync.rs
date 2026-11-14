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

use std::path::{Path, PathBuf};
use std::time::Duration;

use tempfile::{tempdir, TempDir};

use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::{CommentFilter, QuestionFilter};
use ticket::sync::{audit_with, sync_full, sync_with};
use ticket::task::new_with;

// --- harness -----------------------------------------------------------------------

struct Sandbox {
    _home: TempDir,
    _registry_dir: TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
}

fn sandbox_at(project_path: &Path) -> Sandbox {
    let home = tempdir().expect("home tempdir");
    let registry_dir = tempdir().expect("registry tempdir");
    let registry_path = registry_dir.path().join("projects.toml");
    let mut registry = Registry::at(&registry_path).expect("registry create");
    init_with(
        "TCK",
        Some(project_path.to_str().expect("utf8 path")),
        None,
        false,
        home.path(),
        &std::env::temp_dir(),
        &mut registry,
    )
    .expect("init");
    Sandbox {
        _home: home,
        _registry_dir: registry_dir,
        registry_path,
        project_path: project_path.to_path_buf(),
    }
}

impl Sandbox {
    fn resolved(&self) -> ResolvedProject {
        let registry = Registry::at(&self.registry_path).expect("registry load");
        resolve_with(None, &self.project_path, &registry).expect("resolve")
    }
}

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

fn new_ticket(resolved: &mut ResolvedProject, title: &str) -> String {
    let out = new_with(resolved, title, TicketStatus::Todo, None, None).expect("task new");
    out.data["id"].as_str().expect("id").to_string()
}

fn git_raw(dir: &Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .expect("git")
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_raw(dir, args);
    assert!(
        out.status.success(),
        "git {args:?}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn commit_all(dir: &Path, message: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// Merge the other clone's `main`; returns whether git reported a conflict.
fn pull(dir: &Path) -> bool {
    git(dir, &["fetch", "-q", "origin"]);
    !git_raw(dir, &["merge", "-q", "--no-edit", "origin/main"])
        .status
        .success()
}

struct Clones {
    _world: TempDir,
    a_path: PathBuf,
    b_path: PathBuf,
    _a_sb: Sandbox,
    _b_sb: Sandbox,
    a: ResolvedProject,
    b: ResolvedProject,
    id: String,
    rel_dir: String,
}

/// Two clones of one project with one ticket (`desc` as its description
/// and one open question with two suggestions, both created on A before
/// the clone): B adopts the directory — its discussion arrives through
/// the log. Each clone has the other as `origin`.
fn clones(desc: &str, attributes: bool) -> Clones {
    let world = tempdir().unwrap();
    let a_path = world.path().join("a");
    let b_path = world.path().join("b");
    std::fs::create_dir_all(&a_path).unwrap();
    git(&a_path, &["init", "-q", "-b", "main"]);
    std::fs::write(a_path.join(".gitignore"), "/.ticket/\n").unwrap();
    let a_sb = sandbox_at(&a_path);
    let attrs = std::fs::read_to_string(a_path.join(".gitattributes")).expect("init wrote it");
    assert!(
        attrs.contains("docs/tasks/**/discussion.jsonl merge=union"),
        "{attrs}"
    );
    if !attributes {
        std::fs::remove_file(a_path.join(".gitattributes")).unwrap();
    }
    let mut a = a_sb.resolved();
    let id = new_ticket(&mut a, "Shared");
    desc_set(&mut a, &id, desc).expect("desc");
    ticket::questions::add_with(
        &mut a,
        &id,
        "{\"question\":\"Which way?\",\"suggestions\":[{\"text\":\"left\"},{\"text\":\"right\"}]}\n",
    )
    .expect("question");
    // TCK-0132: the first sync writes the theme registry mirror (`_themes/`).
    ticket::sync::sync_with(&a, false, false, false).expect("seed sync");
    commit_all(&a_path, "seed");
    git(
        world.path(),
        &[
            "clone",
            "-q",
            a_path.to_str().unwrap(),
            b_path.to_str().unwrap(),
        ],
    );
    git(&b_path, &["checkout", "-q", "-B", "main"]);
    let b_sb = sandbox_at(&b_path);
    if !attributes {
        std::fs::remove_file(b_path.join(".gitattributes")).unwrap();
    }
    let b = b_sb.resolved();
    let out = sync_with(&b, false, false, false).expect("adopt");
    assert_eq!(
        out.data["adoptions"].as_array().unwrap().len(),
        1,
        "{}",
        out.markdown
    );
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(
        git(&b_path, &["status", "--porcelain"]),
        "",
        "adoption replays the log and is byte-stable"
    );
    git(
        &a_path,
        &["remote", "add", "origin", b_path.to_str().unwrap()],
    );
    let rel_dir = log_dir(&a, &id);
    Clones {
        _world: world,
        a_path,
        b_path,
        _a_sb: a_sb,
        _b_sb: b_sb,
        a,
        b,
        id,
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
fn next_second() {
    std::thread::sleep(Duration::from_millis(2100));
}

// --- two clones, real git ------------------------------------------------------------

#[test]
fn comment_and_answer_from_two_clones_merge_and_converge() {
    let mut c = clones("alpha\nbeta\ngamma\n", true);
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
}

#[test]
fn a_comment_pulled_with_its_document_edit_lands_verbatim() {
    let mut c = clones("alpha\nbeta\n", true);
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
}

#[test]
fn a_comment_on_an_older_description_re_anchors_with_its_hints() {
    let mut c = clones("alpha\nbeta\ngamma\n", true);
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
}

#[test]
fn a_resolve_that_missed_an_answer_is_a_sync_note() {
    let mut c = clones("alpha\n", true);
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
        let mut c = clones("alpha\n", attributes);
        let qid = question_id(&c.a, &c.id);
        let view_path = |root: &Path| root.join(&c.rel_dir).join("questions.md");
        // A fresh clone's view is generated locally, never committed.
        assert!(view_path(&c.b_path).is_file(), "adoption rendered B's view");
        assert_eq!(
            git(&c.b_path, &["ls-files", "--", "docs/tasks/**/questions.md"]),
            "",
            "the view is never committed"
        );
        ticket::questions::add_with(&mut c.a, &c.id, "{\"question\":\"From A?\"}\n")
            .expect("a asks");
        ticket::questions::answer_with(&mut c.a, &c.id, &qid, "left").expect("a answers");
        commit_all(&c.a_path, "a: questions");
        ticket::questions::add_with(&mut c.b, &c.id, "{\"question\":\"From B?\"}\n")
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
    }
}

/// TCK-h33c: an absent view is normal — recorded row or not, it is never
/// `missing` or a deleted-file conflict; the audit does not list it, and
/// the mutating sync writes it back quietly (no report line).
#[test]
fn an_absent_view_is_regenerated_quietly_never_missing() {
    let c = clones("alpha\n", true);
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
    let out = ticket::questions::add_with(&mut b, &c.id, "{\"question\":\"Again?\"}\n")
        .expect("question");
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(std::fs::read_to_string(&path).unwrap().contains("Again?"));
}

/// TCK-h33c: git moves only tracked files, so a rename pulled from the
/// other clone leaves this clone's git-ignored view behind in the old
/// directory. That husk is never a second directory for the id; the next
/// sync sweeps it (archiving bytes ticket never generated) and renders the
/// view in the new directory.
#[test]
fn a_pulled_rename_leaves_no_view_husk_behind() {
    let mut c = clones("alpha\n", true);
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
}

#[test]
fn conflict_markers_without_the_attribute_fold_both_sides() {
    let mut c = clones("alpha\nbeta\n", false);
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
}

#[test]
fn duplicate_and_shuffled_lines_are_clean_and_never_rewritten() {
    let mut c = clones("alpha\n", true);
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
}

#[test]
fn a_deleted_log_is_regenerated_quietly() {
    let c = clones("alpha\n", true);
    let path = log_path(&c.b_path, &c.rel_dir);
    let original = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let audit = audit_with(&c.b, false).expect("audit");
    assert_eq!(audit.data["counts"]["conflicts"], 0, "{}", audit.markdown);
    assert_eq!(audit.data["outdated"], 1, "{}", audit.markdown);
    let out = sync_with(&c.b, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
}

#[test]
fn a_malformed_line_is_a_conflict_until_keep_db_or_a_fixed_keep_file() {
    let mut c = clones("alpha\n", true);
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
}

#[test]
fn a_cross_clone_id_collision_is_a_conflict() {
    let mut c = clones("alpha\n", true);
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
}

// --- legacy ids and the upgrade ----------------------------------------------------

/// A pre-v13 project: the ticket's comment and question rows carry legacy
/// ids and no log exists; the v13 migration backfills on the next open.
fn upgraded_project() -> (TempDir, Sandbox, String) {
    let world = tempdir().unwrap();
    let path = world.path().join("p");
    std::fs::create_dir_all(&path).unwrap();
    let sb = sandbox_at(&path);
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
    // The pre-upgrade binary's questions.md (legacy ids), recorded clean.
    ticket::mirror::regenerate_ticket(&resolved, &id).unwrap();
    drop(resolved);
    let raw = rusqlite::Connection::open(path.join(".ticket/ticket.db")).unwrap();
    raw.execute_batch(
        "DROP TABLE discussion_events; DROP TABLE discussion_aliases; \
         ALTER TABLE comments DROP COLUMN created_at; \
         ALTER TABLE comments DROP COLUMN created_n; \
         ALTER TABLE questions DROP COLUMN created_n; ALTER TABLE tickets DROP COLUMN assignee; \
             ALTER TABLE comments DROP COLUMN actor; \
             ALTER TABLE questions DROP COLUMN asked_by; \
             ALTER TABLE questions DROP COLUMN answered_by; \
             ALTER TABLE questions DROP COLUMN resolved_by; \
             ALTER TABLE questions DROP COLUMN revised_by; \
             PRAGMA user_version = 12;",
    )
    .unwrap();
    drop(raw);
    (world, sb, id)
}

#[test]
fn the_v13_migration_backfills_and_the_catch_up_writes_the_log_once() {
    let (_world, sb, id) = upgraded_project();
    let mut resolved = sb.resolved(); // migrates
    assert_eq!(resolved.store.schema_version().unwrap(), 18);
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
    let log = read_log(&sb.project_path, &rel_dir);
    assert!(
        log.contains("\"was\":\"c-000007\"") && log.contains("\"was\":\"q-000003\""),
        "{log}"
    );
    let questions_md =
        std::fs::read_to_string(sb.project_path.join(&rel_dir).join("questions.md")).unwrap();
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
    let err = ticket::comments::set_status_with(&mut resolved, &id, "c-000008", false)
        .expect_err("unknown legacy id");
    assert_eq!(err.kind, ticket::error::ErrorKind::NotFound);
}

#[test]
fn a_fresh_clone_restores_aliases_from_the_log() {
    let (_world, sb, id) = upgraded_project();
    let resolved = sb.resolved();
    sync_with(&resolved, false, false, false).expect("catch-up");
    let rel_dir = log_dir(&resolved, &id);
    let qid = question_id(&resolved, &id);
    // A second project adopting the same directory (a fresh clone).
    let world = tempdir().unwrap();
    let other = world.path().join("q");
    std::fs::create_dir_all(other.join("docs/tasks")).unwrap();
    let osb = sandbox_at(&other);
    let dir_name = rel_dir.rsplit('/').next().unwrap();
    copy_dir(
        &sb.project_path.join(&rel_dir),
        &other.join("docs/tasks").join(dir_name),
    );
    let mut fresh = osb.resolved();
    let out = sync_with(&fresh, false, false, false).expect("adopt");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(state(&fresh, &id), state(&resolved, &id));
    let out = ticket::questions::answer_with(&mut fresh, &id, "q-000003", "yes").expect("alias");
    assert_eq!(out.data["id"], qid);
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}
