//! TCK-0012 tests through the real binary (exit codes are real).
//! Hermeticity: every command (and the `script(1)` driver) runs in a
//! `common::World` — empty env, `$HOME` at the world home (the real home
//! is never written; one explicit canary test below proves it) — inside
//! world-local projects. TTY behavior is exercised through `script(1)` (a
//! real pty).

use crate::common;

use std::path::{Path, PathBuf};

use assert_cmd::Command;
use predicates::boolean::PredicateBooleanExt;
use predicates::str::{contains, is_empty};
use tempfile::TempDir;

use common::World;

#[cfg(unix)]
use std::io::Write;
#[cfg(unix)]
use std::process::{Command as StdCommand, Stdio};

/// Binary runner in `world`: `$HOME` is the world home (the zcode skill
/// row writes under it), `$TICKET_REGISTRY` the world registry (init tests
/// register a project), everything else scrubbed.
fn ticket(world: &World) -> Command {
    world.cli(world.root()).cmd()
}

/// A fresh project dir inside `world`.
fn project_in(world: &World) -> TempDir {
    tempfile::tempdir_in(world.root()).unwrap()
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).expect("read file")
}

// --- non-TTY defaults ------------------------------------------------------------------

#[test]
fn non_tty_defaults_to_zcode_and_prints_the_choices_it_made() {
    let world = World::new();
    let project = project_in(&world);

    ticket(&world)
        .current_dir(project.path())
        .args(["skill", "install"])
        .assert()
        .code(0)
        .stdout(contains("agent: zcode"))
        .stdout(contains("default — no .claude/ or .cursor/"))
        .stdout(contains("instructions: agents (default for zcode)"))
        .stdout(contains(format!(
            "skill file: {}",
            world
                .home()
                .join(".agents/skills/ticket/SKILL.md")
                .display()
        )))
        .stdout(contains("(created)"))
        .stdout(contains("instructions file:"))
        .stdout(contains("(appended)"))
        // A prompt has a distinctive shape; none may appear non-interactively.
        .stdout(contains("(default:").not())
        .stderr(is_empty());

    assert_eq!(
        std::fs::read(world.home().join(".agents/skills/ticket/SKILL.md")).unwrap(),
        ticket::skill::SKILL_MD.as_bytes()
    );
    let agents_md = read(&project.path().join("AGENTS.md"));
    assert!(agents_md.contains(ticket::skill::BLOCK_BEGIN));
    assert!(agents_md.contains(ticket::skill::BLOCK_END));
}

#[test]
fn non_tty_heuristics_detect_claude_and_cursor_from_marker_dirs() {
    // .claude/ → claude: project skill dir + CLAUDE.md.
    let world = World::new();
    let project = project_in(&world);
    std::fs::create_dir_all(project.path().join(".claude")).unwrap();
    ticket(&world)
        .current_dir(project.path())
        .args(["skill", "install"])
        .assert()
        .code(0)
        .stdout(contains("agent: claude"))
        .stdout(contains("detected .claude/"))
        .stdout(contains("instructions: claude"));
    assert!(project
        .path()
        .join(".claude/skills/ticket/SKILL.md")
        .is_file());
    assert!(project.path().join("CLAUDE.md").is_file());
    assert!(!project.path().join("AGENTS.md").exists());

    // .cursor/ → cursor: project skill dir + AGENTS.md.
    let world = World::new();
    let project = project_in(&world);
    std::fs::create_dir_all(project.path().join(".cursor")).unwrap();
    ticket(&world)
        .current_dir(project.path())
        .args(["skill", "install"])
        .assert()
        .code(0)
        .stdout(contains("agent: cursor"))
        .stdout(contains("detected .cursor/"));
    assert!(project
        .path()
        .join(".cursor/skills/ticket/SKILL.md")
        .is_file());
    assert!(project.path().join("AGENTS.md").is_file());
}

