//! `GET /api/events` (TCK-st5d): the cross-project change feed. One event stream
//! that says WHICH project changed, so a client following every project
//! (the questions inbox, the menubar) never opens one feed per project.
//!
//! ## Wire contract
//!
//! Named events with a JSON `data:` payload and no `id:` — nothing is
//! replayed, a (re)connecting client refetches on `hello`:
//!
//! ```jsonc
//! {"type":"hello","fallback":{"poll_ms":10000}}
//! {"type":"project","project":"TCK","kind":"changed"}
//! {"type":"projects","kind":"changed"}   // the registry changed
//! {"type":"gap","missed":3}              // a slow client lost frames: refetch
//! ```
//!
//! Heartbeats, shutdown and headers are the project feed's
//! ([`super::events`]). `hello` is sent once the watcher knows every
//! project's current state, so a change the client has not fetched by then
//! is always announced.
//!
//! ## One watcher, while anyone listens
//!
//! The first subscriber starts it, the last one to leave stops it; both
//! happen under [`GlobalFeed`]'s lock, and every watcher has a channel of
//! its own, so a subscriber arriving while one stops gets a fresh one. Once
//! a second it stats the registry and asks one [`ChangeProbe`] per project
//! whether anyone committed (this server's own writes included): no project
//! hub is created, nothing is opened for writing or migrated, and a
//! database that is missing or unreadable is tried again on later ticks.
//! Several commits in one tick are one frame. Probes run on threads of their
//! own, at most one each, so a project that hangs delays only itself.
//!
//! Blind spot: a mirror file edited on disk changes no database until the
//! next command or request imports it.

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use axum::extract::State;
use axum::response::sse::Event as SseEvent;
use axum::response::Response;
use futures_util::stream;
use serde_json::json;
use tokio::sync::{broadcast, mpsc, oneshot, watch};

use crate::project::registry::Registry;
use crate::questions::inbox;
use crate::store::{ChangeProbe, FileId};

use super::events::{self, GapReason};
use super::{AppState, Boot};

/// How often the watcher looks.
const TICK: Duration = Duration::from_secs(1);

/// How long `hello` waits for a project that does not answer its first
/// probe; its answer is then announced as a change.
const BASELINE: Duration = Duration::from_secs(2);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What the watcher announces.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Change {
    Project(String),
    Projects,
}

impl Change {
    fn frame(&self) -> SseEvent {
        let (event, data) = match self {
            Change::Project(code) => (
                "project",
                json!({"type": "project", "project": code, "kind": "changed"}),
            ),
            Change::Projects => ("projects", json!({"type": "projects", "kind": "changed"})),
        };
        SseEvent::default().event(event).data(data.to_string())
    }
}

fn hello_frame() -> SseEvent {
    let data = json!({
        "type": "hello",
        "fallback": { "poll_ms": events::HELLO_FALLBACK_MS },
    });
    SseEvent::default().event("hello").data(data.to_string())
}

/// `GET /api/events`.
pub(super) async fn endpoint(State(state): State<AppState>) -> Response {
    let registry = match Registry::default_path() {
        Ok(path) => RegistryProbe::new(path, state.boot().cloned()),
        Err(err) => return super::api::error_response(err),
    };
    let subscription = state.feed.subscribe(|line| {
        let watcher = Watcher::new(registry, line.changes, line.ready);
        tokio::spawn(watcher.run(line.stop, state.shutdown_signal()));
    });
    events::sse_response(stream::unfold(subscription, |mut subscription| async {
        let frame = subscription.next().await?;
        Some((Ok::<_, Infallible>(frame), subscription))
    }))
}

// --- subscriptions ----------------------------------------------------------

/// The feed's subscribers and, while there are any, their watcher.
#[derive(Debug, Clone, Default)]
pub(super) struct GlobalFeed(Arc<Mutex<Subscribers>>);

#[derive(Debug, Default)]
struct Subscribers {
    count: usize,
    watcher: Option<Watching>,
}

/// The subscriber side of a running watcher. Dropping it stops the watcher.
#[derive(Debug)]
struct Watching {
    /// Weak: when the watcher ends on its own (shutdown) the channel closes
    /// and its subscribers' event streams end with it.
    changes: broadcast::WeakSender<Change>,
    ready: watch::Receiver<bool>,
    _stop: oneshot::Sender<()>,
}

