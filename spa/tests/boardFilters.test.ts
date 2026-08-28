// Board filter logic (TCK-0024 spec "Filters"; `sort` joined in TCK-0051,
// the grouping lens in TCK-0059): the q threshold (client substring vs
// server `q`), the URL round-trip (shareable board states — absence means
// the default), and the group-word list params the two board fetches are
// keyed by.

import { describe, expect, it } from "vitest";
import {
  SERVER_Q_MIN,
  boardFiltersSearch,
  boardListKey,
  boardListQuery,
  clientTextMatch,
  isServerSideText,
  noFilters,
  parseBoardFilters,
  type BoardFilters,
} from "../src/lib/boardFilters.ts";

describe("text filter threshold", () => {
  it("1–2 char filters stay client-side; >= 3 chars ride the server `q`", () => {
    expect(isServerSideText("")).toBe(false);
    expect(isServerSideText("a")).toBe(false);
    expect(isServerSideText("ab")).toBe(false);
    expect(isServerSideText("abc")).toBe(true);
    expect(SERVER_Q_MIN).toBe(3);
  });

  it("the list query carries `q` only past the threshold (trimmed)", () => {
    expect(boardListQuery({ ...noFilters(), q: "sm" }, "open").q).toBeUndefined();
    expect(boardListQuery({ ...noFilters(), q: "  smurf  " }, "open").q).toBe("smurf");
  });

  it("client matching is a case-insensitive substring over titles", () => {
    expect(clientTextMatch("Smurf in the mine", "sm")).toBe(true);
    expect(clientTextMatch("Smurf in the mine", "MI")).toBe(true);
    expect(clientTextMatch("Serve loop", "xx")).toBe(false);
    // Server-side lengths are a no-op client-side (the server filtered).
    expect(clientTextMatch("anything", "smurfs!")).toBe(true);
    expect(clientTextMatch("anything", "")).toBe(true);
    expect(clientTextMatch("pad", " p")).toBe(true); // trimmed needle
  });
});

describe("URL sync round-trip", () => {
  it("canonical search parses back to the same filters (empty/default params omitted)", () => {
    const cases: BoardFilters[] = [
      noFilters(),
      { theme: "web-ui", release: null, q: "", sort: "priority", group: "none" },
      { theme: null, release: 3, q: "", sort: "priority", group: "none" },
      { theme: "storage", release: 12, q: "smurf", sort: "priority", group: "none" },
      { theme: null, release: 0, q: "a", sort: "priority", group: "none" },
      { theme: "web-ui", release: 3, q: "smurf", sort: "created", group: "none" },
      { theme: null, release: null, q: "", sort: "created", group: "none" },
      { theme: null, release: null, q: "", sort: "priority", group: "theme" },
      { theme: null, release: null, q: "", sort: "priority", group: "release" },
    ];
    for (const filters of cases) {
      const search = boardFiltersSearch(filters);
      expect(parseBoardFilters(search)).toEqual(filters);
    }
    expect(boardFiltersSearch(noFilters())).toBe("");
  });

  it("parsing is lenient: unknown keys dropped, bad release -> null, missing q -> empty", () => {
    expect(parseBoardFilters("?q=smurf")).toEqual({ ...noFilters(), q: "smurf" });
    expect(parseBoardFilters("?release=not-a-number")).toEqual(noFilters());
    expect(parseBoardFilters("")).toEqual(noFilters());
    expect(parseBoardFilters("?theme=&q=")).toEqual(noFilters());
  });

  it("sort (TCK-0051): only created|priority parse; absence/bogus is the default", () => {
    expect(parseBoardFilters("?sort=created")).toEqual({ ...noFilters(), sort: "created" });
    expect(parseBoardFilters("?sort=priority")).toEqual(noFilters());
    expect(parseBoardFilters("?sort=bogus")).toEqual(noFilters());
    expect(parseBoardFilters("?sort=")).toEqual(noFilters());
  });

  it("group (TCK-0059): only theme|release parse; absence/bogus is the default", () => {
    expect(parseBoardFilters("?group=theme")).toEqual({ ...noFilters(), group: "theme" });
    expect(parseBoardFilters("?group=release")).toEqual({ ...noFilters(), group: "release" });
    expect(parseBoardFilters("?group=bogus")).toEqual(noFilters());
    expect(parseBoardFilters("?group=")).toEqual(noFilters());
    expect(parseBoardFilters("")).toEqual(noFilters());
  });

  it("the filter drives the querystring (shareable board state)", () => {
    expect(
      boardFiltersSearch({ theme: "web-ui", release: 3, q: "smurf", sort: "priority", group: "none" }),
    ).toBe("theme=web-ui&release=3&q=smurf");
    // The non-default sort serializes; absence IS the default (TCK-0051).
    expect(
      boardFiltersSearch({ theme: "web-ui", release: 3, q: "smurf", sort: "created", group: "none" }),
    ).toBe("theme=web-ui&release=3&q=smurf&sort=created");
    // Same rule for the group lens (TCK-0059) — and both lenses compose.
    expect(boardFiltersSearch({ ...noFilters(), group: "theme" })).toBe("group=theme");
    expect(
      boardFiltersSearch({ theme: "web-ui", release: 3, q: "smurf", sort: "created", group: "release" }),
    ).toBe("theme=web-ui&release=3&q=smurf&sort=created&group=release");
  });
});

describe("list params + keys", () => {
  it("each group is an explicit status filter (the GET default is open-only)", () => {
    expect(boardListQuery(noFilters(), "open").status).toEqual(["open"]);
    expect(boardListQuery(noFilters(), "closed").status).toEqual(["closed"]);
  });

  it("theme/release compose into both groups and the cache key; sort and group never leak", () => {
    const filters: BoardFilters = { theme: "web-ui", release: 3, q: "", sort: "created", group: "theme" };
    for (const group of ["open", "closed"] as const) {
      // Explicit field picks: `sort` (TCK-0051) and `group` (TCK-0059)
      // are view-only lenses, never wire params.
      expect(boardListQuery(filters, group)).toEqual({
        status: [group],
        theme: ["web-ui"],
        release: 3,
        q: undefined,
      });
    }
    expect(boardListKey(filters, "open")).toBe("/api/tasks?status=open&theme=web-ui&release=3");
    expect(boardListKey(filters, "closed")).toBe(
      "/api/tasks?status=closed&theme=web-ui&release=3",
    );
    expect(boardListKey(noFilters(), "open")).toBe("/api/tasks?status=open");
  });

  it("a server-side q changes the key (refetch); a short one does not", () => {
    const short = boardListKey({ ...noFilters(), q: "sm" }, "open");
    const none = boardListKey(noFilters(), "open");
    const long = boardListKey({ ...noFilters(), q: "smu" }, "open");
    expect(short).toBe(none);
    expect(long).toBe("/api/tasks?status=open&q=smu");
  });
});
