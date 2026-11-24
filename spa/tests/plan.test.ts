// The Plan view (TCK-0138; layout TCK-6bqf): the pure helpers and the
// read-only route — steps of unfinished work ("Ready now" first), full
// cards with "Next" only on startable streams, compact rows on waiting
// ones, finished tickets and done streams folded away (TCK-svpd), the unplanned side list, empty states.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Plan from "../src/routes/Plan.svelte";
import {
  afterDeps,
  filterPlan,
  finishedLabel,
  foldTickets,
  hiddenLabel,
  ownerLabel,
  planLayout,
  planOrder,
  planReleases,
  planTitle,
  progressLabel,
  progressRatio,
  shownAssignee,
  shownBlockers,
  stateCounts,
  stateLabel,
  stateTitle,
  unblocks,
} from "../src/lib/plan.ts";
import { ProjectFeed } from "../src/events/feed.svelte.ts";
import { noSharedFilters, type SharedFilters } from "../src/lib/sharedFilters.ts";
import { views } from "../src/lib/ticketViews.svelte.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import type { PlanData, PlanFacets, PlanStream, PlanTicket } from "../src/api/types.ts";
import { mountInto, navigate, ok, settled } from "./helpers.ts";

function ticket(id: string, status: string, extra: Partial<PlanTicket> = {}): PlanTicket {
  return {
    id,
    title: `Title ${id}`,
    status,
    closed: status === "done" || status === "canceled",
    deleted: false,
    assignee: null,
    blocked_by: [],
    theme: null,
    release: null,
    parent: null,
    was: null,
    ...extra,
  };
}

function left(id: string, title: string, extra: Partial<PlanFacets> = {}): PlanFacets {
  return { id, title, theme: null, release: null, parent: null, was: null, ...extra };
}

function stream(name: string, extra: Partial<PlanStream> = {}): PlanStream {
  return {
    name,
    after: [],
    state: "ready",
    waiting_on: [],
    wave: 0,
    progress: { done: 0, total: 0 },
    current: null,
    claimed_by: null,
    claimed_at: null,
    tickets: [],
    ...extra,
  };
}

const sample: PlanData = {
  streams: [
    stream("A", {
      state: "active",
      progress: { done: 1, total: 3 },
      current: "PLN-b2b2",
      claimed_by: "agent-a",
      tickets: [
        ticket("PLN-a1a1", "done"),
        ticket("PLN-b2b2", "doing", { assignee: "agent-a" }),
        ticket("PLN-c3c3", "todo", { blocked_by: ["PLN-zzzz"] }),
      ],
    }),
    stream("B", {
      after: ["A"],
      state: "waiting",
      waiting_on: ["A"],
      wave: 1,
      progress: { done: 1, total: 2 },
      current: "PLN-e5e5",
      tickets: [ticket("PLN-d4d4", "todo", { deleted: true, closed: true }), ticket("PLN-e5e5", "todo")],
    }),
    stream("C", { after: ["A"], state: "waiting", waiting_on: ["A"], wave: 1 }),
  ],
  waves: [["A"], ["B", "C"]],
  unplanned: [left("PLN-f6f6", "Left out")],
};

const filtered = (over: Partial<SharedFilters>): SharedFilters => ({ ...noSharedFilters(), ...over });
const apply = (data: PlanData, over: Partial<SharedFilters>) => filterPlan(data, planLayout(data), filtered(over));
const shownIds = (streams: { tickets: PlanTicket[] }[]) => streams.map((s) => s.tickets.map((t) => t.id));

