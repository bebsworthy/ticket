//! Feature-on tests for `ticket similar` (TCK-0030). The whole file
//! compiles away without `--features embeddings`; the default-build
//! behavior (hidden + pointer) lives in tests/similar_cli.rs.
//!
//! ## The honest-ranking rule (journal Pointers)
//!
//! The fixture model has RANDOM weights — semantic ordering assertions
//! through it would be fake. Ordering acceptance is therefore:
//! (1) scoring-pipeline tests over DIRECTLY-SEEDED vectors in the
//! embeddings table (the code under test, not the model), and
//! (2) wiring tests through the fixture model where bit-identical
//! vectors make cosine ~1.0 an exact property (duplicate description).
//!
//! Hermeticity: every world is tempdirs — injectable `resolve_with` +
//! temp models root for the in-process tests, and every binary/server
//! invocation gets `HOME`/`TICKET_REGISTRY`/`TICKET_EMBED_MODELS_DIR`
//! set BEFORE it runs (the twice-bitten rule), with the cwd inside the
//! temp project so a walk-up can never reach the repo dogfood. The
//! production-model cache layout is seeded with FIXTURE bytes for the
//! binary/server tests: `similar` only checks model PRESENCE (the
//! sha-verified download is `index build`'s path, which these tests
//! never invoke against the production pin).

#![cfg(feature = "embeddings")]

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;
use tempfile::{tempdir, TempDir};

use ticket::embed::commands::index_build_with;
use ticket::embed::model::{production_model, ModelFile, ModelSpec};
use ticket::embed::similar::{similar_with, SIMILAR_DEFAULT_LIMIT};
use ticket::hashes::file_hash;
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::{encode_vec, NewEmbeddingChunk, NewTheme, NewTicket};

const BIN: &str = env!("CARGO_BIN_EXE_ticket");

// --- fixture pin (same committed model tests/embed.rs pins) ----------------------

const FIXTURE_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/embedding/tiny-random-BertModel"
);

const FIXTURE_ONNX_SHA: &str = "ebc3af0117e7fcc734a5c8b951d8b711dda1e21baaa3052daeddfbc15401bc77";
const FIXTURE_TOKENIZER_SHA: &str =
    "912299631520e23e3df042e4a892221dcd5500d21f9bb89e692ef55be381a64b";
const FIXTURE_CONFIG_SHA: &str = "8feeb7fe8bdbc49754e178ae88da4a3f065c53a282a0398e2e384e230872faef";
const FIXTURE_SPECIAL_SHA: &str =
    "b6d346be366a7d1d48332dbc9fdf3bf8960b5d879522b7799ddba59e76237ee3";
const FIXTURE_TOKENIZER_CONFIG_SHA: &str =
    "a5fe72be56a610b594743ae8452325de1267a62e1e856da901792163147f6893";

const DEAD_URL_BASE: &str = "http://127.0.0.1:1/";

fn fixture_spec() -> ModelSpec {
    ModelSpec {
        name: "tiny-random-BertModel".to_string(),
        repo: "hf-internal-testing/tiny-random-BertModel".to_string(),
        revision: "fc08ad9cc33be9aef4f55cc80e16ef5ae3d5981c".to_string(),
        license: "(no tag — HF-internal random-weight test artifact)".to_string(),
        url_base: DEAD_URL_BASE.to_string(),
        onnx_path: "onnx/model.onnx".to_string(),
        files: vec![
            ModelFile {
                path: "onnx/model.onnx".to_string(),
                sha256: FIXTURE_ONNX_SHA.to_string(),
                size: 449_599,
            },
            ModelFile {
                path: "tokenizer.json".to_string(),
                sha256: FIXTURE_TOKENIZER_SHA.to_string(),
                size: 23_061,
            },
            ModelFile {
                path: "config.json".to_string(),
                sha256: FIXTURE_CONFIG_SHA.to_string(),
                size: 631,
            },
            ModelFile {
                path: "special_tokens_map.json".to_string(),
                sha256: FIXTURE_SPECIAL_SHA.to_string(),
                size: 125,
            },
            ModelFile {
                path: "tokenizer_config.json".to_string(),
                sha256: FIXTURE_TOKENIZER_CONFIG_SHA.to_string(),
                size: 409,
            },
        ],
    }
}

/// Seed a models root with the committed fixture laid out as the cache
/// expects (`<root>/<name>-<rev>/…`).
fn seed_models_root(root: &Path) {
    let spec = fixture_spec();
    let dir = spec.cache_dir(root);
    for file in &spec.files {
        let target = dir.join(&file.path);
        std::fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
        std::fs::copy(Path::new(FIXTURE_DIR).join(&file.path), &target).expect("seed fixture file");
    }
}

/// Seed the PRODUCTION cache layout (`all-MiniLM-L6-v2-<rev>/…`, the
/// production file paths) with FIXTURE bytes — enough for the
/// presence-only check `similar` performs. (Never run `index build`
/// against this layout: the download path would sha-verify and refuse.)
fn seed_production_layout(root: &Path) {
    let spec = production_model();
    let dir = spec.cache_dir(root);
    let fixture_file = |path: &str| Path::new(FIXTURE_DIR).join(path);
    let pairs = [
        ("onnx/model.onnx", "onnx/model_quantized.onnx"),
        ("tokenizer.json", "tokenizer.json"),
        ("config.json", "config.json"),
        ("special_tokens_map.json", "special_tokens_map.json"),
        ("tokenizer_config.json", "tokenizer_config.json"),
    ];
    for (from, to) in pairs {
        let target = dir.join(to);
        std::fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
        std::fs::copy(fixture_file(from), &target).expect("seed production-layout file");
    }
}

// --- world helpers ---------------------------------------------------------------

/// A temp HOME + registry + initialized project (the injectable seam;
/// no process-env mutation).
struct Sandbox {
    _home: TempDir,
    _project: TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
}

