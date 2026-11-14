//! TCK-0129: the `ticket.md` layout without the volatile `modified:` /
//! `revision:` lines, in blank-line separated field groups.
//!
//! - the render carries neither line and separates the groups;
//! - comment and question writes leave `ticket.md` byte-identical;
//! - old files (dense layout, both lines) stay clean after an upgrade,
//!   audit as `outdated`, and the mutating sync rewrites them once
//!   (quietly: no import, no conflict, no `modified_at` move); a drifted
//!   old file imports; a pulled new-layout file over an old baseline
//!   imports as a no-op;
//! - adoption derives `modified_at` from the file (never "now");
//! - two git clones editing different field groups (and description vs
//!   spec) merge with plain git, and a comment never touches the file.

use std::path::{Path, PathBuf};

use tempfile::{tempdir, TempDir};

use ticket::clock::now_utc;
use ticket::comments;
use ticket::hashes::file_hash;
use ticket::mirror::import::{frontmatter_outdated, legacy_frontmatter_keys, parse_ticket_md};
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::questions;
use ticket::store::ContentTarget;
use ticket::sync::{audit_with, sync_with};
use ticket::task::{content_with, move_with, new_with, update_with, ContentOp};

// --- harness -----------------------------------------------------------------------

struct Sandbox {
    _home: TempDir,
    _registry_dir: TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
}

/// Init a `TCK` project at `project_path` with its own registry and home
/// (two sandboxes never share a registry, so two clones can both be `TCK`).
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

fn new_ticket(resolved: &mut ResolvedProject, title: &str) -> String {
    let out = new_with(resolved, title, TicketStatus::Todo, None, None).expect("task new");
    out.data["id"].as_str().expect("id").to_string()
}

/// The single `<id>-*` directory under the task dir.
fn owned_dir(resolved: &ResolvedProject, id: &str) -> PathBuf {
    let prefix = format!("{id}-");
    let mut names: Vec<String> = std::fs::read_dir(&resolved.task_dir)
        .expect("task dir")
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_name().to_string_lossy().starts_with(&prefix) && entry.path().is_dir()
        })
        // TCK-h33c: a directory git emptied keeps the git-ignored view
        // until the next regeneration sweeps it — not the ticket's.
        .filter(|entry| !ticket::mirror::is_view_husk(&entry.path()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 1, "one dir for {id}: {names:?}");
    resolved.task_dir.join(&names[0])
}

fn ticket_md(resolved: &ResolvedProject, id: &str) -> String {
    std::fs::read_to_string(owned_dir(resolved, id).join("ticket.md")).expect("ticket.md")
}

/// The pre-TCK-0129 render of the same ticket (dense, with `modified:`
/// and `revision:` in their old slots) — what an older binary left on
/// disk. Built from the current render so links/parent/history match.
fn legacy_layout(current: &str, modified: &str, revision: &str) -> String {
    let (front, body) = current
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .expect("frontmatter");
    let lines: Vec<&str> = front.lines().filter(|line| !line.is_empty()).collect();
    let take = |key: &str| -> Vec<String> {
        let mut out = Vec::new();
        let mut inside = false;
        for line in &lines {
            if line.starts_with(&format!("{key}:")) {
                inside = true;
                out.push(line.to_string());
            } else if inside && line.starts_with("- ") {
                out.push(line.to_string());
            } else {
                inside = false;
            }
        }
        out
    };
    let mut old: Vec<String> = Vec::new();
    for key in [
        "id", "was", "title", "status", "theme", "release", "created",
    ] {
        old.extend(take(key));
    }
    old.push(format!("modified: {modified}"));
    for key in ["closed", "status_changed", "history"] {
        old.extend(take(key));
    }
    old.push(format!("revision: {revision}"));
    for key in ["blocks", "related", "parent", "deleted"] {
        old.extend(take(key));
    }
    format!("---\n{}\n---\n{body}", old.join("\n"))
}

