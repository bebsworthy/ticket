// Links resource — the TCK-0020 route table.

import { request } from "./envelope.ts";
import type { LinkEntry } from "./types.ts";

export type LinkKindName = "blocks" | "related";

export interface LinksData {
  id: string;
  blocks: LinkEntry[];
  blocked_by: LinkEntry[];
  related: LinkEntry[];
}

export function linkAdd(id: string, kind: LinkKindName, other: string): Promise<unknown> {
  return request("POST", `/api/tasks/${encodeURIComponent(id)}/links`, { kind, other });
}

export function linkRemove(id: string, kind: LinkKindName, other: string): Promise<unknown> {
  return request("DELETE", `/api/tasks/${encodeURIComponent(id)}/links`, { kind, other });
}