#[test]
fn full_flags_non_tty_complete_with_zero_prompts() {
    let world = World::new();
    let project = project_in(&world);
    // Full coverage in one shot: every row + both instruction files.
    ticket(&world)
        .current_dir(project.path())
        .args([
            "skill",
            "install",
            "--agent",
            "all",
            "--instructions",
            "both",
            "--yes",
        ])
        .assert()
        .code(0)
        .stdout(contains("(default:").not())
        .stderr(is_empty());
    for path in [
        world.home().join(".agents/skills/ticket/SKILL.md"),
        project.path().join(".claude/skills/ticket/SKILL.md"),
        project.path().join(".cursor/skills/ticket/SKILL.md"),
        project.path().join("AGENTS.md"),
        project.path().join("CLAUDE.md"),
    ] {
        assert!(path.is_file(), "missing {path:?}");
    }

    // Invalid values: exit 1 before anything is written.
    let world = World::new();
    let project = project_in(&world);
    ticket(&world)
        .current_dir(project.path())
        .args(["skill", "install", "--agent", "bogus"])
        .assert()
        .code(1)
        .stderr(contains("unknown agent"));
    ticket(&world)
        .current_dir(project.path())
        .args(["skill", "install", "--instructions", "nope"])
        .assert()
        .code(1)
        .stderr(contains("unknown instructions target"));
    assert!(!project.path().join("AGENTS.md").exists());
}

// --- --json report ----------------------------------------------------------------------

/// Wiring only (the report's fields, actions, paths and the double-install
/// idempotence are pinned in `skill.rs`): `--json` puts one `ok` envelope on
/// stdout, nothing on stderr.
#[test]
fn json_install_report_rides_the_envelope_on_stdout() {
    let world = World::new();
    let project = project_in(&world);
    let assert_cmd = ticket(&world)
        .current_dir(project.path())
        .args([
            "--json",
            "skill",
            "install",
            "--agent",
            "all",
            "--instructions",
            "both",
        ])
        .assert()
        .code(0)
        .stderr(is_empty());
    let stdout = String::from_utf8_lossy(&assert_cmd.get_output().stdout).to_string();
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("envelope");
    assert_eq!(value["ok"], true);
    assert_eq!(value["data"]["agent"], "all");
}

// --- init hint --------------------------------------------------------------------------

#[test]
fn init_hints_when_the_skill_is_missing_and_stops_after_install() {
    let world = World::new();
    let project = project_in(&world);

    // Fresh init: success (exit 0) + the hint on stderr.
    ticket(&world)
        .current_dir(project.path())
        .args(["init", "SKL"])
        .assert()
        .code(0)
        .stdout(contains("initialized project SKL"))
        .stderr(contains(
            "hint: agent skill not installed — run `ticket skill install`",
        ));

    // The hint stays advice: the JSON envelope carries no hint key, stdout
    // stays parseable, and the exit code stays 0.
    let other = project_in(&world);
    let assert_cmd = ticket(&world)
        .current_dir(other.path())
        .args(["--json", "init", "SK2"])
        .assert()
        .code(0);
    let stdout = String::from_utf8_lossy(&assert_cmd.get_output().stdout).to_string();
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("envelope parseable");
    assert!(value["data"].get("hint").is_none());
    assert!(value["data"].get("warnings").is_none());

    // Install (claude → CLAUDE.md, so the detection reads CLAUDE.md) …
    ticket(&world)
        .current_dir(project.path())
        .args([
            "skill",
            "install",
            "--agent",
            "claude",
            "--instructions",
            "claude",
        ])
        .assert()
        .code(0);

    // … and a re-init in that project is hint-free.
    ticket(&world)
        .current_dir(project.path())
        .args(["init", "SKL"])
        .assert()
        .code(0)
        .stdout(contains("already initialized"))
        .stderr(contains("hint:").not());
}

