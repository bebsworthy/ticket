//! Feature-on tests for the embedding index (TCK-0029). The whole file
//! compiles away without `--features embeddings` (`cargo test` default
//! runs an empty crate here) — the default-build behavior is tested in
//! tests/index_cli.rs.
//!
//! Everything runs OFFLINE against the committed
//! `tests/fixtures/embedding/tiny-random-BertModel` fixture (the
//! ~0.5 MB random-weight BERT: dim 32, bit-identical repeats, no
//! license tag — HF-internal test artifact, on record in the ADR). The
//! fixture is sha256-pinned below; a re-export at the HF repo fails this
//! suite loudly instead of silently changing vectors.
//!
//! Network-shaped tests use a loopback HTTP server (std only — no new
//! dev-dependencies) or a deliberately DEAD local URL: any request to a
//! dead port fails hard, so "build succeeded with a dead URL base"
//! PROVES the cached path never opened a socket.

#![cfg(feature = "embeddings")]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ticket::embed::commands::{index_build_with, index_status_with};
use ticket::embed::model::{ensure_model, production_model, ModelSpec};
use ticket::embed::runner::Embedder;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::resolve_with;
use ticket::project::resolution::ResolvedProject;
use ticket::store::{NewTicket, TicketFilter};

mod common;

// --- fixture pin + spec --------------------------------------------------------

/// Committed fixture location (checked in — the 23 MB production model
/// is NEVER committed; only this ~0.5 MB test artifact is).
const FIXTURE_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/embedding/tiny-random-BertModel"
);

/// The fixture's pinned sha256s (measured at fetch; hf-internal-testing/
/// tiny-random-BertModel @ fc08ad9cc33be9aef4f55cc80e16ef5ae3d5981c).
const FIXTURE_ONNX_SHA: &str = "ebc3af0117e7fcc734a5c8b951d8b711dda1e21baaa3052daeddfbc15401bc77";
const FIXTURE_TOKENIZER_SHA: &str =
    "912299631520e23e3df042e4a892221dcd5500d21f9bb89e692ef55be381a64b";
const FIXTURE_CONFIG_SHA: &str = "8feeb7fe8bdbc49754e178ae88da4a3f065c53a282a0398e2e384e230872faef";
const FIXTURE_SPECIAL_SHA: &str =
    "b6d346be366a7d1d48332dbc9fdf3bf8960b5d879522b7799ddba59e76237ee3";
const FIXTURE_TOKENIZER_CONFIG_SHA: &str =
    "a5fe72be56a610b594743ae8452325de1267a62e1e856da901792163147f6893";

/// The fixture [`ModelSpec`] — the SAME loader path as production, over
/// the committed files, with an injectable URL base (a dead port for
/// offline runs, a loopback server for download tests).
fn fixture_spec(url_base: String) -> ModelSpec {
    let files = |sha_onnx: &str| {
        vec![
            ticket::embed::model::ModelFile {
                path: "onnx/model.onnx".to_string(),
                sha256: sha_onnx.to_string(),
                size: 449_599,
            },
            ticket::embed::model::ModelFile {
                path: "tokenizer.json".to_string(),
                sha256: FIXTURE_TOKENIZER_SHA.to_string(),
                size: 23_061,
            },
            ticket::embed::model::ModelFile {
                path: "config.json".to_string(),
                sha256: FIXTURE_CONFIG_SHA.to_string(),
                size: 631,
            },
            ticket::embed::model::ModelFile {
                path: "special_tokens_map.json".to_string(),
                sha256: FIXTURE_SPECIAL_SHA.to_string(),
                size: 125,
            },
            ticket::embed::model::ModelFile {
                path: "tokenizer_config.json".to_string(),
                sha256: FIXTURE_TOKENIZER_CONFIG_SHA.to_string(),
                size: 409,
            },
        ]
    };
    ModelSpec {
        name: "tiny-random-BertModel".to_string(),
        repo: "hf-internal-testing/tiny-random-BertModel".to_string(),
        revision: "fc08ad9cc33be9aef4f55cc80e16ef5ae3d5981c".to_string(),
        license: "(no tag — HF-internal random-weight test artifact)".to_string(),
        url_base,
        onnx_path: "onnx/model.onnx".to_string(),
        files: files(FIXTURE_ONNX_SHA),
    }
}

/// A URL base that is guaranteed dead on loopback: any request attempt
/// fails, so success with this base proves zero network use.
const DEAD_URL_BASE: &str = "http://127.0.0.1:1/";

