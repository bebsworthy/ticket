//! Markdown/JSON dual rendering of command results (SPEC §6).
//!
//! Markdown is the default output; `--json` wraps payloads in the envelope
//! `{"ok":true,"data":…}` / `{"ok":false,"error":{"code","message","details"}}`.
//! The full markdown contract (stable section order, always-visible ID, lean
//! tables) is formalized in TCK-0009 (`MD_FMT_VERSION`); until then the
//! markdown mode renders simple human-readable output.

use serde::Serialize;
use serde_json::{json, Value};

use crate::error::TicketError;

/// A command's result: `markdown` for the default mode, `data` for `--json`.
///
/// ## Needs-attention channel (TCK-0011)
///
/// A successful operation can still need attention: mirror drift detected
/// during a mutation (the DB write committed; a hand-edited file was NOT
/// overwritten), or a `ticket sync` audit that found drift/missing/extra.
/// That travels as [`Output::warnings`] (one spec-exact line per drifted
/// file) and/or [`Output::attention`], and [`Output::needs_attention`]
/// drives the process exit code 2 ("needs attention", CONVENTIONS):
///
/// - markdown mode: warnings print to **stderr** (the command's own
///   output still prints to stdout untouched);
/// - `--json`: the envelope stays `{"ok":true,…}` (the operation itself
///   succeeded — the DB is the truth and was written) and the warnings
///   ride inside `data` as a `"warnings": [...]` array (inserted only
///   when non-empty, so drift-free payloads stay byte-identical);
/// - exit code 2 in both modes. This ok:true + warnings + exit 2 shape
///   is the pinned contract for mutated-but-drifted operations.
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
    /// Needs-attention lines (spec-exact mirror-drift warnings): stderr in
    /// markdown mode, `data.warnings` in JSON mode, exit code 2 either way.
    pub warnings: Vec<String>,
    /// Exit-code-2 marker for outputs whose report itself is the
    /// attention (the `ticket sync` audit: counts in `data`, no warning
    /// lines — the audit output *is* the list).
    pub attention: bool,
    /// Advisory hint lines (TCK-0012): printed to **stderr** in both modes
    /// (`hint: …`), never merged into the JSON payload, never affecting the
    /// exit code — unlike [`Output::warnings`], a hint is advice, not an
    /// attention demand. First user: `ticket init` pointing at
    /// `ticket skill install` when no instruction block exists.
    pub hints: Vec<String>,
}

impl Output {
    /// Build an output pair from a markdown body and a JSON payload.
    pub fn new(markdown: impl Into<String>, data: Value) -> Self {
        Self {
            markdown: markdown.into(),
            data,
            raw: false,
            warnings: Vec::new(),
            attention: false,
            hints: Vec::new(),
        }
    }

    /// Build a raw output pair: the markdown body is emitted byte-exactly
    /// (see the [`Output::raw`] field docs).
    pub fn raw(markdown: impl Into<String>, data: Value) -> Self {
        Self {
            markdown: markdown.into(),
            data,
            raw: true,
            warnings: Vec::new(),
            attention: false,
            hints: Vec::new(),
        }
    }

    /// Attach needs-attention warning lines (drift warnings; see the
    /// struct docs for how they are rendered and exit-coded).
    pub fn with_warnings(mut self, warnings: Vec<String>) -> Self {
        self.warnings = warnings;
        self
    }

    /// Mark this output "needs attention" without warning lines (the
    /// report body carries the detail — `ticket sync`).
    pub fn needs_attention(mut self) -> Self {
        self.attention = true;
        self
    }

    /// Attach an advisory hint line (stderr in both modes, exit code
    /// untouched — see the [`Output::hints`] field docs).
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hints.push(hint.into());
        self
    }

    /// Does emitting this output need process exit code 2?
    pub fn needs_attention_code(&self) -> bool {
        !self.warnings.is_empty() || self.attention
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
/// stdout (`--json`). Needs-attention warnings (TCK-0011) print to stderr
/// *before* the body in markdown mode, or merge into `data` as a
/// `"warnings"` array in JSON mode (inserted only when non-empty, keeping
/// drift-free payloads byte-identical) — the caller turns them into exit
/// code 2 via [`Output::needs_attention_code`].
///
/// Write errors are ignored on purpose (CONVENTIONS: no panics on CLI
/// paths): Rust ignores `SIGPIPE`, so a consumer that closes the pipe
/// early (`ticket task new … | head -1`, found by the TCK-0004 concurrency
/// hammer) surfaces as `EPIPE` — `println!` would panic there (exit 101).
/// Dropping the write instead matches standard CLI behavior: partial
/// output, normal exit.
pub fn emit(out: &Output, json: bool) {
    use std::io::Write;
    if !json {
        for warning in &out.warnings {
            let stderr = std::io::stderr();
            let mut lock = stderr.lock();
            let _ = writeln!(lock, "warning: {warning}");
            let _ = lock.flush();
        }
    }
    // Hints (TCK-0012) are stderr-only advice in BOTH modes — they never
    // touch the JSON payload (stdout stays parseable) and never the exit
    // code (that is what separates them from warnings).
    for hint in &out.hints {
        let stderr = std::io::stderr();
        let mut lock = stderr.lock();
        let _ = writeln!(lock, "hint: {hint}");
        let _ = lock.flush();
    }
    let data = if json && !out.warnings.is_empty() {
        merge_warnings(&out.data, &out.warnings)
    } else {
        out.data.clone()
    };
    let line = if json {
        success_json(&data)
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

/// `data` with a `warnings` array merged in (objects gain the key;
/// non-object payloads are wrapped so the warnings can never be lost).
fn merge_warnings(data: &Value, warnings: &[String]) -> Value {
    match data {
        Value::Object(map) => {
            let mut merged = map.clone();
            merged.insert("warnings".to_string(), json!(warnings));
            Value::Object(merged)
        }
        other => json!({ "data": other, "warnings": warnings }),
    }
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
