//! TCK-xrwq: creating a document over HTTP. Where one may be made is the
//! engine suite's (`engine::doc_create`); here, the route's body and
//! answers, and that it goes through the same rules.

use crate::common;
use common::learn::{ok, status};
use common::serve::{ServeOpts, Server};
use common::{commit_all, git, require_git};

use std::path::Path;

use serde_json::{json, Value};

const FILE: &str = "/api/projects/TCK/docs/file";

fn put(root: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("parent")).expect("folders");
    std::fs::write(file, bytes).expect("write");
}

fn served() -> Server {
    let server = Server::spawn(ServeOpts::new("TCK"));
    git(&server.root, &["init", "-q", "-b", "main"]);
    put(&server.root, ".gitignore", "/.ticket/\n/private/\n");
    put(&server.root, "README.md", "# Read me\n");
    commit_all(&server.root, "seed");
    server
}

fn create(server: &Server, path: &str, text: &str) -> (u16, Value) {
    let body = json!({ "path": path, "content": text }).to_string();
    status(server.port, "POST", FILE, Some(&body))
}

#[test]
fn a_document_is_created_over_http() {
    if !require_git() {
        return;
    }
    let server = served();
    let (code, body) = create(&server, "docs/adr/0001.md", "# First\r\n\r\nText.");
    assert_eq!(code, 200, "{body}");
    let file = server.root.join("docs/adr/0001.md");
    assert_eq!(
        std::fs::read_to_string(file).expect("read"),
        "# First\n\nText.\n"
    );
    // The answer is what a read answers, and the list has it.
    let now = ok(
        server.port,
        "GET",
        &format!("{FILE}?path=docs/adr/0001.md"),
        None,
    );
    assert_eq!(body["data"], now);
    assert_eq!(now["title"], json!("First"));
    assert_eq!(now["comments"], json!([]));
    let list = ok(server.port, "GET", "/api/projects/TCK/docs", None);
    let paths: Vec<&Value> = list["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|one| &one["path"])
        .collect();
    assert_eq!(paths, ["README.md", "docs/adr/0001.md"]);
    // Git has seen nothing of it.
    let status = git(&server.root, &["status", "--porcelain", "-uall"]);
    assert!(status.contains("?? docs/adr/0001.md"), "{status}");

    // It is saved like any other.
    let save = json!({ "path": "docs/adr/0001.md", "hash": now["hash"], "content": "# Second\n" });
    ok(server.port, "PUT", FILE, Some(&save.to_string()));
}

/// Comments on a document that was deleted are there when it is again.
#[test]
fn a_document_made_again_has_its_comments() {
    if !require_git() {
        return;
    }
    let server = served();
    let (_, made) = create(&server, "a.md", "# A\n\nThe cat sat.\n");
    let body = json!({
        "path": "a.md", "hash": made["data"]["hash"], "from": "L3-C5", "to": "L3-C8", "text": "?"
    });
    let route = "/api/projects/TCK/docs/comments";
    ok(server.port, "POST", route, Some(&body.to_string()));
    std::fs::remove_file(server.root.join("a.md")).expect("rm");
    let (code, again) = create(&server, "a.md", "# A\n\nOnce.\n\nThe cat sat.\n");
    assert_eq!(code, 200, "{again}");
    assert_eq!(again["data"]["comments"][0]["from"], json!("L5-C5"));
}

#[test]
fn a_refused_create_says_why_and_leaves_nothing() {
    if !require_git() {
        return;
    }
    let server = served();
    let (code, taken) = create(&server, "README.md", "# Mine\n");
    assert_eq!((code, &taken["error"]["code"]), (409, &json!("conflict")));
    assert_eq!(
        taken["error"]["details"],
        json!({ "reason": "document_exists", "path": "README.md" })
    );
    for (path, why) in [
        ("../x.md", "that is not a path inside the project"),
        ("new/x.txt", "its name does not end in .md or .markdown"),
        ("private/x.md", "git ignores it, so it would not show"),
        (
            "docs/tasks/x.md",
            "the tickets' folder, .ticket and .git have no documents",
        ),
        ("README.md/x.md", "README.md is a file"),
    ] {
        let (code, refused) = create(&server, path, "# Planted\n");
        assert_eq!(
            (code, &refused["error"]["code"]),
            (422, &json!("invalid")),
            "{path}"
        );
        let message = format!("{path} cannot be created here: {why}");
        assert_eq!(refused["error"]["message"], json!(message));
    }
    assert_eq!(git(&server.root, &["status", "--porcelain"]), "");
    assert!(!server.root.join("private").exists());
    assert!(!server.root.join("new").exists());
}

/// What the user ignores everywhere does not count where the project takes it
/// back, whether or not it has an exclude list.
#[test]
fn a_rule_of_the_users_that_the_project_takes_back_hides_nothing() {
    if !require_git() {
        return;
    }
    let server = served();
    let world = server.root.parent().expect("world");
    put(world, "everywhere", "*.md\n");
    let gitconfig = world.join("gitconfig");
    let text = std::fs::read_to_string(&gitconfig).expect("gitconfig");
    let file = world.join("everywhere");
    let more = format!("{text}\n[core]\n\texcludesFile = {}\n", file.display());
    std::fs::write(&gitconfig, more).expect("gitconfig");
    let (code, refused) = create(&server, "x.md", "# X\n");
    assert_eq!(code, 422, "{refused}");
    put(&server.root, ".gitignore", "/.ticket/\n!*.md\n");
    let config = server.root.join(".ticket/config.toml");
    let text = std::fs::read_to_string(&config).expect("config");
    std::fs::write(&config, format!("{text}\n[docs]\nexclude = [\"seeds\"]\n")).expect("config");
    let (code, made) = create(&server, "x.md", "# X\n");
    assert_eq!(code, 200, "{made}");
    let (code, refused) = create(&server, "seeds/x.md", "# X\n");
    assert_eq!(code, 422, "{refused}");
    let message = refused["error"]["message"].as_str().expect("message");
    assert!(message.contains("[docs] exclude"), "{message}");
}
