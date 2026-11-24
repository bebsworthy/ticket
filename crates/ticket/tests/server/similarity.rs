//! TCK-1qaa: `GET …/similar?q=`, `GET`/`POST …/index`, and the server's
//! background indexing. The first part holds in every build, with no model;
//! `with_the_engine` runs a server on the committed fixture model (its
//! weights are random: ranking is pinned only where texts are identical).

use std::path::Path;

use crate::common;
use common::serve::{http_get, request, Reply, ServeOpts, Server};
use serde_json::{json, Value};

/// Why this build, on a machine with no model, answers with words.
const NO_ENGINE: &str = if cfg!(feature = "embeddings") {
    "model_missing"
} else {
    "not_compiled"
};

fn encode(text: &str) -> String {
    text.bytes().map(|byte| format!("%{byte:02X}")).collect()
}

fn ok(reply: &Reply) -> Value {
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    reply.json()["data"].clone()
}

fn similar(server: &Server, text: &str) -> Value {
    ok(&http_get(
        server.port,
        &format!("/api/projects/TCK/similar?q={}", encode(text)),
    ))
}

fn index(server: &Server) -> Value {
    ok(&http_get(server.port, "/api/projects/TCK/index"))
}

fn ids(data: &Value) -> Vec<&str> {
    data["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["id"].as_str().expect("id"))
        .collect()
}

/// `ticket task new` in the project at `root`: the id.
fn cli_ticket(server: &Server, root: &Path, title: &str) -> String {
    let out = server.world.cli(root).run(["--json", "task", "new", title]);
    out.ok().json()["data"]["ticket"]["id"]
        .as_str()
        .expect("id")
        .to_string()
}

fn new_ticket(server: &Server, title: &str) -> String {
    cli_ticket(server, &server.root, title)
}

fn describe(server: &Server, id: &str, text: &str) {
    server
        .world
        .cli(&server.root)
        .stdin(text)
        .run(["task", id, "desc", "set"])
        .ok();
}

#[test]
fn a_query_without_an_engine_answers_words_and_why() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let login = new_ticket(&server, "Login page forgets the session");
    let export = new_ticket(&server, "Export a report");
    let gone = new_ticket(&server, "Session cookie of the old login");
    describe(&server, &export, "The export ends when the session does.\n");
    server
        .world
        .cli(&server.root)
        .run(["task", &gone, "delete"])
        .ok();

    // Any word will do, stop words do not count, and what looks like query
    // syntax is text.
    let data = similar(&server, "why does the \"session\" NEAR(the login AND)");
    assert_eq!(data["engine"], "fts");
    assert_eq!(data["reason"], NO_ENGINE);
    assert_eq!(ids(&data), [login.as_str(), export.as_str()]);
    assert_eq!(data["rows"][0]["title"], "Login page forgets the session");
    assert_eq!(data["rows"][0]["status"], "backlog");
    assert!(data["rows"][0]["snippet"]
        .as_str()
        .expect("snippet")
        .contains('«'));
    assert_eq!(
        (&data["shown"], &data["total"]),
        (&json!(2), &json!(2)),
        "{data}"
    );

    let one = ok(&http_get(
        server.port,
        "/api/projects/TCK/similar?q=the+session&limit=1",
    ));
    assert_eq!(ids(&one), [login.as_str()]);
    assert_eq!((&one["shown"], &one["total"]), (&json!(1), &json!(2)));
    assert_eq!(similar(&server, "!?… --")["total"], 0);

    // The panel says why too.
    let panel = ok(&http_get(
        server.port,
        &format!("/api/projects/TCK/tasks/{login}/similar"),
    ));
    assert_eq!(panel["engine"], "fts");
    assert_eq!(panel["reason"], NO_ENGINE);
}

