//! TCK-yj16: the query language — what is a query and where a wrong one is
//! wrong, what each key keeps, and that it agrees with the commands it
//! overlaps.

use crate::common;
use common::{new_ticket, new_ticket_as, Sandbox};

use std::collections::BTreeSet;
use std::io::Cursor;

use serde_json::{json, Value};

use ticket::clock::advance_for_tests;
use ticket::error::{ErrorKind, TicketError};
use ticket::model::TicketStatus;
use ticket::project::resolution::ResolvedProject;
use ticket::query::parse::{parse, MAX_BYTES};
use ticket::query::{matching, query_with};
use ticket::search::{search_with_limited, SearchScope};
use ticket::store::{ClaimMode, ClaimRequest, ContentTarget, LinkKind, TicketPatch};
use ticket::task::order::ready_with;
use ticket::task::{delete_with, list_with, move_with, show_with, ListQuery};

// --- the language -------------------------------------------------------------------

/// The find field's own reading (`spa/src/lib/query.ts`, its vitest): what it
/// sends is a query exactly when the fixture says so.
#[test]
fn what_the_find_field_sends_matches_the_shared_fixture() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../spa/tests/fixtures/query-terms.json"
    ))
    .expect("fixture parses");
    let sent: Vec<(&str, bool)> = fixture["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .filter_map(|case| Some((case["query"].as_str()?, case["ok"].as_bool()?)))
        .collect();
    assert!(sent.len() >= 20);
    for (query, ok) in sent {
        assert_eq!(parse(query).is_ok(), ok, "{query:?}: {:?}", parse(query));
    }
}

