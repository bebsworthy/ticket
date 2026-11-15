//! TCK-0031 e2e loop: `scripts/e2e-loop.sh` (POSIX sh, CI-clean on
//! macOS and on Linux) driven from a hermetic `common::World` (empty env;
//! the script then exports its own HOME/registry under the workdir)
//! through the REAL binary. The file also carries one TTY leg: the sync conflict
//! picker answered `f` under a pty (the TCK-0012 portable `script(1)`
//! pattern — piped stdin held open until the child exits, both BSD and
//! util-linux argv forms).

use crate::common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use common::BIN;

const DRIVER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/e2e-loop.sh");

/// The full agent↔human walk in one shell driver: every step's exit code
/// and output markers asserted inside the script; on failure the driver
/// prints its transcript and the test re-prints the whole log.
#[test]
fn the_full_loop_walks_clean_through_the_real_binary() {
    // TCK-9zgt: the script's git leg is never silently skipped — a missing
    // git fails here (unless TICKET_TEST_SKIP_GIT=1), and `CI` reaches the
    // script so it dies on its own there too.
    let git = common::require_git();
    let world = common::World::new();
    let work = world.dir("work");
    let mut driver = world.command("sh");
    driver.arg(DRIVER).arg(BIN).arg(&work);
    if let Some(ci) = std::env::var_os("CI") {
        driver.env("CI", ci);
    }
    let output = driver.output().expect("run the e2e driver");
    assert_eq!(
        output.status.code(),
        Some(0),
        "the e2e loop driver failed:\n--- stdout ---\n{}\n--- stderr ---\n{}\n--- transcript ---\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&std::fs::read(work.join("e2e.log")).unwrap_or_default()),
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("E2E LOOP OK"), "{stdout}");
    if git {
        assert!(!stdout.contains("git leg skipped"), "{stdout}");
    }
}

// --- the TTY leg: the conflict picker under a pty -----------------------------------

/// A hermetic CLI world (the pty leg's substrate).
struct PtyWorld {
    base: common::World,
    root: PathBuf,
    /// TCK-0128: the probe ticket's hash id (captured at creation).
    id: String,
}

fn pty_world() -> PtyWorld {
    let base = common::World::new();
    let root = base.dir("project");
    let w = PtyWorld {
        base,
        root,
        id: String::new(),
    };
    let out = cli(&w, &["init", "PTY"]);
    assert_eq!(out.status.code(), Some(0), "{}", show(&out));
    let out = cli(&w, &["task", "new", "Pty picker probe"]);
    assert_eq!(out.status.code(), Some(0), "{}", show(&out));
    let id = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .expect("the new id")
        .to_string();
    PtyWorld { id, ..w }
}

fn cli(w: &PtyWorld, args: &[&str]) -> Output {
    let output = w
        .base
        .ticket()
        .current_dir(&w.root)
        .args(args)
        .stdin(Stdio::null())
        .output();
    output.expect("ticket run finished")
}

/// [`cli`] with a stdin payload (the bulky-payload convention).
fn cli_stdin(w: &PtyWorld, args: &[&str], stdin_text: &str) -> Output {
    let mut child = w
        .base
        .ticket()
        .current_dir(&w.root)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn ticket");
    if let Some(handle) = child.stdin.as_mut() {
        let _ = handle.write_all(stdin_text.as_bytes());
    }
    drop(child.stdin.take());
    child.wait_with_output().expect("ticket run finished")
}

