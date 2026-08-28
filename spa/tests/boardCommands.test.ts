// The board command channel (TCK-0055) over jsdom: queue drain semantics
// (FIFO, emptied by the drain, empty drain writes nothing), and the
// Board-side consumption — each command applied through the SAME path as
// the pointer controls (setFilter / setSort / clearFilters /
// toggleClosed), so the URL, the selects, and localStorage move exactly
// as they do for a hand on the filter row. Includes the unmounted-issue
// case (the channel's reason to exist) and the selectedId mirror.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Board from "../src/routes/Board.svelte";
import { boardCommands, drainBoardCommands, requestBoardCommand } from "../src/lib/boardCommands.svelte.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import type { Ticket } from "../src/api/types.ts";
import { mountInto, navigate, ok } from "./helpers.ts";

// --- the mocked world ---------------------------------------------------------------

function row(id: string, status: string, title: string, theme: string | null, release: number | null): Ticket {
  return {
    id,
    num: Number(id.split("-")[1]),
    title,
    status,
    theme,
    release,
    priority: "none",
    created_at: "2026-08-24T18:00:00Z",
    modified_at: "2026-08-24T18:00:00Z",
    closed_at: status === "done" || status === "canceled" ? "2026-08-24T18:30:00Z" : null,
    desc_hash: "d",
    spec_hash: "s",
    revision: "r1",
    description: "",
    spec: "",
    deleted_at: null,
  };
}

const OPEN = [
  row("TCK-0001", "todo", "Foundation", null, 3),
  row("TCK-0002", "todo", "Smurf village", "web-ui", null),
  row("TCK-0003", "doing", "Serve loop", "web-ui", 3),
];
const CLOSED = [row("TCK-0004", "done", "Registry", null, null), row("TCK-0005", "canceled", "Skill docs", null, 2)];

