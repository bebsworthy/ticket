// Advice (todo without a spec, TCK-ma7j; open blockers, TCK-8aa8): the pure
// half of lib/advice.ts, and the board wiring over jsdom against a fake
// server that answers a move into todo or doing the way the real one does
// (`data.warnings` gains an advice object).

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ConflictError, request } from "../src/api/envelope.ts";
import type { Ticket } from "../src/api/types.ts";
import { ProjectFeed } from "../src/events/feed.svelte.ts";
import {
  blockedLine,
  blockerAction,
  lacksSpec,
  noSpecLine,
  openBlockers,
  specEditHref,
  todoWithoutSpec,
  warningTexts,
} from "../src/lib/advice.ts";
import { hintTexts } from "../src/lib/parents.ts";
import TicketViews from "../src/routes/TicketViews.svelte";
import { invalidate, resetQueries } from "../src/state/queries.svelte.ts";
import { apiUrl, jsonResponse, mountInto, navigate, ok } from "./helpers.ts";

const advice = (id: string) => ({ kind: "todo_without_spec", message: `${id} is in todo …`, data: { id } });
const started = (id: string, ...blockers: (string | [string, string])[]) => ({
  id,
  blockers: blockers.map((entry) => {
    const [blocker, via] = typeof entry === "string" ? [entry, null] : entry;
    return { kind: "blocked", blocker, via };
  }),
});

describe("data.warnings (strings and advice objects)", () => {
  const hint = { parent: "TCK-1", parent_status: "todo", suggested_status: "doing", kind: "match", open_children: [] };
  const data = { warnings: ["drift", advice("TCK-2"), "note: parent"], parent_hints: [hint] };

  it("splits the two kinds of entry", () => {
    expect(warningTexts(data)).toEqual(["drift", "note: parent"]);
    expect(todoWithoutSpec(data)).toEqual(["TCK-2"]);
    expect(hintTexts(data)).toEqual(["note: parent"]);
    expect(todoWithoutSpec({ warnings: [{ kind: "other", message: "m", data: { id: "X" } }] })).toEqual([]);
    const blocked = { warnings: ["drift", { kind: "open_blockers", message: "m", data: started("TCK-2", "TCK-9") }] };
    expect(openBlockers(blocked)).toEqual([started("TCK-2", "TCK-9")]);
    expect(todoWithoutSpec(blocked)).toEqual([]);
    expect(openBlockers(data)).toEqual([]);
    for (const none of [null, undefined, {}, { warnings: [] }]) {
      expect(todoWithoutSpec(none)).toEqual([]);
      expect(openBlockers(none)).toEqual([]);
    }
  });

  it("the 409 channel carries the strings only", async () => {
    navigate("/TCK");
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(jsonResponse({ ok: true, data }, 409))));
    const error = (await request("PATCH", "/api/tasks/TCK-2").catch((e: unknown) => e)) as ConflictError;
    expect(error).toBeInstanceOf(ConflictError);
    expect(error.message).toBe("needs attention: drift; note: parent");
    vi.unstubAllGlobals();
  });
});

it("words, links and the badge rule", () => {
  expect(noSpecLine(["TCK-2"])).toBe("No spec yet. Todo means ready to implement.");
  expect(noSpecLine(["TCK-2"], true)).toBe("TCK-2 has no spec. Todo means ready to implement.");
  expect(noSpecLine(["TCK-2", "TCK-3"], true)).toBe("2 have no spec. Todo means ready to implement.");
  expect(specEditHref("MY-PROJ-7k2m")).toBe("/MY-PROJ/t/MY-PROJ-7k2m?tab=spec&edit=1");
  expect(lacksSpec({ status: "todo", spec_blank: true })).toBe(true);
  expect(lacksSpec({ status: "todo", spec_blank: false })).toBe(false);
  expect(lacksSpec({ status: "backlog", spec_blank: true })).toBe(false);
  expect(lacksSpec({ status: "todo" })).toBe(false);
});

it("the words and the action of open blockers", () => {
  const one = started("TCK-2", "TCK-8");
  const several = started("TCK-3", "TCK-8", ["TCK-9", "TCK-1"]);
  expect(blockedLine([one])).toBe("Blocked by TCK-8.");
  expect(blockedLine([one], true)).toBe("TCK-2 is blocked by TCK-8.");
  expect(blockedLine([several])).toBe("Blocked by TCK-8, TCK-9 (via TCK-1).");
  expect(blockedLine([started("TCK-2", "A", "B", "C", "D", "E")])).toBe("Blocked by A, B, C and 2 more.");
  expect(blockedLine([one, several], true)).toBe("2 have open blockers.");
  expect(blockerAction([])).toBeNull();
  expect(blockerAction([one, started("TCK-4", "TCK-8")])).toEqual({ label: "Open blocker", id: "TCK-8" });
  expect(blockerAction([several])).toEqual({ label: "Open TCK-8", id: "TCK-8" });
});

