// The history timeline model (TCK-0119): the rendering rules — main span
// from the first work entry, pre-todo stretches behind the toggle, no bar
// for the FINAL close (a marker instead) while a reopened done keeps its
// bar, unknown time before the first recorded entry, open bars to now —
// plus cycle time, reopens, the client-side filters and their URL
// round-trip, sorting, grouping, the summary, durations and axis ticks.

import { describe, expect, it } from "vitest";
import type { HistoryRow } from "../src/api/types.ts";
import {
  DAY_MS,
  axisTicks,
  buildTimeline,
  clearHistoryFilters,
  defaultHistoryFilters,
  forecastQueue,
  formatDay,
  formatRate,
  formatDuration,
  groupTimelines,
  historyFilterCount,
  historyFiltersSearch,
  parseHistoryFilters,
  rowInScope,
  sortTimelines,
  summarize,
  timelineMatches,
  type HistoryFilters,
} from "../src/lib/history.ts";

const NOW = Date.parse("2026-11-08T12:00:00Z");
const day = (n: number): string => new Date(NOW - n * DAY_MS).toISOString().replace(/\.\d{3}Z$/, "Z");

function row(id: string, history: Array<[string, number]>, extra: Partial<HistoryRow> = {}): HistoryRow {
  const entries = history.map(([status, ago]) => ({ status, at: day(ago) }));
  const last = entries[entries.length - 1]!;
  const closed = last.status === "done" || last.status === "canceled";
  return {
    id,
    num: Number(id.split("-")[1]),
    title: `Ticket ${id}`,
    status: last.status,
    theme: null,
    release: null,
    parent: null,
    created_at: entries[0]!.at,
    closed_at: closed ? last.at : null,
    status_changed_at: last.at,
    history: entries,
    recorded: true,
    ...extra,
  };
}

const filters = (patch: Partial<HistoryFilters> = {}): HistoryFilters => ({
  ...defaultHistoryFilters(),
  ...patch,
});

describe("buildTimeline: the rendering rules", () => {
  it("the final done is a marker, never a bar; the main span starts at todo", () => {
    const t = buildTimeline(row("TCK-0001", [["idea", 20], ["todo", 10], ["doing", 6], ["done", 2]]), NOW);
    expect(t.segments.map((s) => [s.status, s.pre])).toEqual([
      ["idea", true],
      ["todo", false],
      ["doing", false],
    ]);
    expect(t.close).toEqual({ status: "done", at: NOW - 2 * DAY_MS, notes: [] });
    expect(t.workStart).toBe(NOW - 10 * DAY_MS);
    expect(t.cycleMs).toBe(8 * DAY_MS);
  });

  it("a reason is on the entry it names: a bar or the close marker", () => {
    const note = (status: string, ago: number, text: string) => ({ status, since: day(ago), text, at: day(0) });
    const t = buildTimeline(
      row("TCK-0001", [["todo", 10], ["doing", 6], ["todo", 4], ["doing", 3], ["done", 2]], {
        status_notes: [
          note("doing", 6, "hotfix"),
          note("doing", 6, "approved"),
          note("done", 2, "shipped"),
          note("done", 1, "folded away elsewhere"),
        ],
      }),
      NOW,
    );
    const texts = (notes: { text: string }[]) => notes.map((n) => n.text);
    expect(t.segments.map((s) => texts(s.notes))).toEqual([[], ["hotfix", "approved"], [], []]);
    expect(texts(t.close!.notes)).toEqual(["shipped"]);
  });

  it("a reopened done keeps a bar; the reopen is counted and the open tail runs to now", () => {
    const t = buildTimeline(
      row("TCK-0002", [["todo", 10], ["doing", 8], ["done", 6], ["todo", 3], ["doing", 1]]),
      NOW,
    );
    expect(t.segments.map((s) => s.status)).toEqual(["todo", "doing", "done", "todo", "doing"]);
    expect(t.close).toBeNull();
    expect(t.reopens).toBe(1);
    expect(t.cycleMs).toBeNull();
    const tail = t.segments[t.segments.length - 1]!;
    expect(tail.open).toBe(true);
    expect(tail.end).toBe(NOW);
  });

  it("a canceled close is a marker too", () => {
    const t = buildTimeline(row("TCK-0003", [["todo", 5], ["canceled", 1]]), NOW);
    expect(t.close?.status).toBe("canceled");
    expect(t.segments.map((s) => s.status)).toEqual(["todo"]);
  });

  it("time before the first recorded entry is unknown, never a guessed status", () => {
    const legacy = row("TCK-0004", [["done", 3]], {
      created_at: day(30),
      recorded: false,
    });
    const t = buildTimeline(legacy, NOW);
    expect(t.segments).toHaveLength(1);
    expect(t.segments[0]).toMatchObject({ status: null, start: NOW - 30 * DAY_MS, end: NOW - 3 * DAY_MS });
    // A work-status first entry: the unknown stretch is in the main span.
    expect(t.segments[0]!.pre).toBe(false);
    expect(t.close?.status).toBe("done");
    // A synthesized history has no trustworthy cycle time.
    expect(t.cycleMs).toBeNull();
  });

  it("cycle time counts only observed work time: a backlog → done jump or a zero span is unknown", () => {
    const jump = buildTimeline(row("TCK-0006", [["backlog", 9], ["done", 2]]), NOW);
    expect(jump.close?.status).toBe("done");
    expect(jump.cycleMs).toBeNull();
    // The bars are unchanged: the backlog stretch (pre) and the marker.
    expect(jump.segments.map((s) => [s.status, s.pre])).toEqual([["backlog", true]]);
    const instant = buildTimeline(row("TCK-0007", [["todo", 2], ["done", 2]]), NOW);
    expect(instant.cycleMs).toBeNull();
    // Unknown cycles stay out of the summary instead of dragging it to 0.
    const real = buildTimeline(row("TCK-0008", [["todo", 6], ["done", 2]]), NOW);
    expect(summarize([jump, instant, real]).medianCycleMs).toBe(4 * DAY_MS);
  });

  it("an idea-only ticket is out by default and in once idea is picked", () => {
    const t = buildTimeline(row("TCK-0005", [["idea", 4]]), NOW);
    expect(t.workStart).toBeNull();
    expect(timelineMatches(t, filters({ range: "all" }), NOW)).toBe(false);
    expect(timelineMatches(t, filters({ range: "all", statuses: ["idea"] }), NOW)).toBe(true);
  });
});

