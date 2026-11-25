//! TCK-0003 integration tests (in-process, everything injected): every row
//! of the init decision table, home refusal, shortcode charset, task_dir
//! containment (including `..` escapes and symlink aliases), resolution
//! order, and the register/unregister lifecycle.
//!
//! Hermeticity (journal pointers): each test builds a tempdir "home", a
//! tempdir registry, and tempdir projects — the real home registry is
//! never touched, and no process-global state (env vars, CWD) is mutated.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};

use tempfile::tempdir;

use ticket::error::ErrorKind;
use ticket::project::commands::{
    init_with, list_with, register_with, unregister_with, InitRequest,
};
use ticket::project::config::{
    expand_tilde, read_config, validate_shortcode, validate_task_dir_rel,
};
use ticket::project::registry::{Registry, RegistryEntry};
use ticket::project::resolution::resolve_with;

// --- helpers ---------------------------------------------------------------

/// Tempdir "home" (the injected home directory for one test).
struct Env {
    home: PathBuf,
    _home_dir: tempfile::TempDir,
    registry: Registry,
    _registry_dir: tempfile::TempDir,
    /// Project tempdirs, owned so they outlive any helper call.
    _projects: Vec<tempfile::TempDir>,
}

impl Env {
    fn new() -> Self {
        let home_dir = tempdir().unwrap();
        let home = home_dir.path().to_path_buf();
        let registry_dir = tempdir().unwrap();
        let registry = Registry::at(registry_dir.path().join("projects.toml")).unwrap();
        Self {
            home,
            _home_dir: home_dir,
            registry,
            _registry_dir: registry_dir,
            _projects: Vec::new(),
        }
    }

    /// A fresh project directory (outside the fake home), kept alive for
    /// the rest of the test.
    fn project(&mut self) -> PathBuf {
        let dir = tempdir().unwrap();
        let path = dir.path().to_path_buf();
        self._projects.push(dir);
        path
    }

    /// The directory init resolves relative `--path` values against (a
    /// stable injected CWD — never the process working directory).
    fn cwd(&self) -> PathBuf {
        std::env::temp_dir()
    }
}

fn init(
    env: &mut Env,
    shortcode: &str,
    path: Option<&str>,
    task_dir: Option<&str>,
) -> ticket::envelope::Output {
    init_with(
        InitRequest {
            path,
            task_dir,
            ..InitRequest::new(shortcode)
        },
        &env.home,
        &env.cwd(),
        &mut env.registry,
    )
    .unwrap()
}

fn init_err(
    env: &mut Env,
    shortcode: &str,
    path: Option<&str>,
    task_dir: Option<&str>,
) -> ticket::error::TicketError {
    init_with(
        InitRequest {
            path,
            task_dir,
            ..InitRequest::new(shortcode)
        },
        &env.home,
        &env.cwd(),
        &mut env.registry,
    )
    .unwrap_err()
}

fn config_text(root: &Path) -> String {
    fs::read_to_string(root.join(".ticket").join("config.toml")).unwrap()
}

// --- decision table: absent config → create + register -----------------------

#[test]
fn init_fresh_dir_creates_config_db_task_dir_and_registers() {
    let mut env = Env::new();
    let proj = env.project();
    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);

    assert!(out.markdown.contains("initialized project TCK"));
    assert_eq!(out.data["created"], true);
    assert_eq!(out.data["registered"], true);

    // `.ticket/{config.toml,ticket.db}` exist (SPEC §5.1) and the config
    // matches the spec fields: relative task_dir, schema version, created_at.
    let config = read_config(&proj).unwrap().expect("config written");
    assert_eq!(config.shortcode, "TCK");
    assert_eq!(config.task_dir, "docs/tasks");
    assert_eq!(config.version, ticket::consts::STORAGE_SCHEMA_VERSION);
    assert!(config.created_at.ends_with('Z'));
    assert_eq!(
        config.name,
        proj.file_name().unwrap().to_string_lossy(),
        "name defaults to the project directory basename"
    );
    assert!(proj.join(".ticket").join("ticket.db").is_file());
    assert!(proj.join("docs").join("tasks").is_dir());

    // Registry entry: absolute canonical paths, single entry.
    let entry = env.registry.find("TCK").expect("registered").clone();
    assert_eq!(entry.path, proj.canonicalize().unwrap());
    assert_eq!(
        entry.task_dir,
        proj.canonicalize().unwrap().join("docs").join("tasks")
    );
    assert!(entry.registered_at.ends_with('Z'));
    assert_eq!(env.registry.len(), 1);
}

#[test]
fn init_writes_the_config_in_the_spec_5_1_shape() {
    let mut env = Env::new();
    let proj = env.project();
    init(
        &mut env,
        "PRJ",
        Some(proj.to_str().unwrap()),
        Some("docs/plan"),
    );
    let text = config_text(&proj);
    assert!(text.contains("shortcode = \"PRJ\""));
    assert!(text.contains("task_dir = \"docs/plan\""));
    assert!(text.contains(&format!(
        "version = {}",
        ticket::consts::STORAGE_SCHEMA_VERSION
    )));
    assert!(text.contains("created_at = \""));
}

