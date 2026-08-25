// Board filters (TCK-0024 spec "Filters") — pure functions so the three
// behaviors under test live outside any component:
//
//   - theme/release selects ride the SAME list params the API exposes
//     (TCK-0020): theme as a slug, release as an exact number;
//   - text: length >= SERVER_Q_MIN goes to the server as `q` (the API's
//     case-insensitive title-substring filter); anything shorter stays
//     client-side as a substring match over the fetched titles (server
//     round-trips for 1–2 chars would fight the typing cadence);
//   - the whole state is URL-synced (shareable board states): the
//     canonical querystring form round-trips through parseBoardFilters.
//
// The board always fetches BOTH status groups explicitly (`status=open`,
// `status=closed` — the group words of the CLI surface): the GET default
// scope is the open statuses only, and repeated `status` params intersect,
// so one request can never cover all six columns.

import type { TaskListQuery } from "../api/tasks.ts";
import { withQuery } from "../api/envelope.ts";

export interface BoardFilters {
  /** Theme slug (exact match), null = all themes. */
  theme: string | null;
  /** Release number (exact match), null = all releases. */
  release: number | null;
  /** Raw text filter (may be short — see SERVER_Q_MIN). */
  q: string;
}

/** Text shorter than this never leaves the client. */
export const SERVER_Q_MIN = 3;

/** The empty filter (board default). */
export function noFilters(): BoardFilters {
  return { theme: null, release: null, q: "" };
}

/** Parse the shareable querystring form (`?theme=&release=&q=`). */
export function parseBoardFilters(search: string): BoardFilters {
  const params = new URLSearchParams(search.startsWith("?") ? search.slice(1) : search);
  const theme = params.get("theme");
  const releaseRaw = params.get("release");
  const release = releaseRaw !== null && /^\d+$/.test(releaseRaw) ? Number(releaseRaw) : null;
  return { theme: theme && theme.length > 0 ? theme : null, release, q: params.get("q") ?? "" };
}

/** The canonical querystring for `filters` (empty params omitted). */
export function boardFiltersSearch(filters: BoardFilters): string {
  const params = new URLSearchParams();
  if (filters.theme) params.set("theme", filters.theme);
  if (filters.release !== null) params.set("release", String(filters.release));
  if (filters.q) params.set("q", filters.q);
  return params.toString();
}

/** Is the text filter long enough to ride the server's `q` param? */
export function isServerSideText(q: string): boolean {
  return q.trim().length >= SERVER_Q_MIN;
}

/** The list-query params for one status group under `filters`. */
export function boardListQuery(filters: BoardFilters, group: "open" | "closed"): TaskListQuery {
  return {
    status: [group],
    theme: filters.theme ? [filters.theme] : undefined,
    release: filters.release ?? undefined,
    q: isServerSideText(filters.q) ? filters.q.trim() : undefined,
    // No `limit`: the API's default window (50 rows) applies — unlimited
    // is not expressible over the API (`limit=0` means "absent").
  };
}

/** The cache/query key for one group's list under `filters`. */
export function boardListKey(filters: BoardFilters, group: "open" | "closed"): string {
  return withQuery("/api/tasks", { ...boardListQuery(filters, group) });
}

/** The client-side text predicate for sub-threshold filters. */
export function clientTextMatch(title: string, q: string): boolean {
  const needle = q.trim().toLowerCase();
  if (needle.length === 0 || isServerSideText(q)) return true;
  return title.toLowerCase().includes(needle);
}
