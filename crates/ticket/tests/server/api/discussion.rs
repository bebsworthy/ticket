//! The discussion routes: comment and question lifecycles, the
//! project-wide questions inbox, and TCK-0131's legacy discussion ids.

use crate::common;
use common::api::api_server;
use common::learn::{create, error_code, ok, r, status};
use serde_json::json;

#[test]
fn comments_and_questions_lifecycles() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Lifecycle");
    ok(
        port,
        "PUT",
        &r("/api/projects/TCK/tasks/TCK-0001/spec"),
        Some(r#"{"content":"One two three four.\n"}"#),
    );

    // comment add / list / patch(text) / patch(status) / delete
    let comment = ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/comments"),
        Some(r#"{"target":"spec","from":"L1-C1","to":"L1-C4","text":"first word"}"#),
    );
    assert_eq!(comment["id"], json!(r("c-000001")));
    assert_eq!(comment["from"], json!("L1-C1"));
    let listed = ok(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0001/comments?status=open"),
        None,
    );
    assert_eq!(listed["total"], json!(1));
    ok(
        port,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0001/comments/c-000001"),
        Some(r#"{"text":"edited text"}"#),
    );
    let closed = ok(
        port,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0001/comments/c-000001"),
        Some(r#"{"status":"closed"}"#),
    );
    assert_eq!(closed["status"], json!("closed"));
    let listed = ok(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0001/comments?status=open"),
        None,
    );
    assert_eq!(listed["total"], json!(0));
    ok(
        port,
        "DELETE",
        &r("/api/projects/TCK/tasks/TCK-0001/comments/c-000001"),
        None,
    );

    // question add (single + array), approve, answer, resolve
    let question = ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions"),
        Some(r#"{"question":"Proceed?","suggestions":[{"text":"yes"},{"text":"no"}]}"#),
    );
    assert_eq!(question["rows"][0]["id"], json!(r("q-000001")));
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions"),
        Some(r#"[{"question":"Second?"},{"question":"Third?"}]"#),
    );
    let open = ok(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0001/questions"),
        None,
    );
    assert_eq!(open["total"], json!(3));
    // TCK-y72z: the ticket-scoped list carries `decided`, null while open.
    assert_eq!(open["rows"][0]["decided"], json!(null));
    assert!(open["rows"][0].as_object().unwrap().contains_key("decided"));
    let answered = ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions"),
        Some(r#"[{"question":"Second?"}]"#),
    );
    assert_eq!(answered["added"], json!(1));
    let approved = ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001/approve"),
        Some(r#"{"suggestion":1}"#),
    );
    assert_eq!(approved["suggestions"][0]["approved"], json!(true));
    // TCK-y72z: a mutation response carries `decided` (the approve dates it).
    assert!(approved["decided"].is_string(), "{approved}");
    let answered = ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001/answer"),
        Some(r#"{"text":"go"}"#),
    );
    assert_eq!(answered["status"], json!("answered"));
    assert_eq!(answered["answer"]["text"], json!("go"));
    let resolved = ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001/resolve"),
        None,
    );
    assert_eq!(resolved["status"], json!("resolved"));
}

/// TCK-5mw7: the comment routes take and return `report`.
#[test]
fn a_comment_on_the_report() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Reported");
    let task = r("/api/projects/TCK/tasks/TCK-0001");
    let comments = format!("{task}/comments");
    ok(
        port,
        "PUT",
        &format!("{task}/report"),
        Some(r###"{"content":"## Result\nIt works.\n"}"###),
    );
    let comment = ok(
        port,
        "POST",
        &comments,
        Some(r#"{"target":"report","from":"L2-C4","to":"L2-C9","text":"how?"}"#),
    );
    assert_eq!(comment["target"], json!("report"));
    assert_eq!(comment["src_text"], json!("works"));
    let listed = |query: &str| ok(port, "GET", &format!("{comments}?target={query}"), None);
    let report = listed("report");
    assert_eq!(report["total"], json!(1));
    assert_eq!(report["rows"][0]["target"], json!("report"));
    assert_eq!(listed("spec")["total"], json!(0));
    let write = ok(
        port,
        "PUT",
        &format!("{task}/report"),
        Some(r###"{"content":"One.\n\n## Result\nIt works.\n"}"###),
    );
    assert_eq!(write["reanchor"]["considered"], json!(1));
    let show = ok(port, "GET", &task, None);
    assert_eq!(show["comments"][0]["target"], json!("report"));
    assert_eq!(show["comments"][0]["from"], json!("L4-C4"));
    let closed = ok(
        port,
        "PATCH",
        &format!("{comments}/{}", comment["id"].as_str().unwrap()),
        Some(r#"{"status":"closed"}"#),
    );
    assert_eq!(closed["target"], json!("report"));
}

#[test]
fn questions_inbox_project_wide_join() {
    let server = api_server("TCK");
    let port = server.port;

    // An empty project answers with the house envelope, zero rows.
    let empty = ok(port, "GET", "/api/projects/TCK/questions", None);
    assert_eq!(empty["total"], json!(0));
    assert_eq!(empty["rows"].as_array().map(Vec::len), Some(0));

    create(port, "Alpha ticket");
    create(port, "Beta ticket");
    create(port, "Gamma ticket");
    // TCK-7v8m: the card's `ticket_excerpt` — the description's first
    // real paragraph (headings skipped, whitespace flattened).
    ok(
        port,
        "PUT",
        &r("/api/projects/TCK/tasks/TCK-0001/desc"),
        Some(r###"{"content":"## Problem\nThe inbox  shows\nonly the question.\n\nMore.\n"}"###),
    );
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions"),
        Some(
            r#"{"question":"A or B?","context":"Why it matters.","suggestions":[{"text":"A","detail":"- fast"},{"text":"B","recommended":true}],"default":2,"blocking":true}"#,
        ),
    );
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0002/questions"),
        Some(r#"{"question":"Still open?"}"#),
    );
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0003/questions"),
        Some(r#"{"question":"Settled?"}"#),
    );
    // q-000001 answered via approve, q-000003 answered then resolved.
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001/approve"),
        Some(r#"{"suggestion":1}"#),
    );
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0003/questions/q-000003/answer"),
        Some(r#"{"text":"went with none"}"#),
    );
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0003/questions/q-000003/resolve"),
        None,
    );

    // Absent status = the CLI default `open`.
    let open = ok(port, "GET", "/api/projects/TCK/questions", None);
    assert_eq!(open["total"], json!(1));
    assert_eq!(open["rows"][0]["id"], json!(r("q-000002")));

    // TCK-0100: the join also carries the owning ticket's status + theme.
    ok(
        port,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0002"),
        Some(r#"{"status":"doing","theme":"web-ui"}"#),
    );

    // The inbox's ONE call: open + answered, oldest first, every row
    // joined with its ticket id + title and carrying the SPEC §4.3 view.
    let both = ok(
        port,
        "GET",
        "/api/projects/TCK/questions?status=open&status=answered",
        None,
    );
    assert_eq!(both["total"], json!(2));
    assert_eq!(both["shown"], json!(2));
    assert_eq!(both["rows"][0]["id"], json!(r("q-000001")));
    assert_eq!(both["rows"][0]["ticket"], json!(&r("TCK-0001")));
    assert_eq!(both["rows"][0]["ticket_title"], json!("Alpha ticket"));
    assert_eq!(both["rows"][0]["suggestions"][0]["approved"], json!(true));
    assert_eq!(both["rows"][1]["id"], json!(r("q-000002")));
    assert_eq!(both["rows"][1]["ticket"], json!(&r("TCK-0002")));
    assert_eq!(both["rows"][1]["ticket_title"], json!("Beta ticket"));
    // The soft-delete flag rides every row (Run 2 F3), false until a
    // ticket is soft-deleted — asserted below on the deleted corner.
    assert_eq!(both["rows"][0]["ticket_deleted"], json!(false));
    assert_eq!(both["rows"][1]["ticket_deleted"], json!(false));
    assert_eq!(both["rows"][1]["ticket_status"], json!("doing"));
    assert_eq!(both["rows"][1]["ticket_theme"], json!("web-ui"));
    assert_eq!(both["rows"][0]["ticket_theme"], json!(null));
    assert!(both["rows"][0]["ticket_status"].is_string());
    // TCK-7v8m: the excerpt (null without a description) and the
    // TCK-97av keys ride every inbox row.
    assert_eq!(
        both["rows"][0]["ticket_excerpt"],
        json!("The inbox shows only the question.")
    );
    assert_eq!(both["rows"][1]["ticket_excerpt"], json!(null));
    assert_eq!(both["rows"][0]["context"], json!("Why it matters."));
    assert_eq!(both["rows"][0]["suggestions"][0]["detail"], json!("- fast"));
    assert_eq!(
        both["rows"][0]["suggestions"][0]["recommended"],
        json!(false)
    );
    assert_eq!(
        both["rows"][0]["suggestions"][1]["recommended"],
        json!(true)
    );
    assert_eq!(both["rows"][0]["default"], json!(2));
    assert_eq!(both["rows"][0]["blocking"], json!(true));
    assert_eq!(both["rows"][0]["multiple"], json!(false));
    assert_eq!(both["rows"][1]["context"], json!(null));
    assert_eq!(both["rows"][1]["default"], json!(null));
    assert_eq!(both["rows"][1]["blocking"], json!(false));
    assert_eq!(both["rows"][1]["clarify"], json!(null));
    // TCK-y72z: `decided` rides every inbox row — the approve's stamp on
    // the answered row, null on the open one.
    assert!(
        both["rows"][0]["decided"].is_string(),
        "{}",
        both["rows"][0]
    );
    assert!(both["rows"][1].as_object().unwrap().contains_key("decided"));
    assert_eq!(both["rows"][1]["decided"], json!(null));

    // Single-status and the resolved corner.
    let answered = ok(
        port,
        "GET",
        "/api/projects/TCK/questions?status=answered",
        None,
    );
    assert_eq!(answered["total"], json!(1));
    assert_eq!(answered["rows"][0]["id"], json!(r("q-000001")));
    let resolved = ok(
        port,
        "GET",
        "/api/projects/TCK/questions?status=resolved",
        None,
    );
    assert_eq!(resolved["total"], json!(1));
    assert_eq!(
        resolved["rows"][0]["answer"]["text"],
        json!("went with none")
    );
    // A resolve is not a decision: `decided` stays the answer's date.
    assert_eq!(
        resolved["rows"][0]["decided"],
        resolved["rows"][0]["answer"]["date"]
    );

    // Strict query + the SHARED invalid-status message (question list's).
    let (code, body) = status(port, "GET", "/api/projects/TCK/questions?status=wat", None);
    assert_eq!(code, 422);
    assert_eq!(error_code(&body), "invalid");
    assert!(body["error"]["message"]
        .as_str()
        .expect("message")
        .contains("must be one of open|answered|resolved"));
    let (code, body) = status(port, "GET", "/api/projects/TCK/questions?bogus=1", None);
    assert_eq!(code, 422);
    assert!(body["error"]["message"]
        .as_str()
        .expect("message")
        .contains("unknown query parameter"));

    // Known path, wrong method: envelope 405.
    let (code, body) = status(port, "POST", "/api/projects/TCK/questions", Some("{}"));
    assert_eq!(code, 405);
    assert_eq!(error_code(&body), "method-not-allowed");

    // A soft-deleted ticket's questions stay listed, the row flagged
    // (the inbox's deleted chip, Run 2 F3).
    ok(port, "DELETE", &r("/api/projects/TCK/tasks/TCK-0002"), None);
    let after = ok(port, "GET", "/api/projects/TCK/questions", None);
    assert_eq!(after["total"], json!(1));
    assert_eq!(after["rows"][0]["id"], json!(r("q-000002")));
    assert_eq!(after["rows"][0]["ticket_deleted"], json!(true));
}

/// TCK-0131: legacy comment/question ids (`c-000007`, `q-000003` — rows a
/// pre-v13 database carried, backfilled to random ids) resolve through the
/// per-ticket aliases on every comment/question route, any case; the
/// question view names its legacy id as `was`.
#[test]
fn legacy_discussion_ids_resolve_on_the_api_routes() {
    let server = api_server("TCK");
    let port = server.port;
    let created = create(port, "Legacy discussion");
    let id = created["ticket"]["id"].as_str().unwrap().to_string();
    ok(
        port,
        "PUT",
        &format!("/api/projects/TCK/tasks/{id}/desc"),
        Some(r#"{"content":"alpha beta\n"}"#),
    );
    {
        // The rows a pre-v13 database held, then the v13 backfill.
        let store = ticket::store::Store::open(&server.root).unwrap();
        let ticket = store.get_ticket(&id).unwrap().unwrap();
        let conn = store.conn();
        conn.execute(
            "INSERT INTO comments (id, ticket, date, target, target_revision, from_lc, to_lc, \
             src_text, text, status) VALUES ('c-000007', ?1, '2026-08-22T10:00:00Z', 'desc', ?2, \
             'L1-C1', 'L1-C6', 'alpha', 'legacy note', 'open')",
            rusqlite::params![id, ticket.desc_hash],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO questions (id, ticket, date, status, question) VALUES \
             ('q-000003', ?1, '2026-08-22T09:00:00Z', 'open', 'Legacy?')",
            rusqlite::params![id],
        )
        .unwrap();
        store.backfill_discussion().unwrap();
    }
    let closed = ok(
        port,
        "PATCH",
        &format!("/api/projects/TCK/tasks/{id}/comments/C-000007"),
        Some(r#"{"status":"closed"}"#),
    );
    let cid = closed["id"].as_str().unwrap().to_string();
    assert!(ticket::discussion::is_hash_id(&cid), "{closed}");
    assert_eq!(closed["status"], json!("closed"));
    let answered = ok(
        port,
        "POST",
        &format!("/api/projects/TCK/tasks/{id}/questions/q-000003/answer"),
        Some(r#"{"text":"yes"}"#),
    );
    assert!(
        ticket::discussion::is_hash_id(answered["id"].as_str().unwrap()),
        "{answered}"
    );
    assert_eq!(answered["was"], json!("q-000003"));
    ok(
        port,
        "POST",
        &format!("/api/projects/TCK/tasks/{id}/questions/q-000003/resolve"),
        None,
    );
    let listed = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks/{id}/questions?status=resolved"),
        None,
    );
    assert_eq!(listed["rows"][0]["was"], json!("q-000003"));
    let (code, body) = status(
        port,
        "DELETE",
        &format!("/api/projects/TCK/tasks/{id}/comments/c-000008"),
        None,
    );
    assert_eq!(code, 404, "{body}");
    ok(
        port,
        "DELETE",
        &format!("/api/projects/TCK/tasks/{id}/comments/c-000007"),
        None,
    );
}

/// TCK-vhsa: the API passes `LocalFiles::Disabled` — a local image path in
/// a POSTed question is never read (a server reading its own files for an
/// HTTP client is an exfiltration path): the link stays verbatim, a
/// warning says so, and no asset appears.
#[test]
fn question_post_never_reads_a_local_image() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Images");
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("secret.png");
    std::fs::write(
        &path,
        [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3],
    )
    .expect("png");
    let context = format!("see ![s]({})", path.display());
    let body = json!({ "question": "Which?", "context": context }).to_string();
    let added = ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions"),
        Some(&body),
    );
    assert_eq!(added["rows"][0]["context"], json!(context));
    assert!(added.get("images").is_none(), "{added}");
    let warnings = added["warnings"].to_string();
    assert!(warnings.contains("left as written"), "{warnings}");
    let assets = ok(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0001/assets"),
        None,
    );
    assert!(!assets.to_string().contains("secret.png"), "{assets}");
}

/// TCK-sydn: `PATCH …/questions/{qid}` — one question object, the whole
/// new body; the response is the question's JSON view. Errors map like
/// the other question routes; a refusal writes nothing.
#[test]
fn question_edit_route_and_its_errors() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Edits");
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions"),
        Some(r#"{"question":"Proceed?","suggestions":[{"text":"yes"},{"text":"no"}]}"#),
    );
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001/approve"),
        Some(r#"{"suggestion":1}"#),
    );
    let path = r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001");
    let edited = ok(
        port,
        "PATCH",
        &path,
        Some(
            r#"{"question":"Proceed now?","context":"Why.","suggestions":[{"text":"yes, now"},{"text":"no"}]}"#,
        ),
    );
    assert_eq!(edited["id"], json!(r("q-000001")));
    assert_eq!(edited["question"], json!("Proceed now?"));
    assert_eq!(edited["status"], json!("open"), "changed options");
    assert!(edited["edited"].is_string(), "{edited}");
    let warnings = edited["warnings"].to_string();
    assert!(warnings.contains("approvals cleared"), "{warnings}");
    let listed = ok(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0001/questions"),
        None,
    );
    assert_eq!(listed["rows"][0]["edited"], edited["edited"]);

    let before = common::api::dump_db_raw(&server.root);
    for (body, code, needle) in [
        (
            r#"[{"question":"a"}]"#,
            "invalid",
            "one JSON question object",
        ),
        (
            r#"{"question":"Proceed now?","context":"Why.","suggestions":[{"text":"yes, now"},{"text":"no"}]}"#,
            "invalid",
            "unchanged",
        ),
        (r#"{"question":"x","bogus":1}"#, "invalid", "unknown field"),
        ("not json", "invalid", "not valid JSON"),
    ] {
        let (code_seen, reply) = status(port, "PATCH", &path, Some(body));
        assert_eq!(code_seen, 422, "{body}: {reply}");
        assert_eq!(error_code(&reply), code, "{reply}");
        assert!(reply.to_string().contains(needle), "{needle}: {reply}");
    }
    let (code_seen, reply) = status(
        port,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-zzzzzzz"),
        Some(r#"{"question":"x"}"#),
    );
    assert_eq!(code_seen, 404, "{reply}");
    assert_eq!(error_code(&reply), "not-found");
    assert_eq!(common::api::dump_db_raw(&server.root), before);
}

/// TCK-6cbv: the decision-change and clarify routes — `POST/DELETE
/// …/clarify`, `DELETE …/approve[/{n}]`, `DELETE …/answer` — answer the
/// question's JSON view; refusals map to 422 and write nothing.
#[test]
fn decision_change_and_clarify_routes() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Decisions");
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions"),
        Some(
            r#"{"question":"Regions?","suggestions":[{"text":"eu"},{"text":"us"},{"text":"ap"}],"multiple":true}"#,
        ),
    );
    let base = r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001");
    let flagged = ok(
        port,
        "POST",
        &format!("{base}/clarify"),
        Some(r#"{"note":"Why ap?"}"#),
    );
    assert_eq!(flagged["clarify"]["note"], json!("Why ap?"));
    assert_eq!(flagged["status"], json!("open"));
    let bare = ok(port, "POST", &format!("{base}/clarify"), None);
    assert_eq!(bare["clarify"]["note"], json!(null), "no body: no note");
    let cleared = ok(port, "DELETE", &format!("{base}/clarify"), None);
    assert_eq!(cleared["clarify"], json!(null));
    for n in [1, 3] {
        ok(
            port,
            "POST",
            &format!("{base}/approve"),
            Some(&format!("{{\"suggestion\":{n}}}")),
        );
    }
    let one = ok(port, "DELETE", &format!("{base}/approve/1"), None);
    let approved: Vec<bool> = one["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["approved"].as_bool().unwrap())
        .collect();
    assert_eq!(approved, [false, false, true]);
    assert_eq!(one["status"], json!("answered"));

    let before = common::api::dump_db_raw(&server.root);
    for (method, path, body, needle) in [
        (
            "DELETE",
            format!("{base}/approve/2"),
            None,
            "is not approved",
        ),
        (
            "DELETE",
            format!("{base}/approve/x"),
            None,
            "not an option number",
        ),
        (
            "DELETE",
            format!("{base}/answer"),
            None,
            "has no answer to clear",
        ),
        (
            "DELETE",
            format!("{base}/clarify"),
            None,
            "has no clarify request",
        ),
        (
            "POST",
            format!("{base}/clarify"),
            Some(r#"{"note":"x"}"#),
            "is answered — clarify asks before a decision",
        ),
        (
            "POST",
            format!("{base}/clarify"),
            Some(r#"{"bogus":1}"#),
            "unknown field",
        ),
        (
            "DELETE",
            format!("{base}/approve"),
            Some(r#"{"x":1}"#),
            "takes no body",
        ),
    ] {
        let (code_seen, reply) = status(port, method, &path, body);
        assert_eq!(code_seen, 422, "{method} {path}: {reply}");
        assert_eq!(error_code(&reply), "invalid", "{reply}");
        assert!(reply.to_string().contains(needle), "{needle}: {reply}");
    }
    assert_eq!(common::api::dump_db_raw(&server.root), before);
}