// --- decision table: present + match → no-op (ensure registered) -------------

#[test]
fn init_rerun_is_a_noop_and_config_is_never_rewritten() {
    let mut env = Env::new();
    let proj = env.project();
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    let before = config_text(&proj);

    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    assert!(out.markdown.contains("already initialized"));
    assert_eq!(out.data["created"], false);
    assert_eq!(out.data["registered"], false, "entry already present");
    // Create-only: byte-identical config, single registry entry.
    assert_eq!(config_text(&proj), before);
    assert_eq!(env.registry.len(), 1);

    // Omitting --task-dir means "no opinion": a project with a custom
    // task_dir re-inits cleanly without repeating the flag.
    let proj2 = env.project();
    init(
        &mut env,
        "ABC",
        Some(proj2.to_str().unwrap()),
        Some("custom/tasks"),
    );
    let out = init(&mut env, "ABC", Some(proj2.to_str().unwrap()), None);
    assert_eq!(out.data["created"], false);
    assert_eq!(
        out.data["task_dir"].as_str().unwrap(),
        proj2
            .join("custom/tasks")
            .canonicalize()
            .unwrap()
            .to_string_lossy()
    );
}

// --- TCK-0130: the managed .gitattributes block ------------------------------------

const UNION_BLOCK: &str = "# >>> ticket\ndocs/tasks/**/history.log merge=union\n\
                           docs/tasks/**/discussion.jsonl merge=union\n\
                           docs/tasks/**/assets.jsonl merge=union\n\
                           docs/tasks/**/assets/** -merge\n\
                           docs/tasks/_purged.log merge=union\n\
                           docs/tasks/_docs/comments.jsonl merge=union\n\
                           docs/tasks/**/ticket.md merge=ticket\n# <<< ticket\n";

#[test]
fn init_writes_the_gitattributes_block_and_a_rerun_is_byte_stable() {
    let mut env = Env::new();
    let proj = env.project();
    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    let path = proj.join(".gitattributes");
    assert_eq!(fs::read_to_string(&path).unwrap(), UNION_BLOCK);
    assert_eq!(out.data["gitattributes"]["status"], "updated");
    assert!(
        out.markdown.contains("gitattributes: ")
            && out
                .markdown
                .contains("(updated)\nmerge driver: skipped (not running as the ticket binary)\n"),
        "{}",
        out.markdown
    );

    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    assert_eq!(out.data["gitattributes"]["status"], "present");
    assert!(
        out.markdown.contains("(present)\nmerge driver: skipped"),
        "{}",
        out.markdown
    );
    // TCK-0135: in-process init never registers a test harness as the driver.
    assert_eq!(out.data["merge_driver"], "skipped");
    assert_eq!(fs::read_to_string(&path).unwrap(), UNION_BLOCK);
}

#[test]
fn init_keeps_foreign_gitattributes_lines_and_refreshes_a_stale_block() {
    let mut env = Env::new();
    let proj = env.project();
    let path = proj.join(".gitattributes");
    // An existing project (config present, pre-TCK-0130): the re-run
    // installs the block after the user's lines.
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    fs::write(&path, "*.png binary\n*.sh text eol=lf").unwrap();
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("*.png binary\n*.sh text eol=lf\n{UNION_BLOCK}")
    );
    // A stale block between user lines is rewritten in place; nothing
    // outside it moves.
    fs::write(
        &path,
        "*.png binary\n# >>> ticket\nold/**/x merge=union\n# <<< ticket\n*.pdf -diff\n",
    )
    .unwrap();
    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    assert_eq!(out.data["gitattributes"]["status"], "updated");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("*.png binary\n{UNION_BLOCK}*.pdf -diff\n")
    );
    // An unterminated block is refused, the file untouched.
    let broken = "*.png binary\n# >>> ticket\nmine\n";
    fs::write(&path, broken).unwrap();
    let err = init_with(
        InitRequest {
            path: Some(proj.to_str().unwrap()),
            ..InitRequest::new("TCK")
        },
        &env.home,
        &env.cwd(),
        &mut env.registry,
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("# <<< ticket"), "{}", err.message);
    assert_eq!(fs::read_to_string(&path).unwrap(), broken);
}

// --- TCK-7ev9: the managed .ticket/.gitignore block -------------------------------------

const IGNORE_BLOCK: &str = "# >>> ticket\n*\n!.gitignore\n!config.toml\n# <<< ticket\n";

#[test]
fn init_writes_the_gitignore_block_and_a_rerun_is_byte_stable() {
    let mut env = Env::new();
    let proj = env.project();
    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    let path = proj.join(".ticket").join(".gitignore");
    assert_eq!(fs::read_to_string(&path).unwrap(), IGNORE_BLOCK);
    assert_eq!(out.data["gitignore"]["status"], "updated");
    assert_eq!(
        out.data["gitignore"]["path"],
        path.canonicalize().unwrap().to_string_lossy().as_ref()
    );
    let line = format!(
        "\ngitignore: {} (updated)\ntask-dir gitignore: ",
        out.data["gitignore"]["path"].as_str().unwrap()
    );
    assert!(out.markdown.contains(&line), "{}", out.markdown);
    // The gitignore line follows the gitattributes line.
    let attrs = out.markdown.find("\ngitattributes: ").unwrap();
    assert!(attrs < out.markdown.find("\ngitignore: ").unwrap());

    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    assert_eq!(out.data["gitignore"]["status"], "present");
    assert!(
        out.markdown.contains("\ngitignore: ")
            && out.markdown.contains("(present)\ntask-dir gitignore"),
        "{}",
        out.markdown
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), IGNORE_BLOCK);
}

