//! TCK-k59a: the project documents over HTTP. The list, the path rule and
//! its refusals in full are the engine suite's (`engine::docs`); here, what
//! the three routes make of them, and that git never holds up a project.

use crate::common;
use common::api::request_bytes;
use common::learn::{create, ok, r, status};
use common::serve::{http_get, request, Reply, ServeOpts, Server, Spa};
use common::{commit_all, git, require_git};

use std::path::Path;

use serde_json::{json, Value};

fn put(root: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("parent")).expect("folders");
    std::fs::write(file, bytes).expect("write");
}

/// Make the served project a git repository with two documents.
fn seed(root: &Path) {
    git(root, &["init", "-q", "-b", "main"]);
    put(root, ".gitignore", "/.ticket/\n.env\n");
    put(root, "README.md", "# Read me\n");
    put(root, "docs/a b.md", "---\nx: 1\n---\n# Spaced\n");
    commit_all(root, "seed");
}

fn served() -> Server {
    let server = Server::spawn(ServeOpts::new("TCK"));
    seed(&server.root);
    server
}

fn data(port: u16, path: &str) -> Value {
    ok(port, "GET", path, None)
}

#[test]
fn the_documents_routes_list_describe_and_serve() {
    if !require_git() {
        return;
    }
    let server = served();
    let port = server.port;
    put(&server.root, "docs/latin.md", b"# caf\xe9\n");
    put(&server.root, "docs/long.md", "# Long\n".repeat(160_000));
    put(&server.root, "src/main.rs", "fn main() {}\n");

    let listed = data(port, "/api/projects/TCK/docs");
    assert_eq!(listed["available"], json!(true));
    assert_eq!(listed["task_dir"], json!("docs/tasks"));
    assert!(listed.get("reason").is_none(), "{listed}");
    let files = listed["files"].as_array().expect("files");
    let names: Vec<(&str, &Value)> = files
        .iter()
        .map(|f| (f["path"].as_str().expect("path"), &f["title"]))
        .collect();
    assert_eq!(
        names,
        [
            ("README.md", &json!("Read me")),
            ("docs/a b.md", &json!("Spaced")),
            ("docs/latin.md", &json!("caf\u{fffd}")),
            ("docs/long.md", &json!("Long")),
        ]
    );
    assert_eq!(files[0]["size"], json!(10));
    assert_eq!(files[0]["excluded"], json!(false));

    let read = data(port, "/api/projects/TCK/docs/file?path=docs%2Fa%20b.md");
    assert_eq!(
        read,
        json!({
            "path": "docs/a b.md",
            "title": "Spaced",
            "kind": "markdown",
            "mime": "text/markdown",
            "size": 22,
            "stamp": files[1]["stamp"],
            "hash": ticket::hashes::file_hash(b"---\nx: 1\n---\n# Spaced\n"),
            "content": "---\nx: 1\n---\n# Spaced\n",
            "comments": [],
        })
    );
    // No text for what is not UTF-8 markdown of a readable size.
    for (path, kind) in [
        ("docs/latin.md", "other"),
        ("docs/long.md", "markdown"),
        ("src/main.rs", "text"),
    ] {
        let read = data(port, &format!("/api/projects/TCK/docs/file?path={path}"));
        assert_eq!(read["kind"], json!(kind), "{path}");
        assert!(read.get("content").is_none(), "{path}");
    }

    let raw = http_get(port, "/api/projects/TCK/docs/raw?path=src/main.rs");
    assert_eq!(raw.status, 200);
    assert_eq!(raw.body_str(), "fn main() {}\n");
}

#[test]
fn a_project_without_git_says_why_it_has_no_documents() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    put(&server.root, "README.md", "# Read me\n");
    assert_eq!(
        data(server.port, "/api/projects/TCK/docs"),
        json!({
            "available": false,
            "reason": "this project is not in a git repository",
            "task_dir": "docs/tasks",
            "files": [],
            "comments": {},
        })
    );
    let (code, body) = status(
        server.port,
        "GET",
        "/api/projects/TCK/docs/file?path=README.md",
        None,
    );
    assert_eq!((code, &body["error"]["code"]), (404, &json!("not-found")));
    put(&server.root, "links.md", "[x](README.md)\n");
    for route in ["file", "raw"] {
        let path = format!("/api/projects/TCK/docs/{route}?path=README.md&from=links.md");
        assert_eq!(http_get(server.port, &path).status, 404, "{route}");
    }
}

