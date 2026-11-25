//! The sync routes: GET purity (a GET never imports/adopts/resolves),
//! the exit-2→409 contract with TCK-0018's byte-pinned resolve commands,
//! POST resolution by path, duplicate id dirs, and the unadopted-backlog
//! write refusal.

use crate::common;
use common::api::{api_server, dump_db, dump_mirror_tree};
use common::learn::{create, create_in, error_code, ok, r, request, run_cli, status};
use serde_json::{json, Value};

#[test]
fn sync_get_is_pure_and_reports_conflicts_with_resolve_commands() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Sync purity");
    ok(
        port,
        "PUT",
        &r("/api/projects/TCK/tasks/TCK-0001/spec"),
        Some(r#"{"content":"Original line.\n"}"#),
    );

    // A hand edit creates importable drift (the DB side has not moved).
    let spec_path = server
        .root
        .join(r("docs/tasks/TCK-0001-Sync_purity/spec.md"));
    let hand_edit = "Original line.\nhand edit line\n";
    std::fs::write(&spec_path, hand_edit).expect("hand edit");

    // GET: needs-attention 409, ok:true, conflicts with the byte-pinned
    // commands, and — purity — no imports, unchanged world.
    let first = request(port, "GET", "/api/projects/TCK/sync", &[], None);
    assert_eq!(first.status, 409, "{}", first.body_str());
    let data = &first.json()["data"];
    assert_eq!(data["counts"]["conflicts"], json!(1));
    assert_eq!(data["imports"], json!([])); // a GET never imports
    let record = &data["conflicts"][0];
    assert!(
        record["path"].as_str().expect("path").ends_with("/spec.md"),
        "{}",
        record
    );
    let path = record["path"].as_str().expect("path").to_string();
    assert_eq!(
        record["commands"]["keep_file"],
        json!(format!("ticket sync --keep-file {path}"))
    );
    assert_eq!(
        record["commands"]["keep_db"],
        json!(&r("ticket sync --keep-db  TCK-0001:spec.md")) // two spaces, byte-pinned
    );

    // Purity proof: a second GET reports byte-identically and the world
    // (db + mirror tree + the hand-edited file) is unchanged.
    let before_db = dump_db(&server.root);
    let before_tree = dump_mirror_tree(&server.root.join("docs/tasks"));
    let second = request(port, "GET", "/api/projects/TCK/sync", &[], None);
    assert_eq!(
        second.body, first.body,
        "GET /api/projects/TCK/sync mutated the world"
    );
    assert_eq!(before_db, dump_db(&server.root));
    assert_eq!(
        before_tree,
        dump_mirror_tree(&server.root.join("docs/tasks"))
    );
    assert_eq!(
        std::fs::read_to_string(&spec_path).expect("hand edit intact"),
        hand_edit
    );

    // POST /api/projects/TCK/sync (empty body) runs the auto-import pass: 200, the
    // hand edit imported, the audit clean afterwards.
    let run = request(port, "POST", "/api/projects/TCK/sync", &[], Some("{}"));
    assert_eq!(run.status, 200, "{}", run.body_str());
    let data = run.json()["data"].clone();
    assert_eq!(data["imports"].as_array().expect("imports").len(), 1);
    assert_eq!(data["counts"]["conflicts"], json!(0));
    let after = request(port, "GET", "/api/projects/TCK/sync", &[], None);
    assert_eq!(after.status, 200, "{}", after.body_str());
}