/// Put the legacy layout on disk AND record it as generated — exactly the
/// state an upgrade finds (the old binary wrote and recorded these bytes).
fn plant_legacy(resolved: &ResolvedProject, id: &str) -> String {
    let ticket = resolved.store.get_ticket(id).unwrap().unwrap();
    let dir = owned_dir(resolved, id);
    let legacy = legacy_layout(
        &ticket_md(resolved, id),
        &ticket.modified_at,
        &ticket.revision,
    );
    std::fs::write(dir.join("ticket.md"), &legacy).unwrap();
    let rel = format!(
        "docs/tasks/{}/ticket.md",
        dir.file_name().unwrap().to_string_lossy()
    );
    resolved
        .store
        .mirror_record(
            &rel,
            &file_hash(legacy.as_bytes()),
            &now_utc(),
            &ticket.revision,
        )
        .unwrap();
    legacy
}

// --- render ------------------------------------------------------------------------

#[test]
fn render_drops_the_volatile_lines_and_separates_the_groups() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Grouped");
    let text = ticket_md(&resolved, &id);
    assert!(!text.contains("modified:"), "{text}");
    assert!(!text.contains("revision:"), "{text}");
    for group_head in [
        "\n\ntitle: Grouped\n",
        "\n\nstatus: todo\nclosed:\nstatus_changed: ",
        "\n\ntheme:\n",
        "\n\nrelease:\n",
        "\n\ncreated: ",
        "\n\nblocks: []\n",
        "\n\nrelated: []\n",
        "\n\nparent:\n",
        // TCK-0133: the board rank, its own last group.
        "\n\nrank: ",
    ] {
        assert!(
            text.contains(group_head),
            "missing {group_head:?} in {text}"
        );
    }
    assert!(
        text.starts_with(&format!("---\nid: {id}\n\ntitle:")),
        "{text}"
    );
    assert!(
        !text.contains("\n\n\n"),
        "never a doubled blank line: {text}"
    );
    // Current layout: nothing to catch up, and it parses back.
    assert!(!frontmatter_outdated(text.as_bytes()));
    let parsed = parse_ticket_md(text.as_bytes(), &id).expect("parses");
    assert_eq!(parsed.title, "Grouped");
    assert_eq!(parsed.modified, None);
}

#[test]
fn outdated_detection_reads_retired_keys_and_the_dense_layout() {
    let dense = "---\nid: TCK-k3v9\ntitle: T\nstatus: todo\n---\n\n# Description\n";
    assert!(frontmatter_outdated(dense.as_bytes()));
    assert!(legacy_frontmatter_keys(dense.as_bytes()).is_empty());
    let legacy = "---\nid: TCK-k3v9\n\ntitle: T\n\nstatus: todo\n\nmodified: x\n\nrevision: y\n\
                  priority: none\n---\n\n# Description\n\nrevision: in the body\n";
    assert_eq!(
        legacy_frontmatter_keys(legacy.as_bytes()),
        ["modified", "revision", "priority"]
    );
    assert!(frontmatter_outdated(legacy.as_bytes()));
    let current = "---\nid: TCK-k3v9\n\ntitle: T\n\nstatus: todo\n---\n\n# Description\n";
    assert!(!frontmatter_outdated(current.as_bytes()));
    assert!(!frontmatter_outdated(b"no frontmatter"));
}

#[test]
fn comment_and_question_adds_leave_ticket_md_byte_identical() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Quiet file");
    content_with(
        &mut resolved,
        &id,
        ContentTarget::Desc,
        ContentOp::Set,
        b"Some words here.\n".as_ref(),
        false,
    )
    .expect("desc");
    let before = ticket_md(&resolved, &id);
    let modified_before = resolved.store.get_ticket(&id).unwrap().unwrap().modified_at;
    std::thread::sleep(std::time::Duration::from_millis(1100));
    comments::add_with(
        &mut resolved,
        &id,
        "desc",
        "L1-C1",
        "L1-C5",
        None,
        "A remark",
    )
    .expect("comment add");
    questions::add_with(&mut resolved, &id, "{\"question\":\"A or B?\"}\n").expect("question");
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_ne!(
        ticket.modified_at, modified_before,
        "activity still bumps the DB"
    );
    assert_eq!(ticket_md(&resolved, &id), before, "the file did not move");
}

// --- upgrade / catch-up --------------------------------------------------------------

