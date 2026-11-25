//! TCK-pk5y: what `docs::write` replaces, and what it refuses. The bytes of
//! an edit in full are `doc_text`'s own tests; the routes are the server
//! suite's (`api::doc_edit`).

use crate::common;
use common::{commit_all, git, require_git, Sandbox};

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Barrier;
use std::time::Duration;

use serde_json::json;
use ticket::docs::{list, read, write, DocFile, Documents, DOC_TEXT_MAX_BYTES};
use ticket::error::{ErrorKind, TicketError};
use ticket::hashes::file_hash;
use ticket::project::config::config_path;

fn put(root: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("parent")).expect("folders");
    std::fs::write(file, bytes).expect("write");
}

fn bytes(root: &Path, path: &str) -> Vec<u8> {
    std::fs::read(root.join(path)).expect("read")
}

#[cfg(unix)]
fn link(root: &Path, path: &str, target: impl AsRef<Path>) {
    std::os::unix::fs::symlink(target, root.join(path)).expect("symlink");
}

fn project() -> Sandbox {
    let sandbox = Sandbox::builder().git().build();
    let root = sandbox.root();
    put(root, ".gitignore", "/.ticket/\n.env\n/ignored/\n");
    put(root, "README.md", "# Read me\n");
    put(root, "docs/SPEC.md", "# Spec\n");
    put(root, "docs/plan/M0.Markdown", "# M0\n");
    put(root, "src/lib.rs", "fn main() {}\n");
    commit_all(root, "seed");
    sandbox
}

fn save(sandbox: &Sandbox, path: &str, base: &str, text: &str) -> Result<DocFile, TicketError> {
    let resolved = sandbox.resolved();
    write(&resolved.root, &resolved.task_dir, path, base, text)
}

/// Save over what is there.
fn edit(sandbox: &Sandbox, path: &str, text: &str) -> Result<DocFile, TicketError> {
    let base = std::fs::read(sandbox.root().join(path)).unwrap_or_default();
    save(sandbox, path, &file_hash(&base), text)
}

fn opened(sandbox: &Sandbox, path: &str) -> DocFile {
    let resolved = sandbox.resolved();
    read(&resolved.root, &resolved.task_dir, path).expect("read")
}

/// `(path, bytes)` of every file of the work tree, git's own folder aside;
/// a link by its target.
fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(at: &Path, root: &Path, found: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(at).expect("dir") {
            let path = entry.expect("entry").path();
            let name = path
                .strip_prefix(root)
                .expect("below")
                .display()
                .to_string();
            let meta = std::fs::symlink_metadata(&path).expect("meta");
            if name == ".git" || name == ".ticket" {
            } else if meta.is_symlink() {
                let target = std::fs::read_link(&path).expect("link");
                found.push((name, target.display().to_string().into_bytes()));
            } else if meta.is_dir() {
                walk(&path, root, found);
            } else {
                found.push((name, std::fs::read(&path).unwrap_or_default()));
            }
        }
    }
    let mut found = Vec::new();
    walk(root, root, &mut found);
    found.sort();
    found
}

/// Everything below `.git`, but for what a plain `git ls-files` may refresh.
fn git_state(root: &Path) -> Vec<(String, Vec<u8>)> {
    let git_dir = root.join(".git");
    let mut found = tree(&git_dir);
    found.retain(|(name, _)| name != "index");
    found.push(("index".into(), git(root, &["ls-files", "-s"]).into_bytes()));
    found
}

#[test]
fn a_save_replaces_the_text_and_answers_what_is_there() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    // Tracked or not, either ending in any case, and the files agents follow.
    put(root, "docs/new.md", "# Untracked\n");
    put(root, "CLAUDE.md", "Follow.\n");
    put(root, ".claude/skills/x/SKILL.md", "Do.\n");
    let state = git_state(root);
    let mut want = tree(root);
    let mut set = |path: &str, text: &str| {
        let at = want.iter().position(|(name, _)| name == path);
        want[at.expect("there")].1 = text.as_bytes().to_vec();
    };

    let saved = edit(&sandbox, "docs/SPEC.md", "# Spec 2\n\nMore.\n").expect("save");
    assert_eq!(saved, opened(&sandbox, "docs/SPEC.md"));
    assert_eq!(saved.bytes, b"# Spec 2\n\nMore.\n");
    set("docs/SPEC.md", "# Spec 2\n\nMore.\n");
    for path in [
        "docs/plan/M0.Markdown",
        "docs/new.md",
        "CLAUDE.md",
        ".claude/skills/x/SKILL.md",
    ] {
        edit(&sandbox, path, "changed\n").expect(path);
        set(path, "changed\n");
    }
    // Nothing else is written, no temp file stays, and git is not touched.
    assert_eq!(tree(root), want);
    assert_eq!(git_state(root), state);
}