// --- the board ------------------------------------------------------------------------

const IDS = ["TCK-0001", "TCK-0002", "TCK-0003"];
let statusById: Record<string, string> = {};
let specById: Record<string, string> = {};
let blockersById: Record<string, string[]> = {};
let patches: Array<{ id: string; status: string }> = [];

const row = (id: string): Ticket => ({
  id,
  num: Number(id.split("-")[1]),
  title: `Card ${id.slice(-1)}`,
  status: statusById[id]!,
  theme: null,
  release: null,
  card_rank: null,
  created_at: "2026-08-24T18:00:00Z",
  modified_at: "2026-08-24T18:00:00Z",
  closed_at: null,
  status_changed_at: "2026-08-24T18:00:00Z",
  desc_hash: "d",
  spec_hash: "s",
  revision: "r1",
  description: "",
  spec: specById[id] ?? "",
  deleted_at: null,
});

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const { pathname, searchParams } = apiUrl(input);
  if (pathname === "/api/events") {
    return Promise.resolve(new Response("", { status: 200, headers: { "content-type": "text/event-stream" } }));
  }
  if (pathname === "/api/themes") return Promise.resolve(ok([]));
  if (pathname === "/api/tasks") {
    const closed = searchParams.getAll("status")[0] === "closed";
    const rows = IDS.filter((id) => closed === ["done", "canceled"].includes(statusById[id]!)).map((id) => ({
      ...row(id),
      spec_blank: !specById[id],
    }));
    return Promise.resolve(ok({ rows, total: rows.length, shown: rows.length, truncated: false, limit: 50 }));
  }
  const id = /^\/api\/tasks\/(TCK-\d+)$/.exec(pathname)?.[1];
  if (id && init?.method === "PATCH") {
    const { status } = JSON.parse(String(init.body)) as { status: string };
    patches.push({ id, status });
    const entered = status === "todo" && statusById[id] !== "todo" && !specById[id];
    const blockers = status === "doing" && statusById[id] !== "doing" ? (blockersById[id] ?? []) : [];
    const warnings = [
      ...(entered ? [advice(id)] : []),
      ...(blockers.length > 0 ? [{ kind: "open_blockers", message: "m", data: started(id, ...blockers) }] : []),
    ];
    statusById[id] = status;
    return Promise.resolve(ok({ ticket: row(id), changed: { status }, ...(warnings.length > 0 ? { warnings } : {}) }));
  }
  if (id) return new Promise(() => {}); // the peek's ticket: opening is all this suite checks
  return Promise.resolve(ok(pathname.endsWith("/comments") || pathname.endsWith("/questions") ? [] : {}));
}