#[test]
fn a_legacy_clean_file_audits_outdated_and_sync_rewrites_it_once() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Old layout");
    move_with(&mut resolved, &id, TicketStatus::Doing).expect("move");
    let canonical = ticket_md(&resolved, &id);
    let legacy = plant_legacy(&resolved, &id);
    assert!(legacy.contains("\nmodified: ") && legacy.contains("\nrevision: "));
    let before = resolved.store.get_ticket(&id).unwrap().unwrap();

    // The read-only audit: clean (recorded bytes), informational outdated.
    let audit = audit_with(&resolved, false).expect("audit");
    assert_eq!(audit.data["counts"]["conflicts"], 0, "{}", audit.markdown);
    assert_eq!(audit.data["counts"]["clean"], 1);
    assert_eq!(audit.data["outdated"], 1, "{}", audit.markdown);
    assert!(
        audit.markdown.contains("  outdated: 1 "),
        "{}",
        audit.markdown
    );
    assert!(!audit.needs_attention_code());
    assert_eq!(
        ticket_md(&resolved, &id),
        legacy,
        "the audit writes nothing"
    );

    // The mutating sync: one quiet rewrite — no import, no conflict.
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(out.data["imports"].as_array().unwrap().len(), 0);
    assert_eq!(out.data["reformatted"], 1, "{}", out.markdown);
    assert!(out.data.get("outdated").is_none(), "{}", out.markdown);
    assert!(!out.needs_attention_code());
    assert_eq!(ticket_md(&resolved, &id), canonical);
    let after = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(
        after.modified_at, before.modified_at,
        "a format rewrite is no edit"
    );
    assert_eq!(after.revision, before.revision);

    // Converged: the next sync has nothing to do.
    let again = sync_with(&resolved, false, false, false).expect("sync again");
    assert!(
        again.data.get("reformatted").is_none(),
        "{}",
        again.markdown
    );
    assert!(again.data.get("outdated").is_none(), "{}", again.markdown);
}

#[test]
fn a_drifted_legacy_file_imports_and_lands_in_the_new_layout() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Old and edited");
    let legacy = plant_legacy(&resolved, &id);
    let dir = owned_dir(&resolved, &id);
    std::fs::write(
        dir.join("ticket.md"),
        legacy.replace("title: Old and edited\n", "title: Old and edited by hand\n"),
    )
    .unwrap();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let imports = out.data["imports"].as_array().unwrap();
    assert_eq!(imports.len(), 1, "{}", out.markdown);
    assert_eq!(imports[0]["fields"], serde_json::json!(["title"]));
    assert!(
        out.data.get("reformatted").is_none(),
        "imported, not force-rewritten"
    );
    let text = ticket_md(&resolved, &id);
    assert!(
        text.contains("\n\ntitle: Old and edited by hand\n"),
        "{text}"
    );
    assert!(!frontmatter_outdated(text.as_bytes()), "{text}");
}

/// The other clone's view of the one format commit: its own files are
/// still the old layout it recorded, git brings the new layout of the
/// same content — that imports as a no-op (no field, no `modified_at`
/// move, no conflict).
#[test]
fn a_pulled_new_layout_over_an_old_baseline_imports_as_a_no_op() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Pulled format");
    let canonical = ticket_md(&resolved, &id);
    plant_legacy(&resolved, &id);
    std::fs::write(owned_dir(&resolved, &id).join("ticket.md"), &canonical).unwrap();
    let before = resolved.store.get_ticket(&id).unwrap().unwrap();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let imports = out.data["imports"].as_array().unwrap();
    assert_eq!(imports.len(), 1, "{}", out.markdown);
    assert_eq!(imports[0]["fields"], serde_json::json!([]));
    let after = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(after.modified_at, before.modified_at);
    assert_eq!(after.revision, before.revision);
    assert_eq!(ticket_md(&resolved, &id), canonical);
}

// --- adoption ------------------------------------------------------------------------

