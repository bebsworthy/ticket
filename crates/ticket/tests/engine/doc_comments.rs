//! TCK-2gjd: the comments on project documents: the file of the log, the
//! cores, where a comment is on a read, `ticket changes` and `ticket sync`
//! (`src/doc_comments.rs`; the fold is tested in `src/doc_comment_log.rs`).

use crate::common;
use common::golden::check_or_bless;
use common::{commit_all, git, git_raw, pull, require_git, Sandbox, TwoClones};

use std::path::{Path, PathBuf};

use serde_json::Value;

use ticket::changes::changes_with;
use ticket::comments::Anchor;
use ticket::doc_comment_log::{DocComment, Event, Op};
use ticket::doc_comments::{
    add_with, close_with, edit_with, list_at, list_with, remove_with, reopen_with, Located, Place,
    Places, Status,
};
use ticket::error::{ErrorKind, TicketError};
use ticket::project::resolution::ResolvedProject;
use ticket::sync::{audit_with, sync_full, sync_with};

const LOG: &str = "docs/tasks/_docs/comments.jsonl";

const SPEC: &str = "# Spec\n\nThe first rule.\nThe second rule.\n";

fn put(root: &Path, path: &str, text: impl AsRef<[u8]>) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("parent")).expect("folders");
    std::fs::write(file, text).expect("write");
}

/// A git project with two documents.
fn project() -> Sandbox {
    let sandbox = Sandbox::builder().git().build();
    put(sandbox.root(), ".gitignore", "/.ticket/\n/secret/\n");
    put(sandbox.root(), "docs/SPEC.md", SPEC);
    put(sandbox.root(), "README.md", "# Read me\n");
    commit_all(sandbox.root(), "seed");
    sandbox
}

/// A comment on `from`..`to` of `path`.
fn try_add(
    resolved: &ResolvedProject,
    path: &str,
    from: &str,
    to: &str,
    text: &str,
) -> Result<DocComment, TicketError> {
    let document = Places::of(resolved)?.document(path)?;
    add_with(resolved, &document, from, to, text)
}

/// A comment on "The first rule." of the spec.
fn add(resolved: &ResolvedProject, text: &str) -> DocComment {
    try_add(resolved, "docs/SPEC.md", "L3-C1", "L3-C16", text).expect("add")
}

fn list(resolved: &ResolvedProject) -> Vec<Located> {
    list_at(&Places::of(resolved).unwrap(), None, Status::All, true).expect("list")
}

fn only(resolved: &ResolvedProject) -> Located {
    let mut rows = list(resolved);
    assert_eq!(rows.len(), 1, "{rows:?}");
    rows.remove(0)
}

fn log(root: &Path) -> Option<String> {
    std::fs::read_to_string(root.join(LOG)).ok()
}

fn at(line: usize, char: usize) -> Anchor {
    Anchor { line, char }
}

/// A log line of a comment on `path`, as another clone would write it.
fn line_on(id: &str, path: &str) -> String {
    let op = Op::Add {
        path: path.to_string(),
        from: at(1, 1),
        to: at(1, 5),
        src: "data".to_string(),
        text: "Why?".to_string(),
    };
    Event::new("2026-11-25T10:00:00Z", 0, id, None, op).line()
}

/// Every file of the project (not git's) and its bytes.
fn everything(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
    for entry in std::fs::read_dir(dir).expect("read dir") {
        let path = entry.expect("entry").path();
        if path.ends_with(".git") {
            continue;
        }
        if path.is_dir() {
            everything(&path, out);
        } else {
            out.push((path.clone(), std::fs::read(&path).expect("read")));
        }
    }
}

fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    everything(root, &mut out);
    out.retain(|(path, _)| {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        !name.starts_with("ticket.db") && name != "mirror.lock"
    });
    out.sort();
    out
}

// --- the log ------------------------------------------------------------------------

