// AssetsPanel (TCK-0088) over jsdom at the component level: image assets
// render thumbnails pointing at the byte route, non-image mimes render
// download rows, copy-markdown writes the canonical relative reference,
// caption editing PATCHes, and removal requires the two-step confirm.
// The upload path (raw bytes, ?filename=) is covered by the fetch-shape
// assertions in assetApi.test.ts; paste/drop ride the e2e suite.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AssetsPanel from "../src/components/AssetsPanel.svelte";
import { envelopeError, jsonResponse, mountInto, navigate, ok } from "./helpers.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import type { AssetRow } from "../src/api/types.ts";

const ID = "ASM-0001";

function asset(overrides: Partial<AssetRow> = {}): AssetRow {
  return {
    id: "a-000001",
    ticket: ID,
    filename: "shot.png",
    mime: "image/png",
    kind: "image",
    size: 1234,
    sha256: "ab".repeat(32),
    caption: "the bug",
    reference: "![the bug](assets/shot.png)",
    created_at: "2026-09-09T00:00:00Z",
    deleted_at: null,
    ...overrides,
  };
}

let toasts: string[];
let cleanup: (() => void) | undefined;

function mount(assets: AssetRow[]): HTMLElement {
  const mounted = mountInto(AssetsPanel, {
    id: ID,
    assets,
    onToast: (text: string) => toasts.push(text),
  });
  cleanup = mounted.destroy;
  return mounted.target;
}

function fetchPong(
  reply: (input: RequestInfo | URL, init?: RequestInit) => Response | Promise<Response>,
): void {
  vi.stubGlobal("fetch", vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => reply(input, init)));
}

beforeEach(() => {
  toasts = [];
  resetQueries();
  navigate(`/ASM/t/${ID}`); // the byte URLs name the route's project
});

afterEach(() => {
  cleanup?.();
  vi.unstubAllGlobals();
});

