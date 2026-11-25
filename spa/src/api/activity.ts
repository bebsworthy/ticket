// The project's activity (TCK-9trw) — `GET /api/activity`, a page of it at a
// time.

import { request, withQuery } from "./envelope.ts";
import type { ActivityData } from "./types.ts";

export interface ActivityQuery {
  ticket?: string;
  kind?: string;
  actor?: string;
}

/** The most entries the server puts on one page. */
const PAGE_MAX = 500;

/** The newest `count` entries (or all there are), from one page or more. */
export async function activityList(code: string, query: ActivityQuery, count: number): Promise<ActivityData> {
  let data: ActivityData | null = null;
  for (;;) {
    const missing = count - (data?.rows.length ?? 0);
    const page: ActivityData = await request<ActivityData>(
      "GET",
      withQuery("/api/activity", {
        ...query,
        cursor: data?.next ?? undefined,
        limit: Math.min(missing, PAGE_MAX),
      }),
      undefined,
      code,
    );
    data = data === null ? page : { ...page, rows: [...data.rows, ...page.rows] };
    if (data.next === null || data.rows.length >= count || page.rows.length === 0) return data;
  }
}
