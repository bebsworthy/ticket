// The history timeline model (TCK-0119) — pure functions, so the rendering
// rules live (and are tested) outside the route component:
//
//   - one row per ticket; each status the ticket entered is a segment from
//     its entry to the next entry (the last open status runs to "now");
//   - the MAIN span starts at the first entry into a work status (todo or
//     later); `idea`/`backlog` stretches before it are "pre" — drawn
//     faded;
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
//     and URL-synced like the board's; the status filter picks tickets by
//     their CURRENT status (default: todo and later — idea/backlog-only
//     tickets stay out unless picked);
//   - the optional forecast (TCK-0120) projects when the open queue
//     (todo + doing) clears, by Monte Carlo over the project's recent
//     daily throughput on active days (idle stretches skipped) — never
//     by summing doing time, which assumes serial, gap-free work.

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

/** The earliest moment the row draws (domain start), or null. */
export function rowStart(timeline: Timeline): number | null {
  const starts = timeline.segments.map((segment) => segment.start);
  if (timeline.close) starts.push(timeline.close.at);
  return starts.length ? Math.min(...starts) : null;
}

// --- filters -------------------------------------------------------------------------

export type RangeKey = "all" | "7d" | "30d" | "90d" | "365d";
export type RangeMode = "active" | "closed";
export type SortKey = "start" | "closed" | "id";
export type GroupKey = "none" | "theme" | "parent";
export type Zoom = "hour" | "day" | "week" | "month";

export const RANGE_DAYS: Record<Exclude<RangeKey, "all">, number> = {
  "7d": 7,
  "30d": 30,
  "90d": 90,
  "365d": 365,
};

/** Pixels per day per zoom level. */
export const ZOOM_PX_PER_DAY: Record<Zoom, number> = { hour: 960, day: 72, week: 18, month: 4 };

/** Every status, in board order (the status filter's options). */
export const ALL_STATUSES = ["idea", "backlog", "todo", "doing", "done", "canceled"] as const;
/** The status filter's default: work statuses (todo and later). */
export const DEFAULT_STATUSES: readonly string[] = ["todo", "doing", "done", "canceled"];

/** `statuses` in board order, unknown (free-form) ones last. */
export function orderedStatuses(statuses: readonly string[]): string[] {
  const known = ALL_STATUSES.filter((status) => statuses.includes(status));
  const other = statuses.filter((status) => !(ALL_STATUSES as readonly string[]).includes(status));
  return [...known, ...other];
}

/** Is the status pick the default (todo and later)? */
export function isDefaultStatuses(statuses: readonly string[]): boolean {
  return sameSet(statuses, DEFAULT_STATUSES);
}

function sameSet(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((value) => b.includes(value));
}

export interface HistoryFilters {
  q: string;
  theme: string | null;
  release: number | null;
  parent: string | null;
  range: RangeKey;
  mode: RangeMode;
  /** Current statuses to show (multi-select). */
  statuses: string[];
  sort: SortKey;
  group: GroupKey;
  zoom: Zoom;
  /** Draw the forecast row (a view option, not a filter). */
  forecast: boolean;
}

export function defaultHistoryFilters(): HistoryFilters {
  return {
    q: "",
    theme: null,
    release: null,
    parent: null,
    range: "90d",
    mode: "active",
    statuses: [...DEFAULT_STATUSES],
    sort: "closed",
    group: "none",
    zoom: "week",
    forecast: true,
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
    // `?status=` repeats; one empty `status=` means "none picked".
    statuses: params.has("status")
      ? params.getAll("status").filter((value) => value.length > 0)
      : [...DEFAULT_STATUSES],
    sort: pick(params.get("sort"), ["start", "closed", "id"], base.sort),
    group: pick(params.get("group"), ["none", "theme", "parent"], base.group),
    zoom: pick(params.get("zoom"), ["hour", "day", "week", "month"], base.zoom),
    // On by default; only an explicit `forecast=0` turns it off.
    forecast: params.get("forecast") !== "0",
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
  if (!sameSet(filters.statuses, DEFAULT_STATUSES)) {
    if (filters.statuses.length === 0) params.set("status", "");
    for (const status of orderedStatuses(filters.statuses)) params.append("status", status);
  }
  if (filters.sort !== base.sort) params.set("sort", filters.sort);
  if (filters.group !== base.group) params.set("group", filters.group);
  if (filters.zoom !== base.zoom) params.set("zoom", filters.zoom);
  if (!filters.forecast) params.set("forecast", "0");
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
    (filters.mode !== base.mode ? 1 : 0) +
    (sameSet(filters.statuses, base.statuses) ? 0 : 1)
  );
}

/** Clear the narrowing filters, keep the view options. */
export function clearHistoryFilters(filters: HistoryFilters): HistoryFilters {
  const base = defaultHistoryFilters();
  return {
    ...filters,
    q: "",
    theme: null,
    release: null,
    parent: null,
    range: base.range,
    mode: base.mode,
    statuses: base.statuses,
  };
}

