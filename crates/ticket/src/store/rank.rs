//! Lexicographic rank keys for the per-column board order (TCK-0080).
//!
//! A ticket's `card_rank` is a fixed-width zero-padded decimal string that
//! is only ever compared within one open status (a board column):
//! lexicographic order of the strings IS the column order, so SQLite
//! `ORDER BY card_rank` needs no decoding and a fractional insert between
//! two neighbors writes exactly one row. The numeric space under the
//! strings is `i64`, spaced [`RANK_STEP`] apart, zero-padded to
//! [`RANK_WIDTH`] digits — width is part of the key (mixed widths would
//! break lexicographic order), and every key this module produces is
//! `0 < value < 10^RANK_WIDTH`.
//!
//! [`between`] answers the three insert shapes the board needs — append
//! after the column tail, prepend before the head, midpoint between two
//! neighbors — and signals [`RankExhausted`] when the gap has run out; the
//! caller (the store) then re-spaces the whole column with [`respace`]
//! and recomputes. With [`RANK_STEP`] = 65536 a column absorbs ~65k
//! consecutive same-spot inserts before its first re-space; a re-space
//! itself buys another full step budget, so exhaustion is a non-event at
//! personal-project scale.
//!
//! Pure string/i64 math — no SQL, no store types — so it unit-tests
//! without a database.

/// The numeric gap between adjacent backfill/appended keys.
pub(crate) const RANK_STEP: i64 = 65536;

/// Zero-pad width of every key. Width 12 caps values below 10^12; at
/// [`RANK_STEP`] spacing that is ~15.2M tickets of headroom before a
/// re-space cannot fit without growing the width (a scale this tool
/// explicitly does not target — SPEC §0 "personal, single-user").
pub(crate) const RANK_WIDTH: usize = 12;

/// Render a rank value as its canonical fixed-width key.
pub(crate) fn key(value: i64) -> String {
    format!("{value:0width$}", width = RANK_WIDTH)
}

/// The append seed for ticket number `num`: `(num + 1) * RANK_STEP`.
/// Monotonic in `num`, so a fresh project's backfill and its future
/// creates agree without coordination, and every adjacent pair keeps the
/// full step of insert slots between them.
pub(crate) fn initial(num: i64) -> String {
    key((num + 1) * RANK_STEP)
}

/// Parse a stored key back to its value. `None` for NULL/blank/malformed
/// keys — callers treat those as "unordered" (falls back to `num`).
pub(crate) fn parse(rank: Option<&str>) -> Option<i64> {
    let raw = rank?.trim();
    if raw.is_empty() || raw.len() != RANK_WIDTH || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok()
}

/// Why [`between`] could not fit a key: the gap between the two neighbors
/// (or the head/tail boundary) is smaller than one step. The caller
/// re-spaces the column and retries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RankExhausted;

/// A key strictly between `prev` and `next` (either side may be `None` =
/// column boundary: `prev = None` is the head, `next = None` is the tail —
/// appending is the common case, `task <ID> move <status>`).
pub(crate) fn between(prev: Option<&str>, next: Option<&str>) -> Result<String, RankExhausted> {
    let lo = match prev {
        None => 0,
        Some(prev) => parse(Some(prev)).ok_or(RankExhausted)?,
    };
    let value = match next {
        // Tail boundary (or both None): step past `lo` — the caller asked
        // for the append position.
        None => lo + RANK_STEP,
        // Between two neighbors (or before the head): the midpoint.
        Some(next) => {
            let hi = parse(Some(next)).ok_or(RankExhausted)?;
            let mid = lo + (hi - lo) / 2;
            if mid <= lo {
                return Err(RankExhausted);
            }
            mid
        }
    };
    Ok(key(value))
}

/// Fresh evenly spaced keys for `count` rows in order: `1..=count` steps.
/// The column re-space — written back to all rows in order when
/// [`between`] exhausts, or when a hand edit is imported and the column is
/// renumbered wholesale.
pub(crate) fn respace(count: usize) -> Vec<String> {
    (1..=count as i64)
        .map(|index| key(index * RANK_STEP))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_fixed_width_and_ordered() {
        assert_eq!(key(1), "000000000001");
        assert_eq!(key(RANK_STEP), "000000065536");
        assert_eq!(key(0), "000000000000");
        // Lexicographic order of keys == numeric order across the range.
        let mut keys: Vec<String> = (0..1000).map(|i| key(i * 37 + 1)).collect();
        let sorted = keys.clone();
        keys.sort();
        assert_eq!(keys, sorted);
    }

    #[test]
    fn initial_is_monotonic_in_num() {
        let a = initial(1);
        let b = initial(2);
        let c = initial(100);
        assert!(a < b && b < c);
        assert_eq!(a, "000000131072"); // (1+1) * step
        assert_eq!(b, "000000196608"); // (2+1) * step
    }

    #[test]
    fn parse_roundtrips_and_rejects_junk() {
        assert_eq!(parse(Some("000000065536")), Some(RANK_STEP));
        assert_eq!(parse(Some("65536")), None); // wrong width
        assert_eq!(parse(Some("00000006553x")), None);
        assert_eq!(parse(Some("")), None);
        assert_eq!(parse(Some("  000000065536  ")), Some(RANK_STEP)); // trimmed
        assert_eq!(parse(None), None);
    }

    #[test]
    fn between_appends_past_the_tail() {
        let tail = key(5 * RANK_STEP);
        assert_eq!(between(Some(&tail), None).unwrap(), key(6 * RANK_STEP));
        // Empty column: first key is one step.
        assert_eq!(between(None, None).unwrap(), key(RANK_STEP));
    }

    #[test]
    fn between_midpoint_and_head() {
        let a = key(RANK_STEP);
        let b = key(3 * RANK_STEP);
        assert_eq!(between(Some(&a), Some(&b)).unwrap(), key(2 * RANK_STEP));
        // Before the head: lo defaults to 0, midpoint of 0..step.
        assert_eq!(between(None, Some(&a)).unwrap(), key(RANK_STEP / 2));
    }

    #[test]
    fn between_exhausts_and_respacing_fits() {
        let a = key(1);
        let b = key(2);
        assert_eq!(between(Some(&a), Some(&b)), Err(RankExhausted));
        // The re-space always rebuilds a full step budget.
        let fresh = respace(3);
        assert_eq!(
            fresh,
            [key(RANK_STEP), key(2 * RANK_STEP), key(3 * RANK_STEP)]
        );
        assert_eq!(
            between(Some(&fresh[0]), Some(&fresh[1])).unwrap(),
            key(RANK_STEP + RANK_STEP / 2)
        );
    }

    #[test]
    fn malformed_neighbor_is_exhausted_not_panic() {
        assert_eq!(between(Some("junk"), None), Err(RankExhausted));
        assert_eq!(between(None, Some("junk")), Err(RankExhausted));
    }
}