#[test]
fn what_the_editor_does_not_see_stays() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    for (before, text, after) in [
        ("\u{feff}a\r\nb\r\n", "a\nx\nb\n", "\u{feff}a\r\nx\r\nb\r\n"),
        ("a\nb", "a\nc\n", "a\nc"),
        ("a\r\nb\nc\n", "a\nb\nd\n", "a\r\nb\nd\n"),
    ] {
        put(root, "README.md", before);
        edit(&sandbox, "README.md", text).expect("save");
        assert_eq!(
            String::from_utf8(bytes(root, "README.md")).expect("utf8"),
            after
        );
    }
}

#[test]
fn an_unchanged_text_writes_nothing() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, "README.md", "\u{feff}a\r\nb\n\n\n");
    let before = opened(&sandbox, "README.md");
    let file = root.join("README.md");
    let id = ticket::store::FileId::of(&file);
    let saved = edit(&sandbox, "README.md", "a\nb\n").expect("save");
    assert_eq!(saved, before);
    assert_eq!(ticket::store::FileId::of(&file), id);
    assert_eq!(opened(&sandbox, "README.md"), before);
}

#[test]
fn a_text_that_is_not_the_files_any_more_is_refused() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let base = file_hash(&bytes(root, "README.md"));
    put(root, "README.md", "# Theirs\n");
    let before = tree(root);
    // Also when only bytes moved that the editor does not see, and when the
    // text is the one that is there.
    for (theirs, mine) in [
        ("# Theirs\n", "# Mine\n"),
        ("# Read me\r\n", "# Mine\n"),
        ("# Theirs\n", "# Theirs\n"),
    ] {
        put(root, "README.md", theirs);
        let err = save(&sandbox, "README.md", &base, mine).expect_err("stale");
        assert_eq!(err.kind, ErrorKind::Conflict);
        assert_eq!(
            err.details,
            json!({
                "reason": "document_changed",
                "path": "README.md",
                "hash": file_hash(theirs.as_bytes()),
            })
        );
        assert_eq!(bytes(root, "README.md"), theirs.as_bytes());
    }
    assert!(save(&sandbox, "README.md", "", "x\n").is_err());
    assert_eq!(tree(root), before);
}

/// Many at once from one base: one is written, the others are told.
#[test]
fn of_two_saves_from_one_text_one_lands() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let resolved = sandbox.resolved();
    let (root, task_dir) = (&resolved.root, &resolved.task_dir);
    for round in 0..5 {
        let base = file_hash(&bytes(root, "README.md"));
        let start = Barrier::new(6);
        let landed: Vec<String> = std::thread::scope(|scope| {
            let saves: Vec<_> = (0..6)
                .map(|at| {
                    let (start, base) = (&start, &base);
                    scope.spawn(move || {
                        let text = format!("# Round {round} of {at}\n");
                        start.wait();
                        match write(root, task_dir, "README.md", base, &text) {
                            Ok(_) => Some(text),
                            Err(err) => {
                                assert_eq!(err.kind, ErrorKind::Conflict, "{}", err.message);
                                None
                            }
                        }
                    })
                })
                .collect();
            let done = saves
                .into_iter()
                .filter_map(|save| save.join().expect("join"));
            done.collect()
        });
        assert_eq!(landed.len(), 1, "{landed:?}");
        assert_eq!(bytes(root, "README.md"), landed[0].as_bytes());
    }
    assert!(tree(root).iter().all(|(name, _)| !name.contains(".tmp")));
}

