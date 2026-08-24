//! The error model for every CLI path (CONVENTIONS).
//!
//! All errors flow through [`TicketError`] (`{kind, message, details}`);
//! `anyhow` is for internal plumbing only and never crosses the public
//! surface. No `unwrap`/`expect`/panics on CLI paths.

use std::fmt;

use serde_json::{json, Value};

/// Error kinds. Map 1:1 to the machine-readable `code` in the JSON envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Entity does not exist (ticket, comment, project, theme, …).
    NotFound,
    /// Conflicting state (duplicate id/shortcode, mirror conflict, …).
    Conflict,
    /// Invalid input (bad shortcode charset, malformed JSON patch, …).
    Invalid,
    /// Database-level failure (SQLite error, schema mismatch, …).
    Storage,
    /// Filesystem I/O failure.
    Io,
    /// Command not implemented yet; `message` names the ticket that lands it.
    NotImplemented,
}

impl ErrorKind {
    /// Machine-readable code used in the JSON envelope (kebab-case).
    pub fn code(self) -> &'static str {
        match self {
            ErrorKind::NotFound => "not-found",
            ErrorKind::Conflict => "conflict",
            ErrorKind::Invalid => "invalid",
            ErrorKind::Storage => "storage",
            ErrorKind::Io => "io",
            ErrorKind::NotImplemented => "not-implemented",
        }
    }
}

/// The error type flowing through every CLI path (spec: `{kind, message, details}`).
#[derive(Debug, Clone)]
pub struct TicketError {
    /// Machine-readable kind; see [`ErrorKind`].
    pub kind: ErrorKind,
    /// Human-readable one-liner (already self-describing, e.g.
    /// `not-implemented: this command lands in TCK-0004`).
    pub message: String,
    /// Structured context for the JSON envelope; `Value::Null` when none.
    pub details: Value,
}

impl TicketError {
    /// Build an error of `kind` with a message and no details.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            details: Value::Null,
        }
    }

    /// Attach structured `details` (builder-style).
    pub fn with_details(mut self, details: Value) -> Self {
        self.details = details;
        self
    }

    /// The not-implemented stub error (spec: message
    /// `not-implemented: this command lands in <ticket-id>`), carrying the
    /// ticket id in `details` so agents can look up what is missing.
    pub fn not_implemented(ticket: &str) -> Self {
        Self::new(
            ErrorKind::NotImplemented,
            format!("not-implemented: this command lands in {ticket}"),
        )
        .with_details(json!({ "ticket": ticket }))
    }

    /// Process exit code for this error (CONVENTIONS).
    ///
    /// Exit-code contract: `0` success (never an error) · `1` operational
    /// error — every `TicketError` kind maps here today · `2` "needs
    /// attention" (mirror drift, skill-not-installed, unresolved sync
    /// conflicts — SPEC §5.2.1/§8). No code path raises 2 yet: drift lands
    /// in TCK-0011, skill-not-installed in TCK-0012, sync conflicts in
    /// TCK-0018.
    ///
    /// NOTE: clap itself already exits **2** on unknown commands/flags and
    /// argument-parse errors. That overloads the "needs attention" code; it
    /// is accepted and documented (journal Run 1) — parse errors never reach
    /// this mapping and are unambiguous to callers.
    pub fn exit_code(&self) -> u8 {
        1
    }
}

impl fmt::Display for TicketError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for TicketError {}

impl From<std::io::Error> for TicketError {
    fn from(err: std::io::Error) -> Self {
        Self::new(ErrorKind::Io, err.to_string())
    }
}
