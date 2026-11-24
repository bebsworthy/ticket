// SimilarPanel (TCK-0060) over jsdom at the component level: the two
// engines' rows render DISTINCTLY (FTS snippet vs the cosine score bar +
// Shares — the scales never mix), the current ticket is excluded
// defensively, the empty state invites (the TCK-0052 idiom), a plain
// error removes the panel entirely, and a 409 needs-attention (the stale
// embeddings index) still renders its rows, with the notice (TCK-1qaa). Clicking a row navigates palette-style through the shared router.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import SimilarPanel from "../src/components/SimilarPanel.svelte";
import { envelopeError, jsonResponse, mountInto, navigate, ok, settled, apiUrl } from "./helpers.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { router } from "../src/lib/router.svelte.ts";
import type { IndexState } from "../src/api/similarity.ts";
import type { LinkIds } from "../src/api/types.ts";

const CODE = "SIM";
const ID = "SIM-0001";

// TCK-1qaa: `GET`/`POST /api/index`.
const READY: IndexState = {
  available: true,
  automatic: true,
  model: { name: "m", size: 23_685_172, present: true },
  tickets: { live: 9, stale: 0 },
  job: { state: "idle", done: 0, total: 0, error: null },
};
let indexState = READY;

let payload: unknown = null;
let mode: "ok" | "conflict" | "error" = "ok";
// TCK-0084: the `+ related` affordance POSTs /links — captured here, with
// its own failure switch (the similar GET stays healthy while the add
// fails, which is the inline-error shape).
let linkMode: "ok" | "error" = "ok";
let mutations: Array<{ method: string; path: string; body: string }> = [];

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = apiUrl(input);
  const method = init?.method ?? "GET";
  if (method === "POST" && url.pathname === `/api/tasks/${ID}/links`) {
    mutations.push({ method, path: url.pathname, body: String(init?.body) });
    if (linkMode === "error") {
      return Promise.resolve(
        envelopeError(409, "conflict", "duplicate link: SIM-0001 related SIM-0002 already exists", null),
      );
    }
    return Promise.resolve(ok({ action: "added", from: ID, kind: "related", to: "SIM-0002" }));
  }
  if (url.pathname === "/api/index") return Promise.resolve(ok(indexState));
  if (mode === "error") {
    return Promise.resolve(
      envelopeError(422, "invalid", "invalid search query: fts5: syntax error", null),
    );
  }
  if (mode === "conflict") {
    // The stale-index shape: 409 + ok:true, rows INSIDE the payload, the
    // warning line in data.warnings (the CLI's exit-2 mapping).
    return Promise.resolve(jsonResponse({ ok: true, data: payload }, 409));
  }
  return Promise.resolve(ok(payload));
}

beforeEach(() => {
  resetQueries();
  navigate(`/${CODE}/t/${ID}`);
  payload = null;
  indexState = READY;
  mode = "ok";
  linkMode = "ok";
  mutations = [];
  vi.stubGlobal("fetch", vi.fn(apiFetch));
});

afterEach(() => {
  teardown();
  vi.unstubAllGlobals();
});

let teardown = (): void => {};

function mountPanel(links: LinkIds | null = null, onChanged?: () => void): HTMLElement {
  const harness = mountInto(SimilarPanel, {
    code: CODE,
    id: ID,
    title: "Import drops hand edits",
    links,
    onChanged,
  });
  teardown = harness.destroy;
  return harness.target;
}