#[test]
fn a_refused_path_reads_the_same_whatever_is_there() {
    if !require_git() {
        return;
    }
    let server = served();
    put(
        &server.root,
        ".gitignore",
        "/.ticket/\n.env\nlogs/\n*.log\n",
    );
    put(&server.root, ".env", "SECRET=1\n");
    put(&server.root, "docs/tasks/a.txt", "a\n");
    put(&server.root, "opens.md", "[env](.env)\n");
    put(&server.root, "notes.txt", "[env](.env)\n");
    put(&server.root, "logs/own.md", "[env](../.env)\n");
    put(
        &server.root,
        "closed.md",
        "[g](.git/config) [t](.ticket/config.toml) [a](docs/tasks/a.txt) [l](gone.log) [f](logs) \
         [r](../registry/projects.toml) [p](/etc/passwd) `[e](.env)` [o](logs/own.md)\n",
    );
    let body = |route: &str, path: &str| -> Reply {
        http_get(
            server.port,
            &format!("/api/projects/TCK/docs/{route}?path={path}"),
        )
    };
    for route in ["file", "raw"] {
        let missing = body(route, "nope.md");
        assert_eq!(missing.status, 404);
        for path in [
            "",
            ".env",
            "%2eenv",
            "..%2f..%2fetc%2fpasswd",
            "%2e%2e/registry/projects.toml",
            "%2Fetc%2Fpasswd",
            ".git/config",
            ".ticket%2Fconfig.toml",
            "README.md%00",
            "docs%5Ca%20b.md",
            "docs/tasks",
            "readme.md",
        ] {
            let refused = body(route, path);
            assert_eq!(refused.status, 404, "{route} {path}");
            assert_eq!(refused.body, missing.body, "{route} {path}");
        }
        // With a document it comes from: one that does not link there, that
        // links to what stays closed, or that is none.
        for (path, from) in [
            ("nope.md", "README.md"),
            (".env", "README.md"),
            (".env", "closed.md"),
            (".git/config", "closed.md"),
            (".ticket/config.toml", "closed.md"),
            ("docs/tasks/a.txt", "closed.md"),
            ("gone.log", "closed.md"),
            ("logs", "closed.md"),
            ("../registry/projects.toml", "closed.md"),
            ("%2Fetc%2Fpasswd", "closed.md"),
            (".env", ""),
            (".env", "nope.md"),
            (".env", "logs/own.md"),
            (".env", "notes.txt"),
            (".env", "docs"),
            (".env", "..%2fREADME.md"),
            (".env", "opens.md%00"),
        ] {
            let refused = body(route, &format!("{path}&from={from}"));
            assert_eq!(refused.status, 404, "{route} {path} {from}");
            assert_eq!(refused.body, missing.body, "{route} {path} {from}");
        }
        assert_eq!(body(route, ".env&from=opens.md").status, 200);
        for query in ["from=opens.md&from=opens.md", "from=%ff", "from=%2"] {
            assert_eq!(body(route, &format!(".env&{query}")).status, 422, "{query}");
        }
    }
    let get = |path: &str| request(server.port, "GET", path, &[], None).status;
    assert_eq!(get("/api/projects/TCK/docs/file?path=%ff"), 422);
}