fn sha256_of(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).expect("fixture file readable");
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Seed a models root with the committed fixture laid out as the cache
/// expects (`<root>/<name>-<rev>/…`).
fn seed_models_root(root: &Path) {
    let spec = fixture_spec(DEAD_URL_BASE.to_string());
    let dir = spec.cache_dir(root);
    for file in &spec.files {
        let target = dir.join(&file.path);
        std::fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
        std::fs::copy(Path::new(FIXTURE_DIR).join(&file.path), &target).expect("seed fixture file");
    }
}

// --- project helpers -----------------------------------------------------------

/// A temp HOME + registry + initialized project (the injectable seam
/// `tests/common` uses; no process-env mutation).
struct Sandbox {
    _home: tempfile::TempDir,
    _project: tempfile::TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
}

fn sandbox(shortcode: &str) -> Sandbox {
    let home = tempfile::tempdir().expect("home tempdir");
    let project = tempfile::tempdir().expect("project tempdir");
    let project_path = project.path().to_path_buf();
    let registry_path = home.path().join("registry").join("projects.toml");
    let mut registry = Registry::at(&registry_path).expect("registry create");
    init_with(
        shortcode,
        Some(project_path.to_str().expect("utf8 path")),
        None,
        false,
        home.path(),
        &std::env::temp_dir(),
        &mut registry,
    )
    .expect("init");
    Sandbox {
        _home: home,
        _project: project,
        registry_path,
        project_path,
    }
}

impl Sandbox {
    fn resolved(&self) -> ResolvedProject {
        let registry = Registry::at(&self.registry_path).expect("registry load");
        resolve_with(None, &self.project_path, &registry).expect("resolve")
    }
}

/// One dumped chunk row: (source, chunk_idx, text, text_hash, vec bytes).
type DumpedRow = (String, i64, String, String, Vec<u8>);

/// Every stored chunk row grouped by ticket — the byte-level dump the
/// incremental-equivalence assertions compare.
fn rows_by_ticket(resolved: &ResolvedProject) -> BTreeMap<String, Vec<DumpedRow>> {
    let mut map = BTreeMap::new();
    for row in resolved.store.embedding_rows().expect("rows") {
        map.entry(row.ticket.clone())
            .or_insert_with(Vec::new)
            .push((row.source, row.chunk_idx, row.text, row.text_hash, row.vec));
    }
    map
}

/// Snapshot of everything `index build` must NEVER touch (GATE-3): the
/// ticket rows it must not churn, the mirror bookkeeping it must not
/// create, and the mirror files it must not write.
struct Untouchables {
    tickets: BTreeMap<String, (String, String)>, // id -> (revision, modified_at)
    mirror_state: BTreeMap<String, String>,      // path -> hash
    files: BTreeMap<PathBuf, Vec<u8>>,           // task dir file -> bytes
}

fn snapshot_untouchables(resolved: &ResolvedProject) -> Untouchables {
    let conn = resolved.store.conn();
    let mut tickets = BTreeMap::new();
    let mut stmt = conn
        .prepare("SELECT id, revision, modified_at FROM tickets ORDER BY id")
        .expect("prepare");
    let rows = stmt
        .query_map((), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .expect("query")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("rows");
    for (id, revision, modified_at) in rows {
        tickets.insert(id, (revision, modified_at));
    }
    let mut mirror_state = BTreeMap::new();
    let mut stmt = conn
        .prepare("SELECT path, hash FROM mirror_state ORDER BY path")
        .expect("prepare");
    let rows = stmt
        .query_map((), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .expect("query")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("rows");
    for (path, hash) in rows {
        mirror_state.insert(path, hash);
    }
    let mut files = BTreeMap::new();
    let mut stack = vec![resolved.task_dir.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("task dir readable") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.insert(path.clone(), std::fs::read(&path).expect("file readable"));
            }
        }
    }
    Untouchables {
        tickets,
        mirror_state,
        files,
    }
}

// --- the loopback HTTP server (std only) ---------------------------------------

struct LoopbackServer {
    addr: SocketAddr,
    hits: Arc<AtomicUsize>,
}

