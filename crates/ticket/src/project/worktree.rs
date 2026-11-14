//! Linked git worktree detection for project resolution (TCK-0104).
//!
//! Resolution runs on every CLI call, so this is **file-based — never a
//! `git` subprocess**: one `stat` of `<dir>/.git` per walk-up level, and
//! only when that entry is a *file* a small read of it, one read of
//! `<gitdir>/commondir`, and a canonicalize.
//!
//! The git layout this reads (git-worktree(1), gitrepository-layout(5)):
//!
//! - a **main worktree** (or plain clone) has a `.git` *directory*;
//! - a **linked worktree** `W` has a `.git` *file* holding
//!   `gitdir: <path>` (relative paths resolve against `W`), and that
//!   gitdir (`<common>/worktrees/<name>`) holds a `commondir` file whose
//!   contents point back at the common dir (relative paths resolve against
//!   the gitdir). The **main worktree root** is the parent of the common
//!   dir when the common dir is a non-bare `…/.git`;
//! - a **submodule** also has a `.git` file, but its gitdir
//!   (`<super>/.git/modules/<name>`) has no `commondir` — not a linked
//!   worktree; resolution is unchanged for it;
//! - a worktree of a **bare** repository has no main worktree (the common
//!   dir is not named `.git`) — also treated as "not a linked worktree".
//!
//! Every failure (unreadable file, malformed `gitdir:` line, dangling
//! paths) answers "not a linked worktree": detection is advisory and must
//! never fail a command that today's walk-up would serve.

use std::fs;
use std::path::{Path, PathBuf};

/// Size cap for the `.git` file and `commondir` reads — both hold one
/// path; anything larger is not a git pointer file.
const POINTER_FILE_MAX_BYTES: u64 = 64 * 1024;

/// A linked git worktree rooted at the probed directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedWorktree {
    /// The linked worktree root — the directory holding the `.git` file.
    pub root: PathBuf,
    /// The main worktree root (the parent of the common `.git` dir),
    /// canonical.
    pub main_root: PathBuf,
}

/// `Some` when `dir` is the root of a linked git worktree of a non-bare
/// repository (see the module docs for the layout rules); `None` for no
/// `.git`, a `.git` directory, a submodule's `.git` file, a bare common
/// dir, or anything unreadable or malformed.
pub fn detect_linked_worktree(dir: &Path) -> Option<LinkedWorktree> {
    let dirs = git_dirs(dir)?;
    // A `.git` directory is a main worktree; a submodule's gitdir has no
    // `commondir`: neither is a linked worktree.
    if !dirs.linked {
        return None;
    }
    let common = dirs.commondir.canonicalize().ok()?;
    // Non-bare: the common dir is `<main worktree>/.git`. A bare common
    // dir has no main worktree to redirect to.
    if common.file_name()? != ".git" {
        return None;
    }
    let main_root = common.parent()?.to_path_buf();
    Some(LinkedWorktree {
        root: dir.to_path_buf(),
        main_root,
    })
}

/// The git directories of the checkout rooted at `dir` (TCK-0134: shared
/// by worktree detection, the mirror's `index.lock` probe and the HEAD
/// fingerprint of [`super::git_state`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GitDirs {
    /// The per-checkout git directory: `.git` itself, or a `.git` file's
    /// `gitdir:` target (where `HEAD`, `ORIG_HEAD`, `index` live).
    pub gitdir: PathBuf,
    /// The common directory (refs, `packed-refs`, objects): the gitdir
    /// itself unless `<gitdir>/commondir` points elsewhere.
    pub commondir: PathBuf,
    /// `.git` is a file AND its gitdir holds a `commondir` file — the
    /// linked-worktree shape (a submodule's `.git` file has none).
    pub linked: bool,
}

