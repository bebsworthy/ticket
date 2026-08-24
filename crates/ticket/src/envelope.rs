//! Markdown/JSON dual rendering of command results (SPEC §6).
//!
//! Markdown is the default output; `--json` wraps payloads in the envelope
//! `{"ok":true,"data":…}` / `{"ok":false,"error":{"code","message","details"}}`.
//! The full markdown contract (stable section order, always-visible ID, lean
//! tables) is formalized in TCK-0009 (`MD_FMT_VERSION`); until then the
//! markdown mode renders simple human-readable output.

use serde::Serialize;
use serde_json::Value;

use crate::error::TicketError;

/// A command's result: `markdown` for the default mode, `data` for `--json`.
#[derive(Debug, Clone)]
pub struct Output {
    /// Human/agent-facing markdown body, without trailing newline
    /// ([`emit`] adds it).
    pub markdown: String,
    /// Structured payload for the JSON envelope.
    pub data: Value,
    /// Raw-byte channel (TCK-0006 `desc get`/`spec get`): emit writes
    /// `markdown` exactly as stored — no trailing newline is added or
    /// stripped — so `spec get > file` round-trips the canonical bytes.
    /// JSON mode ignores this and emits the envelope as usual.
    pub raw: bool,
}

impl Output {
    /// Build an output pair from a markdown body and a JSON payload.
    pub fn new(markdown: impl Into<String>, data: Value) -> Self {
        Self {
            markdown: markdown.into(),
            data,
            raw: false,
        }
    }

    /// Build a raw output pair: the markdown body is emitted byte-exactly
    /// (see the [`Output::raw`] field docs).
    pub fn raw(markdown: impl Into<String>, data: Value) -> Self {
        Self {
            markdown: markdown.into(),
            data,
            raw: true,
        }
    }
}

// Envelope key order (`ok` first) is fixed by these structs, independent of
// serde_json's default alphabetical `Value` map ordering.
#[derive(Serialize)]
struct SuccessEnvelope<'a> {
    ok: bool,
    data: &'a Value,
}

#[derive(Serialize)]
struct ErrorEnvelope<'a> {
    ok: bool,
    error: ErrorBody<'a>,
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    code: &'a str,
    message: &'a str,
    details: &'a Value,
}

/// Serialize `{"ok":true,"data":…}`.
pub fn success_json(data: &Value) -> String {
    // Cannot fail: `Value` serializes infallibly (string keys, no NaNs); the
    // fallback only satisfies the compiler without a panic path.
    serde_json::to_string(&SuccessEnvelope { ok: true, data })
        .unwrap_or_else(|_| r#"{"ok":true,"data":null}"#.to_string())
}

/// Serialize `{"ok":false,"error":{"code","message","details"}}`.
pub fn error_json(err: &TicketError) -> String {
    let body = ErrorBody {
        code: err.kind.code(),
        message: &err.message,
        details: &err.details,
    };
    serde_json::to_string(&ErrorEnvelope {
        ok: false,
        error: body,
    })
    .unwrap_or_else(|_| {
        r#"{"ok":false,"error":{"code":"","message":"","details":null}}"#.to_string()
    })
}

/// Emit a success: markdown to stdout (default) or the JSON envelope to
/// stdout (`--json`).
///
/// Write errors are ignored on purpose (CONVENTIONS: no panics on CLI
/// paths): Rust ignores `SIGPIPE`, so a consumer that closes the pipe
/// early (`ticket task new … | head -1`, found by the TCK-0004 concurrency
/// hammer) surfaces as `EPIPE` — `println!` would panic there (exit 101).
/// Dropping the write instead matches standard CLI behavior: partial
/// output, normal exit.
pub fn emit(out: &Output, json: bool) {
    use std::io::Write;
    let line = if json {
        success_json(&out.data)
    } else {
        out.markdown.clone()
    };
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    if out.raw && !json {
        // Byte-exact channel (`desc get`/`spec get`): stored bytes out, no
        // newline bookkeeping (canonical docs already end in exactly one).
        let _ = write!(lock, "{line}");
    } else {
        let _ = writeln!(lock, "{line}");
    }
    let _ = lock.flush();
}

/// Emit a failure: the JSON envelope on **stdout** (`--json` — agents parse
/// one stream) or `error: …` on **stderr** (markdown mode). Write errors
/// are ignored on purpose, symmetric with [`emit`]: `println!`/`eprintln!`
/// panic on `EPIPE` (a consumer closing the pipe early), and the error
/// path must not turn a closed pipe into exit 101 — partial output (or
/// none) with the command's own exit code is the correct behavior
/// (TCK-0004 verifier finding 1, owed fix landed with TCK-0009).
pub fn emit_error(err: &TicketError, json: bool) {
    use std::io::Write;
    if json {
        let stdout = std::io::stdout();
        let mut lock = stdout.lock();
        let _ = writeln!(lock, "{}", error_json(err));
        let _ = lock.flush();
    } else {
        let stderr = std::io::stderr();
        let mut lock = stderr.lock();
        let _ = writeln!(lock, "error: {err}");
        let _ = lock.flush();
    }
}