/// TCK-tgxb: what git ignores and a document links to is read, and no more.
#[test]
fn an_ignored_file_is_served_from_a_document_that_links_to_it() {
    if !require_git() {
        return;
    }
    let server = served();
    let (port, root) = (server.port, &server.root);
    put(root, ".gitignore", "/.ticket/\n.env\nlocal/\n");
    put(root, "local/a b.png", b"\x89PNG\r\n\x1a\nrest");
    put(root, "local/hidden.md", "# Hidden\n");
    let text = "# Report\n\n![a](../local/a%20b.png) [h](/local/hidden.md) [s](../README.md)\n";
    put(root, "docs/report.md", text);
    let file = "/api/projects/TCK/docs/file";
    let raw = "/api/projects/TCK/docs/raw";

    let report = data(port, &format!("{file}?path=docs/report.md"));
    let opens = json!(["local/a b.png", "local/hidden.md"]);
    assert_eq!(report["ignored_links"], opens);
    assert!(report.get("linked_from").is_none(), "{report}");
    let readme = data(port, &format!("{file}?path=README.md"));
    assert!(readme.get("ignored_links").is_none(), "{readme}");
    // For what git sees `from` changes nothing.
    let from = "from=docs%2Freport.md";
    assert_eq!(data(port, &format!("{file}?path=README.md&{from}")), readme);

    let png = data(port, &format!("{file}?path=local/a+b.png&{from}"));
    assert_eq!(png["linked_from"], json!("docs/report.md"));
    assert_eq!(png["kind"], json!("image"));
    // Markdown is a file like any other: not to be read as a document,
    // commented on or edited.
    let hidden = data(port, &format!("{file}?path=local/hidden.md&{from}"));
    assert_eq!(
        hidden,
        json!({
            "path": "local/hidden.md",
            "title": "Hidden",
            "kind": "markdown",
            "mime": "text/markdown",
            "size": 9,
            "stamp": hidden["stamp"],
            "hash": ticket::hashes::file_hash(b"# Hidden\n"),
            "linked_from": "docs/report.md",
        })
    );
    let body = json!({ "path": "local/hidden.md", "hash": hidden["hash"], "content": "# X\n" });
    assert_eq!(status(port, "PUT", file, Some(&body.to_string())).0, 404);
    let body = json!({
        "path": "local/hidden.md", "hash": hidden["hash"], "from": "1:1", "to": "1:3", "text": "x",
    });
    let comments = "/api/projects/TCK/docs/comments";
    assert_eq!(
        status(port, "POST", comments, Some(&body.to_string())).0,
        404
    );

    // The bytes, under the rules of every other file's.
    put(root, "local.png", b"\x89PNG\r\n\x1a\nrest");
    for flags in ["", "&download=1", "&remote=1"] {
        let seen = http_get(port, &format!("{raw}?path=local.png{flags}"));
        let served = http_get(port, &format!("{raw}?path=local/a%20b.png&{from}{flags}"));
        assert_eq!((served.status, &served.body), (200, &seen.body));
        let but_name = |reply: &Reply| -> Vec<(String, String)> {
            let rules = rules(reply).into_iter().cloned();
            rules
                .map(|(k, v)| {
                    (
                        k,
                        v.replace("a b.png", "local.png")
                            .replace("a%20b.png", "local.png"),
                    )
                })
                .collect()
        };
        assert_eq!(but_name(&served), but_name(&seen), "{flags}");
        let etag = served.header("etag").to_string();
        let path = format!("{raw}?path=local/a%20b.png&{from}{flags}");
        let again = request(port, "GET", &path, &[("If-None-Match", &etag)], None);
        assert_eq!(again.status, 304);
    }

    // A save and a create answer what the new text opens.
    let body = json!({ "path": "docs/report.md", "hash": report["hash"], "content": "[h](../local/hidden.md)\n" });
    let saved = ok(port, "PUT", file, Some(&body.to_string()));
    assert_eq!(saved["ignored_links"], json!(["local/hidden.md"]));
    let body = json!({ "path": "docs/new.md", "content": "![a](<../local/a b.png>)\n" });
    let made = ok(port, "POST", file, Some(&body.to_string()));
    assert_eq!(made["ignored_links"], json!(["local/a b.png"]));
    let gone = http_get(port, &format!("{raw}?path=local/a%20b.png&{from}"));
    assert_eq!(gone.status, 404);
}

/// The reply's headers but for the clock's.
fn rules(reply: &Reply) -> Vec<&(String, String)> {
    let headers = reply.headers.iter();
    headers.filter(|(name, _)| name != "date").collect()
}

#[test]
fn the_bytes_travel_under_the_asset_routes_rules() {
    if !require_git() {
        return;
    }
    let server = served();
    let port = server.port;
    create(port, "Assets");
    let png: &[u8] = b"\x89PNG\r\n\x1a\nrest";
    for (name, bytes) in [
        ("page.html", b"<!doctype html><p>x".as_slice()),
        ("pic.svg", b"<svg xmlns='http://www.w3.org/2000/svg'/>"),
        ("pic.png", png),
        ("notes.md", b"# Notes\n"),
        ("data.json", b"{}"),
        ("blob.bin", b"\0\x01"),
    ] {
        put(&server.root, &format!("files/{name}"), bytes);
        let upload = request_bytes(
            port,
            "POST",
            &r(&format!(
                "/api/projects/TCK/tasks/TCK-0001/assets?filename={name}"
            )),
            &[],
            Some(bytes),
        );
        assert_eq!(upload.status, 200, "{}", upload.body_str());
        for flags in ["", "download=1", "remote=1"] {
            let asset = http_get(
                port,
                &r(&format!(
                    "/api/projects/TCK/tasks/TCK-0001/assets/by-name/{name}?{flags}"
                )),
            );
            let file = http_get(
                port,
                &format!("/api/projects/TCK/docs/raw?path=files/{name}&{flags}"),
            );
            assert_eq!(asset.status, 200, "{name} {flags}");
            assert_eq!(
                (file.status, rules(&file), &file.body),
                (asset.status, rules(&asset), &asset.body),
                "{name} {flags}"
            );
        }
    }
    let first = http_get(port, "/api/projects/TCK/docs/raw?path=README.md");
    let etag = first.header("etag").to_string();
    assert!(!etag.is_empty());
    let again = |tag: &str| {
        let headers = [("If-None-Match", tag)];
        let path = "/api/projects/TCK/docs/raw?path=README.md";
        request(port, "GET", path, &headers, None)
    };
    let same = again(&etag);
    assert_eq!((same.status, same.body.len()), (304, 0));
    put(&server.root, "README.md", "# Changed\n");
    assert_eq!(again(&etag).status, 200);
}

