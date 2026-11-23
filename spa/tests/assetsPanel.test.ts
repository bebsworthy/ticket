// AssetsPanel (TCK-sf0w) over jsdom at the component level: the rows of
// every kind, adding (pick, drop, paste) and the upload rows, the clash
// prompt, caption and rename in place, replace, removal with its undo
// window (fake timers), the keyboard map, the menu, versions and the
// read-only panel. The queue itself is assetUpload.test.ts, the editor
// assetTextEditor.test.ts; layout, focus rings and the viewer ride e2e.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AssetsPanel from "../src/components/assets/AssetsPanel.svelte";
import type { AssetKind, AssetRow } from "../src/api/types.ts";
import { removals } from "../src/lib/assetRemoval.svelte.ts";
import { resetUploads, UPLOAD_LIMIT } from "../src/lib/assetUpload.svelte.ts";
import { UNDO_MS } from "../src/lib/undo.svelte.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { fakeXhr, type FakeXhr } from "./fakeXhr.ts";
import { envelopeError, mountInto, navigate, ok, settled } from "./helpers.ts";

const ID = "ASM-0001";
const SHA = "ab".repeat(32);

const THREE_HOURS_AGO = new Date(Date.now() - 3 * 3_600_000).toISOString();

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

function asset(overrides: Partial<AssetRow> = {}): AssetRow {
  const filename = overrides.filename ?? "shot.png";
  const kind = overrides.kind ?? "image";
  return {
    id: "a-000001",
    ticket: ID,
    filename,
    mime: MIME[kind],
    kind,
    size: 1234,
    sha256: SHA,
    caption: "the bug",
    reference: `${kind === "image" || kind === "svg" ? "!" : ""}[the bug](assets/${filename})`,
    version: 1,
    former_names: [],
    created_at: THREE_HOURS_AGO,
    updated_at: THREE_HOURS_AGO,
    deleted_at: null,
    ...overrides,
  };
}

const THREE = [
  asset(),
  asset({ id: "a-000002", filename: "notes.md", kind: "markdown", version: 2, caption: null }),
  asset({ id: "a-000003", filename: "dump.bin", kind: "other" }),
];

interface Toast {
  text: string;
  actions: Array<{ label: string; run: () => void; testid?: string }>;
  ms: number | undefined;
  dismissed: boolean;
}
let toasts: Toast[];
let opened: string[];
let mounted: Array<() => void>;
let sent: FakeXhr[];
/** Every fetch that is not a GET, and what it sent. */
let writes: Array<{ method: string; url: string; body: unknown; keepalive: boolean | undefined }>;
let reply: (method: string, url: string) => Response;

function mount(assets: AssetRow[], extra: { readonly?: boolean; code?: string | null } = {}) {
  const panel = mountInto(AssetsPanel, {
    id: ID,
    code: "ASM",
    assets,
    onToast: (text: string, actions: Toast["actions"] = [], ms?: number) => {
      const toast: Toast = { text, actions, ms, dismissed: false };
      toasts.push(toast);
      return () => (toast.dismissed = true);
    },
    onOpen: (aid: string) => opened.push(aid),
    ...extra,
  });
  let live = true;
  const destroy = (): void => {
    if (live) panel.destroy();
    live = false;
  };
  mounted.push(destroy);
  return { host: panel.target, act: panel.instance.act, destroy };
}

const q = <T extends HTMLElement = HTMLElement>(testid: string, host: ParentNode = document): T | null =>
  host.querySelector<T>(`[data-testid="${testid}"]`);
const text = (testid: string, host: ParentNode = document): string | undefined =>
  q(testid, host)?.textContent?.replace(/\s+/g, " ").trim();
const openButton = (n: number): HTMLElement => q(`asset-open-a-00000${n}`)!;

function press(target: Element, key: string, init: KeyboardEventInit = {}): KeyboardEvent {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
  target.dispatchEvent(event);
  flushSync();
  return event;
}
function type(input: HTMLInputElement, value: string): void {
  input.value = value;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}
