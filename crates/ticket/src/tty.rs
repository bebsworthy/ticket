//! TTY detection helpers built on `std::io::IsTerminal` (stable since 1.70,
//! safely under the 1.85 MSRV).
//!
//! Used for interactive decisions — prompts shown only on a TTY, `$EDITOR`
//! flows, the sync conflict picker (SPEC §5.2.1) — from TCK-0003 on.

use std::io::IsTerminal;

/// True when stdin is attached to a terminal (interactive input allowed).
pub fn stdin_is_tty() -> bool {
    std::io::stdin().is_terminal()
}

/// True when stdout is attached to a terminal (human-facing rendering).
pub fn stdout_is_tty() -> bool {
    std::io::stdout().is_terminal()
}

/// True when stderr is attached to a terminal.
pub fn stderr_is_tty() -> bool {
    std::io::stderr().is_terminal()
}