/// `Some` when `dir` holds a readable `.git` entry: a directory gives
/// gitdir = commondir = `.git`; a file gives the gitdir of its `gitdir:`
/// line (relative paths against `dir`) and the commondir from
/// `<gitdir>/commondir` (relative paths against the gitdir), or the
/// gitdir itself when there is none. File reads only, never canonical —
/// one `stat` when there is no `.git`. `None` for no `.git`, an oversized
/// or malformed pointer file, or an unreadable/empty `commondir`.
pub(crate) fn git_dirs(dir: &Path) -> Option<GitDirs> {
    let dot_git = dir.join(".git");
    // One stat per walk-up level; the common case (no `.git`) stops here.
    let meta = fs::metadata(&dot_git).ok()?;
    if meta.is_dir() {
        return Some(GitDirs {
            gitdir: dot_git.clone(),
            commondir: dot_git,
            linked: false,
        });
    }
    if !meta.is_file() || meta.len() > POINTER_FILE_MAX_BYTES {
        return None;
    }
    let pointer = fs::read_to_string(&dot_git).ok()?;
    let gitdir = absolute_against(dir, Path::new(parse_gitdir_line(&pointer)?));
    let commondir_file = gitdir.join("commondir");
    let Ok(meta) = fs::metadata(&commondir_file) else {
        // A submodule's gitdir: its own common dir.
        return Some(GitDirs {
            commondir: gitdir.clone(),
            gitdir,
            linked: false,
        });
    };
    if !meta.is_file() || meta.len() > POINTER_FILE_MAX_BYTES {
        return None;
    }
    let common = fs::read_to_string(&commondir_file).ok()?;
    let common = trim_line_end(&common);
    if common.is_empty() {
        return None;
    }
    let commondir = absolute_against(&gitdir, Path::new(common));
    Some(GitDirs {
        gitdir,
        commondir,
        linked: true,
    })
}

/// The path of a `.git` file's `gitdir: <path>` line (git's own reader
/// strips only the trailing line ending, so do we).
fn parse_gitdir_line(contents: &str) -> Option<&str> {
    let first = contents.lines().next()?;
    let path = trim_line_end(first.strip_prefix("gitdir:")?).trim_start();
    (!path.is_empty()).then_some(path)
}

/// Strip trailing `\n` / `\r` only — paths may legitimately end in spaces.
fn trim_line_end(text: &str) -> &str {
    text.trim_end_matches(['\n', '\r'])
}