describe("plan filters (TCK-rxzg)", () => {
  // Up is ready; Low and Other wait on it; Old is done.
  const data: PlanData = {
    streams: [
      stream("Old", { state: "done", progress: { done: 2, total: 2 }, tickets: [ticket("PLN-o1", "done", { theme: "ui" }), ticket("PLN-o2", "done")] }),
      stream("Up", {
        current: "PLN-u1",
        progress: { done: 0, total: 3 },
        tickets: [
          ticket("PLN-u1", "todo", { release: 1 }),
          ticket("PLN-u2", "todo", { release: 2, parent: "PLN-l1" }),
          ticket("PLN-u3", "todo", { theme: "ui", deleted: true, closed: true }),
        ],
      }),
      stream("Low", { after: ["Up"], state: "waiting", waiting_on: ["Up"], current: "PLN-l1", tickets: [ticket("PLN-l1", "todo", { was: "PLN-0091" })] }),
      stream("Other", { after: ["Up"], state: "waiting", waiting_on: ["Up"], current: "PLN-x1", tickets: [ticket("PLN-x1", "todo", { theme: "cli" }), ticket("PLN-x2", "todo", { release: 2 })] }),
    ],
    waves: [],
    unplanned: [left("PLN-f1", "Left out", { theme: "ui", release: 4 }), left("PLN-f2", "Other")],
  };

  it("shows everything without filters, empty streams included", () => {
    const shown = filterPlan(sample, planLayout(sample), noSharedFilters());
    expect(shown.steps.map((s) => s.streams.map((x) => x.stream.name))).toEqual([["A"], ["B", "C"]]);
    expect(shown.steps[0]!.streams.map(hiddenLabel)).toEqual([null]);
    expect(shown.nothing).toBe(false);
    // Blank text is no filter.
    expect(apply(sample, { q: "  " }).steps).toHaveLength(2);
  });

  it("hides tickets, and says so (Next included); deleted ones match like others", () => {
    const shown = apply(data, { theme: "ui" });
    expect(shown.steps.map((s) => s.index)).toEqual([0]);
    const up = shown.steps[0]!.streams[0]!;
    expect(up.tickets.map((t) => t.id)).toEqual(["PLN-u3"]);
    expect(hiddenLabel(up)).toBe("2 hidden by filters, including Next");
    expect(up.stream.progress).toEqual({ done: 0, total: 3 });
    expect(shownIds(shown.done)).toEqual([["PLN-o1"]]);
    expect(hiddenLabel(shown.done[0]!)).toBe("1 hidden by filters");
    expect(shown.unplanned.map((t) => t.id)).toEqual(["PLN-f1"]);
    expect(hiddenLabel(apply(data, { release: 1 }).steps[0]!.streams[0]!)).toBe("2 hidden by filters");
  });

  it("drops streams and steps with nothing left; a Then step never becomes Ready now", () => {
    const shown = apply(data, { theme: "cli" });
    expect(shown.steps.map((s) => [s.index, s.streams.map((x) => x.stream.name)])).toEqual([[1, ["Other"]]]);
    // A waiting stream marks no Next: its hidden current is not named.
    expect(hiddenLabel(shown.steps[0]!.streams[0]!)).toBe("1 hidden by filters");
    expect(hiddenLabel(apply(data, { release: 2 }).steps[1]!.streams[0]!)).toBe("1 hidden by filters");
    expect(shown.done).toEqual([]);
  });

  it("Ready keeps the rows the server calls ready (TCK-p3gf)", () => {
    const some: PlanData = {
      streams: [
        stream("Up", {
          current: "PLN-u1",
          tickets: [ticket("PLN-u1", "todo", { ready: false }), ticket("PLN-u2", "todo", { ready: true })],
        }),
      ],
      waves: [],
      unplanned: [left("PLN-f1", "One", { ready: true }), left("PLN-f2", "Two", { ready: false })],
    };
    const shown = apply(some, { ready: true });
    expect(shown.steps.flatMap((s) => shownIds(s.streams))).toEqual([["PLN-u2"]]);
    expect(hiddenLabel(shown.steps[0]!.streams[0]!)).toBe("1 hidden by filters, including Next");
    expect(shown.unplanned.map((t) => t.id)).toEqual(["PLN-f1"]);
  });

  it("matches the parent, an id fragment, and the old id at any length", () => {
    expect(apply(data, { parent: "PLN-l1" }).steps.flatMap((s) => shownIds(s.streams))).toEqual([["PLN-u2"]]);
    expect(apply(data, { q: "x2" }).steps.flatMap((s) => shownIds(s.streams))).toEqual([["PLN-x2"]]);
    expect(apply(data, { q: "91" }).steps.flatMap((s) => shownIds(s.streams))).toEqual([["PLN-l1"]]);
    expect(apply(data, { q: "PLN-0091" }).steps.flatMap((s) => shownIds(s.streams))).toEqual([["PLN-l1"]]);
  });

  it("knows when nothing is left anywhere", () => {
    expect(apply(data, { theme: "none" }).nothing).toBe(true);
    expect(apply(data, { release: 4 })).toMatchObject({ steps: [], done: [], nothing: false });
  });

  it("offers the whole plan's releases and titles", () => {
    expect(planReleases(data)).toEqual([1, 2, 4]);
    expect(planTitle(data, "PLN-l1")).toBe("Title PLN-l1");
    expect(planTitle(data, "PLN-f1")).toBe("Left out");
    expect(planTitle(data, "PLN-none")).toBeNull();
  });
});