/// The watcher side.
struct Line {
    changes: broadcast::Sender<Change>,
    /// Turns true once the watcher's baseline stands.
    ready: watch::Sender<bool>,
    /// Resolves when the last subscriber has left.
    stop: oneshot::Receiver<()>,
}

impl GlobalFeed {
    /// Join the running watcher, or have `start` start one.
    fn subscribe(&self, start: impl FnOnce(Line)) -> Subscription {
        let mut subscribers = lock(&self.0);
        let running = subscribers.watcher.as_ref().and_then(|watching| {
            let changes = watching.changes.upgrade()?;
            Some((changes.subscribe(), watching.ready.clone()))
        });
        let (changes, ready) = running.unwrap_or_else(|| {
            let (changes, received) = broadcast::channel(events::BROADCAST_CAPACITY);
            let (set_ready, ready) = watch::channel(false);
            let (stopper, stop) = oneshot::channel();
            subscribers.watcher = Some(Watching {
                changes: changes.downgrade(),
                ready: ready.clone(),
                _stop: stopper,
            });
            start(Line {
                changes,
                ready: set_ready,
                stop,
            });
            (received, ready)
        });
        subscribers.count += 1;
        Subscription {
            changes,
            ready,
            greeted: false,
            _seat: Seat(self.clone()),
        }
    }
}

/// Held by a live subscription; dropped with its event stream (client gone,
/// server shutdown).
#[derive(Debug)]
struct Seat(GlobalFeed);

impl Drop for Seat {
    fn drop(&mut self) {
        let mut subscribers = lock(&self.0 .0);
        subscribers.count = subscribers.count.saturating_sub(1);
        if subscribers.count == 0 {
            subscribers.watcher = None;
        }
    }
}

/// One client's end of the feed.
#[derive(Debug)]
struct Subscription {
    changes: broadcast::Receiver<Change>,
    ready: watch::Receiver<bool>,
    greeted: bool,
    _seat: Seat,
}

impl Subscription {
    /// The next frame; `None` ends the event stream.
    async fn next(&mut self) -> Option<SseEvent> {
        if !self.greeted {
            self.ready.wait_for(|ready| *ready).await.ok()?;
            self.greeted = true;
            return Some(hello_frame());
        }
        match self.changes.recv().await {
            Ok(change) => Some(change.frame()),
            Err(broadcast::error::RecvError::Lagged(missed)) => {
                Some(events::gap_frame(GapReason::Lagged(missed)))
            }
            Err(broadcast::error::RecvError::Closed) => None,
        }
    }
}

// --- the watcher ------------------------------------------------------------

/// What one probe found.
#[derive(Debug)]
enum Polled {
    Registry(RegistryPoll),
    Project {
        shortcode: String,
        root: PathBuf,
        changed: bool,
    },
}

/// One watched project. The probe is shared with the thread polling it.
#[derive(Debug)]
struct Slot {
    shortcode: String,
    root: PathBuf,
    probe: Arc<Mutex<ChangeProbe>>,
    polled: bool,
}

#[derive(Debug)]
struct Watcher {
    changes: broadcast::Sender<Change>,
    ready: watch::Sender<bool>,
    registry: Arc<Mutex<RegistryProbe>>,
    /// The registry has been looked at once.
    registry_polled: bool,
    slots: Vec<Slot>,
    found: mpsc::UnboundedSender<Polled>,
    finds: Option<mpsc::UnboundedReceiver<Polled>>,
}

impl Watcher {
    fn new(
        registry: RegistryProbe,
        changes: broadcast::Sender<Change>,
        ready: watch::Sender<bool>,
    ) -> Watcher {
        let (found, finds) = mpsc::unbounded_channel();
        Watcher {
            changes,
            ready,
            registry: Arc::new(Mutex::new(registry)),
            registry_polled: false,
            slots: Vec::new(),
            found,
            finds: Some(finds),
        }
    }

