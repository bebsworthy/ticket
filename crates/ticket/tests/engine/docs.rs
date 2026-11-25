//! TCK-k59a: the project documents: what `list` names, and the one rule of
//! what `read` opens (`src/docs.rs`).

use crate::common;
use common::{commit_all, git, git_raw, require_git, Sandbox};

use std::path::Path;

use ticket::docs::{
    ignored_links, list, read, read_from, title_of, DocEntry, DocFile, Documents, DOC_MAX_BYTES,
    DOC_TEXT_MAX_BYTES,
};
use ticket::error::{ErrorKind, TicketError};
use ticket::project::config::config_path;

fn put(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("parent")).expect("folders");
    std::fs::write(file, text).expect("write");
}

#[cfg(unix)]
fn link(root: &Path, path: &str, target: impl AsRef<Path>) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("parent")).expect("folders");
    std::os::unix::fs::symlink(target, file).expect("symlink");
}

/// A git project with a few documents.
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

/// As the server asks: the canonical root and task dir.
fn places(sandbox: &Sandbox) -> (std::path::PathBuf, std::path::PathBuf) {
    let resolved = sandbox.resolved();
    (resolved.root.clone(), resolved.task_dir.clone())
}

fn entries(sandbox: &Sandbox) -> Vec<DocEntry> {
    let (root, task_dir) = places(sandbox);
    match list(&root, &task_dir).expect("list") {
        Documents::Listed(entries) => entries,
        Documents::Unavailable(reason) => panic!("unavailable: {reason}"),
    }
}

fn paths(sandbox: &Sandbox) -> Vec<String> {
    entries(sandbox).into_iter().map(|e| e.path).collect()
}

fn open(sandbox: &Sandbox, path: &str) -> Result<DocFile, TicketError> {
    let (root, task_dir) = places(sandbox);
    read(&root, &task_dir, path)
}

/// What a refusal is made of, to compare two of them.
fn refusal(sandbox: &Sandbox, path: &str) -> (ErrorKind, String, String) {
    let err = match open(sandbox, path) {
        Ok(file) => panic!("{path:?} opened: {file:?}"),
        Err(err) => err,
    };
    (err.kind, err.message, err.details.to_string())
}

#[test]
fn the_list_is_the_markdown_git_sees() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, "untracked.md", "no heading\n");
    put(root, "ignored/hidden.md", "# Hidden\n");
    put(root, "docs/tasks/TCK-0001-X/ticket.md", "# Ticket\n");
    put(root, ".ticket/notes.md", "# Runtime\n");
    put(root, "gone.md", "# Gone\n");
    commit_all(root, "gone");
    std::fs::remove_file(root.join("gone.md")).expect("rm");
    put(root, "a folder.md/note.txt", "a folder is no document\n");
    // Refused by some file systems (APFS); where it exists it is dropped.
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::OsStr::from_bytes(b"bad-\xff.md");
        let _ = std::fs::write(root.join(name), "# Not UTF-8\n");
    }

    let found = entries(&sandbox);
    let seen: Vec<(&str, Option<&str>)> = found
        .iter()
        .map(|e| (e.path.as_str(), e.title.as_deref()))
        .collect();
    assert_eq!(
        seen,
        [
            ("README.md", Some("Read me")),
            ("docs/SPEC.md", Some("Spec")),
            ("docs/plan/M0.Markdown", Some("M0")),
            ("untracked.md", None),
        ]
    );
    assert!(found.iter().all(|e| !e.excluded), "{found:?}");
    assert_eq!(found[0].size, "# Read me\n".len() as u64);
    // The list and a read of the same file agree on the stamp.
    assert_eq!(
        open(&sandbox, "README.md").expect("read").stamp,
        found[0].stamp
    );
}

#[test]
fn a_change_on_disk_moves_the_stamp() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let before = entries(&sandbox);
    put(sandbox.root(), "docs/SPEC.md", "# Spec, longer\n");
    let after = entries(&sandbox);
    assert_eq!(before[0], after[0]);
    assert_ne!(before[1].stamp, after[1].stamp);
    assert_eq!(after[1].title.as_deref(), Some("Spec, longer"));
}

#[test]
fn a_conflicted_document_is_listed_once() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    git(root, &["checkout", "-q", "-b", "other"]);
    put(root, "README.md", "# Theirs\n");
    commit_all(root, "theirs");
    git(root, &["checkout", "-q", "main"]);
    put(root, "README.md", "# Ours\n");
    commit_all(root, "ours");
    assert!(!git_raw(root, &["merge", "-q", "other"]).status.success());
    assert!(git(root, &["ls-files", "-u"]).contains("README.md"));
    assert_eq!(
        paths(&sandbox),
        ["README.md", "docs/SPEC.md", "docs/plan/M0.Markdown"]
    );
    let text = open(&sandbox, "README.md").expect("read").bytes;
    assert!(String::from_utf8_lossy(&text).contains("<<<<<<<"));
}

