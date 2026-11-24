//! The engine of a build with the `embeddings` feature.
//!
//! - **The model is loaded once, when first needed, and stays.** Queries and
//!   the indexer share it, one text at a time ([`Inner::embedder`]), so a
//!   query waits for at most one chunk of background work. A query runs on a
//!   thread of its own, [`QUERY_SLOTS`] at most.
//! - **Only a build fetches.** [`Engine::request_build`] (the button) is the
//!   one way into the downloader; queries and the background work take the
//!   model as they find it, verified against its pins.
//! - **One thread indexes**, one project at a time ([`Inner::run`]): builds
//!   that were asked for, and, while the model is there, every project whose
//!   database moved and then rested. It opens no project that is not at this
//!   build's schema, embeds outside any transaction, writes only the index
//!   tables (GATE-3), and only rows of tickets that have not moved meanwhile
//!   ([`Store::refresh_embeddings`]). Its own commits wake it once more; that
//!   pass finds nothing and writes nothing.
//! - **Shutdown waits for neither.** The thread is nobody's to join; `stop`
//!   ends the work at the next chunk, so that no inference is running when
//!   the process exits.

use std::collections::{HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::sync::Semaphore;

use crate::embed::commands::{embed_ticket, StoredChunk};
use crate::embed::model::{
    ensure_model_watched, model_present, models_root, production_model, verified_dir, ModelSpec,
};
use crate::embed::runner::Embedder;
use crate::embed::similar::{rank_query, similar_with, SIMILAR_DEFAULT_LIMIT};
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::model::Ticket;
use crate::project::registry::Registry;
use crate::project::resolution::ResolvedProject;
use crate::questions::inbox;
use crate::search::{similar_fts_with, SIMILAR_FTS_DEFAULT_LIMIT};
use crate::server::api::{run_core, SharedProject};
use crate::server::inbox::detached;
use crate::server::Boot;
use crate::store::{encode_vec, ChangeProbe, NewTicketEmbedding, Store};

use super::{clip, words, Reason, AUTO_INDEX_ENV};

/// Queries embedding or waiting for the model at once.
const QUERY_SLOTS: usize = 2;
/// How long a query waits for a slot before it is answered with words.
const QUERY_WAIT: Duration = Duration::from_secs(3);

/// How often the indexer looks at the projects.
const TICK: Duration = Duration::from_secs(1);
/// A project is indexed once it has rested this long...
const QUIET: Duration = Duration::from_secs(2);
/// ...or, under constant writes, this long after the first of them.
const MAX_WAIT: Duration = Duration::from_secs(30);
/// After a failure, before the same thing is tried again on its own.
const RETRY: Duration = Duration::from_secs(60);
/// Tickets per transaction.
const BATCH: usize = 16;
/// Low priority: after a chunk embedded in the background the indexer rests
/// this many times as long as it took (the runtime uses every core, and has
/// no knob for fewer), [`REST_MAX`] at most.
const REST: u32 = 4;
const REST_MAX: Duration = Duration::from_millis(100);
/// How long shutdown waits for the chunk being embedded.
const STOP_WAIT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone)]
pub(in crate::server) struct Engine(Arc<Inner>);

struct Inner {
    spec: ModelSpec,
    /// The models cache; `None` without a home directory.
    root: Option<PathBuf>,
    /// Keep indexes fresh in the background.
    automatic: bool,
    embedder: Mutex<Loaded>,
    slots: Arc<Semaphore>,
    /// Queries waiting for the model: the indexer lets them go first.
    waiting: AtomicUsize,
    jobs: Mutex<Jobs>,
    /// Rings when a build is asked for, and at shutdown.
    bell: Condvar,
    stop: AtomicBool,
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inner")
            .field("model", &self.spec.name)
            .field("automatic", &self.automatic)
            .finish_non_exhaustive()
    }
}

enum Loaded {
    No,
    Yes(Box<Embedder>),
    Failed { at: Instant, error: TicketError },
}