    /// Watch until the last subscriber leaves or the server shuts down.
    async fn run(mut self, mut stop: oneshot::Receiver<()>, mut shutdown: watch::Receiver<bool>) {
        let Some(mut finds) = self.finds.take() else {
            return;
        };
        let down = async move {
            let _ = shutdown.wait_for(|down| *down).await;
        };
        let baseline = tokio::time::sleep(BASELINE);
        tokio::pin!(down, baseline);
        let mut ticks = tokio::time::interval(TICK);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = &mut stop => return,
                () = &mut down => return,
                _ = ticks.tick() => self.poll(),
                Some(polled) = finds.recv() => self.absorb(polled),
                () = &mut baseline, if !self.is_ready() => self.set_ready(),
            }
        }
    }

    fn is_ready(&self) -> bool {
        *self.ready.borrow()
    }

    fn set_ready(&self) {
        self.ready.send_replace(true);
    }

    /// Announce a change; before `hello` there is nobody to tell.
    fn announce(&self, change: Change) {
        if self.is_ready() {
            // An error means no subscriber: the watcher is about to stop.
            let _ = self.changes.send(change);
        }
    }

    /// One tick: start every probe that is not still running.
    fn poll(&self) {
        // The probe is in use while its thread holds a clone; a thread that
        // panicked has dropped its own.
        if Arc::strong_count(&self.registry) == 1 {
            let registry = Arc::clone(&self.registry);
            let found = self.found.clone();
            on_thread(move || {
                let polled = lock(&registry).poll();
                drop(registry);
                let _ = found.send(Polled::Registry(polled));
            });
        }
        for slot in &self.slots {
            self.poll_slot(slot);
        }
    }

    fn poll_slot(&self, slot: &Slot) {
        if Arc::strong_count(&slot.probe) > 1 {
            return;
        }
        let probe = Arc::clone(&slot.probe);
        let found = self.found.clone();
        let (shortcode, root) = (slot.shortcode.clone(), slot.root.clone());
        on_thread(move || {
            let changed = lock(&probe).poll();
            drop(probe);
            let _ = found.send(Polled::Project {
                shortcode,
                root,
                changed,
            });
        });
    }

    fn absorb(&mut self, polled: Polled) {
        match polled {
            Polled::Registry(poll) => {
                self.registry_polled = true;
                match poll {
                    RegistryPoll::Same => {}
                    RegistryPoll::Unreadable => self.announce(Change::Projects),
                    RegistryPoll::Projects(projects) => {
                        self.announce(Change::Projects);
                        self.watch_projects(projects);
                    }
                }
            }
            Polled::Project {
                shortcode,
                root,
                changed,
            } => {
                let slot = self
                    .slots
                    .iter_mut()
                    .find(|slot| slot.shortcode == shortcode && slot.root == root);
                // A project dropped from the registry meanwhile is not news.
                if let Some(slot) = slot {
                    slot.polled = true;
                    if changed {
                        self.announce(Change::Project(shortcode));
                    }
                }
            }
        }
        if !self.is_ready() && self.registry_polled && self.slots.iter().all(|slot| slot.polled) {
            self.set_ready();
        }
    }

    /// Follow the registry: keep the probes of the projects that stayed,
    /// start the new ones right away. A new project's first probe counts as
    /// a change, which covers what it committed before anyone watched it.
    fn watch_projects(&mut self, projects: Vec<(String, PathBuf)>) {
        let mut old = std::mem::take(&mut self.slots);
        for (shortcode, root) in projects {
            let kept = old
                .iter()
                .position(|slot| slot.shortcode == shortcode && slot.root == root);
            match kept {
                Some(index) => self.slots.push(old.swap_remove(index)),
                None => {
                    let slot = Slot {
                        probe: Arc::new(Mutex::new(ChangeProbe::new(&root))),
                        shortcode,
                        root,
                        polled: false,
                    };
                    self.poll_slot(&slot);
                    self.slots.push(slot);
                }
            }
        }
        retire(old);
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        retire(std::mem::take(&mut self.slots));
    }
}

/// Close probes off the async workers: closing a database can touch disk.
fn retire(slots: Vec<Slot>) {
    if !slots.is_empty() {
        on_thread(move || drop(slots));
    }
}

/// Run a probe on a thread of its own, not on the runtime's blocking pool
/// (see [`super::inbox`]). When no thread can be started the work is
/// dropped; the next tick tries again.
fn on_thread(job: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("ticket-watch".into())
        .spawn(job);
}

// --- the registry probe -----------------------------------------------------