describe("the board", () => {
  let target: HTMLElement;
  let cleanup: () => void;

  beforeEach(async () => {
    statusById = { "TCK-0001": "backlog", "TCK-0002": "backlog", "TCK-0003": "doing" };
    specById = {};
    blockersById = {};
    patches = [];
    localStorage.clear();
    resetQueries();
    navigate("/TCK");
    vi.stubGlobal("fetch", vi.fn(apiFetch));
    Element.prototype.scrollIntoView = () => {};
    const harness = mountInto(TicketViews, { code: "TCK", view: "board", feed: new ProjectFeed() });
    ({ target, destroy: cleanup } = harness);
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  async function until<T>(probe: () => T | null | undefined | false): Promise<T> {
    let out: T | null | undefined | false = null;
    await vi.waitFor(
      () => {
        flushSync();
        out = probe();
        if (!out) throw new Error("waiting");
      },
      { timeout: 2000 },
    );
    return out as T;
  }

  const card = (id: string) => target.querySelector<HTMLElement>(`[data-testid="ticket-card"][data-id="${id}"]`);
  const badge = (id: string) => card(id)?.querySelector('[data-testid="card-no-spec"]') ?? null;
  const toastWith = (text: string) =>
    until(() =>
      [...target.querySelectorAll<HTMLElement>('[data-testid="board-toast"]')].find((t) => t.textContent?.includes(text)),
    );
  const labels = (toast: HTMLElement) => [...toast.querySelectorAll("button")].map((b) => b.textContent);
  const click = (root: HTMLElement, testid: string) =>
    root.querySelector<HTMLElement>(`[data-testid="${testid}"]`)!.click();

  async function menuMove(id: string, status: string): Promise<void> {
    await until(() => card(id));
    click(card(id)!, "card-menu-button");
    flushSync();
    (await until(() => target.querySelector<HTMLElement>('[data-testid="card-menu-move"]'))).click();
    flushSync();
    (
      await until(() =>
        target.querySelector<HTMLElement>(`[data-testid="card-menu-status"][data-status="${status}"]`),
      )
    ).click();
    flushSync();
  }

  it("a move into todo without a spec offers the spec and the way back; the card wears the badge", async () => {
    await menuMove("TCK-0001", "todo");
    const toast = await toastWith("TCK-0001 → todo");
    expect(toast.textContent).toContain("No spec yet. Todo means ready to implement.");
    expect(labels(toast)).toEqual(["Write spec", "Move to backlog", "Add reason"]);
    await until(() => badge("TCK-0001"));
    expect(badge("TCK-0002")).toBeNull();

    click(toast, "toast-park");
    await until(() => patches.some((p) => p.status === "backlog"));
    expect(patches).toEqual([
      { id: "TCK-0001", status: "todo" },
      { id: "TCK-0001", status: "backlog" },
    ]);
    await until(() => !badge("TCK-0001"));
  });

  it("Undo stays when the ticket did not come from backlog", async () => {
    await menuMove("TCK-0003", "todo");
    expect(labels(await toastWith("TCK-0003 → todo"))).toEqual(["Undo", "Write spec", "Move to backlog", "Add reason"]);
  });

  it("Write spec opens the ticket's spec in the editor", async () => {
    await menuMove("TCK-0001", "todo");
    click(await toastWith("TCK-0001 → todo"), "toast-write-spec");
    await until(() => location.pathname === "/TCK/t/TCK-0001");
    expect(location.search).toBe("?tab=spec&edit=1");
  });

  it("a ticket with a spec moves in silence", async () => {
    specById["TCK-0001"] = "# Spec\n\nDo it.";
    await invalidate("/api/tasks");
    await menuMove("TCK-0001", "todo");
    const toast = await toastWith("TCK-0001 → todo");
    expect(toast.textContent).not.toContain("spec");
    expect(labels(toast)).toEqual(["Undo"]);
    expect(badge("TCK-0001")).toBeNull();
  });

  it("a bulk move says it once and parks them together", async () => {
    await until(() => card("TCK-0002"));
    const key = (name: string) => {
      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true }));
      flushSync();
    };
    for (const name of ["j", "x", "x", "3"]) key(name);
    const toast = await toastWith("moved 2 → todo");
    expect(toast.textContent).toContain("2 have no spec. Todo means ready to implement.");
    expect(labels(toast)).toEqual(["Undo", "Move 2 to backlog"]);
    click(toast, "toast-park");
    await until(() => patches.filter((p) => p.status === "backlog").length === 2);
  });

  it("starting a blocked ticket names its blocker and opens it in the peek", async () => {
    blockersById["TCK-0001"] = ["TCK-0002"];
    await menuMove("TCK-0001", "doing");
    const toast = await toastWith("TCK-0001 → doing");
    expect(toast.textContent).toContain("Blocked by TCK-0002.");
    expect(labels(toast)).toEqual(["Undo", "Open blocker", "Add reason"]);
    click(toast, "toast-open-blocker");
    await until(() => new URLSearchParams(location.search).get("peek") === "TCK-0002");
  });

  it("starting a ticket nothing blocks moves in silence", async () => {
    await menuMove("TCK-0001", "doing");
    expect(labels(await toastWith("TCK-0001 → doing"))).toEqual(["Undo"]);
  });

  it("a bulk start counts the blocked ones", async () => {
    blockersById = { "TCK-0001": ["TCK-0003"], "TCK-0002": ["TCK-0003"] };
    await until(() => card("TCK-0002"));
    for (const name of ["j", "x", "x", "4"]) {
      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true }));
      flushSync();
    }
    const toast = await toastWith("moved 2 → doing");
    expect(toast.textContent).toContain("2 have open blockers.");
    expect(labels(toast)).toEqual(["Undo", "Open blocker"]);
  });
});
