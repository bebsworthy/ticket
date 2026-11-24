// The interactive board (TCK-0024) over jsdom: badges from the list rows'
// counts (TCK-0097 — no per-card `task show` fetches), the closed-group collapse + localStorage toggle,
// the kebab menu's keyboard move path, the optimistic move machine
// (persist / 422 rollback + toast / 409 conflict commands), and the
// filter row's URL sync (deep links, lenient params, clear-filters).
// Pointer DnD with real hit testing is e2e-only (board.spec.ts,
// list-drag.spec.ts); here the menu exercises the same moveTicket core, and
// the drags of TCK-veh6 say themselves what is under the pointer.
// TCK-0098: card link semantics (plain vs modifier clicks), the h/l
// column cursor, the `c` key + per-column "+" presets, the grown card
// menu (top/bottom, theme, brief, delete), the toolbar's filter count,
// and the closed rail beside the open lanes.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import TicketViews from "../src/routes/TicketViews.svelte";
import { ProjectFeed } from "../src/events/feed.svelte.ts";
import { invalidate, resetQueries } from "../src/state/queries.svelte.ts";
import { views } from "../src/lib/ticketViews.svelte.ts";
import type { BadgeCounts, Readiness, Ticket } from "../src/api/types.ts";
import { compactAge } from "../src/lib/questions.ts";
import { captureDefault, fakeApi, jsonResponse, mountInto, navigate, ok, type FakeApi, type FakeCall } from "./helpers.ts";

// --- the mocked world ---------------------------------------------------------------