impl LoopbackServer {
    /// Serve per-path bodies; the `"*"` entry is the fallback for any
    /// other path. The request line's path (minus the leading `/`) picks
    /// the body, so one server can serve a whole model directory.
    fn serve_by_path(bodies: BTreeMap<String, Vec<u8>>) -> LoopbackServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let addr = listener.local_addr().expect("local addr");
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        // One poller thread: accepts while the test lives. Leaks by
        // design (dies with the test process).
        std::thread::spawn(move || loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    // macOS: accepted sockets inherit the listener's
                    // O_NONBLOCK — switch back, or the 64 KiB write loop
                    // hits WouldBlock mid-body and "peer disconnects".
                    let _ = stream.set_nonblocking(false);
                    let hits = Arc::clone(&counter);
                    let bodies = bodies.clone();
                    std::thread::spawn(move || {
                        hits.fetch_add(1, Ordering::SeqCst);
                        let mut stream = stream;
                        let mut head = Vec::new();
                        let mut buffer = [0u8; 8192];
                        // Drain the request head (up to the blank line).
                        loop {
                            match stream.read(&mut buffer) {
                                Ok(0) | Err(_) => return,
                                Ok(n) => {
                                    head.extend_from_slice(&buffer[..n]);
                                    if String::from_utf8_lossy(&head).contains("\r\n\r\n") {
                                        break;
                                    }
                                }
                            }
                        }
                        let request = String::from_utf8_lossy(&head).to_string();
                        let path = request
                            .split_whitespace()
                            .nth(1)
                            .unwrap_or("/")
                            .trim_start_matches('/')
                            .to_string();
                        let body = bodies
                            .get(&path)
                            .or_else(|| bodies.get("*"))
                            .expect("a body for the path");
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(response.as_bytes());
                        let _ = stream.write_all(body);
                        let _ = stream.flush();
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                    });
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(_) => return,
            }
        });
        LoopbackServer { addr, hits }
    }

    fn url_base(&self) -> String {
        format!("http://{}/", self.addr)
    }

    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

// --- fixture integrity ---------------------------------------------------------

#[test]
fn committed_fixture_files_match_their_pins() {
    let spec = fixture_spec(DEAD_URL_BASE.to_string());
    for file in &spec.files {
        let digest = sha256_of(&Path::new(FIXTURE_DIR).join(&file.path));
        assert_eq!(
            digest, file.sha256,
            "committed fixture {} drifted from its pin — re-pin deliberately \
             (changes every fixture vector)",
            file.path
        );
    }
}

// --- end-to-end: build, incremental, mutate, staleness -------------------------