/// A file that is replaced again and again is one or the other, never gone.
#[test]
fn a_read_next_to_saves_finds_the_document() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let resolved = sandbox.resolved();
    let (root, task_dir) = (&resolved.root, &resolved.task_dir);
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        // As `write` replaces it, without the time git takes.
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                put(root, "docs/next.tmp", "# Replaced\n");
                std::fs::rename(root.join("docs/next.tmp"), root.join("docs/SPEC.md"))
                    .expect("rename");
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        let reads: Vec<_> = (0..100)
            .map(|_| read(root, task_dir, "docs/SPEC.md").map(|_| ()))
            .collect();
        done.store(true, Ordering::Relaxed);
        let failed: Vec<_> = reads.into_iter().filter_map(Result::err).collect();
        assert!(failed.is_empty(), "{failed:?}");
    });
}

/// The same 404 as a read, and nothing written anywhere.
#[test]
fn what_cannot_be_read_cannot_be_written() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, ".env", "SECRET=1\n");
    put(root, "ignored/hidden.md", "# Hidden\n");
    put(root, "docs/tasks/TCK-0001-X/ticket.md", "# Ticket\n");
    git(root, &["add", "-f", "docs/tasks/TCK-0001-X/ticket.md"]);
    put(root, ".ticket/notes.md", "# Runtime\n");
    put(root, ".git/notes.md", "# Git\n");
    let outside = sandbox.world().dir("outside");
    put(&outside, "secret.md", "# Outside\n");
    #[cfg(unix)]
    {
        link(root, "to-outside.md", outside.join("secret.md"));
        link(root, "to-ignored.md", "ignored/hidden.md");
        link(root, "to-task.md", "docs/tasks/TCK-0001-X/ticket.md");
        link(root, "to-config.md", ".ticket/notes.md");
        link(root, "to-git.md", ".git/notes.md");
        link(root, "to-nothing.md", "nowhere.md");
        link(root, "by-folder", "docs");
        commit_all(root, "links");
    }
    let before = (tree(root), tree(&outside), git_state(root));
    let runtime = bytes(root, ".ticket/notes.md");
    let want = |path: &str| {
        let resolved = sandbox.resolved();
        let err = read(&resolved.root, &resolved.task_dir, path).expect_err("refused");
        (err.kind, err.message, err.details.to_string())
    };
    let no = want("nope.md");
    assert_eq!(no.0, ErrorKind::NotFound);
    for path in [
        "nope.md",
        "",
        "../outside/secret.md",
        "docs/../README.md",
        "README.md\0",
        "docs",
        ".env",
        "ignored/hidden.md",
        "docs/tasks/TCK-0001-X/ticket.md",
        ".ticket/notes.md",
        ".git/notes.md",
        "readme.md",
        "Docs/SPEC.md",
        "to-outside.md",
        "to-ignored.md",
        "to-task.md",
        "to-config.md",
        "to-git.md",
        "to-nothing.md",
        "by-folder/SPEC.md",
    ] {
        let err = edit(&sandbox, path, "# Planted\n").expect_err(path);
        assert_eq!(
            (err.kind, err.message, err.details.to_string()),
            no,
            "{path:?}"
        );
    }
    assert_eq!((tree(root), tree(&outside), git_state(root)), before);
    assert_eq!(bytes(root, ".ticket/notes.md"), runtime);
}

#[test]
fn only_a_document_one_can_replace_is_written() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, "latin.md", b"# caf\xe9\n");
    put(root, "long.md", "x".repeat(DOC_TEXT_MAX_BYTES + 1));
    let mut refused = vec![
        ("src/lib.rs", "not a markdown document"),
        ("latin.md", "not UTF-8"),
        ("long.md", "over 1 MiB"),
    ];
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        put(root, "locked.md", "# Locked\n");
        std::fs::set_permissions(
            root.join("locked.md"),
            std::fs::Permissions::from_mode(0o444),
        )
        .expect("mode");
        put(root, "one.md", "# One\n");
        std::fs::hard_link(root.join("one.md"), root.join("two.md")).expect("link");
        link(root, "to-source.md", "src/lib.rs");
        refused.extend([
            ("locked.md", "read-only"),
            ("one.md", "hard link"),
            ("two.md", "hard link"),
            ("to-source.md", "link to a file that is not markdown"),
        ]);
    }
    let before = tree(root);
    for (path, why) in refused {
        // What a page is told beforehand is what a save says.
        let told = opened(&sandbox, path).edit_refused.expect(path);
        let err = edit(&sandbox, path, "changed\n").expect_err(path);
        assert_eq!(err.kind, ErrorKind::Invalid, "{path}");
        assert_eq!(err.message, format!("{path} cannot be edited here: {told}"));
        assert!(told.contains(why), "{path}: {told}");
    }
    assert_eq!(opened(&sandbox, "README.md").edit_refused, None);
    // The limit is on the bytes that would be written.
    let most = "y".repeat(DOC_TEXT_MAX_BYTES - 1);
    for text in [format!("{most}yy"), format!("{most}y\nz")] {
        let err = edit(&sandbox, "README.md", &text).expect_err("too long");
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert!(err.message.contains("over 1 MiB"), "{}", err.message);
    }
    assert_eq!(tree(root), before);
    edit(&sandbox, "README.md", &most).expect("just fits");
    assert_eq!(bytes(root, "README.md").len(), DOC_TEXT_MAX_BYTES);
}