const file = (name: string, mime = "image/png"): File => new File(["abc"], name, { type: mime });
/** An event with a `files` payload (jsdom has no DataTransfer). */
function fileEvent(name: string, key: "dataTransfer" | "clipboardData", files: File[]): Event {
  const event = new Event(name, { bubbles: true, cancelable: true });
  Object.defineProperty(event, key, {
    value: { files, types: ["Files"], items: files.map(() => ({ kind: "file" })) },
  });
  return event;
}
function pick(testid: string, files: File[]): void {
  const input = q<HTMLInputElement>(testid)!;
  Object.defineProperty(input, "files", { value: files, configurable: true });
  input.dispatchEvent(new Event("change", { bubbles: true }));
  flushSync();
}
function paste(target: EventTarget, files: File[]): Event {
  const event = fileEvent("paste", "clipboardData", files);
  target.dispatchEvent(event);
  flushSync();
  return event;
}
const uploads = (): Array<string | undefined> =>
  [...document.querySelectorAll<HTMLElement>('[data-testid="asset-upload"]')].map((row) => row.dataset.name);

beforeEach(() => {
  toasts = [];
  opened = [];
  mounted = [];
  writes = [];
  reply = () => ok({});
  resetQueries();
  resetUploads();
  navigate(`/ASM/t/${ID}`);
  sent = fakeXhr();
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const method = init?.method ?? "GET";
      if (method !== "GET") {
        writes.push({
          method,
          url: String(input),
          body: typeof init?.body === "string" ? JSON.parse(init.body) : null,
          keepalive: init?.keepalive,
        });
      }
      return reply(method, String(input));
    }),
  );
});

