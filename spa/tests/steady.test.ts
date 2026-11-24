// lib/steady.ts (TCK-thtz): an equal value is the same object, another one
// is the new one — a Map by its entries.

import { describe, expect, it } from "vitest";
import { steady } from "../src/lib/steady.ts";

describe("steady", () => {
  it("keeps the object while its JSON stays the same", () => {
    let rows = [{ id: "c-1" }];
    const read = steady(() => rows);
    const first = read();
    rows = [{ id: "c-1" }];
    expect(read()).toBe(first);
    rows = [{ id: "c-2" }];
    expect(read()).toBe(rows);
  });

  it("compares a Map by its entries", () => {
    let urls = new Map([["a.png", "/1"]]);
    const read = steady(() => urls);
    const first = read();
    urls = new Map([["a.png", "/1"]]);
    expect(read()).toBe(first);
    urls = new Map([["a.png", "/2"]]);
    expect(read()).toBe(urls);
  });
});
