// The board's column model + the optimistic-move state machine (TCK-0024
// spec "DnD & moves") — pure, unit-tested functions; Board.svelte only
// wires them to queries and DOM.
//
// Optimistic move contract: a pending move is an OVERRIDE (ticket id →
// target status) layered over the fetched rows. Columns derive from the
// overridden rows, so:
//
//   - success  → the PATCH's authoritative Ticket (closed_at set/cleared
//     SERVER-side, SPEC §4.1 — the client never computes it) replaces the
//     row in its real group and the override clears;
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
// Drop position inside a column is irrelevant: every list is sorted by the
// board's sort mode — `num` (server order) or urgency (TCK-0041:
// priority rank, then `num`) — re-sorted after local merges.

import type { Ticket } from "../api/types.ts";
import { STATUS_ORDER, isKnownStatus } from "./statusColor.ts";
import { priorityRank } from "./priority.ts";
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
 * `String(release)`, or "" for the ungrouped tail ("no theme"/"no release"). */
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

export type StatusOverrides = Record<string, string>;

/** Column ordering (TCK-0041): creation order, or urgency (priority rank
 * ascending — urgent first, none last — ties by `num`). Mirrors the SQL
 * CASE behind `ticket list --sort priority`. */
export type SortMode = "created" | "priority";

/** TCK-0059: the grouping lens over each column's cards — the status
 * columns themselves never change (Linear's in-column sections, not a
 * swimlane matrix). View-only: never a fetch param (see boardFilters). */
export type GroupMode = "none" | "theme" | "release";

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

function sortTickets(rows: Ticket[], mode: SortMode): Ticket[] {
  if (mode === "priority") {
    return [...rows].sort((a, b) => priorityRank(a.priority) - priorityRank(b.priority) || a.num - b.num);
  }
  return [...rows].sort((a, b) => a.num - b.num);
}

/** Group ordering (TCK-0059): theme = alphabetical by slug, release =
 * descending numeric; the ungrouped tail ("") is ALWAYS last in both. */
function orderGroupKeys(keys: string[], group: "theme" | "release"): string[] {
  const named = keys.filter((key) => key !== "");
  if (group === "theme") {
    named.sort((a, b) => (a < b ? -1 : a > b ? 1 : 0));
  } else {
    named.sort((a, b) => Number(b) - Number(a));
  }
  if (keys.includes("")) named.push("");
  return named;
}

/** Stable partition of an already-sorted list into non-empty groups —
 * within a group the input order survives untouched. Empty groups never
 * materialize (the zero-noise rule the column body inherits). */
function partitionGroups(tickets: Ticket[], group: "theme" | "release"): TicketGroup[] {
  const buckets = new Map<string, Ticket[]>();
  for (const ticket of tickets) {
    const key =
      group === "theme" ? (ticket.theme ?? "") : ticket.release === null ? "" : String(ticket.release);
    let bucket = buckets.get(key);
    if (!bucket) {
      bucket = [];
      buckets.set(key, bucket);
    }
    bucket.push(ticket);
  }
  return orderGroupKeys([...buckets.keys()], group).map((key) => ({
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

/** Group `rows` into the board's columns under overrides + text filter.
 * `group` (TCK-0059) is the trailing view lens: "none" keeps `groups`
 * null and the output byte-identical to the pre-grouping model. */
export function buildBoard(
  openRows: Ticket[],
  closedRows: Ticket[],
  overrides: StatusOverrides,
  q: string,
  sort: SortMode = "created",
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
  const place = (ticket: Ticket): void => {
    const effective = overrides[ticket.id] ?? ticket.status;
    if (!clientTextMatch(ticket.title, q)) return;
    bucket(isKnownStatus(effective) ? effective : "other").push({ ...ticket, status: effective });
  };
  for (const ticket of openRows) place(ticket);
  for (const ticket of closedRows) place(ticket);
  // The column constructor: sort first, then partition the SORTED list —
  // group order reshuffles the flat list (ungrouped tail last), within a
  // group the sort's order survives.
  const column = (status: string): Column => {
    const sorted = sortTickets(buckets.get(status) ?? [], sort);
    if (group === "none") return { status, tickets: sorted, groups: null };
    const groups = partitionGroups(sorted, group);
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

/** Success path: merge the PATCH's authoritative row into the two lists. */
export function mergeServerTicket(
  openRows: Ticket[],
  closedRows: Ticket[],
  ticket: Ticket,
  sort: SortMode = "created",
): { open: Ticket[]; closed: Ticket[] } {
  const without = (rows: Ticket[], id: string): Ticket[] => rows.filter((row) => row.id !== id);
  const open = without(openRows, ticket.id);
  const closed = without(closedRows, ticket.id);
  // The server already set/cleared closed_at per the target status; the
  // client just routes the row to its group (SPEC §4.1 — server-side).
  const goesClosed = isKnownStatus(ticket.status) && CLOSED_STATUSES.includes(ticket.status);
  return goesClosed
    ? { open, closed: sortTickets([...closed, ticket], sort) }
    : { open: sortTickets([...open, ticket], sort), closed };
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
 * row and release its override only while `seq` is still the card's newest
 * dispatched move — a superseded (stale) response is dropped (null) so it
 * cannot flicker the card back to an older status.
 */
export function applyMoveResponse(
  openRows: Ticket[],
  closedRows: Ticket[],
  overrides: StatusOverrides,
  seqs: MoveSeqs,
  seq: number,
  ticket: Ticket,
  sort: SortMode = "created",
): { open: Ticket[]; closed: Ticket[]; overrides: StatusOverrides } | null {
  if (!isCurrentMove(seqs, ticket.id, seq)) return null;
  const merged = mergeServerTicket(openRows, closedRows, ticket, sort);
  const nextOverrides = { ...overrides };
  delete nextOverrides[ticket.id];
  return { open: merged.open, closed: merged.closed, overrides: nextOverrides };
}
