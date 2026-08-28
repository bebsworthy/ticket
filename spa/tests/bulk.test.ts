// The bulk runner (TCK-0058) over jsdom: the bar's loops ride the same
// guarded PATCH path as single moves, so the mocked world here is the
// board.test.ts shape narrowed to what bulk needs — five todo cards, a
// recording PATCH endpoint (with per-id failure/conflict injection), and
// the keyboard sweep (j, then x…x) building the selection. Pins: strict
// PATCH order = selection/render order, stop on the first rejection with
// the tail KEPT selected, the batched Undo replaying captured from-values
// in order, the summary toast text, and 409s counting as updated without
// stopping the loop.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Board from "../src/routes/Board.svelte";
import { resetQueries } from "../src/state/queries.svelte.ts";
import type { Ticket } from "../src/api/types.ts";
import { envelopeError, jsonResponse, mountInto, navigate, ok } from "./helpers.ts";

// --- the mocked world ---------------------------------------------------------------

function row(id: string, status: string): Ticket {
  return {
    id,
    num: Number(id.split("-")[1]),
    title: `Card ${id.slice(-1)}`,
    status,
    theme: null,
    release: null,
    priority: "none",
    created_at: "2026-08-24T18:00:00Z",
    modified_at: "2026-08-24T18:00:00Z",
    closed_at: null,
    desc_hash: "d",
    spec_hash: "s",
    revision: "r1",
    description: "",
    spec: "",
    deleted_at: null,
  };
}

const IDS = ["TCK-0001", "TCK-0002", "TCK-0003", "TCK-0004", "TCK-0005"];

let statusById: Record<string, string> = {};
const patches: Array<{ id: string; body: string }> = [];
let failIds: Set<string> = new Set();
let conflictIds: Set<string> = new Set();

function ticketNow(id: string): Ticket {
  return { ...row(id, statusById[id] ?? "todo"), status: statusById[id] ?? "todo" };
}

const SEEDED_409 = {
  ok: true,
  data: {
    ticket: ticketNow("TCK-0001"),
    changed: { status: "todo -> doing" },
    conflicts: [
      {
        path: "/tmp/hermetic-x/docs/tasks/TCK-0001-x/spec.md",
        file_hash: "9b2f",
        db_rev: "5a1c",
        reason: "both sides changed since the last sync point",
        commands: {
          keep_file: "ticket sync --keep-file /tmp/hermetic-x/docs/tasks/TCK-0001-x/spec.md",
          keep_db: "ticket sync --keep-db  TCK-0001:spec.md", // two spaces — byte-pinned
        },
      },
    ],
    counts: { conflicts: 1, missing: 0, extra: 0, clean: 3 },
  },
};

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = new URL(String(input), "http://spa.local");
  const path = url.pathname;
  if (path === "/api/events") {
    return Promise.resolve(new Response("", { status: 200, headers: { "content-type": "text/event-stream" } }));
  }
  if (path === "/api/themes") {
    return Promise.resolve(
      ok([{ slug: "web-ui", name: "Web UI", description: null, color: "#0969da", tickets: 5 }]),
    );
  }
  if (path === "/api/tasks" && (init?.method ?? "GET") === "GET") {
    const group = url.searchParams.getAll("status")[0];
    const rows = IDS.map(ticketNow).filter(
      (ticket) => (group === "closed") === (ticket.status === "done" || ticket.status === "canceled"),
    );
    return Promise.resolve(ok({ rows, total: rows.length, shown: rows.length, truncated: false, limit: 50 }));
  }
  const patchMatch = /^\/api\/tasks\/(TCK-\d+)$/.exec(path);
  if (patchMatch && init?.method === "PATCH") {
    const id = patchMatch[1] as string;
    patches.push({ id, body: String(init.body) });
    if (failIds.has(id)) {
      return Promise.resolve(envelopeError(500, "internal", `boom ${id}`));
    }
    if (conflictIds.has(id)) {
      return Promise.resolve(jsonResponse(SEEDED_409, 409));
    }
    const body = JSON.parse(String(init.body)) as Record<string, unknown>;
    if (typeof body.status === "string") statusById[id] = body.status;
    return Promise.resolve(ok({ ticket: { ...ticketNow(id), ...body }, changed: body }));
  }
  const showMatch = /^\/api\/tasks\/(TCK-\d+)$/.exec(path);
  if (showMatch) {
    const id = showMatch[1] as string;
    return Promise.resolve(
      ok({
        ticket: ticketNow(id),
        links: { id, blocks: [], blocked_by: [], related: [] },
        open_comments: 0,
        open_questions: 0,
        open_question_ids: [],
        open_comment_ids: [],
        comments: [],
        deleted: false,
      }),
    );
  }
  return Promise.resolve(ok({ unexpected: path }));
}