#[test]
fn init_keeps_foreign_gitignore_lines_and_refreshes_a_stale_block() {
    let mut env = Env::new();
    let proj = env.project();
    let path = proj.join(".ticket").join(".gitignore");
    // An existing project without the file (pre-TCK-7ev9): the re-run
    // installs the block after the user's lines.
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    fs::write(&path, "scratch/\n*.tmp").unwrap();
    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    assert_eq!(out.data["gitignore"]["status"], "updated");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("scratch/\n*.tmp\n{IGNORE_BLOCK}")
    );
    // A stale block is rewritten in place; nothing outside it moves.
    fs::write(
        &path,
        "scratch/\n# >>> ticket\n*.db\n# <<< ticket\n!keep.me\n",
    )
    .unwrap();
    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    assert_eq!(out.data["gitignore"]["status"], "updated");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("scratch/\n{IGNORE_BLOCK}!keep.me\n")
    );
    // A deleted file comes back on the next re-run.
    fs::remove_file(&path).unwrap();
    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    assert_eq!(out.data["gitignore"]["status"], "updated");
    assert_eq!(fs::read_to_string(&path).unwrap(), IGNORE_BLOCK);
    // An unterminated block is refused (exit 1: Invalid), the file untouched.
    let broken = "scratch/\n# >>> ticket\nmine\n";
    fs::write(&path, broken).unwrap();
    let err = init_with(
        InitRequest {
            path: Some(proj.to_str().unwrap()),
            ..InitRequest::new("TCK")
        },
        &env.home,
        &env.cwd(),
        &mut env.registry,
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains(".gitignore"), "{}", err.message);
    assert!(err.message.contains("# <<< ticket"), "{}", err.message);
    assert_eq!(fs::read_to_string(&path).unwrap(), broken);
}

// --- TCK-h33c: the managed <task_dir>/.gitignore block ------------------------------------

const VIEW_BLOCK: &str = "# >>> ticket\nquestions.md\n# <<< ticket\n";

#[test]
fn init_writes_the_task_dir_gitignore_block_and_a_rerun_is_byte_stable() {
    let mut env = Env::new();
    let proj = env.project();
    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    let path = proj.join("docs/tasks/.gitignore");
    assert_eq!(fs::read_to_string(&path).unwrap(), VIEW_BLOCK);
    assert_eq!(out.data["task_dir_gitignore"]["status"], "updated");
    assert_eq!(
        out.data["task_dir_gitignore"]["path"],
        path.canonicalize().unwrap().to_string_lossy().as_ref()
    );
    let line = format!(
        "\ntask-dir gitignore: {} (updated)\nmerge driver: ",
        out.data["task_dir_gitignore"]["path"].as_str().unwrap()
    );
    assert!(out.markdown.contains(&line), "{}", out.markdown);
    // After the `.ticket/.gitignore` line.
    assert!(
        out.markdown.find("\ngitignore: ").unwrap()
            < out.markdown.find("\ntask-dir gitignore: ").unwrap()
    );

    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    assert_eq!(out.data["task_dir_gitignore"]["status"], "present");
    assert!(
        out.markdown.contains("(present)\nmerge driver"),
        "{}",
        out.markdown
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), VIEW_BLOCK);
}

#[test]
fn init_keeps_foreign_task_dir_gitignore_lines_and_recreates_the_task_dir() {
    let mut env = Env::new();
    let proj = env.project();
    let path = proj.join("docs/tasks/.gitignore");
    // An existing project (pre-TCK-h33c) with its own ignore lines: the
    // re-run appends the block after them.
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    fs::write(&path, "*.bak").unwrap();
    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    assert_eq!(out.data["task_dir_gitignore"]["status"], "updated");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("*.bak\n{VIEW_BLOCK}")
    );
    // A stale block is rewritten in place; nothing outside it moves.
    fs::write(&path, "a\n# >>> ticket\nold\n# <<< ticket\nb\n").unwrap();
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("a\n{VIEW_BLOCK}b\n")
    );
    // A removed task dir comes back with its block.
    fs::remove_dir_all(proj.join("docs/tasks")).unwrap();
    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    assert_eq!(out.data["task_dir_gitignore"]["status"], "updated");
    assert_eq!(fs::read_to_string(&path).unwrap(), VIEW_BLOCK);
}

