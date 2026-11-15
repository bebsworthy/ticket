//! TCK-0008 end-to-end tests through the real binary (real exit codes):
//! the add/rename/delete flows with derivation + full error matrix
//! (derivation-empty, slug validation, collisions with suggestions, color),
//! the `theme list` table + JSON envelope determinism, the mandated rename
//! help sentence (Q-012), the delete guard's exit code and stream (its
//! tombstone/purge/re-add rules live in `theme_commands.rs`), and the
//! registry validation on ticket writes (exact unknown-theme errors for
//! `task new --theme` and `update {"theme": …}`). Hermeticity: tempdir
//! registry + projects via `$TICKET_REGISTRY` child-process env (the
//! `task_cli.rs` convention).

use assert_cmd::Command;
use predicates::boolean::PredicateBooleanExt;
use predicates::str::{contains, is_empty};
use tempfile::{tempdir, TempDir};

fn ticket(registry: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
    cmd.env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        // TCK-0137: hermetic actor (no developer git identity).
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("TICKET_ACTOR")
        .env_remove("TICKET_PROJECT");
    cmd
}

/// Fresh registry tempdir + initialized project; returns (registry, project).
fn sandbox() -> (TempDir, TempDir) {
    let registry = tempdir().unwrap();
    let project = tempdir().unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["init", "TCK"])
        .assert()
        .code(0);
    (registry, project)
}

/// Run one ticket command inside `project`.
fn run(registry: &TempDir, project: &TempDir, args: &[&str]) -> assert_cmd::assert::Assert {
    ticket(registry)
        .current_dir(project.path())
        .args(args)
        .assert()
}

/// `task new …` and return the new id (TCK-0128: ids are random).
fn new_id(registry: &TempDir, project: &TempDir, args: &[&str]) -> String {
    let out = run(registry, project, args)
        .code(0)
        .get_output()
        .stdout
        .clone();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_string()
}

// --- list ----------------------------------------------------------------------

#[test]
fn theme_list_on_fresh_project_shows_the_nine_seeded_themes() {
    let (registry, project) = sandbox();
    run(&registry, &project, &["theme", "list"])
        .code(0)
        .stdout(concat!(
            "| slug | name | description | color | tickets |\n",
            "| --- | --- | --- | --- | --- |\n",
            "| agent-integration | Agent integration | - | - | 0 |\n",
            "| cli | CLI | - | - | 0 |\n",
            "| comments-questions | Comments & questions | - | - | 0 |\n",
            "| core | Core | - | - | 0 |\n",
            "| mirror-sync | Mirror sync | - | - | 0 |\n",
            "| quality | Quality | - | - | 0 |\n",
            "| search | Search | - | - | 0 |\n",
            "| storage | Storage | - | - | 0 |\n",
            "| web-ui | Web UI | - | - | 0 |\n",
        ));
}

#[test]
fn theme_list_json_envelope_is_deterministic() {
    let (registry, project) = sandbox();
    run(
        &registry,
        &project,
        &["task", "new", "Themed", "--theme", "cli"],
    )
    .code(0);
    let first = run(&registry, &project, &["--json", "theme", "list"])
        .code(0)
        .stdout(contains(concat!(
            "{\"ok\":true,\"data\":[",
            "{\"color\":null,\"description\":null,\"name\":\"Agent integration\",",
            "\"slug\":\"agent-integration\",\"tickets\":0},",
            "{\"color\":null,\"description\":null,\"name\":\"CLI\",\"slug\":\"cli\",\"tickets\":1}",
        )))
        .get_output()
        .stdout
        .clone();

    let second = run(&registry, &project, &["--json", "theme", "list"])
        .code(0)
        .get_output()
        .stdout
        .clone();

    assert_eq!(first, second, "two runs print identical bytes");
    assert!(String::from_utf8_lossy(&first).ends_with("]}\n"));
}

// --- add ------------------------------------------------------------------------