#[test]
fn a_query_prints_as_it_is_read() {
    for (text, printed) in [
        ("", ""),
        ("  ", ""),
        ("word", "word"),
        ("two  words", "two words"),
        ("\"two words\"", "\"two words\""),
        ("\"one\"", "one"),
        ("-word", "-word"),
        ("-\"two words\"", "-\"two words\""),
        ("\"-word\"", "\"-word\""),
        ("--word", "-\"-word\""),
        (r#""say \"hi\" \\ \n""#, r#""say \"hi\" \\ \\n""#),
        ("it\"s", "it\"s"),
        ("\"http://example.com\"", "\"http://example.com\""),
        ("a,b", "\"a,b\""),
        ("crème brûlée", "crème brûlée"),
        ("a\u{a0}b\u{3000}c\td\ne", "a b c d e"),
        ("status:todo", "status:todo"),
        ("Status:TODO,Open", "status:todo,open"),
        ("-status:done,canceled", "-status:done,canceled"),
        ("theme:web-ui,none", "theme:web-ui,none"),
        ("theme:\"none\"", "theme:\"none\""),
        ("release:3,NONE", "release:3,none"),
        ("release:007", "release:7"),
        ("assignee:\"Boyd E\",none", "assignee:\"Boyd E\",none"),
        ("assignee:agent:claude", "assignee:agent:claude"),
        ("assignee:\"a,b\"", "assignee:\"a,b\""),
        ("is:ready,Blocked", "is:ready,blocked"),
        ("has:spec,blockers", "has:spec,blockers"),
        ("created:7d", "created:7d"),
        ("modified:>2W", "modified:>2w"),
        ("closed:12h,2026-11-01", "closed:12h,2026-11-01"),
        (
            "moved:2026-11-01..2026-11-15",
            "moved:2026-11-01..2026-11-15",
        ),
        ("moved:2026-11-01..", "moved:2026-11-01.."),
        ("moved:..2026-11-15", "moved:..2026-11-15"),
        ("moved:2026-11-01..2026-11-01", "moved:2026-11-01"),
        ("under:k59a child-of:KITE-2", "under:k59a child-of:KITE-2"),
        ("blocks:a blocked-by:b", "blocks:a blocked-by:b"),
        ("related:a,b ID:c", "related:a,b id:c"),
    ] {
        let query = parse(text).unwrap_or_else(|err| panic!("{text:?}: {err:?}"));
        assert_eq!(query.to_string(), printed, "{text:?}");
        assert_eq!(parse(printed).as_ref(), Ok(&query), "{text:?}");
    }
}

#[test]
fn a_wrong_query_names_its_place() {
    let has = "has no letter or digit";
    for (text, position, reason) in [
        ("foo:x", 0, "\"foo\" is not a key"),
        ("a -foo:x", 3, "\"foo\" is not a key"),
        ("http://x", 0, "\"http\" is not a key"),
        (":x", 0, "\"\" is not a key"),
        ("é status:fo", 10, "\"fo\" is not a status"),
        ("中文 is:", 10, "is: needs a value"),
        ("status:", 7, "status: needs a value"),
        ("status: todo", 7, "status: needs a value"),
        ("status:todo,", 12, "status: needs a value"),
        ("status:,todo", 7, "status: needs a value"),
        ("status:\"\"", 7, "status: needs a value"),
        ("under:", 6, "under: needs a value"),
        ("status:todo,x", 12, "\"x\" is not a status"),
        ("is:done", 3, "\"done\" is not a value of is:"),
        ("has:blocker", 4, "\"blocker\" is not a value of has:"),
        ("release:1.2", 8, "\"1.2\" is not a release"),
        ("release:99999999999", 8, "is not a release"),
        ("created:7", 8, "\"7\" is not a time"),
        ("created:7m", 8, "\"7m\" is not a time"),
        ("created:d", 8, "\"d\" is not a time"),
        ("created:1000000d", 8, "is not a time"),
        ("created:7é", 8, "is not a time"),
        ("created:é", 8, "is not a time"),
        ("created:<7d", 8, "is not a time"),
        ("created:..", 8, "is not a time"),
        ("created:2026-02-30", 8, "is not a time"),
        ("created:2026-2-3", 8, "is not a time"),
        ("created:2026-11-02..2026-11-01", 8, "is not a time"),
        ("-", 1, "a term must follow the -"),
        ("a - b", 3, "a term must follow the -"),
        ("\"a", 0, "the quotes do not close"),
        ("a \"b\\\"", 2, "the quotes do not close"),
        ("theme:\"a", 6, "the quotes do not close"),
        ("\"a\"b", 3, "a space must follow the closing quotes"),
        ("theme:\"a\"b", 9, "a space must follow the closing quotes"),
        ("\"\"", 0, has),
        ("&& foo", 0, has),
        ("a ->", 3, has),
        ("a\u{0}b", 1, "no control characters"),
    ] {
        let err = parse(text).expect_err(text);
        assert_eq!(err.position, position, "{text:?}: {err:?}");
        assert!(err.reason.contains(reason), "{text:?}: {err:?}");
    }
    // What a value could be, and every key.
    let keys = parse("foo:x").unwrap_err().expected;
    assert_eq!(keys.len(), 16);
    assert!(keys.contains(&"child-of:".to_string()), "{keys:?}");
    assert_eq!(
        parse("status:x").unwrap_err().expected.join(" "),
        "idea backlog todo doing done canceled open closed"
    );
}

#[test]
fn a_query_has_at_most_a_kibibyte_and_32_words() {
    assert!(parse(&"a".repeat(MAX_BYTES)).is_ok());
    assert_eq!(
        parse(&"a".repeat(MAX_BYTES + 1)).unwrap_err().position,
        MAX_BYTES
    );
    // Not inside a character.
    let wide = format!("a{}", "é".repeat(MAX_BYTES / 2));
    assert_eq!(parse(&wide).unwrap_err().position, MAX_BYTES - 1);
    assert!(parse(&"a ".repeat(32)).is_ok());
    assert_eq!(parse(&"a ".repeat(33)).unwrap_err().position, 64);
}

// --- what it keeps --------------------------------------------------------------------

struct Project {
    _sandbox: Sandbox,
    resolved: ResolvedProject,
}

impl Project {
    fn new() -> Project {
        let sandbox = Sandbox::new();
        let resolved = sandbox.resolved();
        Project {
            _sandbox: sandbox,
            resolved,
        }
    }

    fn todo(&mut self, title: &str) -> String {
        new_ticket(&mut self.resolved, title)
    }

    fn patch(&self, id: &str, patch: TicketPatch) {
        self.resolved
            .store
            .update_ticket(id, &patch)
            .expect("patch");
    }

    fn link(&self, id: &str, kind: LinkKind, other: &str) {
        self.resolved.store.link_add(id, kind, other).expect("link");
    }

    fn delete(&mut self, id: &str) {
        let mut no = || Ok(String::new());
        delete_with(&mut self.resolved, id, false, false, false, &mut no).expect("delete");
    }

    fn text(&mut self, id: &str, target: ContentTarget, text: &str) {
        let op = ticket::task::ContentOp::Set;
        ticket::task::content_with(&mut self.resolved, id, target, op, text.as_bytes(), false)
            .expect("write");
    }

    fn ask(&mut self, id: &str, blocking: bool) {
        let question = json!({
            "question": "Which one?",
            "blocking": blocking,
            "suggestions": [{ "text": "This" }, { "text": "That" }],
        });
        ticket::questions::add_with(
            &mut self.resolved,
            id,
            &question.to_string(),
            ticket::questions::LocalFiles::Disabled,
        )
        .expect("ask");
    }

    fn ask_wrong(&self, query: &str) -> TicketError {
        matching(&self.resolved, query).expect_err(query)
    }

    fn run(&self, query: &str) -> BTreeSet<String> {
        let ids = matching(&self.resolved, query).unwrap_or_else(|err| panic!("{query}: {err}"));
        let set: BTreeSet<String> = ids.iter().cloned().collect();
        assert_eq!(set.len(), ids.len(), "{query}: {ids:?}");
        set
    }

    /// `query` keeps exactly `ids`, and its negation the other live ones.
    #[track_caller]
    fn keeps<'i>(&self, query: &str, ids: impl IntoIterator<Item = &'i String>) {
        let ids: BTreeSet<String> = ids.into_iter().cloned().collect();
        let all = self.run("");
        assert_eq!(self.run(query), ids, "{query}");
        assert_eq!(self.run(&format!("-{query}")), &all - &ids, "-{query}");
    }
}

