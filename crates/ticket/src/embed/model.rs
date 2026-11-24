//! Model management for the optional embedding index (TCK-0029, SPEC
//! §2.1): the commit-pinned [`ModelSpec`], the
//! `~/.cache/ticket/models/<name>-<rev>/` cache layout, and the
//! self-managed download with sha256 verification.
//!
//! Everything is injectable so the feature-on tests run fully offline:
//! they build their own [`ModelSpec`] over the committed
//! `tiny-random-BertModel` fixture (own sha pins, own URL base — usually
//! a deliberately dead local port to prove the cached path never opens a
//! socket) and pass an explicit models root. The production spec is the
//! exact pin from the research report (journal Run 1); fastembed's own
//! cache (`.fastembed_cache` in the CWD!) is NEVER used — hf-hub is
//! compiled out, so fastembed 5.7.0 contains no download code at all.
//!
//! Download rules (ticket + spec):
//! - cache hit = the model directory exists AND every pinned file's
//!   sha256 matches → returned with zero network use;
//! - any missing/mismatched file is fetched from the commit-pinned URL
//!   (`…/resolve/<rev>/…`, never a moving branch) via `ureq` (rustls),
//!   streamed to a temp file in the model directory, verified, and only
//!   then persisted — a mismatch ABORTS with an actionable error listing
//!   all five pinned files and the manual placement path, and no partial
//!   file is left behind;
//! - progress prints to stderr only on a TTY (agent pipelines stay
//!   silent); the model's provenance (name/revision/license/sha) rides
//!   the command's own output, not stderr.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::embed::chunk::CHUNK_RULES_VERSION;
use crate::error::{ErrorKind, TicketError};

/// How long the model host may take to accept a connection, and then to
/// start answering. A stalled fetch ends as an error instead of holding the
/// build (and the server's one download) for good.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
/// One file's body, whole: a slow link still gets 23 MB through.
const BODY_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// One pinned model file: repo-relative path, expected sha256 (full hex),
/// and expected size in bytes (cheap pre-check; the sha is the authority).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct ModelFile {
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

/// A fully-resolved model pin. Field-by-field injectable for tests; the
/// production values come from [`production_model`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct ModelSpec {
    /// Cache-directory name segment (`<name>-<revision>`), e.g.
    /// `all-MiniLM-L6-v2`.
    pub name: String,
    /// Source repository (provenance only), e.g. `Xenova/all-MiniLM-L6-v2`.
    pub repo: String,
    /// The commit revision every URL is pinned to.
    pub revision: String,
    /// License tag (provenance + the ADR's record).
    pub license: String,
    /// URL prefix every file resolves under — commit-pinned, ends with `/`.
    pub url_base: String,
    /// Repo-relative path of the ONNX file (its sha is the model identity
    /// recorded per ticket in `embeddings_state`).
    pub onnx_path: String,
    /// Every file the loader needs, in pin order.
    pub files: Vec<ModelFile>,
}

impl ModelSpec {
    /// `<name>-<revision>` — the cache directory name under the models
    /// root. The revision inside the name makes a pin bump a NEW
    /// directory (the old one stays around for rollback; nothing ever
    /// silently mixes revisions).
    pub fn cache_dir_name(&self) -> String {
        format!("{}-{}", self.name, self.revision)
    }

    /// The model identity recorded per ticket: the pinned sha256 of the
    /// ONNX file. A pin bump changes this, `index build` sees every
    /// stored vector as stale, and the index is re-embedded (the journal's
    /// stale-detection rule).
    pub fn identity_sha(&self) -> &str {
        self.files
            .iter()
            .find(|file| file.path == self.onnx_path)
            .map(|file| file.sha256.as_str())
            .unwrap_or_default()
    }

    /// The PIPELINE identity stored per ticket in
    /// `embeddings_state.model_sha` (TCK-0074): sha256 over the model
    /// identity hex, a newline, and the decimal [`CHUNK_RULES_VERSION`] —
    /// so a chunking-rule change re-embeds every stored vector exactly
    /// like a model pin bump does. The composition is fixed and
    /// unit-pinned; never use this for download verification (that stays
    /// [`ModelSpec::identity_sha`]).
    pub fn pipeline_identity(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.identity_sha().as_bytes());
        hasher.update(b"\n");
        hasher.update(CHUNK_RULES_VERSION.to_string().as_bytes());
        hex(&hasher.finalize())
    }

    /// The cache directory for this spec under `root`.
    pub fn cache_dir(&self, root: &Path) -> PathBuf {
        root.join(self.cache_dir_name())
    }
}