#[test]
fn real_home_canary_no_skill_writes_outside_the_sandbox() {
    // The real $HOME never reaches the child (TCK-46ek: the world env
    // carries the world home): nothing may write the zcode skill row in
    // the real home. The install targets claude only (project-local by
    // design).
    let real_home = PathBuf::from(std::env::var("HOME").expect("tests run with $HOME set"));
    let zcode_skill = real_home.join(".agents").join("skills").join("ticket");
    let before = std::fs::read(zcode_skill.join("SKILL.md")).ok();

    let world = World::new();
    let project = project_in(&world);
    ticket(&world)
        .current_dir(project.path())
        .args(["init", "CNRY"])
        .assert()
        .code(0);
    ticket(&world)
        .current_dir(project.path())
        .args([
            "skill",
            "install",
            "--agent",
            "claude",
            "--instructions",
            "both",
        ])
        .assert()
        .code(0);

    let after = std::fs::read(zcode_skill.join("SKILL.md")).ok();
    assert_eq!(
        before, after,
        "the real {zcode_skill:?} must not be created or modified"
    );
    assert!(
        project.path().join("CLAUDE.md").is_file(),
        "sandbox writes happened"
    );
}

// --- TTY via a real pty (script(1)) ------------------------------------------------------

/// `script(1)` argv running `bin args…` under a pty, logging to `typescript`.
/// BSD/macOS and util-linux forms differ.
#[cfg(unix)]
fn script_argv(bin: &str, args: &[&str], typescript: &Path) -> Vec<String> {
    #[cfg(target_os = "macos")]
    {
        let mut argv = vec!["-q".to_string(), typescript.display().to_string()];
        argv.push(bin.to_string());
        argv.extend(args.iter().map(|a| a.to_string()));
        argv
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut quoted = format!("'{}'", bin.replace('\'', "'\\''"));
        for arg in args {
            quoted.push_str(&format!(" '{}'", arg.replace('\'', "'\\''")));
        }
        vec!["-qec".to_string(), quoted, typescript.display().to_string()]
    }
}

#[cfg(unix)]
fn script_available() -> bool {
    StdCommand::new("script")
        .arg("-h")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
        || Path::new("/usr/bin/script").exists()
}

/// Run the binary under a pty; returns (exit-ok, transcript bytes).
#[cfg(unix)]
fn run_under_pty(
    world: &World,
    current_dir: &Path,
    args: &[&str],
    stdin_bytes: Option<&[u8]>,
) -> (bool, Vec<u8>) {
    if !script_available() {
        panic!("script(1) unavailable: cannot exercise the TTY path here");
    }
    let typescript = world.home().join("typescript.log");
    let mut cmd = world.command("script");
    cmd.args(script_argv(common::BIN, args, &typescript))
        .current_dir(current_dir);
    match stdin_bytes {
        Some(bytes) => {
            cmd.stdin(Stdio::piped());
            let mut child = cmd.spawn().expect("spawn script");
            {
                let stdin = child.stdin.as_mut().expect("piped stdin");
                stdin.write_all(bytes).expect("feed answers");
                stdin.flush().expect("flush answers");
            }
            // Keep the pipe OPEN until the child exits: closing it early
            // makes script(1) forward an EOF (^D) into the pty — observed
            // on BSD script, where it silently consumed the first prompt's
            // answer. The handle just lives until the end of this function.
            let _stdin_still_open = child.stdin.take();
            let output = child.wait_with_output().expect("wait for script");
            let mut transcript = output.stdout;
            transcript.extend_from_slice(&output.stderr);
            transcript.extend(std::fs::read(&typescript).unwrap_or_default());
            (output.status.success(), transcript)
        }
        None => {
            let output = cmd.output().expect("run script");
            let mut transcript = output.stdout;
            transcript.extend_from_slice(&output.stderr);
            transcript.extend(std::fs::read(&typescript).unwrap_or_default());
            (output.status.success(), transcript)
        }
    }
}

#[cfg(unix)]
#[test]
fn tty_with_yes_takes_defaults_without_prompting() {
    let world = World::new();
    let project = project_in(&world);
    let (ok, transcript) =
        run_under_pty(&world, project.path(), &["skill", "install", "--yes"], None);
    assert!(ok, "exit 0 under the pty");
    // Defaults landed: zcode row under $HOME + AGENTS.md.
    assert!(world
        .home()
        .join(".agents/skills/ticket/SKILL.md")
        .is_file());
    assert!(project.path().join("AGENTS.md").is_file());
    let text = String::from_utf8_lossy(&transcript);
    assert!(
        !text.contains("(default:"),
        "--yes must not prompt, transcript:\n{text}"
    );
}