#[test]
fn the_first_comment_makes_the_log() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let resolved = sandbox.resolved();
    assert!(list(&resolved).is_empty());
    assert!(!sandbox.root().join("docs/tasks/_docs").exists());
    let comment = add(&resolved, "Which one?\n\n");
    assert!(ticket::discussion::is_hash_id(&comment.id), "{comment:?}");
    assert_eq!(comment.src, "The first rule.");
    assert_eq!(comment.text, "Which one?");
    let text = log(sandbox.root()).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
    // The next one is appended: the line there stays as it is.
    add(&resolved, "And this?");
    let both = log(sandbox.root()).unwrap();
    assert!(both.starts_with(&text), "{both}");
    assert_eq!(both.lines().count(), 2);
    // Two comments on one place: oldest first.
    let rows = list(&resolved);
    assert_eq!(rows[0].comment, comment);
    assert_eq!(rows[1].comment.text, "And this?");
}

#[test]
fn nothing_takes_the_folder_for_a_ticket() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let resolved = sandbox.resolved();
    add(&resolved, "Why?");
    for out in [
        sync_with(&resolved, true, false, false).unwrap(),
        audit_with(&resolved, true).unwrap(),
    ] {
        assert_eq!(out.data["extra"], serde_json::json!([]), "{}", out.markdown);
        assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
        assert!(!out.needs_attention_code(), "{}", out.markdown);
    }
    assert_eq!(list(&resolved).len(), 1);
}

#[test]
fn a_comment_is_refused_and_nothing_is_written() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, "secret/plan.md", "# Secret\n");
    put(root, "empty.md", "\n\n");
    put(root, "latin.md", b"caf\xe9\n");
    put(root, "large.md", "x".repeat(1024 * 1024 + 1));
    put(root, "code.rs", "fn main() {}\n");
    let resolved = sandbox.resolved();
    let before = snapshot(root);
    for (path, from, to, text, kind) in [
        ("secret/plan.md", "L1-C1", "L1-C3", "x", ErrorKind::NotFound),
        ("nope.md", "L1-C1", "L1-C3", "x", ErrorKind::NotFound),
        ("../a.md", "L1-C1", "L1-C3", "x", ErrorKind::NotFound),
        ("empty.md", "L1-C1", "L1-C1", "x", ErrorKind::Invalid),
        ("latin.md", "L1-C1", "L1-C2", "x", ErrorKind::Invalid),
        ("large.md", "L1-C1", "L1-C2", "x", ErrorKind::Invalid),
        ("code.rs", "L1-C1", "L1-C2", "x", ErrorKind::Invalid),
        ("docs/SPEC.md", "L9-C1", "L9-C2", "x", ErrorKind::Invalid),
        ("docs/SPEC.md", "L3-C1", "L3-C99", "x", ErrorKind::Invalid),
        ("docs/SPEC.md", "L3-C5", "L3-C1", "x", ErrorKind::Invalid),
        ("docs/SPEC.md", "L3-C1", "L3-C1", "x", ErrorKind::Invalid),
        ("docs/SPEC.md", "L3-C1", "L3-C4", " \n", ErrorKind::Invalid),
    ] {
        let err = try_add(&resolved, path, from, to, text).unwrap_err();
        assert_eq!(err.kind, kind, "{path} {from} {to}: {}", err.message);
    }
    assert_eq!(snapshot(root), before);
}