/// The production model pin (journal Run 1, verbatim):
/// `Xenova/all-MiniLM-L6-v2` @ `751bff37…` — the quantized ONNX port of
/// sentence-transformers/all-MiniLM-L6-v2 (apache-2.0), exactly what
/// fastembed's `AllMiniLML6V2Q` points at, cross-platform int8 (the
/// upstream repo ships per-arch int8 files; Xenova's is the portable
/// one). Rationale + rejected alternatives: `docs/adr/0002-embedding-model.md`.
pub fn production_model() -> ModelSpec {
    ModelSpec {
        name: "all-MiniLM-L6-v2".to_string(),
        repo: "Xenova/all-MiniLM-L6-v2".to_string(),
        revision: "751bff37182d3f1213fa05d7196b954e230abad9".to_string(),
        license: "apache-2.0".to_string(),
        url_base: "https://huggingface.co/Xenova/all-MiniLM-L6-v2/resolve/\
                   751bff37182d3f1213fa05d7196b954e230abad9/"
            .to_string(),
        onnx_path: "onnx/model_quantized.onnx".to_string(),
        files: vec![
            ModelFile {
                path: "onnx/model_quantized.onnx".to_string(),
                sha256: "afdb6f1a0e45b715d0bb9b11772f032c399babd23bfc31fed1c170afc848bdb1"
                    .to_string(),
                size: 22_972_370,
            },
            ModelFile {
                path: "tokenizer.json".to_string(),
                sha256: "da0e79933b9ed51798a3ae27893d3c5fa4a201126cef75586296df9b4d2c62a0"
                    .to_string(),
                size: 711_661,
            },
            ModelFile {
                path: "config.json".to_string(),
                sha256: "7135149f7cffa1a573466c6e4d8423ed73b62fd2332c575bf738a0d033f70df7"
                    .to_string(),
                size: 650,
            },
            ModelFile {
                path: "special_tokens_map.json".to_string(),
                // Journal-Run-1 pointer correction (logged in TCK-0029
                // Run 2): the journal's value had a transposed hex pair
                // (…2b7779dd…); this is the measured digest of the file
                // at the pinned commit (same bytes as the fixture's
                // copy — both models share this exact file).
                sha256: "b6d346be366a7d1d48332dbc9fdf3bf8960b5d879522b7799ddba59e76237ee3"
                    .to_string(),
                size: 125,
            },
            ModelFile {
                path: "tokenizer_config.json".to_string(),
                sha256: "9261e7d79b44c8195c1cada2b453e55b00aeb81e907a6664974b4d7776172ab3"
                    .to_string(),
                size: 366,
            },
        ],
    }
}

/// The models cache root: `$TICKET_EMBED_MODELS_DIR` (tests + airgapped
/// setups) or `<home>/.cache/ticket/models` via [`crate::project::home_dir`].
pub fn models_root() -> Result<PathBuf, TicketError> {
    if let Some(dir) = std::env::var_os("TICKET_EMBED_MODELS_DIR") {
        if !dir.is_empty() {
            return Ok(PathBuf::from(dir));
        }
    }
    let home = crate::project::home_dir()?;
    Ok(home.join(".cache").join("ticket").join("models"))
}

/// Cheap presence check for `ticket index status`: the model directory
/// exists and every pinned file is present. (Content verification is the
/// build path's job — status stays read-only and fast.)
pub fn model_present(spec: &ModelSpec, root: &Path) -> bool {
    let dir = spec.cache_dir(root);
    dir.is_dir() && spec.files.iter().all(|file| dir.join(&file.path).is_file())
}

/// sha256 of `bytes`, lowercase hex — local twin of `hashes::file_hash`
/// for NON-ticket bytes (model files stream through the hasher; the
/// ticket-content hashing convention in `hashes` is untouched).
fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex(&hasher.finalize())
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The cached file verifies against its pin (exists + size + sha256).
fn file_verifies(dir: &Path, file: &ModelFile) -> Result<bool, TicketError> {
    let path = dir.join(&file.path);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err.into()),
    };
    Ok(bytes.len() as u64 == file.size && sha256_hex(&bytes) == file.sha256)
}

/// The pinned files that are missing or not what the pin says.
fn unverified<'a>(spec: &'a ModelSpec, dir: &Path) -> Result<Vec<&'a ModelFile>, TicketError> {
    let mut files = Vec::new();
    for file in &spec.files {
        if !file_verifies(dir, file)? {
            files.push(file);
        }
    }
    Ok(files)
}

/// The cache directory when every pinned file verifies, else `None`. Never
/// fetches.
pub fn verified_dir(spec: &ModelSpec, root: &Path) -> Result<Option<PathBuf>, TicketError> {
    let dir = spec.cache_dir(root);
    Ok(unverified(spec, &dir)?.is_empty().then_some(dir))
}

