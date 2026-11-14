//! The cross-process mirror lock (TCK-0136, SPEC §10).
//!
//! One advisory exclusive lock per project root serializes every mirror
//! batch across processes: the import pass, the DB write and the
//! regeneration of one mutation run as a unit, so a concurrent process can
//! never observe a file written between another process's DB commit and
//! its `mirror_state` upsert (the spurious "both sides changed" race), and
//! git subprocesses ([`super::git::run`]) never contend on one index.
//!
//! - **File:** `<root>/.ticket/ticket.db-mirror.lock`
//!   ([`MIRROR_LOCK_FILE`]). Never deleted — unlinking a flock file races
//!   a waiter onto a dead inode. Its contents are informational only: the
//!   holder rewrites `pid <n>\ncommand <args>\nsince <utc>\n` after
//!   acquiring, and a waiter quotes it.
//! - **Primitive:** `fs2::FileExt` (`flock` on unix, `LockFileEx` on
//!   Windows). The kernel releases it on process death, SIGKILL included —
//!   there is never a stale lock to clean up.
//! - **Waiting:** contention retries on a 10 ms → 200 ms backoff. The CLI
//!   waits **indefinitely**, printing `waiting for mirror lock held by pid
//!   N (<command>, since <utc>)` every [`MIRROR_LOCK_NOTICE`]. A caller
//!   inside [`with_wait_limit`] (the server's API cores, bounded by
//!   [`SERVER_LOCK_WAIT`]; a watcher's try-acquire with `Duration::ZERO`)
//!   gets a `Conflict` naming the holder once the limit passes.
//! - **Unsupported filesystems:** any lock error other than contention
//!   (ENOLCK/ENOTSUP on some network filesystems) proceeds **unlocked**
//!   with one stderr `warning:` per process — an advisory lock must never
//!   brick the tool.
//! - **Reentrancy:** a thread-local depth map keyed by lock path; a nested
//!   [`acquire`] on the same thread only increments the depth and the flock
//!   drops at depth 0 (flock is per open file description — a second
//!   open + flock in one process would deadlock against itself). The
//!   guard is `!Send`.
//! - **Ordering rule:** the lock is taken before any SQLite write
//!   transaction, never inside one (`debug_assert!` on
//!   [`crate::store::Store::is_autocommit`] at every real acquire).
//!
//! Test hooks (env, read per acquire): `TICKET_TEST_MIRROR_LOCK_NOTICE_MS`
//! (notice cadence) and `TICKET_TEST_SERVER_LOCK_WAIT_MS` (the server's
//! bound, see [`server_wait`]).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use fs2::FileExt;

use crate::clock::now_utc;
use crate::consts::{MIRROR_LOCK_FILE, MIRROR_LOCK_NOTICE, SERVER_LOCK_WAIT, TICKET_DIR_NAME};
use crate::error::{ErrorKind, TicketError};
use crate::project::resolution::ResolvedProject;

/// First and longest sleep of the contention backoff.
const BACKOFF_START: Duration = Duration::from_millis(10);
const BACKOFF_MAX: Duration = Duration::from_millis(200);

/// One held lock on this thread: the nesting depth and the locked file
/// (`None` = the unlocked fallback on a filesystem without flock).
struct Held {
    depth: usize,
    file: Option<File>,
}

thread_local! {
    static HELD: RefCell<HashMap<PathBuf, Held>> = RefCell::new(HashMap::new());
    static WAIT_LIMIT: Cell<Option<Duration>> = const { Cell::new(None) };
}

/// One unsupported-lock warning per process.
static UNSUPPORTED_WARNED: AtomicBool = AtomicBool::new(false);

/// RAII guard of the mirror lock (see the module docs). Dropping the last
/// guard of a path on this thread releases the flock.
#[must_use = "the mirror lock is released when the guard drops"]
pub struct MirrorLock {
    path: PathBuf,
    /// `!Send` + `!Sync`: the depth map is thread-local.
    _not_send: PhantomData<*const ()>,
}

impl std::fmt::Debug for MirrorLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MirrorLock")
            .field("path", &self.path)
            .finish()
    }
}

