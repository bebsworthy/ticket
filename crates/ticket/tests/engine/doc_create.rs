//! TCK-xrwq: where `docs::create` makes a document, and what it refuses. The
//! routes are the server suite's (`api::doc_create`).

use crate::common;
use common::{commit_all, git, require_git, Sandbox};

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Barrier;
use std::time::Duration;

use serde_json::json;
use ticket::docs::{create, list, read, DocFile, Documents, DOC_TEXT_MAX_BYTES};
use ticket::error::{ErrorKind, TicketError};
use ticket::project::config::config_path;

fn put(root: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("parent")).expect("folders");
    std::fs::write(file, bytes).expect("write");
}

#[cfg(unix)]
fn link(root: &Path, path: &str, target: impl AsRef<Path>) {
    std::os::unix::fs::symlink(target, root.join(path)).expect("symlink");
}

fn project() -> Sandbox {
    let sandbox = Sandbox::builder().git().build();
    let root = sandbox.root();
    put(
        root,
        ".gitignore",
        "/.ticket/\n.env\n/ignored/\n*.secret.md\n",
    );
    put(root, "README.md", "# Read me\n");
    put(root, "docs/SPEC.md", "# Spec\n");
    put(root, "src/lib.rs", "fn main() {}\n");
    put(root, "docs/tasks/TCK-0001-X/ticket.md", "# Ticket\n");
    commit_all(root, "seed");
    sandbox
}

/// As the server asks: the canonical root and task dir.
fn places(sandbox: &Sandbox) -> (PathBuf, PathBuf) {
    let resolved = sandbox.resolved();
    (resolved.root.clone(), resolved.task_dir.clone())
}

fn make(sandbox: &Sandbox, path: &str, text: &str) -> Result<DocFile, TicketError> {
    let (root, task_dir) = places(sandbox);
    create(&root, &task_dir, path, text)
}

fn refused(sandbox: &Sandbox, path: &str) -> TicketError {
    match make(sandbox, path, "# Planted\n") {
        Ok(file) => panic!("{path:?} was created: {file:?}"),
        Err(err) => err,
    }
}

/// `path` is refused, saying `why`, and nothing is there but what was.
fn refused_because(sandbox: &Sandbox, path: &str, why: &str) {
    let before = tree(sandbox.root());
    let err = refused(sandbox, path);
    assert_eq!(err.kind, ErrorKind::Invalid, "{path:?}: {}", err.message);
    let start = format!("{path} cannot be created here: ");
    let said = err.message.strip_prefix(&start);
    assert!(said.is_some_and(|said| said.contains(why)), "{err:?}");
    assert_eq!(tree(sandbox.root()), before, "{path:?}");
}

fn names(sandbox: &Sandbox) -> Vec<String> {
    let (root, task_dir) = places(sandbox);
    match list(&root, &task_dir).expect("list") {
        Documents::Listed(files) => {
            assert!(files.iter().all(|one| !one.excluded));
            files.into_iter().map(|one| one.path).collect()
        }
        Documents::Unavailable(reason) => panic!("unavailable: {reason}"),
    }
}

/// `(path, what)` of everything in the work tree but `.git` and `.ticket`:
/// a file's bytes, a link's target, and folders.
fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(at: &Path, root: &Path, found: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(at).expect("dir") {
            let path = entry.expect("entry").path();
            let name = path.strip_prefix(root).expect("below");
            let name = name.display().to_string();
            let meta = std::fs::symlink_metadata(&path).expect("meta");
            if name == ".git" || name == ".ticket" {
                continue;
            }
            let what = if meta.is_symlink() {
                let target = std::fs::read_link(&path).expect("link");
                target.display().to_string().into_bytes()
            } else if meta.is_dir() {
                walk(&path, root, found);
                b"a folder".to_vec()
            } else {
                std::fs::read(&path).unwrap_or_default()
            };
            found.push((name, what));
        }
    }
    let mut found = Vec::new();
    walk(root, root, &mut found);
    found.sort();
    found
}

