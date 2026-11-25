//! TCK-e97g: ticket templates in process — what the files hold, what makes
//! one unusable, what `task new --template` does with it, `template install`
//! and `init`, and that the folder is nobody's mirror.

use crate::common;
use common::api::dump_db_raw;
use common::{new_ticket, owned_dir, Sandbox};

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use ticket::envelope::Output;
use ticket::error::ErrorKind;
use ticket::model::{Ticket, TicketStatus};
use ticket::project::commands::{init_with, InitRequest};
use ticket::project::resolution::ResolvedProject;
use ticket::skeleton::is_skeleton;
use ticket::sync::sync_with;
use ticket::task::{create_with, move_with, NewTask};
use ticket::templates::{self, install, install_with, list_with, load_all, show_with};

/// A template's name, its files, and what its problem says.
type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a str);

const BUILTIN: [&str; 6] = [
    "bug.md",
    "bug.spec.md",
    "feature.md",
    "feature.spec.md",
    "spike.md",
    "spike.spec.md",
];

/// A project with the templates `files` and no others.
fn project(files: &[(&str, &str)]) -> Sandbox {
    let sb = Sandbox::new();
    fs::remove_dir_all(dir(&sb)).unwrap();
    fs::create_dir(dir(&sb)).unwrap();
    for (file, text) in files {
        write(&sb, file, text);
    }
    sb
}

fn dir(sb: &Sandbox) -> PathBuf {
    sb.task_dir().join("_templates")
}

fn write(sb: &Sandbox, file: &str, text: impl AsRef<[u8]>) {
    fs::write(dir(sb).join(file), text).unwrap();
}

fn from<'a>(template: &'a str) -> NewTask<'a> {
    NewTask {
        title: "Made from it",
        template: Some(template),
        ..NewTask::default()
    }
}

/// The stored ticket that `new` creates.
fn created(resolved: &mut ResolvedProject, new: &NewTask) -> Ticket {
    let out = create_with(resolved, new).expect("create");
    stored(resolved, &out)
}

fn stored(resolved: &ResolvedProject, out: &Output) -> Ticket {
    let id = out.data["id"].as_str().expect("id");
    resolved.store.get_ticket(id).unwrap().expect("stored")
}

/// Why `name` cannot be used.
fn problem(resolved: &ResolvedProject, name: &str) -> Option<String> {
    let all = load_all(resolved).unwrap();
    let one = all.iter().find(|template| template.name == name);
    one.unwrap_or_else(|| panic!("no {name} in {all:?}"))
        .problem
        .clone()
}

/// Every file of the folder, by name.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            (name, fs::read(entry.path()).unwrap_or_default())
        })
        .collect()
}

// --- creating ------------------------------------------------------------------

#[test]
fn a_template_fills_the_fields_the_description_and_the_spec() {
    let sb = project(&[
        (
            "chore.md",
            "---\ntitle: Chore\n# a comment\nstatus: todo\ntheme: core\nrelease: 3\n---\n\n\
             ## What\n\n<!-- One sentence. -->\n",
        ),
        ("chore.spec.md", "## Plan\n\n<!-- Steps. -->\n- [ ]\n"),
        ("plain.md", "Only text.\n"),
        ("bare.md", "---\ntitle: Bare\n---\n"),
        ("none.md", ""),
    ]);
    let mut resolved = sb.resolved();
    let chore = created(&mut resolved, &from("chore"));
    assert_eq!(chore.title, "Made from it");
    assert_eq!(chore.status, "todo");
    assert_eq!(chore.theme.as_deref(), Some("core"));
    assert_eq!(chore.release, Some(3));
    assert_eq!(chore.description, "## What\n\n<!-- One sentence. -->\n");
    assert_eq!(chore.spec, "## Plan\n\n<!-- Steps. -->\n- [ ]\n");
    assert!(chore.todo_without_spec());
    let spec = owned_dir(&resolved, &chore.id).join("spec.md");
    assert_eq!(fs::read_to_string(spec).unwrap(), chore.spec);

    let plain = created(&mut resolved, &from("plain"));
    assert_eq!(plain.status, "backlog");
    assert_eq!((plain.theme, plain.release), (None, None));
    assert_eq!(
        (plain.description, plain.spec),
        ("Only text.\n".into(), "".into())
    );
    for empty in ["bare", "none"] {
        assert_eq!(created(&mut resolved, &from(empty)).description, "");
    }
    let titles: Vec<(String, String)> = load_all(&resolved)
        .unwrap()
        .into_iter()
        .map(|template| (template.name, template.title))
        .collect();
    let pairs = [
        ("bare", "Bare"),
        ("chore", "Chore"),
        ("none", "none"),
        ("plain", "plain"),
    ];
    assert_eq!(titles, pairs.map(|(n, t)| (n.to_string(), t.to_string())));
    let audit = sync_with(&resolved, false, false, false).unwrap();
    assert!(!audit.needs_attention_code(), "{}", audit.markdown);
}

