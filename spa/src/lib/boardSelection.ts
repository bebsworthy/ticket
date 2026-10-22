// The board's multi-selection state machine (TCK-0058) — pure, unit-tested
// functions; Board.svelte only wires them to keys and clicks. The selection
// SET is independent of the j/k cursor: `x` toggles the cursor card in/out,
// shift-j/k union the walked range, modifier clicks toggle or slice, and
// every member is a plain ticket id that stays valid only while the board
// renders it (dropping stale members is Board's cursor-prune effect's job,
// via `prune`).
//
// All three functions are IMMUTABLE — they return a fresh Set and never
// touch their input, so Svelte 5's $state assignment semantics (new
// reference → update) hold without deep proxies over the sets.

/** Immutable toggle: `id` out of the set when present, into it when absent. */
export function toggle(ids: Set<string>, id: string): Set<string> {
  const next = new Set(ids);
  if (next.has(id)) {
    next.delete(id);
  } else {
    next.add(id);
  }
  return next;
}

/**
 * The contiguous slice of `ordered` (the board's render order — the same
 * flat walk that backs the j/k cursor) from `anchor` to `cursor`, INCLUSIVE,
 * in walk order regardless of which end the run started from. A null or
 * stale anchor degenerates to just the cursor: the first press of a
 * shift-run selects its own card and seeds the anchor. A cursor the board
 * doesn't render yields an empty set — a range never selects an invisible
 * id (both callers pass rendered ids; this is the defensive leg).
 */
export function rangeTo(ordered: string[], anchor: string | null, cursor: string): Set<string> {
  const from = anchor === null ? -1 : ordered.indexOf(anchor);
  const to = ordered.indexOf(cursor);
  if (to === -1) return new Set();
  if (from === -1) return new Set([cursor]);
  const lo = Math.min(from, to);
  const hi = Math.max(from, to);
  return new Set(ordered.slice(lo, hi + 1));
}

/** Drop every id the board no longer renders (filter changes, collapsed
 * groups) — keep the rest, in insertion order. */
export function prune(ids: Set<string>, live: string[]): Set<string> {
  const alive = new Set(live);
  const next = new Set<string>();
  for (const id of ids) {
    if (alive.has(id)) next.add(id);
  }
  return next;
}

/**
 * TCK-0098: the h/l column step. `columns` is the cursor universe split by
 * column, in render order (each inner list = the cards one column body
 * renders; empty columns included or not — they are skipped). From the
 * cursor's column, step `delta` columns over the NON-EMPTY ones and land on
 * the card at the same row, clamped to the target's length. No cursor (or
 * a stale one): l seats on the first card of the first non-empty column, h
 * on the first card of the last. At either edge the cursor stays put.
 * Returns the new cursor id, or null when nothing renders.
 */
export function columnStep(
  columns: string[][],
  cursor: string | null,
  delta: 1 | -1,
): string | null {
  const filled = columns.filter((ids) => ids.length > 0);
  if (filled.length === 0) return null;
  const at = cursor === null ? -1 : filled.findIndex((ids) => ids.includes(cursor));
  if (at === -1) {
    const seat = delta === 1 ? filled[0] : filled[filled.length - 1];
    return seat![0]!;
  }
  const row = filled[at]!.indexOf(cursor as string);
  const target = filled[at + delta];
  if (!target) return cursor; // the edge: stay
  return target[Math.min(row, target.length - 1)]!;
}
