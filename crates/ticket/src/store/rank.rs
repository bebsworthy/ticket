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
//! caller (the store) then re-spaces the cards around the slot with
//! [`respace_window`] (TCK-0133: every re-keyed card rewrites its own
//! `ticket.md` `rank:` line, so the re-space stays narrow; [`respace`]
//! renumbers a whole column only when it holds an invalid key) and
//! recomputes. Equal keys are legal (two clones appending to one tail):
//! reads break ties by `(created_at, id)`, and an insert between them
//! exhausts and re-spaces the run. With [`RANK_STEP`] = 65536 a column absorbs ~65k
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
pub fn key(value: i64) -> String {
    format!("{value:0width$}", width = RANK_WIDTH)
}

/// The exclusive upper bound of a rank value: every key is
/// `0 < value < RANK_LIMIT` (10^[`RANK_WIDTH`]).
pub const RANK_LIMIT: i64 = 1_000_000_000_000;

/// Is `value` a rank a key can carry (`0 < value < 10^RANK_WIDTH`)? The
/// `rank:` line of `ticket.md` (TCK-0133) is validated with it.
pub fn valid_value(value: i64) -> bool {
    value > 0 && value < RANK_LIMIT
}

/// Parse a stored key back to its value. `None` for NULL/blank/malformed
/// keys — callers treat those as "unordered" (`(created_at, id)` order).
pub fn parse(rank: Option<&str>) -> Option<i64> {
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

/// The smallest per-slot gap a narrow re-space ([`respace_window`])
/// accepts before it widens its window: enough for a dozen more
/// same-spot inserts before the next re-space.
const MIN_WINDOW_GAP: i64 = RANK_STEP / 16;

/// The narrow re-space (TCK-0133): every re-keyed card rewrites its own
/// `ticket.md` `rank:` line, so an exhausted gap re-keys only the cards
/// around the insert slot, not the column. `values` is a column's rank
/// values in board order (every one valid); the insert wants slot
/// `insert_at` (between `values[insert_at - 1]` and `values[insert_at]`;
/// `0` = the head, `values.len()` = the tail). The window starts at the
/// slot's two neighbors, swallows any run of equal keys touching it (two
/// clones that appended to one tail), and widens one card per side until
/// the keys bounding it leave at least [`MIN_WINDOW_GAP`] per slot — or
/// it reaches the tail, past which the space is open. Returns the
/// `(index, new value)` pairs that differ from `values`.
pub(crate) fn respace_window(values: &[i64], insert_at: usize) -> Vec<(usize, i64)> {
    let n = values.len();
    if n == 0 {
        return Vec::new();
    }
    let mut start = insert_at.saturating_sub(1).min(n - 1);
    let mut end = insert_at.min(n - 1);
    loop {
        // The colliding run: equal (or, defensively, out-of-order) keys
        // next to the window move with it.
        while start > 0 && values[start - 1] >= values[start] {
            start -= 1;
        }
        while end + 1 < n && values[end + 1] <= values[end] {
            end += 1;
        }
        let lo = if start == 0 { 0 } else { values[start - 1] };
        let count = (end - start + 1) as i64;
        let step = if end + 1 == n {
            Some(RANK_STEP)
        } else {
            let gap = (values[end + 1] - lo) / (count + 1);
            (gap >= MIN_WINDOW_GAP).then_some(gap)
        };
        if let Some(step) = step {
            return (start..=end)
                .zip(1..)
                .map(|(index, k)| (index, lo + k * step))
                .filter(|(index, value)| values[*index] != *value)
                .collect();
        }
        start = start.saturating_sub(1);
        end = (end + 1).min(n - 1);
    }
}

/// `count` evenly spaced values strictly between `lo` (exclusive; `0` =
/// the column head) and `hi` (exclusive; `None` = the open tail, filled
/// [`RANK_STEP`] apart). `None` when they do not fit — the caller falls
/// back to a re-space.
pub(crate) fn fill(lo: i64, hi: Option<i64>, count: usize) -> Option<Vec<i64>> {
    let count = count as i64;
    let step = match hi {
        None => RANK_STEP,
        Some(hi) => {
            let gap = (hi - lo) / (count + 1);
            if gap < 1 {
                return None;
            }
            gap
        }
    };
    Some((1..=count).map(|k| lo + k * step).collect())
}

/// Which entries of `values` to keep (a longest strictly increasing
/// subsequence of the `Some` values, in order): `order set` (TCK-0133)
/// keeps the listed cards whose keys already sit in listed order and
/// re-keys only the rest, so the fewest `ticket.md` files change.
pub(crate) fn keep_increasing(values: &[Option<i64>]) -> Vec<bool> {
    // O(k²) dynamic programme — a column is small (k ≤ a few hundred).
    let n = values.len();
    let mut best = vec![0usize; n];
    let mut prev: Vec<Option<usize>> = vec![None; n];
    for i in 0..n {
        let Some(value) = values[i] else { continue };
        best[i] = 1;
        for j in 0..i {
            if let Some(before) = values[j] {
                if before < value && best[j] + 1 > best[i] {
                    best[i] = best[j] + 1;
                    prev[i] = Some(j);
                }
            }
        }
    }
    let mut keep = vec![false; n];
    let mut cursor = (0..n)
        .filter(|&i| best[i] > 0)
        .max_by_key(|&i| (best[i], usize::MAX - i));
    while let Some(i) = cursor {
        keep[i] = true;
        cursor = prev[i];
    }
    keep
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

    #[test]
    fn window_respaces_only_the_colliding_run() {
        // Two clones appended to one tail: equal keys, then an insert
        // between them exhausts. Only the run (and nothing else) moves.
        let s = RANK_STEP;
        let values = [s, 2 * s, 3 * s, 3 * s, 4 * s];
        let changed = respace_window(&values, 3);
        let indices: Vec<usize> = changed.iter().map(|(index, _)| *index).collect();
        assert!(
            indices.iter().all(|index| (2..=3).contains(index)),
            "{changed:?}"
        );
        let mut next = values;
        for (index, value) in &changed {
            next[*index] = *value;
        }
        assert!(next.windows(2).all(|pair| pair[0] < pair[1]), "{next:?}");
        assert!(between(Some(&key(next[2])), Some(&key(next[3]))).is_ok());
    }

    #[test]
    fn window_widens_until_the_gap_fits_and_opens_at_the_tail() {
        let values = [1, 2, 3, 4, 5 * RANK_STEP];
        let changed = respace_window(&values, 1);
        let mut next = values;
        for (index, value) in &changed {
            next[*index] = *value;
        }
        assert!(
            next.windows(2).all(|pair| pair[1] - pair[0] >= 2),
            "{next:?}"
        );
        assert_eq!(next[4], 5 * RANK_STEP, "the far card keeps its key");
        // At the tail the space is open: the run gets full steps.
        let tail = respace_window(&[7, 7], 2);
        assert_eq!(tail, [(0, RANK_STEP), (1, 2 * RANK_STEP)]);
        assert!(respace_window(&[], 0).is_empty());
    }

    #[test]
    fn fill_spaces_inside_bounds_or_refuses() {
        assert_eq!(fill(0, Some(4), 3), Some(vec![1, 2, 3]));
        assert_eq!(fill(0, Some(3), 3), None);
        assert_eq!(
            fill(10, None, 2),
            Some(vec![10 + RANK_STEP, 10 + 2 * RANK_STEP])
        );
        assert_eq!(fill(5, Some(6), 0), Some(vec![]));
    }

    #[test]
    fn keep_increasing_finds_a_longest_run() {
        let keep = keep_increasing(&[Some(4), Some(1), Some(2), Some(3)]);
        assert_eq!(keep, [false, true, true, true]);
        let keep = keep_increasing(&[Some(2), None, Some(1), Some(3)]);
        assert_eq!(keep.iter().filter(|kept| **kept).count(), 2);
        assert!(!keep[1]);
        assert_eq!(keep_increasing(&[]), Vec::<bool>::new());
    }

    #[test]
    fn valid_values_are_inside_the_width() {
        assert!(!valid_value(0));
        assert!(valid_value(1));
        assert!(valid_value(RANK_LIMIT - 1));
        assert!(!valid_value(RANK_LIMIT));
        assert_eq!(key(RANK_LIMIT - 1).len(), RANK_WIDTH);
    }
}