#[test]
fn fields() {
    let mut p = Project::new();
    let idea = new_ticket_as(&mut p.resolved, "An idea", TicketStatus::Idea);
    let todo = p.todo("To do");
    let done = p.todo("Done");
    let gone = p.todo("Gone");
    move_with(&mut p.resolved, &done, TicketStatus::Done).unwrap();
    p.delete(&gone);
    p.patch(
        &todo,
        TicketPatch {
            theme: Some(Some("web-ui".into())),
            release: Some(Some(3)),
            assignee: Some(Some("Boyd E".into())),
            ..TicketPatch::default()
        },
    );
    p.keeps("status:todo", [&todo]);
    p.keeps("status:Idea,done", [&idea, &done]);
    p.keeps("status:open", [&idea, &todo]);
    p.keeps("status:closed", [&done]);
    p.keeps("is:open", [&idea, &todo]);
    p.keeps("is:closed", [&done]);
    p.keeps("is:open,closed", [&idea, &todo, &done]);
    p.keeps("is:assigned", [&todo]);
    p.keeps("theme:web-ui", [&todo]);
    p.keeps("theme:none", [&idea, &done]);
    p.keeps("theme:none,web-ui", [&idea, &todo, &done]);
    p.keeps("release:3", [&todo]);
    p.keeps("release:none,3", [&idea, &todo, &done]);
    p.keeps("release:4", []);
    p.keeps("assignee:\"Boyd E\"", [&todo]);
    p.keeps("assignee:none", [&idea, &done]);
    p.keeps("assignee:\"none\"", []);
    p.keeps("assignee:boyd", []);
    // Every term must hold.
    assert_eq!(p.run("is:open theme:none"), BTreeSet::from([idea]));
    assert!(p.run("is:open is:closed").is_empty());

    let err = p.ask_wrong("status:todo theme:none,web");
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert_eq!(err.details["position"], 23);
    let expected = err.details["expected"].as_array().unwrap();
    assert!(expected.contains(&json!("web-ui")) && expected.contains(&json!("none")));
    assert_eq!(
        err.message.lines().skip(1).collect::<Vec<_>>(),
        ["  status:todo theme:none,web", "                         ^"]
    );
}

