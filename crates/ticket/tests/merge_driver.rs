//! TCK-0135 end-to-end tests: the `ticket.md` field-level merge driver
//! registered by `ticket init`, exercised through REAL git merges between
//! two clones (each with its own HOME, registry and database).
//!
//! - title vs status (plain git merges it too — the driver must never make
//!   a clean merge worse: same bytes as the control), then `ticket sync`
//!   imports with no regressed/diverged conflict;
//! - both sides add a different `blocks` edge (plain git conflicts; the
//!   driver unions them);
//! - both sides re-rank one card → the lower rank, imported;
//! - both sides change the title → markers around `title:` only, git
//!   reports the path unmerged; a hand fix + commit + sync converges;
//! - both sides edit the same description line → frontmatter merged,
//!   markers in the body only;
//! - an unparseable side (an unknown key) → `git merge-file` fallback, git
//!   reports a conflict or a clean merge — never "driver failed";
//! - the registered binary is gone → the guard's `git merge-file`;
//! - init: fresh / re-run / fresh clone / non-git directory.
//!
//! Every test skips when `git` is not on PATH. Hermetic: HOME, registry
//! and model cache are temp; git runs with `GIT_CONFIG_NOSYSTEM=1`,
//! `GIT_CONFIG_GLOBAL=/dev/null` and its `GIT_*` overrides removed; every
//! binary and git CWD lies inside the temp world. Git writes mtime = now
//! and the check pass only reads files touched more than two seconds after
//! their generation, so scenarios sleep three seconds between generating a
//! file and git rewriting it (CONVENTIONS, TCK-0134).

use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::Duration;

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

fn git_available() -> bool {
    std::process::Command::new("git")
        .arg("--version")
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

macro_rules! require_git {
    () => {
        if !git_available() {
            eprintln!("skipping: `git` not found on PATH — TCK-0135 merge-driver test needs it");
            return;
        }
    };
}

fn settle() {
    std::thread::sleep(Duration::from_secs(3));
}

struct World {
    _tmp: TempDir,
    base: PathBuf,
}

struct Side {
    base: PathBuf,
    root: PathBuf,
    home: PathBuf,
}

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        World { _tmp: tmp, base }
    }

    fn side(&self, name: &str) -> Side {
        let root = self.base.join(name);
        let home = self.base.join(format!("{name}-home"));
        std::fs::create_dir_all(&home).unwrap();
        Side {
            base: self.base.clone(),
            root,
            home,
        }
    }

    /// Repository `a` with project KITE and `titles` created, synced and
    /// committed; `b` its clone, adopted. Both have the driver registered.
    fn pair(&self, titles: &[&str]) -> (Side, Side, Vec<String>) {
        let a = self.side("a");
        std::fs::create_dir_all(&a.root).unwrap();
        a.git(&["init", "-q"]);
        let init = a.json(&["init", "KITE"], 0);
        assert_eq!(init["data"]["merge_driver"], "registered", "{init}");
        std::fs::write(a.root.join(".gitignore"), "/.ticket/\n").unwrap();
        let ids: Vec<String> = titles.iter().map(|title| a.new_ticket(title)).collect();
        a.run(&["sync"], 0);
        a.commit("seed");

        let b = self.side("b");
        a.git(&[
            "clone",
            "-q",
            a.root.to_str().unwrap(),
            b.root.to_str().unwrap(),
        ]);
        b.git(&["checkout", "-q", "-B", "main"]);
        let init = b.json(&["init", "KITE"], 0);
        assert_eq!(init["data"]["merge_driver"], "registered", "{init}");
        b.run(&["sync"], 0);
        assert_eq!(b.git(&["status", "--porcelain"]), "", "adoption is clean");
        (a, b, ids)
    }
}

