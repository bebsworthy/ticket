//! `GET /api/questions` (TCK-st5d): the cross-project questions inbox,
//! [`crate::questions::inbox`] with every project read at once under one
//! deadline. [`targets`] and [`read_each`] are that reading for any
//! cross-project answer; `GET /api/lookup` ([`super::lookup`]) is the other.
//!
//! - **Never through a served handle.** A project is read through a
//!   read-only connection of the request's own, so one whose handle is held
//!   by a long command still answers with its rows, and nothing is opened,
//!   cached or migrated into [`AppState`].
//! - **A read that hangs costs one thread, once.** Reads run on threads of
//!   their own ([`detached`]), one at a time per project ([`Readers`]): when
//!   a project (a dead network mount, say) does not answer by the deadline
//!   the request reports that and moves on, and later requests wait for the
//!   same read instead of starting another.
//! - **Rows the server could not act on are not shown.** Answering goes
//!   through the cached handle, which keeps the project it opened; when that
//!   project has moved or its database was replaced, it is an error.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{oneshot, Semaphore};
use tokio::task::JoinSet;
use tokio::time::{timeout_at, Instant};

use crate::error::{ErrorKind, TicketError};
use crate::project::registry::Registry;
pub(super) use crate::questions::inbox::Target;
use crate::questions::inbox::{self, Inbox, ProjectInbox};
use crate::store::Store;

use super::AppState;

/// How long the whole answer may take; what has not been read by then is
/// reported as an error.
const DEADLINE: Duration = Duration::from_secs(2);

/// Run blocking work on a thread of its own. Not the runtime's blocking
/// pool: that is finite, and the runtime waits for its running jobs before
/// the process may exit, so one hung read would hold up both.
pub(super) async fn detached<T: Send + 'static>(
    job: impl FnOnce() -> T + Send + 'static,
) -> Result<T, TicketError> {
    let (done, result) = oneshot::channel();
    std::thread::Builder::new()
        .name("ticket-inbox".into())
        .spawn(move || {
            let _ = done.send(job());
        })
        .map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot start a reader thread: {err}"),
            )
        })?;
    result
        .await
        .map_err(|_| TicketError::new(ErrorKind::Io, "the reader thread failed"))
}

/// One gate per file or project being read, so that at most one thread is
/// ever inside it.
#[derive(Debug, Clone, Default)]
pub(super) struct Readers(Arc<Mutex<HashMap<PathBuf, Arc<Semaphore>>>>);

impl Readers {
    fn gate(&self, path: &Path) -> Arc<Semaphore> {
        let mut gates = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Arc::clone(
            gates
                .entry(path.to_path_buf())
                .or_insert_with(|| Arc::new(Semaphore::new(1))),
        )
    }

    /// Run `job` alone on `path`'s gate. At the deadline the caller gets
    /// `late`; a job already running finishes on its own and only then
    /// frees the gate.
    async fn read<T: Send + 'static>(
        &self,
        path: &Path,
        deadline: Instant,
        late: &str,
        job: impl FnOnce() -> Result<T, TicketError> + Send + 'static,
    ) -> Result<T, TicketError> {
        let gate = self.gate(path);
        let run = async {
            let permit = gate
                .acquire_owned()
                .await
                .map_err(|_| TicketError::new(ErrorKind::Io, "the reader is closed"))?;
            detached(move || {
                let _permit = permit;
                job()
            })
            .await?
        };
        match timeout_at(deadline, run).await {
            Ok(result) => result,
            Err(_elapsed) => Err(TicketError::new(
                ErrorKind::Storage,
                format!("{late} did not answer in time — try again"),
            )),
        }
    }
}

/// The inbox of every project. An unreadable registry is the request's
/// error; an unreadable project is its own.
pub(super) async fn read(
    state: &AppState,
    statuses: Vec<&'static str>,
) -> Result<Inbox, TicketError> {
    let deadline = Instant::now() + DEADLINE;
    let targets = targets(state, deadline).await?;
    let read = read_each(
        state,
        targets,
        deadline,
        move |_: &Target, store: &Store| ProjectInbox::read(store, &statuses),
    )
    .await;
    Ok(Inbox::new(
        read.into_iter()
            .map(|(target, result)| (target.shortcode, result))
            .collect(),
    ))
}