#[test]
fn submodules_and_nested_repositories_are_not_the_projects() {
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
            "vendor.md",
        ],
    );
    commit_all(root, "submodule");
    let nested = root.join("nested");
    std::fs::create_dir_all(&nested).expect("nested");
    git(&nested, &["init", "-q", "-b", "main"]);
    put(root, "nested/own.md", "# Own\n");
    commit_all(&nested, "own");
    #[cfg(unix)]
    {
        // Links that lead into them are not listed, and break no listing.
        link(root, "to-sub.md", "vendor.md/lib.md");
        link(root, "to-nested.md", "nested/own.md");
        link(root, "to-spec.md", "docs/SPEC.md");
    }
    let mut want = vec!["README.md", "docs/SPEC.md", "docs/plan/M0.Markdown"];
    if cfg!(unix) {
        want.push("to-spec.md");
    }
    assert_eq!(paths(&sandbox), want);
    let no = refusal(&sandbox, "nope.md");
    for path in ["vendor.md", "vendor.md/lib.md", "nested", "nested/own.md"] {
        assert_eq!(refusal(&sandbox, path), no, "{path}");
    }
    if cfg!(unix) {
        for path in ["to-sub.md", "to-nested.md"] {
            assert_eq!(refusal(&sandbox, path), no, "{path}");
        }
    }
}

#[test]
fn a_project_in_a_subdirectory_lists_what_is_below_it() {
    if !require_git() {
        return;
    }
    let world = common::world::World::new();
    let repo = world.dir("repo");
    git(&repo, &["init", "-q", "-b", "main"]);
    put(&repo, ".gitignore", ".ticket/\n");
    put(&repo, "top.md", "# Top\n");
    put(&repo, "app/inner.md", "# Inner\n");
    let sandbox = Sandbox::builder().in_world(world).at("repo/app").build();
    commit_all(&repo, "seed");
    assert_eq!(paths(&sandbox), ["inner.md"]);
    assert_eq!(
        open(&sandbox, "inner.md").expect("read").bytes,
        b"# Inner\n"
    );
    let no = refusal(&sandbox, "nope.md");
    assert_eq!(refusal(&sandbox, "../top.md"), no);
    assert_eq!(refusal(&sandbox, "top.md"), no);
    assert_eq!(refusal(&sandbox, "app/inner.md"), no);
}

