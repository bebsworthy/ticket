// AssetPicker (TCK-xfx1) over jsdom: the list (its own project's, newest
// first, filter), the keys, what a pick inserts, and Upload. Esc and focus
// across its hosts ride e2e.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AssetPicker from "../src/components/AssetPicker.svelte";
import type { AssetKind, AssetRow } from "../src/api/types.ts";
import { removals } from "../src/lib/assetRemoval.svelte.ts";
import { resetUploads } from "../src/lib/assetUpload.svelte.ts";
import type { InsertSurface } from "../src/lib/textInsert.ts";
import { fakeXhr, type FakeXhr } from "./fakeXhr.ts";
import { envelopeError, mountInto, navigate, ok, settled } from "./helpers.ts";

const ID = "ASM-0001";

function row(n: number, filename: string, kind: AssetKind, extra: Partial<AssetRow> = {}): AssetRow {
  const bang = kind === "image" ? "!" : "";
  return {
    id: `a-000000${n}`,
    ticket: ID,
    filename,
    mime: "application/octet-stream",
    kind,
    size: 3,
    sha256: "ab".repeat(32),
    caption: null,
    reference: `${bang}[${extra.caption ?? filename}](assets/${filename})`,
    version: 1,
    former_names: [],
    created_at: `2026-11-2${n}T10:00:00Z`,
    updated_at: "2026-11-29T10:00:00Z",
    deleted_at: null,
    ...extra,
  };
}

const ROWS = [
  row(1, "oldest.png", "image"),
  row(3, "newest.md", "markdown", { caption: "Design notes" }),
  row(2, "middle.json", "json"),
  row(4, "gone.txt", "text", { deleted_at: "2026-11-28T10:00:00Z" }),
];

let area: HTMLTextAreaElement;
let sent: FakeXhr[];
let urls: string[];
let reply: () => Response;
let mounted: Array<() => void>;

beforeEach(() => {
  // The route is another project's (the cross-project inbox).
  navigate("/OTHER");
  resetUploads();
  sent = fakeXhr();
  urls = [];
  mounted = [];
  reply = () => ok({ assets: ROWS });
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string) => {
      urls.push(url);
      return reply();
    }),
  );
  area = document.createElement("textarea");
  document.body.append(area);
});

afterEach(() => {
  for (const destroy of mounted) destroy();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

async function openPicker(): Promise<void> {
  const surface: InsertSurface = {
    code: "ASM",
    ticket: ID,
    read: () => area.value,
    write: (text) => {
      if (area.value !== text) area.value = text;
    },
    area: () => area,
  };
  const view = mountInto(AssetPicker, { surface, testid: "pick" });
  mounted.push(view.destroy);
  view.target.querySelector<HTMLElement>('[data-testid="pick"]')!.click();
  flushSync();
  await settled(() => expect(document.querySelector('[data-testid="asset-picker"]')).not.toBeNull());
}

const options = (): string[] =>
  [...document.querySelectorAll('[data-testid^="asset-picker-option-"] .name')].map((el) => el.textContent ?? "");
const option = (id: string): HTMLElement | null =>
  document.querySelector(`[data-testid="asset-picker-option-${id}"]`);
const filterInput = (): HTMLInputElement => document.querySelector<HTMLInputElement>('[data-testid="asset-picker-filter"]')!;
const active = (): string | undefined =>
  document.querySelector('[role="option"][aria-selected="true"] .name')?.textContent ?? undefined;

function key(name: string): KeyboardEvent {
  const event = new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true });
  filterInput().dispatchEvent(event);
  flushSync();
  return event;
}

function type(text: string): void {
  filterInput().value = text;
  filterInput().dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

describe("AssetPicker", () => {
  it("lists the live assets of the ticket's own project, newest first", async () => {
    await openPicker();
    await settled(() => expect(options()).toEqual(["newest.md", "middle.json", "oldest.png"]));
    expect(urls).toEqual([`/api/projects/ASM/tasks/${ID}/assets`]);
    expect(option("a-0000003")?.querySelector(".caption")?.textContent).toBe("Design notes");
    // The panel's tiles.
    expect(option("a-0000003")?.querySelector(".tile.kind")?.getAttribute("data-kind")).toBe("markdown");
    expect(option("a-0000001")?.querySelector(".tile img")?.getAttribute("src")).toContain("/api/projects/ASM/");
  });

  it("an asset whose removal can still be undone is not offered", async () => {
    vi.spyOn(removals, "has").mockImplementation(
      (code, ticket, aid) => code === "ASM" && ticket === ID && aid === "a-0000003",
    );
    await openPicker();
    await settled(() => expect(options()).toEqual(["middle.json", "oldest.png"]));
    vi.restoreAllMocks();
  });

  it("typing filters by name and caption; arrows wrap; Enter inserts at the caret", async () => {
    area.value = "see  there";
    area.setSelectionRange(4, 4);
    await openPicker();
    await settled(() => expect(active()).toBe("newest.md"));
    expect(key("ArrowUp").defaultPrevented).toBe(true);
    expect(active()).toBe("oldest.png");
    key("ArrowDown");
    expect(active()).toBe("newest.md");
    key("ArrowDown");
    expect(active()).toBe("middle.json");
    type("design");
    expect(options()).toEqual(["newest.md"]);
    expect(active()).toBe("newest.md");
    type("nothing like it");
    expect(document.querySelector('[data-testid="asset-picker-none"]')?.textContent).toContain("No asset matches.");
    key("Enter"); // nothing to insert
    type("JSON");
    key("Enter");
    await settled(() => expect(area.value).toBe("see [middle.json](assets/middle.json) there"));
    await settled(() => expect(document.querySelector('[data-testid="asset-picker"]')).toBeNull());
    expect(document.activeElement).toBe(area);
    expect(area.selectionStart).toBe("see [middle.json](assets/middle.json)".length);
  });

  it("a selection labels a link; an image keeps the server's reference", async () => {
    area.value = "the plan";
    area.setSelectionRange(0, 8);
    await openPicker();
    await settled(() => expect(option("a-0000003")).not.toBeNull());
    option("a-0000003")!.click();
    await settled(() => expect(area.value).toBe("[the plan](assets/newest.md)"));
  });

  it("Upload… attaches to the ticket and inserts what it became", async () => {
    await openPicker();
    const input = document.querySelector<HTMLInputElement>('[data-testid="asset-picker-input"]')!;
    Object.defineProperty(input, "files", { value: [new File(["x"], "fresh.txt")] });
    input.dispatchEvent(new Event("change", { bubbles: true }));
    await settled(() => expect(area.value).toBe("[uploading fresh.txt…]()"));
    expect(sent[0]?.url).toBe(`/api/projects/ASM/tasks/${ID}/assets?filename=fresh.txt`);
    const asset = row(5, "fresh.txt", "text");
    sent[0]!.ok({ asset, path: "", reference: asset.reference });
    await settled(() => expect(area.value).toBe("[fresh.txt](assets/fresh.txt)"));
  });

  it("says when there is nothing, and when the list does not load", async () => {
    reply = () => ok({ assets: [] });
    await openPicker();
    await settled(() =>
      expect(document.querySelector('[data-testid="asset-picker-none"]')?.textContent).toContain("No assets yet."),
    );
    for (const destroy of mounted.splice(0)) destroy();
    reply = () => envelopeError(500, "internal", "disk on fire");
    await openPicker();
    await settled(() =>
      expect(document.querySelector('[data-testid="asset-picker-error"]')?.textContent).toContain("disk on fire"),
    );
  });
});