#[test]
fn e2e_build_status_mutate_rebuild_and_untouchables() {
    let models = tempfile::tempdir().expect("models tempdir");
    seed_models_root(models.path());
    let spec = fixture_spec(DEAD_URL_BASE.to_string()); // offline: dead URL
    let sb = sandbox("EMB");
    let resolved = sb.resolved();
    let store = &resolved.store;
    store
        .create_ticket(
            "EMB",
            NewTicket {
                title: "Fix the login bug".to_string(),
                status: ticket::model::TicketStatus::Todo,
                theme: None,
                release: Some(1),
                priority: ticket::model::Priority::None_,
            },
        )
        .expect("ticket 1");
    store
        .create_ticket(
            "EMB",
            NewTicket {
                title: "Cook pasta".to_string(),
                status: ticket::model::TicketStatus::Todo,
                theme: None,
                release: None,
                priority: ticket::model::Priority::None_,
            },
        )
        .expect("ticket 2");
    store
        .set_ticket_content(
            "EMB-0001",
            ticket::store::ContentTarget::Desc,
            "Login fails on Safari.\n\n## Steps\n\n1. open the page\n2. click login\n",
        )
        .expect("desc");

    // Status BEFORE any build: no model state, no tables yet, zeros.
    let status = index_status_with(&resolved, &spec, models.path()).expect("status");
    assert_eq!(status.data["chunks"]["total"], serde_json::json!(0));
    assert_eq!(status.data["model"]["present"], serde_json::json!(true));
    assert_eq!(status.data["tickets"]["stale"], serde_json::json!(2));
    assert_eq!(status.data["dims"], serde_json::Value::Null);

    let before = snapshot_untouchables(&resolved);
    let build = index_build_with(&resolved, &spec, models.path(), false, false).expect("build 1");
    // Offline + dead URL base: the build never fetched (any request to
    // 127.0.0.1:1 fails hard).
    assert_eq!(build.data["build"]["downloaded"], serde_json::json!(false));
    assert_eq!(build.data["build"]["tickets"], serde_json::json!(2));
    // Title always a chunk; desc per TCK-0074: "Login fails on Safari."
    // (heading-less section) then the `## Steps` heading glued to its
    // first body paragraph.
    assert_eq!(build.data["build"]["chunks"], serde_json::json!(4));
    assert_eq!(build.data["build"]["dims"], serde_json::json!(32)); // measured, not hardcoded
    assert!(build.data["build"]["elapsed_ms"]
        .as_u64()
        .is_some_and(|ms| ms > 0));

    // GATE-3: nothing outside the embeddings tables moved.
    let after = snapshot_untouchables(&resolved);
    assert_eq!(before.tickets, after.tickets, "ticket rows untouched");
    assert_eq!(
        before.mirror_state, after.mirror_state,
        "mirror_state untouched"
    );
    assert_eq!(before.files, after.files, "mirror files untouched");

    // Incremental rerun: everything up-to-date, rows byte-identical.
    let rows_before = rows_by_ticket(&resolved);
    let rebuild = index_build_with(&resolved, &spec, models.path(), false, false).expect("build 2");
    assert_eq!(rebuild.data["build"]["tickets"], serde_json::json!(0));
    assert_eq!(rebuild.data["build"]["up_to_date"], serde_json::json!(2));
    assert_eq!(rows_before, rows_by_ticket(&resolved));

    // Mutate ONE ticket: status reports exactly it stale; rebuild
    // replaces exactly its chunks (others byte-identical, vectors
    // included — the fixture is deterministic).
    store
        .set_ticket_content(
            "EMB-0001",
            ticket::store::ContentTarget::Desc,
            "Login also fails on Firefox now.\n",
        )
        .expect("mutate desc");
    let status = index_status_with(&resolved, &spec, models.path()).expect("status stale");
    assert_eq!(status.data["tickets"]["stale"], serde_json::json!(1));
    assert_eq!(
        status.data["tickets"]["stale_ids"],
        serde_json::json!(["EMB-0001"])
    );
    let rebuild = index_build_with(&resolved, &spec, models.path(), false, false).expect("build 3");
    assert_eq!(rebuild.data["build"]["tickets"], serde_json::json!(1));
    assert_eq!(rebuild.data["build"]["up_to_date"], serde_json::json!(1));
    let rows_after = rows_by_ticket(&resolved);
    assert_eq!(
        rows_after.get("EMB-0002"),
        rows_before.get("EMB-0002"),
        "the untouched ticket's chunks (vectors included) are byte-identical"
    );
    let (old, new) = (
        rows_before["EMB-0001"].clone(),
        rows_after["EMB-0001"].clone(),
    );
    assert_ne!(old, new, "the mutated ticket's chunks were replaced");
    assert!(
        new.iter()
            .any(|(_, _, text, _, _)| text.contains("Firefox")),
        "the new text is what got embedded"
    );
    let status = index_status_with(&resolved, &spec, models.path()).expect("status final");
    assert_eq!(status.data["tickets"]["stale"], serde_json::json!(0));
    assert_eq!(status.data["tickets"]["embedded"], serde_json::json!(2));
    assert_eq!(status.data["dims"], serde_json::json!(32));
}

#[test]
fn determinism_same_text_same_vector_bit_identical() {
    let models = tempfile::tempdir().expect("models tempdir");
    seed_models_root(models.path());
    let spec = fixture_spec(DEAD_URL_BASE.to_string());
    let dir = spec.cache_dir(models.path());
    let mut embedder = Embedder::load(&dir, &spec.onnx_path).expect("load");
    assert_eq!(embedder.dims, 32);
    let first = embedder
        .embed("The registry maps shortcodes to paths.")
        .expect("embed 1");
    let second = embedder
        .embed("The registry maps shortcodes to paths.")
        .expect("embed 2");
    assert_eq!(
        first, second,
        "bit-identical repeat embeds (no cross-machine assert)"
    );

    // A different text gives a different vector (the fixture is random
    // but deterministic — not a constant function).
    let other = embedder.embed("Cook the pasta al dente.").expect("embed 3");
    assert_ne!(first, other);
}

