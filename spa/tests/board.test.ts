// The interactive board (TCK-0024) over jsdom: badges from per-card
// `task show` fetches, the closed-group collapse + localStorage toggle,
// the kebab menu's keyboard move path, the optimistic move machine
// (persist / 422 rollback + toast / 409 conflict commands), and the
// filter row's URL sync (TCK-0051: sort joined the URL — deep links,
// lenient params, clear-preserves-sort). Pointer DnD itself is e2e-only
// (real hit testing); here the menu exercises the same moveTicket core.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Board from "../src/routes/Board.svelte";
import { resetQueries } from "../src/state/queries.svelte.ts";
import type { Ticket } from "../src/api/types.ts";
import { ageOf } from "../src/lib/questions.ts";
import { jsonResponse, mountInto, navigate, ok } from "./helpers.ts";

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

/** Per-ticket badge facts (open questions + blocked_by). */
const BADGES: Record<string, { open_questions: number; blocked_by: string[] }> = {
  "TCK-0001": { open_questions: 2, blocked_by: [] },
  "TCK-0002": { open_questions: 0, blocked_by: ["TCK-0003"] },
  "TCK-0003": { open_questions: 0, blocked_by: [] },
  "TCK-0004": { open_questions: 0, blocked_by: [] },
  "TCK-0005": { open_questions: 0, blocked_by: [] },
};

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
const patches: Array<{ id: string; body: string }> = [];
const listCalls: string[] = [];
// Force the list responses into a truncated window ({total, shown} rows
// kept) — the >50/group shape the truncation hints render for.
let listWindow: { total: number; shown: number } | null = null;
// Swap the served rows for a per-test fixture (the priority-chip test
// mounts a board with one urgent card).
let listOverride: Ticket[] | null = null;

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
    const q = url.searchParams.get("q");
    const source = (listOverride ?? [...OPEN, ...CLOSED]).filter(
      (ticket) =>
        (group === "closed") === (ticket.status === "done" || ticket.status === "canceled"),
    );
    const rows = q
      ? source.filter((ticket) => !q || ticket.title.toLowerCase().includes(q.toLowerCase()))
      : source;
    if (listWindow) {
      const shown = Math.min(listWindow.shown, rows.length);
      return Promise.resolve(
        ok({ rows: rows.slice(0, shown), total: listWindow.total, shown, truncated: true, limit: 50 }),
      );
    }
    return Promise.resolve(ok({ rows, total: rows.length, shown: rows.length, truncated: false, limit: 50 }));
  }
  const patchMatch = /^\/api\/tasks\/(TCK-\d+)$/.exec(path);
  if (patchMatch && init?.method === "PATCH") {
    const id = patchMatch[1] as string;
    const body = String(init.body);
    patches.push({ id, body });
    if (patchMode === "invalid") {
      return Promise.resolve(
        jsonResponse(
          { ok: false, error: { code: "invalid", message: "invalid status \"later\": must be one of idea|backlog|todo|doing|done|canceled", details: null } },
          422,
        ),
      );
    }
    if (patchMode === "conflict") {
      return Promise.resolve(jsonResponse(SEEDED_409, 409));
    }
    const status = (JSON.parse(body) as { status: string }).status;
    const moved = [...OPEN, ...CLOSED].find((ticket) => ticket.id === id);
    const ticket = moved ? { ...moved, status } : null;
    return Promise.resolve(ok({ ticket, changed: { status } }));
  }
  const showMatch = /^\/api\/tasks\/(TCK-\d+)$/.exec(path);
  if (showMatch) {
    const id = showMatch[1] as string;
    const ticket = [...OPEN, ...CLOSED].find((row_) => row_.id === id);
    const badge = BADGES[id] ?? { open_questions: 0, blocked_by: [] };
    return Promise.resolve(
      ok({
        ticket,
        links: {
          id,
          blocks: [],
          blocked_by: badge.blocked_by.map((other) => ({ id: other, title: other })),
          related: [],
        },
        open_comments: 0,
        open_questions: badge.open_questions,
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
  patches.length = 0;
  listCalls.length = 0;
  listWindow = null;
  listOverride = null;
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

  it("priority chip (TCK-0050): a set priority wears a titled word chip", async () => {
    listOverride = [{ ...row("TCK-0001", "todo", "Urgent foundation", null, 3), priority: "urgent" }];
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const chip = target.querySelector('[data-id="TCK-0001"] [data-testid="priority-chip"]');
    expect(chip?.textContent).toBe("urgent");
    expect(chip?.getAttribute("title")).toBe("priority: urgent");
  });

  it("priority chip (TCK-0050): `none` renders nothing", async () => {
    const target = mountBoard(); // the fixture pins every row to priority "none"
    await cardIn(target, "TCK-0001");
    expect(target.querySelectorAll('[data-testid="priority-chip"]')).toHaveLength(0);
  });

  it("closed group: collapsed by default, toggle persists in localStorage across remounts", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    expect(target.querySelector('[data-testid="closed-toggle"]')?.textContent).toContain("closed (2)");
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
    expect(patches).toEqual([
      { id: "TCK-0001", body: JSON.stringify({ status: "doing" }) },
    ]);
    // A move to the card's CURRENT status is a no-op: the menu item is
    // disabled and the machine refuses the redundant PATCH.
    await menuMove(target, "TCK-0001", "doing").catch(() => undefined);
    expect(patches).toHaveLength(1);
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
    expect(patches).toEqual([]); // Escape moved nothing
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
    expect(patches).toEqual([]); // navigation only — nothing moved
  });

  it("truncated group lists render a shown/total hint; untruncated render none", async () => {
    listWindow = { total: 58, shown: 2 };
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const hint = (await settled(() => target.querySelector('[data-testid="open-truncation"]'))) as HTMLElement;
    expect(hint.textContent).toContain("showing 2 of 58");
    expect(hint.textContent).toContain("narrow the filters");
    expect(target.querySelector('[data-testid="closed-truncation"]')?.textContent).toContain("showing 2 of 58");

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
    expect(listCalls.filter((search) => search.includes("status=open")).length).toBeGreaterThan(1);
  });

  it("text filter: 2 chars filters client-side; 3 chars goes server-side with q=", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const listFetchesBefore = listCalls.length;

    const input = target.querySelector('[data-testid="filter-text"]') as HTMLInputElement;
    input.value = "sm";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await settled(() => target.querySelector('[data-id="TCK-0002"]'));
    await until(() => {
      expect(target.querySelector('[data-id="TCK-0001"]')).toBeNull(); // client substring
    });
    expect(listCalls.length).toBe(listFetchesBefore); // no new fetch: same cache key

    input.value = "smu";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await settled(() => target.querySelector('[data-id="TCK-0002"]'));
    await until(() => {
      expect(target.querySelector('[data-id="TCK-0001"]')).toBeNull();
    });
    expect(listCalls.some((search) => search.includes("q=smu"))).toBe(true);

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
    expect(listCalls.some((search) => search.includes("theme=web-ui"))).toBe(true);
    expect(location.search).toBe("?theme=web-ui");
  });

  // --- TCK-0051: sort in the URL, deep links, lenient params -------------

  it("deep link: the FIRST list fetches carry the URL's filters (no unfiltered fetch first)", async () => {
    navigate("/TCK?theme=web-ui&release=3&q=smu");
    const target = mountBoard();
    await cardIn(target, "TCK-0002"); // the only q=smu match the mock serves
    // Filters were seeded before the queries ran: exactly the two group
    // fetches, both born filtered.
    expect(listCalls.length).toBe(2);
    for (const search of listCalls) {
      expect(search).toContain("theme=web-ui");
      expect(search).toContain("release=3");
      expect(search).toContain("q=smu");
    }
    // Mount restores, never rewrites: the URL stays as navigated.
    expect(location.search).toBe("?theme=web-ui&release=3&q=smu");
  });

  it("sort select: URL carries ?sort=created, drops it back at priority; localStorage still written", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const fetches = listCalls.length; // sort is view-only: it must not refetch
    const select = target.querySelector('[data-testid="sort-select"]') as HTMLSelectElement;

    select.value = "created";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    expect(location.search).toBe("?sort=created");
    expect(localStorage.getItem("ticket.spa.board.TCK.sort")).toBe("created");
    expect(listCalls.length).toBe(fetches);

    select.value = "priority";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    expect(location.search).toBe(""); // absence IS the default
    expect(localStorage.getItem("ticket.spa.board.TCK.sort")).toBe("priority");
  });

  it("sort seed precedence: a canonical URL sort wins; absence defers to localStorage", async () => {
    localStorage.setItem("ticket.spa.board.TCK.sort", "created");
    let target = mountBoard();
    await cardIn(target, "TCK-0001");
    let select = target.querySelector('[data-testid="sort-select"]') as HTMLSelectElement;
    expect(select.value).toBe("created"); // localStorage chain (no URL param)
    cleanup?.();
    cleanup = null;

    localStorage.clear();
    navigate("/TCK?sort=created");
    target = mountBoard();
    await cardIn(target, "TCK-0001");
    select = target.querySelector('[data-testid="sort-select"]') as HTMLSelectElement;
    expect(select.value).toBe("created"); // the URL wins over empty storage
  });

  it("clear strips theme/release/q but keeps a non-default sort in the URL", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const theme = target.querySelector('[data-testid="filter-theme"]') as HTMLSelectElement;
    theme.value = "web-ui";
    theme.dispatchEvent(new Event("change", { bubbles: true }));
    await until(() => {
      expect(location.search).toBe("?theme=web-ui");
    });
    const select = target.querySelector('[data-testid="sort-select"]') as HTMLSelectElement;
    select.value = "created";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    expect(location.search).toBe("?theme=web-ui&sort=created");

    (target.querySelector('[data-testid="filter-clear"]') as HTMLElement).click();
    await until(() => {
      expect(location.search).toBe("?sort=created"); // sort is a view preference, not a filter
      expect(target.querySelector('[data-testid="filter-clear"]')).toBeNull(); // nothing active
    });
  });

  it("invalid params mount leniently: unfiltered board, default sort, URL untouched", async () => {
    navigate("/TCK?release=abc&sort=bogus");
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    await until(() => {
      // release -> null (all releases), sort -> the default.
      expect(target.querySelector('[data-id="TCK-0002"]')).not.toBeNull();
      expect((target.querySelector('[data-testid="sort-select"]') as HTMLSelectElement).value).toBe(
        "priority",
      );
    });
    // The lenient parse never rewrites the URL on mount.
    expect(location.search).toBe("?release=abc&sort=bogus");
  });

  it("release options read R-labeled over numeric values (TCK-0054)", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001"); // fixture releases: 3 (open) + 2 (closed)
    const select = target.querySelector('[data-testid="filter-release"]') as HTMLSelectElement;
    const options = [...select.querySelectorAll("option")];
    expect(options.map((option) => option.textContent)).toEqual(["all", "R3", "R2"]);
    expect(options.map((option) => option.value)).toEqual(["", "3", "2"]); // wire value stays numeric
  });

  it("the filtered-empty chip says release R2, not the bare number (TCK-0054)", async () => {
    listOverride = []; // every card filtered out → the filtered-empty state
    navigate("/TCK?release=2");
    const target = mountBoard();
    const headline = (await settled(() => target.querySelector('[data-testid="board-empty-text"]'))) as HTMLElement;
    expect(headline.textContent).toContain("release R2");
  });

  it("find placeholder is human, with a kbd / hint that yields to typing (TCK-0054)", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const input = target.querySelector('[data-testid="filter-text"]') as HTMLInputElement;
    expect(input.getAttribute("placeholder")).toBe("Filter titles…");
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
  it("card age: the relative age renders muted with the absolute timestamp on the title", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const age = target.querySelector('[data-id="TCK-0001"] [data-testid="card-age"]') as HTMLElement;
    expect(age.getAttribute("title")).toBe("2026-08-24T18:00:00Z");
    expect(age.textContent).toBe(ageOf("2026-08-24T18:00:00Z")); // same m/h/d rule as the inbox
    expect(target.querySelectorAll('[data-testid="card-age"]')).toHaveLength(3); // every mounted card (closed is collapsed)
  });

  it("group select: toggling rides the URL (?group=theme), absence is the default, no refetch", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const select = target.querySelector('[data-testid="group-select"]') as HTMLSelectElement;
    expect(select.value).toBe("none");
    const fetches = listCalls.length; // a view lens — toggling must not rebuild queries

    select.value = "theme";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    expect(location.search).toBe("?group=theme");
    expect(listCalls.length).toBe(fetches);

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
    expect(sections[1]?.querySelector(".gname")?.textContent).toBe("no theme");
    // Render order follows the groups: themed TCK-0002 above ungrouped
    // TCK-0001 despite the num order — the flat list is the concat.
    const ids = [...todo.querySelectorAll('[data-testid="ticket-card"]')].map((el) => el.getAttribute("data-id"));
    expect(ids).toEqual(["TCK-0002", "TCK-0001"]);
    // The column count chip still reads the flat list.
    expect(todo.querySelector("h2 .count")?.textContent).toBe("2");
  });

  it("group=release: descending groups, no-release tail labelled", async () => {
    navigate("/TCK?group=release");
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const todo = target.querySelector('[data-status="todo"]') as HTMLElement;
    expect([...todo.querySelectorAll("[data-group]")].map((g) => g.getAttribute("data-group"))).toEqual(["3", ""]);
    expect(todo.querySelector('[data-group=""] .gname')?.textContent).toBe("no release");
    expect(todo.querySelector('[data-group="3"] .gname')?.textContent).toBe("R3");
    const doing = target.querySelector('[data-status="doing"]') as HTMLElement;
    expect([...doing.querySelectorAll("[data-group]")].map((g) => g.getAttribute("data-group"))).toEqual(["3"]);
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
      expect(listCalls.length).toBe(2); // exactly the two group fetches, lens-free
    });
    for (const search of listCalls) {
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
      expect(patches).toEqual([
        { id: "TCK-0001", body: JSON.stringify({ status: "doing" }) },
        { id: "TCK-0002", body: JSON.stringify({ status: "doing" }) },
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
      expect(patches.slice(2)).toEqual([
        { id: "TCK-0003", body: JSON.stringify({ status: "todo" }) },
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

  it("modifier clicks select (shift range, ctrl toggle) and never open; plain click still opens", async () => {
    const target = mountBoard();
    await cardIn(target, "TCK-0001");
    const click = (id: string, init: MouseEventInit): void => {
      target
        .querySelector(`[data-id="${id}"]`)
        ?.dispatchEvent(new MouseEvent("click", { bubbles: true, ...init }));
      flushSync();
    };

    click("TCK-0003", { shiftKey: true }); // no anchor yet: the run seeds on this card
    expect(pickedIds(target)).toEqual(["TCK-0003"]);
    click("TCK-0001", { shiftKey: true }); // extends back over the walk (DOM order below)
    expect(pickedIds(target)).toEqual(["TCK-0001", "TCK-0002", "TCK-0003"]);
    click("TCK-0002", { ctrlKey: true }); // toggle OUT
    expect(pickedIds(target)).toEqual(["TCK-0001", "TCK-0003"]);
    expect(target.querySelector('[data-testid="bulk-bar"]')).not.toBeNull();

    // Plain click: the open path (detail route), the set untouched.
    click("TCK-0003", {});
    expect(pickedIds(target)).toEqual(["TCK-0001", "TCK-0003"]);
    expect(location.pathname).toBe("/TCK/t/TCK-0003");
  });
});
