// History resource (TCK-0119) — `GET /api/history` (task/history.rs): every
// live ticket matching the list filters with its status history. No
// status word = every status; no window.

import { request, withQuery } from "./envelope.ts";
import type { HistoryData } from "./types.ts";

export interface HistoryQuery {
  status?: string[];
  theme?: string[];
  release?: number;
  q?: string;
  parent?: string;
}

export function historyList(query: HistoryQuery = {}): Promise<HistoryData> {
  return request<HistoryData>("GET", withQuery("/api/history", { ...query }));
}