#[test]
fn soft_delete_removes_chunks_and_purge_cascades() {
    let models = tempfile::tempdir().expect("models tempdir");
    seed_models_root(models.path());
    let spec = fixture_spec(DEAD_URL_BASE.to_string());
    let sb = sandbox("DEL");
    let resolved = sb.resolved();
    let store = &resolved.store;
    for title in ["Alpha ticket", "Beta ticket"] {
        store
            .create_ticket(
                "DEL",
                NewTicket {
                    title: title.to_string(),
                    status: ticket::model::TicketStatus::Todo,
                    theme: None,
                    release: None,
                    priority: ticket::model::Priority::None_,
                },
            )
            .expect("ticket");
    }
    index_build_with(&resolved, &spec, models.path(), false, false).expect("build");
    assert_eq!(rows_by_ticket(&resolved).len(), 2);

    // Hard purge: the FK cascades the chunk rows away with the ticket —
    // no build needed.
    store.purge_ticket("DEL-0002").expect("purge");
    let rows = rows_by_ticket(&resolved);
    assert_eq!(rows.len(), 1, "purge cascaded the chunks");
    assert!(rows.contains_key("DEL-0001"));

    // Soft delete: chunks stay until the next build's orphan pass
    // removes them (status reports the orphan meanwhile).
    store.soft_delete_ticket("DEL-0001").expect("soft delete");
    let status = index_status_with(&resolved, &spec, models.path()).expect("status orphan");
    assert_eq!(status.data["tickets"]["orphaned"], serde_json::json!(1));
    let build = index_build_with(&resolved, &spec, models.path(), false, false).expect("build 2");
    assert_eq!(build.data["build"]["removed"], serde_json::json!(1));
    assert!(rows_by_ticket(&resolved).is_empty());
    let status = index_status_with(&resolved, &spec, models.path()).expect("status clean");
    assert_eq!(status.data["tickets"]["orphaned"], serde_json::json!(0));
    assert_eq!(status.data["tickets"]["live"], serde_json::json!(0));
}

#[test]
fn force_reembeds_everything_bit_identically() {
    let models = tempfile::tempdir().expect("models tempdir");
    seed_models_root(models.path());
    let spec = fixture_spec(DEAD_URL_BASE.to_string());
    let sb = sandbox("FRC");
    let resolved = sb.resolved();
    let store = &resolved.store;
    store
        .create_ticket(
            "FRC",
            NewTicket {
                title: "Force rebuild target".to_string(),
                status: ticket::model::TicketStatus::Todo,
                theme: None,
                release: None,
                priority: ticket::model::Priority::None_,
            },
        )
        .expect("ticket");
    index_build_with(&resolved, &spec, models.path(), false, false).expect("build");
    let before = rows_by_ticket(&resolved);
    let forced = index_build_with(&resolved, &spec, models.path(), true, false).expect("force");
    assert_eq!(forced.data["build"]["tickets"], serde_json::json!(1));
    assert_eq!(forced.data["build"]["up_to_date"], serde_json::json!(0));
    assert_eq!(forced.data["build"]["force"], serde_json::json!(true));
    // Same text → same vectors: the forced dump is byte-identical.
    assert_eq!(before, rows_by_ticket(&resolved));
}

#[test]
fn model_pin_bump_marks_every_stored_vector_stale() {
    let models = tempfile::tempdir().expect("models tempdir");
    seed_models_root(models.path());
    let spec = fixture_spec(DEAD_URL_BASE.to_string());
    let sb = sandbox("PIN");
    let resolved = sb.resolved();
    let store = &resolved.store;
    store
        .create_ticket(
            "PIN",
            NewTicket {
                title: "Pin bump canary".to_string(),
                status: ticket::model::TicketStatus::Todo,
                theme: None,
                release: None,
                priority: ticket::model::Priority::None_,
            },
        )
        .expect("ticket");
    index_build_with(&resolved, &spec, models.path(), false, false).expect("build");
    // Simulate a pin bump: the recorded pipeline identity no longer
    // matches the spec's (direct SQL is the established test seam for
    // out-of-band DB states).
    store
        .conn()
        .execute("UPDATE embeddings_state SET model_sha = 'deadbeef'", ())
        .expect("bump");
    let status = index_status_with(&resolved, &spec, models.path()).expect("status");
    assert_eq!(status.data["tickets"]["stale"], serde_json::json!(1));
    assert_eq!(status.data["tickets"]["embedded"], serde_json::json!(0));
    let rebuild = index_build_with(&resolved, &spec, models.path(), false, false).expect("rebuild");
    assert_eq!(rebuild.data["build"]["tickets"], serde_json::json!(1));
    let rows = store.embedding_state_rows().expect("state");
    assert_eq!(rows[0].model_sha, spec.pipeline_identity());
}