/// Hand-author `<id>-adopt/ticket.md` from frontmatter lines.
fn author(resolved: &ResolvedProject, id: &str, front: &str) -> PathBuf {
    let dir = resolved.task_dir.join(format!("{id}-adopt"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("ticket.md"),
        format!("---\nid: {id}\ntitle: Adopted {id}\n{front}---\n\n# Description\n\nd\n"),
    )
    .unwrap();
    dir
}

#[test]
fn adoption_derives_modified_at_from_the_file() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let resolved = sb.resolved();
    let cases = [
        // (id, frontmatter, expected modified_at, expected status_changed_at)
        (
            "TCK-a0a1",
            "status: todo\ncreated: 2026-01-01T00:00:00Z\n",
            "2026-01-01T00:00:00Z",
            "2026-01-01T00:00:00Z",
        ),
        (
            "TCK-a0a2",
            "status: done\ncreated: 2026-01-01T00:00:00Z\nclosed: 2026-03-01T00:00:00Z\n",
            "2026-03-01T00:00:00Z",
            "2026-03-01T00:00:00Z",
        ),
        (
            "TCK-a0a3",
            "status: doing\ncreated: 2026-01-01T00:00:00Z\n\
             status_changed: 2026-02-01T00:00:00Z\n",
            "2026-02-01T00:00:00Z",
            "2026-02-01T00:00:00Z",
        ),
        (
            "TCK-a0a4",
            "status: doing\ncreated: 2026-01-01T00:00:00Z\n\
             status_changed: 2026-02-01T00:00:00Z\nhistory:\n- todo@2026-01-01T00:00:00Z\n\
             - doing@2026-04-01T00:00:00Z\n",
            "2026-04-01T00:00:00Z",
            "2026-04-01T00:00:00Z",
        ),
        // A legacy `modified:` later than the rest is kept exactly …
        (
            "TCK-a0a5",
            "status: doing\ncreated: 2026-01-01T00:00:00Z\nmodified: 2026-05-05T05:05:05Z\n\
             status_changed: 2026-02-01T00:00:00Z\nrevision: whatever\n",
            "2026-05-05T05:05:05Z",
            "2026-02-01T00:00:00Z",
        ),
        // … and an earlier one never wins (nor feeds a fake "now").
        (
            "TCK-a0a6",
            "status: done\ncreated: 2026-01-01T00:00:00Z\nmodified: 2026-01-02T00:00:00Z\n\
             closed: 2026-06-01T00:00:00Z\n",
            "2026-06-01T00:00:00Z",
            "2026-06-01T00:00:00Z",
        ),
        // No status_changed, no closed: the legacy modified is the fallback.
        (
            "TCK-a0a7",
            "status: todo\ncreated: 2026-01-01T00:00:00Z\nmodified: 2026-01-09T00:00:00Z\n",
            "2026-01-09T00:00:00Z",
            "2026-01-09T00:00:00Z",
        ),
    ];
    for (id, front, _, _) in cases {
        author(&resolved, id, front);
    }
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(out.data["adoptions"].as_array().unwrap().len(), cases.len());
    for (id, _, modified, status_changed) in cases {
        let ticket = resolved.store.get_ticket(id).unwrap().unwrap();
        assert_eq!(ticket.modified_at, modified, "{id} modified_at");
        assert_eq!(
            ticket.status_changed_at, status_changed,
            "{id} status_changed_at"
        );
        let text = ticket_md(&resolved, id);
        assert!(
            !text.contains("modified:") && !text.contains("revision:"),
            "{text}"
        );
    }
}

#[test]
fn adoption_conflicts_on_a_malformed_legacy_modified_line() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let resolved = sb.resolved();
    author(
        &resolved,
        "TCK-b0b1",
        "status: todo\ncreated: 2026-01-01T00:00:00Z\nmodified: yesterday\n",
    );
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(
        out.data["conflicts"].as_array().unwrap().len(),
        1,
        "{}",
        out.markdown
    );
    assert!(out.needs_attention_code());
    assert!(
        out.markdown.contains("modified timestamp \"yesterday\""),
        "{}",
        out.markdown
    );
    assert!(resolved.store.get_ticket("TCK-b0b1").unwrap().is_none());
}

// --- two clones, plain git -------------------------------------------------------------

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .expect("git");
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

/// Merge the other clone's `main` into this one; panics on a conflict.
fn pull(dir: &Path) {
    git(dir, &["fetch", "-q", "origin"]);
    git(dir, &["merge", "-q", "--no-edit", "origin/main"]);
}

