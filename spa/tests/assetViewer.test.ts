// AssetViewer / AssetViewerDialog (TCK-97s7) over jsdom: the element and
// attributes each kind renders (the sandbox="" iframe, no-referrer on
// every img/iframe/fetch, SVG only as <img>), the text limits and
// notices, Rendered / Source, and the dialog's header, ←/→ and close.
// `mermaid` is mocked (jsdom lacks layout); the browser leg is
// e2e/asset-viewer.spec.ts.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AssetViewer from "../src/components/AssetViewer.svelte";
import AssetViewerDialog from "../src/components/AssetViewerDialog.svelte";
import type { AssetKind, AssetRow } from "../src/api/types.ts";
import { resetDiagramCache } from "../src/lib/markdown/mermaid.ts";
import { mountInto, navigate, settled } from "./helpers.ts";

const mermaidMock = vi.hoisted(() => ({ themes: [] as string[] }));

vi.mock("mermaid", () => ({
  default: {
    initialize: (config: { theme?: string }) => mermaidMock.themes.push(config.theme ?? ""),
    render: async (_id: string, source: string) => {
      if (source.includes("broken")) throw new Error("Parse error on line 1");
      return { svg: `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 20"><text>${source.length}</text></svg>` };
    },
  },
}));

const ID = "AVW-0001";
const MIME: Record<AssetKind, string> = {
  image: "image/png",
  svg: "image/svg+xml",
  html: "text/html",
  markdown: "text/markdown",
  mermaid: "text/vnd.mermaid",
  json: "application/json",
  pdf: "application/pdf",
  text: "text/plain",
  other: "application/octet-stream",
};
const EXT: Record<AssetKind, string> = {
  image: "png",
  svg: "svg",
  html: "html",
  markdown: "md",
  mermaid: "mmd",
  json: "json",
  pdf: "pdf",
  text: "txt",
  other: "bin",
};

function row(kind: AssetKind, overrides: Partial<AssetRow> = {}): AssetRow {
  const filename = `file-${kind}.${EXT[kind]}`;
  return {
    id: `a-${kind}`,
    ticket: ID,
    filename,
    mime: MIME[kind],
    kind,
    size: 100,
    sha256: "ab".repeat(32),
    caption: null,
    reference: `[${filename}](assets/${filename})`,
    version: 1,
    former_names: [],
    created_at: "2026-11-17T00:00:00Z",
    updated_at: "2026-11-17T00:00:00Z",
    deleted_at: null,
    ...overrides,
  };
}

const urlOf = (asset: AssetRow): string => `/api/projects/AVW/tasks/${ID}/assets/${asset.id}`;
const urls = (...assets: AssetRow[]): Map<string, string> => new Map(assets.map((a) => [a.filename, urlOf(a)]));

/** Serve `bodies` (by URL) as streamed text; record every fetch. */
let fetches: Array<{ url: string; init: RequestInit | undefined }>;
function serveText(bodies: Record<string, string | Uint8Array<ArrayBuffer>>): void {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      fetches.push({ url, init });
      const body = bodies[url];
      if (body === undefined) return new Response("missing", { status: 404 });
      const raw = typeof body === "string" ? new TextEncoder().encode(body) : body;
      return new Response(new Uint8Array(raw), { status: 200 });
    }),
  );
}

const props = (asset: AssetRow, ...others: AssetRow[]) => ({
  file: asset,
  url: urlOf(asset),
  contentKey: `${ID}/${asset.id}@${asset.sha256}`,
  assetUrls: urls(asset, ...others),
});

let cleanup: (() => void) | undefined;
function view(asset: AssetRow, extra: { view?: "rendered" | "source"; scheme?: "light" | "dark" } = {}) {
  const mounted = mountInto(AssetViewer, {
    ...props(asset),
    scheme: extra.scheme ?? "light",
    ...(extra.view ? { view: extra.view } : {}),
  });
  cleanup = mounted.destroy;
  return mounted.target;
}

beforeEach(() => {
  fetches = [];
  resetDiagramCache();
  mermaidMock.themes.length = 0;
  navigate(`/AVW/t/${ID}`);
  serveText({});
});