#[test]
fn what_it_has() {
    let mut p = Project::new();
    p.todo("Bare");
    let spec = p.todo("Spec");
    let frame = p.todo("Frame");
    let report = p.todo("Report");
    let asked = p.todo("Asked");
    let noted = p.todo("Noted");
    let file = p.todo("File");
    p.text(&spec, ContentTarget::Spec, "Do it.\n");
    p.text(&frame, ContentTarget::Spec, "## Goal\n\n<!-- why -->\n");
    p.text(&report, ContentTarget::Report, "Did it.\n");
    p.ask(&asked, false);
    p.text(&noted, ContentTarget::Desc, "One line.\n");
    ticket::comments::add_with(
        &mut p.resolved,
        &noted,
        "desc",
        "L1-C1",
        "L1-C3",
        None,
        "Why?",
    )
    .unwrap();
    ticket::assets::add_with(&mut p.resolved, &file, Cursor::new(b"one"), "a.txt", None).unwrap();
    p.keeps("has:spec", [&spec]);
    p.keeps("has:report", [&report]);
    p.keeps("has:questions", [&asked]);
    p.keeps("has:comments", [&noted]);
    p.keeps("has:assets", [&file]);
    p.keeps("has:spec,report", [&spec, &report]);
    p.keeps("has:parent", []);

    // Closed ones do not count.
    let cid = p.resolved.store.ticket_comments_for_show(&noted).unwrap();
    for comment in cid {
        ticket::comments::set_status_with(&mut p.resolved, &noted, &comment.id, false).unwrap();
    }
    p.keeps("has:comments", []);
}

#[test]
fn links_ahead_of_deletions_and_cycles() {
    let mut p = Project::new();
    let ids: Vec<String> = ["a", "b", "c", "d", "e", "f"].map(|t| p.todo(t)).to_vec();
    let [a, b, c, d, e, f] = &ids[..] else {
        unreachable!()
    };
    // a blocks b blocks c blocks a (a cycle); c blocks d; e and f are apart.
    p.link(a, LinkKind::Blocks, b);
    p.link(b, LinkKind::Blocks, c);
    p.link(c, LinkKind::Blocks, a);
    p.link(c, LinkKind::Blocks, d);
    p.link(e, LinkKind::Related, f);
    p.keeps(&format!("blocks:{d}"), [a, b, c]);
    p.keeps(&format!("blocked-by:{d}"), []);
    p.keeps(&format!("blocked-by:{a}"), [a, b, c, d]);
    p.keeps(&format!("blocks:{a}"), [a, b, c]);
    p.keeps(&format!("blocks:{a},{e}"), [a, b, c]);
    p.keeps(&format!("related:{f}"), [e]);
    p.keeps(&format!("related:{e},{f}"), [e, f]);
    p.keeps(&format!("id:{e},{f}"), [e, f]);
    p.keeps("has:blockers", [a, b, c, d]);
    p.keeps("is:blocked", [a, b, c, d]);
    p.keeps("is:ready", [e, f]);
    // A closed one still stands in the chain, and blocks nothing now.
    move_with(&mut p.resolved, c, TicketStatus::Done).unwrap();
    p.keeps(&format!("blocks:{d}"), [a, b, c]);
    p.keeps("has:blockers", [b, c]);
    p.keeps("is:blocked", [b]);
    // A deleted one ends it.
    p.delete(b);
    p.keeps(&format!("blocks:{d}"), [c]);
    p.keeps(&format!("blocked-by:{a}"), []);

    let err = p.ask_wrong(&format!("id:{b}"));
    assert!(err.message.contains("is deleted"), "{err}");
    let err = p.ask_wrong("is:open id:ZZZZ-9999");
    assert_eq!(err.details["position"], 11);
    assert!(err.message.contains("there is no ticket"), "{err}");
}

