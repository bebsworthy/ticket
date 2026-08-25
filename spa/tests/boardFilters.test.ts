// Board filter logic (TCK-0024 spec "Filters"): the q threshold (client
// substring vs server `q`), the URL round-trip (shareable board states),
// and the group-word list params the two board fetches are keyed by.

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
    expect(boardListQuery({ theme: null, release: null, q: "sm" }, "open").q).toBeUndefined();
    expect(boardListQuery({ theme: null, release: null, q: "  smurf  " }, "open").q).toBe("smurf");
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
  it("canonical search parses back to the same filters (empty params omitted)", () => {
    const cases = [
      noFilters(),
      { theme: "web-ui", release: null, q: "" },
      { theme: null, release: 3, q: "" },
      { theme: "storage", release: 12, q: "smurf" },
      { theme: null, release: 0, q: "a" },
    ];
    for (const filters of cases) {
      const search = boardFiltersSearch(filters);
      expect(parseBoardFilters(search)).toEqual(filters);
    }
    expect(boardFiltersSearch(noFilters())).toBe("");
  });

  it("parsing is lenient: unknown keys dropped, bad release -> null, missing q -> empty", () => {
    expect(parseBoardFilters("?q=smurf")).toEqual({ theme: null, release: null, q: "smurf" });
    expect(parseBoardFilters("?release=not-a-number")).toEqual({
      theme: null,
      release: null,
      q: "",
    });
    expect(parseBoardFilters("")).toEqual(noFilters());
    expect(parseBoardFilters("?theme=&q=")).toEqual(noFilters());
  });

  it("the filter drives the querystring (shareable board state)", () => {
    expect(boardFiltersSearch({ theme: "web-ui", release: 3, q: "smurf" })).toBe(
      "theme=web-ui&release=3&q=smurf",
    );
  });
});

describe("list params + keys", () => {
  it("each group is an explicit status filter (the GET default is open-only)", () => {
    expect(boardListQuery(noFilters(), "open").status).toEqual(["open"]);
    expect(boardListQuery(noFilters(), "closed").status).toEqual(["closed"]);
  });

  it("theme/release compose into both groups and the cache key", () => {
    const filters = { theme: "web-ui", release: 3, q: "" };
    for (const group of ["open", "closed"] as const) {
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
    const short = boardListKey({ theme: null, release: null, q: "sm" }, "open");
    const none = boardListKey(noFilters(), "open");
    const long = boardListKey({ theme: null, release: null, q: "smu" }, "open");
    expect(short).toBe(none);
    expect(long).toBe("/api/tasks?status=open&q=smu");
  });
});
