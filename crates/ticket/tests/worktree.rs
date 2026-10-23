//! TCK-0104 resolution-level tests (in-process, no `git` needed): linked
//! git worktrees are fabricated on disk — a `.git` FILE with a `gitdir:`
//! line whose gitdir holds a `commondir` file pointing back at the main
//! checkout's `.git/` — and resolved through the injectable core
//! (`resolve_with` / `resolve_with_mode`). Real `git worktree add`
//! end-to-end coverage through the binary lives in `worktree_cli.rs`.
//!
//! Hermeticity: every path is a tempdir; no process-global state (env,
//! CWD) is read or mutated — the worktree mode is injected.

use std::fs;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use ticket::error::ErrorKind;
use ticket::project::config::{write_config_new, ProjectConfig};
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, resolve_with_mode, WorktreeMode};

struct World {
    _tmp: TempDir,
    base: PathBuf,
    registry: Registry,
}

impl World {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let registry = Registry::at(base.join("projects.toml")).unwrap();
        Self {
            _tmp: tmp,
            base,
            registry,
        }
    }

    /// A main checkout at `<base>/<rel>` (a `.git/` directory).
    fn main_repo(&self, rel: &str) -> PathBuf {
        let main = self.base.join(rel);
        fs::create_dir_all(main.join(".git/worktrees")).unwrap();
        main
    }

    /// A linked worktree of `main` at `<base>/<rel>` (relative `gitdir:`
    /// and `commondir`, the shape `git worktree add` writes for
    /// relative-path setups).
    fn worktree(&self, main: &Path, rel: &str) -> PathBuf {
        let wt = self.base.join(rel);
        fs::create_dir_all(&wt).unwrap();
        let name = wt.file_name().unwrap().to_string_lossy().into_owned();
        let gitdir = main.join(".git/worktrees").join(&name);
        fs::create_dir_all(&gitdir).unwrap();
        fs::write(gitdir.join("commondir"), "../..\n").unwrap();
        fs::write(wt.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
        wt
    }
}

fn config(root: &Path, shortcode: &str) {
    write_config_new(root, &ProjectConfig::new(shortcode, "docs/tasks", root)).unwrap();
}

#[test]
fn sibling_worktree_redirects_to_the_main_checkout() {
    let w = World::new();
    let main = w.main_repo("main");
    config(&main, "KITE");
    let wt = w.worktree(&main, "wt");
    config(&wt, "KITE");
    fs::create_dir_all(wt.join("src/deep")).unwrap();

    let resolved = resolve_with(None, &wt.join("src/deep"), &w.registry).unwrap();
    assert_eq!(resolved.shortcode, "KITE");
    assert_eq!(resolved.root, main);
    assert_eq!(resolved.task_dir, main.join("docs/tasks"));
    assert_eq!(resolved.via_worktree.as_deref(), Some(wt.as_path()));
    assert!(
        main.join(".ticket/ticket.db").is_file(),
        "M's database opened"
    );
    assert!(!wt.join(".ticket/ticket.db").exists(), "W's never created");
}

#[test]
fn worktree_without_its_own_config_redirects_too() {
    let w = World::new();
    let main = w.main_repo("main");
    config(&main, "KITE");
    let wt = w.worktree(&main, "wt");
    let resolved = resolve_with(None, &wt, &w.registry).unwrap();
    assert_eq!(resolved.root, main);
    assert!(!wt.join(".ticket").exists());
}

#[test]
fn main_checkout_resolution_is_unchanged() {
    let w = World::new();
    let main = w.main_repo("main");
    config(&main, "KITE");
    w.worktree(&main, "wt");
    let resolved = resolve_with(None, &main, &w.registry).unwrap();
    assert_eq!(resolved.root, main);
    assert_eq!(resolved.via_worktree, None);
}

#[test]
fn different_shortcode_in_the_worktree_is_its_own_project() {
    let w = World::new();
    let main = w.main_repo("main");
    config(&main, "KITE");
    let wt = w.worktree(&main, "wt");
    config(&wt, "OTHER");
    let resolved = resolve_with(None, &wt, &w.registry).unwrap();
    assert_eq!(resolved.shortcode, "OTHER");
    assert_eq!(resolved.root, wt);
    assert_eq!(resolved.via_worktree, None);
}

#[test]
fn main_checkout_without_config_falls_back_to_the_worktree_config() {
    let w = World::new();
    let main = w.main_repo("main");
    let wt = w.worktree(&main, "wt");
    config(&wt, "KITE");
    let resolved = resolve_with(None, &wt, &w.registry).unwrap();
    assert_eq!(resolved.root, wt);
    assert_eq!(resolved.via_worktree, None);
}

