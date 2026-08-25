//! TCK-0012 tests through the real binary (exit codes are real).
//! Hermeticity: every command runs with `$HOME` pointed at a tempdir
//! (child-process env — the real home is never written; one explicit canary
//! test below proves it) and inside tempdir projects. TTY behavior is
//! exercised through `script(1)` (a real pty).

use std::path::{Path, PathBuf};

use assert_cmd::Command;
use predicates::boolean::PredicateBooleanExt;
use predicates::str::{contains, is_empty};
use tempfile::{tempdir, TempDir};

#[cfg(unix)]
use std::io::Write;
#[cfg(unix)]
use std::process::{Command as StdCommand, Stdio};

/// Binary runner with an injected `$HOME` (the zcode skill row writes
/// under it) and a scrubbed environment.
fn ticket(home: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
    cmd.env("HOME", home.path())
        .env_remove("TICKET_PROJECT")
        .env_remove("RUST_LOG");
    cmd
}

/// Binary runner with injected `$HOME` **and** `$TICKET_REGISTRY` (init
/// tests register a project).
fn ticket_with_registry(home: &TempDir, registry: &TempDir) -> Command {
    let mut cmd = ticket(home);
    cmd.env("TICKET_REGISTRY", registry.path().join("projects.toml"));
    cmd
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).expect("read file")
}

// --- non-TTY defaults ------------------------------------------------------------------

#[test]
fn non_tty_defaults_to_zcode_and_prints_the_choices_it_made() {
    let home = tempdir().unwrap();
    let project = tempdir().unwrap();

    ticket(&home)
        .current_dir(project.path())
        .args(["skill", "install"])
        .assert()
        .code(0)
        .stdout(contains("agent: zcode"))
        .stdout(contains("default — no .claude/ or .cursor/"))
        .stdout(contains("instructions: agents (default for zcode)"))
        .stdout(contains(format!(
            "skill file: {}",
            home.path().join(".agents/skills/ticket/SKILL.md").display()
        )))
        .stdout(contains("(created)"))
        .stdout(contains("instructions file:"))
        .stdout(contains("(appended)"))
        // A prompt has a distinctive shape; none may appear non-interactively.
        .stdout(contains("(default:").not())
        .stderr(is_empty());

    assert_eq!(
        std::fs::read(home.path().join(".agents/skills/ticket/SKILL.md")).unwrap(),
        ticket::skill::SKILL_MD.as_bytes()
    );
    let agents_md = read(&project.path().join("AGENTS.md"));
    assert!(agents_md.contains(ticket::skill::BLOCK_BEGIN));
    assert!(agents_md.contains(ticket::skill::BLOCK_END));
}

#[test]
fn non_tty_heuristics_detect_claude_and_cursor_from_marker_dirs() {
    // .claude/ → claude: project skill dir + CLAUDE.md.
    let home = tempdir().unwrap();
    let project = tempdir().unwrap();
    std::fs::create_dir_all(project.path().join(".claude")).unwrap();
    ticket(&home)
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
    let home = tempdir().unwrap();
    let project = tempdir().unwrap();
    std::fs::create_dir_all(project.path().join(".cursor")).unwrap();
    ticket(&home)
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
    let home = tempdir().unwrap();
    let project = tempdir().unwrap();
    // Full coverage in one shot: every row + both instruction files.
    ticket(&home)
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
        home.path().join(".agents/skills/ticket/SKILL.md"),
        project.path().join(".claude/skills/ticket/SKILL.md"),
        project.path().join(".cursor/skills/ticket/SKILL.md"),
        project.path().join("AGENTS.md"),
        project.path().join("CLAUDE.md"),
    ] {
        assert!(path.is_file(), "missing {path:?}");
    }

    // Invalid values: exit 1 before anything is written.
    let home = tempdir().unwrap();
    let project = tempdir().unwrap();
    ticket(&home)
        .current_dir(project.path())
        .args(["skill", "install", "--agent", "bogus"])
        .assert()
        .code(1)
        .stderr(contains("unknown agent"));
    ticket(&home)
        .current_dir(project.path())
        .args(["skill", "install", "--instructions", "nope"])
        .assert()
        .code(1)
        .stderr(contains("unknown instructions target"));
    assert!(!project.path().join("AGENTS.md").exists());
}

// --- --json report ----------------------------------------------------------------------