const names = (streams: PlanStream[]) => streams.map((s) => s.name);

describe("plan helpers", () => {
  it("words states and progress", () => {
    expect(stateLabel(sample.streams[1]!)).toBe("Waiting");
    expect(stateTitle(sample.streams[1]!)).toBe("Waiting on A");
    expect(stateTitle(sample.streams[0]!)).toBeUndefined();
    expect(stateLabel(sample.streams[0]!)).toBe("Active");
    expect(stateLabel(stream("X", { state: "done" }))).toBe("Done");
    expect(progressLabel(sample.streams[0]!)).toBe("1/3 done");
    expect(progressRatio(sample.streams[1]!)).toBe(0.5);
    expect(progressRatio(stream("E"))).toBe(1);
    expect(stateCounts(sample)).toEqual({ done: 0, active: 1, ready: 0, waiting: 2 });
  });

  it("lays steps out over unfinished work, ready now first, done apart", () => {
    // Old done chain D1 → D2 (waves 0, 1); R1 ready after D2 (wave 2) sits
    // in "Ready now" beside R0 (wave 0); W waits on R1, X on W and R0.
    const data: PlanData = {
      streams: [
        stream("D1", { state: "done", progress: { done: 1, total: 1 } }),
        stream("D2", { after: ["D1"], state: "done", wave: 1, progress: { done: 2, total: 2 } }),
        stream("R0", { progress: { done: 0, total: 1 } }),
        stream("R1", { after: ["D2"], wave: 2, progress: { done: 0, total: 3 } }),
        stream("W", { after: ["R1"], state: "waiting", waiting_on: ["R1"], wave: 3 }),
        stream("X", { after: ["W", "R0"], state: "waiting", waiting_on: ["R1", "W", "R0"], wave: 4 }),
        stream("Act", { state: "active", progress: { done: 0, total: 1 } }),
      ],
      waves: [],
      unplanned: [],
    };
    const layout = planLayout(data);
    // Active first, then ready by open tickets (R1: 3, R0: 1).
    expect(layout.steps.map(names)).toEqual([["Act", "R1", "R0"], ["W"], ["X"]]);
    expect(names(layout.done)).toEqual(["D1", "D2"]);
    expect(afterDeps(data, data.streams[3]!)).toEqual([{ name: "D2", met: true }]);
    expect(afterDeps(data, data.streams[5]!)).toEqual([
      { name: "W", met: false },
      { name: "R0", met: false },
    ]);
    expect(unblocks(data, data.streams[3]!)).toEqual(["W"]);
    expect(unblocks(data, data.streams[0]!)).toEqual([]); // D2 is done
    // An all-done plan has no steps.
    expect(planLayout({ ...data, streams: data.streams.slice(0, 2) }).steps).toEqual([]);
  });

  it("shows a blocker only when the plan order does not imply it, or it matters now (TCK-ecm6)", () => {
    const data: PlanData = {
      streams: [
        stream("Up", { state: "active", current: "PLN-u1", tickets: [ticket("PLN-u1", "doing")] }),
        stream("Mid", { after: ["Up"], state: "waiting", waiting_on: ["Up"], tickets: [ticket("PLN-m1", "todo")] }),
        stream("Par", { state: "ready", current: "PLN-p1", tickets: [ticket("PLN-p1", "todo", { blocked_by: ["PLN-p2"] }), ticket("PLN-p2", "todo")] }),
        stream("Low", {
          after: ["Mid"],
          state: "waiting",
          waiting_on: ["Up", "Mid"],
          current: "PLN-l1",
          tickets: [
            // Upstream, directly and transitively: implied.
            ticket("PLN-l1", "todo", { blocked_by: ["PLN-m1", "PLN-u1"] }),
            // Earlier in the stream: implied. Parallel stream, none: gaps.
            ticket("PLN-l2", "todo", { blocked_by: ["PLN-l1", "PLN-p1", "PLN-zzzz", "PLN-l3", "PLN-p2"] }),
            ticket("PLN-l3", "todo"),
            ticket("PLN-l4", "doing", { blocked_by: ["PLN-l3", "PLN-u1"] }),
            ticket("PLN-l5", "done", { blocked_by: ["PLN-p1"] }),
          ],
        }),
        stream("Act", {
          after: ["Up"],
          state: "active",
          current: "PLN-c1",
          tickets: [
            ticket("PLN-c1", "todo", { blocked_by: ["PLN-u1"] }),
            ticket("PLN-c2", "todo", { blocked_by: ["PLN-c1"] }),
          ],
        }),
      ],
      waves: [],
      unplanned: [],
    };
    const order = planOrder(data);
    const shown = (name: string, index: number) => {
      const of = data.streams.find((s) => s.name === name)!;
      return shownBlockers(order, of, of.tickets[index]!);
    };
    expect(shown("Low", 0)).toEqual({ outOfOrder: [], inOrder: [] });
    expect(shown("Low", 1)).toEqual({
      outOfOrder: [
        { where: "Par", ids: ["PLN-p1", "PLN-p2"] },
        { where: "no stream", ids: ["PLN-zzzz"] },
        { where: "later in this stream", ids: ["PLN-l3"] },
      ],
      inOrder: [],
    });
    // A doing ticket keeps its implied blockers; a closed one shows none.
    expect(shown("Low", 3)).toEqual({ outOfOrder: [], inOrder: ["PLN-l3", "PLN-u1"] });
    expect(shown("Low", 4)).toEqual({ outOfOrder: [], inOrder: [] });
    // The current ticket of a ready/active stream keeps them; the next does not.
    expect(shown("Act", 0)).toEqual({ outOfOrder: [], inOrder: ["PLN-u1"] });
    expect(shown("Act", 1)).toEqual({ outOfOrder: [], inOrder: [] });
    expect(shown("Par", 0).outOfOrder).toEqual([{ where: "later in this stream", ids: ["PLN-p2"] }]);
  });

  it("splits off the finished tickets and counts them by outcome (TCK-svpd)", () => {
    const { open, finished } = foldTickets([
      ticket("PLN-1", "done"),
      ticket("PLN-2", "todo"),
      ticket("PLN-3", "canceled"),
      ticket("PLN-4", "todo", { deleted: true, closed: true }),
      ticket("PLN-5", "doing"),
      ticket("PLN-6", "done"),
      ticket("PLN-7", "done", { deleted: true }),
    ]);
    expect(open.map((t) => t.id)).toEqual(["PLN-2", "PLN-5"]);
    expect(finished.map((t) => t.id)).toEqual(["PLN-1", "PLN-3", "PLN-4", "PLN-6", "PLN-7"]);
    expect(finishedLabel(finished)).toBe("2 done · 1 canceled · 2 deleted");
    expect(finishedLabel(finished.slice(0, 1))).toBe("1 done");
  });

  it("says a stream's owner once, and a ticket's assignee only when it differs (TCK-svpd)", () => {
    const mine = ticket("PLN-1", "todo", { assignee: "agent:ada for Bo" });
    const other = ticket("PLN-2", "todo", { assignee: "cy" });
    const free = ticket("PLN-3", "todo");
    const freeDone = ticket("PLN-4", "done");
    const claimed = stream("S", { claimed_by: "agent:ada for Bo", tickets: [mine, other, free] });
    expect(ownerLabel(claimed)).toBe("claimed by agent · ada, on behalf of Bo");
    expect([mine, other, free].map((t) => shownAssignee(claimed, t))).toEqual([null, "cy", null]);
    // Unclaimed: the one assignee, finished unassigned tickets aside.
    const shared = stream("S", { tickets: [mine, freeDone] });
    expect(ownerLabel(shared)).toBe("assignee: agent · ada, on behalf of Bo");
    expect(shownAssignee(shared, mine)).toBeNull();
    // An unassigned open ticket, or two assignees: nothing to say once.
    for (const tickets of [[mine, free], [mine, other], [freeDone], []]) {
      expect(ownerLabel(stream("S", { tickets }))).toBeNull();
    }
    expect(shownAssignee(stream("S", { tickets: [mine, free] }), mine)).toBe("agent · ada, on behalf of Bo");
  });
});

