//! TCK-rzaz (SPEC §6 "Part of an id"): the start of a ticket id, through the
//! real binary. [`every_read_takes_a_part_and_every_write_refuses_it`] walks
//! the live command tree: every command that takes a ticket id has a row in
//! [`rows`], as a read or as a write. What a part looks like is `ids`' unit
//! test; that the HTTP API takes none is `server`'s
//! `api::errors::the_api_takes_whole_ids_only`. A query is its own reader of
//! parts (`engine`'s `query::the_start_of_an_id_names_it`).

use crate::common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clap::CommandFactory;
use serde_json::{json, Value};

use common::{Out, World};

/// The ticket the rows are about, and one beside it.
const T: &str = "KITE-mapk";
const O: &str = "KITE-bcdf";
/// Ways to write a part of `T`.
const PARTS: [&str; 4] = ["map", "KITE-map", "kite-MAP", "mapk"];

struct Setup {
    world: World,
    project: PathBuf,
}

impl Setup {
    fn new() -> Setup {
        let world = World::new();
        let project = world.dir("project");
        let setup = Setup { world, project };
        setup.run(&["init", "KITE"], None).ok();
        setup
    }

    fn run<S: AsRef<str>>(&self, args: &[S], stdin: Option<&str>) -> Out {
        let cli = self.world.cli(&self.project).actor("ada");
        let cli = match stdin {
            Some(text) => cli.stdin(text),
            None => cli,
        };
        cli.run(args.iter().map(AsRef::as_ref))
    }

    /// A ticket with an id of our choosing: a directory that `sync` adopts.
    fn adopt(&self, id: &str, title: &str, status: &str) {
        let dir = self.project.join(format!("docs/tasks/{id}-T"));
        std::fs::create_dir_all(&dir).expect("ticket dir");
        std::fs::write(
            dir.join("ticket.md"),
            format!(
                "---\nid: {id}\ntitle: {title}\nstatus: {status}\ntheme:\nrelease:\ncreated: \
                 2026-08-20T10:00:00Z\nmodified: 2026-08-20T10:00:00Z\nclosed:\nrevision: x\n\
                 blocks: []\nrelated: []\n---\n\n# Description\n\nalpha beta\n"
            ),
        )
        .expect("ticket.md");
    }

    /// Everything stored: the database as it is, the mirror, the log files.
    fn snapshot(&self) -> String {
        format!(
            "{}\n{}",
            common::api::dump_db_raw(&self.project),
            common::api::dump_mirror_tree(&self.project.join("docs/tasks")),
        )
    }

    /// The id `select` finds in the `--json` answer of `args`.
    fn id_of(&self, args: &[&str], stdin: Option<&str>, at: &str) -> String {
        let out = self.run(&[&["--json"], args].concat(), stdin);
        let value = out.ok().json();
        let id = value.pointer(at).and_then(Value::as_str);
        id.unwrap_or_else(|| panic!("no {at} in {value}"))
            .to_string()
    }
}

/// What a command does with a part.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Read,
    /// The exit code with the whole id: 0 shows that it is only the part
    /// that is refused.
    Write(i32),
}
use Kind::{Read, Write};

/// One command; `{ID}` stands for the id it is asked with.
struct Row {
    path: &'static str,
    args: Vec<String>,
    stdin: Option<&'static str>,
    kind: Kind,
}

const PATCH: &str = "<<<<<<< SEARCH\nalpha\n=======\ngamma\n>>>>>>> REPLACE\n";
const QUESTION: &str = "# Which?\nwhy\n## a\n## b\n";
const QUESTION_2: &str = "# Which one?\nwhy\n## a\n## b\n";

