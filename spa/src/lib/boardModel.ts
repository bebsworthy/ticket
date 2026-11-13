// The board's column model + the optimistic-move state machine (TCK-0024
// spec "DnD & moves") — pure, unit-tested functions; Board.svelte only
// wires them to queries and DOM.
//
// Optimistic move contract: a pending move is an OVERRIDE layered over
// the fetched rows. Columns derive from the overridden rows, so:
//
//   - success  → the PATCH's authoritative Ticket (closed_at set/cleared
//     SERVER-side, SPEC §4.1 — the client never computes it) replaces the
//     row's ticket fields in its real group and the override clears (the
//     row's list-only badge counts, TCK-0097, survive the merge — the
//     PATCH payload carries none; the SSE list refetch refreshes them);
//   - failure  → the override clears and the card snaps back (rollback);
//   - 409 ok:true (ConflictError) → the mutation committed with drift, so
//     the override clears AND the lists refetch for the truth.
//
// Reordering guard: PATCH responses can arrive out of dispatch order (two
// rapid moves on one card). Every move claims a per-card sequence
// (claimMove); a success response only merges while it is still the
// card's NEWEST dispatched move (applyMoveResponse) — a superseded
// response is dropped instead of flickering the card back.
//
// Column order (TCK-0080): each open column sorts by the ticket's
// `card_rank` (the per-status lexicographic rank the server assigns —
// append on move, midpoint on a positioned drop), ties by `num`. Closed
// columns carry no rank by decision (q-000019): they sort by `closed_at`
// descending, most recently closed first. A same-column drag additionally
// carries an ORDER OVERRIDE (id → the id to sit before, or null for the
// column tail) until the PATCH's authoritative rank replaces it.

import type { Ticket } from "../api/types.ts";
import { STATUS_ORDER, isKnownStatus } from "./statusColor.ts";
import { clientTextMatch } from "./boardFilters.ts";

export interface Column {
  status: string;
  /** The flat list. Ungrouped: the sort's order, exactly as always.
   * Grouped: the concat of `groups` (see the invariant below). */
  tickets: Ticket[];
  /** TCK-0059: the column partitioned by the board's group lens —
   * null when the lens is off ("none"). When non-null the invariant
   * `col.tickets === col.groups.flatMap((g) => g.tickets)` holds: within
   * a group the sort's order is preserved (stable partition), but the
   * flat list follows group order (ungrouped last), because that is the
   * order the column body renders. */
  groups: TicketGroup[] | null;
}

/** One named section inside a grouped column. `key` is the theme slug,
 * or "" for the ungrouped tail ("no theme"). */
export interface TicketGroup {
  key: string;
  tickets: Ticket[];
}

export interface BoardModel {
  /** idea · backlog · todo · doing — always all four, counts included. */
  open: Column[];
  /** done · canceled — rendered inside the Closed group. */
  closed: Column[];
  /** Unknown (free-form) statuses from either fetch, in one bucket. */
  other: Column | null;
  /** done + canceled ticket count (the Closed header's number). */
  closedCount: number;
}

/** TCK-0024: a pending move's status override — ticket id → status. */
export type StatusOverrides = Record<string, string>;

/** TCK-0080: a pending same-column reorder — ticket id → the id it should
 * sit before (null = the column tail). Cleared as soon as the PATCH's
 * authoritative `card_rank` merges (or on rollback). */
export type OrderOverrides = Record<string, string | null>;

/** Column grouping lens (TCK-0059): the only lens left since TCK-0080 —
 * the release option went with the version-sort features. View-only:
 * never a fetch param (see boardFilters). */
export type GroupMode = "none" | "theme";

/** What a card hands the board when its press crosses the drag threshold. */
export interface DragGrab {
  /** Press origin (client coords) — the threshold anchor. */
  x: number;
  y: number;
  /** Grab point inside the card (client coords) — the ghost's offset. */
  offX: number;
  offY: number;
  /** The card's width — the fixed-position ghost keeps it. */
  width: number;
}

/**
 * TCK-0078 (q-000015): the drag is a mouse affordance. Touch/pen pointers
 * must never arm it — a finger gesture over a card is a scroll (the card no
 * longer claims gestures via touch-action), and the kebab menu is the touch
 * move path. Mouse DnD behavior is unchanged.
 */
export function isDragPointer(pointerType: string): boolean {
  return pointerType === "mouse";
}