function row(id: string, status: string, title: string, theme: string | null, release: number | null): Ticket {
  return {
    id,
    num: Number(id.split("-")[1]),
    title,
    status,
    theme,
    release,
    card_rank: null,
    created_at: "2026-08-24T18:00:00Z",
    modified_at: "2026-08-24T18:00:00Z",
    closed_at: status === "done" || status === "canceled" ? "2026-08-24T18:30:00Z" : null,
    status_changed_at: status === "done" || status === "canceled" ? "2026-08-24T18:30:00Z" : "2026-08-24T18:00:00Z",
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

/** Per-ticket badge facts — the counts every list row carries (TCK-0097). */
const BADGES: Record<string, BadgeCounts & Readiness> = {
  "TCK-0001": {
    open_questions: 2,
    total_blockers: 0,
    open_blockers: 0,
    not_ready: [
      { kind: "question", question: "q-aaaaaaa", text: "Which way?", clarify: false },
      { kind: "assigned", assignee: "agent:a" },
    ],
  },
  // TCK-p3gf: one blocker of its own, one through a parent that has no edge
  // here (`open_blockers` counts its own only).
  "TCK-0002": {
    open_questions: 0,
    total_blockers: 1,
    open_blockers: 1,
    not_ready: [
      { kind: "blocked", blocker: "TCK-0007", via: null, title: "Forest" },
      { kind: "blocked", blocker: "TCK-0008", via: "TCK-0006", title: "Bridge" },
    ],
  },
  // TCK-0093: blocked-by edges exist, but every blocker is closed.
  "TCK-0003": {
    open_questions: 1,
    total_blockers: 2,
    open_blockers: 0,
    not_ready: [{ kind: "question", question: "q-bbbbbbb", text: "Reworded?", clarify: true }],
  },
};
const NO_BADGES: BadgeCounts & Readiness = { open_questions: 0, total_blockers: 0, open_blockers: 0, not_ready: [] };

/** A served list row: the ticket plus its badge counts. */
function withBadges(ticket: Ticket): Ticket & BadgeCounts & Readiness {
  return { ...ticket, ...(BADGES[ticket.id] ?? NO_BADGES) };
}

const SEEDED_409 = {
  ok: true,
  data: {
    ticket: row("TCK-0001", "done", "Foundation", null, 3),
    changed: { status: "todo -> done" },
    conflicts: [
      {
        path: "/tmp/hermetic-x/docs/tasks/TCK-0001-Foundation/spec.md",
        file_hash: "9b2f",
        db_rev: "5a1c",
        reason: "both sides changed since the last sync point",
        commands: {
          keep_file: "ticket sync --keep-file /tmp/hermetic-x/docs/tasks/TCK-0001-Foundation/spec.md",
          keep_db: "ticket sync --keep-db  TCK-0001:spec.md", // two spaces — byte-pinned
        },
      },
    ],
    counts: { conflicts: 1, missing: 0, extra: 0, clean: 3 },
  },
};

let patchMode: "ok" | "invalid" | "conflict" = "ok";
let api: FakeApi;
// Force the list responses into a truncated window ({total, shown} rows
// kept) — the >50/group shape the truncation hints render for.
let listWindow: { total: number; shown: number } | null = null;

const callsOf = (method: string, path: RegExp): FakeCall[] =>
  api.calls.filter((call) => call.method === method && path.test(call.path));
/** Every PATCH on the wire, in order. */
const patches = (): Array<{ id: string; body: string }> =>
  callsOf("PATCH", /^\/api\/tasks\/[^/]+$/).map((call) => ({ id: idOf(call.path), body: String(call.body) }));
/** The list GETs' query strings, in request order. */
const listCalls = (): string[] => callsOf("GET", /^\/api\/tasks$/).map((call) => call.search);
// TCK-0098: the card menu's DELETE / restore calls and composer POSTs.
const deletes = (): string[] => callsOf("DELETE", /^\/api\/tasks\/[^/]+$/).map((call) => idOf(call.path));
const restores = (): string[] =>
  callsOf("POST", /^\/api\/tasks\/[^/]+\/restore$/).map((call) => idOf(call.path));
const creates = (): Array<Record<string, unknown>> =>
  callsOf("POST", /^\/api\/tasks$/).map((call) => JSON.parse(String(call.body)) as Record<string, unknown>);
// Every per-ticket GET (`/api/tasks/<id>…`, Copy brief aside) — TCK-0097: the board makes none.
const showCalls = (): string[] =>
  callsOf("GET", /^\/api\/tasks\/[^/]+/).filter((call) => !call.path.endsWith("/brief")).map((call) => call.path);

function idOf(path: string): string {
  return decodeURIComponent(path.split("/")[3] ?? "");
}

/** The board's per-test failure modes and the routes the shared fake
 * does not serve (the card menu's delete / restore / brief, the composer). */
function boardRoutes(url: URL, init?: RequestInit): Response | null {
  const path = url.pathname;
  const method = init?.method ?? "GET";
  if (path === "/api/tasks" && method === "GET" && listWindow && Number(url.searchParams.get("limit") ?? 50) !== 0) {
    const rows = api.rows(url);
    const shown = Math.min(listWindow.shown, rows.length);
    return ok({ rows: rows.slice(0, shown), total: listWindow.total, shown, truncated: true, limit: 50 });
  }
  const one = /^\/api\/tasks\/(TCK-\d+)$/.exec(path);
  if (one && method === "PATCH") {
    if (patchMode === "invalid") {
      return jsonResponse(
        { ok: false, error: { code: "invalid", message: "invalid status \"later\": must be one of idea|backlog|todo|doing|done|canceled", details: null } },
        422,
      );
    }
    if (patchMode === "conflict") return jsonResponse(SEEDED_409, 409);
    return null;
  }
  if (one && method === "DELETE") return ok({ id: one[1], deleted: true });
  const restore = /^\/api\/tasks\/(TCK-\d+)\/restore$/.exec(path);
  if (restore && method === "POST") return ok({ id: restore[1] });
  const brief = /^\/api\/tasks\/(TCK-\d+)\/brief$/.exec(path);
  if (brief) return ok({ id: brief[1], revision: "r1", brief: `# brief for ${brief[1]}` });
  if (path === "/api/tasks" && method === "POST") {
    const body = JSON.parse(String(init?.body)) as { title: string; status?: string; theme?: string };
    const ticket = row("TCK-0042", body.status ?? "todo", body.title, body.theme ?? null, null);
    return ok({ id: ticket.id, ticket });
  }
  return null;
}

// --- harness -------------------------------------------------------------------------

let cleanup: (() => void) | null = null;

function mountBoard(code = "TCK", view: "board" | "list" = "board"): HTMLElement {
  const harness = mountInto(TicketViews, { code, view, feed: new ProjectFeed() });
  cleanup = harness.destroy;
  return harness.target;
}

/** Flush + poll until `probe` returns a truthy value (throws to retry). */
async function settled<T>(probe: () => T): Promise<T> {
  return vi.waitFor(
    () => {
      flushSync();
      const value = probe();
      if (!value) throw new Error("not ready");
      return value;
    },
    { timeout: 2000 },
  );
}

async function cardIn(target: HTMLElement, id: string): Promise<Element> {
  return settled(() => target.querySelector(`[data-testid="ticket-card"][data-id="${id}"]`) as Element);
}

function columnOf(target: HTMLElement, id: string): string | null {
  return target.querySelector(`[data-testid="ticket-card"][data-id="${id}"]`)?.closest("[data-status]")
    ?.getAttribute("data-status") ?? null;
}

/** Poll until the assertion holds (absence waits and friends). */
async function until(predicate: () => void): Promise<void> {
  await vi.waitFor(
    () => {
      flushSync();
      predicate();
    },
    { timeout: 2000 },
  );
}

/** Open the card's kebab menu and click through to a Move-to status. */
async function menuMove(target: HTMLElement, id: string, status: string): Promise<void> {
  const card = await cardIn(target, id);
  (card.querySelector('[data-testid="card-menu-button"]') as HTMLElement).click();
  await settled(() => target.querySelector('[data-testid="card-menu"]'));
  (target.querySelector('[data-testid="card-menu-move"]') as HTMLElement).click();
  await settled(() => target.querySelector('[data-testid="card-menu-status"]'));
  const item = [...target.querySelectorAll('[data-testid="card-menu-status"]')].find(
    (button) => button.getAttribute("data-status") === status,
  ) as HTMLElement;
  item.click();
}

beforeEach(() => {
  patchMode = "ok";
  listWindow = null;
  localStorage.clear();
  history.replaceState(null, "", "/TCK");
  resetQueries();
  navigate("/TCK");
  api = fakeApi({ tasks: [...OPEN, ...CLOSED], listRow: withBadges }, boardRoutes);
});

function unmountBoard(): void {
  cleanup?.();
  cleanup = null;
}

afterEach(() => {
  unmountBoard();
  vi.unstubAllGlobals();
});

// --- the board ------------------------------------------------------------------------

describe("Board (jsdom)", () => {
  it("renders badges: open-question count and the blocked indicator", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const questions = target.querySelector('[data-id="TCK-0001"] [data-testid="open-questions-badge"]');
    expect(questions?.textContent).toContain("2Q");
    const blocked = target.querySelector('[data-id="TCK-0002"] [data-testid="blocked-indicator"]');
    expect(blocked?.textContent).toContain("blocked");
    expect(target.querySelector('[data-id="TCK-0002"] [data-testid="open-questions-badge"]')).toBeNull();
    expect(target.querySelector('[data-id="TCK-0003"] [data-testid="blocked-indicator"]')).toBeNull();
  });

  it("the blocked badge names every open blocker, inherited ones too; all-closed blockers show none (TCK-0093, TCK-p3gf)", async () => {
    const target = mountBoard();
    const blocked = await settled(() =>
      target.querySelector('[data-id="TCK-0002"] [data-testid="blocked-indicator"]'),
    );
    expect(blocked?.getAttribute("title")).toBe("blocked by TCK-0007 · Forest; TCK-0008 · Bridge (via TCK-0006)");
    // TCK-0003 has two blocked-by edges, both satisfied: no badge.
    expect(target.querySelector('[data-id="TCK-0003"] [data-testid="blocked-indicator"]')).toBeNull();
  });

  it("a blocking question says whose answer the card waits for (TCK-p3gf)", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const waiting = (id: string) => target.querySelector(`[data-id="${id}"] [data-testid="card-waiting"]`);
    expect(waiting("TCK-0001")?.textContent?.trim()).toBe("waiting on you");
    expect(waiting("TCK-0001")?.getAttribute("title")).toContain("q-aaaaaaa · Which way?");
    expect(target.querySelector('[data-id="TCK-0001"] [data-testid="blocked-indicator"]')).toBeNull();
    // Handed back for clarification: the agent's turn.
    expect(waiting("TCK-0003")?.textContent?.trim()).toBe("waiting on agent");
    expect(waiting("TCK-0002")).toBeNull();
  });

  it("Ready asks both groups and Clear takes it off again (TCK-p3gf)", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const toggle = target.querySelector('[data-testid="filter-ready"]') as HTMLButtonElement;
    expect(toggle.getAttribute("aria-pressed")).toBe("false");
    toggle.click();
    flushSync();
    expect(toggle.getAttribute("aria-pressed")).toBe("true");
    expect(location.search).toBe("?ready=1");
    await until(() => expect(listCalls().filter((search) => search.includes("ready=1"))).toHaveLength(2));
    expect(target.querySelector('[data-testid="filter-count"]')?.textContent?.trim()).toBe("1 filter");
    (target.querySelector('[data-testid="filter-clear"]') as HTMLElement).click();
    flushSync();
    expect(location.search).toBe("");
  });

  it("badges ride the list rows: a board load is the two group fetches, zero per-card fetches (TCK-0097)", async () => {
    const target = mountBoard();
    await settled(() => target.querySelector('[data-id="TCK-0002"] [data-testid="blocked-indicator"]'));
    expect(target.querySelector('[data-id="TCK-0001"] [data-testid="open-questions-badge"]')?.textContent).toContain(
      "2Q",
    );
    // Expanding the closed group mounts more cards — still no per-card fetch.
    (target.querySelector('[data-testid="closed-toggle"]') as HTMLElement).click();
    await settled(() => target.querySelector('[data-status="done"] [data-id="TCK-0004"]'));
    expect(listCalls()).toHaveLength(2);
    expect(showCalls()).toEqual([]);
  });

  it("a move keeps the card's badges: the PATCH Ticket merges over the row's counts (TCK-0097)", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    await settled(() => target.querySelector('[data-id="TCK-0001"] [data-testid="open-questions-badge"]'));
    await menuMove(target, "TCK-0001", "doing");
    await settled(() => (columnOf(target, "TCK-0001") === "doing" ? "moved" : null));
    // The mocked PATCH answers a bare Ticket (no counts) — the badge stays.
    expect(target.querySelector('[data-id="TCK-0001"] [data-testid="open-questions-badge"]')?.textContent).toContain(
      "2Q",
    );
    expect(showCalls()).toEqual([]);
  });

  it("closed group: collapsed by default, toggle persists in localStorage across remounts", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    expect(target.querySelector('[data-testid="closed-toggle"]')?.textContent).toContain("Closed (2)");
    expect(target.querySelectorAll('[data-status="done"], [data-status="canceled"]')).toHaveLength(0);

    (target.querySelector('[data-testid="closed-toggle"]') as HTMLElement).click();
    await settled(() => target.querySelector('[data-status="done"]'));
    expect(localStorage.getItem("ticket.spa.board.TCK.closedExpanded")).toBe("1");

    // A fresh mount (reload) remembers the toggle.
    cleanup?.();
    cleanup = null;
    const second = mountBoard();
    await settled(() => second.querySelector('[data-status="canceled"]'));
    (second.querySelector('[data-testid="closed-toggle"]') as HTMLElement).click();
    await until(() => {
      expect(second.querySelector('[data-status="done"]')).toBeNull();
    });
    expect(localStorage.getItem("ticket.spa.board.TCK.closedExpanded")).toBe("0");
  });

  it("kebab menu move: PATCH {status}, optimistic jump, authoritative merge", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    await menuMove(target, "TCK-0001", "doing");
    await settled(() => (columnOf(target, "TCK-0001") === "doing" ? "moved" : null));
    // TCK-0137: a status move is a checked write against the row's revision.
    expect(patches().map((p) => ({ id: p.id, body: JSON.parse(p.body) }))).toEqual([
      { id: "TCK-0001", body: { status: "doing", expect_revision: expect.any(String) } },
    ]);
    // A move to the card's CURRENT status is a no-op: the menu item is
    // disabled and the machine refuses the redundant PATCH.
    await menuMove(target, "TCK-0001", "doing").catch(() => undefined);
    expect(patches()).toHaveLength(1);
  });

  it("menu keyboard path: arrows move focus, Escape closes", async () => {
    const target = mountBoard();
    const card = await cardIn(target, "TCK-0001");
    const kebab = card.querySelector('[data-testid="card-menu-button"]') as HTMLElement;
    kebab.focus();
    kebab.click();
    const menu = (await settled(() => target.querySelector('[data-testid="card-menu"]'))) as HTMLElement;
    const items = [...menu.querySelectorAll("[data-menu-item]")] as HTMLElement[];
    expect(document.activeElement).toBe(items[0]);
    // TCK-0069: the menu is a bits-ui DropdownMenu — its roving focus is
    // target-based, so the synthetic arrows are dispatched on the FOCUSED
    // item, exactly where a real keyboard's keydown originates. The
    // assertions (arrow moves focus, Escape closes + restores) are
    // unchanged.
    const pressKey = (key: string): void => {
      (document.activeElement as HTMLElement).dispatchEvent(
        new KeyboardEvent("keydown", { key, bubbles: true }),
      );
    };
    pressKey("ArrowDown");
    expect(document.activeElement).toBe(items[1]);
    pressKey("ArrowUp");
    expect(document.activeElement).toBe(items[0]);
    pressKey("Escape");
    await until(() => {
      expect(target.querySelector('[data-testid="card-menu"]')).toBeNull();
    });
    expect(document.activeElement).toBe(kebab); // focus restored
    expect(patches()).toEqual([]); // Escape moved nothing
  });

  it("menu page flip keeps focus inside the menu — arrows stay live on page 2", async () => {
    const target = mountBoard();
    const card = await cardIn(target, "TCK-0001");
    const kebab = card.querySelector('[data-testid="card-menu-button"]') as HTMLElement;
    kebab.click();
    const menu = (await settled(() => target.querySelector('[data-testid="card-menu"]'))) as HTMLElement;
    await settled(() => (document.activeElement === target.querySelector('[data-testid="card-menu-move"]') ? menu : null));

    // Flip to the Move-to page: focus must follow the flip (the focused
    // button unmounted) — not drop to <body>, killing the menu keys.
    (target.querySelector('[data-testid="card-menu-move"]') as HTMLElement).click();
    await settled(() => target.querySelector('[data-testid="card-menu-back"]'));
    await settled(() => (menu.contains(document.activeElement) ? document.activeElement : null));
    expect(document.activeElement).toBe(target.querySelector('[data-testid="card-menu-back"]'));

    // The menu's own keys still work on page 2 (dispatched on the focused
    // item — TCK-0069, see the keyboard-path test): arrows cycle (todo is
    // disabled as the current status, so idea follows back)…
    (document.activeElement as HTMLElement).dispatchEvent(
      new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }),
    );
    expect(document.activeElement?.getAttribute("data-status")).toBe("idea");
    // …and Escape closes with focus restored to the kebab.
    (document.activeElement as HTMLElement).dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
    );
    await until(() => {
      expect(target.querySelector('[data-testid="card-menu"]')).toBeNull();
    });
    expect(document.activeElement).toBe(kebab);
    expect(patches()).toEqual([]); // navigation only — nothing moved
  });

  it("truncated group lists render a shown/total hint; untruncated render none", async () => {
    listWindow = { total: 58, shown: 2 };
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const hint = (await settled(() => target.querySelector('[data-testid="closed-truncation"]'))) as HTMLElement;
    expect(hint.textContent).toContain("Showing 2 of 58");
    // TCK-0117: the open group has no window, so no hint and no control.
    expect(target.querySelector('[data-testid="open-truncation"]')).toBeNull();
    expect(target.querySelector('[data-testid="open-show-more"]')).toBeNull();
    // The collapsed closed group states the cut but offers no show-more.
    expect(target.querySelector('[data-testid="closed-show-more"]')).toBeNull();

    // Without truncation ({truncated:false} responses) no hint anywhere.
    listWindow = null;
    cleanup?.();
    cleanup = null;
    resetQueries();
    const second = mountBoard();
    await cardIn(second, "TCK-0001");
    expect(second.querySelector('[data-testid="open-truncation"]')).toBeNull();
    expect(second.querySelector('[data-testid="closed-truncation"]')).toBeNull();
  });

  it("every open ticket is on the board, past the closed group's 50-row window (TCK-0117)", async () => {
    api.tasks = Array.from({ length: 85 }, (_, index) =>
      row(`TCK-${String(100 + index).padStart(4, "0")}`, "todo", `open ${index}`, null, null),
    );
    const target = mountBoard();
    await until(() =>
      expect(target.querySelectorAll('[data-status="todo"] [data-testid="ticket-card"]').length).toBe(85),
    );
    expect(target.querySelector('[data-testid="open-truncation"]')).toBeNull();
    expect(listCalls().filter((call) => call.startsWith("?status=open"))).toEqual(["?status=open&limit=0"]);
  });

  it("closed show-more (TCK-0092) widens the window by 50 without flashing the columns", async () => {
    // 70 closed tickets, served newest-closed first (the server's
    // Closed-only order): the default window is the first 50.
    const closed = Array.from({ length: 70 }, (_, index) => {
      const ticket = row(`TCK-${String(100 + index).padStart(4, "0")}`, "done", `closed ${index}`, null, null);
      const closedAt = new Date(Date.UTC(2026, 7, 24, 23, 59) - index * 60_000);
      return { ...ticket, closed_at: closedAt.toISOString().replace(".000Z", "Z") };
    });
    api.tasks = [...OPEN, ...closed];
    localStorage.setItem("ticket.spa.board.TCK.closedExpanded", "1");
    const target = mountBoard();
    const cards = () => target.querySelectorAll('[data-status="done"] [data-testid="ticket-card"]').length;
    await until(() => expect(cards()).toBe(50));
    const hint = target.querySelector('[data-testid="closed-truncation"]') as HTMLElement;
    expect(hint.textContent).toContain("Showing 50 of 70");
    expect(hint.textContent).not.toContain("narrow the filters");
    // The newest closes are the ones on the board.
    expect(target.querySelector('[data-id="TCK-0100"]')).not.toBeNull();
    expect(target.querySelector('[data-id="TCK-0169"]')).toBeNull();

    const more = target.querySelector('[data-testid="closed-show-more"]') as HTMLButtonElement;
    expect(more.textContent).toContain("show 20 more");
    more.click();
    flushSync();
    // Mid-fetch: the narrower window keeps rendering, the button waits.
    expect(cards()).toBe(50);
    expect((target.querySelector('[data-testid="closed-show-more"]') as HTMLButtonElement).disabled).toBe(true);
    expect(listCalls()).toContain("?status=closed&limit=100");

    await until(() => expect(cards()).toBe(70));
    expect(target.querySelector('[data-id="TCK-0169"]')).not.toBeNull();
    // Everything fits now: no hint, no button.
    expect(target.querySelector('[data-testid="closed-truncation"]')).toBeNull();
    expect(target.querySelector('[data-testid="closed-show-more"]')).toBeNull();
    // The open group's window never moved.
    expect(listCalls().filter((call) => call.startsWith("?status=open"))).toEqual(["?status=open&limit=0"]);
  });

  it("failed PATCH (422): revert + toast with the ApiError message", async () => {
    patchMode = "invalid";
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    await menuMove(target, "TCK-0001", "doing");
    await settled(() => (columnOf(target, "TCK-0001") === "todo" ? "reverted" : null));
    const toast = target.querySelector('[data-testid="board-toast"]');
    expect(toast?.textContent).toContain("invalid status");
  });

  it("409 (ok:true): the move committed with conflicts -> ConflictCommands verbatim", async () => {
    patchMode = "conflict";
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    await menuMove(target, "TCK-0001", "done");
    const box = (await settled(() => target.querySelector('[data-testid="board-conflict"]'))) as HTMLElement;
    const lines = [...box.querySelectorAll('[data-testid="conflict-command"]')].map((el) => el.textContent);
    expect(lines).toEqual([
      "ticket sync --keep-file /tmp/hermetic-x/docs/tasks/TCK-0001-Foundation/spec.md",
      "ticket sync --keep-db  TCK-0001:spec.md",
    ]);
    // The lists refetched for the server's truth (open + closed).
    expect(listCalls().filter((search) => search.includes("status=open")).length).toBeGreaterThan(1);
  });

  it("text filter: 2 chars filters client-side; 3 chars goes server-side with q=", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const listFetchesBefore = listCalls().length;

    const input = target.querySelector('[data-testid="filter-text"]') as HTMLInputElement;
    input.value = "sm";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await settled(() => target.querySelector('[data-id="TCK-0002"]'));
    await until(() => {
      expect(target.querySelector('[data-id="TCK-0001"]')).toBeNull(); // client substring
    });
    expect(listCalls().length).toBe(listFetchesBefore); // no new fetch: same cache key

    input.value = "smu";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await settled(() => target.querySelector('[data-id="TCK-0002"]'));
    await until(() => {
      expect(target.querySelector('[data-id="TCK-0001"]')).toBeNull();
    });
    expect(listCalls().some((search) => search.includes("q=smu"))).toBe(true);

    // URL carries the shareable state.
    expect(location.search).toBe("?q=smu");
  });

  it("theme/release filters ride both group fetches and the URL", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const theme = target.querySelector('[data-testid="filter-theme"]') as HTMLSelectElement;
    theme.value = "web-ui";
    theme.dispatchEvent(new Event("change", { bubbles: true }));
    await until(() => {
      expect(target.querySelector('[data-id="TCK-0001"]')).toBeNull(); // theme filter applied
    });
    expect(listCalls().some((search) => search.includes("theme=web-ui"))).toBe(true);
    expect(location.search).toBe("?theme=web-ui");
  });

  // --- TCK-0051: sort in the URL, deep links, lenient params -------------

  it("deep link: the FIRST list fetches carry the URL's filters (no unfiltered fetch first)", async () => {
    navigate("/TCK?theme=web-ui&release=3&q=smu");
    const target = mountBoard();
    await cardIn(target, "TCK-0002"); // the only q=smu match the mock serves
    // Filters were seeded before the queries ran: exactly the two group
    // fetches, both born filtered.
    expect(listCalls().length).toBe(2);
    for (const search of listCalls()) {
      expect(search).toContain("theme=web-ui");
      expect(search).toContain("release=3");
      expect(search).toContain("q=smu");
    }
    // Mount restores, never rewrites: the URL stays as navigated.
    expect(location.search).toBe("?theme=web-ui&release=3&q=smu");
  });

  it("clear strips theme/release/q from the URL", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const theme = target.querySelector('[data-testid="filter-theme"]') as HTMLSelectElement;
    theme.value = "web-ui";
    theme.dispatchEvent(new Event("change", { bubbles: true }));
    await until(() => {
      expect(location.search).toBe("?theme=web-ui");
    });

    (target.querySelector('[data-testid="filter-clear"]') as HTMLElement).click();
    await until(() => {
      expect(location.search).toBe(""); // nothing active
      expect(target.querySelector('[data-testid="filter-clear"]')).toBeNull();
    });
  });

  it("invalid params mount leniently: unfiltered board, URL untouched", async () => {
    navigate("/TCK?release=abc&group=bogus");
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    await until(() => {
      // release -> null (all releases), group -> the default.
      expect(target.querySelector('[data-id="TCK-0002"]')).not.toBeNull();
      expect((target.querySelector('[data-testid="group-select"]') as HTMLSelectElement).value).toBe(
        "none",
      );
    });
    // The lenient parse never rewrites the URL on mount.
    expect(location.search).toBe("?release=abc&group=bogus");
  });

  it("release options read R-labeled over numeric values (TCK-0054)", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001"); // fixture releases: 3 (open) + 2 (closed)
    const select = target.querySelector('[data-testid="filter-release"]') as HTMLSelectElement;
    const options = [...select.querySelectorAll("option")];
    expect(options.map((option) => option.textContent)).toEqual(["All releases", "R3", "R2"]);
    expect(options.map((option) => option.value)).toEqual(["", "3", "2"]); // wire value stays numeric
  });

  it("the filtered-empty chip says release R2, not the bare number (TCK-0054)", async () => {
    api.tasks = []; // every card filtered out → the filtered-empty state
    navigate("/TCK?release=2");
    const target = mountBoard();
    const headline = (await settled(() => target.querySelector('[data-testid="board-empty-text"]'))) as HTMLElement;
    expect(headline.textContent).toContain("release R2");
  });

  it("find placeholder is human, with a kbd / hint that yields to typing (TCK-0054)", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const input = target.querySelector('[data-testid="filter-text"]') as HTMLInputElement;
    expect(input.getAttribute("placeholder")).toBe("Filter titles or IDs…");
    expect(target.querySelector(".findhint")?.textContent).toBe("/");
    input.value = "sm";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await until(() => {
      expect(target.querySelector(".findhint")).toBeNull(); // the shortcut is moot mid-typing
    });
  });

  it("/ focuses the find field", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    // On body, like a real keystroke (dispatching on window would make the
    // window itself the target, which has no closest()).
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "/", bubbles: true }));
    expect(document.activeElement).toBe(target.querySelector('[data-testid="filter-text"]'));
  });
});