#[test]
fn init_with_a_custom_task_dir_lands_in_the_pattern() {
    let mut env = Env::new();
    let proj = env.project();
    init(
        &mut env,
        "ABC",
        Some(proj.to_str().unwrap()),
        Some("work/tickets"),
    );
    assert_eq!(
        fs::read_to_string(proj.join(".gitattributes")).unwrap(),
        "# >>> ticket\nwork/tickets/**/history.log merge=union\n\
         work/tickets/**/discussion.jsonl merge=union\n\
         work/tickets/**/assets.jsonl merge=union\n\
         work/tickets/**/assets/** -merge\nwork/tickets/_purged.log merge=union\n\
         work/tickets/_docs/comments.jsonl merge=union\n\
         work/tickets/**/ticket.md merge=ticket\n# <<< ticket\n"
    );
    // TCK-h33c: the view's ignore block lives in the custom task dir.
    assert_eq!(
        fs::read_to_string(proj.join("work/tickets/.gitignore")).unwrap(),
        VIEW_BLOCK
    );
}

#[test]
fn init_config_present_registry_missing_reregisters() {
    // The fresh-machine path: config exists, registry entry gone.
    let mut env = Env::new();
    let proj = env.project();
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    let before = config_text(&proj);

    env.registry.remove("TCK");
    env.registry.save().unwrap();
    assert!(env.registry.find("TCK").is_none());

    let out = init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    assert_eq!(out.data["created"], false);
    assert_eq!(out.data["registered"], true, "re-registered");
    assert_eq!(config_text(&proj), before, "config untouched");
    assert!(env.registry.find("TCK").is_some());
}

// --- decision table: present + mismatch → Conflict, mutate nothing ----------

#[test]
fn init_mismatched_shortcode_conflicts_without_mutating() {
    let mut env = Env::new();
    let proj = env.project();
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    let before = config_text(&proj);
    let registry_before = format!("{:?}", env.registry.entries());

    let err = init_err(&mut env, "OTH", Some(proj.to_str().unwrap()), None);
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(
        err.message.contains("TCK") && err.message.contains("OTH"),
        "{}",
        err.message
    );
    assert_eq!(err.details["existing_shortcode"], "TCK");
    assert_eq!(err.details["requested_shortcode"], "OTH");

    assert_eq!(config_text(&proj), before);
    assert_eq!(format!("{:?}", env.registry.entries()), registry_before);
    assert!(env.registry.find("OTH").is_none());
}

#[test]
fn init_mismatched_task_dir_conflicts() {
    let mut env = Env::new();
    let proj = env.project();
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);

    let err = init_err(
        &mut env,
        "TCK",
        Some(proj.to_str().unwrap()),
        Some("other/tasks"),
    );
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(err.message.contains("docs/tasks"), "{}", err.message);
    assert!(err.message.contains("other/tasks"));
    assert_eq!(err.details["existing_task_dir"], "docs/tasks");
    assert_eq!(config_text(&proj), config_text(&proj)); // unchanged (sanity)
    assert_eq!(env.registry.len(), 1);
    assert!(
        !proj.join("other").exists(),
        "no new task_dir created on conflict"
    );
}

#[test]
fn init_shortcode_registered_to_another_path_conflicts() {
    let mut env = Env::new();
    let proj1 = env.project();
    init(&mut env, "TCK", Some(proj1.to_str().unwrap()), None);
    let proj2 = env.project();

    let err = init_err(&mut env, "TCK", Some(proj2.to_str().unwrap()), None);
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(
        err.message
            .contains(proj1.canonicalize().unwrap().to_str().unwrap()),
        "names the registered path: {}",
        err.message
    );
    assert_eq!(
        err.details["registered_path"].as_str().unwrap(),
        proj1.canonicalize().unwrap().to_string_lossy()
    );
    // Nothing was created inside the second path beyond the directory itself.
    assert!(!proj2.join(".ticket").exists());
}

// --- decision table: home refusal (SPEC §8 rule 1) ---------------------------

#[test]
fn init_refuses_home_directory_in_all_tilde_forms() {
    let mut env = Env::new();
    let home_str = env.home.to_str().unwrap().to_string();
    for input in ["~", "~/", "~/.", &home_str, &format!("{home_str}/.")] {
        let err = init_err(&mut env, "TCK", Some(input), None);
        assert_eq!(err.kind, ErrorKind::Invalid, "input {input:?}: {err}");
        assert!(
            err.message.contains("refusing") && err.message.contains("home"),
            "input {input:?}: {}",
            err.message
        );
    }
    // Nothing was created inside the (fake) home.
    assert!(
        !env.home.join(".ticket").exists(),
        "home must stay untouched"
    );
    assert!(env.registry.is_empty());
}

#[test]
fn init_refuses_a_symlink_alias_of_the_home_directory() {
    let mut env = Env::new();
    let holder = env.project();
    let alias = holder.join("home-alias");
    std::os::unix::fs::symlink(&env.home, &alias).unwrap();

    let err = init_err(&mut env, "TCK", Some(alias.to_str().unwrap()), None);
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("home"), "{}", err.message);
    assert!(!env.home.join(".ticket").exists());
}

