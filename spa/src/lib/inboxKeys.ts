// The Questions inbox keyboard model (TCK-0100) — a pure reducer so the
// whole contract is unit-tested outside the component:
//
//   j / k      move the focused question down / up (clamped; from nothing,
//              j lands on the first row and k on the last)
//   Enter      open the focused question's page
//   o          open the focused question's ticket
//   Escape     drop the focus
//
// TCK-paa6: choosing and deciding moved into the decision panel. The
// focused card's panel, when expanded, owns 1–9, Enter with a choice, a,
// c and a box's Esc (it marks the event handled first); `u` (undo) is the
// route's.

export type InboxKeyAction =
  | { kind: "none" }
  | { kind: "focus"; id: string }
  | { kind: "open"; id: string }
  | { kind: "blur" };

/** What `key` does over `rows` (the visible question ids, in order) with
 * `focus` the focused id (null = none). */
export function inboxKey(key: string, rows: readonly string[], focus: string | null): InboxKeyAction {
  const index = focus === null ? -1 : rows.indexOf(focus);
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
      return target === index ? { kind: "none" } : { kind: "focus", id: rows[target]! };
    }
    case "Enter":
    case "o":
      return focused === null ? { kind: "none" } : { kind: "open", id: focused };
    case "Escape":
      return focus !== null ? { kind: "blur" } : { kind: "none" };
    default:
      return { kind: "none" };
  }
}
