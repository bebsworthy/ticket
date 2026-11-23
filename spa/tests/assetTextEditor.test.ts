// AssetTextEditor (TCK-sf0w) over jsdom: loading, Save as a conditional PUT
// of the same encoding, the 412 prompt's three answers, the unsaved-close
// prompt, the preview of the unsaved text, and what is read-only. The
// dialog in a browser is e2e/assets.spec.ts.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AssetTextEditor from "../src/components/assets/AssetTextEditor.svelte";
import type { AssetRow } from "../src/api/types.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { fakeXhr, type FakeXhr } from "./fakeXhr.ts";
import { mountInto, navigate, ok, settled } from "./helpers.ts";

const ID = "ATE-0001";
const SHA = "ab".repeat(32);
const NEWER = "cd".repeat(32);
const MIB = 1024 * 1024;

function asset(overrides: Partial<AssetRow> = {}): AssetRow {
  return {
    id: "a-000001",
    ticket: ID,
    filename: "notes.txt",
    mime: "text/plain",
    kind: "text",
    size: 8,
    sha256: SHA,
    caption: null,
    reference: "[notes.txt](assets/notes.txt)",
    version: 2,
    former_names: [],
    created_at: "2026-11-20T00:00:00Z",
    updated_at: "2026-11-20T00:00:00Z",
    deleted_at: null,
    ...overrides,
  };
}

const URL_OF = `/api/projects/ATE/tasks/${ID}/assets/a-000001`;
const bytes = (text: string): Uint8Array<ArrayBuffer> => new TextEncoder().encode(text);

let sent: FakeXhr[];
let served: Uint8Array<ArrayBuffer>;
let saved: AssetRow[];
let closed: number;
let cleanup: (() => void) | undefined;

function open(body: string | Uint8Array<ArrayBuffer>, overrides: Partial<AssetRow> = {}): void {
  served = typeof body === "string" ? bytes(body) : body;
  const row = asset({ size: served.length, ...overrides });
  cleanup = mountInto(AssetTextEditor, {
    ticketId: ID,
    code: "ATE",
    asset: row,
    assetUrls: new Map([[row.filename, `${URL_OF}?v=${SHA.slice(0, 8)}`]]),
    scheme: "light" as const,
    onSaved: (next: AssetRow) => saved.push(next),
    onClose: () => (closed += 1),
  }).destroy;
}

const q = <T extends HTMLElement = HTMLElement>(testid: string): T | null => document.querySelector<T>(`[data-testid="${testid}"]`);
const text = (testid: string): string | undefined => q(testid)?.textContent?.replace(/\s+/g, " ").trim();
const area = (): HTMLTextAreaElement | null => q<HTMLTextAreaElement>("asset-editor-text");
const saveButton = (): HTMLButtonElement | null => q<HTMLButtonElement>("asset-editor-save");
const loaded = (): Promise<void> => settled(() => expect(area()).not.toBeNull());

function type(value: string): void {
  area()!.value = value;
  area()!.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}
function press(key: string, init: KeyboardEventInit = {}): KeyboardEvent {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
  (area() ?? q("asset-editor")!).dispatchEvent(event);
  flushSync();
  return event;
}
function click(testid: string): void {
  q(testid)!.click();
  flushSync();
}
/** The bytes of a request body. */
const body = (blob: Blob | null): Promise<number[]> =>
  new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve([...new Uint8Array(reader.result as ArrayBuffer)]);
    reader.onerror = () => reject(reader.error);
    reader.readAsArrayBuffer(blob!);
  });
/** Answer the newest save: it became `version`. */
async function accept(version: number): Promise<void> {
  const xhr = sent.at(-1)!;
  xhr.ok({ asset: asset({ version, sha256: `0${version}`.repeat(32), size: xhr.body!.size }), previous: {}, reference: "" });
  await settled(() => expect(saved.at(-1)?.version).toBe(version));
}