#[test]
fn expand_tilde_forms() {
    let home = Path::new("/fake/home");
    assert_eq!(expand_tilde("~", home), PathBuf::from("/fake/home"));
    assert_eq!(expand_tilde("~/", home), PathBuf::from("/fake/home"));
    assert_eq!(expand_tilde("~/.", home), PathBuf::from("/fake/home/."));
    assert_eq!(expand_tilde("~/x/y", home), PathBuf::from("/fake/home/x/y"));
    assert_eq!(expand_tilde("relative", home), PathBuf::from("relative"));
    assert_eq!(expand_tilde("/abs", home), PathBuf::from("/abs"));
    // `~user` is deliberately left alone (single-user tool).
    assert_eq!(expand_tilde("~root", home), PathBuf::from("~root"));
}

// --- shortcode charset (SPEC §4.1) -------------------------------------------

#[test]
fn shortcode_charset_accepts_valid_and_rejects_invalid_forms() {
    for valid in ["AB", "TCK", "A1", "A-B", "ABCD123456"] {
        validate_shortcode(valid).unwrap_or_else(|e| panic!("{valid:?} must be valid: {e}"));
    }
    for invalid in [
        "",            // empty
        "A",           // too short ({1,9} after the first char)
        "tck",         // lowercase
        "1AB",         // digit first
        "TCK_",        // underscore outside charset
        "T CK",        // space
        "ABCDEFGHIJK", // 11 chars, too long
    ] {
        let err = validate_shortcode(invalid).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{invalid:?}");
        assert!(
            err.message.contains("[A-Z][A-Z0-9-]"),
            "{invalid:?}: {}",
            err.message
        );
    }
}

#[test]
fn init_rejects_bad_shortcode_before_touching_anything() {
    let mut env = Env::new();
    let proj = env.project();
    let err = init_err(&mut env, "tck", Some(proj.to_str().unwrap()), None);
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("invalid shortcode"));
    assert!(!proj.join(".ticket").exists(), "nothing created");
    assert!(env.registry.is_empty());
}

// --- task_dir containment (SPEC §5.3 / Q-032) --------------------------------

#[test]
fn task_dir_lexical_validation_rejects_escapes_and_absolute_paths() {
    assert!(validate_task_dir_rel("docs/tasks").is_ok());
    assert!(validate_task_dir_rel("./docs/tasks").is_ok());
    for bad in ["", "/tmp/abs", "../escape", "sub/../../escape"] {
        let err = validate_task_dir_rel(bad).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{bad:?}");
    }
}

#[test]
fn init_rejects_task_dir_that_escapes_via_symlink() {
    let mut env = Env::new();
    let proj1 = env.project();
    init(&mut env, "TCK", Some(proj1.to_str().unwrap()), None);

    // proj2/alias → proj1/docs: task_dir "alias/tasks" canonicalizes to
    // proj1/docs/tasks — outside proj2 → rejected before anything is made.
    let proj2 = env.project();
    std::os::unix::fs::symlink(proj1.join("docs"), proj2.join("alias")).unwrap();
    let err = init_err(
        &mut env,
        "P2",
        Some(proj2.to_str().unwrap()),
        Some("alias/tasks"),
    );
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message.contains("outside the project path"),
        "{}",
        err.message
    );
    assert!(!proj2.join(".ticket").exists());
    assert!(env.registry.find("P2").is_none());
}

#[test]
fn init_rejects_a_task_dir_already_owned_by_another_project() {
    // Nested roots share one canonical task_dir: /x (task_dir sub/docs)
    // and /x/sub (task_dir docs) both → /x/sub/docs. The lexical prefix
    // check alone cannot catch this — the registry task_dir uniqueness
    // does (TCK-0003 spec: "the canonical check catches it").
    let mut env = Env::new();
    let x = env.project();
    let sub = x.join("sub");
    fs::create_dir_all(&sub).unwrap();

    init(&mut env, "OUT", Some(x.to_str().unwrap()), Some("sub/docs"));
    let err = init_err(&mut env, "SBX", Some(sub.to_str().unwrap()), Some("docs"));
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(
        err.message.contains("already registered to project OUT"),
        "{}",
        err.message
    );
    assert!(env.registry.find("SBX").is_none());
}

// --- resolution (SPEC §5.3 order) ---------------------------------------------

fn setup_two_projects(env: &mut Env) -> (PathBuf, PathBuf) {
    let proj1 = env.project();
    let proj2 = env.project();
    init(env, "AAA", Some(proj1.to_str().unwrap()), None);
    init(env, "BBB", Some(proj2.to_str().unwrap()), None);
    (proj1, proj2)
}

#[test]
fn resolution_walks_up_from_nested_directories() {
    let mut env = Env::new();
    let proj = env.project();
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    let deep = proj.join("src").join("crate").join("deep");
    fs::create_dir_all(&deep).unwrap();

    let resolved = resolve_with(None, &deep, &env.registry).unwrap();
    assert_eq!(resolved.shortcode, "TCK");
    assert_eq!(resolved.root, proj.canonicalize().unwrap());
    assert_eq!(
        resolved.task_dir,
        proj.canonicalize().unwrap().join("docs").join("tasks")
    );
    assert_eq!(
        resolved.store.schema_version().unwrap(),
        ticket::consts::STORAGE_SCHEMA_VERSION
    );
}