/** The range's lower bound at `now`, or null for all time. */
export function rangeFrom(range: RangeKey, now: number): number | null {
  return range === "all" ? null : now - RANGE_DAYS[range] * DAY_MS;
}

/** The scope filters (text, theme, release, parent) — what the forecast's
 * queue follows; the status pick and the range don't apply to it. */
export function rowInScope(row: HistoryRow, filters: HistoryFilters): boolean {
  if (!textMatches(row, filters.q)) return false;
  if (filters.theme && row.theme !== filters.theme) return false;
  if (filters.release !== null && row.release !== filters.release) return false;
  if (filters.parent && row.parent !== filters.parent) return false;
  return true;
}

/** Does a timeline pass the filters? */
export function timelineMatches(
  timeline: Timeline,
  filters: HistoryFilters,
  now: number,
): boolean {
  const row = timeline.row;
  if (!rowInScope(row, filters)) return false;
  if (!filters.statuses.includes(row.status)) return false;
  const from = rangeFrom(filters.range, now);
  if (filters.mode === "closed") {
    return timeline.close !== null && (from === null || timeline.close.at >= from);
  }
  if (from === null) return true;
  if (timeline.close && timeline.close.at >= from) return true;
  return timeline.segments.some((segment) => segment.end >= from);
}

/** Order rows: first work entry (or first drawn moment) ascending;
 * most recently closed first (open rows after, by start); or id. */
export function sortTimelines(timelines: Timeline[], sort: SortKey): Timeline[] {
  const startOf = (timeline: Timeline): number =>
    timeline.workStart ?? rowStart(timeline) ?? Number.POSITIVE_INFINITY;
  const sorted = [...timelines];
  sorted.sort((a, b) => {
    if (sort === "id") return createdOrder(a, b);
    if (sort === "closed") {
      const ca = a.close?.at ?? null;
      const cb = b.close?.at ?? null;
      if (ca !== null && cb !== null && ca !== cb) return cb - ca;
      if (ca === null && cb !== null) return 1;
      if (ca !== null && cb === null) return -1;
    }
    return startOf(a) - startOf(b) || createdOrder(a, b);
  });
  return sorted;
}

/** Creation order (TCK-0128): `created_at`, then `id` — `num` is a
 * per-clone sequence, never identity. */
function createdOrder(a: Timeline, b: Timeline): number {
  if (a.row.created_at !== b.row.created_at) return a.row.created_at < b.row.created_at ? -1 : 1;
  return a.row.id < b.row.id ? -1 : a.row.id > b.row.id ? 1 : 0;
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

// --- forecast (TCK-0120) -------------------------------------------------------------

/** Statuses the forecast counts as still to finish. */
export const QUEUE_STATUSES: ReadonlySet<string> = new Set(["todo", "doing"]);
/** Active days the throughput sample is drawn from. */
export const FORECAST_WINDOW_DAYS = 30;
/** How far back the sample may reach to find those active days. */
export const FORECAST_LOOKBACK_DAYS = 365;
const FORECAST_TRIALS = 2000;
/** A run that would take longer than this many days is cut off there. */
const FORECAST_HORIZON_DAYS = 3650;

export interface Forecast {
  /** Open tickets still to finish (todo + doing, in scope). */
  remaining: number;
  todo: number;
  doing: number;
  /** Done closes on the sampled active days (whole project). */
  completions: number;
  /** Active days sampled (≤ FORECAST_WINDOW_DAYS). */
  activeDays: number;
  /** Calendar days those active days span (idle days skipped inside). */
  spanDays: number;
  /** Mean throughput per active day. */
  perDay: number;
  /** Projected clear dates (ms); null without enough history. */
  p50: number | null;
  p85: number | null;
}

/** Mulberry32: a tiny seeded PRNG, so the forecast is stable across
 * re-renders (the minute tick must not make the dates jitter). */
function seededRandom(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4_294_967_296;
  };
}

/** Project when the in-scope queue clears.
 *
 * Throughput comes from the WHOLE project (every timeline, so a narrow
 * filter never starves the sample): done closes per trailing 24h day over
 * the most recent ACTIVE days — days with any recorded status change
 * anywhere in the project — reaching back as far as the lookback allows.
 * Idle days (a pause, a holiday) are skipped, so a break doesn't stretch
 * the projection; an active day with no close still counts as zero.
 * Each trial samples days with replacement until the queue is used up
 * (the last day counts fractionally); p50/p85 are read off the trials.
 *
 * Out of both sides: canceled closes (not throughput), and parents that
 * have children (they close with their children — counting them would
 * double-count the work). */