describe("board grouping + card age (TCK-0059)", () => {
  it("card age: a compact relative age (never a bare date), absolute stamps on the title", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const age = target.querySelector('[data-id="TCK-0001"] [data-testid="card-age"]') as HTMLElement;
    // TCK-0098 / TCK-0108: the tooltip names what each stamp IS — in-status
    // since, created, updated (local time, TCK-0107).
    expect(age.getAttribute("title")).toBe(
      "Todo since 2026-08-24 14:00 EDT · created 2026-08-24 14:00 EDT · updated 2026-08-24 14:00 EDT",
    );
    expect(age.textContent).toBe(compactAge("2026-08-24T18:00:00Z"));
    expect(age.textContent).toMatch(/^\d+(m|h|d|w|mo|y)$/); // weeks past the inbox's 7-day date cutoff
    expect(target.querySelectorAll('[data-testid="card-age"]')).toHaveLength(3); // every mounted card (closed is collapsed)
  });

  it("card age is time in status (TCK-0108): since status_changed_at, not creation — open and closed", async () => {
    const old = "2025-01-10T09:00:00Z"; // created long before either move
    api.tasks = [
      { ...row("TCK-0001", "doing", "Waiting", null, null), created_at: old, status_changed_at: "2026-08-20T12:00:00Z" },
      {
        ...row("TCK-0004", "done", "Shipped", null, null),
        created_at: old,
        closed_at: "2026-08-23T16:00:00Z",
        status_changed_at: "2026-08-23T16:00:00Z",
      },
    ];
    localStorage.setItem("ticket.spa.board.TCK.closedExpanded", "1");
    const target = mountBoard();
    await cardIn(target, "TCK-0004");
    const ageOf = (id: string) =>
      target.querySelector(`[data-id="${id}"] [data-testid="card-age"]`) as HTMLElement;
    expect(ageOf("TCK-0001").textContent).toBe(compactAge("2026-08-20T12:00:00Z"));
    expect(ageOf("TCK-0001").textContent).not.toBe(compactAge(old));
    expect(ageOf("TCK-0001").getAttribute("title")).toMatch(/^Doing since 2026-08-20 08:00 EDT · created 2025-01-10 04:00 EST/);
    // A closed card reads how long ago it closed.
    expect(ageOf("TCK-0004").textContent).toBe(compactAge("2026-08-23T16:00:00Z"));
    expect(ageOf("TCK-0004").getAttribute("title")).toMatch(/^Done since 2026-08-23 12:00 EDT/);
  });

  it("group select: toggling rides the URL (?group=theme), absence is the default, no refetch", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const select = target.querySelector('[data-testid="group-select"]') as HTMLSelectElement;
    expect(select.value).toBe("none");
    const fetches = listCalls().length; // a view lens — toggling must not rebuild queries

    select.value = "theme";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    expect(location.search).toBe("?group=theme");
    expect(listCalls().length).toBe(fetches);

    select.value = "none";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    expect(location.search).toBe("");
  });

  it("group=theme: headers + counts per column, registry name, ungrouped tail last", async () => {
    navigate("/TCK?group=theme");
    const target = mountBoard();
    await cardIn(target, "TCK-0002");
    const todo = target.querySelector('[data-status="todo"]') as HTMLElement;
    const sections = [...todo.querySelectorAll("[data-group]")];
    expect(sections.map((section) => section.getAttribute("data-group"))).toEqual(["web-ui", ""]);
    expect(sections[0]?.querySelector(".gname")?.textContent).toBe("Web UI"); // registry display name
    expect(sections[0]?.querySelector(".count")?.textContent).toBe("1");
    expect(sections[1]?.querySelector(".gname")?.textContent).toBe("No theme");
    // Render order follows the groups: themed TCK-0002 above ungrouped
    // TCK-0001 despite the num order — the flat list is the concat.
    const ids = [...todo.querySelectorAll('[data-testid="ticket-card"]')].map((el) => el.getAttribute("data-id"));
    expect(ids).toEqual(["TCK-0002", "TCK-0001"]);
    // The column count chip still reads the flat list.
    expect(todo.querySelector("h2 .count")?.textContent).toBe("2");
  });

  it("collapsing a group hides its cards in EVERY column and prunes the j/k cursor", async () => {
    // jsdom has no scrollIntoView; the cursor's scroll effect only fires
    // once a selection exists, so the stub lives inside this test only.
    const scrollIntoView = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = () => {};
    try {
      navigate("/TCK?group=theme");
      const target = mountBoard();
      await cardIn(target, "TCK-0002");
      // First j lands on the first VISIBLE card: web-ui's TCK-0002 (todo),
      // which precedes ungrouped TCK-0001 in the grouped walk.
      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "j", bubbles: true }));
      flushSync();
      expect(target.querySelector('[data-id="TCK-0002"]')?.classList.contains("selected")).toBe(true);

      // Collapse web-ui from the todo column — it collapses across columns
      // (doing's web-ui section empties too), and the cursor resting on the
      // now-hidden card is pruned to null.
      (
        target.querySelector('[data-status="todo"] [data-group="web-ui"] [data-testid="group-head"]') as HTMLElement
      ).click();
      await until(() => {
        expect(target.querySelector('[data-status="todo"] [data-group="web-ui"] [data-testid="ticket-card"]')).toBeNull();
        expect(target.querySelector('[data-status="doing"] [data-group="web-ui"] [data-testid="ticket-card"]')).toBeNull();
        expect(target.querySelector(".card.selected")).toBeNull();
      });
      // Ungrouped cards stay reachable; the cursor re-enters on the tail.
      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "j", bubbles: true }));
      flushSync();
      expect(target.querySelector('[data-id="TCK-0001"]')?.classList.contains("selected")).toBe(true);
    } finally {
      Element.prototype.scrollIntoView = scrollIntoView;
    }
  });

  it("a collapsed group is OUT of the cursor universe: j from an empty cursor skips it", async () => {
    // The traversal pin: orderedIds must EXCLUDE collapsed groups' cards,
    // not merely leave them unrendered. Collapse the group holding the
    // traversal's FIRST card BEFORE any selection exists, then press j
    // once from the empty cursor — it must land on the first VISIBLE card
    // (TCK-0001, the ungrouped tail), never on the hidden TCK-0002. If the
    // guard clause in orderedIds' walk were removed, collapsing would only
    // unmount the card while the cursor universe still contained it, the
    // first j would select the buried TCK-0002, and the assertion below
    // would fail (no visible card would carry .selected).
    const scrollIntoView = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = () => {};
    try {
      navigate("/TCK?group=theme");
      const target = mountBoard();
      await cardIn(target, "TCK-0002"); // rendered: the web-ui group is still open
      (
        target.querySelector('[data-status="todo"] [data-group="web-ui"] [data-testid="group-head"]') as HTMLElement
      ).click();
      await until(() => {
        expect(target.querySelector('[data-status="todo"] [data-group="web-ui"] [data-testid="ticket-card"]')).toBeNull();
      });
      // Precondition: a genuinely empty cursor — nothing selected anywhere.
      expect(target.querySelector(".card.selected")).toBeNull();

      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "j", bubbles: true }));
      flushSync();
      // The ungrouped tail's TCK-0001 is the first VISIBLE card; the
      // collapsed group's TCK-0002 must never take the cursor.
      expect(target.querySelector('[data-id="TCK-0001"]')?.classList.contains("selected")).toBe(true);
      expect(target.querySelector('[data-id="TCK-0002"]')).toBeNull(); // still hidden
    } finally {
      Element.prototype.scrollIntoView = scrollIntoView;
    }
  });

  it("the lens never rebuilds queries: group changes ride the same cache keys", async () => {
    navigate("/TCK?group=theme");
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    await until(() => {
      expect(listCalls().length).toBe(2); // exactly the two group fetches, lens-free
    });
    for (const search of listCalls()) {
      expect(search).not.toContain("group=");
    }
  });
});

