// RelationsPanel (TCK-0025) over jsdom: the three lists render, the "+ add"
// picker searches /api/tasks (both status groups + q) and adds via POST,
// the cycle warning renders VERBATIM (the TCK-0007 bytes from data.cycle),
// remove issues the DELETE with the list's kind spelling, and API errors
// surface inline. The host refresh hook (onChanged) is the TCK-0028 reuse
// contract — asserted, not assumed.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import RelationsPanel from "../src/components/RelationsPanel.svelte";
import { flushSync } from "svelte";
import { jsonResponse, mountInto, ok } from "./helpers.ts";
import type { Ticket } from "../src/api/types.ts";

function ticketRow(id: string, title: string, status = "todo"): Ticket {
  return {
    id,
    num: Number(id.split("-")[1]),
    title,
    status,
    theme: null,
    release: null,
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

// The show payload's link shape: PLAIN ID ARRAYS (the {id,title} rows are
// a CLI-view-only shape — the panel resolves titles itself).
const LINKS = {
  blocks: [],
  blocked_by: ["TCK-0004"],
  related: ["TCK-0003"],
};

let changed = 0;
const mutations: Array<{ method: string; path: string; body: string }> = [];
let addMode: "ok" | "cycle" | "duplicate" = "ok";

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = new URL(String(input), "http://spa.local");
  const path = url.pathname;
  const method = init?.method ?? "GET";
  if (path === "/api/tasks") {
    // The picker fetches both status groups; q filters titles server-side.
    const group = url.searchParams.getAll("status")[0];
    const q = (url.searchParams.get("q") ?? "").toLowerCase();
    const pool = [
      ticketRow("TCK-0002", "Editor surface"),
      ticketRow("TCK-0003", "Serve loop"),
      ticketRow("TCK-0005", "Closed thing", "done"),
    ];
    const rows = pool.filter(
      (row) =>
        (group === "closed") === (row.status === "done") &&
        (!q || row.title.toLowerCase().includes(q)),
    );
    return Promise.resolve(ok({ rows, total: rows.length, shown: rows.length, truncated: false, limit: 50 }));
  }
  // Title resolution: one taskShow per linked id (panel-side).
  const show = /^\/api\/tasks\/(TCK-\d+)$/.exec(path);
  if (show && method === "GET") {
    const row =
      show[1] === "TCK-0003"
        ? ticketRow("TCK-0003", "Serve loop")
        : show[1] === "TCK-0004"
          ? ticketRow("TCK-0004", "Registry hardening")
          : null;
    if (row) {
      return Promise.resolve(
        ok({
          ticket: row,
          links: { blocks: [], blocked_by: [], related: [] },
          open_comments: 0,
          open_questions: 0,
          open_question_ids: [],
          open_comment_ids: [],
          comments: [],
          deleted: false,
        }),
      );
    }
  }
  if (path === "/api/tasks/TCK-0001/links" && (method === "POST" || method === "DELETE")) {
    mutations.push({ method, path, body: String(init?.body) });
    if (method === "POST" && addMode === "duplicate") {
      return Promise.resolve(
        jsonResponse(
          { ok: false, error: { code: "conflict", message: "duplicate link: TCK-0001 blocks TCK-0002 already exists", details: null } },
          409,
        ),
      );
    }
    if (method === "POST" && addMode === "cycle") {
      return Promise.resolve(
        ok({
          action: "added",
          from: "TCK-0001",
          kind: "blocks",
          to: "TCK-0002",
          cycle: ["TCK-0001", "TCK-0002", "TCK-0001"],
        }),
      );
    }
    return Promise.resolve(ok({ action: "removed", from: "TCK-0001", kind: "related", to: "TCK-0003" }));
  }
  return Promise.resolve(ok({ unexpected: path }));
}

async function waitFor(predicate: () => void): Promise<void> {
  await vi.waitFor(
    () => {
      flushSync();
      predicate();
    },
    { timeout: 2000 },
  );
}

beforeEach(() => {
  vi.stubGlobal("fetch", vi.fn(apiFetch));
  changed = 0;
  mutations.length = 0;
  addMode = "ok";
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("RelationsPanel", () => {
  it("renders the three lists; chips carry the resolved titles", async () => {
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: LINKS,
      onChanged: () => (changed += 1),
    });
    expect(target.querySelector('[data-testid="relations-blocked_by"]')).toBeTruthy();
    expect(target.querySelector('[data-testid="relations-related"]')).toBeTruthy();
    const chip = target.querySelector('[data-testid="relations-chip"][data-id="TCK-0003"]');
    expect(chip?.textContent).toContain("TCK-0003"); // id up front…
    await waitFor(() => {
      // …title once the panel's taskShow resolution lands.
      const resolved = target.querySelector('[data-testid="relations-chip"][data-id="TCK-0003"]');
      if (!resolved?.textContent?.includes("Serve loop")) throw new Error("title not resolved");
    });
    expect(target.querySelector('[data-testid="cycle-warning"]')).toBeNull();
  });

  it("add via the picker POSTs {kind,other} and renders the cycle warning VERBATIM", async () => {
    addMode = "cycle";
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: LINKS,
      onChanged: () => (changed += 1),
    });
    target.querySelector<HTMLButtonElement>('[data-testid="relations-add"]')!.click();
    await waitFor(() => {
      const results = [
        ...target.querySelectorAll('[data-testid="relations-picker-result"]'),
      ];
      if (results.length === 0) throw new Error("no results yet");
    });
    // Self and already-linked ids render but are DISABLED (title explains).
    const enabled = (id: string): boolean => {
      const button = target.querySelector(
        `[data-testid="relations-picker-result"][data-id="${id}"]`,
      );
      return button !== null && !button.hasAttribute("disabled");
    };
    expect(enabled("TCK-0002")).toBe(true);
    expect(enabled("TCK-0005")).toBe(true); // closed tickets are candidates too
    expect(enabled("TCK-0001")).toBe(false); // self
    expect(enabled("TCK-0003")).toBe(false); // already related
    expect(enabled("TCK-0004")).toBe(false); // already blocked-by

    target
      .querySelector<HTMLButtonElement>('[data-testid="relations-picker-result"][data-id="TCK-0002"]')!
      .click();
    // Wait on the END state (the warning), not the fetch dispatch — the
    // mutation log fills synchronously inside the mocked fetch.
    await waitFor(() => {
      if (!target.querySelector('[data-testid="cycle-warning"]')) throw new Error("no warning yet");
    });
    expect(mutations).toEqual([
      { method: "POST", path: "/api/tasks/TCK-0001/links", body: JSON.stringify({ kind: "blocks", other: "TCK-0002" }) },
    ]);
    expect(target.querySelector('[data-testid="cycle-warning"]')?.textContent).toBe(
      "⚠ blocks cycle detected: TCK-0001 → TCK-0002 → TCK-0001",
    );
    expect(changed).toBe(1); // the host refresh hook fired
  });

  it("remove issues the DELETE with the list's kind spelling and refreshes the host", async () => {
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: LINKS,
      onChanged: () => (changed += 1),
    });
    target
      .querySelector<HTMLButtonElement>('[data-testid="relations-remove"][data-id="TCK-0003"]')!
      .click();
    await waitFor(() => {
      if (changed !== 1) throw new Error("onChanged not fired yet");
    });
    expect(mutations).toEqual([
      {
        method: "DELETE",
        path: "/api/tasks/TCK-0001/links",
        body: JSON.stringify({ kind: "related", other: "TCK-0003" }),
      },
    ]);
  });

  it("API errors render inline with the server's message", async () => {
    addMode = "duplicate";
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: LINKS,
      onChanged: () => (changed += 1),
    });
    target.querySelector<HTMLButtonElement>('[data-testid="relations-add"]')!.click();
    await waitFor(() => {
      if (target.querySelectorAll('[data-testid="relations-picker-result"]').length === 0)
        throw new Error("no results yet");
    });
    target
      .querySelector<HTMLButtonElement>('[data-testid="relations-picker-result"][data-id="TCK-0002"]')!
      .click();
    await waitFor(() => {
      const error = target.querySelector('[data-testid="links-error"]');
      if (!error) throw new Error("no error yet");
      expect(error.textContent).toContain("duplicate link");
    });
    expect(changed).toBe(0);
  });

  it("an id-shaped needle probes the exact id (task show) beyond title matches", async () => {
    const showCalls: string[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
        const url = new URL(String(input), "http://spa.local");
        if (url.pathname === "/api/tasks/TCK-0042") {
          showCalls.push(url.pathname);
          return Promise.resolve(ok({ ticket: ticketRow("TCK-0042", "Needle not in title") }));
        }
        return apiFetch(input, init);
      }),
    );
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: { blocks: [], blocked_by: [], related: [] },
      onChanged: () => undefined,
    });
    target.querySelector<HTMLButtonElement>('[data-testid="relations-add"]')!.click();
    flushSync(); // the picker renders synchronously after the click
    const search = target.querySelector<HTMLInputElement>('[data-testid="relations-picker-search"]')!;
    search.value = "TCK-0042";
    search.dispatchEvent(new Event("input", { bubbles: true }));
    await waitFor(() => {
      const hit = target.querySelector('[data-testid="relations-picker-result"][data-id="TCK-0042"]');
      if (!hit) throw new Error("exact-id probe result not rendered");
      expect(showCalls).toEqual(["/api/tasks/TCK-0042"]);
    });
  });
});
