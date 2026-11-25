//! TCK-qg4r: the comments on documents over HTTP. Placing, the log and the
//! operations are the engine suite's (`engine::doc_comments`); here, what
//! the routes make of them, and that a comment never lands in another text
//! than the one it was selected in.

use crate::common;
use common::learn::{error_code, ok, r, run_cli, status};
use common::serve::{request_exact, ServeOpts, Server};
use common::{commit_all, git, require_git};

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

const GUIDE: &str = "docs/guide.md";
const COMMENTS: &str = "/api/projects/TCK/docs/comments";

fn put(root: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("parent")).expect("folders");
    std::fs::write(file, bytes).expect("write");
}

fn served() -> Server {
    let server = Server::spawn(ServeOpts::new("TCK").env("TICKET_ACTOR", "Ada"));
    git(&server.root, &["init", "-q", "-b", "main"]);
    put(&server.root, ".gitignore", "/.ticket/\n.env\n");
    put(
        &server.root,
        GUIDE,
        "# Guide\n\nThe cache is warm.\n\nLast.\n",
    );
    put(&server.root, "docs/other.md", "# Other\n");
    put(&server.root, "pic.txt", "text\n");
    commit_all(&server.root, "seed");
    server
}

fn log(server: &Server) -> PathBuf {
    server.root.join("docs/tasks/_docs/comments.jsonl")
}

fn file(server: &Server, path: &str) -> Value {
    let route = format!("/api/projects/TCK/docs/file?path={path}");
    ok(server.port, "GET", &route, None)
}

/// A comment on `from`..`to` of `path`, as the page that shows it sends it.
fn body(server: &Server, path: &str, from: &str, to: &str, text: &str) -> String {
    let hash = file(server, path)["hash"].clone();
    json!({ "path": path, "hash": hash, "from": from, "to": to, "text": text }).to_string()
}

fn add(server: &Server, path: &str, from: &str, to: &str, text: &str) -> Value {
    let body = body(server, path, from, to, text);
    ok(server.port, "POST", COMMENTS, Some(&body))
}

/// `(path, from, quote, status, drifted, file_missing)` of rows.
fn brief(rows: &Value) -> Vec<(&str, &str, &str, &str, bool, bool)> {
    rows.as_array()
        .expect("rows")
        .iter()
        .map(|row| {
            let get = |key: &str| row[key].as_str().expect("text");
            let is = |key: &str| row[key].as_bool().expect("bool");
            (
                get("path"),
                get("from"),
                get("src_text"),
                get("status"),
                is("drifted"),
                is("file_missing"),
            )
        })
        .collect()
}

