//! TCK-0008 in-process command tests (everything injected): the one-line
//! summary + JSON envelope shapes of add/rename/delete, the `theme list`
//! markdown table (exact, deterministic) and JSON rows, the Q-012 rename
//! story end to end (referenced ticket keeps rendering its slug, the ticket
//! row stays byte-identical, the registry reflects the new name), the
//! delete-guard bullets, and the command-level error surface. Hermeticity:
//! tempdir home/registry/project per test (the `task_commands.rs`
//! convention).

use std::path::PathBuf;

use tempfile::{tempdir, TempDir};

use ticket::error::ErrorKind;
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::{NewTheme, ThemePatch};
use ticket::task::{new_with, show_with};
use ticket::theme::{add_with, delete_with, list_with, rename_with};

// --- sandbox ------------------------------------------------------------------

struct Sandbox {
    _home: TempDir,
    _registry_dir: TempDir,
    _project: TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
}

impl Sandbox {
    fn new() -> Sandbox {
        let home = tempdir().unwrap();
        let registry_dir = tempdir().unwrap();
        let project = tempdir().unwrap();
        let registry_path = registry_dir.path().join("projects.toml");
        let project_path = project.path().to_path_buf();
        let mut registry = Registry::at(&registry_path).unwrap();
        init_with(
            "TCK",
            Some(project_path.to_str().unwrap()),
            None,
            false,
            home.path(),
            &std::env::temp_dir(),
            &mut registry,
        )
        .unwrap();
        Sandbox {
            _home: home,
            _registry_dir: registry_dir,
            _project: project,
            registry_path,
            project_path,
        }
    }

    fn resolved(&self) -> ResolvedProject {
        let registry = Registry::at(&self.registry_path).unwrap();
        resolve_with(None, &self.project_path, &registry).unwrap()
    }
}

// --- output shapes --------------------------------------------------------------

#[test]
fn add_prints_one_line_summary_with_theme_json() {
    let sb = Sandbox::new();
    let resolved = sb.resolved();
    let out = add_with(
        &resolved,
        NewTheme {
            name: "Cli UX".to_string(),
            slug: None,
            description: Some("Look and feel".to_string()),
            color: Some("#A1B2C3".to_string()),
        },
    )
    .unwrap();
    assert_eq!(out.markdown, "theme added: cli-ux (Cli UX)");
    assert_eq!(out.data["slug"], "cli-ux");
    assert_eq!(out.data["name"], "Cli UX");
    assert_eq!(out.data["description"], "Look and feel");
    assert_eq!(out.data["color"], "#a1b2c3", "hex folded lowercase");
}

#[test]
fn rename_prints_summary_and_changed_lines() {
    let sb = Sandbox::new();
    let resolved = sb.resolved();
    let out = rename_with(
        &resolved,
        "cli",
        ThemePatch {
            name: Some("Command line".to_string()),
            description: Some(Some("All CLI surfaces".to_string())),
            color: Some(Some("#00ff00".to_string())),
        },
    )
    .unwrap();
    assert_eq!(
        out.markdown,
        "theme updated: cli (Command line)\n\
         changed: name: CLI -> Command line\n\
         changed: description: (none) -> All CLI surfaces\n\
         changed: color: (none) -> #00ff00"
    );
    assert_eq!(out.data["theme"]["slug"], "cli");
    assert_eq!(out.data["theme"]["name"], "Command line");
    assert_eq!(out.data["changed"][0], "name: CLI -> Command line");

    // A second rename changing only one field prints one changed line.
    let out = rename_with(
        &resolved,
        "cli",
        ThemePatch {
            name: Some("CLI".to_string()),
            description: None,
            color: None,
        },
    )
    .unwrap();
    assert_eq!(
        out.markdown,
        "theme updated: cli (CLI)\nchanged: name: Command line -> CLI"
    );
}

#[test]
fn delete_prints_one_line_summary() {
    let sb = Sandbox::new();
    let resolved = sb.resolved();
    let out = delete_with(&resolved, "web-ui").unwrap();
    assert_eq!(out.markdown, "theme deleted: web-ui");
    assert_eq!(out.data["deleted"], "web-ui");
}

// --- list -----------------------------------------------------------------------

