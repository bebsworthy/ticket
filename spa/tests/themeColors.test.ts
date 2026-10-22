// Theme color assignment (TCK-0100, lib/themeColors.ts): the least-used
// preset rule for creates and the "Assign colors" batch.

import { describe, expect, it } from "vitest";
import {
  THEME_PRESETS,
  assignColors,
  isHexColor,
  isPreset,
  leastUsedPreset,
} from "../src/lib/themeColors.ts";

describe("themeColors", () => {
  it("leastUsedPreset: ramp order on ties, the fewest-worn preset otherwise", () => {
    expect(leastUsedPreset([])).toBe(THEME_PRESETS[0]);
    expect(leastUsedPreset([{ color: "#0969da" }])).toBe(THEME_PRESETS[1]);
    // Case-insensitive; non-preset and missing colors don't count.
    expect(leastUsedPreset([{ color: "#0969DA" }, { color: "#123456" }, { color: null }])).toBe(THEME_PRESETS[1]);
    const all = THEME_PRESETS.map((color) => ({ color }));
    expect(leastUsedPreset([...all, { color: THEME_PRESETS[0]! }])).toBe(THEME_PRESETS[1]);
  });

  it("assignColors: only uncolored themes, each pick counted before the next", () => {
    const plan = assignColors([
      { slug: "a", color: "#0969da" },
      { slug: "b", color: null },
      { slug: "c", color: "" },
      { slug: "d", color: null },
    ]);
    expect(plan).toEqual([
      { slug: "b", color: THEME_PRESETS[1] },
      { slug: "c", color: THEME_PRESETS[2] },
      { slug: "d", color: THEME_PRESETS[3] },
    ]);
    expect(assignColors([{ slug: "a", color: "#000000" }])).toEqual([]);
    // More themes than presets wrap around the ramp evenly.
    const many = assignColors(Array.from({ length: 10 }, (_, i) => ({ slug: `t${i}`, color: null })));
    expect(many.map((row) => row.color)).toEqual([...THEME_PRESETS, THEME_PRESETS[0], THEME_PRESETS[1]]);
  });

  it("isHexColor / isPreset", () => {
    expect(isHexColor("#a1B2c3")).toBe(true);
    expect(isHexColor("a1b2c3")).toBe(false);
    expect(isHexColor("#abc")).toBe(false);
    expect(isPreset("#0969DA")).toBe(true);
    expect(isPreset("#123456")).toBe(false);
  });
});
