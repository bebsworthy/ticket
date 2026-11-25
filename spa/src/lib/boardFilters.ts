// Board filters (TCK-0024 spec "Filters") — pure functions so the three
// behaviors under test live outside any component:
//
//   - theme/release selects ride the SAME list params the API exposes
//     (TCK-0020): theme as a slug, release as an exact number;
//   - text: length >= SERVER_Q_MIN goes to the server as `q` (the API's
//     case-insensitive title-substring filter); anything shorter stays
//     client-side as a substring match over the fetched titles (server
//     round-trips for 1–2 chars would fight the typing cadence);
//   - a query in the text (TCK-yj16) is the server's alone: the list gets it
//     as `query`, the rows of the other views are checked by id;
//   - the whole state is URL-synced (shareable board states): the
//     canonical querystring form round-trips through parseBoardFilters.
//
// The board always fetches BOTH status groups explicitly (`status=open`,
// `status=closed` — the group words of the CLI surface): the GET default
// scope is the open statuses only, and repeated `status` params intersect,
// so one request can never cover all six columns.

import type { TaskListQuery } from "../api/tasks.ts";
import { withQuery } from "../api/envelope.ts";
import type { GroupMode } from "./boardModel.ts";
import {
  noSharedFilters,
  parseSharedFilters,
  searchParams,
  sharedFiltersParams,
  type SharedFilters,
} from "./sharedFilters.ts";

/** The board's and the list's filters: the shared ones (TCK-jg75) plus
 * the grouping lens. */
export interface BoardFilters extends SharedFilters {
  /** In-column grouping lens (TCK-0059, theme-only since TCK-0080). View-
   * only — never a fetch param, counted or cleared — and a per-session
   * lens: URL-synced, never localStorage-persisted. */
  group: GroupMode;
}

/** Text shorter than this never leaves the client. */
export const SERVER_Q_MIN = 3;

/** The empty filter (board default). */
export function noFilters(): BoardFilters {
  return { ...noSharedFilters(), group: "none" };
}

/** The lens is lenient: only the non-default mode parses; absence or a
 * bogus word is the default (TCK-0059). */
export function parseGroup(search: string): GroupMode {
  return searchParams(search).get("group") === "theme" ? "theme" : "none";
}

/** Parse the shareable querystring form (`?theme=&release=&q=&parent=&ready=&group=`). */
export function parseBoardFilters(search: string): BoardFilters {
  return { ...parseSharedFilters(search), group: parseGroup(search) };
}

/** The canonical querystring for `filters` (empty/default params omitted). */
export function boardFiltersSearch(filters: BoardFilters): string {
  const params = sharedFiltersParams(filters);
  if (filters.group !== "none") params.set("group", filters.group);
  return params.toString();
}

/** TCK-0098: would a freshly created ticket show under `filters`? (The
 * composer inherits the theme filter, so a create usually stays visible
 * — Board clears the filters only when it would not.) Text is matched
 * the way either side of the threshold does: a title substring.
 * `ready` is the server's answer (the timeline's and the streams' rows carry
 * it; the board's are filtered on the server). */
export function matchesFilters(
  ticket: {
    id?: string;
    title: string;
    theme: string | null;
    release: number | null;
    parent?: string | null;
    was?: string | null;
    ready?: boolean;
  },
  filters: SharedFilters,
): boolean {
  if (filters.theme !== null && ticket.theme !== filters.theme) return false;
  if (filters.parent && (ticket.parent ?? null) !== filters.parent) return false;
  if (filters.release !== null && ticket.release !== filters.release) return false;
  if (filters.ready && ticket.ready !== true) return false;
  if (filters.match) return ticket.id !== undefined && filters.match.ids.has(ticket.id);
  return filters.q.trim().length === 0 || textMatches(ticket, filters.q);
}

/** The text filter's predicate — the server's `q` rule (api.rs
 * `row_matches_text`), mirrored: a case-insensitive title substring, OR a
 * partial ticket id (TCK-0113, widened by TCK-0128) — `[0-9a-z]` (an
 * optional leading `#`) found inside the id's suffix (`k3v`, `#k3v9` →
 * TCK-k3v9), digits also inside the legacy `was` number (`91`, `#0091` →
 * the ticket migrated from TCK-0091), or `PREFIX-xxx` as a prefix of the
 * id or of `was` (`tck-k3`, `tck-009`). A bare prefix (`tck`) never
 * matches by id: it would match every ticket. */
export function textMatches(
  ticket: { id?: string; was?: string | null; title: string },
  q: string,
): boolean {
  const needle = q.trim().toLowerCase();
  if (needle.length === 0) return true;
  if (ticket.title.toLowerCase().includes(needle)) return true;
  const id = ticket.id?.toLowerCase();
  if (!id) return false;
  const was = ticket.was?.toLowerCase() ?? null;
  const suffixOf = (value: string): string => value.slice(value.lastIndexOf("-") + 1);
  const fragment = /^#?([0-9a-z]+)$/.exec(needle);
  if (fragment) {
    const part = fragment[1]!;
    if (suffixOf(id).includes(part)) return true;
    return /^\d+$/.test(part) && was !== null && suffixOf(was).includes(part);
  }
  return (
    /^[a-z][a-z0-9-]*-[0-9a-z]*$/.test(needle) &&
    (id.startsWith(needle) || (was !== null && was.startsWith(needle)))
  );
}

/** Is the text filter long enough to ride the server's `q` param? */
export function isServerSideText(q: string): boolean {
  return q.trim().length >= SERVER_Q_MIN;
}

/** The API's default list window (the CLI's 50) — and the step a
 * truncated group's "show more" widens by (TCK-0092). */
export const LIST_WINDOW = 50;

/** `limit=0`: no window. The open group always fetches this (TCK-0117) —
 * a lane missing cards misreads the work; only the closed group, whose
 * history grows without bound, is windowed. */
export const LIST_ALL = 0;

/** The list-query params for one status group under `filters`, fetching
 * `window` rows. Fields are picked explicitly: `group` (TCK-0059) is a
 * view-only lens and must never leak into the wire params (or, via the
 * spread below, the cache key). */
export function boardListQuery(
  filters: BoardFilters,
  group: "open" | "closed",
  window: number = group === "open" ? LIST_ALL : LIST_WINDOW,
): TaskListQuery {
  return {
    // First, so that the key of a list with a query begins with it
    // (events/feed.svelte.ts).
    query: filters.match?.text,
    status: [group],
    theme: filters.theme ? [filters.theme] : undefined,
    release: filters.release ?? undefined,
    q: !filters.match && isServerSideText(filters.q) ? filters.q.trim() : undefined,
    parent: filters.parent ? filters.parent : undefined,
    ready: filters.ready ? 1 : undefined,
    // The default window rides the API's own default (no `limit` param —
    // the key stays the plain filter key); a "show more" widened window
    // (TCK-0092) and the open group's LIST_ALL ask explicitly.
    limit: window === LIST_WINDOW ? undefined : window,
  };
}

/** The cache/query key for one group's list under `filters` (at the
 * group's default window unless `window` overrides it). */
export function boardListKey(
  filters: BoardFilters,
  group: "open" | "closed",
  window: number = group === "open" ? LIST_ALL : LIST_WINDOW,
): string {
  return withQuery("/api/tasks", { ...boardListQuery(filters, group, window) });
}

/** The client-side text predicate for sub-threshold filters (at or
 * past the threshold the server already filtered the rows). */
export function clientTextMatch(ticket: { id: string; title: string }, q: string): boolean {
  if (q.trim().length === 0 || isServerSideText(q)) return true;
  return textMatches(ticket, q);
}