/** Creation order (TCK-0128): `created_at`, then `id` — the server's
 * `(created_at, id)` tie-break (`num` is a per-clone sequence now). */
export function compareCreated(a: Ticket, b: Ticket): number {
  if (a.created_at !== b.created_at) return a.created_at < b.created_at ? -1 : 1;
  return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
}

/** Open-column order: `card_rank` ascending (lexicographic — the rank
 * keys are fixed-width, so string order IS the column order), ties by
 * creation order. A null rank (shouldn't exist on open cards;
 * hand-edited data) sorts last, still by creation order. */
function compareOpen(a: Ticket, b: Ticket): number {
  const ar = a.card_rank ?? "\uffff";
  const br = b.card_rank ?? "\uffff";
  return ar < br ? -1 : ar > br ? 1 : compareCreated(a, b);
}

/** Closed-column order (q-000019): no rank — `closed_at` descending, the
 * most recently closed first; ties newest-creation first. */
function compareClosed(a: Ticket, b: Ticket): number {
  const ac = a.closed_at ?? "";
  const bc = b.closed_at ?? "";
  return ac < bc ? 1 : ac > bc ? -1 : compareCreated(b, a);
}

function isClosedStatus(status: string): boolean {
  return status === "done" || status === "canceled";
}

function sortTickets<T extends Ticket>(rows: T[], status: string): T[] {
  const compare = isClosedStatus(status) ? compareClosed : compareOpen;
  return [...rows].sort(compare);
}

/** Group ordering (TCK-0059): theme = alphabetical by slug; the ungrouped
 * tail ("") is ALWAYS last. */
function orderGroupKeys(keys: string[]): string[] {
  const named = keys.filter((key) => key !== "");
  named.sort((a, b) => (a < b ? -1 : a > b ? 1 : 0));
  if (keys.includes("")) named.push("");
  return named;
}

/** Stable partition of an already-sorted list into non-empty groups —
 * within a group the input order survives untouched. Empty groups never
 * materialize (the zero-noise rule the column body inherits). */
function partitionGroups(tickets: Ticket[]): TicketGroup[] {
  const buckets = new Map<string, Ticket[]>();
  for (const ticket of tickets) {
    const key = ticket.theme ?? "";
    let bucket = buckets.get(key);
    if (!bucket) {
      bucket = [];
      buckets.set(key, bucket);
    }
    bucket.push(ticket);
  }
  return orderGroupKeys([...buckets.keys()]).map((key) => ({
    key,
    tickets: buckets.get(key) as Ticket[],
  }));
}

/** The six canonical statuses split by group. */
export const OPEN_STATUSES: string[] = STATUS_ORDER.filter(
  (status) => status !== "done" && status !== "canceled",
);
export const CLOSED_STATUSES: string[] = STATUS_ORDER.filter(
  (status) => status === "done" || status === "canceled",
);

/** Splice the pending same-column reorders into a sorted list: each
 * override id lifts out of its current slot and re-inserts before its
 * `before` id (null = the tail). Insertions process in map order; a
 * `before` id that is not present degrades to the tail. */
function applyOrderOverrides(
  sorted: Ticket[],
  status: string,
  order: OrderOverrides,
  statusOf: (ticket: Ticket) => string,
): Ticket[] {
  const list = [...sorted];
  for (const [id, before] of Object.entries(order)) {
    const lifted = list.find((ticket) => ticket.id === id);
    if (!lifted) continue; // not in this column (filtered away)
    if (statusOf(lifted) !== status) continue;
    list.splice(list.indexOf(lifted), 1);
    const at =
      before === null ? list.length : list.findIndex((ticket) => ticket.id === before);
    list.splice(at === -1 ? list.length : at, 0, lifted);
  }
  return list;
}

/** Group `rows` into the board's columns under overrides + text filter.
 * `group` (TCK-0059) is the trailing view lens: "none" keeps `groups`
 * null and the output byte-identical to the pre-grouping model. */
