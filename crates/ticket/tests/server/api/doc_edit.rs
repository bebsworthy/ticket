//! TCK-pk5y: saving a document over HTTP. What is written and what is
//! refused is the engine suite's (`engine::doc_edit`); here, the route's
//! body and answers, and that it goes through the same rules.

use crate::common;
use common::learn::{ok, status};
use common::serve::{ServeOpts, Server};
use common::{commit_all, git, require_git};

use std::path::Path;

use serde_json::{json, Value};

const GUIDE: &str = "docs/guide.md";
const FILE: &str = "/api/projects/TCK/docs/file";

fn put(root: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("parent")).expect("folders");
    std::fs::write(file, bytes).expect("write");
}

fn served() -> Server {
    let server = Server::spawn(ServeOpts::new("TCK"));
    git(&server.root, &["init", "-q", "-b", "main"]);
    put(&server.root, ".gitignore", "/.ticket/\n.env\n");
    put(
        &server.root,
        GUIDE,
        "# Guide\r\n\r\nThe cache is warm.\r\n\r\nLast.\r\n",
    );
    put(&server.root, "pic.txt", "text\n");
    commit_all(&server.root, "seed");
    server
}

fn file(server: &Server, path: &str) -> Value {
    ok(server.port, "GET", &format!("{FILE}?path={path}"), None)
}

/// A save of `text` over what is there: `(status, body)`.
fn save(server: &Server, path: &str, text: &str) -> (u16, Value) {
    let hash = file(server, path)["hash"].clone();
    let body = json!({ "path": path, "hash": hash, "content": text }).to_string();
    status(server.port, "PUT", FILE, Some(&body))
}

fn bytes(server: &Server, path: &str) -> String {
    std::fs::read_to_string(server.root.join(path)).expect("read")
}

#[test]
fn a_document_is_saved_over_http() {
    if !require_git() {
        return;
    }
    let server = served();
    let shown = file(&server, GUIDE);
    let text = shown["content"].as_str().expect("content");
    assert_eq!(text, "# Guide\n\nThe cache is warm.\n\nLast.\n");
    let comment = |from: &str, to: &str| {
        let hash = &shown["hash"];
        let body = json!({ "path": GUIDE, "hash": hash, "from": from, "to": to, "text": "?" });
        let route = "/api/projects/TCK/docs/comments";
        ok(server.port, "POST", route, Some(&body.to_string()));
    };
    comment("L3-C5", "L3-C10");
    comment("L5-C1", "L5-C5");

    // An edit above the first comment, and the text of the second gone.
    let edited = "---\nowner: me\n---\n# Guide\n\nThe cache is warm.\n";
    let (code, body) = save(&server, GUIDE, edited);
    assert_eq!(code, 200, "{body}");
    assert_eq!(bytes(&server, GUIDE), edited.replace('\n', "\r\n"));
    // The answer is what a read answers now, comments in their new places.
    let now = file(&server, GUIDE);
    assert_eq!(body["data"], now);
    assert_eq!(now["content"], json!(edited));
    assert_ne!(now["hash"], shown["hash"]);
    assert_ne!(now["stamp"], shown["stamp"]);
    let comments = now["comments"].as_array().expect("comments");
    let mut placed: Vec<(&Value, &Value)> = comments
        .iter()
        .filter(|one| one["drifted"] == json!(false))
        .map(|one| (&one["from"], &one["src_text"]))
        .collect();
    assert_eq!(placed.pop(), Some((&json!("L6-C5"), &json!("cache"))));
    assert!(placed.is_empty());
    assert_eq!(comments.len(), 2, "{comments:?}");

    // The same text again is no change, and no error.
    let (code, again) = save(&server, GUIDE, edited);
    assert_eq!((code, &again["data"]), (200, &now));
}

#[test]
fn a_stale_save_is_told_what_is_there_now() {
    if !require_git() {
        return;
    }
    let server = served();
    let old = file(&server, GUIDE)["hash"].clone();
    put(&server.root, GUIDE, "# Theirs\n");
    let body = json!({ "path": GUIDE, "hash": old, "content": "# Mine\n" }).to_string();
    let (code, refused) = status(server.port, "PUT", FILE, Some(&body));
    assert_eq!((code, &refused["error"]["code"]), (409, &json!("conflict")));
    let now = file(&server, GUIDE);
    assert_eq!(
        refused["error"]["details"],
        json!({ "reason": "document_changed", "path": GUIDE, "hash": now["hash"] })
    );
    assert_eq!(bytes(&server, GUIDE), "# Theirs\n");
    // Saying so is how it is overwritten.
    assert_eq!(save(&server, GUIDE, "# Mine\n").0, 200);
    assert_eq!(bytes(&server, GUIDE), "# Mine\n");
}

#[test]
fn what_cannot_be_saved_says_so_beforehand() {
    if !require_git() {
        return;
    }
    let server = served();
    assert!(file(&server, GUIDE).get("edit_refused").is_none());
    put(&server.root, "one.md", "# One\n");
    std::fs::hard_link(server.root.join("one.md"), server.root.join("two.md")).expect("link");
    let why = file(&server, "one.md")["edit_refused"].clone();
    let why = why.as_str().expect("why");
    let (code, refused) = save(&server, "one.md", "# Two\n");
    assert_eq!((code, &refused["error"]["code"]), (422, &json!("invalid")));
    assert_eq!(
        refused["error"]["message"],
        json!(format!("one.md cannot be edited here: {why}"))
    );
    assert_eq!(bytes(&server, "one.md"), "# One\n");
    // Only markdown is text to edit: the page shows nothing else as such.
    assert!(file(&server, "pic.txt").get("edit_refused").is_none());
    assert_eq!(save(&server, "pic.txt", "x\n").0, 422);
    assert_eq!(bytes(&server, "pic.txt"), "text\n");

    // What a read does not answer, in the same words.
    put(&server.root, ".env", "SECRET=1\n");
    put(&server.root, ".ticket/notes.md", "# Runtime\n");
    let send = |path: &str| {
        let body = json!({ "path": path, "hash": "0", "content": "x\n" }).to_string();
        status(server.port, "PUT", FILE, Some(&body))
    };
    let no = send("nope.md");
    assert_eq!(no.0, 404);
    for path in [".env", ".ticket/notes.md", "../x.md", "docs", "new.md"] {
        assert_eq!(send(path), no, "{path}");
    }
    assert_eq!(bytes(&server, ".env"), "SECRET=1\n");
    assert_eq!(bytes(&server, ".ticket/notes.md"), "# Runtime\n");
    assert!(!server.root.join("new.md").exists());
}
