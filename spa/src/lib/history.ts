// The history timeline model (TCK-0119) — pure functions, so the rendering
// rules live (and are tested) outside the route component:
//
//   - one row per ticket; each status the ticket entered is a segment from
//     its entry to the next entry (the last open status runs to "now");
//   - the MAIN span starts at the first entry into a work status (todo or
//     later); `idea`/`backlog` stretches before it are "pre" — hidden
//     unless the earlier-statuses toggle is on;
//   - the FINAL done/canceled gets no bar, only an end marker; a done that
//     was later reopened is an ordinary segment (it is not final);
//   - time before the first recorded entry (a legacy ticket, or a history
//     that starts after creation) is an "unknown" segment — drawn hatched,
//     never colored as a status it may not have had;
//   - cycle time = first work entry → final close, counted only when work
//     time was actually OBSERVED: the first work entry comes before the
//     close and the span is positive. Null while open, for a legacy ticket
//     whose one entry was synthesized, and for a history that jumps from
//     idea/backlog straight to the close (the git seed sees moves only at
//     commit granularity) — "unknown", never a fake 0 that drags the
//     median down;
//   - filters are client-side (the feed answers every ticket in one fetch)
//     and URL-synced like the board's.

import type { HistoryRow } from "../api/types.ts";
import { textMatches } from "./boardFilters.ts";

/** Statuses before work starts (the "pre" stretch). */
export const PRE_STATUSES: ReadonlySet<string> = new Set(["idea", "backlog"]);
/** Closed statuses (a final one is a marker, not a bar). */
export const CLOSED_STATUSES: ReadonlySet<string> = new Set(["done", "canceled"]);

export const DAY_MS = 86_400_000;
const HOUR_MS = 3_600_000;
const MINUTE_MS = 60_000;

export interface Segment {
  /** null = unknown (before the first recorded entry). */
  status: string | null;
  start: number;
  end: number;
  /** Before the first work entry (hidden unless the toggle is on). */
  pre: boolean;
  /** The last open status — runs to now (soft trailing edge). */
  open: boolean;
}

export interface CloseMarker {
  status: string;
  at: number;
}

export interface Timeline {
  row: HistoryRow;
  segments: Segment[];
  close: CloseMarker | null;
  /** First entry into a work status (todo or later), ms. */
  workStart: number | null;
  /** First work entry → final close; null while open / unknown. */
  cycleMs: number | null;
  /** Transitions out of a closed status. */
  reopens: number;
}

/** Build one row's timeline at `now` (ms). */
export function buildTimeline(row: HistoryRow, now: number): Timeline {
  const entries = row.history
    .map((entry) => ({ status: entry.status, at: Date.parse(entry.at) }))
    .filter((entry) => !Number.isNaN(entry.at));
  const created = Date.parse(row.created_at);
  const firstWork = entries.findIndex((entry) => !PRE_STATUSES.has(entry.status));
  const segments: Segment[] = [];
  const first = entries[0];
  // A gap of a second or less is clock noise (creation and its first
  // entry are stamped from the same `now`).
  if (first && !Number.isNaN(created) && first.at - created > 1000) {
    segments.push({
      status: null,
      start: created,
      end: first.at,
      pre: firstWork !== 0,
      open: false,
    });
  }
  let close: CloseMarker | null = null;
  let reopens = 0;
  entries.forEach((entry, index) => {
    const next = entries[index + 1];
    if (!next) {
      if (CLOSED_STATUSES.has(entry.status)) {
        close = { status: entry.status, at: entry.at };
        return;
      }
      segments.push({
        status: entry.status,
        start: entry.at,
        end: Math.max(entry.at, now),
        pre: firstWork === -1,
        open: true,
      });
      return;
    }
    if (CLOSED_STATUSES.has(entry.status) && !CLOSED_STATUSES.has(next.status)) reopens++;
    segments.push({
      status: entry.status,
      start: entry.at,
      end: next.at,
      pre: firstWork === -1 || index < firstWork,
      open: false,
    });
  });
  const workStart = firstWork === -1 ? null : (entries[firstWork] as { at: number }).at;
  const closed = close as CloseMarker | null;
  // Observed work: the first work entry is not the close itself, and
  // the span is positive.
  const cycleMs =
    row.recorded &&
    closed !== null &&
    workStart !== null &&
    firstWork < entries.length - 1 &&
    closed.at > workStart
      ? closed.at - workStart
      : null;
  return { row, segments, close: closed, workStart, cycleMs, reopens };
}