#[test]
fn a_comment_closes_reopens_changes_and_goes() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let resolved = sandbox.resolved();
    let id = add(&resolved, "Why?").id;
    let closed = close_with(&resolved, &id.to_uppercase(), Some(" Said why. ")).unwrap();
    assert_eq!(closed.closed.unwrap().note.as_deref(), Some("Said why."));
    let refused = |result: Result<DocComment, TicketError>, kind: ErrorKind, says: &str| {
        let before = log(sandbox.root());
        let err = result.unwrap_err();
        assert_eq!(err.kind, kind, "{}", err.message);
        assert!(err.message.contains(says), "{}", err.message);
        assert_eq!(log(sandbox.root()), before);
    };
    let before = log(sandbox.root());
    refused(
        close_with(&resolved, &id, None),
        ErrorKind::Invalid,
        "already closed",
    );
    assert!(reopen_with(&resolved, &id).unwrap().closed.is_none());
    refused(
        reopen_with(&resolved, &id),
        ErrorKind::Invalid,
        "already open",
    );
    for note in ["", "  ", "two\nlines"] {
        refused(
            close_with(&resolved, &id, Some(note)),
            ErrorKind::Invalid,
            "note",
        );
    }
    let long = "x".repeat(501);
    refused(
        close_with(&resolved, &id, Some(&long)),
        ErrorKind::Invalid,
        "at most 500",
    );
    refused(edit_with(&resolved, &id, "\n"), ErrorKind::Invalid, "empty");
    assert_eq!(edit_with(&resolved, &id, "How?\n").unwrap().text, "How?");
    let after = log(sandbox.root()).unwrap();
    assert!(after.starts_with(&before.unwrap()), "appended only");
    assert!(remove_with(&resolved, &id).unwrap().deleted_at.is_some());
    for gone in [
        remove_with(&resolved, &id),
        close_with(&resolved, &id, None),
        edit_with(&resolved, &id, "x"),
        close_with(&resolved, "c-nope123", None),
    ] {
        refused(gone, ErrorKind::NotFound, "no comment");
    }
    // Only `removed` shows it.
    let places = Places::of(&resolved).unwrap();
    assert!(list_at(&places, None, Status::All, false)
        .unwrap()
        .is_empty());
    assert_eq!(only(&resolved).comment.text, "How?");
}

#[test]
fn the_actor_is_on_the_comment_and_on_the_close() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let mut resolved = sandbox.resolved();
    resolved.actor = ticket::actor::ActorSource::Fixed(Some("ada".to_string()));
    let id = add(&resolved, "Why?").id;
    resolved.actor = ticket::actor::ActorSource::Fixed(Some("bob".to_string()));
    close_with(&resolved, &id, None).unwrap();
    let row = only(&resolved).json();
    assert_eq!(row["actor"], "ada");
    assert_eq!(row["closed_by"], "bob");
    assert_eq!(row["status"], "closed");
    assert!(row.get("note").is_none(), "{row}");
}

// --- where a comment is ----------------------------------------------------------------

#[test]
fn a_comment_follows_its_text() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let resolved = sandbox.resolved();
    add(&resolved, "Why?");
    let place = |text: Option<&str>| {
        match text {
            Some(text) => put(root, "docs/SPEC.md", text),
            None => std::fs::remove_file(root.join("docs/SPEC.md")).unwrap(),
        }
        let before = snapshot(root);
        let row = only(&resolved);
        assert_eq!(snapshot(root), before, "a read writes nothing");
        assert_eq!(row.comment.src, "The first rule.");
        row
    };
    assert_eq!(place(Some(SPEC)).place, Place::At(at(3, 1), at(3, 16)));
    // Moved; the CRs and the BOM are not in what positions count.
    let moved = place(Some(
        "\u{feff}# Spec\r\n\r\nNew.\r\n\r\né The first rule.\r\n",
    ));
    assert_eq!(moved.place, Place::At(at(5, 3), at(5, 18)));
    // Of two, the one nearest where it was.
    let two = format!("The first rule.\n{}The first rule.\n", "\n".repeat(2));
    assert_eq!(place(Some(&two)).place, Place::At(at(4, 1), at(4, 16)));
    // Nearly the same text.
    let similar = place(Some("# Spec\n\nThe first rune.\n"));
    assert_eq!(similar.place, Place::At(at(3, 1), at(3, 16)));
    let drifted = place(Some("# Spec\n\nAll is new.\n"));
    assert_eq!(drifted.place, Place::Drifted);
    assert_eq!(drifted.span(), (at(3, 1), at(3, 16)), "where it was put");
    let row = drifted.json();
    assert_eq!(
        (&row["drifted"], &row["file_missing"], &row["from"]),
        (
            &Value::Bool(true),
            &Value::Bool(false),
            &Value::from("L3-C1")
        )
    );
    let missing = place(None);
    assert_eq!(missing.place, Place::FileMissing);
    assert_eq!(missing.json()["src_text"], "The first rule.");
    assert_eq!(missing.json()["file_missing"], true);
    // And back: nothing of it is stored.
    assert_eq!(place(Some(SPEC)).place, Place::At(at(3, 1), at(3, 16)));
}