fn sandbox(shortcode: &str) -> Sandbox {
    let home = tempdir().expect("home tempdir");
    let project = tempdir().expect("project tempdir");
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

/// The crafted 3-dimensional test space: T (target) points at [0.6,
/// 0.8, 0]; NEAR is identical (cosine 1.0), MID holds a 0.6 and a 0.0
/// chunk (per-ticket MAX over chunks), FAR is orthogonal (0.0), and
/// NEGATIVE points the other way (-1.0, bar clamps empty).
const TARGET_VEC: [f32; 3] = [0.6, 0.8, 0.0];

struct SimilarWorld {
    _models: TempDir,
    sb: Sandbox,
    resolved: ResolvedProject,
    spec: ModelSpec,
    models_path: PathBuf,
}

/// The seeded-vector world: SIM-0001 = target (`core`/release 1),
/// SIM-0002 = near (same theme+release), SIM-0003 = mid (two chunks,
/// no theme), SIM-0004 = far (other theme, same release),
/// SIM-0005 = doomed (deleted later, no rebuild),
/// SIM-0006 = unbuilt (live, never embedded).
fn seeded_world() -> SimilarWorld {
    let models = tempdir().expect("models tempdir");
    seed_models_root(models.path());
    let spec = fixture_spec();
    let sb = sandbox("SIM");
    let resolved = sb.resolved();
    resolved.store.set_id_seed(WORLD_SEED);
    let store = &resolved.store;
    // "core" is a seeded default theme; "other" is added for the
    // release-only marker case.
    store
        .theme_add(NewTheme {
            name: "Other".to_string(),
            slug: Some("other".to_string()),
            description: None,
            color: None,
        })
        .expect("theme other");

    let mk = |title: &str, theme: Option<&str>, release: Option<i64>| NewTicket {
        title: title.to_string(),
        status: TicketStatus::Todo,
        theme: theme.map(str::to_string),
        release,
    };
    learn(
        &store
            .create_ticket("SIM", mk("Target ticket", Some("core"), Some(1)))
            .expect("target")
            .id,
    );
    learn(
        &store
            .create_ticket("SIM", mk("Near ticket", Some("core"), Some(1)))
            .expect("near")
            .id,
    );
    learn(
        &store
            .create_ticket("SIM", mk("Mid ticket", None, None))
            .expect("mid")
            .id,
    );
    learn(
        &store
            .create_ticket("SIM", mk("Far ticket", Some("other"), Some(1)))
            .expect("far")
            .id,
    );
    learn(
        &store
            .create_ticket("SIM", mk("Doomed ticket", Some("core"), Some(1)))
            .expect("doomed")
            .id,
    );
    learn(
        &store
            .create_ticket("SIM", mk("Unbuilt ticket", None, None))
            .expect("unbuilt")
            .id,
    );

    store.ensure_embeddings_tables().expect("tables");
    let identity = spec.identity_sha().to_string();
    // One chunk per vector; the revision is the ticket's CURRENT one, so
    // everything starts fresh (staleness is induced per-test by mutating
    // content afterwards, without re-embedding).
    let seed = |id: &str, vectors: &[[f32; 3]]| {
        let revision = store
            .get_ticket(id)
            .expect("ticket")
            .expect("present")
            .revision;
        let chunks: Vec<(String, Vec<u8>)> = vectors
            .iter()
            .enumerate()
            .map(|(index, vector)| {
                let text = format!("seeded chunk {index}");
                let hash = file_hash(text.as_bytes());
                (hash, encode_vec(vector))
            })
            .collect();
        let rows: Vec<NewEmbeddingChunk<'_>> = chunks
            .iter()
            .enumerate()
            .map(|(index, (hash, vector))| NewEmbeddingChunk {
                source: "title",
                chunk_idx: index as i64,
                text: "seeded chunk",
                text_hash: hash,
                vec: vector,
            })
            .collect();
        store
            .replace_ticket_embeddings(id, &revision, &identity, 3, &rows)
            .expect("seed vectors");
    };
    seed(&r("SIM-0001"), &[TARGET_VEC]);
    seed(&r("SIM-0002"), &[TARGET_VEC]); // cosine 1.0 with the target
    seed(&r("SIM-0003"), &[[0.0, 0.0, 1.0], [1.0, 0.0, 0.0]]); // max = 0.6
    seed(&r("SIM-0004"), &[[0.0, 0.0, 1.0]]); // 0.0
    seed(&r("SIM-0005"), &[TARGET_VEC]); // would tie the near ticket

    assert!(
        r("SIM-0002") < r("SIM-0005"),
        "WORLD_SEED precondition: the near ticket's id sorts first"
    );
    let models_path = models.path().to_path_buf();
    SimilarWorld {
        _models: models,
        sb,
        resolved,
        spec,
        models_path,
    }
}

impl SimilarWorld {
    fn similar(&self, id: &str, limit: usize) -> ticket::envelope::Output {
        similar_with(&self.resolved, &self.spec, &self.models_path, id, limit)
            .expect("similar query")
    }
}

// --- TCK-0128: hash ids ---------------------------------------------------------

#[path = "common/ids.rs"]
mod ids;

thread_local! {
    /// Each test runs on its own thread: the placeholder map of the test
    /// (`SIM-0001` = the first SIM ticket created, …).
    static IDS: ids::Ids = ids::Ids::new();
}

/// Record a created id under its next placeholder.
fn learn(id: &str) {
    IDS.with(|ids| ids.learn(id));
}

/// Placeholders → real ids in `text`.
fn r(text: &str) -> String {
    IDS.with(|ids| ids.real(text))
}

/// The seeded world's id seed: chosen so the near ticket's id sorts
/// before the doomed one's (the cosine-1.0 tie breaks by id).
const WORLD_SEED: u64 = 2;

fn close_to(actual: f64, expected: f32, what: &str) {
    assert!(
        (actual - f64::from(expected)).abs() < 1e-6,
        "{what}: {actual} != {expected}"
    );
}

// --- the scoring pipeline over seeded vectors -------------------------------------

#[test]
fn seeded_vectors_rank_limit_and_self_exclusion() {
    let world = seeded_world();
    let out = world.similar(&r("SIM-0001"), SIMILAR_DEFAULT_LIMIT);

    // Header + ranking: NEAR (1.0) > MID (0.6); the target never appears
    // (self-exclusion is structural — the candidate query excludes its
    // rows); UNBUILT has no chunks and is not a candidate. FAR (0.0) is
    // dropped by the score floor (see the dedicated floor test below).
    assert!(
        out.markdown
            .starts_with(&r("similar to SIM-0001 (Target ticket) · top 3 of 3")),
        "header: {}",
        out.markdown.lines().next().unwrap_or_default()
    );
    let rows = out.data["rows"].as_array().expect("rows");
    let ids: Vec<&str> = rows
        .iter()
        .map(|row| row["id"].as_str().expect("id"))
        .collect();
    assert_eq!(ids, vec![&r("SIM-0002"), &r("SIM-0005"), &r("SIM-0003")]);
    close_to(rows[0]["score"].as_f64().expect("score"), 1.0, "near score");
    close_to(
        rows[1]["score"].as_f64().expect("score"),
        1.0,
        "doomed ties near",
    );
    close_to(
        rows[2]["score"].as_f64().expect("score"),
        0.6,
        "mid max-over-chunks",
    );
    assert!(
        !out.markdown.contains(&r("SIM-0001 |")) && !ids.contains(&r("SIM-0001").as_str()),
        "the target never scores against itself"
    );
    assert!(
        !ids.contains(&r("SIM-0004").as_str()),
        "the orthogonal (0.0) candidate is below the score floor"
    );

    // Row shape: exactly {id, score, title, theme, release, stale, shares}
    // (TCK-0060 added `shares` — the CLI's Shares cell — so the panel
    // never needs a per-row taskShow).
    for row in rows {
        let mut keys: Vec<&str> = row
            .as_object()
            .expect("row object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["id", "release", "score", "shares", "stale", "theme", "title"]
        );
    }
    // TCK-0060: the engine tag the API panel keys its rendering on.
    assert_eq!(out.data["engine"], Value::from("embeddings"));
    // The Shares cell rides each row (the CLI's markdown markers, JSON'd).
    assert_eq!(rows[0]["shares"], Value::from("theme: core, release 1"));
    assert_eq!(rows[1]["shares"], Value::from("theme: core, release 1"));
    assert_eq!(rows[2]["shares"], Value::from("-"), "mid shares nothing");
    assert_eq!(rows[0]["theme"], Value::from("core"));
    assert_eq!(rows[0]["release"], Value::from(1));
    assert_eq!(rows[0]["stale"], Value::from(false));
    assert_eq!(rows[2]["theme"], Value::Null, "no theme renders null");

    // Container: {rows, stale, shown, total} — the TCK-0009 list
    // precedent (logged container deviation).
    assert_eq!(out.data["stale"], Value::from(0));
    assert_eq!(out.data["shown"], Value::from(3));
    assert_eq!(out.data["total"], Value::from(3));
    assert!(out.warnings.is_empty(), "fresh index never warns");

    // Markdown table: the frozen shape, score bar, shares markers.
    assert!(
        out.markdown.contains("| # | Score | ID | Title | Shares |"),
        "table head: {}",
        out.markdown
    );
    assert!(
        out.markdown.contains(&r(
            "| 1 | ▓▓▓▓▓▓▓▓▓▓ 1.00 | SIM-0002 | Near ticket | theme: core, release 1 |"
        )),
        "row 1 (bar full, both markers): {}",
        out.markdown
    );
    assert!(
        out.markdown
            .contains(&r("| 3 | ▓▓▓▓▓▓░░░░ 0.60 | SIM-0003 | Mid ticket | - |")),
        "row 3 (0.6 bar, no shares): {}",
        out.markdown
    );

    // --limit: the window cuts, shown/total stay honest.
    let out = world.similar(&r("SIM-0001"), 1);
    let rows = out.data["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], Value::from(r("SIM-0002")));
    assert_eq!(out.data["shown"], Value::from(1));
    assert_eq!(out.data["total"], Value::from(3));
    assert!(
        out.markdown
            .starts_with(&r("similar to SIM-0001 (Target ticket) · top 1 of 3")),
        "header honors the window: {}",
        out.markdown
    );

    // --limit 0 = unlimited (the list convention).
    let out = world.similar(&r("SIM-0001"), 0);
    assert_eq!(out.data["shown"], Value::from(3));
}

#[test]
fn score_floor_drops_weak_candidates_and_composes_with_limit() {
    // TCK-0074: candidates below SIMILAR_SCORE_FLOOR drop BEFORE ranking;
    // `total` counts only post-floor candidates; the limit window cuts
    // the post-floor set. The seeded world's candidates: NEAR/DOOMED 1.0,
    // MID 0.6 (all kept), FAR 0.0 (dropped). Two more seeds bracket the
    // floor: cosine ~0.4 (kept) and ~0.3 (dropped) against the target
    // [0.6, 0.8, 0] — unit vectors with the score carried on the y axis
    // (0.8 × y), far enough from 0.35 that f32 noise cannot flip either.
    let world = seeded_world();
    let store = &world.resolved.store;
    let seed = |id: &str, vector: [f32; 3]| {
        let revision = store
            .get_ticket(id)
            .expect("ticket")
            .expect("present")
            .revision;
        world_seed(&world, id, &revision, &[vector]);
    };
    learn(
        &store
            .create_ticket(
                "SIM",
                NewTicket {
                    title: "Weak but real".to_string(),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .expect("weak ticket")
            .id,
    );
    learn(
        &store
            .create_ticket(
                "SIM",
                NewTicket {
                    title: "Below the floor".to_string(),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .expect("subfloor ticket")
            .id,
    );
    seed(&r("SIM-0007"), [0.0, 0.5, 0.75_f32.sqrt()]);
    seed(&r("SIM-0008"), [0.0, 0.375, 0.859_375_f32.sqrt()]);

    let out = world.similar(&r("SIM-0001"), 0);
    let rows = out.data["rows"].as_array().expect("rows");
    let ids: Vec<&str> = rows
        .iter()
        .map(|row| row["id"].as_str().expect("id"))
        .collect();
    // Kept: 1.0, 1.0, 0.6, ~0.4. Dropped: ~0.3 and 0.0 — and `total` is
    // the post-floor count, never the pre-floor candidate count.
    assert_eq!(
        ids,
        vec![
            &r("SIM-0002"),
            &r("SIM-0005"),
            &r("SIM-0003"),
            &r("SIM-0007")
        ]
    );
    close_to(
        rows[3]["score"].as_f64().expect("weak score"),
        0.4,
        "weak-but-real stays",
    );
    assert_eq!(out.data["total"], Value::from(4));
    assert_eq!(out.data["shown"], Value::from(4));
    assert!(
        !ids.contains(&r("SIM-0008").as_str()) && !ids.contains(&r("SIM-0004").as_str()),
        "sub-floor candidates are gone: {ids:?}"
    );

    // The limit composes with the floor: the window cuts the POST-floor
    // set, and total stays the post-floor count.
    let out = world.similar(&r("SIM-0001"), 2);
    assert_eq!(out.data["rows"].as_array().expect("rows").len(), 2);
    assert_eq!(out.data["shown"], Value::from(2));
    assert_eq!(out.data["total"], Value::from(4));
    assert!(
        out.markdown
            .starts_with(&r("similar to SIM-0001 (Target ticket) · top 2 of 4")),
        "header: {}",
        out.markdown.lines().next().unwrap_or_default()
    );
}

/// Seed one vector set into the world's store (the `seeded_world` closure
/// made reusable for the floor test's extra tickets).
fn world_seed(world: &SimilarWorld, id: &str, revision: &str, vectors: &[[f32; 3]]) {
    let chunks: Vec<(String, Vec<u8>)> = vectors
        .iter()
        .enumerate()
        .map(|(index, vector)| {
            let text = format!("seeded chunk {index}");
            (file_hash(text.as_bytes()), encode_vec(vector))
        })
        .collect();
    let rows: Vec<NewEmbeddingChunk<'_>> = chunks
        .iter()
        .enumerate()
        .map(|(index, (hash, vector))| NewEmbeddingChunk {
            source: "title",
            chunk_idx: index as i64,
            text: "seeded chunk",
            text_hash: hash,
            vec: vector,
        })
        .collect();
    world
        .resolved
        .store
        .replace_ticket_embeddings(id, revision, world.spec.identity_sha(), 3, &rows)
        .expect("seed vectors");
}

#[test]
fn seeded_vectors_live_filter_drops_deleted_without_rebuild() {
    // THE knife-edge: chunks are removed only at BUILD time and deletes
    // never trigger builds — soft-deleting DOOMED leaves its (perfectly
    // scoring) chunks in the table, and only the query-time live join
    // keeps them out of the results.
    let world = seeded_world();
    world
        .resolved
        .store
        .soft_delete_ticket(&r("SIM-0005"))
        .expect("soft delete");
    // No rebuild: the chunks are still in the table.
    let store = &world.resolved.store;
    assert!(
        !store
            .embedding_chunks_of(&r("SIM-0005"))
            .expect("chunks")
            .is_empty(),
        "fixture premise: deleted ticket's chunks survive until the next build"
    );

    let out = world.similar(&r("SIM-0001"), SIMILAR_DEFAULT_LIMIT);
    let ids: Vec<&str> = out.data["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["id"].as_str().expect("id"))
        .collect();
    // FAR (0.0) stays below the score floor, so only NEAR and MID show.
    assert_eq!(ids, vec![&r("SIM-0002"), &r("SIM-0003")]);
    assert_eq!(out.data["total"], Value::from(2));

    // A deleted TARGET answers with the shared NotFound envelope
    // (byte-identical wording with `task <ID>`'s not-found error).
    let err = similar_with(
        &world.resolved,
        &world.spec,
        &world.models_path,
        &r("SIM-0005"),
        10,
    )
    .expect_err("deleted target");
    assert_eq!(err.kind, ticket::error::ErrorKind::NotFound);
    assert_eq!(
        err.message,
        r("ticket SIM-0005 not found in project SIM — check the id, or run `ticket list`")
    );
}

#[test]
fn unknown_target_is_not_found_even_on_an_empty_index() {
    // Unknown id → NotFound BEFORE any index-shaped error (an unknown
    // ticket is unknown regardless of the index state).
    let world = seeded_world();
    let err = similar_with(
        &world.resolved,
        &world.spec,
        &world.models_path,
        "SIM-9999",
        10,
    )
    .expect_err("unknown id");
    assert_eq!(err.kind, ticket::error::ErrorKind::NotFound);

    // Even with NO index at all (fresh world, no tables).
    let models = tempdir().expect("models");
    seed_models_root(models.path());
    let sb = sandbox("EMPTY");
    let resolved = sb.resolved();
    let err = similar_with(&resolved, &world.spec, models.path(), "EMPTY-9999", 10)
        .expect_err("unknown id on empty world");
    assert_eq!(err.kind, ticket::error::ErrorKind::NotFound);
}

#[test]
fn stale_accounting_warns_exactly_when_revisions_diverge() {
    let world = seeded_world();

    // Mutate NEAR's content WITHOUT re-embedding: its revision moves,
    // its stored embedded_revision does not → row flag + warning.
    world
        .resolved
        .store
        .set_ticket_content(
            &r("SIM-0002"),
            ticket::store::ContentTarget::Desc,
            "Mutated after the last build.\n",
        )
        .expect("mutate near");
    let out = world.similar(&r("SIM-0001"), SIMILAR_DEFAULT_LIMIT);
    let rows = out.data["rows"].as_array().expect("rows");
    assert_eq!(rows[0]["id"], Value::from(r("SIM-0002")));
    assert_eq!(rows[0]["stale"], Value::from(true));
    assert_eq!(rows[1]["stale"], Value::from(false));
    assert_eq!(
        out.data["stale"],
        Value::from(1),
        "N counts the stale candidate"
    );
    assert_eq!(
        out.warnings,
        vec!["⚠ index stale for 1 tickets — ticket index build".to_string()],
        "the warning line is verbatim"
    );
    // Results are still returned (warning, never refusal): ok output,
    // all post-floor rows present (FAR 0.0 is below the floor).
    assert_eq!(out.data["shown"], Value::from(3));

    // Mutate the TARGET too (no re-embed): N grows by the target — the
    // target is not in the rows but IS in the accounting.
    world
        .resolved
        .store
        .set_ticket_content(
            &r("SIM-0001"),
            ticket::store::ContentTarget::Desc,
            "The target moved too.\n",
        )
        .expect("mutate target");
    let out = world.similar(&r("SIM-0001"), SIMILAR_DEFAULT_LIMIT);
    assert_eq!(out.data["stale"], Value::from(2));
    assert_eq!(
        out.warnings,
        vec!["⚠ index stale for 2 tickets — ticket index build".to_string()]
    );

    // N counts STALE tickets, not the window: with --limit 1 (only the
    // stale NEAR shown) the untouched-but-stale target still counts.
    let out = world.similar(&r("SIM-0001"), 1);
    assert_eq!(out.data["stale"], Value::from(2));
    // And a ticket whose chunks were never re-embedded after creation
    // is NOT stale here (it was seeded AT its revision): zero-warning
    // baseline was proven by the ranking test above.
}

#[test]
fn error_remedies_name_index_build_exactly() {
    // Empty index (no tables at all): Invalid + remedy.
    let models = tempdir().expect("models");
    seed_models_root(models.path());
    let spec = fixture_spec();
    let sb = sandbox("E1");
    let resolved = sb.resolved();
    learn(
        &resolved
            .store
            .create_ticket(
                "E1",
                NewTicket {
                    title: "Only ticket".to_string(),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .expect("ticket")
            .id,
    );
    let err = similar_with(&resolved, &spec, models.path(), &r("E1-0001"), 10).expect_err("empty");
    assert_eq!(err.kind, ticket::error::ErrorKind::Invalid);
    assert!(
        err.message.contains("`ticket index build`"),
        "exact remedy in: {}",
        err.message
    );
    assert!(err.message.contains("index is empty"), "{}", err.message);

    // Target never built (others were): same remedy class.
    let world = seeded_world();
    let err = similar_with(
        &world.resolved,
        &world.spec,
        &world.models_path,
        &r("SIM-0006"),
        10,
    )
    .expect_err("never built");
    assert_eq!(err.kind, ticket::error::ErrorKind::Invalid);
    assert!(
        err.message.contains("`ticket index build`"),
        "remedy: {}",
        err.message
    );
    assert!(err.message.contains("no indexed chunks"), "{}", err.message);

    // Model missing (index populated, models root empty): Invalid +
    // remedy (the presence-only query-time check).
    let empty_models = tempdir().expect("empty models root");
    let err = similar_with(
        &world.resolved,
        &world.spec,
        empty_models.path(),
        &r("SIM-0001"),
        10,
    )
    .expect_err("model missing");
    assert_eq!(err.kind, ticket::error::ErrorKind::Invalid);
    assert!(
        err.message.contains("`ticket index build`"),
        "remedy: {}",
        err.message
    );
    assert!(err.message.contains("model is missing"), "{}", err.message);
}

// --- the wiring through the real fixture model ------------------------------------

#[test]
fn duplicate_description_scores_cosine_one_and_ranks_top() {
    // The honest semantic-ranking half: the fixture model is
    // deterministic per text, so a ticket whose chunks are bit-identical
    // to the target's scores cosine ~1.0 EXACTLY — no random-weight
    // ordering claims beyond that property.
    let models = tempdir().expect("models");
    seed_models_root(models.path());
    let spec = fixture_spec();
    let sb = sandbox("DUP");
    let resolved = sb.resolved();
    let store = &resolved.store;
    let description = "Mirror sync keeps the markdown files aligned.\n\n## Detail\n\nThe \
                       importer reconciles hand edits with the database.\n";
    let other_description = "Cook the pasta in abundant salted water.\n\n## Detail\n\nDrain \
                             before the sauce, never after.\n";
    for (title, desc) in [
        ("Mirror sync engine", description),
        ("Mirror sync engine", description),
        ("Cook the pasta al dente", other_description),
    ] {
        let ticket = store
            .create_ticket(
                "DUP",
                NewTicket {
                    title: title.to_string(),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .expect("ticket");
        learn(&ticket.id);
        store
            .set_ticket_content(&ticket.id, ticket::store::ContentTarget::Desc, desc)
            .expect("desc");
    }
    index_build_with(&resolved, &spec, models.path(), false, false).expect("build");

    let out = similar_with(&resolved, &spec, models.path(), &r("DUP-0001"), 10).expect("similar");
    let rows = out.data["rows"].as_array().expect("rows");
    // THE wiring property (the journal's honest-ranking rule): the
    // duplicate's chunks are bit-identical to the target's, so its
    // cosine is ~1.0 EXACTLY and it holds rank 1. No cross-text
    // ordering is asserted: the fixture's random weights map DIFFERENT
    // texts to nearly-parallel directions too (measured: the unrelated
    // pasta ticket also scores ~1.0), which is precisely why the
    // ordering acceptance lives in the seeded-vector tests above.
    assert_eq!(rows[0]["id"], Value::from(r("DUP-0002")));
    let score = rows[0]["score"].as_f64().expect("score");
    assert!(
        (score - 1.0).abs() < 1e-5,
        "bit-identical chunk vectors ⇒ cosine ~1.0, got {score}"
    );
    eprintln!(
        "fixture-model wiring: duplicate cosine {score:.9}, unrelated cosine {:.9}",
        rows[1]["score"].as_f64().unwrap_or(f64::NAN)
    );
    assert_eq!(out.data["shown"], Value::from(2));

    // Markdown header over the REAL build's rows.
    assert!(
        out.markdown
            .starts_with(&r("similar to DUP-0001 (Mirror sync engine) · top 2 of 2")),
        "header: {}",
        out.markdown
    );
}

#[test]
fn stored_fixture_vectors_are_unit_norm_informational() {
    // Informational pin (journal): fastembed L2-normalizes at embed
    // time, so every stored vector has norm 1.0. The query computes
    // norms defensively anyway — this documents the invariant.
    let models = tempdir().expect("models");
    seed_models_root(models.path());
    let spec = fixture_spec();
    let sb = sandbox("NRM");
    let resolved = sb.resolved();
    let store = &resolved.store;
    for title in ["Norm probe one", "Norm probe two"] {
        let ticket = store
            .create_ticket(
                "NRM",
                NewTicket {
                    title: title.to_string(),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .expect("ticket");
        learn(&ticket.id);
        store
            .set_ticket_content(
                &ticket.id,
                ticket::store::ContentTarget::Desc,
                "Body text for the norm probe.\n",
            )
            .expect("desc");
    }
    index_build_with(&resolved, &spec, models.path(), false, false).expect("build");
    let rows = store.embedding_rows().expect("rows");
    assert!(!rows.is_empty());
    for row in &rows {
        let vector = ticket::store::decode_vec(&row.vec).expect("decode");
        let norm: f32 = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
        assert!(
            (norm - 1.0).abs() < 1e-3,
            "{} chunk {} norm {norm} — not unit",
            row.ticket,
            row.chunk_idx
        );
    }
}

#[test]
fn hundred_ticket_query_is_instant_on_the_fixture_scale() {
    // Timing probe for the report: build 100 tickets through the
    // fixture model, then time the brute-force query.
    let models = tempdir().expect("models");
    seed_models_root(models.path());
    let spec = fixture_spec();
    let sb = sandbox("CEN");
    let resolved = sb.resolved();
    let store = &resolved.store;
    for n in 1..=100 {
        let ticket = store
            .create_ticket(
                "CEN",
                NewTicket {
                    title: format!("Fixture ticket {n:03} of one hundred"),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: Some(1),
                },
            )
            .expect("ticket");
        learn(&ticket.id);
        if n % 2 == 0 {
            store
                .set_ticket_content(
                    &ticket.id,
                    ticket::store::ContentTarget::Desc,
                    "A description with a couple of paragraphs.\n",
                )
                .expect("desc");
        }
    }
    index_build_with(&resolved, &spec, models.path(), false, false).expect("build");
    let started = std::time::Instant::now();
    let out = similar_with(&resolved, &spec, models.path(), &r("CEN-0001"), 10).expect("similar");
    let elapsed = started.elapsed();
    // The score floor may drop fixture-model candidates (random-weight
    // vectors score anywhere); the query must still fill the window from
    // the post-floor set and never show more than exists.
    let total = out.data["total"].as_u64().expect("total") as usize;
    assert!(total <= 99, "total {total} exceeds the candidate count");
    assert_eq!(
        out.data["shown"].as_u64().expect("shown") as usize,
        total.min(10)
    );
    assert!(
        elapsed.as_millis() < 1000,
        "query took {elapsed:?} — brute force must be instant at this scale"
    );
    eprintln!(
        "similar query, {total} post-floor candidates of 99 (fixture 32-dim): {:.2} ms",
        elapsed.as_secs_f32() * 1000.0
    );
}

// --- binary-level feature-on surface ----------------------------------------------

/// Hermetic binary env (exports BEFORE the first invocation — the
/// twice-bitten rule): injected HOME + registry + models dir, cwd
/// inside the temp project, TICKET_PROJECT cleared.
fn binary_world() -> (TempDir, TempDir, TempDir, PathBuf, PathBuf) {
    let home = tempdir().expect("home");
    let project = tempdir().expect("project");
    let models = tempdir().expect("models");
    seed_production_layout(models.path());
    let registry_file = home.path().join("registry/projects.toml");
    let mut cmd = Command::new(BIN);
    cmd.env("HOME", home.path())
        .env_remove("TICKET_PROJECT")
        .env("TICKET_REGISTRY", &registry_file)
        .env("TICKET_EMBED_MODELS_DIR", models.path())
        .current_dir(project.path())
        .args(["init", "BIN"]);
    let status = cmd.status().expect("init");
    assert!(status.success(), "fixture init failed: {status}");
    let project_path = project.path().to_path_buf();
    (home, project, models, registry_file, project_path)
}

fn run_binary(home: &Path, project: &Path, models: &Path, args: &[&str]) -> std::process::Output {
    let mut cmd = Command::new(BIN);
    let output = cmd
        .env("HOME", home)
        .env_remove("TICKET_PROJECT")
        .env("TICKET_REGISTRY", home.join("registry/projects.toml"))
        .env("TICKET_EMBED_MODELS_DIR", models)
        .current_dir(project)
        .args(args)
        .output()
        .expect("spawn ticket");
    output
}

#[test]
fn binary_similar_visible_in_help_and_live_query_round_trip() {
    // Feature-on: `similar` IS visible (Q-021's other half), with the
    // --limit flag.
    let help = run_binary_help();
    assert!(
        help.contains("similar"),
        "feature-on help lists similar: {help}"
    );
    let similar_help = Command::new(BIN)
        .current_dir(std::env::temp_dir())
        .args(["similar", "--help"])
        .output()
        .expect("similar --help");
    assert!(similar_help.status.success());
    let text = String::from_utf8_lossy(&similar_help.stdout);
    assert!(text.contains("--limit"), "{text}");

    // The live round trip: tickets + seeded vectors in-process, query
    // through the BINARY (production pin present via the seeded
    // production-layout fixture bytes; the sha-verified download path
    // is never triggered by `similar`).
    let (home, _project, models, registry_file, project_path) = binary_world();
    for title in ["Binary target", "Binary near", "Binary far"] {
        let out = run_binary(
            home.path(),
            &project_path,
            models.path(),
            &["task", "new", title],
        );
        assert!(
            out.status.success(),
            "task new failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        learn(
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .expect("id"),
        );
    }
    // Seed the index in-process over the same database (injectable
    // seam; the binary only reads it).
    let registry = Registry::at(&registry_file).expect("registry");
    let resolved = resolve_with(None, &project_path, &registry).expect("resolve");
    let spec = production_model();
    resolved.store.ensure_embeddings_tables().expect("tables");
    let seed = |id: &str, vector: &[f32; 3]| {
        let revision = resolved
            .store
            .get_ticket(id)
            .expect("ticket")
            .expect("present")
            .revision;
        let text = "seeded";
        let chunk = NewEmbeddingChunk {
            source: "title",
            chunk_idx: 0,
            text,
            text_hash: &file_hash(text.as_bytes()),
            vec: &encode_vec(vector),
        };
        resolved
            .store
            .replace_ticket_embeddings(id, &revision, spec.identity_sha(), 3, &[chunk])
            .expect("seed");
    };
    seed(&r("BIN-0001"), &[0.6, 0.8, 0.0]);
    seed(&r("BIN-0002"), &[0.6, 0.8, 0.0]);
    seed(&r("BIN-0003"), &[0.0, 0.0, 1.0]);

    let out = run_binary(
        home.path(),
        &project_path,
        models.path(),
        &["similar", &r("BIN-0001")],
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    // BIN-0003's orthogonal vector scores 0.0 — below the score floor —
    // so only the identical BIN-0002 ranks.
    assert!(
        stdout.starts_with(&r("similar to BIN-0001 (Binary target) · top 1 of 1")),
        "markdown header: {stdout}"
    );
    assert!(
        stdout.contains(&r("| 1 | ▓▓▓▓▓▓▓▓▓▓ 1.00 | BIN-0002 |")),
        "{stdout}"
    );

    // --limit window + the JSON envelope shape.
    let out = run_binary(
        home.path(),
        &project_path,
        models.path(),
        &["--json", "similar", &r("BIN-0001"), "--limit", "1"],
    );
    assert!(out.status.success());
    let body: Value = serde_json::from_slice(&out.stdout).expect("json envelope");
    assert_eq!(body["ok"], Value::from(true));
    assert_eq!(body["data"]["shown"], Value::from(1));
    assert_eq!(body["data"]["total"], Value::from(1));
    assert_eq!(body["data"]["rows"][0]["id"], Value::from(r("BIN-0002")));

    // Stale at the binary level: mutate without re-embed → warning on
    // stderr (markdown mode), exit 2, results still on stdout. (The
    // update patch whitelist is {title,status,theme,release} — a title
    // change bumps the revision.)
    let patch = br#"{"title":"Moved after build"}"#;
    let mut cmd = Command::new(BIN);
    let out = cmd
        .env("HOME", home.path())
        .env_remove("TICKET_PROJECT")
        .env("TICKET_REGISTRY", registry_file)
        .env("TICKET_EMBED_MODELS_DIR", models.path())
        .current_dir(&project_path)
        .args(["task", &r("BIN-0002"), "update"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child
                .stdin
                .as_mut()
                .expect("stdin")
                .write_all(patch)
                .expect("patch write");
            child.wait_with_output()
        })
        .expect("update");
    assert!(out.status.success(), "update failed");
    let out = run_binary(
        home.path(),
        &project_path,
        models.path(),
        &["similar", &r("BIN-0001")],
    );
    assert_eq!(out.status.code(), Some(2), "stale index → exit 2");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("warning: ⚠ index stale for 1 tickets — ticket index build"),
        "warning channel: {stderr}"
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains(&r("BIN-0002")),
        "results still returned: {stdout}"
    );
}

/// `--help` through the real binary (no project context needed).
fn run_binary_help() -> String {
    // From the temp dir (TCK-0104 hermeticity: never the crate dir).
    let out = Command::new(BIN)
        .current_dir(std::env::temp_dir())
        .arg("--help")
        .output()
        .expect("--help");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

// --- the API twin -----------------------------------------------------------------

/// A running `ticket serve` inside the seeded world, with the models
/// dir injected (the handler resolves the models root through the env).
/// Keeps every tempdir alive for the server's lifetime.
struct SimilarServe {
    port: u16,
    child: std::process::Child,
    _stderr: BufReader<std::process::ChildStderr>,
    _models: TempDir,
    _spa: TempDir,
}

impl Drop for SimilarServe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn_serve(world: &SimilarWorld) -> SimilarServe {
    let spa = tempdir().expect("spa tempdir");
    std::fs::write(spa.path().join("index.html"), "<html>spa</html>").expect("spa index");
    // The handler resolves the models root through the env with the
    // PRODUCTION pin — give the server the production cache layout
    // (fixture bytes; presence is all `similar` checks).
    let models = tempdir().expect("serve models tempdir");
    seed_production_layout(models.path());
    let mut cmd = Command::new(BIN);
    cmd.env("HOME", world.sb._home.path())
        .env_remove("TICKET_PROJECT")
        .env("TICKET_REGISTRY", &world.sb.registry_path)
        .env("TICKET_EMBED_MODELS_DIR", models.path())
        .env("TICKET_SPA_DIR", spa.path())
        .current_dir(&world.sb.project_path)
        .args(["serve", "--port", "0", "--no-open"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn serve");
    let stderr = child.stderr.take().expect("piped stderr");
    let mut reader = BufReader::new(stderr);
    let mut startup = String::new();
    reader.read_line(&mut startup).expect("startup line");
    assert!(
        startup.contains("ticket serve · SIM · http://127.0.0.1:"),
        "startup: {startup:?}"
    );
    let port: u16 = startup
        .rsplit(':')
        .next()
        .and_then(|tail| tail.trim().parse().ok())
        .unwrap_or_else(|| panic!("port in {startup:?}"));
    SimilarServe {
        port,
        child,
        _stderr: reader,
        _models: models,
        _spa: spa,
    }
}

fn http_get(port: u16, path: &str) -> (u16, Value, String) {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(30)))
        .expect("timeout");
    let request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).expect("write");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let status: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("status");
    let body = text
        .split("\r\n\r\n")
        .nth(1)
        .unwrap_or_default()
        .to_string();
    let json: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    (status, json, body)
}

#[test]
fn api_twin_serves_the_cores_rows_and_maps_stale_to_409() {
    let world = seeded_world();
    // One stale candidate from the start (mutated, never re-embedded):
    // the API surfaces the CLI's exit-2 shape as 409 ok:true.
    world
        .resolved
        .store
        .set_ticket_content(
            &r("SIM-0002"),
            ticket::store::ContentTarget::Desc,
            "Moved before the server started.\n",
        )
        .expect("stale candidate");

    let core = similar_with(
        &world.resolved,
        &world.spec,
        &world.models_path,
        &r("SIM-0001"),
        10,
    )
    .expect("core rows");

    let server = spawn_serve(&world);

    // The twin: same data as the core (parity by construction — this
    // pins the wiring: route, handler, models-root env, envelope).
    let (status, body, raw) = http_get(server.port, &r("/api/projects/SIM/tasks/SIM-0001/similar"));
    assert_eq!(
        status, 409,
        "stale index → 409 ok:true (exit-2 mapping): {raw}"
    );
    assert_eq!(
        body["ok"],
        Value::from(true),
        "results still returned: {raw}"
    );
    assert_eq!(
        body["data"]["rows"], core.data["rows"],
        "same rows as the core"
    );
    assert_eq!(body["data"]["total"], Value::from(3));
    assert_eq!(body["data"]["stale"], Value::from(1));
    assert_eq!(
        body["data"]["warnings"],
        serde_json::json!(["⚠ index stale for 1 tickets — ticket index build"]),
        "the warning rides data.warnings: {raw}"
    );

    // ?limit= respected (strict query: unknown params are 422).
    let (status, body, raw) = http_get(
        server.port,
        &r("/api/projects/SIM/tasks/SIM-0001/similar?limit=2"),
    );
    assert_eq!(status, 409, "still stale: {raw}");
    assert_eq!(body["data"]["shown"], Value::from(2));
    assert_eq!(body["data"]["rows"].as_array().expect("rows").len(), 2);

    let (status, body, _) = http_get(
        server.port,
        &r("/api/projects/SIM/tasks/SIM-0001/similar?bogus=1"),
    );
    assert_eq!(status, 422);
    assert_eq!(body["error"]["code"], Value::from("invalid"));

    let (status, _body, _) = http_get(
        server.port,
        &r("/api/projects/SIM/tasks/SIM-0001/similar?limit=x"),
    );
    assert_eq!(status, 422);

    // The knife-edge over HTTP too: delete without rebuild → absent.
    // (soft_delete in-process while the server holds its connection:
    // SQLite readers see committed writes on their next query.)
    world
        .resolved
        .store
        .soft_delete_ticket(&r("SIM-0005"))
        .expect("delete");
    let (status, body, raw) = http_get(server.port, &r("/api/projects/SIM/tasks/SIM-0001/similar"));
    assert_eq!(status, 409, "{raw}");
    let ids: Vec<&str> = body["data"]["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["id"].as_str().expect("id"))
        .collect();
    assert!(
        !ids.contains(&r("SIM-0005").as_str()),
        "deleted absent over HTTP: {raw}"
    );
    assert_eq!(body["data"]["total"], Value::from(2));

    // Unknown id → the shared 404 envelope.
    let (status, body, _) = http_get(server.port, "/api/projects/SIM/tasks/SIM-9999/similar");
    assert_eq!(status, 404);
    assert_eq!(body["error"]["code"], Value::from("not-found"));
}

// --- a fresh (non-stale) API 200 ----------------------------------------------------

#[test]
fn api_twin_answers_200_on_a_fresh_index() {
    let world = seeded_world();
    let server = spawn_serve(&world);
    let (status, body, raw) = http_get(server.port, &r("/api/projects/SIM/tasks/SIM-0001/similar"));
    assert_eq!(status, 200, "{raw}");
    assert_eq!(body["ok"], Value::from(true));
    assert_eq!(body["data"]["shown"], Value::from(3));
    assert_eq!(
        body["data"]["engine"],
        Value::from("embeddings"),
        "TCK-0060: the populated-index answer is tagged embeddings: {raw}"
    );
    assert_eq!(
        body["data"]["rows"][0]["shares"],
        Value::from("theme: core, release 1"),
        "the Shares cell rides the wire rows"
    );
    assert!(
        body["data"].get("warnings").is_none(),
        "no warnings key when fresh: {raw}"
    );
}

// --- TCK-0060: the handler-level FTS fallback ----------------------------------------

#[test]
fn api_similar_falls_back_to_fts_for_a_never_built_target() {
    // The fallback class (empty index / missing model / no chunks) fires
    // even in a build that HAS embeddings: SIM-0006 is live but was never
    // embedded, so the cosine core answers Invalid and the handler serves
    // the FTS core instead — 200 + engine "fts", never a 422.
    let world = seeded_world();
    let server = spawn_serve(&world);
    let (status, body, raw) = http_get(server.port, &r("/api/projects/SIM/tasks/SIM-0006/similar"));
    assert_eq!(status, 200, "{raw}");
    assert_eq!(body["ok"], Value::from(true));
    assert_eq!(body["data"]["engine"], Value::from("fts"));
    // "Unbuilt ticket" shares no full vocabulary with the other titles —
    // an honest zero-row payload (the panel's invitation), not an error.
    assert_eq!(body["data"]["rows"].as_array().expect("rows").len(), 0);
    assert_eq!(body["data"]["shown"], Value::from(0));

    // The never-fallback edge over the same server: unknown id → 404.
    let (status, body, _) = http_get(server.port, "/api/projects/SIM/tasks/SIM-9999/similar");
    assert_eq!(status, 404);
    assert_eq!(body["error"]["code"], Value::from("not-found"));
}

// --- TCK-0031 F1 hardening: corrupt non-finite blobs never win --------------------

/// A corrupt f32 BLOB (NaN / Inf components — the TCK-0030 F1 class)
/// scores 0.0 exactly like a zero-norm vector: never NaN, never ranked
/// above a real match (`total_cmp` puts NaN FIRST, so the unhardened
/// cosine made one corrupt row win the whole table). Since TCK-0074 the
/// 0.0 score also sits below the score floor, so the corrupt ticket
/// drops out of the ranking entirely — the stronger guarantee.
#[test]
fn corrupt_nan_and_inf_blobs_score_zero_and_never_rank_first() {
    let world = seeded_world();
    let store = &world.resolved.store;
    learn(
        &store
            .create_ticket(
                "SIM",
                NewTicket {
                    title: "Corrupt blob ticket".to_string(),
                    status: TicketStatus::Todo,
                    theme: Some("core".to_string()),
                    release: Some(1),
                },
            )
            .expect("corrupt ticket")
            .id,
    );
    let identity = world.spec.identity_sha().to_string();
    let revision = store
        .get_ticket(&r("SIM-0007"))
        .expect("ticket")
        .expect("present")
        .revision;
    let nan_chunk = "corrupt nan chunk";
    let inf_chunk = "corrupt inf chunk";
    let nan_blob = encode_vec(&[f32::NAN, 1.0, 0.0]);
    let inf_blob = encode_vec(&[f32::INFINITY, 0.0, 1.0]);
    let nan_hash = file_hash(nan_chunk.as_bytes());
    let inf_hash = file_hash(inf_chunk.as_bytes());
    let rows = vec![
        NewEmbeddingChunk {
            source: "title",
            chunk_idx: 0,
            text: nan_chunk,
            text_hash: &nan_hash,
            vec: &nan_blob,
        },
        NewEmbeddingChunk {
            source: "title",
            chunk_idx: 1,
            text: inf_chunk,
            text_hash: &inf_hash,
            vec: &inf_blob,
        },
    ];
    store
        .replace_ticket_embeddings(&r("SIM-0007"), &revision, &identity, 3, &rows)
        .expect("seed corrupt vectors");

    let out = world.similar(&r("SIM-0001"), 0);
    let rows = out.data["rows"].as_array().expect("rows");
    let ids: Vec<&str> = rows
        .iter()
        .map(|row| row["id"].as_str().expect("id"))
        .collect();
    assert!(
        !ids.contains(&r("SIM-0007").as_str()),
        "the corrupt ticket's 0.0 score is below the floor — dropped, never ranked"
    );
    assert_eq!(
        rows[0]["id"],
        json_id(&r("SIM-0002")),
        "the real match wins"
    );
    let rendered = out.data.to_string();
    assert!(!rendered.contains("NaN") && !rendered.contains("inf"));
}

/// `json_id` — a tiny helper so the assertion above reads as intent.
fn json_id(id: &str) -> Value {
    Value::String(id.to_string())
}