describe("SimilarPanel (TCK-0060)", () => {
  it("renders FTS rows as id · title · snippet and navigates on click", async () => {
    payload = {
      engine: "fts",
      rows: [
        { id: "SIM-0002", title: "Import drops hand edits quietly", snippet: "title: «Import» drops…" },
      ],
      shown: 1,
      total: 1,
    };
    const target = mountPanel();
    await settled(() => {
      if (!target.querySelector('[data-testid="similar-row"]')) throw new Error("no rows");
    });
    const row = target.querySelector('[data-testid="similar-row"]')!;
    expect(row.getAttribute("data-engine")).toBe("fts");
    expect(row.getAttribute("data-id")).toBe("SIM-0002");
    expect(row.textContent).toContain("SIM-0002");
    expect(row.textContent).toContain("Import drops hand edits quietly");
    // TCK-0095: the `«…»` hit renders as <mark>, never as raw markers;
    // the tooltip carries the marker-free text.
    expect(row.textContent).toContain("title: Import drops…");
    expect(row.textContent).not.toMatch(/[«»]/);
    expect([...row.querySelectorAll("mark")].map((mark) => mark.textContent)).toEqual(["Import"]);
    expect(row.getAttribute("title")).toBe("title: Import drops…");
    // FTS rows never carry a cosine bar (the scales never mix).
    expect(target.querySelector('[data-testid="similar-score"]')).toBeNull();
    expect(document.querySelector(".scorebar")).toBeNull();
    // …nor a numeric score (TCK-0084 — same scale rule).
    expect(target.querySelector('[data-testid="similar-score-text"]')).toBeNull();
    // No links prop, no markers (TCK-0082's optional contract).
    expect(target.querySelector('[data-testid="similar-linked"]')).toBeNull();

    // Palette-style navigation through the shared router.
    (row as HTMLButtonElement).click();
    expect(router.route).toEqual({ name: "detail", code: CODE, id: "SIM-0002" });
    navigate(`/${CODE}/t/${ID}`);
  });

  it("marks rows the host already links instead of hiding them; the heading counts (TCK-0082)", async () => {
    payload = {
      engine: "fts",
      rows: [
        { id: "SIM-0002", title: "Linked related", snippet: "title: «Linked»" },
        { id: "SIM-0003", title: "Linked blocks", snippet: "title: «Linked»" },
        { id: "SIM-0004", title: "Linked blocked-by", snippet: "title: «Linked»" },
        { id: "SIM-0005", title: "Unlinked discovery", snippet: "title: «Unlinked»" },
      ],
      shown: 4,
      total: 4,
    };
    const target = mountPanel({
      blocks: ["SIM-0003"],
      blocked_by: ["SIM-0004"],
      related: ["SIM-0002"],
    });
    await settled(() => {
      if (target.querySelectorAll('[data-testid="similar-row"]').length !== 4) {
        throw new Error("rows not in");
      }
    });
    const linked = (id: string): string | null =>
      target.querySelector(`[data-testid="similar-row"][data-id="${id}"]`)?.getAttribute("data-linked") ??
      null;
    // The marker names the list that holds the row, not always "related".
    expect(linked("SIM-0002")).toBe("related");
    expect(linked("SIM-0003")).toBe("blocks");
    expect(linked("SIM-0004")).toBe("blocked-by");
    expect(linked("SIM-0005")).toBeNull();
    expect(
      target.querySelector(
        '[data-testid="similar-row"][data-id="SIM-0005"] [data-testid="similar-linked"]',
      ),
    ).toBeNull();
    expect(target.querySelector('[data-testid="similar-row"][data-id="SIM-0003"]')?.textContent).toContain(
      "already blocks",
    );
    // The heading carries the row count (the relations h4 idiom).
    expect(target.querySelector(".similar h2")?.textContent).toContain("4");
    // Marked rows stay navigable.
    (target.querySelector('[data-testid="similar-row"][data-id="SIM-0002"]') as HTMLButtonElement).click();
    expect(router.route).toEqual({ name: "detail", code: CODE, id: "SIM-0002" });
    navigate(`/${CODE}/t/${ID}`);
  });

  it("unlinked rows carry `+ related`; clicking POSTs the link and fires onChanged (TCK-0084)", async () => {
    payload = {
      engine: "fts",
      rows: [
        { id: "SIM-0002", title: "Unlinked sibling", snippet: "title: «Unlinked»" },
        { id: "SIM-0003", title: "Already linked", snippet: "title: «Already»" },
      ],
      shown: 2,
      total: 2,
    };
    let changed = 0;
    const target = mountPanel({ blocks: [], blocked_by: [], related: ["SIM-0003"] }, () => (changed += 1));
    await settled(() => {
      if (target.querySelectorAll('[data-testid="similar-row"]').length !== 2) {
        throw new Error("rows not in");
      }
    });
    // A marked row carries no button — the marker superseded the offer.
    expect(
      target.querySelector('[data-testid="similar-row"][data-id="SIM-0003"] [data-testid="similar-link"]'),
    ).toBeNull();
    const add = target.querySelector<HTMLButtonElement>('[data-testid="similar-link"][data-id="SIM-0002"]')!;
    expect(add.textContent).toBe("+ Related");
    add.click();
    await settled(() => {
      if (changed !== 1) throw new Error("onChanged not fired");
    });
    expect(mutations).toEqual([
      {
        method: "POST",
        path: `/api/tasks/${ID}/links`,
        body: JSON.stringify({ kind: "related", other: "SIM-0002" }),
      },
    ]);
  });

  it("a failed `+ related` add surfaces the server message inline (TCK-0084)", async () => {
    payload = {
      engine: "fts",
      rows: [{ id: "SIM-0002", title: "Sibling", snippet: "title: «S»" }],
      shown: 1,
      total: 1,
    };
    linkMode = "error";
    const target = mountPanel({ blocks: [], blocked_by: [], related: [] });
    await settled(() => {
      if (!target.querySelector('[data-testid="similar-row"]')) throw new Error("no rows");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="similar-link"]')!.click();
    await settled(() => {
      if (!target.querySelector('[data-testid="similar-error"]')) throw new Error("no inline error");
    });
    expect(target.querySelector('[data-testid="similar-error"]')?.textContent).toContain("duplicate link");
  });

  it("renders embeddings rows with a score bar and the Shares cell, never a snippet", async () => {
    payload = {
      engine: "embeddings",
      rows: [
        {
          id: "SIM-0002",
          score: 0.81,
          title: "Import drops hand edits (retry)",
          theme: "sync",
          release: 1,
          stale: false,
          shares: "theme: sync, release 1",
        },
      ],
      shown: 1,
      total: 1,
    };
    const target = mountPanel();
    await settled(() => {
      if (!target.querySelector('[data-testid="similar-score"]')) throw new Error("no score bar");
    });
    const row = target.querySelector('[data-testid="similar-row"]')!;
    expect(row.getAttribute("data-engine")).toBe("embeddings");
    expect(row.textContent).toContain("theme: sync, release 1");
    expect(row.getAttribute("title")).toBe("cosine 0.81 · theme: sync, release 1");
    const bar = target.querySelector<HTMLElement>('[data-testid="similar-score"]')!;
    expect(bar.style.getPropertyValue("--score")).toBe("81%");
    // TCK-0084: the numeric score rides visibly beside the bar (the bar
    // alone reads as task progress).
    expect(target.querySelector('[data-testid="similar-score-text"]')?.textContent).toBe("0.81");
    // The Shares cell folds away when nothing is shared ("-" renders no
    // extra cell at all).
    payload = {
      engine: "embeddings",
      rows: [
        { id: "SIM-0003", score: 0.1, title: "Other", theme: null, release: null, stale: false, shares: "-" },
      ],
      shown: 1,
      total: 1,
    };
    resetQueries();
    const second = mountPanel();
    await settled(() => {
      if (!second.querySelector('[data-testid="similar-row"]')) throw new Error("no rows");
    });
    expect(second.querySelector('[data-testid="similar-row"] .extra')).toBeNull();
  });

  it("excludes the current ticket even if a payload leaks it", async () => {
    payload = {
      engine: "fts",
      rows: [
        { id: ID, title: "Import drops hand edits", snippet: "self" },
        { id: "SIM-0002", title: "Sibling", snippet: "title: «Import»" },
      ],
      shown: 2,
      total: 2,
    };
    const target = mountPanel();
    await settled(() => {
      if (!target.querySelector('[data-testid="similar-row"]')) throw new Error("no rows");
    });
    const ids = [...target.querySelectorAll('[data-testid="similar-row"]')].map((row) =>
      row.getAttribute("data-id"),
    );
    expect(ids).toEqual(["SIM-0002"]);
  });

  it("shows a muted 'No similar tickets' line when nothing matches (TCK-0099: no CLI hint)", async () => {
    payload = { engine: "fts", rows: [], shown: 0, total: 0 };
    const target = mountPanel();
    await settled(() => {
      if (!target.querySelector('[data-testid="similar-empty"]')) throw new Error("no invitation");
    });
    const empty = target.querySelector('[data-testid="similar-empty"]')!;
    expect(empty.textContent?.trim()).toBe("No similar tickets");
    expect(empty.textContent).not.toContain("ticket search");
    expect(target.querySelector('[data-testid="similar-row"]')).toBeNull();
  });

  it("is not rendered at all on a plain error", async () => {
    mode = "error";
    const target = mountPanel();
    // Wait for the failing fetch to have landed (the mock was called AND
    // the entry settled), then assert the whole panel stayed absent.
    await settled(() => {
      flushSync();
      if ((fetch as ReturnType<typeof vi.fn>).mock.calls.length === 0) {
        throw new Error("fetch not issued yet");
      }
      if (target.querySelector('[data-testid="similar-panel"]')) {
        throw new Error("panel rendered on error");
      }
    });
    expect(target.querySelector('[data-testid="similar-panel"]')).toBeNull();
    expect(target.querySelector('[data-testid="similar-empty"]')).toBeNull();
  });

  it("keeps the panel on a stale-index 409, with the notice and its button", async () => {
    mode = "conflict";
    payload = {
      engine: "embeddings",
      warnings: ["⚠ index stale for 2 tickets — ticket index build"],
      rows: [
        {
          id: "SIM-0002",
          score: 0.9,
          title: "Sibling",
          theme: "sync",
          release: null,
          stale: true,
          shares: "theme: sync",
        },
      ],
      stale: 2,
      shown: 1,
      total: 1,
    };
    indexState = { ...READY, tickets: { live: 9, stale: 2 } };
    const target = mountPanel();
    await settled(() => {
      expect(target.querySelector('[data-testid="similarity-notice"]')?.textContent).toContain(
        "2 tickets are not in the similarity index yet.",
      );
    });
    expect(target.querySelector('[data-testid="similarity-enable"]')?.textContent?.trim()).toBe("Index now");
    // The 409's rows are payload: still rendered, still navigable.
    expect(target.querySelector('[data-testid="similar-row"]')).toBeTruthy();
  });

  it("word matches say why; once the index is there the panel asks again (TCK-1qaa)", async () => {
    payload = {
      engine: "fts",
      reason: "index_missing",
      rows: [{ id: "SIM-0002", title: "Sibling", snippet: "title: «S»" }],
      shown: 1,
      total: 1,
    };
    indexState = { ...READY, automatic: false, tickets: { live: 2, stale: 2 } };
    const target = mountPanel();
    await settled(() => {
      expect(target.querySelector('[data-testid="similarity-notice"]')?.textContent).toContain(
        "Matching words only: 2 tickets are not in the similarity index yet.",
      );
    });
    payload = {
      engine: "embeddings",
      rows: [
        { id: "SIM-0002", score: 0.5, title: "Sibling", theme: null, release: null, stale: false, shares: "-" },
      ],
      shown: 1,
      total: 1,
    };
    indexState = READY;
    target.querySelector<HTMLButtonElement>('[data-testid="similarity-enable"]')!.click();
    await settled(() => {
      expect(target.querySelector('[data-testid="similar-row"]')?.getAttribute("data-engine")).toBe("embeddings");
    });
    expect(target.querySelector('[data-testid="similarity-notice"]')).toBeNull();
  });

  it("notices per-row stale flags even without warnings", async () => {
    payload = {
      engine: "embeddings",
      rows: [
        { id: "SIM-0002", score: 0.5, title: "Sibling", theme: null, release: null, stale: true, shares: "-" },
      ],
      shown: 1,
      total: 1,
    };
    indexState = { ...READY, tickets: { live: 9, stale: 1 } };
    const target = mountPanel();
    await settled(() => {
      expect(target.querySelector('[data-testid="similarity-notice"]')?.textContent).toContain("1 ticket is not");
    });
    expect(target.querySelector('[data-testid="similar-row"]')).toBeTruthy();
  });
});