#[test]
fn families() {
    let mut p = Project::new();
    let ids: Vec<String> = ["a", "b", "c", "d", "e"].map(|t| p.todo(t)).to_vec();
    let [a, b, c, d, e] = &ids[..] else {
        unreachable!()
    };
    for (child, parent) in [(b, a), (c, b), (d, c)] {
        p.link(child, LinkKind::Parent, parent);
    }
    p.keeps(&format!("under:{a}"), [b, c, d]);
    p.keeps(&format!("child-of:{a}"), [b]);
    p.keeps(&format!("child-of:{a},{c}"), [b, d]);
    p.keeps("has:children", [a, b, c]);
    p.keeps("has:parent", [b, c, d]);
    // A deleted ancestor does not cut the line above it, and is no child
    // and no parent.
    p.delete(b);
    p.keeps(&format!("under:{a}"), [c, d]);
    p.keeps(&format!("child-of:{a}"), []);
    p.keeps("has:children", [c]);
    p.keeps("has:parent", [d]);
    p.keeps(&format!("under:{e}"), []);
}

#[test]
fn times() {
    let mut p = Project::new();
    let old = p.todo("Old");
    advance_for_tests(10 * 86_400);
    let new = p.todo("New");
    move_with(&mut p.resolved, &old, TicketStatus::Done).unwrap();
    advance_for_tests(86_400);
    p.keeps("created:7d", [&new]);
    p.keeps("created:>7d", [&old]);
    p.keeps("modified:7d", [&old, &new]);
    p.keeps("closed:7d", [&old]);
    // Never closed is not longer ago.
    p.keeps("closed:>0h", [&old]);
    p.keeps("moved:2d", [&old, &new]);
    let day = p
        .resolved
        .store
        .get_ticket(&old)
        .unwrap()
        .unwrap()
        .created_at[..10]
        .to_string();
    p.keeps(&format!("created:{day}"), [&old]);
    p.keeps(&format!("created:..{day}"), [&old]);
    p.keeps(&format!("created:{day}.."), [&old, &new]);
}

#[test]
fn the_start_of_an_id_names_it() {
    let mut p = Project::new();
    let parent = p.todo("The parent");
    let child = p.todo("The child");
    p.link(&child, LinkKind::Parent, &parent);
    let suffix = parent.split_once('-').unwrap().1;
    for part in [suffix.to_string(), suffix.to_uppercase()] {
        let out = query_with(&p.resolved, &format!("under:{part}"), false, None).unwrap();
        assert_eq!(out.data["rows"][0]["id"], json!(child));
        assert_eq!(out.notes, [format!("{part} is {parent} · The parent")]);
    }
}

// --- the answer -----------------------------------------------------------------------

fn lines(out: &str) -> Vec<&str> {
    out.lines().collect()
}

#[test]
fn nothing_names_the_term_that_left_nothing() {
    let mut p = Project::new();
    let run = |p: &Project, query: &str| query_with(&p.resolved, query, false, None).unwrap();
    assert_eq!(run(&p, "").markdown, "no tickets");
    assert_eq!(
        run(&p, "is:open").markdown,
        "nothing left after is:open (0 before)"
    );
    p.todo("Alpha");
    p.todo("Beta");
    let out = run(&p, "is:open  -\"al pha\" is:closed has:spec");
    assert_eq!(out.markdown, "nothing left after is:closed (2 before)");
    assert_eq!(
        out.data,
        json!({
            "query": "is:open  -\"al pha\" is:closed has:spec",
            "rows": [], "total": 0, "shown": 0,
            "nothing_left": { "term": "is:closed", "before": 2 },
        })
    );
}

