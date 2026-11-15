//! The `crash` test binary (TCK-q9f7): the cross-process crash and lock
//! suites — SIGKILL in every crash window (`kill_points`) and the mirror
//! flock (`mirror_lock`). Both are timing-sensitive, so they get their own
//! binary instead of competing with the CPU-heavy `engine` tests.
//!
//! Filter by module: `cargo test --test crash kill_points::`.

#[path = "../common/mod.rs"]
mod common;

mod kill_points;
mod mirror_lock;