#[test]
fn line_ends_and_a_bom_are_canonicalized() {
    let sb = project(&[]);
    write(
        &sb,
        "win.md",
        "\u{feff}---\r\ntitle: Win\r\n---\r\n\r\nA\r\n\r\nB",
    );
    write(&sb, "win.spec.md", "\u{feff}## Plan\r\n\r\n- [ ]\r\n");
    let mut resolved = sb.resolved();
    let win = created(&mut resolved, &from("win"));
    assert_eq!(win.description, "A\n\nB\n");
    assert_eq!(win.spec, "## Plan\n\n- [ ]\n");
    assert_eq!(load_all(&resolved).unwrap()[0].title, "Win");
}

#[test]
fn a_field_given_wins_and_given_as_none_too() {
    let sb = project(&[(
        "chore.md",
        "---\nstatus: todo\ntheme: core\nrelease: 3\n---\nText\n",
    )]);
    let mut resolved = sb.resolved();
    let all = NewTask {
        status: Some(TicketStatus::Idea),
        theme: Some(Some("cli")),
        release: Some(Some(7)),
        ..from("chore")
    };
    let ticket = created(&mut resolved, &all);
    assert_eq!(ticket.status, "idea");
    assert_eq!(ticket.theme.as_deref(), Some("cli"));
    assert_eq!(ticket.release, Some(7));
    assert_eq!(ticket.description, "Text\n");
    let none = NewTask {
        theme: Some(None),
        release: Some(None),
        ..from("chore")
    };
    let ticket = created(&mut resolved, &none);
    assert_eq!((ticket.theme, ticket.release), (None, None));
    assert_eq!(ticket.status, "todo");
}

#[test]
fn a_key_hit_does_not_look_at_the_template() {
    let sb = project(&[("chore.md", "---\nstatus: todo\n---\nText\n")]);
    let mut resolved = sb.resolved();
    let keyed = |template| NewTask {
        key: Some("run-7"),
        ..from(template)
    };
    let first = created(&mut resolved, &keyed("chore"));
    write(&sb, "chore.md", "Other text\n");
    let before = dump_db_raw(sb.root());
    for template in ["chore", "nope"] {
        let hit = create_with(&mut resolved, &keyed(template)).unwrap();
        let hit = stored(&resolved, &hit);
        assert_eq!(
            (hit.id, hit.description),
            (first.id.clone(), "Text\n".into())
        );
    }
    assert_eq!(dump_db_raw(sb.root()), before);
}

// --- what cannot be used ----------------------------------------------------------