// --- board multi-select (TCK-0058) -----------------------------------------------------
// The bulk layer over the same fixture: x toggles the cursor card (adding
// advances, removing stays), shift-j/k union the walked range, Escape
// clears the set before the cursor, the digits act on the whole set, the
// set prunes when a filter or a group collapse hides a member, and
// modifier clicks select where plain clicks open. The PATCH-ordering,
// stop-on-error, Undo-replay, and toast-text pins live in bulk.test.ts.

describe("board multi-select (TCK-0058)", () => {
  // jsdom has no scrollIntoView; the cursor's scroll effect fires per move.
  const scrollIntoView = Element.prototype.scrollIntoView;

  beforeEach(() => {
    Element.prototype.scrollIntoView = () => {};
  });

  afterEach(() => {
    Element.prototype.scrollIntoView = scrollIntoView;
  });

  /** A board keystroke from body (like a real keypress reaching window). */
  function press(keyName: string, shift = false): void {
    document.body.dispatchEvent(
      new KeyboardEvent("keydown", { key: keyName, shiftKey: shift, bubbles: true }),
    );
    flushSync();
  }

  function pickedIds(target: HTMLElement): (string | null)[] {
    return [...target.querySelectorAll(".card.picked")].map((card) => card.getAttribute("data-id"));
  }

  it("x toggles the cursor card: picked mark advances down the column; removing keeps the cursor", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    press("j");
    expect(target.querySelector('[data-id="TCK-0001"]')?.classList.contains("selected")).toBe(true);

    press("x"); // add TCK-0001, cursor advances
    expect(pickedIds(target)).toEqual(["TCK-0001"]);
    expect(target.querySelector('[data-id="TCK-0001"]')?.classList.contains("selected")).toBe(false);
    expect(target.querySelector('[data-id="TCK-0002"]')?.classList.contains("selected")).toBe(true);
    expect(target.querySelector('[data-testid="bulk-bar"]')).toBeNull(); // one pick: no bar

    press("x"); // add TCK-0002
    expect(pickedIds(target)).toEqual(["TCK-0001", "TCK-0002"]);
    expect(target.querySelector('[data-testid="bulk-count"]')?.textContent).toBe("2 selected");

    press("x"); // add TCK-0003; the cursor clamps at the walk's end
    expect(pickedIds(target)).toEqual(["TCK-0001", "TCK-0002", "TCK-0003"]);
    expect(target.querySelector('[data-id="TCK-0003"]')?.classList.contains("selected")).toBe(true);

    press("x"); // REMOVE keeps the cursor put
    expect(pickedIds(target)).toEqual(["TCK-0001", "TCK-0002"]);
    expect(target.querySelector('[data-id="TCK-0003"]')?.classList.contains("selected")).toBe(true);
    // The two marks stay distinguishable on the same card.
    const both = target.querySelector('[data-id="TCK-0002"]');
    expect(both?.classList.contains("picked")).toBe(true);
    expect(both?.classList.contains("selected")).toBe(false);
  });

  it("shift-j/k union the walked range; a plain j ends the run without clearing", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    press("j");
    press("J", true); // shift-j: cursor 0001 -> 0002, range joins
    expect(pickedIds(target)).toEqual(["TCK-0001", "TCK-0002"]);
    press("J", true); // -> 0003
    expect(pickedIds(target)).toEqual(["TCK-0001", "TCK-0002", "TCK-0003"]);
    press("K", true); // back up to 0002: the set only ever grows in the run
    expect(pickedIds(target)).toEqual(["TCK-0001", "TCK-0002", "TCK-0003"]);
    expect(target.querySelector('[data-id="TCK-0002"]')?.classList.contains("selected")).toBe(true);
    press("j"); // plain: ends the run (anchor re-seats), clears nothing
    expect(pickedIds(target)).toEqual(["TCK-0001", "TCK-0002", "TCK-0003"]);
    expect(target.querySelector('[data-id="TCK-0003"]')?.classList.contains("selected")).toBe(true);
  });

  it("Escape clears the bulk set first, then the cursor", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    press("j");
    press("x");
    press("x");
    expect(pickedIds(target)).toEqual(["TCK-0001", "TCK-0002"]);
    press("Escape");
    expect(pickedIds(target)).toEqual([]); // set first…
    expect(target.querySelector('[data-testid="bulk-bar"]')).toBeNull();
    expect(target.querySelector('[data-id="TCK-0003"]')?.classList.contains("selected")).toBe(true); // …cursor stays
    press("Escape");
    expect(target.querySelector(".card.selected")).toBeNull();
  });

  it("digits with a multi-selection fire one PATCH per selected card; with none, the single move", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    press("j"); // cursor TCK-0001
    press("x");
    press("x"); // picked {TCK-0001, TCK-0002}, cursor resting on TCK-0003
    press("4"); // bulk: both cards to doing, in render order
    await settled(() => (columnOf(target, "TCK-0002") === "doing" ? "moved" : null));
    await until(() => {
      expect(patches().map((p) => ({ id: p.id, body: JSON.parse(p.body) }))).toEqual([
        { id: "TCK-0001", body: { status: "doing", expect_revision: expect.any(String) } },
        { id: "TCK-0002", body: { status: "doing", expect_revision: expect.any(String) } },
      ]);
    });

    // Success cleared the set (and the bar with it — the loop is done),
    // so the same key family is the single-ticket move again: the cursor
    // card (TCK-0003). It already sits in doing, so key 3 (todo) is the
    // move that proves the single path fired exactly one PATCH.
    await until(() => {
      expect(target.querySelector('[data-testid="bulk-bar"]')).toBeNull();
    });
    press("3");
    await settled(() => (columnOf(target, "TCK-0003") === "todo" ? "moved" : null));
    await until(() => {
      expect(patches().slice(2).map((p) => ({ id: p.id, body: JSON.parse(p.body) }))).toEqual([
        { id: "TCK-0003", body: { status: "todo", expect_revision: expect.any(String) } },
      ]);
    });
  });

  it("the set prunes when a filter hides a picked card", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    press("j");
    press("x");
    press("x"); // picked {TCK-0001, TCK-0002}
    const input = target.querySelector('[data-testid="filter-text"]') as HTMLInputElement;
    input.value = "sm"; // hides Foundation (TCK-0001), keeps Smurf village
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await until(() => {
      expect(target.querySelector('[data-id="TCK-0001"]')).toBeNull();
      expect(pickedIds(target)).toEqual(["TCK-0002"]); // pruned to the live render
    });
    expect(target.querySelector('[data-testid="bulk-bar"]')).toBeNull(); // one pick: no bar
  });

  it("the set prunes when a picked card's group collapses (TCK-0059 interplay)", async () => {
    navigate("/TCK?group=theme");
    const target = mountBoard();
    await cardIn(target, "TCK-0002");
    press("j"); // the grouped walk starts at web-ui's TCK-0002
    press("x"); // pick 0002, cursor -> 0001
    press("x"); // pick 0001, cursor wraps -> 0002
    expect(pickedIds(target)).toEqual(["TCK-0002", "TCK-0001"]);

    (
      target.querySelector('[data-status="todo"] [data-group="web-ui"] [data-testid="group-head"]') as HTMLElement
    ).click();
    await until(() => {
      expect(target.querySelector('[data-status="todo"] [data-group="web-ui"] [data-testid="ticket-card"]')).toBeNull();
      expect(pickedIds(target)).toEqual(["TCK-0001"]); // the buried member fell out
    });
  });

  it("selection clicks select (shift range, alt toggle) and never open; plain click still opens", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    // Dispatched on the card's LINK, where a real click lands (TCK-0098).
    const click = (id: string, init: MouseEventInit): MouseEvent => {
      const event = new MouseEvent("click", { bubbles: true, cancelable: true, ...init });
      target.querySelector(`[data-id="${id}"] [data-testid="card-open"]`)?.dispatchEvent(event);
      flushSync();
      return event;
    };

    click("TCK-0003", { shiftKey: true }); // no anchor yet: the run seeds on this card
    expect(pickedIds(target)).toEqual(["TCK-0003"]);
    click("TCK-0001", { shiftKey: true }); // extends back over the walk (DOM order below)
    expect(pickedIds(target)).toEqual(["TCK-0001", "TCK-0002", "TCK-0003"]);
    // TCK-0098: alt/⌥ toggles (⌘/ctrl-click is the browser's new tab now);
    // the link's native alt default (download) is cancelled.
    expect(click("TCK-0002", { altKey: true }).defaultPrevented).toBe(true); // toggle OUT
    expect(pickedIds(target)).toEqual(["TCK-0001", "TCK-0003"]);
    expect(target.querySelector('[data-testid="bulk-bar"]')).not.toBeNull();

    // Plain click: the open path (TCK-0111: the peek drawer), the set
    // untouched.
    click("TCK-0003", {});
    expect(pickedIds(target)).toEqual(["TCK-0001", "TCK-0003"]);
    expect(location.pathname).toBe("/TCK/board");
    expect(location.search).toBe("?peek=TCK-0003");
    expect(target.querySelector('[data-testid="peek"]')).not.toBeNull();
  });
});

