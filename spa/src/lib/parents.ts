// Parent tickets (TCK-0116, SPEC §4.4 / §7) — the pure half of the SPA leg:
// the suggested-status rule (a port of the store's, for surfaces that only
// hold the children's statuses — the detail payload), the mismatch test
// the cards and the panel badge share, the hint → toast-action mapping,
// and the bulk-move dedupe/reconcile that keeps a batch to at most one
// suggestion per parent.
//
// The server stays the authority: list rows carry `suggested_status`
// (computed by the store), and every single mutation's hints arrive
// structured in `data.parent_hint(s)`. The client-side rule is used only
// where the wire has no precomputed value — the detail payload's children
// array, and the bulk reconcile, which re-reads each hinted parent after
// the batch and recomputes from its children.

import { warningTexts, type Warning } from "./advice.ts";

/** `{id, title, status}` — the detail payload's parent / child entries. */
export interface ParentRef {
  id: string;
  title: string;
  status: string;
}

/** One `data.parent_hints[]` entry (task/parent.rs `ParentHint::json`). */
export interface ParentHint {
  parent: string;
  parent_status: string;
  suggested_status: string;
  kind: "close" | "match" | "reopen" | "open_children";
  open_children: string[];
}

/** The advisory channel a mutation response may carry (HTTP stays 200). */
export interface HintedData {
  warnings?: Warning[];
  parent_hint?: ParentHint;
  parent_hints?: ParentHint[];
}

/** The open statuses, in board lane order (the suggestion picks the most
 * advanced — the LAST present). */
export const OPEN_ORDER = ["idea", "backlog", "todo", "doing"] as const;

export function isOpenStatus(status: string): boolean {
  return (OPEN_ORDER as readonly string[]).includes(status);
}

export function isClosedStatus(status: string): boolean {
  return status === "done" || status === "canceled";
}

/** TCK-zshp: the panel's Children order — open children first, then the
 * closed ones; each part keeps the wire's `(created_at, id)` order. So the
 * work still to do leads, and the fold after five hides finished work. */
export function openChildrenFirst<T extends { status: string }>(children: readonly T[]): T[] {
  return [
    ...children.filter((child) => !isClosedStatus(child.status)),
    ...children.filter((child) => isClosedStatus(child.status)),
  ];
}

/** §4.4: `null` without children; otherwise the most advanced OPEN child
 * status (idea < backlog < todo < doing); with no open child, `done` when
 * any child is done, else `canceled`. A status outside the six never
 * counts (an all-unknown family suggests nothing). */
export function suggestedStatus(childStatuses: readonly string[]): string | null {
  let best = -1;
  let anyDone = false;
  let anyCanceled = false;
  for (const status of childStatuses) {
    const rank = (OPEN_ORDER as readonly string[]).indexOf(status);
    if (rank > best) best = rank;
    if (status === "done") anyDone = true;
    if (status === "canceled") anyCanceled = true;
  }
  if (best >= 0) return OPEN_ORDER[best]!;
  if (anyDone) return "done";
  if (anyCanceled) return "canceled";
  return null;
}

/** A list row's mismatch: live children exist and the parent's status is
 * not the suggestion (the card's lasting badge — it covers CLI changes and
 * hand edits, which never toast). */
export function isMismatch(row: {
  status: string;
  children_total?: number;
  suggested_status?: string | null;
}): boolean {
  return (
    (row.children_total ?? 0) > 0 &&
    typeof row.suggested_status === "string" &&
    row.status !== row.suggested_status
  );
}

/** `k/n` closed children (the progress line): closed = total − open. */
export function childProgress(row: { children_open?: number; children_total?: number }): {
  closed: number;
  total: number;
} | null {
  const total = row.children_total ?? 0;
  if (total <= 0) return null;
  const open = Math.min(total, Math.max(0, row.children_open ?? 0));
  return { closed: total - open, total };
}

/** Every fired hint, in order (`parent_hints`, else the lone
 * `parent_hint`, else none). Defensive over any payload shape. */
export function hintsOf(data: unknown): ParentHint[] {
  if (!data || typeof data !== "object") return [];
  const record = data as HintedData;
  if (Array.isArray(record.parent_hints)) return record.parent_hints;
  return record.parent_hint ? [record.parent_hint] : [];
}