describe("AssetsPanel", () => {
  it("renders an empty-state invitation and an add affordance", () => {
    const host = mount([]);
    expect(host.querySelector('[data-testid="assets-panel"]')).not.toBeNull();
    expect(host.textContent).toContain("No assets yet");
    expect(host.querySelector('[data-testid="asset-add"]')).not.toBeNull();
  });

  it("renders image thumbnails against the byte route with alt text", () => {
    const host = mount([asset()]);
    const img = host.querySelector<HTMLImageElement>("li img");
    // TCK-nmah: the project is in the URL — an <img> sends no header.
    expect(img?.getAttribute("src")).toBe(`/api/projects/ASM/tasks/${ID}/assets/a-000001`);
    expect(img?.getAttribute("alt")).toBe("the bug");
    expect(host.textContent).toContain("shot.png");
    expect(host.textContent).toContain("1.2 KiB");
    expect(host.textContent).toContain("abababab");
  });

  it("renders non-inline mimes as download rows, not thumbnails", () => {
    const host = mount([
      asset({
        mime: "application/octet-stream",
        kind: "other",
        filename: "dump.bin",
        reference: "[the bug](assets/dump.bin)",
      }),
    ]);
    expect(host.querySelector("li img")).toBeNull();
    const link = host.querySelector<HTMLAnchorElement>("li a.file");
    expect(link?.getAttribute("href")).toBe(`/api/projects/ASM/tasks/${ID}/assets/a-000001`);
    expect(link?.getAttribute("rel")).toContain("noopener");
    expect(host.textContent).toContain("dump.bin");
  });

  it("copy-markdown writes the canonical relative reference", async () => {
    const writeText = vi.fn<() => Promise<void>>(() => Promise.resolve());
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    const host = mount([asset()]);
    const button = host.querySelector<HTMLButtonElement>('[data-testid="asset-copy-a-000001"]');
    button?.click();
    await vi.waitFor(() => expect(writeText).toHaveBeenCalledWith("![the bug](assets/shot.png)"));
    await vi.waitFor(() => expect(toasts[0]).toContain("![the bug](assets/shot.png)"));
  });

  it("copy-markdown writes the server's link reference for a non-image (TCK-4wqq)", async () => {
    const writeText = vi.fn<() => Promise<void>>(() => Promise.resolve());
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    const host = mount([
      asset({
        filename: "my mock.html",
        mime: "text/html",
        kind: "html",
        caption: null,
        reference: "[my mock.html](assets/my%20mock.html)",
      }),
    ]);
    expect(host.querySelector("li img")).toBeNull();
    host.querySelector<HTMLButtonElement>('[data-testid="asset-copy-a-000001"]')?.click();
    await vi.waitFor(() =>
      expect(writeText).toHaveBeenCalledWith("[my mock.html](assets/my%20mock.html)"),
    );
  });

  it("removal is a two-step confirm and DELETEs the asset", async () => {
    const remove = vi.fn(
      (input: RequestInfo | URL, init?: RequestInit) =>
        Promise.resolve(ok({ asset: asset({ deleted_at: "2026-09-09T01:00:00Z" }) })),
    );
    fetchPong(remove);
    const host = mount([asset()]);
    host.querySelector<HTMLButtonElement>('[data-testid="asset-remove-a-000001"]')?.click();
    flushSync();
    // Nothing deleted yet — the confirm step is showing.
    expect(remove).not.toHaveBeenCalled();
    host.querySelector<HTMLButtonElement>('[data-testid="asset-remove-confirm-a-000001"]')?.click();
    flushSync();
    await vi.waitFor(() => expect(remove).toHaveBeenCalled());
    const call = remove.mock.calls[0]!;
    expect(String(call[0])).toBe(`/api/projects/ASM/tasks/${ID}/assets/a-000001`);
    expect(call[1]?.method).toBe("DELETE");
  });

  it("caption editing PATCHes and clears to null on empty input", async () => {
    const patch = vi.fn(
      (input: RequestInfo | URL, init?: RequestInit) =>
        Promise.resolve(jsonResponse({ asset: asset({ caption: null }) })),
    );
    fetchPong(patch);
    const host = mount([asset()]);
    // The captioned row exposes the caption edit affordance.
    const captionButton = Array.from(host.querySelectorAll("button")).find((button) =>
      button.textContent === "Caption",
    );
    captionButton?.click();
    flushSync();
    const input = host.querySelector<HTMLInputElement>('[data-testid="asset-caption-input-a-000001"]');
    input!.value = "";
    input!.dispatchEvent(new Event("input", { bubbles: true }));
    input!.form?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    flushSync();
    await vi.waitFor(() => expect(patch).toHaveBeenCalled());
    const call = patch.mock.calls[0]!;
    expect(call[1]?.method).toBe("PATCH");
    expect(String(call[0])).toBe(`/api/projects/ASM/tasks/${ID}/assets/a-000001`);
    expect(call[1]?.body).toBe(JSON.stringify({ caption: null }));
  });

  it("surfaces server errors as toasts, never a crash", async () => {
    const remove = vi.fn(
      (input: RequestInfo | URL, init?: RequestInit) =>
        Promise.resolve(
          envelopeError(409, "conflict", "asset file missing — restore from git history", null),
        ),
    );
    fetchPong(remove);
    const host = mount([asset()]);
    host.querySelector<HTMLButtonElement>('[data-testid="asset-remove-a-000001"]')?.click();
    flushSync();
    host.querySelector<HTMLButtonElement>('[data-testid="asset-remove-confirm-a-000001"]')?.click();
    await vi.waitFor(() => expect(toasts.length).toBeGreaterThan(0));
    expect(toasts[0]).toContain("restore from git history");
  });

  it("readonly (TCK-c04z): thumbnails, lightbox and download stay; no upload, drop, caption or remove", () => {
    const calls: string[] = [];
    fetchPong((input, init) => {
      calls.push(`${init?.method ?? "GET"} ${String(input)}`);
      return ok({});
    });
    const mounted = mountInto(AssetsPanel, {
      id: ID,
      assets: [
        asset(),
        asset({
          id: "a-000002",
          filename: "log.txt",
          mime: "text/plain",
          kind: "text",
          caption: null,
          reference: "[log.txt](assets/log.txt)",
        }),
      ],
      onToast: (text: string) => toasts.push(text),
      readonly: true,
    });
    cleanup = mounted.destroy;
    const host = mounted.target;
    for (const testid of ["asset-add", "asset-add-input", "asset-remove-a-000001", "asset-remove-a-000002"]) {
      expect(host.querySelector(`[data-testid="${testid}"]`), testid).toBeNull();
    }
    expect(host.textContent).not.toContain("Add caption");
    expect([...host.querySelectorAll("button")].map((b) => b.textContent?.trim())).not.toContain("Caption");
    // The caption still reads; Copy md and the download row stay.
    expect(host.querySelector('[data-testid="asset-caption-a-000001"]')?.textContent).toContain("the bug");
    expect(host.querySelector('[data-testid="asset-copy-a-000001"]')).not.toBeNull();
    expect(host.querySelector("a.file")?.getAttribute("href")).toBe(`/api/projects/ASM/tasks/${ID}/assets/a-000002`);
    // Dropping a file uploads nothing.
    const panel = host.querySelector('[data-testid="assets-panel"]')!;
    const drop = new Event("drop", { bubbles: true, cancelable: true }) as Event & { dataTransfer: unknown };
    drop.dataTransfer = { files: [new File(["x"], "x.png", { type: "image/png" })] };
    panel.dispatchEvent(drop);
    flushSync();
    expect(calls).toEqual([]);
    // The lightbox still opens.
    host.querySelector<HTMLButtonElement>("button.thumb")!.click();
    flushSync();
    expect(document.querySelector('[data-testid="asset-lightbox"]')).not.toBeNull();
  });
});