#[test]
fn exclude_hides_from_the_tree_and_still_opens() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, "docs/plan/deep/x.md", "# X\n");
    put(root, "docs/planets.md", "# Planets\n");
    let config = config_path(root);
    let before = std::fs::read_to_string(&config).expect("config");
    let exclude = |patterns: &str| {
        let text = format!("{before}\n[docs]\nexclude = {patterns}\n");
        std::fs::write(&config, text).expect("config");
    };
    let hidden = || -> Vec<String> {
        let found = entries(&sandbox).into_iter();
        found.filter(|e| e.excluded).map(|e| e.path).collect()
    };
    assert!(hidden().is_empty());
    // A folder, with or without the slash; a glob; the same file read anew.
    for folder in [r#"["docs/plan"]"#, r#"["docs/plan/"]"#] {
        exclude(folder);
        assert_eq!(hidden(), ["docs/plan/M0.Markdown", "docs/plan/deep/x.md"]);
    }
    exclude(r#"["**/S*.md", "README.md"]"#);
    assert_eq!(hidden(), ["README.md", "docs/SPEC.md"]);
    assert!(open(&sandbox, "docs/SPEC.md").is_ok());
    exclude("[]");
    assert!(hidden().is_empty());

    // A pattern git refuses is named, and only that one.
    let (canon, task_dir) = places(&sandbox);
    for bad in ["../elsewhere", "/etc", ""] {
        exclude(&format!(r#"["docs/plan", {bad:?}]"#));
        let err = list(&canon, &task_dir).expect_err("refused");
        assert_eq!(err.kind, ErrorKind::Invalid, "{bad}");
        assert!(
            err.message.contains(&format!("{bad:?} is not a pattern")),
            "{}",
            err.message
        );
    }
}

#[test]
fn without_git_there_is_no_list_and_no_file() {
    let sandbox = Sandbox::new();
    put(sandbox.root(), "README.md", "# Read me\n");
    let (root, task_dir) = places(&sandbox);
    assert_eq!(
        list(&root, &task_dir).expect("list"),
        Documents::Unavailable("this project is not in a git repository".into())
    );
    assert_eq!(refusal(&sandbox, "README.md"), refusal(&sandbox, "nope.md"));
}

#[test]
fn a_visible_file_opens_whatever_its_kind() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let file = open(&sandbox, "src/lib.rs").expect("read");
    assert_eq!(file.name(), "lib.rs");
    assert_eq!(file.path, "src/lib.rs");
    assert_eq!(file.bytes, b"fn main() {}\n");
    // Pathspec magic in a name is a name.
    put(sandbox.root(), "[a]*.md", "# Magic\n");
    put(sandbox.root(), "a.md", "# A\n");
    assert_eq!(open(&sandbox, "[a]*.md").expect("read").bytes, b"# Magic\n");
    let no = refusal(&sandbox, "nope.md");
    for path in ["[a].md", ":(icase)readme.md", "*.md", ":/README.md"] {
        assert_eq!(refusal(&sandbox, path), no, "{path}");
    }
}

/// Every refusal is the same one, whether or not the file exists.
#[test]
fn the_path_rule_refuses_alike() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, ".env", "SECRET=1\n");
    put(root, "ignored/hidden.md", "# Hidden\n");
    put(root, "docs/tasks/TCK-0001-X/ticket.md", "# Ticket\n");
    // Visible to git, and refused all the same.
    git(root, &["add", "-f", ".ticket/config.toml"]);
    git(root, &["add", "-f", "docs/tasks/TCK-0001-X/ticket.md"]);
    put(root, "vendor/note.txt", "x\n");
    git(&root.join("vendor"), &["init", "-q", "-b", "main"]);
    let outside = sandbox.world().dir("outside");
    put(&outside, "secret.md", "# Outside\n");
    let absolute = root.join("README.md");

    let no = refusal(&sandbox, "nope.md");
    assert_eq!(no.0, ErrorKind::NotFound);
    let mut asked: Vec<String> = [
        "",
        ".",
        "..",
        "/",
        "../outside/secret.md",
        "docs/../README.md",
        "docs/./SPEC.md",
        "./README.md",
        "docs//SPEC.md",
        "README.md/",
        "docs\\SPEC.md",
        "README.md\0",
        "README.md\0.png",
        "%2e%2e/outside/secret.md",
        "..%2foutside/secret.md",
        ".git",
        ".git/config",
        ".GIT/config",
        "vendor/.git/config",
        ".ticket/config.toml",
        ".Ticket/config.toml",
        ".ticket/ticket.db",
        "docs/tasks",
        "docs/tasks/TCK-0001-X/ticket.md",
        "docs/Tasks/TCK-0001-X/ticket.md",
        ".env",
        "ignored/hidden.md",
        "Ignored/hidden.md",
        "ignored",
        "readme.md",
        "Docs/SPEC.md",
        "docs",
        "docs/plan",
        "--help",
        "-z",
        "README.md README.md",
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    asked.push(absolute.to_str().expect("utf8").to_string());
    // Whatever git believes about the file system's cases.
    for ignorecase in ["true", "false"] {
        git(root, &["config", "core.ignorecase", ignorecase]);
        for path in &asked {
            assert_eq!(refusal(&sandbox, path), no, "{path:?} ({ignorecase})");
        }
    }
}