/// Every project: the registry's, then the boot project's when its code is
/// not registered.
pub(super) async fn targets(
    state: &AppState,
    deadline: Instant,
) -> Result<Vec<Target>, TicketError> {
    let registry = Registry::default_path()?;
    let boot = state.boot().cloned();
    let path = registry.clone();
    state
        .inbox
        .read(&registry, deadline, "the project registry", move || {
            let registry = Registry::at(path)?;
            let boot = boot
                .as_ref()
                .map(|boot| (boot.shortcode.as_str(), boot.root.as_path()));
            Ok(inbox::targets(&registry, boot))
        })
        .await
}

/// Run `job` on each of `targets` at once; the answers in their order. A
/// project that cannot be read, or not by the deadline, is its own error.
pub(super) async fn read_each<T, J>(
    state: &AppState,
    targets: Vec<Target>,
    deadline: Instant,
    job: J,
) -> Vec<(Target, Result<T, TicketError>)>
where
    T: Send + 'static,
    J: Fn(&Target, &Store) -> Result<T, TicketError> + Send + Sync + 'static,
{
    let job = Arc::new(job);
    let mut reads = JoinSet::new();
    for (index, target) in targets.iter().cloned().enumerate() {
        let state = state.clone();
        let job = Arc::clone(&job);
        reads.spawn(async move { (index, read_project(&state, target, job, deadline).await) });
    }
    let mut results: Vec<Option<Result<T, TicketError>>> = targets.iter().map(|_| None).collect();
    while let Some(joined) = reads.join_next().await {
        if let Ok((index, result)) = joined {
            results[index] = Some(result);
        }
    }
    targets
        .into_iter()
        .zip(results)
        .map(|(target, result)| {
            let result = result
                .unwrap_or_else(|| Err(TicketError::new(ErrorKind::Io, "the reader task failed")));
            (target, result)
        })
        .collect()
}

async fn read_project<T, J>(
    state: &AppState,
    target: Target,
    job: Arc<J>,
    deadline: Instant,
) -> Result<T, TicketError>
where
    T: Send + 'static,
    J: Fn(&Target, &Store) -> Result<T, TicketError> + Send + Sync + 'static,
{
    let shortcode = target.shortcode.clone();
    let root = target.root.clone();
    let (answer, location) = state
        .inbox
        .read(
            &root,
            deadline,
            &format!("project {shortcode}"),
            move || inbox::read_project(&target, |store| job(&target, store)),
        )
        .await?;
    match state.opened_at(&shortcode) {
        Some(opened) if opened != location => Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "project {shortcode} at {} is not the one this server has open (it moved, or \
                 its database was replaced) — restart `ticket serve`",
                root.display()
            ),
        )),
        _ => Ok(answer),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn soon() -> Instant {
        Instant::now() + Duration::from_millis(100)
    }

    /// A read that hangs is reported at the deadline, holds exactly one
    /// thread however often it is asked for, never delays another path, and
    /// the gate opens again when it ends.
    #[tokio::test]
    async fn a_hanging_read_is_bounded_and_never_piles_up() {
        let readers = Readers::default();
        let started = Arc::new(AtomicUsize::new(0));
        let (release, hang) = std::sync::mpsc::channel::<()>();
        let hang = Arc::new(Mutex::new(hang));
        for _ in 0..5 {
            let (started, hang) = (Arc::clone(&started), Arc::clone(&hang));
            let err = readers
                .read(Path::new("/hung"), soon(), "project HNG", move || {
                    started.fetch_add(1, Ordering::SeqCst);
                    let _ = hang.lock().expect("hang").recv();
                    Ok(())
                })
                .await
                .expect_err("the deadline");
            assert_eq!(err.kind, ErrorKind::Storage);
            assert!(err.message.contains("project HNG"), "{}", err.message);
        }
        let far = || Instant::now() + Duration::from_secs(60);
        let other = readers.read(Path::new("/fine"), far(), "x", || Ok(7)).await;
        assert_eq!(other.expect("another path answers"), 7);

        drop(release);
        let again = readers.read(Path::new("/hung"), far(), "x", || Ok(8)).await;
        assert_eq!(again.expect("the gate opens"), 8);
        assert_eq!(started.load(Ordering::SeqCst), 1, "one thread, once");
    }

    /// A job that panics is an error, and frees its gate.
    #[tokio::test]
    async fn a_panicking_read_is_an_error() {
        let readers = Readers::default();
        let far = || Instant::now() + Duration::from_secs(60);
        let err = readers
            .read::<()>(Path::new("/p"), far(), "x", || panic!("probe panic"))
            .await
            .expect_err("panicked");
        assert_eq!(err.kind, ErrorKind::Io);
        let again = readers.read(Path::new("/p"), far(), "x", || Ok(1)).await;
        assert_eq!(again.expect("the gate is free"), 1);
    }
}
