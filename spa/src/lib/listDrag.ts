// Where a row dragged in the list would land (TCK-veh6) — pure: Board.svelte
// says what is under the pointer and draws the answer.
//
// A place is always named by a row the reader sees: "bottom" would put the
// ticket below rows a filter hides. Grouped by theme, it is named by a row of
// the ticket's own group only: the theme never changes, and the rows of
// another group say nothing about where the ticket will show. A drop that
// would leave the ticket where it is is null: the server would write a new
// rank for it.

import type { Ticket } from "../api/types.ts";
import { CLOSED_STATUSES, type Column } from "./boardModel.ts";

/** A slot in a status, next to one of its tickets. */
export type DropPlace = { before: string } | { after: string };

/** What a drop does: the status and the place in it (null: appended, or
 * closed, which carries no order). */
export interface ListDrop {
  status: string;
  place: DropPlace | null;
}

/** What is under the pointer inside a section. */
export interface ListHit {
  status: string;
  /** The row, in the "row" zone. */
  rowId: string | null;
  half: "top" | "bottom";
  zone: "header" | "row" | "other";
}

export function listDropTarget(
  hit: ListHit,
  ticket: Pick<Ticket, "id" | "status" | "theme">,
  sections: Column[],
  folded: (status: string) => boolean,
): ListDrop | null {
  const section = sections.find((col) => col.status === hit.status);
  if (!section) return null;
  const same = hit.status === ticket.status;
  const append: ListDrop | null = same ? null : { status: hit.status, place: null };
  if (CLOSED_STATUSES.includes(hit.status) || hit.zone === "other") return append;
  if (hit.zone === "header" && folded(hit.status)) return append;

  const group = ticket.theme ?? "";
  const own = section.groups
    ? (section.groups.find((entry) => entry.key === group)?.tickets ?? [])
    : section.tickets;
  const rows = own.filter((row) => row.id !== ticket.id);
  let slot = 0; // a header: before the first row
  if (hit.zone === "row") {
    const at = rows.findIndex((row) => row.id === hit.rowId);
    if (at === -1) return append; // itself, or another group's
    slot = hit.half === "top" ? at : at + 1;
  }
  if (same && slot === own.findIndex((row) => row.id === ticket.id)) return null;
  const next = rows[slot];
  if (next) return { status: hit.status, place: { before: next.id } };
  const last = rows.at(-1);
  return last ? { status: hit.status, place: { after: last.id } } : append;
}

const EDGE_PX = 40;
const MAX_STEP_PX = 16;

/** How far to scroll this frame, in px (negative: up), with the pointer at
 * `y` and the list between `top` and `bottom`: 0 away from its edges, more
 * the nearer the pointer is, at most `MAX_STEP_PX`, also beyond them. */
export function edgeScroll(y: number, top: number, bottom: number): number {
  const edge = Math.min(EDGE_PX, (bottom - top) / 2);
  const step = (depth: number): number => Math.ceil(Math.min(1, depth / edge) * MAX_STEP_PX);
  if (y < top + edge) return -step(top + edge - y);
  if (y > bottom - edge) return step(y - (bottom - edge));
  return 0;
}