describe("filters", () => {
  const recent = buildTimeline(row("TCK-0010", [["todo", 5], ["done", 1]], { theme: "core", release: 2 }), NOW);
  const old = buildTimeline(row("TCK-0011", [["todo", 200], ["done", 150]]), NOW);
  const open = buildTimeline(row("TCK-0012", [["todo", 400], ["doing", 300]], { parent: "TCK-0010" }), NOW);

  it("active in range: anything drawn after the range start (open bars always reach now)", () => {
    const f = filters({ range: "30d" });
    expect(timelineMatches(recent, f, NOW)).toBe(true);
    expect(timelineMatches(old, f, NOW)).toBe(false);
    expect(timelineMatches(open, f, NOW)).toBe(true);
    expect(timelineMatches(old, filters({ range: "all" }), NOW)).toBe(true);
  });

  it("Ready keeps the rows the server calls ready (TCK-p3gf)", () => {
    const t = (ready?: boolean) => buildTimeline({ ...open.row, ready }, NOW);
    const f = filters({ range: "all", ready: true });
    expect([t(true), t(false), t()].map((each) => timelineMatches(each, f, NOW))).toEqual([true, false, false]);
    // The forecast's queue does not follow it.
    expect(rowInScope(t(false).row, f)).toBe(true);
  });

  it("closed in range: only closes inside it", () => {
    const f = filters({ range: "30d", mode: "closed" });
    expect(timelineMatches(recent, f, NOW)).toBe(true);
    expect(timelineMatches(open, f, NOW)).toBe(false);
    expect(timelineMatches(old, f, NOW)).toBe(false);
  });

  it("the status pick filters by CURRENT status (default: todo and later)", () => {
    const all = filters({ range: "all" });
    expect(defaultHistoryFilters().statuses).toEqual(["todo", "doing", "done", "canceled"]);
    expect(timelineMatches(open, { ...all, statuses: ["doing"] }, NOW)).toBe(true);
    expect(timelineMatches(recent, { ...all, statuses: ["doing"] }, NOW)).toBe(false);
    expect(timelineMatches(recent, { ...all, statuses: [] }, NOW)).toBe(false);
  });

  it("text, theme, release and parent narrow", () => {
    const all = filters({ range: "all" });
    expect(timelineMatches(recent, { ...all, q: "0010" }, NOW)).toBe(true);
    expect(timelineMatches(old, { ...all, q: "0010" }, NOW)).toBe(false);
    expect(timelineMatches(recent, { ...all, theme: "core" }, NOW)).toBe(true);
    expect(timelineMatches(old, { ...all, theme: "core" }, NOW)).toBe(false);
    expect(timelineMatches(recent, { ...all, release: 2 }, NOW)).toBe(true);
    expect(timelineMatches(open, { ...all, parent: "TCK-0010" }, NOW)).toBe(true);
    expect(timelineMatches(recent, { ...all, parent: "TCK-0010" }, NOW)).toBe(false);
  });

  it("round-trips through the URL, defaults omitted, bogus values ignored", () => {
    expect(historyFiltersSearch(defaultHistoryFilters())).toBe("");
    const custom = filters({ q: "x", theme: "core", release: 3, range: "all", mode: "closed", statuses: ["idea", "doing"], sort: "start", group: "theme", zoom: "hour", parent: "TCK-0001" });
    expect(parseHistoryFilters(`?${historyFiltersSearch(custom)}`)).toEqual(custom);
    // Sort defaults to most recent close; no status picked survives the trip.
    expect(defaultHistoryFilters().sort).toBe("closed");
    const none = filters({ statuses: [] });
    expect(historyFiltersSearch(none)).toBe("status=");
    expect(parseHistoryFilters(`?${historyFiltersSearch(none)}`).statuses).toEqual([]);
    expect(parseHistoryFilters("?range=forever&zoom=decade&release=R2")).toEqual(defaultHistoryFilters());
    // The forecast toggle rides the URL as a view option, ON by default.
    expect(defaultHistoryFilters().forecast).toBe(true);
    expect(historyFiltersSearch(filters({ forecast: false }))).toBe("forecast=0");
    expect(parseHistoryFilters("?forecast=0").forecast).toBe(false);
    expect(parseHistoryFilters("?forecast=yes").forecast).toBe(true);
  });

  it("counts and clears only the narrowing filters (view options survive)", () => {
    const f = filters({ q: "x", range: "all", zoom: "day", group: "theme", statuses: ["done"], forecast: false });
    expect(historyFilterCount(f)).toBe(3);
    const cleared = clearHistoryFilters(f);
    expect(historyFilterCount(cleared)).toBe(0);
    expect(cleared).toMatchObject({ zoom: "day", group: "theme", forecast: false, statuses: ["todo", "doing", "done", "canceled"] });
  });
});

