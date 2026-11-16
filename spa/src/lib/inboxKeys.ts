// The question surfaces' host keys (TCK-0100, TCK-t8a2) — pure reducers so
// the contract is unit-tested outside the routes. The decision panel owns
// 1–9, Enter (with a choice), a, c and a box's Esc (lib/decisionKeys.ts,
// marking the event handled first); these are the hosts' own keys.
//
// The inbox (`inboxKey`, over the visible tab's rows in triage order):
//   j / k      select the next / previous row (clamped; from nothing, j
//              lands on the first row and k on the last) — the panel follows
//   o          open the selected question's ticket
//   (Escape is a no-op here: the panel's boxes and the drawer own it.)
//   `u` (undo) is the route's.
//
// The question page (`pageKey`):
//   j / →      next question to decide;  k / ←  previous
//   o          open the ticket;  u  undo;  Esc  back to the inbox

export type InboxKeyAction = { kind: "none" } | { kind: "select"; id: string } | { kind: "open"; id: string };

/** What `key` does over `rows` (the visible question ids, in order) with
 * `selected` the selected id (null, or not among `rows` = none). */
export function inboxKey(key: string, rows: readonly string[], selected: string | null): InboxKeyAction {
  const index = selected === null ? -1 : rows.indexOf(selected);
  switch (key) {
    case "j":
    case "k": {
      if (rows.length === 0) return { kind: "none" };
      const delta = key === "j" ? 1 : -1;
      const target =
        index === -1 ? (delta === 1 ? 0 : rows.length - 1) : Math.min(rows.length - 1, Math.max(0, index + delta));
      return target === index ? { kind: "none" } : { kind: "select", id: rows[target]! };
    }
    case "o":
      return selected === null ? { kind: "none" } : { kind: "open", id: selected };
    default:
      return { kind: "none" };
  }
}

export type PageKeyAction =
  | { kind: "none" }
  | { kind: "go"; id: string }
  | { kind: "open" }
  | { kind: "undo" }
  | { kind: "back" };

export interface PageKeyState {
  prev: string | null;
  next: string | null;
  /** A question is shown and the walk is live (not "Nothing to decide"). */
  live: boolean;
  /** The question is loaded (o has a ticket). */
  loaded: boolean;
  /** An undo offer stands. */
  canUndo: boolean;
}

/** What `key` does on the question page. */
export function pageKey(key: string, state: PageKeyState): PageKeyAction {
  switch (key) {
    case "j":
    case "ArrowRight":
      return state.live && state.next !== null ? { kind: "go", id: state.next } : { kind: "none" };
    case "k":
    case "ArrowLeft":
      return state.live && state.prev !== null ? { kind: "go", id: state.prev } : { kind: "none" };
    case "o":
      return state.loaded ? { kind: "open" } : { kind: "none" };
    case "u":
      return state.canUndo ? { kind: "undo" } : { kind: "none" };
    case "Escape":
      return { kind: "back" };
    default:
      return { kind: "none" };
  }
}