/// Everything below `.git`, but for what a plain `git ls-files` may refresh.
fn git_state(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = tree(&root.join(".git"));
    found.retain(|(name, _)| name != "index");
    found.push(("index".into(), git(root, &["ls-files", "-s"]).into_bytes()));
    found
}

#[test]
fn a_document_is_made_with_its_folders_and_listed() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let state = git_state(root);
    let mut want = tree(root);
    let mut paths = names(&sandbox);
    // The files agents follow are documents like any other; a name may start
    // with a dot, hold what is magic to git, and end in either ending.
    for path in [
        "new.md",
        "docs/adr/0001 first.md",
        "a/b/c/d.Markdown",
        "CLAUDE.md",
        "AGENTS.md",
        ".claude/skills/x/SKILL.md",
        ".notes.md",
        ":(top)magic.md",
        "*.md",
        "-rf.md",
        "docs/tasks.md",
        "docs/tasks-old/x.md",
        "sub/.ticket/x.md",
        "caf\u{e9}/\u{4e2d}\u{6587}.md",
    ] {
        let made = make(&sandbox, path, "# New\n\nText.\n").expect(path);
        assert_eq!(
            (made.path.as_str(), &made.bytes[..]),
            (path, &b"# New\n\nText.\n"[..])
        );
        assert_eq!(made.edit_refused, None);
        let (root, task_dir) = places(&sandbox);
        assert_eq!(made, read(&root, &task_dir, path).expect(path));
        paths.push(path.to_string());
        paths.sort();
        assert_eq!(names(&sandbox), paths);
        want.push((path.to_string(), made.bytes));
        for (end, _) in path.match_indices('/') {
            let folder = (path[..end].to_string(), b"a folder".to_vec());
            if !want.contains(&folder) {
                want.push(folder);
            }
        }
    }
    want.sort();
    assert_eq!(tree(root), want);
    assert_eq!(git_state(root), state);
}

#[test]
fn the_canonical_text_is_written() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    for (path, text, bytes) in [
        ("a.md", "\u{feff}a\r\nb\rc", "a\nb\nc\n"),
        ("b.md", "a\n\n\n", "a\n"),
        ("c.md", "", ""),
    ] {
        let made = make(&sandbox, path, text).expect(path);
        assert_eq!(String::from_utf8(made.bytes).expect("utf8"), bytes);
    }
    let most = "y".repeat(DOC_TEXT_MAX_BYTES - 1);
    refused_text(&sandbox, "long.md", &format!("{most}yy"));
    let made = make(&sandbox, "long.md", &most).expect("just fits");
    assert_eq!(made.bytes.len(), DOC_TEXT_MAX_BYTES);
}

fn refused_text(sandbox: &Sandbox, path: &str, text: &str) {
    let before = tree(sandbox.root());
    let err = make(sandbox, path, text).expect_err(path);
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("over 1 MiB"), "{}", err.message);
    assert_eq!(tree(sandbox.root()), before);
}

#[cfg(unix)]
#[test]
fn the_mode_is_what_a_new_file_gets() {
    use std::os::unix::fs::PermissionsExt;
    if !require_git() {
        return;
    }
    let sandbox = project();
    make(&sandbox, "new.md", "# New\n").expect("create");
    put(sandbox.root(), "other.md", "# Other\n");
    let mode = |path: &str| {
        let meta = std::fs::metadata(sandbox.root().join(path)).expect("meta");
        meta.permissions().mode()
    };
    assert_eq!(mode("new.md"), mode("other.md"));
}