// --- TCK-0098: the board UX pass ----------------------------------------------------

describe("board UX pass (TCK-0098)", () => {
  const scrollIntoView = Element.prototype.scrollIntoView;

  beforeEach(() => {
    Element.prototype.scrollIntoView = () => {};
  });

  afterEach(() => {
    Element.prototype.scrollIntoView = scrollIntoView;
  });

  function press(key: string, init: KeyboardEventInit = {}, on: Element = document.body): void {
    on.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, ...init }));
    flushSync();
  }

  function cursorId(target: HTMLElement): string | null {
    return target.querySelector(".card.selected")?.getAttribute("data-id") ?? null;
  }

  function linkOf(target: HTMLElement, id: string): HTMLAnchorElement {
    return target.querySelector(`[data-id="${id}"] [data-testid="card-open"]`) as HTMLAnchorElement;
  }

  function idsIn(target: HTMLElement, status: string): (string | null)[] {
    return [...target.querySelectorAll(`[data-status="${status}"] [data-testid="ticket-card"]`)].map((card) =>
      card.getAttribute("data-id"),
    );
  }

  /** Open a card's kebab menu and wait for the root page. */
  async function openMenu(target: HTMLElement, id: string): Promise<void> {
    const card = await cardIn(target, id);
    (card.querySelector('[data-testid="card-menu-button"]') as HTMLElement).click();
    await settled(() => target.querySelector('[data-testid="card-menu"]'));
  }

  function menuItem(target: HTMLElement, testid: string): HTMLElement | null {
    return target.querySelector(`[data-testid="card-menu"] [data-testid="${testid}"]`);
  }

  it("cards are real links: href to the detail route, never natively draggable", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const link = linkOf(target, "TCK-0001");
    expect(link.tagName).toBe("A");
    expect(link.getAttribute("href")).toBe("/TCK/t/TCK-0001");
    expect(link.getAttribute("draggable")).toBe("false");
  });

  it("plain click routes in-app; ⌘/ctrl/middle clicks are left to the browser (new tab)", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    // captureDefault reads the SPA's decision, then cancels the native
    // default itself (jsdom cannot open a new tab — TCK-4mks).
    const click = (init: MouseEventInit): boolean => captureDefault(linkOf(target, "TCK-0001"), init);
    for (const init of [{ metaKey: true }, { ctrlKey: true }, { button: 1 }]) {
      expect(click(init), JSON.stringify(init)).toBe(false); // the native default runs
      expect(location.pathname).toBe("/TCK/board"); // the SPA did not navigate
    }
    expect(target.querySelectorAll(".card.picked")).toHaveLength(0); // ⌘/ctrl never select now
    expect(click({})).toBe(true);
    // TCK-0111: a plain click peeks (in-app, no route change).
    expect(location.pathname).toBe("/TCK/board");
    expect(location.search).toBe("?peek=TCK-0001");
  });

  it("a completed drag swallows its click: no navigation after a drop", async () => {
    const target = mountBoard();
    const card = await cardIn(target, "TCK-0001");
    const realFromPoint = document.elementFromPoint;
    document.elementFromPoint = () => null; // jsdom has no hit testing: the drop lands nowhere
    try {
      const pointer = (type: string, x: number, y: number): Event => {
        const event = new MouseEvent(type, { bubbles: true, button: 0, clientX: x, clientY: y });
        Object.defineProperty(event, "pointerType", { value: "mouse" });
        return event;
      };
      linkOf(target, "TCK-0001").dispatchEvent(pointer("pointerdown", 10, 10));
      window.dispatchEvent(pointer("pointermove", 40, 40)); // past the 5px threshold
      flushSync();
      expect(card.classList.contains("drag-ghost")).toBe(true);
      window.dispatchEvent(pointer("pointerup", 40, 40));
      flushSync();
      const click = new MouseEvent("click", { bubbles: true, cancelable: true });
      linkOf(target, "TCK-0001").dispatchEvent(click);
      flushSync();
      expect(click.defaultPrevented).toBe(true); // the link's native navigation too
      expect(location.pathname).toBe("/TCK/board");
      expect(patches()).toEqual([]); // dropped nowhere: nothing moved
    } finally {
      document.elementFromPoint = realFromPoint;
    }
  });

  it("h/l step the cursor across non-empty columns, same row clamped; edges stay", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0003");
    // idea/backlog are empty; todo = [0001, 0002], doing = [0003].
    press("l");
    expect(cursorId(target)).toBe("TCK-0001"); // no cursor: first card of the first non-empty column
    press("l");
    expect(cursorId(target)).toBe("TCK-0003");
    press("l");
    expect(cursorId(target)).toBe("TCK-0003"); // the right edge: stay
    press("h");
    expect(cursorId(target)).toBe("TCK-0001");
    press("j");
    expect(cursorId(target)).toBe("TCK-0002");
    press("l");
    expect(cursorId(target)).toBe("TCK-0003"); // row 1 clamps to doing's only card
    // Typing targets win: h in the find field moves nothing.
    press("h", {}, target.querySelector('[data-testid="filter-text"]') as HTMLElement);
    expect(cursorId(target)).toBe("TCK-0003");
  });

  it("c opens the composer: backlog by default, the cursor's open column when one rests there", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0003");
    press("c");
    const status = () =>
      (target.querySelector('[data-testid="composer-status"]') as HTMLSelectElement | null)?.value ?? null;
    await until(() => expect(status()).toBe("backlog"));
    (target.querySelector('[data-testid="composer-cancel"]') as HTMLElement).click();
    flushSync();
    expect(target.querySelector('[data-testid="ticket-composer"]')).toBeNull();

    press("l");
    press("l"); // cursor on TCK-0003 (doing)
    press("c");
    await until(() => expect(status()).toBe("doing"));
    (target.querySelector('[data-testid="composer-cancel"]') as HTMLElement).click();
    flushSync();

    // Modified or typed c is not the key (⌘C copies; typing types).
    press("c", { metaKey: true });
    press("c", {}, target.querySelector('[data-testid="filter-text"]') as HTMLElement);
    expect(target.querySelector('[data-testid="ticket-composer"]')).toBeNull();
  });

  it("per-column + (open columns only) presets the status; the composer inherits the theme filter", async () => {
    navigate("/TCK?theme=web-ui");
    const target = mountBoard();
    await cardIn(target, "TCK-0002");
    const plus = [...target.querySelectorAll('[data-testid="column-new"]')];
    expect(plus.map((button) => button.closest("[data-status]")?.getAttribute("data-status"))).toEqual([
      "idea",
      "backlog",
      "todo",
      "doing",
    ]);
    (target.querySelector('[data-status="backlog"] [data-testid="column-new"]') as HTMLElement).click();
    const theme = (await settled(() =>
      target.querySelector('[data-testid="composer-theme"] option[value="web-ui"]')
        ? target.querySelector('[data-testid="composer-theme"]')
        : null,
    )) as HTMLSelectElement;
    expect(theme.value).toBe("web-ui");
    expect((target.querySelector('[data-testid="composer-status"]') as HTMLSelectElement).value).toBe("backlog");

    const title = target.querySelector('[data-testid="composer-title"]') as HTMLInputElement;
    title.value = "Lane-born";
    title.dispatchEvent(new Event("input", { bubbles: true }));
    title.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await until(() => expect(target.querySelector('[data-testid="ticket-composer"]')).toBeNull());
    expect(creates()).toEqual([{ title: "Lane-born", status: "backlog", theme: "web-ui" }]);
    // The new ticket matches the theme filter: the filter survives the create.
    expect(location.search).toBe("?theme=web-ui");
  });

  it("a new ticket keeps Ready on; one under a parent that is not shown takes only Ready off (TCK-p3gf)", async () => {
    async function create(target: HTMLElement): Promise<void> {
      press("c");
      const title = (await settled(() => target.querySelector('[data-testid="composer-title"]'))) as HTMLInputElement;
      title.value = "Fresh";
      title.dispatchEvent(new Event("input", { bubbles: true }));
      title.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      await until(() => expect(target.querySelector('[data-testid="ticket-composer"]')).toBeNull());
    }
    navigate("/TCK?ready=1");
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    await create(target);
    expect(location.search).toBe("?ready=1");
    views.setShared("parent", "TCK-0099");
    await until(() => expect(listCalls().at(-1)).toContain("parent=TCK-0099"));
    await create(target);
    expect(creates().at(-1)?.parent).toBe("TCK-0099");
    expect(location.search).toBe("?parent=TCK-0099");
  });

  it("menu Move to top / bottom PATCH the rank verbs; closed cards offer neither", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0002");
    expect(idsIn(target, "todo")).toEqual(["TCK-0001", "TCK-0002"]);
    await openMenu(target, "TCK-0002");
    menuItem(target, "card-menu-top")?.click();
    flushSync();
    expect(idsIn(target, "todo")).toEqual(["TCK-0002", "TCK-0001"]); // optimistic, before the PATCH lands
    await until(() => expect(patches()).toHaveLength(1));
    expect(patches()[0]).toEqual({ id: "TCK-0002", body: JSON.stringify({ position: "top" }) });

    await until(() => expect(target.querySelector('[data-testid="card-menu"]')).toBeNull());
    await openMenu(target, "TCK-0001");
    menuItem(target, "card-menu-bottom")?.click();
    flushSync();
    expect(idsIn(target, "todo").at(-1)).toBe("TCK-0001");
    await until(() => expect(patches()).toHaveLength(2));
    expect(patches()[1]).toEqual({ id: "TCK-0001", body: JSON.stringify({ position: "bottom" }) });

    // Closed columns carry no rank: no top/bottom verbs there.
    await until(() => expect(target.querySelector('[data-testid="card-menu"]')).toBeNull());
    (target.querySelector('[data-testid="closed-toggle"]') as HTMLElement).click();
    await openMenu(target, "TCK-0004");
    expect(menuItem(target, "card-menu-move")).not.toBeNull();
    expect(menuItem(target, "card-menu-top")).toBeNull();
    expect(menuItem(target, "card-menu-bottom")).toBeNull();
  });

  it("menu Set theme PATCHes the theme (current one disabled); Copy brief copies the brief", async () => {
    const writes: string[] = [];
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText: async (text: string) => void writes.push(text) } });
    const target = mountBoard();
    await openMenu(target, "TCK-0002"); // theme web-ui
    menuItem(target, "card-menu-theme")?.click();
    await settled(() => target.querySelector('[data-testid="card-menu-theme-option"]'));
    const options = [...target.querySelectorAll('[data-testid="card-menu-theme-option"]')];
    expect(options.map((option) => option.textContent?.trim())).toEqual(["No theme", "Web UI", "Storage"]);
    expect(options[1]?.hasAttribute("data-disabled")).toBe(true); // the current theme
    (options[2] as HTMLElement).click();
    await until(() => expect(patches()).toEqual([{ id: "TCK-0002", body: JSON.stringify({ theme: "storage" }) }]));

    await until(() => expect(target.querySelector('[data-testid="card-menu"]')).toBeNull());
    await openMenu(target, "TCK-0001");
    menuItem(target, "card-menu-brief")?.click();
    await until(() => expect(writes).toEqual(["# brief for TCK-0001"]));
  });

  it("menu Delete confirms, soft-deletes, and the toast's Undo restores", async () => {
    const answers: boolean[] = [false, true];
    const asked: string[] = [];
    vi.stubGlobal("confirm", (message: string) => {
      asked.push(message);
      return answers.shift() ?? false;
    });
    const target = mountBoard();
    await openMenu(target, "TCK-0002");
    const remove = menuItem(target, "card-menu-delete") as HTMLElement;
    expect(remove.hasAttribute("data-danger")).toBe(true);
    remove.click(); // declined
    await until(() => expect(asked).toHaveLength(1));
    expect(asked[0]).toContain("Delete TCK-0002");
    expect(deletes()).toEqual([]);
    expect(target.querySelector('[data-id="TCK-0002"]')).not.toBeNull();

    await until(() => expect(target.querySelector('[data-testid="card-menu"]')).toBeNull());
    await openMenu(target, "TCK-0002");
    (menuItem(target, "card-menu-delete") as HTMLElement).click(); // confirmed
    await until(() => expect(deletes()).toEqual(["TCK-0002"]));
    const toast = (await settled(() =>
      [...target.querySelectorAll('[data-testid="board-toast"]')].find((entry) =>
        entry.textContent?.includes("deleted TCK-0002"),
      ),
    )) as HTMLElement;
    (toast.querySelector("button") as HTMLElement).click();
    await until(() => expect(restores()).toEqual(["TCK-0002"]));
  });

  it("toolbar: one row of controls, an active-filter count, Clear keeps the group lens", async () => {
    navigate("/TCK?theme=web-ui&q=smu&group=theme");
    const target = mountBoard();
    await cardIn(target, "TCK-0002");
    const bar = target.querySelector('[data-testid="view-filters"]') as HTMLElement;
    // No caption labels above the controls any more — accessible names instead.
    expect(bar.querySelectorAll("label")).toHaveLength(0);
    expect(
      [...bar.querySelectorAll("input, select")].map((control) => control.getAttribute("aria-label")),
    ).toEqual(["Find", "Theme", "Release", "Group"]);
    // Two filters (theme + text); the group lens is a view, not a filter.
    expect(target.querySelector('[data-testid="filter-count"]')?.textContent?.trim()).toBe("2 filters");
    (target.querySelector('[data-testid="filter-clear"]') as HTMLElement).click();
    await until(() => {
      expect(location.search).toBe("?group=theme");
      expect(target.querySelector('[data-testid="filter-count"]')).toBeNull();
      expect(target.querySelector('[data-testid="filter-clear"]')).toBeNull();
    });
  });

  it("grouped by theme, cards drop their theme chip (the header names it)", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0002");
    expect(target.querySelector('[data-id="TCK-0002"] [data-testid="theme-chip"]')).not.toBeNull();
    const select = target.querySelector('[data-testid="group-select"]') as HTMLSelectElement;
    select.value = "theme";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    await until(() => expect(target.querySelector('[data-group="web-ui"]')).not.toBeNull());
    expect(target.querySelectorAll('[data-testid="theme-chip"]')).toHaveLength(0);
  });

  it("layout: empty lanes are marked + hinted; the closed rail sits in the lane row (a done drop target)", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const idea = target.querySelector('[data-status="idea"]') as HTMLElement;
    expect(idea.classList.contains("empty")).toBe(true);
    expect(idea.querySelector('[data-testid="column-empty"]')?.textContent?.trim()).toBe("Empty");
    expect(target.querySelector('[data-status="todo"]')?.classList.contains("empty")).toBe(false);

    const rail = target.querySelector('[data-testid="closed-toggle"]') as HTMLElement;
    const row = idea.closest(".columns");
    expect(rail.closest(".columns")).toBe(row); // beside the open lanes, not a section below
    expect(rail.getAttribute("data-drop")).toBe("done"); // collapsed: drop to close
    rail.click();
    await settled(() => target.querySelector('[data-status="done"]'));
    expect(target.querySelector('[data-status="done"]')?.closest(".columns")).toBe(row);
    expect(rail.hasAttribute("data-drop")).toBe(false); // expanded: the columns are the targets
  });
});