#[test]
fn an_unusable_template_says_why_and_the_others_work() {
    let long = "a".repeat(41);
    let long_file = format!("{long}.md");
    let big = "x".repeat(64 * 1024 + 1);
    let cases: &[Case] = &[
        (
            "key",
            &[("key.md", "---\nowner: me\n---\n")],
            "unknown field `owner`",
        ),
        (
            "twice",
            &[("twice.md", "---\ntitle: a\ntitle: b\n---\n")],
            "duplicate",
        ),
        (
            "yaml",
            &[("yaml.md", "---\ntitle: [\n---\n")],
            "the frontmatter is not valid",
        ),
        (
            "open",
            &[("open.md", "---\ntitle: a\n")],
            "no closing '---'",
        ),
        (
            "status",
            &[("status.md", "---\nstatus: later\n---\n")],
            "unknown status \"later\"",
        ),
        (
            "theme",
            &[("theme.md", "---\ntheme: nope\n---\n")],
            "unknown theme \"nope\"",
        ),
        (
            "release",
            &[("release.md", "---\nrelease: -1\n---\n")],
            "release",
        ),
        ("title", &[("title.md", "---\ntitle: ' '\n---\n")], "title"),
        (
            "lines",
            &[("lines.md", "---\ntitle: \"a\\nb\"\n---\n")],
            "title",
        ),
        ("big", &[("big.md", &big)], "big.md is over 64 KiB"),
        (
            "bigspec",
            &[("bigspec.md", ""), ("bigspec.spec.md", &big)],
            "bigspec.spec.md is over 64 KiB",
        ),
        (
            "text",
            &[("text.md", ""), ("text.spec.md", "## Plan\n\nDo it.\n")],
            "text.spec.md holds text",
        ),
        (
            "alone",
            &[("alone.spec.md", "## Plan\n")],
            "alone.spec.md has no alone.md",
        ),
        ("Upper", &[("Upper.md", "")], "a-z, 0-9 and -"),
        ("a.b", &[("a.b.md", "")], "a-z, 0-9 and -"),
        ("-x", &[("-x.md", "")], "a-z, 0-9 and -"),
        (&long, &[(&long_file, "")], "at most 40 characters"),
        ("ticket", &[("ticket.md", "")], "is reserved"),
        ("questions", &[("questions.md", "")], "is reserved"),
    ];
    let sb = project(&[("good.md", "Text\n"), ("notes.txt", "not one")]);
    for (_, parts, _) in cases {
        for (file, text) in *parts {
            write(&sb, file, text);
        }
    }
    let latin = [b"caf\xe9\n".as_slice()].concat();
    write(&sb, "latin.md", latin);
    fs::create_dir(dir(&sb).join("folder.md")).unwrap();
    let outside = sb.world().dir("outside");
    fs::write(outside.join("secret.md"), "Secret\n").unwrap();
    symlink(outside.join("secret.md"), dir(&sb).join("out.md")).unwrap();
    symlink("nowhere.md", dir(&sb).join("dangling.md")).unwrap();
    symlink("good.md", dir(&sb).join("alias.md")).unwrap();

    let mut resolved = sb.resolved();
    let links: &[Case] = &[
        ("latin", &[], "not valid UTF-8"),
        ("folder", &[], "folder.md is not a file"),
        ("out", &[], "out.md is a link out of _templates"),
        ("dangling", &[], "cannot read dangling.md"),
    ];
    let before = dump_db_raw(sb.root());
    let tree = files(sb.task_dir());
    for (name, _, want) in cases.iter().chain(links) {
        let why = problem(&resolved, name).unwrap_or_else(|| panic!("{name} is usable"));
        assert!(why.contains(want), "{name}: {why}");
        assert!(!why.contains("Secret"), "{why}");
        for result in [
            create_with(&mut resolved, &from(name)),
            show_with(&resolved, name),
        ] {
            let err = result.unwrap_err();
            assert_eq!(err.kind, ErrorKind::Invalid, "{name}");
            assert_eq!(
                err.message,
                format!("template {name:?} cannot be used: {why}")
            );
        }
    }
    assert_eq!(dump_db_raw(sb.root()), before, "nothing created");
    assert_eq!(files(sb.task_dir()), tree);
    // No other names, and the good ones work.
    assert_eq!(
        load_all(&resolved).unwrap().len(),
        cases.len() + links.len() + 2
    );
    for name in ["good", "alias"] {
        assert_eq!(problem(&resolved, name), None);
        assert_eq!(created(&mut resolved, &from(name)).description, "Text\n");
    }
}