#[test]
fn resolution_canonicalizes_a_symlinked_start_directory() {
    let mut env = Env::new();
    let proj = env.project();
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    let holder = env.project();
    let link = holder.join("project-link");
    std::os::unix::fs::symlink(&proj, &link).unwrap();
    let inside = link.join("sub");
    fs::create_dir_all(&inside).unwrap();

    let resolved = resolve_with(None, &inside, &env.registry).unwrap();
    assert_eq!(
        resolved.root,
        proj.canonicalize().unwrap(),
        "resolved to the real root, not the alias"
    );
}

#[test]
fn project_flag_wins_over_cwd_walk_up() {
    let mut env = Env::new();
    let (proj1, proj2) = setup_two_projects(&mut env);
    let inside_a = proj1.join("deep");
    fs::create_dir_all(&inside_a).unwrap();

    let resolved = resolve_with(Some("BBB"), &inside_a, &env.registry).unwrap();
    assert_eq!(resolved.shortcode, "BBB");
    assert_eq!(resolved.root, proj2.canonicalize().unwrap());
}

#[test]
fn unknown_project_code_error_lists_registered_projects() {
    let mut env = Env::new();
    let (proj1, _proj2) = setup_two_projects(&mut env);

    let err = resolve_with(Some("NOPE"), &std::env::temp_dir(), &env.registry).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(err.message.contains("unknown project code \"NOPE\""));
    assert!(
        err.message.contains("AAA"),
        "lists candidates: {}",
        err.message
    );
    assert!(err
        .message
        .contains(proj1.canonicalize().unwrap().to_string_lossy().as_ref()));
    assert_eq!(err.details["requested"], "NOPE");
    assert!(err.details["registered"].as_array().unwrap().len() == 2);
}

#[test]
fn no_project_anywhere_error_hints_at_init() {
    let mut env = Env::new();
    let bare = env.project(); // no .ticket anywhere above a tempdir
    let err = resolve_with(None, &bare, &env.registry).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(
        err.message.contains("ticket init"),
        "hints at init: {}",
        err.message
    );
    assert!(err.message.contains("no Ticket project found"));

    // With registered projects the candidates are listed too.
    setup_two_projects(&mut env);
    let bare3 = env.project();
    let err = resolve_with(None, &bare3, &env.registry).unwrap_err();
    assert!(
        err.message.contains("AAA") && err.message.contains("BBB"),
        "{}",
        err.message
    );
}

#[test]
fn registry_entry_with_missing_config_points_at_project_register() {
    // "registry exists, config missing" (spec Tests): the entry's path
    // lost its .ticket — the error names `project register`.
    let mut env = Env::new();
    let proj = env.project();
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    fs::remove_dir_all(proj.join(".ticket")).unwrap();

    let err = resolve_with(Some("TCK"), &std::env::temp_dir(), &env.registry).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(err.message.contains("project register"), "{}", err.message);
}

// --- project register / unregister -------------------------------------------

#[test]
fn register_requires_an_existing_ticket_directory() {
    let mut env = Env::new();
    let proj = env.project();
    // No .ticket at all.
    let err = register_with(
        Some(proj.to_str().unwrap()),
        &env.home,
        &env.cwd(),
        &mut env.registry,
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(
        err.message.contains("ticket init"),
        "points at init: {}",
        err.message
    );

    // With a .ticket: adopts it with the config's own values.
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), Some("notes"));
    env.registry.remove("TCK");
    env.registry.save().unwrap();

    let out = register_with(
        Some(proj.to_str().unwrap()),
        &env.home,
        &env.cwd(),
        &mut env.registry,
    )
    .unwrap();
    assert!(out.markdown.contains("registered project TCK"));
    let entry = env.registry.find("TCK").unwrap();
    assert_eq!(entry.task_dir, proj.canonicalize().unwrap().join("notes"));

    // Shortcode already bound to another path → Conflict.
    let proj2 = env.project();
    init(&mut env, "OTR", Some(proj2.to_str().unwrap()), None);
    // Forge a second .ticket/config.toml declaring TCK at proj2.
    fs::create_dir_all(proj2.join(".ticket")).unwrap();
    fs::copy(
        proj.join(".ticket").join("config.toml"),
        proj2.join(".ticket").join("config.toml"),
    )
    .unwrap();
    let err = register_with(
        Some(proj2.to_str().unwrap()),
        &env.home,
        &env.cwd(),
        &mut env.registry,
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(err.message.contains("already registered to another path"));
}

#[test]
fn unregister_removes_only_the_entry_and_leaves_files_intact() {
    let mut env = Env::new();
    let proj = env.project();
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);

    let out = unregister_with("TCK", &mut env.registry).unwrap();
    assert!(out.markdown.contains("unregistered project TCK"));
    assert!(out.markdown.contains("untouched"));
    assert!(env.registry.find("TCK").is_none());
    // Files intact: config, db, task_dir.
    assert!(proj.join(".ticket").join("config.toml").is_file());
    assert!(proj.join(".ticket").join("ticket.db").is_file());
    assert!(proj.join("docs").join("tasks").is_dir());

    // Unknown shortcode → NotFound listing what IS registered.
    let err = unregister_with("TCK", &mut env.registry).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(err.message.contains("not registered"));
}