#[cfg(unix)]
#[test]
fn a_symlink_opens_only_what_its_target_may() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, ".env", "SECRET=1\n");
    put(root, "ignored/hidden.md", "# Hidden\n");
    put(root, "docs/tasks/TCK-0001-X/ticket.md", "# Ticket\n");
    git(root, &["add", "-f", "docs/tasks/TCK-0001-X/ticket.md"]);
    let outside = sandbox.world().dir("outside");
    put(&outside, "secret.md", "# Outside\n");
    link(root, "to-outside.md", outside.join("secret.md"));
    link(root, "to-env.md", ".env");
    link(root, "to-ignored.md", "ignored/hidden.md");
    link(root, "to-task.md", "docs/tasks/TCK-0001-X/ticket.md");
    link(root, "to-config.md", ".ticket/config.toml");
    link(root, "to-git.md", ".git/config");
    link(root, "to-folder.md", "docs");
    link(root, "to-nothing.md", "nowhere.md");
    link(root, "to-itself.md", "to-itself.md");
    link(root, "to-spec.md", "docs/SPEC.md");
    link(root, "to-source.md", "src/lib.rs");
    link(root, "to-link.md", "to-spec.md");
    link(root, "by-folder", "docs");
    link(root, "docs/inner.md", "SPEC.md");
    commit_all(root, "links");

    let no = refusal(&sandbox, "nope.md");
    for path in [
        "to-outside.md",
        "to-env.md",
        "to-ignored.md",
        "to-task.md",
        "to-config.md",
        "to-git.md",
        "to-folder.md",
        "to-nothing.md",
        "to-itself.md",
        // Behind a link to a folder: git does not list what is in there.
        "by-folder",
        "by-folder/SPEC.md",
        "Docs/inner.md",
    ] {
        assert_eq!(refusal(&sandbox, path), no, "{path}");
    }
    assert_eq!(
        open(&sandbox, "docs/inner.md").expect("read").bytes,
        b"# Spec\n"
    );
    assert_eq!(
        open(&sandbox, "to-spec.md").expect("read").bytes,
        b"# Spec\n"
    );
    assert_eq!(
        open(&sandbox, "to-link.md").expect("read").bytes,
        b"# Spec\n"
    );
    assert!(open(&sandbox, "to-source.md").is_ok());
    // The list agrees: it names what opens.
    assert_eq!(
        paths(&sandbox),
        [
            "README.md",
            "docs/SPEC.md",
            "docs/inner.md",
            "docs/plan/M0.Markdown",
            "to-link.md",
            "to-source.md",
            "to-spec.md",
        ]
    );

    // A tracked folder that became a link to outside: git still lists the
    // files it had.
    std::fs::rename(root.join("docs/plan"), root.join("docs/kept")).expect("mv");
    put(&outside, "M0.Markdown", "# Outside\n");
    link(root, "docs/plan", &outside);
    assert!(git(root, &["ls-files"]).contains("docs/plan/M0.Markdown"));
    assert_eq!(refusal(&sandbox, "docs/plan/M0.Markdown"), no);
    assert!(!paths(&sandbox).contains(&"docs/plan/M0.Markdown".to_string()));
}

#[cfg(unix)]
#[test]
fn a_tracked_file_replaced_by_a_pipe_is_refused_and_not_waited_for() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    std::fs::remove_file(root.join("README.md")).expect("rm");
    let made = sandbox
        .world()
        .command("mkfifo")
        .arg(root.join("README.md"))
        .status();
    assert!(made.expect("mkfifo").success());
    assert_eq!(refusal(&sandbox, "README.md"), refusal(&sandbox, "nope.md"));
    assert_eq!(paths(&sandbox), ["docs/SPEC.md", "docs/plan/M0.Markdown"]);
}

/// macOS stores a name in the Unicode form it got; git lists the composed
/// one.
#[test]
fn a_name_in_either_unicode_form_opens_as_listed() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    put(sandbox.root(), "cafe\u{301}.md", "# Decomposed\n");
    put(sandbox.root(), "na\u{ef}f.md", "# Composed\n");
    let found = entries(&sandbox);
    assert_eq!(found.len(), 5, "{found:?}");
    for entry in found {
        assert!(open(&sandbox, &entry.path).is_ok(), "{entry:?}");
    }
}

#[test]
fn a_file_over_16_mib_is_refused_with_its_own_message() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let write = |len: usize| {
        let file = std::fs::File::create(root.join("big.md")).expect("create");
        file.set_len(len as u64).expect("len");
    };
    write(DOC_MAX_BYTES);
    assert_eq!(
        open(&sandbox, "big.md").expect("at the cap").bytes.len(),
        DOC_MAX_BYTES
    );
    write(DOC_MAX_BYTES + 1);
    let err = open(&sandbox, "big.md").expect_err("over");
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message.contains("big.md is over the 16"),
        "{}",
        err.message
    );
}

#[test]
fn the_title_is_the_first_heading() {
    for (text, want) in [
        ("# Title\n", Some("Title")),
        ("\u{feff}# Title\r\n", Some("Title")),
        ("intro\n\n   #   Title ##\n", Some("Title")),
        ("# C#\n", Some("C#")),
        ("## Two\n# One\n", Some("One")),
        ("#No space\n", None),
        ("#\n\n# \n", None),
        ("# ##\n# Real\n", Some("Real")),
        ("    # code\n# Real\n", Some("Real")),
        ("```sh\n# comment\n```\n# Real\n", Some("Real")),
        ("~~~\n```\n# no\n~~~\n# Real\n", Some("Real")),
        ("````\n```\n# no\n````\n# Real\n", Some("Real")),
        ("```\n# never closed\n", None),
        ("``` a`b\n# Real\n", Some("Real")),
        ("---\n# yaml comment\ntitle: x\n---\n# Real\n", Some("Real")),
        ("---\n# Real\n", Some("Real")),
        ("", None),
    ] {
        assert_eq!(title_of(text.as_bytes()).as_deref(), want, "{text:?}");
    }
    let late = format!("{}\n# Late\n", "x".repeat(9000));
    assert_eq!(title_of(late.as_bytes()), None);
}