/// The log is a file anyone can edit: a path in it must not open what
/// `docs::read` does not.
#[test]
fn a_path_in_the_log_opens_nothing_that_is_not_visible() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let resolved = sandbox.resolved();
    put(root, "secret/plan.md", "data\n");
    put(root, ".ticket/notes.md", "data\n");
    put(root, "docs/tasks/TCK-0001-X/notes.md", "data\n");
    put(root, "visible.md", "data\n");
    let paths = [
        "visible.md",
        "secret/plan.md",
        ".ticket/notes.md",
        ".git/config",
        "docs/tasks/TCK-0001-X/notes.md",
        "docs",
        "nope.md",
    ];
    let text: String = (2..)
        .zip(paths)
        .map(|(n, path)| line_on(&format!("c-aaaaaa{n}"), path))
        .collect();
    put(root, LOG, text);
    for row in list(&resolved) {
        let expected = match row.comment.path.as_str() {
            "visible.md" => Place::At(at(1, 1), at(1, 5)),
            _ => Place::FileMissing,
        };
        assert_eq!(row.place, expected, "{}", row.comment.path);
    }
    // A link to an ignored file is no way around it.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("secret/plan.md", root.join("link.md")).unwrap();
        put(root, LOG, line_on("c-aaaaaa2", "link.md"));
        assert_eq!(only(&resolved).place, Place::FileMissing);
    }
    // A path that leaves the project is no line of the log at all.
    put(root, LOG, line_on("c-aaaaaa2", "../outside.md"));
    let err = Places::of(&resolved).unwrap().comments().unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(err.message.contains("line 1"), "{}", err.message);
}

// --- the list -------------------------------------------------------------------------

#[test]
fn the_list_is_pinned() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, "docs/plan.md", "one\ntwo `three`\nfour\n");
    commit_all(root, "plan");
    let mut resolved = sandbox.resolved();
    resolved.actor = ticket::actor::ActorSource::Fixed(Some("ada".to_string()));
    let mut ids = Vec::new();
    ids.push(add(&resolved, "Which rule?\n\nSay it **here**.").id);
    let second = try_add(&resolved, "docs/SPEC.md", "L4-C1", "L4-C17", "Drop it.");
    ids.push(second.unwrap().id);
    let plan = try_add(&resolved, "docs/plan.md", "L1-C1", "L2-C12", "Order?");
    ids.push(plan.unwrap().id);
    ids.push(
        try_add(&resolved, "README.md", "L1-C1", "L1-C10", "Done?")
            .unwrap()
            .id,
    );
    close_with(&resolved, &ids[3], Some("Said so.")).unwrap();
    put(root, "docs/SPEC.md", "# Spec\n\nNew.\n\nThe second rule.\n");
    std::fs::remove_file(root.join("docs/plan.md")).unwrap();

    let shown = |path: Option<&str>, status| {
        let mut text = list_with(&resolved, path, status, false).unwrap().markdown;
        for (n, id) in ids.iter().enumerate() {
            text = text.replace(id, &format!("c-{n}"));
        }
        let rows = list_with(&resolved, None, Status::All, false).unwrap().data;
        for row in rows["rows"].as_array().unwrap() {
            for key in ["date", "closed_at"] {
                if let Some(at) = row[key].as_str() {
                    text = text.replace(&format!("{} {}", &at[..10], &at[11..16]), "<TIME>");
                }
            }
        }
        text
    };
    check_or_bless("doc-comments.md", &shown(None, Status::Open));
    check_or_bless(
        "doc-comments-closed.md",
        &shown(Some("./README.md"), Status::Closed),
    );
    assert_eq!(
        shown(Some("README.md"), Status::Open),
        "no open comments on README.md"
    );
    let out = list_with(&resolved, None, Status::All, true).unwrap();
    assert_eq!(out.data["total"], 4);
    let paths: Vec<&str> = out.data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        ["README.md", "docs/SPEC.md", "docs/SPEC.md", "docs/plan.md"]
    );
}

