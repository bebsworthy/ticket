//! TCK-vhsa: `question add` markdown input through the real binary — the
//! heredoc lowers to exactly what the equivalent JSONL line stores, several
//! `#` add several questions, front matter is single-question, the quality
//! warnings ride stderr / `data.warnings` with exit 0, and local images
//! (cwd-relative) upload as assets atomically with the add.

use crate::common;

use std::path::{Path, PathBuf};

use serde_json::Value;

use common::World;

/// A PNG header plus `tag` (distinct bytes per tag; `sniff_mime` sees PNG).
fn png(tag: u8) -> Vec<u8> {
    vec![
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, b'I', b'H', b'D', b'R', tag,
    ]
}

/// An initialized project `KITE` with one ticket; `work` is a separate
/// directory (inside the world) the images live in and the CLI runs from.
struct Setup {
    world: World,
    project: PathBuf,
    work: PathBuf,
    id: String,
}

impl Setup {
    fn new() -> Setup {
        let world = World::new();
        let project = world.dir("project");
        world.cli(&project).run(["init", "KITE"]).ok();
        let out = world.cli(&project).run(["task", "new", "Target"]);
        out.ok();
        let id = out.stdout.lines().next().expect("id line").to_string();
        let work = project.join("work");
        std::fs::create_dir_all(&work).expect("work dir");
        Setup {
            world,
            project,
            work,
            id,
        }
    }

    /// `question add --json` from `work`, stdin `text`.
    fn add(&self, text: &str) -> common::Out {
        self.world
            .cli(&self.work)
            .stdin(text)
            .run(["task", &self.id, "question", "add", "--json"])
    }

    /// The ticket's mirror directory.
    fn ticket_dir(&self) -> PathBuf {
        let tasks = self.project.join("docs/tasks");
        std::fs::read_dir(&tasks)
            .expect("task dir")
            .flatten()
            .map(|entry| entry.path())
            .find(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with(&self.id))
            })
            .expect("ticket dir")
    }

    fn asset_files(&self) -> Vec<String> {
        let dir = self.ticket_dir().join("assets");
        let mut names: Vec<String> = std::fs::read_dir(dir)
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
}

/// A row without its run-specific keys.
fn shape(row: &Value) -> Value {
    let mut row = row.clone();
    let map = row.as_object_mut().expect("row object");
    for key in ["id", "date", "asked_by"] {
        map.remove(key);
    }
    row
}

#[test]
fn the_heredoc_example_equals_its_jsonl_twin() {
    let s = Setup::new();
    let markdown = s.add(
        "---\ndefault: 1\nblocking: true\n---\n# One-line question\n\nContext until the first ##: \
         why.\n\n```mermaid\ngraph TD\n## not an option\n```\n\n## Option title (recommended)\n\
         Free markdown: a table.\n\n## Other\nNo.\n",
    );
    markdown.ok();
    let jsonl = s.add(concat!(
        r#"{"question":"One-line question","context":"Context until the first ##: why.\n\n```mermaid\ngraph TD\n## not an option\n```","#,
        r#""suggestions":[{"text":"Option title","detail":"Free markdown: a table.","recommended":true},{"text":"Other","detail":"No."}],"default":1,"blocking":true}"#,
        "\n"
    ));
    jsonl.ok();
    let (md, js) = (markdown.json(), jsonl.json());
    assert_eq!(
        shape(&md["data"]["rows"][0]),
        shape(&js["data"]["rows"][0]),
        "{md}\n{js}"
    );
    assert_eq!(md["data"]["rows"][0]["default"], 1);
    assert_eq!(md["data"]["rows"][0]["blocking"], true);
    // Both fully specified: no quality warnings.
    assert!(md["data"].get("warnings").is_none(), "{md}");
}