#[derive(Debug, Default)]
struct Jobs {
    /// Builds asked for and not started: shortcode and root, in order.
    wanted: Vec<(String, PathBuf)>,
    running: Option<Running>,
    /// Asked-for builds that failed, until the next one.
    failed: HashMap<String, String>,
}

#[derive(Debug)]
struct Running {
    project: String,
    step: &'static str,
    done: u64,
    total: u64,
}

/// Why a build runs: somebody waits for it, or nobody does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pace {
    AskedFor,
    Background,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A project the indexer follows.
#[derive(Debug)]
struct Watch {
    probe: ChangeProbe,
    /// The first and the last change not indexed yet.
    moved: Option<(Instant, Instant)>,
    /// Left alone until then, after a failure.
    not_before: Option<Instant>,
}

impl Watch {
    fn new(root: &Path) -> Watch {
        Watch {
            probe: ChangeProbe::new(root),
            moved: None,
            not_before: None,
        }
    }

    /// Whether the project is to be indexed now.
    fn due(&mut self, now: Instant) -> bool {
        if self.probe.poll() {
            let first = self.moved.map_or(now, |(first, _)| first);
            self.moved = Some((first, now));
        }
        self.not_before.is_none_or(|at| now >= at)
            && self.moved.is_some_and(|(first, last)| {
                now.duration_since(last) >= QUIET || now.duration_since(first) >= MAX_WAIT
            })
    }
}