#[test]
fn a_name_that_is_none_is_refused() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let outside = sandbox.world().dir("outside");
    let place = "not a path inside the project";
    for path in [
        "",
        "/",
        "/etc/x.md",
        "../outside/x.md",
        "docs/../x.md",
        "docs/./x.md",
        "./x.md",
        "docs//x.md",
        "docs/",
        "docs/x.md/",
        "docs\\x.md",
        "x.md\0",
        "..",
    ] {
        refused_because(&sandbox, path, place);
    }
    let absolute = outside.join("x.md").display().to_string();
    refused_because(&sandbox, &absolute, place);
    for path in ["a\nb.md", "a\tb/x.md", "a\u{7f}.md", "\u{85}x.md"] {
        refused_because(&sandbox, path, "control character");
    }
    for path in ["docs/plan", "docs/plan.txt", "x.md.bak", "md", "docs.md/x"] {
        refused_because(&sandbox, path, "does not end in .md");
    }
    for path in [".md", "docs/.markdown", ".MD"] {
        refused_because(&sandbox, path, "no name before its ending");
    }
    for path in [" x.md", "docs /x.md", "docs/ x.md", "x.md ", "\u{a0}x.md"] {
        refused_because(&sandbox, path, "starts or ends with a space");
    }
    for path in ["docs./x.md", ".../x.md"] {
        refused_because(&sandbox, path, "ends with a dot");
    }
    // 255 bytes, whatever the letters.
    let long = "\u{e9}".repeat(126);
    make(&sandbox, &format!("{long}.md"), "# Fits\n").expect("255 bytes");
    refused_because(&sandbox, &format!("{long}x.md"), "too long");
    refused_because(&sandbox, &format!("{long}xyzzy/x.md"), "too long");
    refused_because(&sandbox, &format!("{}x.md", "a/".repeat(511)), "too long");
    assert_eq!(std::fs::read_dir(outside).expect("outside").count(), 0);
}

#[test]
fn the_reserved_places_are_refused_in_any_case() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    for path in [
        "docs/tasks/x.md",
        "docs/tasks/TCK-0001-X/notes.md",
        "docs/tasks/_docs/x.md",
        "docs/Tasks/x.md",
        "DOCS/TASKS/new/x.md",
        ".ticket/x.md",
        ".Ticket/x.md",
        ".git/x.md",
        ".GIT/hooks/x.md",
        "docs/.git/x.md",
        "docs/.Git/x.md",
    ] {
        refused_because(&sandbox, path, "the tickets' folder, .ticket and .git");
    }
    assert!(!sandbox.root().join(".ticket/x.md").exists());
    assert!(!sandbox.root().join(".git/x.md").exists());
    // Also before there is a first ticket.
    std::fs::remove_dir_all(sandbox.root().join("docs/tasks")).expect("rm");
    refused_because(&sandbox, "docs/TASKS/x.md", "the tickets' folder");
}

#[test]
fn what_git_ignores_is_refused_whatever_ignores_it() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, "docs/.gitignore", "private\n!plain.secret.md\n");
    let everywhere = sandbox.world().dir("user").join("ignore");
    std::fs::write(&everywhere, "*.mine.md\n/personal/\n").expect("excludes file");
    git(
        root,
        &[
            "config",
            "core.excludesFile",
            everywhere.to_str().expect("utf8"),
        ],
    );
    put(root, ".git/info/exclude", "local.md\n");
    for path in [
        "ignored/x.md",
        "ignored/a/b/x.md",
        "a.secret.md",
        "new/folder/a.secret.md",
        "docs/private/x.md",
        "docs/new/private/x.md",
        "local.md",
        "docs/local.md",
        "x.mine.md",
        "personal/x.md",
    ] {
        refused_because(&sandbox, path, "git ignores it");
    }
    // A closer rule takes one back.
    make(&sandbox, "docs/plain.secret.md", "# Plain\n").expect("taken back");
    // A tracked file in an ignored place is no way in, there or not.
    put(root, "ignored/kept.md", "# Kept\n");
    git(root, &["add", "-f", "ignored/kept.md"]);
    refused_because(&sandbox, "ignored/kept.md", "git ignores it");
    refused_because(&sandbox, "ignored/*.md", "git ignores it");
    refused_because(&sandbox, "*.secret.md", "git ignores it");
    std::fs::remove_file(root.join("ignored/kept.md")).expect("rm");
    refused_because(&sandbox, "ignored/kept.md", "git ignores it");
}