/// Every command that takes a ticket id, in an order in which the writes
/// succeed one after the other. `c`, `q` and `a` are a comment, a question
/// and an asset of [`T`].
fn rows(c: &str, q: &str, a: &str, root: &Path) -> Vec<Row> {
    let file = root.join("file.txt").to_string_lossy().into_owned();
    let got = root.join("got.txt").to_string_lossy().into_owned();
    let row = |path: &'static str, args: &[&str], stdin, kind| Row {
        path,
        args: args.iter().map(|arg| arg.to_string()).collect(),
        stdin,
        kind,
    };
    // `task <ID>` plus the rest of the path, plus `more`.
    let task = |path: &'static str, more: &[&str], stdin, kind| {
        let words = path.strip_prefix("task <ID>").expect("a task path");
        let args: Vec<&str> = ["task", "{ID}"]
            .into_iter()
            .chain(words.split_whitespace())
            .chain(more.iter().copied())
            .collect();
        row(path, &args, stdin, kind)
    };
    vec![
        task("task <ID>", &[], None, Read),
        task("task <ID> desc", &[], None, Read),
        task("task <ID> desc get", &[], None, Read),
        task("task <ID> spec", &[], None, Read),
        task("task <ID> spec get", &[], None, Read),
        task("task <ID> report", &[], None, Read),
        task("task <ID> report get", &[], None, Read),
        task("task <ID> report template", &[], None, Read),
        task("task <ID> comment list", &[], None, Read),
        task("task <ID> question list", &[], None, Read),
        task("task <ID> question template", &[], None, Read),
        task("task <ID> links", &[], None, Read),
        task("task <ID> brief", &[], None, Read),
        task("task <ID> asset list", &[], None, Read),
        task("task <ID> asset get", &[a, "-o", &got], None, Read),
        task("task <ID> asset versions", &[a], None, Read),
        row("list", &["list", "--parent", "{ID}"], None, Read),
        row("similar", &["similar", "{ID}"], None, Read),
        // --- writes ---
        task(
            "task <ID> update",
            &[],
            Some(r#"{"title":"Renamed"}"#),
            Write(0),
        ),
        task("task <ID> edit", &[], None, Write(2)), // no terminal
        task("task <ID> move", &["todo"], None, Write(0)),
        row(
            "task <ID> update",
            &["task", O, "update"],
            Some(r#"{"position":{"after":"{ID}"}}"#),
            Write(0),
        ),
        row(
            "order set",
            &["order", "todo", "set"],
            Some("1. {ID} · Title\n"),
            Write(0),
        ),
        row(
            "stream set",
            &["stream", "set"],
            Some("## A\n\n- {ID} · Title\n"),
            Write(0),
        ),
        row(
            "task new",
            &["task", "new", "Child", "--parent", "{ID}"],
            None,
            Write(0),
        ),
        task("task <ID> claim", &["--ttl", "2h"], None, Write(0)),
        task("task <ID> heartbeat", &[], None, Write(0)),
        task("task <ID> reclaim", &[], None, Write(1)), // the lease runs
        task("task <ID> unclaim", &[], None, Write(0)),
        task("task <ID> desc patch", &[], Some(PATCH), Write(0)),
        task("task <ID> desc set", &[], Some("alpha\n"), Write(0)),
        task("task <ID> desc append", &[], Some("beta\n"), Write(0)),
        task("task <ID> spec set", &[], Some("alpha\n"), Write(0)),
        task("task <ID> spec append", &[], Some("beta\n"), Write(0)),
        task("task <ID> spec patch", &[], Some(PATCH), Write(0)),
        task("task <ID> report set", &[], Some("alpha\n"), Write(0)),
        task("task <ID> report append", &[], Some("beta\n"), Write(0)),
        task("task <ID> report patch", &[], Some(PATCH), Write(0)),
        task(
            "task <ID> comment add",
            &["--target", "desc", "--from", "L1-C1", "--to", "L1-C4"],
            Some("note"),
            Write(0),
        ),
        task("task <ID> comment close", &[c], None, Write(0)),
        task("task <ID> comment reopen", &[c], None, Write(0)),
        task("task <ID> comment edit", &[c], Some("other"), Write(0)),
        task("task <ID> comment remove", &[c], None, Write(0)),
        task("task <ID> question add", &[], Some(QUESTION), Write(0)),
        task("task <ID> question edit", &[q], Some(QUESTION_2), Write(0)),
        task(
            "task <ID> question approve",
            &[q, "--suggestion", "1"],
            None,
            Write(0),
        ),
        task("task <ID> question unapprove", &[q], None, Write(0)),
        task(
            "task <ID> question answer",
            &[q, "--text", "a"],
            None,
            Write(0),
        ),
        task("task <ID> question unanswer", &[q], None, Write(0)),
        task("task <ID> question clarify", &[q], None, Write(0)),
        task("task <ID> question unclarify", &[q], None, Write(0)),
        task(
            "task <ID> question answer",
            &[q, "--text", "b"],
            None,
            Write(0),
        ),
        task("task <ID> question resolve", &[q], None, Write(0)),
        task("task <ID> question reopen", &[q], None, Write(0)),
        task("task <ID> link add", &["blocks", O], None, Write(0)),
        task("task <ID> link remove", &["blocks", O], None, Write(0)),
        row(
            "task <ID> link add",
            &["task", O, "link", "add", "related", "{ID}"],
            None,
            Write(0),
        ),
        row(
            "task <ID> link remove",
            &["task", O, "link", "remove", "related", "{ID}"],
            None,
            Write(0),
        ),
        task("task <ID> asset add", &[&file], None, Write(0)),
        task(
            "task <ID> asset update",
            &[a, "--caption", "x"],
            None,
            Write(0),
        ),
        task("task <ID> asset replace", &[a, &file], None, Write(0)),
        task("task <ID> asset remove", &[a], None, Write(0)),
        row(
            "sync",
            &["sync", "--keep-file", "{ID}:ticket.md"],
            None,
            Write(1),
        ), // no conflict
        row("sync", &["sync", "--keep-db", "{ID}:*"], None, Write(1)),
        task("task <ID> restore", &[], None, Write(1)), // not deleted
        task("task <ID> delete", &[], None, Write(0)),
        task(
            "task <ID> delete",
            &["--purge", "--yes-purge"],
            None,
            Write(0),
        ),
    ]
}

impl Row {
    fn args(&self, id: &str) -> Vec<String> {
        self.args
            .iter()
            .map(|arg| arg.replace("{ID}", id))
            .collect()
    }

    fn stdin(&self, id: &str) -> Option<String> {
        self.stdin.map(|text| text.replace("{ID}", id))
    }

    fn run(&self, setup: &Setup, id: &str, json: bool) -> Out {
        let mut args = self.args(id);
        if json {
            args.insert(0, "--json".into());
        }
        setup.run(&args, self.stdin(id).as_deref())
    }

    fn check_read(&self, setup: &Setup, part: &str) {
        let what = format!("{} with {part}", self.path);
        let (whole, out) = (self.run(setup, T, false), self.run(setup, part, false));
        assert_eq!(out.code, whole.code, "{what}: {}", out.stderr);
        assert_eq!(out.stdout, whole.stdout, "{what}");
        // `similar` has no index here, or is not built in: an error.
        let reads = whole.code == 0;
        assert_eq!(reads, self.path != "similar", "{what}: {}", whole.stderr);
        let note = format!("{part} is {T} · Target");
        let line = if reads {
            format!("note: {note}\n")
        } else {
            String::new()
        };
        assert_eq!(out.stderr, format!("{line}{}", whole.stderr), "{what}");
        let mut want = self.run(setup, T, true).json();
        if reads {
            want["data"]["notes"] = json!([note]);
        }
        assert_eq!(self.run(setup, part, true).json(), want, "{what}");
    }

    fn check_write(&self, setup: &Setup, part: &str, whole_exit: i32) {
        let what = format!("{} with {part}", self.path);
        let out = self.run(setup, part, false);
        let exit = if whole_exit == 2 { 2 } else { 1 };
        out.code(exit);
        assert_eq!(out.stdout, "", "{what}");
        let says = format!(
            "\n{part} is not a whole ticket id, and a command that writes needs one. It may \
             mean:\n  {T} · "
        );
        assert!(out.stderr.starts_with("error: "), "{what}: {}", out.stderr);
        assert!(out.stderr.contains(&says), "{what}: {}", out.stderr);
        let json = self.run(setup, part, true);
        json.code(exit);
        assert_eq!(json.stderr, "", "{what}");
        let error = json.json()["error"].clone();
        let named = &error["details"]["partial_ids"];
        assert_eq!(named[0]["given"], part, "{what}: {error}");
        assert_eq!(named[0]["matches"][0]["id"], T, "{what}: {error}");
        assert_eq!(named[0]["more"], false, "{what}: {error}");
        assert_eq!(named.as_array().map(Vec::len), Some(1), "{what}: {error}");
    }
}

#[test]
fn every_read_takes_a_part_and_every_write_refuses_it() {
    let setup = Setup::new();
    setup.adopt(T, "Target", "backlog");
    setup.adopt(O, "Other", "todo");
    setup.run(&["sync"], None).ok();
    std::fs::write(setup.world.root().join("file.txt"), "other bytes").expect("file");
    let first = setup.world.root().join("first.txt");
    std::fs::write(&first, "bytes").expect("asset source");
    let a = setup.id_of(
        &["task", T, "asset", "add", &first.to_string_lossy()],
        None,
        "/data/asset/id",
    );
    let span = ["--target", "desc", "--from", "L1-C1", "--to", "L1-C5"];
    setup
        .run(
            &[&["task", T, "comment", "add"][..], &span].concat(),
            Some("c"),
        )
        .ok();
    let c = setup.id_of(&["task", T, "comment", "list"], None, "/data/rows/0/id");
    setup
        .run(&["task", T, "question", "add"], Some(QUESTION))
        .ok();
    let q = setup.id_of(&["task", T, "question", "list"], None, "/data/rows/0/id");

    let before = setup.snapshot();
    let rows = rows(&c, &q, &a, setup.world.root());
    for row in &rows {
        if row.kind == Read {
            for part in PARTS {
                row.check_read(&setup, part);
            }
        }
    }
    let got = std::fs::read_to_string(setup.world.root().join("got.txt"));
    assert_eq!(got.expect("asset get wrote it"), "bytes");
    assert_eq!(setup.snapshot(), before, "a read stored something");

    for row in &rows {
        if let Write(whole_exit) = row.kind {
            let before = setup.snapshot();
            for part in PARTS {
                row.check_write(&setup, part, whole_exit);
            }
            assert_eq!(setup.snapshot(), before, "{} wrote", row.path);
            // The same with the whole id.
            let out = row.run(&setup, T, false);
            assert_eq!(out.code, whole_exit, "{}: {}", row.path, out.stderr);
            assert!(
                !out.stderr.contains("not a whole ticket id"),
                "{}",
                out.stderr
            );
            if row.args == ["task", "{ID}", "delete"] {
                // Only a whole id names a deleted ticket.
                let out = setup.run(&["task", "map", "restore"], None);
                assert!(out.code(1).stderr.contains("not found"), "{}", out.stderr);
                setup.run(&["task", T, "restore"], None).ok();
            }
        }
    }
}

/// Every command of the tree that takes a ticket id has a row, and the
/// code's own idea of what reads (`TaskIdCommand::only_reads`) is the rows'.
#[test]
fn every_command_with_a_ticket_id_is_a_read_or_a_write() {
    let rows = rows("c-1", "q-1", "a-1", Path::new("/world"));
    let mut kinds: BTreeMap<&str, bool> = BTreeMap::new();
    for row in &rows {
        let reads = row.kind == Read;
        assert_eq!(
            *kinds.entry(row.path).or_insert(reads),
            reads,
            "{}",
            row.path
        );
        if row.path.starts_with("task <ID>") {
            let tokens = row.args("KITE-mapk")[1..].to_vec();
            let target = ticket::cli::try_parse_task_target(&tokens).expect("parses");
            let only = target.command.is_none_or(|command| command.only_reads());
            assert_eq!(only, reads, "{}", row.path);
        }
    }
    let paths = ticket::cli::live_command_paths();
    for path in kinds.keys() {
        assert!(
            paths.contains(&format!("ticket {path}")),
            "{path} is no command"
        );
    }
    let root = ticket::cli::Cli::command();
    for path in paths.iter().filter_map(|path| path.strip_prefix("ticket ")) {
        if kinds.contains_key(path) {
            continue;
        }
        if path.starts_with("task <ID>") {
            // A group: not a command of its own, and its members are rows.
            let prefix = format!("ticket {path} ");
            let mut members = paths.iter().filter(|other| other.starts_with(&prefix));
            assert!(members.next().is_some(), "{path}: no row");
            let (words, target) = (path.split(' ').skip(2), ticket::cli::TaskTarget::command());
            let group = find(&target, words);
            assert!(group.is_subcommand_required_set(), "{path}: no row");
            continue;
        }
        for arg in find(&root, path.split(' ')).get_arguments() {
            for name in arg.get_value_names().unwrap_or_default() {
                assert!(
                    !["ID", "OTHER-ID"].contains(&name.as_str()),
                    "{path} takes a ticket id ({arg}): no row"
                );
            }
        }
    }
}

fn find<'a, 'c>(
    command: &'c clap::Command,
    path: impl Iterator<Item = &'a str>,
) -> &'c clap::Command {
    path.fold(command, |command, name| {
        command.find_subcommand(name).expect("live command path")
    })
}