#[test]
fn theme_add_flow_with_derivation_description_and_color() {
    let (registry, project) = sandbox();
    run(
        &registry,
        &project,
        &[
            "theme",
            "add",
            "Cli UX",
            "--description",
            "Look and feel",
            "--color",
            "#A1B2C3",
        ],
    )
    .code(0)
    .stdout("theme added: cli-ux (Cli UX)\n");

    // Uppercase hex folded, slug derived, row visible in the table.
    run(&registry, &project, &["theme", "list"])
        .code(0)
        .stdout(contains(
            "| cli-ux | Cli UX | Look and feel | #a1b2c3 | 0 |",
        ));

    // JSON envelope of add.
    run(
        &registry,
        &project,
        &["--json", "theme", "add", "Web portal", "--slug", "portal"],
    )
    .code(0)
    .stdout(concat!(
        "{\"ok\":true,\"data\":",
        "{\"color\":null,\"description\":null,\"name\":\"Web portal\",\"slug\":\"portal\"}}\n",
    ));
}

#[test]
fn theme_add_error_matrix() {
    let (registry, project) = sandbox();
    // Punctuation-only name derives nothing → ask for --slug.
    run(&registry, &project, &["theme", "add", "!!! ,,, ???"])
        .code(1)
        .stdout(is_empty())
        .stderr(contains(
            "error: cannot derive a slug from name \"!!! ,,, ???\"",
        ))
        .stderr(contains("pass an explicit --slug"));
    // Explicit slug matrix: leading dash, uppercase, too long, bad charset.
    run(
        &registry,
        &project,
        &["theme", "add", "Bad one", "--slug=-nope"], // '=' form: a bare
                                                      // "-nope" value would be eaten as flags by the arg parser
    )
    .code(1)
    .stderr(contains(
        "invalid slug \"-nope\": must match ^[a-z0-9][a-z0-9-]*$",
    ));
    run(
        &registry,
        &project,
        &["theme", "add", "Bad two", "--slug", "Nope"],
    )
    .code(1)
    .stderr(contains("invalid slug \"Nope\""));
    run(
        &registry,
        &project,
        &[
            "theme",
            "add",
            "Bad three",
            "--slug",
            "a23456789012345678901234567890123",
        ],
    )
    .code(1)
    .stderr(contains("at most 32 characters"));
    run(
        &registry,
        &project,
        &["theme", "add", "Bad four", "--slug", "no spaces"],
    )
    .code(1)
    .stderr(contains("invalid slug \"no spaces\""));
    // 32 chars + trailing dash are legal.
    run(
        &registry,
        &project,
        &[
            "theme",
            "add",
            "Edge ok",
            "--slug",
            "a234567890123456789012345678901-",
        ],
    )
    .code(0)
    .stdout("theme added: a234567890123456789012345678901- (Edge ok)\n");
    // Bad color.
    run(
        &registry,
        &project,
        &["theme", "add", "Bad color", "--color", "#12345"],
    )
    .code(1)
    .stderr(contains("invalid color \"#12345\": must be #rrggbb"));
    // Derived-slug-too-long asks for --slug.
    run(
        &registry,
        &project,
        &[
            "theme",
            "add",
            "A Very Long Theme Name That Derives Way Past Thirty Two Characters",
        ],
    )
    .code(1)
    .stderr(contains("pass an explicit --slug"));
    // JSON error envelope: code invalid.
    run(&registry, &project, &["--json", "theme", "add", "!!!"])
        .code(1)
        .stderr(is_empty())
        .stdout(contains("\"code\":\"invalid\""));
}

