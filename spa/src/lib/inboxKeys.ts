// The Questions inbox keyboard model (TCK-0100) — a pure reducer so the
// whole contract is unit-tested outside the component:
//
//   j / k      move the focused question down / up (clamped; from nothing,
//              j lands on the first row and k on the last)
//   1 … 9      PICK that suggestion of the focused question (only an
//              approvable one — never an approved row, never a non-open
//              question). Picking is reversible; nothing is sent.
//   Enter      with a pick on the focused row: APPROVE it. Without one:
//              open the focused question's ticket.
//   o          open the focused question's ticket.
//   Escape     drop the pick first, then the focus.
//
// Why digits only pick: an approve reaches the agent at once (TCK-6cbv's
// Undo withdraws it, but the agent may already be acting on it), and a
// lone digit is the easiest key in the world to hit by accident —
// so the commit is a deliberate second key (Enter), the keyboard twin of
// TCK-0042's select-then-submit. The mouse path is one click on the
// row's own labelled Approve button (the TCK-0099 detail pattern): a
// pointer aimed at a button called "Approve" is intent already.

export interface InboxKeyRow {
  id: string;
  /** 0-based indices of the suggestions that can still be approved. */
  approvable: number[];
}

export interface InboxCursor {
  /** The focused question id (null = none). */
  focus: string | null;
  /** The picked suggestion of the FOCUSED question (0-based), or null. */
  pick: number | null;
}

export type InboxKeyAction =
  | { kind: "none" }
  | { kind: "focus"; id: string }
  | { kind: "pick"; id: string; index: number }
  | { kind: "approve"; id: string; index: number }
  | { kind: "open"; id: string }
  | { kind: "unpick" }
  | { kind: "blur" };

/** What `key` does over `rows` (the visible view, in order) at `cursor`. */
export function inboxKey(key: string, rows: InboxKeyRow[], cursor: InboxCursor): InboxKeyAction {
  const index = cursor.focus === null ? -1 : rows.findIndex((row) => row.id === cursor.focus);
  const focused = index === -1 ? null : rows[index]!;
  switch (key) {
    case "j":
    case "k": {
      if (rows.length === 0) return { kind: "none" };
      const delta = key === "j" ? 1 : -1;
      const target =
        index === -1
          ? delta === 1
            ? 0
            : rows.length - 1
          : Math.min(rows.length - 1, Math.max(0, index + delta));
      return target === index ? { kind: "none" } : { kind: "focus", id: rows[target]!.id };
    }
    case "Enter":
      if (focused === null) return { kind: "none" };
      if (cursor.pick !== null && focused.approvable.includes(cursor.pick)) {
        return { kind: "approve", id: focused.id, index: cursor.pick };
      }
      return { kind: "open", id: focused.id };
    case "o":
      return focused === null ? { kind: "none" } : { kind: "open", id: focused.id };
    case "Escape":
      if (cursor.pick !== null) return { kind: "unpick" };
      return cursor.focus !== null ? { kind: "blur" } : { kind: "none" };
    default:
      if (/^[1-9]$/.test(key) && focused !== null) {
        const pick = Number(key) - 1;
        if (focused.approvable.includes(pick)) return { kind: "pick", id: focused.id, index: pick };
      }
      return { kind: "none" };
  }
}
