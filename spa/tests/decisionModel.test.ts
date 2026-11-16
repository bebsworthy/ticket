// TCK-paa6 — the decision panel's write plan (lib/decisionModel.ts).

import { describe, expect, it, vi } from "vitest";
import { ConflictError } from "../src/api/envelope.ts";
import { decideLabel, phaseOf, planWrites, runPlan, snapshotOf, type Snapshot } from "../src/lib/decisionModel.ts";
import { displayQuestion } from "../src/lib/questionLegacy.ts";

const snap = (approved: number[], answer: string | null = null): Snapshot => ({ approved, answer });

describe("planWrites", () => {
  it("single choice: one approve (the server replaces); unapprove-all when cleared", () => {
    expect(planWrites(snap([]), snap([2]), false)).toEqual([{ kind: "approve", n: 2 }]);
    expect(planWrites(snap([1]), snap([2]), false)).toEqual([{ kind: "approve", n: 2 }]); // Change
    expect(planWrites(snap([2]), snap([2]), false)).toEqual([]);
    expect(planWrites(snap([2]), snap([]), false)).toEqual([{ kind: "unapprove" }]);
  });

  it("multiple: approve each new option ascending, then unapprove each dropped one", () => {
    expect(planWrites(snap([]), snap([3, 1]), true)).toEqual([
      { kind: "approve", n: 1 },
      { kind: "approve", n: 3 },
    ]);
    expect(planWrites(snap([1, 2]), snap([2, 3]), true)).toEqual([
      { kind: "approve", n: 3 },
      { kind: "unapprove", n: 1 },
    ]);
  });

  it("the answer comes after the approvals: write when it differs, clear when the target has none", () => {
    expect(planWrites(snap([]), snap([1], "a note"), false)).toEqual([
      { kind: "approve", n: 1 },
      { kind: "answer", text: "a note" },
    ]);
    expect(planWrites(snap([1], "a note"), snap([1], "a note"), false)).toEqual([]); // kept
    expect(planWrites(snap([1], "old"), snap([1], "new"), false)).toEqual([{ kind: "answer", text: "new" }]);
    expect(planWrites(snap([1], "old"), snap([1], null), false)).toEqual([{ kind: "unanswer" }]);
    expect(planWrites(snap([1], "old"), snap([1], "  "), false)).toEqual([{ kind: "unanswer" }]); // blank = none
  });

  it("an own-words answer clears any approvals first", () => {
    expect(planWrites(snap([2]), snap([], "my words"), false)).toEqual([
      { kind: "unapprove" },
      { kind: "answer", text: "my words" },
    ]);
    expect(planWrites(snap([1, 3]), snap([], "mine"), true)).toEqual([
      { kind: "unapprove", n: 1 },
      { kind: "unapprove", n: 3 },
      { kind: "answer", text: "mine" },
    ]);
  });

  it("undo is the same planner the other way, and round-trips", () => {
    const cases: Array<[Snapshot, Snapshot, boolean]> = [
      [snap([]), snap([2], "note"), false],
      [snap([1]), snap([2]), false],
      [snap([1], "old"), snap([], "mine"), false],
      [snap([1, 2]), snap([2, 3], "n"), true],
    ];
    for (const [before, after, multiple] of cases) {
      const apply = (from: Snapshot, writes: ReturnType<typeof planWrites>): Snapshot => {
        let approved = [...from.approved];
        let answer = from.answer;
        for (const w of writes) {
          if (w.kind === "approve") approved = multiple ? [...approved, w.n] : [w.n];
          else if (w.kind === "unapprove") approved = w.n === undefined ? [] : approved.filter((n) => n !== w.n);
          else if (w.kind === "answer") answer = w.text;
          else answer = null;
        }
        return { approved: approved.sort((a, b) => a - b), answer };
      };
      const forward = apply(before, planWrites(before, after, multiple));
      expect(forward).toEqual(after);
      expect(apply(forward, planWrites(after, before, multiple))).toEqual(before);
    }
  });
});

describe("runPlan", () => {
  const actions = () => ({
    approve: vi.fn(async (_n: number) => undefined),
    unapprove: vi.fn(async (_n?: number) => undefined),
    answer: vi.fn(async (_text: string) => undefined),
    unanswer: vi.fn(async () => undefined),
  });

  it("runs in order and stops at the first failure", async () => {
    const a = actions();
    a.answer.mockRejectedValueOnce(new Error("refused"));
    const result = await runPlan(
      [
        { kind: "approve", n: 1 },
        { kind: "answer", text: "x" },
        { kind: "unanswer" },
      ],
      a,
    );
    expect(result.done).toBe(1);
    expect(result.error?.message).toBe("refused");
    expect(a.approve).toHaveBeenCalledWith(1);
    expect(a.unanswer).not.toHaveBeenCalled();
  });

  it("a ConflictError counts as landed", async () => {
    const a = actions();
    a.approve.mockRejectedValueOnce(new ConflictError({} as never, ["drift left"]));
    const result = await runPlan([{ kind: "approve", n: 1 }, { kind: "unapprove", n: 2 }], a);
    expect(result).toMatchObject({ done: 2 });
    expect(result.error).toBeUndefined();
    expect(a.unapprove).toHaveBeenCalledWith(2);
  });
});

describe("labels, snapshots and phases", () => {
  const display = displayQuestion({
    question: "Which?",
    suggestions: [
      { text: "`Saved` profile field", approved: false },
      { text: "Derived", approved: false },
    ],
  });

  it("decideLabel", () => {
    expect(decideLabel(display, [], false)).toBe("Choose an option");
    expect(decideLabel(display, [], true)).toBe("Choose one or more");
    expect(decideLabel(display, [1], false)).toBe("Decide: Saved profile field");
    expect(decideLabel(display, [1, 2], true)).toBe("Decide: 2 chosen");
    expect(decideLabel(display, [2], true)).toBe("Decide: 1 chosen");
  });

  it("snapshotOf and phaseOf", () => {
    expect(
      snapshotOf({
        suggestions: [
          { text: "a", approved: false },
          { text: "b", approved: true },
        ],
        answer: { date: "d", text: "note" },
      }),
    ).toEqual({ approved: [2], answer: "note" });
    expect(phaseOf({ status: "open", clarify: null }, false)).toBe("deciding");
    expect(phaseOf({ status: "open", clarify: { note: null, date: "d" } }, false)).toBe("clarify");
    expect(phaseOf({ status: "answered" }, false)).toBe("decided");
    expect(phaseOf({ status: "answered" }, true)).toBe("deciding");
    expect(phaseOf({ status: "resolved" }, true)).toBe("resolved");
  });
});
