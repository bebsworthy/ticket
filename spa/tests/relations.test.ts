// RelationsPanel (TCK-0025, upgraded by TCK-0028) over jsdom: the three
// lists render, the "+ add" picker searches /api/tasks (both status groups
// + q) and adds via POST, PER-KIND duplicate exclusion (the store's stored-
// edge rule — cross-kind ids stay selectable, which is the cycle-closing
// add), tombstones dim/unselectable, suggestions lead the empty query,
// keyboard nav selects, the 200 ms debounce bounds the request count
// (closing cancels pending debounces and stales in-flight searches), the
// cycle warning renders VERBATIM (the server's `warning` bytes, the
// TCK-0007 text), remove issues the DELETE with the list's kind spelling,
// and API errors surface inline. The host refresh hook (onChanged) is the
// reuse contract — asserted, not assumed.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import RelationsPanel from "../src/components/RelationsPanel.svelte";
import { flushSync } from "svelte";
import { apiUrl, captureDefault, jsonResponse, mountInto, navigate, ok } from "./helpers.ts";
import type { NotReadyReason, Ticket } from "../src/api/types.ts";
import { router } from "../src/lib/router.svelte.ts";

function ticketRow(id: string, title: string, status = "todo"): Ticket {
  return {
    id,
    num: Number(id.split("-")[1]),
    title,
    status,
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

// The show payload's link shape: PLAIN ID ARRAYS (the {id,title} rows are
// a CLI-view-only shape — the panel resolves titles itself).
const LINKS = {
  blocks: [],
  blocked_by: ["TCK-0004"],
  related: ["TCK-0003"],
};

/** TCK-0093: ids the show mock answers as satisfied blockers. */
const SATISFIED: Record<string, { status: string; deleted_at: string | null }> = {
  "TCK-0020": { status: "done", deleted_at: null },
  "TCK-0021": { status: "canceled", deleted_at: null },
  "TCK-0022": { status: "todo", deleted_at: "2026-08-25T00:00:00Z" },
};

let changed = 0;
const mutations: Array<{ method: string; path: string; body: string }> = [];
let addMode: "ok" | "cycle" | "duplicate" = "ok";

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = apiUrl(input);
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
          : SATISFIED[show[1]!] // TCK-0093: closed / tombstoned blockers
            ? { ...ticketRow(show[1]!, `Resolved ${show[1]}`, SATISFIED[show[1]!]!.status), deleted_at: SATISFIED[show[1]!]!.deleted_at }
            : ticketRow(show[1]!, `Resolved ${show[1]}`); // TCK-0081: the fold test links ids beyond the named two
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
          warning: "⚠ blocks cycle detected: TCK-0001 → TCK-0002 → TCK-0001",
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
  navigate("/TCK/t/TCK-0001"); // API paths name the route's project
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

  it("the strip says what holds an open ticket back, inherited blockers too (TCK-p3gf)", async () => {
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: LINKS,
      code: "TCK",
      status: "todo",
      notReady: [
        { kind: "blocked", blocker: "TCK-0004", via: null, title: "Registry hardening" },
        { kind: "blocked", blocker: "TCK-0009", via: "TCK-0008", title: "Bridge" },
        { kind: "question", question: "q-aaaaaaa", text: "Which way?", clarify: false },
        { kind: "assigned", assignee: "agent:a" },
      ],
    });
    const strip = target.querySelector('[data-testid="relations-readiness"]')!;
    expect([...strip.children].map((part) => part.textContent?.trim())).toEqual([
      "Blocked by",
      "TCK-0004",
      "TCK-0009 via TCK-0008",
      "Waiting on you",
    ]);
    const chips = [...strip.querySelectorAll<HTMLElement>('[data-testid="readiness-blocker"]')];
    expect(chips.map((chip) => chip.title)).toEqual([
      "TCK-0004 · Registry hardening",
      "TCK-0009 · Bridge (via TCK-0008)",
    ]);
    expect(strip.querySelector('[data-testid="readiness-waiting"]')?.getAttribute("title")).toBe("q-aaaaaaa · Which way?");
    chips[1]!.click();
    expect(location.pathname).toBe("/TCK/t/TCK-0009");
  });

  it("the strip says when nothing is in the way, and stays away otherwise (TCK-p3gf)", () => {
    const strip = (props: Record<string, unknown>) => {
      const { target, destroy } = mountInto(RelationsPanel, { id: "TCK-0001", links: LINKS, status: "todo", notReady: [], ...props });
      const text = target.querySelector('[data-testid="relations-readiness"]')?.textContent?.trim() ?? null;
      destroy();
      return text;
    };
    const none = { blocks: [], blocked_by: [], related: [] };
    const held = [{ kind: "assigned", assignee: "agent:a" }];
    expect(strip({})).toBe("Ready to start");
    expect(strip({ notReady: held })).toBe("Not blocked");
    for (const props of [
      { links: none },
      { links: none, notReady: held },
      { status: "done" },
      { readonly: true },
      { notReady: undefined },
    ]) {
      expect(strip(props), JSON.stringify(props)).toBeNull();
    }
  });

  it("satisfied blockers (done/canceled/tombstoned) dim + strike; an open one stays live (TCK-0093)", async () => {
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: { blocks: [], blocked_by: ["TCK-0004", "TCK-0020", "TCK-0021", "TCK-0022"], related: [] },
      chain: ["TCK-0004", "TCK-0005"],
    });
    const chip = (id: string) =>
      target.querySelector(`[data-testid="relations-blocked_by"] [data-testid="relations-chip"][data-id="${id}"]`);
    await waitFor(() => {
      if (!chip("TCK-0022")?.hasAttribute("data-satisfied")) throw new Error("not resolved yet");
    });
    for (const id of ["TCK-0020", "TCK-0021", "TCK-0022"]) {
      expect(chip(id)?.hasAttribute("data-satisfied"), id).toBe(true);
      expect(chip(id)?.classList.contains("satisfied"), id).toBe(true);
    }
    expect(chip("TCK-0020")?.getAttribute("title")).toBe("TCK-0020 · Resolved TCK-0020 — done, no longer blocking");
    expect(chip("TCK-0022")?.getAttribute("title")).toContain("— deleted, no longer blocking");
    // The open blocker stays a live block — and so does the chain line.
    expect(chip("TCK-0004")?.hasAttribute("data-satisfied")).toBe(false);
    expect(target.querySelector('[data-testid="chain-line"]')?.hasAttribute("data-satisfied")).toBe(false);
  });

  it("a one-hop chain renders no chain line — the chip already says it (TCK-0099)", async () => {
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: { blocks: [], blocked_by: ["TCK-0004"], related: [] },
      chain: ["TCK-0004"],
    });
    await waitFor(() => {
      if (!target.querySelector('[data-testid="relations-chip"][data-id="TCK-0004"]')) throw new Error("no chip");
    });
    expect(target.querySelector('[data-testid="chain-line"]')).toBeNull();
  });

  it("a one-hop chain with no direct chips renders no blocked-by group at all (TCK-0099)", async () => {
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: { blocks: ["TCK-0002"], blocked_by: [], related: [] },
      chain: ["TCK-0003"],
    });
    await waitFor(() => {
      if (!target.querySelector('[data-testid="relations-blocks"]')) throw new Error("not rendered");
    });
    expect(target.querySelector('[data-testid="relations-blocked_by"]')).toBeNull();
  });

  it("the chain line dims when every direct blocker is satisfied (TCK-0093)", async () => {
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: { blocks: [], blocked_by: ["TCK-0020"], related: [] },
      chain: ["TCK-0020", "TCK-0021"],
    });
    await waitFor(() => {
      if (!target.querySelector('[data-testid="chain-line"]')?.hasAttribute("data-satisfied")) {
        throw new Error("chain not dimmed yet");
      }
    });
    // The topology still reads verbatim — only the styling says "history".
    expect(target.querySelector('[data-testid="chain-line"]')?.textContent?.trim()).toBe(
      "blocked by TCK-0020 ← TCK-0021",
    );
  });

  it("satisfaction is a blocked-by notion: a done ticket in blocks/related renders plain (TCK-0093)", async () => {
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: { blocks: ["TCK-0020"], blocked_by: [], related: ["TCK-0021"] },
    });
    await waitFor(() => {
      const resolved = target.querySelector('[data-testid="relations-chip"][data-id="TCK-0021"]');
      if (!resolved?.textContent?.includes("Resolved")) throw new Error("not resolved yet");
    });
    expect(target.querySelectorAll("[data-satisfied]")).toHaveLength(0);
  });

  it("folds long lists: five chips lead, `show all N` reveals, `show less` refolds (TCK-0081)", async () => {
    const eight = [
      "TCK-0003",
      "TCK-0004",
      "TCK-0005",
      "TCK-0006",
      "TCK-0007",
      "TCK-0008",
      "TCK-0009",
      "TCK-0010",
    ];
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: { blocks: [], blocked_by: [], related: eight },
    });
    const group = () => target.querySelector<HTMLElement>('[data-testid="relations-related"]')!;
    await waitFor(() => {
      if (group().querySelectorAll('[data-testid="relations-chip"]').length !== 5) {
        throw new Error("cap not applied");
      }
    });
    expect(group().querySelector('[data-testid="relations-toggle"]')?.textContent).toBe("Show all 8");
    expect(group().querySelector('[data-testid="relations-chip"][data-id="TCK-0010"]')).toBeNull();
    target.querySelector<HTMLButtonElement>('[data-testid="relations-toggle"]')!.click();
    flushSync();
    expect(group().querySelectorAll('[data-testid="relations-chip"]').length).toBe(8);
    expect(group().querySelector('[data-testid="relations-toggle"]')?.textContent).toBe("Show less");
    expect(group().querySelector('[data-testid="relations-chip"][data-id="TCK-0010"]')).toBeTruthy();
    target.querySelector<HTMLButtonElement>('[data-testid="relations-toggle"]')!.click();
    flushSync();
    expect(group().querySelectorAll('[data-testid="relations-chip"]').length).toBe(5);
    // The heading count reports the FULL length either way.
    expect(group().querySelector("h4")?.textContent).toContain("8");
  });

  it("chips navigate palette-style when the host passes the project code (TCK-0081)", async () => {
    navigate("/TCK/t/TCK-0001");
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: LINKS,
      code: "TCK",
    });
    // A short list grows no toggle.
    expect(target.querySelector('[data-testid="relations-toggle"]')).toBeNull();
    target.querySelector<HTMLAnchorElement>('[data-testid="relations-chip"][data-id="TCK-0003"]')!.click();
    flushSync();
    expect(router.route).toEqual({ name: "detail", code: "TCK", id: "TCK-0003" });
  });

  const EVERY_CHIP = {
    id: "TCK-0001",
    links: LINKS,
    parent: { id: "TCK-0007", title: "The parent", status: "doing" },
    children: [{ id: "TCK-0010", title: "A child", status: "done" }],
    status: "todo",
    notReady: [{ kind: "blocked", blocker: "TCK-0004", title: "Registry hardening" }] as NotReadyReason[],
  };

  it("every chip is a link: a plain click is the router's, the rest the browser's (TCK-hr1p)", () => {
    const { target, destroy } = mountInto(RelationsPanel, { ...EVERY_CHIP, code: "TCK" });
    const chips = [...target.querySelectorAll<HTMLAnchorElement>(".chip")];
    expect(new Set(chips.map((chip) => chip.dataset.testid))).toEqual(
      new Set(["readiness-blocker", "relations-parent-chip", "relations-child-chip", "relations-chip"]),
    );
    expect(chips.filter((chip) => chip.dataset.testid === "relations-chip")).toHaveLength(
      LINKS.blocks.length + LINKS.blocked_by.length + LINKS.related.length,
    );
    for (const chip of chips) {
      const id = chip.dataset.id!;
      navigate("/TCK/t/TCK-0001");
      expect(chip.tagName).toBe("A");
      expect(chip.getAttribute("href")).toBe(`/TCK/t/${id}`);
      expect(chip.draggable).toBe(false);
      for (const modified of [{ metaKey: true }, { ctrlKey: true }, { shiftKey: true }, { altKey: true }, { button: 1 }]) {
        expect(captureDefault(chip, modified), id).toBe(false);
      }
      expect(location.pathname).toBe("/TCK/t/TCK-0001");
      expect(captureDefault(chip)).toBe(true);
      expect(router.route).toEqual({ name: "detail", code: "TCK", id });
    }
    destroy();
  });

  it("chips without a host code render inert (the shared-component contract)", async () => {
    navigate("/TCK/t/TCK-0001");
    const { target, destroy } = mountInto(RelationsPanel, EVERY_CHIP);
    const chips = [...target.querySelectorAll<HTMLAnchorElement>(".chip")];
    expect(chips.length).toBeGreaterThan(4);
    for (const chip of chips) {
      expect(chip.hasAttribute("href")).toBe(false);
      captureDefault(chip);
    }
    expect(router.route).toEqual({ name: "detail", code: "TCK", id: "TCK-0001" });
    destroy();
  });

  it("the remove × carries a per-id accessible name; the resolved status paints the dot (TCK-0081)", async () => {
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: LINKS,
    });
    expect(
      target
        .querySelector('[data-testid="relations-remove"][data-id="TCK-0003"]')
        ?.getAttribute("aria-label"),
    ).toBe("remove link TCK-0003");
    await waitFor(() => {
      if (!target.querySelector('[data-testid="relations-chip"][data-id="TCK-0003"] .dot')) {
        throw new Error("no status dot");
      }
    });
  });

  it("`+ add` reflects the picker state (aria-expanded + label, TCK-0081)", async () => {
    const { target } = mountInto(RelationsPanel, { id: "TCK-0001", links: LINKS });
    const add = () => target.querySelector<HTMLButtonElement>('[data-testid="relations-add"]')!;
    expect(add().getAttribute("aria-expanded")).toBe("false");
    expect(add().textContent?.trim()).toBe("+ Add");
    add().click();
    flushSync();
    expect(add().getAttribute("aria-expanded")).toBe("true");
    expect(add().textContent?.trim()).toBe("Close");
    add().click();
    flushSync();
    expect(add().getAttribute("aria-expanded")).toBe("false");
    expect(add().textContent?.trim()).toBe("+ Add");
  });

  it("an all-empty panel invites instead of `none` lines; empty groups stay home (TCK-0083)", async () => {
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: { blocks: [], blocked_by: [], related: [] },
    });
    expect(target.querySelector('[data-testid="relations-empty"]')?.textContent).toContain(
      "No links yet",
    );
    expect(target.querySelector(".group")).toBeNull();
    // One link anywhere: the invitation yields, and only the non-empty
    // group renders.
    const one = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: { blocks: ["TCK-0002"], blocked_by: [], related: [] },
    });
    expect(one.target.querySelector('[data-testid="relations-empty"]')).toBeNull();
    expect(one.target.querySelectorAll(".group").length).toBe(1);
    expect(one.target.querySelector('[data-testid="relations-blocks"]')).toBeTruthy();
    one.destroy();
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
    // Self is excluded; duplication is PER KIND (the store's stored-edge
    // rule, TCK-0028): TCK-0003 is already `related` but selectable as
    // `blocks` (a cross-kind add is how cycles get closed), and switching
    // the kind to `related` disables exactly the stored edge.
    const enabled = (id: string): boolean => {
      const button = target.querySelector(
        `[data-testid="relations-picker-result"][data-id="${id}"]`,
      );
      return button !== null && !button.hasAttribute("disabled");
    };
    expect(enabled("TCK-0002")).toBe(true);
    expect(enabled("TCK-0005")).toBe(true); // closed tickets are candidates too
    expect(enabled("TCK-0001")).toBe(false); // self
    expect(enabled("TCK-0003")).toBe(true); // related ≠ a blocks duplicate
    const kindSelect = target.querySelector<HTMLSelectElement>(
      '[data-testid="relations-picker-kind"]',
    )!;
    kindSelect.value = "related";
    kindSelect.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
    expect(enabled("TCK-0003")).toBe(false); // the stored related edge
    expect(enabled("TCK-0002")).toBe(true);
    kindSelect.value = "blocks";
    kindSelect.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();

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
    expect(target.querySelector('[data-testid="cycle-warning-text"]')?.textContent).toBe(
      "⚠ blocks cycle detected: TCK-0001 → TCK-0002 → TCK-0001",
    );
    // The banner is dismissable.
    target.querySelector<HTMLButtonElement>('[data-testid="cycle-warning-dismiss"]')!.click();
    flushSync();
    expect(target.querySelector('[data-testid="cycle-warning"]')).toBeNull();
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
        const url = apiUrl(input);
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

  it("debounces typing: a burst of keystrokes issues ONE search per pause (no request storm)", async () => {
    const listCalls: string[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
        const url = apiUrl(input);
        if (url.pathname === "/api/tasks") {
          listCalls.push(`${url.searchParams.getAll("status")[0]}:${url.searchParams.get("q")}`);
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
    await waitFor(() => {
      if (listCalls.length === 0) throw new Error("initial search not fired");
    });
    const initialCalls = listCalls.length; // the openPicker("") burst
    const search = target.querySelector<HTMLInputElement>('[data-testid="relations-picker-search"]')!;
    // Six keystrokes inside one 200 ms window — the debounce must collapse
    // them into a single search pair (open + closed status groups).
    for (const ch of "Serv") {
      search.value += ch;
      search.dispatchEvent(new Event("input", { bubbles: true }));
    }
    await new Promise((resolve_) => setTimeout(resolve_, 60));
    for (const ch of ["e", " "]) {
      search.value += ch;
      search.dispatchEvent(new Event("input", { bubbles: true }));
    }
    expect(listCalls.length).toBe(initialCalls); // keystrokes inside the window fire nothing
    await new Promise((resolve_) => setTimeout(resolve_, 260));
    expect(listCalls.length).toBe(initialCalls + 2); // one debounced search for the burst
    // The search trims the needle before it hits the wire.
    expect(listCalls[listCalls.length - 2]).toBe("open:Serve");
    expect(listCalls[listCalls.length - 1]).toBe("closed:Serve");
  });

  it("keyboard: ↓ moves the highlight, enter adds the highlighted row", async () => {
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: { blocks: [], blocked_by: [], related: [] },
      onChanged: () => (changed += 1),
    });
    target.querySelector<HTMLButtonElement>('[data-testid="relations-add"]')!.click();
    await waitFor(() => {
      if (target.querySelectorAll('[data-testid="relations-picker-result"]').length < 2)
        throw new Error("results not rendered");
    });
    const active = () =>
      target.querySelector('[data-testid="relations-picker-result"].active')?.getAttribute("data-id");
    // The empty-query list: open-group results first (TCK-0002, TCK-0003),
    // then the closed group (TCK-0005).
    expect(active()).toBe("TCK-0002"); // the highlight starts at the top
    const search = target.querySelector<HTMLInputElement>('[data-testid="relations-picker-search"]')!;
    search.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    flushSync();
    expect(active()).toBe("TCK-0003");
    search.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true }));
    flushSync();
    expect(active()).toBe("TCK-0002");
    search.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await waitFor(() => {
      if (changed !== 1) throw new Error("enter did not add");
    });
    expect(mutations).toEqual([
      { method: "POST", path: "/api/tasks/TCK-0001/links", body: JSON.stringify({ kind: "blocks", other: "TCK-0002" }) },
    ]);
  });

  it("a tombstoned hit renders dimmed, unselectable, with the restore hint", async () => {
    const ghost = ticketRow("TCK-0042", "Deleted thing");
    ghost.deleted_at = "2026-08-24T00:00:00Z";
    vi.stubGlobal(
      "fetch",
      vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
        const url = apiUrl(input);
        if (url.pathname === "/api/tasks/TCK-0042") {
          return Promise.resolve(ok({ ticket: ghost }));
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
      const row = target.querySelector('[data-testid="relations-picker-result"][data-id="TCK-0042"]');
      if (!row) throw new Error("tombstone not rendered");
      expect(row.hasAttribute("disabled")).toBe(true);
      expect(row.getAttribute("title")).toContain("restore it first");
      expect(row.textContent).toContain("(deleted)");
    });
    // Enter on it never POSTs (keyboard respects the disabled state).
    search.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await new Promise((resolve_) => setTimeout(resolve_, 50));
    expect(mutations).toEqual([]);
  });

  it("suggestions lead the empty query: shared theme first, then related; typing hands the list to search", async () => {
    const themeCalls: string[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
        const url = apiUrl(input);
        if (url.pathname === "/api/tasks" && url.searchParams.getAll("theme").length > 0) {
          themeCalls.push(url.searchParams.getAll("theme")[0] as string);
          return Promise.resolve(
            ok({ rows: [ticketRow("TCK-0007", "Theme mate")], total: 1, shown: 1, truncated: false, limit: 20 }),
          );
        }
        return apiFetch(input, init);
      }),
    );
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: LINKS,
      theme: "web-ui",
      onChanged: () => undefined,
    });
    target.querySelector<HTMLButtonElement>('[data-testid="relations-add"]')!.click();
    await waitFor(() => {
      const first = target.querySelector('[data-testid="relations-picker-result"]');
      if (first?.getAttribute("data-id") !== "TCK-0007") throw new Error("theme suggestion not leading");
    });
    expect(themeCalls).toEqual(["web-ui"]);
    const first = target.querySelector('[data-testid="relations-picker-result"]');
    expect(first?.getAttribute("data-suggested")).toBe("shared theme");
    expect(first?.textContent).toContain("Theme mate");
    // The related-linked ticket follows as a suggestion (its title resolves
    // via the panel's cached taskShow).
    await waitFor(() => {
      const related = target.querySelector('[data-testid="relations-picker-result"][data-id="TCK-0003"]');
      if (related?.getAttribute("data-suggested") !== "related") throw new Error("related suggestion missing");
    });
    // Typing hands the list to the search results — no suggestion rows.
    const search = target.querySelector<HTMLInputElement>('[data-testid="relations-picker-search"]')!;
    search.value = "Serve";
    search.dispatchEvent(new Event("input", { bubbles: true }));
    await new Promise((resolve_) => setTimeout(resolve_, 260));
    const ids = [...target.querySelectorAll('[data-testid="relations-picker-result"]')].map((row) =>
      row.getAttribute("data-id"),
    );
    expect(ids).toContain("TCK-0003");
    expect(ids).not.toContain("TCK-0007");
    for (const row of target.querySelectorAll('[data-testid="relations-picker-result"]')) {
      expect(row.hasAttribute("data-suggested")).toBe(false);
    }
  });

  it("closing cancels the pending debounce; a stale in-flight search never clobbers a fresh open", async () => {
    // Run 3 F3: closePicker used to leave the 200 ms timer armed (hidden
    // requests after close) and let a slow in-flight search resolve after a
    // close+reopen, overwriting the fresh open's empty-query rows with the
    // stale needle's results.
    const wireQueries: string[] = [];
    const staleResolvers: Array<() => void> = [];
    vi.stubGlobal(
      "fetch",
      vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
        const url = apiUrl(input);
        if (url.pathname === "/api/tasks") {
          const q = url.searchParams.get("q") ?? "";
          wireQueries.push(q);
          if (q === "slow") {
            // The stale flight: hangs until the test releases it.
            return new Promise<Response>((resolve) => {
              staleResolvers.push(() =>
                resolve(
                  ok({
                    rows: [ticketRow("TCK-0099", "slowpoke")],
                    total: 1,
                    shown: 1,
                    truncated: false,
                    limit: 20,
                  }),
                ),
              );
            });
          }
        }
        return apiFetch(input, init);
      }),
    );
    const { target } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: { blocks: [], blocked_by: [], related: [] },
      onChanged: () => undefined,
    });
    const input = () =>
      target.querySelector<HTMLInputElement>('[data-testid="relations-picker-search"]')!;
    const rows = () => [...target.querySelectorAll('[data-testid="relations-picker-result"]')];

    // Open (fresh rows land), type the stale needle, let the debounce fire
    // — one hanging search per status group.
    target.querySelector<HTMLButtonElement>('[data-testid="relations-add"]')!.click();
    await waitFor(() => {
      if (rows().length === 0) throw new Error("fresh open results not rendered");
    });
    input()!.value = "slow";
    input()!.dispatchEvent(new Event("input", { bubbles: true }));
    await new Promise((resolve_) => setTimeout(resolve_, 260));
    expect(staleResolvers.length).toBe(2); // open + closed groups, both hanging

    // Close, reopen: the fresh open renders its own rows with an empty box.
    target.querySelector<HTMLButtonElement>('[data-testid="relations-add"]')!.click(); // toggle -> close
    flushSync(); // the {#if} teardown runs on the flush, not the click
    expect(target.querySelector('[data-testid="relations-picker"]')).toBeNull();
    target.querySelector<HTMLButtonElement>('[data-testid="relations-add"]')!.click(); // reopen
    await waitFor(() => {
      const fresh = target.querySelector('[data-testid="relations-picker-result"][data-id="TCK-0002"]');
      if (!fresh) throw new Error("fresh open rows not rendered");
    });
    expect(input()!.value).toBe(""); // the fresh open never inherits the needle

    // NOW the stale flight resolves: its rows must not appear under the
    // fresh open's empty query.
    for (const resolve of staleResolvers.splice(0)) resolve();
    await new Promise((resolve_) => setTimeout(resolve_, 50));
    flushSync();
    expect(
      target.querySelector('[data-testid="relations-picker-result"][data-id="TCK-0099"]'),
    ).toBeNull();
    expect(
      target.querySelector('[data-testid="relations-picker-result"][data-id="TCK-0002"]'),
    ).not.toBeNull();

    // And a close INSIDE the debounce window fires nothing at all.
    input()!.value = "dead";
    input()!.dispatchEvent(new Event("input", { bubbles: true }));
    target.querySelector<HTMLButtonElement>('[data-testid="relations-add"]')!.click(); // close < 200 ms
    await new Promise((resolve_) => setTimeout(resolve_, 260));
    expect(wireQueries.filter((q) => q === "dead")).toHaveLength(0);
  });

  it("readonly (TCK-c04z): chips navigate; no add, picker, remove, Change, New child or fix", async () => {
    navigate("/TCK/t/TCK-0001");
    const { target, destroy } = mountInto(RelationsPanel, {
      id: "TCK-0001",
      links: LINKS,
      code: "TCK",
      parent: { id: "TCK-0009", title: "The parent", status: "doing" },
      children: [{ id: "TCK-0010", title: "A child", status: "done" }],
      status: "todo", // the children suggest done — a live panel would offer the fix
      onSetStatus: () => undefined,
      onNewChild: () => undefined,
      readonly: true,
    });
    expect(target.querySelector('[data-testid="relations-chip"][data-id="TCK-0003"]')).toBeTruthy();
    expect(target.querySelector('[data-testid="relations-parent-chip"]')).toBeTruthy();
    expect(target.querySelector('[data-testid="relations-child-chip"]')).toBeTruthy();
    for (const testid of [
      "relations-add",
      "relations-remove",
      "relations-parent-change",
      "relations-parent-remove",
      "relations-child-remove",
      "relations-new-child",
      "parent-mismatch",
      "relations-picker",
    ]) {
      expect(target.querySelector(`[data-testid="${testid}"]`), testid).toBeNull();
    }
    target.querySelector<HTMLAnchorElement>('[data-testid="relations-chip"][data-id="TCK-0003"]')!.click();
    flushSync();
    expect(router.route).toEqual({ name: "detail", code: "TCK", id: "TCK-0003" });
    expect(mutations).toEqual([]);
    destroy();
  });
});