afterEach(() => {
  for (const destroy of mounted) destroy();
  removals.flush();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

describe("rows", () => {
  it("one per asset: tile or thumbnail, name, version chip from v2, caption, kind · size · age; no sha", () => {
    const kinds = Object.keys(MIME) as AssetKind[];
    mount(kinds.map((kind, at) => asset({ id: `a-00000${at + 1}`, kind, filename: `file-${kind}`, version: at + 1 })).slice(0, 8));
    const rows = [...q("asset-list")!.querySelectorAll("li")];
    expect(rows).toHaveLength(8);
    // Raster images and SVGs show themselves; the rest a kind tile.
    expect(rows.map((row) => row.querySelector("img") !== null)).toEqual([true, true, false, false, false, false, false, false]);
    expect(text("asset-a-000003")).toContain("HTML");
    expect(q("asset-version-a-000001")).toBeNull();
    expect(text("asset-version-a-000002")).toBe("v2");
    expect(text("asset-caption-a-000001")).toBe("the bug");
    expect(text("asset-meta-a-000004")).toMatch(/^Markdown · 1\.2 KiB · 3h ago$/);
    expect(q("asset-list")!.textContent).not.toContain(SHA.slice(0, 8));
    expect(text("asset-count")).toBe("8");
  });

  it("a thumbnail names its project and version, so new bytes load (TCK-33rh)", () => {
    mount([asset({ filename: "shot.png" })]);
    const img = q("asset-a-000001")!.querySelector("img")!;
    expect(img.getAttribute("src")).toBe(`/api/projects/ASM/tasks/${ID}/assets/a-000001?v=${SHA.slice(0, 8)}`);
    expect(img.getAttribute("referrerpolicy")).toBe("no-referrer");
  });

  it("a missing caption says so; an image names its format; `other` is download only", () => {
    mount(THREE);
    expect(text("asset-caption-a-000002")).toBe("No caption");
    expect(text("asset-meta-a-000001")).toMatch(/^PNG · /);
    expect(text("asset-meta-a-000003")).toMatch(/^Other · 1\.2 KiB · 3h ago · download only$/);
  });

  it("a click anywhere on a row opens the viewer; a click on its controls does not", () => {
    mount(THREE);
    q("asset-a-000001")!.click();
    openButton(2).click();
    q("asset-copy-a-000003")!.click();
    expect(opened).toEqual(["a-000001", "a-000002"]);
  });

  it("past eight, the rest wait behind Show all", () => {
    mount(Array.from({ length: 11 }, (_, at) => asset({ id: `a-00001${at}`, filename: `f${at}.png` })));
    expect(q("asset-list")!.querySelectorAll("li")).toHaveLength(8);
    expect(text("asset-show-all")).toBe("Show all 11");
    q("asset-show-all")!.click();
    flushSync();
    expect(q("asset-list")!.querySelectorAll("li")).toHaveLength(11);
    expect(text("asset-show-all")).toBe("Show fewer");
  });

  it("copies the server's reference", async () => {
    const writeText = vi.fn<(text: string) => Promise<void>>(() => Promise.resolve());
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    mount(THREE);
    q("asset-copy-a-000001")!.click();
    q("asset-copy-a-000002")!.click();
    await settled(() => expect(toasts.map((toast) => toast.text)).toEqual(["copied: ![the bug](assets/shot.png)", "copied: [the bug](assets/notes.md)"]));
    expect(writeText.mock.calls.map(([value]) => value)).toEqual(["![the bug](assets/shot.png)", "[the bug](assets/notes.md)"]);
  });
});

describe("empty", () => {
  it("invites a drop, a pick and a paste, and names the cap", () => {
    mount([]);
    expect(text("asset-empty")).toContain("Drop files here");
    expect(text("asset-empty")).toContain("or choose files, or paste a screenshot");
    expect(text("asset-empty")).toContain("up to 16 MiB each");
    expect(q("asset-count")).toBeNull();
    expect(q("asset-list")).toBeNull();
    const click = vi.spyOn(q<HTMLInputElement>("asset-add-input")!, "click").mockImplementation(() => undefined);
    q("asset-choose")!.click();
    q("asset-add")!.click();
    expect(click).toHaveBeenCalledTimes(2);
  });
});

describe("adding", () => {
  it("pick: one row per file with its progress; cancel aborts; the asset's row takes over", async () => {
    mount([]);
    pick("asset-add-input", [file("a.png"), file("b.pdf", "application/pdf")]);
    expect(uploads()).toEqual(["a.png", "b.pdf"]);
    expect(q("asset-empty")).toBeNull();
    expect(text("asset-uploads")).toContain("Queued · 3 B");
    sent[0]!.progress(2);
    flushSync();
    expect(text("asset-upload")).toContain("Uploading · 2 of 3 B");
    expect(q("asset-upload")!.querySelector('[role="progressbar"]')?.getAttribute("aria-valuenow")).toBe("67");
    q("asset-upload-cancel")!.click();
    flushSync();
    expect(sent[0]!.aborted).toBe(true);
    expect(uploads()).toEqual(["b.pdf"]);
    await settled(() => expect(sent).toHaveLength(2));
    sent[1]!.ok({ asset: asset({ filename: "b.pdf" }), path: "", reference: "" });
    await settled(() => expect(uploads()).toEqual([]));
  });

  it("drop: the section says what would happen, then each file uploads", () => {
    mount([]);
    const panel = q("assets-panel")!;
    const files = [file("a.png"), file("b.png")];
    panel.dispatchEvent(fileEvent("dragenter", "dataTransfer", files));
    flushSync();
    expect(text("asset-drop-label")).toBe(`Drop 2 files to attach to ${ID}`);
    const over = fileEvent("dragover", "dataTransfer", files);
    panel.dispatchEvent(over);
    expect(over.defaultPrevented).toBe(true);
    panel.dispatchEvent(fileEvent("drop", "dataTransfer", files));
    flushSync();
    expect(q("asset-drop-label")).toBeNull();
    expect(uploads()).toEqual(["a.png", "b.png"]);
  });

  it("a drag that leaves, and one without files, uploads nothing", () => {
    mount([]);
    const panel = q("assets-panel")!;
    panel.dispatchEvent(fileEvent("dragenter", "dataTransfer", [file("a.png")]));
    panel.dispatchEvent(fileEvent("dragleave", "dataTransfer", [file("a.png")]));
    flushSync();
    expect(q("asset-drop-label")).toBeNull();
    const link = new Event("dragover", { bubbles: true, cancelable: true });
    Object.defineProperty(link, "dataTransfer", { value: { files: [], types: ["text/uri-list"], items: [] } });
    panel.dispatchEvent(link);
    expect(link.defaultPrevented).toBe(false);
  });

  it("paste: a screenshot gets a made-up name and asks nothing; a copied file can clash", async () => {
    vi.useFakeTimers({ now: new Date(2026, 10, 23, 14, 2), toFake: ["Date"] });
    mount([asset({ filename: "pasted-2026-11-23-14-02.png" }), asset({ id: "a-000002", filename: "notes.md", kind: "markdown" })]);
    const event = paste(document.body, [file("image.png")]);
    expect(event.defaultPrevented).toBe(true);
    expect(uploads()).toEqual(["pasted-2026-11-23-14-02.png"]);
    paste(window, [file("notes.md", "text/markdown")]);
    expect(text("asset-clash")).toContain("notes.md already exists here.");
    sent[0]!.ok({ asset: asset({ id: "a-000009", filename: "pasted-2026-11-23-14-02-2.png" }), path: "", reference: "" });
    await settled(() => expect(toasts.map((toast) => toast.text)).toEqual(["attached pasted-2026-11-23-14-02-2.png"]));
  });

  it("paste into text being edited, text alone, or a paste already taken uploads nothing", () => {
    mount([]);
    for (const markup of ["<input>", "<textarea></textarea>", '<div contenteditable="true"><b>x</b></div>']) {
      const holder = document.createElement("div");
      holder.innerHTML = markup;
      document.body.append(holder);
      const event = paste(holder.querySelector("b") ?? holder.firstElementChild!, [file("image.png")]);
      expect(event.defaultPrevented, markup).toBe(false);
    }
    paste(document.body, []);
    const taken = fileEvent("paste", "clipboardData", [file("image.png")]);
    document.body.addEventListener("paste", (event) => event.preventDefault(), { once: true });
    document.body.dispatchEvent(taken);
    flushSync();
    expect(uploads()).toEqual([]);
    expect(sent).toEqual([]);
  });

  it("two panels of one ticket share the uploads and paste once", () => {
    mount([]);
    mount([]);
    paste(document.body, [file("image.png")]);
    expect(sent).toHaveLength(1);
    expect(document.querySelectorAll('[data-testid="asset-upload"]')).toHaveLength(2);
  });

  it("an oversize file errors without a request and only dismisses", () => {
    mount([]);
    const big = file("big.mov", "video/quicktime");
    Object.defineProperty(big, "size", { value: UPLOAD_LIMIT * 2 });
    pick("asset-add-input", [big]);
    expect(text("asset-upload-error")).toContain("Too large: 32.0 MiB — the limit is 16 MiB per file. Nothing was uploaded.");
    expect(sent).toEqual([]);
    expect(q("asset-upload-retry")).toBeNull();
    q("asset-upload-dismiss")!.click();
    flushSync();
    expect(q("asset-upload-error")).toBeNull();
  });

  it("a server error keeps the row: Retry sends again, Dismiss drops it", async () => {
    mount([]);
    pick("asset-add-input", [file("a.png")]);
    sent[0]!.refuse(500, "internal", "disk full");
    await settled(() => expect(text("asset-upload-error")).toContain("disk full"));
    expect(toasts).toEqual([]);
    q("asset-upload-retry")!.click();
    await settled(() => expect(sent).toHaveLength(2));
    expect(uploads()).toEqual(["a.png"]);
    sent[1]!.fail();
    await settled(() => expect(q("asset-upload-error")).not.toBeNull());
    q("asset-upload-dismiss")!.click();
    flushSync();
    expect(q("asset-uploads")).toBeNull();
  });

  it("a name clash offers Replace as v<n+1>, Keep both and Skip", () => {
    mount([asset({ version: 2 })]);
    const again = (): void => pick("asset-add-input", [file("shot.png")]);
    again();
    expect(sent).toEqual([]);
    expect([text("asset-clash-replace"), text("asset-clash-keep"), text("asset-clash-skip")]).toEqual([
      "Replace as v3",
      "Keep both (shot-2.png)",
      "Skip",
    ]);
    q("asset-clash-skip")!.click();
    flushSync();
    expect(q("asset-clash")).toBeNull();
    again();
    q("asset-clash-replace")!.click();
    flushSync();
    expect([sent[0]!.method, sent[0]!.headers["If-Match"]]).toEqual(["PUT", `"${SHA}"`]);
    again();
    q("asset-clash-keep")!.click();
    flushSync();
    expect(uploads()).toEqual(["shot.png", "shot.png"]);
  });

  it("an upload outlives its panel: the next one shows it", () => {
    const first = mount([]);
    pick("asset-add-input", [file("a.png")]);
    first.destroy();
    mount([]);
    expect(uploads()).toEqual(["a.png"]);
    expect(sent[0]!.aborted).toBe(false);
  });
});

describe("caption", () => {
  const input = (): HTMLInputElement | null => q<HTMLInputElement>("asset-caption-input-a-000001");
  const edit = (): HTMLInputElement => {
    q("asset-caption-a-000001")!.click();
    flushSync();
    return input()!;
  };

  it("a click edits in place; Enter PATCHes and the row gets its focus back", async () => {
    mount(THREE);
    const field = edit();
    expect(field.value).toBe("the bug");
    expect(document.activeElement).toBe(field);
    type(field, "  fixed  ");
    press(field, "Enter");
    await settled(() => expect(input()).toBeNull());
    expect(writes).toMatchObject([{ method: "PATCH", url: `/api/projects/ASM/tasks/${ID}/assets/a-000001`, body: { caption: "fixed" } }]);
    await settled(() => expect(document.activeElement).toBe(openButton(1)));
  });

  it("empty clears to null; unchanged writes nothing; Esc cancels", async () => {
    mount(THREE);
    type(edit(), "");
    press(input()!, "Enter");
    await settled(() => expect(input()).toBeNull());
    expect(writes.map((write) => write.body)).toEqual([{ caption: null }]);
    press(edit(), "Enter");
    await settled(() => expect(input()).toBeNull());
    type(edit(), "nope");
    const heard = vi.fn();
    document.addEventListener("keydown", heard);
    press(input()!, "Escape");
    document.removeEventListener("keydown", heard);
    expect(input()).toBeNull();
    expect(heard).not.toHaveBeenCalled(); // no dialog around it closes
    expect(writes).toHaveLength(1);
  });

  it("a refused save keeps the text and says why", async () => {
    reply = () => envelopeError(422, "invalid", "caption too long");
    mount(THREE);
    const field = edit();
    type(field, "x");
    press(field, "Enter");
    await settled(() => expect(text("asset-caption-input-a-000001-error")).toBe("caption too long"));
    expect(input()!.value).toBe("x");
  });
});

describe("rename", () => {
  const input = (): HTMLInputElement | null => q<HTMLInputElement>("asset-rename-input-a-000002");
  const rename = async (): Promise<HTMLInputElement> => {
    press(openButton(2), "F2");
    await settled(() => expect(input()).not.toBeNull());
    return input()!;
  };

  it("edits the stem, keeps the extension, PATCHes the filename", async () => {
    mount(THREE);
    const field = await rename();
    expect(field.value).toBe("notes");
    expect(text("asset-a-000002")).toContain(".md");
    type(field, "summary");
    press(field, "Enter");
    await settled(() => expect(input()).toBeNull());
    expect(writes).toMatchObject([{ method: "PATCH", body: { filename: "summary.md" } }]);
  });

  it("a name another asset has shows inline and nothing moves", async () => {
    reply = () =>
      envelopeError(409, "conflict", "the filename taken.md is taken", { filename: "taken.md", asset: "a-000003" });
    mount(THREE);
    const field = await rename();
    type(field, "taken");
    press(field, "Enter");
    await settled(() => expect(text("asset-rename-input-a-000002-error")).toBe("taken.md is already taken by another asset"));
    expect(input()!.value).toBe("taken");
    press(input()!, "Escape");
    expect(text("asset-a-000002")).toContain("notes.md");
  });

  it("a blank or unchanged name writes nothing", async () => {
    mount(THREE);
    press(await rename(), "Enter");
    await settled(() => expect(input()).toBeNull());
    type(await rename(), "  ");
    press(input()!, "Enter");
    await settled(() => expect(input()).toBeNull());
    expect(writes).toEqual([]);
  });
});

describe("replace", () => {
  it("PUTs the picked file over the version that was shown", async () => {
    const { act } = mount(THREE);
    const click = vi.spyOn(q<HTMLInputElement>("asset-replace-input")!, "click").mockImplementation(() => undefined);
    act("replace", THREE[1]!);
    expect(click).toHaveBeenCalledOnce();
    pick("asset-replace-input", [file("other-name.md", "text/markdown")]);
    expect(uploads()).toEqual(["notes.md"]);
    expect([sent[0]!.method, sent[0]!.url, sent[0]!.headers["If-Match"]]).toEqual([
      "PUT",
      `/api/projects/ASM/tasks/${ID}/assets/a-000002`,
      `"${SHA}"`,
    ]);
    sent[0]!.ok({ asset: { ...THREE[1]!, version: 3 }, previous: {}, reference: "" });
    await settled(() => expect(toasts.map((toast) => toast.text)).toEqual(["replaced notes.md, now v3"]));
  });

  it("a version someone else wrote meanwhile asks; Replace anyway sends over it", async () => {
    const { act } = mount(THREE);
    act("replace", THREE[1]!);
    pick("asset-replace-input", [file("notes.md", "text/markdown")]);
    sent[0]!.refuse(412, "conflict", "changed", { current_sha256: "cd".repeat(32) });
    await settled(() => expect(text("asset-upload-error")).toContain("Changed since you opened it."));
    q("asset-upload-anyway")!.click();
    await settled(() => expect(sent).toHaveLength(2));
    expect(sent[1]!.headers["If-Match"]).toBe(`"${"cd".repeat(32)}"`);
  });
});

describe("remove", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
  });
  const url = (n: number): string => `/api/projects/ASM/tasks/${ID}/assets/a-00000${n}`;
  const gone = (n: number): boolean => q(`asset-a-00000${n}`)!.hasAttribute("data-leaving");
  const remove = (n: number): void => void press(openButton(n), "Delete");

  it("hides the row at once with an 8 s Undo; Undo writes nothing", async () => {
    mount(THREE);
    remove(2);
    expect(gone(2)).toBe(true);
    expect(q("asset-a-000002")!.getAttribute("aria-hidden")).toBe("true");
    expect(text("asset-meta-a-000002")).toContain("removed");
    expect(text("asset-count")).toBe("2");
    expect(toasts).toMatchObject([{ text: "Removed notes.md", ms: UNDO_MS, actions: [{ label: "Undo", testid: "asset-undo" }] }]);
    expect(UNDO_MS).toBe(8000);
    vi.advanceTimersByTime(UNDO_MS - 1);
    expect(writes).toEqual([]);
    toasts[0]!.actions[0]!.run();
    flushSync();
    expect(gone(2)).toBe(false);
    expect(toasts[0]!.dismissed).toBe(true);
    await vi.advanceTimersByTimeAsync(UNDO_MS * 2);
    expect(writes).toEqual([]);
  });

  it("otherwise one DELETE, that outlives the page, at the end of the window", async () => {
    mount(THREE);
    remove(2);
    await vi.advanceTimersByTimeAsync(UNDO_MS);
    expect(writes).toMatchObject([{ method: "DELETE", url: url(2), keepalive: true }]);
    expect(toasts[0]!.dismissed).toBe(true);
    await vi.advanceTimersByTimeAsync(UNDO_MS * 2);
    expect(writes).toHaveLength(1);
  });

  it("a second removal sends the first; its Undo is spent", async () => {
    mount(THREE);
    remove(1);
    remove(2);
    await vi.advanceTimersByTimeAsync(0);
    expect(writes.map((write) => write.url)).toEqual([url(1)]);
    toasts[0]!.actions[0]!.run();
    flushSync();
    expect(gone(2)).toBe(true);
    toasts[1]!.actions[0]!.run();
    flushSync();
    expect(gone(2)).toBe(false);
    await vi.advanceTimersByTimeAsync(UNDO_MS);
    expect(writes).toHaveLength(1);
  });

  it("leaving the page or the panel sends it", async () => {
    const first = mount(THREE);
    remove(1);
    window.dispatchEvent(new Event("pagehide"));
    await vi.advanceTimersByTimeAsync(0);
    expect(writes.map((write) => write.url)).toEqual([url(1)]);
    first.destroy();
    const second = mount(THREE);
    remove(3);
    second.destroy();
    await vi.advanceTimersByTimeAsync(0);
    expect(writes.map((write) => write.url)).toEqual([url(1), url(3)]);
  });

  it("two panels of the ticket: both hide it; only its own panel's going sends it", async () => {
    mount(THREE);
    const other = mount(THREE);
    remove(2);
    expect([...document.querySelectorAll('[data-testid="asset-a-000002"]')].map((row) => row.hasAttribute("data-leaving"))).toEqual([true, true]);
    other.destroy();
    await vi.advanceTimersByTimeAsync(0);
    expect(writes).toEqual([]);
    await vi.advanceTimersByTimeAsync(UNDO_MS);
    expect(writes).toHaveLength(1);
  });

  it("a refetch inside the window does not bring the row back", () => {
    const first = mount(THREE);
    remove(2);
    // The same panel's props after an SSE refetch: the row is still listed.
    const next = mount(THREE.map((row) => ({ ...row })));
    expect(next.host.querySelector('[data-testid="asset-a-000002"]')!.hasAttribute("data-leaving")).toBe(true);
    expect(first.host.querySelector('[data-testid="asset-a-000002"]')!.hasAttribute("data-leaving")).toBe(true);
  });

  it("a refused DELETE brings the row back and says why; a 404 is someone else's removal", async () => {
    reply = () => envelopeError(409, "conflict", "asset file missing — restore from git history");
    mount(THREE);
    remove(2);
    await vi.advanceTimersByTimeAsync(UNDO_MS);
    flushSync();
    expect(gone(2)).toBe(false);
    expect(toasts[1]!.text).toBe("could not remove notes.md: asset file missing — restore from git history");
    reply = () => envelopeError(404, "not-found", "no such asset");
    remove(1);
    await vi.advanceTimersByTimeAsync(UNDO_MS);
    expect(toasts.map((toast) => toast.text)).toEqual(["Removed notes.md", toasts[1]!.text, "Removed shot.png"]);
  });

  it("focus moves to the next row, the last one's to the one before", async () => {
    mount(THREE);
    openButton(2).focus();
    remove(2);
    await vi.advanceTimersByTimeAsync(0);
    expect(document.activeElement).toBe(openButton(3));
    remove(3);
    await vi.advanceTimersByTimeAsync(0);
    expect(document.activeElement).toBe(openButton(1));
  });
});