#[test]
fn two_clones_editing_different_field_groups_merge_with_plain_git() {
    let world = tempdir().unwrap();
    let a_path = world.path().join("a");
    let b_path = world.path().join("b");
    std::fs::create_dir_all(&a_path).unwrap();
    git(&a_path, &["init", "-q", "-b", "main"]);
    std::fs::write(a_path.join(".gitignore"), "/.ticket/\n").unwrap();
    let a_sb = sandbox_at(&a_path);
    let mut a = a_sb.resolved();
    let id = new_ticket(&mut a, "Shared ticket");
    content_with(
        &mut a,
        &id,
        ContentTarget::Spec,
        ContentOp::Set,
        b"# Plan\n\nStep one.\n".as_ref(),
        false,
    )
    .expect("spec");
    // TCK-0132: the first sync writes the theme registry mirror (`_themes/`).
    ticket::sync::sync_with(&a, false, false, false).expect("seed sync");
    commit_all(&a_path, "seed");

    // Clone B adopts the committed files byte-for-byte.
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
    let mut b = b_sb.resolved();
    let out = sync_with(&b, false, false, false).expect("adopt");
    assert_eq!(
        out.data["adoptions"].as_array().unwrap().len(),
        1,
        "{}",
        out.markdown
    );
    assert_eq!(
        git(&b_path, &["status", "--porcelain"]),
        "",
        "adoption is byte-stable"
    );
    git(
        &a_path,
        &["remote", "add", "origin", b_path.to_str().unwrap()],
    );

    // Round 1: A edits the title, B moves the status (adjacent groups).
    update_with(
        &mut a,
        &id,
        br#"{"title":"Shared ticket renamed"}"#.as_ref(),
    )
    .expect("title");
    commit_all(&a_path, "a: title");
    move_with(&mut b, &id, TicketStatus::Doing).expect("move");
    // TCK-0131: a comment on B appends to discussion.jsonl — its FIRST
    // event creates the file inside the directory A renamed, which git
    // reports as `CONFLICT (file location)` while already moving the file
    // into the renamed directory: `git add` + commit is the whole fix.
    comments::add_with(&mut b, &id, "spec", "L3-C1", "L3-C5", None, "note").expect("comment");
    commit_all(&b_path, "b: status");
    git(&b_path, &["fetch", "-q", "origin"]);
    let merge = std::process::Command::new("git")
        .current_dir(&b_path)
        .args(["merge", "-q", "--no-edit", "origin/main"])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .expect("git");
    let report = String::from_utf8_lossy(&merge.stdout);
    assert!(
        merge.status.success() || report.contains("CONFLICT (file location)"),
        "{report}"
    );
    if !merge.status.success() {
        commit_all(&b_path, "merge");
    }
    assert!(
        owned_dir(&b, &id).join("discussion.jsonl").is_file(),
        "moved along"
    );
    let merged = std::fs::read_to_string(owned_dir(&b, &id).join("ticket.md")).unwrap();
    assert!(
        merged.contains("title: Shared ticket renamed\n"),
        "{merged}"
    );
    assert!(merged.contains("status: doing\n"), "{merged}");
    let out = sync_with(&b, false, false, false).expect("import merge");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let ticket = b.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.title, "Shared ticket renamed");
    assert_eq!(ticket.status, "doing");
    assert_eq!(
        git(&b_path, &["status", "--porcelain"]),
        "",
        "the import regenerates the merged bytes exactly"
    );

    // Round 2: A edits the description, B edits the spec.
    pull(&a_path); // A takes B's merge (fast-forward)
    sync_with(&a, false, false, false).expect("a imports");
    assert_eq!(git(&a_path, &["status", "--porcelain"]), "");
    content_with(
        &mut a,
        &id,
        ContentTarget::Desc,
        ContentOp::Set,
        b"Why this matters.\n".as_ref(),
        false,
    )
    .expect("desc");
    commit_all(&a_path, "a: desc");
    content_with(
        &mut b,
        &id,
        ContentTarget::Spec,
        ContentOp::Set,
        b"# Plan\n\nStep one.\nStep two.\n".as_ref(),
        false,
    )
    .expect("spec");
    commit_all(&b_path, "b: spec");
    pull(&b_path);
    let out = sync_with(&b, false, false, false).expect("import merge 2");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let ticket = b.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.description, "Why this matters.\n");
    assert_eq!(ticket.spec, "# Plan\n\nStep one.\nStep two.\n");
    assert_eq!(git(&b_path, &["status", "--porcelain"]), "");
}