#[test]
fn several_questions_land_in_order_and_front_matter_is_single_question() {
    let s = Setup::new();
    let out = s.add("# First?\nwhy 1\n# Second?\nwhy 2\n\n# Third?\nwhy 3\n");
    out.ok();
    let texts: Vec<String> = out.json()["data"]["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["question"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(texts, ["First?", "Second?", "Third?"]);

    let out = s.add("---\nblocking: true\n---\n# A?\n# B?\n");
    assert_eq!(out.code, 1, "{}", out.stdout);
    assert!(
        out.stdout.contains(
            "line 1: front matter applies to a single question — this call has 2 (lines 4, 5)"
        ),
        "{}",
        out.stdout
    );
}

#[test]
fn front_matter_multiple_matches_the_jsonl_key() {
    let s = Setup::new();
    let md = s.add("---\nmultiple: true\n---\n# Which?\nctx\n## a\nA\n## b\nB\n");
    md.ok();
    let js = s.add(
        "{\"question\":\"Which?\",\"context\":\"ctx\",\"suggestions\":[{\"text\":\"a\",\"detail\":\"A\"},{\"text\":\"b\",\"detail\":\"B\"}],\"multiple\":true}\n",
    );
    js.ok();
    assert_eq!(md.json()["data"]["rows"][0]["multiple"], true);
    assert_eq!(
        shape(&md.json()["data"]["rows"][0]),
        shape(&js.json()["data"]["rows"][0])
    );
}

#[test]
fn quality_warnings_exit_zero_in_both_modes_and_both_formats() {
    let s = Setup::new();
    let plain = s
        .world
        .cli(&s.work)
        .stdin("# Bare?\n## a\n## b\nwhy b\n## c (default)\n")
        .run(["task", &s.id, "question", "add"]);
    plain.ok();
    for needle in [
        "warning: line 1: question \"Bare?\" has no context",
        "warning: line 1: options 1, 3 have no detail",
        "warning: line 5: \"(default)\" is not a marker",
    ] {
        assert!(plain.stderr.contains(needle), "{needle}:\n{}", plain.stderr);
    }
    let json = s.add("{\"question\":\"Bare JSONL?\",\"suggestions\":[{\"text\":\"a\"}]}\n");
    json.ok();
    let warnings = json.json()["data"]["warnings"].clone();
    let lines: Vec<&str> = warnings
        .as_array()
        .expect("warnings")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        lines.iter().any(
            |line| line.starts_with("warning: line 1: question \"Bare JSONL?\" has no context")
        ),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("warning: line 1: option 1 has no detail")),
        "{lines:?}"
    );
}