impl Engine {
    /// The pinned model in the process's cache. `TICKET_AUTO_INDEX=off` opts
    /// out of the background work; any other value is an error.
    pub(in crate::server) fn from_env() -> Result<Engine, TicketError> {
        let automatic = match std::env::var_os(AUTO_INDEX_ENV) {
            None => true,
            Some(value) if value.is_empty() => true,
            Some(value) if value == "off" => false,
            Some(value) => {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "invalid {AUTO_INDEX_ENV} value {:?}: `off` or nothing",
                        value.to_string_lossy()
                    ),
                ))
            }
        };
        Ok(Engine::new(model_spec()?, models_root().ok(), automatic))
    }

    fn new(spec: ModelSpec, root: Option<PathBuf>, automatic: bool) -> Engine {
        Engine(Arc::new(Inner {
            spec,
            root,
            automatic,
            embedder: Mutex::new(Loaded::No),
            slots: Arc::new(Semaphore::new(QUERY_SLOTS)),
            waiting: AtomicUsize::new(0),
            jobs: Mutex::default(),
            bell: Condvar::new(),
            stop: AtomicBool::new(false),
        }))
    }

    /// Start the indexer.
    pub(in crate::server) fn start(&self, boot: Option<Boot>) {
        let inner = Arc::clone(&self.0);
        let spawned = std::thread::Builder::new()
            .name("ticket-index".into())
            .spawn(move || inner.run(|| served(boot.as_ref())));
        if let Err(err) = spawned {
            tracing::warn!("cannot start the indexer: {err}");
        }
    }

    /// End the work, and wait for the chunk being embedded.
    pub(in crate::server) fn stop(&self) {
        self.0.stop.store(true, Ordering::SeqCst);
        self.0.bell.notify_all();
        let deadline = Instant::now() + STOP_WAIT;
        while matches!(
            self.0.embedder.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        ) && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// `GET …/similar?q=`: the tickets closest in meaning, else those
    /// holding the words, and why.
    pub(in crate::server) async fn query(
        &self,
        project: SharedProject,
        text: &str,
        limit: Option<usize>,
    ) -> Result<Value, TicketError> {
        let text = clip(text).to_string();
        match self.by_meaning(&project, &text, limit).await? {
            Ok(data) => Ok(data),
            Err(reason) => words(project, text, reason, limit).await,
        }
    }

    async fn by_meaning(
        &self,
        project: &SharedProject,
        text: &str,
        limit: Option<usize>,
    ) -> Result<Result<Value, Reason>, TicketError> {
        if !self.0.present() {
            return Ok(Err(Reason::ModelMissing));
        }
        let slot = Arc::clone(&self.0.slots).acquire_owned();
        let Ok(Ok(slot)) = tokio::time::timeout(QUERY_WAIT, slot).await else {
            return Ok(Err(Reason::Busy));
        };
        let pipeline = self.0.spec.pipeline_identity();
        let (vectors, stale) = run_core(Arc::clone(project), move |resolved| {
            Ok((
                resolved.store.live_embedding_vectors(&pipeline)?,
                resolved.store.stale_embedding_tickets(&pipeline)?.len(),
            ))
        })
        .await?;
        if vectors.is_empty() {
            return Ok(Err(Reason::IndexMissing));
        }
        let inner = Arc::clone(&self.0);
        let text = text.to_string();
        // Held to the end of the work, even when the asker is gone.
        let ranked = detached(move || {
            let _slot = slot;
            inner.waiting.fetch_add(1, Ordering::SeqCst);
            let query = std::panic::catch_unwind(AssertUnwindSafe(|| inner.embed(&text)));
            inner.waiting.fetch_sub(1, Ordering::SeqCst);
            let query = query.unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
            rank_query(&vectors, query)
        })
        .await
        .and_then(|ranked| ranked);
        let ranked = match ranked {
            Ok(ranked) => ranked,
            Err(err) => {
                tracing::warn!("similarity search failed: {err}");
                return Ok(Err(Reason::EngineFailed));
            }
        };
        run_core(Arc::clone(project), move |resolved| {
            let total = ranked.len();
            let window = match limit.unwrap_or(SIMILAR_DEFAULT_LIMIT) {
                0 => total,
                limit => limit,
            };
            let mut rows = Vec::new();
            for (id, score) in ranked.into_iter().take(window) {
                if let Some(ticket) = live(&resolved.store, &id)? {
                    rows.push(json!({
                        "id": ticket.id,
                        "title": ticket.title,
                        "status": ticket.status,
                        "score": score,
                    }));
                }
            }
            Ok(Ok(json!({
                "engine": "embeddings",
                "reason": null,
                "shown": rows.len(),
                "rows": rows,
                "total": total,
                "stale": stale,
            })))
        })
        .await
    }

    /// `GET …/tasks/{id}/similar`: the `ticket similar` core, else title
    /// matches, and why. Only the core's `Invalid` class falls back (no
    /// index, no model, a ticket never built); anything else is the answer.
    pub(in crate::server) fn of_ticket(
        &self,
        resolved: &ResolvedProject,
        id: &str,
        limit: Option<usize>,
    ) -> Result<Output, TicketError> {
        let root = self.0.root.as_deref().unwrap_or(Path::new(""));
        match similar_with(
            resolved,
            &self.0.spec,
            root,
            id,
            limit.unwrap_or(SIMILAR_DEFAULT_LIMIT),
        ) {
            Err(err) if err.kind == ErrorKind::Invalid => {
                let reason = if !self.0.present() {
                    Reason::ModelMissing
                } else if resolved.store.embedding_chunk_counts()?.total == 0 {
                    Reason::IndexMissing
                } else {
                    Reason::TicketNotIndexed
                };
                let mut out =
                    similar_fts_with(resolved, id, limit.unwrap_or(SIMILAR_FTS_DEFAULT_LIMIT))?;
                out.data["reason"] = json!(reason.as_str());
                Ok(out)
            }
            answer => answer,
        }
    }

    /// `GET …/index`.
    pub(in crate::server) fn state(
        &self,
        resolved: &ResolvedProject,
    ) -> Result<Value, TicketError> {
        let pipeline = self.0.spec.pipeline_identity();
        let stale = resolved.store.stale_embedding_tickets(&pipeline)?.len();
        Ok(json!({
            "available": true,
            "automatic": self.0.automatic,
            "model": {
                "name": self.0.spec.name,
                "size": self.0.spec.files.iter().map(|file| file.size).sum::<u64>(),
                "present": self.0.present(),
            },
            "tickets": { "live": resolved.store.ticket_count()?, "stale": stale },
            "job": self.0.job_json(&resolved.shortcode),
        }))
    }

    /// `POST …/index`: fetch the model if it is missing, and index this
    /// project. Returns at once; asking again while it waits or runs changes
    /// nothing.
    pub(in crate::server) fn request_build(
        &self,
        resolved: &ResolvedProject,
    ) -> Result<(), TicketError> {
        self.want(&resolved.shortcode, &resolved.root);
        Ok(())
    }

    fn want(&self, project: &str, root: &Path) {
        let mut jobs = lock(&self.0.jobs);
        jobs.failed.remove(project);
        if !jobs.wanted.iter().any(|(code, _)| code == project) {
            jobs.wanted.push((project.to_string(), root.to_path_buf()));
        }
        drop(jobs);
        self.0.bell.notify_all();
    }
}