export function forecastQueue(
  all: Timeline[],
  inScope: (timeline: Timeline) => boolean,
  now: number,
  options: { windowDays?: number; lookbackDays?: number; trials?: number; seed?: number } = {},
): Forecast {
  const windowDays = options.windowDays ?? FORECAST_WINDOW_DAYS;
  const lookbackDays = options.lookbackDays ?? FORECAST_LOOKBACK_DAYS;
  const trials = options.trials ?? FORECAST_TRIALS;
  const parents = new Set(
    all.map((timeline) => timeline.row.parent).filter((id): id is string => id !== null),
  );
  const leaf = (timeline: Timeline): boolean => !parents.has(timeline.row.id);

  // Day buckets (0 = the trailing 24h) holding any recorded change.
  const bucket = (at: number): number | null => {
    const age = now - at;
    return age < 0 || age >= lookbackDays * DAY_MS ? null : Math.floor(age / DAY_MS);
  };
  const active = new Set<number>();
  for (const timeline of all) {
    for (const entry of timeline.row.history) {
      const b = bucket(Date.parse(entry.at));
      if (b !== null) active.add(b);
    }
  }
  const sampled = [...active].sort((a, b) => a - b).slice(0, windowDays);
  const slot = new Map(sampled.map((b, i) => [b, i]));
  const daily = new Array<number>(sampled.length).fill(0);
  for (const timeline of all) {
    const close = timeline.close;
    if (!close || close.status !== "done" || !leaf(timeline)) continue;
    const b = bucket(close.at);
    const i = b === null ? undefined : slot.get(b);
    if (i !== undefined) daily[i]! += 1;
  }
  const completions = daily.reduce((sum, count) => sum + count, 0);
  const activeDays = sampled.length;
  const spanDays = activeDays === 0 ? 0 : (sampled[activeDays - 1] as number) + 1;

  let todo = 0;
  let doing = 0;
  for (const timeline of all) {
    if (!leaf(timeline) || !inScope(timeline)) continue;
    if (timeline.row.status === "todo") todo++;
    else if (timeline.row.status === "doing") doing++;
  }
  const remaining = todo + doing;
  const base = {
    remaining,
    todo,
    doing,
    completions,
    activeDays,
    spanDays,
    perDay: activeDays === 0 ? 0 : completions / activeDays,
  };
  if (remaining === 0) return { ...base, p50: now, p85: now };
  if (completions === 0) return { ...base, p50: null, p85: null };

  const random = seededRandom(options.seed ?? 0x7c0120);
  const days: number[] = [];
  for (let trial = 0; trial < trials; trial++) {
    let left = remaining;
    let day = 0;
    while (day < FORECAST_HORIZON_DAYS) {
      const done = daily[Math.floor(random() * activeDays)] as number;
      if (done >= left) {
        day += left / done;
        left = 0;
        break;
      }
      left -= done;
      day += 1;
    }
    days.push(day);
  }
  days.sort((a, b) => a - b);
  const at = (p: number): number => now + (percentile(days, p) as number) * DAY_MS;
  return { ...base, p50: at(0.5), p85: at(0.85) };
}

/** A throughput rate: `2.3/day`, or `0.4/wk` under one a day. */
export function formatRate(perDay: number): string {
  return perDay >= 1 ? `${perDay.toFixed(1)}/day` : `${(perDay * 7).toFixed(1)}/wk`;
}

/** A calendar date: `Nov 15` (with the year when it isn't `now`'s). */
export function formatDay(at: number, now: number): string {
  const date = new Date(at);
  const label = `${MONTHS[date.getMonth()] as string} ${date.getDate()}`;
  return date.getFullYear() === new Date(now).getFullYear() ? label : `${label} ${date.getFullYear()}`;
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

/** Local-time ticks across [start, end] for the zoom level: hours (hour),
 * days (day), Mondays (week), month starts (month). A major tick marks the
 * next scale up (midnight on hours, a month start on days/weeks). */
export function axisTicks(start: number, end: number, zoom: Zoom): Tick[] {
  const ticks: Tick[] = [];
  const cursor = new Date(start);
  if (zoom === "hour") {
    cursor.setMinutes(0, 0, 0);
  } else {
    cursor.setHours(0, 0, 0, 0);
    if (zoom === "month") cursor.setDate(1);
    else if (zoom === "week") cursor.setDate(cursor.getDate() - ((cursor.getDay() + 6) % 7));
  }
  let guard = 0;
  while (cursor.getTime() <= end && guard++ < 20_000) {
    const at = cursor.getTime();
    if (at >= start) {
      const month = MONTHS[cursor.getMonth()] as string;
      const dayLabel = `${month} ${cursor.getDate()}`;
      let label: string;
      let major: boolean;
      if (zoom === "hour") {
        major = cursor.getHours() === 0;
        label = major ? dayLabel : `${String(cursor.getHours()).padStart(2, "0")}:00`;
      } else if (zoom === "month") {
        major = cursor.getMonth() === 0;
        label = major ? `${month} ${cursor.getFullYear()}` : month;
      } else {
        major = cursor.getDate() <= (zoom === "week" ? 7 : 1);
        label = dayLabel;
      }
      ticks.push({ at, label, major });
    }
    if (zoom === "hour") cursor.setHours(cursor.getHours() + 1);
    else if (zoom === "month") cursor.setMonth(cursor.getMonth() + 1);
    else cursor.setDate(cursor.getDate() + (zoom === "week" ? 7 : 1));
  }
  return ticks;
}