#[test]
fn the_index_state_says_what_this_build_has() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    new_ticket(&server, "One");
    let state = index(&server);
    if cfg!(feature = "embeddings") {
        assert_eq!(state["available"], true);
        assert_eq!(state["automatic"], true);
        assert_eq!(state["model"]["present"], false);
        assert_eq!(state["tickets"], json!({ "live": 1, "stale": 1 }));
        assert_eq!(
            state["job"],
            json!({ "state": "idle", "done": 0, "total": 0, "error": null })
        );
    } else {
        assert_eq!(
            state,
            json!({
                "available": false, "automatic": false,
                "model": null, "tickets": null, "job": null,
            })
        );
        let reply = request(server.port, "POST", "/api/projects/TCK/index", &[], None);
        assert_eq!(reply.status, 501, "{}", reply.body_str());
        assert_eq!(reply.json()["error"]["code"], "not-implemented");
    }
}

#[cfg(feature = "embeddings")]
mod with_the_engine {
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant};

    use super::*;
    use common::api::dump_db_raw;
    use common::model::{
        fixture_spec, seed_models_root, LoopbackServer, DEAD_URL_BASE, FIXTURE_DIR,
    };
    use common::sse::{barrier, SseClient, EXPECT};
    use common::World;
    use ticket::embed::model::ModelSpec;

    const GENEROUS: Duration = Duration::from_secs(60);

    /// A server on the fixture model, fetched from `url_base`.
    fn opts(world: &World, url_base: &str) -> ServeOpts {
        let pin = world.dir("pin").join("model.json");
        let spec = fixture_spec(url_base.to_string());
        std::fs::write(&pin, spec_json(&spec)).expect("pin");
        ServeOpts::new("TCK")
            .env("TICKET_TEST_EMBED_MODEL", pin.to_str().expect("utf8"))
            .models(&world.models_dir())
    }

    fn spec_json(spec: &ModelSpec) -> String {
        let files: Vec<Value> = spec
            .files
            .iter()
            .map(|file| json!({ "path": file.path, "sha256": file.sha256, "size": file.size }))
            .collect();
        json!({
            "name": spec.name, "repo": spec.repo, "revision": spec.revision,
            "license": spec.license, "url_base": spec.url_base,
            "onnx_path": spec.onnx_path, "files": files,
        })
        .to_string()
    }

    /// The same, with the model already there and nowhere to fetch it from.
    fn with_model(world: &World) -> ServeOpts {
        seed_models_root(&world.models_dir());
        opts(world, DEAD_URL_BASE)
    }

    fn build(server: &Server) -> Reply {
        request(server.port, "POST", "/api/projects/TCK/index", &[], None)
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + GENEROUS;
        while !done() {
            assert!(Instant::now() < deadline, "never: {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn until_fresh(server: &Server) {
        until("a fresh index", || index(server)["tickets"]["stale"] == 0);
    }

    fn settled(server: &Server) -> Value {
        let mut job = Value::Null;
        until("the job ends", || {
            job = index(server)["job"].clone();
            job["state"] == "idle" || job["state"] == "failed"
        });
        job
    }

    fn version(root: &Path) -> i64 {
        rusqlite::Connection::open(root.join(".ticket/ticket.db"))
            .expect("open")
            .query_row("PRAGMA user_version", (), |row| row.get(0))
            .expect("version")
    }

    /// The dump without the index tables.
    fn rest(root: &Path) -> String {
        dump_db_raw(root)
            .split("== ")
            .filter(|table| !table.starts_with("embeddings"))
            .collect()
    }

    #[test]
    fn every_served_project_is_indexed_and_found_by_meaning() {
        let world = World::new();
        let server = Server::spawn(with_model(&world).project("OTH", "other"));
        let session = new_ticket(&server, "Login page forgets the session");
        new_ticket(&server, "Export a report");
        cli_ticket(&server, &server.extra_roots[0], "Elsewhere");
        until_fresh(&server);

        let data = similar(&server, "Login page forgets the session");
        assert_eq!(data["engine"], "embeddings");
        assert_eq!(data["reason"], Value::Null);
        assert_eq!(data["rows"][0]["id"], session.as_str(), "{data}");
        assert!(data["rows"][0]["score"].as_f64().expect("score") > 0.99);
        assert_eq!(data["rows"][0]["status"], "backlog");
        assert_eq!(data["stale"], 0);
        // Not the boot project, and nobody has it open.
        until("the other project's index", || {
            let state = ok(&http_get(server.port, "/api/projects/OTH/index"));
            state["tickets"] == json!({ "live": 1, "stale": 0 })
        });

        // A write by the CLI, and a delete.
        describe(&server, &session, "Nothing to do with it any more.\n");
        until_fresh(&server);
        let data = similar(&server, "Nothing to do with it any more.");
        assert_eq!(data["rows"][0]["id"], session.as_str(), "{data}");
        server
            .world
            .cli(&server.root)
            .run(["task", &session, "delete"])
            .ok();
        let data = similar(&server, "Nothing to do with it any more.");
        assert!(!ids(&data).contains(&session.as_str()), "{data}");
    }

    #[test]
    fn indexing_writes_the_index_only_and_announces_nothing() {
        let world = World::new();
        let server = Server::spawn(with_model(&world));
        let sentinel = server.sentinel();
        let id = new_ticket(&server, "Login page forgets the session");
        until_fresh(&server);

        let mut client = SseClient::connect(server.port, &[]);
        let _ = client.next_frame(EXPECT); // hello
        describe(&server, &id, "A description to embed.\n");
        client.next_named("task", EXPECT).expect("the edit");
        let before = rest(&server.root);
        until_fresh(&server);
        assert_eq!(rest(&server.root), before, "only the index moved");
        // Past a watcher tick: the sentinel's write must not be what
        // announces the commit.
        std::thread::sleep(Duration::from_millis(600));
        let (others, _) = barrier(&mut client, &server, &sentinel);
        let names: Vec<_> = others.iter().map(|frame| frame.event.clone()).collect();
        assert!(names.is_empty(), "{names:?}");
    }

    #[test]
    fn nothing_is_fetched_until_a_build_is_asked_for() {
        let world = World::new();
        let source = LoopbackServer::serve_by_path(
            fixture_spec(String::new())
                .files
                .iter()
                .map(|file| {
                    let body = std::fs::read(Path::new(FIXTURE_DIR).join(&file.path));
                    (file.path.clone(), body.expect("fixture"))
                })
                .collect::<BTreeMap<_, _>>(),
        );
        let server = Server::spawn(opts(&world, &source.url_base()));
        let id = new_ticket(&server, "Login page forgets the session");
        assert_eq!(similar(&server, "the session")["reason"], "model_missing");
        assert_eq!(index(&server)["model"]["present"], false);
        assert!(!world.models_dir().exists());
        assert_eq!(source.hits(), 0);

        // The button.
        let state = ok(&build(&server));
        assert!(
            ["queued", "downloading", "indexing", "idle"]
                .contains(&state["job"]["state"].as_str().expect("state")),
            "{state}"
        );
        assert_eq!(settled(&server)["state"], "idle");
        let state = index(&server);
        assert_eq!(state["model"]["present"], true);
        assert_eq!(state["tickets"], json!({ "live": 1, "stale": 0 }));
        let hits = source.hits();
        assert!(hits > 0);
        let data = similar(&server, "Login page forgets the session");
        assert_eq!(data["engine"], "embeddings");
        assert_eq!(ids(&data), [id.as_str()]);

        // Again: nothing left to do, and nothing to fetch.
        assert_eq!(build(&server).status, 200);
        assert_eq!(settled(&server)["state"], "idle");
        assert_eq!(source.hits(), hits);
    }

    #[test]
    fn a_wrong_model_file_fails_the_build_and_the_next_one_starts_over() {
        let world = World::new();
        let source =
            LoopbackServer::serve_by_path(BTreeMap::from([("*".into(), b"not it".to_vec())]));
        let server = Server::spawn(opts(&world, &source.url_base()));
        new_ticket(&server, "Login page forgets the session");
        assert_eq!(build(&server).status, 200);
        let job = settled(&server);
        assert_eq!(job["state"], "failed", "{job}");
        assert!(job["error"].as_str().expect("error").len() > 10, "{job}");
        assert_eq!(index(&server)["model"]["present"], false);
        assert_eq!(similar(&server, "the session")["reason"], "model_missing");

        seed_models_root(&world.models_dir());
        assert_eq!(build(&server).status, 200);
        assert_eq!(settled(&server)["state"], "idle");
        assert_eq!(similar(&server, "the session")["engine"], "embeddings");
    }

    /// A damaged model answers with words, and the button repairs it.
    #[test]
    fn a_damaged_model_is_repaired_by_a_build() {
        let world = World::new();
        let source = LoopbackServer::serve_by_path(
            fixture_spec(String::new())
                .files
                .iter()
                .map(|file| {
                    let body = std::fs::read(Path::new(FIXTURE_DIR).join(&file.path));
                    (file.path.clone(), body.expect("fixture"))
                })
                .collect::<BTreeMap<_, _>>(),
        );
        seed_models_root(&world.models_dir());
        let mut server = Server::spawn(opts(&world, &source.url_base()));
        new_ticket(&server, "Login page forgets the session");
        until_fresh(&server);
        let spec = fixture_spec(String::new());
        let onnx = spec.cache_dir(&world.models_dir()).join(&spec.onnx_path);
        std::fs::write(&onnx, b"broken").expect("damage");
        server.restart();
        assert_eq!(similar(&server, "the session")["reason"], "engine_failed");
        assert_eq!(source.hits(), 0);
        assert_eq!(build(&server).status, 200);
        assert_eq!(settled(&server)["state"], "idle");
        assert_eq!(similar(&server, "the session")["engine"], "embeddings");
    }

    #[test]
    fn opted_out_the_index_waits_for_the_button() {
        let world = World::new();
        let server = Server::spawn(with_model(&world).env("TICKET_AUTO_INDEX", "off"));
        let id = new_ticket(&server, "Login page forgets the session");
        assert_eq!(index(&server)["automatic"], false);
        assert_eq!(similar(&server, "the session")["reason"], "index_missing");
        assert_eq!(build(&server).status, 200);
        assert_eq!(settled(&server)["state"], "idle");
        describe(&server, &id, "Moved on.\n");
        let data = similar(&server, "Login page forgets the session");
        assert_eq!(data["engine"], "embeddings");
        assert_eq!(data["stale"], 1);

        // That nothing runs on its own is the engine's unit test; a value
        // that is not `off` is refused at the start.
        let out = world.cli(world.root()).env("TICKET_AUTO_INDEX", "no").run([
            "serve",
            "--no-open",
            "--port",
            "0",
        ]);
        out.code(1);
        assert!(out.stderr.contains("TICKET_AUTO_INDEX"), "{}", out.stderr);
    }

    #[test]
    fn a_project_of_another_schema_is_left_alone() {
        let world = World::new();
        let mut server = Server::spawn(with_model(&world).project("OLD", "old"));
        new_ticket(&server, "One");
        cli_ticket(&server, &server.extra_roots[0], "Two");
        until_fresh(&server);
        server.sigterm();
        server.wait_within(GENEROUS);
        let old = server.extra_roots[0].clone();
        // The last connection to close takes the WAL with it.
        drop(ticket::store::Store::open(&old).expect("open"));
        common::rebuild_at_version(&old, 24);
        server.restart();
        new_ticket(&server, "Three");
        until_fresh(&server);
        assert_eq!(version(&old), 24);
    }
}
