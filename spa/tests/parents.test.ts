// Parent tickets (TCK-0116) — the pure half (lib/parents.ts): the §4.4
// suggestion rule, the mismatch test, the hint → toast-action mapping, the
// warnings → hint-text cut, and the bulk dedupe/reconcile; plus the
// board's `?parent=` filter URL round-trip (lib/boardFilters.ts).

import { describe, expect, it } from "vitest";
import {
  bulkFixLabel,
  childProgress,
  dedupeHints,
  describeHint,
  fixFor,
  hintsOf,
  hintTexts,
  isMismatch,
  openChildrenFirst,
  reconcileHint,
  stripRecipe,
  suggestedStatus,
  type ParentHint,
} from "../src/lib/parents.ts";
import {
  boardFiltersSearch,
  boardListKey,
  boardListQuery,
  matchesFilters,
  noFilters,
  parseBoardFilters,
} from "../src/lib/boardFilters.ts";
import { sharedFilterCount } from "../src/lib/sharedFilters.ts";

function hint(partial: Partial<ParentHint> = {}): ParentHint {
  return {
    parent: "TCK-0001",
    parent_status: "todo",
    suggested_status: "doing",
    kind: "match",
    open_children: ["TCK-0002"],
    ...partial,
  };
}

describe("suggestedStatus (§4.4)", () => {
  it("is null without children (or with only unknown statuses)", () => {
    expect(suggestedStatus([])).toBeNull();
    expect(suggestedStatus(["blocked", "wip"])).toBeNull();
  });

  it("picks the most advanced OPEN child in lane order", () => {
    expect(suggestedStatus(["idea", "todo", "backlog"])).toBe("todo");
    expect(suggestedStatus(["done", "idea", "doing", "canceled"])).toBe("doing");
    expect(suggestedStatus(["backlog", "weird"])).toBe("backlog");
  });

  it("with no open child: done when any child is done, else canceled", () => {
    expect(suggestedStatus(["canceled", "done"])).toBe("done");
    expect(suggestedStatus(["canceled", "canceled"])).toBe("canceled");
  });
});

describe("openChildrenFirst (TCK-zshp)", () => {
  it("puts open children before closed ones, each part in wire order", () => {
    const rows = [
      { id: "A", status: "done" },
      { id: "B", status: "todo" },
      { id: "C", status: "canceled" },
      { id: "D", status: "idea" },
      { id: "E", status: "doing" },
    ];
    expect(openChildrenFirst(rows).map((row) => row.id)).toEqual(["B", "D", "E", "A", "C"]);
    expect(rows.map((row) => row.id)).toEqual(["A", "B", "C", "D", "E"]);
  });

  it("leaves an all-open or empty list as it is", () => {
    expect(openChildrenFirst([])).toEqual([]);
    const open = [{ id: "A", status: "backlog" }, { id: "B", status: "todo" }];
    expect(openChildrenFirst(open)).toEqual(open);
  });
});

describe("isMismatch / childProgress", () => {
  it("needs live children and a status that differs from the suggestion", () => {
    expect(isMismatch({ status: "todo", children_total: 2, suggested_status: "doing" })).toBe(true);
    expect(isMismatch({ status: "doing", children_total: 2, suggested_status: "doing" })).toBe(false);
    expect(isMismatch({ status: "todo", children_total: 0, suggested_status: null })).toBe(false);
    // A bare PATCH row (no counts) never mismatches.
    expect(isMismatch({ status: "todo" })).toBe(false);
  });

  it("counts closed children as total − open, clamped", () => {
    expect(childProgress({ children_open: 1, children_total: 3 })).toEqual({ closed: 2, total: 3 });
    expect(childProgress({ children_open: 9, children_total: 3 })).toEqual({ closed: 0, total: 3 });
    expect(childProgress({ children_total: 0 })).toBeNull();
    expect(childProgress({})).toBeNull();
  });
});