beforeEach(() => {
  saved = [];
  closed = 0;
  resetQueries();
  navigate(`/ATE/t/${ID}`);
  sent = fakeXhr();
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith("/versions")) {
        return ok({
          asset: asset({ version: 3 }),
          versions: [
            { n: 3, sha256: NEWER, sha8: "cdcdcdcd", size: 5, at: new Date(Date.now() - 120_000).toISOString(), by: "agent:claude for Ada", name: "notes.txt" },
            { n: 2, sha256: SHA, sha8: "abababab", size: 8, at: "2026-11-20T00:00:00Z", by: "Ada", name: "notes.txt" },
          ],
        });
      }
      return url.startsWith(URL_OF) ? new Response(served, { status: 200 }) : ok({});
    }),
  );
});
afterEach(() => {
  cleanup?.();
  cleanup = undefined;
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

describe("load and save", () => {
  it("opens the text focused, its version and size in the header", async () => {
    open("one\ntwo\n");
    await loaded();
    expect(area()!.value).toBe("one\ntwo\n");
    expect(document.activeElement).toBe(area());
    expect(text("asset-editor-title")).toBe("notes.txt");
    expect(text("asset-editor-meta")).toBe("Editing v2 · 8 B");
    expect(text("asset-editor-status")).toBe("Text · UTF-8 · 2 lines");
    expect(saveButton()!.disabled).toBe(true);
    expect(q("asset-editor-preview")).toBeNull(); // plain text has none
  });

  it("Save PUTs the text over the version it opened and stays open on the new one", async () => {
    open("one\n");
    await loaded();
    type("one!\n");
    expect(text("asset-editor-meta")).toContain("unsaved changes");
    click("asset-editor-save");
    expect([sent[0]!.method, sent[0]!.url, sent[0]!.headers]).toEqual(["PUT", URL_OF, { "If-Match": `"${SHA}"` }]);
    expect(await body(sent[0]!.body)).toEqual([...bytes("one!\n")]);
    await accept(3);
    expect(closed).toBe(0);
    expect(text("asset-editor-version")).toBe("v3");
    expect(saveButton()!.disabled).toBe(true);
    // The next save replaces what this one wrote.
    type("two\n");
    click("asset-editor-save");
    expect(sent[1]!.headers["If-Match"]).toBe(`"${"03".repeat(32)}"`);
  });

  it("⌘S and Ctrl+S save and never reach the page", async () => {
    open("one\n");
    await loaded();
    const heard = vi.fn();
    window.addEventListener("keydown", heard);
    type("two\n");
    expect(press("s", { metaKey: true }).defaultPrevented).toBe(true);
    await accept(3);
    type("three\n");
    press("s", { ctrlKey: true });
    window.removeEventListener("keydown", heard);
    expect(sent).toHaveLength(2);
    expect(heard).not.toHaveBeenCalled();
  });

  it("keeps a BOM and CRLF line ends", async () => {
    open(new Uint8Array([0xef, 0xbb, 0xbf, ...bytes("a\r\nb\r\n")]));
    await loaded();
    expect(area()!.value).toBe("a\nb\n");
    type("a\nc\n");
    click("asset-editor-save");
    expect(await body(sent[0]!.body)).toEqual([0xef, 0xbb, 0xbf, ...bytes("a\r\nc\r\n")]);
  });

  it("another failure shows its message and keeps the text", async () => {
    open("one\n");
    await loaded();
    type("two\n");
    click("asset-editor-save");
    sent[0]!.refuse(500, "internal", "disk full");
    await settled(() => expect(text("asset-editor-notice")).toBe("disk full"));
    expect(area()!.value).toBe("two\n");
    expect(saveButton()!.disabled).toBe(false);
  });

  it("a text that cannot be fetched says so", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("gone", { status: 404 })));
    open("x");
    await settled(() => expect(q("asset-editor")!.querySelector('[role="alert"]')).not.toBeNull());
    expect(area()).toBeNull();
  });
});

describe("a save over someone else's version (412)", () => {
  async function stale(): Promise<void> {
    open("one\n");
    await loaded();
    type("mine\n");
    click("asset-editor-save");
    sent[0]!.refuse(412, "conflict", "notes.txt changed", { current_sha256: NEWER });
    await settled(() => expect(q("asset-editor-conflict")).not.toBeNull());
  }

  it("writes nothing and says which version, whose and when", async () => {
    await stale();
    expect(text("asset-editor-conflict")).toContain(
      "Changed elsewhere. notes.txt is now v3 (agent · claude, 2m ago). Your save was not written.",
    );
    expect(text("asset-editor-reload")).toBe("Reload v3");
    expect(text("asset-editor-overwrite")).toBe("Overwrite as v4");
    expect(saveButton()!.disabled).toBe(true);
    press("s", { metaKey: true });
    expect(sent).toHaveLength(1);
    expect(saved).toEqual([]);
  });

  it("Overwrite sends the edit over the current version", async () => {
    await stale();
    click("asset-editor-overwrite");
    expect(sent[1]!.headers["If-Match"]).toBe(`"${NEWER}"`);
    expect(await body(sent[1]!.body)).toEqual([...bytes("mine\n")]);
    await accept(4);
    expect(q("asset-editor-conflict")).toBeNull();
  });

  it("Reload drops the edit for the current text", async () => {
    await stale();
    served = bytes("theirs");
    click("asset-editor-reload");
    await settled(() => expect(area()?.value).toBe("theirs"));
    expect(text("asset-editor-meta")).toBe("Editing v3 · 5 B");
    type("theirs, mine");
    click("asset-editor-save");
    expect(sent[1]!.headers["If-Match"]).toBe(`"${NEWER}"`);
  });

  it("Keep editing puts it off: the next save asks again", async () => {
    await stale();
    click("asset-editor-keep");
    expect(q("asset-editor-conflict")).toBeNull();
    expect(area()!.value).toBe("mine\n");
    click("asset-editor-save");
    expect(sent[1]!.headers["If-Match"]).toBe(`"${SHA}"`);
  });
});

