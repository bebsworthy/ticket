//! TCK-0008 in-process command tests (everything injected): the one-line
//! summary + JSON envelope shapes of add/rename/delete, the `theme list`
//! markdown table (exact, deterministic) and JSON rows, the Q-012 rename
//! story end to end (referenced ticket keeps rendering its slug, the ticket
//! row stays byte-identical, the registry reflects the new name), the
//! delete-guard bullets, and the command-level error surface. Hermeticity:
//! tempdir home/registry/project per test (the `task_commands.rs`
//! convention).

use crate::common;
use common::Sandbox;

use ticket::error::ErrorKind;
use ticket::model::TicketStatus;
use ticket::store::{NewTheme, ThemePatch};
use ticket::task::{new_with, show_with};
use ticket::theme::{add_with, delete_with, list_with, rename_with};

// --- sandbox ------------------------------------------------------------------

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

// --- TCK-5cra: a refused theme op writes nothing ------------------------------------

fn themes_dir(resolved: &ticket::project::resolution::ResolvedProject) -> std::path::PathBuf {
    resolved.task_dir.join("_themes")
}

fn theme_files(resolved: &ticket::project::resolution::ResolvedProject) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(themes_dir(resolved))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn patch_name(name: &str) -> ThemePatch {
    ThemePatch {
        name: Some(name.to_string()),
        description: None,
        color: None,
    }
}

#[test]
fn a_refused_theme_op_exports_nothing() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    new_with(
        &mut resolved,
        "Uses search",
        TicketStatus::Todo,
        Some("search"),
        None,
    )
    .unwrap();
    let before = common::api::dump_db_raw(sb.root());
    let refusals = [
        (
            add_with(
                &resolved,
                NewTheme {
                    name: "Core again".to_string(),
                    slug: Some("core".to_string()),
                    description: None,
                    color: None,
                },
            )
            .unwrap_err(),
            ErrorKind::Conflict,
        ),
        (
            rename_with(&resolved, "nope", patch_name("New")).unwrap_err(),
            ErrorKind::NotFound,
        ),
        (
            rename_with(&resolved, "core", ThemePatch::default()).unwrap_err(),
            ErrorKind::Invalid,
        ),
        (
            delete_with(&resolved, "nope").unwrap_err(),
            ErrorKind::NotFound,
        ),
        (
            delete_with(&resolved, "search").unwrap_err(),
            ErrorKind::Conflict,
        ),
    ];
    for (err, kind) in refusals {
        assert_eq!(err.kind, kind, "{}", err.message);
    }
    assert!(
        !themes_dir(&resolved).exists(),
        "no seed export: {:?}",
        theme_files(&resolved)
    );
    assert_eq!(common::api::dump_db_raw(sb.root()), before);
}

#[test]
fn a_successful_theme_op_still_exports_the_seeds() {
    let sb = Sandbox::new();
    let resolved = sb.resolved();
    assert!(!themes_dir(&resolved).exists());
    rename_with(&resolved, "core", patch_name("Kernel")).unwrap();
    let files = theme_files(&resolved);
    assert_eq!(files.len(), 9, "{files:?}");
    let core = std::fs::read_to_string(themes_dir(&resolved).join("core.toml")).unwrap();
    assert!(core.contains("name = \"Kernel\""), "{core}");
}

#[test]
fn a_pulled_theme_file_lets_the_op_naming_it_succeed() {
    let sb = Sandbox::new();
    let resolved = sb.resolved();
    // The registry is exported (as after any earlier sync); then another
    // clone's new theme file arrives.
    ticket::sync::sync_with(&resolved, false, false, false).unwrap();
    let pulled = themes_dir(&resolved).join("pulled.toml");
    std::fs::write(&pulled, "name = \"Pulled\"\n").unwrap();
    assert!(resolved.store.get_theme("pulled").unwrap().is_none());

    // The pending import decides the verdict: rename imports, then renames.
    let out = rename_with(&resolved, "pulled", patch_name("Renamed")).unwrap();
    assert_eq!(
        out.markdown,
        "theme updated: pulled (Renamed)\nchanged: name: Pulled -> Renamed"
    );
    assert_eq!(out.notes.len(), 1, "the import note: {:?}", out.notes);
    let file = std::fs::read_to_string(&pulled).unwrap();
    assert!(file.contains("name = \"Renamed\""), "{file}");

    // Another pulled file: delete imports it, then deletes it.
    let gone = themes_dir(&resolved).join("gone.toml");
    std::fs::write(&gone, "name = \"Gone\"\n").unwrap();
    delete_with(&resolved, "gone").unwrap();
    assert!(!gone.exists());
    assert!(resolved.store.get_theme("gone").unwrap().is_none());

    // q-wtwk15p's default (FAILED_COMMAND_KEEPS_PENDING_IMPORTS): an add
    // colliding with a pulled file is judged after the import — refused,
    // and the import stays.
    std::fs::write(themes_dir(&resolved).join("late.toml"), "name = \"Late\"\n").unwrap();
    let err = add_with(
        &resolved,
        NewTheme {
            name: "Late".to_string(),
            slug: None,
            description: None,
            color: None,
        },
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict, "{}", err.message);
    assert_eq!(
        resolved
            .store
            .get_theme("late")
            .unwrap()
            .map(|theme| theme.name),
        Some("Late".to_string())
    );
}