#[test]
fn pipeline_identity_is_stored_and_old_scheme_rows_reembed() {
    // TCK-0074: `embeddings_state.model_sha` carries the PIPELINE
    // identity (model sha + chunk rules), not the bare model pin. An
    // index built by the OLD scheme (bare model identity stored) must
    // re-embed on the next plain `index build` — that is how every
    // pre-upgrade index heals without --force.
    let models = tempfile::tempdir().expect("models tempdir");
    seed_models_root(models.path());
    let spec = fixture_spec(DEAD_URL_BASE.to_string());
    let sb = sandbox("PLI");
    let resolved = sb.resolved();
    let store = &resolved.store;
    store
        .create_ticket(
            "PLI",
            NewTicket {
                title: "Pipeline identity canary".to_string(),
                status: ticket::model::TicketStatus::Todo,
                theme: None,
                release: None,
                priority: ticket::model::Priority::None_,
            },
        )
        .expect("ticket");
    let build = index_build_with(&resolved, &spec, models.path(), false, false).expect("build");
    assert_eq!(build.data["build"]["tickets"], serde_json::json!(1));

    // The stored identity IS the pipeline identity, distinct from the
    // bare model identity.
    let rows = store.embedding_state_rows().expect("state");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].model_sha, spec.pipeline_identity());
    assert_ne!(rows[0].model_sha, spec.identity_sha());

    // A current-scheme row does NOT re-embed: the incremental rerun
    // skips everything.
    let rerun = index_build_with(&resolved, &spec, models.path(), false, false).expect("rerun");
    assert_eq!(rerun.data["build"]["tickets"], serde_json::json!(0));
    assert_eq!(rerun.data["build"]["up_to_date"], serde_json::json!(1));

    // Rewrite the stored sha to the OLD scheme's value (the bare ONNX
    // sha, as every pre-TCK-0074 build stored): the row is stale under
    // the pipeline identity and re-embeds on the next plain build.
    store
        .conn()
        .execute(
            "UPDATE embeddings_state SET model_sha = ?1",
            [spec.identity_sha()],
        )
        .expect("rewrite to the old scheme");
    let status = index_status_with(&resolved, &spec, models.path()).expect("status stale");
    assert_eq!(status.data["tickets"]["stale"], serde_json::json!(1));
    assert_eq!(status.data["tickets"]["embedded"], serde_json::json!(0));
    let rebuild = index_build_with(&resolved, &spec, models.path(), false, false).expect("heal");
    assert_eq!(rebuild.data["build"]["tickets"], serde_json::json!(1));
    let rows = store.embedding_state_rows().expect("state after heal");
    assert_eq!(rows[0].model_sha, spec.pipeline_identity());
}

// --- downloads: refusal, re-fetch, offline proof --------------------------------

#[test]
fn wrong_sha_download_is_refused_with_no_partial_cache() {
    let models = tempfile::tempdir().expect("models tempdir");
    // Corrupted bytes: right length, one byte flipped deep inside the
    // ONNX file; every OTHER file serves its real fixture bytes.
    let mut bodies = BTreeMap::new();
    let spec = fixture_spec(DEAD_URL_BASE.to_string());
    for file in &spec.files {
        bodies.insert(
            file.path.clone(),
            std::fs::read(Path::new(FIXTURE_DIR).join(&file.path)).expect("fixture file"),
        );
    }
    let onnx = bodies.get_mut("onnx/model.onnx").expect("onnx entry");
    let mid = onnx.len() / 2;
    onnx[mid] = onnx[mid].wrapping_add(1);
    let server = LoopbackServer::serve_by_path(bodies);
    let spec = fixture_spec(server.url_base()); // pins = the REAL shas

    let err = ensure_model(&spec, models.path(), false).expect_err("must refuse");
    assert!(
        err.message.contains("sha256"),
        "error names the mismatch: {}",
        err.message
    );
    assert!(err.message.contains("onnx/model.onnx"));
    assert!(
        err.message.contains("place the files manually"),
        "error lists the manual fallback: {}",
        err.message
    );
    let manual_dir = models.path().display().to_string();
    assert!(
        err.message.contains(&manual_dir),
        "error names the manual placement path: {}",
        err.message
    );
    // No partial download survives.
    let cache_dir = spec.cache_dir(models.path());
    assert!(
        !cache_dir.join("onnx/model.onnx").is_file(),
        "refused download left nothing behind"
    );
    assert!(server.hits() >= 1, "the server was actually used");
}