describe("sort, group, summary", () => {
  const a = buildTimeline(row("TCK-0020", [["todo", 9], ["done", 1]], { theme: "ui" }), NOW);
  const b = buildTimeline(row("TCK-0021", [["todo", 12], ["done", 4]], { theme: "core" }), NOW);
  const c = buildTimeline(row("TCK-0022", [["todo", 3]]), NOW);

  it("sorts by start, by most recent close (open last), or by id", () => {
    expect(sortTimelines([a, b, c], "start").map((t) => t.row.id)).toEqual(["TCK-0021", "TCK-0020", "TCK-0022"]);
    expect(sortTimelines([c, b, a], "closed").map((t) => t.row.id)).toEqual(["TCK-0020", "TCK-0021", "TCK-0022"]);
    // "id" is creation order (TCK-0128: `created_at`, then id — hash ids
    // carry no sequence): TCK-0021 was created 12 days ago, TCK-0020 9.
    expect(sortTimelines([c, a, b], "id").map((t) => t.row.id)).toEqual(["TCK-0021", "TCK-0020", "TCK-0022"]);
  });

  it("groups by theme, the ungrouped bucket last", () => {
    expect(groupTimelines([a, b, c], "theme").map((g) => [g.label, g.timelines.length])).toEqual([
      ["core", 1],
      ["ui", 1],
      ["No theme", 1],
    ]);
    expect(groupTimelines([a, b], "none")).toHaveLength(1);
  });

  it("summarizes counts and the cycle-time median and p85", () => {
    expect(summarize([a, b, c])).toEqual({
      count: 3,
      closed: 2,
      medianCycleMs: 8 * DAY_MS,
      p85CycleMs: 8 * DAY_MS,
    });
    expect(summarize([c]).medianCycleMs).toBeNull();
  });
});

