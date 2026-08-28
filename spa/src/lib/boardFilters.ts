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
//     Sort (TCK-0051) serializes ONLY when non-default — absence IS the
//     default — and parsing is lenient: an absent/bogus `sort` falls back
//     to "priority" (Board re-opens its localStorage chain from there).
//
// The board always fetches BOTH status groups explicitly (`status=open`,
// `status=closed` — the group words of the CLI surface): the GET default
// scope is the open statuses only, and repeated `status` params intersect,
// so one request can never cover all six columns.

import type { TaskListQuery } from "../api/tasks.ts";
import { withQuery } from "../api/envelope.ts";
import type { GroupMode, SortMode } from "./boardModel.ts";

export interface BoardFilters {
  /** Theme slug (exact match), null = all themes. */
  theme: string | null;
  /** Release number (exact match), null = all releases. */
  release: number | null;
  /** Raw text filter (may be short — see SERVER_Q_MIN). */
  q: string;
  /** Column ordering (TCK-0041). View-only: never a wire param (TCK-0051). */
  sort: SortMode;
  /** In-column grouping lens (TCK-0059). View-only like `sort` — never a
   * fetch param — but unlike `sort` it is a per-session lens: URL-synced,
   * never localStorage-persisted. */
  group: GroupMode;
}

/** Text shorter than this never leaves the client. */
export const SERVER_Q_MIN = 3;

/** The empty filter (board default). */
export function noFilters(): BoardFilters {
  return { theme: null, release: null, q: "", sort: "priority", group: "none" };
}

/** Parse the shareable querystring form (`?theme=&release=&q=&sort=&group=`). */
export function parseBoardFilters(search: string): BoardFilters {
  const params = new URLSearchParams(search.startsWith("?") ? search.slice(1) : search);
  const theme = params.get("theme");
  const releaseRaw = params.get("release");
  const release = releaseRaw !== null && /^\d+$/.test(releaseRaw) ? Number(releaseRaw) : null;
  const sortRaw = params.get("sort");
  const sort: SortMode = sortRaw === "created" || sortRaw === "priority" ? sortRaw : "priority";
  // Group is lenient like sort: only the two non-default modes parse;
  // absence or a bogus word is the default (TCK-0059).
  const groupRaw = params.get("group");
  const group: GroupMode = groupRaw === "theme" || groupRaw === "release" ? groupRaw : "none";
  return { theme: theme && theme.length > 0 ? theme : null, release, q: params.get("q") ?? "", sort, group };
}

/** The canonical querystring for `filters` (empty/default params omitted). */
export function boardFiltersSearch(filters: BoardFilters): string {
  const params = new URLSearchParams();
  if (filters.theme) params.set("theme", filters.theme);
  if (filters.release !== null) params.set("release", String(filters.release));
  if (filters.q) params.set("q", filters.q);
  if (filters.sort !== "priority") params.set("sort", filters.sort);
  if (filters.group !== "none") params.set("group", filters.group);
  return params.toString();
}

/** Is the text filter long enough to ride the server's `q` param? */
export function isServerSideText(q: string): boolean {
  return q.trim().length >= SERVER_Q_MIN;
}

/** The list-query params for one status group under `filters`. Fields are
 * picked explicitly: `sort` (TCK-0051) and `group` (TCK-0059) are
 * view-only lenses and must never leak into the wire params (or, via the
 * spread below, the cache key). */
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