#[cfg(unix)]
#[test]
fn tty_prompts_are_answerable_and_drive_the_choices() {
    let world = World::new();
    let project = project_in(&world);
    // Answer "claude" to the agent prompt, empty line (default) to the
    // instructions prompt.
    let (ok, transcript) = run_under_pty(
        &world,
        project.path(),
        &["skill", "install"],
        Some(b"claude\n\n"),
    );
    assert!(ok, "exit 0 under the pty");
    let text = String::from_utf8_lossy(&transcript);
    assert!(
        text.contains("Install the Ticket skill for which agent?"),
        "the agent prompt must appear on the tty:\n{text}"
    );
    // The prompted answers took effect: claude row + CLAUDE.md (claude's
    // default pairing), nothing under $HOME, no AGENTS.md.
    assert!(project
        .path()
        .join(".claude/skills/ticket/SKILL.md")
        .is_file());
    assert!(project.path().join("CLAUDE.md").is_file());
    assert!(!project.path().join("AGENTS.md").exists());
    assert!(!world.home().join(".agents").exists());
}

#[cfg(not(unix))]
#[test]
fn tty_tests_require_unix() {
    // Non-unix hosts: the pty harness is out of scope for TCK-0012.
}

// --- uninstall ----------------------------------------------------------------------------

#[test]
fn uninstall_strips_only_the_block_through_the_binary() {
    let world = World::new();
    let project = project_in(&world);
    std::fs::write(project.path().join("AGENTS.md"), "existing notes\n").unwrap();

    ticket(&world)
        .current_dir(project.path())
        .args([
            "skill",
            "install",
            "--agent",
            "claude",
            "--instructions",
            "both",
        ])
        .assert()
        .code(0);
    // Human adds content AFTER the block between install and uninstall.
    let mut agents_md = read(&project.path().join("AGENTS.md"));
    agents_md.push_str("trailing human words\n");
    std::fs::write(project.path().join("AGENTS.md"), &agents_md).unwrap();

    ticket(&world)
        .current_dir(project.path())
        .args(["skill", "uninstall"])
        .assert()
        .code(0)
        .stdout(contains("ticket skill uninstalled"))
        .stdout(contains("(stripped)"))
        .stdout(contains("left in place"));

    let agents_md = read(&project.path().join("AGENTS.md"));
    assert!(!agents_md.contains(ticket::skill::BLOCK_BEGIN));
    assert!(agents_md.starts_with("existing notes"));
    assert!(agents_md.ends_with("trailing human words\n"));
    // CLAUDE.md held only the block → now empty, but present.
    assert_eq!(read(&project.path().join("CLAUDE.md")), "");
    // Skill files are deliberately kept.
    assert!(project
        .path()
        .join(".claude/skills/ticket/SKILL.md")
        .is_file());

    // Idempotent: nothing left to strip.
    ticket(&world)
        .current_dir(project.path())
        .args(["skill", "uninstall"])
        .assert()
        .code(0)
        .stdout(contains("(no-block)"));
}

#[test]
fn install_from_a_subdirectory_targets_the_project_root() {
    let world = World::new();
    let project = project_in(&world);
    ticket(&world)
        .current_dir(project.path())
        .args(["init", "SUB"])
        .assert()
        .code(0);
    let deep = project.path().join("docs").join("tasks").join("deep");
    std::fs::create_dir_all(&deep).unwrap();

    ticket(&world)
        .current_dir(&deep)
        .args(["skill", "install", "--instructions", "agents"])
        .assert()
        .code(0);
    assert!(
        project.path().join("AGENTS.md").is_file(),
        "block lands at the project root"
    );
    assert!(!deep.join("AGENTS.md").exists(), "not in the subdirectory");
}