describe("closing", () => {
  it("with nothing unsaved closes at once: Cancel, the ×, Esc", async () => {
    open("one\n");
    await loaded();
    click("asset-editor-cancel");
    click("asset-editor-close");
    press("Escape");
    expect(closed).toBe(3);
  });

  it("with unsaved changes asks: Keep editing stays, Discard closes; Esc takes the question back", async () => {
    open("one\n");
    await loaded();
    type("two\n");
    press("Escape");
    expect(text("asset-editor-unsaved")).toContain("Unsaved changes. Close and lose them?");
    expect(closed).toBe(0);
    click("asset-editor-stay");
    expect(q("asset-editor-unsaved")).toBeNull();
    click("asset-editor-close");
    press("Escape");
    expect(q("asset-editor-unsaved")).toBeNull();
    click("asset-editor-cancel");
    click("asset-editor-discard");
    expect(closed).toBe(1);
    expect(sent).toEqual([]);
  });

  it("a tab close asks too, only with unsaved changes", async () => {
    open("one\n");
    await loaded();
    const leave = (): boolean => {
      const event = new Event("beforeunload", { cancelable: true });
      window.dispatchEvent(event);
      return event.defaultPrevented;
    };
    expect(leave()).toBe(false);
    type("two\n");
    expect(leave()).toBe(true);
  });
});

describe("preview", () => {
  it("shows the unsaved text, rendered", async () => {
    open("# One\n", { filename: "notes.md", kind: "markdown", mime: "text/markdown" });
    await loaded();
    await settled(() => expect(q("asset-editor-preview")!.querySelector("h1")?.textContent).toBe("One"));
    type("# Two\n");
    await settled(() => expect(q("asset-editor-preview")!.querySelector("h1")?.textContent).toBe("Two"));
    expect(sent).toEqual([]);
  });

  it("HTML previews in a frame with every sandbox token off and no scripts by CSP", async () => {
    open("<h1>hi</h1><script>alert(1)</script>", { filename: "page.html", kind: "html", mime: "text/html" });
    await loaded();
    const frame = q("asset-editor-preview")!.querySelector("iframe")!;
    expect(frame.getAttribute("sandbox")).toBe("");
    expect(frame.getAttribute("srcdoc")).toContain("default-src 'none'");
    expect(frame.hasAttribute("src")).toBe(false);
  });
});

describe("read-only", () => {
  it.each([
    ["over 1 MiB", "x".repeat(MIB + 1), "Over 1 MiB: download to edit."],
    ["binary bytes", new Uint8Array([0x41, 0x00, 0x42]), "Not text: download to edit."],
    ["not UTF-8", new Uint8Array([...bytes("caf"), 0xe9, ...bytes(" au lait, a Latin-1 file\n".repeat(4))]), "Not valid UTF-8: download to edit."],
  ])("%s", async (_name, content, notice) => {
    open(content);
    await loaded();
    expect(text("asset-editor-notice")).toBe(notice);
    expect(area()!.readOnly).toBe(true);
    expect(saveButton()).toBeNull();
    expect(text("asset-editor-meta")).toContain("read-only");
    press("s", { metaKey: true });
    expect(sent).toEqual([]);
  });

  it("exactly 1 MiB can be edited", async () => {
    open("x".repeat(MIB));
    await loaded();
    expect(q("asset-editor-notice")).toBeNull();
    expect(area()!.readOnly).toBe(false);
  });
});