/// Ensure the model is materialized under `root` and return its cache
/// directory. Zero network when the cache verifies (see the module docs);
/// otherwise fetches what is missing/mismatched, aborting on any sha
/// mismatch with the full five-file manual-placement list.
pub fn ensure_model(spec: &ModelSpec, root: &Path, tty: bool) -> Result<PathBuf, TicketError> {
    ensure_model_watched(spec, root, tty, &mut |_, _| Ok(()))
}

/// [`ensure_model`], telling `watch` how far the fetch is (bytes done, bytes
/// in all); an error from it ends the fetch and leaves nothing partial.
pub fn ensure_model_watched(
    spec: &ModelSpec,
    root: &Path,
    tty: bool,
    watch: &mut dyn FnMut(u64, u64) -> Result<(), TicketError>,
) -> Result<PathBuf, TicketError> {
    let dir = spec.cache_dir(root);
    let missing = unverified(spec, &dir)?;
    if missing.is_empty() {
        return Ok(dir);
    }

    // A cache-miss build announces provenance before the first byte moves
    // (stderr — stdout belongs to the command's envelope; silent when not
    // a TTY so agent pipelines stay clean).
    if tty {
        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(
            stderr,
            "fetching model {} @ {} ({}, {} file(s), ~{} KiB) → {}",
            spec.name,
            &spec.revision[..12.min(spec.revision.len())],
            spec.license,
            missing.len(),
            missing.iter().map(|file| file.size).sum::<u64>() / 1024,
            dir.display()
        );
    }
    std::fs::create_dir_all(&dir)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_recv_response(Some(RESPONSE_TIMEOUT))
        .timeout_recv_body(Some(BODY_TIMEOUT))
        .build()
        .into();
    let all = missing.iter().map(|file| file.size).sum();
    let mut before = 0;
    for file in &missing {
        watch(before, all)?;
        download_file(spec, file, &dir, &agent, tty, &mut |read| {
            watch((before + read).min(all), all)
        })?;
        before += file.size;
    }
    Ok(dir)
}