#[test]
fn an_unknown_name_lists_the_others_and_leads_nowhere() {
    let sb = project(&[("chore.md", "Text\n"), ("more.md", "")]);
    fs::write(sb.task_dir().join("up.md"), "Text\n").unwrap();
    let mut resolved = sb.resolved();
    let before = dump_db_raw(sb.root());
    for name in [
        "nope",
        "",
        "../up",
        "../_templates/chore",
        "./chore",
        "chore.md",
        "CHORE",
    ] {
        let err = create_with(&mut resolved, &from(name)).unwrap_err();
        assert_eq!(err.kind, ErrorKind::NotFound, "{name:?}");
        assert_eq!(
            err.message,
            format!("no template {name:?} — there are: chore, more")
        );
    }
    fs::remove_dir_all(dir(&sb)).unwrap();
    let err = create_with(&mut resolved, &from("chore")).unwrap_err();
    assert!(err.message.contains("`ticket template install`"), "{err:?}");
    assert_eq!(dump_db_raw(sb.root()), before, "nothing created");
    assert_eq!(list_with(&resolved).unwrap().data, json!([]));
}

#[test]
fn a_folder_that_leads_out_of_the_task_directory_is_not_read_or_written() {
    let sb = project(&[]);
    fs::remove_dir_all(dir(&sb)).unwrap();
    let outside = sb.world().dir("outside");
    fs::write(outside.join("secret.md"), "Secret\n").unwrap();
    symlink(&outside, dir(&sb)).unwrap();
    let resolved = sb.resolved();
    for result in [list_with(&resolved), install_with(&resolved)] {
        let err = result.unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert!(
            err.message.contains("leads out of the task directory"),
            "{err:?}"
        );
    }
    assert_eq!(files(&outside).len(), 1);
}

// --- the built-in ones --------------------------------------------------------------

#[test]
fn the_built_in_templates_are_usable_and_set_nothing() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let all = load_all(&resolved).unwrap();
    let names: Vec<&str> = all.iter().map(|template| template.name.as_str()).collect();
    assert_eq!(names, ["bug", "feature", "spike"]);
    for template in &all {
        assert_eq!(template.problem, None, "{template:?}");
        assert_eq!(template.status, None);
        assert_eq!((template.theme.as_ref(), template.release), (None, None));
        assert!(is_skeleton(&template.description), "{template:?}");
        let spec = template.spec.as_deref().unwrap();
        assert!(!spec.is_empty() && is_skeleton(spec), "{spec}");
        let ticket = created(&mut resolved, &from(&template.name));
        assert_eq!(ticket.description, template.description);
        assert_eq!(ticket.spec, spec);
        let moved = move_with(&mut resolved, &ticket.id, TicketStatus::Todo).unwrap();
        assert_eq!(moved.advice.len(), 1, "todo without a spec");
    }
    let headings = |name: &str, spec: bool| -> Vec<String> {
        let template = templates::find(&resolved, name).unwrap();
        let text = if spec {
            template.spec.unwrap()
        } else {
            template.description
        };
        text.lines()
            .filter_map(|line| line.strip_prefix("## ").map(str::to_string))
            .collect()
    };
    assert_eq!(
        headings("bug", false),
        ["Problem", "Expected", "Steps", "Done when"]
    );
    assert_eq!(headings("bug", true), ["Cause", "Fix", "Tests"]);
    assert_eq!(headings("feature", false), ["Why", "What", "Done when"]);
    assert_eq!(
        headings("feature", true),
        ["Design", "Contract", "Tests", "Out of scope"]
    );
    assert_eq!(
        headings("spike", false),
        ["Question", "Why now", "Time limit"]
    );
    assert_eq!(headings("spike", true), ["Approach", "Findings"]);
}