describe("formatting", () => {
  it("formats durations compactly", () => {
    expect(formatDuration(5 * 60_000)).toBe("5m");
    expect(formatDuration(5 * 3_600_000)).toBe("5h");
    expect(formatDuration(3 * DAY_MS + 4 * 3_600_000)).toBe("3d 4h");
    expect(formatDuration(2 * DAY_MS)).toBe("2d");
    expect(formatDuration(17 * DAY_MS)).toBe("2w 3d");
    expect(formatDuration(21 * DAY_MS)).toBe("3w");
  });

  it("ticks land on local day / Monday / month boundaries inside the domain", () => {
    const start = new Date(2026, 9, 1, 12).getTime(); // Thu 1 Oct (local)
    const end = new Date(2026, 11, 15).getTime();
    const months = axisTicks(start, end, "month");
    expect(months.map((t) => t.label)).toEqual(["Nov", "Dec"]);
    const weeks = axisTicks(start, end, "week");
    expect(weeks.every((t) => new Date(t.at).getDay() === 1)).toBe(true);
    expect(weeks[0]!.label).toBe("Oct 5");
    const days = axisTicks(start, start + 3 * DAY_MS, "day");
    expect(days.map((t) => t.label)).toEqual(["Oct 2", "Oct 3", "Oct 4"]);
    // Hours: every local hour; midnight is major and carries the date.
    const hours = axisTicks(new Date(2026, 9, 1, 22, 30).getTime(), new Date(2026, 9, 2, 2, 0).getTime(), "hour");
    expect(hours.map((t) => [t.label, t.major])).toEqual([
      ["23:00", false],
      ["Oct 2", true],
      ["01:00", false],
      ["02:00", false],
    ]);
  });
});