describe("keyboard", () => {
  it("one tab stop; ↑ ↓ Home End move it, staying inside the list", () => {
    mount(THREE);
    const stops = (): number[] => [1, 2, 3].filter((n) => openButton(n).tabIndex === 0);
    expect(stops()).toEqual([1]);
    const tabbable = [...q("asset-list")!.querySelectorAll<HTMLElement>("button, a, input")].filter((el) => el.tabIndex === 0);
    expect(tabbable).toEqual([openButton(1)]);
    openButton(1).focus();
    const walk = (key: string): Element | null => {
      press(document.activeElement!, key);
      return document.activeElement;
    };
    expect(walk("ArrowDown")).toBe(openButton(2));
    expect(stops()).toEqual([2]);
    expect(walk("End")).toBe(openButton(3));
    expect(walk("ArrowDown")).toBe(openButton(3));
    expect(walk("Home")).toBe(openButton(1));
    expect(walk("ArrowUp")).toBe(openButton(1));
  });

  it("Enter opens, c copies, . opens the menu; Delete and Backspace remove", async () => {
    const writeText = vi.fn<(text: string) => Promise<void>>(() => Promise.resolve());
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    mount(THREE);
    press(openButton(1), "Enter");
    expect(opened).toEqual(["a-000001"]);
    press(openButton(1), "c");
    expect(writeText).toHaveBeenCalledWith("![the bug](assets/shot.png)");
    press(openButton(1), ".");
    await settled(() => expect(q("asset-menu")).not.toBeNull());
    press(q("asset-menu")!, "Escape");
    await settled(() => expect(q("asset-menu")).toBeNull());
    press(openButton(2), "Backspace");
    press(openButton(3), "Delete");
    expect(toasts.slice(-2).map((toast) => toast.text)).toEqual(["Removed notes.md", "Removed dump.bin"]);
  });

  it("no plain key reaches the page's shortcuts; ⌘ chords, ? and the first-Escape rule hold", () => {
    mount(THREE);
    const heard: string[] = [];
    const listen = (event: KeyboardEvent): void => void heard.push(event.key);
    window.addEventListener("keydown", listen);
    openButton(1).focus();
    for (const key of ["e", "c", "j", "x", "ArrowDown", "F2"]) press(document.activeElement ?? openButton(1), key);
    press(q("asset-rename-input-a-000002")!, "e");
    press(q("asset-add")!, "d");
    expect(heard).toEqual([]);
    press(q("asset-add")!, "k", { metaKey: true });
    press(q("asset-add")!, "?");
    // Escape leaves the list; the next one is the page's.
    openButton(3).focus();
    press(openButton(3), "Escape");
    expect(document.activeElement).toBe(document.body);
    expect(heard).toEqual(["k", "?"]);
    press(document.body, "Escape");
    window.removeEventListener("keydown", listen);
    expect(heard).toEqual(["k", "?", "Escape"]);
  });

  it("row keys with a modifier are not the row's", () => {
    mount(THREE);
    press(openButton(1), "c", { metaKey: true });
    press(openButton(1), "Delete", { ctrlKey: true });
    expect(toasts).toEqual([]);
  });

  it("a key inside an inline edit is text", async () => {
    mount(THREE);
    press(openButton(1), "F2");
    const field = q<HTMLInputElement>("asset-rename-input-a-000001")!;
    press(field, "Delete");
    press(field, ".");
    expect(toasts).toEqual([]);
    expect(q("asset-menu")).toBeNull();
  });
});