/** The segments a row draws under the earlier-statuses toggle. */
export function visibleSegments(timeline: Timeline, earlier: boolean): Segment[] {
  return earlier ? timeline.segments : timeline.segments.filter((segment) => !segment.pre);
}

/** Does the row draw anything at all (a bar or the close marker)? */
export function drawsAnything(timeline: Timeline, earlier: boolean): boolean {
  return timeline.close !== null || visibleSegments(timeline, earlier).length > 0;
}

/** The earliest moment the row draws (domain start), or null. */
export function rowStart(timeline: Timeline, earlier: boolean): number | null {
  const starts = visibleSegments(timeline, earlier).map((segment) => segment.start);
  if (timeline.close) starts.push(timeline.close.at);
  return starts.length ? Math.min(...starts) : null;
}

// --- filters -------------------------------------------------------------------------

export type RangeKey = "all" | "7d" | "30d" | "90d" | "365d";
export type RangeMode = "active" | "closed";
export type SortKey = "start" | "closed" | "id";
export type GroupKey = "none" | "theme" | "parent";
export type Zoom = "day" | "week" | "month";

export const RANGE_DAYS: Record<Exclude<RangeKey, "all">, number> = {
  "7d": 7,
  "30d": 30,
  "90d": 90,
  "365d": 365,
};

/** Pixels per day per zoom level. */
export const ZOOM_PX_PER_DAY: Record<Zoom, number> = { day: 72, week: 18, month: 4 };

export interface HistoryFilters {
  q: string;
  theme: string | null;
  release: number | null;
  parent: string | null;
  range: RangeKey;
  mode: RangeMode;
  /** Show the pre-todo statuses (idea/backlog). */
  earlier: boolean;
  sort: SortKey;
  group: GroupKey;
  zoom: Zoom;
}

export function defaultHistoryFilters(): HistoryFilters {
  return {
    q: "",
    theme: null,
    release: null,
    parent: null,
    range: "90d",
    mode: "active",
    earlier: false,
    sort: "start",
    group: "none",
    zoom: "week",
  };
}

function pick<T extends string>(value: string | null, allowed: readonly T[], fallback: T): T {
  return value !== null && (allowed as readonly string[]).includes(value) ? (value as T) : fallback;
}

/** Parse the shareable querystring (lenient: bogus values → defaults). */
export function parseHistoryFilters(search: string): HistoryFilters {
  const params = new URLSearchParams(search.startsWith("?") ? search.slice(1) : search);
  const base = defaultHistoryFilters();
  const releaseRaw = params.get("release");
  const nonEmpty = (key: string): string | null => {
    const value = params.get(key);
    return value && value.length > 0 ? value : null;
  };
  return {
    q: params.get("q") ?? "",
    theme: nonEmpty("theme"),
    release: releaseRaw !== null && /^\d+$/.test(releaseRaw) ? Number(releaseRaw) : null,
    parent: nonEmpty("parent"),
    range: pick(params.get("range"), ["all", "7d", "30d", "90d", "365d"], base.range),
    mode: pick(params.get("mode"), ["active", "closed"], base.mode),
    earlier: params.get("earlier") === "1",
    sort: pick(params.get("sort"), ["start", "closed", "id"], base.sort),
    group: pick(params.get("group"), ["none", "theme", "parent"], base.group),
    zoom: pick(params.get("zoom"), ["day", "week", "month"], base.zoom),
  };
}

