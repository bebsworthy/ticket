//! The single clock helper (CONVENTIONS: "one helper `now_utc()` … never
//! ad-hoc"). Every timestamp written to the database, the mirror, or the
//! JSON envelope is a UTC string in exactly this format (SPEC §4.1):
//! `2026-08-24T18:00:00Z` — no sub-seconds, no offsets.
//!
//! `chrono` (features `clock`+`std` only) was chosen over `time` for the
//! 1:1 match between the spec's `format("%Y-%m-%dT%H:%M:%SZ")` and chrono's
//! format string; the choice is logged in the TCK-0002 journal.

use chrono::Utc;

/// The canonical timestamp format (SPEC §4.1): ISO-8601 UTC, second
/// precision, literal `Z` suffix.
pub const TS_FORMAT: &str = "%Y-%m-%dT%H:%M:%SZ";

/// Current UTC time as a canonical timestamp string (see [`TS_FORMAT`]).
///
/// Tests that need deterministic timestamps use fixed literals in this same
/// format rather than calling this function.
pub fn now_utc() -> String {
    Utc::now().format(TS_FORMAT).to_string()
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDateTime;

    use super::*;

    #[test]
    fn now_utc_round_trips_through_the_canonical_format() {
        let s = now_utc();
        // Parses as the canonical format and re-renders identically
        // (NaiveDateTime: the format carries no offset — the `Z` is a
        // literal suffix).
        let parsed = NaiveDateTime::parse_from_str(&s, TS_FORMAT)
            .unwrap_or_else(|e| panic!("now_utc() produced {s:?}, not canonical: {e}"));
        assert_eq!(parsed.format(TS_FORMAT).to_string(), s);
        assert_eq!(s.len(), "2026-08-24T18:00:00Z".len());
        assert!(s.ends_with('Z'));
    }
}