// --- git-ignored files a document links to (TCK-tgxb) ------------------------

fn open_from(sandbox: &Sandbox, path: &str, from: &str) -> Result<DocFile, TicketError> {
    let (root, task_dir) = places(sandbox);
    read_from(&root, &task_dir, path, Some(from))
}

fn refusal_from(sandbox: &Sandbox, path: &str, from: &str) -> (ErrorKind, String, String) {
    let err = match open_from(sandbox, path, from) {
        Ok(file) => panic!("{path:?} from {from:?} opened: {file:?}"),
        Err(err) => err,
    };
    (err.kind, err.message, err.details.to_string())
}

/// What `doc` opens of what git ignores.
fn opens(sandbox: &Sandbox, doc: &str) -> Vec<String> {
    let (root, task_dir) = places(sandbox);
    let file = open(sandbox, doc).expect("document");
    ignored_links(&root, &task_dir, &file)
}

#[test]
fn an_ignored_file_opens_from_a_document_that_links_to_it() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(
        root,
        ".gitignore",
        "/.ticket/\n.env\nignored/\n*.log\n*.log:7\n",
    );
    for (path, text) in [
        ("docs/ignored/a b.png", "png"),
        ("docs/ignored/na\u{ef}f.png", "na\u{ef}f"),
        ("docs/ignored/hidden.md", "# Hidden\n\n[on](next.log)\n"),
        ("docs/ignored/next.log", "next"),
        ("docs/run.log", "log"),
        ("docs/odd.log:7", "a name with a line"),
        ("docs/unlinked.log", "unlinked"),
        ("ignored/note.txt", "note"),
        (".env", "SECRET=1\n"),
    ] {
        put(root, path, text);
    }
    // Uncommitted, as it is on disk now.
    put(
        root,
        "docs/report.md",
        "# Report\n\n![a](ignored/a%20b.png) ![n](ignored/na\u{ef}f.png) [h](ignored/hidden.md#x)\n\
         [log](./run.log:12-20) [odd](./odd.log:7) [note][n] [env](../.env) `[no](unlinked.log)`\n\
         [spec](SPEC.md) [source](../src/lib.rs) [gone](gone.log) [folder](ignored/) \n\n\
         ```\n[no](unlinked.log)\n```\n\n[n]: /ignored/note.txt\n",
    );
    let want = [
        (".env", "SECRET=1\n"),
        ("docs/ignored/a b.png", "png"),
        ("docs/ignored/hidden.md", "# Hidden\n\n[on](next.log)\n"),
        ("docs/ignored/na\u{ef}f.png", "na\u{ef}f"),
        ("docs/odd.log:7", "a name with a line"),
        ("docs/run.log", "log"),
        ("ignored/note.txt", "note"),
    ];
    for (path, text) in want {
        let file = open_from(&sandbox, path, "docs/report.md").expect(path);
        assert_eq!(
            (file.path.as_str(), file.bytes.as_slice()),
            (path, text.as_bytes())
        );
        assert_eq!(file.linked_from.as_deref(), Some("docs/report.md"));
    }
    assert_eq!(
        opens(&sandbox, "docs/report.md"),
        want.map(|(path, _)| path)
    );
    assert!(opens(&sandbox, "README.md").is_empty());

    // Without the document, as ever; what is seen opens as ever with it.
    let no = refusal(&sandbox, "nope.md");
    for (path, _) in want {
        assert_eq!(refusal(&sandbox, path), no, "{path}");
    }
    for from in ["docs/report.md", "nope.md", "", "../x.md", "\0"] {
        let file = open_from(&sandbox, "docs/SPEC.md", from).expect("seen");
        assert_eq!(file.linked_from, None, "{from:?}");
    }

    // Not linked, linked in code alone, linked by another document alone;
    // missing, a folder, another case.
    for path in [
        "docs/unlinked.log",
        "docs/ignored/next.log",
        "docs/gone.log",
        "docs/ignored",
        "docs/ignored/",
        "docs/Ignored/hidden.md",
        "docs/RUN.log",
        "docs/nope.md",
    ] {
        assert_eq!(refusal_from(&sandbox, path, "docs/report.md"), no, "{path}");
    }
    assert_eq!(refusal_from(&sandbox, "docs/run.log", "README.md"), no);
    // The link is gone: so is the file.
    put(root, "docs/report.md", "# Report\n");
    assert_eq!(refusal_from(&sandbox, "docs/run.log", "docs/report.md"), no);
    assert!(opens(&sandbox, "docs/report.md").is_empty());
}