#[test]
fn missing_model_dir_status_says_missing_and_build_refetches() {
    let models = tempfile::tempdir().expect("models tempdir");
    // Serve the REAL fixture bytes, one body per pinned path; the models
    // root starts empty.
    let mut bodies = BTreeMap::new();
    let spec = fixture_spec(DEAD_URL_BASE.to_string());
    for file in &spec.files {
        bodies.insert(
            file.path.clone(),
            std::fs::read(Path::new(FIXTURE_DIR).join(&file.path)).expect("fixture file"),
        );
    }
    let server = LoopbackServer::serve_by_path(bodies);
    let spec = fixture_spec(server.url_base());
    let sb = sandbox("FET");
    let resolved = sb.resolved();
    resolved
        .store
        .create_ticket(
            "FET",
            NewTicket {
                title: "Fetch cycle".to_string(),
                status: ticket::model::TicketStatus::Todo,
                theme: None,
                release: None,
                priority: ticket::model::Priority::None_,
            },
        )
        .expect("ticket");

    let status = index_status_with(&resolved, &spec, models.path()).expect("status");
    assert_eq!(status.data["model"]["present"], serde_json::json!(false));
    assert!(status.markdown.contains("MISSING"));

    let build = index_build_with(&resolved, &spec, models.path(), false, false).expect("build");
    assert_eq!(build.data["build"]["downloaded"], serde_json::json!(true));
    assert!(server.hits() >= 1, "the model was fetched over HTTP");
    assert_eq!(build.data["build"]["tickets"], serde_json::json!(1));
    let status = index_status_with(&resolved, &spec, models.path()).expect("status 2");
    assert_eq!(status.data["model"]["present"], serde_json::json!(true));

    // Deleting the model dir → status says so, and the next build
    // re-fetches (more server hits). The INDEX itself survives.
    std::fs::remove_dir_all(spec.cache_dir(models.path())).expect("delete model dir");
    let status = index_status_with(&resolved, &spec, models.path()).expect("status 3");
    assert_eq!(status.data["model"]["present"], serde_json::json!(false));
    assert_eq!(status.data["tickets"]["embedded"], serde_json::json!(1));
    let hits_before = server.hits();
    let rebuild = index_build_with(&resolved, &spec, models.path(), false, false).expect("rebuild");
    assert_eq!(rebuild.data["build"]["downloaded"], serde_json::json!(true));
    assert!(server.hits() > hits_before, "build re-fetched the model");
}

#[test]
fn dead_url_base_with_populated_cache_proves_zero_network() {
    // Control case first: dead URL + EMPTY cache MUST fail — the URL
    // would be used (this is what makes the silent-success case below a
    // proof rather than a coincidence).
    let empty = tempfile::tempdir().expect("empty models root");
    let spec = fixture_spec(DEAD_URL_BASE.to_string());
    let err = ensure_model(&spec, empty.path(), false).expect_err("dead URL must fail");
    assert!(
        err.message.contains("cannot download") || err.message.contains("download"),
        "actionable download failure: {}",
        err.message
    );

    // Cached + dead URL: succeeds, therefore no request was attempted.
    let models = tempfile::tempdir().expect("models tempdir");
    seed_models_root(models.path());
    let sb = sandbox("OFF");
    let resolved = sb.resolved();
    resolved
        .store
        .create_ticket(
            "OFF",
            NewTicket {
                title: "Offline rerun".to_string(),
                status: ticket::model::TicketStatus::Todo,
                theme: None,
                release: None,
                priority: ticket::model::Priority::None_,
            },
        )
        .expect("ticket");
    index_build_with(&resolved, &spec, models.path(), false, false).expect("first build");
    // The second build (and a forced one — full re-read of the model)
    // succeed against the dead URL: cache short-circuit, zero network.
    index_build_with(&resolved, &spec, models.path(), false, false).expect("offline rerun");
    index_build_with(&resolved, &spec, models.path(), true, false).expect("offline force");
}

// --- timing acceptance ---------------------------------------------------------

#[test]
fn hundred_ticket_fixture_build_completes_well_under_30s() {
    let models = tempfile::tempdir().expect("models tempdir");
    seed_models_root(models.path());
    let spec = fixture_spec(DEAD_URL_BASE.to_string());
    let sb = sandbox("CEN");
    let resolved = sb.resolved();
    let store = &resolved.store;
    let description = "A description with a couple of paragraphs.\n\n## Detail\n\nThe body \
                       text of the fixture ticket, long enough to be a real chunk but far \
                       under the cap.\n";
    for n in 1..=100 {
        let ticket = store
            .create_ticket(
                "CEN",
                NewTicket {
                    title: format!("Fixture ticket {n:03} of one hundred"),
                    status: ticket::model::TicketStatus::Todo,
                    theme: None,
                    release: Some(1),
                    priority: ticket::model::Priority::None_,
                },
            )
            .expect("ticket");
        if n % 2 == 0 {
            store
                .set_ticket_content(&ticket.id, ticket::store::ContentTarget::Desc, description)
                .expect("desc");
        }
    }
    let started = std::time::Instant::now();
    let build = index_build_with(&resolved, &spec, models.path(), false, false).expect("build");
    let elapsed = started.elapsed();
    assert_eq!(build.data["build"]["tickets"], serde_json::json!(100));
    assert_eq!(build.data["build"]["dims"], serde_json::json!(32));
    // Acceptance: <30 s cold on a laptop; assert generously for CI
    // variance (headroom is ~100x with the fixture model).
    assert!(
        elapsed.as_secs() < 30,
        "100-ticket build took {elapsed:?} — over the acceptance budget"
    );
    eprintln!(
        "100-ticket fixture build: {:.2}s ({:.2} ms/ticket)",
        elapsed.as_secs_f32(),
        elapsed.as_secs_f32() * 10.0
    );
}