/// `path` when absolute, else `base.join(path)`.
fn absolute_against(base: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fabricated main repo `<tmp>/main` (`.git/` dir) plus a linked
    /// worktree `<tmp>/wt` whose `.git` file and `commondir` use the
    /// requested path forms.
    fn fabricate(relative_gitdir: bool, relative_commondir: bool) -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let common = base.join("main/.git");
        let gitdir = common.join("worktrees/wt");
        fs::create_dir_all(&gitdir).unwrap();
        let wt = base.join("wt");
        fs::create_dir_all(&wt).unwrap();
        let gitdir_text = if relative_gitdir {
            "../main/.git/worktrees/wt".to_string()
        } else {
            gitdir.display().to_string()
        };
        fs::write(wt.join(".git"), format!("gitdir: {gitdir_text}\n")).unwrap();
        let commondir_text = if relative_commondir {
            "../..".to_string()
        } else {
            common.display().to_string()
        };
        fs::write(gitdir.join("commondir"), format!("{commondir_text}\n")).unwrap();
        (tmp, base)
    }

    #[test]
    fn linked_worktree_with_absolute_paths_resolves_the_main_root() {
        let (_tmp, base) = fabricate(false, false);
        let found = detect_linked_worktree(&base.join("wt")).expect("linked worktree");
        assert_eq!(found.root, base.join("wt"));
        assert_eq!(found.main_root, base.join("main"));
    }

    #[test]
    fn linked_worktree_with_relative_paths_resolves_the_main_root() {
        let (_tmp, base) = fabricate(true, true);
        let found = detect_linked_worktree(&base.join("wt")).expect("linked worktree");
        assert_eq!(found.main_root, base.join("main"));
        let (_tmp, base) = fabricate(true, false);
        assert_eq!(
            detect_linked_worktree(&base.join("wt")).unwrap().main_root,
            base.join("main")
        );
        let (_tmp, base) = fabricate(false, true);
        assert_eq!(
            detect_linked_worktree(&base.join("wt")).unwrap().main_root,
            base.join("main")
        );
    }

    #[test]
    fn crlf_line_endings_are_tolerated() {
        let (_tmp, base) = fabricate(true, true);
        let wt = base.join("wt");
        fs::write(wt.join(".git"), "gitdir: ../main/.git/worktrees/wt\r\n").unwrap();
        assert!(detect_linked_worktree(&wt).is_some());
    }

    #[test]
    fn submodule_git_file_without_commondir_is_not_a_worktree() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let modules = base.join("super/.git/modules/sub");
        fs::create_dir_all(&modules).unwrap();
        let sub = base.join("super/sub");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join(".git"), "gitdir: ../.git/modules/sub\n").unwrap();
        assert_eq!(detect_linked_worktree(&sub), None);
    }

    #[test]
    fn bare_common_dir_has_no_main_worktree() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let gitdir = base.join("repo.git/worktrees/wt");
        fs::create_dir_all(&gitdir).unwrap();
        fs::write(gitdir.join("commondir"), "../..\n").unwrap();
        let wt = base.join("wt");
        fs::create_dir_all(&wt).unwrap();
        fs::write(wt.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
        assert_eq!(detect_linked_worktree(&wt), None);
    }

    #[test]
    fn git_directory_and_missing_git_are_not_worktrees() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        assert_eq!(detect_linked_worktree(&base), None, "no .git");
        fs::create_dir_all(base.join(".git")).unwrap();
        assert_eq!(detect_linked_worktree(&base), None, ".git directory");
    }

    #[test]
    fn malformed_or_dangling_git_files_are_not_worktrees() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        for contents in [
            "",
            "gitdir:\n",
            "not a pointer\n",
            "gitdir: /nonexistent/elsewhere\n",
        ] {
            fs::write(base.join(".git"), contents).unwrap();
            assert_eq!(detect_linked_worktree(&base), None, "{contents:?}");
        }
        // A commondir pointing nowhere.
        let gitdir = base.join("g");
        fs::create_dir_all(&gitdir).unwrap();
        fs::write(gitdir.join("commondir"), "../missing/.git\n").unwrap();
        fs::write(base.join(".git"), "gitdir: g\n").unwrap();
        assert_eq!(detect_linked_worktree(&base), None, "dangling commondir");
    }

    #[test]
    fn git_dirs_split_gitdir_and_commondir() {
        let (_tmp, base) = fabricate(true, true);
        let dirs = git_dirs(&base.join("wt")).expect("linked dirs");
        assert!(dirs.linked);
        assert_eq!(dirs.gitdir, base.join("wt/../main/.git/worktrees/wt"));
        assert_eq!(
            dirs.commondir.canonicalize().unwrap(),
            base.join("main/.git")
        );
        let main = git_dirs(&base.join("main")).expect("main dirs");
        assert!(!main.linked);
        assert_eq!(main.gitdir, base.join("main/.git"));
        assert_eq!(main.commondir, main.gitdir);
        assert_eq!(git_dirs(&base), None, "no .git");
    }

    #[test]
    fn git_dirs_of_a_submodule_is_its_own_common_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        fs::create_dir_all(base.join("super/.git/modules/sub")).unwrap();
        let sub = base.join("super/sub");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join(".git"), "gitdir: ../.git/modules/sub\n").unwrap();
        let dirs = git_dirs(&sub).expect("submodule dirs");
        assert!(!dirs.linked);
        assert_eq!(dirs.commondir, dirs.gitdir);
    }

    #[test]
    fn gitdir_line_parsing() {
        assert_eq!(parse_gitdir_line("gitdir: /a/b\n"), Some("/a/b"));
        assert_eq!(parse_gitdir_line("gitdir:/a/b"), Some("/a/b"));
        assert_eq!(parse_gitdir_line("gitdir: a b \n"), Some("a b "));
        assert_eq!(parse_gitdir_line("gitdir: \n"), None);
        assert_eq!(parse_gitdir_line("worktree: /a\n"), None);
    }
}