describe("forecastQueue (TCK-0120)", () => {
  const timelines = (rows: HistoryRow[]) => rows.map((r) => buildTimeline(r, NOW));
  const everything = () => true;
  /** `perDay` done closes on each of the last `days` days (mid-day). */
  const steady = (perDay: number, days: number, from = 100): HistoryRow[] =>
    Array.from({ length: perDay * days }, (_, i) =>
      row(`TCK-${String(from + i).padStart(4, "0")}`, [["todo", Math.floor(i / perDay) + 3], ["done", Math.floor(i / perDay) + 0.5]]),
    );
  const queue = (todo: number, doing = 0, from = 1): HistoryRow[] => [
    ...Array.from({ length: todo }, (_, i) => row(`TCK-${String(from + i).padStart(4, "0")}`, [["todo", 2]])),
    ...Array.from({ length: doing }, (_, i) =>
      row(`TCK-${String(from + todo + i).padStart(4, "0")}`, [["todo", 4], ["doing", 1]]),
    ),
  ];

  it("a steady pace clears the queue on a predictable day", () => {
    // 2/day every day of the window; 7 todo + 3 doing = 10 → exactly 5 days.
    const f = forecastQueue(timelines([...steady(2, 30), ...queue(7, 3)]), everything, NOW);
    expect(f).toMatchObject({ remaining: 10, todo: 7, doing: 3, completions: 60, activeDays: 30, spanDays: 30, perDay: 2 });
    expect(f.p50).toBe(NOW + 5 * DAY_MS);
    expect(f.p85).toBe(NOW + 5 * DAY_MS);
  });

  it("a bursty pace spreads p50..p85 out, and is stable for the same inputs", () => {
    // 10 done on ONE of 3 active days: 1/3 per day on average, much wider spread.
    const rows = [...Array.from({ length: 10 }, (_, i) => row(`TCK-${String(100 + i).padStart(4, "0")}`, [["todo", 9], ["done", 4.5]])), ...queue(5)];
    const f = forecastQueue(timelines(rows), everything, NOW);
    expect(f.completions).toBe(10);
    expect(f.p50).not.toBeNull();
    expect(f.p50!).toBeGreaterThan(NOW + DAY_MS);
    expect(f.p85!).toBeGreaterThan(f.p50!);
    expect(forecastQueue(timelines(rows), everything, NOW)).toEqual(f);
  });

  it("an empty queue is clear now; no completions in the window is 'not enough history'", () => {
    expect(forecastQueue(timelines(steady(1, 5)), everything, NOW)).toMatchObject({ remaining: 0, p50: NOW, p85: NOW });
    // Done 400 days ago: outside the one-year lookback.
    const stale = [row("TCK-0100", [["todo", 405], ["done", 400]]), ...queue(3)];
    expect(forecastQueue(timelines(stale), everything, NOW)).toMatchObject({ remaining: 3, completions: 0, p50: null, p85: null });
  });

  it("a pause doesn't slow the pace: idle days are skipped, reaching back past it", () => {
    // 1/day for 10 days, then a 60-day break, then 2 days back at it.
    const before = Array.from({ length: 10 }, (_, i) =>
      row(`TCK-${String(100 + i).padStart(4, "0")}`, [["todo", 70.5 + i], ["done", 70.5 + i]]),
    );
    const after = [row("TCK-0200", [["todo", 1.5], ["done", 1.5]]), row("TCK-0201", [["todo", 0.5], ["done", 0.5]])];
    // The queue was filed today, so it adds no extra active day.
    const todo = Array.from({ length: 4 }, (_, i) => row(`TCK-000${i + 1}`, [["todo", 0.5]]));
    const f = forecastQueue(timelines([...before, ...after, ...todo]), everything, NOW);
    expect(f).toMatchObject({ remaining: 4, completions: 12, activeDays: 12, spanDays: 80, perDay: 1 });
    expect(f.p50).toBe(NOW + 4 * DAY_MS);
    expect(f.p85).toBe(NOW + 4 * DAY_MS);
  });

  it("an active day with no close still counts as zero", () => {
    // Two active days: one with 2 done, one where tickets only moved.
    const rows = [
      row("TCK-0100", [["todo", 3.5], ["done", 1.5]]),
      row("TCK-0101", [["todo", 3.5], ["done", 1.5]]),
      row("TCK-0001", [["todo", 0.5]]),
    ];
    const f = forecastQueue(timelines(rows), everything, NOW);
    expect(f).toMatchObject({ completions: 2, activeDays: 3, spanDays: 4 });
    expect(f.perDay).toBeCloseTo(2 / 3);
  });

  it("cancels aren't throughput; parents with children count on neither side", () => {
    const rows = [
      row("TCK-0100", [["todo", 5], ["canceled", 1]]),
      row("TCK-0101", [["todo", 5], ["done", 1]]),
      // A done parent and its done child: only the child is throughput.
      row("TCK-0102", [["todo", 6], ["done", 2]]),
      row("TCK-0103", [["todo", 6], ["done", 2]], { parent: "TCK-0102" }),
      // A todo parent with a todo child: only the child is queue.
      row("TCK-0001", [["todo", 3]]),
      row("TCK-0002", [["todo", 3]], { parent: "TCK-0001" }),
    ];
    expect(forecastQueue(timelines(rows), everything, NOW)).toMatchObject({ completions: 2, remaining: 1 });
  });

  it("the queue follows the scope filters; throughput stays whole-project", () => {
    const rows = [...steady(1, 30), ...queue(4), row("TCK-0050", [["todo", 2]], { theme: "core" })];
    const scope = filters({ theme: "core", statuses: ["done"] });
    const f = forecastQueue(timelines(rows), (t) => rowInScope(t.row, scope), NOW);
    expect(f).toMatchObject({ remaining: 1, completions: 30, p50: NOW + DAY_MS });
  });

  it("formats a forecast day, with the year only when it differs", () => {
    const at = new Date(2026, 10, 15, 9).getTime();
    expect(formatDay(at, NOW)).toBe("Nov 15");
    expect(formatDay(new Date(2027, 0, 4).getTime(), NOW)).toBe("Jan 4 2027");
    expect(formatRate(2.34)).toBe("2.3/day");
    expect(formatRate(1 / 30)).toBe("0.2/wk");
  });
});