#[test]
fn a_path_that_is_no_document_is_an_error() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let resolved = sandbox.resolved();
    add(&resolved, "Why?");
    let of = |path| list_with(&resolved, Some(path), Status::Open, false);
    for path in ["docs/SPEK.md", "secret/plan.md", "../x.md", ""] {
        assert_eq!(of(path).unwrap_err().kind, ErrorKind::NotFound, "{path}");
    }
    assert_eq!(of("README.md").unwrap().data["total"], 0);
    // A document that is gone keeps its comments.
    std::fs::remove_file(sandbox.root().join("docs/SPEC.md")).unwrap();
    assert_eq!(of("docs/SPEC.md").unwrap().data["total"], 1);
}

// --- changes ----------------------------------------------------------------------------

#[test]
fn changes_ends_with_the_open_comments() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let resolved = sandbox.resolved();
    let changes = || changes_with(&resolved, "last", false).unwrap();
    let none = changes();
    assert_eq!(none.data["doc_comments"], serde_json::json!([]));
    assert!(!none.markdown.contains("documents"), "{}", none.markdown);
    let id = add(&resolved, "Why?").id;
    add(&resolved, "How?");
    try_add(&resolved, "README.md", "L1-C1", "L1-C3", "x").unwrap();
    // Also with no mark, and it is not a change: marking does not end it.
    check_or_bless("changes-doc-comments.md", &changes().markdown);
    changes_with(&resolved, "last", true).unwrap();
    let out = changes();
    assert!(
        out.markdown.contains("nothing changed\n\n## Open"),
        "{}",
        out.markdown
    );
    assert_eq!(
        out.data["doc_comments"],
        serde_json::json!([
            { "path": "README.md", "open": 1 },
            { "path": "docs/SPEC.md", "open": 2 },
        ])
    );
    close_with(&resolved, &id, None).unwrap();
    let after = changes();
    assert!(
        after.markdown.contains("- docs/SPEC.md · 1"),
        "{}",
        after.markdown
    );
    // A log that cannot be read is said, and fails nothing.
    put(sandbox.root(), LOG, "garbage\n");
    let out = changes();
    assert!(!out.needs_attention_code());
    assert_eq!(out.notes.len(), 1, "{:?}", out.notes);
    assert!(out.notes[0].contains(LOG), "{:?}", out.notes);
}

// --- faults -----------------------------------------------------------------------------