#[test]
fn json_install_report_carries_paths_actions_and_choices() {
    let home = tempdir().unwrap();
    let project = tempdir().unwrap();
    let assert_cmd = ticket(&home)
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
    let data = &value["data"];
    assert_eq!(data["agent"], "all");
    assert_eq!(data["instructions"], "both");
    assert_eq!(data["choices"]["detected"], "zcode");
    let skills = data["skill_files"].as_array().unwrap();
    assert_eq!(skills.len(), 3, "--agent all writes every row");
    assert!(skills.iter().all(|f| f["action"] == "created"));
    let files = data["instruction_files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    assert!(files.iter().all(|f| f["action"] == "appended"));
}

#[test]
fn double_install_is_idempotent_at_the_binary_level() {
    let home = tempdir().unwrap();
    let project = tempdir().unwrap();
    ticket(&home)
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
        .code(0);
    let paths = [
        home.path().join(".agents/skills/ticket/SKILL.md"),
        project.path().join(".claude/skills/ticket/SKILL.md"),
        project.path().join(".cursor/skills/ticket/SKILL.md"),
        project.path().join("AGENTS.md"),
        project.path().join("CLAUDE.md"),
    ];
    let before: Vec<Vec<u8>> = paths.iter().map(|p| std::fs::read(p).unwrap()).collect();

    let assert_cmd = ticket(&home)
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
        .code(0);
    let stdout = String::from_utf8_lossy(&assert_cmd.get_output().stdout).to_string();
    let value: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    for file in value["data"]["skill_files"]
        .as_array()
        .unwrap()
        .iter()
        .chain(value["data"]["instruction_files"].as_array().unwrap())
    {
        assert_eq!(file["action"], "unchanged", "second run changes nothing");
    }
    let after: Vec<Vec<u8>> = paths.iter().map(|p| std::fs::read(p).unwrap()).collect();
    assert_eq!(
        before, after,
        "byte-identical files after the second install"
    );
}

// --- init hint --------------------------------------------------------------------------

#[test]
fn init_hints_when_the_skill_is_missing_and_stops_after_install() {
    let home = tempdir().unwrap();
    let registry = tempdir().unwrap();
    let project = tempdir().unwrap();

    // Fresh init: success (exit 0) + the hint on stderr.
    ticket_with_registry(&home, &registry)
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
    let other = tempdir().unwrap();
    let assert_cmd = ticket_with_registry(&home, &registry)
        .current_dir(other.path())
        .args(["--json", "init", "SK2"])
        .assert()
        .code(0);
    let stdout = String::from_utf8_lossy(&assert_cmd.get_output().stdout).to_string();
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("envelope parseable");
    assert!(value["data"].get("hint").is_none());
    assert!(value["data"].get("warnings").is_none());

    // Install (claude → CLAUDE.md, so the detection reads CLAUDE.md) …
    ticket(&home)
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
    ticket_with_registry(&home, &registry)
        .current_dir(project.path())
        .args(["init", "SKL"])
        .assert()
        .code(0)
        .stdout(contains("already initialized"))
        .stderr(contains("hint:").not());
}

#[test]
fn real_home_canary_no_skill_writes_outside_the_sandbox() {
    // The one test that runs with the REAL $HOME: nothing may write the
    // zcode skill row there. `init` gets an injected registry; the install
    // targets claude only (project-local by design).
    let real_home = PathBuf::from(std::env::var("HOME").expect("tests run with $HOME set"));
    let zcode_skill = real_home.join(".agents").join("skills").join("ticket");
    let before = std::fs::read(zcode_skill.join("SKILL.md")).ok();

    let registry = tempdir().unwrap();
    let project = tempdir().unwrap();
    let mut cmd = Command::cargo_bin("ticket").unwrap();
    cmd.env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        .env_remove("TICKET_PROJECT")
        .env_remove("RUST_LOG")
        .current_dir(project.path())
        .args(["init", "CNRY"])
        .assert()
        .code(0);
    Command::cargo_bin("ticket")
        .unwrap()
        .env_remove("TICKET_PROJECT")
        .env_remove("RUST_LOG")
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
    home: &TempDir,
    current_dir: &Path,
    args: &[&str],
    stdin_bytes: Option<&[u8]>,
) -> (bool, Vec<u8>) {
    if !script_available() {
        panic!("script(1) unavailable: cannot exercise the TTY path here");
    }
    let bin = env!("CARGO_BIN_EXE_ticket");
    let typescript = home.path().join("typescript.log");
    let mut cmd = StdCommand::new("script");
    cmd.args(script_argv(bin, args, &typescript))
        .env("HOME", home.path())
        .env_remove("TICKET_PROJECT")
        .env_remove("RUST_LOG")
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
    let home = tempdir().unwrap();
    let project = tempdir().unwrap();
    let (ok, transcript) =
        run_under_pty(&home, project.path(), &["skill", "install", "--yes"], None);
    assert!(ok, "exit 0 under the pty");
    // Defaults landed: zcode row under $HOME + AGENTS.md.
    assert!(home.path().join(".agents/skills/ticket/SKILL.md").is_file());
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
    let home = tempdir().unwrap();
    let project = tempdir().unwrap();
    // Answer "claude" to the agent prompt, empty line (default) to the
    // instructions prompt.
    let (ok, transcript) = run_under_pty(
        &home,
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
    assert!(!home.path().join(".agents").exists());
}

#[cfg(not(unix))]
#[test]
fn tty_tests_require_unix() {
    // Non-unix hosts: the pty harness is out of scope for TCK-0012.
}

// --- uninstall ----------------------------------------------------------------------------

#[test]
fn uninstall_strips_only_the_block_through_the_binary() {
    let home = tempdir().unwrap();
    let project = tempdir().unwrap();
    std::fs::write(project.path().join("AGENTS.md"), "existing notes\n").unwrap();

    ticket(&home)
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

    ticket(&home)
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
    ticket(&home)
        .current_dir(project.path())
        .args(["skill", "uninstall"])
        .assert()
        .code(0)
        .stdout(contains("(no-block)"));
}

#[test]
fn install_from_a_subdirectory_targets_the_project_root() {
    let home = tempdir().unwrap();
    let registry = tempdir().unwrap();
    let project = tempdir().unwrap();
    ticket_with_registry(&home, &registry)
        .current_dir(project.path())
        .args(["init", "SUB"])
        .assert()
        .code(0);
    let deep = project.path().join("docs").join("tasks").join("deep");
    std::fs::create_dir_all(&deep).unwrap();

    ticket(&home)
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
