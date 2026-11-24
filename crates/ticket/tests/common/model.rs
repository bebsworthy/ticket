//! The committed fixture model of the `embeddings` suites, and a loopback
//! server to fetch it from (moved here by TCK-1qaa from `cli/embed.rs`).

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ticket::embed::model::ModelSpec;

/// Committed fixture location (checked in — the 23 MB production model
/// is NEVER committed; only this ~0.5 MB test artifact is).
pub const FIXTURE_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/embedding/tiny-random-BertModel"
);

/// The fixture's pinned sha256s (measured at fetch; hf-internal-testing/
/// tiny-random-BertModel @ fc08ad9cc33be9aef4f55cc80e16ef5ae3d5981c).
pub const FIXTURE_ONNX_SHA: &str =
    "ebc3af0117e7fcc734a5c8b951d8b711dda1e21baaa3052daeddfbc15401bc77";
pub const FIXTURE_TOKENIZER_SHA: &str =
    "912299631520e23e3df042e4a892221dcd5500d21f9bb89e692ef55be381a64b";
pub const FIXTURE_CONFIG_SHA: &str =
    "8feeb7fe8bdbc49754e178ae88da4a3f065c53a282a0398e2e384e230872faef";
pub const FIXTURE_SPECIAL_SHA: &str =
    "b6d346be366a7d1d48332dbc9fdf3bf8960b5d879522b7799ddba59e76237ee3";
pub const FIXTURE_TOKENIZER_CONFIG_SHA: &str =
    "a5fe72be56a610b594743ae8452325de1267a62e1e856da901792163147f6893";

/// The fixture [`ModelSpec`] — the SAME loader path as production, over
/// the committed files, with an injectable URL base (a dead port for
/// offline runs, a loopback server for download tests).
pub fn fixture_spec(url_base: String) -> ModelSpec {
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
pub const DEAD_URL_BASE: &str = "http://127.0.0.1:1/";

/// Seed a models root with the committed fixture laid out as the cache
/// expects (`<root>/<name>-<rev>/…`).
pub fn seed_models_root(root: &Path) {
    let spec = fixture_spec(DEAD_URL_BASE.to_string());
    let dir = spec.cache_dir(root);
    for file in &spec.files {
        let target = dir.join(&file.path);
        std::fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
        std::fs::copy(Path::new(FIXTURE_DIR).join(&file.path), &target).expect("seed fixture file");
    }
}

// --- the loopback HTTP server (std only) ---------------------------------------

pub struct LoopbackServer {
    addr: SocketAddr,
    hits: Arc<AtomicUsize>,
}

impl LoopbackServer {
    /// Serve per-path bodies; the `"*"` entry is the fallback for any
    /// other path. The request line's path (minus the leading `/`) picks
    /// the body, so one server can serve a whole model directory.
    pub fn serve_by_path(bodies: BTreeMap<String, Vec<u8>>) -> LoopbackServer {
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

    pub fn url_base(&self) -> String {
        format!("http://{}/", self.addr)
    }

    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}