#[test]
fn an_unreadable_log_is_reported_and_left_alone() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let mut resolved = sandbox.resolved();
    let id = add(&resolved, "Why?").id;
    let good = log(root).unwrap();
    let newer = good.replace("\"v\":1", "\"v\":2");
    let edited = good.replace("Why?", "What?");
    let truncated = good.trim_end().to_string();
    let collision = format!(
        "{}{}",
        line_on("c-aaaaaa2", "a.md"),
        line_on("c-aaaaaa2", "b.md")
    );
    for (bytes, says) in [
        (newer, "line 1: written by a newer ticket"),
        (edited, "line 1: eid"),
        (truncated, "no trailing newline"),
        (collision, "id collision: c-aaaaaa2"),
    ] {
        put(root, LOG, &bytes);
        let before = snapshot(root);
        let err = close_with(&resolved, &id, None).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Conflict);
        assert!(err.message.contains(says), "{}", err.message);
        assert!(
            err.message.contains("restore a good copy"),
            "{}",
            err.message
        );
        assert!(list_with(&resolved, None, Status::Open, false).is_err());

        for out in [
            audit_with(&resolved, false).unwrap(),
            sync_with(&resolved, false, false, false).unwrap(),
        ] {
            assert!(out.needs_attention_code(), "{}", out.markdown);
            assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
            let record = &out.data["conflicts"][0];
            assert_eq!(record["path"], LOG);
            assert!(record.get("commands").is_none(), "{record}");
            assert!(out.markdown.contains(says), "{}", out.markdown);
            assert!(
                out.markdown.contains("resolve: nothing else has"),
                "{}",
                out.markdown
            );
            assert!(!out.markdown.contains("--keep-"), "{}", out.markdown);
        }
        for (file, db) in [(Some(LOG), None), (None, Some(LOG))] {
            let err = sync_full(&resolved, file, db, false, false, false, false).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Invalid, "{}", err.message);
            assert!(
                err.message.contains("restore a good copy"),
                "{}",
                err.message
            );
        }
        let same: Vec<_> = snapshot(root)
            .into_iter()
            .filter(|(path, _)| !path.components().any(|c| c.as_os_str() == "_themes"))
            .collect();
        let before: Vec<_> = before
            .into_iter()
            .filter(|(path, _)| !path.components().any(|c| c.as_os_str() == "_themes"))
            .collect();
        assert_eq!(same, before);
    }
    // Tickets do not care.
    common::new_ticket(&mut resolved, "Still works");
    put(root, LOG, good);
    close_with(&resolved, &id, None).unwrap();
    assert!(!sync_with(&resolved, false, false, false)
        .unwrap()
        .needs_attention_code());
}

// --- two clones ---------------------------------------------------------------------------

/// Both clones, each with a comment of its own and a close of the shared one.
fn diverged(attributes: bool) -> (TwoClones, String) {
    let mut shared = String::new();
    let clones = TwoClones::builder()
        .titles(&["First"])
        .attributes(attributes)
        .seed(|a, _| {
            put(&a.root, "docs/SPEC.md", SPEC);
            git(&a.root, &["add", "docs/SPEC.md"]);
            shared = add(a, "Shared").id;
        })
        .build();
    for (resolved, path, note) in [
        (&clones.a, &clones.a_path, "by a"),
        (&clones.b, &clones.b_path, "by b"),
    ] {
        add(resolved, note);
        close_with(resolved, &shared, Some(note)).unwrap();
        commit_all(path, note);
    }
    (clones, shared)
}

#[test]
fn two_clones_merge_to_one_log() {
    if !require_git() {
        return;
    }
    let (clones, shared) = diverged(true);
    assert!(!pull(&clones.b_path), "union: no conflict");
    let rows = list(&clones.b);
    assert_eq!(rows.len(), 3);
    let closed = rows.iter().find(|row| row.comment.id == shared).unwrap();
    assert!(closed.comment.closed.as_ref().unwrap().note.is_some());
    let out = sync_with(&clones.b, false, false, false).unwrap();
    assert!(!out.needs_attention_code(), "{}", out.markdown);
    // The other clone gets the same, whatever the line order.
    assert!(!pull(&clones.a_path));
    assert_eq!(list(&clones.a), rows);
    assert_eq!(git(&clones.b_path, &["status", "--porcelain"]), "");
}

#[test]
fn a_merge_without_the_attribute_loses_no_line() {
    if !require_git() {
        return;
    }
    let (clones, _) = diverged(false);
    git_raw(
        &clones.b_path,
        &["pull", "-q", "--no-rebase", "origin", "main"],
    );
    let marked = log(&clones.b_path).unwrap();
    assert!(marked.contains("<<<<<<<"), "{marked}");
    let rows = list(&clones.b);
    assert_eq!(rows.len(), 3);
    assert_eq!(
        log(&clones.b_path).unwrap(),
        marked,
        "a read changes nothing"
    );
    // The next write leaves the markers out.
    let open = rows.iter().find(|row| row.comment.is_open()).unwrap();
    close_with(&clones.b, &open.comment.id, None).unwrap();
    let clean = log(&clones.b_path).unwrap();
    assert!(!clean.contains("<<<<<<<"), "{clean}");
    assert_eq!(list(&clones.b).len(), 3);
}
