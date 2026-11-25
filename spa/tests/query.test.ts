// The query language in the find field (TCK-yj16): what is a query, what the
// server is asked, and how it filters.

import { describe, expect, it } from "vitest";
import { boardListKey, matchesFilters, noFilters } from "../src/lib/boardFilters.ts";
import { QUERY_KEYS, queryIn } from "../src/lib/query.ts";
import { noSharedFilters, sharedFilterCount, sharedFiltersParams } from "../src/lib/sharedFilters.ts";
import fixture from "./fixtures/query-terms.json";

describe("is this a query", () => {
  it.each(fixture.cases.map(({ text, query }) => [text, query] as const))("%j is %j", (text, query) => {
    expect(queryIn(text)).toBe(query);
  });

  it("knows every key, in any case", () => {
    for (const { name } of QUERY_KEYS) {
      expect(queryIn(`${name}:x`)).toBe(`${name}:x`);
      expect(queryIn(`-${name.toUpperCase()}:x`)).toBe(`-${name.toUpperCase()}:x`);
      expect(queryIn(name)).toBeNull();
    }
  });

  it("is quick on a long text", () => {
    const text = `${"a:".repeat(100_000)} ${'"\\'.repeat(100_000)} is:open`;
    const start = performance.now();
    queryIn(text);
    expect(performance.now() - start).toBeLessThan(2000);
  });
});

describe("the filters", () => {
  const match = { text: "is:blocked", ids: new Set(["TCK-aaaa"]) };
  const ticket = { id: "TCK-aaaa", title: "One", theme: "core", release: null };

  it("a query keeps its ids, and the other filters still apply", () => {
    expect(matchesFilters(ticket, { ...noSharedFilters(), match })).toBe(true);
    expect(matchesFilters({ ...ticket, id: "TCK-bbbb" }, { ...noSharedFilters(), match })).toBe(false);
    expect(matchesFilters({ ...ticket, id: undefined }, { ...noSharedFilters(), match })).toBe(false);
    expect(matchesFilters(ticket, { ...noSharedFilters(), theme: "docs", match })).toBe(false);
    expect(matchesFilters(ticket, { ...noSharedFilters(), match: { ...match, ids: new Set() } })).toBe(false);
  });

  it("the board's lists ask with it, counted once and never in the URL", () => {
    const filters = { ...noFilters(), theme: "core", match };
    expect(boardListKey(filters, "closed")).toBe("/api/tasks?query=is%3Ablocked&status=closed&theme=core");
    expect(boardListKey({ ...filters, q: "login" }, "closed")).not.toContain("q=login");
    expect(sharedFilterCount({ ...noSharedFilters(), match })).toBe(1);
    expect(sharedFiltersParams({ ...noSharedFilters(), match }).toString()).toBe("");
  });
});