// --- what a part names ---------------------------------------------------------

/// A project with these tickets, put straight into its database.
fn project_with(tickets: &[(&str, &str)]) -> Setup {
    let setup = Setup::new();
    for (id, status) in tickets {
        insert(&setup, id, status);
    }
    setup
}

fn sql(setup: &Setup, statement: &str) {
    rusqlite::Connection::open(setup.project.join(".ticket/ticket.db"))
        .expect("open database")
        .execute_batch(statement)
        .unwrap_or_else(|err| panic!("{statement}: {err}"));
}

fn insert(setup: &Setup, id: &str, status: &str) {
    sql(
        setup,
        &format!(
            "INSERT INTO tickets (id, num, title, status, created_at, modified_at, desc_hash, \
             spec_hash, revision) VALUES ('{id}', (SELECT COUNT(*) + 1 FROM tickets), \
             'About {id}', '{status}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', '', '', '')"
        ),
    );
}

/// The ticket `id` reads as, if any.
fn named(setup: &Setup, id: &str) -> Option<String> {
    let out = setup.run(&["--json", "task", id], None);
    (out.code == 0).then(|| {
        out.json()["data"]["ticket"]["id"]
            .as_str()
            .expect("id")
            .to_string()
    })
}

#[test]
fn whole_ids_win_and_only_a_unique_start_names_a_ticket() {
    let setup = project_with(&[
        ("KITE-mapk", "done"),
        ("KITE-mapkz", "todo"),
        ("KITE-00kr", "todo"),
        ("KITE-gqne", "todo"),
        ("KITE-gqnex", "todo"),
        ("KITE-hdmk", "todo"),
        ("KITE-hdmq", "todo"),
        ("KITE-new2", "todo"),
    ]);
    sql(
        &setup,
        "UPDATE tickets SET deleted_at = '2026-01-02T00:00:00Z' \
          WHERE id IN ('KITE-gqne', 'KITE-hdmq');
         INSERT INTO ticket_aliases VALUES ('KITE-0042', 'KITE-mapk', '2026-01-01T00:00:00Z');",
    );
    let some = |id: &str| Some(id.to_string());
    for (given, want) in [
        // A whole id, with the code or without, is never the start of another.
        ("KITE-mapk", some("KITE-mapk")),
        ("mapk", some("KITE-mapk")),
        ("MAPKZ", some("KITE-mapkz")),
        // Nor is a deleted one.
        ("KITE-gqne", some("KITE-gqne")),
        ("gqne", some("KITE-gqne")),
        // Starts.
        ("00k", some("KITE-00kr")),
        ("kite-00K", some("KITE-00kr")),
        // Two tickets: `gqn` and `map` name neither, but a deleted one is
        // not counted.
        ("map", None),
        ("gqn", some("KITE-gqnex")),
        ("hdm", some("KITE-hdmk")),
        // Only the start: not the middle, not the end.
        ("apk", None),
        ("dmk", None),
        // Too short, digits alone, letters no id has, wildcards.
        ("00", None),
        ("KITE-00", None),
        ("KITE-00%", None),
        ("00_", None),
        ("0042", None),
        ("42", None),
        ("KITE-004", None),
        ("KITE-gqnel", None),
        // A legacy id as ever.
        ("kite-0042", some("KITE-mapk")),
        // Another project's, whatever it is there.
        ("AF-00k", None),
        // Words of the command line are what they were.
        ("KITE-new", some("KITE-new2")),
    ] {
        assert_eq!(named(&setup, given), want, "{given}");
    }
    let before = setup.snapshot();
    assert!(setup
        .run(&["task", "new"], None)
        .code(1)
        .stderr
        .contains("<TITLE>"));
    assert_eq!(setup.snapshot(), before);
    // No match: the error of before.
    let out = setup.run(&["task", "zzz"], None);
    out.code(1);
    assert_eq!(
        out.stderr,
        "error: ticket zzz not found in project KITE — check the id, or run `ticket list`\n"
    );
    // A deleted ticket reads like one, also by its bare suffix.
    assert!(setup
        .run(&["task", "gqne"], None)
        .ok()
        .stdout
        .contains("DELETED"));
    setup.run(&["task", "gqne", "brief"], None).code(1);
}