/** The canonical querystring (defaults omitted). */
export function historyFiltersSearch(filters: HistoryFilters): string {
  const base = defaultHistoryFilters();
  const params = new URLSearchParams();
  if (filters.q) params.set("q", filters.q);
  if (filters.theme) params.set("theme", filters.theme);
  if (filters.release !== null) params.set("release", String(filters.release));
  if (filters.parent) params.set("parent", filters.parent);
  if (filters.range !== base.range) params.set("range", filters.range);
  if (filters.mode !== base.mode) params.set("mode", filters.mode);
  if (filters.earlier) params.set("earlier", "1");
  if (filters.sort !== base.sort) params.set("sort", filters.sort);
  if (filters.group !== base.group) params.set("group", filters.group);
  if (filters.zoom !== base.zoom) params.set("zoom", filters.zoom);
  return params.toString();
}

/** How many filters NARROW the set (view options — sort, group, zoom,
 * the toggle — are not filters). */
export function historyFilterCount(filters: HistoryFilters): number {
  const base = defaultHistoryFilters();
  return (
    (filters.q.trim() ? 1 : 0) +
    (filters.theme ? 1 : 0) +
    (filters.release !== null ? 1 : 0) +
    (filters.parent ? 1 : 0) +
    (filters.range !== base.range ? 1 : 0) +
    (filters.mode !== base.mode ? 1 : 0)
  );
}

/** Clear the narrowing filters, keep the view options. */
export function clearHistoryFilters(filters: HistoryFilters): HistoryFilters {
  const base = defaultHistoryFilters();
  return { ...filters, q: "", theme: null, release: null, parent: null, range: base.range, mode: base.mode };
}

/** The range's lower bound at `now`, or null for all time. */
export function rangeFrom(range: RangeKey, now: number): number | null {
  return range === "all" ? null : now - RANGE_DAYS[range] * DAY_MS;
}

/** Does a timeline pass the filters? */
export function timelineMatches(
  timeline: Timeline,
  filters: HistoryFilters,
  now: number,
): boolean {
  const row = timeline.row;
  if (!textMatches(row, filters.q)) return false;
  if (filters.theme && row.theme !== filters.theme) return false;
  if (filters.release !== null && row.release !== filters.release) return false;
  if (filters.parent && row.parent !== filters.parent) return false;
  if (!drawsAnything(timeline, filters.earlier)) return false;
  const from = rangeFrom(filters.range, now);
  if (filters.mode === "closed") {
    return timeline.close !== null && (from === null || timeline.close.at >= from);
  }
  if (from === null) return true;
  if (timeline.close && timeline.close.at >= from) return true;
  return visibleSegments(timeline, filters.earlier).some((segment) => segment.end >= from);
}

/** Order rows: first work entry (or first drawn moment) ascending;
 * most recently closed first (open rows after, by start); or id. */
export function sortTimelines(timelines: Timeline[], sort: SortKey, earlier: boolean): Timeline[] {
  const startOf = (timeline: Timeline): number =>
    timeline.workStart ?? rowStart(timeline, earlier) ?? Number.POSITIVE_INFINITY;
  const sorted = [...timelines];
  sorted.sort((a, b) => {
    if (sort === "id") return a.row.num - b.row.num;
    if (sort === "closed") {
      const ca = a.close?.at ?? null;
      const cb = b.close?.at ?? null;
      if (ca !== null && cb !== null && ca !== cb) return cb - ca;
      if (ca === null && cb !== null) return 1;
      if (ca !== null && cb === null) return -1;
    }
    return startOf(a) - startOf(b) || a.row.num - b.row.num;
  });
  return sorted;
}

export interface TimelineGroup {
  key: string;
  label: string;
  timelines: Timeline[];
}

/** Group rows by theme or parent (the group keeps the sorted order;
 * groups order by label, the ungrouped bucket last). */