impl MirrorLock {
    fn new(path: PathBuf) -> MirrorLock {
        MirrorLock {
            path,
            _not_send: PhantomData,
        }
    }

    /// `true` while a real flock backs this guard (`false` in the
    /// unsupported-filesystem fallback, or after a failed reacquire).
    pub fn is_locked(&self) -> bool {
        HELD.with(|held| {
            held.borrow()
                .get(&self.path)
                .is_some_and(|entry| entry.file.is_some())
        })
    }

    /// Run `f` with the lock released, then reacquire it — for work that
    /// waits on a human (`$EDITOR`, the sync picker): an interactive
    /// session must not block other processes for minutes. When an outer
    /// guard on this thread also holds the lock (depth > 1) it cannot be
    /// released and `f` simply runs under it. Whatever another process did
    /// meanwhile is the caller's to re-check after this returns.
    pub fn released<R>(
        &mut self,
        resolved: &ResolvedProject,
        f: impl FnOnce() -> R,
    ) -> Result<R, TicketError> {
        let depth = HELD.with(|held| held.borrow().get(&self.path).map(|entry| entry.depth));
        if depth != Some(1) {
            return Ok(f());
        }
        if let Some(entry) = HELD.with(|held| held.borrow_mut().remove(&self.path)) {
            unlock(entry);
        }
        let out = f();
        let file = lock_fresh(&self.path, resolved.store.is_autocommit())?;
        register(&self.path, file);
        Ok(out)
    }
}

impl Drop for MirrorLock {
    fn drop(&mut self) {
        // `try_with`: a guard dropped during thread teardown must not panic.
        let _ = HELD.try_with(|held| {
            let mut held = held.borrow_mut();
            let release = match held.get_mut(&self.path) {
                Some(entry) => {
                    entry.depth = entry.depth.saturating_sub(1);
                    entry.depth == 0
                }
                None => false,
            };
            if release {
                if let Some(entry) = held.remove(&self.path) {
                    unlock(entry);
                }
            }
        });
    }
}

/// Release a hold explicitly (`LOCK_UN`) before closing the file: a child
/// process forked by another thread between our open and its exec holds a
/// duplicate of the descriptor, and a plain close would leave the lock
/// held until that child execs.
fn unlock(entry: Held) {
    if let Some(file) = entry.file {
        let _ = FileExt::unlock(&file);
    }
}

/// The lock file of a project root.
pub fn lock_path(root: &Path) -> PathBuf {
    root.join(TICKET_DIR_NAME).join(MIRROR_LOCK_FILE)
}

/// Acquire the mirror lock of `resolved`'s project (reentrant on this
/// thread). Waits per the thread's policy: indefinitely with a periodic
/// stderr notice, or up to the [`with_wait_limit`] bound and then a
/// `Conflict` naming the holder.
pub fn acquire(resolved: &ResolvedProject) -> Result<MirrorLock, TicketError> {
    acquire_at(&lock_path(&resolved.root), || {
        resolved.store.is_autocommit()
    })
}

/// [`acquire`] by project root, for callers without an open store
/// (TCK-0135: `ticket init`'s driver registration). No SQLite transaction
/// can be open there, so the autocommit precondition holds trivially.
pub fn acquire_root(root: &Path) -> Result<MirrorLock, TicketError> {
    acquire_at(&lock_path(root), || true)
}

fn acquire_at(path: &Path, autocommit: impl FnOnce() -> bool) -> Result<MirrorLock, TicketError> {
    let nested = HELD.with(|held| match held.borrow_mut().get_mut(path) {
        Some(entry) => {
            entry.depth += 1;
            true
        }
        None => false,
    });
    if nested {
        return Ok(MirrorLock::new(path.to_path_buf()));
    }
    let file = lock_fresh(path, autocommit())?;
    register(path, file);
    Ok(MirrorLock::new(path.to_path_buf()))
}

/// Record a fresh depth-1 hold of `path` on this thread.
fn register(path: &Path, file: Option<File>) {
    HELD.with(|held| {
        held.borrow_mut()
            .insert(path.to_path_buf(), Held { depth: 1, file });
    });
}