/** The parent-rule message lines of a response: the LAST `hints.length`
 * strings of `data.warnings` (the server appends them after any drift
 * warnings, one per hint), each cut to its first line — message 1's
 * remaining lines are CLI recipes the toast's fix button replaces — and
 * without the trailing `…: ticket task P move S` recipe sentence (the
 * same fix, as a button beside the text). */
export function hintTexts(data: unknown): string[] {
  const hints = hintsOf(data);
  if (hints.length === 0) return [];
  const warnings = warningTexts(data);
  const tail = warnings.slice(Math.max(0, warnings.length - hints.length));
  const lines = tail
    .map((text) => stripRecipe(text.split("\n")[0]!.trim()))
    .filter((text) => text.length > 0);
  // An older/odd payload without the texts: say it in UI words instead.
  return lines.length > 0 ? lines : hints.map(describeHint);
}

/** Drop a message's trailing CLI recipe sentence (`Move it to match:
 * ticket task P move S`, `Reopen it: ticket task …`). */
export function stripRecipe(line: string): string {
  return line.replace(/\s*[^.]*:\s*ticket task \S+ .*$/, "").trim();
}

/** A toast action: the button label plus the move it performs. */
export interface FixAction {
  label: string;
  parent: string;
  to: string;
}

/** The one-click fix for a hint: `match` → "Move P to S", `close` →
 * "Close P" (to the suggestion — done, or canceled), `reopen` /
 * `open_children` → "Reopen P" (to the suggestion). */
export function fixFor(hint: ParentHint): FixAction {
  const to = hint.suggested_status;
  const label =
    hint.kind === "match"
      ? `Move ${hint.parent} to ${to}`
      : hint.kind === "close"
        ? `Close ${hint.parent}`
        : `Reopen ${hint.parent}`;
  return { label, parent: hint.parent, to };
}

/** A sentence-case UI line for a hint (used where the server's own text
 * is unavailable or stale — the bulk reconcile). */
export function describeHint(hint: ParentHint): string {
  const { parent, parent_status: status, suggested_status: to } = hint;
  switch (hint.kind) {
    case "close":
      return `${parent} has no open children left — close it as ${to}?`;
    case "reopen":
    case "open_children":
      return `${parent} is ${status} but has open children — reopen it as ${to}?`;
    default:
      return `${parent} is ${status} — its children suggest ${to}`;
  }
}

/** Keep at most one hint per parent — the LAST one fired (the batch's
 * latest view of that family), in first-seen parent order. */
export function dedupeHints(hints: readonly ParentHint[]): ParentHint[] {
  const order: string[] = [];
  const last = new Map<string, ParentHint>();
  for (const hint of hints) {
    if (!last.has(hint.parent)) order.push(hint.parent);
    last.set(hint.parent, hint);
  }
  return order.map((parent) => last.get(parent)!);
}

/** Re-evaluate a collected hint against the parent's state AFTER the
 * batch (its status + its live children's statuses): `null` when the
 * family no longer mismatches — e.g. the batch closed the parent and all
 * its children together — else the hint with fresh fields and the kind
 * that fits the final state. */
export function reconcileHint(
  hint: ParentHint,
  family: { status: string; children: readonly string[] },
): ParentHint | null {
  const suggestion = suggestedStatus(family.children);
  if (suggestion === null || suggestion === family.status) return null;
  const open = isOpenStatus(family.status);
  const kind: ParentHint["kind"] = open
    ? isOpenStatus(suggestion)
      ? "match"
      : "close"
    : isClosedStatus(family.status) && isOpenStatus(suggestion)
      ? "reopen"
      : "match";
  return {
    ...hint,
    parent_status: family.status,
    suggested_status: suggestion,
    kind,
  };
}

/** The bulk summary's fix: one hint → its own label; several → one
 * "Fix N parents" that applies every suggestion. */
export function bulkFixLabel(hints: readonly ParentHint[]): string | null {
  if (hints.length === 0) return null;
  if (hints.length === 1) return fixFor(hints[0]!).label;
  return `Fix ${hints.length} parents`;
}