#[test]
fn an_excluded_document_is_written() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let config = config_path(root);
    let text = std::fs::read_to_string(&config).expect("config");
    std::fs::write(&config, format!("{text}\n[docs]\nexclude = [\"docs\"]\n")).expect("config");
    edit(&sandbox, "docs/SPEC.md", "# Changed\n").expect("save");
    assert_eq!(bytes(root, "docs/SPEC.md"), b"# Changed\n");
}

#[cfg(unix)]
#[test]
fn a_link_stays_a_link_and_its_target_is_written() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, "AGENTS.md", "Follow.\r\n");
    link(root, "CLAUDE.md", "AGENTS.md");
    link(root, "docs/again.md", "../CLAUDE.md");
    let saved = edit(&sandbox, "docs/again.md", "Lead.\n").expect("save");
    assert_eq!(
        (saved.path.as_str(), &saved.bytes[..]),
        ("docs/again.md", &b"Lead.\r\n"[..])
    );
    assert_eq!(bytes(root, "AGENTS.md"), b"Lead.\r\n");
    for (path, target) in [
        ("CLAUDE.md", "AGENTS.md"),
        ("docs/again.md", "../CLAUDE.md"),
    ] {
        let to = std::fs::read_link(root.join(path)).expect("still a link");
        assert_eq!(to, Path::new(target));
    }
    let meta = std::fs::symlink_metadata(root.join("AGENTS.md")).expect("meta");
    assert!(meta.is_file());
    // One text under several names: a save by one name makes the others' old.
    let stale = file_hash(b"Follow.\r\n");
    let err = save(&sandbox, "AGENTS.md", &stale, "x\n").expect_err("stale");
    assert_eq!(err.kind, ErrorKind::Conflict);
}

#[cfg(unix)]
#[test]
fn the_mode_stays() {
    use std::os::unix::fs::PermissionsExt;
    if !require_git() {
        return;
    }
    let sandbox = project();
    let file = sandbox.root().join("README.md");
    for mode in [0o600, 0o644, 0o755, 0o666] {
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).expect("mode");
        edit(&sandbox, "README.md", &format!("# {mode}\n")).expect("save");
        let now = std::fs::metadata(&file).expect("meta").permissions().mode();
        assert_eq!(now & 0o7777, mode, "{now:o}");
    }
}

/// A folder where no file can be made: the save fails, the document stays.
#[cfg(unix)]
#[test]
fn a_failed_save_leaves_the_document_and_no_temp_file() {
    use std::os::unix::fs::PermissionsExt;
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let folder = root.join("docs/plan");
    let mode = |mode| {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).expect("mode")
    };
    let before = tree(root);
    mode(0o555);
    let failed = edit(&sandbox, "docs/plan/M0.Markdown", "# Changed\n");
    mode(0o755);
    // Root may write anywhere.
    if let Err(err) = failed {
        assert_eq!(err.kind, ErrorKind::Io, "{}", err.message);
        assert_eq!(tree(root), before);
    }
}

/// What a killed save leaves behind is no document.
#[test]
fn a_left_over_temp_file_is_not_in_the_list() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    put(sandbox.root(), "docs/.ticket-doc-abc123.tmp", "# Half\n");
    let resolved = sandbox.resolved();
    let Documents::Listed(found) = list(&resolved.root, &resolved.task_dir).expect("list") else {
        panic!("unavailable");
    };
    let names: Vec<&str> = found.iter().map(|one| one.path.as_str()).collect();
    assert_eq!(
        names,
        ["README.md", "docs/SPEC.md", "docs/plan/M0.Markdown"]
    );
}