describe("hint → toast action", () => {
  it("match moves the parent to the suggestion", () => {
    expect(fixFor(hint())).toEqual({ label: "Move TCK-0001 to doing", parent: "TCK-0001", to: "doing" });
  });

  it("close closes the parent as the suggestion (done or canceled)", () => {
    expect(fixFor(hint({ kind: "close", suggested_status: "canceled" }))).toEqual({
      label: "Close TCK-0001",
      parent: "TCK-0001",
      to: "canceled",
    });
  });

  it("reopen and open_children both reopen to the suggestion", () => {
    for (const kind of ["reopen", "open_children"] as const) {
      expect(fixFor(hint({ kind, parent_status: "done", suggested_status: "todo" }))).toEqual({
        label: "Reopen TCK-0001",
        parent: "TCK-0001",
        to: "todo",
      });
    }
  });

  it("hintsOf prefers parent_hints, falls back to parent_hint, tolerates junk", () => {
    const a = hint();
    const b = hint({ parent: "TCK-0009" });
    expect(hintsOf({ parent_hint: a, parent_hints: [a, b] })).toEqual([a, b]);
    expect(hintsOf({ parent_hint: a })).toEqual([a]);
    expect(hintsOf({ warnings: ["x"] })).toEqual([]);
    expect(hintsOf(null)).toEqual([]);
    expect(hintsOf("nope")).toEqual([]);
  });

  it("hintTexts takes the LAST hints.length warnings (after drift), first line only", () => {
    const data = {
      warnings: [
        "drift: docs/tasks/X/ticket.md changed on disk",
        "warning: TCK-0001 closed with 1 open child: TCK-0002.\n  Reopen it if …\n  Or make …",
      ],
      parent_hints: [hint({ kind: "open_children" })],
    };
    expect(hintTexts(data)).toEqual(["warning: TCK-0001 closed with 1 open child: TCK-0002."]);
    expect(hintTexts({ warnings: ["drift only"] })).toEqual([]);
    // The trailing CLI recipe goes — the fix button is beside the text.
    expect(
      hintTexts({
        warnings: [
          "note: TCK-0002 moved to doing — its parent TCK-0001 is in todo. Move it to match: ticket task TCK-0001 move doing",
        ],
        parent_hints: [hint()],
      }),
    ).toEqual(["note: TCK-0002 moved to doing — its parent TCK-0001 is in todo."]);
    expect(
      stripRecipe(
        "note: TCK-0002 closed — TCK-0001 has no open children left (2/2 closed). Close it if the feature is complete: ticket task TCK-0001 move done",
      ),
    ).toBe("note: TCK-0002 closed — TCK-0001 has no open children left (2/2 closed).");
    expect(stripRecipe("warning: TCK-0002 is open but its parent TCK-0001 is done. Reopen it: ticket task TCK-0001 move todo")).toBe(
      "warning: TCK-0002 is open but its parent TCK-0001 is done.",
    );
    // No texts on the wire: the UI words stand in.
    expect(hintTexts({ parent_hints: [hint()] })).toEqual([describeHint(hint())]);
  });
});

describe("bulk: one suggestion per parent", () => {
  it("dedupe keeps the LAST hint per parent, in first-seen order", () => {
    const first = hint({ suggested_status: "todo" });
    const other = hint({ parent: "TCK-0009" });
    const last = hint({ suggested_status: "doing" });
    expect(dedupeHints([first, other, last])).toEqual([last, other]);
  });

  it("reconcile drops a family the batch left consistent (parent + all children closed)", () => {
    const stale = hint({ kind: "open_children", parent_status: "done", suggested_status: "todo" });
    expect(reconcileHint(stale, { status: "done", children: ["done", "done"] })).toBeNull();
    expect(reconcileHint(hint(), { status: "doing", children: ["doing", "todo"] })).toBeNull();
  });

  it("reconcile refreshes a still-mismatched family with the kind that fits", () => {
    expect(reconcileHint(hint(), { status: "todo", children: ["doing"] })).toMatchObject({
      kind: "match",
      parent_status: "todo",
      suggested_status: "doing",
    });
    expect(reconcileHint(hint(), { status: "todo", children: ["done", "canceled"] })).toMatchObject({
      kind: "close",
      suggested_status: "done",
    });
    expect(reconcileHint(hint(), { status: "done", children: ["backlog", "done"] })).toMatchObject({
      kind: "reopen",
      suggested_status: "backlog",
    });
  });

  it("the bulk fix label: one parent → its own verb, several → Fix N parents", () => {
    expect(bulkFixLabel([])).toBeNull();
    expect(bulkFixLabel([hint({ kind: "close", suggested_status: "done" })])).toBe("Close TCK-0001");
    expect(bulkFixLabel([hint(), hint({ parent: "TCK-0009" })])).toBe("Fix 2 parents");
  });
});

describe("the ?parent= board filter", () => {
  it("round-trips through the URL beside the other filters", () => {
    const parsed = parseBoardFilters("?theme=web-ui&parent=TCK-0116&group=theme");
    expect(parsed).toEqual({ theme: "web-ui", release: null, q: "", ready: false, group: "theme", parent: "TCK-0116" });
    expect(boardFiltersSearch(parsed)).toBe("theme=web-ui&parent=TCK-0116&group=theme");
    expect(parseBoardFilters(boardFiltersSearch(parsed))).toEqual(parsed);
  });

  it("absent or empty is no filter (the default shape is unchanged)", () => {
    expect(parseBoardFilters("")).toEqual(noFilters());
    expect(parseBoardFilters("?parent=")).toEqual(noFilters());
    expect(boardFiltersSearch({ ...noFilters(), parent: null })).toBe("");
  });

  it("counts as a filter and rides the list query (and so the cache key)", () => {
    const filters = { ...noFilters(), parent: "TCK-0116" };
    expect(sharedFilterCount(filters)).toBe(1);
    expect(boardListQuery(filters, "open").parent).toBe("TCK-0116");
    expect(boardListKey(filters, "open")).toBe("/api/tasks?status=open&parent=TCK-0116&limit=0");
    expect(boardListKey(noFilters(), "open")).toBe("/api/tasks?status=open&limit=0");
  });

  it("a created ticket matches only when it is that parent's child", () => {
    const filters = { ...noFilters(), parent: "TCK-0116" };
    const base = { title: "x", theme: null, release: null };
    expect(matchesFilters({ ...base, parent: "TCK-0116" }, filters)).toBe(true);
    expect(matchesFilters({ ...base, parent: null }, filters)).toBe(false);
    expect(matchesFilters(base, noFilters())).toBe(true);
  });
});