/// What identifies one state of the registry file; `None` when there is no
/// such file. It is replaced by rename on every save.
type FileState = Option<(FileId, u64, Option<SystemTime>)>;

/// Watches the registry file.
#[derive(Debug)]
struct RegistryProbe {
    path: PathBuf,
    boot: Option<Boot>,
    /// `None` before the first poll.
    seen: Option<FileState>,
    /// The last load succeeded.
    loaded: bool,
}

#[derive(Debug)]
enum RegistryPoll {
    Same,
    /// It changed and cannot be read.
    Unreadable,
    /// It changed, or can be read again.
    Projects(Vec<(String, PathBuf)>),
}

impl RegistryProbe {
    fn new(path: PathBuf, boot: Option<Boot>) -> RegistryProbe {
        RegistryProbe {
            path,
            boot,
            seen: None,
            loaded: false,
        }
    }

    fn poll(&mut self) -> RegistryPoll {
        // Before the read: a save in between shows up on the next tick.
        let state: FileState = std::fs::metadata(&self.path).ok().and_then(|meta| {
            let file = FileId::from_metadata(&meta)?;
            Some((file, meta.len(), meta.modified().ok()))
        });
        let changed = self.seen != Some(state);
        if !changed && self.loaded {
            return RegistryPoll::Same;
        }
        self.seen = Some(state);
        match Registry::at(&self.path) {
            Ok(registry) => {
                self.loaded = true;
                let boot = self
                    .boot
                    .as_ref()
                    .map(|boot| (boot.shortcode.as_str(), boot.root.as_path()));
                RegistryPoll::Projects(
                    inbox::targets(&registry, boot)
                        .into_iter()
                        .map(|target| (target.shortcode, target.root))
                        .collect(),
                )
            }
            Err(_) => {
                self.loaded = false;
                if changed {
                    RegistryPoll::Unreadable
                } else {
                    RegistryPoll::Same
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::registry::RegistryEntry;
    use crate::store::Store;

    const SOON: Duration = Duration::from_secs(60);

    /// The channels of a watcher that only exists as its line.
    fn line(feed: &GlobalFeed) -> (Subscription, Option<Line>) {
        let mut started = None;
        let subscription = feed.subscribe(|line| started = Some(line));
        (subscription, started)
    }

    async fn next(subscription: &mut Subscription) -> Option<String> {
        tokio::time::timeout(SOON, subscription.next())
            .await
            .expect("a frame or the end")
            .map(|frame| format!("{frame:?}"))
    }

    /// One watcher for any number of subscribers; it stops with the last
    /// one, and whoever comes after that gets a watcher of its own, even
    /// while the old one has not noticed yet.
    #[tokio::test]
    async fn the_watcher_lives_as_long_as_its_subscribers() {
        let feed = GlobalFeed::default();
        let (first, started) = line(&feed);
        let mut old = started.expect("the first subscriber starts it");
        let (second, started) = line(&feed);
        assert!(started.is_none(), "the second one joins");
        drop(first);
        assert!(old.stop.try_recv() == Err(oneshot::error::TryRecvError::Empty));
        drop(second);
        assert!(old.stop.try_recv() == Err(oneshot::error::TryRecvError::Closed));

        // `old` still exists: it is "stopping".
        let (mut third, started) = line(&feed);
        let new = started.expect("a watcher of its own");
        new.ready.send_replace(true);
        assert!(next(&mut third).await.expect("hello").contains("hello"));
        new.changes.send(Change::Projects).expect("subscribed");
        assert!(next(&mut third).await.expect("frame").contains("projects"));
    }

    /// A watcher that ends by itself (shutdown, a panic) ends its event streams;
    /// the next subscriber starts another.
    #[tokio::test]
    async fn a_dead_watcher_ends_its_streams_and_is_replaced() {
        let feed = GlobalFeed::default();
        let (mut greeted, started) = line(&feed);
        let watcher = started.expect("started");
        watcher.ready.send_replace(true);
        assert!(next(&mut greeted).await.is_some());
        drop(watcher);
        assert_eq!(next(&mut greeted).await, None);

        let (mut waiting, started) = line(&feed);
        drop(started.expect("started again"));
        assert_eq!(next(&mut waiting).await, None, "no hello without a watcher");
        drop(greeted);
        let (_joined, started) = line(&feed);
        assert!(started.is_some());
    }

    /// A client that cannot keep up is told how many frames it lost.
    #[tokio::test]
    async fn a_lagging_subscriber_gets_a_gap() {
        let feed = GlobalFeed::default();
        let (mut slow, started) = line(&feed);
        let watcher = started.expect("started");
        watcher.ready.send_replace(true);
        assert!(next(&mut slow).await.expect("hello").contains("hello"));
        for _ in 0..events::BROADCAST_CAPACITY + 3 {
            watcher.changes.send(Change::Projects).expect("subscribed");
        }
        let frame = next(&mut slow).await.expect("gap");
        assert!(frame.contains("gap") && frame.contains("missed"), "{frame}");
        assert!(next(&mut slow).await.expect("tail").contains("projects"));
    }

    /// The real watcher, over an injected registry: its task ends when the
    /// last subscriber leaves, and on shutdown.
    #[tokio::test]
    async fn the_watcher_task_ends() {
        let dir = tempfile::tempdir().expect("tempdir");
        drop(Store::open(dir.path()).expect("database"));
        let path = dir.path().join("projects.toml");
        let mut registry = Registry::at(&path).expect("registry");
        registry.upsert(RegistryEntry {
            shortcode: "TCK".into(),
            path: dir.path().to_path_buf(),
            task_dir: dir.path().join("docs/tasks"),
            registered_at: "2026-01-01T00:00:00Z".into(),
        });
        registry.save().expect("save");

        for leave in [true, false] {
            let feed = GlobalFeed::default();
            let (down, shutdown) = watch::channel(false);
            let (mut subscription, started) = line(&feed);
            let line = started.expect("started");
            let probe = RegistryProbe::new(path.clone(), None);
            let watcher = Watcher::new(probe, line.changes, line.ready);
            let task = tokio::spawn(watcher.run(line.stop, shutdown));
            assert!(next(&mut subscription)
                .await
                .expect("hello")
                .contains("hello"));
            if leave {
                drop(subscription);
            } else {
                down.send_replace(true);
                assert_eq!(next(&mut subscription).await, None);
            }
            tokio::time::timeout(SOON, task)
                .await
                .expect("the watcher stopped")
                .expect("without a panic");
        }
    }

    /// A registry that blocks whoever reads it delays `hello` by the
    /// baseline, no longer, and does not keep the watcher alive.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_hanging_probe_delays_nothing_else() {
        let dir = tempfile::tempdir().expect("tempdir");
        let fifo = dir.path().join("projects.toml");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("mkfifo");
        assert!(made.success());
        let feed = GlobalFeed::default();
        let (_down, shutdown) = watch::channel(false);
        let (mut subscription, started) = line(&feed);
        let line = started.expect("started");
        let watcher = Watcher::new(RegistryProbe::new(fifo, None), line.changes, line.ready);
        let task = tokio::spawn(watcher.run(line.stop, shutdown));
        assert!(next(&mut subscription)
            .await
            .expect("hello")
            .contains("hello"));
        drop(subscription);
        tokio::time::timeout(SOON, task)
            .await
            .expect("the watcher stopped")
            .expect("without a panic");
    }

    /// The registry probe: quiet while nothing changes, and a file that
    /// turns unreadable is reported once and re-read until it can be.
    #[test]
    fn the_registry_probe_reports_each_change_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("projects.toml");
        let mut probe = RegistryProbe::new(
            path.clone(),
            Some(Boot {
                shortcode: "TCK".into(),
                root: dir.path().to_path_buf(),
            }),
        );
        let RegistryPoll::Projects(projects) = probe.poll() else {
            panic!("a missing registry is an empty one");
        };
        assert_eq!(projects.len(), 1, "the boot project");
        assert!(matches!(probe.poll(), RegistryPoll::Same));
        std::fs::write(&path, "not = [toml").expect("write");
        assert!(matches!(probe.poll(), RegistryPoll::Unreadable));
        assert!(matches!(probe.poll(), RegistryPoll::Same));
        std::fs::remove_file(&path).expect("rm");
        assert!(matches!(probe.poll(), RegistryPoll::Projects(_)));
        assert!(matches!(probe.poll(), RegistryPoll::Same));
    }
}