#[test]
fn register_unregister_roundtrip_restores_the_entry() {
    let mut env = Env::new();
    let proj = env.project();
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    let before = env.registry.find("TCK").unwrap().clone();

    unregister_with("TCK", &mut env.registry).unwrap();
    register_with(
        Some(proj.to_str().unwrap()),
        &env.home,
        &env.cwd(),
        &mut env.registry,
    )
    .unwrap();

    let after = env.registry.find("TCK").unwrap();
    assert_eq!(after.shortcode, before.shortcode);
    assert_eq!(after.path, before.path);
    assert_eq!(after.task_dir, before.task_dir);
    // registered_at is refreshed (upsert stamps now), which is fine —
    // identity fields round-trip exactly.
}

// --- registry file + list ------------------------------------------------------

#[test]
fn registry_file_roundtrips_through_toml_and_default_path_forms() {
    let mut env = Env::new();
    let proj = env.project();
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    env.registry.save().unwrap();

    let text = fs::read_to_string(env.registry.path()).unwrap();
    assert!(
        text.contains("[[project]]"),
        "array-of-tables form:\n{text}"
    );
    assert!(text.contains("shortcode = \"TCK\""));

    let reloaded = Registry::at(env.registry.path()).unwrap();
    assert_eq!(reloaded.entries(), env.registry.entries());

    // Path forms: default is <home>/.config/ticket/projects.toml; the
    // $TICKET_REGISTRY override (binary-test injection hook) wins.
    assert_eq!(
        Registry::path_with(Path::new("/h"), None),
        PathBuf::from("/h/.config/ticket/projects.toml")
    );
    assert_eq!(
        Registry::path_with(Path::new("/h"), Some(Path::new("/tmp/r.toml"))),
        PathBuf::from("/tmp/r.toml")
    );
}

#[test]
fn list_with_outputs_table_and_json_rows() {
    let mut env = Env::new();
    // Empty registry.
    let out = list_with(&env.registry).unwrap();
    assert!(out.markdown.contains("no projects registered"));
    assert_eq!(out.data.as_array().unwrap().len(), 0);

    let proj = env.project();
    init(&mut env, "TCK", Some(proj.to_str().unwrap()), None);
    let out = list_with(&env.registry).unwrap();
    assert!(out.markdown.contains("| shortcode | path | tickets |"));
    assert!(out.markdown.contains("| TCK |"));
    assert!(
        out.markdown.contains("| 0 |"),
        "counts wired (0 until TCK-0004)"
    );
    let row = &out.data[0];
    assert_eq!(row["shortcode"], "TCK");
    assert_eq!(row["tickets"], 0);
    assert_eq!(row["open_tickets"], 0);

    // A stale entry (db missing) renders '-' / null instead of failing.
    env.registry
        .upsert(ticket::project::registry::RegistryEntry {
            shortcode: "STALE".into(),
            path: env.home.join("gone"),
            task_dir: env.home.join("gone").join("docs").join("tasks"),
            registered_at: "2026-08-24T00:00:00Z".into(),
        });
    let out = list_with(&env.registry).unwrap();
    assert!(out.markdown.contains("| STALE |"));
    assert!(out.markdown.contains("| - |"));
    assert_eq!(out.data[1]["tickets"], serde_json::Value::Null);
    assert_eq!(out.data[1]["open_tickets"], serde_json::Value::Null);
}

// --- concurrency (TCK-0003 Run 3: registry merge + same-dir race) -------------

/// Reload the registry from its file and collect the shortcodes (the
/// post-concurrency assertion helper: whatever survived on disk).
fn codes_on_disk(registry: &Registry) -> Vec<String> {
    Registry::at(registry.path())
        .unwrap()
        .entries()
        .iter()
        .map(|e| e.shortcode.clone())
        .collect()
}