#[test]
fn only_a_rendered_document_git_sees_opens_an_ignored_file() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let link = "[x](/ignored/x.txt)\n";
    put(root, "ignored/x.txt", "x");
    put(root, "good.md", link);
    put(root, "good.MARKDOWN", link);
    put(root, "ignored/own.md", link);
    put(root, "by-ignored.md", "[own](ignored/own.md)\n");
    put(root, "notes.txt", link);
    put(root, "folder.md/inner.txt", "x");
    put(root, ".ticket/x.md", link);
    put(root, "docs/tasks/TCK-0001-X/ticket.md", link);
    git(root, &["add", "-f", "docs/tasks/TCK-0001-X/ticket.md"]);
    std::fs::write(root.join("latin.md"), b"[x](/ignored/x.txt) caf\xe9\n").expect("write");
    // At 1 MiB it is rendered, one byte over it is not.
    let filled = |len: usize| format!("{link}{}", "a".repeat(len - link.len()));
    put(root, "full.md", &filled(DOC_TEXT_MAX_BYTES));
    put(root, "over.md", &filled(DOC_TEXT_MAX_BYTES + 1));

    for from in ["good.md", "good.MARKDOWN", "full.md"] {
        assert!(open_from(&sandbox, "ignored/x.txt", from).is_ok(), "{from}");
        assert_eq!(opens(&sandbox, from), ["ignored/x.txt"], "{from}");
    }
    // `[docs] exclude` is no access control here either.
    let config = config_path(root);
    let text = std::fs::read_to_string(&config).expect("config");
    std::fs::write(
        &config,
        format!("{text}\n[docs]\nexclude = [\"good.md\"]\n"),
    )
    .expect("write");
    assert!(open_from(&sandbox, "ignored/x.txt", "good.md").is_ok());

    let no = refusal(&sandbox, "nope.md");
    assert!(open_from(&sandbox, "ignored/own.md", "by-ignored.md").is_ok());
    for from in [
        "",
        "nope.md",
        "ignored/own.md",
        "by-ignored.md",
        "notes.txt",
        "folder.md",
        ".ticket/x.md",
        "docs/tasks/TCK-0001-X/ticket.md",
        "latin.md",
        "over.md",
        "Good.md",
        "./good.md",
        "/good.md",
        "docs/../good.md",
        "good.md\0",
        "../good.md",
    ] {
        assert_eq!(
            refusal_from(&sandbox, "ignored/x.txt", from),
            no,
            "{from:?}"
        );
    }
    for doc in ["notes.txt", "latin.md", "over.md"] {
        assert!(opens(&sandbox, doc).is_empty(), "{doc}");
    }
    let (canon, task_dir) = places(&sandbox);
    let own = open_from(&sandbox, "ignored/own.md", "by-ignored.md").expect("own");
    assert!(ignored_links(&canon, &task_dir, &own).is_empty());
}

#[test]
fn a_link_opens_nothing_else_the_path_rule_refuses() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(
        root,
        ".gitignore",
        "/.ticket/\n/ignored/\n/docs/tasks/\n/nested/\n*.log\n",
    );
    put(root, ".ticket/own.txt", "own");
    put(root, "docs/tasks/TCK-0001-X/ticket.md", "# Ticket\n");
    put(root, "ignored/.git/config", "x");
    put(root, "nested/own.txt", "own");
    git(&root.join("nested"), &["init", "-q", "-b", "main"]);
    put(root, "nested2/ignored/own.txt", "own");
    git(&root.join("nested2"), &["init", "-q", "-b", "main"]);
    let outside = sandbox.world().dir("outside");
    put(&outside, "secret.txt", "outside");
    let refused = [
        ".git/config",
        ".GIT/config",
        "ignored/.git/config",
        ".ticket/config.toml",
        ".Ticket/config.toml",
        ".ticket/own.txt",
        ".ticket/ticket.db",
        "docs/tasks/TCK-0001-X/ticket.md",
        "docs/Tasks/TCK-0001-X/ticket.md",
        "../outside/secret.txt",
        "ignored/../../outside/secret.txt",
        "ignored",
        "nested",
        "nested/own.txt",
        "nested2/ignored/own.txt",
        "readme.md",
        "ignored/back\\slash.txt",
        "ignored/x\0.txt",
        "*",
        ":/ignored/x.txt",
    ];
    let mut links: Vec<String> = refused
        .iter()
        .map(|path| format!("[x](</{path}>)\n"))
        .collect();
    links.push(format!("[x]({})\n", outside.join("secret.txt").display()));
    links.push("[x](../outside/secret.txt) [x](%2e%2e/outside/secret.txt)\n".into());
    // A null in a link is an escape.
    let all = links.concat().replace('\0', "%00");
    put(root, "all.md", &all);
    let no = refusal(&sandbox, "nope.md");
    for path in refused {
        assert_eq!(refusal_from(&sandbox, path, "all.md"), no, "{path:?}");
    }
    let absolute = outside.join("secret.txt");
    let absolute = absolute.to_str().expect("utf8");
    assert_eq!(refusal_from(&sandbox, absolute, "all.md"), no);
    assert!(opens(&sandbox, "all.md").is_empty());

    // Where git believes another case is the same file.
    put(root, "ignored/x.txt", "x");
    put(
        root,
        "cases.md",
        "[x](Ignored/x.txt) [y](ignored/X.txt) [z](Docs/run.log)\n",
    );
    for ignorecase in ["true", "false"] {
        git(root, &["config", "core.ignorecase", ignorecase]);
        for path in [
            "Ignored/x.txt",
            "ignored/X.txt",
            "ignored/x.txt",
            "Docs/run.log",
        ] {
            assert_eq!(refusal_from(&sandbox, path, "cases.md"), no, "{path}");
        }
        assert!(opens(&sandbox, "cases.md").is_empty());
    }
}