/// Fetch one pinned file to `dir/<path>` (streaming, TTY progress,
/// sha-verified before anything is persisted). No partial file survives
/// a failure — the temp file is removed on every error path.
fn download_file(
    spec: &ModelSpec,
    file: &ModelFile,
    dir: &Path,
    agent: &ureq::Agent,
    tty: bool,
    watch: &mut dyn FnMut(u64) -> Result<(), TicketError>,
) -> Result<(), TicketError> {
    let url = format!("{}{}", spec.url_base, file.path);
    let response = agent.get(&url).call().map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!(
                "cannot download model file {} from {url}: {err} — check connectivity; \
                 huggingface.co may be unreachable (offline? blocked?). The model can also \
                 be placed manually, see the file list below",
                file.path
            ),
        )
        .with_details(serde_json::json!({ "url": url, "file": file.path }))
    })?;
    if response.status() != 200 {
        return Err(TicketError::new(
            ErrorKind::Io,
            format!(
                "download of {} returned HTTP {} — the commit pin {} may be stale or the \
                 CDN is misbehaving",
                file.path,
                response.status(),
                spec.revision
            ),
        ));
    }
    let total = response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());

    let target = dir.join(&file.path);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Temp file in the destination directory: same filesystem, so
    // persist() is an atomic rename (the mirror-write pattern, TCK-0010).
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    let mut reader = response.into_body().into_reader();
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut read: u64 = 0;
    loop {
        let n = reader.read(&mut buffer).map_err(|err| {
            let _ = std::fs::remove_file(tmp.path());
            TicketError::new(
                ErrorKind::Io,
                format!("download of {} failed mid-stream: {err}", file.path),
            )
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        tmp.write_all(&buffer[..n]).map_err(|err| {
            let _ = std::fs::remove_file(tmp.path());
            TicketError::new(
                ErrorKind::Io,
                format!(
                    "cannot write {} while downloading: {err}",
                    tmp.path().display()
                ),
            )
        })?;
        read += n as u64;
        watch(read)?;
        if tty {
            let mut stderr = std::io::stderr().lock();
            match total {
                Some(total) if total > 0 => {
                    let _ = write!(
                        stderr,
                        "\r  {}: {}%",
                        file.path,
                        (read * 100 / total).min(100)
                    );
                }
                _ => {
                    let _ = write!(stderr, "\r  {}: {} KiB", file.path, read / 1024);
                }
            }
            let _ = stderr.flush();
        }
    }
    if tty {
        let _ = writeln!(std::io::stderr());
    }
    let digest = hex(&hasher.finalize());
    if digest != file.sha256 {
        // Refuse + clean: nothing of this download stays behind.
        let _ = std::fs::remove_file(tmp.path());
        let root = dir.parent().unwrap_or(dir);
        return Err(mismatch_error(spec, file, root, &digest));
    }
    tmp.persist(&target).map_err(|err| {
        let _ = std::fs::remove_file(err.file.path());
        TicketError::new(
            ErrorKind::Io,
            format!(
                "cannot move the downloaded {} into place at {}: {}",
                file.path,
                target.display(),
                err.error
            ),
        )
    })?;
    Ok(())
}

/// The actionable sha-mismatch error: the file that failed, expected vs
/// got, and the complete manual-placement list (the HF-blocked fallback
/// — download the five files anywhere and copy them in).
fn mismatch_error(spec: &ModelSpec, file: &ModelFile, root: &Path, got: &str) -> TicketError {
    let dir = spec.cache_dir(root);
    let listing = spec
        .files
        .iter()
        .map(|pinned| {
            format!(
                "  {}  ({} B, sha256 {})",
                pinned.path, pinned.size, pinned.sha256
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    TicketError::new(
        ErrorKind::Storage,
        format!(
            "model file {} failed its sha256 verification (expected {}, got {}) — the \
             download was discarded. Retry `ticket index build`; if huggingface.co is \
             unreachable or serving different bytes, place the files manually under {}:\n\
             {listing}",
            file.path,
            file.sha256,
            got,
            dir.display()
        ),
    )
    .with_details(serde_json::json!({
        "file": file.path,
        "expected_sha256": file.sha256,
        "got_sha256": got,
        "manual_dir": dir,
        "files": spec.files.iter().map(|f| serde_json::json!({
            "path": f.path, "size": f.size, "sha256": f.sha256,
        })).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reading the cache never fetches: an unreachable host is not asked.
    #[test]
    fn verified_dir_tells_a_whole_cache_from_a_broken_one() {
        let root = tempfile::tempdir().expect("tempdir");
        let mut spec = production_model();
        spec.url_base = "http://127.0.0.1:1/".to_string();
        spec.files = vec![ModelFile {
            path: "onnx/m".to_string(),
            sha256: sha256_hex(b"model"),
            size: 5,
        }];
        let dir = spec.cache_dir(root.path());
        assert_eq!(verified_dir(&spec, root.path()).expect("absent"), None);
        std::fs::create_dir_all(dir.join("onnx")).expect("mkdir");
        std::fs::write(dir.join("onnx/m"), "modeL").expect("write");
        assert_eq!(verified_dir(&spec, root.path()).expect("broken"), None);
        std::fs::write(dir.join("onnx/m"), "model").expect("write");
        assert_eq!(
            verified_dir(&spec, root.path()).expect("whole"),
            Some(dir.clone())
        );
        ensure_model_watched(&spec, root.path(), false, &mut |_, _| panic!("no fetch"))
            .expect("cached");
    }

    #[test]
    fn production_pin_shape_is_sane() {
        let spec = production_model();
        assert_eq!(spec.files.len(), 5);
        assert!(spec.url_base.starts_with("https://huggingface.co/"));
        assert!(spec.url_base.ends_with(&format!("{}/", spec.revision)));
        // Every URL is commit-pinned, never a moving ref.
        assert!(!spec.url_base.contains("/resolve/main/"));
        // The ONNX file is among the pins and its sha is the identity.
        assert!(spec.files.iter().any(|file| file.path == spec.onnx_path));
        assert_eq!(spec.identity_sha().len(), 64);
        assert_eq!(
            spec.cache_dir_name(),
            format!("{}-{}", spec.name, spec.revision)
        );
    }

    #[test]
    fn pipeline_identity_differs_from_model_identity_and_tracks_the_rules_version() {
        let spec = production_model();
        let pipeline = spec.pipeline_identity();
        // Distinct from the bare model identity — the property that makes
        // every pre-TCK-0074 index row stale on its next build.
        assert_ne!(pipeline, spec.identity_sha());
        assert_eq!(pipeline.len(), 64);
        // The composition is pinned byte-exact: sha256(identity-hex + "\n" +
        // version-decimal). Re-pin this digest ONLY as part of a deliberate
        // composition change or CHUNK_RULES_VERSION bump (a bump re-embeds
        // every stored vector).
        assert_eq!(
            pipeline,
            "4244d6bfc0b168e04fbd8860eb5d54371214ed72327db2af0f055de439c1d519"
        );
        // The model identity is an input: a different pin hashes differently.
        let mut other = spec.clone();
        other.files[0].sha256 = "0".repeat(64);
        assert_ne!(other.pipeline_identity(), pipeline);
    }
}
