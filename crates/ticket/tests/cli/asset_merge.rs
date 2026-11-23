//! TCK-8n07: two branches change one ticket's assets, real git merges them
//! and the real binary makes one set of assets of it — SPEC §5.2.1's
//! cross-branch story. Every case ends with both clones holding the same
//! assets and files, quiet and clean.
//!
//! - (a) different names added; (b) one name added on both sides (a side
//!   picked: C3; both kept: a pair); (c) both replaced; (d) renamed here,
//!   replaced there; (e) removed here, replaced there; (f) a text asset
//!   edited on both sides;
//! - a shared name settled in both clones independently converges or
//!   conflicts cleanly.

use crate::common;
use common::{commit_all, git, git_raw, pull, Out, TwoClones};

use std::path::Path;

use ticket::hashes::file_hash;
use ticket::model::Asset;

/// One ticket with one asset, in two clones.
struct Story {
    c: TwoClones,
    id: String,
    /// `seed.txt` ("seed\n", caption "seeded").
    seed: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Side {
    A,
    B,
}
use Side::{A, B};

impl Story {
    fn new() -> Story {
        let mut seed = String::new();
        let c = TwoClones::builder()
            .titles(&["Shots"])
            .seed(|a, ids| {
                let bytes = std::io::Cursor::new(b"seed\n");
                let out = ticket::assets::add_with(a, &ids[0], bytes, "seed.txt", Some("seeded"));
                seed = out.expect("seed").data["asset"]["id"]
                    .as_str()
                    .expect("id")
                    .to_string();
            })
            .build();
        let id = c.ids[0].clone();
        Story { c, id, seed }
    }

    fn path(&self, side: Side) -> &Path {
        match side {
            A => &self.c.a_path,
            B => &self.c.b_path,
        }
    }

    fn run(&self, side: Side, args: &[&str], stdin: Option<&[u8]>) -> Out {
        let mut cli = self.c.world.cli(self.path(side));
        if side == B {
            let registry = self.c.world.root().join("registry-b/projects.toml");
            cli = cli.env("TICKET_REGISTRY", registry);
        }
        if let Some(bytes) = stdin {
            cli = cli.stdin(bytes);
        }
        cli.run(args)
    }

    /// `ticket task <ID> asset …`.
    fn asset(&self, side: Side, args: &[&str], stdin: Option<&[u8]>) {
        let args = [&["task", &self.id, "asset"], args].concat();
        self.run(side, &args, stdin).ok();
    }

    /// Add an asset: its id.
    fn add(&self, side: Side, name: &str, bytes: &[u8], caption: &str) -> String {
        let args = ["add", "-", "--name", name, "--caption", caption];
        self.asset(side, &args, Some(bytes));
        let sha256 = file_hash(bytes);
        let found = self.live(side).into_iter().find(|a| a.sha256 == sha256);
        found.expect("added").id
    }

    fn sync(&self, side: Side, args: &[&str]) -> Out {
        self.run(side, &[&["sync"], args].concat(), None)
    }

    fn commit(&self, side: Side) {
        commit_all(self.path(side), "work");
    }

    fn rows(&self, side: Side) -> Vec<Asset> {
        let resolved = match side {
            A => &self.c.a,
            B => &self.c.b,
        };
        resolved.store.list_assets(&self.id, true).expect("assets")
    }

    fn live(&self, side: Side) -> Vec<Asset> {
        let mut rows = self.rows(side);
        rows.retain(|row| row.deleted_at.is_none());
        rows
    }

    /// The assets directory, relative to the project.
    fn dir(&self) -> String {
        let rel = ticket::mirror::locate_ticket(&self.c.a, &self.id).expect("locate");
        format!("{}/assets", rel.rel_dir.expect("dir"))
    }

    fn rel(&self, name: &str) -> String {
        format!("{}/{name}", self.dir())
    }

    fn spec(&self, name: &str) -> String {
        format!("{}:assets/{name}", self.id)
    }

    fn write(&self, side: Side, name: &str, bytes: &[u8]) {
        std::fs::write(self.path(side).join(self.rel(name)), bytes).expect("write");
    }