// --- harness -------------------------------------------------------------------------

let cleanup: (() => void) | null = null;

function mountBoard(): HTMLElement {
  const harness = mountInto(Board, { code: "TCK" });
  cleanup = harness.destroy;
  return harness.target;
}

function key(target: HTMLElement, keyName: string, modifiers: { shift?: boolean } = {}): void {
  document.body.dispatchEvent(
    new KeyboardEvent("keydown", { key: keyName, shiftKey: modifiers.shift === true, bubbles: true }),
  );
  flushSync();
}

async function pickAllFive(target: HTMLElement): Promise<void> {
  await vi.waitFor(
    () => {
      flushSync();
      if (target.querySelectorAll('[data-testid="ticket-card"]').length < 5) throw new Error("cards");
    },
    { timeout: 2000 },
  );
  key(target, "j");
  for (let i = 0; i < 5; i += 1) key(target, "x"); // each add advances the cursor
  await vi.waitFor(
    () => {
      flushSync();
      if (target.querySelectorAll(".card.picked").length !== 5) throw new Error("picks");
    },
    { timeout: 2000 },
  );
}

beforeEach(() => {
  statusById = {};
  patches.length = 0;
  failIds = new Set();
  conflictIds = new Set();
  localStorage.clear();
  history.replaceState(null, "", "/TCK");
  resetQueries();
  navigate("/TCK");
  vi.stubGlobal("fetch", vi.fn(apiFetch));
  // jsdom has no scrollIntoView; the cursor's scroll effect fires per move.
  Element.prototype.scrollIntoView = () => {};
});

afterEach(() => {
  cleanup?.();
  cleanup = null;
  vi.unstubAllGlobals();
});