export function buildBoard(
  openRows: Ticket[],
  closedRows: Ticket[],
  overrides: StatusOverrides = {},
  order: OrderOverrides = {},
  q = "",
  group: GroupMode = "none",
): BoardModel {
  const buckets = new Map<string, Ticket[]>();
  const bucket = (status: string): Ticket[] => {
    let found = buckets.get(status);
    if (!found) {
      found = [];
      buckets.set(status, found);
    }
    return found;
  };
  const statusOf = (ticket: Ticket): string => overrides[ticket.id] ?? ticket.status;
  const place = (ticket: Ticket): void => {
    const effective = statusOf(ticket);
    if (!clientTextMatch(ticket, q)) return;
    bucket(isKnownStatus(effective) ? effective : "other").push({ ...ticket, status: effective });
  };
  for (const ticket of openRows) place(ticket);
  for (const ticket of closedRows) place(ticket);
  // The column constructor: sort first, then the pending reorders, then
  // partition the ordered list — group order reshuffles the flat list
  // (ungrouped tail last), within a group the order survives.
  const column = (status: string): Column => {
    const sorted = applyOrderOverrides(sortTickets(buckets.get(status) ?? [], status), status, order, statusOf);
    if (group === "none") return { status, tickets: sorted, groups: null };
    const groups = partitionGroups(sorted);
    return { status, tickets: groups.flatMap((entry) => entry.tickets), groups };
  };
  return {
    open: OPEN_STATUSES.map(column),
    closed: CLOSED_STATUSES.map(column),
    other: (buckets.get("other") ?? []).length > 0
      ? column("other")
      : null,
    closedCount: CLOSED_STATUSES.reduce(
      (sum, status) => sum + (buckets.get(status)?.length ?? 0),
      0,
    ),
  };
}

/** The ticket's effective status under overrides (menu + drag checks). */
export function effectiveStatus(ticket: Ticket, overrides: StatusOverrides): string {
  return overrides[ticket.id] ?? ticket.status;
}

/** Success path: merge the PATCH's authoritative row into the two lists.
 * Generic over the row type: the list rows' extra fields (TCK-0097's
 * badge counts) carry over from the previous row — the PATCH's Ticket
 * overwrites only the ticket fields. */
export function mergeServerTicket<T extends Ticket>(
  openRows: T[],
  closedRows: T[],
  ticket: Ticket,
): { open: T[]; closed: T[] } {
  const without = (rows: T[], id: string): T[] => rows.filter((row) => row.id !== id);
  const previous = openRows.find((row) => row.id === ticket.id) ?? closedRows.find((row) => row.id === ticket.id);
  const merged = { ...previous, ...ticket } as T;
  const open = without(openRows, ticket.id);
  const closed = without(closedRows, ticket.id);
  // The server already set/cleared closed_at per the target status; the
  // client just routes the row to its group (SPEC §4.1 — server-side).
  const goesClosed = isKnownStatus(ticket.status) && CLOSED_STATUSES.includes(ticket.status);
  return goesClosed
    ? { open, closed: sortTickets([...closed, merged], ticket.status) }
    : { open: sortTickets([...open, merged], ticket.status), closed };
}

// --- out-of-order PATCH guard --------------------------------------------------------

/** Per-card dispatched-move sequences (see the header's reordering note). */
export type MoveSeqs = Record<string, number>;

/** Dispatch side: claim the next sequence for a move on `id` (mutates `seqs`). */
export function claimMove(seqs: MoveSeqs, id: string): number {
  const next = (seqs[id] ?? 0) + 1;
  seqs[id] = next;
  return next;
}

/** Is `seq` still the newest dispatched move for `id`? */
export function isCurrentMove(seqs: MoveSeqs, id: string, seq: number): boolean {
  return seqs[id] === seq;
}

/**
 * Success side, under arrival reordering: merge the PATCH's authoritative
 * row and release its overrides only while `seq` is still the card's
 * newest dispatched move — a superseded (stale) response is dropped (null)
 * so it cannot flicker the card back to an older status or position.
 */
export function applyMoveResponse<T extends Ticket>(
  openRows: T[],
  closedRows: T[],
  overrides: StatusOverrides,
  order: OrderOverrides,
  seqs: MoveSeqs,
  seq: number,
  ticket: Ticket,
): { open: T[]; closed: T[]; overrides: StatusOverrides; order: OrderOverrides } | null {
  if (!isCurrentMove(seqs, ticket.id, seq)) return null;
  const merged = mergeServerTicket(openRows, closedRows, ticket);
  const nextOverrides = { ...overrides };
  delete nextOverrides[ticket.id];
  const nextOrder = { ...order };
  delete nextOrder[ticket.id];
  return { open: merged.open, closed: merged.closed, overrides: nextOverrides, order: nextOrder };
}
