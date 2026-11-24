// Board filter logic (TCK-0024 spec "Filters"; the grouping lens joined
// in TCK-0059 and is theme-only since TCK-0080): the q threshold (client
// substring vs server `q`), the URL round-trip (shareable board states —
// absence means the default), and the group-word list params the two
// board fetches are keyed by. The old `sort` param is gone with the
// priority sort (TCK-0080): column order is the tickets' own card_rank.

import { describe, expect, it } from "vitest";
import {
  LIST_ALL,
  LIST_WINDOW,
  SERVER_Q_MIN,
  boardFiltersSearch,
  boardListKey,
  boardListQuery,
  clientTextMatch,
  isServerSideText,
  matchesFilters,
  noFilters,
  parseBoardFilters,
  textMatches,
  type BoardFilters,
} from "../src/lib/boardFilters.ts";
import { sharedFilterCount } from "../src/lib/sharedFilters.ts";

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
    const t = (title: string) => ({ id: "TCK-0001", title });
    expect(clientTextMatch(t("Smurf in the mine"), "sm")).toBe(true);
    expect(clientTextMatch(t("Smurf in the mine"), "MI")).toBe(true);
    expect(clientTextMatch(t("Serve loop"), "xx")).toBe(false);
    // Server-side lengths are a no-op client-side (the server filtered).
    expect(clientTextMatch(t("anything"), "smurfs!")).toBe(true);
    expect(clientTextMatch(t("anything"), "")).toBe(true);
    expect(clientTextMatch(t("pad"), " p")).toBe(true); // trimmed needle
  });

  it("TCK-0113: a partial ticket number matches the id (the server's `q` rule)", () => {
    const row = { id: "TCK-0091", title: "Question editing" };
    for (const q of ["91", "0091", "#0091", "009", "tck-009", "TCK-0091", "tck-"]) {
      expect(textMatches(row, q), q).toBe(true);
    }
    for (const q of ["tck", "92", "tck-1", "abc-0091", "#"]) {
      expect(textMatches(row, q), q).toBe(false);
    }
    expect(clientTextMatch(row, "91")).toBe(true); // sub-threshold: client-side
    expect(clientTextMatch(row, "9")).toBe(true);
    expect(clientTextMatch({ id: "TCK-0012", title: "x" }, "9")).toBe(false);
    expect(matchesFilters({ ...row, theme: null, release: null }, { ...noFilters(), q: "#0091" })).toBe(true);
  });

  it("TCK-0128: a fragment matches inside the hash suffix; digits also hit the legacy `was`", () => {
    const row = { id: "TCK-k3v9", was: "TCK-0091", title: "Question editing" };
    for (const q of ["k3v", "#k3v9", "3v9", "91", "0091", "#0091", "009", "tck-k3", "tck-009", "TCK-0091", "tck-"]) {
      expect(textMatches(row, q), q).toBe(true);
    }
    for (const q of ["tck", "92", "tck-1", "abc-0091", "#", "zz"]) {
      expect(textMatches(row, q), q).toBe(false);
    }
    // No alias: digits only hit a digit inside the suffix.
    expect(textMatches({ id: "TCK-m2x7", title: "x" }, "0091")).toBe(false);
    expect(textMatches({ id: "TCK-m2x7", was: null, title: "x" }, "2")).toBe(true);
  });
});

