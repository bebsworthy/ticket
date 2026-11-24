//! The single clock helper (CONVENTIONS: "one helper `now_utc()` … never
//! ad-hoc"). Every timestamp written to the database, the mirror, or the
//! JSON envelope is a UTC string in exactly this format (SPEC §4.1):
//! `2026-08-24T18:00:00Z` — no sub-seconds, no offsets.
//!
//! `chrono` (features `clock`+`std` only) was chosen over `time` for the
//! 1:1 match between the spec's `format("%Y-%m-%dT%H:%M:%SZ")` and chrono's
//! format string; the choice is logged in the TCK-0002 journal.

use std::cell::Cell;

use chrono::{NaiveDateTime, Utc};

/// The canonical timestamp format (SPEC §4.1): ISO-8601 UTC, second
/// precision, literal `Z` suffix.
pub const TS_FORMAT: &str = "%Y-%m-%dT%H:%M:%SZ";

/// Current UTC time as a canonical timestamp string (see [`TS_FORMAT`]).
///
/// Tests that need deterministic timestamps use fixed literals in this same
/// format rather than calling this function; tests that only need the clock
/// to *move* call [`advance_for_tests`] instead of sleeping.
pub fn now_utc() -> String {
    after_now(0)
}

thread_local! {
    /// TCK-9zgt: seconds added to the wall clock on this thread. Always 0
    /// in the binary; only [`advance_for_tests`] moves it.
    static TEST_OFFSET_SECS: Cell<i64> = const { Cell::new(0) };
}

/// TCK-9zgt: move [`now_utc`] forward by `secs` on the calling thread —
/// the in-process stand-in for sleeping until the next second-precision
/// stamp. Thread-local, so parallel `#[test]`s never see each other's
/// offset; it does not reach spawned binaries. Test-only surface.
#[doc(hidden)]
pub fn advance_for_tests(secs: i64) {
    TEST_OFFSET_SECS.with(|offset| offset.set(offset.get().saturating_add(secs)));
}

/// [`now_utc`] plus `secs` seconds.
pub fn after_now(secs: i64) -> String {
    let offset = TEST_OFFSET_SECS.with(Cell::get);
    (Utc::now() + chrono::TimeDelta::seconds(offset.saturating_add(secs)))
        .format(TS_FORMAT)
        .to_string()
}

/// `max(now, last + 1s)` in the canonical format — the strictly-monotonic
/// per-ticket `modified_at` rule (TCK-0004 spec, "Timestamp collision"):
/// with second-precision timestamps two writes in the same second would
/// otherwise compare equal, breaking mtime-based tooling. An unparsable
/// `last` (a hand-edited database) falls back to `now` so writes keep
/// working; comparisons stay lexicographic-safe because the format is
/// fixed-width.
pub fn monotonic_after(last: &str, now: &str) -> String {
    match (
        NaiveDateTime::parse_from_str(last, TS_FORMAT),
        NaiveDateTime::parse_from_str(now, TS_FORMAT),
    ) {
        // (Binding names end in `_ts` so the arm bodies cannot accidentally
        // shadow the `&str` parameters.)
        (Ok(last_ts), Ok(now_ts)) if now_ts > last_ts + chrono::TimeDelta::seconds(1) => {
            now.to_string()
        }
        (Ok(last_ts), Ok(_)) => (last_ts + chrono::TimeDelta::seconds(1))
            .format(TS_FORMAT)
            .to_string(),
        // Unparsable inputs: trust `now` (never fail a write over a clock
        // helper; the database CHECKs do not cover timestamp text anyway).
        _ => now.to_string(),
    }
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

    #[test]
    fn advance_for_tests_moves_only_this_threads_clock() {
        let parse = |s: &str| NaiveDateTime::parse_from_str(s, TS_FORMAT).unwrap();
        let before = parse(&now_utc());
        advance_for_tests(3600);
        let after = parse(&now_utc());
        assert!(
            after - before >= chrono::TimeDelta::seconds(3600),
            "{before} → {after}"
        );
        let other = std::thread::spawn(now_utc).join().unwrap();
        assert!(parse(&other) < after, "another thread keeps the wall clock");
    }

    #[test]
    fn monotonic_after_bumps_by_one_second_and_never_goes_backwards() {
        use super::monotonic_after as m;
        // Same second as the last write → +1s (strictly greater).
        assert_eq!(
            m("2026-08-24T18:00:00Z", "2026-08-24T18:00:00Z"),
            "2026-08-24T18:00:01Z"
        );
        // Within the same second after two bumps → keeps climbing.
        assert_eq!(
            m("2026-08-24T18:00:01Z", "2026-08-24T18:00:00Z"),
            "2026-08-24T18:00:02Z"
        );
        // Wall clock ahead of last+1s → wall clock wins.
        assert_eq!(
            m("2026-08-24T18:00:00Z", "2026-08-24T18:00:05Z"),
            "2026-08-24T18:00:05Z"
        );
        // Exactly last+1s → that value (either side is the same string).
        assert_eq!(
            m("2026-08-24T18:00:00Z", "2026-08-24T18:00:01Z"),
            "2026-08-24T18:00:01Z"
        );
        // A future-dated last write (hand-edited) still moves forward.
        assert_eq!(
            m("2030-01-01T00:00:00Z", "2026-08-24T18:00:00Z"),
            "2030-01-01T00:00:01Z"
        );
        // Unparsable last → now (writes never fail over the helper).
        assert_eq!(m("garbage", "2026-08-24T18:00:00Z"), "2026-08-24T18:00:00Z");
    }
}