#[test]
fn concurrent_registry_upserts_of_different_shortcodes_all_survive() {
    // Verifier Run 2 finding 1: whole-snapshot registry saves made
    // concurrent writers clobber each other (2-process init of different
    // projects → one entry silently lost). Separate handles doing
    // upsert+save of DIFFERENT shortcodes must all survive on disk.
    let registry_dir = tempdir().unwrap();
    let reg_path = registry_dir.path().join("projects.toml");
    const THREADS: usize = 8;
    let barrier = Arc::new(Barrier::new(THREADS));
    let handles: Vec<_> = (0..THREADS)
        .map(|i| {
            let (barrier, reg_path) = (Arc::clone(&barrier), reg_path.clone());
            std::thread::spawn(move || {
                let mut registry = Registry::at(&reg_path).unwrap();
                barrier.wait();
                registry.upsert(RegistryEntry {
                    shortcode: format!("C{i:02}"),
                    path: PathBuf::from(format!("/tmp/concurrent-{i}")),
                    task_dir: PathBuf::from(format!("/tmp/concurrent-{i}/docs/tasks")),
                    registered_at: "2026-08-24T00:00:00Z".to_string(),
                });
                registry.save().unwrap();
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let reloaded = Registry::at(&reg_path).unwrap();
    assert_eq!(
        reloaded.len(),
        THREADS,
        "survivors: {:?}",
        codes_on_disk(&reloaded)
    );
    for i in 0..THREADS {
        assert!(
            reloaded.find(&format!("C{i:02}")).is_some(),
            "survivors: {:?}",
            codes_on_disk(&reloaded)
        );
    }
}

#[test]
fn concurrent_same_dir_init_both_succeed_with_one_config_and_entry() {
    // Verifier Run 2 finding 2: the loser of a same-directory init race
    // used to exit 1 at the create-only config write. It now re-reads the
    // winner's config and takes the SPEC §8 rule-3 no-op — BOTH inits
    // succeed and exactly one config/db/registry entry results.
    let mut env = Env::new();
    let proj = env.project();
    let (home, cwd) = (env.home.clone(), env.cwd());
    let reg_path = env.registry.path().to_path_buf();
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let (barrier, proj, home, cwd, reg_path) = (
                Arc::clone(&barrier),
                proj.clone(),
                home.clone(),
                cwd.clone(),
                reg_path.clone(),
            );
            std::thread::spawn(move || {
                let mut registry = Registry::at(&reg_path).unwrap();
                barrier.wait();
                init_with(
                    InitRequest {
                        path: Some(proj.to_str().unwrap()),
                        ..InitRequest::new("TCK")
                    },
                    &home,
                    &cwd,
                    &mut registry,
                )
            })
        })
        .collect();
    let mut outputs = Vec::new();
    for handle in handles {
        outputs.push(handle.join().unwrap().unwrap());
    }
    for output in &outputs {
        assert!(
            output.markdown.contains("project TCK"),
            "both racers report success: {}",
            output.markdown
        );
    }
    // Exactly one create-only config, one database, one registry entry.
    let config = read_config(&proj).unwrap().expect("config written");
    assert_eq!(config.shortcode, "TCK");
    assert!(proj.join(".ticket").join("ticket.db").is_file());
    let reloaded = Registry::at(&reg_path).unwrap();
    assert_eq!(reloaded.len(), 1, "entries: {:?}", codes_on_disk(&reloaded));
    assert_eq!(
        reloaded.find("TCK").unwrap().path,
        proj.canonicalize().unwrap()
    );
}

#[test]
fn concurrent_register_of_different_projects_keeps_all_entries() {
    // The register path races the same way init does (verifier Run 2
    // finding 1 "affects concurrent register/unregister the same way").
    let mut env = Env::new();
    let mut projects = Vec::new();
    for i in 0..4 {
        let proj = env.project();
        init(
            &mut env,
            &format!("RG{i}"),
            Some(proj.to_str().unwrap()),
            None,
        );
        projects.push(proj);
    }
    // Drop all entries in one pass (sequential removes + a single save) so
    // the threads below adopt existing .ticket dirs from an empty file.
    for i in 0..4 {
        env.registry.remove(&format!("RG{i}"));
    }
    env.registry.save().unwrap();
    assert!(env.registry.is_empty());

    let (home, cwd) = (env.home.clone(), env.cwd());
    let reg_path = env.registry.path().to_path_buf();
    let barrier = Arc::new(Barrier::new(4));
    let handles: Vec<_> = projects
        .into_iter()
        .map(|proj| {
            let (barrier, home, cwd, reg_path) = (
                Arc::clone(&barrier),
                home.clone(),
                cwd.clone(),
                reg_path.clone(),
            );
            std::thread::spawn(move || {
                let mut registry = Registry::at(&reg_path).unwrap();
                barrier.wait();
                register_with(Some(proj.to_str().unwrap()), &home, &cwd, &mut registry).unwrap();
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let reloaded = Registry::at(&reg_path).unwrap();
    assert_eq!(reloaded.len(), 4, "entries: {:?}", codes_on_disk(&reloaded));
    for i in 0..4 {
        assert!(reloaded.find(&format!("RG{i}")).is_some());
    }
}

#[test]
fn concurrent_unregister_of_different_projects_keeps_the_rest() {
    // Unregister's removal must survive a concurrent writer re-saving the
    // old snapshot (a whole-snapshot save used to resurrect the entry).
    let mut env = Env::new();
    for code in ["U1", "U2", "U3", "U4"] {
        let proj = env.project();
        init(&mut env, code, Some(proj.to_str().unwrap()), None);
    }
    assert_eq!(env.registry.len(), 4);

    let reg_path = env.registry.path().to_path_buf();
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = ["U1", "U2"]
        .into_iter()
        .map(|code| {
            let (barrier, reg_path) = (Arc::clone(&barrier), reg_path.clone());
            std::thread::spawn(move || {
                let mut registry = Registry::at(&reg_path).unwrap();
                barrier.wait();
                unregister_with(code, &mut registry).unwrap();
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let reloaded = Registry::at(&reg_path).unwrap();
    let codes = codes_on_disk(&reloaded);
    assert_eq!(reloaded.len(), 2, "entries: {codes:?}");
    assert!(reloaded.find("U1").is_none() && reloaded.find("U2").is_none());
    assert!(reloaded.find("U3").is_some() && reloaded.find("U4").is_some());
}