#[test]
fn several_matches_are_listed_and_refused() {
    let setup = project_with(&[
        ("KITE-mapa", "done"),
        ("KITE-mapz", "todo"),
        ("KITE-mapc", "canceled"),
    ]);
    let out = setup.run(&["task", "map", "desc"], None);
    out.code(1);
    assert_eq!(out.stdout, "");
    assert_eq!(
        out.stderr,
        "error: map is the start of several ticket ids in project KITE — write more of it:\n  \
         KITE-mapz · About KITE-mapz [todo]\n  KITE-mapa · About KITE-mapa [done]\n  \
         KITE-mapc · About KITE-mapc [canceled]\n"
    );
    for args in [&["task", "map"][..], &["list", "--parent", "map"]] {
        let out = setup.run(&[&["--json"], args].concat(), None);
        out.code(1);
        let error = out.json()["error"].clone();
        assert_eq!(error["code"], "invalid");
        let hit = |id: &str, status: &str| json!({ "id": id, "title": format!("About {id}"), "status": status });
        assert_eq!(
            error["details"],
            json!({ "partial_ids": [{
                "given": "map",
                "matches": [
                    hit("KITE-mapz", "todo"),
                    hit("KITE-mapa", "done"),
                    hit("KITE-mapc", "canceled"),
                ],
                "more": false,
            }] })
        );
    }
    // A write lists them too.
    let out = setup.run(&["task", "map", "move", "done"], None);
    out.code(1);
    assert_eq!(
        out.stderr.matches("\n  KITE-map").count(),
        3,
        "{}",
        out.stderr
    );

    for letter in "bdefgh".chars() {
        insert(&setup, &format!("KITE-map{letter}"), "done");
    }
    let out = setup.run(&["--json", "task", "map"], None);
    let listed = &out.code(1).json()["error"]["details"]["partial_ids"][0];
    assert_eq!(listed["matches"].as_array().map(Vec::len), Some(8));
    assert_eq!(listed["more"], true);
    let out = setup.run(&["task", "map"], None);
    assert!(out.stderr.ends_with("]\n  … and more\n"), "{}", out.stderr);
}