#[test]
fn list_renders_the_exact_seeded_table_and_json_rows() {
    let sb = Sandbox::new();
    let resolved = sb.resolved();
    let out = list_with(&resolved).unwrap();
    assert_eq!(
        out.markdown,
        "| slug | name | description | color | tickets |\n\
         | --- | --- | --- | --- | --- |\n\
         | agent-integration | Agent integration | - | - | 0 |\n\
         | cli | CLI | - | - | 0 |\n\
         | comments-questions | Comments & questions | - | - | 0 |\n\
         | core | Core | - | - | 0 |\n\
         | mirror-sync | Mirror sync | - | - | 0 |\n\
         | quality | Quality | - | - | 0 |\n\
         | search | Search | - | - | 0 |\n\
         | storage | Storage | - | - | 0 |\n\
         | web-ui | Web UI | - | - | 0 |"
    );
    let rows = out.data.as_array().unwrap();
    assert_eq!(rows.len(), 9, "list is never empty on a fresh project");
    assert_eq!(
        rows[1],
        serde_json::json!({
            "slug": "cli",
            "name": "CLI",
            "description": null,
            "color": null,
            "tickets": 0,
        })
    );

    // Rows carry description/color/tickets once the registry grows.
    add_with(
        &resolved,
        NewTheme {
            name: "Cli UX".to_string(),
            slug: None,
            description: Some("Look and feel".to_string()),
            color: Some("#a1b2c3".to_string()),
        },
    )
    .unwrap();
    new_with(
        &mut sb.resolved(),
        "Themed",
        TicketStatus::Todo,
        Some("cli-ux"),
        None,
    )
    .unwrap();
    let out = list_with(&resolved).unwrap();
    assert!(out
        .markdown
        .contains("| cli-ux | Cli UX | Look and feel | #a1b2c3 | 1 |"));
    // A pipe inside a description cannot split the cell.
    rename_with(
        &resolved,
        "cli-ux",
        ThemePatch {
            name: None,
            description: Some(Some("a | b".to_string())),
            color: None,
        },
    )
    .unwrap();
    let out = list_with(&resolved).unwrap();
    assert!(out
        .markdown
        .contains("| cli-ux | Cli UX | a \\| b | #a1b2c3 | 1 |"));
}

// --- rename of a referenced theme (spec: rendering updated, rows untouched) ------

#[test]
fn rename_of_referenced_theme_updates_the_registry_not_the_ticket() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let created = new_with(
        &mut resolved,
        "Uses the cli theme",
        TicketStatus::Todo,
        Some("cli"),
        None,
    )
    .unwrap();
    let id = created.data["id"].as_str().unwrap().to_string();
    let ticket_before = resolved.store.get_ticket(&id).unwrap().unwrap();
    let show_before = show_with(&mut resolved, &id).unwrap();

    rename_with(
        &resolved,
        "cli",
        ThemePatch {
            name: Some("Command line".to_string()),
            description: None,
            color: None,
        },
    )
    .unwrap();

    // The ticket row is byte-identical (TCK-0005 invariance) and keeps
    // rendering its slug — tickets render slugs (stable identity), the
    // registry is where names live (TCK-0009 owns any render change).
    let ticket_after = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket_after, ticket_before);
    let show_after = show_with(&mut resolved, &id).unwrap();
    assert_eq!(show_after.markdown, show_before.markdown);
    assert!(show_after.markdown.contains("theme: cli ·"));

    // The registry reflects the new name.
    let list = list_with(&resolved).unwrap();
    assert!(list.markdown.contains("| cli | Command line | - | - | 1 |"));
}

// --- command-level error surface --------------------------------------------------

#[test]
fn rename_without_fields_refuses_and_restates_the_slug_rule() {
    let sb = Sandbox::new();
    let resolved = sb.resolved();
    let err = rename_with(&resolved, "cli", ThemePatch::default()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message.contains("the slug is the stable identity"),
        "{}",
        err.message
    );
}

#[test]
fn delete_guard_error_lists_referrers_as_bullets() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let one = new_with(
        &mut resolved,
        "One",
        TicketStatus::Todo,
        Some("search"),
        None,
    )
    .unwrap();
    let two = new_with(
        &mut resolved,
        "Two",
        TicketStatus::Todo,
        Some("search"),
        None,
    )
    .unwrap();
    let err = delete_with(&resolved, "search").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(
        err.message.contains("referenced by 2 ticket(s)"),
        "{}",
        err.message
    );
    for (out, title) in [(&one, "One"), (&two, "Two")] {
        let id = out.data["id"].as_str().unwrap();
        let bullet = format!("- {id} · {title}");
        assert!(err.message.contains(&bullet), "{}", err.message);
    }
    let one = one.data["id"].as_str().unwrap().to_string();
    let two = two.data["id"].as_str().unwrap().to_string();
    let mut no_prompt = || -> std::io::Result<String> { panic!("no confirmation prompt") };

    // A tombstoned referrer still blocks (its data comes back on restore).
    ticket::task::delete_with(&mut resolved, &one, false, false, false, &mut no_prompt).unwrap();
    let err = delete_with(&resolved, "search").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(
        err.message.contains("referenced by 2 ticket(s)")
            && err.message.contains(&format!("- {one} · One")),
        "{}",
        err.message
    );

    // Purging both referrers unblocks the delete; a second delete is
    // NotFound.
    for id in [&one, &two] {
        ticket::task::delete_with(&mut resolved, id, true, true, false, &mut no_prompt).unwrap();
    }
    let out = delete_with(&resolved, "search").unwrap();
    assert_eq!(out.markdown, "theme deleted: search");
    let err = delete_with(&resolved, "search").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(
        err.message.contains("theme \"search\" not found"),
        "{}",
        err.message
    );

    // Documented recovery: re-add with the same slug, and ticket writes
    // against it work again.
    let out = add_with(
        &resolved,
        NewTheme {
            name: "Search again".to_string(),
            slug: Some("search".to_string()),
            description: None,
            color: None,
        },
    )
    .unwrap();
    assert_eq!(out.markdown, "theme added: search (Search again)");
    new_with(
        &mut resolved,
        "Searcher",
        TicketStatus::Todo,
        Some("search"),
        None,
    )
    .unwrap();
}
