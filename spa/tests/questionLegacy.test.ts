// TCK-paa6 — the decision panel's display model (lib/questionLegacy.ts):
// the first-sentence split of a context-less question, the legacy
// "(recommended)" suffix, and the legacy option dash split.

import { describe, expect, it } from "vitest";
import { displayQuestion } from "../src/lib/questionLegacy.ts";

type S = { text: string; approved: boolean; detail?: string | null; recommended?: boolean };
const opt = (text: string, extra: Partial<S> = {}): S => ({ text, approved: false, ...extra });
const show = (question: string, context: string | null = null, suggestions: S[] = []) =>
  displayQuestion({ question, context, suggestions });

describe("first-sentence split (context null or blank)", () => {
  it("splits after the first ? followed by more text — even past an earlier sentence", () => {
    const d = show(
      "Per-brawler character models need a second production character, and there is only Riff. Where should it come from? Choose one, and I'll file a ticket.",
    );
    expect(d.title).toBe(
      "Per-brawler character models need a second production character, and there is only Riff. Where should it come from?",
    );
    expect(d.context).toBe("Choose one, and I'll file a ticket.");
    expect(d.contextNote).toBe("split");
  });

  it("falls back to a period or ! before an uppercase letter with 20+ chars left", () => {
    expect(show("Routed evidence covers play. Retiring it closes the ticket by deletion.").title).toBe(
      "Routed evidence covers play.",
    );
    expect(show("Ship it! Then we watch the numbers for a week.").title).toBe("Ship it!");
    // Too little left, or a lowercase continuation: no split.
    expect(show("Ship it. Then what?").context).toBeNull();
    expect(show("Use v2. then migrate everything else over the next month.").context).toBeNull();
  });

  it("never splits inside a code span or after an abbreviation", () => {
    expect(show("Should `a? B` stay as is").contextNote).toBeNull();
    expect(show("Keep `x. Y` around for the old binaries forever and ever").contextNote).toBeNull();
    expect(show("Pick a format, e.g. PDF or CSV for the monthly export run").contextNote).toBeNull();
    expect(show("Ask Dr. Smith about the export format for the monthly run").contextNote).toBeNull();
  });

  it("no break: the whole text is the title and there is no context (the thin state)", () => {
    const d = show("Should exports include voided invoices");
    expect(d).toMatchObject({ title: "Should exports include voided invoices", context: null, contextNote: null });
    expect(show("Is it ready?").context).toBeNull(); // a trailing ? splits nothing
  });

  it("a stored context wins: no split", () => {
    const d = show("First. Second sentence that is long enough to split.", "Why it matters.");
    expect(d).toMatchObject({ title: "First. Second sentence that is long enough to split.", context: "Why it matters.", contextNote: null });
    expect(show("A? More text here", "   ").contextNote).toBe("split"); // blank counts as none
  });
});

describe("legacy (recommended) suffix", () => {
  it("reads the flag from the suffix in any case, with emphasis marks, and strips it", () => {
    for (const text of ["Keep it (recommended)", "Keep it (Recommended)", "Keep it *(recommended)*", "Keep it __(RECOMMENDED)__"]) {
      const d = show("Q?", null, [opt(text), opt("Drop it")]);
      expect(d.options[0], text).toEqual({ title: "Keep it", detail: null, recommended: true });
      expect(d.recommendedNote).toBe(true);
    }
  });

  it("only the first match counts, and a stored flag wins over the text", () => {
    const first = show("Q?", null, [opt("A (recommended)"), opt("B (recommended)")]);
    expect(first.options.map((o) => o.recommended)).toEqual([true, false]);
    expect(first.options[1]!.title).toBe("B (recommended)");
    const flagged = show("Q?", null, [opt("A (recommended)"), opt("B", { recommended: true })]);
    expect(flagged.options.map((o) => [o.title, o.recommended])).toEqual([
      ["A (recommended)", false],
      ["B", true],
    ]);
    expect(flagged.recommendedNote).toBe(false);
  });
});

describe("legacy option detail (dash split)", () => {
  it("splits at the first em or en dash between spaces when there is no detail", () => {
    expect(show("Q?", null, [opt("Retire it — delete the path — now")]).options[0]).toEqual({
      title: "Retire it",
      detail: "delete the path — now",
      recommended: false,
    });
    expect(show("Q?", null, [opt("Keep it – move behind a flag")]).options[0]!.title).toBe("Keep it");
    // A stored detail, a hyphen, or a dash without spaces: untouched.
    expect(show("Q?", null, [opt("A — b", { detail: "own" })]).options[0]).toMatchObject({ title: "A — b", detail: "own" });
    expect(show("Q?", null, [opt("well-known - thing")]).options[0]!.detail).toBeNull();
    expect(show("Q?", null, [opt("a—b")]).options[0]!.detail).toBeNull();
  });

  it("strips (recommended) first, then splits", () => {
    expect(show("Q?", null, [opt("Design it — same fields (recommended)")]).options[0]).toEqual({
      title: "Design it",
      detail: "same fields",
      recommended: true,
    });
  });
});
