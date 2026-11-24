// Links resource — the TCK-0020 route table (POST/DELETE only: link
// LISTS are not a wire resource — they ride the `task show` payload as
// plain id arrays, see api/types.ts LinkIds).

import { request } from "./envelope.ts";
import type { HintedData } from "../lib/parents.ts";

/** The `LinkKind::parse` spellings (`blocked-by` is accepted sugar — the
 * store inserts/looks up the stored `(other, id)` edge). */
export type LinkKindName = "blocks" | "blocked-by" | "related" | "parent";

/** A completed link mutation (task::link_with JSON): stored-edge terms;
 * `cycle`/`warning` appear only when a `blocks` add closed a cycle —
 * `warning` is the CLI markdown line VERBATIM (TCK-0028's banner
 * contract; `cycle` stays for consumers that format it themselves). */
export interface LinkChangeData extends HintedData {
  action: "added" | "removed";
  from: string;
  kind: "blocks" | "related" | "parent";
  to: string;
  cycle?: string[];
  warning?: string;
  /** TCK-0116: a `parent` add that replaced the old parent names it. */
  replaced?: string;
}

/** `code`: the ticket's project, when it is not the active route's. */
export function linkAdd(id: string, kind: LinkKindName, other: string, code?: string): Promise<LinkChangeData> {
  return request("POST", `/api/tasks/${encodeURIComponent(id)}/links`, { kind, other }, code);
}

/** The cycle a link add closed, as the server words it (null: none).
 * `warning` is the CLI line verbatim; the `cycle` join is TCK-0025's
 * fallback for older payloads, identical by construction. */
export function cycleText(change: LinkChangeData): string | null {
  return change.warning ?? (change.cycle ? `⚠ blocks cycle detected: ${change.cycle.join(" → ")}` : null);
}

export function linkRemove(id: string, kind: LinkKindName, other: string): Promise<LinkChangeData> {
  return request("DELETE", `/api/tasks/${encodeURIComponent(id)}/links`, { kind, other });
}