describe("URL sync round-trip", () => {
  it("canonical search parses back to the same filters (empty/default params omitted)", () => {
    const cases: BoardFilters[] = [
      noFilters(),
      { theme: "web-ui", release: null, q: "", parent: null, ready: false, group: "none" },
      { theme: null, release: 3, q: "", parent: null, ready: false, group: "none" },
      { theme: "storage", release: 12, q: "smurf", parent: null, ready: false, group: "none" },
      { theme: null, release: 0, q: "a", parent: null, ready: false, group: "none" },
      { theme: null, release: null, q: "", parent: null, ready: false, group: "theme" },
      { theme: null, release: null, q: "", parent: null, ready: true, group: "none" },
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

  it("the removed sort param is inert (TCK-0080: order is card_rank, not a lens)", () => {
    expect(parseBoardFilters("?sort=created")).toEqual(noFilters());
    expect(parseBoardFilters("?sort=priority")).toEqual(noFilters());
    expect(parseBoardFilters("?sort=bogus")).toEqual(noFilters());
  });

  it("group (TCK-0059): only theme parses; absence/bogus is the default", () => {
    expect(parseBoardFilters("?group=theme")).toEqual({ ...noFilters(), group: "theme" });
    expect(parseBoardFilters("?group=release")).toEqual(noFilters());
    expect(parseBoardFilters("?group=bogus")).toEqual(noFilters());
    expect(parseBoardFilters("?group=")).toEqual(noFilters());
    expect(parseBoardFilters("")).toEqual(noFilters());
  });

  it("the filter drives the querystring (shareable board state)", () => {
    expect(boardFiltersSearch({ theme: "web-ui", release: 3, q: "smurf", parent: null, ready: false, group: "none" })).toBe(
      "theme=web-ui&release=3&q=smurf",
    );
    // The non-default group lens serializes; absence IS the default.
    expect(boardFiltersSearch({ ...noFilters(), group: "theme" })).toBe("group=theme");
    expect(boardFiltersSearch({ theme: "web-ui", release: 3, q: "smurf", parent: null, ready: false, group: "theme" })).toBe(
      "theme=web-ui&release=3&q=smurf&group=theme",
    );
  });
});

describe("list params + keys", () => {
  it("each group is an explicit status filter (the GET default is open-only)", () => {
    expect(boardListQuery(noFilters(), "open").status).toEqual(["open"]);
    expect(boardListQuery(noFilters(), "closed").status).toEqual(["closed"]);
  });

  it("theme/release compose into both groups and the cache key; the group lens never leaks", () => {
    const filters: BoardFilters = { theme: "web-ui", release: 3, q: "", parent: null, ready: false, group: "theme" };
    for (const group of ["open", "closed"] as const) {
      // Explicit field picks: `group` (TCK-0059) is a view-only lens,
      // never a wire param.
      expect(boardListQuery(filters, group)).toEqual({
        status: [group],
        theme: ["web-ui"],
        release: 3,
        q: undefined,
        limit: group === "open" ? LIST_ALL : undefined,
      });
    }
    expect(boardListKey(filters, "open")).toBe("/api/tasks?status=open&theme=web-ui&release=3&limit=0");
    expect(boardListKey(filters, "closed")).toBe(
      "/api/tasks?status=closed&theme=web-ui&release=3",
    );
    expect(boardListKey(noFilters(), "open")).toBe("/api/tasks?status=open&limit=0");
  });

  it("the open group asks for every row by default (TCK-0117)", () => {
    expect(boardListQuery(noFilters(), "open").limit).toBe(LIST_ALL);
  });

  it("the default window omits limit (plain key); a widened one asks explicitly (TCK-0092)", () => {
    expect(boardListQuery(noFilters(), "closed").limit).toBeUndefined();
    expect(boardListQuery(noFilters(), "closed", LIST_WINDOW).limit).toBeUndefined();
    expect(boardListQuery(noFilters(), "closed", LIST_WINDOW * 2).limit).toBe(100);
    expect(boardListKey(noFilters(), "closed", 100)).toBe("/api/tasks?status=closed&limit=100");
    expect(boardListKey({ ...noFilters(), theme: "web-ui" }, "open", 150)).toBe(
      "/api/tasks?status=open&theme=web-ui&limit=150",
    );
  });

  it("Ready asks the server, both groups (TCK-p3gf); off leaves the key alone", () => {
    const ready = { ...noFilters(), ready: true };
    expect(boardListKey(ready, "open")).toBe("/api/tasks?status=open&ready=1&limit=0");
    expect(boardListKey(ready, "closed")).toBe("/api/tasks?status=closed&ready=1");
    expect(boardListKey(noFilters(), "closed")).toBe("/api/tasks?status=closed");
    expect(parseBoardFilters("?ready=1").ready).toBe(true);
    for (const off of ["", "?ready=", "?ready=0", "?ready=true"]) expect(parseBoardFilters(off).ready).toBe(false);
  });

  it("a server-side q changes the key (refetch); a short one does not", () => {
    const short = boardListKey({ ...noFilters(), q: "sm" }, "open");
    const none = boardListKey(noFilters(), "open");
    const long = boardListKey({ ...noFilters(), q: "smu" }, "open");
    expect(short).toBe(none);
    expect(long).toBe("/api/tasks?status=open&q=smu&limit=0");
  });
});

describe("toolbar helpers (TCK-0098)", () => {
  it("sharedFilterCount counts theme/release/text — never the group lens", () => {
    const grouped: BoardFilters = { ...noFilters(), group: "theme" };
    const all: BoardFilters = { theme: "web-ui", release: 3, q: "x", parent: null, ready: false, group: "theme" };
    expect(sharedFilterCount(noFilters())).toBe(0);
    expect(sharedFilterCount(grouped)).toBe(0);
    expect(sharedFilterCount(all)).toBe(3);
    expect(sharedFilterCount({ ...noFilters(), q: "   " })).toBe(0); // blank text narrows nothing
  });

  it("matchesFilters: would a fresh ticket show under the filters?", () => {
    const ticket = { title: "Smurf village", theme: "web-ui", release: 3 };
    expect(matchesFilters(ticket, noFilters())).toBe(true);
    expect(matchesFilters(ticket, { ...noFilters(), theme: "web-ui", release: 3, q: "SMU" })).toBe(true);
    expect(matchesFilters(ticket, { ...noFilters(), theme: "storage" })).toBe(false);
    expect(matchesFilters(ticket, { ...noFilters(), release: 2 })).toBe(false);
    expect(matchesFilters(ticket, { ...noFilters(), q: "zorglub" })).toBe(false);
    // Ready is the server's word: a row without it does not match.
    const ready = { ...noFilters(), ready: true };
    expect(matchesFilters({ ...ticket, ready: true }, ready)).toBe(true);
    expect(matchesFilters({ ...ticket, ready: false }, ready)).toBe(false);
    expect(matchesFilters(ticket, ready)).toBe(false);
  });
});
