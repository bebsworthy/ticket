// Parent tickets (TCK-0116) over jsdom — the UI wiring against a small
// fake server that implements the §4.4 rule for one family (TCK-0001 is
// the parent of TCK-0002 and TCK-0003; TCK-0004 stands alone):
//   - cards: the parent chip on children, the progress line on the parent,
//     the mismatch badge while status ≠ suggested_status;
//   - toasts: a hinted move toasts the hint text with Undo + the fix, the
//     fix PATCHes the parent; bulk moves append one suggestion per parent
//     and nothing when the batch closed the parent with all its children;
//   - the `?parent=` filter: fetch param, toolbar chip, count, Clear;
//   - RelationsPanel: Parent row, Children group (fold, n/m done), the
//     mismatch banner's fix, and the Parent picker kind's POST + hints.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Board from "../src/routes/Board.svelte";
import { ProjectFeed } from "../src/events/feed.svelte.ts";
import RelationsPanel from "../src/components/RelationsPanel.svelte";
import { resetQueries } from "../src/state/queries.svelte.ts";
import type { Ticket } from "../src/api/types.ts";
import { suggestedStatus } from "../src/lib/parents.ts";
import { mountInto, navigate, ok } from "./helpers.ts";

const IDS = ["TCK-0001", "TCK-0002", "TCK-0003", "TCK-0004"];
const PARENT_OF: Record<string, string> = { "TCK-0002": "TCK-0001", "TCK-0003": "TCK-0001" };

let statusById: Record<string, string> = {};
const patches: Array<{ id: string; body: Record<string, unknown> }> = [];
const listUrls: string[] = [];

function base(id: string): Ticket {
  return {
    id,
    num: Number(id.split("-")[1]),
    title: `Card ${id.slice(-1)}`,
    status: statusById[id] ?? "todo",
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
    spec: "",
    deleted_at: null,
  };
}

const open = (status: string): boolean => ["idea", "backlog", "todo", "doing"].includes(status);
const childrenOf = (id: string): string[] => IDS.filter((child) => PARENT_OF[child] === id);
const suggestionOf = (id: string): string | null =>
  suggestedStatus(childrenOf(id).map((child) => statusById[child] ?? "todo"));

function listRow(id: string): Record<string, unknown> {
  const kids = childrenOf(id);
  return {
    ...base(id),
    open_questions: 0,
    total_blockers: 0,
    open_blockers: 0,
    parent: PARENT_OF[id] ?? null,
    children_open: kids.filter((child) => open(statusById[child] ?? "todo")).length,
    children_total: kids.length,
    suggested_status: suggestionOf(id),
  };
}