    /// Both sides change the repository, then each commits.
    fn both(&self, a: impl Fn(&Story), b: impl Fn(&Story)) {
        a(self);
        self.commit(A);
        b(self);
        self.commit(B);
    }

    /// B merges A: a git conflict, or not.
    fn merge(&self, conflict: bool) {
        assert_eq!(pull(self.path(B)), conflict, "git conflict");
    }

    /// Settle a git conflict of `side` by one of its sides.
    fn pick(&self, side: Side, which: &str, name: &str) {
        let path = self.path(side);
        git(path, &["checkout", which, "--", &self.rel(name)]);
        self.commit(side);
    }

    /// B is done: A follows, and nothing is left to do in either. `expected`
    /// are the live assets' `(id, filename, bytes, caption)`.
    fn converged(&self, expected: &[(&str, &str, &[u8], &str)]) {
        self.commit(B);
        assert!(!pull(self.path(A)), "A only follows");
        self.sync(A, &[]).ok();
        let facts = |side| {
            self.rows(side)
                .into_iter()
                .map(|a| {
                    (
                        (a.id, a.filename, a.sha256, a.caption, a.version),
                        (a.deleted_at, a.created_at, a.updated_at, a.former_names),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(facts(A), facts(B), "one fold");
        let mut live: Vec<_> = self
            .live(A)
            .into_iter()
            .map(|a| (a.id, a.filename, a.sha256, a.caption.unwrap_or_default()))
            .collect();
        live.sort();
        let mut want: Vec<_> = expected
            .iter()
            .map(|(id, name, bytes, caption)| {
                (
                    id.to_string(),
                    name.to_string(),
                    file_hash(bytes),
                    caption.to_string(),
                )
            })
            .collect();
        want.sort();
        assert_eq!(live, want);
        for side in [A, B] {
            let mut files: Vec<(String, Vec<u8>)> =
                std::fs::read_dir(self.path(side).join(self.dir()))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|entry| {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        (name, std::fs::read(entry.path()).expect("file"))
                    })
                    .collect();
            files.sort();
            let mut want: Vec<(String, Vec<u8>)> = expected
                .iter()
                .map(|(_, name, bytes, _)| (name.to_string(), bytes.to_vec()))
                .collect();
            want.sort();
            assert_eq!(files, want, "{side:?}");
            let out = self.sync(side, &["--json"]);
            out.ok();
            let data = &out.json()["data"];
            assert_eq!(data["imports"], serde_json::json!([]), "{side:?} is quiet");
            assert_eq!(data["counts"]["conflicts"], 0);
            assert_eq!(git(self.path(side), &["status", "--porcelain"]), "");
        }
        common::assert_fts_consistent(&self.c.a.store);
        common::assert_fts_consistent(&self.c.b.store);
    }
}

// --- (a) ------------------------------------------------------------------------------

#[test]
fn different_names_merge_clean() {
    let s = Story::new();
    s.both(
        |s| drop(s.add(A, "a.txt", b"from a", "A's")),
        |s| drop(s.add(B, "b.txt", b"from b", "B's")),
    );
    s.merge(false);
    s.sync(B, &[]).ok();
    let id = |name: &str| {
        let live = s.live(B);
        live.into_iter()
            .find(|a| a.filename == name)
            .expect(name)
            .id
    };
    s.converged(&[
        (&s.seed, "seed.txt", b"seed\n", "seeded"),
        (&id("a.txt"), "a.txt", b"from a", "A's"),
        (&id("b.txt"), "b.txt", b"from b", "B's"),
    ]);
}

// --- (b) ------------------------------------------------------------------------------

/// Both sides add `shot.txt`; B merges (git conflicts): A's id, B's id.
fn add_add() -> (Story, String, String) {
    let s = Story::new();
    let a = s.add(A, "shot.txt", b"from a", "A's");
    s.commit(A);
    let b = s.add(B, "shot.txt", b"from b", "B's");
    s.commit(B);
    s.merge(true);
    (s, a, b)
}

#[test]
fn one_name_on_both_sides_picked_is_a_conflict_keep_file_settles() {
    for (which, theirs) in [("--ours", false), ("--theirs", true)] {
        let (s, a, b) = add_add();
        s.pick(B, which, "shot.txt");
        let out = s.sync(B, &[]);
        out.code(2);
        assert!(
            out.stdout
                .contains("two live assets hold this name after a merge"),
            "{}",
            out.stdout
        );
        assert!(
            out.stdout.contains("  conflicts: 1 · missing: 0"),
            "{}",
            out.stdout
        );
        // The commands the report prints.
        let keep_db = format!("ticket sync --keep-db  {}", s.spec("shot.txt"));
        assert!(out.stdout.contains(&keep_db), "{}", out.stdout);
        s.sync(B, &["--keep-file", &s.rel("shot.txt")]).ok();
        let (id, bytes, caption): (_, &[u8], _) = match theirs {
            true => (&a, b"from a", "A's"),
            false => (&b, b"from b", "B's"),
        };
        s.converged(&[
            (&s.seed, "seed.txt", b"seed\n", "seeded"),
            (id, "shot.txt", bytes, caption),
        ]);
    }
}

#[test]
fn one_name_on_both_sides_kept_by_keep_db_renames() {
    let (s, a, b) = add_add();
    s.pick(B, "--ours", "shot.txt");
    s.sync(B, &[]).code(2);
    let out = s.sync(B, &["--keep-db", &s.spec("shot.txt")]);
    // The renamed asset's bytes are git's to give back.
    out.code(2);
    assert!(
        out.stdout
            .contains(&format!("asset {a} renamed to shot-2.txt")),
        "{}",
        out.stdout
    );
    let theirs = git(
        s.path(B),
        &["show", &format!("origin/main:{}", s.rel("shot.txt"))],
    );
    s.write(B, "shot-2.txt", theirs.as_bytes());
    s.sync(B, &[]).ok();
    s.converged(&[
        (&s.seed, "seed.txt", b"seed\n", "seeded"),
        (&a, "shot-2.txt", b"from a", "A's"),
        (&b, "shot.txt", b"from b", "B's"),
    ]);
}

#[test]
fn one_name_on_both_sides_both_kept_pairs() {
    let (s, a, b) = add_add();
    // git show :3:<path> > <dir>/assets/shot-theirs.txt
    let theirs = git(s.path(B), &["show", &format!(":3:{}", s.rel("shot.txt"))]);
    s.write(B, "shot-theirs.txt", theirs.as_bytes());
    s.pick(B, "--ours", "shot.txt");
    let out = s.sync(B, &["--json"]);
    out.ok();
    let imports = out.json()["data"]["imports"].clone();
    let renamed = serde_json::json!({"from": "shot.txt", "to": "shot-theirs.txt", "asset": a});
    assert!(
        imports
            .as_array()
            .expect("imports")
            .iter()
            .any(|note| note["renamed"] == renamed),
        "{imports}"
    );
    s.converged(&[
        (&s.seed, "seed.txt", b"seed\n", "seeded"),
        (&a, "shot-theirs.txt", b"from a", "A's"),
        (&b, "shot.txt", b"from b", "B's"),
    ]);
}

// --- (c) ------------------------------------------------------------------------------

#[test]
fn both_replaced_the_picked_side_wins() {
    for which in ["--ours", "--theirs"] {
        let s = Story::new();
        s.both(
            |s| s.asset(A, &["replace", &s.seed, "-"], Some(b"from a")),
            |s| s.asset(B, &["replace", &s.seed, "-"], Some(b"from b")),
        );
        s.merge(true);
        s.pick(B, which, "seed.txt");
        s.sync(B, &[]).ok();
        let bytes: &[u8] = match which {
            "--ours" => b"from b",
            _ => b"from a",
        };
        s.converged(&[(&s.seed, "seed.txt", bytes, "seeded")]);
    }
}

// --- (d) ------------------------------------------------------------------------------

fn rename_replace(s: &Story) {
    s.both(
        |s| s.asset(A, &["update", &s.seed, "--name", "named.txt"], None),
        |s| s.asset(B, &["replace", &s.seed, "-"], Some(b"from b")),
    );
}

/// Git follows the rename: nothing to settle.
#[test]
fn renamed_here_replaced_there_merges_clean() {
    let s = Story::new();
    rename_replace(&s);
    s.merge(false);
    s.sync(B, &[]).ok();
    s.converged(&[(&s.seed, "named.txt", b"from b", "seeded")]);
}

/// Git does not: modify/delete, and either kept file is the asset's.
#[test]
fn renamed_here_replaced_there_pairs_either_kept_file() {
    for keep_new in [true, false] {
        let s = Story::new();
        rename_replace(&s);
        let path = s.path(B);
        git(path, &["fetch", "-q", "origin"]);
        let merge = [
            "merge",
            "-q",
            "--no-edit",
            "-X",
            "no-renames",
            "origin/main",
        ];
        assert!(!git_raw(path, &merge).status.success(), "modify/delete");
        let drop = if keep_new { "seed.txt" } else { "named.txt" };
        git(path, &["rm", "-q", "-f", "--", &s.rel(drop)]);
        s.commit(B);
        s.sync(B, &[]).ok();
        let (name, bytes): (_, &[u8]) = match keep_new {
            true => ("named.txt", b"seed\n"),
            false => ("seed.txt", b"from b"),
        };
        s.converged(&[(&s.seed, name, bytes, "seeded")]);
    }
}

// --- (e) ------------------------------------------------------------------------------

/// A removes the asset, B replaces its bytes; B merges, keeping its file.
fn remove_replace() -> Story {
    let s = Story::new();
    s.both(
        |s| s.asset(A, &["remove", &s.seed], None),
        |s| s.asset(B, &["replace", &s.seed, "-"], Some(b"from b")),
    );
    s.merge(true);
    s
}

#[test]
fn removed_here_replaced_there_kept_is_a_conflict() {
    let s = remove_replace();
    s.commit(B);
    s.sync(B, &[]).code(2);
    s.sync(B, &["--keep-file", &s.spec("seed.txt")]).ok();
    s.converged(&[(&s.seed, "seed.txt", b"from b", "seeded")]);

    let s = remove_replace();
    s.commit(B);
    s.sync(B, &[]).code(2);
    let out = s.sync(B, &["--keep-db", &s.spec("seed.txt")]);
    out.ok();
    assert!(out.stdout.contains(".ticket/lost+found/"), "{}", out.stdout);
    s.converged(&[]);
}

#[test]
fn removed_here_replaced_there_deleted_is_clean() {
    let s = remove_replace();
    git(s.path(B), &["rm", "-q", "-f", "--", &s.rel("seed.txt")]);
    s.commit(B);
    s.sync(B, &[]).ok();
    s.converged(&[]);
}

// --- (f) ------------------------------------------------------------------------------

fn edit_edit(s: &Story) {
    s.both(
        |s| {
            s.write(A, "seed.txt", b"a\n");
            s.sync(A, &[]).ok();
        },
        |s| {
            s.write(B, "seed.txt", b"b\n");
            s.sync(B, &[]).ok();
        },
    );
}

/// `assets/** -merge`: git keeps one side whole and marks the conflict.
#[test]
fn a_text_asset_edited_on_both_sides_gets_no_markers() {
    let s = Story::new();
    edit_edit(&s);
    s.merge(true);
    let file = s.path(B).join(s.rel("seed.txt"));
    assert_eq!(std::fs::read(&file).expect("file"), b"b\n", "ours");
    s.pick(B, "--theirs", "seed.txt");
    s.sync(B, &[]).ok();
    s.converged(&[(&s.seed, "seed.txt", b"a\n", "seeded")]);
}

/// Without the attribute git writes markers: they are never imported.
#[test]
fn markers_that_arrive_are_a_conflict() {
    let s = Story::new();
    let attributes = s.path(A).join(".gitattributes");
    let text = std::fs::read_to_string(&attributes).expect("attributes");
    let text = text.replace("docs/tasks/**/assets/** -merge\n", "");
    std::fs::write(&attributes, text).expect("attributes");
    s.commit(A);
    s.merge(false);
    edit_edit(&s);
    s.merge(true);
    let file = s.path(B).join(s.rel("seed.txt"));
    let marked = std::fs::read_to_string(&file).expect("file");
    assert!(marked.contains("<<<<<<< "), "{marked}");
    s.commit(B);
    let out = s.sync(B, &[]);
    out.code(2);
    assert!(out.stdout.contains("conflict markers"), "{}", out.stdout);
    assert!(s
        .live(B)
        .iter()
        .all(|a| a.sha256 != file_hash(marked.as_bytes())));
    s.sync(B, &["--keep-db", &s.spec("seed.txt")]).code(1);
    s.write(B, "seed.txt", b"a and b\n");
    s.sync(B, &[]).ok();
    s.converged(&[(&s.seed, "seed.txt", b"a and b\n", "seeded")]);
}

// --- settled twice ------------------------------------------------------------------

/// Both clones hold both sides' `shot.txt` after merging each other, each
/// with the file `pick` names, and settle it on their own; then B merges A.
fn settled_twice(picks: [&str; 2], settle: impl Fn(&Story, Side)) -> (Story, String, String) {
    let s = Story::new();
    let a = s.add(A, "shot.txt", b"from a", "A's");
    s.commit(A);
    let b = s.add(B, "shot.txt", b"from b", "B's");
    s.commit(B);
    for side in [A, B] {
        git(s.path(side), &["fetch", "-q", "origin"]);
    }
    for (side, which) in [(A, picks[0]), (B, picks[1])] {
        let merge = ["merge", "-q", "--no-edit", "origin/main"];
        assert!(!git_raw(s.path(side), &merge).status.success());
        s.pick(side, which, "shot.txt");
        s.sync(side, &[]).code(2);
        settle(&s, side);
        s.commit(side);
    }
    (s, a, b)
}

#[test]
fn the_same_choice_in_both_clones_converges() {
    let (s, a, _) = settled_twice(["--ours", "--theirs"], |s, side| {
        s.sync(side, &["--keep-file", &s.spec("shot.txt")]).ok();
    });
    s.merge(false);
    s.sync(B, &[]).ok();
    s.converged(&[
        (&s.seed, "seed.txt", b"seed\n", "seeded"),
        (&a, "shot.txt", b"from a", "A's"),
    ]);
}

/// Each removed the other's: both are removed, and the file asks whose it is.
#[test]
fn opposite_choices_conflict_cleanly() {
    let (s, a, b) = settled_twice(["--ours", "--ours"], |s, side| {
        s.sync(side, &["--keep-file", &s.spec("shot.txt")]).ok();
    });
    s.merge(true);
    s.pick(B, "--theirs", "shot.txt");
    let out = s.sync(B, &[]);
    out.code(2);
    assert!(
        out.stdout.contains("asset was removed but its file"),
        "{}",
        out.stdout
    );
    assert!(s.live(B).iter().all(|asset| asset.id != a && asset.id != b));
    s.sync(B, &["--keep-file", &s.spec("shot.txt")]).ok();
    // The bytes are A's: so is the asset.
    s.converged(&[
        (&s.seed, "seed.txt", b"seed\n", "seeded"),
        (&a, "shot.txt", b"from a", "A's"),
    ]);
}

/// Each renamed the other's to `shot-2.txt`, and brought its bytes back.
#[test]
fn independent_renames_converge() {
    let (s, a, b) = settled_twice(["--ours", "--ours"], |s, side| {
        s.sync(side, &["--keep-db", &s.spec("shot.txt")]).code(2);
        let theirs = git(
            s.path(side),
            &["show", &format!("origin/main:{}", s.rel("shot.txt"))],
        );
        s.write(side, "shot-2.txt", theirs.as_bytes());
        s.sync(side, &[]).ok();
    });
    s.merge(true);
    // Both assets went to shot-2.txt. B's two files say which is which.
    git(s.path(B), &["checkout", "--ours", "--", &s.dir()]);
    s.commit(B);
    s.sync(B, &[]).ok();
    s.converged(&[
        (&s.seed, "seed.txt", b"seed\n", "seeded"),
        (&a, "shot-2.txt", b"from a", "A's"),
        (&b, "shot.txt", b"from b", "B's"),
    ]);
}