export function groupTimelines(timelines: Timeline[], group: GroupKey): TimelineGroup[] {
  if (group === "none") return [{ key: "", label: "", timelines }];
  const buckets = new Map<string, Timeline[]>();
  for (const timeline of timelines) {
    const key = (group === "theme" ? timeline.row.theme : timeline.row.parent) ?? "";
    const bucket = buckets.get(key) ?? [];
    bucket.push(timeline);
    buckets.set(key, bucket);
  }
  const none = group === "theme" ? "No theme" : "No parent";
  return [...buckets.entries()]
    .map(([key, rows]) => ({ key, label: key || none, timelines: rows }))
    .sort((a, b) => (a.key === "") === (b.key === "") ? a.label.localeCompare(b.label) : a.key === "" ? 1 : -1);
}

// --- summary + formatting ------------------------------------------------------------

export interface HistorySummary {
  count: number;
  closed: number;
  medianCycleMs: number | null;
  p85CycleMs: number | null;
}

/** Nearest-rank percentile over sorted values. */
function percentile(sorted: number[], p: number): number | null {
  if (sorted.length === 0) return null;
  const rank = Math.max(1, Math.ceil(p * sorted.length));
  return sorted[rank - 1] as number;
}

export function summarize(timelines: Timeline[]): HistorySummary {
  const cycles = timelines
    .map((timeline) => timeline.cycleMs)
    .filter((value): value is number => value !== null)
    .sort((a, b) => a - b);
  return {
    count: timelines.length,
    closed: timelines.filter((timeline) => timeline.close !== null).length,
    medianCycleMs: percentile(cycles, 0.5),
    p85CycleMs: percentile(cycles, 0.85),
  };
}

/** A compact duration: `45m`, `5h`, `3d 4h`, `2w 3d`. */
export function formatDuration(ms: number): string {
  const safe = Math.max(0, ms);
  if (safe < HOUR_MS) return `${Math.max(1, Math.round(safe / MINUTE_MS))}m`;
  if (safe < DAY_MS) return `${Math.round(safe / HOUR_MS)}h`;
  const days = Math.floor(safe / DAY_MS);
  if (days < 14) {
    const hours = Math.round((safe - days * DAY_MS) / HOUR_MS);
    return hours > 0 && hours < 24 ? `${days}d ${hours}h` : `${days}d`;
  }
  const weeks = Math.floor(days / 7);
  const rest = days - weeks * 7;
  return rest > 0 ? `${weeks}w ${rest}d` : `${weeks}w`;
}

// --- the axis ------------------------------------------------------------------------

export interface Tick {
  at: number;
  label: string;
  /** A stronger boundary (month start on the week/day scales). */
  major: boolean;
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** Local-time ticks across [start, end] for the zoom level: days (day),
 * Mondays (week), month starts (month). */
export function axisTicks(start: number, end: number, zoom: Zoom): Tick[] {
  const ticks: Tick[] = [];
  const cursor = new Date(start);
  cursor.setHours(0, 0, 0, 0);
  if (zoom === "month") {
    cursor.setDate(1);
  } else if (zoom === "week") {
    const shift = (cursor.getDay() + 6) % 7; // back to Monday
    cursor.setDate(cursor.getDate() - shift);
  }
  let guard = 0;
  while (cursor.getTime() <= end && guard++ < 5000) {
    const at = cursor.getTime();
    if (at >= start) {
      const month = MONTHS[cursor.getMonth()] as string;
      const label =
        zoom === "month"
          ? cursor.getMonth() === 0
            ? `${month} ${cursor.getFullYear()}`
            : month
          : `${month} ${cursor.getDate()}`;
      ticks.push({ at, label, major: zoom !== "month" && cursor.getDate() <= (zoom === "week" ? 7 : 1) });
    }
    if (zoom === "month") cursor.setMonth(cursor.getMonth() + 1);
    else cursor.setDate(cursor.getDate() + (zoom === "week" ? 7 : 1));
  }
  return ticks;
}