/// The project is itself in a folder that git ignores: nothing would show.
#[test]
fn in_an_ignored_project_nothing_is_made() {
    if !require_git() {
        return;
    }
    let world = common::world::World::new();
    let repo = world.dir("repo");
    git(&repo, &["init", "-q", "-b", "main"]);
    put(&repo, ".gitignore", "/app/\n");
    let sandbox = Sandbox::builder().in_world(world).at("repo/app").build();
    refused_because(&sandbox, "x.md", "git ignores it");
    put(&repo, ".gitignore", "/app/.ticket/\n/app/docs/private/\n");
    refused_because(&sandbox, "docs/private/x.md", "git ignores it");
    make(&sandbox, "docs/x.md", "# X\n").expect("create");
    assert_eq!(names(&sandbox), ["docs/x.md"]);
}

/// Whoever asks learns nothing about what is in an ignored place.
#[test]
fn an_ignored_path_answers_alike_whatever_is_there() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, ".gitignore", "/.ticket/\n/ignored\n*.secret.md\n");
    let answer = |path: &str| {
        let err = refused(&sandbox, path);
        (err.kind, err.message, err.details.to_string())
    };
    let clear = || {
        let at = root.join("ignored");
        let _ = std::fs::remove_file(&at);
        let _ = std::fs::remove_dir_all(&at);
    };
    let asked = ["ignored/x.md", "ignored/a/x.md", "ignored/x.md/y.md"];
    let absent: Vec<_> = asked.iter().map(|path| answer(path)).collect();
    put(root, "ignored/x.md", "# There\n");
    let there: Vec<_> = asked.iter().map(|path| answer(path)).collect();
    assert_eq!(there, absent);
    clear();
    put(root, "ignored/a/x.md/y.md", "# There\n");
    git(&root.join("ignored/a"), &["init", "-q"]);
    let deep: Vec<_> = asked.iter().map(|path| answer(path)).collect();
    assert_eq!(deep, absent);
    clear();
    put(root, "ignored", "a file");
    let file: Vec<_> = asked.iter().map(|path| answer(path)).collect();
    assert_eq!(file, absent);
    clear();
    #[cfg(unix)]
    for target in ["docs", "nowhere", "/", ".ticket"] {
        link(root, "ignored", target);
        let linked: Vec<_> = asked.iter().map(|path| answer(path)).collect();
        assert_eq!(linked, absent, "{target}");
        clear();
    }

    let absent = answer("a.secret.md");
    put(root, "a.secret.md", "# There\n");
    assert_eq!(answer("a.secret.md"), absent);
    std::fs::remove_file(root.join("a.secret.md")).expect("rm");
    std::fs::create_dir(root.join("a.secret.md")).expect("dir");
    assert_eq!(answer("a.secret.md"), absent);

    // So do the reserved places.
    let absent = answer(".ticket/notes.md");
    put(root, ".ticket/notes.md", "# There\n");
    assert_eq!(answer(".ticket/notes.md"), absent);
    let absent = answer("docs/tasks/a/x.md");
    put(root, "docs/tasks/a/x.md", "# There\n");
    assert_eq!(answer("docs/tasks/a/x.md"), absent);
}