describe("the menu", () => {
  const labels = (): string[] =>
    [...document.querySelectorAll<HTMLElement>('[data-testid="asset-menu"] [role="menuitem"]')].map(
      (item) => item.textContent!.replace(/\s+/g, " ").trim(),
    );
  async function menu(n: number): Promise<HTMLElement> {
    press(openButton(n), ".");
    await settled(() => expect(q("asset-menu")).not.toBeNull());
    return q("asset-menu")!;
  }

  it("is a menu with every action of its kind", async () => {
    mount(THREE);
    const el = await menu(2);
    expect(el.getAttribute("role")).toBe("menu");
    expect(labels()).toEqual([
      "Open↵",
      "Copy referencec",
      "Edit caption",
      "RenameF2",
      "Replace file…",
      "Edit text…",
      "Versions (2)",
      "Download",
      "RemoveDel",
    ]);
    const download = q<HTMLAnchorElement>("asset-menu-download")!;
    expect(download.getAttribute("href")).toBe(`/api/projects/ASM/tasks/${ID}/assets/a-000002?v=${SHA.slice(0, 8)}&download=1`);
    expect(download.getAttribute("download")).toBe("notes.md");
  });

  it("offers no text edit where there is no text", async () => {
    mount(THREE);
    await menu(1);
    expect(labels()).not.toContain("Edit text…");
  });

  it("Esc gives the row its focus back; a choice runs after that", async () => {
    mount(THREE);
    openButton(1).focus();
    const el = await menu(1);
    press(el, "Escape");
    await settled(() => expect(document.activeElement).toBe(openButton(1)));
    await menu(1);
    q("asset-menu-caption")!.click();
    await settled(() => expect(document.activeElement).toBe(q("asset-caption-input-a-000001")));
  });
});

