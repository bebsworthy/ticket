//! TCK-9zgt: move mirror mtimes forward instead of sleeping. The checkout
//! pass only reads a file whose mtime is more than
//! `MOVE_MTIME_SLACK_SECS` past its row's `generated_at`; git stamps the
//! files it rewrites with the wall clock, so a test that just generated a
//! file would have to wait out the slack. Forwarding is safe: the mtime
//! only selects *candidates* — a forwarded file whose bytes match the
//! recorded hash is skipped before it is counted.

use std::path::Path;
use std::time::{Duration, SystemTime};

/// How far past now [`forward`] sets the mtimes (well beyond the slack).
pub const FORWARD: Duration = Duration::from_secs(30);

/// Set mtime = now + [`FORWARD`] on every file under `dir` (recursive; a
/// missing `dir` is a no-op). Call it right after a git operation that
/// rewrites mirror files (checkout, merge, pull, stash, reset).
pub fn forward(dir: &Path) {
    let when = SystemTime::now() + FORWARD;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let file_type = entry.file_type().expect("file type");
        if file_type.is_dir() {
            forward(&path);
        } else if file_type.is_file() {
            std::fs::File::options()
                .write(true)
                .open(&path)
                .and_then(|file| file.set_modified(when))
                .unwrap_or_else(|e| panic!("forward mtime of {}: {e}", path.display()));
        }
    }
}