#[test]
fn what_is_there_is_never_replaced() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, "docs/untracked.md", "# Untracked\n");
    put(root, "a folder.md/x.txt", "x");
    let mut taken = vec![
        "README.md",
        "docs/SPEC.md",
        "docs/untracked.md",
        "a folder.md",
    ];
    #[cfg(unix)]
    {
        link(root, "to-nothing.md", "nowhere.md");
        link(root, "to-readme.md", "README.md");
        link(root, "to-outside.md", "/nowhere/x.md");
        taken.extend(["to-nothing.md", "to-readme.md", "to-outside.md"]);
    }
    // The same name to a disk that tells no case apart.
    let blind = root.join("readme.MD").exists();
    if blind {
        taken.push("readme.MD");
    }
    let before = tree(root);
    for path in taken {
        let err = refused(&sandbox, path);
        assert_eq!(err.kind, ErrorKind::Conflict, "{path}");
        assert_eq!(err.message, format!("{path} exists already"));
        assert_eq!(
            err.details,
            json!({ "reason": "document_exists", "path": path })
        );
    }
    assert_eq!(tree(root), before);
    refused_because(&sandbox, "README.md/x.md", "README.md is a file");
    refused_because(&sandbox, "src/lib.rs/a/x.md", "src/lib.rs is a file");
    if blind {
        refused_because(&sandbox, "DOCS/x.md", "DOCS is called docs");
        refused_because(&sandbox, "Docs/new/x.md", "Docs is called docs");
        // Git has the name in another case, and would not list this one.
        git(root, &["config", "core.ignorecase", "true"]);
        std::fs::remove_file(root.join("docs/SPEC.md")).expect("rm");
        refused_because(&sandbox, "docs/spec.md", "git does not list it");
    }
}

#[cfg(unix)]
#[test]
fn nothing_is_made_through_a_link() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let outside = sandbox.world().dir("outside");
    put(&outside, "there/x.md", "# Outside\n");
    put(root, "ignored/there/x.md", "# Ignored\n");
    for (name, target) in [
        ("to-outside", outside.to_str().expect("utf8")),
        ("to-ignored", "ignored"),
        ("to-tasks", "docs/tasks"),
        ("to-config", ".ticket"),
        ("to-git", ".git"),
        ("to-docs", "docs"),
        ("to-itself", "."),
        ("to-loop", "to-loop"),
        ("to-nothing", "nowhere"),
        ("docs/up", ".."),
    ] {
        link(root, name, target);
    }
    let before = (tree(root), tree(&outside), git_state(root));
    for name in [
        "to-outside",
        "to-ignored",
        "to-tasks",
        "to-config",
        "to-git",
        "to-docs",
        "to-itself",
        "to-loop",
        "to-nothing",
        "docs/up",
    ] {
        for rest in ["new.md", "there/x.md", "a/b/new.md"] {
            refused_because(
                &sandbox,
                &format!("{name}/{rest}"),
                &format!("{name} is a link"),
            );
        }
    }
    commit_all(root, "links");
    refused_because(&sandbox, "to-docs/new.md", "to-docs is a link");
    assert_eq!((tree(root), tree(&outside)), (before.0, before.1));
    assert!(!root.join(".ticket/new.md").exists());
}

#[test]
fn nothing_is_made_in_another_repository() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let lib = sandbox.world().dir("lib");
    git(&lib, &["init", "-q", "-b", "main"]);
    put(&lib, "lib.md", "# Lib\n");
    commit_all(&lib, "lib");
    git(
        root,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            lib.to_str().expect("utf8"),
            "vendor",
        ],
    );
    commit_all(root, "submodule");
    let nested = root.join("docs/nested");
    std::fs::create_dir_all(nested.join("deep")).expect("nested");
    git(&nested, &["init", "-q", "-b", "main"]);
    let own = "repository of its own";
    for path in [
        "vendor/new.md",
        "vendor/a/new.md",
        "vendor/lib.md",
        "docs/nested/new.md",
        "docs/nested/deep/new.md",
        "docs/nested/deep/more/new.md",
    ] {
        refused_because(&sandbox, path, own);
    }
    // A submodule that is not checked out, and one whose folder is gone.
    git(root, &["submodule", "deinit", "-q", "-f", "vendor"]);
    refused_because(&sandbox, "vendor/new.md", own);
    refused_because(&sandbox, "vendor/a/new.md", own);
    std::fs::remove_dir(root.join("vendor")).expect("empty");
    refused_because(&sandbox, "vendor/new.md", own);
    // A `.git` file is a repository elsewhere.
    put(root, "tree/.git", "gitdir: /nowhere\n");
    refused_because(&sandbox, "tree/new.md", own);
}