#[test]
fn sync_post_resolves_both_sides_conflicts_by_path() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Resolve me");
    ok(
        port,
        "PUT",
        &r("/api/projects/TCK/tasks/TCK-0001/spec"),
        Some(r#"{"content":"Base line.\n"}"#),
    );

    // Both sides changed — the CONVENTIONS shape: sequential API/CLI use
    // always converges (every mutating core imports first), so like
    // `tests/cli/resolve.rs` the fixture moves the DB side with a direct
    // SQL write outside the import pass.
    let spec_path = server
        .root
        .join(r("docs/tasks/TCK-0001-Resolve_me/spec.md"));
    std::fs::write(&spec_path, "Base line.\nhand edit\n").expect("hand edit");
    rusqlite::Connection::open(server.root.join(".ticket/ticket.db"))
        .expect("open db")
        .execute(
            "UPDATE tickets SET release = 9, modified_at = '2026-08-24T10:00:00Z', \
             revision = 'ffffffffffffffff' WHERE id = ?1",
            [r("TCK-0001")],
        )
        .expect("move the db side");

    // Exit-2 semantics on a MUTATION: the PATCH commits (new title) but
    // the un-importable drift rides a 409 ok:true envelope.
    let mutated = request(
        port,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0001"),
        &[],
        Some(r#"{"title":"Resolve me moved"}"#),
    );
    assert_eq!(mutated.status, 409, "{}", mutated.body_str());
    let data = &mutated.json()["data"];
    assert_eq!(data["ticket"]["title"], json!("Resolve me moved"));
    assert!(
        data["warnings"].as_array().expect("warnings").len() == 1,
        "{}",
        data
    );

    // The audit still reports it (not importable — both sides moved).
    let audit = request(port, "GET", "/api/projects/TCK/sync", &[], None);
    assert_eq!(audit.status, 409);
    let record = &audit.json()["data"]["conflicts"][0];
    let path = record["path"].as_str().expect("path").to_string();

    // Same path in both flags → the CLI's Invalid refusal (path still a
    // live conflict, so the overlap rule is what fires).
    let both = request(
        port,
        "POST",
        "/api/projects/TCK/sync",
        &[],
        Some(&format!(
            r#"{{"keep_file":["{path}"],"keep_db":["{path}"]}}"#
        )),
    );
    assert_eq!(both.status, 422, "{}", both.body_str());

    // POST resolution: the exact-path keep_file form imports the file.
    let body = format!(r#"{{"keep_file":["{path}"]}}"#);
    let resolved = request(port, "POST", "/api/projects/TCK/sync", &[], Some(&body));
    assert_eq!(resolved.status, 200, "{}", resolved.body_str());
    let data = resolved.json()["data"].clone();
    assert_eq!(data["counts"]["conflicts"], json!(0));
    assert_eq!(data["resolutions"]["kept_file"], json!([path]));
    let clean = request(port, "GET", "/api/projects/TCK/sync", &[], None);
    assert_eq!(clean.status, 200);

    // Unknown spec → the shared NotFound message, 404.
    let missing = request(
        port,
        "POST",
        "/api/projects/TCK/sync",
        &[],
        Some(r#"{"keep_file":["docs/tasks/nope.md"]}"#),
    );
    assert_eq!(missing.status, 404, "{}", missing.body_str());
    assert!(missing.json()["error"]["message"]
        .as_str()
        .expect("message")
        .contains("no current conflict matches"));
}

/// TCK-0020 Run 3 (MEDIUM finding): the `GET /api/projects/TCK/sync` conflict REASONS.
/// Importable-but-not-imported drift (the GET-purity case) carries the
/// LOGGED pointer at the POST surface; a true both-sides conflict carries
/// the SAME reason `ticket sync --json` emits on the same world — byte
/// for byte, from the shared import decision, never a second string.
#[test]
fn sync_get_conflict_reasons_name_post_and_match_the_cli_report() {
    let server = api_server("TCK");
    let port = server.port;

    // (a) Importable drift: clean DB, hand-edited spec.md on disk.
    create(port, "Importable drift");
    ok(
        port,
        "PUT",
        &r("/api/projects/TCK/tasks/TCK-0001/spec"),
        Some(r#"{"content":"Original line.\n"}"#),
    );
    let spec = server
        .root
        .join(r("docs/tasks/TCK-0001-Importable_Drift/spec.md"));
    std::fs::write(&spec, "Original line.\nhand edit line\n").expect("hand edit");
    let audit = request(port, "GET", "/api/projects/TCK/sync", &[], None);
    assert_eq!(audit.status, 409, "{}", audit.body_str());
    let record = &audit.json()["data"]["conflicts"][0];
    assert!(
        record["path"]
            .as_str()
            .expect("path")
            .ends_with(&r("/TCK-0001-Importable_Drift/spec.md")),
        "{}",
        record
    );
    assert_eq!(
        record["reason"],
        json!(
            "hand edit not imported yet — a mutating pass (ticket sync, or POST /api/projects/{CODE}/sync) \
             imports it"
        ),
        "{}",
        record
    );

    // (b) Both sides changed: the CONVENTIONS fixture — a hand edit plus a
    // direct SQL move of the DB side (sequential API/CLI use always
    // converges, so the drift guard cannot produce this alone).
    create(port, "Both sides");
    ok(
        port,
        "PUT",
        &r("/api/projects/TCK/tasks/TCK-0002/spec"),
        Some(r#"{"content":"Base line.\n"}"#),
    );
    let spec = server
        .root
        .join(r("docs/tasks/TCK-0002-Both_Sides/spec.md"));
    std::fs::write(&spec, "Base line.\nhand edit\n").expect("hand edit");
    rusqlite::Connection::open(server.root.join(".ticket/ticket.db"))
        .expect("open db")
        .execute(
            "UPDATE tickets SET release = 9, modified_at = '2026-08-24T10:00:00Z', \
             revision = 'ffffffffffffffff' WHERE id = ?1",
            [r("TCK-0002")],
        )
        .expect("move the db side");

    let audit = request(port, "GET", "/api/projects/TCK/sync", &[], None);
    assert_eq!(audit.status, 409, "{}", audit.body_str());
    let record = audit.json()["data"]["conflicts"]
        .as_array()
        .expect("conflicts")
        .iter()
        .find(|record| {
            record["path"]
                .as_str()
                .expect("path")
                .ends_with(&r("/TCK-0002-Both_Sides/spec.md"))
        })
        .expect("both-sides record")
        .clone();
    assert!(
        record["reason"]
            .as_str()
            .expect("reason")
            .contains("both sides changed"),
        "{}",
        record
    );

    // The CLI's own report on the SAME world: `ticket sync --json` cannot
    // import the both-sides file (exit 2), so the world stands and its
    // reason must equal the GET reason byte-for-byte.
    let cli = run_cli(&server.world, &server.root, ["sync", "--json"], None);
    assert_eq!(
        cli.status.code(),
        Some(2),
        "cli sync --json:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&cli.stdout),
        String::from_utf8_lossy(&cli.stderr),
    );
    let cli_envelope: Value = serde_json::from_slice(&cli.stdout).expect("cli sync envelope");
    let cli_record = cli_envelope["data"]["conflicts"]
        .as_array()
        .expect("cli conflicts")
        .iter()
        .find(|record| {
            record["path"]
                .as_str()
                .expect("path")
                .ends_with(&r("/TCK-0002-Both_Sides/spec.md"))
        })
        .expect("cli both-sides record");
    assert_eq!(
        cli_record["reason"], record["reason"],
        "GET and CLI reasons diverged on the same world"
    );
    assert_eq!(cli_record["path"], record["path"]);
    assert_eq!(cli_record["db_rev"], record["db_rev"]);
}

/// TCK-0103 over the API (the server shares the cores): two directories
/// carrying one id — KITE-0004-FromA (registered) plus a merged-in
/// KITE-0004-FromB — never panic and never pick. A PATCH commits but its
/// mirror side rides the 409 ok:true warnings channel with both dirs
/// untouched; GET /api/projects/TCK/sync reports the duplicate records; POST /api/projects/TCK/sync
/// aimed at a duplicate path refuses with a Conflict (409 ok:false) and
/// the manual fix; asset bytes refuse the same way.
#[test]
fn duplicate_id_dirs_conflict_over_the_api_without_a_pick() {
    let server = api_server("KITE");
    let port = server.port;
    for title in ["Alpha", "Beta", "Gamma", "FromA"] {
        create_in(port, "KITE", title);
    }
    let task_dir = server.root.join("docs/tasks");
    let dir_a = task_dir.join(r("KITE-0004-FromA"));
    let dir_b = task_dir.join(r("KITE-0004-FromB"));
    std::fs::create_dir_all(&dir_b).expect("mkdir FromB");
    for name in ["ticket.md", "spec.md", "questions.md"] {
        let text = std::fs::read_to_string(dir_a.join(name)).expect("generated bytes");
        std::fs::write(
            dir_b.join(name),
            text.replacen("title: FromA", "title: FromB", 1),
        )
        .expect("write FromB");
    }
    // TCK-0132: the theme registry mirror (`_themes/`, written by the
    // first sync) is not part of either ticket directory.
    let tree = || {
        let dump = dump_mirror_tree(&task_dir);
        match dump.find("== _themes/") {
            Some(at) => dump[..at].to_string(),
            None => dump,
        }
    };
    let before = tree();

    let patched = request(
        port,
        "PATCH",
        &r("/api/projects/KITE/tasks/KITE-0004"),
        &[],
        Some(r#"{"title":"Renamed over the api"}"#),
    );
    assert_eq!(patched.status, 409, "{}", patched.body_str());
    let data = &patched.json()["data"];
    assert_eq!(data["ticket"]["title"], json!("Renamed over the api"));
    let warnings = data["warnings"].as_array().expect("warnings");
    assert_eq!(warnings.len(), 2, "{data}");
    assert!(warnings.iter().all(|w| w
        .as_str()
        .expect("warning")
        .contains(&r("duplicate id: KITE-0004 is carried by 2 directories"))));
    assert!(!task_dir.join(r("KITE-0004-Renamed_over_the_api")).exists());

    let audit = request(port, "GET", "/api/projects/KITE/sync", &[], None);
    assert_eq!(audit.status, 409, "{}", audit.body_str());
    let data = &audit.json()["data"];
    assert_eq!(data["counts"]["conflicts"], json!(1));
    let conflicts = data["conflicts"].as_array().expect("conflicts");
    assert_eq!(conflicts.len(), 2, "{data}");
    assert_eq!(
        conflicts[0]["path"],
        json!(&r("docs/tasks/KITE-0004-FromA"))
    );
    assert_eq!(
        conflicts[1]["path"],
        json!(&r("docs/tasks/KITE-0004-FromB"))
    );
    assert_eq!(
        conflicts[0]["duplicate"]["registered"],
        json!(&r("docs/tasks/KITE-0004-FromA"))
    );
    // TCK-0128: the free id is a fresh random draw, not counter + 1.
    let move_cmd = conflicts[1]["commands"]["move"]
        .as_str()
        .expect("move")
        .to_string();
    let prefix = r("mv docs/tasks/KITE-0004-FromB docs/tasks/");
    let target = move_cmd
        .strip_prefix(&prefix)
        .and_then(|rest| rest.strip_suffix("-FromB"))
        .unwrap_or_else(|| panic!("{move_cmd}"));
    assert!(common::ids::is_hash("KITE", target), "{move_cmd}");
    assert_ne!(target, r("KITE-0004"));

    let refused = request(
        port,
        "POST",
        "/api/projects/KITE/sync",
        &[],
        Some(&r(
            r#"{"keep_db":["docs/tasks/KITE-0004-FromB/ticket.md"]}"#,
        )),
    );
    assert_eq!(refused.status, 409, "{}", refused.body_str());
    let body = refused.json();
    assert_eq!(body["ok"], json!(false));
    assert!(body["error"]["message"]
        .as_str()
        .expect("message")
        .contains(&r("mv docs/tasks/KITE-0004-FromB docs/tasks/KITE-")));

    let ran = request(port, "POST", "/api/projects/KITE/sync", &[], Some("{}"));
    assert_eq!(ran.status, 409, "{}", ran.body_str());
    assert_eq!(ran.json()["data"]["adoptions"], json!([]));
    assert_eq!(before, tree(), "neither directory was touched");
}

/// TCK-gchx: a project whose database was never reconciled with a task
/// dir holding unadopted ticket directories refuses every write — 409
/// `ok:false` `conflict` naming `ticket sync`, nothing written — exactly
/// like the CLI's exit 2 on the same world. `POST /api/projects/TCK/sync` adopts and
/// bootstraps; writes go through afterwards.
#[test]
fn writes_over_an_unadopted_backlog_refuse_until_sync() {
    let server = api_server("TCK");
    let port = server.port;

    // A committed ticket directory the server's (empty) database never saw
    // — the fresh-clone shape: made in a scratch project, copied over.
    let scratch_world = common::World::new();
    let scratch = scratch_world.dir("scratch");
    let init = common::api::run_cli(&scratch_world, &scratch, ["init", "TCK"], None);
    assert!(init.status.success(), "{init:?}");
    let made = common::api::run_cli(&scratch_world, &scratch, ["task", "new", "Planted"], None);
    assert!(made.status.success(), "{made:?}");
    let planted = std::fs::read_dir(scratch.join("docs/tasks"))
        .unwrap()
        .flatten()
        .find(|entry| entry.path().is_dir() && entry.file_name() != "_templates")
        .unwrap();
    let target = server.root.join("docs/tasks").join(planted.file_name());
    std::fs::create_dir_all(&target).unwrap();
    for file in std::fs::read_dir(planted.path()).unwrap().flatten() {
        std::fs::copy(file.path(), target.join(file.file_name())).unwrap();
    }

    let message = "1 ticket directory in docs/tasks is not in the database — run `ticket sync` \
                   to adopt it before writing";
    let before_db = dump_db(&server.root);
    let (code, body) = status(
        port,
        "POST",
        "/api/projects/TCK/tasks",
        Some(r#"{"title":"Refused"}"#),
    );
    assert_eq!(code, 409, "{body}");
    assert_eq!(body["ok"], json!(false), "{body}");
    assert_eq!(error_code(&body), "conflict");
    assert_eq!(body["error"]["message"], json!(message), "{body}");
    assert_eq!(body["error"]["details"]["unadopted"], json!(1), "{body}");
    assert_eq!(before_db, dump_db(&server.root), "nothing written");
    assert_eq!(
        std::fs::read_dir(server.root.join("docs/tasks"))
            .unwrap()
            .flatten()
            .filter(|entry| entry.path().is_dir() && entry.file_name() != "_templates")
            .count(),
        1
    );

    // CLI parity: the same refusal, exit 2.
    let cli = common::api::run_cli(
        &server.world,
        &server.root,
        ["task", "new", "Refused"],
        None,
    );
    assert_eq!(cli.status.code(), Some(2), "{cli:?}");
    assert!(
        String::from_utf8_lossy(&cli.stderr).contains(message),
        "{cli:?}"
    );

    // POST /api/projects/TCK/sync adopts and bootstraps; writes go through.
    let run = request(port, "POST", "/api/projects/TCK/sync", &[], Some("{}"));
    assert_eq!(run.status, 200, "{}", run.body_str());
    create(port, "Accepted");
    let listed = ok(port, "GET", "/api/projects/TCK/tasks", None);
    assert_eq!(listed["rows"].as_array().unwrap().len(), 2, "{listed}");
}