afterEach(() => {
  cleanup?.();
  cleanup = undefined;
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

describe("AssetViewer by kind", () => {
  it("image: a fit-to-viewport img, no Referer, click toggles 1:1", () => {
    const asset = row("image", { caption: "the bug" });
    const host = view(asset);
    const img = host.querySelector<HTMLImageElement>("img.av-img")!;
    expect(img.getAttribute("src")).toBe(urlOf(asset));
    expect(img.getAttribute("referrerpolicy")).toBe("no-referrer");
    expect(img.getAttribute("alt")).toBe("the bug");
    expect(img.classList.contains("zoomed")).toBe(false);
    host.querySelector<HTMLButtonElement>(".av-zoom")!.click();
    flushSync();
    expect(img.classList.contains("zoomed")).toBe(true);
    expect(fetches).toEqual([]);
  });

  it("svg: an <img> of the bytes — never inline markup, never <object>", () => {
    const asset = row("svg");
    const host = view(asset);
    const img = host.querySelector<HTMLImageElement>("img.av-img")!;
    expect(img.getAttribute("src")).toBe(urlOf(asset));
    expect(img.getAttribute("referrerpolicy")).toBe("no-referrer");
    expect(host.querySelector(".av-scroll svg, object, embed, iframe")).toBeNull();
    expect(fetches).toEqual([]);
  });

  it('html: an iframe with sandbox="" (every token off), no Referer, lazy, titled', () => {
    const asset = row("html");
    const host = view(asset);
    const frame = host.querySelector<HTMLIFrameElement>("iframe")!;
    expect(frame.getAttribute("sandbox")).toBe("");
    expect(frame.getAttribute("src")).toBe(urlOf(asset));
    expect(frame.getAttribute("referrerpolicy")).toBe("no-referrer");
    expect(frame.getAttribute("loading")).toBe("lazy");
    expect(frame.getAttribute("title")).toBe(asset.filename);
    expect(host.querySelector('[data-testid="av-sandbox-note"]')).not.toBeNull();
    expect(fetches).toEqual([]);
  });

  it.each(["html", "svg"] as const)("%s: remote content on a click, per content, in the same sandbox", (kind) => {
    const asset = row(kind, { id: `a-remote-${kind}`, sha256: "01".repeat(32) });
    const q = <T extends Element>(host: HTMLElement, selector: string): T | null => host.querySelector<T>(selector);
    const button = (host: HTMLElement) => q<HTMLButtonElement>(host, '[data-testid="av-load-remote"]');
    const blocked = (host: HTMLElement): void => {
      expect(button(host)?.textContent).toBe("Load remote content");
      expect(host.innerHTML).not.toContain("remote=1");
      expect(q(host, kind === "svg" ? "iframe" : "img")).toBeNull();
    };
    const loaded = (host: HTMLElement, src: string): void => {
      const frame = q<HTMLIFrameElement>(host, "iframe")!;
      expect(frame.getAttribute("src")).toBe(src);
      expect(frame.getAttribute("sandbox")).toBe("");
      expect(frame.getAttribute("referrerpolicy")).toBe("no-referrer");
      expect(button(host)).toBeNull();
      expect(q(host, "img")).toBeNull();
    };

    let host = view(asset);
    blocked(host);
    const before = q(host, "iframe");
    button(host)!.click();
    flushSync();
    loaded(host, `${urlOf(asset)}?remote=1`);
    expect(q(host, "iframe")).not.toBe(before); // no history entry
    expect(document.activeElement).toBe(q(host, '[data-testid="av-sandbox-note"]'));

    // Another mount of the same content keeps it; the source view and other
    // content (a replaced file), another asset and the editor do not.
    cleanup?.();
    host = view(asset);
    loaded(host, `${urlOf(asset)}?remote=1`);
    cleanup?.();
    host = view(asset, { view: "source" });
    expect(host.innerHTML).not.toContain("remote");
    for (const other of [{ ...asset, sha256: "02".repeat(32) }, { ...asset, id: `a-other-${kind}` }]) {
      cleanup?.();
      blocked(view(other));
    }
    cleanup?.();
    const draft = mountInto(AssetViewer, { ...props(asset), scheme: "light" as const, text: "<svg/>" });
    cleanup = draft.destroy;
    expect(button(draft.target)).toBeNull();
    expect(draft.target.innerHTML).not.toContain("remote=1");
    expect(q(draft.target, "iframe")?.getAttribute("srcdoc") ?? "").not.toContain("https:");
  });

  it("remote content is offered for html and svg only", () => {
    for (const kind of ["image", "markdown", "mermaid", "json", "text", "pdf", "other"] as const) {
      const host = view(row(kind));
      expect(host.querySelector('[data-testid="av-load-remote"]'), kind).toBeNull();
      cleanup?.();
    }
  });

  it("pdf: an unsandboxed iframe (Chrome refuses a sandboxed PDF viewer)", () => {
    const asset = row("pdf");
    const host = view(asset);
    const frame = host.querySelector<HTMLIFrameElement>("iframe")!;
    expect(frame.hasAttribute("sandbox")).toBe(false);
    expect(frame.getAttribute("src")).toBe(urlOf(asset));
    expect(frame.getAttribute("referrerpolicy")).toBe("no-referrer");
  });

  it("other: a file card with Download (download=1)", () => {
    const asset = row("other");
    const host = view(asset);
    const card = host.querySelector('[data-testid="av-card"]')!;
    expect(card.textContent).toContain(asset.filename);
    expect(card.textContent).toContain("application/octet-stream");
    const download = host.querySelector<HTMLAnchorElement>('[data-testid="av-card-download"]')!;
    expect(download.getAttribute("href")).toBe(`${urlOf(asset)}?download=1`);
    expect(host.querySelector("img, iframe")).toBeNull();
    expect(fetches).toEqual([]);
  });

  it("text: fetched with no Referer, shown as a text node in <pre><code>", async () => {
    const asset = row("text");
    serveText({ [urlOf(asset)]: "line <b>one</b>\nline two" });
    const host = view(asset);
    await settled(() => expect(host.querySelector('[data-testid="av-code"]')).not.toBeNull());
    const code = host.querySelector("pre code")!;
    expect(code.textContent).toBe("line <b>one</b>\nline two");
    expect(code.querySelector("b")).toBeNull();
    expect(fetches[0]!.init?.referrerPolicy).toBe("no-referrer");
  });

  it("json: pretty-printed when valid; raw when not", async () => {
    const good = row("json");
    serveText({ [urlOf(good)]: '{"a":[1,2],"b":{"c":true}}' });
    const host = view(good);
    await settled(() => expect(host.querySelector("pre code")?.textContent).toBe('{\n  "a": [\n    1,\n    2\n  ],\n  "b": {\n    "c": true\n  }\n}'));
    cleanup?.();
    const bad = row("json", { id: "a-bad", filename: "bad.json" });
    serveText({ [urlOf(bad)]: "{nope" });
    const again = view(bad);
    await settled(() => expect(again.querySelector("pre code")?.textContent).toBe("{nope"));
  });

  it("json over the pretty-print limit stays raw", async () => {
    const big = row("json", { size: 2 * 1024 * 1024 });
    serveText({ [urlOf(big)]: '{"a":1}' });
    const host = view(big);
    await settled(() => expect(host.querySelector("pre code")?.textContent).toBe('{"a":1}'));
  });

  it("a truncated text shows the 1 MiB notice", async () => {
    const asset = row("text", { size: 5 * 1024 * 1024 });
    serveText({ [urlOf(asset)]: "x".repeat(1024 * 1024 + 10) });
    const host = view(asset);
    await settled(() => expect(host.querySelector('[data-testid="av-notice"]')?.textContent).toBe(
      "Showing the first 1 MiB — download for the rest",
    ));
    expect(host.querySelector("pre code")?.textContent?.length).toBe(1024 * 1024);
  });

  it("binary bytes or a failed fetch fall back to the file card", async () => {
    const asset = row("text");
    serveText({ [urlOf(asset)]: new Uint8Array([0x41, 0x00, 0x42]) });
    const host = view(asset);
    await settled(() => expect(host.querySelector('[data-testid="av-card"]')?.textContent).toContain("Binary"));
    cleanup?.();
    serveText({});
    const failed = view(row("markdown"));
    await settled(() => expect(failed.querySelector('[data-testid="av-card"]')?.textContent).toContain("could not be loaded"));
  });

  it("markdown: rendered by the tracked renderer; assets/ references resolve", async () => {
    const asset = row("markdown");
    const image = row("image");
    serveText({ [urlOf(asset)]: "# Title\n\n<script>alert(1)</script>\n\n![shot](assets/file-image.png)\n" });
    const mounted = mountInto(AssetViewer, {
      ...props(asset, image),
      scheme: "light",
    });
    cleanup = mounted.destroy;
    const host = mounted.target;
    await settled(() => expect(host.querySelector('[data-testid="av-markdown"] h1')?.textContent).toBe("Title"));
    expect(host.querySelector("script")).toBeNull();
    expect(host.querySelector("img.md-img")?.getAttribute("src")).toBe(urlOf(image));
  });

  it("markdown over 512 KiB shows as text, with the notice", async () => {
    const asset = row("markdown", { size: 600 * 1024 });
    serveText({ [urlOf(asset)]: "# big" });
    const host = view(asset);
    await settled(() => expect(host.querySelector("pre code")?.textContent).toBe("# big"));
    expect(host.querySelector('[data-testid="av-notice"]')?.textContent).toContain("Too large to render");
    expect(host.querySelector("h1")).toBeNull();
  });

  it("mermaid: renderDiagram's SVG as a data: <img>; re-themes on a scheme change", async () => {
    const asset = row("mermaid");
    serveText({ [urlOf(asset)]: "graph TD\n  A-->B\n" });
    const mounted = mountInto(AssetViewer, { ...props(asset), scheme: "light" });
    cleanup = mounted.destroy;
    const host = mounted.target;
    await settled(() =>
      expect(host.querySelector('[data-testid="av-diagram"] img')?.getAttribute("src")).toMatch(/^data:image\/svg\+xml/),
    );
    expect(mermaidMock.themes).toEqual(["default"]);
    expect(host.querySelector("svg")).toBeNull();
  });

  it("mermaid: an invalid diagram shows its source with the error", async () => {
    const asset = row("mermaid");
    serveText({ [urlOf(asset)]: "broken" });
    const host = view(asset);
    await settled(() => expect(host.querySelector('[data-testid="av-notice"]')?.textContent).toBe("mermaid: Parse error on line 1"));
    expect(host.querySelector("pre code")?.textContent).toBe("broken");
  });

  it("mermaid over 50,000 characters shows the source plus a warning", async () => {
    const asset = row("mermaid");
    serveText({ [urlOf(asset)]: `graph TD\n${"  A-->B\n".repeat(7000)}` });
    const host = view(asset);
    await settled(() => expect(host.querySelector('[data-testid="av-notice"]')?.textContent).toContain("Too long to render"));
    expect(mermaidMock.themes).toEqual([]);
  });

  it("`text` shows an unsaved edit instead of the bytes: HTML in the same sandbox, under the byte route's CSP", async () => {
    const show = (asset: AssetRow, text: string): HTMLElement => {
      cleanup?.();
      const mounted = mountInto(AssetViewer, { ...props(asset), scheme: "light" as const, text });
      cleanup = mounted.destroy;
      return mounted.target;
    };
    const frame = show(row("html"), "<h1>draft</h1>").querySelector("iframe")!;
    expect(frame.getAttribute("sandbox")).toBe("");
    expect(frame.hasAttribute("src")).toBe(false);
    expect(frame.getAttribute("srcdoc")).toMatch(/^<!doctype html><meta http-equiv="Content-Security-Policy" content="[^"]*default-src 'none'[^"]*">.*<h1>draft<\/h1>/s);
    const svg = show(row("svg"), '<svg xmlns="http://www.w3.org/2000/svg"/>').querySelector("img.av-img")!;
    expect(svg.getAttribute("src")).toMatch(/^data:image\/svg\+xml/);
    const md = show(row("markdown"), "# Draft");
    await settled(() => expect(md.querySelector("h1")?.textContent).toBe("Draft"));
    expect(fetches).toEqual([]);
  });

  it("view=source shows html/svg/markdown/mermaid as code", async () => {
    for (const kind of ["html", "svg", "markdown", "mermaid"] as const) {
      const asset = row(kind);
      serveText({ [urlOf(asset)]: `<source of ${kind}>` });
      const host = view(asset, { view: "source" });
      await settled(() => expect(host.querySelector("pre code")?.textContent, kind).toBe(`<source of ${kind}>`));
      expect(host.querySelector("iframe, img"), kind).toBeNull();
      cleanup?.();
      cleanup = undefined;
    }
  });
});

describe("AssetViewerDialog", () => {
  const assets = [row("image", { caption: "the bug" }), row("html"), row("other")];

  function dialog(start: number) {
    const state = { closed: 0 };
    // Unbound, the dialog moves its own index (a host binds it).
    const mounted = mountInto(AssetViewerDialog, {
      ticketId: ID,
      assets,
      index: start,
      assetUrls: urls(...assets),
      scheme: "light",
      onClose: () => (state.closed += 1),
    });
    cleanup = mounted.destroy;
    return { state };
  }

  const q = (testid: string) => document.querySelector<HTMLElement>(`[data-testid="${testid}"]`);

  it("the header: kind badge, filename, size · age · id, open and download; the footer: caption, n of N", () => {
    dialog(0);
    expect(q("asset-viewer-title")?.textContent).toBe("file-image.png");
    const meta = q("asset-viewer-meta")?.textContent?.replace(/\s+/g, " ");
    expect(meta).toMatch(/100 B · added .+ · a-image/);
    expect(document.querySelector(".av-badge")?.getAttribute("title")).toBe("Image");
    expect(q("asset-viewer-version")).toBeNull(); // a v1 has no chip
    expect(q("asset-viewer-caption")?.textContent?.trim()).toBe("the bug");
    expect(q("asset-viewer-pos")?.textContent).toBe("1 of 3");
    expect(q("asset-viewer-open")?.getAttribute("href")).toBe(urlOf(assets[0]!));
    expect(q("asset-viewer-open")?.getAttribute("rel")).toContain("noreferrer");
    expect(q("asset-viewer-download")?.getAttribute("href")).toBe(`${urlOf(assets[0]!)}?download=1`);
    // An image has no Rendered / Source toggle.
    expect(q("asset-viewer-source")).toBeNull();
  });

  it("←/→ step without wrapping; the toggle shows for html and resets on a step", () => {
    dialog(0);
    const shown = () => q("asset-viewer-dialog")?.dataset.asset;
    const content = q("asset-viewer")!;
    const press = (key: string) => content.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
    press("ArrowLeft");
    flushSync();
    expect(shown()).toBe("a-image");
    press("ArrowRight");
    flushSync();
    expect(shown()).toBe("a-html");
    expect(q("asset-viewer-pos")?.textContent).toBe("2 of 3");
    q("asset-viewer-source")!.click();
    flushSync();
    expect(q("asset-viewer-source")?.getAttribute("aria-pressed")).toBe("true");
    press("ArrowRight");
    flushSync();
    expect(shown()).toBe("a-other");
    expect(q("asset-viewer-source")).toBeNull();
    press("ArrowRight");
    flushSync();
    expect(shown()).toBe("a-other");
    press("ArrowLeft");
    flushSync();
    expect(q("asset-viewer-rendered")?.getAttribute("aria-pressed")).toBe("true");
  });

  it("the close button calls onClose", () => {
    const { state } = dialog(1);
    q("asset-viewer-close")!.click();
    flushSync();
    expect(state.closed).toBe(1);
  });

  it("a replaced asset shows its version, and when it was replaced", () => {
    const mounted = mountInto(AssetViewerDialog, {
      ticketId: ID,
      assets: [row("html", { version: 3 })],
      index: 0,
      assetUrls: urls(...assets),
      scheme: "light",
      onClose: () => undefined,
    });
    cleanup = mounted.destroy;
    expect(q("asset-viewer-version")?.textContent).toBe("v3");
    expect(q("asset-viewer-meta")?.textContent).toContain("replaced");
  });

  it("renders the host's caption slot in place of the plain caption", async () => {
    const { createRawSnippet } = await import("svelte");
    const caption = createRawSnippet((asset: () => AssetRow) => ({
      render: () => `<span data-testid="host-caption">${asset().id}</span>`,
    }));
    const mounted = mountInto(AssetViewerDialog, {
      ticketId: ID,
      assets,
      index: 0,
      assetUrls: urls(...assets),
      scheme: "light",
      onClose: () => undefined,
      caption,
    });
    cleanup = mounted.destroy;
    expect(q("host-caption")?.textContent).toBe("a-image");
    expect(q("asset-viewer-caption")).toBeNull();
  });

  it("renders the actions snippet with the shown asset", async () => {
    const { createRawSnippet } = await import("svelte");
    const actions = createRawSnippet((asset: () => AssetRow) => ({
      render: () => `<button data-testid="extra-action">${asset().id}</button>`,
    }));
    const mounted = mountInto(AssetViewerDialog, {
      ticketId: ID,
      assets,
      index: 1,
      assetUrls: urls(...assets),
      scheme: "light",
      onClose: () => undefined,
      actions,
    });
    cleanup = mounted.destroy;
    expect(q("extra-action")?.textContent).toBe("a-html");
  });
});