#[cfg(unix)]
#[test]
fn a_symlink_needs_a_link_to_its_ignored_target_too() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, "ignored/x.txt", "x");
    put(root, "docs/tasks/TCK-0001-X/a.txt", "a");
    let outside = sandbox.world().dir("outside");
    put(&outside, "secret.txt", "outside");
    link(root, "to-x.txt", "ignored/x.txt");
    link(root, "ignored/to-x.txt", "x.txt");
    link(root, "ignored/to-readme.md", "../README.md");
    link(root, "ignored/to-outside.txt", outside.join("secret.txt"));
    link(root, "ignored/to-config.txt", "../.ticket/config.toml");
    link(root, "ignored/to-git.txt", "../.git/config");
    link(
        root,
        "ignored/to-task.txt",
        "../docs/tasks/TCK-0001-X/a.txt",
    );
    link(root, "ignored/by-folder", "../docs");
    link(root, "by-ignored", "ignored");
    link(root, "from-ignored.md", "ignored/doc.md");
    put(root, "ignored/doc.md", "[x](ignored/x.txt)\n");
    put(
        root,
        "links.md",
        "[a](to-x.txt) [b](ignored/to-x.txt) [c](ignored/to-readme.md) \
         [d](ignored/to-outside.txt) [e](ignored/to-config.txt) [f](ignored/to-git.txt) \
         [g](ignored/to-task.txt) [h](ignored/by-folder/SPEC.md) [i](by-ignored/x.txt)\n",
    );
    put(
        root,
        "target.md",
        "[a](to-x.txt) [b](ignored/to-x.txt) [x](ignored/x.txt)\n",
    );

    let no = refusal(&sandbox, "nope.md");
    for path in [
        "to-x.txt",
        "ignored/to-x.txt",
        "ignored/x.txt",
        "ignored/to-outside.txt",
        "ignored/to-config.txt",
        "ignored/to-git.txt",
        "ignored/to-task.txt",
        "ignored/by-folder/SPEC.md",
        "by-ignored/x.txt",
        "by-ignored",
    ] {
        assert_eq!(refusal_from(&sandbox, path, "links.md"), no, "{path}");
    }
    // An ignored link to what git sees.
    let seen = open_from(&sandbox, "ignored/to-readme.md", "links.md").expect("seen");
    assert_eq!(seen.bytes, b"# Read me\n");
    assert_eq!(opens(&sandbox, "links.md"), ["ignored/to-readme.md"]);

    let all = ["ignored/to-x.txt", "ignored/x.txt", "to-x.txt"];
    for path in all {
        assert_eq!(
            open_from(&sandbox, path, "target.md").expect(path).bytes,
            b"x"
        );
    }
    assert_eq!(opens(&sandbox, "target.md"), all);
    // A document that is a link to an ignored one is none.
    assert_eq!(
        refusal_from(&sandbox, "ignored/x.txt", "from-ignored.md"),
        no
    );
}

