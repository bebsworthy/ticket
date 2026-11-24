// The ticket view a project was last seen in (TCK-jg75), remembered per
// project: what `/:code` opens, and which of Board and List hosts the
// composer. `ticket.spa.board.<code>.view` is the Board/List toggle's own
// key (TCK-0112); it seeds the last view and keeps the last of the two.

export const TICKET_VIEWS = ["board", "list", "timeline", "streams"] as const;
export type TicketView = (typeof TICKET_VIEWS)[number];
/** The two views one component renders, and the composer's hosts. */
export type LaneView = "board" | "list";

export function isTicketView(value: unknown): value is TicketView {
  return (TICKET_VIEWS as readonly unknown[]).includes(value);
}

export function isLaneView(value: unknown): value is LaneView {
  return value === "board" || value === "list";
}

const viewKey = (code: string): string => `ticket.spa.view.${code}`;
const laneKey = (code: string): string => `ticket.spa.board.${code}.view`;

/** A stored JSON string, or null (absent, unreadable, or no storage). */
function read(key: string): unknown {
  try {
    const raw = localStorage.getItem(key);
    return raw === null ? null : (JSON.parse(raw) as unknown);
  } catch {
    return null;
  }
}

/** Board or List, whichever was used last (default board). */
export function lastLane(code: string): LaneView {
  const stored = read(laneKey(code));
  return isLaneView(stored) ? stored : "board";
}

/** The last view used (default: the last of Board and List). Streams was
 * stored as `plan` (TCK-01fd). */
export function lastView(code: string): TicketView {
  const stored = read(viewKey(code));
  if (stored === "plan") return "streams";
  return isTicketView(stored) ? stored : lastLane(code);
}

export function rememberView(code: string, view: TicketView): void {
  try {
    localStorage.setItem(viewKey(code), JSON.stringify(view));
    if (isLaneView(view)) localStorage.setItem(laneKey(code), JSON.stringify(view));
  } catch {
    // storage unavailable (private mode): the bare URL opens the board
  }
}
