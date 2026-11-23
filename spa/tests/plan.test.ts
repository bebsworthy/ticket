// The Plan view (TCK-0138; layout TCK-6bqf): the pure helpers and the
// read-only route — steps of unfinished work ("Ready now" first), full
// cards with "Next" only on startable streams, compact rows on waiting
// ones, done streams folded away, the unplanned side list, empty states.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Plan from "../src/routes/Plan.svelte";
import {
  afterDeps,
  planLayout,
  planOrder,
  progressLabel,
  progressRatio,
  shownBlockers,
  stateCounts,
  stateLabel,
  stateTitle,
  unblocks,
} from "../src/lib/plan.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import type { PlanData, PlanStream, PlanTicket } from "../src/api/types.ts";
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
    ...extra,
  };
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
  unplanned: [{ id: "PLN-f6f6", title: "Left out" }],
};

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
    vi.unstubAllGlobals();
  });

  it("renders steps of streams with state, progress, and ordered cards", async () => {
    const { target, destroy } = mountInto(Plan, { code: "PLN" });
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
    const cards = [...a.querySelectorAll('[data-testid="plan-card"]')];
    expect(cards.map((card) => card.getAttribute("data-id"))).toEqual(["PLN-a1a1", "PLN-b2b2", "PLN-c3c3"]);
    expect(cards[0]!.classList.contains("closed")).toBe(true);
    expect(cards[1]!.getAttribute("aria-current")).toBe("step");
    expect(cards[1]!.querySelector('[data-testid="plan-card-next"]')).not.toBeNull();
    expect(cards[1]!.querySelector('[data-testid="plan-card-assignee"]')?.textContent).toBe("assignee: agent-a");
    expect(cards[2]!.querySelector('[data-testid="plan-card-out-of-order"]')?.textContent?.trim()).toBe(
      "blocked by PLN-zzzz (no stream) · not in plan order",
    );
    expect(cards[1]!.getAttribute("href")).toBe("/PLN/t/PLN-b2b2");
    // A waiting stream: plain "Waiting" (the deps in its after list, the
    // transitive set in the tooltip), compact rows, no "Next".
    const b = target.querySelector('[data-stream="B"]')!;
    const state = b.querySelector('[data-testid="plan-stream-state"]')!;
    expect(state.textContent?.trim()).toBe("Waiting");
    expect(state.getAttribute("title")).toBe("Waiting on A");
    expect(b.querySelector('[data-testid="plan-stream-after"] [data-met="false"]')?.textContent).toBe("A");
    const rows = [...b.querySelectorAll('[data-testid="plan-card"]')];
    expect(rows.every((row) => row.classList.contains("compact"))).toBe(true);
    expect(rows[0]!.classList.contains("deleted")).toBe(true);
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
        stream("old", { state: "done", progress: { done: 2, total: 2 }, tickets: [ticket("PLN-o1o1", "done"), ticket("PLN-o2o2", "done")] }),
        stream("new", { after: ["old"], wave: 1, progress: { done: 0, total: 1 }, current: "PLN-n1n1", tickets: [ticket("PLN-n1n1", "todo")] }),
      ],
      waves: [["old"], ["new"]],
      unplanned: [],
    };
    const { target, destroy } = mountInto(Plan, { code: "PLN" });
    await settled(() => {
      expect(target.querySelector('[data-testid="plan-done"]')).not.toBeNull();
    });
    const done = target.querySelector<HTMLDetailsElement>('[data-testid="plan-done"]')!;
    expect(done.open).toBe(false);
    expect(done.querySelector("summary")?.textContent).toMatch(/Done\s*1 stream · 2 tickets/);
    expect(done.querySelector('[data-stream="old"]')).not.toBeNull();
    const steps = target.querySelectorAll('[data-testid="plan-step"]');
    expect(steps.length).toBe(1);
    const fresh = steps[0]!.querySelector('[data-stream="new"]')!;
    expect(fresh.querySelector('[data-testid="plan-stream-after"] [data-met="true"]')?.textContent).toContain("old");
    expect(fresh.querySelector('[aria-current="step"]')?.getAttribute("data-id")).toBe("PLN-n1n1");
    destroy();
  });

  it("says so when every stream is done", async () => {
    data = { streams: [stream("old", { state: "done" })], waves: [["old"]], unplanned: [] };
    const { target, destroy } = mountInto(Plan, { code: "PLN" });
    await settled(() => {
      expect(target.querySelector('[data-testid="plan-all-done"]')).not.toBeNull();
    });
    expect(target.querySelector('[data-testid="plan-empty"]')).toBeNull();
    destroy();
  });

  it("shows the empty state when there is no plan", async () => {
    data = { streams: [], waves: [], unplanned: [] };
    const { target, destroy } = mountInto(Plan, { code: "PLN" });
    await settled(() => {
      expect(target.querySelector('[data-testid="plan-empty"]')).not.toBeNull();
    });
    expect(target.querySelector('[data-testid="plan-unplanned"]')?.textContent).toContain(
      "Every todo ticket is in a stream.",
    );
    destroy();
  });
});