/// A write's error keeps its kind and details; each id that is not whole is
/// explained once.
#[test]
fn a_refused_write_keeps_its_own_error() {
    let setup = project_with(&[("KITE-mapk", "todo"), ("KITE-bcdf", "todo")]);
    let out = setup.run(
        &["--json", "task", "map", "link", "add", "blocks", "bcd"],
        None,
    );
    let error = out.code(1).json()["error"].clone();
    let message = error["message"].as_str().expect("message");
    assert!(
        message.starts_with("ticket map not found in project KITE"),
        "{message}"
    );
    let given: Vec<&Value> = error["details"]["partial_ids"]
        .as_array()
        .expect("partial_ids")
        .iter()
        .map(|entry| &entry["given"])
        .collect();
    assert_eq!(given, ["map", "bcd"]);
    assert_eq!(error["code"], "not-found");

    let out = setup.run(
        &[
            "--json",
            "task",
            "KITE-mapk",
            "link",
            "add",
            "blocks",
            "bcd",
        ],
        None,
    );
    let error = out.code(1).json()["error"].clone();
    assert_eq!(error["code"], "invalid");
    assert_eq!(error["details"]["project_prefix"], "KITE", "{error}");
    assert_eq!(
        error["details"]["partial_ids"][0]["given"], "bcd",
        "{error}"
    );

    let out = setup.run(&["task", "map", "link", "add", "related", "map"], None);
    assert_eq!(
        out.stderr.matches("not a whole ticket id").count(),
        1,
        "{}",
        out.stderr
    );
    // A write that fails for another reason says nothing of ids.
    let out = setup.run(&["task", "KITE-mapk", "restore"], None);
    assert_eq!(
        out.code(1).stderr,
        "error: ticket KITE-mapk is not deleted — nothing to restore\n"
    );
}

/// The resolver for reads has one caller, which no core uses.
#[test]
fn only_the_read_wrapper_resolves_a_part() {
    fn scan(dir: &Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("read src").flatten() {
            let path = entry.path();
            if path.is_dir() {
                scan(&path, found);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).expect("read source");
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                for _ in text.matches(".resolve_read_id(") {
                    found.push(format!("{name} resolves"));
                }
                // A core is `*_with`; the server calls no `cmd_*`.
                let mut inside = "";
                for line in text.lines() {
                    if let Some(at) = line.find("fn ") {
                        inside = line[at + 3..].split(['(', '<']).next().unwrap_or_default();
                    }
                    if line.contains("read_id::read(") && !inside.starts_with("cmd_") {
                        found.push(format!("{name}: {inside} reads"));
                    }
                }
                if path.components().any(|part| part.as_os_str() == "server") {
                    assert!(!text.contains("read_id"), "{name}");
                }
            }
        }
    }
    let mut found = Vec::new();
    scan(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    );
    assert_eq!(found, ["read_id.rs resolves"]);
}
