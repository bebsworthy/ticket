// Status color mapping (spec "Status colors" + journal LOGGED mapping):
// the canonical six hit their fixed semantic tokens; free-form statuses
// (SPEC §4.1 — statuses are arbitrary strings) deterministically hash into
// the same six — same string in, same token out, no status uncolored.

import { describe, expect, it } from "vitest";
import {
  isKnownStatus,
  STATUS_ORDER,
  statusColor,
  statusInk,
  statusToken,
  type StatusToken,
} from "../src/lib/statusColor.ts";

const TOKENS: StatusToken[] = [
  "--tk-status-idea",
  "--tk-status-backlog",
  "--tk-status-todo",
  "--tk-status-doing",
  "--tk-status-done",
  "--tk-status-canceled",
];

describe("statusToken", () => {
  it("maps the canonical six to their fixed semantic tokens", () => {
    expect(statusToken("idea")).toBe("--tk-status-idea");
    expect(statusToken("backlog")).toBe("--tk-status-backlog");
    expect(statusToken("todo")).toBe("--tk-status-todo");
    expect(statusToken("doing")).toBe("--tk-status-doing");
    expect(statusToken("done")).toBe("--tk-status-done");
    expect(statusToken("canceled")).toBe("--tk-status-canceled");
  });

  it("is case-sensitive (free-form strings, not normalized)", () => {
    expect(isKnownStatus("TODO")).toBe(false);
    expect(TOKENS).toContain(statusToken("TODO"));
  });

  it("unknown statuses map DETERMINISTICALLY onto the same six", () => {
    for (const status of [
      "shipping",
      "blocked-on-review",
      "waiting-for-human",
      "🚀 launched",
      "",
      "a very long free-form status string",
    ]) {
      const token = statusToken(status);
      expect(TOKENS, `${status} -> ${token}`).toContain(token);
      // Deterministic: repeated calls, fresh calls, always the same.
      for (let i = 0; i < 5; i++) expect(statusToken(status)).toBe(token);
      expect(statusToken(`${status}`)).toBe(token);
    }
  });

  it("different unknowns distribute (the fallback is a hash, not a constant)", () => {
    const mapped = new Set(["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta"].map(statusToken));
    expect(mapped.size).toBeGreaterThan(1);
  });

  it("statusColor wraps the token in var() for inline styles", () => {
    expect(statusColor("done")).toBe("var(--tk-status-done)");
    expect(statusColor("weird")).toMatch(/^var\(--tk-status-(idea|backlog|todo|doing|done|canceled)\)$/);
  });

  it("isKnownStatus gates the board's canonical columns", () => {
    for (const status of STATUS_ORDER) expect(isKnownStatus(status)).toBe(true);
    expect(isKnownStatus("shipping")).toBe(false);
    expect(isKnownStatus("TODO")).toBe(false);
  });
});

describe("statusInk (TCK-0101)", () => {
  it("routes doing's text to the AA ink twin; the other five are their own ink", () => {
    expect(statusInk("doing")).toBe("var(--tk-status-doing-ink)");
    for (const status of ["idea", "backlog", "todo", "done", "canceled"]) {
      expect(statusInk(status)).toBe(statusColor(status));
    }
  });

  it("follows the hash fallback: a free-form status landing on doing inks too", () => {
    for (const status of ["review", "qa", "blocked", "shipping", "triage", "wip", "parked"]) {
      const expected =
        statusToken(status) === "--tk-status-doing" ? "var(--tk-status-doing-ink)" : statusColor(status);
      expect(statusInk(status)).toBe(expected);
    }
  });
});