#[test]
fn rows_are_list_rows_in_board_order_under_a_limit() {
    let mut p = Project::new();
    let first = p.todo("First");
    let second = p.todo("Second");
    let doing = p.todo("Doing");
    move_with(&mut p.resolved, &doing, TicketStatus::Doing).unwrap();
    let out = query_with(&p.resolved, "is:open", false, Some(2)).unwrap();
    assert_eq!(out.data["total"], 3);
    assert_eq!(out.data["shown"], 2);
    let listed = list_with(
        &p.resolved,
        &ListQuery {
            board_order: true,
            limit: Some(2),
            ..ListQuery::default()
        },
    )
    .unwrap();
    assert_eq!(out.data["rows"], listed.data["rows"]);
    assert_eq!(
        lines(&out.markdown)[..4],
        lines(&listed.markdown)[..4],
        "the same table"
    );
    assert!(out
        .markdown
        .ends_with("…(2 of 3 — use --limit or another term to narrow)"));
    let all = query_with(&p.resolved, "", false, Some(0)).unwrap();
    assert_eq!(all.data["shown"], 3);
    assert_eq!(matching(&p.resolved, "").unwrap(), [doing, first, second]);
}

#[test]
fn a_tree_by_parent() {
    let mut p = Project::new();
    let epic = p.todo("Epic");
    let story = p.todo("Story");
    let task = p.todo("Task");
    let other = p.todo("Other");
    p.link(&story, LinkKind::Parent, &epic);
    p.link(&task, LinkKind::Parent, &story);
    let tree = |query: &str, limit| query_with(&p.resolved, query, true, limit).unwrap();
    let out = tree(&format!("under:{epic}"), None);
    assert_eq!(
        lines(&out.markdown),
        [
            format!("- {epic} · Epic [todo]"),
            format!("  - {story} · Story [todo]"),
            format!("    - {task} · Task [todo]"),
        ]
    );
    assert_eq!(out.data["total"], 2);
    assert_eq!(out.data["shown"], 2);
    let shape = |out: &Value| -> Vec<Value> {
        let rows = out["rows"].as_array().unwrap().iter();
        rows.map(|row| json!([row["id"], row["depth"], row["parent"], row["match"]]))
            .collect()
    };
    assert_eq!(
        shape(&out.data),
        [
            json!([epic, 0, null, false]),
            json!([story, 1, epic, null]),
            json!([task, 2, story, null]),
        ]
    );
    // A match without its parent hangs under the ancestor that is shown.
    let out = tree(&format!("id:{task},{epic},{other}"), None);
    assert_eq!(
        shape(&out.data),
        [
            json!([epic, 0, null, null]),
            json!([task, 1, epic, null]),
            json!([other, 0, null, null]),
        ]
    );
    let out = tree("is:open", Some(2));
    assert_eq!(
        lines(&out.markdown)[2],
        "…(2 of 4 — use --limit or another term to narrow)"
    );
    // Nothing below it: no lone root.
    let out = tree(&format!("under:{other}"), None);
    assert!(out.markdown.starts_with("nothing left after under:"));
}

// --- parity -------------------------------------------------------------------------------