/** The server's rule, narrowed to what these tests drive. */
function hintsFor(id: string, from: string, to: string): Record<string, unknown> {
  const parent = PARENT_OF[id];
  if (childrenOf(id).length > 0 && !open(to) && open(from)) {
    const openKids = childrenOf(id).filter((child) => open(statusById[child] ?? "todo"));
    if (openKids.length > 0) {
      const h = { parent: id, parent_status: to, suggested_status: suggestionOf(id), kind: "open_children", open_children: openKids };
      return { warnings: [`warning: ${id} closed with open children.\n  more`], parent_hint: h, parent_hints: [h] };
    }
  }
  if (!parent) return {};
  const parentStatus = statusById[parent] ?? "todo";
  const before = suggestedStatus(
    childrenOf(parent).map((child) => (child === id ? from : (statusById[child] ?? "todo"))),
  );
  const after = suggestionOf(parent);
  if (before === after || after === null || !open(parentStatus) || after === parentStatus) return {};
  const h = {
    parent,
    parent_status: parentStatus,
    suggested_status: after,
    kind: open(after) ? "match" : "close",
    open_children: [],
  };
  return {
    warnings: [`note: ${id} moved to ${to} — its parent ${parent} is in ${parentStatus}.`],
    parent_hint: h,
    parent_hints: [h],
  };
}

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = new URL(String(input), "http://spa.local");
  const path = url.pathname;
  const method = init?.method ?? "GET";
  if (path === "/api/events") {
    return Promise.resolve(new Response("", { status: 200, headers: { "content-type": "text/event-stream" } }));
  }
  if (path === "/api/themes") return Promise.resolve(ok([]));
  if (path === "/api/tasks" && method === "GET") {
    listUrls.push(url.search);
    const group = url.searchParams.getAll("status")[0];
    const parent = url.searchParams.get("parent");
    const rows = IDS.filter((id) => (group === "closed") === !open(statusById[id] ?? "todo"))
      .filter((id) => !parent || PARENT_OF[id] === parent)
      .map(listRow);
    return Promise.resolve(ok({ rows, total: rows.length, shown: rows.length, truncated: false, limit: 50 }));
  }
  const match = /^\/api\/tasks\/(TCK-\d+)$/.exec(path);
  if (match && method === "PATCH") {
    const id = match[1] as string;
    const body = JSON.parse(String(init?.body)) as Record<string, unknown>;
    patches.push({ id, body });
    const from = statusById[id] ?? "todo";
    let extra: Record<string, unknown> = {};
    if (typeof body.status === "string") {
      statusById[id] = body.status;
      extra = hintsFor(id, from, body.status);
    }
    return Promise.resolve(ok({ ticket: base(id), changed: body, ...extra }));
  }
  if (match) {
    const id = match[1] as string;
    const ref = (other: string) => ({ id: other, title: base(other).title, status: statusById[other] ?? "todo" });
    return Promise.resolve(
      ok({
        ticket: base(id),
        links: { blocks: [], blocked_by: [], related: [], parent: PARENT_OF[id] ?? null, children: childrenOf(id) },
        parent: PARENT_OF[id] ? ref(PARENT_OF[id]!) : null,
        children: childrenOf(id).map(ref),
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

let cleanup: (() => void) | null = null;

function mountBoard(): HTMLElement {
  const harness = mountInto(Board, { code: "TCK", feed: new ProjectFeed() });
  cleanup = harness.destroy;
  return harness.target;
}

function key(keyName: string): void {
  document.body.dispatchEvent(new KeyboardEvent("keydown", { key: keyName, bubbles: true }));
  flushSync();
}

async function until<T>(probe: () => T | null | undefined | false, what: string): Promise<T> {
  let out: T | null | undefined | false = null;
  await vi.waitFor(
    () => {
      flushSync();
      out = probe();
      if (!out) throw new Error(`waiting for ${what}`);
    },
    { timeout: 2000 },
  );
  return out as T;
}

function card(target: HTMLElement, id: string): HTMLElement | null {
  return target.querySelector(`[data-testid="ticket-card"][data-id="${id}"]`);
}

function toasts(target: HTMLElement): HTMLElement[] {
  return [...target.querySelectorAll<HTMLElement>('[data-testid="board-toast"]')];
}

async function menuMove(target: HTMLElement, id: string, status: string): Promise<void> {
  (card(target, id)!.querySelector('[data-testid="card-menu-button"]') as HTMLElement).click();
  flushSync();
  const move = await until(() => target.querySelector<HTMLElement>('[data-testid="card-menu-move"]'), "menu");
  move.click();
  flushSync();
  const option = await until(
    () => target.querySelector<HTMLElement>(`[data-testid="card-menu-status"][data-status="${status}"]`),
    "status page",
  );
  option.click();
  flushSync();
}

beforeEach(() => {
  statusById = {};
  patches.length = 0;
  listUrls.length = 0;
  localStorage.clear();
  resetQueries();
  navigate("/TCK");
  vi.stubGlobal("fetch", vi.fn(apiFetch));
  Element.prototype.scrollIntoView = () => {};
});

afterEach(() => {
  cleanup?.();
  cleanup = null;
  vi.unstubAllGlobals();
});

describe("cards (TCK-0116)", () => {
  it("children show the parent chip; the parent shows k/n progress and, on mismatch, the badge", async () => {
    statusById = { "TCK-0002": "doing", "TCK-0003": "done" };
    const target = mountBoard();
    await until(() => card(target, "TCK-0002"), "cards");
    const chip = card(target, "TCK-0002")!.querySelector('[data-testid="card-parent"]');
    expect(chip?.textContent).toContain("TCK-0001");
    expect(chip?.getAttribute("title")).toBe("Parent: TCK-0001 · Card 1");
    expect(card(target, "TCK-0004")!.querySelector('[data-testid="card-parent"]')).toBeNull();
    const progress = card(target, "TCK-0001")!.querySelector('[data-testid="card-progress"]');
    expect(progress?.textContent).toContain("1/2");
    const badge = card(target, "TCK-0001")!.querySelector('[data-testid="card-mismatch"]');
    expect(badge?.textContent).toContain("doing");
    expect(card(target, "TCK-0004")!.querySelector('[data-testid="card-progress"]')).toBeNull();
  });

  it("a parent in its suggested status shows no mismatch badge", async () => {
    statusById = { "TCK-0001": "doing", "TCK-0002": "doing" };
    const target = mountBoard();
    await until(() => card(target, "TCK-0001")?.querySelector('[data-testid="card-progress"]'), "progress");
    expect(card(target, "TCK-0001")!.querySelector('[data-testid="card-mismatch"]')).toBeNull();
  });
});

describe("hint toasts (TCK-0116)", () => {
  it("a child move toasts the hint with Undo + the fix; the fix moves the parent", async () => {
    const target = mountBoard();
    await until(() => card(target, "TCK-0002"), "cards");
    await menuMove(target, "TCK-0002", "doing");
    const toast = await until(() => toasts(target).find((t) => t.textContent?.includes("note:")), "hint toast");
    const labels = [...toast.querySelectorAll("button")].map((button) => button.textContent);
    expect(labels).toEqual(["Undo", "Move TCK-0001 to doing"]);
    (toast.querySelector('[data-testid="toast-fix"]') as HTMLElement).click();
    await until(() => patches.find((p) => p.id === "TCK-0001"), "parent patch");
    expect(patches.find((p) => p.id === "TCK-0001")!.body).toEqual({ status: "doing", expect_revision: expect.any(String) });
  });

  it("a plain move without hints keeps the one-action toast", async () => {
    const target = mountBoard();
    await until(() => card(target, "TCK-0004"), "cards");
    await menuMove(target, "TCK-0004", "doing");
    const toast = await until(() => toasts(target).find((t) => t.textContent?.includes("TCK-0004 → doing")), "toast");
    expect([...toast.querySelectorAll("button")].map((b) => b.textContent)).toEqual(["Undo"]);
  });

  it("bulk: two children of one parent → ONE suggestion on the summary toast", async () => {
    const target = mountBoard();
    await until(() => card(target, "TCK-0003"), "cards");
    key("j"); // cursor on TCK-0001
    key("j"); // TCK-0002
    key("x");
    key("x"); // TCK-0002 + TCK-0003 picked
    await until(() => target.querySelectorAll(".card.picked").length === 2, "picks");
    key("4"); // doing
    const toast = await until(() => toasts(target).find((t) => t.textContent?.includes("moved 2 → doing")), "summary");
    expect(toast.textContent).toContain("TCK-0001 is todo — its children suggest doing");
    expect([...toast.querySelectorAll("button")].map((b) => b.textContent)).toEqual([
      "Undo",
      "Move TCK-0001 to doing",
    ]);
  });

  it("bulk: the parent closed together with all its children → no suggestion", async () => {
    const target = mountBoard();
    await until(() => card(target, "TCK-0003"), "cards");
    key("j");
    key("x");
    key("x");
    key("x"); // TCK-0001..0003
    await until(() => target.querySelectorAll(".card.picked").length === 3, "picks");
    key("5"); // done
    const toast = await until(() => toasts(target).find((t) => t.textContent?.includes("moved 3 → done")), "summary");
    expect(toast.textContent).not.toContain("TCK-0001 is");
    expect(toast.querySelector('[data-testid="toast-fix"]')).toBeNull();
  });
});

describe("the parent filter (TCK-0116)", () => {
  it("?parent= rides the fetch, shows a removable chip, counts, and Clear drops it", async () => {
    navigate("/TCK?parent=TCK-0001");
    const target = mountBoard();
    await until(() => card(target, "TCK-0002"), "children");
    expect(card(target, "TCK-0004")).toBeNull();
    expect(listUrls.some((search) => search.includes("parent=TCK-0001"))).toBe(true);
    expect(target.querySelector('[data-testid="filter-parent"]')?.textContent).toContain("Children of TCK-0001");
    expect(target.querySelector('[data-testid="filter-count"]')?.textContent).toContain("1 filter");
    (target.querySelector('[data-testid="filter-clear"]') as HTMLElement).click();
    await until(() => card(target, "TCK-0004"), "all cards back");
    expect(location.search).not.toContain("parent=");
    expect(target.querySelector('[data-testid="filter-parent"]')).toBeNull();
  });

  it("the progress line filters the board to the parent's children", async () => {
    const target = mountBoard();
    const progress = await until(
      () => card(target, "TCK-0001")?.querySelector<HTMLElement>('[data-testid="card-progress"]'),
      "progress",
    );
    progress.click();
    await until(() => !card(target, "TCK-0004"), "filtered");
    expect(location.search).toContain("parent=TCK-0001");
  });
});

describe("RelationsPanel family (TCK-0116)", () => {
  const ref = (id: string, status: string) => ({ id, title: `Title ${id}`, status });

  it("Parent row + Children group (n/m done, fold after five) + the mismatch banner's fix", async () => {
    const statuses: string[] = [];
    const children = ["done", "doing", "todo", "todo", "idea", "canceled"].map((status, index) =>
      ref(`TCK-00${10 + index}`, status),
    );
    const harness = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: { blocks: [], blocked_by: [], related: [], parent: "TCK-0009", children: children.map((c) => c.id) },
      parent: ref("TCK-0009", "doing"),
      children,
      status: "todo",
      code: "TCK",
      onSetStatus: (next: string) => statuses.push(next),
    });
    cleanup = harness.destroy;
    const { target } = harness;
    expect(target.querySelector('[data-testid="relations-parent-chip"]')?.textContent).toContain("TCK-0009 · Title TCK-0009");
    expect(target.querySelector('[data-testid="relations-children-count"]')?.textContent).toBe("2/6 done");
    expect(target.querySelectorAll('[data-testid="relations-child-chip"]')).toHaveLength(5);
    (target.querySelector('[data-testid="relations-children"] [data-testid="relations-toggle"]') as HTMLElement).click();
    flushSync();
    expect(target.querySelectorAll('[data-testid="relations-child-chip"]')).toHaveLength(6);
    expect(target.querySelector('[data-testid="relations-show-children"]')?.getAttribute("href")).toBe(
      "/TCK?parent=TCK-0001",
    );
    const banner = target.querySelector('[data-testid="parent-mismatch"]');
    expect(banner?.textContent).toContain("Children suggest doing");
    (target.querySelector('[data-testid="parent-mismatch-fix"]') as HTMLElement).click();
    expect(statuses).toEqual(["doing"]);
    expect(target.querySelector('[data-testid="relations-empty"]')).toBeNull();
  });

  it("the Parent picker kind POSTs {kind: parent} on this ticket and hands hints to the host", async () => {
    const posts: unknown[] = [];
    const hinted: unknown[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
        const url = new URL(String(input), "http://spa.local");
        if (url.pathname === "/api/tasks/TCK-0002/links" && init?.method === "POST") {
          posts.push(JSON.parse(String(init.body)));
          const h = { parent: "TCK-0001", parent_status: "done", suggested_status: "todo", kind: "reopen", open_children: ["TCK-0002"] };
          return Promise.resolve(
            ok({ action: "added", from: "TCK-0002", kind: "parent", to: "TCK-0001", warnings: ["warning: …"], parent_hint: h, parent_hints: [h] }),
          );
        }
        if (url.pathname === "/api/tasks") {
          const rows = url.searchParams.get("status") === "open" ? [{ ...base("TCK-0001"), status: "done" }, base("TCK-0003")] : [];
          return Promise.resolve(ok({ rows, total: rows.length, shown: rows.length, truncated: false, limit: 50 }));
        }
        return Promise.resolve(ok({}));
      }),
    );
    const harness = mountInto(RelationsPanel, {
      id: "TCK-0002",
      links: { blocks: [], blocked_by: [], related: [], parent: null, children: ["TCK-0003"] },
      children: [ref("TCK-0003", "todo")],
      status: "todo",
      code: "TCK",
      onHints: (data: unknown) => hinted.push(data),
    });
    cleanup = harness.destroy;
    const { target } = harness;
    (target.querySelector('[data-testid="relations-add"]') as HTMLElement).click();
    flushSync();
    const kind = target.querySelector('[data-testid="relations-picker-kind"]') as HTMLSelectElement;
    kind.value = "parent";
    kind.dispatchEvent(new Event("change"));
    flushSync();
    // The own child is excluded up front.
    const childEntry = await until(
      () => target.querySelector<HTMLButtonElement>('[data-testid="relations-picker-result"][data-id="TCK-0003"]'),
      "results",
    );
    expect(childEntry.disabled).toBe(true);
    const parentEntry = target.querySelector<HTMLButtonElement>('[data-testid="relations-picker-result"][data-id="TCK-0001"]')!;
    parentEntry.click();
    await until(() => hinted.length === 1, "hints handed up");
    expect(posts).toEqual([{ kind: "parent", other: "TCK-0001" }]);
  });
});