describe("bulk actions (TCK-0058)", () => {
  it("bulk status PATCHes every selected card, strictly in selection (render) order", async () => {
    const target = mountBoard();
    await pickAllFive(target);
    expect(target.querySelector('[data-testid="bulk-bar"]')).not.toBeNull();

    key(target, "4"); // doing
    await vi.waitFor(
      () => {
        flushSync();
        if (patches.length !== 5) throw new Error(`patches at ${patches.length}`);
      },
      { timeout: 2000 },
    );
    expect(patches.map((patch) => patch.id)).toEqual(IDS);
    for (const patch of patches) {
      expect(JSON.parse(patch.body)).toEqual({ status: "doing" });
    }
    // Success clears the selection (and the bar with it).
    await vi.waitFor(
      () => {
        flushSync();
        if (target.querySelector('[data-testid="bulk-bar"]') !== null) throw new Error("bar");
      },
      { timeout: 2000 },
    );
    // The summary toast names the move size and target.
    const toast = target.querySelector('[data-testid="board-toast"]');
    expect(toast?.textContent).toContain("moved 5 → doing");
  });

  it("the batched Undo replays the captured from-values, in order, silently", async () => {
    const target = mountBoard();
    await pickAllFive(target);
    key(target, "4");
    await vi.waitFor(() => {
      flushSync();
      if (patches.length !== 5) throw new Error("forward patches");
    });
    const before = patches.length;

    // The ONE undo action on the summary toast: counter-patches all five,
    // each back to its captured from-value, in capture order.
    const undo = [...target.querySelectorAll('[data-testid="board-toast"] button')].find(
      (button) => button.textContent === "Undo",
    ) as HTMLElement;
    undo.click();
    await vi.waitFor(() => {
      flushSync();
      if (patches.length !== before + 5) throw new Error("undo patches");
    });
    expect(patches.slice(before).map((patch) => patch.id)).toEqual(IDS);
    for (const patch of patches.slice(before)) {
      expect(JSON.parse(patch.body)).toEqual({ status: "todo" }); // the captured from
    }
    await vi.waitFor(() => {
      flushSync();
      const last = [...target.querySelectorAll('[data-testid="board-toast"]')].pop();
      if (!last?.textContent?.includes("reverted 5 tickets")) throw new Error("revert toast");
    });
  });

  it("stops at the first rejection: exactly the head PATCHes, the tail stays selected", async () => {
    failIds = new Set(["TCK-0003"]);
    const target = mountBoard();
    await pickAllFive(target);
    key(target, "4");
    await vi.waitFor(() => {
      flushSync();
      if (target.querySelector(".bulk-progress") !== null) throw new Error("still running");
    });
    // Card 3 failed: the loop stopped BEFORE card 4 — three attempts on
    // the wire, of which exactly 2 applied; cards 1-2 moved.
    expect(patches.map((patch) => patch.id)).toEqual(["TCK-0001", "TCK-0002", "TCK-0003"]);
    const applied = patches.filter((patch) => patch.id !== "TCK-0003");
    expect(applied.map((patch) => patch.id)).toEqual(["TCK-0001", "TCK-0002"]);
    // The kept selection: the two unprocessed cards AND the failed one.
    const columns = [...target.querySelectorAll(".card.picked")].map(
      (card) => card.getAttribute("data-id"),
    );
    expect(columns).toEqual(["TCK-0003", "TCK-0004", "TCK-0005"]);
    const toast = target.querySelector('[data-testid="board-toast"]');
    expect(toast?.textContent).toContain("moved 2 → doing");
    expect(toast?.textContent).toContain("stopped: boom TCK-0003");
    // The bar survives (3 > 1 still selected).
    expect(target.querySelector('[data-testid="bulk-bar"]')).not.toBeNull();
  });

  it("a 409 counts as updated and does NOT stop the loop; the panel surfaces", async () => {
    conflictIds = new Set(["TCK-0002"]);
    const target = mountBoard();
    await pickAllFive(target);
    key(target, "4");
    await vi.waitFor(() => {
      flushSync();
      if (target.querySelector('[data-testid="bulk-bar"]') !== null) throw new Error("bar");
    });
    expect(patches.map((patch) => patch.id)).toEqual(IDS); // no stop
    const toast = target.querySelector('[data-testid="board-toast"]');
    expect(toast?.textContent).toContain("moved 5 → doing");
    expect(target.querySelector('[data-testid="board-conflict"]')).not.toBeNull();
    expect(
      [...target.querySelectorAll('[data-testid="conflict-command"]')].map((el) => el.textContent),
    ).toEqual([
      "ticket sync --keep-file /tmp/hermetic-x/docs/tasks/TCK-0001-x/spec.md",
      "ticket sync --keep-db  TCK-0001:spec.md",
    ]);
  });

  it("the bar's priority select bulk-patches priority; bulk-clear empties the set", async () => {
    const target = mountBoard();
    await pickAllFive(target);

    // Trim to one fewer first: x on the resting cursor (TCK-0005) toggles it OFF…
    key(target, "x");
    expect(target.querySelectorAll(".card.picked")).toHaveLength(4);

    const clear = target.querySelector('[data-testid="bulk-clear"]') as HTMLElement;
    clear.click();
    await vi.waitFor(() => {
      flushSync();
      if (target.querySelectorAll(".card.picked").length !== 0) throw new Error("clear");
    });
    expect(target.querySelector('[data-testid="bulk-bar"]')).toBeNull();

    // Re-select two and drive the priority select. The cursor rested on
    // the walk's LAST card (TCK-0005, clamped), so k walks up to 0004 and
    // the x-advance re-clamps at 0005 after each add.
    key(target, "k");
    key(target, "x");
    key(target, "x");
    await vi.waitFor(() => {
      flushSync();
      if (target.querySelectorAll(".card.picked").length !== 2) throw new Error("picks");
    });
    const select = target.querySelector('[data-testid="bulk-priority"]') as HTMLSelectElement;
    select.value = "high";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    await vi.waitFor(() => {
      flushSync();
      if (patches.length !== 2) throw new Error(`patches at ${patches.length}`);
    });
    expect(patches.map((patch) => patch.id)).toEqual(["TCK-0004", "TCK-0005"]);
    for (const patch of patches) {
      expect(JSON.parse(patch.body)).toEqual({ priority: "high" });
    }
    await vi.waitFor(() => {
      flushSync();
      if (target.querySelector('[data-testid="bulk-bar"]') !== null) throw new Error("bar");
    });
  });
});