#[test]
fn theme_add_collision_conflicts_with_suggestions() {
    let (registry, project) = sandbox();
    run(
        &registry,
        &project,
        &["theme", "add", "Mirror sync 2", "--slug", "mirror-sync-2"],
    )
    .code(0);
    // Collide by explicit slug; the seed `mirror-sync` is the suggestion.
    run(
        &registry,
        &project,
        &["theme", "add", "Mirror sync two", "--slug", "mirror-sync-2"],
    )
    .code(1)
    .stdout(is_empty())
    .stderr(contains(
        "error: theme \"mirror-sync-2\" already exists (name: \"Mirror sync 2\")",
    ))
    .stderr(contains("similar: mirror-sync"));
    // Exact-seed collision without similar slugs points at the registry.
    run(&registry, &project, &["theme", "add", "Core"])
        .code(1)
        .stderr(contains("theme \"core\" already exists (name: \"Core\")"))
        .stderr(contains("see `ticket theme list`"));
    // JSON envelope carries code conflict + suggestions.
    run(
        &registry,
        &project,
        &[
            "--json",
            "theme",
            "add",
            "Mirror sync two",
            "--slug",
            "mirror-sync-2",
        ],
    )
    .code(1)
    .stderr(is_empty())
    .stdout(contains("\"code\":\"conflict\""))
    .stdout(contains("\"suggestions\":[\"mirror-sync\"]"));
}

// --- rename ---------------------------------------------------------------------

#[test]
fn theme_rename_flow_help_sentence_and_errors() {
    let (registry, project) = sandbox();
    // The mandated help sentence (Q-012, kept visible).
    run(&registry, &project, &["theme", "rename", "--help"])
        .code(0)
        .stdout(contains(
            "The slug is the stable identity and never changes",
        ))
        .stdout(contains(
            "to \"rename the slug\", add a new theme and update the tickets",
        ));

    run(
        &registry,
        &project,
        &[
            "theme",
            "rename",
            "cli",
            "--name",
            "Command line",
            "--description",
            "All CLI surfaces",
            "--color",
            "#00ff00",
        ],
    )
    .code(0)
    .stdout(concat!(
        "theme updated: cli (Command line)\n",
        "changed: name: CLI -> Command line\n",
        "changed: description: (none) -> All CLI surfaces\n",
        "changed: color: (none) -> #00ff00\n",
    ));
    run(&registry, &project, &["theme", "list"])
        .code(0)
        .stdout(contains(
            "| cli | Command line | All CLI surfaces | #00ff00 | 0 |",
        ));

    // Clearing via empty strings.
    run(
        &registry,
        &project,
        &["theme", "rename", "cli", "--description", "", "--color", ""],
    )
    .code(0)
    .stdout(contains("changed: description: All CLI surfaces -> (none)"))
    .stdout(contains("changed: color: #00ff00 -> (none)"));

    // No fields → Invalid restating the slug rule.
    run(&registry, &project, &["theme", "rename", "cli"])
        .code(1)
        .stdout(is_empty())
        .stderr(contains("error: nothing to change"))
        .stderr(contains(
            "the slug is the stable identity and never changes",
        ));
    // Unknown slug → NotFound.
    run(
        &registry,
        &project,
        &["theme", "rename", "ghost", "--name", "Nope"],
    )
    .code(1)
    .stderr(contains("error: theme \"ghost\" not found"));
    // Bad color mid-rename.
    run(
        &registry,
        &project,
        &["theme", "rename", "cli", "--color", "red"],
    )
    .code(1)
    .stderr(contains("invalid color \"red\""));
    // Empty name rejected.
    run(
        &registry,
        &project,
        &["theme", "rename", "cli", "--name", " "],
    )
    .code(1)
    .stderr(contains("theme name cannot be empty"));
}

// --- delete ---------------------------------------------------------------------

/// Wiring only (the bullets, the tombstone/purge rules and the re-add
/// recovery are pinned in `theme_commands.rs`): the delete guard is a
/// Conflict that exits 1 with the error on stderr and nothing on stdout.
#[test]
fn theme_delete_guard_exits_1_on_stderr() {
    let (registry, project) = sandbox();
    let one = new_id(
        &registry,
        &project,
        &["task", "new", "One", "--theme", "search"],
    );
    run(&registry, &project, &["theme", "delete", "search"])
        .code(1)
        .stdout(is_empty())
        .stderr(contains(
            "error: theme \"search\" is referenced by 1 ticket(s)",
        ))
        .stderr(contains(format!("- {one} · One")));
}

