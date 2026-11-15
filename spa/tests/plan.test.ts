// The Plan view (TCK-0138): the pure helpers and the read-only route —
// waves as columns of streams, cards in work order with the current one
// marked, closed/deleted styling, the unplanned side list, the empty state.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Plan from "../src/routes/Plan.svelte";
import { progressLabel, progressRatio, stateCounts, stateLabel, waveColumns } from "../src/lib/plan.ts";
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

describe("plan helpers", () => {
  it("groups streams by wave and words states and progress", () => {
    const waves = waveColumns(sample);
    expect(waves.map((wave) => wave.map((s) => s.name))).toEqual([["A"], ["B", "C"]]);
    expect(stateLabel(sample.streams[1]!)).toBe("Waiting on A");
    expect(stateLabel(sample.streams[0]!)).toBe("Active");
    expect(stateLabel(stream("X", { state: "done" }))).toBe("Done");
    expect(progressLabel(sample.streams[0]!)).toBe("1/3 done");
    expect(progressRatio(sample.streams[1]!)).toBe(0.5);
    expect(progressRatio(stream("E"))).toBe(1);
    expect(stateCounts(sample)).toEqual({ done: 0, active: 1, ready: 0, waiting: 2 });
    // A wave naming an unknown stream drops it (and an empty wave).
    expect(waveColumns({ ...sample, waves: [["A", "Q"], ["Q"]] }).map((w) => w.length)).toEqual([1]);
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

  it("renders waves of stream columns with state, progress, and ordered cards", async () => {
    const { target, destroy } = mountInto(Plan, { code: "PLN" });
    await settled(() => {
      expect(target.querySelectorAll('[data-testid="plan-stream"]').length).toBe(3);
    });
    const waves = target.querySelectorAll('[data-testid="plan-wave"]');
    expect(waves.length).toBe(2);
    expect(waves[1]!.querySelectorAll('[data-testid="plan-stream"]').length).toBe(2);
    const a = target.querySelector('[data-stream="A"]')!;
    expect(a.querySelector('[data-testid="plan-stream-state"]')?.textContent?.trim()).toBe("Active");
    expect(a.querySelector('[data-testid="plan-stream-progress"]')?.textContent).toBe("1/3 done");
    expect(a.querySelector('[data-testid="plan-stream-claim"]')?.textContent).toContain("agent-a");
    const cards = [...a.querySelectorAll('[data-testid="plan-card"]')];
    expect(cards.map((card) => card.getAttribute("data-id"))).toEqual(["PLN-a1a1", "PLN-b2b2", "PLN-c3c3"]);
    expect(cards[0]!.classList.contains("closed")).toBe(true);
    expect(cards[1]!.getAttribute("aria-current")).toBe("step");
    expect(cards[2]!.textContent).toContain("blocked by PLN-zzzz");
    expect(cards[1]!.getAttribute("href")).toBe("/PLN/t/PLN-b2b2");
    const b = target.querySelector('[data-stream="B"]')!;
    expect(b.querySelector('[data-testid="plan-stream-state"]')?.textContent?.trim()).toBe("Waiting on A");
    expect(b.querySelector('[data-testid="plan-card"]')!.classList.contains("deleted")).toBe(true);
    expect(target.querySelector('[data-testid="plan-summary"]')?.textContent).toContain("3 streams");
    const side = target.querySelector('[data-testid="plan-unplanned"]')!;
    expect(side.querySelectorAll('[data-testid="plan-unplanned-item"]').length).toBe(1);
    expect(side.textContent).toContain("Left out");
    // Read-only: no buttons, no forms.
    expect(target.querySelectorAll("button, form, input").length).toBe(0);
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