describe("board list view (TCK-0110 / TCK-0112)", () => {
  // jsdom has no scrollIntoView (the cursor's scroll effect calls it).
  const realScroll = Element.prototype.scrollIntoView;
  beforeEach(() => {
    Element.prototype.scrollIntoView = () => {};
  });
  afterEach(() => {
    Element.prototype.scrollIntoView = realScroll;
  });

  const press = (key: string): void => {
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
    flushSync();
  };

  it("a folded lane persists per project and h/l skip it", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    (target.querySelector('[data-status="todo"] [data-testid="lane-collapse"]') as HTMLElement).click();
    flushSync();
    expect(target.querySelector('[data-testid="lane-rail"][data-status="todo"]')?.textContent).toContain("todo (2)");
    expect(target.querySelector('[data-id="TCK-0001"]')).toBeNull();
    expect(JSON.parse(localStorage.getItem("ticket.spa.board.TCK.collapsedLanes") ?? "[]")).toEqual(["todo"]);
    press("j"); // the folded lane is out of the cursor's reach
    expect(target.querySelector(".card.selected")?.getAttribute("data-id")).toBe("TCK-0003");
  });

  it("List renders status sections of rows, persists, folds closed by default, walks top to bottom", async () => {
    navigate("/TCK/list");
    const target = mountBoard("TCK", "list");
    await cardIn(target, "TCK-0001");
    expect(localStorage.getItem("ticket.spa.board.TCK.view")).toBe('"list"');
    const list = target.querySelector('[data-testid="board-list"]') as HTMLElement;
    expect(list).not.toBeNull();
    expect(target.querySelector(".columns")).toBeNull();
    const sections = [...list.querySelectorAll('[data-testid="list-group"]')].map((el) => el.getAttribute("data-status"));
    expect(sections).toEqual(["doing", "todo", "backlog", "idea", "done", "canceled"]); // most active first
    expect(list.querySelectorAll(".card.row")).toHaveLength(3); // done/canceled start folded
    expect(list.querySelector('[data-status="todo"] [data-id="TCK-0002"]')).not.toBeNull();

    // j walks the rows in list order — doing's TCK-0003 first (no lanes
    // to step across: h/l idle).
    press("j");
    expect(target.querySelector(".card.selected")?.getAttribute("data-id")).toBe("TCK-0003");
    press("j");
    press("j");
    expect(target.querySelector(".card.selected")?.getAttribute("data-id")).toBe("TCK-0002");
    press("l");
    expect(target.querySelector(".card.selected")?.getAttribute("data-id")).toBe("TCK-0002");

    // Unfolding done adds its rows and the walk reaches them.
    const head = list.querySelector('[data-status="done"] [data-testid="list-group-head"]') as HTMLElement;
    expect(head.getAttribute("aria-expanded")).toBe("false");
    head.click();
    flushSync();
    expect(list.querySelector('[data-id="TCK-0004"]')).not.toBeNull();
    press("j");
    expect(target.querySelector(".card.selected")?.getAttribute("data-id")).toBe("TCK-0004");

    // The project's bare URL opens it again (TCK-jg75).
    navigate("/TCK");
    expect(location.pathname).toBe("/TCK/list");
  });
});

