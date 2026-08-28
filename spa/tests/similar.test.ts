// SimilarPanel (TCK-0060) over jsdom at the component level: the two
// engines' rows render DISTINCTLY (FTS snippet vs the cosine score bar +
// Shares — the scales never mix), the current ticket is excluded
// defensively, the empty state invites (the TCK-0052 idiom), a plain
// error removes the panel entirely, and a 409 needs-attention (the stale
// embeddings index) still renders its rows with the `ticket index build`
// hint. Clicking a row navigates palette-style through the shared router.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import SimilarPanel from "../src/components/SimilarPanel.svelte";
import { envelopeError, jsonResponse, mountInto, navigate, ok, settled } from "./helpers.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { router } from "../src/lib/router.svelte.ts";

const CODE = "SIM";
const ID = "SIM-0001";

let payload: unknown = null;
let mode: "ok" | "conflict" | "error" = "ok";

function apiFetch(): Promise<Response> {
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
  mode = "ok";
  vi.stubGlobal("fetch", vi.fn(apiFetch));
});

afterEach(() => {
  teardown();
  vi.unstubAllGlobals();
});

let teardown = (): void => {};

function mountPanel(): HTMLElement {
  const harness = mountInto(SimilarPanel, { code: CODE, id: ID, title: "Import drops hand edits" });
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
    expect(row.textContent).toContain("title: «Import» drops…");
    // FTS rows never carry a cosine bar (the scales never mix).
    expect(target.querySelector('[data-testid="similar-score"]')).toBeNull();
    expect(document.querySelector(".scorebar")).toBeNull();

    // Palette-style navigation through the shared router.
    (row as HTMLButtonElement).click();
    expect(router.route).toEqual({ name: "detail", code: CODE, id: "SIM-0002" });
    navigate(`/${CODE}/t/${ID}`);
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

  it("shows the invitation when nothing matches", async () => {
    payload = { engine: "fts", rows: [], shown: 0, total: 0 };
    const target = mountPanel();
    await settled(() => {
      if (!target.querySelector('[data-testid="similar-empty"]')) throw new Error("no invitation");
    });
    const empty = target.querySelector('[data-testid="similar-empty"]')!;
    expect(empty.textContent).toContain("nothing shares this ticket's title words");
    expect(empty.textContent).toContain(`ticket search "Import drops hand edits" --scope title`);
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

  it("keeps the panel on a stale-index 409 and shows the ticket index build hint", async () => {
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
    const target = mountPanel();
    await settled(() => {
      if (!target.querySelector('[data-testid="similar-stale"]')) throw new Error("no hint");
    });
    expect(target.querySelector('[data-testid="similar-stale"]')!.textContent).toContain(
      "ticket index build",
    );
    // The 409's rows are payload: still rendered, still navigable.
    expect(target.querySelector('[data-testid="similar-row"]')).toBeTruthy();
  });

  it("hints on per-row stale flags even without warnings", async () => {
    payload = {
      engine: "embeddings",
      rows: [
        { id: "SIM-0002", score: 0.5, title: "Sibling", theme: null, release: null, stale: true, shares: "-" },
      ],
      shown: 1,
      total: 1,
    };
    const target = mountPanel();
    await settled(() => {
      if (!target.querySelector('[data-testid="similar-stale"]')) throw new Error("no hint");
    });
    expect(target.querySelector('[data-testid="similar-row"]')).toBeTruthy();
  });
});