/// A project of every status, with links, holders, questions, deletions.
fn generated() -> Project {
    const WORDS: [&str; 8] = [
        "kite",
        "wind",
        "tail",
        "spar",
        "café",
        "line-reel",
        "launch",
        "x_y",
    ];
    let mut p = Project::new();
    let mut seed = 7_u64;
    let mut below = move |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % n
    };
    let mut ids: Vec<String> = Vec::new();
    for n in 0..60 {
        let status = TicketStatus::ALL[below(6)];
        let title = format!("{} {} {n}", WORDS[below(8)], WORDS[below(8)]);
        ids.push(new_ticket_as(&mut p.resolved, &title, status));
    }
    for n in 0..60 {
        let other = below(60);
        if other != n {
            p.link(&ids[n], LinkKind::Blocks, &ids[other]);
        }
        let other = below(60);
        if other != n {
            let _ = p
                .resolved
                .store
                .link_add(&ids[n], LinkKind::Related, &ids[other]);
        }
        if n > 0 && below(2) == 0 {
            p.link(&ids[n], LinkKind::Parent, &ids[below(n)]);
        }
        if below(5) == 0 {
            p.patch(
                &ids[n],
                TicketPatch {
                    assignee: Some(Some("Ada".into())),
                    ..TicketPatch::default()
                },
            );
        }
        if below(6) == 0 {
            let blocking = below(2) == 0;
            p.ask(&ids[n], blocking);
        }
        if below(4) == 0 {
            let text = format!("Words: {}.\n", WORDS[below(8)]);
            p.text(&ids[n], ContentTarget::Spec, &text);
        }
    }
    for id in &ids {
        if below(8) == 0 {
            p.delete(id);
        }
    }
    p
}

fn ids_in(rows: &Value) -> Vec<String> {
    let rows = rows.as_array().expect("rows").iter();
    rows.map(|row| row["id"].as_str().expect("id").to_string())
        .collect()
}

#[test]
fn it_agrees_with_the_commands_it_overlaps() {
    let mut p = generated();
    let run = |p: &Project, query: &str| matching(&p.resolved, query).unwrap();
    // A claim whose time is up is ready again.
    let ready = run(&p, "is:ready status:todo");
    let claim = ClaimRequest {
        ttl: Some(60),
        ..ClaimRequest::new("agent:claude for Ada", ClaimMode::Ready)
    };
    p.resolved.store.claim(&ready[0], &claim).unwrap();
    assert!(!run(&p, "is:ready").contains(&ready[0]));
    advance_for_tests(120);
    assert!(run(&p, "is:ready").contains(&ready[0]));

    let open = TicketStatus::ALL.into_iter().filter(|s| !s.is_closed());
    for status in open {
        let out = ready_with(&p.resolved, status, false).unwrap();
        let name = status.as_str();
        assert_eq!(
            run(&p, &format!("is:ready status:{name}")),
            ids_in(&out.data["ready"]),
            "{name}"
        );
    }
    for (query, closed) in [("status:open", false), ("status:closed", true)] {
        let listed = list_with(
            &p.resolved,
            &ListQuery {
                board_order: true,
                limit: Some(0),
                closed,
                ..ListQuery::default()
            },
        );
        assert_eq!(
            run(&p, query),
            ids_in(&listed.unwrap().data["rows"]),
            "{query}"
        );
    }
    let set = |ids: Vec<String>| ids.into_iter().collect::<BTreeSet<_>>();
    for word in [
        "kite",
        "CAFE",
        "line-reel",
        "x_y",
        "words",
        "nowhere",
        "line",
    ] {
        let found = search_with_limited(&p.resolved, word, SearchScope::All, 1000).unwrap();
        assert_eq!(p.run(word), set(ids_in(&found.data)), "{word}");
    }
    let mut related = 0;
    let mut children = 0;
    for id in run(&p, "") {
        let shown = show_with(&mut p.resolved, &id).unwrap().data;
        let strings = |list: &Value| -> BTreeSet<String> {
            let items = list.as_array().unwrap().iter();
            items
                .map(|item| item.as_str().unwrap().to_string())
                .collect()
        };
        let live = p.run("");
        let shown_related = &strings(&shown["links"]["related"]) & &live;
        related += shown_related.len();
        assert_eq!(p.run(&format!("related:{id}")), shown_related, "{id}");
        let shown_children = &set(ids_in(&shown["children"])) & &live;
        children += shown_children.len();
        assert_eq!(p.run(&format!("child-of:{id}")), shown_children, "{id}");
    }
    assert!(related > 10 && children > 5, "{related} {children}");
}