describe("versions", () => {
  it("lists them newest first, as the server records them", async () => {
    reply = (_method, url) =>
      url.endsWith("/versions")
        ? ok({
            asset: THREE[1],
            versions: [
              { n: 2, sha256: SHA, sha8: "abababab", size: 1234, at: `${new Date().getFullYear()}-09-09T10:00:00Z`, by: "agent:claude for Ada", name: "notes.md" },
              { n: 1, sha256: "cd".repeat(32), sha8: "cdcdcdcd", size: 12, at: "2025-01-02T10:00:00Z", by: null, name: "draft.md" },
            ],
          })
        : ok({});
    const { act } = mount(THREE);
    act("versions", THREE[1]!);
    await settled(() => expect(q("asset-version-row-1")).not.toBeNull());
    const rows = [...document.querySelectorAll('[data-testid^="asset-version-row-"]')].map((row) => row.textContent!.replace(/\s+/g, " ").trim());
    expect(rows).toHaveLength(2);
    expect(rows[0]).toMatch(/^v2 Sep 9, 06:00current 1\.2 KiB abababab · agent · claude$/);
    expect(rows[1]).toMatch(/^v1 Jan 2, 2025 12 B cdcdcdcd · was draft\.md$/);
    expect(text("asset-versions")).toContain(`git log -- '*/${ID}-*/assets/notes.md'`);
    q("asset-versions-close")!.click();
    await settled(() => expect(q("asset-versions")).toBeNull());
  });

  it("a failed read says so", async () => {
    reply = () => envelopeError(404, "not-found", "no such asset");
    const { act } = mount(THREE);
    act("versions", THREE[1]!);
    await settled(() => expect(text("asset-versions")).toContain("no such asset"));
  });
});