#[test]
fn what_the_exclude_list_hides_is_refused() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let config = config_path(root);
    let text = std::fs::read_to_string(&config).expect("config");
    let exclude = |patterns: &str| {
        let docs = format!("{text}\n[docs]\nexclude = {patterns}\n");
        std::fs::write(&config, docs).expect("config");
    };
    exclude(r#"["seeds", "docs/plan/*.md", "**/draft-*"]"#);
    for path in [
        "seeds/x.md",
        "seeds/a/b/x.md",
        "docs/plan/M0.md",
        "draft-x.md",
        "a/draft-x.md",
    ] {
        let why = "[docs] exclude in .ticket/config.toml hides it";
        refused_because(&sandbox, path, why);
    }
    for path in [
        "seeds.md",
        "a/seeds/x.md",
        "docs/plan/deep/M0.md",
        "draft-x/y.md",
    ] {
        make(&sandbox, path, "# New\n").expect(path);
        assert!(names_shown(&sandbox).contains(&path.to_string()), "{path}");
    }
    // Taken is taken, hidden or not.
    put(root, "seeds/there.md", "# There\n");
    let err = refused(&sandbox, "seeds/there.md");
    assert_eq!(err.kind, ErrorKind::Conflict);
    // A list that git does not take hides nothing it can name.
    exclude(r#"[""]"#);
    let before = tree(root);
    let err = refused(&sandbox, "new/x.md");
    assert!(err.message.contains("[docs] exclude"), "{}", err.message);
    assert_eq!(tree(root), before);
}

fn names_shown(sandbox: &Sandbox) -> Vec<String> {
    let (root, task_dir) = places(sandbox);
    let Documents::Listed(files) = list(&root, &task_dir).expect("list") else {
        panic!("unavailable");
    };
    let shown = files.into_iter().filter(|one| !one.excluded);
    shown.map(|one| one.path).collect()
}

#[test]
fn without_git_nothing_is_made() {
    if !require_git() {
        return;
    }
    let sandbox = Sandbox::builder().build();
    refused_because(&sandbox, "x.md", "this project is not in a git repository");
    refused_because(&sandbox, "a/b/x.md", "not in a git repository");
}

/// A name that git lists in another Unicode form than it was asked in (a
/// Mac) is taken away again; the folder it needed as well.
#[test]
fn either_unicode_form_is_made_as_git_lists_it_or_not_at_all() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let before = tree(root);
    match make(&sandbox, "cafe\u{301}/e\u{301}.md", "# Caf\u{e9}\n") {
        Ok(made) => assert!(names(&sandbox).contains(&made.path)),
        Err(err) => {
            assert!(err.message.contains("git does not list it"), "{err:?}");
            assert_eq!(tree(root), before);
        }
    }
    // In a folder that is there in the form git does not say.
    let folder = root.join("no\u{308}te");
    std::fs::create_dir(&folder).expect("folder");
    if root.join("n\u{f6}te").exists() {
        make(&sandbox, "n\u{f6}te/x.md", "# X\n").expect("as git says it");
        assert!(names(&sandbox).contains(&"n\u{f6}te/x.md".to_string()));
        assert!(folder.join("x.md").exists());
    }
}

