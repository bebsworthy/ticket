//! Envelope round-trip tests (spec): success plus each error kind, checked
//! for exact JSON and exit code. The error kinds that no stub command can
//! produce yet are exercised in-process; real exit codes are covered by
//! `cli_exec.rs`.

use serde_json::json;
use ticket::envelope::{error_json, success_json};
use ticket::error::{ErrorKind, TicketError};

#[test]
fn success_envelope_is_exact() {
    assert_eq!(
        success_json(&json!({"a": 1})),
        r#"{"ok":true,"data":{"a":1}}"#
    );
}

#[test]
fn error_envelope_is_exact_for_every_kind() {
    for (kind, code) in [
        (ErrorKind::NotFound, "not-found"),
        (ErrorKind::Conflict, "conflict"),
        (ErrorKind::Invalid, "invalid"),
        (ErrorKind::Storage, "storage"),
        (ErrorKind::Io, "io"),
        (ErrorKind::NotImplemented, "not-implemented"),
    ] {
        let err = TicketError::new(kind, "boom").with_details(json!({"x": 1}));
        assert_eq!(
            error_json(&err),
            format!(
                r#"{{"ok":false,"error":{{"code":"{code}","message":"boom","details":{{"x":1}}}}}}"#
            ),
            "kind {kind:?}"
        );
        assert_eq!(err.kind.code(), code);
        // Every TicketError kind is an operational error today (exit 1);
        // "needs attention" (2) is reserved — see TicketError::exit_code.
        assert_eq!(err.exit_code(), 1);
    }
}

#[test]
fn error_without_details_serializes_null() {
    let err = TicketError::new(ErrorKind::NotFound, "no such ticket");
    assert_eq!(
        error_json(&err),
        r#"{"ok":false,"error":{"code":"not-found","message":"no such ticket","details":null}}"#
    );
}

#[test]
fn not_implemented_stub_shape() {
    let err = TicketError::not_implemented("TCK-0004");
    assert_eq!(
        err.to_string(),
        "not-implemented: this command lands in TCK-0004"
    );
    assert_eq!(
        error_json(&err),
        r#"{"ok":false,"error":{"code":"not-implemented","message":"not-implemented: this command lands in TCK-0004","details":{"ticket":"TCK-0004"}}}"#
    );
    assert_eq!(err.exit_code(), 1);
}

#[test]
fn io_errors_map_to_the_io_kind() {
    let err: TicketError = std::io::Error::new(std::io::ErrorKind::NotFound, "gone").into();
    assert_eq!(err.kind, ErrorKind::Io);
    assert_eq!(err.kind.code(), "io");
}