/// Open and flock `path`, waiting per the thread's policy. `Ok(None)` is
/// the unlocked fallback (open or lock unsupported — warned once).
fn lock_fresh(path: &Path, autocommit: bool) -> Result<Option<File>, TicketError> {
    debug_assert!(
        autocommit,
        "the mirror lock must be taken before any SQLite write transaction, never inside one"
    );
    let file = match OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
    {
        Ok(file) => file,
        Err(err) => {
            warn_unlocked(path, &err);
            return Ok(None);
        }
    };
    let limit = WAIT_LIMIT.get();
    let notice = notice_interval();
    let start = Instant::now();
    let mut next_notice = notice;
    let mut backoff = BACKOFF_START;
    loop {
        match try_lock(&file) {
            Ok(()) => {
                write_holder(&file);
                return Ok(Some(file));
            }
            Err(err) if is_contended(&err) => {
                let waited = start.elapsed();
                let mut sleep = backoff;
                match limit {
                    Some(limit) => {
                        if waited >= limit {
                            return Err(busy_error(path, waited));
                        }
                        sleep = sleep.min(limit - waited);
                    }
                    None => {
                        if waited >= next_notice {
                            emit_notice(format!(
                                "waiting for mirror lock held by {}",
                                describe_holder(&read_holder(path))
                            ));
                            next_notice += notice;
                        }
                    }
                }
                std::thread::sleep(sleep);
                backoff = (backoff * 2).min(BACKOFF_MAX);
            }
            Err(err) => {
                warn_unlocked(path, &err);
                return Ok(None);
            }
        }
    }
}

/// Run `f` with this thread's lock waits bounded by `limit` (restored on
/// exit, panics included). `Duration::ZERO` makes every fresh acquire a
/// single try. The server wraps every API core in [`server_wait`].
pub fn with_wait_limit<R>(limit: Duration, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Duration>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = WAIT_LIMIT.try_with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(WAIT_LIMIT.replace(Some(limit)));
    f()
}

/// The server's bound on an API request's lock wait: [`SERVER_LOCK_WAIT`],
/// or `$TICKET_TEST_SERVER_LOCK_WAIT_MS` (test hook).
pub fn server_wait() -> Duration {
    env_millis("TICKET_TEST_SERVER_LOCK_WAIT_MS").unwrap_or(SERVER_LOCK_WAIT)
}

fn notice_interval() -> Duration {
    #[cfg(test)]
    if let Some(interval) = tests::NOTICE_OVERRIDE.get() {
        return interval;
    }
    env_millis("TICKET_TEST_MIRROR_LOCK_NOTICE_MS").unwrap_or(MIRROR_LOCK_NOTICE)
}

fn env_millis(name: &str) -> Option<Duration> {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(Duration::from_millis)
}

fn try_lock(file: &File) -> std::io::Result<()> {
    #[cfg(test)]
    if let Some(code) = tests::INJECT_LOCK_ERROR.get() {
        return Err(std::io::Error::from_raw_os_error(code));
    }
    FileExt::try_lock_exclusive(file)
}

fn is_contended(err: &std::io::Error) -> bool {
    let contended = fs2::lock_contended_error();
    err.kind() == std::io::ErrorKind::WouldBlock
        || (err.raw_os_error().is_some() && err.raw_os_error() == contended.raw_os_error())
}

/// Rewrite the informational holder lines (best effort: a failure here
/// only makes a waiter's notice less specific).
fn write_holder(mut file: &File) {
    let info = format!(
        "pid {}\ncommand {}\nsince {}\n",
        std::process::id(),
        command_line(),
        now_utc()
    );
    let _ = file
        .set_len(0)
        .and_then(|()| file.seek(SeekFrom::Start(0)))
        .and_then(|_| file.write_all(info.as_bytes()));
}

/// This process's command line minus the binary, short and on one line.
fn command_line() -> String {
    let joined = std::env::args()
        .skip(1)
        .take(6)
        .collect::<Vec<_>>()
        .join(" ");
    let clean: String = joined
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut short: String = clean.chars().take(80).collect();
    if clean.chars().count() > 80 {
        short.push('…');
    }
    if short.is_empty() {
        "ticket".to_string()
    } else {
        format!("ticket {short}")
    }
}