fn show(out: &Output) -> String {
    format!(
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// `script(1)` argv, BSD vs util-linux (the TCK-0012 shape).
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
    Command::new("script")
        .arg("-h")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
        || Path::new("/usr/bin/script").exists()
}

/// Run the binary under a pty with the world's env; stdin stays OPEN
/// until the child exits (the BSD `script` ^D gotcha, CONVENTIONS).
#[cfg(unix)]
fn run_under_pty(w: &PtyWorld, args: &[&str], stdin_bytes: Option<&[u8]>) -> (bool, String) {
    assert!(
        script_available(),
        "script(1) unavailable: cannot exercise the TTY path here"
    );
    let typescript = w.base.home().join("typescript.log");
    let mut cmd = w.base.command("script");
    cmd.args(script_argv(BIN, args, &typescript))
        .current_dir(&w.root);
    match stdin_bytes {
        Some(bytes) => {
            cmd.stdin(Stdio::piped());
            let mut child = cmd.spawn().expect("spawn script");
            {
                let stdin = child.stdin.as_mut().expect("piped stdin");
                stdin.write_all(bytes).expect("feed the picker answer");
                stdin.flush().expect("flush");
            }
            // Hold the pipe open until exit (CONVENTIONS ^D lesson).
            let _still_open = child.stdin.take();
            let output = child.wait_with_output().expect("wait for script");
            let mut transcript = String::from_utf8_lossy(&output.stdout).into_owned();
            transcript.push_str(&String::from_utf8_lossy(&output.stderr));
            transcript.push_str(&String::from_utf8_lossy(
                &std::fs::read(&typescript).unwrap_or_default(),
            ));
            (output.status.success(), transcript)
        }
        None => {
            let output = cmd.output().expect("run script");
            let mut transcript = String::from_utf8_lossy(&output.stdout).into_owned();
            transcript.push_str(&String::from_utf8_lossy(&output.stderr));
            transcript.push_str(&String::from_utf8_lossy(
                &std::fs::read(&typescript).unwrap_or_default(),
            ));
            (output.status.success(), transcript)
        }
    }
}

/// The TTY leg of the loop: a both-sides conflict resolved INTERACTIVELY —
/// `ticket sync` under a real pty shows the picker, the human answers
/// `f` (keep the file), and the world converges (a follow-up plain sync
/// is exit 0). This is the leg a non-TTY driver cannot cover.
#[test]
#[cfg(unix)]
fn the_conflict_picker_leg_answers_f_on_a_real_tty() {
    let w = pty_world();
    // A description first (the mirror renders the canonical bytes — an
    // empty description renders an empty body, not "(no description)").
    let out = cli_stdin(&w, &["task", &w.id, "desc", "set"], "Original tty text.\n");
    assert_eq!(out.status.code(), Some(0), "{}", show(&out));
    // A both-sides conflict (the foreign-tool shape): hand-edit the
    // description, then move the DB side without a regeneration.
    let dir = format!("docs/tasks/{}-Pty_Picker_Probe", w.id);
    let file = w.root.join(&dir).join("ticket.md");
    let text = std::fs::read_to_string(&file).expect("ticket.md");
    std::fs::write(
        &file,
        text.replace("Original tty text.", "Picked by hand on the tty."),
    )
    .expect("hand edit");
    {
        let conn = rusqlite::Connection::open(w.root.join(".ticket/ticket.db")).unwrap();
        conn.execute(
            "UPDATE tickets SET revision = 'ffffffffffffffff', \
             modified_at = '2026-08-24T10:00:00Z' WHERE id = ?1",
            [&w.id],
        )
        .unwrap();
    }

    let (ok, transcript) = run_under_pty(&w, &["sync"], Some(b"f\n"));
    assert!(ok, "exit 0 after answering the picker:\n{transcript}");
    assert!(
        transcript.contains("keep [f]ile"),
        "the picker prompt must appear on the tty:\n{transcript}"
    );
    // The answer took effect: the hand text is now the database's.
    let out = cli(&w, &["task", &w.id, "desc", "get"]);
    assert_eq!(out.status.code(), Some(0), "{}", show(&out));
    let desc = String::from_utf8_lossy(&out.stdout);
    assert!(
        desc.contains("Picked by hand on the tty."),
        "the file side won: {desc}"
    );
    // Converged: a plain (non-TTY) sync is clean.
    let out = cli(&w, &["sync"]);
    assert_eq!(out.status.code(), Some(0), "{}", show(&out));
}