#[test]
fn install_writes_what_is_missing_and_never_changes_a_file() {
    let sb = project(&[("bug.md", "Mine\n"), ("chore.md", "Text\n")]);
    fs::create_dir(dir(&sb).join("spike.spec.md")).unwrap();
    symlink("nowhere.md", dir(&sb).join("spike.md")).unwrap();
    let resolved = sb.resolved();
    let statuses = |out: &Output| -> Vec<Value> {
        let rows = out.data["templates"].as_array().unwrap();
        rows.iter().map(|row| row["status"].clone()).collect()
    };
    let out = install_with(&resolved).unwrap();
    assert_eq!(
        statuses(&out),
        ["kept", "written", "written", "written", "kept", "kept"]
    );
    let after = files(&dir(&sb));
    assert_eq!(after["bug.md"], b"Mine\n");
    assert!(!dir(&sb).join("nowhere.md").exists());
    assert_eq!(after.len(), 7);
    let out = install_with(&resolved).unwrap();
    assert_eq!(statuses(&out), ["kept"; 6]);
    assert_eq!(files(&dir(&sb)), after);
    let line = format!(
        "template: {}/bug.md (kept)",
        resolved.task_dir.join("_templates").display()
    );
    assert_eq!(out.markdown.lines().next(), Some(line.as_str()));
}

#[test]
fn init_writes_them_into_a_new_project_only() {
    let world = common::World::new();
    let mut registry = world.registry();
    let mut init = |root: &Path, request: InitRequest| {
        let path = root.to_str();
        let request = InitRequest { path, ..request };
        init_with(request, &world.home(), &world.home(), &mut registry).expect("init")
    };
    let with = world.dir("with");
    let request = InitRequest {
        task_dir: Some("tickets"),
        ..InitRequest::new("AAA")
    };
    let out = init(&with, request);
    let dir = with.canonicalize().unwrap().join("tickets/_templates");
    assert_eq!(files(&dir).into_keys().collect::<Vec<_>>(), BUILTIN);
    for file in BUILTIN {
        let line = format!("template: {} (written)", dir.join(file).display());
        assert!(out.markdown.lines().any(|l| l == line), "{}", out.markdown);
    }
    assert_eq!(out.data["templates"].as_array().unwrap().len(), 6);
    // The project is there: none, whatever was removed.
    fs::remove_dir_all(&dir).unwrap();
    for force_register in [false, true] {
        let out = init(
            &with,
            InitRequest {
                force_register,
                ..request
            },
        );
        assert_eq!(out.data["templates"], json!([]));
        assert!(!out.markdown.contains("template: "), "{}", out.markdown);
    }
    assert!(!dir.exists());

    let without = world.dir("without");
    let out = init(
        &without,
        InitRequest {
            templates: false,
            ..InitRequest::new("BBB")
        },
    );
    assert_eq!(out.data["templates"], json!([]));
    assert!(!out.markdown.contains("template: "));
    assert!(!without.join("docs/tasks/_templates").exists());
    assert_eq!(install(&without.join("docs/tasks")).unwrap().len(), 6);
}

// --- nobody's mirror -----------------------------------------------------------------

#[test]
fn sync_in_every_form_leaves_the_folder_alone() {
    let sb = project(&[
        ("chore.md", "---\ntitle: Chore\n---\nText\n"),
        ("broken.md", "---\n"),
    ]);
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "One");
    let before = files(&dir(&sb));
    for (all, repair, reindex) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let out = sync_with(&resolved, all, repair, reindex).unwrap();
        assert!(!out.needs_attention_code(), "{}", out.markdown);
        assert_eq!(files(&dir(&sb)), before);
    }
    // Another clone adopts the tickets, not the templates.
    let world = common::World::new();
    let root = world.dir("clone");
    common::copy_tree(sb.task_dir(), &root.join("docs/tasks"));
    let mut registry = world.registry();
    common::sandbox::init_project(&world, &mut registry, "TCK", &root, None);
    let clone = common::sandbox::resolve_at(&world.registry_path(), &root);
    let templates = root.join("docs/tasks/_templates");
    assert_eq!(files(&templates), before, "init adds none to a backlog");
    let out = sync_with(&clone, false, false, false).unwrap();
    assert!(!out.needs_attention_code(), "{}", out.markdown);
    assert!(clone.store.get_ticket(&id).unwrap().is_some());
    assert_eq!(files(&templates), before);
}