#[test]
fn local_mode_keeps_the_per_worktree_project() {
    let w = World::new();
    let main = w.main_repo("main");
    config(&main, "KITE");
    let wt = w.worktree(&main, "wt");
    config(&wt, "KITE");
    let resolved = resolve_with_mode(None, &wt, &w.registry, &WorktreeMode::Local).unwrap();
    assert_eq!(resolved.root, wt);
    assert_eq!(resolved.via_worktree, None);
    assert!(wt.join(".ticket/ticket.db").is_file());

    // Local mode never redirects — and never climbs past W either.
    let bare_wt = w.worktree(&main, "wt2");
    let err = resolve_with_mode(None, &bare_wt, &w.registry, &WorktreeMode::Local).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[test]
fn invalid_mode_errors_only_inside_a_linked_worktree() {
    let w = World::new();
    let main = w.main_repo("main");
    config(&main, "KITE");
    let wt = w.worktree(&main, "wt");
    let mode = WorktreeMode::Invalid("lcoal".into());
    let err = resolve_with_mode(None, &wt, &w.registry, &mode).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("TICKET_WORKTREE"), "{}", err.message);
    assert!(err.message.contains("lcoal"), "{}", err.message);
    // Outside a worktree the variable means nothing.
    let resolved = resolve_with_mode(None, &main, &w.registry, &mode).unwrap();
    assert_eq!(resolved.root, main);
}

#[test]
fn walk_up_never_climbs_past_a_linked_worktree_root() {
    // An unrelated enclosing project (UMB) around a repo whose main
    // checkout has no config: from inside the worktree, the walk stops at
    // W instead of adopting UMB.
    let w = World::new();
    let umbrella = w.base.join("umbrella");
    fs::create_dir_all(&umbrella).unwrap();
    config(&umbrella, "UMB");
    let main = w.main_repo("umbrella/main");
    let wt = w.worktree(&main, "umbrella/wt");
    fs::create_dir_all(wt.join("sub")).unwrap();

    let err = resolve_with(None, &wt.join("sub"), &w.registry).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(
        err.message.contains("no Ticket project found"),
        "{}",
        err.message
    );
    assert!(
        err.message.contains("stopped at the git worktree root"),
        "{}",
        err.message
    );
    assert_eq!(
        err.details["stopped_at_worktree"].as_str(),
        Some(wt.to_str().unwrap())
    );
    assert!(
        !umbrella.join(".ticket/ticket.db").exists(),
        "UMB never opened"
    );
    // A main worktree is NOT a boundary (today's rule, unchanged).
    let resolved = resolve_with(None, &main, &w.registry).unwrap();
    assert_eq!(resolved.shortcode, "UMB");
}

#[test]
fn nested_worktree_inside_the_main_checkout_resolves_to_it() {
    let w = World::new();
    let main = w.main_repo("main");
    config(&main, "KITE");
    let nested = w.worktree(&main, "main/.claude/worktrees/x");
    config(&nested, "KITE");
    let resolved = resolve_with(None, &nested, &w.registry).unwrap();
    assert_eq!(resolved.root, main);
    assert_eq!(resolved.via_worktree.as_deref(), Some(nested.as_path()));
}

#[test]
fn submodule_style_git_file_does_not_redirect_or_stop_the_walk() {
    let w = World::new();
    let main = w.main_repo("main");
    config(&main, "KITE");
    let modules = main.join(".git/modules/sub");
    fs::create_dir_all(&modules).unwrap();
    let sub = main.join("sub");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join(".git"), "gitdir: ../.git/modules/sub\n").unwrap();
    let resolved = resolve_with(None, &sub, &w.registry).unwrap();
    assert_eq!(resolved.root, main, "walks past a submodule as before");
    assert_eq!(resolved.via_worktree, None);
}

#[test]
fn config_strictly_below_the_worktree_root_wins_as_before() {
    let w = World::new();
    let main = w.main_repo("main");
    config(&main, "KITE");
    let wt = w.worktree(&main, "wt");
    let inner = wt.join("fixtures/inner");
    fs::create_dir_all(&inner).unwrap();
    config(&inner, "INNER");
    let resolved = resolve_with(None, &inner, &w.registry).unwrap();
    assert_eq!(resolved.root, inner);
    assert_eq!(resolved.via_worktree, None);
}

#[test]
fn project_code_resolution_ignores_worktrees() {
    let w = World::new();
    let main = w.main_repo("main");
    config(&main, "KITE");
    let wt = w.worktree(&main, "wt");
    let other = w.base.join("other");
    fs::create_dir_all(&other).unwrap();
    config(&other, "OTH");
    let mut registry = Registry::at(w.base.join("projects.toml")).unwrap();
    registry.upsert(ticket::project::registry::RegistryEntry {
        shortcode: "OTH".into(),
        path: other.clone(),
        task_dir: other.join("docs/tasks"),
        registered_at: "2026-10-23T00:00:00Z".into(),
    });
    let resolved = resolve_with(Some("OTH"), &wt, &registry).unwrap();
    assert_eq!(resolved.root, other);
    assert_eq!(resolved.via_worktree, None);
}