#[test]
fn theme_delete_unreferenced_and_delete_help_documents_recovery() {
    let (registry, project) = sandbox();
    run(&registry, &project, &["theme", "delete", "--help"])
        .code(0)
        .stdout(contains("recoverable only by re-adding"))
        .stdout(contains("blocked while tickets reference it"));
    run(&registry, &project, &["theme", "add", "Scratch"])
        .code(0)
        .stdout("theme added: scratch (Scratch)\n");
    run(&registry, &project, &["theme", "delete", "scratch"])
        .code(0)
        .stdout("theme deleted: scratch\n");
    run(&registry, &project, &["theme", "list"])
        .code(0)
        .stdout(predicates::str::contains("| scratch |").not());
}

// --- registry validation on ticket writes (TCK-0004 behavior, pinned here) -------

#[test]
fn ticket_writes_validate_against_the_registry_with_exact_errors() {
    let (registry, project) = sandbox();
    // `task new --theme X`: exact error.
    run(
        &registry,
        &project,
        &["task", "new", "Bad theme", "--theme", "no-such"],
    )
    .code(1)
    .stdout(is_empty())
    .stderr(contains(
        "error: unknown theme \"no-such\" — themes must exist before tickets reference them \
             (`ticket theme list` shows the registry)",
    ));
    // `update {"theme": X}`: same validation, same error.
    let ok = new_id(
        &registry,
        &project,
        &["task", "new", "Ok", "--theme", "cli"],
    );
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &ok, "update"])
        .write_stdin(r#"{"theme": "also-nope"}"#)
        .assert()
        .code(1)
        .stderr(contains(
            "error: unknown theme \"also-nope\" — themes must exist before tickets reference them \
             (`ticket theme list` shows the registry)",
        ));
    // After a theme is deleted, ticket writes referencing it fail the same
    // way (registry is the single source of truth).
    run(&registry, &project, &["theme", "delete", "cli"])
        .code(1)
        .stderr(contains("referenced by 1 ticket(s)"))
        .stderr(contains(format!("- {ok} · Ok")));
}

/// TCK-0132: every theme op writes or removes its
/// `<task_dir>/_themes/<slug>.toml` (the registry mirror); a hand edit of
/// the file imports on the next sync; a hand-edited file is never
/// overwritten by an op (the op's own pre-pass imports it first).
#[test]
fn theme_ops_mirror_the_registry_file() {
    let (registry, project) = sandbox();
    let dir = project.path().join("docs/tasks/_themes");
    run(
        &registry,
        &project,
        &["theme", "add", "Mirror me", "--color", "#AA00BB"],
    )
    .code(0);
    let file = dir.join("mirror-me.toml");
    let text = std::fs::read_to_string(&file).expect("theme file written");
    assert_eq!(
        text,
        "# generated by ticket; theme mirror-me — hand edits import (SPEC §4.5)\n\
         name = \"Mirror me\"\ncolor = \"#aa00bb\"\n"
    );
    assert!(
        dir.join("core.toml").is_file(),
        "the first op writes every theme"
    );
    run(
        &registry,
        &project,
        &["theme", "rename", "mirror-me", "--name", "Mirrored"],
    )
    .code(0);
    assert!(std::fs::read_to_string(&file)
        .unwrap()
        .contains("name = \"Mirrored\""));
    std::fs::write(
        &file,
        std::fs::read_to_string(&file)
            .unwrap()
            .replace("Mirrored", "Edited"),
    )
    .unwrap();
    run(&registry, &project, &["sync"])
        .code(0)
        .stdout(contains("_themes/mirror-me.toml · name changed"));
    run(&registry, &project, &["theme", "list"])
        .code(0)
        .stdout(contains("| mirror-me | Edited |"));
    run(&registry, &project, &["theme", "delete", "mirror-me"]).code(0);
    assert!(!file.exists(), "the file goes with the theme");
    run(&registry, &project, &["sync"]).code(0);
}