/// Git has no names for what is in there.
#[test]
fn a_link_into_a_submodule_does_not_close_the_others() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let lib = sandbox.world().dir("lib");
    git(&lib, &["init", "-q", "-b", "main"]);
    put(&lib, "lib.txt", "lib");
    commit_all(&lib, "lib");
    let lib = lib.to_str().expect("utf8");
    let add = [
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        lib,
        "vendor",
    ];
    git(root, &add);
    put(root, "ignored/x.txt", "x");
    put(
        root,
        "links.md",
        "[a](vendor/lib.txt) [b](ignored/x.txt) [c](vendor/x.txt)\n",
    );
    assert_eq!(opens(&sandbox, "links.md"), ["ignored/x.txt"]);
    let no = refusal(&sandbox, "nope.md");
    for path in ["vendor/lib.txt", "vendor/x.txt", "vendor"] {
        assert_eq!(refusal_from(&sandbox, path, "links.md"), no, "{path}");
    }
}

/// More paths than one argument list takes, and the name in the Unicode form
/// the disk may have.
#[test]
fn every_ignored_link_of_a_long_document_is_named() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    let folder = format!("ignored/{}", "long/".repeat(40));
    std::fs::create_dir_all(root.join(&folder)).expect("folders");
    let want: Vec<String> = (0..700).map(|i| format!("{folder}{i:03}.png")).collect();
    for path in &want {
        std::fs::write(root.join(path), "x").expect("write");
    }
    assert!(want.iter().map(String::len).sum::<usize>() > 128 * 1024);
    let images = want.iter().map(|path| format!("![x](<{path}>)\n"));
    put(root, "links.md", &images.collect::<String>());
    assert_eq!(opens(&sandbox, "links.md"), want);
    // Git composes a name on macOS, and then that is its path.
    put(root, "ignored/cafe\u{301}.png", "x");
    put(root, "composed.md", "![x](ignored/caf\u{e9}.png)\n");
    let opened = open_from(&sandbox, "ignored/caf\u{e9}.png", "composed.md").is_ok();
    assert_eq!(!opens(&sandbox, "composed.md").is_empty(), opened);
    if cfg!(target_os = "macos") {
        assert!(opened);
    }
}

#[test]
fn an_ignored_file_over_16_mib_is_refused_with_its_own_message() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, "links.md", "[big](ignored/big.bin)\n");
    put(root, "ignored/big.bin", "");
    let file = std::fs::File::create(root.join("ignored/big.bin")).expect("create");
    file.set_len(DOC_MAX_BYTES as u64 + 1).expect("len");
    let err = open_from(&sandbox, "ignored/big.bin", "links.md").expect_err("over");
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("is over the 16"), "{}", err.message);
    // Not linked, its size is not told.
    assert_eq!(
        refusal_from(&sandbox, "ignored/big.bin", "README.md"),
        refusal(&sandbox, "nope.md")
    );
}

/// Reading alone: an ignored file is not listed, written, created over or
/// commented on.
#[test]
fn an_ignored_file_a_document_links_to_is_only_read() {
    if !require_git() {
        return;
    }
    let sandbox = project();
    let root = sandbox.root();
    put(root, "ignored/hidden.md", "# Hidden\n");
    put(root, "links.md", "[h](ignored/hidden.md)\n");
    let file = open_from(&sandbox, "ignored/hidden.md", "links.md").expect("read");
    assert!(!paths(&sandbox).contains(&"ignored/hidden.md".to_string()));
    assert_eq!(
        refusal(&sandbox, "ignored/hidden.md"),
        refusal(&sandbox, "nope.md")
    );
    let (canon, task_dir) = places(&sandbox);
    let hash = ticket::hashes::file_hash(&file.bytes);
    let write = ticket::docs::write(&canon, &task_dir, "ignored/hidden.md", &hash, "# X\n");
    assert_eq!(write.expect_err("write").kind, ErrorKind::NotFound);
    let create = ticket::docs::create(&canon, &task_dir, "ignored/hidden.md", "# X\n");
    assert_eq!(create.expect_err("create").kind, ErrorKind::Invalid);
    assert_eq!(
        std::fs::read(root.join("ignored/hidden.md")).expect("kept"),
        b"# Hidden\n"
    );
}

#[test]
fn without_git_a_link_opens_nothing() {
    let sandbox = Sandbox::new();
    put(sandbox.root(), "links.md", "[x](x.txt)\n");
    put(sandbox.root(), "x.txt", "x");
    assert_eq!(
        refusal_from(&sandbox, "x.txt", "links.md"),
        refusal(&sandbox, "nope.md")
    );
    let (root, task_dir) = places(&sandbox);
    let file = DocFile {
        path: "links.md".into(),
        stamp: String::new(),
        bytes: b"[x](x.txt)\n".to_vec(),
        edit_refused: None,
        linked_from: None,
    };
    assert!(ignored_links(&root, &task_dir, &file).is_empty());
}