/// The stored context of the question `out` added.
fn context(out: &common::Out) -> String {
    out.json()["data"]["rows"][0]["context"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

#[test]
fn local_images_upload_reuse_and_dedupe() {
    let s = Setup::new();
    std::fs::write(s.work.join("s.png"), png(1)).expect("s.png");
    let out = s.add("# Layout?\n\nNow: ![s](./s.png)\n");
    out.ok();
    assert_eq!(context(&out), "Now: ![s](assets/s.png)");
    let images = out.json()["data"]["images"].clone();
    assert_eq!(images[0]["source"], "./s.png");
    assert_eq!(images[0]["filename"], "s.png");
    assert_eq!(images[0]["reused"], false);
    assert_eq!(s.asset_files(), ["s.png"]);
    assert_eq!(
        std::fs::read(s.ticket_dir().join("assets/s.png")).expect("bytes"),
        png(1)
    );
    // The SPA's asset list names it (what the renderer resolves against).
    let list = s
        .world
        .cli(&s.work)
        .run(["task", &s.id, "asset", "list", "--json"]);
    list.ok();
    assert!(
        list.stdout.contains("\"filename\":\"s.png\""),
        "{}",
        list.stdout
    );

    // A retry reuses the attached asset: no new file.
    let again = s.add("# Layout again?\n\nNow: ![s](./s.png)\n");
    again.ok();
    assert_eq!(context(&again), "Now: ![s](assets/s.png)");
    assert_eq!(again.json()["data"]["images"][0]["reused"], true);
    assert_eq!(s.asset_files(), ["s.png"]);

    // Same name, different bytes: `s-2.png`. A second reference to the same
    // path in one call uploads once.
    let other = s.world.dir("other");
    std::fs::write(other.join("s.png"), png(2)).expect("other s.png");
    let path = other.join("s.png");
    let path = path.to_string_lossy();
    let third = s.add(&format!(
        "# Which?\n\n![x]({path})\n\n## A\n![x again]({path} \"T\")\n"
    ));
    third.ok();
    assert_eq!(context(&third), "![x](assets/s-2.png)");
    assert_eq!(
        third.json()["data"]["rows"][0]["suggestions"][0]["detail"],
        "![x again](assets/s-2.png \"T\")"
    );
    assert_eq!(
        third.json()["data"]["images"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(s.asset_files(), ["s-2.png", "s.png"]);
    // The markdown output names it.
    std::fs::write(s.work.join("t.png"), png(3)).expect("t.png");
    let plain = s
        .world
        .cli(&s.work)
        .stdin("# T?\n\n![t](t.png)\n")
        .run(["task", &s.id, "question", "add"]);
    plain.ok();
    assert!(
        plain.stdout.contains("image t.png → assets/t.png (a-"),
        "{}",
        plain.stdout
    );
}

#[test]
fn a_failed_insert_after_the_files_landed_leaves_no_asset_file() {
    let s = Setup::new();
    std::fs::write(s.work.join("s.png"), png(1)).expect("s.png");
    poison_question_inserts(&s.project);
    let out = s.add("# Layout?\n\n![s](./s.png)\n");
    assert_eq!(out.code, 1, "{}", out.stdout);
    assert!(out.stdout.contains("poisoned"), "{}", out.stdout);
    assert!(
        !s.ticket_dir().join("assets").exists(),
        "{:?}",
        s.asset_files()
    );
    let list = s
        .world
        .cli(&s.work)
        .run(["task", &s.id, "asset", "list", "--json"]);
    list.ok();
    assert!(!list.stdout.contains("s.png"), "{}", list.stdout);
}

/// A trigger that aborts every question insert: the transaction fails after
/// `question add` wrote its image files.
fn poison_question_inserts(project: &Path) {
    let conn = rusqlite::Connection::open(project.join(".ticket/ticket.db")).expect("open db");
    conn.execute_batch(
        "CREATE TRIGGER poison BEFORE INSERT ON questions BEGIN SELECT RAISE(ABORT, 'poisoned'); END;",
    )
    .expect("trigger");
}

/// TCK-sydn: `question edit` reads the add's formats through the real
/// binary — markdown with exactly one `#` — and uploads its local images
/// like the add (cwd-relative); a refused edit deletes the files it wrote.
#[test]
fn question_edit_takes_markdown_and_uploads_its_images() {
    let s = Setup::new();
    let added = s.add("# Layout?\n\nwhy\n\n## A\nfirst\n## B\nsecond\n");
    added.ok();
    let qid = added.json()["data"]["rows"][0]["id"]
        .as_str()
        .expect("qid")
        .to_string();
    std::fs::write(s.work.join("s.png"), png(1)).expect("s.png");
    let edit = |text: &str| {
        s.world
            .cli(&s.work)
            .stdin(text)
            .run(["task", &s.id, "question", "edit", &qid])
    };
    let out =
        edit("# Layout, given the sketch?\n\nNow: ![s](./s.png)\n\n## A\nfirst\n## B\nsecond\n");
    out.ok();
    assert!(
        out.stdout
            .starts_with(&format!("## {qid} · open · edited ")),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains("Now: ![s](assets/s.png)"),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains("image ./s.png → assets/s.png (a-"),
        "{}",
        out.stdout
    );
    assert_eq!(s.asset_files(), ["s.png"]);
    // The same body again (the image reused): unchanged, exit 1.
    let again =
        edit("# Layout, given the sketch?\n\nNow: ![s](./s.png)\n\n## A\nfirst\n## B\nsecond\n");
    assert_eq!(again.code, 1, "{}", again.stdout);
    assert!(again.stderr.contains("unchanged"), "{}", again.stderr);

    // A resolved question refuses — after the new file was written, which
    // the failed transaction then deletes.
    for args in [
        vec![
            "task",
            &s.id,
            "question",
            "approve",
            &qid,
            "--suggestion",
            "1",
        ],
        vec!["task", &s.id, "question", "resolve", &qid],
    ] {
        s.world.cli(&s.work).run(args).ok();
    }
    std::fs::write(s.work.join("u.png"), png(2)).expect("u.png");
    let refused = edit("# Layout?\n\n![u](./u.png)\n");
    assert_eq!(refused.code, 1, "{}", refused.stdout);
    assert!(
        refused.stderr.contains("is resolved — reopen it first"),
        "{}",
        refused.stderr
    );
    assert_eq!(s.asset_files(), ["s.png"]);
}

/// TCK-1fxx: `question template` prints the ready-to-paste heredoc for the
/// canonical id (raw, byte-exact), exits 1 `not-found` on an unknown
/// ticket, writes nothing, and its body pipes into `question add` cleanly.
#[test]
fn question_template_prints_the_heredoc_and_round_trips_into_add() {
    let s = Setup::new();
    let out = s
        .world
        .cli(&s.work)
        .run(["task", &s.id, "question", "template"]);
    out.ok();
    assert_eq!(out.stdout, ticket::render::question_template(&s.id));
    assert!(
        out.stdout
            .starts_with(&format!("ticket task {} question add <<'EOF'\n---\n", s.id)),
        "{}",
        out.stdout
    );
    assert!(out.stdout.ends_with("\n…\nEOF\n"), "{}", out.stdout);
    assert!(out.stderr.is_empty(), "{}", out.stderr);

    // A lowercase id resolves to the canonical one.
    let lower = s
        .world
        .cli(&s.work)
        .run(["task", &s.id.to_lowercase(), "question", "template"]);
    lower.ok();
    assert_eq!(lower.stdout, out.stdout);

    let json = s
        .world
        .cli(&s.work)
        .run(["task", &s.id, "question", "template", "--json"]);
    json.ok();
    let data = &json.json()["data"];
    assert_eq!(data["ticket"], s.id.as_str());
    let body = data["template"].as_str().expect("template");
    assert_eq!(body, ticket::render::QUESTION_TEMPLATE_BODY);
    assert_eq!(
        out.stdout,
        format!("ticket task {} question add <<'EOF'\n{body}EOF\n", s.id)
    );

    let missing = s
        .world
        .cli(&s.work)
        .run(["task", "KITE-zzzz", "question", "template", "--json"]);
    assert_eq!(missing.code, 1, "{}", missing.stdout);
    assert_eq!(missing.json()["error"]["code"], "not-found");

    // The body is a valid, warning-free question.
    let added = s.add(body);
    added.ok();
    assert!(added.stderr.is_empty(), "{}", added.stderr);
    let data = &added.json()["data"];
    assert_eq!(data["added"], 1);
    assert!(data.get("warnings").is_none(), "{data}");
    let row = &data["rows"][0];
    assert_eq!(row["blocking"], true, "{row}");
    assert_eq!(row["default"], 1, "{row}");
}

/// TCK-1fxx: an input-quality warning earns exactly one `hint:` naming
/// `question template` — stderr in both modes, never in the JSON, exit 0;
/// a clean add prints no hint.
#[test]
fn question_add_warnings_point_at_the_template_once() {
    let s = Setup::new();
    let hint = format!(
        "hint: `ticket task {} question template` prints the question format",
        s.id
    );
    let bare = "# Use A or B?\n## A\n## B\n";
    let md = s
        .world
        .cli(&s.work)
        .stdin(bare)
        .run(["task", &s.id, "question", "add"]);
    md.ok();
    assert_eq!(md.stderr.matches("warning: ").count(), 2, "{}", md.stderr);
    assert_eq!(md.stderr.matches("hint: ").count(), 1, "{}", md.stderr);
    assert!(md.stderr.contains(&hint), "{}", md.stderr);
    assert!(!md.stdout.contains("hint"), "{}", md.stdout);

    let json = s.add(bare);
    json.ok();
    let warnings = json.json()["data"]["warnings"]
        .as_array()
        .expect("data.warnings")
        .len();
    assert_eq!(warnings, 2);
    assert!(!json.stdout.contains("hint"), "{}", json.stdout);
    assert_eq!(json.stderr.trim_end(), hint, "{}", json.stderr);

    // Several warned questions in one call still hint once.
    let two = s.add("# One?\n# Two?\n");
    two.ok();
    assert_eq!(two.stderr.matches("hint: ").count(), 1, "{}", two.stderr);

    let clean = s.add("# Ship?\n\nwhy\n\n## Yes\nship it\n## No\nwait\n");
    clean.ok();
    assert!(clean.stderr.is_empty(), "{}", clean.stderr);
}

/// TCK-1fxx: the SKILL.md "good" worked example (the 4-backtick fence of
/// `## Asking the human`) is accepted by `question add` with no warnings.
#[test]
fn skill_md_good_example_adds_without_warnings() {
    let skill = ticket::skill::SKILL_MD;
    let (_, section) = skill
        .split_once("## Asking the human")
        .expect("the Asking the human section");
    let (_, fenced) = section.split_once("````sh\n").expect("the good example");
    let (example, _) = fenced.split_once("\n````").expect("closing fence");
    let (command, rest) = example.split_once('\n').expect("command line");
    assert_eq!(command, "ticket task PRJ-k3v9 question add <<'EOF'");
    let body = rest.strip_suffix("EOF").expect("heredoc terminator");
    assert!(body.contains("```mermaid"), "{body}");

    let s = Setup::new();
    let out = s.add(body);
    out.ok();
    assert!(out.stderr.is_empty(), "{}", out.stderr);
    let data = &out.json()["data"];
    assert!(data.get("warnings").is_none(), "{data}");
    assert_eq!(data["added"], 1);
}