/// The parsed holder lines of a lock file (any may be missing — the holder
/// rewrites them just after acquiring).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Holder {
    pub pid: Option<u32>,
    pub command: Option<String>,
    pub since: Option<String>,
}

/// Read the holder lines of the lock file at `path`.
pub fn read_holder(path: &Path) -> Holder {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut holder = Holder::default();
    for line in text.lines() {
        if let Some(pid) = line.strip_prefix("pid ") {
            holder.pid = pid.trim().parse().ok();
        } else if let Some(command) = line.strip_prefix("command ") {
            holder.command = Some(command.to_string());
        } else if let Some(since) = line.strip_prefix("since ") {
            holder.since = Some(since.trim().to_string());
        }
    }
    holder
}

/// `pid N (<command>, since <utc>)`, or a generic phrase when the holder
/// has not written its lines (yet).
fn describe_holder(holder: &Holder) -> String {
    match holder.pid {
        Some(pid) => format!(
            "pid {pid} ({}, since {})",
            holder.command.as_deref().unwrap_or("unknown command"),
            holder.since.as_deref().unwrap_or("unknown time")
        ),
        None => "another process".to_string(),
    }
}

/// The bounded wait ran out: a Conflict naming the holder (the server
/// answers it as 409 `ok:false` code `conflict`).
fn busy_error(path: &Path, waited: Duration) -> TicketError {
    let holder = read_holder(path);
    TicketError::new(
        ErrorKind::Conflict,
        format!(
            "the mirror lock is held by {} — another ticket process is writing this \
             project; retry in a moment",
            describe_holder(&holder)
        ),
    )
    .with_details(serde_json::json!({
        "lock": path.display().to_string(),
        "holder": {
            "pid": holder.pid,
            "command": holder.command,
            "since": holder.since,
        },
        "waited_ms": u64::try_from(waited.as_millis()).unwrap_or(u64::MAX),
    }))
}

fn emit_notice(line: String) {
    eprintln!("{line}");
    #[cfg(test)]
    tests::NOTICES.with(|notices| notices.borrow_mut().push(line));
}

