// TCK-33rh: `assetUrlMap` — every name an asset has had maps to its bytes,
// a current name wins, and the URL changes with the bytes.

import { describe, expect, it } from "vitest";
import { assetIndex, assetUrlMap } from "../src/lib/assetUrls.ts";
import { renderDocument } from "../src/lib/markdown/render.ts";
import type { AssetRow } from "../src/api/types.ts";

const ID = "KITE-aaaa";
const BASE = `/api/projects/KITE/tasks/${ID}/assets`;

function asset(id: string, filename: string, former_names: string[] = [], sha256 = "0c1d2e3f"): AssetRow {
  return {
    id,
    ticket: ID,
    filename,
    mime: "image/png",
    kind: "image",
    size: 1,
    sha256: sha256.padEnd(64, "0"),
    caption: null,
    reference: `![${filename}](assets/${filename})`,
    version: 1,
    former_names,
    created_at: "2026-11-23T10:00:00Z",
    updated_at: "2026-11-23T10:00:00Z",
    deleted_at: null,
  };
}

const urls = (...assets: AssetRow[]): Record<string, string> =>
  Object.fromEntries(assetUrlMap(ID, "KITE", assets));

describe("assetUrlMap", () => {
  it("maps current and former names to the byte route", () => {
    expect(urls(asset("a-1111111", "c.png", ["a.png", "b.png"]))).toEqual({
      "a.png": `${BASE}/a-1111111?v=0c1d2e3f`,
      "b.png": `${BASE}/a-1111111?v=0c1d2e3f`,
      "c.png": `${BASE}/a-1111111?v=0c1d2e3f`,
    });
  });

  it("a current name wins over another asset's former one, whatever the order", () => {
    const renamed = asset("a-1111111", "new.png", ["shot.png"]);
    const holder = asset("a-2222222", "shot.png");
    for (const rows of [[renamed, holder], [holder, renamed]]) {
      expect(urls(...rows)["shot.png"]).toBe(`${BASE}/a-2222222?v=0c1d2e3f`);
    }
  });

  it("a former name of two assets goes to the by-name route", () => {
    const first = asset("a-1111111", "one.png", ["my shot.png"]);
    const second = asset("a-2222222", "two.png", ["my shot.png"]);
    expect(urls(first, second)["my shot.png"]).toBe(`${BASE}/by-name/my%20shot.png`);
    // … and to a third asset that has it now.
    const third = asset("a-3333333", "my shot.png");
    expect(urls(first, second, third)["my shot.png"]).toBe(`${BASE}/a-3333333?v=0c1d2e3f`);
  });

  it("the URL changes with the bytes", () => {
    const before = urls(asset("a-1111111", "a.png"))["a.png"];
    const after = urls(asset("a-1111111", "a.png", [], "ffffffff"))["a.png"];
    expect(before).not.toBe(after);
  });

  it("no assets, no names", () => {
    expect(assetUrlMap(ID, "KITE", null).size).toBe(0);
    expect(assetUrlMap(ID, "KITE", undefined).size).toBe(0);
  });

  it("a reference written before a rename renders, as an image and as a link", () => {
    const assetUrls = assetUrlMap(ID, "KITE", [asset("a-1111111", "new.png", ["my shot.png"])]);
    const { root, warnings } = renderDocument(
      "![x](assets/my%20shot.png) [y](assets/my%20shot.png)",
      document,
      { assetUrls },
    );
    const url = `${BASE}/a-1111111?v=0c1d2e3f`;
    expect(root.querySelector("img")?.getAttribute("src")).toBe(url);
    expect(root.querySelector("a")?.getAttribute("href")).toBe(url);
    expect(warnings).toEqual([]);
  });
});

describe("assetIndex (TCK-xfx1)", () => {
  const index = (...assets: AssetRow[]): Record<string, string> =>
    Object.fromEntries([...assetIndex(assets)].map(([name, row]) => [name, row.id]));

  it("maps current and former names to the row", () => {
    expect(index(asset("a-1111111", "c.png", ["a.png", "b.png"]))).toEqual({
      "a.png": "a-1111111",
      "b.png": "a-1111111",
      "c.png": "a-1111111",
    });
    expect(assetIndex(null).size).toBe(0);
  });

  it("a current name wins over another asset's former one, whatever the order", () => {
    const renamed = asset("a-1111111", "new.png", ["shot.png"]);
    const holder = asset("a-2222222", "shot.png");
    for (const rows of [[renamed, holder], [holder, renamed]]) {
      expect(index(...rows)["shot.png"]).toBe("a-2222222");
    }
  });

  it("a former name two live assets had is nobody's; a deleted asset has none", () => {
    const first = asset("a-1111111", "one.png", ["shot.png"]);
    const second = asset("a-2222222", "two.png", ["shot.png"]);
    expect(Object.keys(index(first, second)).sort()).toEqual(["one.png", "two.png"]);
    const gone = { ...second, deleted_at: "2026-11-24T10:00:00Z" };
    expect(index(first, gone)).toEqual({ "one.png": "a-1111111", "shot.png": "a-1111111" });
  });
});
