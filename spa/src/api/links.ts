// Links resource — the TCK-0020 route table (POST/DELETE only: link
// LISTS are not a wire resource — they ride the `task show` payload as
// plain id arrays, see api/types.ts LinkIds).

import { request } from "./envelope.ts";

/** The `LinkKind::parse` spellings (`blocked-by` is accepted sugar — the
 * store inserts/looks up the stored `(other, id)` edge). */
export type LinkKindName = "blocks" | "blocked-by" | "related";

/** A completed link mutation (task::link_with JSON): stored-edge terms;
 * `cycle`/`warning` appear only when a `blocks` add closed a cycle —
 * `warning` is the CLI markdown line VERBATIM (TCK-0028's banner
 * contract; `cycle` stays for consumers that format it themselves). */
export interface LinkChangeData {
  action: "added" | "removed";
  from: string;
  kind: "blocks" | "related";
  to: string;
  cycle?: string[];
  warning?: string;
}

export function linkAdd(id: string, kind: LinkKindName, other: string): Promise<LinkChangeData> {
  return request("POST", `/api/tasks/${encodeURIComponent(id)}/links`, { kind, other });
}

export function linkRemove(id: string, kind: LinkKindName, other: string): Promise<LinkChangeData> {
  return request("DELETE", `/api/tasks/${encodeURIComponent(id)}/links`, { kind, other });
}
