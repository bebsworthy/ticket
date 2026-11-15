// lib/relationsPicker.ts (TCK-0028 / TCK-0093 / TCK-0116), tested directly
// (TCK-4mks): RelationsPanel reaches these through the DOM in
// relations.test.ts; here every export gets table cases on its own —
// per-kind duplicate exclusion, self-exclusion, the own-child parent
// guard, tombstones, satisfied blockers, the suggestion merge/order, and
// the clamp-with-reset keyboard movement.

import { describe, expect, it } from "vitest";
import type { LinkIds, Ticket } from "../src/api/types.ts";
import type { LinkKindName } from "../src/api/links.ts";
import {
  buildSuggestions,
  combinePickerEntries,
  isOwnChild,
  isSatisfiedBlocker,
  isTombstone,
  linkedForKind,
  moveActive,
  pickerExcluded,
} from "../src/lib/relationsPicker.ts";

function ticket(id: string, status = "todo", deleted_at: string | null = null): Ticket {
  return {
    id,
    num: Number(id.split("-")[1]),
    title: `Title ${id}`,
    status,
    theme: null,
    release: null,
    card_rank: null,
    created_at: "2026-08-24T18:00:00Z",
    modified_at: "2026-08-24T18:00:00Z",
    closed_at: null,
    status_changed_at: "2026-08-24T18:00:00Z",
    desc_hash: "d",
    spec_hash: "s",
    revision: "r1",
    description: "",
    spec: "",
    deleted_at,
  };
}

// One id per stored list, so each kind's duplicate edge is distinct.
const LINKS: LinkIds = {
  blocks: ["TCK-0010"],
  blocked_by: ["TCK-0020"],
  related: ["TCK-0030"],
  parent: "TCK-0040",
  children: ["TCK-0050"],
};

describe("linkedForKind / pickerExcluded — per-kind duplicate edges", () => {
  const cases: Array<[id: string, kind: LinkKindName, linked: boolean]> = [
    ["TCK-0010", "blocks", true],
    ["TCK-0010", "blocked-by", false], // the OTHER lists stay selectable (a cycle is allowed)
    ["TCK-0010", "related", false],
    ["TCK-0020", "blocked-by", true],
    ["TCK-0020", "blocks", false],
    ["TCK-0030", "related", true],
    ["TCK-0030", "parent", false],
    ["TCK-0040", "parent", true], // the current parent is the one duplicate of its kind
    ["TCK-0040", "related", false],
    ["TCK-0099", "blocks", false],
  ];
  it.each(cases)("%s as %s → linked %s", (id, kind, linked) => {
    expect(linkedForKind(id, kind, LINKS)).toBe(linked);
    expect(pickerExcluded(id, kind, LINKS, "TCK-0001")).toBe(linked);
  });

  it("a missing parent field is no parent (an older server)", () => {
    const legacy: LinkIds = { blocks: [], blocked_by: [], related: [] };
    expect(linkedForKind("TCK-0040", "parent", legacy)).toBe(false);
  });

  it.each<LinkKindName>(["blocks", "blocked-by", "related", "parent"])("self is excluded as %s", (kind) => {
    expect(pickerExcluded("TCK-0001", kind, LINKS, "TCK-0001")).toBe(true);
  });
});

describe("isOwnChild — the parent picker's visible cycle", () => {
  it("a direct child is refused; anyone else, or no children field, is not", () => {
    expect(isOwnChild("TCK-0050", LINKS)).toBe(true);
    expect(isOwnChild("TCK-0040", LINKS)).toBe(false);
    expect(isOwnChild("TCK-0050", { blocks: [], blocked_by: [], related: [] })).toBe(false);
  });
});

describe("isTombstone / isSatisfiedBlocker", () => {
  const cases: Array<[status: string, deleted: boolean, tombstone: boolean, satisfied: boolean]> = [
    ["todo", false, false, false],
    ["doing", false, false, false],
    ["idea", false, false, false],
    ["done", false, false, true],
    ["canceled", false, false, true],
    ["todo", true, true, true], // a tombstoned blocker no longer blocks
    ["done", true, true, true],
  ];
  it.each(cases)("status %s, deleted %s → tombstone %s, satisfied %s", (status, deleted, tombstone, satisfied) => {
    const row = ticket("TCK-0007", status, deleted ? "2026-08-25T00:00:00Z" : null);
    expect(isTombstone(row)).toBe(tombstone);
    expect(isSatisfiedBlocker(row)).toBe(satisfied);
  });
});

describe("buildSuggestions — shared theme first, then related, deduped, never self", () => {
  it("orders shared-theme before related and tags each with why", () => {
    const out = buildSuggestions([ticket("TCK-0002"), ticket("TCK-0003")], [ticket("TCK-0004")], "TCK-0001");
    expect(out.map((row) => [row.ticket.id, row.why])).toEqual([
      ["TCK-0002", "shared theme"],
      ["TCK-0003", "shared theme"],
      ["TCK-0004", "related"],
    ]);
  });

  it("drops self from both lists and keeps the first (shared-theme) tag on a duplicate", () => {
    const out = buildSuggestions(
      [ticket("TCK-0001"), ticket("TCK-0002"), ticket("TCK-0002")],
      [ticket("TCK-0002"), ticket("TCK-0001"), ticket("TCK-0003")],
      "TCK-0001",
    );
    expect(out.map((row) => [row.ticket.id, row.why])).toEqual([
      ["TCK-0002", "shared theme"],
      ["TCK-0003", "related"],
    ]);
  });

  it("empty inputs give no suggestions", () => {
    expect(buildSuggestions([], [], "TCK-0001")).toEqual([]);
  });
});

describe("combinePickerEntries — suggestions lead only the empty query", () => {
  const suggestions = buildSuggestions([ticket("TCK-0002")], [ticket("TCK-0003")], "TCK-0001");
  const results = [ticket("TCK-0003"), ticket("TCK-0004")];

  it("empty (or blank) query: suggestions, then results minus the suggested ids", () => {
    for (const query of ["", "   "]) {
      const out = combinePickerEntries(suggestions, results, query);
      expect(out.map((row) => [row.ticket.id, row.why])).toEqual([
        ["TCK-0002", "shared theme"],
        ["TCK-0003", "related"],
        ["TCK-0004", undefined],
      ]);
    }
  });

  it("a typed query: the results own the list, untagged", () => {
    const out = combinePickerEntries(suggestions, results, "fo");
    expect(out).toEqual([{ ticket: results[0] }, { ticket: results[1] }]);
  });
});

describe("moveActive — clamp with reset", () => {
  const cases: Array<[current: number, delta: 1 | -1, length: number, next: number]> = [
    [-1, 1, 3, 0], // nothing highlighted: down lands on the first…
    [-1, -1, 3, 2], // …up on the last
    [0, 1, 3, 1],
    [1, -1, 3, 0],
    [2, 1, 3, 2], // clamps at the end (no wrap)
    [0, -1, 3, 0], // clamps at the start (no wrap)
    [0, 1, 0, -1], // an empty list highlights nothing
    [-1, -1, 0, -1],
    [5, -1, 0, -1],
  ];
  it.each(cases)("from %s by %s in %s → %s", (current, delta, length, next) => {
    expect(moveActive(current, delta, length)).toBe(next);
  });
});