fn warn_unlocked(path: &Path, err: &std::io::Error) {
    #[cfg(test)]
    tests::WARNINGS.with(|warnings| warnings.borrow_mut().push(err.to_string()));
    if UNSUPPORTED_WARNED.swap(true, Ordering::Relaxed) {
        return;
    }
    eprintln!(
        "warning: cannot lock {} ({err}) — proceeding without the mirror lock; concurrent \
         ticket processes on this project are not serialized",
        path.display()
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    thread_local! {
        pub(super) static NOTICE_OVERRIDE: Cell<Option<Duration>> = const { Cell::new(None) };
        pub(super) static INJECT_LOCK_ERROR: Cell<Option<i32>> = const { Cell::new(None) };
        pub(super) static NOTICES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        pub(super) static WARNINGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn lock_dir() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join(TICKET_DIR_NAME)).expect(".ticket");
        let path = lock_path(dir.path());
        (dir, path)
    }

    fn other_process_can_lock(path: &Path) -> bool {
        // A separate open file description contends exactly like another
        // process would.
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .expect("open");
        file.try_lock_exclusive().is_ok()
    }

    #[test]
    fn nested_acquire_does_not_deadlock_and_releases_at_depth_zero() {
        let (_dir, path) = lock_dir();
        let outer = acquire_at(&path, || true).expect("outer");
        assert!(outer.is_locked());
        {
            let inner = acquire_at(&path, || true).expect("nested acquire returns at once");
            assert!(inner.is_locked());
            let third = acquire_at(&path, || true).expect("third level");
            drop(third);
            drop(inner);
            assert!(!other_process_can_lock(&path), "still held at depth 1");
        }
        drop(outer);
        assert!(other_process_can_lock(&path), "released at depth 0");
        let holder = read_holder(&path);
        assert_eq!(holder.pid, Some(std::process::id()));
        assert!(holder.since.is_some() && holder.command.is_some());
    }

    #[test]
    fn a_waiter_prints_the_holder_and_acquires_after_release() {
        let (_dir, path) = lock_dir();
        let (held_tx, held_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let holder_path = path.clone();
        let holder = std::thread::spawn(move || {
            let guard = acquire_at(&holder_path, || true).expect("A acquires");
            held_tx.send(()).expect("signal");
            release_rx.recv().expect("release signal");
            drop(guard);
        });
        held_rx.recv().expect("A holds");

        let waiter_path = path.clone();
        let waiter = std::thread::spawn(move || {
            NOTICE_OVERRIDE.set(Some(Duration::from_millis(50)));
            let started = Instant::now();
            let guard = acquire_at(&waiter_path, || true).expect("B acquires eventually");
            let waited = started.elapsed();
            assert!(guard.is_locked());
            (waited, NOTICES.with(|notices| notices.borrow().clone()))
        });
        std::thread::sleep(Duration::from_millis(300));
        release_tx.send(()).expect("release A");
        holder.join().expect("A joins");
        let (waited, notices) = waiter.join().expect("B joins");
        assert!(waited >= Duration::from_millis(250), "B waited: {waited:?}");
        let expected = format!(
            "waiting for mirror lock held by pid {} (",
            std::process::id()
        );
        assert!(
            notices
                .iter()
                .any(|line| line.starts_with(&expected) && line.contains("since ")),
            "notice names the holder: {notices:?}"
        );
    }

    #[test]
    fn a_bounded_wait_answers_conflict_naming_the_holder() {
        let (_dir, path) = lock_dir();
        let guard = acquire_at(&path, || true).expect("A");
        let waiter_path = path.clone();
        let err = std::thread::spawn(move || {
            with_wait_limit(Duration::from_millis(80), || {
                acquire_at(&waiter_path, || true).map(|_| ())
            })
        })
        .join()
        .expect("join")
        .expect_err("bounded wait gives up");
        assert_eq!(err.kind, ErrorKind::Conflict);
        assert!(
            err.message
                .contains(&format!("held by pid {}", std::process::id())),
            "{}",
            err.message
        );
        // Try-acquire (zero bound) fails at once; the limit is restored after.
        let waiter_path = path.clone();
        let (try_err, restored) = std::thread::spawn(move || {
            let result = with_wait_limit(Duration::ZERO, || {
                acquire_at(&waiter_path, || true).map(|_| ())
            });
            (result.is_err(), WAIT_LIMIT.get())
        })
        .join()
        .expect("join");
        assert!(try_err);
        assert_eq!(restored, None);
        drop(guard);
    }

    #[test]
    fn an_unsupported_lock_error_proceeds_unlocked_with_a_warning() {
        let (_dir, path) = lock_dir();
        INJECT_LOCK_ERROR.set(Some(45)); // ENOTSUP-like: anything but contention
        let guard = acquire_at(&path, || true).expect("proceeds");
        INJECT_LOCK_ERROR.set(None);
        assert!(!guard.is_locked(), "the fallback holds no flock");
        assert!(other_process_can_lock(&path));
        assert_eq!(WARNINGS.with(|w| w.borrow().len()), 1, "warned");
        // Reentrancy still counts on the fallback entry.
        let nested = acquire_at(&path, || true).expect("nested");
        drop(nested);
        drop(guard);
        assert!(HELD.with(|held| held.borrow().is_empty()));
    }

    #[test]
    fn released_runs_unlocked_and_reacquires() {
        let (dir, path) = lock_dir();
        let resolved = ResolvedProject {
            shortcode: "TCK".into(),
            root: dir.path().to_path_buf(),
            task_dir: dir.path().join("docs/tasks"),
            store: crate::store::Store::open(dir.path()).expect("store"),
            via_worktree: None,
            actor: crate::actor::ActorSource::Fixed(None),
        };
        let mut guard = acquire(&resolved).expect("acquire");
        let free_inside = guard
            .released(&resolved, || other_process_can_lock(&path))
            .expect("reacquire");
        assert!(free_inside, "the lock is free while released");
        assert!(guard.is_locked() && !other_process_can_lock(&path));
        // Under an outer guard, release is impossible: f runs under the lock.
        let mut inner = acquire(&resolved).expect("nested");
        let free_nested = inner
            .released(&resolved, || other_process_can_lock(&path))
            .expect("nested release");
        assert!(!free_nested);
        drop(inner);
        drop(guard);
        assert!(other_process_can_lock(&path));
    }
}
