//! TCK-e97g: ticket templates through the binary — the commands' wiring, and
//! git: a clone, a branch and the sync commands leave the folder alone. What
//! a template holds and does is `engine::templates`.

use crate::common;
use common::{commit_all, git, World};

use std::fs;

use serde_json::json;

#[test]
fn the_commands_list_show_install_and_create() {
    let world = World::new();
    let project = world.dir("project");
    let cli = || world.cli(&project).actor("ada");
    let init = cli().run(["init", "KITE"]);
    init.ok();
    assert!(
        init.stdout.contains("_templates/bug.md (written)"),
        "{}",
        init.stdout
    );
    let dir = project.join("docs/tasks/_templates");
    fs::write(
        dir.join("chore.md"),
        "---\ntitle: Chore\ntheme: core\nrelease: 2\n---\n## What\n",
    )
    .unwrap();

    let list = cli().run(["template", "list"]);
    list.ok();
    assert!(
        list.stdout
            .contains("| chore | Chore | - | core | no | - |"),
        "{}",
        list.stdout
    );
    let show = cli().run(["--json", "template", "show", "chore"]);
    show.ok();
    assert_eq!(show.json()["data"]["description"], "## What\n");

    let new = cli().run([
        "--json",
        "task",
        "new",
        "Tidy",
        "--template",
        "chore",
        "--release",
        "5",
        "--status",
        "todo",
    ]);
    new.ok();
    let data = new.json()["data"].clone();
    assert_eq!(data["ticket"]["theme"], "core");
    assert_eq!(data["ticket"]["release"], 5);
    assert_eq!(data["ticket"]["description"], "## What\n");
    assert_eq!(data["warnings"][0]["kind"], "todo_without_spec");
    let blank = cli().run([
        "task",
        "new",
        "From bug",
        "--template",
        "bug",
        "--status",
        "todo",
    ]);
    blank.ok();
    assert!(
        blank.stderr.contains("in todo without a spec"),
        "{}",
        blank.stderr
    );

    fs::remove_file(dir.join("bug.md")).unwrap();
    let install = cli().run(["--json", "template", "install"]);
    install.ok();
    let rows = install.json()["data"]["templates"].clone();
    assert_eq!(rows[0]["status"], "written");
    assert_eq!(rows[1]["status"], "kept");
}

#[test]
fn init_can_leave_them_out() {
    let world = World::new();
    let project = world.dir("project");
    let init = world
        .cli(&project)
        .run(["--json", "init", "KITE", "--no-templates"]);
    init.ok();
    assert_eq!(init.json()["data"]["templates"], json!([]));
    assert!(!project.join("docs/tasks/_templates").exists());
}

#[test]
fn a_clone_a_branch_and_sync_leave_the_folder_alone() {
    let a = World::new();
    let origin = a.dir("a");
    git(&origin, &["init", "-q", "-b", "main"]);
    fs::write(origin.join(".gitignore"), "/.ticket/\n").unwrap();
    a.cli(&origin).run(["init", "KITE"]).ok();
    let dir = origin.join("docs/tasks/_templates");
    for file in ["spike.md", "spike.spec.md"] {
        fs::remove_file(dir.join(file)).unwrap();
    }
    fs::write(dir.join("bug.md"), "Main text\n").unwrap();
    let created = a
        .cli(&origin)
        .run(["task", "new", "One", "--template", "bug"]);
    created.ok();
    a.cli(&origin).run(["sync"]).ok();
    commit_all(&origin, "seed");

    // The clone's fresh database gets no templates the project removed.
    let b = World::new();
    let clone = b.root().join("b");
    let from = origin.to_str().unwrap();
    git(b.root(), &["clone", "-q", from, clone.to_str().unwrap()]);
    b.cli(&clone).run(["init", "KITE"]).ok();
    for args in [
        vec!["sync"],
        vec!["sync", "--repair"],
        vec!["sync", "--reindex"],
    ] {
        b.cli(&clone).run(&args).ok();
        assert_eq!(git(&clone, &["status", "--porcelain"]), "", "{args:?}");
    }

    // What a branch has in the folder is what the next command reads.
    git(&clone, &["checkout", "-q", "-b", "other"]);
    let dir = clone.join("docs/tasks/_templates");
    fs::write(dir.join("bug.md"), "Branch text\n").unwrap();
    commit_all(&clone, "other text");
    let text = |want: &str| {
        let out = b
            .cli(&clone)
            .run(["--json", "task", "new", "Two", "--template", "bug"]);
        out.ok();
        assert_eq!(out.json()["data"]["ticket"]["description"], want);
        assert!(
            out.json()["data"].get("warnings").is_none(),
            "{}",
            out.stdout
        );
    };
    text("Branch text\n");
    commit_all(&clone, "two");
    git(&clone, &["checkout", "-q", "-"]);
    b.cli(&clone).run(["sync"]);
    text("Main text\n");
    assert_eq!(
        fs::read_to_string(dir.join("bug.md")).unwrap(),
        "Main text\n"
    );
    assert!(!dir.join("spike.md").exists());
}
