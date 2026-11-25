// The query language (TCK-yj16) — `GET /api/query`, the core of `ticket
// query`: here only which tickets it keeps.

import { request, withQuery } from "./envelope.ts";

export interface QueryIds {
  query: string;
  ids: string[];
  total: number;
}

export const queryIdsPath = (query: string): string => withQuery("/api/query", { q: query, ids: 1 });

export function queryIds(query: string, code: string | null): Promise<QueryIds> {
  return request<QueryIds>("GET", queryIdsPath(query), undefined, code);
}