describe("drags on the board and in the list (TCK-veh6)", () => {
  const realFromPoint = document.elementFromPoint;
  const realScrollIntoView = Element.prototype.scrollIntoView;
  let under: Element | null = null;

  beforeEach(() => {
    under = null;
    Element.prototype.scrollIntoView = () => {};
    // jsdom has no hit testing: the test says what is under the pointer.
    document.elementFromPoint = () => under;
  });

  afterEach(() => {
    document.elementFromPoint = realFromPoint;
    Element.prototype.scrollIntoView = realScrollIntoView;
  });

  function pointer(type: string, x: number, y: number, pointerType = "mouse"): Event {
    const event = new MouseEvent(type, { bubbles: true, button: 0, clientX: x, clientY: y });
    Object.defineProperty(event, "pointerType", { value: pointerType });
    return event;
  }

  function press(key: string): KeyboardEvent {
    const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
    document.body.dispatchEvent(event);
    flushSync();
    return event;
  }

  function cardOf(target: HTMLElement, id: string): HTMLElement {
    return target.querySelector(`[data-testid="ticket-card"][data-id="${id}"]`) as HTMLElement;
  }

  function linkOf(target: HTMLElement, id: string): HTMLAnchorElement {
    return cardOf(target, id).querySelector('[data-testid="card-open"]') as HTMLAnchorElement;
  }

  function idsIn(target: HTMLElement, status: string): (string | null)[] {
    return [...sectionOf(target, status).querySelectorAll('[data-testid="ticket-card"]')].map((card) =>
      card.getAttribute("data-id"),
    );
  }

  /** The section or lane of `status`. */
  function sectionOf(target: HTMLElement, status: string): HTMLElement {
    return target.querySelector(
      `[data-testid="board-column"][data-status="${status}"], [data-testid="list-group"][data-status="${status}"]`,
    ) as HTMLElement;
  }

  /** Press on `id` and cross the threshold. Rows report a zero-size box in
   * jsdom: y 0 is the top half, anything below it the bottom half. */
  function pickUp(target: HTMLElement, id: string): void {
    cardOf(target, id).dispatchEvent(pointer("pointerdown", 10, 10));
    window.dispatchEvent(pointer("pointermove", 40, 40));
    flushSync();
  }

  function over(el: Element | null, half: "top" | "bottom" = "top"): void {
    under = el;
    window.dispatchEvent(pointer("pointermove", 40, half === "top" ? 0 : 40));
    flushSync();
  }

  function drop(): void {
    window.dispatchEvent(pointer("pointerup", 40, 0));
    flushSync();
  }

  const ghosts = (): number => document.querySelectorAll("[data-drag-ghost]").length;
  const bodies = () => patches().map(({ id, body }) => ({ id, ...(JSON.parse(body) as object) }));

  /** Every request has been made once a later one came back. */
  async function nothingSent(): Promise<void> {
    await fetch("/api/health");
    flushSync();
    expect(patches()).toEqual([]);
  }

  async function open(view: "board" | "list", closed = false): Promise<HTMLElement> {
    const target = mountBoard("TCK", view);
    await cardIn(target, "TCK-0003");
    if (closed) {
      const toggle = view === "list" ? '[data-status="done"] [data-testid="list-group-head"]' : '[data-testid="closed-toggle"]';
      (target.querySelector(toggle) as HTMLElement).click();
      await cardIn(target, "TCK-0004");
    }
    return target;
  }

  for (const view of ["board", "list"] as const) {
    it(`${view}: Escape cancels the drag and nothing else: the selection and the peek stay`, async () => {
      const target = await open(view);
      press("j");
      press("x");
      press("x");
      expect(target.querySelectorAll(".card.picked")).toHaveLength(2);
      const url = () => location.pathname + location.search;

      pickUp(target, "TCK-0001");
      over(sectionOf(target, "doing"));
      expect(ghosts()).toBe(1);
      const heard = vi.fn();
      document.body.addEventListener("keydown", heard);
      press("Escape");
      document.body.removeEventListener("keydown", heard);
      expect(heard).not.toHaveBeenCalled(); // no field's, no panel's
      expect(ghosts()).toBe(0);
      expect(target.querySelectorAll(".card.picked")).toHaveLength(2);
      drop();

      press(" ");
      await until(() => expect(target.querySelector('[data-testid="peek"]')).not.toBeNull());
      const peeked = url();
      pickUp(target, "TCK-0001");
      over(sectionOf(target, "doing"));
      press("Escape");
      expect(ghosts()).toBe(0);
      drop();
      expect(target.querySelector('[data-testid="peek"]')).not.toBeNull();
      expect(url()).toBe(peeked);
      await nothingSent();
      // No drag any more: Escape closes the peek again.
      press("Escape");
      await until(() => expect(target.querySelector('[data-testid="peek"]')).toBeNull());
    });

    it(`${view}: a closed status takes no position`, async () => {
      const target = await open(view, true);
      pickUp(target, "TCK-0001");
      over(cardOf(target, "TCK-0004")); // on a closed card
      drop();
      await until(() => expect(bodies()).toEqual([{ id: "TCK-0001", status: "done", expect_revision: "r1" }]));
      expect(columnOf(target, "TCK-0001")).toBe("done");
    });

    it(`${view}: a drop inside the same closed status sends nothing`, async () => {
      const target = await open(view, true);
      pickUp(target, "TCK-0004");
      over(sectionOf(target, "done"));
      drop();
      await nothingSent();
    });
  }

  it("list: the row keeps its slot, dimmed; one copy follows the pointer", async () => {
    const target = await open("list");
    const row = cardOf(target, "TCK-0001");
    pickUp(target, "TCK-0001");
    expect(row.isConnected).toBe(true);
    expect(row.classList.contains("dragging")).toBe(true);
    expect(row.classList.contains("drag-ghost")).toBe(false);
    expect(row.style.cssText).toBe("");
    expect(ghosts()).toBe(1);
    const ghost = document.querySelector("[data-drag-ghost]") as HTMLElement;
    expect(ghost.parentElement).toBe(document.body);
    expect(ghost.hasAttribute("inert")).toBe(true);
    expect(ghost.getAttribute("aria-hidden")).toBe("true");
    expect(ghost.style.position).toBe("fixed");
    expect(ghost.textContent).toContain("Foundation");
    // No second match for a locator, no duplicate id.
    expect(ghost.matches("[data-testid], [data-id]")).toBe(false);
    expect(ghost.querySelectorAll("[data-testid], [data-id], [id], button")).toHaveLength(0);
    expect(document.querySelectorAll('[data-id="TCK-0001"]')).toHaveLength(1);
    over(sectionOf(target, "doing").querySelector('[data-testid="list-group-head"]'));
    drop();
    expect(ghosts()).toBe(0);
    expect(document.querySelector(".dragging, .drop-before, .drop-after, .lhead.drop-target")).toBeNull();
  });

  it("list: the line and the section's header say where it lands; the drop sends that place", async () => {
    const target = await open("list");
    const head = (status: string) => sectionOf(target, status).querySelector(".lhead") as HTMLElement;
    pickUp(target, "TCK-0003"); // doing
    over(cardOf(target, "TCK-0002"), "top");
    expect(cardOf(target, "TCK-0002").classList.contains("drop-before")).toBe(true);
    expect(head("todo").classList.contains("drop-target")).toBe(true);
    over(cardOf(target, "TCK-0001"), "bottom"); // the same slot
    expect(cardOf(target, "TCK-0002").classList.contains("drop-before")).toBe(true);
    over(cardOf(target, "TCK-0002"), "bottom");
    expect(target.querySelector(".drop-before")).toBeNull();
    expect(cardOf(target, "TCK-0002").classList.contains("drop-after")).toBe(true);
    over(head("done"));
    expect(target.querySelector(".drop-before, .drop-after")).toBeNull();
    expect(head("todo").classList.contains("drop-target")).toBe(false);
    expect(head("done").classList.contains("drop-target")).toBe(true);
    over(null);
    expect(target.querySelector(".lhead.drop-target")).toBeNull();

    over(cardOf(target, "TCK-0002"), "bottom");
    drop();
    expect(idsIn(target, "todo")).toEqual(["TCK-0001", "TCK-0002", "TCK-0003"]); // optimistic
    await until(() =>
      expect(bodies()).toEqual([
        { id: "TCK-0003", status: "todo", position: { after: "TCK-0002" }, expect_revision: "r1" },
      ]),
    );
    await until(() => expect(target.querySelector('[data-testid="board-toast"]')?.textContent).toContain("Undo"));
  });

  it("list: a sort sends the place alone; a slot that is its own sends nothing", async () => {
    const target = await open("list");
    pickUp(target, "TCK-0001");
    over(cardOf(target, "TCK-0002"), "top");
    expect(target.querySelector(".drop-before, .drop-after, .lhead.drop-target")).toBeNull();
    drop();
    pickUp(target, "TCK-0002");
    over(cardOf(target, "TCK-0001"), "bottom");
    drop();
    pickUp(target, "TCK-0002");
    over(cardOf(target, "TCK-0002"), "bottom");
    drop();
    await nothingSent();
    pickUp(target, "TCK-0002");
    over(cardOf(target, "TCK-0001"), "top");
    drop();
    expect(idsIn(target, "todo")).toEqual(["TCK-0002", "TCK-0001"]);
    await until(() => expect(bodies()).toEqual([{ id: "TCK-0002", position: { before: "TCK-0001" } }]));
  });

  it("list: a drop on a row opens nothing", async () => {
    const target = await open("list");
    pickUp(target, "TCK-0001");
    over(cardOf(target, "TCK-0001"));
    drop();
    const click = new MouseEvent("click", { bubbles: true, cancelable: true });
    linkOf(target, "TCK-0001").dispatchEvent(click);
    flushSync();
    expect(click.defaultPrevented).toBe(true);
    expect(target.querySelector('[data-testid="peek"]')).toBeNull();
    expect(location.search).toBe("");
  });

  it("list: a cancelled pointer ends the drag, and the next click is a click", async () => {
    const target = await open("list");
    pickUp(target, "TCK-0001");
    over(sectionOf(target, "doing").querySelector(".lhead"));
    window.dispatchEvent(pointer("pointercancel", 40, 0));
    flushSync();
    expect(ghosts()).toBe(0);
    await nothingSent();
    await new Promise((done) => setTimeout(done, 0)); // the drop's own click would be over
    linkOf(target, "TCK-0001").dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    await until(() => expect(location.search).toBe("?peek=TCK-0001"));
  });

  it("list: a touch never drags", async () => {
    const target = await open("list");
    cardOf(target, "TCK-0001").dispatchEvent(pointer("pointerdown", 10, 10, "touch"));
    window.dispatchEvent(pointer("pointermove", 40, 40, "touch"));
    flushSync();
    expect(ghosts()).toBe(0);
  });

  it("list: leaving mid-drag leaves nothing behind: no copy, no frame, no key", async () => {
    const target = await open("list");
    const asked = vi.spyOn(window, "requestAnimationFrame");
    const stopped = vi.spyOn(window, "cancelAnimationFrame");
    pickUp(target, "TCK-0001");
    over(sectionOf(target, "doing").querySelector(".lhead"));
    await vi.waitFor(() => expect(asked.mock.calls.length).toBeGreaterThan(1)); // it runs
    unmountBoard();
    expect(ghosts()).toBe(0);
    expect(stopped).toHaveBeenCalledWith(asked.mock.results.at(-1)!.value);
    expect(press("Escape").defaultPrevented).toBe(false);
    drop();
    asked.mockRestore();
    stopped.mockRestore();

    // Between the press and the threshold: it never becomes a drag.
    const again = await open("list");
    cardOf(again, "TCK-0001").dispatchEvent(pointer("pointerdown", 10, 10));
    unmountBoard();
    window.dispatchEvent(pointer("pointermove", 40, 40));
    expect(ghosts()).toBe(0);
    drop();
    await nothingSent();
  });

  it("list: a refetch mid-drag aims again, against the ticket's status by then", async () => {
    const target = await open("list");
    pickUp(target, "TCK-0001"); // todo
    over(sectionOf(target, "doing").querySelector(".lhead"));
    expect(cardOf(target, "TCK-0003").classList.contains("drop-before")).toBe(true);
    // An agent starts it: doing is its own section now, it the last row.
    api.tasks = api.tasks.map((row) =>
      row.id === "TCK-0001" ? { ...row, status: "doing", card_rank: "z" } : row.id === "TCK-0003" ? { ...row, card_rank: "a" } : row,
    );
    invalidate("/api/tasks");
    await until(() => expect(columnOf(target, "TCK-0001")).toBe("doing"));
    expect(cardOf(target, "TCK-0001").classList.contains("dragging")).toBe(true);
    expect(ghosts()).toBe(1);
    drop();
    expect(ghosts()).toBe(0);
    await until(() => expect(bodies()).toEqual([{ id: "TCK-0001", position: { before: "TCK-0003" } }]));
  });

  it("list: the row under the pointer goes away: the drop appends; the dragged one: nothing", async () => {
    const target = await open("list");
    pickUp(target, "TCK-0003"); // doing
    over(cardOf(target, "TCK-0002"), "top");
    expect(target.querySelectorAll(".drop-before")).toHaveLength(1);
    const gone = cardOf(target, "TCK-0002");
    under = sectionOf(target, "todo"); // what the browser hits without it; the pointer rests
    api.tasks = api.tasks.filter((row) => row.id !== "TCK-0002");
    invalidate("/api/tasks");
    await until(() => expect(gone.isConnected).toBe(false));
    expect(target.querySelector(".drop-before, .drop-after")).toBeNull();
    expect(sectionOf(target, "todo").querySelector(".lhead.drop-target")).not.toBeNull();
    drop();
    await until(() => expect(bodies()).toEqual([{ id: "TCK-0003", status: "todo", expect_revision: "r1" }]));

    pickUp(target, "TCK-0001");
    over(sectionOf(target, "done").querySelector(".lhead"));
    api.tasks = api.tasks.filter((row) => row.id !== "TCK-0001");
    invalidate("/api/tasks");
    await until(() => expect(cardOf(target, "TCK-0001")).toBeNull());
    expect(target.querySelector(".lhead.drop-target")).toBeNull();
    drop();
    expect(ghosts()).toBe(0);
    await fetch("/api/health");
    expect(patches()).toHaveLength(1);
  });

  it("list: a failed PATCH snaps the row back with the error", async () => {
    const target = await open("list");
    patchMode = "invalid";
    pickUp(target, "TCK-0001");
    over(cardOf(target, "TCK-0003"), "top");
    drop();
    expect(columnOf(target, "TCK-0001")).toBe("doing");
    await until(() => expect(columnOf(target, "TCK-0001")).toBe("todo"));
    await until(() => expect(target.querySelector('[data-testid="board-toast"]')?.textContent).toContain("invalid status"));
  });

  it("list: a picked row moves alone", async () => {
    const target = await open("list");
    press("j");
    press("j");
    press("x");
    press("x");
    expect([...target.querySelectorAll(".card.picked")].map((el) => el.getAttribute("data-id"))).toEqual(["TCK-0001", "TCK-0002"]);
    pickUp(target, "TCK-0001");
    over(sectionOf(target, "idea").querySelector(".lempty"));
    drop();
    await until(() => expect(bodies()).toEqual([{ id: "TCK-0001", status: "idea", expect_revision: "r1" }]));
    expect(columnOf(target, "TCK-0002")).toBe("todo");
  });
});