// --- live-ticket filter detail ---------------------------------------------------

#[test]
fn soft_deleted_tickets_are_never_embedded() {
    let models = tempfile::tempdir().expect("models tempdir");
    seed_models_root(models.path());
    let spec = fixture_spec(DEAD_URL_BASE.to_string());
    let sb = sandbox("SDX");
    let resolved = sb.resolved();
    let store = &resolved.store;
    store
        .create_ticket(
            "SDX",
            NewTicket {
                title: "Alive".to_string(),
                status: ticket::model::TicketStatus::Todo,
                theme: None,
                release: None,
                priority: ticket::model::Priority::None_,
            },
        )
        .expect("alive");
    let doomed = store
        .create_ticket(
            "SDX",
            NewTicket {
                title: "Doomed".to_string(),
                status: ticket::model::TicketStatus::Todo,
                theme: None,
                release: None,
                priority: ticket::model::Priority::None_,
            },
        )
        .expect("doomed");
    store.soft_delete_ticket(&doomed.id).expect("soft delete");
    let build = index_build_with(&resolved, &spec, models.path(), false, false).expect("build");
    assert_eq!(build.data["build"]["tickets"], serde_json::json!(1));
    assert!(rows_by_ticket(&resolved).contains_key("SDX-0001"));
    assert!(!rows_by_ticket(&resolved).contains_key("SDX-0002"));
    // The store's live filter agrees (deleted excluded by default).
    assert_eq!(
        store.list_tickets(&TicketFilter::default()).unwrap().len(),
        1
    );
}

// --- binary-level feature-on surface ---------------------------------------------

#[test]
fn binary_index_visible_in_help_and_status_offline() {
    use assert_cmd::Command;
    // Feature-on: `index` IS visible (Q-021's other half).
    Command::cargo_bin("ticket")
        .expect("binary")
        .arg("--help")
        .assert()
        .success()
        .stdout(predicates::str::contains("index"));
    Command::cargo_bin("ticket")
        .expect("binary")
        .args(["index", "--help"])
        .assert()
        .success()
        .stdout(predicates::str::contains("Usage:"));

    // Hermetic child env (injected HOME + registry + models dir): the
    // binary-level env-override path (`TICKET_EMBED_MODELS_DIR`). The
    // binary runs the PRODUCTION pin — it must not download anything in
    // a test, so this exercises `status` only (never downloads):
    // model reported missing, envelope ok, and the feature is live (no
    // "built without" error). The build path over the production pin was
    // probe-verified during development (journal Run 2); the download
    // and build MACHINERY is covered offline by the fixture tests above.
    let home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    let models = tempfile::tempdir().expect("models");
    let env = |cmd: assert_cmd::Command| {
        let mut cmd = cmd;
        cmd.env("HOME", home.path())
            .env_remove("TICKET_PROJECT")
            .env(
                "TICKET_REGISTRY",
                home.path().join("registry/projects.toml"),
            )
            .env("TICKET_EMBED_MODELS_DIR", models.path())
            .current_dir(project.path());
        cmd
    };
    env(Command::cargo_bin("ticket").expect("binary"))
        .args(["init", "BIN"])
        .assert()
        .success();
    env(Command::cargo_bin("ticket").expect("binary"))
        .args(["task", "new", "Binary round trip"])
        .assert()
        .success();
    env(Command::cargo_bin("ticket").expect("binary"))
        .args(["--json", "index", "status"])
        .assert()
        .success()
        .stdout(predicates::str::contains("\"ok\":true"))
        .stdout(predicates::str::contains("\"present\":false"))
        .stdout(predicates::str::contains("\"all-MiniLM-L6-v2\""));
}

// --- production pin sanity (feature-on side) --------------------------------------

#[test]
fn production_spec_files_are_five_and_commit_pinned() {
    let spec = production_model();
    assert_eq!(spec.files.len(), 5);
    for file in &spec.files {
        assert_eq!(file.sha256.len(), 64, "{} pin is a full sha256", file.path);
    }
    assert!(spec
        .url_base
        .contains("/resolve/751bff37182d3f1213fa05d7196b954e230abad9/"));
}
