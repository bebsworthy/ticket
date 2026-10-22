// The Themes manager route (TCK-0028) over jsdom: the table renders the
// registry with usage counts, create POSTs the body WITHOUT an explicit
// slug (the server derives for truth — the slug-preview parity acceptance
// lives in e2e), the edit modal PATCHes display fields only with the slug
// row read-only, and the delete flow fetches referencers first, renders
// the 409 guard's list with links + guidance, and never duplicates the
// guard client-side.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Themes from "../src/routes/Themes.svelte";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { envelopeError, jsonResponse, mountInto, navigate, ok } from "./helpers.ts";

interface Row {
  slug: string;
  name: string;
  description: string | null;
  color: string | null;
  tickets: number;
  usage?: number;
}

let rows: Row[] = [];
const posts: Array<{ path: string; body: string }> = [];
const patches: Array<{ path: string; body: string }> = [];
const deletes: string[] = [];
let deleteMode: "ok" | "referenced" = "ok";

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = new URL(String(input), "http://spa.local");
  const path = url.pathname;
  const method = init?.method ?? "GET";
  if (path === "/api/themes" && method === "GET") {
    return Promise.resolve(ok(rows));
  }
  if (path === "/api/themes" && method === "POST") {
    posts.push({ path, body: String(init?.body) });
    const body = JSON.parse(String(init?.body)) as { name: string };
    const slug = body.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
    const row: Row = { slug, name: body.name, description: null, color: null, tickets: 0, usage: 0 };
    rows = [...rows, row];
    return Promise.resolve(ok({ theme: row, changed: {} }));
  }
  const themePath = /^\/api\/themes\/([^/]+)$/.exec(path);
  if (themePath) {
    const slug = decodeURIComponent(themePath[1] as string);
    const row = rows.find((entry) => entry.slug === slug);
    if (method === "PATCH") {
      patches.push({ path, body: String(init?.body) });
      if (!row) return Promise.resolve(envelopeError(404, "not-found", `no theme ${slug}`));
      const body = JSON.parse(String(init?.body)) as Partial<Row>;
      rows = rows.map((entry) =>
        entry.slug === slug
          ? {
              ...entry,
              name: body.name ?? entry.name,
              description: body.description ?? null,
              color: body.color ?? null,
            }
          : entry,
      );
      return Promise.resolve(ok({ theme: rows.find((entry) => entry.slug === slug), changed: body }));
    }
    if (method === "DELETE") {
      deletes.push(slug);
      if (deleteMode === "referenced") {
        return Promise.resolve(
          jsonResponse(
            {
              ok: false,
              error: {
                code: "conflict",
                message: 'theme "web-ui" is referenced by 1 ticket(s)',
                details: {
                  theme: slug,
                  referrers: [{ id: "THM-0001", title: "The referring ticket" }],
                },
              },
            },
            409,
          ),
        );
      }
      rows = rows.filter((entry) => entry.slug !== slug);
      return Promise.resolve(ok({ deleted: slug }));
    }
  }
  if (path === "/api/tasks" && url.searchParams.getAll("theme").length > 0) {
    // The delete confirm step's referencer fetch (live rows only).
    const slug = url.searchParams.getAll("theme")[0] as string;
    const live: Array<{ id: string; title: string; status: string }> =
      slug === "web-ui" ? [{ id: "THM-0001", title: "The referring ticket", status: "todo" }] : [];
    return Promise.resolve(ok({ rows: live, total: live.length, shown: live.length, truncated: false, limit: 50 }));
  }
  return Promise.resolve(ok({ unexpected: path, method }));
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
  resetQueries();
  navigate("/THM/themes");
  rows = [
    { slug: "core", name: "Core", description: "the heart", color: "#7aa2f7", tickets: 2, usage: 1 },
    { slug: "web-ui", name: "Web UI", description: null, color: null, tickets: 1, usage: 1 },
  ];
  posts.length = 0;
  patches.length = 0;
  deletes.length = 0;
  deleteMode = "ok";
  vi.stubGlobal("fetch", vi.fn(apiFetch));
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("the Themes manager route", () => {
  it("renders the table: swatch, name+slug identity cell, usage link", async () => {
    const { target } = mountInto(Themes, { code: "THM" });
    await waitFor(() => {
      if (target.querySelectorAll('[data-testid="themes-row"]').length !== 2)
        throw new Error("rows not rendered");
    });
    const core = target.querySelector('[data-testid="themes-row"][data-slug="core"]');
    if (!core) throw new Error("core row missing");
    // TCK-0035 T2: one identity cell (name + slug), no description column.
    expect(core.querySelector('[data-testid="theme-name"]')?.textContent).toContain("Core");
    expect(core.querySelector('[data-testid="theme-name"]')?.textContent).toContain("core");
    expect(core.querySelector('[data-testid="theme-slug"]')?.getAttribute("title")).toBe(
      "stable identity — references keep working across renames",
    );
    expect(core.querySelector('[data-testid="theme-usage"]')?.textContent).toBe("1");
    expect(core.querySelector<HTMLAnchorElement>('[data-testid="theme-usage"]')?.href).toContain(
      "/THM?theme=core",
    );
    // jsdom normalizes hex colors to rgb() in inline styles.
    expect(core.querySelector('[data-testid="theme-swatch"]')?.getAttribute("style")).toContain(
      "rgb(122, 162, 247)",
    );
  });

  it("create: live slug preview, POST without an explicit slug, table refreshes", async () => {
    const { target } = mountInto(Themes, { code: "THM" });
    await waitFor(() => {
      if (target.querySelectorAll('[data-testid="themes-row"]').length !== 2)
        throw new Error("rows not rendered");
    });
    const name = target.querySelector<HTMLInputElement>('[data-testid="theme-create-name"]')!;
    name.value = "Mirror Sync";
    name.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(target.querySelector('[data-testid="theme-slug-preview"]')?.textContent).toContain("mirror-sync");
    // The refusal still shows BEFORE any round-trip — in UI wording now,
    // not the CLI's --slug flag text (TCK-0033 T1).
    name.value = "!!!";
    name.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(target.querySelector('[data-testid="theme-slug-preview"]')?.textContent).toContain(
      "needs at least one letter or digit",
    );
    const submit = target.querySelector<HTMLButtonElement>('[data-testid="theme-create-submit"]')!;
    expect(submit.disabled).toBe(true);
    name.value = "Mirror Sync";
    name.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(submit.disabled).toBe(false);
    const description = target.querySelector<HTMLInputElement>('[data-testid="theme-create-description"]')!;
    description.value = "keeps files honest";
    description.dispatchEvent(new Event("input", { bubbles: true }));
    // TCK-0100: the hex field lives behind "Custom…".
    expect(target.querySelector('[data-testid="theme-create-color"]')).toBeNull();
    target.querySelector<HTMLButtonElement>('[data-testid="theme-create-color-custom"]')!.click();
    flushSync();
    const color = target.querySelector<HTMLInputElement>('[data-testid="theme-create-color"]')!;
    color.value = "#9ece6a";
    color.dispatchEvent(new Event("input", { bubbles: true }));
    submit.click();
    await waitFor(() => {
      if (posts.length !== 1) throw new Error("no POST");
    });
    // NO slug in the body: the server derives for truth (parity subject).
    expect(posts[0]!.body).toBe(
      JSON.stringify({ name: "Mirror Sync", description: "keeps files honest", color: "#9ece6a" }),
    );
    await waitFor(() => {
      // TCK-0035 T2: a fresh theme starts UNUSed — the folded group
      // announces it instead of dropping a bare zero row inline.
      const toggle = target.querySelector('[data-testid="themes-unused-toggle"]');
      if (!toggle?.textContent?.includes("Unused (1)")) throw new Error("unused group not updated");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="themes-unused-toggle"]')!.click();
    flushSync();
    expect(target.querySelectorAll('[data-testid="themes-row"]').length).toBe(3);
  });

  it("edit modal: PATCHes display fields only; the slug row is read-only with the tooltip", async () => {
    const { target } = mountInto(Themes, { code: "THM" });
    await waitFor(() => {
      if (target.querySelectorAll('[data-testid="themes-row"]').length !== 2)
        throw new Error("rows not rendered");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="theme-edit"][data-slug="core"]')!.click();
    flushSync();
    const slugRow = target.querySelector('[data-testid="theme-edit-slug"]');
    if (!slugRow) throw new Error("edit slug row missing");
    expect(slugRow.textContent).toContain("core");
    expect(slugRow.getAttribute("title")).toBe("stable identity — references keep working across renames");
    const name = target.querySelector<HTMLInputElement>('[data-testid="theme-edit-name"]')!;
    expect(name.value).toBe("Core");
    name.value = "Core Renamed";
    name.dispatchEvent(new Event("input", { bubbles: true }));
    // Core's #7aa2f7 IS a preset: its swatch is pressed, the hex field folded.
    expect(
      target.querySelector('[data-testid="theme-edit-swatch"][data-color="#7aa2f7"]')?.getAttribute("aria-pressed"),
    ).toBe("true");
    target.querySelector<HTMLButtonElement>('[data-testid="theme-edit-color-custom"]')!.click();
    flushSync();
    const color = target.querySelector<HTMLInputElement>('[data-testid="theme-edit-color"]')!;
    color.value = "#f7768e";
    color.dispatchEvent(new Event("input", { bubbles: true }));
    target.querySelector<HTMLButtonElement>('[data-testid="theme-edit-save"]')!.click();
    await waitFor(() => {
      if (patches.length !== 1) throw new Error("no PATCH");
    });
    expect(patches[0]!.body).toBe(
      // The modal prefills the CURRENT display fields; only the touched
      // ones differ (description untouched, color edited).
      JSON.stringify({ name: "Core Renamed", description: "the heart", color: "#f7768e" }),
    );
    await waitFor(() => {
      const row = target.querySelector('[data-testid="themes-row"][data-slug="core"]');
      if (!row?.querySelector('[data-testid="theme-name"]')?.textContent?.includes("Core Renamed"))
        throw new Error("rename not reflected");
    });
  });

  it("delete on an unreferenced theme: confirm shows zero referencers, DELETE lands", async () => {
    const { target } = mountInto(Themes, { code: "THM" });
    await waitFor(() => {
      if (target.querySelectorAll('[data-testid="themes-row"]').length !== 2)
        throw new Error("rows not rendered");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="theme-delete"][data-slug="core"]')!.click();
    await waitFor(() => {
      const note = target.querySelector('[data-testid="theme-delete-confirm-empty"]');
      if (!note) throw new Error("confirm step not settled");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="theme-delete-confirm"]')!.click();
    await waitFor(() => {
      if (deletes.length !== 1) throw new Error("no DELETE");
    });
    expect(deletes).toEqual(["core"]);
    await waitFor(() => {
      if (target.querySelectorAll('[data-testid="themes-row"]').length !== 1)
        throw new Error("row not removed");
    });
  });

  it("delete on a referenced theme: confirm lists referencers; the 409 renders the guard's list with links + guidance", async () => {
    deleteMode = "referenced";
    const { target } = mountInto(Themes, { code: "THM" });
    await waitFor(() => {
      if (target.querySelectorAll('[data-testid="themes-row"]').length !== 2)
        throw new Error("rows not rendered");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="theme-delete"][data-slug="web-ui"]')!.click();
    // The confirm step fetched the referencers FIRST (display only).
    await waitFor(() => {
      const list = target.querySelector('[data-testid="theme-referrers"]');
      if (!list) throw new Error("referencer list not rendered");
    });
    expect(target.querySelector('[data-testid="theme-delete-confirm-list"]')?.textContent).toContain(
      "1 ticket(s) reference this theme",
    );
    const link = target.querySelector<HTMLAnchorElement>('[data-testid="theme-referrers"] a');
    expect(link?.getAttribute("href")).toBe("/THM/t/THM-0001");
    expect(link?.textContent).toContain("The referring ticket");
    target.querySelector<HTMLButtonElement>('[data-testid="theme-delete-confirm"]')!.click();
    await waitFor(() => {
      if (!target.querySelector('[data-testid="theme-delete-refused"]'))
        throw new Error("409 not rendered");
    });
    // The guard's authoritative list + the guidance sentence.
    const refused = target.querySelector('[data-testid="theme-delete-refused"]');
    expect(refused?.textContent).toContain("remove references first or reassign via ticket edits");
    expect(refused?.querySelectorAll('[data-testid="theme-referrers"] a').length).toBe(1);
    // Still referenced: the row stays.
    expect(target.querySelector('[data-testid="themes-row"][data-slug="web-ui"]')).toBeTruthy();
    expect(deletes).toEqual(["web-ui"]);
  });
  it("TCK-0100: a create with no chosen color gets the least-used preset; a swatch click picks one", async () => {
    const { target } = mountInto(Themes, { code: "THM" });
    await waitFor(() => {
      if (target.querySelectorAll('[data-testid="themes-row"]').length !== 2)
        throw new Error("rows not rendered");
    });
    const name = target.querySelector<HTMLInputElement>('[data-testid="theme-create-name"]')!;
    name.value = "Ops";
    name.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    // At rest the Auto chip is pressed and the preview says so.
    expect(target.querySelector('[data-testid="theme-create-color-auto"]')?.getAttribute("aria-pressed")).toBe("true");
    expect(target.querySelector('[data-testid="theme-chip-preview"]')?.textContent).toContain("(auto color)");
    target.querySelector<HTMLButtonElement>('[data-testid="theme-create-submit"]')!.click();
    await waitFor(() => {
      if (posts.length !== 1) throw new Error("no POST");
    });
    // core wears #7aa2f7; web-ui none → the first unused preset, #0969da.
    expect(JSON.parse(posts[0]!.body)).toEqual({ name: "Ops", color: "#0969da" });

    // A swatch click is an explicit choice.
    await waitFor(() => {
      if (target.querySelector<HTMLInputElement>('[data-testid="theme-create-name"]')!.value !== "")
        throw new Error("form not reset");
    });
    name.value = "Ops Two";
    name.dispatchEvent(new Event("input", { bubbles: true }));
    target.querySelector<HTMLButtonElement>('[data-testid="theme-create-swatch"][data-color="#8250df"]')!.click();
    flushSync();
    expect(target.querySelector('[data-testid="theme-create-color-auto"]')?.getAttribute("aria-pressed")).toBe("false");
    target.querySelector<HTMLButtonElement>('[data-testid="theme-create-submit"]')!.click();
    await waitFor(() => {
      if (posts.length !== 2) throw new Error("no second POST");
    });
    expect(JSON.parse(posts[1]!.body)).toEqual({ name: "Ops Two", color: "#8250df" });
  });

  it("TCK-0100: 'Assign colors' is explicit — nothing changes on load; one click colors every uncolored theme", async () => {
    const { target } = mountInto(Themes, { code: "THM" });
    await waitFor(() => {
      if (!target.querySelector('[data-testid="themes-assign-colors"]')) throw new Error("no assign action");
    });
    // Loading the page mutated NOTHING.
    expect(patches).toHaveLength(0);
    expect(target.querySelector('[data-testid="themes-assign-colors-line"]')?.textContent).toContain(
      "1 theme has no color",
    );
    target.querySelector<HTMLButtonElement>('[data-testid="themes-assign-colors"]')!.click();
    await waitFor(() => {
      if (patches.length !== 1) throw new Error("no PATCH");
    });
    // Only the uncolored theme, through the ordinary rename (color only).
    expect(patches[0]!.path).toBe("/api/themes/web-ui");
    expect(JSON.parse(patches[0]!.body)).toEqual({ color: "#0969da" });
    // The refetch lands every theme colored: the action goes away.
    await waitFor(() => {
      if (target.querySelector('[data-testid="themes-assign-colors"]')) throw new Error("still offered");
    });
  });

  it("TCK-0100: the In use count routes to the board filtered by the theme; row actions sit in a div, not a flex td", async () => {
    navigate("/THM/themes");
    const { target } = mountInto(Themes, { code: "THM" });
    await waitFor(() => {
      if (target.querySelectorAll('[data-testid="themes-row"]').length !== 2)
        throw new Error("rows not rendered");
    });
    const core = target.querySelector('[data-testid="themes-row"][data-slug="core"]')!;
    const cell = core.querySelector('[data-testid="theme-edit"]')!.parentElement!;
    expect(cell.tagName).toBe("DIV");
    expect(cell.parentElement?.tagName).toBe("TD");
    // Delete is the danger variant.
    expect(core.querySelector('[data-testid="theme-delete"]')?.className).toContain("tk-btn-danger");
    const usage = core.querySelector<HTMLAnchorElement>('[data-testid="theme-usage"]')!;
    expect(usage.getAttribute("href")).toBe("/THM?theme=core");
    usage.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 }));
    flushSync();
    expect(location.pathname + location.search).toBe("/THM?theme=core");
    navigate("/THM/themes");
  });
});
