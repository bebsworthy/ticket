// Release display/parse twins (TCK-0054) — the wire value is a bare
// number, humans read and type "R3". These pins keep the input
// etiquette honest: bare or R-prefixed integers parse, junk (and a
// bare `R`) is undefined = "leave unchanged".

import { describe, expect, it } from "vitest";
import { formatRelease, parseRelease } from "../src/lib/release.ts";

describe("formatRelease", () => {
  it("R-prefixes a set release; null renders empty (placeholder shows)", () => {
    expect(formatRelease(null)).toBe("");
    expect(formatRelease(3)).toBe("R3");
    expect(formatRelease(0)).toBe("R0");
  });
});

describe("parseRelease", () => {
  it("accepts bare and R-prefixed integers, case-insensitive, trimmed", () => {
    expect(parseRelease("3")).toBe(3);
    expect(parseRelease("R3")).toBe(3);
    expect(parseRelease("r3")).toBe(3);
    expect(parseRelease(" 4 ")).toBe(4);
  });

  it("empty, junk, and a bare R are undefined (leave unchanged)", () => {
    expect(parseRelease("")).toBeUndefined();
    expect(parseRelease("R")).toBeUndefined();
    expect(parseRelease("abc")).toBeUndefined();
    expect(parseRelease("3x")).toBeUndefined();
    expect(parseRelease("-1")).toBeUndefined();
  });
});