describe("read-only (TCK-c04z)", () => {
  it("keeps the rows, the viewer, copy, download and versions; nothing writes", async () => {
    const { act } = mount(THREE, { readonly: true });
    for (const testid of ["asset-add", "asset-add-input", "asset-replace-input", "asset-choose"]) {
      expect(q(testid), testid).toBeNull();
    }
    expect(text("asset-caption-a-000001")).toBe("the bug");
    expect(q("asset-caption-a-000001")!.tagName).toBe("P");
    const panel = q("assets-panel")!;
    panel.dispatchEvent(fileEvent("dragenter", "dataTransfer", [file("x.png")]));
    panel.dispatchEvent(fileEvent("drop", "dataTransfer", [file("x.png")]));
    flushSync();
    expect(q("asset-drop-label")).toBeNull();
    expect(paste(document.body, [file("image.png")]).defaultPrevented).toBe(false);
    for (const key of ["Delete", "F2"]) press(openButton(1), key);
    for (const action of ["remove", "rename", "caption", "replace", "edit"] as const) act(action, THREE[1]!);
    flushSync();
    expect(document.querySelector('[data-testid^="asset-rename"], [data-testid^="asset-caption-input"]')).toBeNull();
    press(openButton(2), ".");
    await settled(() => expect(q("asset-menu")).not.toBeNull());
    expect([...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].map((item) => item.dataset.testid)).toEqual([
      "asset-menu-open",
      "asset-menu-copy",
      "asset-menu-versions",
      "asset-menu-download",
    ]);
    press(openButton(1), "Enter");
    expect(opened).toEqual(["a-000001"]);
    expect([toasts, sent, writes]).toEqual([[], [], []]);
  });

  it("with no assets says just that", () => {
    mount([], { readonly: true });
    expect(text("asset-none")).toBe("No assets");
    expect(q("asset-empty")).toBeNull();
  });
});