describe("the Plan route", () => {
  let data: PlanData = sample;

  beforeEach(() => {
    resetQueries();
    navigate("/PLN/plan");
    data = sample;
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL) => {
        const url = typeof input === "string" ? input : input.toString();
        if (url.startsWith("/api/projects/PLN/plan")) return ok(data);
        throw new Error(`unexpected fetch ${url}`);
      }),
    );
  });

  afterEach(() => {
    views.reset(null);
    vi.unstubAllGlobals();
  });

  it("renders steps of streams with state, progress, and ordered cards", async () => {
    const { target, destroy } = mountInto(Plan, { code: "PLN", feed: new ProjectFeed() });
    await settled(() => {
      expect(target.querySelectorAll('[data-testid="plan-stream"]').length).toBe(3);
    });
    const steps = target.querySelectorAll('[data-testid="plan-step"]');
    expect(steps.length).toBe(2);
    expect(steps[0]!.textContent).toContain("Ready now");
    expect(steps[1]!.textContent).toContain("Then");
    expect(steps[1]!.querySelectorAll('[data-testid="plan-stream"]').length).toBe(2);
    const a = target.querySelector('[data-stream="A"]')!;
    expect(a.querySelector('[data-testid="plan-stream-state"]')?.textContent?.trim()).toBe("Active");
    expect(a.querySelector('[data-testid="plan-stream-progress"]')?.textContent).toBe("1/3 done");
    expect(a.querySelector('[data-testid="plan-stream-claim"]')?.textContent).toContain("agent-a");
    expect(a.querySelector('[data-testid="plan-stream-unblocks"]')?.textContent).toMatch(/unblocks\s*B\s*C/);
    // Open tickets first, as full cards; the finished one folds to a row.
    const cards = [...a.querySelectorAll('[data-testid="plan-card"]')];
    expect(cards.map((card) => card.getAttribute("data-id"))).toEqual(["PLN-b2b2", "PLN-c3c3", "PLN-a1a1"]);
    const fold = a.querySelector<HTMLDetailsElement>('[data-testid="plan-finished"]')!;
    expect(fold.open).toBe(false);
    expect(fold.querySelector("summary")?.textContent).toBe("1 done");
    expect(fold.contains(cards[2]!)).toBe(true);
    expect(cards[2]!.classList.contains("compact")).toBe(true);
    expect(cards[2]!.classList.contains("closed")).toBe(true);
    expect(cards[0]!.getAttribute("aria-current")).toBe("step");
    expect(cards[0]!.querySelector('[data-testid="plan-card-next"]')).not.toBeNull();
    // The claim already says who.
    expect(cards[0]!.querySelector('[data-testid="plan-card-assignee"]')).toBeNull();
    expect(cards[1]!.querySelector('[data-testid="plan-card-out-of-order"]')?.textContent?.trim()).toBe(
      "blocked by PLN-zzzz (no stream) · not in plan order",
    );
    expect(cards[0]!.getAttribute("href")).toBe("/PLN/t/PLN-b2b2");
    // A waiting stream: plain "Waiting" (the deps in its after list, the
    // transitive set in the tooltip), compact rows, no "Next".
    const b = target.querySelector('[data-stream="B"]')!;
    const state = b.querySelector('[data-testid="plan-stream-state"]')!;
    expect(state.textContent?.trim()).toBe("Waiting");
    expect(state.getAttribute("title")).toBe("Waiting on A");
    expect(b.querySelector('[data-testid="plan-stream-after"] [data-met="false"]')?.textContent).toBe("A");
    const rows = [...b.querySelectorAll('[data-testid="plan-card"]')];
    expect(rows.every((row) => row.classList.contains("compact"))).toBe(true);
    expect(rows.map((row) => row.getAttribute("data-id"))).toEqual(["PLN-e5e5", "PLN-d4d4"]);
    expect(rows[1]!.classList.contains("deleted")).toBe(true);
    expect(b.querySelector('[data-testid="plan-finished"] summary')?.textContent).toBe("1 deleted");
    expect(b.querySelector('[aria-current="step"]')).toBeNull();
    expect(b.querySelector('[data-testid="plan-card-next"]')).toBeNull();
    expect(target.querySelector('[data-testid="plan-done"]')).toBeNull();
    expect(target.querySelector('[data-testid="plan-summary"]')?.textContent).toContain("3 streams");
    const side = target.querySelector('[data-testid="plan-unplanned"]')!;
    expect(side.querySelectorAll('[data-testid="plan-unplanned-item"]').length).toBe(1);
    expect(side.textContent).toContain("Left out");
    // Read-only: no buttons, no forms.
    expect(target.querySelectorAll("button, form, input").length).toBe(0);
    destroy();
  });

  it("folds done streams into a closed block and marks met deps", async () => {
    data = {
      streams: [
        stream("old", {
          state: "done",
          progress: { done: 2, total: 2 },
          tickets: [ticket("PLN-o1o1", "done", { assignee: "old" }), ticket("PLN-o2o2", "canceled")],
        }),
        stream("other", {
          after: ["old"],
          state: "done",
          progress: { done: 1, total: 1 },
          tickets: [ticket("PLN-p1p1", "done", { assignee: "cy" })],
        }),
        stream("new", { after: ["old"], wave: 1, progress: { done: 0, total: 1 }, current: "PLN-n1n1", tickets: [ticket("PLN-n1n1", "todo")] }),
      ],
      waves: [["old"], ["new"]],
      unplanned: [],
    };
    const { target, destroy } = mountInto(Plan, { code: "PLN", feed: new ProjectFeed() });
    await settled(() => {
      expect(target.querySelector('[data-testid="plan-done"]')).not.toBeNull();
    });
    const done = target.querySelector<HTMLDetailsElement>('[data-testid="plan-done"]')!;
    expect(done.open).toBe(false);
    expect(done.querySelector("summary")?.textContent).toMatch(/Done\s*2 streams · 3 tickets/);
    // One closed line per stream; an assignee named like it goes unsaid.
    const old = done.querySelector<HTMLDetailsElement>('[data-stream="old"]')!;
    expect(old.open).toBe(false);
    expect(old.querySelector("summary")?.textContent?.replace(/\s+/g, " ").trim()).toBe("old 2/2");
    expect(old.querySelectorAll('[data-testid="plan-card"]').length).toBe(2);
    expect(old.querySelector('[data-id="PLN-o2o2"] [data-testid="plan-card-closed"]')?.textContent).toBe("canceled");
    expect(old.querySelector('[data-testid="plan-card-assignee"]')).toBeNull();
    const other = done.querySelector('[data-stream="other"] summary')!;
    expect(other.querySelector('[data-testid="plan-stream-owner"]')?.textContent).toBe("assignee: cy");
    expect(other.querySelector('[data-met="true"]')?.textContent).toContain("old");
    const steps = target.querySelectorAll('[data-testid="plan-step"]');
    expect(steps.length).toBe(1);
    const fresh = steps[0]!.querySelector('[data-stream="new"]')!;
    expect(fresh.querySelector('[data-testid="plan-stream-after"] [data-met="true"]')?.textContent).toContain("old");
    expect(fresh.querySelector('[aria-current="step"]')?.getAttribute("data-id")).toBe("PLN-n1n1");
    destroy();
  });

  it("hides what the shared filters do not match (TCK-rxzg)", async () => {
    views.enter("PLN", "plan");
    views.setShared("q", "c3c3");
    const { target, destroy } = mountInto(Plan, { code: "PLN", feed: new ProjectFeed() });
    await settled(() => {
      expect(target.querySelectorAll('[data-testid="plan-stream"]').length).toBe(1);
    });
    const a = target.querySelector('[data-stream="A"]')!;
    expect(a.querySelectorAll('[data-testid="plan-card"]').length).toBe(1);
    // The whole plan still speaks: progress, state, chips.
    expect(a.querySelector('[data-testid="plan-stream-progress"]')?.textContent).toBe("1/3 done");
    expect(a.querySelector('[data-testid="plan-stream-hidden"]')?.textContent).toBe("2 hidden by filters, including Next");
    expect(target.querySelector('[data-testid="plan-summary"]')?.textContent).toContain("3 streams");
    expect(target.querySelector('[data-testid="plan-unplanned"]')?.textContent).toContain("1 hidden by filters");

    // Typed text opens the folds that hold what it found, and only then.
    views.setShared("q", "a1a1");
    await settled(() => {
      expect(target.querySelector<HTMLDetailsElement>('[data-stream="A"] [data-testid="plan-finished"]')?.open).toBe(true);
    });
    views.setShared("q", "");
    await settled(() => {
      expect(target.querySelector<HTMLDetailsElement>('[data-stream="A"] [data-testid="plan-finished"]')?.open).toBe(false);
    });

    // The first step drops: the second keeps its heading.
    views.setShared("q", "e5e5");
    await settled(() => {
      expect(target.querySelector('[data-testid="plan-step"]')?.textContent).toContain("Then");
    });
    expect(target.querySelector('[data-testid="plan-steps"]')?.textContent).not.toContain("Ready now");

    views.setShared("q", "f6f6");
    await settled(() => {
      expect(target.querySelector('[data-testid="plan-steps-hidden"]')).not.toBeNull();
    });
    expect(target.querySelectorAll('[data-testid="plan-unplanned-item"]').length).toBe(1);

    views.setShared("q", "nothing like it");
    await settled(() => {
      expect(target.querySelector('[data-testid="plan-nothing"]')).not.toBeNull();
    });
    target.querySelector<HTMLButtonElement>('[data-testid="plan-clear"]')!.click();
    await settled(() => {
      expect(target.querySelectorAll('[data-testid="plan-stream"]').length).toBe(3);
    });
    destroy();
  });

  it("the empty state wins over filters that match nothing", async () => {
    data = { streams: [], waves: [], unplanned: [left("PLN-f6f6", "Left out")] };
    views.enter("PLN", "plan");
    views.setShared("theme", "none");
    const { target, destroy } = mountInto(Plan, { code: "PLN", feed: new ProjectFeed() });
    await settled(() => {
      expect(target.querySelector('[data-testid="plan-empty"]')).not.toBeNull();
    });
    expect(target.querySelector('[data-testid="plan-nothing"]')).toBeNull();
    destroy();
  });

  it("says so when every stream is done", async () => {
    data = { streams: [stream("old", { state: "done" })], waves: [["old"]], unplanned: [] };
    const { target, destroy } = mountInto(Plan, { code: "PLN", feed: new ProjectFeed() });
    await settled(() => {
      expect(target.querySelector('[data-testid="plan-all-done"]')).not.toBeNull();
    });
    expect(target.querySelector('[data-testid="plan-empty"]')).toBeNull();
    destroy();
  });

  it("shows the empty state when there is no plan", async () => {
    data = { streams: [], waves: [], unplanned: [] };
    const { target, destroy } = mountInto(Plan, { code: "PLN", feed: new ProjectFeed() });
    await settled(() => {
      expect(target.querySelector('[data-testid="plan-empty"]')).not.toBeNull();
    });
    expect(target.querySelector('[data-testid="plan-unplanned"]')?.textContent).toContain(
      "Every todo ticket is in a stream.",
    );
    destroy();
  });
});