const listCalls: string[] = [];

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = new URL(String(input), "http://spa.local");
  const path = url.pathname;
  if (path === "/api/events") {
    return Promise.resolve(new Response("", { status: 200, headers: { "content-type": "text/event-stream" } }));
  }
  if (path === "/api/themes") {
    return Promise.resolve(
      ok([
        { slug: "web-ui", name: "Web UI", description: null, color: "#0969da", tickets: 2 },
        { slug: "storage", name: "Storage", description: null, color: null, tickets: 1 },
      ]),
    );
  }
  if (path === "/api/tasks" && (init?.method ?? "GET") === "GET") {
    listCalls.push(url.search);
    const group = url.searchParams.getAll("status")[0];
    const rows = [...OPEN, ...CLOSED].filter(
      (ticket) => (group === "closed") === (ticket.status === "done" || ticket.status === "canceled"),
    );
    return Promise.resolve(ok({ rows, total: rows.length, shown: rows.length, truncated: false, limit: 50 }));
  }
  const showMatch = /^\/api\/tasks\/(TCK-\d+)$/.exec(path);
  if (showMatch) {
    const id = showMatch[1] as string;
    const ticket = [...OPEN, ...CLOSED].find((entry) => entry.id === id) ?? null;
    return Promise.resolve(
      ok({
        ticket,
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

function mountBoard(code = "TCK"): HTMLElement {
  const harness = mountInto(Board, { code });
  cleanup = harness.destroy;
  return harness.target;
}

async function until(predicate: () => void): Promise<void> {
  await vi.waitFor(
    () => {
      flushSync();
      predicate();
    },
    { timeout: 2000 },
  );
}

async function cardIn(target: HTMLElement, id: string): Promise<Element> {
  return vi.waitFor(
    () => {
      flushSync();
      const card = target.querySelector(`[data-testid="ticket-card"][data-id="${id}"]`);
      if (!card) throw new Error(`card ${id} not ready`);
      return card;
    },
    { timeout: 2000 },
  );
}

beforeEach(() => {
  listCalls.length = 0;
  boardCommands.pending = [];
  boardCommands.selectedId = null;
  localStorage.clear();
  history.replaceState(null, "", "/TCK");
  resetQueries();
  navigate("/TCK");
  vi.stubGlobal("fetch", vi.fn(apiFetch));
});

afterEach(() => {
  cleanup?.();
  cleanup = null;
  vi.unstubAllGlobals();
});

// --- the channel (pure) ----------------------------------------------------------------

describe("boardCommands channel (TCK-0055)", () => {
  it("drains queued commands in order and empties; an empty drain writes nothing", () => {
    expect(drainBoardCommands()).toEqual([]);
    requestBoardCommand({ kind: "toggle-closed" });
    requestBoardCommand({ kind: "set-sort", sort: "created" });
    requestBoardCommand({ kind: "set-filter", theme: "web-ui" });
    expect(drainBoardCommands()).toEqual([
      { kind: "toggle-closed" },
      { kind: "set-sort", sort: "created" },
      { kind: "set-filter", theme: "web-ui" },
    ]);
    expect(drainBoardCommands()).toEqual([]);
  });

  it("issued while unmounted, consumed exactly once on mount (toggle-closed)", async () => {
    requestBoardCommand({ kind: "toggle-closed" });
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    await until(() => {
      expect(target.querySelector('[data-status="done"]')).toBeTruthy(); // expanded once
    });
    // A second consumption would have re-collapsed the group.
    await until(() => {
      expect(
        (target.querySelector('[data-testid="closed-toggle"]') as HTMLElement).getAttribute(
          "aria-expanded",
        ),
      ).toBe("true");
      expect(drainBoardCommands()).toEqual([]);
    });
  });
});

// --- Board consumption -----------------------------------------------------------------

describe("Board drains palette commands (TCK-0055)", () => {
  it("set-filter updates the selects, the fetches, AND location.search", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");

    requestBoardCommand({ kind: "set-filter", theme: "web-ui" });
    await until(() => {
      expect((target.querySelector('[data-testid="filter-theme"]') as HTMLSelectElement).value).toBe("web-ui");
      expect(location.search).toBe("?theme=web-ui");
      expect(listCalls.some((search) => search.includes("theme=web-ui"))).toBe(true);
    });

    requestBoardCommand({ kind: "set-filter", release: 3 });
    await until(() => {
      expect(location.search).toBe("?theme=web-ui&release=3");
      expect((target.querySelector('[data-testid="filter-release"]') as HTMLSelectElement).value).toBe("3");
    });
  });

  it("set-sort rides the extracted setSort: select value, URL ?sort=created, localStorage — no refetch", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const fetches = listCalls.length; // sort is view-only: applying it must not refetch

    requestBoardCommand({ kind: "set-sort", sort: "created" });
    await until(() => {
      expect((target.querySelector('[data-testid="sort-select"]') as HTMLSelectElement).value).toBe("created");
      expect(location.search).toBe("?sort=created");
      expect(localStorage.getItem("ticket.spa.board.TCK.sort")).toBe("created");
    });
    expect(listCalls.length).toBe(fetches);

    requestBoardCommand({ kind: "set-sort", sort: "priority" });
    await until(() => {
      expect(location.search).toBe(""); // absence IS the default
      expect(localStorage.getItem("ticket.spa.board.TCK.sort")).toBe("priority");
    });
  });

  it("clear-filters strips theme/release/q from the URL but keeps a non-default sort", async () => {
    navigate("/TCK?theme=web-ui&release=3&q=smu&sort=created");
    const target = mountBoard();
    await cardIn(target, "TCK-0002"); // the only q=smu match

    requestBoardCommand({ kind: "clear-filters" });
    await until(() => {
      expect(location.search).toBe("?sort=created"); // sort is a view preference
      expect((target.querySelector('[data-testid="filter-theme"]') as HTMLSelectElement).value).toBe("");
      expect(target.querySelector('[data-testid="filter-clear"]')).toBeNull(); // nothing active
    });
  });

  it("the selection mirrors into boardCommands.selectedId and clears on unmount", async () => {
    const scrollIntoView = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = () => {};
    try {
      const target = mountBoard();
      await cardIn(target, "TCK-0001");
      expect(boardCommands.selectedId).toBeNull();
      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "j", bubbles: true }));
      flushSync();
      await until(() => {
        expect(boardCommands.selectedId).toBe("TCK-0001"); // the first visible card
      });

      cleanup?.();
      cleanup = null;
      await until(() => {
        expect(boardCommands.selectedId).toBeNull(); // a dead board leaves nothing behind
      });
    } finally {
      Element.prototype.scrollIntoView = scrollIntoView;
    }
  });
});