#[test]
fn of_many_creates_of_one_path_one_succeeds() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let (at, task_dir) = places(&sandbox);
    for round in 0..4 {
        let path = format!("round {round}/a/new.md");
        let start = Barrier::new(6);
        let made: Vec<String> = std::thread::scope(|scope| {
            let all: Vec<_> = (0..6)
                .map(|one| {
                    let (start, path, at, task_dir) = (&start, &path, &at, &task_dir);
                    scope.spawn(move || {
                        let text = format!("# Number {one}\n");
                        start.wait();
                        match create(at, task_dir, path, &text) {
                            Ok(_) => Some(text),
                            Err(err) => {
                                assert_eq!(err.kind, ErrorKind::Conflict, "{}", err.message);
                                assert_eq!(err.details["reason"], json!("document_exists"));
                                None
                            }
                        }
                    })
                })
                .collect();
            let done = all.into_iter().filter_map(|one| one.join().expect("join"));
            done.collect()
        });
        assert_eq!(made.len(), 1, "{made:?}");
        let bytes = std::fs::read(root.join(&path)).expect("read");
        assert_eq!(bytes, made[0].as_bytes());
    }
    assert!(tree(root).iter().all(|(name, _)| !name.contains(".tmp")));
}

/// A folder on the way is put aside and a link to elsewhere takes its place,
/// at whatever moment: no document ever appears behind the link, and what is
/// there stays.
#[cfg(unix)]
#[test]
fn a_folder_that_becomes_a_link_meanwhile_leads_nowhere() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    // Elsewhere has the same folders: nothing fails by itself there.
    let deep = "a/".repeat(150);
    let outside = sandbox.world().dir("outside");
    let folders = outside.join(&deep);
    std::fs::create_dir_all(&folders).expect("outside");
    let before = tree(&outside);
    let (at, task_dir) = places(&sandbox);
    let mut refusals = 0;
    for round in 0..40 {
        let top = format!("r{round}");
        let folder = root.join(&top);
        let planted = folders.join("x.md");
        let done = AtomicBool::new(false);
        let (result, seen) = std::thread::scope(|scope| {
            let swap = scope.spawn(|| {
                while !folder.exists() && !done.load(Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
                // While the folders are made, at first; then later and later.
                std::thread::sleep(Duration::from_micros(round * 400));
                let aside = root.join(format!("aside {round}"));
                if std::fs::rename(&folder, aside).is_ok() {
                    std::os::unix::fs::symlink(&outside, &folder).expect("link");
                }
                let mut seen = false;
                while !done.load(Ordering::Relaxed) {
                    seen |= planted.exists();
                }
                seen
            });
            let result = create(&at, &task_dir, &format!("{top}/{deep}x.md"), "# A\n");
            done.store(true, Ordering::Relaxed);
            (result, swap.join().expect("join"))
        });
        assert!(!seen, "round {round}: {result:?}");
        refusals += usize::from(result.is_err());
        assert_eq!(tree(&outside), before, "round {round}: {result:?}");
    }
    assert!(refusals > 0, "no swap came in between");
}

/// The file cannot be made, or not a folder it needs: what was made until
/// then is gone again.
#[cfg(unix)]
#[test]
fn a_failed_create_leaves_no_folder_and_no_temp_file() {
    use std::os::unix::fs::PermissionsExt;
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let folder = root.join("docs");
    let mode = |mode| {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).expect("mode")
    };
    let before = tree(root);
    for path in ["docs/x.md", "docs/a/b/x.md"] {
        mode(0o555);
        let made = make(&sandbox, path, "# X\n");
        mode(0o755);
        // Root may write anywhere.
        if let Err(err) = made {
            assert_eq!(err.kind, ErrorKind::Invalid, "{}", err.message);
            assert!(err.message.contains("cannot be written to"), "{err:?}");
            assert_eq!(tree(root), before);
        }
    }
    // Folders are made, and then the path is too long for the disk.
    let long = format!("{}/x.md", vec!["y".repeat(200); 5].join("/"));
    if let Err(err) = make(&sandbox, &long, "# X\n") {
        assert!(err.message.contains("too long"), "{err:?}");
        let now: Vec<_> = tree(root)
            .into_iter()
            .filter(|(name, _)| !before.iter().any(|(old, _)| old == name))
            .collect();
        assert!(now.is_empty(), "{now:?}");
    }
}