/// The model: the production pin. A debug build takes another from the JSON
/// file `$TICKET_TEST_EMBED_MODEL` names, so that the server's tests run on
/// the committed fixture and never on the network.
fn model_spec() -> Result<ModelSpec, TicketError> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("TICKET_TEST_EMBED_MODEL") {
        let text = std::fs::read_to_string(path)?;
        return serde_json::from_str(&text)
            .map_err(|err| TicketError::new(ErrorKind::Invalid, format!("test model: {err}")));
    }
    Ok(production_model())
}

/// The projects this server reaches.
fn served(boot: Option<&Boot>) -> Vec<inbox::Target> {
    let Ok(registry) = Registry::default_path().and_then(Registry::at) else {
        return Vec::new();
    };
    inbox::targets(
        &registry,
        boot.map(|boot| (boot.shortcode.as_str(), boot.root.as_path())),
    )
}

fn live(store: &Store, id: &str) -> Result<Option<Ticket>, TicketError> {
    Ok(store
        .get_ticket(id)?
        .filter(|ticket| ticket.deleted_at.is_none()))
}

fn stopping() -> TicketError {
    TicketError::new(ErrorKind::Io, "the server is shutting down")
}

impl Inner {
    /// The model files are there (their content is checked when loaded).
    fn present(&self) -> bool {
        self.root
            .as_deref()
            .is_some_and(|root| model_present(&self.spec, root))
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// One text's vector, loading the model first if need be. A model that
    /// does not load is tried again after [`RETRY`], or by a build.
    fn embed(&self, text: &str) -> Result<Vec<f32>, TicketError> {
        let mut loaded = self.embedder.lock().unwrap_or_else(|poisoned| {
            // An inference panicked: start over with a fresh model.
            self.embedder.clear_poison();
            let mut loaded = poisoned.into_inner();
            *loaded = Loaded::No;
            loaded
        });
        if self.stopped() {
            return Err(stopping());
        }
        let retry = match &*loaded {
            Loaded::No => true,
            Loaded::Yes(_) => false,
            Loaded::Failed { at, .. } => at.elapsed() >= RETRY,
        };
        if retry {
            *loaded = match self.load() {
                Ok(embedder) => Loaded::Yes(Box::new(embedder)),
                Err(error) => Loaded::Failed {
                    at: Instant::now(),
                    error,
                },
            };
        }
        match &mut *loaded {
            Loaded::Yes(embedder) => embedder.embed(text),
            Loaded::Failed { error, .. } => {
                Err(TicketError::new(error.kind, error.message.clone()))
            }
            Loaded::No => Err(TicketError::new(ErrorKind::Io, "the model is not loaded")),
        }
    }

    fn load(&self) -> Result<Embedder, TicketError> {
        let missing = || {
            TicketError::new(
                ErrorKind::Invalid,
                "the embedding model is missing, or its files are not the pinned ones",
            )
        };
        let root = self.root.as_deref().ok_or_else(missing)?;
        let dir = verified_dir(&self.spec, root)?.ok_or_else(missing)?;
        Embedder::load(&dir, &self.spec.onnx_path)
    }

    fn job_json(&self, project: &str) -> Value {
        let jobs = lock(&self.jobs);
        let job = |state: &str, done: u64, total: u64, error: Option<&String>| json!({ "state": state, "done": done, "total": total, "error": error });
        match &jobs.running {
            Some(running) if running.project == project => {
                job(running.step, running.done, running.total, None)
            }
            _ if jobs.wanted.iter().any(|(code, _)| code == project) => job("queued", 0, 0, None),
            _ => match jobs.failed.get(project) {
                Some(error) => job("failed", 0, 0, Some(error)),
                None => job("idle", 0, 0, None),
            },
        }
    }

    fn progress(&self, project: &str, step: &'static str, done: u64, total: u64) {
        lock(&self.jobs).running = Some(Running {
            project: project.to_string(),
            step,
            done,
            total,
        });
    }

    /// The indexer.
    fn run(&self, targets: impl Fn() -> Vec<inbox::Target>) {
        let mut watches: HashMap<PathBuf, Watch> = HashMap::new();
        loop {
            let asked = self.next_asked();
            if self.stopped() {
                return;
            }
            match asked {
                Some((project, root)) => {
                    let built = self.guarded(|| self.build(&project, &root));
                    let mut jobs = lock(&self.jobs);
                    jobs.running = None;
                    if let Err(err) = built {
                        tracing::warn!("building the index of {project} failed: {err}");
                        jobs.failed.insert(project, err.message);
                    }
                }
                None => self.freshen(&targets, &mut watches),
            }
        }
    }

    /// The next build asked for; `None` after a tick without one.
    fn next_asked(&self) -> Option<(String, PathBuf)> {
        let mut jobs = lock(&self.jobs);
        if jobs.wanted.is_empty() && !self.stopped() {
            jobs = match self.bell.wait_timeout(jobs, TICK) {
                Ok((jobs, _)) => jobs,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
        if jobs.wanted.is_empty() {
            return None;
        }
        let next = jobs.wanted.remove(0);
        // Still on its way, for whoever asks between two steps.
        jobs.running = Some(Running {
            project: next.0.clone(),
            step: "queued",
            done: 0,
            total: 0,
        });
        Some(next)
    }

    /// Run `work`; a panic in it is its error.
    fn guarded<T>(&self, work: impl FnOnce() -> Result<T, TicketError>) -> Result<T, TicketError> {
        std::panic::catch_unwind(AssertUnwindSafe(work))
            .unwrap_or_else(|_| Err(TicketError::new(ErrorKind::Io, "the indexer panicked")))
    }

    /// A build that was asked for: the model, then the index.
    fn build(&self, project: &str, root: &Path) -> Result<(), TicketError> {
        let models = self.root.as_deref().ok_or_else(|| {
            TicketError::new(ErrorKind::Io, "there is no home directory for the model")
        })?;
        if verified_dir(&self.spec, models)?.is_none() {
            ensure_model_watched(&self.spec, models, false, &mut |done, total| {
                self.progress(project, "downloading", done, total);
                if self.stopped() {
                    return Err(stopping());
                }
                Ok(())
            })?;
        }
        // A model that failed to load has been repaired, or fails again now.
        {
            let mut loaded = lock(&self.embedder);
            if matches!(*loaded, Loaded::Failed { .. }) {
                *loaded = Loaded::No;
            }
        }
        self.progress(project, "indexing", 0, 0);
        if self.refresh(project, root, Pace::AskedFor)? {
            return Ok(());
        }
        Err(TicketError::new(
            ErrorKind::Storage,
            "the project's database is not at this version's schema",
        ))
    }

    /// Index the projects that moved, while the model is there.
    fn freshen(
        &self,
        targets: impl Fn() -> Vec<inbox::Target>,
        watches: &mut HashMap<PathBuf, Watch>,
    ) {
        if !self.automatic || !self.present() {
            return;
        }
        let targets = targets();
        watches.retain(|root, _| targets.iter().any(|target| target.root == *root));
        for target in targets {
            let watch = watches
                .entry(target.root.clone())
                .or_insert_with(|| Watch::new(&target.root));
            if !watch.due(Instant::now()) {
                continue;
            }
            // Taken before the work: what moves during it is seen next time.
            let moved = watch.moved.take();
            let done = self.guarded(|| {
                inbox::check_backing(&target)?;
                self.refresh(&target.shortcode, &target.root, Pace::Background)
            });
            lock(&self.jobs).running = None;
            watch.not_before = None;
            if let Err(err) = done {
                tracing::debug!("indexing {} put off: {err}", target.shortcode);
                watch.moved = moved;
                watch.not_before = Some(Instant::now() + RETRY);
            }
            if self.called_away() {
                // Whatever was left of it is found again.
                watch.moved = watch.moved.or(moved);
                return;
            }
        }
    }

    /// Background work gives way to a build that was asked for.
    fn called_away(&self) -> bool {
        self.stopped() || !lock(&self.jobs).wanted.is_empty()
    }

    /// Bring one project's index up to date. `false` when its database is
    /// not one this build may write.
    fn refresh(&self, project: &str, root: &Path, pace: Pace) -> Result<bool, TicketError> {
        let Some(store) = Store::open_for_indexing(root)? else {
            return Ok(false);
        };
        let pipeline = self.spec.pipeline_identity();
        let stale = store.stale_embedding_tickets(&pipeline)?;
        let gone = store.orphaned_embedding_tickets()?;
        if stale.is_empty() && gone.is_empty() {
            return Ok(true);
        }
        let total = stale.len() as u64;
        self.progress(project, "indexing", 0, total);
        store.ensure_embeddings_tables()?;
        if !gone.is_empty() {
            store.refresh_embeddings(&pipeline, 0, &[], &gone)?;
        }
        let mut done = 0;
        for batch in stale.chunks(BATCH) {
            // An `index build` in another process may be ahead.
            let still: HashSet<String> = store
                .stale_embedding_tickets(&pipeline)?
                .into_iter()
                .collect();
            let mut embedded: Vec<(Ticket, Vec<StoredChunk>)> = Vec::new();
            for id in batch {
                done += 1;
                if !still.contains(id) {
                    continue;
                }
                let Some(ticket) = live(&store, id)? else {
                    continue;
                };
                // The same text has the same vector: a status move embeds
                // nothing.
                let held: HashMap<String, Vec<u8>> =
                    store.stored_vectors(id, &pipeline)?.into_iter().collect();
                let chunks = embed_ticket(&ticket, |text| match held.get(text) {
                    Some(vector) => Ok(vector.clone()),
                    None => self.embed_at(text, pace),
                })?;
                embedded.push((ticket, chunks));
                self.progress(project, "indexing", done, total);
            }
            let rows: Vec<NewTicketEmbedding<'_>> = embedded
                .iter()
                .map(|(ticket, chunks)| NewTicketEmbedding {
                    ticket: &ticket.id,
                    revision: &ticket.revision,
                    chunks: chunks.iter().map(StoredChunk::row).collect(),
                })
                .collect();
            let dims = rows
                .iter()
                .find_map(|row| row.chunks.first())
                .map_or(0, |chunk| chunk.vec.len() / size_of::<f32>());
            if !rows.is_empty() {
                store.refresh_embeddings(&pipeline, dims, &rows, &[])?;
            }
            if self.stopped() || (pace == Pace::Background && self.called_away()) {
                break;
            }
        }
        Ok(true)
    }

    fn embed_at(&self, text: &str, pace: Pace) -> Result<Vec<u8>, TicketError> {
        while self.waiting.load(Ordering::SeqCst) > 0 && !self.stopped() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let started = Instant::now();
        let vector = encode_vec(&self.embed(text)?);
        if pace == Pace::Background {
            std::thread::sleep((started.elapsed() * REST).min(REST_MAX));
        }
        Ok(vector)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::testing;

    fn engine(root: &Path, automatic: bool) -> Engine {
        let mut spec = production_model();
        // Present (that is all the gate looks at) and not loadable.
        spec.files.truncate(1);
        let file = spec.cache_dir(root).join(&spec.files[0].path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, b"no model").unwrap();
        Engine::new(spec, Some(root.to_path_buf()), automatic)
    }

    #[test]
    fn a_project_is_indexed_once_it_rests() {
        let dir = tempfile::tempdir().unwrap();
        testing::create_at_version(dir.path(), crate::consts::STORAGE_SCHEMA_VERSION).unwrap();
        let mut watch = Watch::new(dir.path());
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        assert!(!watch.due(at(0)), "just seen");
        assert!(!watch.due(at(1)));
        assert!(watch.due(at(2)));
        watch.moved = None;
        assert!(!watch.due(at(60)), "nothing moved");

        // Writes that never stop are not waited out.
        let writer = Store::open(dir.path()).unwrap();
        for second in 100..129 {
            writer
                .create_ticket(
                    "TCK",
                    crate::store::NewTicket {
                        title: format!("Ticket {second}"),
                        status: crate::model::TicketStatus::Todo,
                        theme: None,
                        release: None,
                    },
                )
                .unwrap();
            assert!(!watch.due(at(second)), "{second}");
        }
        assert!(watch.due(at(130)));

        // After a failure it is left alone for a while.
        watch.not_before = Some(at(200));
        assert!(!watch.due(at(199)));
        assert!(watch.due(at(200)));
    }

    /// The gates of the background work: the opt-out, and a model.
    #[test]
    fn nothing_runs_on_its_own_without_the_model_or_when_opted_out() {
        let models = tempfile::tempdir().unwrap();
        let asked = || -> Vec<inbox::Target> { panic!("looked for projects") };
        engine(models.path(), false)
            .0
            .freshen(asked, &mut HashMap::new());
        std::fs::remove_dir_all(models.path()).unwrap();
        let spec = production_model();
        Engine::new(spec, Some(models.path().to_path_buf()), true)
            .0
            .freshen(asked, &mut HashMap::new());
        assert!(!models.path().exists(), "and nothing is fetched");
    }

    /// A model that does not load is not tried for every text.
    #[test]
    fn a_model_that_fails_to_load_is_left_alone_for_a_while() {
        let models = tempfile::tempdir().unwrap();
        let engine = engine(models.path(), true);
        let message = engine.0.embed("text").unwrap_err().message;
        assert!(matches!(*lock(&engine.0.embedder), Loaded::Failed { .. }));
        std::fs::remove_dir_all(models.path()).unwrap();
        assert_eq!(engine.0.embed("text").unwrap_err().message, message);
        engine.stop();
        assert_eq!(
            engine.0.embed("text").unwrap_err().message,
            stopping().message
        );
    }

    #[test]
    fn a_build_waits_its_turn_once_and_its_failure_is_shown_until_the_next() {
        let models = tempfile::tempdir().unwrap();
        let engine = engine(models.path(), true);
        let state = |engine: &Engine| engine.0.job_json("TCK")["state"].clone();
        assert_eq!(state(&engine), "idle");
        let dir = tempfile::tempdir().unwrap();
        testing::create_at_version(dir.path(), crate::consts::STORAGE_SCHEMA_VERSION).unwrap();
        for _ in 0..2 {
            engine.want("TCK", dir.path());
        }
        assert_eq!(state(&engine), "queued");
        assert!(engine.0.called_away());
        let (project, _) = engine.0.next_asked().unwrap();
        assert_eq!(project, "TCK");
        assert!(!engine.0.called_away());
        assert_eq!(state(&engine), "queued");
        engine.0.progress("TCK", "downloading", 5, 10);
        assert_eq!(
            engine.0.job_json("TCK"),
            json!({ "state": "downloading", "done": 5, "total": 10, "error": null })
        );
        assert_eq!(engine.0.job_json("OTH")["state"], "idle");
        let mut jobs = lock(&engine.0.jobs);
        jobs.running = None;
        jobs.failed.insert("TCK".into(), "no disk".into());
        drop(jobs);
        assert_eq!(engine.0.job_json("TCK")["error"], "no disk");
        engine.want("TCK", dir.path());
        assert_eq!(state(&engine), "queued");
    }
}
