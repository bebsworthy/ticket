// TCK-9hkw: which palette queries are sent to the lookup by id. What is an
// id for real is the server's (`lookup::tests`).

import { describe, expect, it } from "vitest";
import { mayNameIds } from "../src/lib/paletteLookup.ts";

describe("mayNameIds (TCK-9hkw)", () => {
  it("every shape an id can be typed or pasted in", () => {
    for (const text of [
      "TCK-jvaf",
      "jvaf",
      "jva",
      "TCK-jva",
      "tck-JV",
      "`TCK-jvaf`",
      "AF-00krg",
      "AB-CD-k3v9",
      "q-ca1cyjb",
      "ca1cyjb",
      "TCK-s19b, TCK-sc5p",
      "TCK-s19b sc5p",
      "(“jvaf”).",
      "42",
      "#5",
      "TCK-0042",
      "q-000045",
      "http://127.0.0.1:7878/TCK/t/TCK-jvaf?tab=spec",
      "http://127.0.0.1:7878/q?q=TCK.q-ca1cyjb",
      "docs/tasks/TCK-9hkw-Search_Finds_Tickets/ticket.md",
      "see TCK-jvaf for more",
      "__TCK-jvaf__",
    ]) {
      expect(mayNameIds(text), text).toBe(true);
    }
  });

  it("ordinary text does not", () => {
    for (const text of ["", "  ", "jump", "foundation", "new ticket", "toggle dark", "e2e release", "jv", "café", "…", "ticket 42"]) {
      expect(mayNameIds(text), text).toBe(false);
    }
  });
});