#[test]
fn comments_are_added_changed_and_removed_over_http() {
    if !require_git() {
        return;
    }
    let server = served();
    let port = server.port;
    assert_eq!(
        ok(port, "GET", "/api/projects/TCK/docs", None)["comments"],
        json!({})
    );
    assert_eq!(file(&server, GUIDE)["comments"], json!([]));
    // Only markdown has comments.
    assert!(file(&server, "pic.txt").get("comments").is_none());

    let last = add(&server, GUIDE, "L5-C1", "L5-C5", "Ends here?\n");
    let added = add(&server, GUIDE, "L3-C5", "L3-C10", "Which one?");
    assert_eq!(
        added,
        json!({
            "id": added["id"],
            "path": GUIDE,
            "date": added["date"],
            "actor": "Ada",
            "from": "L3-C5",
            "to": "L3-C10",
            "src_text": "cache",
            "text": "Which one?",
            "status": "open",
            "drifted": false,
            "file_missing": false,
        })
    );
    // The page's own comments, by position; the list counts the open ones.
    let shown = file(&server, GUIDE);
    assert_eq!(shown["comments"], json!([added, last]));
    let other = add(&server, "docs/other.md", "L1-C3", "L1-C8", "x");
    let listed = ok(port, "GET", "/api/projects/TCK/docs", None);
    assert_eq!(listed["comments"], json!({ GUIDE: 2, "docs/other.md": 1 }));
    assert!(listed.get("comments_error").is_none());
    let all = ok(port, "GET", COMMENTS, None);
    assert_eq!(all["rows"], json!([added, last, other]));
    assert_eq!((&all["total"], &all["shown"]), (&json!(3), &json!(3)));

    // The same log as the CLI's.
    let out = run_cli(
        &server.world,
        &server.root,
        ["doc", "comment", "list"],
        None,
    );
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        text.contains("Which one?") && text.contains("by Ada"),
        "{text}"
    );

    let one = format!("{COMMENTS}/{}", added["id"].as_str().expect("id"));
    let patch = |body: &str| ok(port, "PATCH", &one, Some(body));
    assert_eq!(
        patch(r#"{"text":"Which cache?"}"#)["text"],
        json!("Which cache?")
    );
    let closed = patch(r#"{"status":"closed"}"#);
    assert_eq!(closed["status"], json!("closed"));
    assert_eq!(closed["closed_by"], json!("Ada"));
    assert!(closed.get("note").is_none(), "{closed}");
    let (code, again) = status(port, "PATCH", &one, Some(r#"{"status":"closed"}"#));
    assert_eq!((code, error_code(&again)), (422, "invalid"));
    // A closed one is on the page still, and is not counted.
    assert_eq!(file(&server, GUIDE)["comments"][0], closed);
    let counts = ok(port, "GET", "/api/projects/TCK/docs", None);
    assert_eq!(counts["comments"][GUIDE], json!(1));
    assert_eq!(patch(r#"{"status":"open"}"#)["status"], json!("open"));

    // An agent's note comes along.
    let id = added["id"].as_str().expect("id");
    let args = ["doc", "comment", "close", id, "--note", "Named it."];
    assert!(run_cli(&server.world, &server.root, args, None)
        .status
        .success());
    assert_eq!(
        file(&server, GUIDE)["comments"][0]["note"],
        json!("Named it.")
    );

    let removed = ok(port, "DELETE", &one, None);
    assert!(removed["deleted_at"].is_string(), "{removed}");
    assert_eq!(file(&server, GUIDE)["comments"], json!([last]));
    let (code, gone) = status(port, "PATCH", &one, Some(r#"{"text":"x"}"#));
    assert_eq!((code, error_code(&gone)), (404, "not-found"));
}

#[test]
fn a_comment_is_only_added_to_the_text_it_was_selected_in() {
    if !require_git() {
        return;
    }
    let server = served();
    let stale = body(&server, GUIDE, "L3-C5", "L3-C10", "Which one?");
    put(
        &server.root,
        GUIDE,
        "# Guide\n\nNew.\n\nThe cache is warm.\n",
    );
    let (code, refused) = status(server.port, "POST", COMMENTS, Some(&stale));
    assert_eq!((code, error_code(&refused)), (409, "conflict"));
    assert_eq!(
        refused["error"]["details"],
        json!({
            "reason": "document_changed",
            "path": GUIDE,
            "hash": file(&server, GUIDE)["hash"],
        })
    );
    assert!(!log(&server).exists());

    // A refused comment writes nothing, whatever it is refused for.
    put(&server.root, "docs/latin.md", b"# caf\xe9\n");
    put(&server.root, "docs/empty.md", "\n");
    put(&server.root, ".env", "SECRET=1\n");
    let hash = file(&server, GUIDE)["hash"].clone();
    for (path, from, to, text, want) in [
        (GUIDE, "L3-C1", "L9-C1", "x", 422),
        (GUIDE, "L3-C2", "L3-C1", "x", 422),
        (GUIDE, "L3-C1", "L3-C1", "x", 422),
        (GUIDE, "L3-C1", "L3-C4", " \n", 422),
        ("pic.txt", "L1-C1", "L1-C2", "x", 422),
        ("docs/latin.md", "L1-C1", "L1-C2", "x", 422),
        ("docs/empty.md", "L1-C1", "L1-C1", "x", 422),
        (".env", "L1-C1", "L1-C2", "x", 404),
        ("docs/gone.md", "L1-C1", "L1-C2", "x", 404),
    ] {
        let hash = match path {
            GUIDE => hash.clone(),
            _ => json!(ticket::hashes::file_hash(
                &std::fs::read(server.root.join(path)).unwrap_or_default()
            )),
        };
        let body =
            json!({ "path": path, "hash": hash, "from": from, "to": to, "text": text }).to_string();
        let (code, refused) = status(server.port, "POST", COMMENTS, Some(&body));
        assert_eq!(code, want, "{path} {from} {to}: {refused}");
    }
    let without_hash = r#"{"path":"docs/guide.md","from":"L1-C1","to":"L1-C2","text":"x"}"#;
    assert_eq!(
        status(server.port, "POST", COMMENTS, Some(without_hash)).0,
        422
    );
    assert!(!log(&server).exists());
}

/// The positions are in the text the page gets; the hash is the file's.
#[test]
fn a_document_with_crlf_and_a_bom_is_commented_on_like_any_other() {
    if !require_git() {
        return;
    }
    let server = served();
    let bytes = "\u{feff}# Windows\r\n\r\nOne caf\u{e9} \u{1f980} here.\r\n\r\n\r\n";
    put(&server.root, "docs/crlf.md", bytes);
    let shown = file(&server, "docs/crlf.md");
    assert_eq!(
        shown["content"],
        json!("# Windows\n\nOne caf\u{e9} \u{1f980} here.\n")
    );
    let hash = ticket::hashes::file_hash(bytes.as_bytes());
    assert_eq!(shown["hash"], json!(hash));
    let row = add(&server, "docs/crlf.md", "L3-C11", "L3-C17", "x");
    assert_eq!(row["src_text"], json!(" here."));
    let row = add(&server, "docs/crlf.md", "L1-C3", "L1-C10", "x");
    assert_eq!(row["src_text"], json!("Windows"));
}

#[test]
fn drifted_and_missing_comments_are_answered_never_hidden() {
    if !require_git() {
        return;
    }
    let server = served();
    let port = server.port;
    add(&server, GUIDE, "L3-C1", "L3-C19", "Warm?");
    add(&server, "docs/other.md", "L1-C3", "L1-C8", "Rename?");
    put(&server.root, GUIDE, "# Guide\n\n1234567890\n");
    std::fs::remove_file(server.root.join("docs/other.md")).expect("rm");

    let drifted = (GUIDE, "L3-C1", "The cache is warm.", "open", true, false);
    assert_eq!(brief(&file(&server, GUIDE)["comments"]), [drifted]);
    let missing = ("docs/other.md", "L1-C3", "Other", "open", false, true);
    let all = ok(port, "GET", COMMENTS, None);
    assert_eq!(brief(&all["rows"]), [drifted, missing]);
    let route = format!("{COMMENTS}?path=docs/other.md");
    assert_eq!(brief(&ok(port, "GET", &route, None)["rows"]), [missing]);
    let (code, _) = status(
        port,
        "GET",
        "/api/projects/TCK/docs/file?path=docs/other.md",
        None,
    );
    assert_eq!(code, 404);
    let counts = &ok(port, "GET", "/api/projects/TCK/docs", None)["comments"];
    assert_eq!(counts, &json!({ GUIDE: 1, "docs/other.md": 1 }));
    // A path with no comments that is no document is refused as a read is.
    let (code, body) = status(port, "GET", &format!("{COMMENTS}?path=.env"), None);
    assert_eq!((code, error_code(&body)), (404, "not-found"));

    // A document without text lists its comments.
    put(&server.root, GUIDE, b"# caf\xe9\n");
    let latin = file(&server, GUIDE);
    assert!(latin.get("content").is_none());
    assert_eq!(latin["comments"].as_array().expect("rows").len(), 1);

    // A comment whose file is gone is closed and reopened like any other.
    let one = all["rows"][1]["id"].as_str().expect("id");
    let one = format!("{COMMENTS}/{one}");
    let closed = ok(port, "PATCH", &one, Some(r#"{"status":"closed"}"#));
    assert_eq!(
        (&closed["status"], &closed["file_missing"]),
        (&json!("closed"), &json!(true))
    );
    ok(port, "DELETE", &one, None);
}

#[test]
fn an_unreadable_log_leaves_the_documents_readable() {
    if !require_git() {
        return;
    }
    let server = served();
    let port = server.port;
    let row = add(&server, GUIDE, "L3-C5", "L3-C10", "Which one?");
    let broken = "{\"v\":99}\n";
    std::fs::write(log(&server), broken).expect("break the log");

    let listed = ok(port, "GET", "/api/projects/TCK/docs", None);
    assert_eq!(listed["files"].as_array().expect("files").len(), 2);
    assert_eq!(listed["comments"], json!({}));
    let shown = file(&server, GUIDE);
    assert!(shown["content"].is_string());
    assert_eq!(shown["comments"], json!([]));
    for answer in [&listed, &shown] {
        let why = answer["comments_error"].as_str().expect("why");
        assert!(
            why.starts_with("docs/tasks/_docs/comments.jsonl: "),
            "{why}"
        );
    }
    let one = format!("{COMMENTS}/{}", row["id"].as_str().expect("id"));
    let add = body(&server, GUIDE, "L3-C5", "L3-C10", "Again");
    for (method, path, body) in [
        ("GET", COMMENTS, None),
        ("POST", COMMENTS, Some(add.as_str())),
        ("PATCH", one.as_str(), Some(r#"{"status":"closed"}"#)),
        ("DELETE", one.as_str(), None),
    ] {
        let (code, refused) = status(port, method, path, body);
        assert_eq!((code, error_code(&refused)), (409, "conflict"), "{method}");
    }
    assert_eq!(std::fs::read_to_string(log(&server)).expect("log"), broken);
}

#[test]
fn foreign_pages_cannot_write_comments() {
    if !require_git() {
        return;
    }
    let server = served();
    let row = add(&server, GUIDE, "L3-C5", "L3-C10", "Which one?");
    let before = std::fs::read(log(&server)).expect("log");
    let add = body(&server, GUIDE, "L3-C5", "L3-C10", "Planted");
    let one = format!("{COMMENTS}/{}", r(row["id"].as_str().expect("id")));
    let host = format!("127.0.0.1:{}", server.port);
    for (method, path, body) in [
        ("POST", COMMENTS, add.as_str()),
        ("PATCH", one.as_str(), r#"{"text":"Planted"}"#),
        ("DELETE", one.as_str(), ""),
    ] {
        let headers = [
            ("Host", host.as_str()),
            ("Origin", "http://evil.example"),
            ("Content-Type", "text/plain"),
        ];
        let reply = request_exact(server.port, method, path, &headers, Some(body.as_bytes()));
        assert_eq!(reply.status, 403, "{method}: {}", reply.body_str());
    }
    assert_eq!(std::fs::read(log(&server)).expect("log"), before);
}