impl Side {
    fn ticket(&self) -> Command {
        assert!(
            self.root.starts_with(&self.base),
            "CWD inside the temp world"
        );
        let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
        cmd.current_dir(&self.root)
            .env("HOME", &self.home)
            .env("TICKET_REGISTRY", self.home.join("projects.toml"))
            .env("TICKET_EMBED_MODELS_DIR", self.home.join("models"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("TICKET_PROJECT")
            .env_remove("TICKET_WORKTREE")
            .env_remove("TICKET_TEST_POISON_MIRROR")
            .env_remove("TICKET_TEST_POISON_PREFLIGHT")
            .env_remove("RUST_LOG");
        cmd
    }

    fn run(&self, args: &[&str], code: i32) -> Output {
        self.run_stdin(args, None, code)
    }

    fn run_stdin(&self, args: &[&str], stdin: Option<&str>, code: i32) -> Output {
        let mut cmd = self.ticket();
        cmd.args(args);
        if let Some(stdin) = stdin {
            cmd.write_stdin(stdin);
        }
        let out = cmd.output().expect("ticket runs");
        assert_eq!(
            out.status.code(),
            Some(code),
            "ticket {args:?}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }

    fn json(&self, args: &[&str], code: i32) -> Value {
        let mut full = vec!["--json"];
        full.extend_from_slice(args);
        serde_json::from_slice(&self.run(&full, code).stdout).expect("json")
    }

    fn new_ticket(&self, title: &str) -> String {
        self.json(&["task", "new", title], 0)["data"]["id"]
            .as_str()
            .expect("id")
            .to_string()
    }

    fn update(&self, id: &str, patch: &str) {
        self.run_stdin(&["task", id, "update"], Some(patch), 0);
    }

    fn show(&self, id: &str) -> Value {
        self.json(&["task", id], 0)["data"].clone()
    }

    /// `git <args>` in the clone; returns the raw output (no assertion).
    fn git_out(&self, args: &[&str]) -> Output {
        let cwd = if self.root.exists() {
            self.root.clone()
        } else {
            self.base.clone()
        };
        assert!(cwd.starts_with(&self.base), "git CWD inside the temp world");
        std::process::Command::new("git")
            .current_dir(&cwd)
            .env("HOME", &self.home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("LC_ALL", "C")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_OBJECT_DIRECTORY")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .output()
            .expect("git runs")
    }

    fn git(&self, args: &[&str]) -> String {
        let out = self.git_out(args);
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    /// Merge the other clone's `main` (fetch + merge); the raw output.
    fn merge_from(&self, other: &Side) -> Output {
        self.git(&["fetch", "-q", other.root.to_str().unwrap(), "main"]);
        self.git_out(&["merge", "--no-edit", "FETCH_HEAD"])
    }

    fn ticket_md(&self, id: &str) -> PathBuf {
        let task_dir = self.root.join("docs/tasks");
        let name = std::fs::read_dir(&task_dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            // TCK-h33c: skip a directory git emptied around the
            // git-ignored view (swept by the next regeneration).
            .find(|name| {
                name.starts_with(&format!("{id}-"))
                    && task_dir.join(name).join("ticket.md").is_file()
            })
            .unwrap_or_else(|| panic!("no directory for {id}"));
        task_dir.join(name).join("ticket.md")
    }

    fn read(&self, id: &str) -> String {
        std::fs::read_to_string(self.ticket_md(id)).unwrap()
    }

    fn unset_driver(&self) {
        // The whole section: a `merge.ticket.name` without a driver line
        // is fatal to git ("custom merge driver ticket lacks command line").
        self.git(&["config", "--local", "--remove-section", "merge.ticket"]);
    }

    /// `ticket sync --json` must exit 0 with no conflict at all.
    fn sync_clean(&self) -> Value {
        let sync = self.json(&["sync"], 0);
        assert_eq!(
            sync["data"]["conflicts"].as_array().map(Vec::len),
            Some(0),
            "{sync}"
        );
        sync
    }
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn assert_merged_clean(out: &Output) {
    assert!(out.status.success(), "merge failed:\n{}", text(out));
}

/// Driver output is canonical: parsing and re-rendering reproduce it.
fn assert_canonical(bytes: &str) {
    let parsed = ticket::mirror::import::parse_ticket_md_any(bytes.as_bytes()).expect("parses");
    let again = ticket::mirror::merge::merge_texts(
        bytes.as_bytes(),
        bytes.as_bytes(),
        bytes.as_bytes(),
        7,
        &mut |_, _, _, _| Err("unexpected".to_string()),
    );
    assert_eq!(
        again,
        ticket::mirror::merge::MergeOutcome::Merged {
            text: bytes.to_string(),
            conflicts: vec![]
        },
        "canonical: {parsed:?}"
    );
}

// --- clean per-field merges ------------------------------------------------------

#[test]
fn title_vs_status_merges_like_plain_git_and_sync_imports_cleanly() {
    require_git!();
    let world = World::new();
    let (a, b, ids) = world.pair(&["Seed title"]);
    let id = &ids[0];
    settle();
    a.update(id, r#"{"title": "Renamed on A"}"#);
    a.commit("a: title");
    b.run(&["task", id, "move", "doing"], 0);
    b.commit("b: status");
    settle();

    // The control: a plain clone of A (no `ticket init`, so no driver in
    // its .git/config) merging the same B commit.
    let c = world.side("c");
    a.git(&[
        "clone",
        "-q",
        a.root.to_str().unwrap(),
        c.root.to_str().unwrap(),
    ]);
    c.git(&["checkout", "-q", "-B", "main"]);
    let out = c.merge_from(&b);
    assert_merged_clean(&out);

    let out = b.merge_from(&a);
    assert_merged_clean(&out);
    let merged = b.read(id);
    assert!(merged.contains("\ntitle: Renamed on A\n"), "{merged}");
    assert!(merged.contains("\nstatus: doing\n"), "{merged}");
    assert_canonical(&merged);
    assert_eq!(
        c.read(id),
        merged,
        "plain git and the driver agree (never worse than a clean text merge)"
    );

    let sync = b.sync_clean();
    assert_eq!(
        sync["data"]["imports"].as_array().map(Vec::len),
        Some(1),
        "{sync}"
    );
    let shown = b.show(id);
    assert_eq!(shown["ticket"]["title"], "Renamed on A");
    assert_eq!(shown["ticket"]["status"], "doing");
}

#[test]
fn both_sides_adding_blocks_union_where_plain_git_conflicts() {
    require_git!();
    let world = World::new();
    let (a, b, ids) = world.pair(&["Blocker", "First", "Second"]);
    let (t, x, y) = (&ids[0], &ids[1], &ids[2]);
    settle();
    a.run(&["task", t, "link", "add", "blocks", x], 0);
    a.commit("a: blocks x");
    b.run(&["task", t, "link", "add", "blocks", y], 0);
    b.commit("b: blocks y");
    settle();

    // Control first: without the driver git conflicts on the blocks line.
    b.unset_driver();
    let out = b.merge_from(&a);
    assert!(
        !out.status.success(),
        "plain git conflicts:\n{}",
        text(&out)
    );
    b.git(&["merge", "--abort"]);
    b.run(&["init", "KITE"], 0);

    let out = b.merge_from(&a);
    assert_merged_clean(&out);
    let merged = b.read(t);
    let mut expected = vec![x.clone(), y.clone()];
    expected.sort();
    assert!(
        merged.contains(&format!("\nblocks: [{}]\n", expected.join(", "))),
        "{merged}"
    );
    assert_canonical(&merged);
    b.sync_clean();
    let links = b.json(&["task", t, "links"], 0);
    let blocks: Vec<String> = links["data"]["blocks"]
        .as_array()
        .expect("blocks")
        .iter()
        .map(|v| v.as_str().or_else(|| v["id"].as_str()).unwrap().to_string())
        .collect();
    assert_eq!(blocks, expected, "{links}");
    // The import regenerated nothing new: the merged bytes stand.
    assert_eq!(b.read(t), merged);
}

#[test]
fn both_sides_reranking_one_card_take_the_lower_rank() {
    require_git!();
    let world = World::new();
    let (a, b, ids) = world.pair(&["One", "Two", "Three"]);
    let moved = &ids[1];
    settle();
    a.run(&["task", moved, "move", "todo", "--top"], 0);
    a.commit("a: top");
    b.run(&["task", moved, "move", "todo", "--bottom"], 0);
    b.commit("b: bottom");
    let rank = |side: &Side| {
        side.read(moved)
            .lines()
            .find_map(|line| line.strip_prefix("rank: ").map(str::to_string))
            .expect("rank line")
    };
    let (top, bottom) = (rank(&a), rank(&b));
    assert!(top.parse::<i64>().unwrap() < bottom.parse::<i64>().unwrap());
    settle();

    let out = b.merge_from(&a);
    assert_merged_clean(&out);
    assert_eq!(rank(&b), top, "the lower key wins");
    b.sync_clean();
    let order = b.json(&["order", "todo"], 0);
    assert_eq!(
        order["data"]["rows"][0]["id"].as_str(),
        Some(moved.as_str()),
        "{order}"
    );
}

// --- genuine conflicts -----------------------------------------------------------

/// A same-field conflict on a scalar. (`release`, not `title`: two
/// different titles also rename the directory on both sides, which git
/// reports as a rename/rename conflict of every file in it — before and
/// independent of the driver.)
#[test]
fn a_same_field_conflict_marks_only_that_field_and_a_hand_fix_converges() {
    require_git!();
    let world = World::new();
    let (a, b, ids) = world.pair(&["Shared"]);
    let id = &ids[0];
    b.run_stdin(&["task", id, "desc", "set"], Some("Keep me.\n"), 0);
    b.commit("b: desc");
    settle();
    assert_merged_clean(&a.merge_from(&b));
    a.sync_clean();
    settle();
    a.update(id, r#"{"release": 3, "theme": "core"}"#);
    a.commit("a: release 3");
    b.update(id, r#"{"release": 4}"#);
    b.commit("b: release 4");
    settle();

    let out = b.merge_from(&a);
    assert!(!out.status.success(), "a conflict:\n{}", text(&out));
    let all = text(&out);
    assert!(all.contains("conflict in release"), "{all}");
    assert!(!all.contains("falling back"), "{all}");
    let unmerged = b.git(&["ls-files", "-u"]);
    assert!(unmerged.contains("ticket.md"), "{unmerged}");
    assert_eq!(unmerged.lines().count(), 3, "only ticket.md: {unmerged}");
    let path = b.ticket_md(id);
    let merged = std::fs::read_to_string(&path).unwrap();
    assert_eq!(merged.matches("<<<<<<<").count(), 1, "{merged}");
    assert!(
        merged.contains("\n\n<<<<<<< ours\nrelease: 4\n=======\nrelease: 3\n>>>>>>> theirs\n\n"),
        "{merged}"
    );
    assert!(
        merged.contains("\ntheme: core\n"),
        "the rest merged: {merged}"
    );
    assert!(merged.ends_with("# Description\n\nKeep me.\n"), "{merged}");

    // Sync reports the marked file as a conflict, as for any git conflict.
    let sync = b.json(&["sync"], 2);
    assert!(
        !sync["data"]["conflicts"].as_array().unwrap().is_empty(),
        "{sync}"
    );

    // A hand fix: pick one value, then commit the merge and sync.
    let fixed = merged.replace(
        "<<<<<<< ours\nrelease: 4\n=======\nrelease: 3\n>>>>>>> theirs\n",
        "release: 5\n",
    );
    std::fs::write(&path, fixed).unwrap();
    b.git(&["add", "-A"]);
    b.git(&["commit", "-q", "--no-edit"]);
    b.sync_clean();
    let shown = b.show(id);
    assert_eq!(shown["ticket"]["release"], 5);
    assert_eq!(shown["ticket"]["theme"], "core");
    assert_eq!(shown["ticket"]["description"], "Keep me.\n");
}

#[test]
fn a_same_line_description_edit_marks_only_the_body() {
    require_git!();
    let world = World::new();
    let (a, b, ids) = world.pair(&["Body"]);
    let id = &ids[0];
    b.run_stdin(&["task", id, "desc", "set"], Some("one\ntwo\nthree\n"), 0);
    b.commit("b: desc");
    a.merge_from(&b);
    settle();
    a.run_stdin(&["task", id, "desc", "set"], Some("one\nTWO-A\nthree\n"), 0);
    a.run_stdin(&["task", id, "update"], Some(r#"{"release": 7}"#), 0);
    a.commit("a");
    b.run_stdin(&["task", id, "desc", "set"], Some("one\nTWO-B\nthree\n"), 0);
    b.run(&["task", id, "move", "todo"], 0);
    b.commit("b");
    settle();

    let out = b.merge_from(&a);
    assert!(!out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("conflict in description"),
        "{}",
        text(&out)
    );
    let merged = b.read(id);
    assert!(merged.contains("\nrelease: 7\n") && merged.contains("\nstatus: todo\n"));
    assert!(
        merged.ends_with("one\n<<<<<<< ours\nTWO-B\n=======\nTWO-A\n>>>>>>> theirs\nthree\n"),
        "{merged}"
    );
    let front = &merged[..merged.find("# Description").unwrap()];
    assert!(!front.contains("<<<<<<<"), "{merged}");
}

// --- fallbacks -------------------------------------------------------------------

#[test]
fn an_unparseable_side_falls_back_to_a_line_merge() {
    require_git!();
    let world = World::new();
    let (a, b, ids) = world.pair(&["Fallback"]);
    let id = &ids[0];
    settle();
    a.update(id, r#"{"title": "Fallback A"}"#);
    a.commit("a");
    // B hand-adds a key this format does not know (a NEWER format, say).
    let path = b.ticket_md(id);
    let edited = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\nrank:", "\nreviewer: someone\n\nrank:");
    std::fs::write(&path, edited).unwrap();
    b.commit("b: unknown key");
    settle();

    let out = b.merge_from(&a);
    let all = text(&out);
    assert!(all.contains("falling back to a line merge"), "{all}");
    assert!(!all.contains("failed"), "never a driver failure: {all}");
    assert!(out.status.success(), "these lines merge as text: {all}");
    let merged = b.read(id);
    assert!(merged.contains("\ntitle: Fallback A\n"), "{merged}");
    assert!(merged.contains("\nreviewer: someone\n"), "{merged}");
}

#[test]
fn a_missing_binary_degrades_to_git_merge_file() {
    require_git!();
    let world = World::new();
    let (a, b, ids) = world.pair(&["Guard", "Other"]);
    let (t, x) = (&ids[0], &ids[1]);
    settle();
    a.run(&["task", t, "link", "add", "related", x], 0);
    a.commit("a");
    b.update(t, r#"{"title": "Guard B"}"#);
    b.commit("b");
    settle();
    let gone = world.base.join("no-such-ticket");
    let value = ticket::project::git_driver::driver_command(&gone);
    b.git(&["config", "--local", "merge.ticket.driver", &value]);
    let out = b.merge_from(&a);
    let all = text(&out);
    assert!(out.status.success(), "{all}");
    assert!(
        !all.contains("not found") && !all.contains("failed"),
        "{all}"
    );
    let merged = b.read(t);
    assert!(merged.contains("\ntitle: Guard B\n") && merged.contains(&format!("[{x}]")));
}

// --- init --------------------------------------------------------------------------

#[test]
fn init_registers_idempotently_and_skips_outside_git() {
    require_git!();
    let world = World::new();
    // Outside git: the attribute line is still written, the driver skipped.
    let plain = world.side("plain");
    std::fs::create_dir_all(&plain.root).unwrap();
    std::fs::write(plain.root.join(".gitattributes"), "*.png binary\n").unwrap();
    let out = plain.run(&["init", "PLN"], 0);
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .contains("merge driver: skipped (not a git repository)"),
        "{}",
        text(&out)
    );
    let attrs = std::fs::read_to_string(plain.root.join(".gitattributes")).unwrap();
    assert!(
        attrs.starts_with("*.png binary\n"),
        "foreign lines kept: {attrs}"
    );
    assert!(
        attrs.contains("\ndocs/tasks/**/ticket.md merge=ticket\n"),
        "{attrs}"
    );

    // Becoming a repository: the re-run registers.
    plain.git(&["init", "-q"]);
    assert_eq!(
        plain.json(&["init", "PLN"], 0)["data"]["merge_driver"],
        "registered"
    );
    let config = std::fs::read_to_string(plain.root.join(".git/config")).unwrap();
    let before_attrs = std::fs::read(plain.root.join(".gitattributes")).unwrap();
    assert!(config.contains("[merge \"ticket\"]"), "{config}");
    assert_eq!(
        plain
            .git(&["config", "--local", "--get", "merge.ticket.name"])
            .trim(),
        ticket::project::git_driver::DRIVER_NAME
    );
    let driver = plain.git(&["config", "--local", "--get", "merge.ticket.driver"]);
    assert!(
        driver.contains(" merge-file %O %A %B --marker-size %L --path %P;"),
        "{driver}"
    );

    // Re-run: byte-idempotent, `present`.
    let out = plain.run(&["init", "PLN"], 0);
    assert!(String::from_utf8_lossy(&out.stdout).contains("merge driver: present"));
    assert_eq!(
        std::fs::read_to_string(plain.root.join(".git/config")).unwrap(),
        config
    );
    assert_eq!(
        std::fs::read(plain.root.join(".gitattributes")).unwrap(),
        before_attrs
    );

    // A stale value (the binary moved) is rewritten: `updated`.
    plain.git(&["config", "--local", "merge.ticket.driver", "old"]);
    assert_eq!(
        plain.json(&["init", "PLN"], 0)["data"]["merge_driver"],
        "updated"
    );
    assert_eq!(
        std::fs::read_to_string(plain.root.join(".git/config")).unwrap(),
        config
    );
}

#[test]
fn a_fresh_clone_gets_the_driver_from_init() {
    require_git!();
    let world = World::new();
    let (_a, b, _ids) = world.pair(&["Cloned"]);
    // `pair` asserted `registered` on the clone; the clone's attributes
    // came through git.
    let attrs = std::fs::read_to_string(b.root.join(".gitattributes")).unwrap();
    assert!(
        attrs.contains("docs/tasks/**/ticket.md merge=ticket"),
        "{attrs}"
    );
    assert_eq!(
        b.git(&["check-attr", "merge", "docs/tasks/X/ticket.md"])
            .trim(),
        "docs/tasks/X/ticket.md: merge: ticket"
    );
    assert!(Path::new(&b.root.join(".git/config")).exists());
}

// --- the driver binary contract -------------------------------------------------

/// `ticket merge-file` straight from the binary: exit 0 or 1 only, nothing
/// on stdout, no project/registry/database touched — whatever the inputs.
#[test]
fn the_driver_binary_exits_0_or_1_and_touches_no_project() {
    require_git!();
    let world = World::new();
    let side = world.side("raw");
    std::fs::create_dir_all(&side.root).unwrap();
    let base = "---\nid: KITE-k3v9\n\ntitle: T\n\nstatus: todo\nclosed:\nstatus_changed: \
                2026-11-01T10:00:00Z\n\ntheme:\n\nrelease:\n\ncreated: 2026-11-01T10:00:00Z\n\n\
                blocks: []\n\nrelated: []\n\nparent:\n\nrank: 65536\n---\n\n# Description\n\nBody.\n";
    let ours_clean = base.replace("blocks: []", "blocks: [KITE-aaaa]");
    let theirs_clean = base.replace("blocks: []", "blocks: [KITE-bbbb]");
    let ours_conflict = base.replace("release:\n", "release: 1\n");
    let theirs_conflict = base.replace("release:\n", "release: 2\n");
    let run = |o: &str, a: &str, b: &str| -> (Option<i32>, String, String) {
        for (name, text) in [("O", o), ("A", a), ("B", b)] {
            std::fs::write(side.root.join(name), text).unwrap();
        }
        let out = side
            .ticket()
            .args([
                "merge-file",
                "O",
                "A",
                "B",
                "--marker-size",
                "7",
                "--path",
                "x/ticket.md",
            ])
            .output()
            .unwrap();
        assert!(out.stdout.is_empty(), "nothing on stdout");
        (
            out.status.code(),
            std::fs::read_to_string(side.root.join("A")).unwrap(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let (code, merged, _) = run(base, &ours_clean, &theirs_clean);
    assert_eq!(code, Some(0));
    assert!(
        merged.contains("\nblocks: [KITE-aaaa, KITE-bbbb]\n"),
        "{merged}"
    );
    let (code, merged, err) = run(base, &ours_conflict, &theirs_conflict);
    assert_eq!(code, Some(1));
    assert!(merged.contains("<<<<<<< ours\nrelease: 1\n=======\nrelease: 2\n>>>>>>> theirs\n"));
    assert_eq!(
        err.trim(),
        "ticket merge-file: x/ticket.md: conflict in release"
    );
    // Garbage: the line merge, still 0 or 1.
    let (code, _, err) = run("a\nb\n", "a\nB1\n", "a\nB2\n");
    assert_eq!(code, Some(1));
    assert!(err.contains("falling back to a line merge"), "{err}");
    let (code, merged, _) = run("a\nb\nc\n", "A\nb\nc\n", "a\nb\nC\n");
    assert_eq!(code, Some(0));
    assert_eq!(merged, "A\nb\nC\n");
    // Missing inputs: still exit 1, never a crash code.
    let out = side
        .ticket()
        .args(["merge-file", "nope-O", "nope-A", "nope-B"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    // No project, no registry, no database appeared.
    assert!(!side.root.join(".ticket").exists());
    assert!(!side.home.join("projects.toml").exists());
}

// --- TCK-0137: the assignee through git ------------------------------------------

/// `task <ID> claim` as `actor` in one clone.
fn claim_as(side: &Side, id: &str, actor: &str) {
    let out = side
        .ticket()
        .env("TICKET_ACTOR", actor)
        .args(["task", id, "claim"])
        .output()
        .expect("ticket runs");
    assert!(out.status.success(), "claim: {}", text(&out));
}

#[test]
fn a_claim_merges_with_an_edit_on_the_other_side() {
    require_git!();
    let world = World::new();
    let (a, b, ids) = world.pair(&["Claimable"]);
    let id = &ids[0];
    settle();
    claim_as(&a, id, "alice");
    a.commit("a: claim");
    b.update(id, r#"{"title": "Claimable, renamed"}"#);
    b.commit("b: title");
    settle();

    let out = b.merge_from(&a);
    assert_merged_clean(&out);
    let merged = b.read(id);
    assert_canonical(&merged);
    assert!(merged.contains("\nassignee: alice\n"), "{merged}");
    assert!(merged.contains("\nstatus: doing\n"), "{merged}");
    assert!(
        merged.contains("\ntitle: 'Claimable, renamed'\n"),
        "{merged}"
    );
    b.sync_clean();
    let shown = b.show(id);
    assert_eq!(shown["ticket"]["assignee"], "alice");
    assert_eq!(shown["ticket"]["status"], "doing");
    // The claim's history entry carries its actor through history.log.
    let history = shown["ticket"]["status_history"].as_array().unwrap();
    assert_eq!(history.last().unwrap()["actor"], "alice", "{history:?}");
}

#[test]
fn two_clones_claiming_one_ticket_conflict_on_the_assignee() {
    require_git!();
    let world = World::new();
    let (a, b, ids) = world.pair(&["Contested"]);
    let id = &ids[0];
    settle();
    claim_as(&a, id, "alice");
    a.commit("a: claim");
    claim_as(&b, id, "bob");
    b.commit("b: claim");
    settle();

    let out = b.merge_from(&a);
    assert!(
        !out.status.success(),
        "a contested claim conflicts:\n{}",
        text(&out)
    );
    let all = text(&out);
    assert!(all.contains("conflict in assignee"), "{all}");
    let merged = b.read(id);
    assert_eq!(merged.matches("<<<<<<<").count(), 1, "{merged}");
    assert!(
        merged.contains("<<<<<<< ours\nassignee: bob\n=======\nassignee: alice\n>>>>>>> theirs\n"),
        "{merged}"
    );
}
