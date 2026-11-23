//! TCK-33rh: `asset replace`, `asset update` and `asset versions` through
//! the real binary — the verbs, their errors, `--if-sha`, a legacy id. The
//! cores are `engine`'s `assets::`; the error table is `errors.rs`.

use crate::common;

use std::path::PathBuf;

use common::{Out, World};

struct Setup {
    world: World,
    project: PathBuf,
    id: String,
    aid: String,
}

impl Setup {
    /// A project with one ticket and the asset `notes.txt` (`one`).
    fn new() -> Setup {
        let world = World::new();
        let project = world.dir("project");
        world.cli(&project).run(["init", "KITE"]).ok();
        let out = world.cli(&project).run(["task", "new", "Assets"]);
        let id = out.ok().stdout.lines().next().expect("id").to_string();
        std::fs::write(world.root().join("notes.txt"), "one").expect("source");
        std::fs::write(world.root().join("two.txt"), "two!").expect("source");
        let out = world
            .cli(&project)
            .run(["--json", "task", &id, "asset", "add", "../notes.txt"]);
        let aid = out.ok().json()["data"]["asset"]["id"]
            .as_str()
            .expect("asset id")
            .to_string();
        Setup {
            world,
            project,
            id,
            aid,
        }
    }

    fn asset(&self, args: &[&str]) -> Out {
        let mut argv = vec!["task", self.id.as_str(), "asset"];
        argv.extend(args);
        self.world.cli(&self.project).run(argv)
    }

    fn assets_dir(&self) -> PathBuf {
        let dir = std::fs::read_dir(self.project.join("docs/tasks"))
            .expect("task dir")
            .flatten()
            .find(|entry| entry.file_name().to_string_lossy().starts_with(&self.id))
            .expect("ticket dir");
        dir.path().join("assets")
    }

    fn versions(&self) -> Vec<(i64, String)> {
        let out = self.asset(&["versions", &self.aid, "--json"]);
        out.ok().json()["data"]["versions"]
            .as_array()
            .expect("versions")
            .iter()
            .map(|v| {
                (
                    v["n"].as_i64().expect("n"),
                    v["name"].as_str().expect("name").to_string(),
                )
            })
            .collect()
    }
}

#[test]
fn replace_prints_where_the_old_bytes_went_and_versions_lists_both() {
    let s = Setup::new();
    // A path relative to the caller; nothing was ever committed.
    let out = s.asset(&["replace", &s.aid, "../two.txt"]);
    out.ok();
    let copy = out
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("  old bytes: "))
        .and_then(|line| line.rsplit_once("→ "))
        .map(|(_, path)| path)
        .expect("the copy's path");
    assert!(copy.starts_with(".ticket/lost+found/"), "{}", out.stdout);
    assert_eq!(std::fs::read(s.project.join(copy)).expect("copy"), b"one");
    assert_eq!(
        std::fs::read(s.assets_dir().join("notes.txt")).expect("file"),
        b"two!"
    );
    assert!(
        out.stdout
            .starts_with(&format!("asset {} · notes.txt · ", s.aid)),
        "{}",
        out.stdout
    );
    assert!(out.stdout.contains(" · v2\n"), "{}", out.stdout);
    let named = |n| (n, "notes.txt".to_string());
    assert_eq!(s.versions(), [named(2), named(1)]);
    // Piped bytes.
    let out = s
        .world
        .cli(&s.project)
        .stdin("three")
        .run(["task", &s.id, "asset", "replace", &s.aid, "-"]);
    out.ok();
    assert_eq!(
        std::fs::read(s.assets_dir().join("notes.txt")).expect("file"),
        b"three"
    );
    assert_eq!(s.versions().len(), 3);
    s.world.cli(&s.project).run(["sync"]).ok();
}

#[test]
fn if_sha_refuses_bytes_the_caller_did_not_see() {
    let s = Setup::new();
    let sha = ticket::hashes::file_hash(b"one");
    let out = s.asset(&["replace", &s.aid, "../two.txt", "--if-sha", "deadbeef"]);
    out.code(1);
    assert!(
        out.stderr
            .contains(&format!("its sha256 is now {}", &sha[..8])),
        "{}",
        out.stderr
    );
    assert_eq!(s.versions().len(), 1);
    assert!(!s.project.join(".ticket/lost+found").exists());
    let out = s.asset(&["replace", &s.aid, "../two.txt", "--if-sha", &sha[..8]]);
    out.ok();
    assert_eq!(s.versions().len(), 2);
    // The guard moved on with the bytes.
    s.asset(&["replace", &s.aid, "../notes.txt", "--if-sha", &sha[..8]])
        .code(1);
}

#[test]
fn update_renames_and_captions() {
    let s = Setup::new();
    let out = s.asset(&[
        "update",
        &s.aid,
        "--name",
        "agreed.md",
        "--caption",
        "Agreed",
    ]);
    out.ok();
    assert!(
        out.stdout.contains("renamed: notes.txt → agreed.md"),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout
            .contains("references still spelling assets/notes.txt: 0"),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains("reference: [Agreed](assets/agreed.md)"),
        "{}",
        out.stdout
    );
    assert!(s.assets_dir().join("agreed.md").exists());
    assert!(!s.assets_dir().join("notes.txt").exists());
    let out = s.asset(&["update", &s.aid, "--caption", ""]);
    out.ok();
    assert!(out.stdout.contains("caption: (none)"), "{}", out.stdout);
    let list = s.asset(&["list", "--json"]).json();
    let asset = &list["data"]["assets"][0];
    assert_eq!(asset["caption"], serde_json::Value::Null);
    assert_eq!(asset["filename"], "agreed.md");
    assert_eq!(asset["former_names"], serde_json::json!(["notes.txt"]));

    // A name in use is refused, never numbered.
    s.asset(&["add", "../two.txt"]).ok();
    let out = s.asset(&["update", &s.aid, "--name", "two.txt"]);
    out.code(1);
    assert!(
        out.stderr.contains("\"two.txt\" is the name of asset"),
        "{}",
        out.stderr
    );
    s.world.cli(&s.project).run(["sync"]).ok();
}

#[test]
fn the_verbs_take_a_legacy_id() {
    let s = Setup::new();
    // The alias the migration leaves for a row that was a-000012.
    rusqlite::Connection::open(s.project.join(".ticket/ticket.db"))
        .expect("db")
        .execute(
            "INSERT INTO asset_aliases (alias, id) VALUES ('a-000012', ?1)",
            [&s.aid],
        )
        .expect("alias");
    for args in [
        ["replace", "a-000012", "../two.txt"].as_slice(),
        &["update", "A-000012", "--name", "renamed.txt"],
        &["versions", "a-000012"],
    ] {
        let out = s.asset(args);
        out.ok();
        assert!(out.stdout.contains(&s.aid), "{args:?}: {}", out.stdout);
    }
    assert_eq!(s.versions().len(), 2);
    assert!(s.assets_dir().join("renamed.txt").exists());
}