#[test]
fn a_refused_exclude_pattern_is_named() {
    if !require_git() {
        return;
    }
    let server = served();
    let config = server.root.join(".ticket/config.toml");
    let text = std::fs::read_to_string(&config).expect("config");
    std::fs::write(&config, format!("{text}\n[docs]\nexclude = [\"docs\"]\n")).expect("write");
    // No restart: the next list reads it.
    let listed = data(server.port, "/api/projects/TCK/docs");
    assert_eq!(listed["files"][1]["path"], json!("docs/a b.md"));
    assert_eq!(listed["files"][1]["excluded"], json!(true));
    std::fs::write(&config, format!("{text}\n[docs]\nexclude = [\"/x\"]\n")).expect("write");
    let (code, body) = status(server.port, "GET", "/api/projects/TCK/docs", None);
    assert_eq!((code, &body["error"]["code"]), (422, &json!("invalid")));
    let message = body["error"]["message"].as_str().expect("message");
    assert!(message.contains("\"/x\" is not a pattern"), "{message}");
}

/// Git runs without the project's mutex: while it hangs, the board answers.
#[cfg(unix)]
#[test]
fn a_slow_git_does_not_hold_up_the_project() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    if !require_git() {
        return;
    }
    let tools = common::World::new();
    let bin = tools.dir("bin");
    let (asked, go) = (tools.root().join("asked"), tools.root().join("go"));
    let path = std::env::var_os("PATH").expect("PATH");
    let real = std::env::split_paths(&path)
        .map(|dir| dir.join("git"))
        .find(|git| git.is_file())
        .expect("git");
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in *ls-files*)\n: > '{}'\n\
         while [ ! -e '{}' ]; do sleep 0.02; done;;\nesac\nexec '{}' \"$@\"\n",
        asked.display(),
        go.display(),
        real.display()
    );
    let wrapper = bin.join("git");
    std::fs::write(&wrapper, script).expect("wrapper");
    let mode = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(&wrapper, mode).expect("chmod");
    let dirs = std::iter::once(bin).chain(std::env::split_paths(&path));
    let path = std::env::join_paths(dirs).expect("PATH");
    let server =
        Server::spawn(ServeOpts::new("TCK").env("PATH", path.to_str().expect("utf8 PATH")));
    seed(&server.root);
    let port = server.port;

    let saved = std::thread::spawn(move || {
        let hash = ticket::hashes::file_hash(b"---\nx: 1\n---\n# Spaced\n");
        let body = json!({ "path": "docs/a b.md", "hash": hash, "content": "# Saved\n" });
        let route = "/api/projects/TCK/docs/file";
        request(port, "PUT", route, &[], Some(&body.to_string())).status
    });
    let slow = std::thread::spawn(move || {
        [
            "docs",
            "docs/file?path=README.md",
            "docs/comments?path=README.md",
        ]
        .map(|route| http_get(port, &format!("/api/projects/TCK/{route}")).status)
    });
    let waited = Instant::now();
    while !asked.exists() {
        assert!(waited.elapsed() < Duration::from_secs(20), "git never ran");
        std::thread::sleep(Duration::from_millis(5));
    }
    // A read and a write of the same project, with git still hanging.
    assert_eq!(http_get(port, "/api/projects/TCK/tasks").status, 200);
    create(port, "While git hangs");
    assert!(!slow.is_finished() && !saved.is_finished());
    std::fs::write(&go, "").expect("go");
    assert_eq!(slow.join().expect("slow"), [200, 200, 200]);
    assert_eq!(saved.join().expect("save"), 200);
}

#[test]
fn a_document_page_is_the_spa_whatever_its_extension() {
    let server = Server::spawn(ServeOpts::new("TCK").spa(Spa::Stub));
    let get = |path: &str| http_get(server.port, path);
    for path in [
        "/TCK/docs",
        "/TCK/docs/",
        "/TCK/docs/README.md",
        "/TCK/docs/docs/SPEC.md",
        "/TCK/docs/docs/a%20b.md",
        "/TCK/docs/x.js",
    ] {
        let reply = get(path);
        assert_eq!(reply.status, 200, "{path}");
        assert_eq!(reply.body_str(), "<html>spa</html>", "{path}");
        assert_eq!(reply.header("cache-control"), "no-cache", "{path}");
    }
    for path in [
        "/x.js",
        "/docs/a.md",
        "//docs/a.md",
        "/TCK/a.md",
        "/TCK/x/docs/a.md",
        "/TCK/t/TCK-0001.md",
    ] {
        assert_eq!(get(path).status, 404, "{path}");
    }
}
